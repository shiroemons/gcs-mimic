use super::super::*;
use crate::bucket::name::BucketKey;
use crate::config::ApiBaseSource;
use crate::etag::{object_etag, revision_etag};
use crate::object::{ObjectConditions, ObjectError, ObjectRecord, ObjectTarget};
use crate::service::media::{RangeRequest, UnsatisfiableRange};
use crate::service::object_headers::upload_content_type;
use crate::time_format::timestamp;
use hyper::{HeaderMap, Method, StatusCode, header::HeaderName};
use serde_json::{Value, json};
use std::assert_matches;
use std::time::{Duration, UNIX_EPOCH};

#[tokio::test]
async fn json_outputs_the_stored_lifecycle_storage_class_timestamp() {
    let (original, changed) = crate::storage::test_fixtures::lifecycle_transitioned_object().await;
    let created = object_resource(&original, "http://localhost", Projection::NoAcl).unwrap();
    assert_eq!(created["timeStorageClassUpdated"], created["timeCreated"]);
    let result = object_resource(&changed, "http://localhost", Projection::NoAcl).unwrap();
    assert_eq!(
        result["timeStorageClassUpdated"],
        timestamp(changed.storage_class_updated()).unwrap()
    );
    assert_ne!(result["timeStorageClassUpdated"], result["updated"]);
    assert_ne!(result["timeStorageClassUpdated"], result["timeCreated"]);
    assert_eq!(result["storageClass"], "COLDLINE");
}

/// A bucket's metageneration may be zero or negative in an older catalog; a generation is
/// always positive, so only positive revisions have an object form.
#[test]
fn revision_etags_preserve_varint_boundaries_and_signed_wire_encoding() {
    for (revision, encoded) in [
        (0, vec![0x00]),
        (127, vec![0x7f]),
        (128, vec![0x80, 0x01]),
        (255, vec![0xff, 0x01]),
        (256, vec![0x80, 0x02]),
        (
            i64::MAX,
            vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f],
        ),
        (
            -1,
            vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01],
        ),
    ] {
        let mut bucket = vec![0x08];
        bucket.extend_from_slice(&encoded);
        assert_eq!(revision_etag(None, revision), base64(&bucket));
        let Ok(generation) = crate::object::Generation::try_from(revision) else {
            continue;
        };
        let mut object = bucket;
        object.push(0x10);
        object.extend_from_slice(&encoded);
        assert_eq!(revision_etag(Some(generation), revision), base64(&object));
    }
}

/// A range that starts at or past the end, or any range of an empty object other than an
/// ignored suffix, is unsatisfiable; the JSON API answers it with 416.
#[test]
fn unsatisfiable_ranges_are_their_own_error() {
    for (range, size) in [("10-", 10), ("10-20", 10), ("0-", 0), ("-0", 0), ("0-0", 0)] {
        assert_eq!(
            RangeRequest::Single(range).resolve(size),
            Err(UnsatisfiableRange),
            "{range} of {size}"
        );
    }
    assert_eq!(RangeRequest::Single("9-").resolve(10), Ok(Some((9, 1))));
    assert_eq!(RangeRequest::Single("-5").resolve(0), Ok(None));
    let error = ApiError::from(UnsatisfiableRange);
    assert_eq!(
        (error.status(), error.reason(), error.message()),
        (
            StatusCode::RANGE_NOT_SATISFIABLE,
            "requestedRangeNotSatisfiable",
            "The requested Range cannot be satisfied"
        )
    );
}

#[track_caller]
fn request(method: Method, path: &str) -> Result<ObjectRequest, ApiError> {
    route_object(&method, &path.parse().unwrap()).expect("object route")
}

#[track_caller]
fn header_map<'a>(entries: impl IntoIterator<Item = (&'static str, &'a str)>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in entries {
        headers.append(HeaderName::from_static(name), value.parse().unwrap());
    }
    headers
}

pub(crate) fn record() -> ObjectRecord {
    ObjectRecord {
        bucket: "test-bucket".to_owned(),
        name: "dir/猫 %2F?#".to_owned(),
        generation: crate::object::Generation::for_test(9_007_199_254_740_993),
        metageneration: crate::object::Metageneration::for_test(2),
        content_type: "text/plain; charset=utf-8".to_owned(),
        size: 5,
        md5: [0; 16],
        crc32c: 0x01020304,
        time_created: UNIX_EPOCH + Duration::from_millis(1234),
        updated: UNIX_EPOCH + Duration::from_millis(2345),
        ..crate::storage::test_fixtures::bare_object_record()
    }
}

#[test]
fn absent_md5_has_crc32c_and_opaque_etag_without_composite_metadata() {
    let mut object = record();
    object.md5_availability = crate::object::Md5Availability::Unavailable;
    let resource = object_resource(&object, "http://localhost", Projection::NoAcl).unwrap();
    assert!(resource.get("md5Hash").is_none());
    assert!(resource.get("componentCount").is_none());
    assert!(resource.get("md5_availability").is_none());
    assert!(!object_etag(&object).contains(&base64(&object.md5)));
    let key = crate::csek::CustomerKey::from_sha256([3; 32]);
    object.customer_key_sha256 = Some(key.sha256());
    let keyed = super::super::csek::object_resource_keyed(
        &object,
        "http://localhost",
        Projection::NoAcl,
        Some(key),
    )
    .unwrap();
    assert!(keyed.get("md5Hash").is_none());
    assert_eq!(keyed["crc32c"], "AQIDBA==");
    let mut old = serde_json::to_value(record()).unwrap();
    old.as_object_mut().unwrap().remove("md5_availability");
    let old: ObjectRecord = serde_json::from_value(old).unwrap();
    assert!(old.has_md5());
}

#[test]
fn obj_route_001_media_upload_metadata_download_delete() {
    let conditions = ObjectConditions {
        if_generation_match: Some(0),
        if_generation_not_match: Some(5),
        if_metageneration_match: Some(2),
        if_metageneration_not_match: Some(3),
    };
    let query = "ifGenerationMatch=0&ifGenerationNotMatch=5&ifMetagenerationMatch=2&ifMetagenerationNotMatch=3";
    assert_eq!(
        request(Method::POST, &format!("/upload/storage/v1/b/abc/o?uploadType=media&name=dir%2F%E7%8C%AB+%252F&projection=full&{query}")).unwrap(),
        ObjectRequest::Insert(UploadRequest {
            bucket: BucketKey::from_unchecked("abc".to_owned()), name: "dir/猫 %2F".to_owned(),
            params: ObjectInsertParams { conditions, projection: Projection::Full, predefined_acl: None }, content_encoding: None,
        })
    );
    for upload_type in ["media&name=file", "multipart", "resumable&name=file"] {
        let parsed = request(
            Method::POST,
            &format!(
                "/upload/storage/v1/b/abc/o?uploadType={upload_type}&predefinedAcl=publicRead"
            ),
        )
        .unwrap();
        let (ObjectRequest::Insert(UploadRequest { params, .. })
        | ObjectRequest::Multipart(UploadRequest { params, .. })
        | ObjectRequest::Resumable(UploadRequest { params, .. })) = parsed
        else {
            panic!("{upload_type} parsed as {parsed:?}");
        };
        assert_eq!(
            params.predefined_acl,
            Some(crate::acl::PredefinedObjectAcl::PublicRead)
        );
        for invalid in ["publicReadWrite", "", "bogus"] {
            let error = request(
                Method::POST,
                &format!(
                    "/upload/storage/v1/b/abc/o?uploadType={upload_type}&predefinedAcl={invalid}"
                ),
            )
            .unwrap_err();
            assert_eq!(
                error.reason(),
                "invalidParameter",
                "{upload_type} {invalid}"
            );
        }
    }
    for prefix in ["", "/download"] {
        assert_eq!(
            request(Method::GET, &format!("{prefix}/storage/v1/b/abc/o/dir%2F%E7%8C%AB+%252F?alt=media&generation=7&{query}")).unwrap(),
            ObjectRequest::Get {
                target: ObjectTarget::new("abc", "dir/猫+%2F", Some(7)), conditions,
                params: ObjectGetParams { projection: Projection::NoAcl, payload: ReadPayload::Media, generation_state: ReadState::Live },
            }
        );
    }
    assert_matches!(
        request(Method::GET, "/storage/v1/b/abc/o/file?alt=json").unwrap(),
        ObjectRequest::Get {
            target: ObjectTarget {
                generation: None,
                ..
            },
            params: ObjectGetParams {
                payload: ReadPayload::Metadata,
                ..
            },
            ..
        }
    );
    assert_eq!(
        request(
            Method::DELETE,
            &format!("/storage/v1/b/abc/o/file?generation=7&{query}")
        )
        .unwrap(),
        ObjectRequest::Delete {
            target: ObjectTarget::new("abc", "file", Some(7)),
            conditions
        }
    );
}

#[test]
fn obj_route_002_namespace_and_method_boundaries() {
    for path in [
        "/",
        "/storage/v1/b",
        "/storage/v1/b/abc",
        "/storage/v1/b/abc/o/name/acl",
        "/upload/storage/v1/b/abc/o/name",
        "/storage/v1/b/abc/o/name/",
        "/download/storage/v1/b/abc",
    ] {
        assert!(
            route_object(&Method::GET, &path.parse().unwrap()).is_none(),
            "{path}"
        );
    }
    let error = request(Method::POST, "/storage/v1/b/abc/o/file").unwrap_err();
    assert_eq!(error.status(), StatusCode::NOT_FOUND);
    let response = error.into_response();
    assert_eq!(
        response.headers()["content-type"],
        "text/html; charset=UTF-8"
    );
    for (path, method, allow) in [
        ("/upload/storage/v1/b/abc/o", Method::GET, "POST"),
        ("/storage/v1/b/abc/o", Method::DELETE, "GET"),
        (
            "/download/storage/v1/b/abc/o/file",
            Method::DELETE,
            "GET, HEAD",
        ),
        ("/storage/v1/b/abc/o", Method::HEAD, "GET"),
    ] {
        let error = request(method, path).unwrap_err();
        assert_eq!(error.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(error.into_response().headers()["allow"], allow);
    }
    assert_matches!(
        request(Method::HEAD, "/storage/v1/b/abc/o/file").unwrap(),
        ObjectRequest::Get {
            params: ObjectGetParams {
                payload: ReadPayload::Metadata,
                ..
            },
            ..
        }
    );
    for path in [
        "/storage/v1/b/abc/o/file?alt=media",
        "/download/storage/v1/b/abc/o/file?alt=media",
    ] {
        assert_matches!(
            request(Method::HEAD, path).unwrap(),
            ObjectRequest::Get {
                params: ObjectGetParams {
                    payload: ReadPayload::Media,
                    ..
                },
                ..
            }
        );
    }
    assert_eq!(
        request(Method::HEAD, "/download/storage/v1/b/abc/o/file")
            .unwrap_err()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_matches!(
        request(Method::GET, "/storage/v1/b/abc/o").unwrap(),
        ObjectRequest::List(_)
    );
    assert_matches!(
        super::super::route(&Method::GET, &"/storage/v1/b/abc".parse().unwrap())
            .unwrap()
            .unwrap(),
        BucketRequest::Get { .. }
    );
}

/// The object router claims a path from its raw segments alone; an empty segment it claims is
/// refused later as an invalid name.
#[test]
fn object_paths_are_claimed_from_raw_segments_before_decoding() {
    for (method, path, message) in [
        (Method::GET, "/storage/v1/b//o", "Invalid bucket name"),
        (Method::GET, "/storage/v1/b/abc/o/", "Invalid object name"),
        (
            Method::GET,
            "/download/storage/v1/b/abc/o/",
            "Invalid object name",
        ),
        (
            Method::POST,
            "/upload/storage/v1/b//o",
            "Invalid bucket name",
        ),
    ] {
        let error = request(method, path).unwrap_err();
        assert_eq!(
            (error.reason(), error.message()),
            ("invalidParameter", message),
            "{path}"
        );
    }
    for (method, path) in [
        (Method::GET, "/storage/v1/b/abc/o/a/b"),
        (Method::GET, "/download/storage/v1/b/abc/o"),
        (Method::GET, "/download/storage/v1/b/abc/o/a/b"),
        (Method::POST, "/storage/v1/b/abc/o"),
        (Method::POST, "/storage/v1/b//o"),
        (Method::POST, "/upload/storage/v1/b/abc/o/"),
    ] {
        assert!(
            route_object(&method, &path.parse().unwrap()).is_none(),
            "{method} {path}"
        );
    }
}

#[test]
fn obj_name_001_exactly_once_decoding_and_utf8_boundaries() {
    for (raw, name) in [
        ("a%2Fb", "a/b"),
        ("a%252Fb", "a%2Fb"),
        ("%E7%8C%AB", "猫"),
        ("%00", "\0"),
        ("%23%5B%5D%2A%3F", "#[]*?"),
        ("a%2F..%2Fb", "a/../b"),
    ] {
        assert_matches!(request(Method::GET, &format!("/storage/v1/b/abc/o/{raw}")).unwrap(), ObjectRequest::Get { target, .. } if target.name == name);
    }
    for name in ["a".repeat(1024), "猫".repeat(341) + "a"] {
        assert!(validate_object_name(&name).is_ok());
    }
    for name in [
        "".to_owned(),
        ".".to_owned(),
        "..".to_owned(),
        ".well-known/acme-challenge/token".to_owned(),
        "a\rb".to_owned(),
        "a\nb".to_owned(),
        "a".repeat(1025),
        "猫".repeat(342),
    ] {
        assert_eq!(
            validate_object_name(&name).unwrap_err().status(),
            StatusCode::BAD_REQUEST,
            "{name:?}"
        );
    }
    for raw in [
        "",
        "%",
        "%2",
        "%zz",
        "%FF",
        "%C0%AF",
        "%ED%A0%80",
        "%2E",
        "%2E%2E",
        "a%0Ab",
        "a%0Db",
        ".well-known%2Facme-challenge%2Fx",
    ] {
        assert_eq!(
            request(Method::GET, &format!("/storage/v1/b/abc/o/{raw}"))
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST,
            "{raw}"
        );
    }
    for raw in ["a".repeat(1024), "%61".repeat(1024)] {
        assert!(request(Method::GET, &format!("/storage/v1/b/abc/o/{raw}")).is_ok());
    }
    for raw in ["a".repeat(1025), "%61".repeat(1025)] {
        assert!(request(Method::GET, &format!("/storage/v1/b/abc/o/{raw}")).is_err());
    }
    for bucket in ["a", "ABC", "a%2Fb", "a%FF", "a%252Fb", "a%"] {
        assert!(request(Method::GET, &format!("/storage/v1/b/{bucket}/o/file")).is_err());
    }
}

#[test]
fn obj_query_001_required_upload_and_unsupported_types() {
    // An upload that names no type is a media upload (recorded 200).
    assert_matches!(
        request(Method::POST, "/upload/storage/v1/b/abc/o?name=file"),
        Ok(ObjectRequest::Insert(_))
    );
    for (query, status, reason) in [
        ("uploadType=media", StatusCode::BAD_REQUEST, "required"),
        (
            "uploadType=media&name=",
            StatusCode::BAD_REQUEST,
            "invalidParameter",
        ),
        ("uploadType=", StatusCode::BAD_REQUEST, "invalidParameter"),
        (
            "uploadType=invalid",
            StatusCode::BAD_REQUEST,
            "invalidParameter",
        ),
        (
            "uploadType=media&name=file&name=other",
            StatusCode::BAD_REQUEST,
            "invalidParameter",
        ),
    ] {
        let error =
            request(Method::POST, &format!("/upload/storage/v1/b/abc/o?{query}")).unwrap_err();
        assert_eq!(
            (error.status(), error.reason()),
            (status, reason),
            "{query}"
        );
    }
    // objects.insert ignores a parameter it does not declare (case obj-undeclared-query-writes).
    let plain_insert = request(
        Method::POST,
        "/upload/storage/v1/b/abc/o?uploadType=media&name=file",
    )
    .unwrap();
    for query in ["generation=1", "gcsmimicUnknown=1"] {
        assert_eq!(
            request(
                Method::POST,
                &format!("/upload/storage/v1/b/abc/o?uploadType=media&name=file&{query}")
            )
            .unwrap(),
            plain_insert,
            "{query}"
        );
    }
    // An empty `fields` selects nothing, as Cloud Storage did.
    assert!(request(Method::GET, "/storage/v1/b/abc/o/file?fields=").is_ok());
    for key in ["oauth_token", "callback", "restoreToken"] {
        for value in ["", "false", "value"] {
            assert_eq!(
                request(
                    Method::GET,
                    &format!("/storage/v1/b/abc/o/file?{key}={value}")
                )
                .unwrap_err()
                .status(),
                StatusCode::BAD_REQUEST,
                "{key}"
            );
        }
    }
    // Insert and update options that objects.get does not declare are ignored there like any
    // other undeclared name (case obj-undeclared-query-writes).
    let plain_get = request(Method::GET, "/storage/v1/b/abc/o/file").unwrap();
    for key in ["contentEncoding", "kmsKeyName", "predefinedAcl"] {
        assert_eq!(
            request(
                Method::GET,
                &format!("/storage/v1/b/abc/o/file?{key}=value")
            )
            .unwrap(),
            plain_get,
            "{key}"
        );
    }
}

#[test]
fn api_key_parameter_is_accepted_and_ignored_on_object_routes() {
    for (method, path) in [
        (
            Method::POST,
            "/upload/storage/v1/b/abc/o?uploadType=media&name=file",
        ),
        (
            Method::POST,
            "/upload/storage/v1/b/abc/o?uploadType=multipart",
        ),
        (
            Method::POST,
            "/upload/storage/v1/b/abc/o?uploadType=resumable&name=file",
        ),
        (Method::GET, "/storage/v1/b/abc/o/file?alt=json"),
        (Method::GET, "/storage/v1/b/abc/o/file?alt=media"),
        (Method::GET, "/download/storage/v1/b/abc/o/file?alt=media"),
        (Method::GET, "/storage/v1/b/abc/o?prefix=a"),
        (Method::PATCH, "/storage/v1/b/abc/o/file?alt=json"),
        (Method::PUT, "/storage/v1/b/abc/o/file?alt=json"),
        (Method::DELETE, "/storage/v1/b/abc/o/file?alt=json"),
        (
            Method::POST,
            "/storage/v1/b/abc/o/file/copyTo/b/def/o/copy?alt=json",
        ),
        (Method::POST, "/storage/v1/b/abc/o/file/compose?alt=json"),
        (
            Method::POST,
            "/storage/v1/b/abc/o/file/restore?generation=1",
        ),
        (
            Method::POST,
            "/storage/v1/b/abc/o/file/moveTo/o/other?alt=json",
        ),
    ] {
        let plain = request(method.clone(), path).unwrap();
        for value in ["", "AIzaSyExample", "not%20a%20key", "%E7%8C%AB"] {
            let keyed = request(method.clone(), &format!("{path}&key={value}"));
            assert_eq!(keyed.unwrap(), plain, "{method} {path} {value}");
        }
        // The Requester Pays billing project is ignored the same way (case bkt-edges-hmac-keys).
        for value in ["", "billing-project"] {
            let billed = request(method.clone(), &format!("{path}&userProject={value}"));
            assert_eq!(
                billed.unwrap(),
                plain,
                "{method} {path} userProject={value}"
            );
        }
        // An accepted key does not admit the parameters that stay unsupported.
        for parameter in ["oauth_token", "callback"] {
            let error =
                request(method.clone(), &format!("{path}&key=value&{parameter}=")).unwrap_err();
            assert_eq!(
                error.status(),
                StatusCode::BAD_REQUEST,
                "{method} {path} {parameter}"
            );
            assert!(error.message().contains(parameter));
        }
    }
}

#[test]
fn obj_query_002_duplicates_invalid_scalars_and_method_parameters() {
    for key in [
        "generation",
        "ifGenerationMatch",
        "ifGenerationNotMatch",
        "ifMetagenerationMatch",
        "ifMetagenerationNotMatch",
    ] {
        for value in [
            "",
            "-9223372036854775809",
            "%2B1",
            "1.0",
            "1e2",
            "9223372036854775808",
            "1%20",
            "abc",
        ] {
            assert_eq!(
                request(
                    Method::GET,
                    &format!("/storage/v1/b/abc/o/file?{key}={value}")
                )
                .unwrap_err()
                .status(),
                StatusCode::BAD_REQUEST,
                "{key}={value}"
            );
        }
        assert!(
            request(
                Method::GET,
                &format!("/storage/v1/b/abc/o/file?{key}=9223372036854775807")
            )
            .is_ok()
        );
        assert!(
            request(
                Method::GET,
                &format!("/storage/v1/b/abc/o/file?{key}=1&{key}=2")
            )
            .is_err()
        );
    }
    for query in [
        "alt=json&%61lt=media",
        "alt=invalid",
        "projection=none",
        "projection=full&projection=noAcl",
        "softDeleted=yes",
        "prettyPrint=yes",
        "generation=%FF",
        "generation=%zz",
    ] {
        assert_eq!(
            request(Method::GET, &format!("/storage/v1/b/abc/o/file?{query}"))
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST,
            "{query}"
        );
    }
    request(Method::GET, "/storage/v1/b/abc/o/file?prettyPrint=true").unwrap();
    // objects.get ignores a parameter it does not declare (case obj-undeclared-query-writes).
    let plain_get = request(Method::GET, "/storage/v1/b/abc/o/file").unwrap();
    for query in ["unknown=1", "name=file", "uploadType=media"] {
        assert_eq!(
            request(Method::GET, &format!("/storage/v1/b/abc/o/file?{query}")).unwrap(),
            plain_get,
            "{query}"
        );
    }
    assert!(
        request(
            Method::GET,
            "/storage/v1/b/abc/o/file?softDeleted=false&prettyPrint=false"
        )
        .is_ok()
    );
    // objects.delete ignores parameters it does not declare, as Cloud Storage did, and the
    // billing project like every method; recognized but unsupported standard parameters and
    // malformed declared ones are still rejected.
    let plain_delete = request(Method::DELETE, "/storage/v1/b/abc/o/file").unwrap();
    for query in [
        "userProject=p",
        "projection=noAcl",
        "softDeleted=false",
        "name=file",
        "responseType=text",
        "validateStatus=%28status%29%20%3D%3E%20%7B%7D",
    ] {
        assert_eq!(
            request(Method::DELETE, &format!("/storage/v1/b/abc/o/file?{query}")).unwrap(),
            plain_delete,
            "{query}"
        );
    }
    for query in ["callback=p", "generation=x", "ifGenerationMatch=x"] {
        assert!(
            request(Method::DELETE, &format!("/storage/v1/b/abc/o/file?{query}")).is_err(),
            "{query}"
        );
    }
    assert!(
        request(
            Method::GET,
            &format!("/storage/v1/b/abc/o/file?{}", "a".repeat(16 * 1024 + 1))
        )
        .is_err()
    );
}

#[test]
fn obj_signed_int64_and_download_endpoint_regressions() {
    let get = |query: String| request(Method::GET, &format!("/storage/v1/b/abc/o/file?{query}"));
    for value in [i64::MIN, -1, 0, i64::MAX] {
        assert!(get(format!("generation={value}")).is_ok());
    }
    // A precondition takes any int64 that the JSON policy admits; a negative one is refused.
    for key in [
        "ifGenerationMatch",
        "ifGenerationNotMatch",
        "ifMetagenerationMatch",
        "ifMetagenerationNotMatch",
    ] {
        for value in [0, i64::MAX] {
            assert!(get(format!("{key}={value}")).is_ok(), "{key}={value}");
        }
        for value in [i64::MIN, -1] {
            let error = get(format!("{key}={value}")).unwrap_err();
            assert_eq!(
                (error.status(), error.reason(), error.message()),
                (
                    StatusCode::BAD_REQUEST,
                    "invalidParameter",
                    format!("Invalid {key}").as_str()
                ),
            );
        }
    }
    for query in ["", "?alt=json"] {
        let error = request(
            Method::GET,
            &format!("/download/storage/v1/b/abc/o/file{query}"),
        )
        .unwrap_err();
        assert_eq!(
            (error.status(), error.reason()),
            (StatusCode::BAD_REQUEST, "notDownload")
        );
    }
    let headers = header_map([("if-range", "opaque")]);
    // Cloud Storage ignored an If-Range validator and applied the Range anyway.
    assert!(validate_object_get_headers(&headers).is_ok());
    let headers = header_map([("x-goog-meta-example", "value")]);
    assert_eq!(
        ApiError::from(upload_content_type(&headers).unwrap_err()).status(),
        StatusCode::BAD_REQUEST
    );
}

const PLAIN_PRECONDITIONS: [&str; 4] = [
    "ifGenerationMatch",
    "ifGenerationNotMatch",
    "ifMetagenerationMatch",
    "ifMetagenerationNotMatch",
];
const SOURCE_PRECONDITIONS: [&str; 4] = [
    "ifSourceGenerationMatch",
    "ifSourceGenerationNotMatch",
    "ifSourceMetagenerationMatch",
    "ifSourceMetagenerationNotMatch",
];

/// Parses one object route, rewrite included, and returns only its refusal.
#[track_caller]
fn object_route_error(method: &Method, path: &str) -> Option<ApiError> {
    let uri = path.parse().unwrap();
    match super::super::rewrite::route(method, &uri, crate::profile::CompatProfile::Native) {
        Some(rewrite) => rewrite.err(),
        None => route_object(method, &uri).expect("object route").err(),
    }
}

/// A JSON object route with the preconditions it reads, and the content type of its refusals:
/// the upload front end labels its query problems `text/html`.
struct PreconditionRoute {
    method: Method,
    path: &'static str,
    keys: Vec<&'static str>,
    content_type: &'static str,
}

fn precondition_routes() -> Vec<PreconditionRoute> {
    let both = || PLAIN_PRECONDITIONS.into_iter().chain(SOURCE_PRECONDITIONS);
    let route = |method, path, keys, content_type| PreconditionRoute {
        method,
        path,
        keys,
        content_type,
    };
    let html = "text/html; charset=UTF-8";
    let json = "application/json; charset=UTF-8";
    let plain = || PLAIN_PRECONDITIONS.to_vec();
    vec![
        route(
            Method::POST,
            "/upload/storage/v1/b/abc/o?name=file&uploadType=media",
            plain(),
            html,
        ),
        route(
            Method::POST,
            "/upload/storage/v1/b/abc/o?name=file&uploadType=multipart",
            plain(),
            html,
        ),
        route(
            Method::POST,
            "/upload/storage/v1/b/abc/o?name=file&uploadType=resumable",
            plain(),
            html,
        ),
        route(
            Method::GET,
            "/storage/v1/b/abc/o/file?alt=json",
            plain(),
            json,
        ),
        route(
            Method::HEAD,
            "/storage/v1/b/abc/o/file?alt=json",
            plain(),
            json,
        ),
        route(
            Method::GET,
            "/download/storage/v1/b/abc/o/file?alt=media",
            plain(),
            json,
        ),
        route(
            Method::PATCH,
            "/storage/v1/b/abc/o/file?alt=json",
            plain(),
            json,
        ),
        route(
            Method::PUT,
            "/storage/v1/b/abc/o/file?alt=json",
            plain(),
            json,
        ),
        route(
            Method::DELETE,
            "/storage/v1/b/abc/o/file?alt=json",
            plain(),
            json,
        ),
        route(
            Method::POST,
            "/storage/v1/b/abc/o/source/copyTo/b/abc/o/target?alt=json",
            both().collect(),
            json,
        ),
        route(
            Method::POST,
            "/storage/v1/b/abc/o/source/rewriteTo/b/abc/o/target?alt=json",
            both().collect(),
            json,
        ),
        route(
            Method::POST,
            "/storage/v1/b/abc/o/source/moveTo/o/target?alt=json",
            both().collect(),
            json,
        ),
        route(
            Method::POST,
            "/storage/v1/b/abc/o/file/restore?generation=1",
            plain(),
            json,
        ),
        route(
            Method::POST,
            "/storage/v1/b/abc/o/file/compose?alt=json",
            vec!["ifGenerationMatch", "ifMetagenerationMatch"],
            json,
        ),
    ]
}

/// As the owner decided on 2026-11-29, a negative precondition is refused on every JSON object
/// route before any object is compared, in the words objects.compose used, instead of failing
/// the comparison with 412.
#[test]
fn every_json_object_route_refuses_negative_preconditions_in_the_compose_wording() {
    for route in precondition_routes() {
        let PreconditionRoute { method, path, .. } = &route;
        for key in &route.keys {
            for value in [i64::MIN, -1] {
                let error = object_route_error(method, &format!("{path}&{key}={value}"))
                    .unwrap_or_else(|| panic!("{method} {path} {key}={value} was admitted"));
                assert_eq!(
                    (error.status(), error.reason(), error.message()),
                    (
                        StatusCode::BAD_REQUEST,
                        "invalidParameter",
                        format!("Invalid {key}").as_str()
                    ),
                    "{method} {path} {key}={value}"
                );
                assert_eq!(
                    error.into_response().headers()["content-type"],
                    route.content_type,
                    "{method} {path}"
                );
            }
        }
    }
}

/// Zero keeps its meaning: a generation match of 0 requires that no live version exists, and a
/// metageneration of 0 is compared like any other value no object has, except on a resumable
/// initiation, which refuses it in the same words as a negative value.
#[test]
fn json_object_routes_keep_admitting_zero_preconditions() {
    for PreconditionRoute {
        method, path, keys, ..
    } in precondition_routes()
    {
        for key in keys {
            let error = object_route_error(&method, &format!("{path}&{key}=0"));
            if path.ends_with("resumable") && key.contains("Metageneration") {
                let error = error.expect("resumable metageneration 0 is refused");
                assert_eq!(
                    (error.status(), error.message()),
                    (StatusCode::BAD_REQUEST, format!("Invalid {key}").as_str())
                );
            } else {
                assert!(error.is_none(), "{method} {path} {key}=0: {error:?}");
            }
        }
    }
}

/// A precondition error names the first invalid precondition in field order, whether its value
/// is malformed or refused.
#[test]
fn json_precondition_errors_name_the_first_invalid_precondition() {
    let get = |query: &str| {
        object_route_error(&Method::GET, &format!("/storage/v1/b/abc/o/file?{query}"))
            .map(|error| error.message().to_owned())
    };
    assert_eq!(
        get("ifGenerationMatch=-1&ifMetagenerationMatch=x").as_deref(),
        Some("Invalid ifGenerationMatch")
    );
    assert_eq!(
        get("ifGenerationMatch=x&ifMetagenerationMatch=-1").as_deref(),
        Some("Invalid long value: 'x'.")
    );
    // A copy reads its source preconditions before the destination's.
    let copy = "/storage/v1/b/abc/o/source/copyTo/b/abc/o/target";
    assert_eq!(
        object_route_error(
            &Method::POST,
            &format!("{copy}?ifGenerationMatch=-1&ifSourceMetagenerationNotMatch=-1")
        )
        .map(|error| error.message().to_owned())
        .as_deref(),
        Some("Invalid ifSourceMetagenerationNotMatch")
    );
}

#[test]
fn json_get_header_validation_requires_a_text_token() {
    let mut headers = HeaderMap::new();
    headers.insert(
        "x-goog-gcs-idempotency-token",
        hyper::header::HeaderValue::from_bytes(&[0xff]).unwrap(),
    );
    assert_eq!(
        validate_object_get_headers(&headers).unwrap_err(),
        ApiError::invalid_parameter("Invalid x-goog-gcs-idempotency-token")
    );
}

#[test]
fn obj_headers_upload_tokens_require_one_nonempty_value_with_or_without_conditions() {
    // The upload header check takes no preconditions, so a token is judged the same whichever
    // conditions the query carries.
    let headers = header_map([("x-goog-gcs-idempotency-token", "opaque, token=1")]);
    assert!(upload_content_type(&headers).is_ok());
    for values in [
        vec![""],
        vec![" \t"],
        vec!["same", "same"],
        vec!["first", "second"],
    ] {
        let headers = header_map(
            values
                .iter()
                .map(|&value| ("x-goog-gcs-idempotency-token", value)),
        );
        // Uploads and reads word the refusal as other object headers do.
        let message = if values.len() > 1 {
            "Duplicate x-goog-gcs-idempotency-token"
        } else {
            "Invalid x-goog-gcs-idempotency-token"
        };
        let error = ApiError::from(upload_content_type(&headers).unwrap_err());
        assert_eq!(
            (error.status(), error.reason(), error.message()),
            (StatusCode::BAD_REQUEST, "invalidParameter", message),
            "{values:?}"
        );
        let error = validate_object_get_headers(&headers).unwrap_err();
        assert_eq!(
            (error.status(), error.reason(), error.message()),
            (StatusCode::BAD_REQUEST, "invalidParameter", message),
            "{values:?}"
        );
    }
}

#[test]
fn obj_headers_001_upload_defaults_hashes_and_multiple_headers() {
    assert_eq!(
        upload_content_type(&HeaderMap::new()).unwrap(),
        // No Content-Type stores none.
        String::new()
    );
    for combined in [true, false] {
        let mut entries = vec![("content-type", "text/plain; charset=utf-8")];
        if combined {
            entries.push((
                "x-goog-hash",
                "crc32c=AQIDBA==, md5=AAAAAAAAAAAAAAAAAAAAAA==",
            ));
        } else {
            entries.extend([
                ("x-goog-hash", "crc32c=AQIDBA=="),
                ("x-goog-hash", "md5=AAAAAAAAAAAAAAAAAAAAAA=="),
            ]);
        }
        let headers = header_map(entries);
        // Media uploads do not examine the header; an XML PUT still reads it.
        assert_eq!(
            upload_content_type(&headers).unwrap(),
            "text/plain; charset=utf-8",
            "combined: {combined}"
        );
    }
}

#[test]
fn obj_headers_002_invalid_hashes_and_unsupported_semantics() {
    for value in [
        "",
        "crc32c",
        "crc32c=",
        "crc32c=AQIDBA",
        "crc32c=AQIDBA===",
        "crc32c=AQIDB!==",
        "crc32c=AQIDBB==",
        "crc32c=AA==AA==",
        "crc32c=AQIDBA==,",
        "crc32c=AQIDBA==,crc32c=AQIDBA==",
        "md5=AQIDBA==",
        "md5=AAAAAAAAAAAAAAAAAAAAAB==",
    ] {
        let headers = header_map([("x-goog-hash", value)]);
        // The media-upload parser never looks at the header.
        assert!(upload_content_type(&headers).is_ok(), "{value}");
    }
    // Upload routes parse customer-supplied keys themselves; incomplete keys are rejected there.
    for (name, value, reason) in [
        (
            "x-goog-encryption-key",
            "value",
            "customerEncryptionAlgorithmIsInvalid",
        ),
        (
            "x-goog-encryption-algorithm",
            "AES256",
            "customerEncryptionKeyFormatIsInvalid",
        ),
        (
            "x-goog-encryption-algorithm",
            "AES128",
            "customerEncryptionAlgorithmIsInvalid",
        ),
    ] {
        let headers = header_map([(name, value)]);
        assert!(upload_content_type(&headers).is_ok(), "{name}");
        let error = ApiError::from(crate::csek::request_key(&headers).unwrap_err());
        assert_eq!(
            (error.status(), error.reason()),
            (StatusCode::BAD_REQUEST, reason),
            "{name}"
        );
    }
    // Source keys and customer-managed (KMS) key names are not upload key headers.
    for name in [
        "x-goog-copy-source-encryption-algorithm",
        "x-goog-encryption-kms-key-name",
    ] {
        let headers = header_map([(name, "AES256")]);
        assert_eq!(
            ApiError::from(upload_content_type(&headers).unwrap_err()).reason(),
            "badRequest",
            "{name}"
        );
    }
    for (name, value) in [
        ("content-encoding", "gzip"),
        ("content-range", "bytes 0-1/2"),
        ("x-goog-user-project", "p"),
        ("x-http-method-override", "PATCH"),
    ] {
        let headers = header_map([(name, value)]);
        assert_eq!(
            ApiError::from(upload_content_type(&headers).unwrap_err()).status(),
            StatusCode::BAD_REQUEST,
            "{name}"
        );
    }
    for value in [
        "",
        "text",
        "text/",
        "/plain",
        "text/a/b",
        "text/plain, text/html",
    ] {
        let headers = header_map([("content-type", value)]);
        assert!(upload_content_type(&headers).is_err(), "{value}");
    }
    let headers = header_map([
        ("content-type", "text/plain"),
        ("content-type", "text/html"),
    ]);
    assert!(upload_content_type(&headers).is_err());
}

#[test]
fn obj_headers_003_range_is_accepted_and_unsupported_conditionals_are_rejected() {
    for value in ["bytes=0-1", "", "invalid"] {
        let headers = header_map([("range", value)]);
        assert!(validate_object_get_headers(&headers).is_ok(), "{value}");
    }
    for key in ["if-match", "if-none-match"] {
        let headers = header_map([(key, "\"value\"")]);
        assert!(validate_object_get_headers(&headers).is_ok(), "{key}");
        assert_eq!(
            ApiError::from(upload_content_type(&headers).unwrap_err()).status(),
            StatusCode::BAD_REQUEST,
            "{key}"
        );
    }
    let headers = header_map([("x-goog-encryption-key-sha256", "value")]);
    assert_eq!(
        validate_object_get_headers(&headers).unwrap_err().status(),
        StatusCode::BAD_REQUEST
    );
}

#[test]
fn obj_render_001_exact_resource_and_encoded_generation_links() {
    let object = record();
    let expected = json!({
        "kind":"storage#object", "id":"test-bucket/dir/猫 %2F?#/9007199254740993",
        "selfLink":"http://localhost:4443/base/storage/v1/b/test-bucket/o/dir%2F%E7%8C%AB%20%252F%3F%23",
        "mediaLink":"http://localhost:4443/base/download/storage/v1/b/test-bucket/o/dir%2F%E7%8C%AB%20%252F%3F%23?generation=9007199254740993&alt=media",
        "name":"dir/猫 %2F?#", "bucket":"test-bucket", "generation":"9007199254740993", "metageneration":"2",
        "contentType":"text/plain; charset=utf-8", "storageClass":"STANDARD", "size":"5",
        "md5Hash":"AAAAAAAAAAAAAAAAAAAAAA==", "crc32c":"AQIDBA==",
        "etag":"CIGAgICAgIAQEAI=",
        "timeCreated":"1970-01-01T00:00:01.234Z", "updated":"1970-01-01T00:00:02.345Z", "timeStorageClassUpdated":"1970-01-01T00:00:01.234Z", "timeFinalized":"1970-01-01T00:00:01.234Z",
    });
    for projection in [Projection::NoAcl, Projection::Full] {
        assert_eq!(
            object_resource(&object, "http://localhost:4443/base/", projection).unwrap(),
            expected
        );
    }
    let mut changed = object.clone();
    changed.metageneration = changed.metageneration.checked_next().unwrap();
    assert_ne!(
        object_resource(&object, "http://localhost", Projection::NoAcl).unwrap()["etag"],
        object_resource(&changed, "http://localhost", Projection::NoAcl).unwrap()["etag"]
    );
    changed.time_created = UNIX_EPOCH - Duration::from_nanos(100);
    assert_eq!(
        object_resource(&changed, "http://localhost", Projection::NoAcl).unwrap()["timeCreated"],
        "1969-12-31T23:59:59.999Z"
    );
}

#[test]
fn obj_error_001_status_reason_envelope_and_private_diagnostics() {
    for (error, status, reason, message) in [
        (
            ObjectError::BucketNotFound,
            404,
            "notFound",
            "The specified bucket does not exist.",
        ),
        (
            ObjectError::ObjectNotFound,
            404,
            "notFound",
            "Object not found",
        ),
        (
            ObjectError::PreconditionFailed,
            412,
            "conditionNotMet",
            "At least one of the pre-conditions you specified did not hold.",
        ),
        (
            ObjectError::ChecksumMismatch,
            400,
            "invalid",
            "The supplied checksum does not match the uploaded data",
        ),
        (
            ObjectError::TooLarge,
            413,
            "uploadTooLarge",
            "Object exceeds the upload size limit",
        ),
        (
            ObjectError::BodyAborted("private transport error".into()),
            400,
            "badRequest",
            "The upload request body did not complete",
        ),
        (
            ObjectError::CustomerEncryption(crate::csek::CsekError::ResourceIsEncrypted),
            400,
            "resourceIsEncryptedWithCustomerEncryptionKey",
            "The resource is encrypted with a customer-supplied encryption key, but the request did not provide one.",
        ),
        (
            ObjectError::CustomerEncryption(crate::csek::CsekError::KeyIncorrect),
            400,
            "customerEncryptionKeyIsIncorrect",
            "The provided encryption key is incorrect.",
        ),
        (
            ObjectError::Unavailable("data/catalog.sqlite3".into()),
            503,
            "backendError",
            "Object storage is unavailable: internal storage failure (private backend details withheld)",
        ),
    ] {
        let error = ApiError::from(error);
        assert_eq!(error.status().as_u16(), status);
        // Cloud Storage names the `If-Match` header for every failed precondition.
        let mut item = json!({"message":message,"domain":"global","reason":reason});
        if status == 412 && reason == "conditionNotMet" {
            item["locationType"] = "header".into();
            item["location"] = "If-Match".into();
        }
        assert_eq!(
            error.value(),
            json!({"error":{"code":status,"message":message,"errors":[item]}})
        );
        let response = error.into_response();
        assert_eq!(response.status().as_u16(), status);
        assert_eq!(
            response.headers()["content-type"],
            "application/json; charset=UTF-8"
        );
    }
}

/// The JSON and XML APIs answer a copy or rewrite source whose not-match alone failed as any
/// failed source condition, never with a conditional read's 304.
#[test]
fn a_copy_source_not_match_is_answered_as_a_failed_precondition() {
    assert_eq!(
        ApiError::from(ObjectError::SourceNotModified),
        ApiError::from(ObjectError::PreconditionFailed)
    );
}

#[test]
fn obj_csek_001_encrypted_resource_hides_hashes_without_its_key() {
    let mut object = record();
    let sha256 = crate::csek::key_sha256(&[9; 32]);
    object.customer_key_sha256 = Some(sha256);
    let value = object_resource(&object, "http://localhost", Projection::NoAcl).unwrap();
    assert_eq!(
        value["customerEncryption"],
        json!({"encryptionAlgorithm": "AES256", "keySha256": base64(&sha256)})
    );
    assert!(value.get("md5Hash").is_none() && value.get("crc32c").is_none());
    // The validator must not expose the plaintext MD5 either.
    assert!(
        !value["etag"]
            .as_str()
            .unwrap()
            .contains(&base64(&object.md5))
    );
    let key = crate::csek::CustomerKey::from_sha256(sha256);
    let keyed =
        object_resource_keyed(&object, "http://localhost", Projection::NoAcl, Some(key)).unwrap();
    assert_eq!(keyed["md5Hash"], base64(&object.md5));
    assert_eq!(keyed["crc32c"], base64(&object.crc32c.to_be_bytes()));
    assert!(keyed.as_object().unwrap().keys().rev().take(3).eq([
        "md5Hash",
        "crc32c",
        "customerEncryption",
    ]));
    let other = crate::csek::CustomerKey::from_sha256([0; 32]);
    let wrong =
        object_resource_keyed(&object, "http://localhost", Projection::NoAcl, Some(other)).unwrap();
    assert_eq!(wrong, value);
    let plain = object_resource(&record(), "http://localhost", Projection::NoAcl).unwrap();
    assert!(plain.get("customerEncryption").is_none() && plain.get("md5Hash").is_some());
}

#[test]
fn obj_csek_002_metadata_update_accepts_only_echoed_customer_encryption() {
    let mut object = record();
    object.customer_key_sha256 = Some(crate::csek::key_sha256(&[9; 32]));
    let echoed = object_resource(&object, "http://localhost", Projection::NoAcl).unwrap();
    let body = json!({"customerEncryption": echoed["customerEncryption"]}).to_string();
    let request = parse_object_metadata(body.as_bytes(), WriteMode::Patch).unwrap();
    assert!(
        ObjectMetadataRequest::validate_unchanged(
            &request.unchanged,
            &object,
            "http://localhost",
            ApiBaseSource::Explicit
        )
        .is_ok()
    );
    let changed =
        json!({"customerEncryption": {"encryptionAlgorithm": "AES256", "keySha256": "AAAA"}});
    let request = parse_object_metadata(changed.to_string().as_bytes(), WriteMode::Patch).unwrap();
    assert!(
        ObjectMetadataRequest::validate_unchanged(
            &request.unchanged,
            &object,
            "http://localhost",
            ApiBaseSource::Explicit
        )
        .is_err()
    );
}

#[test]
fn metadata_update_accepts_links_from_another_origin_only_for_a_derived_base() {
    let object = record();
    let read = object_resource(&object, "http://gcs:4443", Projection::NoAcl).unwrap();
    let validate = |body: Value, source| {
        let request = parse_object_metadata(body.to_string().as_bytes(), WriteMode::Patch).unwrap();
        ObjectMetadataRequest::validate_unchanged(
            &request.unchanged,
            &object,
            "http://localhost:54321",
            source,
        )
    };
    for key in ["selfLink", "mediaLink"] {
        let repeated = json!({key: read[key]});
        assert!(validate(repeated.clone(), ApiBaseSource::Derived).is_ok());
        assert!(validate(repeated, ApiBaseSource::Explicit).is_err());
        let other_bucket = read[key]
            .as_str()
            .unwrap()
            .replace(&object.bucket, "another-bucket");
        for rewritten in [json!(other_bucket), json!("not a link"), json!(1)] {
            assert!(validate(json!({key: rewritten}), ApiBaseSource::Derived).is_err());
        }
    }
}

#[test]
fn stored_response_links_move_to_the_new_origin_without_touching_other_fields() {
    let object = record();
    let mut stored = object_resource(&object, "http://gcs:4443", Projection::NoAcl).unwrap();
    rebase_object_links(&mut stored, "http://localhost:54321");
    assert_eq!(
        stored,
        object_resource(&object, "http://localhost:54321", Projection::NoAcl).unwrap()
    );
    let mut selected = json!({"name": "object", "metadata": {"selfLink": "http://gcs:4443/kept"}});
    rebase_object_links(&mut selected, "http://localhost:54321");
    assert_eq!(selected["metadata"]["selfLink"], "http://gcs:4443/kept");
    assert!(selected.get("selfLink").is_none());
}

/// A Pub/Sub JSON payload drops the listener-dependent links without reordering the other
/// fields: `serde_json` removes by swapping the last field into the gap unless told to shift.
#[test]
fn notification_payload_keeps_the_resource_field_order_after_dropping_links() {
    let object = record();
    let message = crate::notification::Message {
        event: crate::notification::Event::Finalize,
        object: &object,
        time: UNIX_EPOCH,
        replacement: None,
    };
    let config = crate::notification::NotificationConfig {
        topic: "//pubsub.googleapis.com/projects/p/topics/topic"
            .parse()
            .unwrap(),
        payload_format: crate::notification::PayloadFormat::JsonApiV1,
        event_types: crate::notification::EventTypes::default(),
        custom_attributes: Default::default(),
        object_name_prefix: String::new(),
    };
    let encoded: serde_json::Value =
        serde_json::from_str(&message.encode(&config, None).unwrap()).unwrap();
    let mut expected = serde_json::Map::new();
    for (key, value) in object_resource(&object, "", Projection::NoAcl)
        .unwrap()
        .as_object()
        .unwrap()
    {
        if key != "selfLink" && key != "mediaLink" {
            expected.insert(key.clone(), value.clone());
        }
    }
    assert_eq!(
        encoded["messages"][0]["data"],
        base64(serde_json::Value::Object(expected).to_string().as_bytes())
    );
}

/// With a bucket policy and an object retention both in force, the denial names the later
/// deadline whichever of the two it is (an inference; one source was observed at a time).
#[test]
fn retained_denial_names_the_later_of_policy_and_object_retention() {
    use crate::object::retention::{ObjectRetention, RetentionMode};
    let at = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);
    let nanos = |seconds| crate::object::unix_nanos::UnixNanos::from(at(seconds));
    let until = |error| match error {
        ObjectError::ObjectRetentionNotMet(retained) => retained.until,
        other => panic!("unexpected {other:?}"),
    };
    for (policy, object) in [(2000, 3000), (3000, 2000)] {
        let mut record = record();
        record.retention_expiration_time = Some(at(policy));
        record.retention = Some(ObjectRetention {
            mode: RetentionMode::Unlocked,
            retain_until: nanos(object),
        });
        let error = record.check_retention(at(1000)).unwrap_err();
        assert_eq!(until(error), nanos(3000), "policy {policy} object {object}");
        let error = record.check_retention(at(2500)).unwrap_err();
        assert_eq!(until(error), nanos(3000), "policy {policy} object {object}");
        assert!(record.check_retention(at(3000)).is_ok());
    }
}
