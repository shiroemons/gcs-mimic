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

#[test]
fn a_completion_names_the_customer_key_that_encrypts_the_object() {
    let mut encrypted = resource();
    encrypted["customerEncryption"] = json!({
        "encryptionAlgorithm": "AES256",
        "keySha256": "a2V5LWZpbmdlcnByaW50LWJ5dGVzLWZvci10ZXN0cw==",
    });
    let response = completed(&encrypted).unwrap();
    let headers = response.headers();
    assert_eq!(headers["x-goog-encryption-algorithm"], "AES256");
    assert_eq!(
        headers["x-goog-encryption-key-sha256"],
        "a2V5LWZpbmdlcnByaW50LWJ5dGVzLWZvci10ZXN0cw=="
    );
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

/// A stored key without its fingerprint cannot be named, so the completion is refused rather
/// than sent without the key headers.
#[test]
fn a_completion_whose_stored_key_lacks_a_field_is_unavailable() {
    let mut encrypted = resource();
    encrypted["customerEncryption"] = json!({"encryptionAlgorithm": "AES256"});
    let error = completed(&encrypted).unwrap_err();
    assert_eq!(error.status(), hyper::StatusCode::SERVICE_UNAVAILABLE);
}
