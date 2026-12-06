//! XML resumable uploads: `POST Object` with `x-goog-resumable: start`, directly or through a
//! signed URL, and the session URI it returns. Sessions, transfers and completion are the
//! shared resumable engine; this adapter only parses XML requests and renders XML responses.

use super::{
    Error, ErrorBody, ErrorDocument, HeaderKind, ObjectPath, Validators, XmlCode,
    accepted_parameter, put,
};
use crate::object::{ObjectError, ObjectKey};
use crate::service::body::RequestBody as Incoming;
use crate::{
    auth,
    bucket::name::BucketKey,
    cause::BackendCause,
    http_header::utf8_value,
    input::InputError,
    service::{
        ServiceError,
        body::{ResponseBody, boxed, empty_response},
        context::ObjectCtx,
        resumable::{self, RecordRefusal, SessionTarget, SessionUri, Transfer},
    },
    storage::{ResumableError, ResumableOptions, SessionRefusal},
};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Uri,
    header::{HeaderValue, LOCATION},
};
use serde::Deserialize;

/// The two XML resumable operations on an object path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// `POST /BUCKET/OBJECT` with `x-goog-resumable`, authenticated like any XML request.
    Start,
    /// A request to the session URI, `/BUCKET/OBJECT?upload_id=...`, which is its own
    /// capability and carries no credentials.
    Session,
}

pub(crate) fn route(method: &Method, uri: &Uri, headers: &HeaderMap) -> Option<Route> {
    if uri.query().is_some_and(|query| {
        query
            .split('&')
            .any(|pair| pair.split('=').next() == Some("upload_id"))
    }) {
        Some(Route::Session)
    } else if *method == Method::POST && headers.contains_key("x-goog-resumable") {
        Some(Route::Start)
    } else {
        None
    }
}

/// The bucket and decoded object name of an XML resumable request.
fn target<'a>(
    object: &'a ObjectPath,
    ctx: ObjectCtx<'_>,
) -> Result<(BucketKey<&'a str>, String), Error> {
    let bucket = BucketKey::for_profile(object.bucket.as_str(), ctx.config.compat_profile())?;
    let name = crate::percent::decode(object.name(), crate::percent::Decoding::Path)?;
    crate::object::name::validate(&name)?;
    Ok((bucket, name))
}

/// The `x-goog-*` headers besides the common object headers that an initiation reads.
const RESUMABLE_GOOG_HEADERS: &[&str] = &[
    "x-goog-resumable",
    "x-goog-storage-class",
    super::canned_acl::HEADER,
];

/// Rejects initiation headers outside the supported subset instead of ignoring their effect.
/// Whole-object checksums are not documented for initiation, so they stay unsupported here.
pub(super) fn reject_unsupported_headers(
    headers: &HeaderMap,
    signing: put::Signing,
) -> Result<(), Error> {
    for key in headers.keys() {
        let name = key.as_str();
        let unsupported = match HeaderKind::of(name) {
            HeaderKind::CustomMetadata | HeaderKind::CommonObject => false,
            HeaderKind::Signing => !signing.accepts_signing_headers(),
            HeaderKind::DecodedLength | HeaderKind::Amz | HeaderKind::HttpPrecondition => true,
            HeaderKind::Goog => !RESUMABLE_GOOG_HEADERS.contains(&name),
            HeaderKind::Other => {
                matches!(name, "content-md5" | "content-range" | "range" | "trailer")
            }
        };
        if unsupported {
            return Err(Error::unsupported(name));
        }
    }
    Ok(())
}

/// Builds the session options from the initiation headers, which carry the object metadata
/// and preconditions the XML API accepts on `POST Object`.
fn options(
    headers: &HeaderMap,
    signing: put::Signing,
    access: crate::bucket::BucketAccess,
) -> Result<ResumableOptions, Error> {
    reject_unsupported_headers(headers, signing)?;
    if !matches!(
        auth::signature::Resumable::of(headers),
        Ok(auth::signature::Resumable::Start)
    ) {
        return Err(Error::invalid("x-goog-resumable must be start."));
    }
    let conditions = put::conditions(headers)?;
    let (content_type, expected) = put::content_type_and_hashes(headers)?;
    let mut options = ResumableOptions::new(access);
    options.content_type = content_type;
    options.expected = expected;
    options.conditions = conditions;
    options.metadata = put::metadata(headers)?;
    options.origin = put::single(headers, "origin")?.map(str::to_owned);
    Ok(options)
}

pub(crate) async fn start(
    request: Request<Incoming>,
    object: &ObjectPath,
    ctx: ObjectCtx<'_>,
) -> Result<Response<ResponseBody>, Error> {
    let caller = ctx.caller;
    let (bucket, name) = target(object, ctx)?;
    // Signing parameters authenticate the request; any other query selects another operation.
    let query =
        auth::signature::xml_query(request.uri().query().unwrap_or_default(), request.headers())?;
    if let Some(key) = query.keys().find(|key| !accepted_parameter(key)) {
        return Err(Error::unsupported(key));
    }
    let access = ctx
        .authorize(auth::OBJECTS_CREATE, bucket.as_str())
        .await
        .map_err(|error| Error::from(error).for_caller(caller))?;
    let options = options(request.headers(), put::Signing::of(&request), access)?;
    super::canned_acl::check(
        options.metadata.acl.predefined(),
        bucket.as_str(),
        &options.access,
        ctx,
    )
    .await?;
    crate::bounded_body::read_body(request.into_body(), 0)
        .await
        .map_err(|_| Error::invalid("Resumable upload initiation carries no body."))?;
    let key = ObjectKey::from_bucket(bucket, &name);
    let id = resumable::create_session(ctx, key, options, None)
        .await
        .map_err(|error| Error::from(error).for_caller(caller))?;
    // The raw path keeps the client's object-name encoding; the session URI is path-style on
    // the advertised endpoint, which serves every bucket.
    let location = format!(
        "{}/{}/{}?upload_id={id}",
        ctx.endpoints.api_base_url(),
        object.bucket,
        object.name()
    );
    let location =
        utf8_value(&location).map_err(|_| Error::invalid("Invalid session endpoint."))?;
    let mut response = empty_response(StatusCode::CREATED);
    let headers = response.headers_mut();
    headers.insert(LOCATION, location);
    headers.insert("cache-control", HeaderValue::from_static("no-store"));
    headers.insert("content-length", HeaderValue::from_static("0"));
    Ok(boxed(response))
}

/// Serves the session URI. Google answers a cancelled XML session with 204, both to the
/// cancellation and to every later request. A session that a refused final request ended
/// repeats that refusal to every later PUT, as the owner decided on 2026-11-29, and a DELETE of
/// it answers 204.
pub(crate) async fn session(
    request: Request<Incoming>,
    object: &ObjectPath,
    ctx: ObjectCtx<'_>,
) -> Result<Response<ResponseBody>, Error> {
    let (bucket, name) = target(object, ctx)?;
    let mut query = crate::percent::parse_query(request.uri().query().unwrap_or_default())?;
    let id = query
        .remove("upload_id")
        .ok_or_else(|| Error::invalid("Missing upload_id."))?;
    if let Some(key) = query.keys().next() {
        return Err(Error::unsupported(key));
    }
    let target = SessionTarget {
        bucket: bucket.into_inner(),
        id: &id,
        uri: SessionUri::Xml { name: &name },
    };
    match *request.method() {
        Method::PUT => match resumable::transfer(request, target, ctx).await {
            Ok(Transfer::Incomplete(response)) => Ok(response),
            Ok(Transfer::Complete(value)) => completed(&value),
            Err(error) => match kept_refusal(error) {
                Ok(refusal) => repeat(refusal),
                Err(error) => ended(error.into()),
            },
        },
        Method::DELETE => match cancel(request, target, ctx).await.map_err(Error::from) {
            Ok(()) => Ok(no_content()),
            Err(error) if error.status() == StatusCode::GONE => Ok(no_content()),
            Err(error) => ended(error),
        },
        _ => Err(Error::unsupported(
            "resumable session method; use PUT or DELETE on the session URI",
        )),
    }
}

/// The refusal that the session keeps, when the engine answered a PUT with one.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "every other error, including one a later variant adds, is a refusal of this request, which `ended` answers"
)]
fn kept_refusal(error: ServiceError) -> Result<SessionRefusal, ServiceError> {
    match error {
        ServiceError::Resumable(error) => match *error {
            ResumableError::Refused(refusal) => Ok(refusal),
            error => Err(error.into()),
        },
        error => Err(error),
    }
}

/// The answer to a request on the session URI that the shared engine refused: a cancelled
/// session answers 204, and one the URI does not know answers `NoSuchUpload`.
fn ended(error: Error) -> Result<Response<ResponseBody>, Error> {
    if error.code == XmlCode::CancelledUpload {
        return Ok(no_content());
    }
    Err(missing_upload(error))
}

fn missing_upload(error: Error) -> Error {
    if error.status() == StatusCode::NOT_FOUND {
        Error::new(
            XmlCode::NoSuchUpload,
            "The upload session does not exist or has expired.",
        )
    } else {
        error
    }
}

/// The parts of a refusal that the XML session URI keeps in [`SessionRefusal`]. The field names
/// are the stored form, which [`SessionRefusal::from`] writes and `Deserialize` reads.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordedRefusal {
    status: RefusalStatus,
    code: String,
    message: String,
    details: Option<String>,
}

impl From<RecordedRefusal> for SessionRefusal {
    fn from(refusal: RecordedRefusal) -> Self {
        let RecordedRefusal {
            status,
            code,
            message,
            details,
        } = refusal;
        let mut answer = serde_json::Map::new();
        answer.insert("status".into(), status.0.as_u16().into());
        answer.insert("code".into(), code.into());
        answer.insert("message".into(), message.into());
        if let Some(details) = details {
            answer.insert("details".into(), details.into());
        }
        answer.into()
    }
}

/// The status of a refusal: any but an informational or a success one, since an ended session
/// never answers with those. A not-modified answer to the final request's precondition is a
/// refusal like the others.
#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "u16")]
struct RefusalStatus(StatusCode);

impl TryFrom<u16> for RefusalStatus {
    type Error = NoRefusalStatus;

    fn try_from(status: u16) -> Result<Self, Self::Error> {
        // An invalid code is named by the error that refuses it.
        StatusCode::from_u16(status)
            .ok()
            .filter(|status| !status.is_informational() && !status.is_success())
            .map(Self)
            .ok_or(NoRefusalStatus(status))
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0} is no status of a refused request")]
struct NoRefusalStatus(u16);

/// A refused final request ends its session with the answer it received, which every later PUT
/// repeats, as the owner decided on 2026-11-29. The answer is the one [`session`] would send for
/// the refusal; a refused permission is logged here, once, as the answer that names it is made.
impl RecordRefusal for SessionRefusal {
    fn record(error: ServiceError) -> Self {
        let error = missing_upload(Error::from(error));
        if let Some(denied) = &error.denied {
            denied.log();
        }
        RecordedRefusal {
            status: RefusalStatus(error.status()),
            code: error.code.as_str().into(),
            message: error.message,
            details: error.details,
        }
        .into()
    }
}

/// Repeats the answer that refused the request which ended the session. A kept refusal that
/// does not decode is corrupt stored data, which the operator restores.
fn repeat(refusal: SessionRefusal) -> Result<Response<ResponseBody>, Error> {
    let RecordedRefusal {
        status,
        code,
        message,
        details,
    } = serde_json::from_value(refusal.into_value()).map_err(|error| {
        Error::from(ObjectError::Corrupt(BackendCause::with_source(
            "stored session refusal does not decode",
            error,
        )))
    })?;
    let document = ErrorDocument {
        status: status.0,
        code: &code,
        message: &message,
        details: details.as_deref(),
    };
    Ok(boxed(document.response(ErrorBody::Include)))
}

async fn cancel(
    request: Request<Incoming>,
    target: SessionTarget<'_>,
    ctx: ObjectCtx<'_>,
) -> Result<(), ServiceError> {
    let catalog = &ctx.state.catalog;
    crate::bounded_body::read_body(request.into_body(), 0)
        .await
        .map_err(|_| InputError::parameter("Cancellation requires an empty body"))?;
    ctx.await_catalog(catalog.resumable_session_at(target.id, target.bucket, target.uri.object()))
        .await?;
    ctx.await_session_writer(catalog.cancel_resumable_session(target.id, target.bucket))
        .await?;
    Ok(())
}

fn no_content() -> Response<ResponseBody> {
    let mut response = empty_response(StatusCode::NO_CONTENT);
    response
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    boxed(response)
}

/// Renders the final XML response from the stored JSON object resource, which every protocol
/// replays from: XML reports the stored object through headers and returns no body.
fn completed(value: &serde_json::Value) -> Result<Response<ResponseBody>, Error> {
    let text = |field: &str| value.get(field).and_then(serde_json::Value::as_str);
    let unavailable = || {
        Error::new(
            XmlCode::ServiceUnavailable,
            "The completed upload has no stored object response.",
        )
    };
    let (generation, metageneration, size, crc32c, etag) = (
        text("generation").ok_or_else(unavailable)?,
        text("metageneration").ok_or_else(unavailable)?,
        text("size").ok_or_else(unavailable)?,
        text("crc32c").ok_or_else(unavailable)?,
        text("etag").ok_or_else(unavailable)?,
    );
    let md5 = text("md5Hash");
    let etag = Validators::for_completion(md5, value)?.etag(|| etag);
    // Unlike other XML responses, the completion keeps one combined field. The XML header
    // reference documents both spellings as equivalent, the pinned SDKs that read XML hashes
    // accept both, and none of those that complete an XML upload reads this response's hashes
    // (checked 2026-11-29), so nothing settles a change.
    let hash = md5.map_or_else(
        || format!("crc32c={crc32c}"),
        |md5| format!("crc32c={crc32c},md5={md5}"),
    );
    let mut response = empty_response(StatusCode::OK);
    let headers = response.headers_mut();
    for (name, value) in [
        ("etag", etag.as_str()),
        ("x-goog-generation", generation),
        ("x-goog-metageneration", metageneration),
        ("x-goog-hash", hash.as_str()),
        ("x-goog-stored-content-length", size),
        (
            "x-goog-stored-content-encoding",
            text("contentEncoding").unwrap_or("identity"),
        ),
        ("cache-control", "no-store"),
    ] {
        headers.insert(
            name,
            HeaderValue::from_str(value).map_err(|_| unavailable())?,
        );
    }
    // The XML API names the customer-supplied key on its responses for an object that key
    // encrypts (documented in the customer-supplied encryption keys guide), as XML GET and PUT
    // already do. Only a session that a JSON initiation opened can carry a key here.
    if let Some(encryption) = value.get("customerEncryption") {
        let sha256 = encryption
            .get("keySha256")
            .and_then(serde_json::Value::as_str)
            .and_then(|text| crate::hashing::decode_hash::<32>(text).ok())
            .ok_or_else(|| {
                Error::new(
                    XmlCode::ServiceUnavailable,
                    "The completed upload has no valid stored key fingerprint.",
                )
            })?;
        crate::csek::insert_key_headers(&sha256, headers);
    }
    Ok(boxed(response))
}

#[cfg(test)]
mod tests;
