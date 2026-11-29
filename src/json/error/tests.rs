use super::*;
use crate::{
    auth::AuthFailure, bucket::CatalogError, cause::BackendFailure, object::ObjectError,
    storage::failure::test_support::denied,
};

mod domain;
mod golden;

#[test]
fn a_long_malformed_body_is_not_quoted_back() {
    let parse = |input: &[u8]| {
        let cause = serde_json::from_slice::<serde_json::Value>(input).unwrap_err();
        parse_error(input, &cause)
    };
    assert!(parse(b"{\"a\":}").message.contains("{\"a\":}\n"));
    let mut long = vec![b' '; QUOTED_BODY_LIMIT];
    long.push(b'x');
    let error = parse(&long);
    assert!(error.message.len() < 1024, "{}", error.message.len());
    // The bare-key form walks the body by character before it can report anything.
    let mut bare = vec![b'x'; QUOTED_BODY_LIMIT];
    bare.push(b'x');
    assert!(parse(&bare).message.len() < 1024);
}

/// Every error enum renders a refused permission as the documented 403 `forbidden` reason
/// with the message naming the principal and the permission.
#[test]
fn denials_keep_the_forbidden_reason_and_name_the_principal_and_permission() {
    let message = "viewer@example.invalid does not have storage.buckets.get access to the Google Cloud Storage bucket. Permission 'storage.buckets.get' denied on resource (or it may not exist).";
    let viewer = || denied(Some("viewer@example.invalid"));
    for error in [
        ApiError::from(AuthFailure::Denied(viewer())),
        ApiError::from(CatalogError::Denied(viewer())),
        ApiError::from(ObjectError::Denied(viewer())),
    ] {
        assert_eq!(
            error.value(),
            json!({"error": {"code": 403, "message": message,
                "errors": [{"message": message, "domain": "global", "reason": "forbidden"}]}})
        );
        assert_eq!(error.denied, Some(viewer()));
    }
    // Refusals that no permission names keep the documented example message.
    for error in [
        ApiError::from(AuthFailure::Forbidden),
        ApiError::from(CatalogError::Forbidden),
        ApiError::from(ObjectError::Forbidden),
    ] {
        assert_eq!(
            (error.status, error.reason),
            (StatusCode::FORBIDDEN, "forbidden")
        );
        assert_eq!(error.message, "Forbidden");
        assert_eq!(error.denied, None);
    }
}

#[test]
fn an_anonymous_caller_gets_401_required_naming_the_permission_it_lacks() {
    let anonymous = ApiError::from(CatalogError::Denied(denied(None))).for_anonymous_caller();
    let message = "Anonymous caller does not have storage.buckets.get access to the Google Cloud Storage bucket. Permission 'storage.buckets.get' denied on resource (or it may not exist).";
    assert_eq!(
        anonymous.value(),
        json!({"error": {"code": 401, "message": message, "errors": [{"message": message,
            "domain": "global", "reason": "required", "locationType": "header",
            "location": "Authorization"}]}})
    );
    // Another 403, or a refusal naming a stored principal, keeps the documented example.
    let login_required = ApiError::from(AuthFailure::LoginRequired);
    for error in [
        ApiError::from(ObjectError::LockedRetention),
        ApiError::from(ObjectError::Denied(denied(Some(
            "snapshot@example.invalid",
        )))),
    ] {
        let error = error.for_anonymous_caller();
        assert_eq!(error.value(), login_required.value());
    }
}

#[test]
fn json_parse_errors_quote_the_input_with_a_caret_like_cloud_storage() {
    let parse = |input: &str| {
        let cause = serde_json::from_slice::<Value>(input.as_bytes()).unwrap_err();
        parse_error(input.as_bytes(), &cause)
    };
    let error = parse("{not json");
    assert_eq!((error.status.as_u16(), error.reason), (400, "invalid"));
    assert_eq!(
        error.message,
        "Parse Error: Expected : between key:value pair.\n{not json\n     ^"
    );
    assert_eq!(
        parse("{oops").message,
        "Parse Error: Unexpected end of string. Expected : between key:value pair.\noops\n    ^"
    );
    assert_eq!(
        parse("{ ").message,
        "Parse Error: Unexpected end of string. Expected an object key or }.\n\n^"
    );
}

#[tokio::test]
async fn catalog_backend_errors_keep_bucket_guidance_and_safe_envelope() {
    use http_body_util::BodyExt;

    let generic = "Bucket catalog is unavailable";
    for (cause, message) in [
        (
            CatalogError::Unavailable("catalog is closed".into()),
            generic,
        ),
        (
            CatalogError::Unavailable(BackendFailure::CatalogClosed.into()),
            "Bucket catalog is unavailable: catalog is closed; wait for the server to restart before retrying",
        ),
        (
            CatalogError::Io(std::io::ErrorKind::PermissionDenied.into()),
            generic,
        ),
        (
            CatalogError::NewerSchema {
                version: 99,
                supported: 50,
            },
            generic,
        ),
        (
            CatalogError::Corrupt("/secret token=private".into()),
            generic,
        ),
    ] {
        let error = ApiError::from(cause);
        assert!(!error.message.contains("Object storage"));
        assert_eq!(error.message, message);
        let response = error.into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/json; charset=UTF-8"
        );
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            NO_STORE_CACHE_CONTROL
        );
        assert_eq!(response.headers()[header::PRAGMA], "no-cache");
        assert_eq!(response.headers().len(), 3);
        let expected = json!({"error": {
            "code": 503,
            "message": message,
            "errors": [{"message": message, "domain": "global", "reason": "backendError"}]
        }});
        assert_eq!(
            response.into_body().collect().await.unwrap().to_bytes(),
            serde_json::to_string_pretty(&expected).unwrap()
        );
    }
}
