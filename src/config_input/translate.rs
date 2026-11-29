//! Translation of the fake-gcs-server flags into native settings, and the advice that names the
//! native spelling of a flag the server did not translate.

use super::{AliasFlag, Input, InputKind, NativeFlag, RefusedFlag, ServerFlag};
use crate::{
    bucket::Location,
    config::{Scheme, Setting},
    diagnostics::{DiagnosticSource, LogLevel},
};
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
};

/// Values that advice may quote.
pub(super) fn advice_values<'a>(
    effective: &BTreeMap<ServerFlag, &'a Input>,
) -> BTreeMap<ServerFlag, &'a str> {
    effective
        .iter()
        .map(|(flag, input)| (*flag, input.value.as_str()))
        .collect()
}

/// Empty listener parts retain their defaults; an empty Pub/Sub endpoint deliberately disables it.
fn native_value(entries: &[Input], setting: Setting) -> Option<&str> {
    [
        DiagnosticSource::Cli,
        DiagnosticSource::Environment,
        DiagnosticSource::Config,
    ]
    .into_iter()
    .find_map(|source| {
        entries.iter().find(|input| {
            input.source == source
                && input.kind == InputKind::Native
                && input.name == setting.as_str()
                && (!input.value.is_empty() || setting == Setting::PubsubEmulatorHost)
                && !input.shadowed(entries)
        })
    })
    .map(|input| input.value.as_str())
}

/// Values fixed by settings other than the flag being translated. Keeping a listener's IP is what
/// makes `--port` safe: the image stays on 0.0.0.0 and a binary on a developer's machine stays on
/// loopback, where an unauthenticated emulator belongs.
pub(super) struct TranslationBase {
    /// `None` when the configured address is malformed, which its own validation reports.
    listen: Option<SocketAddr>,
    http_ip: Option<IpAddr>,
    scheme: Option<Scheme>,
    pubsub_emulator_host: bool,
}

impl TranslationBase {
    pub(super) fn new(entries: &[Input], flags: &BTreeMap<ServerFlag, &Input>) -> Self {
        let listen = native_value(entries, Setting::Listen).map_or_else(
            || Some(crate::config::ConfigDraft::default().listen),
            |address| address.parse().ok(),
        );
        let http_ip = native_value(entries, Setting::ListenHttp)
            .and_then(|address| address.parse::<SocketAddr>().ok())
            .or(listen)
            .map(|address| address.ip());
        Self {
            listen,
            http_ip,
            scheme: native_value(entries, Setting::Scheme)
                .or_else(|| {
                    flags
                        .get(&ServerFlag::Native(NativeFlag::Scheme))
                        .map(|i| i.value.as_str())
                })
                .and_then(|scheme| scheme.parse().ok()),
            pubsub_emulator_host: native_value(entries, Setting::PubsubEmulatorHost)
                .is_some_and(|value| !value.is_empty()),
        }
    }

    /// fake-gcs-server builds `--public-host` URLs with its own scheme, `https` by default. Native
    /// `auto` serves HTTPS too, so the translation keeps that default rather than following
    /// `Scheme::primary`.
    fn public_scheme(&self) -> &'static str {
        match self.scheme {
            Some(Scheme::Http) => "http",
            Some(Scheme::Auto | Scheme::Https | Scheme::Both) | None => "https",
        }
    }
}

/// An IP as it appears before `:PORT`.
fn bracketed_ip(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    }
}

/// A supplied bind host as it appears before `:PORT`. A value that is not an address keeps its
/// spelling, so the listener's validation reports it.
fn host_text(host: &str) -> String {
    if host == "localhost" {
        return "127.0.0.1".to_owned();
    }
    host.parse().map_or_else(|_| host.to_owned(), bracketed_ip)
}

pub(super) enum FlagResolution {
    Accept(Setting, String),
    Refuse(String),
}

/// A malformed native listener stays with its own validator; every source flag resolves once.
pub(super) fn resolve_flag(
    flag: ServerFlag,
    input: &Input,
    flags: &BTreeMap<ServerFlag, &Input>,
    values: &BTreeMap<ServerFlag, &str>,
    base: &TranslationBase,
) -> Option<FlagResolution> {
    let value = |key| flags.get(&key).map(|input| input.value.as_str());
    let set = |key| value(ServerFlag::Native(key)).filter(|v: &&str| !v.is_empty());
    let text = &input.value;
    let resolved = match flag {
        ServerFlag::Native(NativeFlag::Host)
            if text != "localhost" && text.parse::<IpAddr>().is_err() =>
        {
            FlagResolution::Refuse(
                "host must be a numeric IP address or localhost; use --host 127.0.0.1".into(),
            )
        }
        ServerFlag::Native(NativeFlag::Port | NativeFlag::PortHttp)
            if text.parse::<u16>().is_err() =>
        {
            FlagResolution::Refuse(format!(
                "{} must be a port in 0..65535; supply a numeric port",
                input.key
            ))
        }
        ServerFlag::Native(NativeFlag::Host | NativeFlag::Port) => {
            let host = match set(NativeFlag::Host) {
                Some(host) => host_text(host),
                None => bracketed_ip(base.listen?.ip()),
            };
            let port = match set(NativeFlag::Port) {
                Some(port) => port.to_owned(),
                None => base.listen?.port().to_string(),
            };
            FlagResolution::Accept(Setting::Listen, format!("{host}:{port}"))
        }
        ServerFlag::Native(NativeFlag::PortHttp) if base.scheme != Some(Scheme::Both) => {
            FlagResolution::Refuse(format!(
                "{} requires scheme=both; set --scheme both or remove {}",
                input.key, input.key
            ))
        }
        ServerFlag::Native(NativeFlag::PortHttp) => {
            let host = match set(NativeFlag::Host) {
                Some(host) => host_text(host),
                None => bracketed_ip(base.http_ip?),
            };
            FlagResolution::Accept(Setting::ListenHttp, format!("{host}:{text}"))
        }
        ServerFlag::Native(NativeFlag::Scheme) => {
            FlagResolution::Accept(Setting::Scheme, text.clone())
        }
        ServerFlag::Native(NativeFlag::LogLevel) => {
            FlagResolution::Accept(Setting::LogLevel, text.clone())
        }
        ServerFlag::Alias(source) => resolve_alias(source, text, base),
        ServerFlag::Refused(source) => FlagResolution::Refuse(refused_advice(source, values)),
    };
    Some(resolved)
}

fn resolve_alias(flag: AliasFlag, text: &str, base: &TranslationBase) -> FlagResolution {
    let (setting, value) = match flag {
        AliasFlag::PublicHost => (
            Setting::PublicBaseUrl,
            format!("{}://{text}", base.public_scheme()),
        ),
        AliasFlag::Data => (Setting::SeedDir, text.to_owned()),
        AliasFlag::Backend => (Setting::Backend, "disk".into()),
        AliasFlag::CertLocation => (Setting::TlsCert, text.to_owned()),
        AliasFlag::PrivateKeyLocation => (Setting::TlsKey, text.to_owned()),
        AliasFlag::EventPubsubProjectId
        | AliasFlag::EventPubsubTopic
        | AliasFlag::EventBucket
        | AliasFlag::EventObjectPrefix
        | AliasFlag::EventList
            if !base.pubsub_emulator_host =>
        {
            return FlagResolution::Refuse(event_advice(flag));
        }
        AliasFlag::EventList if text.trim() == "none" => {
            return FlagResolution::Refuse("event.list=none is not a fake-gcs-server event selection. Use native --event-list none to disable the global notification rule deliberately".into());
        }
        AliasFlag::EventPubsubProjectId => (Setting::EventPubsubProjectId, text.to_owned()),
        AliasFlag::EventPubsubTopic => (Setting::EventPubsubTopic, text.to_owned()),
        AliasFlag::EventBucket => (Setting::EventBucket, text.to_owned()),
        AliasFlag::EventObjectPrefix => (Setting::EventObjectPrefix, text.to_owned()),
        AliasFlag::EventList => (Setting::EventList, text.to_owned()),
    };
    FlagResolution::Accept(setting, value)
}

pub(super) fn shell_value(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn event_advice(flag: AliasFlag) -> String {
    format!(
        "use --{} (GCS_MIMIC_{}) with --pubsub-emulator-host HOST:PORT or PUBSUB_EMULATOR_HOST; fake-gcs-server can publish to Google, but gcs-mimic never publishes to Google",
        flag.as_str().replace('.', "-"),
        flag.as_str().replace(['.', '-'], "_").to_ascii_uppercase()
    )
}

fn component<'a>(
    values: &BTreeMap<ServerFlag, &'a str>,
    key: NativeFlag,
    default: &'a str,
) -> &'a str {
    values
        .get(&ServerFlag::Native(key))
        .copied()
        .filter(|v| !v.is_empty())
        .unwrap_or(default)
}

pub(super) fn safe_url(value: &str) -> bool {
    value.parse::<hyper::Uri>().is_ok_and(|uri| {
        crate::url::normalize_base_url(value).is_ok()
            && uri.authority().is_some_and(|a| {
                a.host().trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
                    || crate::url::validate_dns_name(a.host()).is_ok()
            })
            && !value.chars().any(char::is_control)
    })
}

pub(super) fn flag_advice(
    flag: ServerFlag,
    values: &BTreeMap<ServerFlag, &str>,
    base: &TranslationBase,
) -> String {
    match flag {
        ServerFlag::Native(flag) => native_advice(flag, values),
        ServerFlag::Alias(flag) => alias_advice(flag, values, base),
        ServerFlag::Refused(flag) => refused_advice(flag, values),
    }
}

fn native_advice(flag: NativeFlag, values: &BTreeMap<ServerFlag, &str>) -> String {
    let host = component(values, NativeFlag::Host, "0.0.0.0")
        .parse()
        .map_or_else(|_| "<IP_ADDRESS>".into(), bracketed_ip);
    let port = component(values, NativeFlag::Port, "4443")
        .parse::<u16>()
        .map_or_else(|_| "<PORT_0_TO_65535>".into(), |p| p.to_string());
    let scheme = component(values, NativeFlag::Scheme, Scheme::default().as_str());
    let value = values
        .get(&ServerFlag::Native(flag))
        .copied()
        .unwrap_or_default();
    match flag {
        NativeFlag::Host | NativeFlag::Port => format!("use --host IP --port PORT or GCS_MIMIC_LISTEN={host}:{port}; use a valid IP address and port 0..65535"),
        NativeFlag::Scheme if scheme.parse::<Scheme>().is_ok() => format!("use GCS_MIMIC_SCHEME={scheme} or --scheme {scheme}"),
        NativeFlag::Scheme => "use GCS_MIMIC_SCHEME=auto, http, https or both; auto serves HTTP and HTTPS on listen, both serves HTTPS on listen and HTTP on listen_http".into(),
        NativeFlag::PortHttp => {
            let port = component(values, NativeFlag::PortHttp, "8000").parse::<u16>()
                .map_or_else(|_| "<PORT_0_TO_65535>".into(), |p| p.to_string());
            format!("use GCS_MIMIC_SCHEME=both with GCS_MIMIC_LISTEN_HTTP={host}:{port}; the primary GCS_MIMIC_LISTEN serves HTTPS")
        }
        NativeFlag::LogLevel => match value.parse::<LogLevel>() {
            Ok(level) => {
                let level = level.as_str();
                format!("use GCS_MIMIC_LOG_LEVEL={level} or --log-level {level}; this controls runtime stderr events and informational diagnostics, not validation warnings/errors or stdout lifecycle events")
            }
            Err(_) => "use GCS_MIMIC_LOG_LEVEL=info or --log-level info; supported levels are debug, info, warn or error".into(),
        },
    }
}

fn alias_advice(
    flag: AliasFlag,
    values: &BTreeMap<ServerFlag, &str>,
    base: &TranslationBase,
) -> String {
    let value = values
        .get(&ServerFlag::Alias(flag))
        .copied()
        .unwrap_or_default();
    match flag {
        AliasFlag::PublicHost => {
            let url = format!("{}://{value}", base.public_scheme());
            let example = crate::url::normalize_public_base_url(&url)
                .unwrap_or_else(|_| "https://storage.example.invalid:4443".into());
            format!("use --public-base-url {} (GCS_MIMIC_PUBLIC_BASE_URL={example}); public-host subdomains select virtual-host buckets, so call the JSON API through a host outside those subdomains or set --api-base-url explicitly", shell_value(&example))
        }
        AliasFlag::Data => "use --seed-dir PATH or GCS_MIMIC_SEED_DIR; fixtures replay on every startup".into(),
        AliasFlag::Backend => "use --backend disk or --backend memory".into(),
        AliasFlag::CertLocation | AliasFlag::PrivateKeyLocation => "supply both --tls-cert PATH (GCS_MIMIC_TLS_CERT) and --tls-key PATH (GCS_MIMIC_TLS_KEY); one-sided overrides fail".into(),
        AliasFlag::EventPubsubProjectId
        | AliasFlag::EventPubsubTopic
        | AliasFlag::EventBucket
        | AliasFlag::EventObjectPrefix
        | AliasFlag::EventList => event_advice(flag),
    }
}

fn refused_advice(flag: RefusedFlag, values: &BTreeMap<ServerFlag, &str>) -> String {
    let value = values
        .get(&ServerFlag::Refused(flag))
        .copied()
        .unwrap_or_default();
    match flag {
        RefusedFlag::ExternalUrl => {
            let example = if safe_url(value) { value } else { "http://gcs:4443" };
            format!("external-url controls only selfLink/mediaLink in fake-gcs-server; resumable upload Location follows the request address. Use --api-base-url {} (GCS_MIMIC_API_BASE_URL={example}), which also fixes resumable upload URLs to that address; choose an address every client can reach", shell_value(example))
        }
        RefusedFlag::FilesystemRoot => "filesystem-root cannot use fake-gcs-server's storage format. Remove it and use --data-dir PATH (GCS_MIMIC_DATA_DIR, /var/lib/gcs-mimic in the image) for native storage; convert a stopped source snapshot with gcs-mimic import fake-gcs-server --source DIR --data-dir NEW".into(),
        RefusedFlag::CorsHeaders => "cors-headers cannot preserve fake-gcs-server's global request-header allowlist. Remove it: permissive mode already allows every origin, strict mode follows each bucket's cors rules, and JSON preflight already allows every valid requested header. Use --cors-fallback allow-all (GCS_MIMIC_CORS_FALLBACK=allow-all) explicitly to allow every origin on XML buckets without rules".into(),
        RefusedFlag::Location => {
            let example = value
                .parse::<Location>()
                .map_or("ASIA-NORTHEAST1", Location::as_str);
            format!("location cannot preserve fake-gcs-server's server-wide response location. Use --default-location {example} (GCS_MIMIC_DEFAULT_LOCATION={example}) with GCS_MIMIC_COMPAT_PROFILE=native for new buckets without an explicit location; existing buckets and explicit locations win, and compat_profile=fake-gcs-server keeps no server-wide default location")
        }
    }
}
