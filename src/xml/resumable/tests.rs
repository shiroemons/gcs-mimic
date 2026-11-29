use super::completed;
use serde_json::{Value, json};

/// The stored resource of a completed upload, as the resumable engine keeps it.
fn resource() -> Value {
    json!({
        "generation": "7",
        "metageneration": "1",
        "size": "4",
        "md5Hash": "CY9rzUYh03PK3k6DJie09g==",
        "crc32c": "o3tjJA==",
        "etag": "CAc=",
    })
}

/// The fingerprint of a 32-byte key, as the stored resource spells it.
const KEY_SHA256: &str = "dae1VSGSAtsk8NzeNi66Se2kxtLh+CrGBj8KsMgyjRY=";

#[test]
fn a_completion_names_the_customer_key_that_encrypts_the_object() {
    let mut encrypted = resource();
    encrypted["customerEncryption"] = json!({
        "encryptionAlgorithm": "AES256",
        "keySha256": KEY_SHA256,
    });
    let response = completed(&encrypted).unwrap();
    let headers = response.headers();
    assert_eq!(headers["x-goog-encryption-algorithm"], "AES256");
    assert_eq!(headers["x-goog-encryption-key-sha256"], KEY_SHA256);
    // An encrypted object's ETag is its revision, not the MD5 of its plaintext.
    assert_eq!(headers["etag"], "\"CAc=\"");

    let plain = completed(&resource()).unwrap();
    assert!(!plain.headers().contains_key("x-goog-encryption-algorithm"));
    assert!(!plain.headers().contains_key("x-goog-encryption-key-sha256"));
    assert_eq!(
        plain.headers()["etag"],
        "\"098f6bcd4621d373cade4e832627b4f6\""
    );
}

/// A JSON initiation's response options shape only the JSON session URI's answers. A request on
/// the XML session URI answers from the stored resource, as the owner decided on 2026-11-29, so
/// `fields=name` and `projection=full` leave in place the fields its headers report, both on the
/// request that completes the session and on a later status request.
#[tokio::test]
async fn the_xml_session_uri_answers_without_the_json_response_options() {
    use crate::{
        auth::Auth,
        bucket::{BucketAccess, BucketRecord},
        config::{Config, RequestEndpoints},
        object::ObjectKey,
        service::{
            activity::ObjectActivity, body::RequestBody, context::ObjectCtx, resumable,
            state::State,
        },
        storage::{Catalog, ResumableOptions},
        test_support::TestDir,
    };
    use http_body_util::Full;
    let dir = TestDir::new();
    let catalog = Catalog::open(&dir.0).await.unwrap();
    let now = std::time::SystemTime::now();
    catalog
        .insert_bucket(BucketRecord::for_test("bucket", "project", now))
        .await
        .unwrap();
    let state = State::for_test(catalog.clone(), Auth::permissive());
    let config = Config::default();
    let endpoints = RequestEndpoints::explicit("http://localhost");
    let (activity, _) = tokio::sync::watch::channel(ObjectActivity::default());
    let ctx = ObjectCtx {
        uri: &crate::percent::EMPTY_REQUEST_URI,
        state: &state,
        config: &config,
        endpoints: &endpoints,
        activity: &activity,
        caller: None,
        deadline: config.object_request_timeout().deadline(),
    };
    let mut options = ResumableOptions::new(BucketAccess::Permissive);
    options.projection = crate::acl::Projection::Full;
    options.response_fields = Some("name".into());
    let key = ObjectKey::from_parts_unchecked("bucket", "object");
    let id = resumable::create_session(ctx, key, options, None)
        .await
        .unwrap();
    let mut first = None;
    for (range, body) in [(None, b"data".as_slice()), (Some("bytes */*"), b"")] {
        let mut request = hyper::Request::builder()
            .method("PUT")
            .uri(format!("/bucket/object?upload_id={id}"))
            .header("content-length", body.len());
        if let Some(range) = range {
            request = request.header("content-range", range);
        }
        let request = request
            .body(RequestBody::Buffered(Full::new(bytes::Bytes::from_static(
                body,
            ))))
            .unwrap();
        let object = crate::xml::select_object(request.uri(), request.headers(), &config)
            .unwrap()
            .unwrap();
        let response = super::session(request, &object, ctx).await.unwrap();
        assert_eq!(response.status(), hyper::StatusCode::OK, "{range:?}");
        let headers = response.headers();
        assert_eq!(headers["x-goog-stored-content-length"], "4", "{range:?}");
        assert_eq!(headers["x-goog-metageneration"], "1", "{range:?}");
        let hash = headers["x-goog-hash"].to_str().unwrap();
        assert!(hash.starts_with("crc32c="), "{hash}");
        assert!(hash.ends_with(",md5=jXd/OF09/siBXSD3SWAm3A=="), "{hash}");
        // The status request reports the object the completing request created.
        let reported = (
            headers["x-goog-generation"].clone(),
            headers["etag"].clone(),
        );
        assert_eq!(*first.get_or_insert_with(|| reported.clone()), reported);
    }
    catalog.close().await.unwrap();
}

/// A stored key whose fingerprint is missing or is not a SHA-256 digest cannot be named, so the
/// completion is refused rather than sent without the key headers.
#[test]
fn a_completion_whose_stored_key_has_no_valid_fingerprint_is_unavailable() {
    for encryption in [
        json!({"encryptionAlgorithm": "AES256"}),
        json!({"encryptionAlgorithm": "AES256", "keySha256": "CY9rzUYh03PK3k6DJie09g=="}),
    ] {
        let mut encrypted = resource();
        encrypted["customerEncryption"] = encryption;
        let error = completed(&encrypted).unwrap_err();
        assert_eq!(error.status(), hyper::StatusCode::SERVICE_UNAVAILABLE);
    }
}
