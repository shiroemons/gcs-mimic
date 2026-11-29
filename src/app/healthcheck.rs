//! `gcs-mimic healthcheck`: the probe a container runs against the server's health path.

use super::local_server::{self, InvalidOrigin, Origin, Untrusted};
use crate::{
    config::Config,
    config_input::option_pairs,
    diagnostics::{Diagnostic, DiagnosticSource, Diagnostics},
};
use std::{io, path::Path, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(super) const HEALTHCHECK_USAGE: &str = "gcs-mimic healthcheck [--url URL] [--ca-cert PATH]";

pub(super) fn healthcheck(args: &[String]) -> Result<(), Diagnostics> {
    // Options are checked before anything is probed or PID 1 is read, and a mistake in them is
    // reported as one: the advice for an unreachable server would only mislead.
    let options = HealthcheckArgs::try_from(args).map_err(|error| {
        Diagnostics::error(
            DiagnosticSource::Cli,
            "healthcheck",
            format!("Invalid healthcheck options: {error}. Usage: {HEALTHCHECK_USAGE}"),
        )
    })?;
    let ca_cert = options.ca_cert.as_deref();
    let repair = |url: &str| {
        format!(
            "Verify the server settings and retry with healthcheck --url {url}{}.",
            if url.starts_with("https://") {
                " --ca-cert ./tls/ca.pem (use the issuing CA for custom TLS; omit --ca-cert for the embedded development CA)"
            } else {
                ""
            }
        )
    };
    let failed = |url: &ProbeUrl, error: ProbeError| {
        Diagnostics::error(
            DiagnosticSource::Cli,
            "healthcheck",
            format!(
                "Healthcheck {url} failed: {error}; require HTTP 200 and verify CA trust (including 403 access denial). {}",
                repair(&url.to_string())
            ),
        )
    };
    if let Some(url) = &options.url {
        return probe(url, ca_cert).map_err(|error| failed(url, error));
    }
    local_server::with_container_fallback(
        &probe_url(&[], &repair)?,
        |url| probe(url, ca_cert).map_err(|error| failed(url, error)),
        |server_args| probe_url(server_args, &repair),
    )
}

/// The options of `gcs-mimic healthcheck`.
#[derive(Debug)]
pub(super) struct HealthcheckArgs {
    /// The probe; without it, the configuration and then PID 1 select one.
    url: Option<ProbeUrl>,
    ca_cert: Option<std::path::PathBuf>,
}

impl TryFrom<&[String]> for HealthcheckArgs {
    type Error = HealthcheckUsage;

    fn try_from(args: &[String]) -> Result<Self, Self::Error> {
        let mut url = None;
        let mut ca_cert = None;
        for pair in option_pairs(args) {
            let (name, value) = pair.map_err(|_| HealthcheckUsage::Pairs)?;
            let slot = match name {
                "--url" => &mut url,
                "--ca-cert" => &mut ca_cert,
                _ => return Err(HealthcheckUsage::Unknown(name.to_owned())),
            };
            local_server::fill_slot(slot, value).map_err(|error| match error {
                local_server::SlotError::Empty => HealthcheckUsage::Empty(name.to_owned()),
                local_server::SlotError::Duplicate => HealthcheckUsage::Duplicate(name.to_owned()),
            })?;
        }
        let url = url
            .map(str::parse::<ProbeUrl>)
            .transpose()
            .map_err(HealthcheckUsage::Url)?;
        if local_server::ca_cert_needs_https(ca_cert, url.as_ref().map(|url| &url.origin)) {
            return Err(HealthcheckUsage::CaCertNeedsHttps);
        }
        Ok(Self {
            url,
            ca_cert: ca_cert.map(std::path::PathBuf::from),
        })
    }
}

/// Healthcheck options that cannot run.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum HealthcheckUsage {
    #[error("options require --name VALUE pairs")]
    Pairs,
    #[error("unknown option {0}")]
    Unknown(String),
    #[error("{0} needs a value")]
    Empty(String),
    #[error("{0} is given more than once")]
    Duplicate(String),
    #[error("--url {0}")]
    Url(InvalidProbeUrl),
    #[error("--ca-cert requires an HTTPS healthcheck URL")]
    CaCertNeedsHttps,
}

/// A probe of this server: an HTTP(S) origin with an explicit port and a probe path.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ProbeUrl {
    origin: Origin,
    /// The probe path without its leading slash.
    path: &'static str,
}

impl std::fmt::Display for ProbeUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.origin, self.path)
    }
}

/// A URL that names no probe of this server.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "expected http(s)://HOST:PORT/_internal/health, /_internal/ready or /_internal/healthcheck"
)]
pub(super) struct InvalidProbeUrl;

impl std::str::FromStr for ProbeUrl {
    type Err = InvalidProbeUrl;

    fn from_str(url: &str) -> Result<Self, Self::Err> {
        let (origin, path) = Origin::split(url).map_err(|InvalidOrigin| InvalidProbeUrl)?;
        let path = match path.as_str() {
            "/_internal/health" => "_internal/health",
            "/_internal/ready" => "_internal/ready",
            "/_internal/healthcheck" => "_internal/healthcheck",
            _ => return Err(InvalidProbeUrl),
        };
        Ok(Self { origin, path })
    }
}

/// The probe URL of the server the environment, the config file it selects and the given server
/// options configure, found as [`local_server::origin`] finds it.
pub(super) fn probe_url(
    server_args: &[String],
    repair: &dyn Fn(&str) -> String,
) -> Result<ProbeUrl, Diagnostics> {
    let (url, mut diagnostics) = match local_server::origin(server_args, std::env::vars_os()) {
        Ok(origin) => {
            let url = format!("{origin}{}", Config::HEALTHCHECK_PATH);
            match url.parse() {
                Ok(probe) => return Ok(probe),
                Err(InvalidProbeUrl) => (url, Diagnostics::default()),
            }
        }
        Err(unreliable) => (
            format!("{}{}", unreliable.origin, Config::HEALTHCHECK_PATH),
            unreliable.diagnostics,
        ),
    };
    diagnostics.errors.push(Diagnostic::new(
        DiagnosticSource::Cli,
        "healthcheck",
        format!(
            "Cannot derive a reliable probe URL (candidate {url}); fix configuration. {}",
            repair(&url)
        ),
    ));
    Err(diagnostics)
}

#[derive(Debug, thiserror::Error)]
pub(super) enum ProbeError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Trust(#[from] crate::tls::TlsError),
    #[error("--ca-cert requires an HTTPS healthcheck URL")]
    CaOverHttp,
    #[error("probe deadline exceeded")]
    Deadline,
    #[error("probe response exceeds 16 KiB")]
    TooLarge,
    #[error("incomplete probe response")]
    Incomplete,
    #[error("invalid probe headers")]
    Headers(#[source] std::str::Utf8Error),
    #[error("probe did not return HTTP 200")]
    Status,
    #[error("invalid probe header")]
    Header,
    #[error(transparent)]
    HeaderName(#[from] hyper::header::InvalidHeaderName),
    #[error(transparent)]
    HeaderValue(#[from] hyper::header::InvalidHeaderValue),
    #[error("chunked probe responses are not supported")]
    TransferEncoding,
    #[error("duplicate probe content length")]
    DuplicateLength,
    #[error(transparent)]
    Length(#[from] std::num::ParseIntError),
    #[error("incomplete probe body")]
    IncompleteBody,
}

/// Passes when `url` answers HTTP 200 with a complete body.
pub(super) fn probe(url: &ProbeUrl, ca_cert: Option<&Path>) -> Result<(), ProbeError> {
    let origin = &url.origin;
    let client = origin
        .tls_client(ca_cert)
        .map_err(|untrusted| match untrusted {
            Untrusted::Load(error) => error.into(),
            Untrusted::CaCertOverHttp => ProbeError::CaOverHttp,
        })?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(2), async {
            let stream = connect(&origin.authority).await?;
            if let Some(client) = client {
                let stream = connect_tls(client, &origin.host, stream).await?;
                probe_response(stream, &origin.authority, url.path).await
            } else {
                probe_response(stream, &origin.authority, url.path).await
            }
        })
        .await
        .map_err(|_| ProbeError::Deadline)?
    });
    // DNS resolution uses blocking workers; a timed-out one-shot probe must not wait for them.
    runtime.shutdown_background();
    result
}

/// A connection to the first of at most eight addresses of `authority` that accepts one.
pub(super) async fn connect(authority: &str) -> io::Result<tokio::net::TcpStream> {
    let addresses = tokio::net::lookup_host(authority).await?;
    let mut connected = Err(io::Error::new(
        io::ErrorKind::NotFound,
        "the host resolved to no address",
    ));
    for address in addresses.take(8) {
        connected = tokio::net::TcpStream::connect(address).await;
        if connected.is_ok() {
            break;
        }
    }
    connected
}

/// `stream` after a TLS handshake in which `client` verifies the certificate for `host`, given
/// without IPv6 brackets.
pub(super) async fn connect_tls(
    client: std::sync::Arc<tokio_rustls::rustls::ClientConfig>,
    host: &str,
    stream: tokio::net::TcpStream,
) -> io::Result<tokio_rustls::client::TlsStream<tokio::net::TcpStream>> {
    let name =
        tokio_rustls::rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the host is not a valid TLS server name",
            )
        })?;
    tokio_rustls::TlsConnector::from(client)
        .connect(name, stream)
        .await
}

/// Passes when `GET /{path}` answers HTTP 200 with as many body bytes as its Content-Length
/// gives.
pub(super) async fn probe_response(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    authority: &str,
    path: &str,
) -> Result<(), ProbeError> {
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;
    stream.flush().await?;
    let mut response = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let available = buffer.len().min(16_385 - response.len());
        let read = match stream
            .read(
                buffer
                    .get_mut(..available)
                    .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?,
            )
            .await
        {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if read == 0 {
            break;
        }
        response.extend_from_slice(
            buffer
                .get(..read)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?,
        );
        if response.len() > 16_384 {
            return Err(ProbeError::TooLarge);
        }
    }
    let boundary = response
        .windows(4)
        .position(|v| v == b"\r\n\r\n")
        .ok_or(ProbeError::Incomplete)?;
    let headers = std::str::from_utf8(
        response
            .get(..boundary)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?,
    )
    .map_err(ProbeError::Headers)?;
    let mut lines = headers.split("\r\n");
    let status = lines.next().unwrap_or_default();
    if !status.starts_with("HTTP/1.1 200 ") && !status.starts_with("HTTP/1.0 200 ") {
        return Err(ProbeError::Status);
    }
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(ProbeError::Header)?;
        let name = hyper::header::HeaderName::from_bytes(name.as_bytes())?;
        hyper::header::HeaderValue::from_str(value)?;
        if name == hyper::header::TRANSFER_ENCODING {
            return Err(ProbeError::TransferEncoding);
        }
        if name == hyper::header::CONTENT_LENGTH {
            if length.is_some() {
                return Err(ProbeError::DuplicateLength);
            }
            length = Some(value.trim().parse::<usize>()?);
        }
    }
    if length.is_some_and(|n| n != response.len() - boundary - 4) {
        return Err(ProbeError::IncompleteBody);
    }
    Ok(())
}
