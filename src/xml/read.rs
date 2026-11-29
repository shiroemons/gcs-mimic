//! XML API object GET, HEAD and DELETE.

use crate::service::body::RequestBody as Incoming;
use crate::{
    auth,
    bucket::BucketAccess,
    csek::{CsekError, CustomerKey, StoredHashes},
    object::{ObjectConditions, ObjectError, ObjectRecord, ObjectTarget},
    service::{
        body::{ResponseBody, boxed, empty_response},
        context::ObjectCtx,
        gzip,
        media::{self, body_read_ahead, insert_content_range},
        object_body::object_body,
    },
    storage::ObjectReader,
    xml,
};
use hyper::{HeaderMap, Method, Request, Response, StatusCode, header::HeaderValue};
use std::sync::Arc;

pub(crate) async fn respond(
    mut request: Request<Incoming>,
    operation: xml::ReadRequest,
    ctx: ObjectCtx<'_>,
) -> Result<Response<ResponseBody>, xml::Error> {
    if operation.target.name.is_empty() {
        return xml::list::respond(request, operation, ctx).await;
    }
    let delete = request.method() == Method::DELETE;
    let permission = if delete {
        auth::OBJECTS_DELETE
    } else {
        auth::OBJECTS_GET
    };
    let access = ctx
        .authorize(permission, operation.target.bucket.as_str())
        .await
        .map_err(|error| xml::Error::from(error).for_caller(ctx.caller))?;
    let conditions = xml::headers(
        request.headers(),
        if delete {
            xml::HeaderPolicy::Strict
        } else {
            xml::HeaderPolicy::Read
        },
    )?;
    if delete
        && let Some(name) =
            crate::csek::has_headers(request.headers(), crate::csek::DESTINATION_PREFIX)
    {
        return Err(xml::Error::unsupported(&name));
    }
    let key = crate::csek::request_key(request.headers())?;
    // Reads and DELETE have no payload; consume framing before any mutation or response.
    xml::empty_body(request.body_mut()).await?;
    if delete {
        ctx.await_catalog(ctx.state.catalog.delete_object(
            operation.target.into_signed_target(),
            conditions,
            &access,
        ))
        .await
        .map_err(|error| xml::Error::from(error).for_caller(ctx.caller))?;
        return Ok(boxed(empty_response(StatusCode::NO_CONTENT)));
    }
    read(&request, operation, conditions, ctx, &access, key).await
}

fn conditional_read(
    request: &HeaderMap,
    record: &ObjectRecord,
    headers: &mut HeaderMap,
) -> Result<Option<Response<ResponseBody>>, xml::Error> {
    use crate::http_conditions::{ReadCondition, Validators, evaluate_read};
    // The media headers already carry the XML tag.
    let stored = headers.get(hyper::header::ETAG).cloned();
    let etag = match stored.as_ref().and_then(|value| value.to_str().ok()) {
        Some(etag) => std::borrow::Cow::Borrowed(etag),
        None => std::borrow::Cow::Owned(xml::object_etag(record)),
    };
    let validators = Validators {
        etag: &etag,
        last_modified: record.updated,
    };
    match evaluate_read(request, &validators) {
        Ok(ReadCondition::Proceed) => Ok(None),
        Ok(ReadCondition::NotModified) => {
            if varies_on_accept_encoding(record) {
                gzip::insert_negotiated_vary(headers);
            }
            Ok(Some(boxed(xml::not_modified(headers))))
        }
        Ok(ReadCondition::PreconditionFailed) => Err(xml::Error::precondition_failed()),
        Err(_) => Err(xml::Error::invalid(
            "Invalid entity tag in a conditional header.",
        )),
    }
}

async fn read(
    request: &Request<Incoming>,
    operation: xml::ReadRequest,
    conditions: ObjectConditions,
    ctx: ObjectCtx<'_>,
    access: &BucketAccess,
    key: Option<CustomerKey>,
) -> Result<Response<ResponseBody>, xml::Error> {
    let xml::ReadRequest {
        target,
        response_overrides,
    } = operation;
    let Selected {
        record,
        publicly_readable,
        mut payload,
    } = select(
        request,
        target.into_signed_target(),
        conditions,
        ctx,
        access,
        key,
    )
    .await?;
    let head = matches!(payload, Payload::Head);
    let scope = if publicly_readable {
        xml::CacheScope::Public
    } else {
        xml::CacheScope::Private
    };
    let mut headers = xml::media_headers(&record, scope)?;
    xml::extension_headers::spell_read_metadata(
        &mut headers,
        auth::signature::ExtensionDialect::of(request.uri().query(), request.headers()),
    )?;
    // A private object is sent with `Expires` set to the response time, even when the object
    // carries its own `Cache-Control` (recorded with `no-cache`).
    if scope == xml::CacheScope::Private
        && let Some(value) = crate::time_format::http_date_value(ctx.state.clock.now())
    {
        headers.insert("expires", value);
    }
    crate::csek::insert_response_headers(&record, &mut headers);
    if let Some(response) = conditional_read(request.headers(), &record, &mut headers)? {
        return Ok(response);
    }
    if varies_on_accept_encoding(&record) {
        // The XML API varies every representation of a stored-gzip object, gunzipped or not,
        // and a compressed HEAD states no length (observed 2026-10-31).
        gzip::insert_negotiated_vary(&mut headers);
        if head {
            headers.remove("content-length");
        }
    }
    if let media::Transcoding::Gunzipped(reason) =
        media::object_media_transcoding(request.headers(), &record)?
    {
        let representation = Gunzipped {
            headers,
            overrides: response_overrides,
            reason,
        };
        return gunzipped(ctx, &record, payload, representation).await;
    }
    headers.extend(response_overrides);
    let requested = request
        .headers()
        .get("range")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    // Cloud Storage rejects a multi-range request with 400 instead of serving the first range.
    let requested_range = media::range_request(request.headers());
    if let media::RangeRequest::Multiple(requested) = requested_range {
        return Ok(range_error(
            request,
            headers,
            xml::Error::multiple_ranges(requested),
            ctx.state.clock.now(),
        ));
    }
    let range = match requested_range.resolve(record.size) {
        Ok(range) => range,
        Err(media::UnsatisfiableRange) => {
            return Ok(range_error(
                request,
                headers,
                xml::Error::unsatisfiable_range(requested),
                ctx.state.clock.now(),
            ));
        }
    };
    if let Some((offset, length)) = range {
        if let Payload::Data(reader) = &mut payload {
            reader
                .set_range(offset, length)
                .map_err(|_| xml::Error::service_unavailable("Cannot seek object data"))?;
        }
        // A compressed stored-gzip HEAD states no length, with or without a Range.
        if !(head && media::object_media_negotiable(&record)) {
            headers.insert("content-length", length.into());
        }
        insert_content_range(&mut headers, offset, length, record.size);
    }
    let mut response = match payload {
        Payload::Head => boxed(empty_response(StatusCode::OK)),
        Payload::Data(reader) => Response::new(object_body(reader, ctx.activity)),
    };
    if range.is_some() {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    *response.headers_mut() = headers;
    Ok(response)
}

/// What a read sends after its headers. A HEAD answers from the object's metadata, as the JSON
/// metadata GET does, so it never opens the object's data and answers while that is unreadable.
enum Payload {
    Head,
    Data(ObjectReader),
}

/// The generation a read selected, whether an anonymous caller could read it, which decides the
/// caching headers, and what follows the headers.
struct Selected {
    record: Arc<ObjectRecord>,
    publicly_readable: bool,
    payload: Payload,
}

async fn select(
    request: &Request<Incoming>,
    target: ObjectTarget,
    conditions: ObjectConditions,
    ctx: ObjectCtx<'_>,
    access: &BucketAccess,
    key: Option<CustomerKey>,
) -> Result<Selected, xml::Error> {
    let catalog = &ctx.state.catalog;
    if request.method() == Method::HEAD {
        let metadata = catalog
            .object_metadata_keyed(target, conditions, access, key)
            .await
            .and_then(|metadata| match metadata.hashes {
                StoredHashes::Revealed => Ok(metadata),
                // Unlike the JSON API, which serves this metadata without the key, the XML API
                // refuses a keyless HEAD of an encrypted object as it refuses the GET (case
                // xml-gaps-objects).
                StoredHashes::Withheld => Err(ObjectError::CustomerEncryption(
                    CsekError::ResourceIsEncrypted,
                )),
            })
            .map_err(|error| xml::Error::from(error).for_caller(ctx.caller))?;
        return Ok(Selected {
            record: Arc::new(metadata.record),
            publicly_readable: metadata.publicly_readable,
            payload: Payload::Head,
        });
    }
    let (record, reader) = catalog
        .open_object_keyed(target, conditions, access, key, body_read_ahead(request))
        .await
        .map_err(|error| xml::Error::from(error).for_caller(ctx.caller))?;
    Ok(Selected {
        record,
        publicly_readable: reader.publicly_readable,
        payload: Payload::Data(reader),
    })
}

/// A gunzipped read ignores Range and sends the whole expanded object with 200, unless the
/// stored bytes are not gzip, which fails before any header is sent. The response-header
/// overrides apply only to the successful representation.
async fn gunzipped(
    ctx: ObjectCtx<'_>,
    record: &ObjectRecord,
    mut payload: Payload,
    representation: Gunzipped,
) -> Result<Response<ResponseBody>, xml::Error> {
    let Gunzipped {
        mut headers,
        overrides,
        reason,
    } = representation;
    if let Payload::Data(reader) = &mut payload
        && gzip::is_plain(reader, record.size).await?
    {
        // The rejection is private whatever the object's own Cache-Control says.
        let mut response = gzip::plain_body_rejection(headers);
        let rejection = response.headers_mut();
        rejection.insert(
            "cache-control",
            HeaderValue::from_static(xml::PRIVATE_CACHE_CONTROL),
        );
        if let Some(value) = crate::time_format::http_date_value(ctx.state.clock.now()) {
            rejection.insert("expires", value);
        }
        return Ok(response);
    }
    match reason {
        media::Gunzip::NotAccepted => gzip::insert_transcoded_headers(&mut headers),
        // Only the JSON API was recorded for this form; the XML read assumes the same headers.
        media::Gunzip::DespiteAccept => gzip::insert_gunzipped_despite_accept_headers(&mut headers),
    }
    headers.extend(overrides);
    Ok(match payload {
        Payload::Head => {
            let mut response = boxed(empty_response(StatusCode::OK));
            *response.headers_mut() = headers;
            response
        }
        Payload::Data(reader) => gzip::expanded_response(ctx, record, reader, headers),
    })
}

/// The headers a gunzipped XML read starts from, the response-header overrides that apply only
/// to a successful representation, and why the object is gunzipped.
struct Gunzipped {
    headers: HeaderMap,
    overrides: HeaderMap,
    reason: media::Gunzip,
}

/// The XML API varies a stored-gzip object on `Accept-Encoding`, except a doubly compressed
/// one, which every client receives gunzipped (recorded 2026-11-13 without `Accept-Encoding`).
fn varies_on_accept_encoding(record: &ObjectRecord) -> bool {
    media::object_media_negotiable(record) && !media::object_double_compressed(record)
}

/// A refused Range keeps the object's validators, generation, hashes and `accept-ranges`, with
/// the error document in place of the representation headers, and no `content-range`
/// (observed 2026-10-31 for an unsatisfiable and for a multiple range).
fn range_error(
    request: &Request<Incoming>,
    mut headers: HeaderMap,
    error: xml::Error,
    now: std::time::SystemTime,
) -> Response<ResponseBody> {
    let error = error.response(xml::ErrorBody::for_method(request.method()));
    for name in [
        "content-range",
        "content-encoding",
        "content-language",
        "content-disposition",
    ] {
        headers.remove(name);
    }
    let (parts, body) = error.into_parts();
    // The error is private whatever the object's own Cache-Control says: a public object's
    // refusal must not stay in a shared cache.
    for name in ["content-type", "content-length", "cache-control"] {
        if let Some(value) = parts.headers.get(name) {
            headers.insert(name, value.clone());
        }
    }
    headers.remove("expires");
    if let Some(value) = crate::time_format::http_date_value(now) {
        headers.insert("expires", value);
    }
    let mut response = boxed(Response::new(body));
    *response.status_mut() = parts.status;
    *response.headers_mut() = headers;
    response
}
