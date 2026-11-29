use super::*;
use crate::auth::Registry;
use crate::clock::ManualClock;
use serde_json::json;
use std::assert_matches;

const PRIVATE: &[u8] = include_bytes!("../../../fixtures/signing/test-only-private.pem");
const PUBLIC: &str = include_str!("../../../fixtures/signing/test-only-public.pem");
const SIGNER: &str = "signer@example.invalid";
const DATE: &str = "20261023T120000Z";
const PARAMETERS: &[&str] = &[
    "X-Goog-Algorithm",
    "X-Goog-Credential",
    "X-Goog-Date",
    "X-Goog-Expires",
    "X-Goog-SignedHeaders",
    "X-Goog-Signature",
];
const AWS_PARAMETERS: &[&str] = &[
    "X-Amz-Algorithm",
    "X-Amz-Credential",
    "X-Amz-Date",
    "X-Amz-Expires",
    "X-Amz-SignedHeaders",
    "X-Amz-Signature",
];

fn auth() -> Auth {
    Auth::strict(
        Registry::parse(
            &serde_json::to_vec(&json!({"identities":[{
                "id":SIGNER,"tokens":[],"public_keys":[PUBLIC]
            }]}))
            .unwrap(),
        )
        .unwrap(),
    )
}

fn signed(url: &str, method: &Method, headers: HeaderMap) -> String {
    sign_url(SignUrlRequest {
        url,
        method,
        signer: SIGNER,
        private_key: PRIVATE,
        expires: 60,
        now: parse_timestamp(DATE).unwrap(),
        headers,
    })
    .unwrap()
}

async fn verify(
    url: &str,
    method: &Method,
    mut headers: HeaderMap,
    now: SystemTime,
) -> Result<String, Failure> {
    let uri: Uri = url.parse().unwrap();
    if !headers.contains_key("host") {
        headers.insert("host", uri.authority().unwrap().as_str().parse().unwrap());
    }
    verify_with_auth(&auth(), method, &uri, &headers, now)
        .await
        .map(Option::unwrap)
}

async fn verify_with_auth(
    auth: &Auth,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    now: SystemTime,
) -> Result<Option<String>, Failure> {
    let dir = crate::test_support::TestDir::new();
    let catalog = crate::storage::Catalog::open(&dir.0).await.unwrap();
    // The verifier used to treat a request without any signature as V4, which the default keeps.
    let request = SignedRequest {
        kind: SignatureKind::of(uri.query(), headers).unwrap_or(SignatureKind::V4),
        method,
        uri,
        headers,
        resource: &Resource::PathStyle,
    };
    let result = match auth
        .authenticate_xml_resource(&catalog, request, &ManualClock::new(now))
        .await
    {
        Ok(caller) => Ok(caller.map(|caller| caller.principal().unwrap().id().to_owned())),
        Err(VerificationError::Signature(failure)) => Err(failure),
        Err(error) => panic!("verifier unavailable: {error}"),
    };
    catalog.close().await.unwrap();
    result
}

#[tokio::test]
async fn permissive_v4_ignores_shape_while_v2_retains_its_historical_validation() {
    let auth = Auth::permissive();
    for query in ["X-Goog-Date=broken", "X-Amz-Signature=garbage"] {
        assert_eq!(
            verify_with_auth(
                &auth,
                &Method::GET,
                &format!("/bucket/object?{query}").parse().unwrap(),
                &HeaderMap::new(),
                UNIX_EPOCH
            )
            .await,
            Ok(None)
        );
    }
    assert_eq!(
        verify_with_auth(
            &auth,
            &Method::GET,
            &"/bucket/object?Expires=broken".parse().unwrap(),
            &HeaderMap::new(),
            UNIX_EPOCH
        )
        .await,
        Err(Failure::Malformed)
    );
    let mut headers = HeaderMap::new();
    headers.insert("authorization", "GOOG1 ignored:ignored".parse().unwrap());
    assert_eq!(
        verify_with_auth(
            &auth,
            &Method::GET,
            &"/bucket/object?Expires=broken".parse().unwrap(),
            &headers,
            UNIX_EPOCH
        )
        .await,
        Err(Failure::Malformed)
    );
}

fn v2_signed(
    method: &str,
    path: &str,
    expires: &str,
    md5: &str,
    mime: &str,
    extension: &str,
) -> String {
    let message = format!("{method}\n{md5}\n{mime}\n{expires}\n{extension}{path}");
    let key = PrivateKeyDer::from_pem_slice(PRIVATE).unwrap();
    let key = signature::RsaKeyPair::from_pkcs8(key.secret_der()).unwrap();
    let mut bytes = vec![0; key.public().modulus_len()];
    key.sign(
        &signature::RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        message.as_bytes(),
        &mut bytes,
    )
    .unwrap();
    let encoded = crate::base64::encode(&bytes);
    let separator = if path.contains('?') { '&' } else { '?' };
    format!(
        "http://localhost:4443{path}{separator}GoogleAccessId={}&Expires={expires}&Signature={}",
        encode_query_component(SIGNER),
        encode_query_component(&encoded)
    )
}

/// The same requests a strict registry verifies, through permissive `signed_urls=verify` keys.
#[tokio::test]
async fn permissive_verification_applies_strict_checks_and_returns_no_caller() {
    let file = json!({"identities":[{"id":SIGNER,"public_keys":[PUBLIC]}]}).to_string();
    let auth = Auth::verifying_permissive(file.as_bytes());
    let check = async |url: &str, now: SystemTime| {
        let uri: Uri = url.parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("host", uri.authority().unwrap().as_str().parse().unwrap());
        verify_with_auth(&auth, &Method::GET, &uri, &headers, now).await
    };
    let now = parse_timestamp(DATE).unwrap();
    let url = signed(
        "http://localhost:4443/bucket/object",
        &Method::GET,
        HeaderMap::new(),
    );
    assert_eq!(check(&url, now).await, Ok(None));
    assert_eq!(
        check(&url.replace("/object?", "/other?"), now).await,
        Err(Failure::Mismatch)
    );
    assert_eq!(
        check(&url, now + Duration::from_secs(60)).await,
        Err(Failure::Expired)
    );
    for (signer, expected) in [
        (crate::auth::test_signer::ID, Ok(None)),
        (
            "unknown@example.invalid",
            Err(Failure::UnknownSigner(KeyLookup::PermissiveKeys)),
        ),
    ] {
        let url = sign_url(SignUrlRequest {
            url: "http://localhost:4443/bucket/object",
            method: &Method::GET,
            signer,
            private_key: PRIVATE,
            expires: 60,
            now,
            headers: HeaderMap::new(),
        })
        .unwrap();
        assert_eq!(check(&url, now).await, expected, "{signer}");
    }
    let v2_now = UNIX_EPOCH + Duration::from_secs(1000);
    let v2 = v2_signed("GET", "/bucket/object", "1060", "", "", "");
    assert_eq!(check(&v2, v2_now).await, Ok(None));
    assert_eq!(
        check(&v2, v2_now + Duration::from_secs(60)).await,
        Err(Failure::Expired)
    );
    assert_eq!(
        check(&v2.replace("/object?", "/other?"), v2_now).await,
        Err(Failure::Mismatch)
    );
    assert_eq!(
        check("http://localhost/bucket/object?Expires=broken", v2_now).await,
        Err(Failure::Malformed)
    );
}

#[tokio::test]
async fn v2_multipart_signatures_bind_upload_and_part_subresources() {
    let now = UNIX_EPOCH + Duration::from_secs(1000);
    for (method, path, changed) in [
        (
            Method::POST,
            "/bucket/value?uploads",
            "/bucket/value?uploadId=other",
        ),
        (
            Method::PUT,
            "/bucket/value?partNumber=2&uploadId=session",
            "/bucket/value?partNumber=3&uploadId=session",
        ),
        (
            Method::POST,
            "/bucket/value?uploadId=session",
            "/bucket/value?uploadId=other",
        ),
        (
            Method::DELETE,
            "/bucket/value?uploadId=session",
            "/bucket/value?other=1",
        ),
    ] {
        let signed = v2_signed(method.as_str(), path, "1060", "", "", "");
        assert_eq!(
            verify(&signed, &method, HeaderMap::new(), now).await,
            Ok(SIGNER.into())
        );
        assert_eq!(
            verify(
                &signed.replacen(path, changed, 1),
                &method,
                HeaderMap::new(),
                now
            )
            .await,
            Err(Failure::Mismatch)
        );
    }
    let signed = v2_signed(
        "PUT",
        "/bucket/value?partNumber=2&uploadId=session",
        "1060",
        "",
        "",
        "",
    );
    assert_eq!(
        verify(
            &signed.replace(
                "partNumber=2&uploadId=session",
                "uploadId=session&partNumber=2"
            ),
            &Method::PUT,
            HeaderMap::new(),
            now
        )
        .await,
        Ok(SIGNER.into())
    );
}

#[tokio::test]
async fn v2_binds_versions_subresource_and_value_while_ordinary_list_filters_are_unsigned() {
    let now = UNIX_EPOCH + Duration::from_secs(1000);
    let plain = v2_signed("GET", "/bucket", "1060", "", "", "");
    assert_eq!(
        verify(&plain, &Method::GET, HeaderMap::new(), now).await,
        Ok(SIGNER.into())
    );
    assert_eq!(
        verify(
            &format!("{plain}&versions"),
            &Method::GET,
            HeaderMap::new(),
            now
        )
        .await,
        Err(Failure::Mismatch)
    );
    for resource in ["/bucket?versions", "/bucket?versions=true"] {
        let signed = v2_signed("GET", resource, "1060", "", "", "");
        assert_eq!(
            verify(&signed, &Method::GET, HeaderMap::new(), now).await,
            Ok(SIGNER.into())
        );
        let removed = signed
            .replace("versions=true&", "")
            .replace("versions&", "");
        assert_eq!(
            verify(&removed, &Method::GET, HeaderMap::new(), now).await,
            Err(Failure::Mismatch)
        );
        let changed = if resource.ends_with("=true") {
            signed.replace("versions=true", "versions=false")
        } else {
            signed.replace("versions&", "versions=true&")
        };
        assert_eq!(
            verify(&changed, &Method::GET, HeaderMap::new(), now).await,
            Err(Failure::Mismatch)
        );
    }
    assert_eq!(
        verify(
            &format!("{plain}&prefix=folder/&max-keys=1&marker=a&delimiter=/"),
            &Method::GET,
            HeaderMap::new(),
            now
        )
        .await,
        Ok(SIGNER.into())
    );
}

#[tokio::test]
async fn v2_rsa_binds_method_literal_path_md5_type_and_canonical_extension_headers() {
    let now = UNIX_EPOCH + Duration::from_secs(1000);
    let path = "/bucket/a%20b+%25//object";
    let url = v2_signed(
        "PUT",
        path,
        "1060",
        "digest",
        "text/plain",
        "x-goog-meta-a:one two,three\nx-goog-meta-z:last\n",
    );
    let mut headers = HeaderMap::new();
    headers.insert("content-md5", "digest".parse().unwrap());
    headers.insert("content-type", "text/plain".parse().unwrap());
    headers.append("x-goog-meta-a", " one\t two ".parse().unwrap());
    headers.append("x-goog-meta-a", "three".parse().unwrap());
    headers.insert("x-goog-meta-z", "last".parse().unwrap());
    assert_eq!(
        verify(&url, &Method::PUT, headers.clone(), now).await,
        Ok(SIGNER.into())
    );
    for name in ["content-md5", "content-type", "x-goog-meta-a"] {
        let mut changed = headers.clone();
        changed.remove(name);
        assert_eq!(
            verify(&url, &Method::PUT, changed, now).await,
            Err(Failure::Mismatch)
        );
        let mut changed = headers.clone();
        changed.insert(name, "changed".parse().unwrap());
        assert_eq!(
            verify(&url, &Method::PUT, changed, now).await,
            Err(Failure::Mismatch)
        );
    }
    assert_eq!(
        verify(&url, &Method::GET, headers.clone(), now).await,
        Err(Failure::Mismatch)
    );
    assert_eq!(
        verify(
            &url.replace("%20", "%21"),
            &Method::PUT,
            headers.clone(),
            now
        )
        .await,
        Err(Failure::Mismatch)
    );
    assert_eq!(
        verify(
            &url.replace("signer%40", "unknown%40"),
            &Method::PUT,
            headers,
            now
        )
        .await,
        Err(Failure::UnknownSigner(KeyLookup::Registry))
    );
    let get = v2_signed("GET", path, "1060", "", "", "");
    for invalid in ["AA=A", "AAAA=", "A===", "AB==", "!!!!", "éé", ""] {
        assert!(super::v2::decode_signature(invalid).is_err(), "{invalid}");
    }
    assert_eq!(
        verify(
            &format!("{get}&response-content-type=text/plain"),
            &Method::GET,
            HeaderMap::new(),
            now
        )
        .await,
        Ok(SIGNER.into())
    );
}

#[tokio::test]
async fn v2_query_names_stay_exact_in_case() {
    let now = UNIX_EPOCH + Duration::from_secs(1000);
    let url = v2_signed("GET", "/bucket/object", "1060", "", "", "");
    for parameter in V2_PARAMETERS {
        for spelling in [
            parameter.to_ascii_lowercase(),
            parameter.to_ascii_uppercase(),
        ] {
            let bad = url.replace(&format!("{parameter}="), &format!("{spelling}="));
            assert_ne!(bad, url);
            for auth in [auth(), Auth::default()] {
                assert_matches!(
                    verify_with_auth(
                        &auth,
                        &Method::GET,
                        &bad.parse().unwrap(),
                        &HeaderMap::new(),
                        now
                    )
                    .await,
                    Err(Failure::Malformed),
                    "{bad}"
                );
            }
        }
    }
}

#[tokio::test]
async fn v2_structure_permissive_credentials_and_injected_expiry() {
    use http_body_util::BodyExt;
    let now = UNIX_EPOCH + Duration::from_secs(1000);
    let url = v2_signed("GET", "/bucket/object", "1060", "", "", "");
    for parameter in V2_PARAMETERS {
        let uri: Uri = url.parse().unwrap();
        let query = uri
            .query()
            .unwrap()
            .split('&')
            .filter(|pair| !pair.starts_with(&format!("{parameter}=")))
            .collect::<Vec<_>>()
            .join("&");
        for auth in [auth(), Auth::default()] {
            for bad in [
                format!("http://localhost/bucket/object?{query}"),
                format!("{url}&{parameter}=again"),
                format!("{url}&X-Goog-Date=20261023T120000Z"),
            ] {
                assert!(is_signed(bad.parse::<Uri>().unwrap().query()));
                assert_matches!(
                    verify_with_auth(
                        &auth,
                        &Method::GET,
                        &bad.parse().unwrap(),
                        &HeaderMap::new(),
                        now
                    )
                    .await,
                    Err(Failure::Malformed)
                );
            }
        }
    }
    for bad in ["-1", "abc", "%2B1", "18446744073709551616"] {
        assert_eq!(
            verify(
                &url.replace("Expires=1060", &format!("Expires={bad}")),
                &Method::GET,
                HeaderMap::new(),
                now
            )
            .await,
            Err(Failure::Malformed)
        );
    }
    assert_eq!(
        verify(
            &url,
            &Method::GET,
            HeaderMap::new(),
            now + Duration::from_secs(59)
        )
        .await,
        Ok(SIGNER.into())
    );
    assert_eq!(
        verify(
            &url,
            &Method::GET,
            HeaderMap::new(),
            now + Duration::from_secs(60)
        )
        .await,
        Err(Failure::Expired)
    );
    let expired = v2_signed("GET", "/bucket/object", "0", "", "", "");
    let invalid: Uri =
        "http://localhost/bucket/object?GoogleAccessId=unregistered&Expires=0&Signature=ignored"
            .parse()
            .unwrap();
    assert!(
        verify_with_auth(
            &Auth::default(),
            &Method::GET,
            &invalid,
            &HeaderMap::new(),
            now
        )
        .await
        .unwrap()
        .is_none()
    );
    let auth = auth();
    let dir = crate::test_support::TestDir::new();
    let catalog = crate::storage::Catalog::open(&dir.0).await.unwrap();
    let error = crate::xml::authenticate_target(crate::xml::Authentication {
        auth: &auth,
        catalog: &catalog,
        method: &Method::GET,
        uri: &expired.parse().unwrap(),
        headers: &HeaderMap::new(),
        clock: &ManualClock::new(now),
        resource: &Resource::PathStyle,
        listener: crate::auth::ListenerRole::Public,
    })
    .await
    .err()
    .unwrap();
    let response = error.response(crate::xml::ErrorBody::Include);
    assert_eq!(response.status(), hyper::StatusCode::BAD_REQUEST);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("<Code>ExpiredToken</Code>"));
}

#[tokio::test]
async fn signed_time_boundaries_use_the_injected_clock_and_documented_skew() {
    let now = parse_timestamp(DATE).unwrap();
    let url = signed(
        "http://localhost:4443/bucket/object",
        &Method::GET,
        HeaderMap::new(),
    );
    for at in [
        now - Duration::from_secs(900),
        now,
        now + Duration::from_secs(59),
    ] {
        assert_eq!(
            verify(&url, &Method::GET, HeaderMap::new(), at).await,
            Ok(SIGNER.into())
        );
    }
    assert_eq!(
        verify(
            &url,
            &Method::GET,
            HeaderMap::new(),
            now - Duration::from_secs(901)
        )
        .await,
        Err(Failure::NotYetValid)
    );
    assert_eq!(
        verify(
            &url,
            &Method::GET,
            HeaderMap::new(),
            now + Duration::from_secs(60)
        )
        .await,
        Err(Failure::Expired)
    );
    for date in [
        "20260229T120000Z",
        "20261301T000000Z",
        "20261023T240000Z",
        "20261023T126000Z",
        "20261023T120060Z",
        "20261023t120000Z",
        "é20261023T1200Z",
    ] {
        assert!(parse_timestamp(date).is_err(), "{date}");
    }
    for date in [
        "00010101T000000Z",
        "19691231T235959Z",
        "20000229T123456Z",
        "99991231T235959Z",
    ] {
        // Windows SystemTime starts in 1601, so year 1 is rejected there as unrepresentable.
        if cfg!(windows) && date.starts_with("0001") {
            assert!(parse_timestamp(date).is_err(), "{date}");
            continue;
        }
        assert_eq!(timestamp(parse_timestamp(date).unwrap()).unwrap(), date);
    }
}

#[tokio::test]
async fn delete_signatures_bind_method_host_raw_path_and_generation() {
    let now = parse_timestamp(DATE).unwrap();
    let url = signed(
        "https://localhost:4443/bucket/a%2Fb?generation=123",
        &Method::DELETE,
        HeaderMap::new(),
    );
    assert!(
        verify(&url, &Method::DELETE, HeaderMap::new(), now)
            .await
            .is_ok()
    );
    for changed in [
        url.replace("a%2Fb", "a/b"),
        url.replace("generation=123", "generation=124"),
        url.replace("localhost:4443", "other.invalid:4443"),
    ] {
        assert_eq!(
            verify(&changed, &Method::DELETE, HeaderMap::new(), now).await,
            Err(Failure::Mismatch)
        );
    }
    assert_eq!(
        verify(&url, &Method::GET, HeaderMap::new(), now).await,
        Err(Failure::Mismatch)
    );
    assert!(
        sign_url(SignUrlRequest {
            url: "https://localhost/bucket/object",
            method: &Method::POST,
            signer: SIGNER,
            private_key: PRIVATE,
            expires: 60,
            now,
            headers: HeaderMap::new()
        })
        .is_err()
    );
    // POST is signable only to start a resumable upload, with the header signed.
    let mut start = HeaderMap::new();
    start.insert("x-goog-resumable", "start".parse().unwrap());
    let signed = sign_url(SignUrlRequest {
        url: "https://localhost/bucket/object",
        method: &Method::POST,
        signer: SIGNER,
        private_key: PRIVATE,
        expires: 60,
        now,
        headers: start.clone(),
    })
    .unwrap();
    assert!(signed.contains("X-Goog-SignedHeaders=host%3Bx-goog-resumable&"));
    start.insert("x-goog-resumable", "stop".parse().unwrap());
    assert!(
        sign_url(SignUrlRequest {
            url: "https://localhost/bucket/object",
            method: &Method::POST,
            signer: SIGNER,
            private_key: PRIVATE,
            expires: 60,
            now,
            headers: start
        })
        .is_err()
    );
}

#[tokio::test]
async fn signed_method_resource_query_host_port_headers_and_hex_are_bound() {
    let now = parse_timestamp(DATE).unwrap();
    let mut headers = HeaderMap::new();
    headers.insert("x-required", "value".parse().unwrap());
    let url = signed(
        "https://localhost:4443/bucket/object?generation=123",
        &Method::GET,
        headers.clone(),
    );
    assert!(
        verify(&url, &Method::GET, headers.clone(), now)
            .await
            .is_ok()
    );
    // None of these tampered requests verifies without the port either, so none gets the hint.
    for changed in [
        url.replace("/bucket/", "/other-bucket/"),
        url.replace("/object?", "/other?"),
        url.replace("generation=123", "generation=124"),
        url.replace("&generation=123", ""),
        format!("{url}&extra=x"),
        url.replace("localhost:4443", "other.invalid:4443"),
        url.replace("localhost:4443", "localhost:4444"),
    ] {
        assert_eq!(
            verify(&changed, &Method::GET, headers.clone(), now).await,
            Err(Failure::Mismatch),
            "{changed}"
        );
    }
    for method in [Method::HEAD, Method::PUT, Method::DELETE] {
        assert_eq!(
            verify(&url, &method, headers.clone(), now).await,
            Err(Failure::Mismatch)
        );
    }
    headers.insert("x-required", "changed".parse().unwrap());
    assert_eq!(
        verify(&url, &Method::GET, headers.clone(), now).await,
        Err(Failure::Mismatch)
    );
    headers.remove("x-required");
    assert_eq!(
        verify(&url, &Method::GET, headers, now).await,
        Err(Failure::Mismatch)
    );
    let (prefix, signature) = url.rsplit_once('=').unwrap();
    let changed = format!(
        "{prefix}={}{}",
        if &signature[..2] == "00" { "01" } else { "00" },
        &signature[2..]
    );
    let mut headers = HeaderMap::new();
    headers.insert("x-required", "value".parse().unwrap());
    assert_eq!(
        verify(&changed, &Method::GET, headers.clone(), now).await,
        Err(Failure::Mismatch)
    );
    assert_eq!(
        verify(&format!("{prefix}=zz"), &Method::GET, headers.clone(), now).await,
        Err(Failure::Malformed)
    );
    assert_eq!(
        verify(&format!("{prefix}=0"), &Method::GET, headers, now).await,
        Err(Failure::Malformed)
    );
}

/// Verifies `url` as sent to its own authority, the Host a browser sends for it.
async fn verify_host_port(
    host_port: SignedHostPort,
    url: &str,
    headers: HeaderMap,
) -> Result<String, Failure> {
    let uri: Uri = url.parse().unwrap();
    let mut headers = headers;
    headers.insert("host", uri.authority().unwrap().as_str().parse().unwrap());
    verify_with_auth(
        &auth().with_signed_host_port(host_port),
        &Method::GET,
        &uri,
        &headers,
        parse_timestamp(DATE).unwrap(),
    )
    .await
    .map(Option::unwrap)
}

#[tokio::test]
async fn lenient_host_port_accepts_only_a_signature_that_omits_the_request_port() {
    use SignedHostPort::{Exact, Lenient};
    let mut required = HeaderMap::new();
    required.insert("x-required", "value".parse().unwrap());
    // Go storage signs host:port URLs as if Host carried no port.
    let portless = signed(
        "http://localhost/bucket/object",
        &Method::GET,
        required.clone(),
    )
    .replace("http://localhost/", "http://localhost:4443/");
    assert_eq!(
        verify_host_port(Exact, &portless, required.clone()).await,
        Err(Failure::MismatchWithHostPort)
    );
    assert_eq!(
        verify_host_port(Lenient, &portless, required.clone()).await,
        Ok(SIGNER.to_owned())
    );
    // An exact signature over the port keeps verifying, and only on that port.
    let exact = signed(
        "http://localhost:4443/bucket/object",
        &Method::GET,
        required.clone(),
    );
    for host_port in [Exact, Lenient] {
        assert_eq!(
            verify_host_port(host_port, &exact, required.clone()).await,
            Ok(SIGNER.to_owned())
        );
    }
    let (prefix, signature) = portless.rsplit_once('=').unwrap();
    let tampered = format!(
        "{prefix}={}{}",
        if signature.starts_with("00") {
            "01"
        } else {
            "00"
        },
        &signature[2..]
    );
    for changed in [
        // The host name stays bound; only the port may be missing from the signature.
        portless.replace("localhost:4443", "other.invalid:4443"),
        signed(
            "http://other.invalid/bucket/object",
            &Method::GET,
            required.clone(),
        )
        .replace("http://other.invalid/", "http://localhost:4443/"),
        exact.replace("localhost:4443", "localhost:4444"),
        portless.replace("/object?", "/other?"),
        format!("{portless}&extra=x"),
        tampered,
    ] {
        // These match neither form, so exact gives no port hint and lenient does not accept.
        for host_port in [Exact, Lenient] {
            assert_eq!(
                verify_host_port(host_port, &changed, required.clone()).await,
                Err(Failure::Mismatch),
                "{host_port:?} {changed}"
            );
        }
    }
    let mut changed = required.clone();
    changed.insert("x-required", "changed".parse().unwrap());
    for host_port in [Exact, Lenient] {
        assert_eq!(
            verify_host_port(host_port, &portless, changed.clone()).await,
            Err(Failure::Mismatch)
        );
    }
    // A Host without a port has nothing to omit, so both settings answer alike.
    let without_port = exact.replace("localhost:4443", "localhost");
    for host_port in [Exact, Lenient] {
        assert_eq!(
            verify_host_port(host_port, &without_port, required.clone()).await,
            Err(Failure::Mismatch)
        );
    }
    // An absolute-form target must still name the Host that was actually sent.
    let mut conflicting = required.clone();
    conflicting.insert("host", "localhost".parse().unwrap());
    assert_eq!(
        verify_with_auth(
            &auth().with_signed_host_port(Lenient),
            &Method::GET,
            &portless.parse().unwrap(),
            &conflicting,
            parse_timestamp(DATE).unwrap(),
        )
        .await,
        Err(Failure::Mismatch)
    );
}

#[tokio::test]
async fn malformed_duplicate_scope_duration_and_unknown_signer_are_rejected() {
    let now = parse_timestamp(DATE).unwrap();
    let url = signed(
        "http://localhost/bucket/object",
        &Method::GET,
        HeaderMap::new(),
    );
    for (expires, value) in [
        ("604801", InvalidExpires::Other),
        ("0", InvalidExpires::Zero),
        ("-1", InvalidExpires::Other),
        ("+60", InvalidExpires::Other),
        ("18446744073709551616", InvalidExpires::Other),
        ("1.5", InvalidExpires::Other),
        ("60s", InvalidExpires::Other),
    ] {
        let changed = url.replace("X-Goog-Expires=60", &format!("X-Goog-Expires={expires}"));
        assert_eq!(
            verify(&changed, &Method::GET, HeaderMap::new(), now).await,
            Err(Failure::ExpiresOutOfRange(ExpiresParameter::Google, value)),
            "{changed}"
        );
    }
    // An empty expiry is a missing parameter, not a value out of range.
    for changed in [
        url.replace("X-Goog-Expires=60", "X-Goog-Expires="),
        url.replace("%2F20261023%2F", "%2F20261022%2F"),
        url.replace("%2Fstorage%2F", "%2Fwrong%2F"),
        url.replace("X-Goog-SignedHeaders=host", "X-Goog-SignedHeaders=Host"),
        url.replace("X-Goog-SignedHeaders=host", "X-Goog-SignedHeaders=range"),
        format!("{url}&X-Goog-Date={DATE}"),
        format!("{url}&%58-Goog-Date={DATE}"),
        format!("{url}&x=%ZZ"),
    ] {
        assert_eq!(
            verify(&changed, &Method::GET, HeaderMap::new(), now).await,
            Err(Failure::Malformed),
            "{changed}"
        );
    }
    // HMAC is supported, but an RSA principal name is not a registered HMAC access ID.
    assert_eq!(
        verify(
            &url.replace("GOOG4-RSA-SHA256", "GOOG4-HMAC-SHA256"),
            &Method::GET,
            HeaderMap::new(),
            now
        )
        .await,
        Err(Failure::UnknownSigner(KeyLookup::Registry))
    );
    for parameter in PARAMETERS {
        let (base, query) = url.split_once('?').unwrap();
        let query = query
            .split('&')
            .filter(|p| !p.starts_with(&format!("{parameter}=")))
            .collect::<Vec<_>>()
            .join("&");
        assert_eq!(
            verify(
                &format!("{base}?{query}"),
                &Method::GET,
                HeaderMap::new(),
                now
            )
            .await,
            Err(Failure::Malformed)
        );
    }
    // Strict mode without the built-in signer names it as disabled, not merely unknown.
    for (signer, lookup) in [
        ("unknown@example.invalid", KeyLookup::Registry),
        (crate::auth::test_signer::ID, KeyLookup::DisabledTestSigner),
    ] {
        let unknown = sign_url(SignUrlRequest {
            url: "http://localhost/bucket/object",
            method: &Method::GET,
            signer,
            private_key: PRIVATE,
            expires: 60,
            now,
            headers: HeaderMap::new(),
        })
        .unwrap();
        assert_eq!(
            verify(&unknown, &Method::GET, HeaderMap::new(), now).await,
            Err(Failure::UnknownSigner(lookup)),
            "{signer}"
        );
    }
    for expires in [0, 604801, u64::MAX] {
        assert!(
            sign_url(SignUrlRequest {
                url: "http://localhost/bucket/o",
                method: &Method::GET,
                signer: SIGNER,
                private_key: PRIVATE,
                expires,
                now,
                headers: HeaderMap::new()
            })
            .is_err()
        );
    }
    assert!(
        sign_url(SignUrlRequest {
            url: "http://localhost/bucket/o",
            method: &Method::GET,
            signer: SIGNER,
            private_key: PRIVATE,
            expires: 604800,
            now,
            headers: HeaderMap::new()
        })
        .is_ok()
    );
}

#[test]
fn signer_rejects_every_existing_signature_parameter_including_encoded_v2_names() {
    for parameter in PARAMETERS
        .iter()
        .chain(AWS_PARAMETERS)
        .chain(V2_PARAMETERS)
        .flat_map(|name| {
            [
                name.to_ascii_lowercase(),
                name.to_ascii_uppercase(),
                (*name).to_owned(),
            ]
        })
        .chain(["%45xpires".into()])
    {
        assert!(is_signed(Some(&format!("{parameter}=x"))));
        assert_matches!(
            sign_url(SignUrlRequest {
                url: &format!("http://localhost/bucket/object?{parameter}=x"),
                method: &Method::GET,
                signer: SIGNER,
                private_key: PRIVATE,
                expires: 60,
                now: parse_timestamp(DATE).unwrap(),
                headers: HeaderMap::new(),
            }),
            Err(SigningError::ExistingSigningParameters),
            "{parameter}"
        );
    }
}

#[tokio::test]
async fn raw_paths_query_sorting_and_header_normalization_preserve_signed_distinctions() {
    let now = parse_timestamp(DATE).unwrap();
    for path in [
        "/bucket/a%2Fb",
        "/bucket/%C3%A9%E6%97%A5",
        "/bucket/a//b/",
        "/bucket/a%2F..%2Fb",
        "/bucket/.%2Fx",
        "/bucket/%25%2B%20%3F",
    ] {
        let url = signed(
            &format!("http://localhost:8080{path}?z=hello+world&%C3%A9=%2B%25&a=%2F"),
            &Method::HEAD,
            HeaderMap::new(),
        );
        assert!(
            verify(&url, &Method::HEAD, HeaderMap::new(), now)
                .await
                .is_ok(),
            "{url}"
        );
        assert!(url.contains("a=%2F&z=hello%20world"));
    }
    let mut headers = HeaderMap::new();
    headers.append("x-reviewer", "  jane\t  doe  ".parse().unwrap());
    headers.append("x-reviewer", " john ".parse().unwrap());
    let url = signed("http://localhost/bucket/o", &Method::GET, headers);
    let mut equivalent = HeaderMap::new();
    equivalent.insert("X-Reviewer", "jane doe,john".parse().unwrap());
    assert!(
        verify(&url, &Method::GET, equivalent.clone(), now)
            .await
            .is_ok()
    );
    equivalent.insert("x-reviewer", "john,jane doe".parse().unwrap());
    assert_eq!(
        verify(&url, &Method::GET, equivalent, now).await,
        Err(Failure::Mismatch)
    );
    assert_eq!(canonical_path("/bucket/a%2fb").unwrap(), "/bucket/a%2fb");
    assert_eq!(canonical_path("/bucket/a@!b").unwrap(), "/bucket/a%40%21b");
    assert!(canonical_path("/bad%2").is_err());
}

/// The canonical request a signed URL signs, which declares `UNSIGNED-PAYLOAD`.
fn unsigned_canonical(
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    query: &BTreeMap<String, String>,
    signed: &str,
    host: CanonicalHost,
) -> String {
    let signed = SignedHeaders::try_from(signed).unwrap();
    CanonicalRequest {
        method,
        uri,
        headers,
        query,
        signed: &signed,
        payload: CanonicalPayload::Unsigned,
    }
    .render(host)
    .unwrap()
}

#[test]
fn canonical_headers_match_the_official_published_example() {
    let mut headers = HeaderMap::new();
    headers.insert("host", "storage.googleapis.com".parse().unwrap());
    headers.insert("content-type", "text/plain".parse().unwrap());
    headers.append("x-goog-meta-reviewer", "jane".parse().unwrap());
    headers.append("x-goog-meta-reviewer", "john".parse().unwrap());
    let canonical = unsigned_canonical(
        &Method::GET,
        &"/example-bucket/tabby.jpeg".parse().unwrap(),
        &headers,
        &BTreeMap::new(),
        "content-type;host;x-goog-meta-reviewer",
        CanonicalHost::AsSent,
    );
    assert_eq!(
        canonical,
        "GET\n/example-bucket/tabby.jpeg\n\ncontent-type:text/plain\nhost:storage.googleapis.com\nx-goog-meta-reviewer:jane,john\n\ncontent-type;host;x-goog-meta-reviewer\nUNSIGNED-PAYLOAD"
    );
}

#[test]
fn canonical_query_sorts_decoded_names_before_encoding() {
    let mut headers = HeaderMap::new();
    headers.insert("host", "localhost:4443".parse().unwrap());
    let query = BTreeMap::from([
        ("a".into(), "a b".into()),
        ("+".into(), "+".into()),
        ("é".into(), "日".into()),
    ]);
    let canonical = |host| {
        unsigned_canonical(
            &Method::GET,
            &"/bucket/o?a=a+b&%2B=%2B&%C3%A9=%E6%97%A5".parse().unwrap(),
            &headers,
            &query,
            "host",
            host,
        )
    };
    assert_eq!(
        canonical(CanonicalHost::AsSent),
        "GET\n/bucket/o\n%2B=%2B&a=a%20b&%C3%A9=%E6%97%A5\nhost:localhost:4443\n\nhost\nUNSIGNED-PAYLOAD"
    );
    // Only the host line loses the port; everything else stays as sent.
    assert_eq!(
        canonical(CanonicalHost::WithoutPort),
        "GET\n/bucket/o\n%2B=%2B&a=a%20b&%C3%A9=%E6%97%A5\nhost:localhost\n\nhost\nUNSIGNED-PAYLOAD"
    );
}

#[test]
fn only_an_explicit_port_is_removed_from_a_host() {
    for (host, expected) in [
        ("localhost:4443", Some("localhost")),
        ("127.0.0.1:0", Some("127.0.0.1")),
        ("localhost:80", Some("localhost")),
        (
            "bucket.storage.example.invalid:4443",
            Some("bucket.storage.example.invalid"),
        ),
        ("[::1]:4443", Some("[::1]")),
        ("localhost", None),
        ("[::1]", None),
        ("localhost:", None),
        (":4443", None),
        ("localhost:+1", None),
        ("localhost:65536", None),
        ("a:b:4443", None),
    ] {
        assert_eq!(host_without_port(host), expected, "{host}");
    }
}

#[tokio::test]
async fn signer_normalizes_default_ports_and_verifier_rejects_conflicting_absolute_authority() {
    let now = parse_timestamp(DATE).unwrap();
    for (base, expected) in [
        ("http://localhost:80", "http://localhost/"),
        ("https://localhost:443", "https://localhost/"),
        ("http://[::1]:80", "http://[::1]/"),
    ] {
        let url = signed(&format!("{base}/bucket/o"), &Method::GET, HeaderMap::new());
        assert!(url.starts_with(expected), "{url}");
        assert!(
            verify(&url, &Method::GET, HeaderMap::new(), now)
                .await
                .is_ok()
        );
        let mut headers = HeaderMap::new();
        headers.insert("host", base.split_once("://").unwrap().1.parse().unwrap());
        assert_eq!(
            verify(&url, &Method::GET, headers, now).await,
            Err(Failure::Mismatch)
        );
    }
    let url = signed("http://localhost/bucket/o", &Method::GET, HeaderMap::new());
    let mut headers = HeaderMap::new();
    headers.insert("host", "localhost".parse().unwrap());
    assert_eq!(
        verify(
            &url.replace("http://localhost/", "http://other.invalid/"),
            &Method::GET,
            headers,
            now
        )
        .await,
        Err(Failure::Mismatch)
    );
}

#[tokio::test]
async fn content_sha256_is_bound_when_supplied_and_extension_headers_must_be_signed() {
    let now = parse_timestamp(DATE).unwrap();
    for payload in [
        "UNSIGNED-PAYLOAD",
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ] {
        let mut headers = HeaderMap::new();
        headers.insert("x-goog-content-sha256", payload.parse().unwrap());
        let mut canonical_headers = headers.clone();
        canonical_headers.insert("host", "localhost".parse().unwrap());
        let canonical = unsigned_canonical(
            &Method::PUT,
            &"http://localhost/bucket/o".parse().unwrap(),
            &canonical_headers,
            &BTreeMap::new(),
            "host;x-goog-content-sha256",
            CanonicalHost::AsSent,
        );
        assert_eq!(
            canonical,
            format!(
                "PUT\n/bucket/o\n\nhost:localhost\nx-goog-content-sha256:{payload}\n\nhost;x-goog-content-sha256\nUNSIGNED-PAYLOAD"
            )
        );
        let url = signed("http://localhost/bucket/o", &Method::GET, headers.clone());
        assert!(
            verify(&url, &Method::GET, headers.clone(), now)
                .await
                .is_ok()
        );
        headers.insert("x-goog-content-sha256", "0".repeat(64).parse().unwrap());
        assert_eq!(
            verify(&url, &Method::GET, headers.clone(), now).await,
            Err(Failure::Mismatch)
        );
        headers.insert("x-goog-content-sha256", "changed".parse().unwrap());
        assert_eq!(
            verify(&url, &Method::GET, headers, now).await,
            Err(Failure::Malformed)
        );
    }
    let url = signed("http://localhost/bucket/o", &Method::GET, HeaderMap::new());
    let mut headers = HeaderMap::new();
    headers.insert("x-goog-if-generation-match", "1".parse().unwrap());
    assert_eq!(
        verify(&url, &Method::GET, headers, now).await,
        Err(Failure::Malformed)
    );
    for signed in ["host;host", "x-required;host", "HOST", ""] {
        assert_eq!(
            verify(
                &url.replace(
                    "X-Goog-SignedHeaders=host",
                    &format!("X-Goog-SignedHeaders={signed}")
                ),
                &Method::GET,
                HeaderMap::new(),
                now
            )
            .await,
            Err(Failure::Malformed)
        );
    }
}

#[test]
fn registry_accepts_only_bounded_public_rsa_pem_and_rejects_private_material() {
    assert!(PublicKey::parse(PUBLIC).is_ok());
    for pem in [
        String::from_utf8(PRIVATE.to_vec()).unwrap(),
        format!("{PUBLIC}{PUBLIC}"),
        PUBLIC.replace("MIIB", "AAAA"),
        "-----BEGIN PUBLIC KEY-----\nAA==\n-----END PUBLIC KEY-----".into(),
        "x".repeat(4097),
    ] {
        assert!(PublicKey::parse(&pem).is_err());
        let value = json!({"identities":[{"id":SIGNER,"tokens":[],"public_keys":[pem]}]});
        assert!(
            Registry::parse(&serde_json::to_vec(&value).unwrap())
                .unwrap_err()
                .to_string()
                .contains("public_keys")
        );
    }
    // A service account can hold more keys than the 8 this file once allowed.
    let value = json!({"identities":[{"id":SIGNER,"tokens":[],"public_keys":vec![PUBLIC;9]}]});
    assert!(Registry::parse(&serde_json::to_vec(&value).unwrap()).is_ok());
    let value = json!({"identities":[{"id":SIGNER,"tokens":[],"public_keys":[]}]});
    assert!(Registry::parse(&serde_json::to_vec(&value).unwrap()).is_err());
}

/// The dispatch predicates test prefixes of every `Authorization` value, while the exact
/// parsers and the AWS dialect read one value or a longer prefix, so near-miss values and
/// several values are classified differently by each.
#[test]
fn authorization_prefixes_select_dispatch_and_dialect() {
    for (values, expected) in [
        (
            &["GOOG4x"][..],
            "signed=true v4=true legacy=false legacy_aws=false dialect=google",
        ),
        (
            &["AWS4x"][..],
            "signed=true v4=true legacy=false legacy_aws=false dialect=google",
        ),
        (
            &["AWS4-HMAC-SHA256 x"][..],
            "signed=true v4=true legacy=false legacy_aws=false dialect=aws",
        ),
        (
            &["GOOG1x"][..],
            "signed=true v4=false legacy=true legacy_aws=false dialect=google",
        ),
        (
            &["AWS"][..],
            "signed=true v4=false legacy=true legacy_aws=false dialect=google",
        ),
        (
            &["AWS k:s"][..],
            "signed=true v4=false legacy=true legacy_aws=true dialect=aws",
        ),
        (
            &["Bearer t"][..],
            "signed=false v4=false legacy=false legacy_aws=false dialect=google",
        ),
        (
            &["Bearer t", "AWS k:s"][..],
            "signed=true v4=false legacy=true legacy_aws=false dialect=google",
        ),
        (
            &["AWS k:s", "Bearer t"][..],
            "signed=true v4=false legacy=true legacy_aws=true dialect=aws",
        ),
        (
            &["Bearer t", "AWS4-HMAC-SHA256 x"][..],
            "signed=true v4=true legacy=false legacy_aws=false dialect=aws",
        ),
    ] {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append("authorization", value.parse().unwrap());
        }
        let dialect = match ExtensionDialect::of(None, &headers) {
            ExtensionDialect::Aws => "aws",
            ExtensionDialect::Google => "google",
        };
        let classified = format!(
            "signed={} v4={} legacy={} legacy_aws={} dialect={dialect}",
            SignatureKind::of(None, &headers).is_some(),
            has_v4_header(&headers),
            has_legacy_header(&headers),
            first_authorization_scheme(&headers) == Some(AuthorizationScheme::AwsLegacy),
        );
        assert_eq!(classified, expected, "{values:?}");
    }
}

/// V2 query parameters win over every header and V4 parameter, a legacy `Authorization` value
/// wins over V4, and query names count after lenient percent and `+` decoding.
#[test]
fn signature_kind_ranks_query_names_and_authorization_values() {
    for (query, authorization, expected) in [
        (None, None, None),
        (Some("alt=media&generation=1"), None, None),
        (Some("X-Goog-Date=1"), None, Some(SignatureKind::V4)),
        (Some("x-amz-credential=k"), None, Some(SignatureKind::V4)),
        (Some("X%2DGoog%2DDate=1"), None, Some(SignatureKind::V4)),
        (
            Some("X-Goog-Date=1&Expires=2"),
            None,
            Some(SignatureKind::V2Query),
        ),
        (
            Some("%47oogleAccessId=a"),
            None,
            Some(SignatureKind::V2Query),
        ),
        (Some("Google+AccessId=a"), None, None),
        (Some("Google%zzAccessId=a"), None, None),
        (
            Some("Signature=s"),
            Some("GOOG1 k:s"),
            Some(SignatureKind::V2Query),
        ),
        (
            Some("X-Goog-Date=1"),
            Some("AWS k:s"),
            Some(SignatureKind::LegacyHeader),
        ),
        (None, Some("AWS4-HMAC-SHA256 x"), Some(SignatureKind::V4)),
        (None, Some("Bearer t"), None),
    ] {
        let mut headers = HeaderMap::new();
        if let Some(value) = authorization {
            headers.insert("authorization", value.parse().unwrap());
        }
        assert_eq!(
            SignatureKind::of(query, &headers),
            expected,
            "{query:?} {authorization:?}"
        );
    }
}
