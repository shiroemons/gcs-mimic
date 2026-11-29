//! JSON API object reads: media downloads and metadata.

use crate::json::JsonErrorResponse;
use crate::service::body::RequestBody as Incoming;
use crate::service::object_headers::{self, EtagConditions};
use crate::storage::ObjectReader;
use crate::{
    bucket::BucketAccess,
    json,
    json::ApiError,
    json::handler::{
        ALLOWED_RESOURCES_VARY, QueryPrecondition, ValidatedRead, acl, invalid_etag_header,
        not_modified_response, read_metadata_response,
    },
    object::{ObjectConditions, ObjectError, ObjectRecord, ObjectTarget},
    service::{
        body::{ResponseBody, boxed, empty_response},
        context::ObjectCtx,
        gzip,
        media::{self, body_read_ahead, insert_content_range, insert_unsatisfied_content_range},
        object_body::object_body,
    },
};
use http_body_util::{BodyExt, Full};
use hyper::{HeaderMap, Method, Request, Response, StatusCode, body::Bytes, header::HeaderValue};
use std::sync::Arc;

pub(super) async fn get(
    request: &Request<Incoming>,
    ctx: ObjectCtx<'_>,
    access: &BucketAccess,
    object: ObjectTarget,
    requested: ObjectConditions,
    params: json::ObjectGetParams,
    fields: &json::Fields,
) -> Result<Response<ResponseBody>, ApiError> {
    // Match failures precede both query and HTTP cache validators on one snapshot.
    let mixed = request.headers().contains_key("if-match")
        || request.headers().contains_key("if-none-match");
    let conditions = if mixed {
        ObjectConditions {
            if_generation_not_match: None,
            if_metageneration_not_match: None,
            ..requested
        }
    } else {
        requested
    };
    let target = ReadTarget {
        object,
        params,
        requested,
        conditions,
    };
    if params.payload == json::ReadPayload::Media {
        return media(request, ctx, access, target).await;
    }
    metadata(request, ctx, access, target, fields).await
}

/// The object a read selects, with its HTTP validators already reconciled.
struct ReadTarget {
    object: ObjectTarget,
    params: json::ObjectGetParams,
    /// The query conditions as sent; a NotMatch naming the selected version answers 304.
    requested: ObjectConditions,
    /// The query conditions the catalog checks on the read snapshot.
    conditions: ObjectConditions,
}

async fn media(
    request: &Request<Incoming>,
    ctx: ObjectCtx<'_>,
    access: &BucketAccess,
    target: ReadTarget,
) -> Result<Response<ResponseBody>, ApiError> {
    let ReadTarget {
        object,
        requested,
        conditions,
        ..
    } = target;
    let key = crate::csek::request_key(request.headers())?;
    let (record, mut reader) = ctx
        .state
        .catalog
        .open_object_keyed(object, conditions, access, key, body_read_ahead(request))
        .await?;
    object_headers::validate_read_condition_headers(request.headers(), EtagConditions::MediaRead)?;
    object_headers::validate_keyed_object_headers(
        request.headers(),
        &[crate::csek::KeyRole::Destination],
    )?;
    let etag = crate::etag::object_etag(&record);
    let mut headers = crate::object::media_headers::object_media_headers_with_etag(&record, &etag)?;
    insert_provider_headers(&record, &mut headers)?;
    crate::csek::insert_response_headers(&record, &mut headers);
    if reader.publicly_readable {
        // An anonymous-capable read revalidates, varies by the allowed-resources header and
        // sends no `pragma` (observed 2026-10-31, anonymous reads only). Whether the header
        // also depends on the caller being anonymous was not observed; the public
        // classification is the local condition.
        headers.remove("pragma");
        headers.append("vary", HeaderValue::from_static(ALLOWED_RESOURCES_VARY));
        headers.insert(
            "cache-control",
            record
                .cache_control
                .as_deref()
                .unwrap_or("public, max-age=3600, must-revalidate")
                .parse()
                .map_err(|_| ApiError::service_unavailable("Invalid stored Cache-Control"))?,
        );
    }
    let transcode = media::object_media_transcoding(request.headers(), &record)?;
    let etag_outcome = crate::http_conditions::etag_not_modified_first(request.headers(), &etag);
    let conditional = match etag_outcome {
        Err(crate::http_conditions::EtagError::PreconditionFailed) => {
            return Ok(boxed(precondition_failed(&headers)));
        }
        Err(crate::http_conditions::EtagError::Invalid) => return Err(invalid_etag_header()),
        Ok(not_modified) => not_modified,
    };
    if conditional || not_modified_by(&requested, &record) {
        let mut response = not_modified_response(headers.get("etag"), headers.get("cache-control"));
        copy_representation_headers(&headers, response.headers_mut());
        return Ok(boxed(response));
    }
    // Cloud Storage refused a ranged read of several ranges instead of ignoring the header.
    let requested_range = media::range_request(request.headers());
    if matches!(requested_range, media::RangeRequest::Multiple(_)) {
        return Ok(boxed(multiple_ranges_response(&headers)));
    }
    // A media HEAD sends the GET headers without reading the object (observed 2026-10-31).
    let head = request.method() == Method::HEAD;
    if let media::Transcoding::Gunzipped(reason) = transcode {
        return gunzipped(ctx, &record, reader, headers, request.method(), reason).await;
    }
    let negotiable = media::object_media_negotiable(&record);
    if negotiable {
        gzip::insert_negotiated_vary(&mut headers);
        if head {
            // Cloud Storage states no length for a stored-gzip HEAD even when sent compressed,
            // with or without a Range.
            headers.remove("content-length");
        }
    }
    if !head {
        compressed_headers(&record, &mut reader, &mut headers).await?;
    }
    let range = match requested_range.resolve(record.size) {
        Ok(range) => range,
        Err(unsatisfiable) => {
            // The JSON HEAD 416 states no length: the omitted HTML body is not measured
            // (observed 2026-10-31).
            let mut response = ApiError::from(unsatisfiable)
                .into_media_response()
                .map(|body| {
                    if head { Full::new(Bytes::new()) } else { body }
                        .map_err(|never| match never {})
                        .boxed_unsync()
                });
            insert_unsatisfied_content_range(response.headers_mut(), record.size);
            return Ok(response);
        }
    };
    if let Some((offset, length)) = range {
        if !head {
            reader
                .set_range(offset, length)
                .map_err(|_| ApiError::service_unavailable("Cannot seek object data"))?;
        }
        if headers.contains_key("content-length") {
            headers.insert("content-length", length.into());
        }
        insert_content_range(&mut headers, offset, length, record.size);
        range_hashes(&mut headers, &record, offset, length)?;
    }
    // A nonzero suffix of an empty object is an empty 206 (recorded 2026-11-13).
    let empty_suffix = requested_range.is_suffix_of_empty(record.size);
    if empty_suffix {
        headers.insert("content-range", HeaderValue::from_static("bytes 0-0/0"));
        range_hashes(&mut headers, &record, 0, 0)?;
    }
    let mut response = if head {
        boxed(empty_response(StatusCode::OK))
    } else {
        Response::new(object_body(reader, ctx.activity))
    };
    if range.is_some() || empty_suffix {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    *response.headers_mut() = headers;
    Ok(response)
}

async fn compressed_headers(
    record: &ObjectRecord,
    reader: &mut ObjectReader,
    headers: &mut HeaderMap,
) -> Result<(), ApiError> {
    if !record
        .content_encoding
        .as_deref()
        .is_some_and(|value| value.eq_ignore_ascii_case("gzip"))
        || record.size < 2
        || reader.publicly_readable
        || gzip::is_plain(reader, record.size).await?
    {
        return Ok(());
    }
    // The HTTP/1.1 recording streams private gzip bytes, including partial ranges.
    headers.remove("content-length");
    if !media::object_media_negotiable(record) {
        headers.insert(
            "cache-control",
            HeaderValue::from_static(
                "no-cache, no-store, max-age=0, must-revalidate, no-transform",
            ),
        );
    }
    Ok(())
}

/// A gunzipped media response: Range is ignored and the whole expanded object is sent with
/// 200, unless the stored bytes are not gzip, which fails before any header is sent.
async fn gunzipped(
    ctx: ObjectCtx<'_>,
    record: &ObjectRecord,
    mut reader: ObjectReader,
    mut headers: HeaderMap,
    method: &Method,
    reason: media::Gunzip,
) -> Result<Response<ResponseBody>, ApiError> {
    let head = method == Method::HEAD;
    if !head && gzip::is_plain(&mut reader, record.size).await? {
        return Ok(gzip::plain_body_rejection(headers));
    }
    match reason {
        media::Gunzip::NotAccepted => gzip::insert_transcoded_headers(&mut headers),
        // The JSON API still varies this response on Accept-Encoding (recorded 2026-11-13).
        media::Gunzip::DespiteAccept => {
            gzip::insert_gunzipped_despite_accept_headers(&mut headers);
            gzip::insert_negotiated_vary(&mut headers);
        }
    }
    Ok(gzip::response(ctx, record, reader, headers, method))
}

/// The headers a conditional media response (304 or 412) keeps: the representation's type,
/// modification date and `x-goog-*` description, but neither its hashes nor its disposition.
fn copy_representation_headers(from: &HeaderMap, to: &mut HeaderMap) {
    for name in [
        "content-type",
        "last-modified",
        "x-goog-generation",
        "x-goog-metageneration",
        "x-goog-storage-class",
        "x-goog-stored-content-encoding",
        "x-goog-stored-content-length",
        "pragma",
    ] {
        if let Some(value) = from.get(name) {
            to.insert(name, value.clone());
        }
    }
}

/// A plain-text media failure that keeps the object's `x-goog-*` description.
fn plain_media_failure(
    status: StatusCode,
    body: &'static str,
    representation: &HeaderMap,
) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from_static(body.as_bytes())));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    copy_representation_headers(representation, headers);
    headers.insert(
        "content-type",
        HeaderValue::from_static("text/html; charset=UTF-8"),
    );
    if let Some(etag) = representation.get("etag") {
        headers.insert("etag", etag.clone());
    }
    // A failure that depends on a request header must never be stored by a shared cache, even
    // for a public object whose 200 is cacheable (recorded: no-store, no-cache).
    headers.insert(
        "cache-control",
        HeaderValue::from_static(crate::object::media_headers::NO_STORE_CACHE_CONTROL),
    );
    headers.insert("pragma", HeaderValue::from_static("no-cache"));
    response
}

fn precondition_failed(representation: &HeaderMap) -> Response<Full<Bytes>> {
    plain_media_failure(
        StatusCode::PRECONDITION_FAILED,
        "Precondition Failed",
        representation,
    )
}

fn multiple_ranges_response(representation: &HeaderMap) -> Response<Full<Bytes>> {
    let mut response = plain_media_failure(
        StatusCode::NOT_IMPLEMENTED,
        "Multiple Ranges are not supported",
        representation,
    );
    for name in [
        "last-modified",
        "x-goog-generation",
        "x-goog-metageneration",
        "x-goog-storage-class",
        "x-goog-stored-content-encoding",
        "x-goog-stored-content-length",
        "etag",
        "pragma",
    ] {
        response.headers_mut().remove(name);
    }
    // Recorded: the unsupported-range failure is cacheable by no shared cache, like the other
    // plain media failures that do not depend on a request validator.
    response.headers_mut().insert(
        "cache-control",
        HeaderValue::from_static(crate::json::MEDIA_ERROR_CACHE_CONTROL),
    );
    response
}

/// Fields the JSON API sends on every media response beyond the representation headers
/// (observed 2026-10-31): the modification date, the storage class, `pragma: no-cache` and
/// `content-disposition: attachment`. An object that sets its own disposition keeps it; XML
/// reads send neither of the last two.
fn insert_provider_headers(record: &ObjectRecord, headers: &mut HeaderMap) -> Result<(), ApiError> {
    let invalid = ApiError::invalid_stored_header;
    headers.insert(
        "last-modified",
        HeaderValue::try_from(crate::time_format::http_date(record.updated)?)
            .map_err(|_| invalid())?,
    );
    headers.insert(
        "x-goog-storage-class",
        HeaderValue::try_from(record.storage_class.as_str()).map_err(|_| invalid())?,
    );
    headers.insert("pragma", HeaderValue::from_static("no-cache"));
    if !headers.contains_key("content-disposition") {
        headers.insert(
            "content-disposition",
            HeaderValue::from_static("attachment"),
        );
    }
    Ok(())
}

/// Cloud Storage's JSON API omits `x-goog-hash` from a partial range, and sends only the
/// CRC32C when the range spans the whole object (observed 2026-10-31). Clients such as the
/// .NET SDK validate any hash they receive against the bytes, so whole-object hashes on a
/// partial range fail their download. The XML API keeps both hashes on a range.
fn range_hashes(
    headers: &mut HeaderMap,
    record: &ObjectRecord,
    offset: u64,
    length: u64,
) -> Result<(), ApiError> {
    headers.remove("x-goog-hash");
    if offset == 0 && length == record.size {
        let crc32c = format!("crc32c={}", json::base64(&record.crc32c.to_be_bytes()));
        headers.insert(
            "x-goog-hash",
            HeaderValue::try_from(crc32c)
                .map_err(crate::object::media_headers::StoredHeaderError::from)?,
        );
    }
    Ok(())
}

async fn metadata(
    request: &Request<Incoming>,
    ctx: ObjectCtx<'_>,
    access: &BucketAccess,
    target: ReadTarget,
    fields: &json::Fields,
) -> Result<Response<ResponseBody>, ApiError> {
    let ReadTarget {
        object,
        params,
        requested,
        conditions,
    } = target;
    let key = crate::csek::request_key(request.headers())?;
    let catalog = &ctx.state.catalog;
    let record = if params.generation_state == json::ReadState::SoftDeleted {
        let ObjectTarget {
            bucket,
            name,
            generation,
        } = object;
        let generation = generation
            .ok_or_else(|| ApiError::invalid_argument("softDeleted=true requires generation"))?;
        let object = ObjectTarget::new(bucket, name, generation);
        Arc::new(
            catalog
                .get_soft_deleted_object(object, conditions, access)
                .await?,
        )
    } else {
        catalog.shared_object(object, conditions, access).await?
    };
    object_headers::validate_read_condition_headers(request.headers(), EtagConditions::Supported)?;
    object_headers::validate_keyed_object_headers(
        request.headers(),
        &[crate::csek::KeyRole::Destination],
    )?;
    // Metadata needs no key; a supplied key must match and then reveals hashes.
    crate::csek::check_metadata(record.customer_key_sha256, key)
        .map_err(ObjectError::CustomerEncryption)?;
    let mut resource = acl::Rendered {
        value: json::object_resource_keyed(
            &record,
            ctx.endpoints.api_base_url(),
            params.projection,
            key,
        )?,
        subjects: acl::AclSubjects::Object((&*record).into()),
    };
    if params.projection == crate::acl::Projection::Full {
        acl::add_full_projection(
            ctx.state,
            ctx.caller,
            &mut resource,
            ctx.endpoints.api_base_url(),
        )
        .await?;
    }
    let query = if not_modified_by(&requested, &record) {
        QueryPrecondition::NotModified
    } else {
        QueryPrecondition::Unmatched
    };
    Ok(boxed(read_metadata_response(
        request.headers(),
        &crate::etag::object_etag(&record),
        resource.value,
        fields,
        query,
        ValidatedRead::Object,
    )?))
}

/// Whether the query's `ifGenerationNotMatch` or `ifMetagenerationNotMatch` names `record`, so
/// a read answers `304 Not Modified`.
fn not_modified_by(conditions: &ObjectConditions, record: &ObjectRecord) -> bool {
    conditions.if_generation_not_match == Some(record.generation.get())
        || conditions.if_metageneration_not_match == Some(record.metageneration.get())
}
