//! Customer-supplied encryption keys (CSEK), shared by the JSON, XML, gRPC and storage layers.
//!
//! Contract: <https://docs.cloud.google.com/storage/docs/encryption/customer-supplied-keys>
//! and the JSON/XML status-code references (checked 2026-10-29). Cloud Storage keeps only
//! the SHA-256 fingerprint of a key, so parsing drops the raw key as soon as the fingerprint
//! is verified. Object bytes are stored unencrypted on local disk: at-rest encryption is
//! Google infrastructure that this emulator simulates only through key enforcement.
//!
//! HTTP headers carry the key and fingerprint as Base64 text; Storage v2 carries raw bytes and
//! validates in another order (recorded 2026-11-15), so each transport has its own constructor.

use hyper::{HeaderMap, header::HeaderValue};

/// The only algorithm Cloud Storage accepts for customer-supplied keys.
pub(crate) const ALGORITHM: &str = "AES256";

/// Response headers identifying the key of an encrypted object's data, which the JSON and XML
/// APIs both send.
pub(crate) fn insert_response_headers(
    object: &crate::object::ObjectRecord,
    headers: &mut HeaderMap,
) {
    if let Some(sha256) = &object.customer_key_sha256 {
        insert_key_headers(sha256, headers);
    }
}

/// The response headers naming the key whose fingerprint is `sha256`, for an answer built from
/// a stored resource rather than an [`ObjectRecord`](crate::object::ObjectRecord).
pub(crate) fn insert_key_headers(sha256: &[u8; 32], headers: &mut HeaderMap) {
    headers.insert(
        "x-goog-encryption-algorithm",
        HeaderValue::from_static(ALGORITHM),
    );
    // Base64 always forms a valid header value; omitting the header is safer than
    // panicking if that ever changes.
    if let Ok(value) = HeaderValue::from_str(&crate::base64::encode(sha256)) {
        headers.insert("x-goog-encryption-key-sha256", value);
    }
}

/// The object a customer-supplied key belongs to, which selects the headers carrying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyRole {
    /// The key that encrypts (or decrypts) the addressed object, or the destination of a copy
    /// or rewrite: `x-goog-encryption-*`.
    Destination,
    /// The source object's key on copy and rewrite: `x-goog-copy-source-encryption-*`.
    Source,
}

impl KeyRole {
    /// The prefix every header of this role starts with, including headers that are not
    /// customer-supplied keys such as `x-goog-encryption-kms-key-name`.
    pub(crate) const fn prefix(self) -> &'static str {
        match self {
            Self::Destination => "x-goog-encryption-",
            Self::Source => "x-goog-copy-source-encryption-",
        }
    }

    /// The algorithm, key and key fingerprint headers, in that order.
    const fn header_names(self) -> [&'static str; 3] {
        match self {
            Self::Destination => [
                "x-goog-encryption-algorithm",
                "x-goog-encryption-key",
                "x-goog-encryption-key-sha256",
            ],
            Self::Source => [
                "x-goog-copy-source-encryption-algorithm",
                "x-goog-copy-source-encryption-key",
                "x-goog-copy-source-encryption-key-sha256",
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CsekError {
    AlgorithmInvalid,
    KeyFormatInvalid,
    KeySha256Invalid,
    KeyIncorrect,
    ResourceIsEncrypted,
    ResourceNotEncrypted,
}

impl CsekError {
    #[cfg(test)]
    const ALL: [Self; 6] = [
        Self::AlgorithmInvalid,
        Self::KeyFormatInvalid,
        Self::KeySha256Invalid,
        Self::KeyIncorrect,
        Self::ResourceIsEncrypted,
        Self::ResourceNotEncrypted,
    ];

    /// JSON API error reason; every CSEK failure is a 400 in both APIs.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::AlgorithmInvalid => "customerEncryptionAlgorithmIsInvalid",
            Self::KeyFormatInvalid => "customerEncryptionKeyFormatIsInvalid",
            Self::KeySha256Invalid => "customerEncryptionKeySha256IsInvalid",
            Self::KeyIncorrect => "customerEncryptionKeyIsIncorrect",
            Self::ResourceIsEncrypted => "resourceIsEncryptedWithCustomerEncryptionKey",
            Self::ResourceNotEncrypted => "resourceNotEncryptedWithCustomerEncryptionKey",
        }
    }

    /// XML API error code for the same condition.
    pub(crate) fn xml_code(self) -> &'static str {
        match self {
            Self::AlgorithmInvalid => "CustomerEncryptionAlgorithmIsInvalid",
            Self::KeyFormatInvalid => "CustomerEncryptionKeyFormatIsInvalid",
            Self::KeySha256Invalid => "CustomerEncryptionKeySha256IsInvalid",
            Self::KeyIncorrect => "CustomerEncryptionKeyIsIncorrect",
            Self::ResourceIsEncrypted => "ResourceIsEncryptedWithCustomerEncryptionKey",
            Self::ResourceNotEncrypted => "ResourceNotEncryptedWithCustomerEncryptionKey",
        }
    }

    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::AlgorithmInvalid => {
                "Missing an encryption algorithm, or the provided algorithm is not \"AES256\"."
            }
            Self::KeyFormatInvalid => {
                "Missing an encryption key, or it is not Base64 encoded, or it does not meet the required length of the encryption algorithm."
            }
            Self::KeySha256Invalid => {
                "Missing a SHA256 hash of the encryption key, or it is not Base64 encoded, or it does not match the encryption key."
            }
            Self::KeyIncorrect => "The provided encryption key is incorrect.",
            Self::ResourceIsEncrypted => {
                "The resource is encrypted with a customer-supplied encryption key, but the request did not provide one."
            }
            Self::ResourceNotEncrypted => {
                "The resource is not encrypted with a customer-supplied encryption key, but the request provided one."
            }
        }
    }
}

impl std::fmt::Display for CsekError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

/// A verified key reduced to its SHA-256 fingerprint; the raw key is never retained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CustomerKey {
    sha256: [u8; 32],
}

impl CustomerKey {
    pub(crate) fn from_sha256(sha256: [u8; 32]) -> Self {
        Self { sha256 }
    }

    pub(crate) fn sha256(self) -> [u8; 32] {
        self.sha256
    }

    /// Validate HTTP header values: the algorithm, then the Base64 256-bit key, then its
    /// declared Base64 fingerprint.
    fn from_base64(
        algorithm: Option<&[u8]>,
        key: Option<&[u8]>,
        sha256: Option<&[u8]>,
    ) -> Result<Option<Self>, CsekError> {
        if algorithm.is_none() && key.is_none() && sha256.is_none() {
            return Ok(None);
        }
        if algorithm != Some(ALGORITHM.as_bytes()) {
            return Err(CsekError::AlgorithmInvalid);
        }
        let key = key.and_then(base64_32).ok_or(CsekError::KeyFormatInvalid)?;
        let declared = sha256
            .and_then(base64_32)
            .ok_or(CsekError::KeySha256Invalid)?;
        Self::verified(&key, declared).map(Some)
    }

    /// Validate Storage v2 `CommonObjectRequestParams` values, already mapped from proto3's
    /// empty-is-absent to `None`. Cloud Storage checks the raw key before the algorithm here: a
    /// request with only a fingerprint fails for its missing key (recorded 2026-11-15).
    pub(crate) fn from_raw(
        algorithm: Option<&[u8]>,
        key: Option<&[u8]>,
        sha256: Option<&[u8]>,
    ) -> Result<Option<Self>, CsekError> {
        if algorithm.is_none() && key.is_none() && sha256.is_none() {
            return Ok(None);
        }
        let key: [u8; 32] = key
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(CsekError::KeyFormatInvalid)?;
        if algorithm != Some(ALGORITHM.as_bytes()) {
            return Err(CsekError::AlgorithmInvalid);
        }
        let declared = sha256
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(CsekError::KeySha256Invalid)?;
        Self::verified(&key, declared).map(Some)
    }

    fn verified(key: &[u8; 32], declared: [u8; 32]) -> Result<Self, CsekError> {
        let digest = ring::digest::digest(&ring::digest::SHA256, key);
        if digest.as_ref() != declared {
            return Err(CsekError::KeySha256Invalid);
        }
        Ok(Self { sha256: declared })
    }

    /// Read the key of `role` from its `algorithm` / `key` / `key-sha256` headers; repeated
    /// headers are invalid.
    pub(crate) fn from_headers(
        headers: &HeaderMap,
        role: KeyRole,
    ) -> Result<Option<Self>, CsekError> {
        let [algorithm, key, sha256] = role.header_names();
        let single = |name: &str, error: CsekError| {
            let first = crate::http_header::sole(headers, name)
                .value()
                .map_err(|_| error)?;
            Ok(first.map(|value| value.as_bytes().trim_ascii()))
        };
        Self::from_base64(
            single(algorithm, CsekError::AlgorithmInvalid)?,
            single(key, CsekError::KeyFormatInvalid)?,
            single(sha256, CsekError::KeySha256Invalid)?,
        )
    }
}

/// Standard padded Base64 of exactly 32 bytes, the header form of a key and its fingerprint.
fn base64_32(text: &[u8]) -> Option<[u8; 32]> {
    let text = std::str::from_utf8(text).ok()?;
    if text.len() != 44 {
        return None;
    }
    crate::base64::decode(
        text,
        crate::base64::Alphabet::Standard,
        crate::base64::Padding::Required,
    )?
    .try_into()
    .ok()
}

/// The keys of a copy or rewrite: `source` decrypts the source object and `destination`
/// encrypts the new one. Either may be absent independently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CopyKeys {
    pub(crate) destination: Option<CustomerKey>,
    pub(crate) source: Option<CustomerKey>,
}

/// Whether a response may show hashes of the stored bytes: an encrypted object's hashes need
/// its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoredHashes {
    Revealed,
    Withheld,
}

impl StoredHashes {
    /// Visibility for a caller that supplied no key.
    pub(crate) fn keyless(stored: Option<[u8; 32]>) -> Self {
        Self::for_key(stored, None)
    }

    /// Visibility alone. Request validation separately rejects keys that cannot read an object.
    pub(crate) fn for_key(stored: Option<[u8; 32]>, supplied: Option<CustomerKey>) -> Self {
        if let Some(stored) = stored
            && !supplied.is_some_and(|key| key.sha256() == stored)
        {
            Self::Withheld
        } else {
            Self::Revealed
        }
    }

    /// A response carrying an earlier visibility decision still reveals unencrypted hashes.
    pub(crate) fn is_visible_for(self, stored: Option<[u8; 32]>) -> bool {
        self == Self::Revealed || Self::for_key(stored, None) == Self::Revealed
    }
}

/// Reading object data requires exactly the key the object was written with.
pub(crate) fn check_data(
    stored: Option<[u8; 32]>,
    supplied: Option<CustomerKey>,
) -> Result<(), CsekError> {
    match (stored, supplied) {
        (Some(_), None) => Err(CsekError::ResourceIsEncrypted),
        (Some(stored), Some(key)) if stored != key.sha256 => Err(CsekError::KeyIncorrect),
        (None, Some(_)) => Err(CsekError::ResourceNotEncrypted),
        _ => Ok(()),
    }
}

/// Metadata is readable without a key; a supplied key must still be the right one.
/// Returns whether hashes of the stored bytes may be revealed.
pub(crate) fn check_metadata(
    stored: Option<[u8; 32]>,
    supplied: Option<CustomerKey>,
) -> Result<StoredHashes, CsekError> {
    if supplied.is_some() {
        check_data(stored, supplied)?;
    }
    Ok(StoredHashes::for_key(stored, supplied))
}

/// The key for the addressed (or destination) object: `x-goog-encryption-*`.
pub(crate) fn request_key(headers: &HeaderMap) -> Result<Option<CustomerKey>, CsekError> {
    CustomerKey::from_headers(headers, KeyRole::Destination)
}

/// The copy or rewrite source key: `x-goog-copy-source-encryption-*`.
pub(crate) fn source_key(headers: &HeaderMap) -> Result<Option<CustomerKey>, CsekError> {
    CustomerKey::from_headers(headers, KeyRole::Source)
}

/// Whether `name` is one of the three key headers of `role`. Other names sharing its prefix
/// (for example `x-goog-encryption-kms-key-name`) are not customer-supplied keys.
pub(crate) fn is_key_header(name: &str, role: KeyRole) -> bool {
    role.header_names().contains(&name)
}

/// The first key header of `role` that `headers` carries. Keys apply only to object data
/// routes; other routes name it to reject the key instead of ignoring it.
pub(crate) fn key_header(headers: &HeaderMap, role: KeyRole) -> Option<&str> {
    headers
        .keys()
        .map(hyper::header::HeaderName::as_str)
        .find(|name| is_key_header(name, role))
}

/// Request headers carrying `key` for `role`, for wire tests.
#[cfg(test)]
pub(crate) fn key_headers(role: KeyRole, key: &[u8; 32]) -> HeaderMap {
    let digest = ring::digest::digest(&ring::digest::SHA256, key);
    let [algorithm, key_name, sha256] = role.header_names();
    let mut headers = HeaderMap::new();
    for (name, value) in [
        (algorithm, ALGORITHM.to_owned()),
        (key_name, crate::base64::encode(key)),
        (sha256, crate::base64::encode(digest.as_ref())),
    ] {
        headers.insert(name, value.parse().unwrap());
    }
    headers
}

/// Fingerprint of a test key, as stored on encrypted objects.
#[cfg(test)]
pub(crate) fn key_sha256(key: &[u8; 32]) -> [u8; 32] {
    ring::digest::digest(&ring::digest::SHA256, key)
        .as_ref()
        .try_into()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_key_and_keeps_only_its_fingerprint() {
        let headers = key_headers(KeyRole::Destination, &[7; 32]);
        let key = CustomerKey::from_headers(&headers, KeyRole::Destination)
            .unwrap()
            .unwrap();
        let digest = ring::digest::digest(&ring::digest::SHA256, &[7; 32]);
        assert_eq!(key.sha256().as_slice(), digest.as_ref());
        assert_eq!(
            CustomerKey::from_headers(&headers, KeyRole::Source).unwrap(),
            None
        );
        assert_eq!(
            CustomerKey::from_headers(&HeaderMap::new(), KeyRole::Destination).unwrap(),
            None
        );
    }

    #[test]
    fn rejects_invalid_algorithm_key_and_fingerprint() {
        let valid = key_headers(KeyRole::Destination, &[7; 32]);
        let case = |name: &str, value: Option<&str>| {
            let mut headers = valid.clone();
            match value {
                Some(value) => {
                    headers.insert(
                        hyper::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                        value.parse().unwrap(),
                    );
                }
                None => {
                    headers.remove(name);
                }
            }
            CustomerKey::from_headers(&headers, KeyRole::Destination).unwrap_err()
        };
        assert_eq!(
            case("x-goog-encryption-algorithm", Some("AES128")),
            CsekError::AlgorithmInvalid
        );
        assert_eq!(
            case("x-goog-encryption-algorithm", None),
            CsekError::AlgorithmInvalid
        );
        assert_eq!(
            case("x-goog-encryption-key", None),
            CsekError::KeyFormatInvalid
        );
        // 31 bytes: valid base64, wrong AES-256 key length.
        assert_eq!(
            case(
                "x-goog-encryption-key",
                Some(&crate::base64::encode(&[7; 31]))
            ),
            CsekError::KeyFormatInvalid
        );
        assert_eq!(
            case("x-goog-encryption-key", Some("not base64!")),
            CsekError::KeyFormatInvalid
        );
        assert_eq!(
            case("x-goog-encryption-key-sha256", None),
            CsekError::KeySha256Invalid
        );
        let other = ring::digest::digest(&ring::digest::SHA256, &[8; 32]);
        assert_eq!(
            case(
                "x-goog-encryption-key-sha256",
                Some(&crate::base64::encode(other.as_ref()))
            ),
            CsekError::KeySha256Invalid
        );
        let mut duplicate = valid.clone();
        duplicate.append("x-goog-encryption-key", "AAAA".parse().unwrap());
        assert_eq!(
            CustomerKey::from_headers(&duplicate, KeyRole::Destination).unwrap_err(),
            CsekError::KeyFormatInvalid
        );
    }

    #[test]
    fn data_reads_need_the_matching_key_and_metadata_reads_hide_hashes() {
        let key = CustomerKey::from_sha256([1; 32]);
        let other = CustomerKey::from_sha256([2; 32]);
        assert_eq!(check_data(None, None), Ok(()));
        assert_eq!(check_data(Some([1; 32]), Some(key)), Ok(()));
        assert_eq!(
            check_data(Some([1; 32]), None),
            Err(CsekError::ResourceIsEncrypted)
        );
        assert_eq!(
            check_data(Some([1; 32]), Some(other)),
            Err(CsekError::KeyIncorrect)
        );
        assert_eq!(
            check_data(None, Some(key)),
            Err(CsekError::ResourceNotEncrypted)
        );
        assert_eq!(
            check_metadata(Some([1; 32]), None),
            Ok(StoredHashes::Withheld)
        );
        assert_eq!(
            check_metadata(Some([1; 32]), Some(key)),
            Ok(StoredHashes::Revealed)
        );
        assert_eq!(check_metadata(None, None), Ok(StoredHashes::Revealed));
        assert_eq!(
            check_metadata(Some([1; 32]), Some(other)),
            Err(CsekError::KeyIncorrect)
        );
        assert_eq!(
            check_metadata(None, Some(key)),
            Err(CsekError::ResourceNotEncrypted)
        );
    }

    #[test]
    fn visibility_requires_the_key_only_for_encrypted_hashes() {
        let stored = [1; 32];
        let matching = CustomerKey::from_sha256(stored);
        let wrong = CustomerKey::from_sha256([2; 32]);
        for (key, encrypted) in [
            (None, StoredHashes::Withheld),
            (Some(matching), StoredHashes::Revealed),
            (Some(wrong), StoredHashes::Withheld),
        ] {
            assert_eq!(StoredHashes::for_key(None, key), StoredHashes::Revealed);
            assert_eq!(StoredHashes::for_key(Some(stored), key), encrypted);
        }
    }

    /// The raw form of a key and its fingerprint, as Storage v2 sends them.
    fn raw(key: &[u8; 32]) -> (Vec<u8>, Vec<u8>) {
        (key.to_vec(), key_sha256(key).to_vec())
    }

    #[test]
    fn raw_keys_keep_only_their_fingerprint() {
        let (key, sha256) = raw(&[7; 32]);
        let parsed = CustomerKey::from_raw(Some(b"AES256"), Some(&key), Some(&sha256))
            .unwrap()
            .unwrap();
        assert_eq!(parsed.sha256(), key_sha256(&[7; 32]));
        assert_eq!(CustomerKey::from_raw(None, None, None), Ok(None));
    }

    /// The three Storage v2 key fields of one request.
    #[derive(Clone, Copy)]
    struct RawFields<'a> {
        algorithm: Option<&'a [u8]>,
        key: Option<&'a [u8]>,
        sha256: Option<&'a [u8]>,
    }

    impl RawFields<'_> {
        fn parse(self) -> Result<Option<CustomerKey>, CsekError> {
            CustomerKey::from_raw(self.algorithm, self.key, self.sha256)
        }
    }

    #[test]
    fn raw_keys_are_checked_key_first_as_cloud_storage_does() {
        let (key, sha256) = raw(&[7; 32]);
        let (_, other) = raw(&[8; 32]);
        // A client that put the header form into the raw field: 44 bytes of text.
        let text = crate::base64::encode(&[7; 32]);
        let text_sha = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
        let valid = RawFields {
            algorithm: Some(b"AES256"),
            key: Some(&key),
            sha256: Some(&sha256),
        };
        let none = RawFields {
            algorithm: None,
            key: None,
            sha256: None,
        };
        assert!(valid.parse().is_ok_and(|key| key.is_some()));
        // Recorded against Cloud Storage over gRPC on 2026-11-15.
        let cases = [
            (
                "lowercase algorithm",
                RawFields {
                    algorithm: Some(b"aes256"),
                    ..valid
                },
                CsekError::AlgorithmInvalid,
            ),
            (
                "AES128",
                RawFields {
                    algorithm: Some(b"AES128"),
                    ..valid
                },
                CsekError::AlgorithmInvalid,
            ),
            (
                "no algorithm",
                RawFields {
                    algorithm: None,
                    ..valid
                },
                CsekError::AlgorithmInvalid,
            ),
            (
                "algorithm only",
                RawFields {
                    algorithm: valid.algorithm,
                    ..none
                },
                CsekError::KeyFormatInvalid,
            ),
            (
                "key only",
                RawFields {
                    key: valid.key,
                    ..none
                },
                CsekError::AlgorithmInvalid,
            ),
            (
                "fingerprint only",
                RawFields {
                    sha256: valid.sha256,
                    ..none
                },
                CsekError::KeyFormatInvalid,
            ),
            (
                "no key",
                RawFields { key: None, ..valid },
                CsekError::KeyFormatInvalid,
            ),
            (
                "31-byte key",
                RawFields {
                    key: Some(&key[..31]),
                    ..valid
                },
                CsekError::KeyFormatInvalid,
            ),
            (
                "Base64 text key",
                RawFields {
                    key: Some(text.as_bytes()),
                    sha256: Some(text_sha.as_ref()),
                    ..valid
                },
                CsekError::KeyFormatInvalid,
            ),
            (
                "no fingerprint",
                RawFields {
                    sha256: None,
                    ..valid
                },
                CsekError::KeySha256Invalid,
            ),
            (
                "fingerprint mismatch",
                RawFields {
                    sha256: Some(&other),
                    ..valid
                },
                CsekError::KeySha256Invalid,
            ),
            (
                "31-byte fingerprint",
                RawFields {
                    sha256: Some(&other[..31]),
                    ..valid
                },
                CsekError::KeySha256Invalid,
            ),
        ];
        for (label, fields, expected) in cases {
            assert_eq!(fields.parse(), Err(expected), "{label}");
        }
    }

    #[test]
    fn error_reasons_round_trip_to_xml_codes() {
        for error in CsekError::ALL {
            let mut code = error.reason().to_owned();
            code[..1].make_ascii_uppercase();
            assert_eq!(error.xml_code(), code);
        }
    }
}
