//! Pure construction of public object URLs. Building a URL never grants or checks access; whether
//! the URL is servable depends entirely on IAM/ACL state at request time.

use crate::{
    bucket::name::{InvalidBucketName, validate as validate_bucket_name},
    object::name::validate as validate_object_name,
};

/// A host or virtual-host domain that is not a plain DNS name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("virtual-host domain must be a DNS name without scheme, port, wildcard or trailing dot")]
pub struct InvalidDnsName;

pub(crate) fn validate_dns_name(value: &str) -> Result<(), InvalidDnsName> {
    if value.is_empty()
        || value.len() > 253
        || value.parse::<std::net::IpAddr>().is_ok()
        || !value.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .as_bytes()
                    .last()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(InvalidDnsName);
    }
    Ok(())
}

/// Whether `path` lies under a JSON API or emulator namespace, which neither an XML path-style
/// request nor a public object URL may claim.
pub(crate) fn reserved_path(path: &str) -> bool {
    [
        "/storage/v1",
        "/upload/storage/v1",
        "/download/storage/v1",
        "/batch/storage/v1",
        "/_internal",
    ]
    .iter()
    .any(|prefix| {
        path == *prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|tail| tail.starts_with('/'))
    })
}

/// Why a base URL, public origin or object URL was rejected. `Display` is the operator-facing
/// diagnostic that CLI output and configuration reports show verbatim.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UrlError {
    #[error("invalid base URL")]
    InvalidBaseUrl,
    #[error("base URL must be an absolute HTTP(S) URL without credentials, query or fragment")]
    UnsupportedBaseUrl,
    #[error("missing base URL authority")]
    MissingAuthority,
    #[error("missing base URL scheme")]
    MissingScheme,
    #[error("invalid base URL port; use an integer in 0..=65535")]
    InvalidBasePort,
    #[error("public_base_url must be an HTTP(S) origin with a root path only")]
    OriginHasPath,
    #[error(
        "public_base_url port must be in 1..=65535; use a reachable port such as http://storage.invalid:4443"
    )]
    OriginPortZero,
    #[error("invalid public_base_url IPv6 address")]
    InvalidOriginIpv6,
    #[error(
        "ambiguous numeric public hostname; use canonical IPv4 such as http://127.0.0.1 or a DNS name ending in a nonnumeric label"
    )]
    AmbiguousNumericHost,
    #[error("invalid public origin authority")]
    InvalidOriginAuthority,
    #[error(transparent)]
    InvalidDnsName(#[from] InvalidDnsName),
    #[error("bucket: {0}")]
    InvalidBucket(InvalidBucketName),
    #[error("object: {0}")]
    InvalidObject(String),
    #[error("object URL collides with a reserved API namespace")]
    ReservedNamespace,
    #[error("virtual-host base URL must not have a path prefix")]
    VirtualHostPathPrefix,
    #[error("bucket name must be a DNS label sequence for virtual-host URLs")]
    VirtualHostBucketNotDns,
    #[error("invalid virtual-host base URL port")]
    InvalidVirtualHostPort,
}

#[derive(Clone, Debug)]
enum OriginHost {
    Dns(String),
    Ipv4(std::net::Ipv4Addr),
    Ipv6(std::net::Ipv6Addr),
}

/// A validated public origin; private fields keep routing and displayed URLs consistent.
#[derive(Clone, Debug)]
pub(crate) struct PublicOrigin {
    base: String,
    authority: hyper::http::uri::Authority,
    host: OriginHost,
}

/// Classifies the host of a public origin. A numeric-looking name that is not a plain IPv4
/// address could be read as one by some clients, so it is refused rather than treated as DNS.
fn origin_host(host: &str) -> Result<OriginHost, UrlError> {
    if host.starts_with('[') {
        return host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse()
            .map(OriginHost::Ipv6)
            .map_err(|_| UrlError::InvalidOriginIpv6);
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return Ok(OriginHost::Ipv4(ip));
    }
    let last = host.rsplit('.').next().unwrap_or_default();
    if !last.is_empty()
        && (last.bytes().all(|byte| byte.is_ascii_digit())
            || last
                .strip_prefix("0x")
                .or_else(|| last.strip_prefix("0X"))
                .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit())))
    {
        return Err(UrlError::AmbiguousNumericHost);
    }
    validate_dns_name(host)?;
    Ok(OriginHost::Dns(crate::net::normalized_host(
        host,
        crate::net::TrailingDot::Preserve,
    )))
}

impl std::str::FromStr for PublicOrigin {
    type Err = UrlError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let base = normalize_base_url(value)?;
        let uri: hyper::Uri = base.parse().map_err(|_| UrlError::InvalidBaseUrl)?;
        if !uri.path().trim_matches('/').is_empty() {
            return Err(UrlError::OriginHasPath);
        }
        let authority = uri.authority().ok_or(UrlError::MissingAuthority)?;
        if authority.port_u16() == Some(0) {
            return Err(UrlError::OriginPortZero);
        }
        let host = origin_host(authority.host())?;
        let host_text = match &host {
            OriginHost::Dns(name) => name.clone(),
            OriginHost::Ipv4(ip) => ip.to_string(),
            OriginHost::Ipv6(ip) => format!("[{ip}]"),
        };
        let scheme = uri.scheme_str().ok_or(UrlError::MissingScheme)?;
        let port = authority
            .port_u16()
            .filter(|port| !matches!((scheme, port), ("http", 80) | ("https", 443)));
        let authority_text = format!("{host_text}{}", port.map_or_default(|p| format!(":{p}")));
        Ok(Self {
            base: format!("{scheme}://{authority_text}"),
            authority: authority_text
                .parse()
                .map_err(|_| UrlError::InvalidOriginAuthority)?,
            host,
        })
    }
}

impl PublicOrigin {
    pub(crate) fn as_str(&self) -> &str {
        &self.base
    }

    pub(crate) fn dns_name(&self) -> Option<&str> {
        match &self.host {
            OriginHost::Dns(name) => Some(name),
            OriginHost::Ipv4(_) | OriginHost::Ipv6(_) => None,
        }
    }

    pub(crate) fn authority(&self) -> &hyper::http::uri::Authority {
        &self.authority
    }
}

/// Validate an advertised base URL with the same rules as `api_base_url` and trim trailing
/// slashes so callers can append `/<path>` without producing `//`.
pub(crate) fn normalize_base_url(value: &str) -> Result<String, UrlError> {
    let uri: hyper::Uri = value.parse().map_err(|_| UrlError::InvalidBaseUrl)?;
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || uri.authority().is_none_or(|a| a.as_str().contains('@'))
        || uri.query().is_some()
        || value.contains('#')
    {
        return Err(UrlError::UnsupportedBaseUrl);
    }
    let authority = uri.authority().ok_or(UrlError::MissingAuthority)?;
    if authority.as_str() != authority.host() && authority.port_u16().is_none() {
        return Err(UrlError::InvalidBasePort);
    }
    Ok(value.trim_end_matches('/').to_owned())
}

/// Return the path and query of an absolute `target` below the advertised `base` URL, or `None`
/// when it names another origin or leaves the base path. Both origins go through the public
/// origin normalization, so case and default ports compare equal while credentials, other
/// schemes, hosts or ports never match: an absolute URL is never a route to another server.
pub(crate) fn path_below_base<'a>(target: &'a str, base: &str) -> Option<&'a str> {
    let (origin, rest) = split_origin(target)?;
    let (base_origin, base_path) = split_origin(base)?;
    if origin.parse::<PublicOrigin>().ok()?.base != base_origin.parse::<PublicOrigin>().ok()?.base {
        return None;
    }
    let below = rest.strip_prefix(base_path.trim_end_matches('/'))?;
    below.starts_with('/').then_some(below)
}

/// Whether a client-supplied authority may appear in an advertised URL. The value reaches
/// `Location` headers and JSON links, so it must be exactly a host and an optional connectable
/// port: `Authority` alone also accepts userinfo, reg-name delimiters, unvalidated brackets and
/// text between the brackets and the port.
pub(crate) fn is_advertisable_authority(authority: &hyper::http::uri::Authority) -> bool {
    let host = authority.host();
    let host_is_valid = match host.strip_circumfix('[', ']') {
        Some(address) => address.parse::<std::net::Ipv6Addr>().is_ok(),
        None => {
            !host.is_empty()
                && host
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
        }
    };
    let port_is_valid = match authority.as_str().strip_prefix(host) {
        Some("") => true,
        Some(port) => authority
            .port_u16()
            .is_some_and(|number| number != 0 && port == format!(":{number}")),
        None => false,
    };
    host_is_valid && port_is_valid
}

/// The raw path and query of an absolute link; `None` when it has no origin to replace.
fn below_origin(link: &str) -> Option<hyper::http::uri::PathAndQuery> {
    let parts = link.parse::<hyper::Uri>().ok()?.into_parts();
    parts.authority?;
    parts.path_and_query
}

/// `link` with its origin replaced by `base`, which must have no path prefix.
pub(crate) fn with_origin(link: &str, base: &str) -> Option<String> {
    below_origin(link).map(|target| format!("{base}{target}"))
}

/// Whether two absolute links differ at most in their origin.
pub(crate) fn same_below_origin(first: &str, second: &str) -> bool {
    below_origin(first)
        .zip(below_origin(second))
        .is_some_and(|(first, second)| first == second)
}

/// Split `scheme://authority` from the raw remainder without decoding or normalizing the path.
fn split_origin(url: &str) -> Option<(&str, &str)> {
    let (_, after_scheme) = url.split_once("://")?;
    let end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    Some(url.split_at(url.len() - after_scheme.len() + end))
}

/// Normalize a public origin before deriving routing domains or signing helper URLs.
pub(crate) fn normalize_public_base_url(value: &str) -> Result<String, UrlError> {
    value.parse::<PublicOrigin>().map(|origin| origin.base)
}

/// Build `<base>/<bucket>/<encoded object>` for the XML-style path endpoint.
pub fn public_object_url(base_url: &str, bucket: &str, object: &str) -> Result<String, UrlError> {
    let base = normalize_base_url(base_url)?;
    validate_bucket_name(bucket).map_err(UrlError::InvalidBucket)?;
    validate_object_name(object)
        .map_err(|_| UrlError::InvalidObject("Invalid object name".into()))?;
    let path = format!("/{bucket}/{}", encode_object_name(object));
    if reserved_path(&path) {
        return Err(UrlError::ReservedNamespace);
    }
    Ok(format!("{base}{path}"))
}

/// Build the final bucket host before signing; virtual-host bases must have no path prefix.
pub(crate) fn virtual_host_object_url(
    base_url: &str,
    bucket: &str,
    object: &str,
) -> Result<String, UrlError> {
    let base = normalize_base_url(base_url)?;
    validate_bucket_name(bucket).map_err(UrlError::InvalidBucket)?;
    validate_object_name(object)
        .map_err(|_| UrlError::InvalidObject("Invalid object name".into()))?;
    let uri: hyper::Uri = base.parse().map_err(|_| UrlError::InvalidBaseUrl)?;
    if uri.path() != "/" && !uri.path().is_empty() {
        return Err(UrlError::VirtualHostPathPrefix);
    }
    let authority = uri.authority().ok_or(UrlError::MissingAuthority)?;
    validate_dns_name(authority.host())?;
    validate_dns_name(bucket).map_err(|_| UrlError::VirtualHostBucketNotDns)?;
    let host = format!(
        "{bucket}.{}",
        crate::net::normalized_host(authority.host(), crate::net::TrailingDot::Preserve)
    );
    validate_dns_name(&host)?;
    if authority.as_str().contains(':') && authority.port_u16().is_none() {
        return Err(UrlError::InvalidVirtualHostPort);
    }
    Ok(format!(
        "{}://{host}{}/{}",
        uri.scheme_str().ok_or(UrlError::MissingScheme)?,
        authority
            .port_u16()
            .map_or_default(|port| format!(":{port}")),
        encode_object_name(object)
    ))
}

/// Percent-encode every UTF-8 byte except RFC 3986 unreserved characters and `/`. Clients and
/// proxies normalize `.` and `..` path segments away, so when any segment is a dot segment every
/// `/` is encoded as `%2F` and the whole name stays a single opaque path segment.
pub fn encode_object_name(object: &str) -> String {
    let keep_slash = !object
        .split('/')
        .any(|segment| matches!(segment, "." | ".."));
    let mut encoded = String::with_capacity(object.len());
    for byte in object.bytes() {
        if is_unreserved(byte) || (byte == b'/' && keep_slash) {
            encoded.push(byte as char);
        } else {
            push_percent_encoded(&mut encoded, byte);
        }
    }
    encoded
}

/// Encode a name for an XML listing answered with `encoding-type=url`: ASCII alphanumerics,
/// `*`, `-`, `.`, `_` and `/` stay, a space becomes `+`, and every other UTF-8 byte becomes
/// `%XX` with uppercase hex digits.
///
/// Cloud Storage was recorded (2026-11-16) writing a space as `+` and keeping `/` in a version 2
/// object listing. The rest follows application/x-www-form-urlencoded by assumption, since only
/// those two characters were recorded; it keeps `+` distinguishable from a space.
pub(crate) fn encode_listing_name(name: &str) -> String {
    let mut encoded = String::with_capacity(name.len());
    for byte in name.bytes() {
        match byte {
            b' ' => encoded.push('+'),
            b'*' | b'-' | b'.' | b'_' | b'/' => encoded.push(char::from(byte)),
            _ if byte.is_ascii_alphanumeric() => encoded.push(char::from(byte)),
            _ => push_percent_encoded(&mut encoded, byte),
        }
    }
    encoded
}

pub(crate) fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
}

/// Encode a literal path segment or query component using RFC 3986 unreserved bytes.
pub(crate) fn encode_unreserved(raw: &str) -> String {
    let mut result = String::with_capacity(raw.len());
    push_unreserved(&mut result, raw);
    result
}

/// Append `raw` encoded as [`encode_unreserved`] does, so a caller joining several components
/// builds one string.
pub(crate) fn push_unreserved(out: &mut String, raw: &str) {
    for byte in raw.bytes() {
        if is_unreserved(byte) {
            out.push(char::from(byte));
        } else {
            push_percent_encoded(out, byte);
        }
    }
}

/// Append `%XX` with uppercase hex digits, shared by object paths and signed URLs.
#[expect(
    clippy::indexing_slicing,
    reason = "each hex alphabet index is masked or shifted to four bits"
)]
pub(crate) fn push_percent_encoded(out: &mut String, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(char::from(HEX[usize::from(byte >> 4)]));
    out.push(char::from(HEX[usize::from(byte & 0x0f)]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn links_compare_and_rebase_below_their_origin_only() {
        let link = "http://gcs:4443/storage/v1/b/b/o/a%2Fb?generation=1&alt=media";
        assert_eq!(
            with_origin(link, "https://localhost:54321").as_deref(),
            Some("https://localhost:54321/storage/v1/b/b/o/a%2Fb?generation=1&alt=media")
        );
        assert_eq!(with_origin("not a link", "http://gcs"), None);
        assert!(same_below_origin(
            link,
            "https://localhost:54321/storage/v1/b/b/o/a%2Fb?generation=1&alt=media"
        ));
        assert!(!same_below_origin(
            link,
            "http://gcs:4443/storage/v1/b/b/o/a%2Fb?generation=2&alt=media"
        ));
        assert!(!same_below_origin(link, "/storage/v1/b/b/o/a%2Fb"));
    }

    #[test]
    fn public_origins_normalize_dns_ips_ports_and_root_paths() {
        for (input, expected) in [
            (
                "https://Storage.Example.Invalid:443///",
                "https://storage.example.invalid",
            ),
            ("http://storage.invalid:80/", "http://storage.invalid"),
            (
                "http://storage.invalid:8080/",
                "http://storage.invalid:8080",
            ),
            ("http://127.0.0.1:80/", "http://127.0.0.1"),
            ("https://[0:0:0:0:0:0:0:1]:443/", "https://[::1]"),
            ("http://[::1]:8080/", "http://[::1]:8080"),
        ] {
            assert_eq!(normalize_public_base_url(input).unwrap(), expected);
        }
        for input in [
            "http://storage.invalid/prefix",
            "http://storage.invalid/%2F",
            "http://storage.invalid:invalid",
            "http://storage.invalid:65536",
            "http://storage.invalid:",
            "http://storage.invalid:0",
            "https://127.0.0.1:0",
            "http://[::1]:0",
            "http://bad_name.invalid",
            "http://storage.invalid.",
            "http://[bad]",
            "http://user@storage.invalid",
            "http://storage.invalid?",
            "http://storage.invalid/#fragment",
            "ftp://storage.invalid",
            "http://127.1",
            "http://0x7f.0.0.1",
            "http://2130706433",
            "http://0177.0.0.1",
            "http://storage.123",
            "http://storage.0xFF",
            "http://storage.0x",
            "http://999.999.999.999",
            "",
        ] {
            assert!(normalize_public_base_url(input).is_err(), "{input}");
        }
    }

    fn public_origin_inputs() -> impl Strategy<Value = String> {
        let hosts = prop_oneof![
            proptest::collection::vec(
                prop_oneof![
                    "[a-zA-Z][a-zA-Z0-9-]{0,61}[a-zA-Z0-9]".boxed(),
                    "[0-9]{1,63}".boxed(),
                    Just("x".repeat(63)).boxed(),
                ],
                2..4
            )
            .prop_map(|labels| format!("Mixed.{}.Invalid", labels.join("."))),
            any::<[u8; 4]>().prop_map(|ip| std::net::Ipv4Addr::from(ip).to_string()),
            any::<[u16; 8]>().prop_map(|ip| format!(
                "[{:04X}:{:04X}:{:04X}:{:04X}:{:04X}:{:04X}:{:04X}:{:04X}]",
                ip[0], ip[1], ip[2], ip[3], ip[4], ip[5], ip[6], ip[7]
            )),
        ];
        (
            any::<bool>(),
            hosts,
            prop_oneof![
                Just(None),
                Just(Some(80)),
                Just(Some(443)),
                (1..=u16::MAX).prop_map(Some)
            ],
            0..8usize,
        )
            .prop_map(|(https, host, port, slashes)| {
                format!(
                    "{}://{host}{}{}",
                    if https { "https" } else { "http" },
                    port.map_or_default(|port| format!(":{port}")),
                    "/".repeat(slashes)
                )
            })
    }

    proptest! {
        #[test]
        fn normalized_public_origins_are_idempotent(input in public_origin_inputs()) {
            let origin = input.parse::<PublicOrigin>().unwrap();
            let normalized = origin.as_str();
            prop_assert_eq!(normalize_public_base_url(normalized).unwrap(), normalized);
            let url = public_object_url(normalized, "my-bucket", "a b").unwrap();
            prop_assert_eq!(&url, &format!("{normalized}/my-bucket/a%20b"));
            let signed = crate::auth::signature::sign_url(crate::auth::signature::SignUrlRequest {
                url: &url, method: &hyper::Method::GET, signer: "admin@example.invalid",
                private_key: include_bytes!("../fixtures/signing/test-only-private.pem"),
                expires: 60, now: std::time::SystemTime::now(), headers: hyper::HeaderMap::new()
            }).unwrap();
            let prefix = format!("{url}?");
            prop_assert!(signed.starts_with(&prefix));
            let mut headers = hyper::HeaderMap::new();
            headers.insert("host", origin.authority().as_str().parse().unwrap());
            let config = crate::config::ConfigDraft {
                compat_profile: crate::profile::CompatProfile::FakeGcsServer,
                xml_virtual_host_domains: origin.dns_name().map_or_default(|name| crate::config::VirtualHostDomains::of(&[name])),
                public_base_url: Some(origin), ..Default::default()
            }.build();
            let selected = crate::xml::select_object(&url.parse().unwrap(), &headers, &config).unwrap().unwrap();
            prop_assert_eq!(selected.bucket, "my-bucket");
        }

        #[test]
        fn prefixed_public_origins_normalize_idempotently(input in public_origin_inputs(), prefix in "[a-zA-Z0-9/]{0,32}") {
            let normalized = normalize_base_url(&format!("{}/{prefix}/", normalize_public_base_url(&input).unwrap())).unwrap();
            prop_assert_eq!(normalize_base_url(&normalized).unwrap(), normalized);
        }

        #[test]
        fn arbitrary_base_normalization_is_idempotent(input in proptest::collection::vec(any::<char>(), 0..256).prop_map(|chars| chars.into_iter().collect::<String>())) {
            if let Ok(normalized) = normalize_base_url(&input) {
                prop_assert_eq!(normalize_base_url(&normalized).unwrap(), normalized);
            }
            if let Ok(origin) = input.parse::<PublicOrigin>() {
                prop_assert_eq!(normalize_public_base_url(origin.as_str()).unwrap(), origin.as_str());
            }
        }

        #[test]
        fn public_origins_reject_port_zero(input in public_origin_inputs()) {
            let origin = input.parse::<PublicOrigin>().unwrap();
            let uri: hyper::Uri = origin.as_str().parse().unwrap();
            let input = format!("{}://{}:0", uri.scheme_str().unwrap(), uri.host().unwrap());
            prop_assert!(input.parse::<PublicOrigin>().unwrap_err().to_string().contains(":4443"));
        }
    }

    #[test]
    fn virtual_host_urls_preserve_final_authority_and_raw_object_path() {
        assert_eq!(
            virtual_host_object_url(
                "https://storage.invalid:4443/",
                "dotted.bucket",
                "é//a b/%2F"
            )
            .unwrap(),
            "https://dotted.bucket.storage.invalid:4443/%C3%A9//a%20b/%252F"
        );
        assert_eq!(
            virtual_host_object_url("http://storage.invalid", "bucket", "storage/v1/b").unwrap(),
            "http://bucket.storage.invalid/storage/v1/b"
        );
        assert_eq!(
            virtual_host_object_url("https://Storage.Invalid:4443", "bucket", "o").unwrap(),
            "https://bucket.storage.invalid:4443/o"
        );
        assert!(
            virtual_host_object_url("https://storage.invalid", "bucket_name", "o")
                .unwrap_err()
                .to_string()
                .contains("bucket name must be a DNS label sequence")
        );
        for base in [
            "http://127.0.0.1",
            "http://[::1]",
            "http://storage.invalid/prefix",
            "http://storage.invalid:invalid",
        ] {
            assert!(
                virtual_host_object_url(base, "bucket", "object").is_err(),
                "{base}"
            );
        }
    }

    fn url(object: &str) -> String {
        public_object_url("http://127.0.0.1:4443", "bucket", object).unwrap()
    }

    #[test]
    fn encodes_reserved_and_non_ascii_bytes() {
        assert_eq!(url("a b"), "http://127.0.0.1:4443/bucket/a%20b");
        assert_eq!(url("a#b?c"), "http://127.0.0.1:4443/bucket/a%23b%3Fc");
        assert_eq!(url("100%+1"), "http://127.0.0.1:4443/bucket/100%25%2B1");
        assert_eq!(url("é日"), "http://127.0.0.1:4443/bucket/%C3%A9%E6%97%A5");
        assert_eq!(url("A-z_0.9~"), "http://127.0.0.1:4443/bucket/A-z_0.9~");
        assert_eq!(
            url(":@!$&'()*,;="),
            "http://127.0.0.1:4443/bucket/%3A%40%21%24%26%27%28%29%2A%2C%3B%3D"
        );
    }

    #[test]
    fn keeps_slashes_unless_a_segment_is_a_dot_segment() {
        assert_eq!(url("a/b/c.txt"), "http://127.0.0.1:4443/bucket/a/b/c.txt");
        assert_eq!(url("a//b/"), "http://127.0.0.1:4443/bucket/a//b/");
        assert_eq!(url("/a"), "http://127.0.0.1:4443/bucket//a");
        assert_eq!(url("a/../b"), "http://127.0.0.1:4443/bucket/a%2F..%2Fb");
        assert_eq!(url("./x"), "http://127.0.0.1:4443/bucket/.%2Fx");
        assert_eq!(url("x/."), "http://127.0.0.1:4443/bucket/x%2F.");
        assert_eq!(url("a/.../b"), "http://127.0.0.1:4443/bucket/a/.../b");
        assert_eq!(url(".hidden/x"), "http://127.0.0.1:4443/bucket/.hidden/x");
    }

    #[test]
    fn listing_names_encode_form_style_and_keep_slashes() {
        // Recorded: a space becomes `+` and `/` stays.
        assert_eq!(encode_listing_name("f g"), "f+g");
        assert_eq!(encode_listing_name("d/c/"), "d/c/");
        assert_eq!(encode_listing_name("A-z_0.9*"), "A-z_0.9*");
        // A literal plus stays distinguishable from a space.
        assert_eq!(encode_listing_name("a+b c"), "a%2Bb+c");
        assert_eq!(encode_listing_name("~%&=?#"), "%7E%25%26%3D%3F%23");
        assert_eq!(encode_listing_name("é日"), "%C3%A9%E6%97%A5");
        assert_eq!(encode_listing_name("<\"'>\u{1}"), "%3C%22%27%3E%01");
        assert_eq!(encode_listing_name(""), "");
    }

    #[test]
    fn normalizes_base_urls() {
        for (base, expected) in [
            ("http://localhost:4443/", "http://localhost:4443/bucket/o"),
            ("http://localhost:4443///", "http://localhost:4443/bucket/o"),
            (
                "https://storage.example.invalid",
                "https://storage.example.invalid/bucket/o",
            ),
            (
                "http://proxy.invalid:8080/prefix/gcs/",
                "http://proxy.invalid:8080/prefix/gcs/bucket/o",
            ),
        ] {
            assert_eq!(public_object_url(base, "bucket", "o").unwrap(), expected);
        }
    }

    #[test]
    fn rejects_invalid_base_urls() {
        for base in [
            "",
            "relative",
            "/path",
            "ftp://example.invalid",
            "http://user@example.invalid",
            "http://user:secret@example.invalid",
            "http://example.invalid?q=x",
            "http://example.invalid/#fragment",
            "http://",
            "http://example.invalid\r\n",
        ] {
            assert!(public_object_url(base, "bucket", "o").is_err(), "{base:?}");
        }
    }

    #[test]
    fn rejects_invalid_bucket_names() {
        for bucket in [
            "", "ab", "UPPER", "-bucket", "bucket-", "goog-x", "a/b", "1.2.3.4",
        ] {
            let error = public_object_url("http://localhost", bucket, "o")
                .unwrap_err()
                .to_string();
            assert!(error.starts_with("bucket:"), "{bucket:?}: {error}");
        }
    }

    #[test]
    fn rejects_invalid_object_names() {
        let long = "a".repeat(1025);
        for object in [
            "",
            ".",
            "..",
            "a\rb",
            "a\nb",
            ".well-known/acme-challenge/x",
            long.as_str(),
        ] {
            let error = public_object_url("http://localhost", "bucket", object)
                .unwrap_err()
                .to_string();
            assert!(error.starts_with("object:"), "{object:?}: {error}");
        }
        assert!(public_object_url("http://localhost", "bucket", &"a".repeat(1024)).is_ok());
    }
}

#[cfg(test)]
#[test]
fn error_text_and_sources() {
    let error = InvalidDnsName;
    assert_eq!(
        error.to_string(),
        "virtual-host domain must be a DNS name without scheme, port, wildcard or trailing dot"
    );
    assert!(std::error::Error::source(&error).is_none());
}
