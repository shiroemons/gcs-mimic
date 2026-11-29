#![deny(clippy::unwrap_used, clippy::expect_used)]

use crate::config_input::Fix as SettingFix;
use crate::{
    auth::{AuthMode, SignedUrls, TestSigner, signature::SignedHostPort},
    bucket::Location,
    config_input::{CliCommand, Input, InputError, InputKind, Inputs},
    diagnostics::{Diagnostic, DiagnosticSource, Diagnostics, LogLevel},
    time_limit::TimeLimit,
    url::PublicOrigin,
};
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
};

mod assemble;
mod auth;
pub(crate) mod buckets_document;
mod document;
mod domains;
mod draft;
mod help;
mod notifications;
mod rejection;
mod runtime;
mod setting;
mod storage;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod unix_tests;
use crate::auth::AuthProfile;
#[cfg(test)]
use crate::auth::Verification;
pub use assemble::Config;
pub(crate) use assemble::{Tls, TlsIdentity};
pub(crate) use document::DocumentSource;
pub(crate) use document::{DocumentKind, Form};
use domains::{DomainLimit, Inserted};
pub(crate) use domains::{
    VirtualHostDomains, bucket_for_authority, request_authority, virtual_host_api_authority,
};
pub(crate) use draft::ConfigDraft;
pub(crate) use draft::ConfigurationReport;
use draft::{Settings, Validation, unknown_setting};
pub(crate) use help::help;
#[cfg(test)]
pub(crate) use notifications::EventSettingsError;
pub(crate) use runtime::RuntimeEndpoints;
pub(crate) use runtime::{
    ApiBaseSource, ConnectionScheme, EndpointError, EndpointSnapshot, RequestEndpoints,
};
pub(crate) use setting::{MAX_OBJECT_BYTES, MAX_TREE_DEPTH, Setting, Spelled};
pub(crate) use storage::Backend;

/// Reserved-domain (RFC 2606) address, so it can never name a real Google account.
pub(crate) const DEFAULT_LOCAL_CREATOR_EMAIL: &str = "local-user@gcs-mimic.invalid";

/// RFC 9113 section 6.5.2 recommends advertising no fewer than 100 concurrent streams, "so as to
/// not unnecessarily limit parallelism". A client past the limit queues its calls on its side.
const DEFAULT_MAX_GRPC_STREAMS: NonZeroU32 = NonZeroU32::new(100).unwrap();

/// One worker per CPU this process may use, which on Linux honors a container's quota. The former
/// two workers served eight concurrent 10 MiB downloads at about a third of the rate eight workers
/// did. Past eight, workers would mostly compete with the application under test, which usually
/// runs on the same CPUs.
fn default_worker_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(2, usize::from)
        .clamp(2, 8)
}

const CONFIG_VALUE_FIX: &str =
    "Expected a string or unsigned integer; use the documented flat JSON setting type.";

pub(crate) use crate::choice::InvalidChoice;
use crate::choice::string_enum;
use crate::profile::CompatProfile;

string_enum! {
    /// Whether stored lifecycle Delete rules execute.
    pub(crate) enum LifecycleExecution {
        #[default]
        Enabled => "enabled",
        Disabled => "disabled",
    }
    "lifecycle_execution must be enabled or disabled"
}

string_enum! {
    no_default
    /// How XML/public CORS treats a bucket without stored rules. Cloud Storage has no server-wide
    /// rules, so `AllowAll` exists only as a local convenience and fake-gcs-server migration aid;
    /// see [`CorsFallbackChoice::select`] for the default.
    pub(crate) enum CorsFallback {
        None => "none",
        AllowAll => "allow-all",
    }
    "cors_fallback must be none or allow-all"
}

/// The effective CORS fallback and what chose it, since only a default that allows every origin
/// is worth noting when it lets through a request that Cloud Storage would refuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CorsFallbackChoice {
    /// The `cors_fallback` setting.
    Explicit(CorsFallback),
    /// The authentication mode's default.
    Default(CorsFallback),
}

impl CorsFallbackChoice {
    /// An explicit setting wins. Otherwise permissive mode allows every origin, as
    /// fake-gcs-server does: its users want browser access without configuration, and CORS never
    /// grants access. Strict mode follows Cloud Storage, which has no fallback, so a
    /// production-like setup still catches a bucket that lacks `cors` rules.
    pub(crate) fn select(configured: Option<CorsFallback>, mode: AuthMode) -> Self {
        match (configured, mode) {
            (Some(fallback), _) => Self::Explicit(fallback),
            (None, AuthMode::Permissive) => Self::Default(CorsFallback::AllowAll),
            (None, AuthMode::Strict) => Self::Default(CorsFallback::None),
        }
    }

    pub(crate) fn fallback(self) -> CorsFallback {
        match self {
            Self::Explicit(fallback) | Self::Default(fallback) => fallback,
        }
    }
}

// Only parsed: no output names the mode.
string_enum! {
    table
    /// What a start does with an existing bucket that the buckets document names, whether the
    /// document comes from `buckets_file` or inline from `buckets`: the document is the source
    /// of truth either way, so its edits apply unless `create` is chosen.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum BucketsMode {
        /// Creates missing buckets only; existing ones keep every setting.
        Create => "create",
        /// Also applies the members each entry writes to its existing bucket.
        #[default]
        Reconcile => "reconcile",
    };
    from_str(crate::choice::InvalidChoice,
        _ => Err(crate::choice::InvalidChoice("buckets_mode must be create or reconcile")))
}

string_enum! {
    pub(crate) enum Scheme {
        /// HTTP and HTTPS on the primary listener, chosen by each connection's first byte.
        #[default]
        Auto => "auto",
        Http => "http",
        Https => "https",
        /// HTTPS on the primary listener and HTTP on `listen_http`, as fake-gcs-server's
        /// two-port command line serves them.
        Both => "both",
    }
    "scheme must be auto, http, https or both"
}

string_enum! {
    /// How the gRPC listener secures its connections, with the identity HTTPS uses.
    pub(crate) enum GrpcScheme {
        /// h2c or gRPC over TLS, chosen by each connection's first byte.
        #[default]
        Auto => "auto",
        /// Plaintext HTTP/2 only.
        H2c => "h2c",
        /// gRPC over TLS only, negotiating `h2` through ALPN.
        Tls => "tls",
    }
    "grpc_scheme must be auto, h2c or tls"
}

impl GrpcScheme {
    /// The gRPC entry of the ready event's `listeners`: `h2c` wherever plaintext is accepted,
    /// which consumers already search for, and `h2` for TLS only.
    pub(crate) fn listener_scheme(self) -> &'static str {
        match self {
            Self::Auto | Self::H2c => "h2c",
            Self::Tls => "h2",
        }
    }
}

impl Scheme {
    /// The scheme of URLs built without a connection to take it from, such as the fallback API
    /// base and the ready event's primary listener. `auto` uses `http`, which every client can
    /// follow without trusting a CA.
    pub(crate) fn primary(self) -> &'static str {
        match self {
            Self::Auto | Self::Http => "http",
            Self::Https | Self::Both => "https",
        }
    }
}

pub(crate) fn loopback_if_unspecified(mut address: SocketAddr) -> SocketAddr {
    if address.ip().is_unspecified() {
        address.set_ip(if address.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    address
}

/// Read only an explicitly selected helper config, without server-side validation or resources.
pub(crate) fn read_public_base_url(path: &str) -> Result<Option<String>, Diagnostic> {
    let entries = read_config(path).map_err(|error| {
        Diagnostic::new(
            DiagnosticSource::Cli,
            "--config",
            error.fix("--config PATH"),
        )
    })?;
    let mut public_base = None;
    for (key, raw) in entries {
        let setting = key.parse::<Setting>().ok();
        let invalid = || Diagnostic::new(DiagnosticSource::Config, &key, member_fix(setting));
        // The server validates a document; this helper only checks that the member may hold one.
        if document::holds_document(setting) {
            document::member_text(&raw).ok_or_else(invalid)?;
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
        if setting_text(&value).is_none() {
            return Err(invalid());
        }
        if setting == Some(Setting::PublicBaseUrl) {
            public_base = Some(
                crate::url::normalize_public_base_url(
                    value
                        .as_str()
                        .ok_or_else(|| Diagnostic::new(DiagnosticSource::Config, &key,
                            "public_base_url must be a string HTTP(S) origin, for example http://localhost:4443."))?,
                )
                .map_err(|error| Diagnostic::new(DiagnosticSource::Config, key, format!("public_base_url: {error}")))?,
            );
        }
    }
    Ok(public_base)
}

fn setting_text(value: &serde_json::Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|v| v.to_string()))
}

/// The setting value a config file member supplies, or `None` for a JSON type its setting does
/// not take. `setting` is what the member names, if it names one.
fn member_text(setting: Option<Setting>, raw: &RawValue) -> Option<String> {
    if document::holds_document(setting) {
        return document::member_text(raw);
    }
    let value: serde_json::Value = serde_json::from_str(raw.get()).ok()?;
    match setting {
        Some(Setting::DefaultLocation) if value.is_null() => Some(String::new()),
        Some(Setting::AdminEnabled) if value.is_boolean() => Some(value.to_string()),
        Some(Setting::BucketsFile) => value.as_str().map(str::to_owned),
        Some(_) | None => setting_text(&value),
    }
}

fn member_fix(setting: Option<Setting>) -> &'static str {
    if document::holds_document(setting) {
        document::MEMBER_FIX
    } else {
        CONFIG_VALUE_FIX
    }
}

enum ConfigReadError {
    Unreadable,
    TooLarge,
    InputLimit,
    Malformed,
}

impl ConfigReadError {
    fn fix(&self, selector: &str) -> String {
        match self {
            Self::Unreadable => format!("Cannot read config; select a readable JSON file with {selector}."),
            Self::TooLarge => "Config exceeds 64 KiB; reduce the file size.".into(),
            Self::InputLimit => "Configuration input limit exceeded; supply at most 1024 settings across inputs and keys at most 256 UTF-8 bytes.".into(),
            Self::Malformed => "Malformed config; provide a valid flat JSON object with string or unsigned integer values.".into(),
        }
    }
}

/// The members of a config file as written, so that a document member keeps its exact text.
fn read_config(path: &str) -> Result<Vec<(String, Box<RawValue>)>, ConfigReadError> {
    let bytes =
        crate::bounded_file::read(Path::new(path), 65_536).map_err(|error| match error {
            crate::bounded_file::ReadError::Limit => ConfigReadError::TooLarge,
            crate::bounded_file::ReadError::Io(_) => ConfigReadError::Unreadable,
        })?;
    let mut limited = false;
    let mut deserializer = serde_json::Deserializer::from_slice(&bytes);
    crate::config_input::ordered_members(
        &mut deserializer,
        "a flat configuration object",
        |count, key| {
            limited = count > crate::config_input::MAX_SETTINGS
                || key.len() > crate::config_input::MAX_KEY_BYTES;
            !limited
        },
    )
    .and_then(|entries| deserializer.end().map(|()| entries))
    .map_err(|_| {
        if limited {
            ConfigReadError::InputLimit
        } else {
            ConfigReadError::Malformed
        }
    })
}

fn bounded(key: &str, value: &str, min: u64, max: u64) -> Result<u64, SettingFix> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{key} must be an integer in {min}..={max}").into())
}

#[cfg(test)]
mod tests;
