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
