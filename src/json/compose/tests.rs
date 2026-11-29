use super::{ComposeRequest, parse_compose};
use crate::json::ApiError;
use crate::object::{MapPatch, Patch, WriteMode};
use hyper::StatusCode;
use serde_json::{Value, json};

fn parse(value: Value) -> Result<ComposeRequest, ApiError> {
    parse_compose(value.to_string().as_bytes(), "compose-bucket")
}

#[test]
fn compose_body_preserves_source_order_duplicates_generations_and_metadata() {
    let parsed = parse(json!({
        "kind": "storage#composeRequest",
        "sourceObjects": [
            {"name": "a/雪", "generation": "42", "objectPreconditions": {"ifGenerationMatch": 42}},
            {"name": "a/雪"}
        ],
        "deleteSourceObjects": false,
        "destination": {
            "bucket": "compose-bucket", "name": "destination", "kind": "storage#object",
            "contentType": "text/plain", "metadata": {"key": "value"}, "eventBasedHold": true,
            "md5Hash": "ignored", "crc32c": "ignored"
        }
    }))
    .unwrap();
    assert_eq!(parsed.sources.len(), 2);
    assert_eq!(parsed.sources[0].name, "a/雪");
    assert_eq!(parsed.sources[0].generation, Some(42));
    assert_eq!(parsed.sources[0].if_generation_match, Some(42));
    assert_eq!(parsed.sources[1].generation, None);
    assert_eq!(
        parsed.destination.content_type,
        Patch::Set("text/plain".into())
    );
    assert_eq!(parsed.destination.event_based_hold, Some(true));
    assert_eq!(parsed.destination.write, WriteMode::Replace);
    assert!(!parsed.delete_sources);
    assert_eq!(
        parsed.destination.metadata,
        MapPatch::Merge([("key".into(), Some("value".into()))].into())
    );
}

#[test]
fn compose_body_accepts_one_and_thirty_two_sources_and_empty_destination() {
    for count in [1, 32] {
        let parsed =
            parse(json!({"sourceObjects": vec![json!({"name": "source"}); count]})).unwrap();
        assert_eq!(parsed.sources.len(), count);
        assert_eq!(parsed.destination.content_type, Patch::Keep);
        assert!(!parsed.delete_sources);
    }
    assert!(
        parse(json!({"sourceObjects": [{"name": "source"}], "deleteSourceObjects": true}))
            .unwrap()
            .delete_sources
    );
    let defaults = parse(json!({"sourceObjects": [{"name": "source"}], "destination": null, "deleteSourceObjects": null})).unwrap();
    assert!(!defaults.delete_sources);
    assert_eq!(defaults.destination.content_type, Patch::Keep);
}

#[test]
fn compose_body_rejects_malformed_source_and_destination_shapes() {
    for body in [
        json!(null),
        json!([]),
        json!({}),
        json!({"sourceObjects": []}),
        json!({"sourceObjects": vec![json!({"name": "source"}); 33]}),
        json!({"sourceObjects": [null]}),
        json!({"sourceObjects": [{}]}),
        json!({"sourceObjects": [{"name": ""}]}),
        json!({"sourceObjects": [{"name": "source", "objectPreconditions": null}]}),
        json!({"sourceObjects": [{"name": "source"}], "destination": []}),
        json!({"sourceObjects": [{"name": "source"}], "destination": {"bucket": "other"}}),
        json!({"sourceObjects": [{"name": "source"}], "deleteSourceObjects": "false"}),
        json!({"sourceObjects": [{"name": "source"}], "kind": "storage#object"}),
    ] {
        let error = parse(body.clone()).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(
        parse_compose(b"{", "bucket").unwrap_err().reason(),
        "invalid"
    );
}

#[test]
fn compose_body_rejects_invalid_generation_values() {
    for invalid in [
        json!(-1),
        json!(false),
        json!(1.5),
        json!("+1"),
        json!("-1"),
        json!("9223372036854775808"),
    ] {
        for key in ["generation", "ifGenerationMatch"] {
            let mut source = json!({"name": "source"});
            if key == "generation" {
                source[key] = invalid.clone();
            } else {
                source["objectPreconditions"] = json!({key: invalid});
            }
            assert_eq!(
                parse(json!({"sourceObjects": [source]}))
                    .unwrap_err()
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
    }
    let source = parse(json!({"sourceObjects":[{"name":"source","generation":null}]})).unwrap();
    assert_eq!(source.sources[0].generation, None);
    assert!(parse(json!({"sourceObjects":[{"name":"source","objectPreconditions":{"ifGenerationMatch":null}}]})).is_err());
}

#[test]
fn compose_body_rejects_recognized_unsupported_and_unknown_semantics() {
    for body in [
        json!({"sourceObjects": [{"name": "source", "bucket": "other"}]}),
        json!({"sourceObjects": [{"name": "source", "objectPreconditions": {"ifMetagenerationMatch": "1"}}]}),
        json!({"sourceObjects": [{"name": "source"}], "destination": {"acl": []}}),
        json!({"sourceObjects": [{"name": "source"}], "destination": {"componentCount": 1}}),
        json!({"sourceObjects": [{"name": "source"}], "unknown": true}),
    ] {
        assert_eq!(
            parse(body.clone()).unwrap_err().status(),
            StatusCode::BAD_REQUEST,
            "{body}"
        );
    }
}

/// Taking `name` out of the destination leaves its other fields in request order, so the error
/// names the first unsupported one.
#[test]
fn the_first_unsupported_destination_field_in_request_order_is_named() {
    let parsed = parse(json!({
        "sourceObjects": [{"name": "source"}],
        "destination": {"name": "destination", "id": "x", "selfLink": "y"}
    }));
    assert_eq!(parsed, Err(ApiError::unsupported_object("id")));
}

#[test]
fn compose_body_checks_final_custom_metadata_size_before_transfer() {
    // Cloud Storage accepted custom metadata past its documented 8 KiB (recorded 2026-11-15), so
    // only the local bound on the encoded metadata refuses a destination.
    let body = |size| json!({"sourceObjects":[{"name":"source"}], "destination":{"metadata":{"k":"x".repeat(size)}}});
    assert!(parse(body(8192)).is_ok());
    assert_eq!(
        parse(body(40 * 1024)).unwrap_err().status(),
        StatusCode::BAD_REQUEST
    );
    assert!(
        parse(
            json!({"sourceObjects":[{"name":"source"}],"destination":{"metadata":{"removed":null}}})
        )
        .is_ok()
    );
}

/// The compose query refuses a malformed precondition and one the JSON policy does not admit in
/// the same words, and reads `-0` as 0, as the other JSON object routes do.
#[test]
fn compose_query_preconditions_share_one_wording_and_the_json_policy() {
    let route = |query: &str| {
        let uri = format!("/storage/v1/b/bucket/o/destination/compose?{query}");
        super::route(
            &hyper::Method::POST,
            &uri.parse().unwrap(),
            crate::profile::CompatProfile::Native,
        )
        .expect("compose route")
    };
    for key in ["ifGenerationMatch", "ifMetagenerationMatch"] {
        for value in [
            "-1",
            "-9223372036854775808",
            "+1",
            "x",
            "9223372036854775808",
        ] {
            let error = route(&format!("{key}={value}")).unwrap_err();
            assert_eq!(
                (error.status(), error.reason(), error.message()),
                (
                    StatusCode::BAD_REQUEST,
                    "invalidParameter",
                    format!("Invalid {key}").as_str()
                ),
                "{key}={value}"
            );
        }
    }
    let Ok(crate::json::ObjectRequest::Compose(params)) =
        route("ifGenerationMatch=-0&ifMetagenerationMatch=0")
    else {
        panic!("compose with zero preconditions was refused");
    };
    assert_eq!(params.conditions.if_generation_match, Some(0));
    assert_eq!(params.conditions.if_metageneration_match, Some(0));
}
