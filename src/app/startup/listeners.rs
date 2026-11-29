//! Binding of the sockets a server accepts on, with the diagnostics a failed bind reports.

#[cfg(unix)]
use crate::server;
use crate::{
    bucket_init::InitOutcome,
    config::{Config, GrpcScheme},
    diagnostics::{DiagnosticSource, Diagnostics},
    seed::SeedOutcome,
};
use std::{io, net::SocketAddr};

/// The sockets a server accepts on, all bound before readiness.
pub(super) struct BoundListeners {
    pub(super) primary: PrimaryListener,
    pub(super) http: Option<tokio::net::TcpListener>,
    pub(super) trusted: Option<tokio::net::TcpListener>,
    pub(super) grpc: Option<BoundGrpcListener>,
}

pub(super) struct BoundGrpcListener {
    pub(super) listener: tokio::net::TcpListener,
    pub(super) scheme: GrpcScheme,
}

pub(super) struct BoundStartup {
    pub(super) listeners: BoundListeners,
    pub(super) seed: SeedOutcome,
    pub(super) buckets: InitOutcome,
    /// The buckets document initialization read, which a reset to the startup state re-applies.
    pub(super) buckets_document: Option<crate::config::buckets_document::ParsedDocument>,
}

pub(super) enum PrimaryListener {
    Tcp(tokio::net::TcpListener),
    #[cfg(unix)]
    Unix {
        listener: server::unix::Listener,
        /// The configured path, which readiness reports.
        path: std::path::PathBuf,
    },
}

/// A setting that binds a TCP listener. Its diagnostics name the setting and the flag that
/// changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListenerSetting {
    Listen,
    ListenHttp,
    TrustedListen,
    GrpcListen,
}

impl ListenerSetting {
    const fn key(self) -> &'static str {
        match self {
            Self::Listen => "listen",
            Self::ListenHttp => "listen_http",
            Self::TrustedListen => "trusted_listen",
            Self::GrpcListen => "grpc_listen",
        }
    }

    const fn flag(self) -> &'static str {
        match self {
            Self::Listen => "--listen",
            Self::ListenHttp => "--listen-http",
            Self::TrustedListen => "--trusted-listen",
            Self::GrpcListen => "--grpc-listen",
        }
    }

    pub(super) fn bind_failure(self, error: &io::Error) -> Diagnostics {
        let fix = match self {
            Self::GrpcListen => format!(
                "Cannot bind grpc_listen ({:?}); stop the process using that port or choose a free separate address, for example --grpc-listen 127.0.0.1:4444.",
                error.kind()
            ),
            Self::Listen | Self::ListenHttp | Self::TrustedListen
                if error.kind() == io::ErrorKind::AddrInUse =>
            {
                format!(
                    "Address already in use; choose a free {} IP:PORT.",
                    self.flag()
                )
            }
            Self::Listen | Self::ListenHttp | Self::TrustedListen => format!(
                "Cannot bind listener; check {} IP:PORT and local network permissions.",
                self.flag()
            ),
        };
        Diagnostics::error(DiagnosticSource::Listener, self.key(), fix)
    }

    /// The address a bound listener accepts on.
    pub(super) fn local_addr(
        self,
        listener: &tokio::net::TcpListener,
    ) -> Result<SocketAddr, Diagnostics> {
        listener.local_addr().map_err(|_| self.address_unreadable())
    }

    pub(super) fn address_unreadable(self) -> Diagnostics {
        let fix = match self {
            Self::Listen => "Cannot inspect listener address; check the local network environment.",
            Self::ListenHttp => {
                "Cannot inspect HTTP listener address; check the local network environment."
            }
            Self::TrustedListen => {
                "Cannot inspect trusted listener address; check the local network environment."
            }
            Self::GrpcListen => {
                "Cannot inspect gRPC listener address; check the local network environment."
            }
        };
        Diagnostics::error(DiagnosticSource::Listener, self.key(), fix)
    }
}

#[cfg(unix)]
pub(super) async fn bind_unix(path: &std::path::Path) -> Result<PrimaryListener, Diagnostics> {
    use crate::diagnostics::RuntimeFailure as _;
    let listener = server::unix::Listener::bind(path).await.map_err(|error| {
        Diagnostics::error(
            DiagnosticSource::Listener,
            "unix_socket",
            format!(
                "Cannot bind Unix socket ({:?}); use a new short pathname in an existing private 0700 directory owned by the server user; never reuse an existing entry.",
                error.kind()
            ),
        )
    })?;
    Ok(PrimaryListener::Unix {
        listener,
        path: path.to_owned(),
    })
}

pub(super) async fn bind_primary(config: &Config) -> Result<PrimaryListener, Diagnostics> {
    if let Some(_path) = config.unix_socket() {
        #[cfg(unix)]
        return bind_unix(_path).await;
        #[cfg(not(unix))]
        return Err(Diagnostics::error(
            DiagnosticSource::Listener,
            "unix_socket",
            "Unix sockets are unsupported on this platform; no TCP fallback is used.",
        ));
    }
    bind_configured_listener(config.listen(), ListenerSetting::Listen)
        .await
        .map(PrimaryListener::Tcp)
}

pub(super) async fn bind_configured_listener(
    address: SocketAddr,
    setting: ListenerSetting,
) -> Result<tokio::net::TcpListener, Diagnostics> {
    bind_listener(address)
        .await
        .map_err(|error| setting.bind_failure(&error))
}

pub(super) async fn bind_optional(
    address: Option<SocketAddr>,
    setting: ListenerSetting,
) -> Result<Option<tokio::net::TcpListener>, Diagnostics> {
    match address {
        Some(address) => bind_configured_listener(address, setting).await.map(Some),
        None => Ok(None),
    }
}

/// Matches the default `max_connections`, so a burst of new clients at a full or starting server
/// waits instead of being refused. The kernel can still lower it to its own limit.
pub(super) const LISTEN_BACKLOG: u32 = 1024;

#[cfg_attr(
    not(all(unix, not(any(target_os = "linux", target_os = "android")))),
    expect(
        clippy::unused_async,
        reason = "only BSD-style Unix hosts await the TIME_WAIT retry after a failed bind"
    )
)]
pub(super) async fn bind_listener(address: SocketAddr) -> io::Result<tokio::net::TcpListener> {
    let socket = if address.is_ipv4() {
        tokio::net::TcpSocket::new_v4()?
    } else {
        tokio::net::TcpSocket::new_v6()?
    };
    // Linux socket(7) excludes live listeners; BSD address reuse can steal wildcard traffic.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    socket.set_reuseaddr(true)?;
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
    if let Err(error) = socket.bind(address) {
        bind_after_time_wait(&socket, address, error).await?;
    }
    #[cfg(not(all(unix, not(any(target_os = "linux", target_os = "android")))))]
    socket.bind(address)?;
    socket.listen(LISTEN_BACKLOG)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
pub(super) async fn bind_after_time_wait(
    socket: &tokio::net::TcpSocket,
    address: SocketAddr,
    original: io::Error,
) -> io::Result<()> {
    use crate::diagnostics::Event;
    use std::time::Duration;

    if original.kind() != io::ErrorKind::AddrInUse {
        return Err(original);
    }
    // Wait out TIME_WAIT without weakening exclusive binding or waiting indefinitely.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(65);
    let probe = crate::config::loopback_if_unspecified(address);
    let mut logged = false;
    loop {
        let connected = tokio::time::timeout_at(
            deadline.min(tokio::time::Instant::now() + Duration::from_millis(250)),
            tokio::net::TcpStream::connect(probe),
        )
        .await;
        if matches!(connected, Ok(Ok(_))) || tokio::time::Instant::now() >= deadline {
            return Err(original);
        }
        if !logged {
            crate::diagnostics::emit(
                crate::diagnostics::LogLevel::Warn,
                Event::BindWait,
                serde_json::json!({"listen":address.to_string(),"timeout_ms":65000,"reason":"address_in_use"}),
            );
            logged = true;
        }
        tokio::time::sleep_until(
            deadline.min(tokio::time::Instant::now() + Duration::from_millis(250)),
        )
        .await;
        if tokio::time::Instant::now() >= deadline {
            return Err(original);
        }
        match socket.bind(address) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {}
            Err(error) => return Err(error),
        }
    }
}
