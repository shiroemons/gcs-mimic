//! Representation headers of an object media download, shared by the JSON and XML adapters.

use super::{ObjectRecord, content_type};
use crate::base64::encode as base64;
use hyper::{
    HeaderMap,
    header::{
        CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_ENCODING, CONTENT_LANGUAGE, CONTENT_LENGTH,
        CONTENT_TYPE, ETAG, HeaderName, HeaderValue,
    },
};

#[derive(Debug, thiserror::Error)]
#[error("{}", Self::MESSAGE)]
pub(crate) struct StoredHeaderError(#[from] hyper::header::InvalidHeaderValue);

impl StoredHeaderError {
    pub(crate) const MESSAGE: &'static str = "Invalid stored object response header";
}

/// The `Cache-Control` Cloud Storage sends with JSON API errors and media downloads.
pub(crate) const NO_STORE_CACHE_CONTROL: &str = "no-cache, no-store, max-age=0, must-revalidate";

/// Wire prefix for custom metadata on uploads and XML media responses.
pub(crate) const CUSTOM_METADATA_PREFIX: &str = "x-goog-meta-";

const X_GOOG_GENERATION: HeaderName = HeaderName::from_static("x-goog-generation");
const X_GOOG_METAGENERATION: HeaderName = HeaderName::from_static("x-goog-metageneration");
const X_GOOG_HASH: HeaderName = HeaderName::from_static("x-goog-hash");
const X_GOOG_STORED_CONTENT_LENGTH: HeaderName =
    HeaderName::from_static("x-goog-stored-content-length");
const X_GOOG_STORED_CONTENT_ENCODING: HeaderName =
    HeaderName::from_static("x-goog-stored-content-encoding");

/// Representation headers for an untranscoded media download, deriving the entity tag itself.
#[cfg(test)]
pub(crate) fn object_media_headers(object: &ObjectRecord) -> Result<HeaderMap, StoredHeaderError> {
    object_media_headers_with_etag(object, &crate::etag::object_etag(object))
}

/// Representation headers carrying an entity tag the caller already computed, so a response
/// that also needs the tag for a conditional read derives it once.
pub(crate) fn object_media_headers_with_etag(
    object: &ObjectRecord,
    etag: &str,
) -> Result<HeaderMap, StoredHeaderError> {
    let mut headers = HeaderMap::with_capacity(12);
    // The transport substitutes stored/default cache metadata only for an allUsers read grant.
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static(NO_STORE_CACHE_CONTROL),
    );
    let content_type = if object.content_type.is_empty() {
        content_type::DEFAULT
    } else {
        &object.content_type
    };
    headers.insert(CONTENT_TYPE, HeaderValue::from_str(content_type)?);
    headers.insert(CONTENT_LENGTH, HeaderValue::from(object.size));
    headers.insert(
        X_GOOG_GENERATION,
        HeaderValue::from(object.generation.get()),
    );
    headers.insert(
        X_GOOG_METAGENERATION,
        HeaderValue::from(object.metageneration.get()),
    );
    headers.insert(X_GOOG_HASH, hash_header(object)?);
    headers.insert(X_GOOG_STORED_CONTENT_LENGTH, HeaderValue::from(object.size));
    headers.insert(
        X_GOOG_STORED_CONTENT_ENCODING,
        HeaderValue::from_str(object.content_encoding.as_deref().unwrap_or("identity"))?,
    );
    headers.insert(ETAG, HeaderValue::from_str(etag)?);
    for (key, value) in [
        (CONTENT_ENCODING, &object.content_encoding),
        (CONTENT_DISPOSITION, &object.content_disposition),
        (CONTENT_LANGUAGE, &object.content_language),
    ] {
        if let Some(value) = value {
            headers.insert(key, HeaderValue::from_str(value)?);
        }
    }
    Ok(headers)
}

fn hash_header(object: &ObjectRecord) -> Result<HeaderValue, StoredHeaderError> {
    // "crc32c=" and "md5=" plus two padded base64 values.
    let mut value = String::with_capacity(48);
    value.push_str("crc32c=");
    value.push_str(&base64(&object.crc32c.to_be_bytes()));
    if object.has_md5() {
        value.push_str(",md5=");
        value.push_str(&base64(&object.md5));
    }
    Ok(HeaderValue::try_from(value)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::etag::object_etag;

    #[test]
    fn obj_render_002_media_headers_match_selected_generation_and_hashes() {
        let object = crate::json::tests::object::record();
        let headers = object_media_headers(&object).unwrap();
        for (name, value) in [
            ("content-type", "text/plain; charset=utf-8"),
            ("content-length", "5"),
            ("x-goog-generation", "9007199254740993"),
            ("x-goog-metageneration", "2"),
            (
                "x-goog-hash",
                "crc32c=AQIDBA==,md5=AAAAAAAAAAAAAAAAAAAAAA==",
            ),
            ("x-goog-stored-content-length", "5"),
            ("x-goog-stored-content-encoding", "identity"),
            ("etag", "CIGAgICAgIAQEAI="),
        ] {
            assert_eq!(headers[name], value);
        }
        // Cloud Storage sends no accept-ranges on a JSON media response (observed 2026-10-31).
        assert!(!headers.contains_key("accept-ranges"));
        assert_eq!(
            headers["cache-control"],
            "no-cache, no-store, max-age=0, must-revalidate"
        );
        assert_eq!(headers.len(), 9);
        let mut object = object;
        object.size = u64::MAX;
        assert_eq!(
            object_media_headers(&object).unwrap()["content-length"],
            u64::MAX.to_string()
        );
    }

    #[test]
    fn invalid_stored_media_headers_keep_the_header_error_as_their_source() {
        let mut object = crate::storage::test_fixtures::bare_object_record();
        object.content_type = "text/plain\r\nx-injected: yes".to_owned();
        let error = object_media_headers(&object).unwrap_err();
        let source = std::error::Error::source(&error).expect("stored header error has a source");
        assert!(source.is::<hyper::header::InvalidHeaderValue>());
    }

    #[test]
    fn an_object_without_md5_declares_only_crc32c() {
        let mut object = crate::json::tests::object::record();
        object.md5_availability = crate::object::Md5Availability::Unavailable;
        let headers = object_media_headers(&object).unwrap();
        assert_eq!(headers["x-goog-hash"], "crc32c=AQIDBA==");
        assert!(!object_etag(&object).contains(&base64(&object.md5)));
    }
}
