use super::*;
use http_body_util::Full;
use std::assert_matches;

use crate::base64::encode as base64;

mod failure;

fn encode(value: &serde_json::Value) -> String {
    base64(value.to_string().as_bytes())
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

// 2026-10-29T00:00:00Z
const NOW: u64 = 1_793_232_000;

fn sdk_fields() -> BTreeMap<String, String> {
    fields(&[
        ("key", "post.txt"),
        ("x-goog-algorithm", "GOOG4-RSA-SHA256"),
        (
            "x-goog-credential",
            "a@example.invalid/20261029/auto/storage/goog4_request",
        ),
        ("x-goog-date", "20261029T000000Z"),
        ("x-goog-signature", "00"),
        ("policy", "ignored"),
    ])
}

fn sdk_conditions() -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({"bucket": "b"}),
        serde_json::json!({"key": "post.txt"}),
        serde_json::json!({"x-goog-date": "20261029T000000Z"}),
        serde_json::json!({"x-goog-credential": "a@example.invalid/20261029/auto/storage/goog4_request"}),
        serde_json::json!({"x-goog-algorithm": "GOOG4-RSA-SHA256"}),
    ]
}

fn policy(expiration: &str, conditions: Vec<serde_json::Value>) -> String {
    encode(&serde_json::json!({"expiration": expiration, "conditions": conditions}))
}

fn details(error: Error) -> (StatusCode, &'static str, String) {
    (error.status(), error.code.as_str(), error.message)
}

/// Checks `encoded` as the policy of a form with these fields and their credentials, and
/// returns its content-length-range as `(min, max)`.
fn check(
    encoded: &str,
    fields: &BTreeMap<String, String>,
    bucket: &str,
    now: SystemTime,
    signed_at: Option<SystemTime>,
) -> Result<Option<(u64, u64)>, Error> {
    let credentials = PolicyForm::select(fields).unwrap().unwrap().credentials;
    let policy = PolicyForm {
        document: encoded,
        credentials,
    };
    check_policy(&policy, fields, bucket, now, signed_at)
        .map(|range| range.map(|range| (range.min(), range.max())))
}

#[test]
fn policy_accepts_go_and_ruby_sdk_documents_with_any_utc_offset() {
    for expiration in [
        "2026-10-29T00:05:00Z",
        "2026-10-29T09:05:00+09:00",
        "20261029T000500Z",
    ] {
        let encoded = policy(expiration, sdk_conditions());
        assert_eq!(
            check(&encoded, &sdk_fields(), "b", at(NOW), None).unwrap(),
            None,
            "{expiration}"
        );
    }
}

#[test]
fn policy_accepts_the_cpp_sdk_nanosecond_expiration() {
    // google-cloud-cpp 3.13.0 writes the expiration with nanoseconds.
    let encoded = policy("2026-10-29T00:05:00.766459053Z", sdk_conditions());
    assert_eq!(
        check(&encoded, &sdk_fields(), "b", at(NOW), None).unwrap(),
        None
    );
}

#[test]
fn verified_policy_uses_the_signed_url_validity_window() {
    let seven_days = "2026-11-05T00:00:00Z";
    let encoded = policy(seven_days, sdk_conditions());
    let fields = sdk_fields();
    check(&encoded, &fields, "b", at(NOW), Some(at(NOW))).unwrap();
    check(&encoded, &fields, "b", at(NOW - 900), Some(at(NOW))).unwrap();
    // The permissive profile ignores credentials, so only the policy expiration applies.
    let beyond = policy("2026-11-05T00:00:01Z", sdk_conditions());
    check(&beyond, &fields, "b", at(NOW), None).unwrap();
    for (encoded, now, expected) in [
        (&beyond, NOW, "no more than 7 days"),
        (&encoded, NOW - 901, "Policy not yet valid"),
    ] {
        let (status, code, message) =
            details(check(encoded, &fields, "b", at(now), Some(at(NOW))).unwrap_err());
        assert_eq!(
            (status, code),
            (StatusCode::BAD_REQUEST, "InvalidPolicyDocument")
        );
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn policy_rejects_expiry_at_the_exact_instant_and_malformed_documents() {
    let encoded = policy("2026-10-29T00:00:00Z", sdk_conditions());
    let (status, code, message) =
        details(check(&encoded, &sdk_fields(), "b", at(NOW), None).unwrap_err());
    assert_eq!(
        (status, code),
        (StatusCode::BAD_REQUEST, "InvalidPolicyDocument")
    );
    assert!(message.contains("Policy expired"), "{message}");
    check(&encoded, &sdk_fields(), "b", at(NOW - 1), None).unwrap();
    // Sub-microsecond digits are floored, so they cannot keep a policy alive at its instant.
    let floored = policy("2026-10-29T00:00:00.000000999Z", sdk_conditions());
    let (_, _, message) = details(check(&floored, &sdk_fields(), "b", at(NOW), None).unwrap_err());
    assert!(message.contains("Policy expired"), "{message}");
    for encoded in [
        "not base64".to_owned(),
        encode(
            &serde_json::json!({"expiration": "2026-10-30T00:00:00.0000000001Z", "conditions": []}),
        ),
        base64(b"[]"),
        encode(&serde_json::json!({"conditions": []})),
        encode(&serde_json::json!({"expiration": "tomorrow", "conditions": []})),
        encode(&serde_json::json!({"expiration": "2026-10-30T00:00:00Z"})),
        encode(
            &serde_json::json!({"expiration": "2026-10-30T00:00:00Z", "conditions": [], "extra": 1}),
        ),
    ] {
        assert_eq!(
            check(&encoded, &sdk_fields(), "b", at(NOW), None)
                .unwrap_err()
                .code
                .as_str(),
            "InvalidPolicyDocument",
            "{encoded}"
        );
    }
}

#[test]
fn policy_enforces_eq_starts_with_bucket_and_field_coverage() {
    let expiration = "2026-10-30T00:00:00Z";
    let mut form = sdk_fields();
    form.insert("content-type".into(), "image/png".into());
    form.insert("x-goog-meta-owner".into(), "alice".into());
    let mut conditions = sdk_conditions();
    conditions.push(serde_json::json!([
        "starts-with",
        "$Content-Type",
        "image/"
    ]));
    conditions.push(serde_json::json!(["eq", "$x-goog-meta-owner", "alice"]));
    check(
        &policy(expiration, conditions.clone()),
        &form,
        "b",
        at(NOW),
        None,
    )
    .unwrap();
    let cases: Vec<(Vec<serde_json::Value>, &str, &str)> = vec![
        // A different bucket target fails the bucket condition.
        (conditions.clone(), "other", "Policy condition failed"),
        // A field with no condition is rejected.
        (
            conditions[..conditions.len() - 1].to_vec(),
            "b",
            "x-goog-meta-owner has no policy condition",
        ),
        // A condition naming an absent field is rejected.
        (
            [
                conditions.clone(),
                vec![serde_json::json!(["eq", "$cache-control", "no-cache"])],
            ]
            .concat(),
            "b",
            "Missing key: cache-control",
        ),
        // starts-with is a prefix match, and eq is exact.
        (
            [
                conditions[..5].to_vec(),
                vec![
                    serde_json::json!(["starts-with", "$content-type", "text/"]),
                    serde_json::json!({"x-goog-meta-owner": "alice"}),
                ],
            ]
            .concat(),
            "b",
            "Policy condition failed",
        ),
        (
            [
                conditions[..6].to_vec(),
                vec![serde_json::json!({"x-goog-meta-owner": "Alice"})],
            ]
            .concat(),
            "b",
            "Policy condition failed",
        ),
        // A bucket condition is always required.
        (conditions[1..].to_vec(), "b", "requires a bucket condition"),
        // Unknown operators are not silently accepted.
        (
            [
                conditions.clone(),
                vec![serde_json::json!(["ends-with", "$key", "txt"])],
            ]
            .concat(),
            "b",
            "Unsupported policy condition",
        ),
    ];
    for (conditions, bucket, expected) in cases {
        let error = check(
            &policy(expiration, conditions),
            &form,
            bucket,
            at(NOW),
            None,
        )
        .unwrap_err();
        assert_eq!(error.code.as_str(), "InvalidPolicyDocument");
        assert!(error.message.contains(expected), "{}", error.message);
    }
}

/// Each condition is parsed and checked before the next one is read, so the first bad
/// condition names the error whichever way it is bad.
#[test]
fn an_earlier_failed_condition_is_reported_before_a_later_unsupported_one() {
    let expiration = "2026-10-30T00:00:00Z";
    let failed = serde_json::json!({"key": "other.txt"});
    let unsupported = serde_json::json!(["ends-with", "$key", "txt"]);
    for (conditions, expected) in [
        (
            vec![failed.clone(), unsupported.clone()],
            "Policy condition failed: [\"eq\", \"$key\", \"other.txt\"]",
        ),
        (
            vec![unsupported, failed],
            "Unsupported policy condition [\"ends-with\",\"$key\",\"txt\"].",
        ),
    ] {
        let conditions = [sdk_conditions(), conditions].concat();
        let (status, code, message) = details(
            check(
                &policy(expiration, conditions),
                &sdk_fields(),
                "b",
                at(NOW),
                None,
            )
            .unwrap_err(),
        );
        assert_eq!(
            (status, code),
            (StatusCode::BAD_REQUEST, "InvalidPolicyDocument")
        );
        assert!(message.ends_with(expected), "{message}");
    }
}

#[test]
fn policy_reads_one_content_length_range_and_it_covers_content_length() {
    let expiration = "2026-10-30T00:00:00Z";
    let mut form = sdk_fields();
    form.insert("content-length".into(), "5".into());
    let mut conditions = sdk_conditions();
    conditions.push(serde_json::json!(["content-length-range", 1, 10]));
    assert_eq!(
        check(
            &policy(expiration, conditions.clone()),
            &form,
            "b",
            at(NOW),
            None,
        )
        .unwrap(),
        Some((1, 10))
    );
    for range in [
        serde_json::json!(["content-length-range", 10, 1]),
        serde_json::json!(["content-length-range", -1, 1]),
        serde_json::json!(["content-length-range", "1", "2"]),
        serde_json::json!(["content-length-range", 1, 2]),
    ] {
        let conditions = [conditions.clone(), vec![range.clone()]].concat();
        assert_eq!(
            check(&policy(expiration, conditions), &form, "b", at(NOW), None,)
                .unwrap_err()
                .code
                .as_str(),
            "InvalidPolicyDocument",
            "{range}"
        );
    }
}

fn form(pairs: &[(&str, &str)], filename: Option<&str>) -> Form {
    Form {
        fields: fields(pairs),
        filename: filename.map(str::to_owned),
    }
}

#[test]
fn plan_maps_documented_fields_and_rejects_unsupported_ones() {
    let documented = form(
        &[
            ("key", "uploads/${filename}"),
            ("bucket", "b"),
            ("content-type", "text/plain"),
            ("cache-control", "no-cache"),
            ("content-disposition", "inline"),
            ("content-encoding", "identity"),
            ("x-goog-custom-time", "2026-10-20T01:02:03Z"),
            ("x-goog-meta-owner", "alice"),
            ("success_action_status", "201"),
        ],
        Some("photo.png"),
    );
    let planned = plan(&documented, "b").unwrap();
    assert_eq!(planned.name, "uploads/photo.png");
    assert_eq!(planned.content_type, "text/plain");
    assert_eq!(
        planned.metadata.cache_control,
        Patch::Set("no-cache".into())
    );
    assert_eq!(
        planned.metadata.metadata,
        MapPatch::Merge(BTreeMap::from([("owner".into(), Some("alice".into()))]))
    );
    assert_matches!(planned.success, Success::Created);
    let minimal = form(&[("key", "a")], None);
    let defaults = plan(&minimal, "b").unwrap();
    assert_eq!(defaults.content_type, "application/octet-stream");
    assert_matches!(defaults.success, Success::NoContent);
    let redirecting = form(
        &[
            ("key", "a"),
            (
                "success_action_redirect",
                "https://example.invalid/done?x=1",
            ),
            ("success_action_status", "201"),
        ],
        None,
    );
    let redirect = plan(&redirecting, "b").unwrap();
    assert_matches!(redirect.success, Success::Redirect(url) if url == "https://example.invalid/done?x=1");
    for (pairs, filename) in [
        (vec![("key", "")], None),
        (vec![("key", "${filename}")], None),
        (vec![("key", "${filename}")], Some("")),
        (vec![("key", "a"), ("bucket", "other")], None),
        (vec![("key", "a"), ("acl", "public-read")], None),
        (
            vec![("key", "a"), ("expires", "2026-10-30T00:00:00Z")],
            None,
        ),
        (
            vec![("key", "a"), ("googleaccessid", "x"), ("signature", "y")],
            None,
        ),
        (vec![("key", "a"), ("x-ignore-me", "y")], None),
        (vec![("key", "a"), ("x-goog-meta-", "y")], None),
        (vec![("key", "a"), ("success_action_status", "202")], None),
        (
            vec![("key", "a"), ("success_action_redirect", "/relative")],
            None,
        ),
        (vec![("key", "a"), ("content-length", "-1")], None),
        (
            vec![("key", "a"), ("x-goog-custom-time", "yesterday")],
            None,
        ),
        (vec![("key", "a"), ("cache-control", "a\r\nb")], None),
        (vec![("key", "a"), ("x-goog-signature", "00")], None),
        (vec![("key", "a"), ("policy", "e30=")], None),
    ] {
        let error = plan(&form(&pairs, filename), "b").err();
        assert_eq!(
            error.map(|error| error.status()),
            Some(StatusCode::BAD_REQUEST),
            "{pairs:?}"
        );
    }
}

#[test]
fn disposition_reads_quoted_names_and_filenames_case_insensitively() {
    let parse = |value: &str| {
        let mut headers = HeaderMap::new();
        headers.insert("content-disposition", value.parse().unwrap());
        disposition(&headers)
    };
    assert_eq!(
        parse("form-data; name=\"Content-Type\"").unwrap(),
        PartName {
            name: "content-type".into(),
            filename: None
        }
    );
    assert_eq!(
        parse("Form-Data; name=file; filename=\"a \\\"b\\\";c.txt\"").unwrap(),
        PartName {
            name: "file".into(),
            filename: Some("a \"b\";c.txt".into())
        }
    );
    for value in [
        "attachment; name=\"key\"",
        "form-data",
        "form-data; name=\"\"",
        "form-data; name=\"key",
        "form-data; name=\"a\"; name=\"b\"",
        "form-data; name=\"a\" junk",
        "form-data; name=\"file\"; filename*=UTF-8''a.txt",
    ] {
        assert!(parse(value).is_err(), "{value}");
    }
}

async fn parse_form(body: &'static str) -> Result<(Form, Vec<u8>), Error> {
    let mut parser = Multipart::new(
        Full::new(Bytes::from_static(body.as_bytes())),
        &"b".parse()?,
    );
    let form = read_form(&mut parser).await?;
    let mut file = Vec::new();
    while let Some(chunk) = parser.next_chunk().await? {
        file.extend_from_slice(&chunk);
    }
    Ok((form, file))
}

#[tokio::test]
async fn form_reader_stops_at_the_file_part_and_bounds_fields() {
    let (form, file) = parse_form(
        "--b\r\nContent-Disposition: form-data; name=\"Key\"\r\n\r\npost.txt\r\n--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"post.txt\"\r\nContent-Type: application/octet-stream\r\n\r\nposted\r\n--b--\r\n",
    )
    .await
    .unwrap();
    assert_eq!(
        form,
        Form {
            fields: fields(&[("key", "post.txt")]),
            filename: Some("post.txt".into())
        }
    );
    assert_eq!(file, b"posted");
    for body in [
        // No file part.
        "--b\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\na\r\n--b--\r\n",
        // Duplicate field.
        "--b\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\na\r\n--b\r\nContent-Disposition: form-data; name=\"KEY\"\r\n\r\nb\r\n--b\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\nx\r\n--b--\r\n",
        // A part without Content-Disposition.
        "--b\r\nContent-Type: text/plain\r\n\r\na\r\n--b--\r\n",
    ] {
        assert_eq!(
            parse_form(body).await.unwrap_err().status(),
            StatusCode::BAD_REQUEST
        );
    }
    let file = "\r\n--b\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\nx\r\n--b--\r\n";
    let head = "--b\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\n";
    let charged = "key".len() + FIELD_ENTRY_CHARGE;
    // One field may take the whole budget, far above the former 64 KiB per field.
    let exact = format!("{head}{}{file}", "x".repeat(FORM_CAP - charged));
    let boundary = "b".parse().unwrap();
    let mut parser = Multipart::new(Full::new(Bytes::from(exact)), &boundary);
    assert_eq!(
        read_form(&mut parser).await.unwrap().fields["key"].len(),
        FORM_CAP - charged
    );
    let long = format!("{head}{}{file}", "x".repeat(FORM_CAP - charged + 1));
    let mut parser = Multipart::new(Full::new(Bytes::from(long)), &boundary);
    assert!(
        read_form(&mut parser)
            .await
            .unwrap_err()
            .message
            .contains("limited to")
    );
}

#[tokio::test]
async fn empty_fields_cannot_grow_the_form_past_its_memory_budget() {
    let form = |count: usize| {
        let mut body = String::new();
        for index in 0..count {
            body.push_str(&format!(
                "--b\r\nContent-Disposition: form-data; name=\"x-goog-meta-{index:06}\"\r\n\r\n\r\n"
            ));
        }
        body.push_str("--b\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\nx\r\n--b--\r\n");
        Multipart::new(Full::new(Bytes::from(body)), &"b".parse().unwrap())
    };
    // Each entry costs its name and map entry although its value is empty.
    let charge = "x-goog-meta-000000".len() + FIELD_ENTRY_CHARGE;
    let fitting = FORM_CAP / charge;
    assert_eq!(
        read_form(&mut form(fitting)).await.unwrap().fields.len(),
        fitting
    );
    assert!(
        read_form(&mut form(fitting + 1))
            .await
            .unwrap_err()
            .message
            .contains("limited to")
    );
}

#[test]
fn base64_decoder_is_strict_about_padding() {
    assert_eq!(decode_base64("e30=").unwrap(), b"{}");
    assert_eq!(decode_base64("YQ==").unwrap(), b"a");
    assert_eq!(decode_base64("YWJj").unwrap(), b"abc");
    for raw in ["", "YQ", "Y===", "YQ==YWJj", "Y=Q=", "YW*j"] {
        assert!(decode_base64(raw).is_none(), "{raw}");
    }
}
