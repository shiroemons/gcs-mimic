use super::completed;
use crate::{
    auth::Auth,
    bucket::{BucketAccess, BucketRecord},
    config::{Config, RequestEndpoints},
    object::ObjectKey,
    service::{
        activity::ObjectActivity,
        body::{RequestBody, ResponseBody, boxed},
        context::ObjectCtx,
        resumable,
        state::State,
    },
    storage::{
        Catalog, ResumableOptions, SessionRefusal,
        test_fixtures::{PERMISSIVE, live},
    },
    test_support::TestDir,
};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{HeaderMap, Response, StatusCode};
use serde_json::{Value, json};
use std::path::Path;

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

/// A catalog with the context that the router gives a request on the XML session URI.
struct Fixture {
    catalog: Catalog,
    state: State,
    config: Config,
    endpoints: RequestEndpoints,
    activity: tokio::sync::watch::Sender<ObjectActivity>,
}

impl Fixture {
    /// The catalog in `dir`, with the bucket that [`Fixture::create`] made there.
    async fn open(dir: &Path) -> Self {
        let catalog = Catalog::open(dir).await.unwrap();
        Self {
            state: State::for_test(catalog.clone(), Auth::permissive()),
            catalog,
            config: Config::default(),
            endpoints: RequestEndpoints::explicit("http://localhost"),
            activity: tokio::sync::watch::channel(ObjectActivity::default()).0,
        }
    }

    async fn create(dir: &Path) -> Self {
        let fixture = Self::open(dir).await;
        let now = std::time::SystemTime::now();
        fixture
            .catalog
            .insert_bucket(BucketRecord::for_test("bucket", "project", now))
            .await
            .unwrap();
        fixture
    }

    fn ctx(&self) -> ObjectCtx<'_> {
        ObjectCtx {
            uri: &crate::percent::EMPTY_REQUEST_URI,
            state: &self.state,
            config: &self.config,
            endpoints: &self.endpoints,
            activity: &self.activity,
            caller: None,
            deadline: self.config.object_request_timeout().deadline(),
        }
    }

    async fn start(&self, options: ResumableOptions) -> String {
        let key = ObjectKey::from_parts_unchecked("bucket", "object");
        resumable::create_session(self.ctx(), key, options, None)
            .await
            .unwrap()
            .to_string()
    }

    /// One request on the session URI of `id`, answered as the router answers it.
    async fn send(
        &self,
        method: &str,
        id: &str,
        headers: &[(&str, &str)],
        body: &'static [u8],
    ) -> Response<ResponseBody> {
        self.send_at("object", method, id, headers, body).await
    }

    /// One request with the upload ID `id` on the session URI of `object`.
    async fn send_at(
        &self,
        object: &str,
        method: &str,
        id: &str,
        headers: &[(&str, &str)],
        body: &'static [u8],
    ) -> Response<ResponseBody> {
        let mut request = hyper::Request::builder()
            .method(method)
            .uri(format!("/bucket/{object}?upload_id={id}"))
            .header("content-length", body.len());
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request
            .body(RequestBody::Buffered(Full::new(Bytes::from_static(body))))
            .unwrap();
        let object = crate::xml::select_object(request.uri(), request.headers(), &self.config)
            .unwrap()
            .unwrap();
        super::session(request, &object, self.ctx())
            .await
            .unwrap_or_else(|error| boxed(error.response(super::ErrorBody::Include)))
    }

    async fn has_object(&self) -> bool {
        match self
            .catalog
            .open_object(live("bucket", "object"), Default::default(), PERMISSIVE)
            .await
        {
            Ok(_) => true,
            Err(crate::object::ObjectError::ObjectNotFound) => false,
            Err(error) => panic!("{error}"),
        }
    }
}

/// An answer as the client receives it.
async fn wire(response: Response<ResponseBody>) -> (StatusCode, HeaderMap, Bytes) {
    let (parts, body) = response.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    (parts.status, parts.headers, body)
}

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
    let dir = TestDir::new();
    let fixture = Fixture::create(&dir.0).await;
    let mut options = ResumableOptions::new(BucketAccess::Permissive);
    options.projection = crate::acl::Projection::Full;
    options.response_fields = Some("name".into());
    let id = fixture.start(options).await;
    let mut first = None;
    for (range, body) in [(None, b"data".as_slice()), (Some("bytes */*"), b"")] {
        let headers: Vec<_> = range
            .map(|range| ("content-range", range))
            .into_iter()
            .collect();
        let response = fixture.send("PUT", &id, &headers, body).await;
        assert_eq!(response.status(), StatusCode::OK, "{range:?}");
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
    fixture.catalog.close().await.unwrap();
}

/// A refused final request on the XML session URI ends its session, and every later PUT answers
/// with that refusal again, also after a restart, as the owner decided on 2026-11-29; these PUTs
/// used to answer 204, which a client can take for a completed upload. A DELETE of the ended
/// session keeps answering 204 and leaves the refusal in place. Both the final metadata refusal
/// and the refusal of the completion itself (a declared MD5 the bytes do not match) are kept.
#[tokio::test]
async fn a_put_to_an_ended_xml_session_repeats_the_refusal_that_ended_it() {
    for (case, refused) in [
        ("final metadata", "md5=!"),
        ("completion", "md5=jXd/OF09/siBXSD3SWAm3A=="),
    ] {
        let dir = TestDir::new();
        let fixture = Fixture::create(&dir.0).await;
        let id = fixture
            .start(ResumableOptions::new(BucketAccess::Permissive))
            .await;
        let refusal = wire(
            fixture
                .send("PUT", &id, &[("x-goog-hash", refused)], b"x")
                .await,
        )
        .await;
        assert_eq!(refusal.0, StatusCode::BAD_REQUEST, "{case}");
        assert!(refusal.2.starts_with(b"<?xml"), "{case}");
        let retry = fixture.send("PUT", &id, &[], b"x").await;
        assert_eq!(wire(retry).await, refusal, "{case}");
        fixture.catalog.close().await.unwrap();

        let reopened = Fixture::open(&dir.0).await;
        let status = reopened
            .send("PUT", &id, &[("content-range", "bytes */1")], b"")
            .await;
        assert_eq!(wire(status).await, refusal, "{case}");
        let cancel = reopened.send("DELETE", &id, &[], b"").await;
        assert_eq!(cancel.status(), StatusCode::NO_CONTENT, "{case}");
        let retry = reopened.send("PUT", &id, &[], b"x").await;
        assert_eq!(wire(retry).await, refusal, "{case}");
        assert!(!reopened.has_object().await, "{case}");
        reopened.catalog.close().await.unwrap();
    }
}

/// A final request whose not-match precondition names the live object's revision is answered
/// 304, a refusal like the others: it ends the session, and every later PUT answers 304 again
/// rather than as an unreadable refusal. Only a JSON initiation can set a not-match condition.
#[tokio::test]
async fn a_not_modified_final_request_is_repeated_as_not_modified() {
    let dir = TestDir::new();
    let fixture = Fixture::create(&dir.0).await;
    let first = fixture
        .start(ResumableOptions::new(BucketAccess::Permissive))
        .await;
    let created = fixture.send("PUT", &first, &[], b"data").await;
    assert_eq!(created.status(), StatusCode::OK);
    let mut options = ResumableOptions::new(BucketAccess::Permissive);
    options.conditions.if_metageneration_not_match = Some(1);
    let id = fixture.start(options).await;
    let refusal = wire(fixture.send("PUT", &id, &[], b"x").await).await;
    assert_eq!(refusal.0, StatusCode::NOT_MODIFIED);
    let retry = fixture.send("PUT", &id, &[], b"x").await;
    assert_eq!(wire(retry).await, refusal);
    fixture.catalog.close().await.unwrap();

    let reopened = Fixture::open(&dir.0).await;
    let status = reopened
        .send("PUT", &id, &[("content-range", "bytes */1")], b"")
        .await;
    assert_eq!(wire(status).await, refusal);
    reopened.catalog.close().await.unwrap();
}

/// A session URI that names another object than the session's does not know the session,
/// whatever state it is in: it answers 404 `NoSuchUpload` rather than the refusal that ended
/// the session, the 410 of a session ended without one, or the 204 of a cancelled one, and it
/// leaves the session as it was at its own URI.
#[tokio::test]
async fn an_ended_session_is_unknown_at_the_uri_of_another_object() {
    let dir = TestDir::new();
    let fixture = Fixture::create(&dir.0).await;
    let start = || fixture.start(ResumableOptions::new(BucketAccess::Permissive));
    let refused = start().await;
    let refusal = wire(
        fixture
            .send("PUT", &refused, &[("x-goog-hash", "md5=!")], b"x")
            .await,
    )
    .await;
    assert_eq!(refusal.0, StatusCode::BAD_REQUEST);
    let aborted = start().await;
    let lease = fixture
        .catalog
        .lock_resumable_session(&aborted, "bucket")
        .await
        .unwrap();
    fixture
        .catalog
        .invalidate_resumable_session(&lease)
        .await
        .unwrap();
    drop(lease);
    let cancelled = start().await;
    let cancel = fixture.send("DELETE", &cancelled, &[], b"").await;
    assert_eq!(cancel.status(), StatusCode::NO_CONTENT);
    let unknown = "<?xml version='1.0' encoding='UTF-8'?><Error><Code>NoSuchUpload</Code><Message>The upload session does not exist or has expired.</Message></Error>";
    for (case, id) in [
        ("refused", &refused),
        ("aborted", &aborted),
        ("cancelled", &cancelled),
    ] {
        for method in ["PUT", "DELETE"] {
            let (status, _, body) =
                wire(fixture.send_at("other", method, id, &[], b"").await).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{case} {method}");
            assert_eq!(body, unknown, "{case} {method}");
        }
    }
    let retry = fixture.send("PUT", &refused, &[], b"x").await;
    assert_eq!(wire(retry).await, refusal);
    let retry = fixture.send("PUT", &aborted, &[], b"x").await;
    assert_eq!(retry.status(), StatusCode::GONE);
    fixture.catalog.close().await.unwrap();
}

/// A session that ended without a kept refusal (one an earlier release ended, or one the JSON
/// session URI ended) is no longer active: a PUT answers 410 rather than the 204 it used to,
/// and a DELETE answers 204.
#[tokio::test]
async fn a_put_to_a_session_ended_without_a_kept_refusal_answers_gone() {
    let dir = TestDir::new();
    let fixture = Fixture::create(&dir.0).await;
    let id = fixture
        .start(ResumableOptions::new(BucketAccess::Permissive))
        .await;
    let lease = fixture
        .catalog
        .lock_resumable_session(&id, "bucket")
        .await
        .unwrap();
    fixture
        .catalog
        .invalidate_resumable_session(&lease)
        .await
        .unwrap();
    drop(lease);
    let (status, _, body) = wire(fixture.send("PUT", &id, &[], b"x").await).await;
    assert_eq!(status, StatusCode::GONE);
    assert_eq!(
        body,
        "<?xml version='1.0' encoding='UTF-8'?><Error><Code>InvalidArgument</Code><Message>Upload session is no longer active</Message></Error>"
    );
    let cancel = fixture.send("DELETE", &id, &[], b"").await;
    assert_eq!(cancel.status(), StatusCode::NO_CONTENT);
    assert!(!fixture.has_object().await);
    fixture.catalog.close().await.unwrap();
}

/// The kept refusal is repeated as it was recorded; one the adapter cannot read, such as one
/// with an informational or a success status, is corrupt stored data, answered as such rather
/// than with a guessed refusal.
#[tokio::test]
async fn a_kept_refusal_is_repeated_as_recorded_or_refused_when_unreadable() {
    let recorded = json!({
        "status": 412,
        "code": "PreconditionFailed",
        "message": "At least one of the pre-conditions you specified did not hold.",
        "details": "ifGenerationMatch",
    });
    let refusal = |value: &Value| SessionRefusal::from(value.as_object().unwrap().clone());
    let (status, headers, body) = wire(super::repeat(refusal(&recorded)).unwrap()).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(headers["content-type"], "application/xml; charset=UTF-8");
    assert_eq!(headers["content-length"], body.len().to_string());
    assert_eq!(
        body,
        "<?xml version='1.0' encoding='UTF-8'?><Error><Code>PreconditionFailed</Code><Message>At least one of the pre-conditions you specified did not hold.</Message><Details>ifGenerationMatch</Details></Error>"
    );
    for unreadable in [
        json!({"status": 400, "message": "no code"}),
        json!({"status": 1000, "code": "InvalidArgument", "message": "no status"}),
        json!({"status": 100, "code": "InvalidArgument", "message": "informational"}),
        json!({"status": 200, "code": "InvalidArgument", "message": "a success"}),
        json!({"status": "400", "code": "InvalidArgument", "message": "text status"}),
        json!({"status": 400, "code": "InvalidArgument", "message": "m", "reason": "unknown"}),
    ] {
        let error = super::repeat(refusal(&unreadable)).unwrap_err();
        assert_eq!(
            error.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "{unreadable}"
        );
        assert_eq!(
            error.message,
            "Object storage is unavailable: stored data is corrupt; restore a valid data directory",
            "{unreadable}"
        );
    }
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
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
