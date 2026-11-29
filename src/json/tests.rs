use super::*;
use crate::bounded_body::read_body;
use crate::bucket::name::validate as validate_bucket_name;
use crate::bucket::{BucketRecord, CatalogError, Rpo, UniformAccess};
use crate::object::generation::Generation;
use crate::page_token::{decode_page_token, encode_page_token};
use crate::profile::CompatProfile;
use crate::time_format::{http_date, timestamp, timestamp_micros};
use http_body_util::{BodyExt, Empty, Full};
use hyper::{
    Method, StatusCode,
    body::{Body, Buf, Bytes, Frame},
    header,
};
use serde_json::{Value, json};
use std::assert_matches;
use std::{
    collections::VecDeque,
    pin::Pin,
    task::{Context, Poll},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(crate) mod object;

#[track_caller]
fn request(method: Method, path: &str) -> Result<BucketRequest, ApiError> {
    route(
        &method,
        &path.parse::<crate::percent::RequestUri>().unwrap(),
    )
    .expect("bucket route")
}

#[test]
fn legacy_bucket_item_admits_a_name_object_routes_refuse() {
    let item = "/storage/v1/b/a%2Fb".parse().unwrap();
    let object = "/storage/v1/b/a%2Fb/o/value".parse().unwrap();
    let fake = CompatProfile::FakeGcsServer;
    let response = route_with_profile(&Method::GET, &item, fake, "project")
        .unwrap()
        .unwrap();
    assert_matches!(response, BucketRequest::Get { bucket, .. } if bucket == "a/b");
    assert_eq!(
        route_with_profile(&Method::GET, &item, CompatProfile::Native, "project")
            .unwrap()
            .unwrap_err()
            .message(),
        "Invalid bucket name"
    );
    assert_eq!(
        super::objects::route_object_with_profile(&Method::GET, &object, fake)
            .unwrap()
            .unwrap_err()
            .message(),
        "invalid bucket name"
    );
}

#[test]
fn route_validation_keeps_method_and_path_errors_ahead_of_query_errors() {
    let uri = "/storage/v1/b/valid-bucket/o/%FF?fields=x&fields=y"
        .parse()
        .unwrap();
    for (method, expected) in [
        (
            Method::POST,
            (StatusCode::NOT_FOUND, "notFound", "Not Found"),
        ),
        (
            Method::GET,
            (
                StatusCode::BAD_REQUEST,
                "invalidParameter",
                "Malformed URI encoding",
            ),
        ),
    ] {
        let error = route_object(&method, &uri).unwrap().unwrap_err();
        assert_eq!((error.status(), error.reason(), error.message()), expected);
    }
    let uri = "/storage/v1/b/valid-bucket/o/valid?fields=x&fields=y"
        .parse()
        .unwrap();
    let error = route_object(&Method::GET, &uri).unwrap().unwrap_err();
    assert_eq!(
        (error.status(), error.reason(), error.message()),
        (
            StatusCode::BAD_REQUEST,
            "invalidParameter",
            "Duplicate query parameter: fields"
        )
    );
}

#[test]
fn bucket_and_iam_paths_keep_their_validation_order() {
    for (method, path, code, reason, message) in [
        (
            Method::POST,
            "/storage/v1/b/%FF?fields=x&fields=y",
            StatusCode::BAD_REQUEST,
            "invalidParameter",
            "Malformed URI encoding",
        ),
        (
            Method::POST,
            "/storage/v1/b/valid-bucket?fields=x&fields=y",
            StatusCode::METHOD_NOT_ALLOWED,
            "methodNotAllowed",
            "HTTP method is not supported for this bucket endpoint",
        ),
        (
            Method::POST,
            "/storage/v1/b/%FF/iam/testPermissions?permissions=%FF",
            StatusCode::BAD_REQUEST,
            "invalidParameter",
            "Malformed URI encoding",
        ),
        (
            Method::POST,
            "/storage/v1/b/valid-bucket/iam/testPermissions?permissions=%FF",
            StatusCode::METHOD_NOT_ALLOWED,
            "methodNotAllowed",
            "Use GET for bucket testIamPermissions",
        ),
        (
            Method::GET,
            "/storage/v1/b/valid-bucket/iam/testPermissions?permissions=%FF",
            StatusCode::BAD_REQUEST,
            "invalidParameter",
            "Malformed URI encoding",
        ),
    ] {
        let error = request(method, path).unwrap_err();
        assert_eq!(
            (error.status(), error.reason(), error.message()),
            (code, reason, message),
            "{path}"
        );
    }
}

#[track_caller]
fn assert_query_boolean_spellings<T: std::fmt::Debug + PartialEq>(
    case: &str,
    supported: bool,
    parse: impl Fn(&str) -> Result<T, ApiError>,
) {
    for (canonical, python) in [("true", "True"), ("false", "False")] {
        let parsed = parse(python);
        assert_eq!(parsed, parse(canonical), "{case}: {python}");
        if canonical == "true" && !supported {
            assert_eq!(
                parsed.unwrap_err().reason(),
                "badRequest",
                "{case}: {python}"
            );
        } else {
            parsed.unwrap_or_else(|error| panic!("{case}: {python}: {error:?}"));
        }
    }
}

#[test]
fn parsed_bucket_projection_keeps_profile_defaults_and_explicit_overrides() {
    for (profile, method, query, expected) in [
        (CompatProfile::Native, Method::GET, "", Projection::NoAcl),
        (CompatProfile::Native, Method::PATCH, "", Projection::Full),
        (
            CompatProfile::Native,
            Method::PATCH,
            "predefinedAcl=private",
            Projection::Full,
        ),
        (CompatProfile::Native, Method::PUT, "", Projection::NoAcl),
        (
            CompatProfile::Native,
            Method::PUT,
            "predefinedAcl=private",
            Projection::Full,
        ),
        (
            CompatProfile::Native,
            Method::PUT,
            "predefinedDefaultObjectAcl=private",
            Projection::Full,
        ),
        (
            CompatProfile::FakeGcsServer,
            Method::GET,
            "",
            Projection::NoAcl,
        ),
        (
            CompatProfile::FakeGcsServer,
            Method::PUT,
            "predefinedAcl=private",
            Projection::Full,
        ),
        (
            CompatProfile::FakeGcsServer,
            Method::PATCH,
            "",
            Projection::NoAcl,
        ),
        (
            CompatProfile::FakeGcsServer,
            Method::PUT,
            "",
            Projection::Full,
        ),
    ] {
        for (override_value, selected) in [
            ("", expected),
            ("projection=full", Projection::Full),
            ("projection=noAcl", Projection::NoAcl),
        ] {
            let uri: crate::percent::RequestUri =
                format!("/storage/v1/b/bucket?{query}&{override_value}")
                    .parse()
                    .unwrap();
            let operation = route_with_profile(&method, &uri, profile, "project")
                .unwrap()
                .unwrap();
            assert_eq!(
                operation.projection(),
                selected,
                "{profile:?} {method} {uri}"
            );
        }
    }
    for profile in [CompatProfile::Native, CompatProfile::FakeGcsServer] {
        for method in [Method::POST, Method::GET] {
            let uri: crate::percent::RequestUri = "/storage/v1/b?project=project".parse().unwrap();
            let operation = route_with_profile(&method, &uri, profile, "project")
                .unwrap()
                .unwrap();
            assert_eq!(
                operation.projection(),
                Projection::NoAcl,
                "{profile:?} {method}"
            );
        }
    }
}

#[test]
fn query_booleans_accept_only_lowercase_and_python_spellings() {
    for (wire, expected) in [
        ("true", true),
        ("True", true),
        ("false", false),
        ("False", false),
    ] {
        let mut query = crate::percent::parse_query(&format!("flag={wire}")).unwrap();
        assert_eq!(super::query::boolean(&mut query, "flag").unwrap(), expected);
        assert!(query.is_empty());
    }
    for wire in [
        "", "yes", "no", "0", "1", "TRUE", "FALSE", "TrUe", "true%20",
    ] {
        let mut query = crate::percent::parse_query(&format!("flag={wire}")).unwrap();
        assert_eq!(
            super::query::boolean(&mut query, "flag")
                .unwrap_err()
                .reason(),
            "invalidParameter"
        );
    }
}

#[test]
fn rejected_query_booleans_name_the_actual_parameter() {
    for name in [
        "softDeleted",
        "enableObjectRetention",
        "returnPartialSuccess",
        "prettyPrint",
        "showDeletedKeys",
        "includeFoldersAsPrefixes",
        "includeTrailingDelimiter",
        "versions",
        "overrideUnlockedRetention",
        "copySourceAcl",
    ] {
        let mut query = crate::percent::parse_query(&format!("{name}=invalid")).unwrap();
        let error = super::query::boolean(&mut query, name).unwrap_err();
        assert_eq!(error.reason(), "invalidParameter");
        let location = error.location().unwrap();
        assert_eq!(location.kind, "parameter");
        assert_eq!(location.name, name);
    }
}

#[test]
fn bucket_query_booleans_keep_supported_and_unsupported_semantics() {
    for (method, path, supported) in [
        (
            Method::POST,
            "/storage/v1/b?project=p&enableObjectRetention=",
            true,
        ),
        (Method::GET, "/storage/v1/b?project=p&softDeleted=", true),
        (
            Method::GET,
            "/storage/v1/b?project=p&returnPartialSuccess=",
            false,
        ),
        (Method::GET, "/storage/v1/b?project=p&prettyPrint=", true),
        (
            Method::GET,
            "/storage/v1/b/abc?generation=1&softDeleted=",
            true,
        ),
    ] {
        // A soft-deleted get needs both parameters; only softDeleted=true selects it.
        if path.contains("generation=1") {
            for value in ["true", "True"] {
                request(method.clone(), &format!("{path}{value}")).unwrap();
            }
            for value in ["false", "False"] {
                assert_eq!(
                    request(method.clone(), &format!("{path}{value}"))
                        .unwrap_err()
                        .reason(),
                    "required"
                );
            }
            continue;
        }
        assert_query_boolean_spellings(&format!("{method} {path}"), supported, |wire| {
            request(method.clone(), &format!("{path}{wire}"))
        });
        assert_eq!(
            request(method, &format!("{path}yes")).unwrap_err().reason(),
            "invalidParameter"
        );
    }
}

#[test]
fn object_and_project_query_booleans_use_the_same_parser() {
    for (method, path, supported) in [
        (Method::GET, "/storage/v1/b/abc/o?versions=", true),
        (Method::GET, "/storage/v1/b/abc/o?softDeleted=", true),
        (
            Method::GET,
            "/storage/v1/b/abc/o?includeTrailingDelimiter=",
            true,
        ),
        (
            Method::GET,
            "/storage/v1/b/abc/o?delimiter=%2F&includeFoldersAsPrefixes=",
            true,
        ),
        (Method::GET, "/storage/v1/b/abc/o?prettyPrint=", true),
        (
            Method::GET,
            "/storage/v1/b/abc/o/file?generation=1&softDeleted=",
            true,
        ),
        (
            Method::PATCH,
            "/storage/v1/b/abc/o/file?overrideUnlockedRetention=",
            true,
        ),
        (
            Method::PUT,
            "/storage/v1/b/abc/o/file?overrideUnlockedRetention=",
            true,
        ),
        (Method::GET, "/storage/v1/b/abc/o/file?prettyPrint=", true),
        (
            Method::POST,
            "/storage/v1/b/abc/o/file/restore?generation=1&copySourceAcl=",
            false,
        ),
        (
            Method::POST,
            "/storage/v1/b/abc/o/file/restore?generation=1&prettyPrint=",
            true,
        ),
        (
            Method::POST,
            "/storage/v1/b/abc/o/file/copyTo/b/abc/o/copy?prettyPrint=",
            true,
        ),
        (
            Method::POST,
            "/storage/v1/b/abc/o/file/moveTo/o/moved?prettyPrint=",
            true,
        ),
        (
            Method::POST,
            "/storage/v1/b/abc/o/file/compose?prettyPrint=",
            true,
        ),
    ] {
        let parse =
            |wire: &str| route_object(&method, &format!("{path}{wire}").parse().unwrap()).unwrap();
        assert_query_boolean_spellings(&format!("{method} {path}"), supported, parse);
        assert_eq!(parse("1").unwrap_err().reason(), "invalidParameter");
    }
    assert_query_boolean_spellings("showDeletedKeys", true, |wire| {
        route_project(
            &Method::GET,
            &format!("/storage/v1/projects/p/hmacKeys?showDeletedKeys={wire}")
                .parse()
                .unwrap(),
            crate::profile::CompatProfile::Native,
        )
        .unwrap()
        .map(|(request, _)| request)
    });
}

pub(super) fn record() -> BucketRecord {
    crate::storage::test_fixtures::bucket("test-bucket", "test-project")
}

fn resource(bucket: &BucketRecord) -> Value {
    bucket_resource(bucket, "http://localhost:4443/", Projection::NoAcl).unwrap()
}

#[test]
fn lifecycle_insert_defaults_and_unknown_resource_fields() {
    for profile in [CompatProfile::Native, CompatProfile::FakeGcsServer] {
        for lifecycle in [
            json!(false),
            json!({"rule":false}),
            json!({"rule":[{}]}),
            json!({"rule":[{"action":{"type":"Delete"},"condition":false}]}),
        ] {
            let bytes =
                serde_json::to_vec(&json!({"name":"lifecycle-invalid","lifecycle":lifecycle}))
                    .unwrap();
            assert!(
                buckets::parse_insert_with_profile(
                    &bytes,
                    "project",
                    UNIX_EPOCH,
                    profile,
                    crate::bucket::Location::US
                )
                .is_err()
            );
            assert!(buckets::parse_bucket_patch(&bytes, profile).is_err());
            assert!(buckets::parse_bucket_replacement(&bytes, profile).is_err());
        }
        // A JSON array is not a lifecycle message; Cloud Storage accepted it and stored nothing.
        let bytes = serde_json::to_vec(&json!({"name":"lifecycle-array","lifecycle":[]})).unwrap();
        assert_eq!(
            buckets::parse_insert_with_profile(
                &bytes,
                "project",
                UNIX_EPOCH,
                profile,
                crate::bucket::Location::US
            )
            .is_ok(),
            profile == CompatProfile::Native
        );
        for lifecycle in [
            Value::Null,
            json!({}),
            json!({"rule":null}),
            json!({"rule":[]}),
            json!({"rule":[],"future":true}),
        ] {
            let bytes =
                serde_json::to_vec(&json!({"name":"lifecycle-defaults","lifecycle":lifecycle}))
                    .unwrap();
            let bucket = buckets::parse_insert_with_profile(
                &bytes,
                "project",
                UNIX_EPOCH,
                profile,
                crate::bucket::Location::US,
            )
            .unwrap();
            assert!(bucket.lifecycle.is_empty());
            assert!(resource(&bucket).get("lifecycle").is_none());
        }
    }
    let bucket = parse_insert(&serde_json::to_vec(&json!({
        "name":"ruby-lifecycle", "lifecycle":{"rule":[{
            "action":{"type":"Delete","storageClass":null},
            "condition":{"age":30,"isLive":null,"createdBefore":null,"matchesPrefix":[],"matchesSuffix":[],"matchesStorageClass":[]}
        }]}
    })).unwrap(), "project", UNIX_EPOCH).unwrap();
    assert_eq!(
        resource(&bucket)["lifecycle"],
        json!({"rule":[{"action":{"type":"Delete"},"condition":{"age":30}}]})
    );
}

#[test]
fn bkt_route_001_exact_routes_and_method_variants() {
    assert_matches!(
        request(Method::POST, "/storage/v1/b?project=p").unwrap(),
        BucketRequest::Insert(_)
    );
    assert_matches!(
        request(Method::GET, "/storage/v1/b?project=p").unwrap(),
        BucketRequest::List(_)
    );
    assert_matches!(request(Method::GET, "/storage/v1/b/abc").unwrap(), BucketRequest::Get { bucket, .. } if bucket == "abc");
    assert_matches!(request(Method::DELETE, "/storage/v1/b/abc").unwrap(), BucketRequest::Delete { bucket, .. } if bucket == "abc");
    for path in [
        "/",
        "/storage/v1",
        "/storage/v1/b/",
        "/storage/v1/b/abc/",
        "/storage/v1/b/abc/o",
        "/storage/v1/bogus",
        "/storage/v1/%62",
        "/upload/storage/v1/b",
    ] {
        assert!(
            route(&Method::GET, &path.parse().unwrap()).is_none(),
            "{path}"
        );
    }
    assert!(request(Method::GET, &format!("/storage/v1/b/{}", "a".repeat(667))).is_err());
}

#[test]
fn bkt_route_002_path_decodes_only_after_splitting() {
    assert_matches!(request(Method::GET, "/storage/v1/b/%61%62%63").unwrap(), BucketRequest::Get { bucket, .. } if bucket == "abc");
    for path in [
        "abc%",
        "abc%2",
        "abc%zz",
        "abc%FF",
        "abc%2Fdef",
        "abc%252Fdef",
        "abc+def",
        "abc%00def",
        "%2e%2e%2fabc",
    ] {
        let error = request(Method::GET, &format!("/storage/v1/b/{path}")).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{path}");
    }
}

#[test]
fn bkt_route_003_wrong_method_has_allow_header() {
    for (path, allow) in [
        ("/storage/v1/b", "GET, POST"),
        ("/storage/v1/b/abc", "GET, DELETE, PATCH, PUT"),
    ] {
        for method in [Method::PUT, Method::PATCH, Method::HEAD, Method::OPTIONS] {
            if path.ends_with("/abc") && method == Method::PATCH {
                assert_matches!(request(method, path).unwrap(), BucketRequest::Patch { .. });
                continue;
            }
            if path.ends_with("/abc") && method == Method::PUT {
                assert_matches!(
                    request(method, path).unwrap(),
                    BucketRequest::Update {
                        params: GetParams {
                            projection: Projection::NoAcl,
                            ..
                        },
                        ..
                    }
                );
                continue;
            }
            let error = request(method, path).unwrap_err();
            assert_eq!(error.status(), StatusCode::METHOD_NOT_ALLOWED);
            assert_eq!(error.reason(), "methodNotAllowed");
            assert_eq!(error.into_response().headers()[header::ALLOW], allow);
        }
    }
}

#[test]
fn bkt_qry_001_duplicate_unknown_and_misplaced_parameters() {
    for query in [
        "project=p&project=p",
        "project=p&%70roject=p",
        "project=p&prefix=a&prefix=b",
        "project=p&prefix=%ff",
        "project=p&prefix=%2",
    ] {
        assert_eq!(
            request(Method::GET, &format!("/storage/v1/b?{query}"))
                .unwrap_err()
                .reason(),
            "invalidParameter",
            "{query}"
        );
    }
    // Cloud Storage ignores a query parameter the method does not define (recorded 2026-10-31).
    for (method, path) in [
        (Method::GET, "/storage/v1/b?project=p&wat=1"),
        (
            Method::GET,
            "/storage/v1/b?project=p&ifMetagenerationMatch=1",
        ),
        (Method::GET, "/storage/v1/b?project=p&=x"),
        (Method::GET, "/storage/v1/b/abc?project=p"),
        (Method::DELETE, "/storage/v1/b/abc?projection=noAcl"),
        (Method::POST, "/storage/v1/b?project=p&prefix=a"),
        (Method::PATCH, "/storage/v1/b/abc?append=false"),
    ] {
        assert!(request(method, path).is_ok(), "{path}");
    }
    for (method, path) in [
        (Method::GET, "/storage/v1/b/abc?project=p"),
        (Method::POST, "/storage/v1/b?project=p&prefix=a"),
    ] {
        let legacy = route_with_profile(
            &method,
            &path.parse().unwrap(),
            CompatProfile::FakeGcsServer,
            "seed",
        );
        assert!(legacy.unwrap().is_err(), "{path}");
    }
    assert!(
        request(Method::GET, "/storage/v1/b?project=p&&prefix=a+b&").is_ok_and(
            |request| matches!(request, BucketRequest::List(params) if params.prefix == "a b")
        )
    );
}

#[test]
fn api_key_parameter_is_accepted_and_ignored_on_bucket_routes() {
    for (method, path) in [
        (Method::GET, "/storage/v1/b?project=p"),
        (Method::POST, "/storage/v1/b?project=p"),
        (Method::GET, "/storage/v1/b/abc?alt=json"),
        (Method::DELETE, "/storage/v1/b/abc?alt=json"),
    ] {
        let plain = request(method.clone(), path).unwrap();
        for value in ["", "AIzaSyExample", "not%20a%20key", "%E7%8C%AB"] {
            let keyed = request(method.clone(), &format!("{path}&key={value}"));
            assert_eq!(keyed.unwrap(), plain, "{method} {value}");
        }
        // The Requester Pays billing project is ignored the same way (case bkt-edges-hmac-keys).
        for value in ["", "billing-project"] {
            let billed = request(method.clone(), &format!("{path}&userProject={value}"));
            assert_eq!(billed.unwrap(), plain, "{method} userProject={value}");
        }
        // Quota attribution is ignored as well (case bkt-unsupported-parameters).
        for parameter in ["quotaUser=probe", "userIp=192.0.2.1"] {
            let attributed = request(method.clone(), &format!("{path}&{parameter}"));
            assert_eq!(attributed.unwrap(), plain, "{method} {parameter}");
        }
        // An accepted key does not admit the parameters that stay unsupported.
        for parameter in ["oauth_token", "uploadType", "callback"] {
            let error =
                request(method.clone(), &format!("{path}&key=value&{parameter}=")).unwrap_err();
            assert_eq!(
                error.status(),
                StatusCode::BAD_REQUEST,
                "{method} {parameter}"
            );
            assert!(error.message().contains(parameter));
        }
    }
}

#[test]
fn bkt_qry_001_every_common_and_method_unsupported_parameter() {
    let common = ["fields", "oauth_token", "uploadType", "callback"];
    for (method, path) in [
        (Method::GET, "/storage/v1/b?project=p"),
        (Method::POST, "/storage/v1/b?project=p"),
        (Method::GET, "/storage/v1/b/abc?alt=json"),
        (Method::DELETE, "/storage/v1/b/abc?alt=json"),
    ] {
        for parameter in common {
            // An empty selection selects nothing on every bucket method (case bkt-edges-fields).
            if parameter == "fields" {
                assert!(request(method.clone(), &format!("{path}&fields=")).is_ok());
                continue;
            }
            let error = request(method.clone(), &format!("{path}&{parameter}=")).unwrap_err();
            assert_eq!(
                error.status(),
                StatusCode::BAD_REQUEST,
                "{method} {parameter}"
            );
            assert!(error.message().contains(parameter));
        }
    }
    for parameter in ["predefinedAcl", "predefinedDefaultObjectAcl"] {
        assert!(
            request(
                Method::POST,
                &format!("/storage/v1/b?project=p&{parameter}=private")
            )
            .is_ok()
        );
        // The fake-gcs-server profile never applies canned ACLs; the native profile applies them on
        // PATCH and PUT, refuses them on insert, and rejects them under uniform access.
        for (write, profile, expected) in [
            (
                BucketAclWrite::Update,
                CompatProfile::FakeGcsServer,
                ApiError::unsupported(parameter).reason(),
            ),
            (
                BucketAclWrite::Insert,
                CompatProfile::Native,
                ApiError::unsupported(parameter).reason(),
            ),
        ] {
            assert_eq!(
                bucket_predefined_acls(
                    &std::collections::BTreeMap::from([(
                        parameter.to_owned(),
                        "private".to_owned()
                    )]),
                    UniformAccess::Disabled,
                    write,
                    profile,
                )
                .unwrap_err()
                .reason(),
                expected
            );
        }
        let applied = bucket_predefined_acls(
            &std::collections::BTreeMap::from([(parameter.to_owned(), "private".to_owned())]),
            UniformAccess::Disabled,
            BucketAclWrite::Update,
            CompatProfile::Native,
        )
        .unwrap();
        assert_ne!(applied, BucketPredefinedAcls::default());
        assert_eq!(
            bucket_predefined_acls(
                &std::collections::BTreeMap::from([(parameter.to_owned(), "private".to_owned())]),
                UniformAccess::Enabled,
                BucketAclWrite::Update,
                CompatProfile::Native,
            )
            .unwrap_err()
            .reason(),
            "invalid"
        );
    }
    assert_eq!(
        request(
            Method::POST,
            "/storage/v1/b?project=p&enableObjectRetention=yes"
        )
        .unwrap_err()
        .reason(),
        "invalidParameter"
    );
    for (path, reason) in [
        ("/storage/v1/b/abc?generation=1", "required"),
        ("/storage/v1/b/abc?softDeleted=true", "required"),
        (
            "/storage/v1/b/abc?softDeleted=true&generation=1&ifMetagenerationMatch=1",
            "badRequest",
        ),
        (
            "/storage/v1/b/abc?softDeleted=true&generation=0",
            "invalidParameter",
        ),
        (
            "/storage/v1/b?project=p&returnPartialSuccess=true",
            "badRequest",
        ),
    ] {
        let error = request(Method::GET, path).unwrap_err();
        assert_eq!(
            (error.status(), error.reason()),
            (StatusCode::BAD_REQUEST, reason),
            "{path}"
        );
    }
    assert_matches!(
        request(
            Method::GET,
            "/storage/v1/b/abc?softDeleted=true&generation=7"
        ),
        Ok(BucketRequest::GetSoftDeleted { generation, .. }) if generation.get() == 7
    );
    assert_matches!(
        request(Method::GET, "/storage/v1/b?project=p&softDeleted=true"),
        Ok(BucketRequest::ListSoftDeleted(_))
    );
    for (method, path, reason) in [
        (Method::POST, "/storage/v1/b/abc/restore", "required"),
        (
            Method::POST,
            "/storage/v1/b/abc/restore?generation=x",
            "invalidParameter",
        ),
        (
            Method::GET,
            "/storage/v1/b/abc/restore?generation=1",
            "methodNotAllowed",
        ),
        (
            Method::POST,
            "/storage/v1/b/abc/restore?generation=1&unknown=1",
            "invalidParameter",
        ),
    ] {
        assert_eq!(
            request(method, path).unwrap_err().reason(),
            reason,
            "{path}"
        );
    }
    assert_eq!(
        request(
            Method::POST,
            "/storage/v1/b/abc/restore?generation=9&projection=full"
        ),
        Ok(BucketRequest::Restore {
            bucket: "abc".into(),
            generation: Generation::try_from(9).unwrap(),
            projection: Projection::Full,
        })
    );
}

#[test]
fn bucket_generation_selectors_keep_their_decimal_grammar_and_error_order() {
    let base = "/storage/v1/b/abc?softDeleted=true&generation=";
    let path = format!("{base}09223372036854775807");
    assert_matches!(
        request(Method::GET, &path),
        Ok(BucketRequest::GetSoftDeleted { generation, .. }) if generation.get() == i64::MAX
    );
    for text in ["0", "-0", "-1", "%2B1", "9223372036854775808"] {
        for (method, path) in [
            (Method::GET, format!("{base}{text}&ifMetagenerationMatch=1")),
            (
                Method::POST,
                format!("/storage/v1/b/abc/restore?generation={text}"),
            ),
        ] {
            let error = request(method, &path).unwrap_err();
            assert_eq!(error.reason(), "invalidParameter", "{path}");
            assert_eq!(
                error.message(),
                "generation must be a positive int64",
                "{path}"
            );
        }
    }
}

#[test]
fn bkt_qry_002_required_project_and_limits() {
    for method in [Method::GET, Method::POST] {
        for query in [
            "",
            "?project=",
            "?project=%20",
            "?project=%00",
            "?project=%20p",
            "?project=p%20",
            "?project=a+b",
        ] {
            assert_eq!(
                request(method.clone(), &format!("/storage/v1/b{query}"))
                    .unwrap_err()
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
        assert!(
            request(
                method.clone(),
                &format!("/storage/v1/b?project={}", "p".repeat(256))
            )
            .is_ok()
        );
        assert!(
            request(
                method,
                &format!("/storage/v1/b?project={}", "p".repeat(257))
            )
            .is_err()
        );
    }
    assert!(
        request(
            Method::GET,
            &format!("/storage/v1/b?project=p&prefix={}", "a".repeat(222))
        )
        .is_ok()
    );
    assert!(
        request(
            Method::GET,
            &format!("/storage/v1/b?project=p&prefix={}", "a".repeat(223))
        )
        .is_err()
    );
    assert!(
        request(
            Method::GET,
            &format!("/storage/v1/b?project=p&{}", "&".repeat(16384))
        )
        .is_err()
    );
}

#[test]
fn bkt_qry_002_projection_alt_and_boolean_validation() {
    for (method, path) in [
        (Method::GET, "/storage/v1/b?project=p"),
        (Method::POST, "/storage/v1/b?project=p"),
        (Method::GET, "/storage/v1/b/abc?alt=json"),
    ] {
        assert!(request(method.clone(), &format!("{path}&projection=noAcl")).is_ok());
        assert!(request(method.clone(), &format!("{path}&projection=full")).is_ok());
        for value in ["", "FULL", "other"] {
            assert_eq!(
                request(method.clone(), &format!("{path}&projection={value}"))
                    .unwrap_err()
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
    }
    assert!(
        request(
            Method::GET,
            "/storage/v1/b?project=p&alt=json&softDeleted=false&returnPartialSuccess=false&prettyPrint=false"
        )
        .is_ok()
    );
    assert!(request(Method::GET, "/storage/v1/b/abc?softDeleted=false").is_ok());
    for (query, reason) in [
        ("alt=xml", "invalidAltValue"),
        ("alt=", "invalidAltValue"),
        ("softDeleted=1", "invalidParameter"),
        ("returnPartialSuccess=TRUE", "invalidParameter"),
        ("prettyPrint=", "invalidParameter"),
    ] {
        assert_eq!(
            request(Method::GET, &format!("/storage/v1/b?project=p&{query}"))
                .unwrap_err()
                .reason(),
            reason
        );
    }
    assert_eq!(
        request(Method::GET, "/storage/v1/b?project=p&alt=media")
            .unwrap_err()
            .status(),
        StatusCode::BAD_REQUEST
    );
    // prettyPrint only selects the body layout, which the routing layer applies.
    request(Method::GET, "/storage/v1/b?project=p&prettyPrint=true").unwrap();
}

#[test]
fn bkt_get_002_and_del_002_signed_conditions() {
    for method in [Method::GET, Method::DELETE] {
        let parsed = request(method.clone(), "/storage/v1/b/abc?ifMetagenerationMatch=-9223372036854775808&ifMetagenerationNotMatch=9223372036854775807").unwrap();
        let conditions = match parsed {
            BucketRequest::Get { params, .. } => params.conditions,
            BucketRequest::Delete { conditions, .. } => conditions,
            _ => unreachable!(),
        };
        assert_eq!(conditions.if_metageneration_match, Some(i64::MIN));
        assert_eq!(conditions.if_metageneration_not_match, Some(i64::MAX));
        for key in ["ifMetagenerationMatch", "ifMetagenerationNotMatch"] {
            for value in [
                "",
                "1.0",
                "one",
                "9223372036854775808",
                "-9223372036854775809",
                "1%20",
                "%2B1",
                "+1",
            ] {
                assert_eq!(
                    request(method.clone(), &format!("/storage/v1/b/abc?{key}={value}"))
                        .unwrap_err()
                        .status(),
                    StatusCode::BAD_REQUEST
                );
            }
        }
    }
}

#[test]
fn bucket_and_default_acl_queries_share_conditions_and_failure_order() {
    let acl = |query| {
        super::acl::route_acl(
            &Method::GET,
            &format!("/storage/v1/b/abc/defaultObjectAcl?{query}")
                .parse()
                .unwrap(),
            CompatProfile::Native,
        )
        .unwrap()
    };
    let both =
        "ifMetagenerationMatch=-9223372036854775808&ifMetagenerationNotMatch=9223372036854775807";
    let conditions = acl(both).unwrap().conditions;
    assert_eq!(conditions.if_metageneration_match, Some(i64::MIN));
    assert_eq!(conditions.if_metageneration_not_match, Some(i64::MAX));
    let invalid = "ifMetagenerationNotMatch=bogus&ifMetagenerationMatch=%2B1";
    let error = acl(invalid).unwrap_err();
    assert_eq!(error.message(), "ifMetagenerationMatch must be an int64");
    assert_eq!(
        error,
        request(Method::GET, &format!("/storage/v1/b/abc?{invalid}")).unwrap_err()
    );
    let lock = request(
        Method::POST,
        "/storage/v1/b/abc/lockRetentionPolicy?ifMetagenerationMatch=%2B1",
    )
    .unwrap();
    assert_matches!(
        lock,
        BucketRequest::LockRetentionPolicy {
            metageneration: 1,
            ..
        }
    );
}

#[test]
fn bkt_lst_001_max_results_defaults_bounds_and_clamping() {
    for (query, expected) in [
        ("", 1000),
        ("&maxResults=0", 1000),
        ("&maxResults=1", 1),
        ("&maxResults=1000", 1000),
        ("&maxResults=1001", 1000),
        ("&maxResults=4294967295", 1000),
    ] {
        let BucketRequest::List(params) =
            request(Method::GET, &format!("/storage/v1/b?project=p{query}")).unwrap()
        else {
            panic!("list");
        };
        assert_eq!(params.max_results, expected);
        assert_eq!(params.projection, Projection::NoAcl);
        assert!(params.prefix.is_empty());
        assert_eq!(params.start_after, None);
    }
    for (query, expected) in [
        ("", 200),
        ("&maxResults=0", 200),
        ("&maxResults=1", 1),
        ("&maxResults=200", 200),
        ("&maxResults=1000", 200),
        ("&maxResults=4294967295", 200),
    ] {
        let BucketRequest::List(params) = request(
            Method::GET,
            &format!("/storage/v1/b?project=p&projection=full{query}"),
        )
        .unwrap() else {
            panic!("list");
        };
        assert_eq!(params.max_results, expected);
        assert_eq!(params.projection, Projection::Full);
    }
    for value in [
        "",
        "-1",
        "%2B1",
        "1.0",
        "1e3",
        "4294967296",
        "18446744073709551616",
        "a",
    ] {
        assert_eq!(
            request(
                Method::GET,
                &format!("/storage/v1/b?project=p&maxResults={value}")
            )
            .unwrap_err()
            .status(),
            StatusCode::BAD_REQUEST
        );
    }
}

/// Every `versioning` spelling a PATCH or PUT can send, in both profiles, and the change it
/// asks for. Only the fake-gcs-server profile turns versioning off without making an unset
/// setting visible, and only a native PUT clears what it omits.
#[test]
fn bucket_updates_name_each_versioning_change() {
    use crate::bucket::{
        Versioning::{Disabled, Enabled, Unset},
        VersioningUpdate::{self, Disable, Set},
    };
    use CompatProfile::{FakeGcsServer, Native};
    let parse = |body: &str, profile, replace| {
        let parse = if replace {
            parse_bucket_replacement
        } else {
            parse_bucket_patch
        };
        parse(body.as_bytes(), profile).map(|update| update.versioning)
    };
    // (body, profile, replace, expected change)
    let cases: [(&str, CompatProfile, bool, Option<VersioningUpdate>); 20] = [
        ("{}", Native, false, None),
        ("{}", FakeGcsServer, false, None),
        ("{}", Native, true, Some(Set(Unset))),
        ("{}", FakeGcsServer, true, None),
        (r#"{"versioning":null}"#, Native, false, Some(Set(Unset))),
        (
            r#"{"versioning":null}"#,
            FakeGcsServer,
            true,
            Some(Set(Unset)),
        ),
        (r#"{"versioning":{}}"#, Native, false, None),
        (r#"{"versioning":{}}"#, FakeGcsServer, false, None),
        (r#"{"versioning":{}}"#, Native, true, Some(Set(Unset))),
        (r#"{"versioning":{}}"#, FakeGcsServer, true, Some(Disable)),
        (
            r#"{"versioning":{"enabled":false}}"#,
            Native,
            false,
            Some(Set(Disabled)),
        ),
        (
            r#"{"versioning":{"enabled":false}}"#,
            FakeGcsServer,
            true,
            Some(Set(Disabled)),
        ),
        (
            r#"{"versioning":{"enabled":true}}"#,
            Native,
            false,
            Some(Set(Enabled)),
        ),
        (
            r#"{"versioning":{"enabled":true}}"#,
            Native,
            true,
            Some(Set(Enabled)),
        ),
        (
            r#"{"versioning":{"enabled":true}}"#,
            FakeGcsServer,
            false,
            Some(Set(Enabled)),
        ),
        (
            r#"{"versioning":{"enabled":null}}"#,
            FakeGcsServer,
            false,
            Some(Disable),
        ),
        (
            r#"{"versioning":{"enabled":null}}"#,
            FakeGcsServer,
            true,
            Some(Disable),
        ),
        (
            r#"{"versioning":null}"#,
            FakeGcsServer,
            false,
            Some(Set(Unset)),
        ),
        (r#"{"labels":{}}"#, Native, true, Some(Set(Unset))),
        (r#"{"labels":{}}"#, FakeGcsServer, true, None),
    ];
    for (body, profile, replace, expected) in cases {
        assert_eq!(
            parse(body, profile, replace).unwrap(),
            expected,
            "{body} {profile:?} replace={replace}"
        );
    }
    for (body, message) in [
        (
            r#"{"versioning":{"enabled":null}}"#,
            "versioning.enabled must be a boolean",
        ),
        (
            r#"{"versioning":{"enabled":"yes"}}"#,
            "versioning.enabled must be a boolean",
        ),
        (r#"{"versioning":true}"#, "versioning must be an object"),
    ] {
        for replace in [false, true] {
            assert_eq!(parse(body, Native, replace).unwrap_err().message(), message);
        }
    }
    // An insert stores what `enabled` names; anything but a boolean leaves it unset.
    for (body, profile, expected) in [
        (r#"{"name":"abc"}"#, Native, Unset),
        (r#"{"name":"abc","versioning":{}}"#, Native, Unset),
        (
            r#"{"name":"abc","versioning":{"enabled":false}}"#,
            Native,
            Disabled,
        ),
        (
            r#"{"name":"abc","versioning":{"enabled":true}}"#,
            Native,
            Enabled,
        ),
        (r#"{"name":"abc","versioning":null}"#, FakeGcsServer, Unset),
        (
            r#"{"name":"abc","versioning":{"enabled":null}}"#,
            FakeGcsServer,
            Unset,
        ),
    ] {
        let bucket = parse_insert_with_profile(
            body.as_bytes(),
            "p",
            UNIX_EPOCH,
            profile,
            crate::bucket::Location::US,
        )
        .unwrap();
        assert_eq!(bucket.versioning, expected, "{body} {profile:?}");
    }
}

/// The XML API and gRPC create buckets from members they already hold. That entry reaches the
/// same record, or the same error, as the JSON body carrying those members.
#[test]
fn bucket_inserts_from_members_match_inserts_from_json_bodies() {
    let now = UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789);
    let minimal = json!({"name": "member-bucket"});
    let full = json!({
        "name": "member-bucket",
        "location": "eu",
        "storageClass": "NEARLINE",
        "labels": {"env": "test"},
        "versioning": {"enabled": true},
        "defaultEventBasedHold": true,
        "softDeletePolicy": {"retentionDurationSeconds": "604800"},
        "retentionPolicy": {"retentionPeriod": "3600"},
        "cors": [{"origin": ["*"], "method": ["GET"], "maxAgeSeconds": 60}],
        "lifecycle": {"rule": [{"action": {"type": "Delete"}, "condition": {"age": 30}}]},
        "iamConfiguration": {
            "uniformBucketLevelAccess": {"enabled": true},
            "publicAccessPrevention": "enforced"
        },
    });
    let refused = [
        json!({}),
        json!({"name": "-bad"}),
        json!({"name": "member-bucket", "acl": []}),
        json!({"name": "member-bucket", "location": "nowhere"}),
        json!({"name": "member-bucket", "versioning": {"enabled": "yes"}}),
    ];
    // The fake-gcs-server profile ignores labels on insert.
    let malformed_labels = json!({"name": "member-bucket", "labels": "env"});
    for profile in [CompatProfile::Native, CompatProfile::FakeGcsServer] {
        let insert = |body: &Value, project: &str| {
            let members = body.as_object().unwrap();
            let from_members = crate::service::parse_bucket(
                members,
                project,
                now,
                profile,
                crate::bucket::Location::US,
            )
            .map_err(ApiError::from);
            let bytes = serde_json::to_vec(body).unwrap();
            let from_bytes = buckets::parse_insert_with_profile(
                &bytes,
                project,
                now,
                profile,
                crate::bucket::Location::US,
            );
            assert_eq!(from_members, from_bytes, "{profile:?} {project:?} {body}");
            from_members
        };
        assert!(insert(&minimal, "project-1").is_ok(), "{profile:?}");
        assert_eq!(
            insert(&full, "project-1").is_ok(),
            profile == CompatProfile::Native
        );
        assert!(insert(&minimal, "").is_err(), "{profile:?}");
        for body in &refused {
            assert!(insert(body, "project-1").is_err(), "{profile:?} {body}");
        }
        assert_eq!(
            insert(&malformed_labels, "project-1").is_err(),
            profile == CompatProfile::Native
        );
    }
}

#[test]
fn bkt_ins_001_defaults_and_server_owned_values() {
    let now = UNIX_EPOCH + Duration::new(123, 456_789_123);
    let bucket = parse_insert(br#"{"name":"test-bucket"}"#, "p", now).unwrap();
    assert_eq!(bucket.project, "p");
    assert_eq!(bucket.location.as_str(), "US");
    assert_eq!(bucket.location.kind().as_str(), "multi-region");
    assert_eq!(bucket.storage_class.as_str(), "STANDARD");
    assert!(bucket.labels.is_empty());
    assert_eq!(bucket.metageneration, 1);
    assert_eq!(bucket.time_created, now);
    assert_eq!(bucket.time_created, bucket.updated);
    let bucket = parse_insert(
        br#"{"name":"abc","futureField":{"enabled":true}}"#,
        "p",
        now,
    )
    .unwrap();
    assert_eq!(bucket.name, "abc");
}

#[test]
fn bkt_ins_002_invalid_json_shape_scalar_types_and_required_fields() {
    for body in ["", "{", "{\"name\":\"abc\",}"] {
        assert_eq!(
            parse_insert(body.as_bytes(), "p", UNIX_EPOCH)
                .unwrap_err()
                .reason(),
            "invalid"
        );
    }
    assert_eq!(
        parse_insert(b"{}", "p", UNIX_EPOCH).unwrap_err().reason(),
        "required"
    );
    assert_eq!(
        request(Method::GET, "/storage/v1/b").unwrap_err().reason(),
        "required"
    );
    for body in [
        "null",
        "[]",
        "true",
        r#"{"name":null}"#,
        r#"{"name":1}"#,
        r#"{"name":"Bad"}"#,
        r#"{"name":"abc","location":1}"#,
        r#"{"name":"abc","storageClass":2}"#,
        r#"{"name":"abc","labels":null}"#,
        r#"{"name":"abc","labels":[]}"#,
        r#"{"name":"abc","labels":{"key":false}}"#,
    ] {
        assert_eq!(
            parse_insert(body.as_bytes(), "p", UNIX_EPOCH)
                .unwrap_err()
                .reason(),
            "invalid",
            "{body}"
        );
    }
    assert_eq!(
        parse_insert(br#"{"name":"abc"}"#, "", UNIX_EPOCH)
            .unwrap_err()
            .reason(),
        "invalidParameter"
    );
}

#[test]
fn bkt_ins_002_recognized_unsupported_fields_never_succeed() {
    for field in crate::bucket::resource::UNSUPPORTED_FIELDS {
        for value in [Value::Null, json!({}), json!([]), json!(false)] {
            // `rpo` null and DEFAULT restate what every bucket has, so they are accepted below.
            if *field == "rpo" && value.is_null() {
                continue;
            }
            let mut body = json!({"name":"abc"});
            body[field] =
                if *field == "customPlacementConfig" && (value.is_null() || value == json!({})) {
                    json!({"dataLocations":["US-EAST1", "US-WEST1"]})
                } else {
                    value
                };
            let error = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap_err();
            assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{field}");
            assert!(error.message().contains(field));
        }
    }
}

#[test]
fn rpo_insert_restates_only_the_default_and_an_update_names_its_objective() {
    for value in [Value::Null, json!("DEFAULT")] {
        let body = json!({"name":"abc", "rpo": value});
        assert!(parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).is_ok());
    }
    let body = json!({"name":"abc", "rpo": "ASYNC_TURBO"});
    assert!(parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).is_err());
    // The catalog checks a named objective against the stored location type.
    let patch = |value: Value| {
        let body = json!({"rpo": value}).to_string();
        buckets::parse_bucket_patch(body.as_bytes(), CompatProfile::Native)
    };
    for (value, named) in [
        (Value::Null, None),
        (json!("DEFAULT"), Some(Rpo::Default)),
        (json!("ASYNC_TURBO"), Some(Rpo::AsyncTurbo)),
    ] {
        assert_eq!(patch(value.clone()).unwrap().rpo, named, "{value}");
    }
    for value in [json!("BOGUS"), json!(1)] {
        assert!(
            patch(value.clone()).unwrap_err().message().contains("rpo"),
            "{value}"
        );
    }
}

#[test]
fn satisfies_pzi_and_pzs_in_a_write_body_are_ignored_whatever_their_value() {
    // Cloud Storage accepted and ignored both members (observed 2026-10-31); the emulator emits
    // satisfiesPZI, so a read-modify-write client sends it back unchanged.
    let expected = parse_insert(br#"{"name":"abc"}"#, "p", UNIX_EPOCH).unwrap();
    for value in [
        json!(true),
        json!(false),
        Value::Null,
        json!("true"),
        json!({}),
    ] {
        for field in ["satisfiesPZI", "satisfiesPZS"] {
            let mut body = json!({"name":"abc"});
            body[field] = value.clone();
            let actual = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap();
            assert_eq!(actual, expected, "{body}");
        }
    }
    // A regional bucket reports satisfiesPZI; a multi-region one reports rpo instead.
    assert_eq!(resource(&expected)["rpo"], "DEFAULT");
    assert!(resource(&expected).get("satisfiesPZI").is_none());
    let regional = parse_insert(
        br#"{"name":"abc","location":"us-central1"}"#,
        "p",
        UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(resource(&regional)["satisfiesPZI"], true);
    assert!(resource(&regional).get("rpo").is_none());
    assert!(resource(&expected).get("satisfiesPZS").is_none());
}

#[test]
fn bkt_ins_002_output_only_fields_do_not_override_server_state() {
    let expected = parse_insert(br#"{"name":"abc"}"#, "p", UNIX_EPOCH).unwrap();
    for field in [
        "kind",
        "id",
        "selfLink",
        "projectNumber",
        "metageneration",
        "timeCreated",
        "updated",
        "etag",
        "locationType",
        "owner",
        "generation",
        "softDeleteTime",
        "hardDeleteTime",
    ] {
        for value in [
            Value::Null,
            json!({}),
            json!([]),
            json!(false),
            json!("spoofed"),
        ] {
            let mut body = json!({"name":"abc"});
            body[field] = value;
            let actual = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap();
            assert_eq!(actual, expected, "{field}");
        }
    }
    let mut body = resource(&expected);
    body["name"] = json!("new-bucket");
    let actual = parse_insert(body.to_string().as_bytes(), "q", UNIX_EPOCH).unwrap();
    assert_eq!(actual.name, "new-bucket");
    assert_eq!(actual.project, "q");
}

#[test]
fn bkt_ins_002_labels_unicode_boundaries_and_count() {
    let body = json!({"name":"abc", "labels":{"env":"", "日本語":"開発", "a_1-b":"c_2-d", "équipe":"été", "ключ":"значение"}});
    let bucket = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap();
    assert_eq!(bucket.labels["env"], "");
    assert_eq!(resource(&bucket)["labels"], body["labels"]);
    for (key, value, valid) in [
        ("a".repeat(63), "日".repeat(63), true),
        ("a".repeat(64), "".to_owned(), false),
        ("a".to_owned(), "日".repeat(64), false),
        ("".to_owned(), "x".to_owned(), false),
        ("0key".to_owned(), "x".to_owned(), false),
        ("Key".to_owned(), "x".to_owned(), false),
        ("key".to_owned(), "Upper".to_owned(), false),
        ("key".to_owned(), "a b".to_owned(), false),
        ("_key".to_owned(), "x".to_owned(), false),
        ("key".to_owned(), "a\u{301}".to_owned(), false),
        ("😀".to_owned(), "x".to_owned(), false),
    ] {
        let body = json!({"name":"abc", "labels":{key:value}});
        assert_eq!(
            parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).is_ok(),
            valid,
            "{body}"
        );
    }
    for (count, valid) in [(64, true), (65, false)] {
        let labels: serde_json::Map<String, Value> = (0..count)
            .map(|index| (format!("key{index}"), json!("value")))
            .collect();
        let body = json!({"name":"abc", "labels":labels});
        assert_eq!(
            parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).is_ok(),
            valid
        );
    }
}

#[test]
fn bkt_ins_003_location_and_storage_class_subset() {
    for location in ["US", "EU", "ASIA"] {
        for class in [
            "STANDARD",
            "NEARLINE",
            "COLDLINE",
            "ARCHIVE",
            "MULTI_REGIONAL",
            "DURABLE_REDUCED_AVAILABILITY",
        ] {
            let body = json!({"name":"abc", "location":location, "storageClass":class});
            let bucket = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap();
            assert_eq!(bucket.location.as_str(), location);
            assert_eq!(bucket.storage_class.as_str(), class);
            assert_eq!(bucket.location.kind().as_str(), "multi-region");
        }
    }
    for (location, kind) in [
        ("us", "multi-region"),
        ("ASIA-NORTHEAST1", "region"),
        ("US-CENTRAL1", "region"),
        ("EUROPE-WEST1", "region"),
        ("NAM4", "dual-region"),
        ("ASIA1", "dual-region"),
        ("EUR4", "dual-region"),
        ("EUR5", "dual-region"),
        ("EUR7", "dual-region"),
        ("EUR8", "dual-region"),
    ] {
        let body = json!({"name":"abc", "location":location});
        let bucket = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap();
        assert_eq!(bucket.location.as_str(), location.to_ascii_uppercase());
        assert_eq!(bucket.location.kind().as_str(), kind);
    }
    for location in [
        "",
        "MARS-CENTRAL1",
        "unknown",
        " US",
        "US ",
        "US-CENTRAL1-A",
    ] {
        let body = json!({"name":"abc", "location":location});
        let error = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        assert_eq!(error.reason(), "invalid");
        assert_eq!(
            error.message(),
            "The specified location constraint is not valid."
        );
    }
    for class in ["", "standard", "made-up"] {
        let body = json!({"name":"abc", "storageClass":class});
        assert_eq!(
            parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH)
                .unwrap_err()
                .reason(),
            "invalid"
        );
    }
    let rapid = json!({"name":"abc", "storageClass":"RAPID"});
    assert_eq!(
        parse_insert(rapid.to_string().as_bytes(), "p", UNIX_EPOCH)
            .unwrap_err()
            .status(),
        StatusCode::BAD_REQUEST
    );
    // The catalog checks a class against the location; parsing keeps the legacy class.
    let regional = json!({"name":"abc", "location":"us-east1", "storageClass":"REGIONAL"});
    let bucket = parse_insert(regional.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap();
    assert_eq!(bucket.storage_class.as_str(), "REGIONAL");
}

#[test]
fn bucket_insert_with_conflicting_uniform_access_aliases_enables_access() {
    for (modern, alias, enabled) in [
        (false, true, true),
        (true, false, true),
        (false, false, false),
        (true, true, true),
    ] {
        let body = json!({"name":"abc", "iamConfiguration":{
            "uniformBucketLevelAccess":{"enabled":modern},"bucketPolicyOnly":{"enabled":alias}}});
        let bucket = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap();
        assert_eq!(
            bucket.uniform_bucket_level_access_locked_time.is_some(),
            enabled,
            "{body}"
        );
    }
}

#[test]
fn bucket_location_defaults_and_unsupported_placement() {
    for body in [
        json!({"name":"abc"}),
        json!({"name":"abc", "location":null}),
    ] {
        let bucket = super::buckets::parse_insert_with_profile(
            body.to_string().as_bytes(),
            "p",
            UNIX_EPOCH,
            crate::profile::CompatProfile::Native,
            "asia-northeast1".parse().unwrap(),
        )
        .unwrap();
        assert_eq!(bucket.location.as_str(), "ASIA-NORTHEAST1");
        assert_eq!(bucket.location.kind().as_str(), "region");
    }
    for placement in [Value::Null, json!({}), json!({"dataLocations": []})] {
        let body = json!({"name":"abc", "customPlacementConfig":placement});
        assert!(parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).is_ok());
    }
    for placement in [
        json!({"dataLocations": ["US-EAST1", "US-WEST1"]}),
        json!({"unknown":true}),
    ] {
        let body = json!({"name":"abc", "customPlacementConfig":placement});
        let error = parse_insert(body.to_string().as_bytes(), "p", UNIX_EPOCH).unwrap_err();
        assert_eq!(
            error.reason(),
            ApiError::unsupported("customPlacementConfig").reason()
        );
    }
}

#[test]
fn bkt_name_001_length_charset_and_dot_boundaries() {
    for name in [
        "abc",
        "0ab",
        "ab0",
        "a_b",
        "a-b",
        "test.example.com",
        "a.b",
        "a.1",
        "1.2.3.256",
    ] {
        assert!(validate_bucket_name(name).is_ok(), "{name}");
    }
    for name in [
        "",
        "a",
        "ab",
        "Abc",
        "abC",
        "a b",
        "-abc",
        "abc-",
        "_abc",
        "abc_",
        ".abc",
        "abc.",
        "a..b",
        "a/b",
        "日本語",
        "ab\0c",
    ] {
        assert!(validate_bucket_name(name).is_err(), "{name}");
    }
    assert!(validate_bucket_name(&"a".repeat(63)).is_ok());
    assert!(validate_bucket_name(&"a".repeat(64)).is_err());
    let longest = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(30)
    );
    assert_eq!(longest.len(), 222);
    assert!(validate_bucket_name(&longest).is_ok());
    assert!(validate_bucket_name(&format!("{longest}d")).is_err());
    assert!(validate_bucket_name(&format!("{}.a", "a".repeat(64))).is_err());
}

#[test]
fn bkt_name_002_ipv4_and_reserved_names() {
    for name in [
        "192.168.5.4",
        "0.0.0.0",
        "255.255.255.255",
        "001.002.003.004",
        "goog",
        "goog-bucket",
        "my-google-bucket",
        "my-g00gle-bucket",
        "a-go0gle-b",
        "a-g0ogle-b",
    ] {
        assert!(validate_bucket_name(name).is_err(), "{name}");
    }
    assert!(validate_bucket_name("g00g").is_ok());
}

#[test]
fn bkt_get_001_and_id_001_bucket_wire_fields() {
    let mut bucket = record();
    bucket.project = "000123".to_owned();
    bucket.metageneration = i64::MAX;
    let value = resource(&bucket);
    assert_eq!(value["kind"], "storage#bucket");
    assert_eq!(value["id"], value["name"]);
    assert_eq!(value["name"], "test-bucket");
    assert_eq!(
        value["selfLink"],
        "http://localhost:4443/storage/v1/b/test-bucket"
    );
    assert_eq!(value["projectNumber"], "123");
    assert_eq!(value["metageneration"], i64::MAX.to_string());
    assert_eq!(value["location"], "US");
    assert_eq!(value["locationType"], "multi-region");
    assert_eq!(value["storageClass"], "STANDARD");
    assert_eq!(value["timeCreated"], "1970-01-01T00:00:00.000Z");
    assert!(value["etag"].is_string());
    for field in [
        "acl",
        "owner",
        "defaultObjectAcl",
        "labels",
        "softDeletePolicy",
    ] {
        assert!(value.get(field).is_none(), "{field}");
    }
    // Decimal digits within 64 bits are their own number; any other ID derives one.
    for (project, number) in [
        ("test-project", "900286375562"),
        ("18446744073709551615", "18446744073709551615"),
        ("18446744073709551616", "810077914834"),
    ] {
        bucket.project = project.to_owned();
        assert_eq!(resource(&bucket)["projectNumber"], number, "{project}");
    }
    bucket.name = "a/b ?#é".to_owned();
    assert_eq!(
        resource(&bucket)["selfLink"],
        "http://localhost:4443/storage/v1/b/a%2Fb%20%3F%23%C3%A9"
    );
}

#[test]
fn bkt_id_001_utc_milliseconds_leap_century_and_range() {
    for (millis, expected) in [
        (-62_167_219_200_000i64, "0000-01-01T00:00:00.000Z"),
        (-2_208_988_800_000, "1900-01-01T00:00:00.000Z"),
        (-1, "1969-12-31T23:59:59.999Z"),
        (0, "1970-01-01T00:00:00.000Z"),
        (951_782_400_123, "2000-02-29T00:00:00.123Z"),
        (4_107_542_400_000, "2100-03-01T00:00:00.000Z"),
        (253_402_300_799_999, "9999-12-31T23:59:59.999Z"),
    ] {
        let Some(time) = system_time_or_unrepresentable(millis) else {
            continue;
        };
        let bucket = parse_insert(br#"{"name":"abc"}"#, "p", time).unwrap();
        assert_eq!(resource(&bucket)["timeCreated"], expected, "{millis}");
        assert_eq!(resource(&bucket)["updated"], expected);
    }
    let bucket = parse_insert(
        br#"{"name":"abc"}"#,
        "p",
        // 100 ns is the finest pre-epoch step every platform's SystemTime keeps.
        UNIX_EPOCH - Duration::from_nanos(100),
    )
    .unwrap();
    assert_eq!(resource(&bucket)["timeCreated"], "1969-12-31T23:59:59.999Z");
    for millis in [-62_167_219_200_001i64, 253_402_300_800_000] {
        let Some(time) = system_time_or_unrepresentable(millis) else {
            continue;
        };
        assert_eq!(
            parse_insert(br#"{"name":"abc"}"#, "p", time)
                .unwrap_err()
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        let mut bucket = record();
        bucket.updated = time;
        assert!(bucket_resource(&bucket, "http://localhost", Projection::NoAcl).is_err());
    }
}

/// `Last-Modified` carries an RFC 9110 date: the epoch, a leap day and the last second
/// RFC 3339 can name render with their weekday, while instants before the epoch or past
/// 9999 are refused rather than rendered.
#[test]
fn http_dates_render_calendar_fields_and_refuse_out_of_range_times() {
    for (seconds, expected) in [
        (0_u64, "Thu, 01 Jan 1970 00:00:00 GMT"),
        (1_709_210_096, "Thu, 29 Feb 2024 12:34:56 GMT"),
        (253_402_300_799, "Fri, 31 Dec 9999 23:59:59 GMT"),
    ] {
        let time = UNIX_EPOCH + Duration::from_secs(seconds);
        assert_eq!(httpdate::fmt_http_date(time), expected);
        assert_eq!(http_date(time).unwrap(), expected);
        assert_eq!(
            http_date(time + Duration::from_millis(999)).unwrap(),
            expected
        );
    }
    for time in [
        UNIX_EPOCH - Duration::from_nanos(100),
        UNIX_EPOCH - Duration::from_secs(86_400),
        UNIX_EPOCH + Duration::from_secs(253_402_300_800),
    ] {
        assert_eq!(
            ApiError::from(http_date(time).unwrap_err()).status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "{time:?}"
        );
    }
}

#[test]
fn microsecond_timestamps_keep_six_digits_and_floor_nanoseconds() {
    for (micros, expected) in [
        (0_i64, "1970-01-01T00:00:00.000000Z"),
        (548_719, "1970-01-01T00:00:00.548719Z"),
        (-1, "1969-12-31T23:59:59.999999Z"),
    ] {
        let duration = Duration::from_micros(micros.unsigned_abs());
        let time = if micros < 0 {
            UNIX_EPOCH - duration
        } else {
            UNIX_EPOCH + duration
        };
        assert_eq!(timestamp_micros(time).unwrap(), expected);
        assert_eq!(
            timestamp_micros(time + Duration::from_nanos(999)).unwrap(),
            expected
        );
    }
}

#[test]
fn utc_timestamps_floor_to_milliseconds() {
    // Cloud Storage renders three fractional digits (observed 2026-10-31); the stored
    // microseconds are unchanged and only the rendering floors.
    for (micros, expected) in [
        (0_i64, "1970-01-01T00:00:00.000Z"),
        (1, "1970-01-01T00:00:00.000Z"),
        (123_000, "1970-01-01T00:00:00.123Z"),
        (123_400, "1970-01-01T00:00:00.123Z"),
        (999_999, "1970-01-01T00:00:00.999Z"),
        (-1, "1969-12-31T23:59:59.999Z"),
        (-123_000, "1969-12-31T23:59:59.877Z"),
        (-123_400, "1969-12-31T23:59:59.876Z"),
        (-999_999, "1969-12-31T23:59:59.000Z"),
    ] {
        let duration = Duration::from_micros(micros.unsigned_abs());
        let time = if micros < 0 {
            UNIX_EPOCH - duration
        } else {
            UNIX_EPOCH + duration
        };
        assert_eq!(timestamp(time).unwrap(), expected);
        assert_eq!(
            timestamp(time + Duration::from_nanos(100)).unwrap(),
            expected
        );
    }
    for millis in [-62_167_219_200_000_i64, 253_402_300_799_999] {
        let Some(time) = system_time_or_unrepresentable(millis) else {
            continue;
        };
        assert!(timestamp(time + Duration::from_micros(999)).is_ok());
    }
    for millis in [-62_167_219_200_000_i64, 253_402_300_800_000] {
        let Some(time) = system_time_or_unrepresentable(millis) else {
            continue;
        };
        let invalid = if millis < 0 {
            time - Duration::from_nanos(100)
        } else {
            time
        };
        assert!(timestamp(invalid).is_err());
    }
}

/// Windows SystemTime starts in 1601, so earlier instants cannot even be
/// constructed there; every other platform must represent the whole range.
fn system_time_or_unrepresentable(millis: i64) -> Option<SystemTime> {
    let duration = Duration::from_millis(millis.unsigned_abs());
    let time = if millis < 0 {
        UNIX_EPOCH.checked_sub(duration)
    } else {
        UNIX_EPOCH.checked_add(duration)
    };
    assert!(time.is_some() || cfg!(windows), "{millis}");
    time
}

#[test]
fn bkt_id_002_etag_encodes_only_the_metageneration() {
    let original = record();
    assert_eq!(resource(&original)["etag"], "CAE=");
    let mut changed = original.clone();
    changed.metageneration = 300;
    assert_eq!(resource(&changed)["etag"], "CKwC");
    // The encoding carries no incarnation, so by inference a recreated bucket repeats its etag.
    changed = original.clone();
    changed.time_created += Duration::from_millis(1);
    changed.updated += Duration::from_millis(1);
    assert_eq!(resource(&changed)["etag"], resource(&original)["etag"]);
}

#[test]
fn bkt_lst_001_response_omits_empty_items_and_absent_token() {
    assert_eq!(
        bucket_list_with_profile(
            &[],
            None,
            "http://localhost",
            Projection::NoAcl,
            CompatProfile::Native
        )
        .unwrap(),
        json!({"kind":"storage#buckets"})
    );
    let value = bucket_list_with_profile(
        &[record()],
        Some("opaque"),
        "http://localhost:4443",
        Projection::NoAcl,
        CompatProfile::Native,
    )
    .unwrap();
    assert_eq!(value["nextPageToken"], "opaque");
    assert_eq!(value["items"], json!([resource(&record())]));
    assert!(value.get("unreachable").is_none());
}

#[test]
fn bkt_lst_002_tokens_round_trip_scope_and_query_cursor() {
    let token = encode_page_token("project-1", "test-", "test-bucket").unwrap();
    assert_eq!(
        decode_page_token(&token, "project-1", "test-").unwrap(),
        "test-bucket"
    );
    assert!(decode_page_token(&token, "project-2", "test-").is_err());
    assert!(decode_page_token(&token, "project-1", "").is_err());
    let BucketRequest::List(params) = request(
        Method::GET,
        &format!("/storage/v1/b?project=project-1&prefix=test-&pageToken={token}&maxResults=2"),
    )
    .unwrap() else {
        panic!("list");
    };
    assert_eq!(params.start_after.as_deref(), Some("test-bucket"));
    assert_eq!(params.max_results, 2);
    assert!(encode_page_token("project-1", "other-", "test-bucket").is_err());
    assert!(encode_page_token("", "", "abc").is_err());
    assert!(encode_page_token("p", "", "Bad").is_err());
    let token = encode_page_token("プロジェクト", "", "abc").unwrap();
    assert_eq!(
        decode_page_token(&token, "プロジェクト", "").unwrap(),
        "abc"
    );
}

#[test]
fn bkt_lst_002_token_tampering_and_invalid_shapes() {
    let token = encode_page_token("p", "", "abc").unwrap();
    for index in 0..token.len() {
        let mut altered = token.as_bytes().to_vec();
        altered[index] = if altered[index] == b'0' { b'1' } else { b'0' };
        let altered = String::from_utf8(altered).unwrap();
        assert!(
            decode_page_token(&altered, "p", "").is_err(),
            "byte {index}"
        );
    }
    for invalid in [
        "".to_owned(),
        "abc".to_owned(),
        "ab.0".to_owned(),
        "zz.0000000000000000".to_owned(),
        "é.0000000000000000".to_owned(),
        "a".repeat(4097),
    ] {
        assert_eq!(
            ApiError::from(decode_page_token(&invalid, "p", "").unwrap_err()).reason(),
            "invalidParameter"
        );
    }
    assert_matches!(
        request(Method::GET, "/storage/v1/b?project=p&pageToken="),
        Ok(BucketRequest::List(ListParams {
            start_after: None,
            ..
        }))
    );
}

#[tokio::test]
async fn bkt_err_001_envelope_content_type_and_catalog_mappings() {
    for (catalog, status, reason) in [
        (
            CatalogError::AlreadyExists,
            StatusCode::CONFLICT,
            "conflict",
        ),
        (CatalogError::NotFound, StatusCode::NOT_FOUND, "notFound"),
        (CatalogError::NotEmpty, StatusCode::CONFLICT, "conflict"),
        (
            CatalogError::PreconditionFailed,
            StatusCode::PRECONDITION_FAILED,
            "conditionNotMet",
        ),
        (
            CatalogError::Unavailable("secret database path".into()),
            StatusCode::SERVICE_UNAVAILABLE,
            "backendError",
        ),
    ] {
        let error = ApiError::from(catalog);
        assert_eq!(error.status(), status);
        assert_eq!(error.reason(), reason);
        let response = error.into_response();
        assert_eq!(response.status(), status);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/json; charset=UTF-8"
        );
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["error"]["code"], status.as_u16());
        assert_eq!(value["error"]["errors"][0]["reason"], reason);
        assert_eq!(value["error"]["errors"][0]["domain"], "global");
        assert_eq!(
            value["error"]["errors"][0]["message"],
            value["error"]["message"]
        );
        assert_eq!(value["error"]["errors"].as_array().unwrap().len(), 1);
        assert!(
            !String::from_utf8(bytes.to_vec())
                .unwrap()
                .contains("secret")
        );
    }
    let error = ApiError::invalid_argument("a \"quoted\" message\nline");
    assert_eq!(
        serde_json::from_str::<Value>(&error.value().to_string()).unwrap()["error"]["message"],
        error.message()
    );
}

struct Frames {
    frames: VecDeque<Result<Frame<Bytes>, &'static str>>,
}

impl Body for Frames {
    type Data = Bytes;
    type Error = &'static str;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        Poll::Ready(self.frames.pop_front())
    }
}

#[tokio::test]
async fn bkt_body_001_empty_exact_cap_multiframe_and_trailers() {
    assert!(
        read_body(Empty::<Bytes>::new(), 0)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        read_body(Full::new(Bytes::from_static(b"1234")), 4)
            .await
            .unwrap(),
        b"1234"
    );
    let frames = Frames {
        frames: [
            Ok(Frame::data(Bytes::from_static(b"12"))),
            Ok(Frame::trailers(hyper::HeaderMap::new())),
            Ok(Frame::data(Bytes::from_static(b"34"))),
        ]
        .into(),
    };
    assert_eq!(read_body(frames, 4).await.unwrap(), b"1234");
    let chunks = Bytes::from_static(b"12").chain(Bytes::from_static(b"34"));
    assert_eq!(read_body(Full::new(chunks), 4).await.unwrap(), b"1234");
}

#[tokio::test]
async fn bkt_body_001_rejects_oversize_and_read_errors() {
    for cap in [0, 3] {
        let error = ApiError::from(
            read_body(Full::new(Bytes::from_static(b"1234")), cap)
                .await
                .unwrap_err(),
        );
        assert_eq!(error.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(error.reason(), "uploadTooLarge");
    }
    let frames = Frames {
        frames: [
            Ok(Frame::data(Bytes::from_static(b"12"))),
            Ok(Frame::data(Bytes::from_static(b"345"))),
            Err("must not poll after overflow"),
        ]
        .into(),
    };
    assert_eq!(
        ApiError::from(read_body(frames, 4).await.unwrap_err()).status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let frames = Frames {
        frames: [
            Ok(Frame::data(Bytes::from_static(b"12"))),
            Err("transport failed"),
        ]
        .into(),
    };
    assert_eq!(
        ApiError::from(read_body(frames, 4).await.unwrap_err()).reason(),
        "badRequest"
    );
}

/// Every bucket read answers with this resource, so pin its whole JSON text for both profiles,
/// a first and a later metageneration, and with and without labels.
#[test]
fn bucket_resource_json_keeps_its_bytes() {
    let created = std::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, 123_456_789);
    // The fake-gcs-server profile leaves labels out and answers its own ETag until the first
    // metadata update, as that server does.
    for (profile, metageneration, labeled, expected) in [
        (
            CompatProfile::Native,
            1,
            false,
            r#"{"kind":"storage#bucket","selfLink":"http://localhost:4443/storage/v1/b/golden-bucket","id":"golden-bucket","name":"golden-bucket","projectNumber":"641772831285","generation":"1700000000123456789","metageneration":"1","location":"US","storageClass":"STANDARD","etag":"CAE=","timeCreated":"2023-11-14T22:13:20.123Z","updated":"2023-11-14T22:13:20.123Z","iamConfiguration":{"bucketPolicyOnly":{"enabled":false},"uniformBucketLevelAccess":{"enabled":false},"publicAccessPrevention":"inherited"},"locationType":"multi-region","rpo":"DEFAULT"}"#,
        ),
        (
            CompatProfile::Native,
            1,
            true,
            r#"{"kind":"storage#bucket","selfLink":"http://localhost:4443/storage/v1/b/golden-bucket","id":"golden-bucket","name":"golden-bucket","projectNumber":"641772831285","generation":"1700000000123456789","metageneration":"1","location":"US","storageClass":"STANDARD","etag":"CAE=","timeCreated":"2023-11-14T22:13:20.123Z","updated":"2023-11-14T22:13:20.123Z","iamConfiguration":{"bucketPolicyOnly":{"enabled":false},"uniformBucketLevelAccess":{"enabled":false},"publicAccessPrevention":"inherited"},"locationType":"multi-region","rpo":"DEFAULT","labels":{"env":"test"}}"#,
        ),
        (
            CompatProfile::Native,
            2,
            false,
            r#"{"kind":"storage#bucket","selfLink":"http://localhost:4443/storage/v1/b/golden-bucket","id":"golden-bucket","name":"golden-bucket","projectNumber":"641772831285","generation":"1700000000123456789","metageneration":"2","location":"US","storageClass":"STANDARD","etag":"CAI=","timeCreated":"2023-11-14T22:13:20.123Z","updated":"2023-11-14T22:14:20.123Z","iamConfiguration":{"bucketPolicyOnly":{"enabled":false},"uniformBucketLevelAccess":{"enabled":false},"publicAccessPrevention":"inherited"},"locationType":"multi-region","rpo":"DEFAULT"}"#,
        ),
        (
            CompatProfile::Native,
            2,
            true,
            r#"{"kind":"storage#bucket","selfLink":"http://localhost:4443/storage/v1/b/golden-bucket","id":"golden-bucket","name":"golden-bucket","projectNumber":"641772831285","generation":"1700000000123456789","metageneration":"2","location":"US","storageClass":"STANDARD","etag":"CAI=","timeCreated":"2023-11-14T22:13:20.123Z","updated":"2023-11-14T22:14:20.123Z","iamConfiguration":{"bucketPolicyOnly":{"enabled":false},"uniformBucketLevelAccess":{"enabled":false},"publicAccessPrevention":"inherited"},"locationType":"multi-region","rpo":"DEFAULT","labels":{"env":"test"}}"#,
        ),
        (
            CompatProfile::FakeGcsServer,
            1,
            false,
            r#"{"kind":"storage#bucket","selfLink":"http://localhost:4443/storage/v1/b/golden-bucket","id":"golden-bucket","name":"golden-bucket","projectNumber":"0","metageneration":"1","location":"US-CENTRAL1","storageClass":"STANDARD","etag":"RVRhZw==","timeCreated":"2023-11-14T22:13:20.123Z","updated":"2023-11-14T22:13:20.123Z","iamConfiguration":{"bucketPolicyOnly":{"enabled":false},"uniformBucketLevelAccess":{"enabled":false},"publicAccessPrevention":"inherited"},"locationType":"region","versioning":{"enabled":false},"defaultEventBasedHold":false}"#,
        ),
        (
            CompatProfile::FakeGcsServer,
            1,
            true,
            r#"{"kind":"storage#bucket","selfLink":"http://localhost:4443/storage/v1/b/golden-bucket","id":"golden-bucket","name":"golden-bucket","projectNumber":"0","metageneration":"1","location":"US-CENTRAL1","storageClass":"STANDARD","etag":"RVRhZw==","timeCreated":"2023-11-14T22:13:20.123Z","updated":"2023-11-14T22:13:20.123Z","iamConfiguration":{"bucketPolicyOnly":{"enabled":false},"uniformBucketLevelAccess":{"enabled":false},"publicAccessPrevention":"inherited"},"locationType":"region","versioning":{"enabled":false},"defaultEventBasedHold":false}"#,
        ),
        (
            CompatProfile::FakeGcsServer,
            2,
            false,
            r#"{"kind":"storage#bucket","selfLink":"http://localhost:4443/storage/v1/b/golden-bucket","id":"golden-bucket","name":"golden-bucket","projectNumber":"0","metageneration":"2","location":"US-CENTRAL1","storageClass":"STANDARD","etag":"CAI=","timeCreated":"2023-11-14T22:13:20.123Z","updated":"2023-11-14T22:14:20.123Z","iamConfiguration":{"bucketPolicyOnly":{"enabled":false},"uniformBucketLevelAccess":{"enabled":false},"publicAccessPrevention":"inherited"},"locationType":"region","versioning":{"enabled":false},"defaultEventBasedHold":false}"#,
        ),
        (
            CompatProfile::FakeGcsServer,
            2,
            true,
            r#"{"kind":"storage#bucket","selfLink":"http://localhost:4443/storage/v1/b/golden-bucket","id":"golden-bucket","name":"golden-bucket","projectNumber":"0","metageneration":"2","location":"US-CENTRAL1","storageClass":"STANDARD","etag":"CAI=","timeCreated":"2023-11-14T22:13:20.123Z","updated":"2023-11-14T22:14:20.123Z","iamConfiguration":{"bucketPolicyOnly":{"enabled":false},"uniformBucketLevelAccess":{"enabled":false},"publicAccessPrevention":"inherited"},"locationType":"region","labels":{"env":"test"},"versioning":{"enabled":false},"defaultEventBasedHold":false}"#,
        ),
    ] {
        let mut bucket = crate::storage::test_fixtures::bucket("golden-bucket", "project-1");
        bucket.generation = Some(crate::object::Generation::for_test(
            1_700_000_000_123_456_789,
        ));
        bucket.time_created = created;
        bucket.metageneration = metageneration;
        bucket.updated = if metageneration > 1 {
            created + std::time::Duration::from_secs(60)
        } else {
            created
        };
        if labeled {
            bucket.labels.insert("env".into(), "test".into());
        }
        let resource = bucket_resource_with_profile(
            &bucket,
            "http://localhost:4443",
            Projection::NoAcl,
            profile,
        )
        .unwrap();
        assert_eq!(
            resource.to_string(),
            expected,
            "{profile:?} {metageneration} {labeled}"
        );
    }
}
