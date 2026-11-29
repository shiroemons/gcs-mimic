//! The `ready` event a server writes once every listener is bound and the catalog is open.

use super::listeners::{BoundGrpcListener, BoundListeners, ListenerSetting, PrimaryListener};
use crate::{
    auth::Auth,
    bucket_init::InitOutcome,
    config::{Config, GrpcScheme},
    diagnostics::{DiagnosticSource, Diagnostics, Event},
    seed::SeedOutcome,
    storage::{Catalog, DataDirState},
    time_limit::TimeLimit,
};
use serde::Serialize;
use std::net::SocketAddr;

#[derive(Serialize)]
pub(super) struct ReadyListener {
    listen: SocketAddr,
    scheme: &'static str,
}

#[derive(Serialize)]
pub(super) struct ReadyDataDirectory {
    data_dir: String,
    data_dir_state: DataDirState,
}

#[derive(Serialize)]
pub(crate) struct ReadyEvent {
    event: Event,
    executable: &'static str,
    version: &'static str,
    healthcheck_path: &'static str,
    admin_enabled: bool,
    lifecycle_execution: &'static str,
    message: String,
    listen: Option<SocketAddr>,
    listeners: Vec<ReadyListener>,
    /// Reported apart from `listeners`, whose entries all judge requests without credentials as
    /// anonymous.
    #[serde(skip_serializing_if = "Option::is_none")]
    trusted_listen: Option<SocketAddr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trusted_principal: Option<String>,
    transport: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    unix_socket: Option<String>,
    #[serde(flatten)]
    data_directory: Option<ReadyDataDirectory>,
    max_connections: usize,
    max_object_bytes: u64,
    backend: &'static str,
    memory_max_bytes: u64,
    memory_catalog_max_bytes: u64,
    worker_threads: usize,
    max_blocking_threads: usize,
    header_read_timeout_ms: TimeLimit,
    body_inactivity_timeout_ms: TimeLimit,
    request_timeout_ms: TimeLimit,
    keep_alive_timeout_ms: TimeLimit,
    object_request_timeout_ms: TimeLimit,
    catalog_wait_timeout_ms: TimeLimit,
    shutdown_timeout_ms: TimeLimit,
    auth_mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    identities: Option<usize>,
    test_signer: &'static str,
    signed_urls: &'static str,
    seed: SeedOutcome,
    buckets: InitOutcome,
    scheme: &'static str,
    /// The configured `grpc_scheme`, present only with a gRPC listener.
    #[serde(skip_serializing_if = "Option::is_none")]
    grpc_scheme: Option<&'static str>,
    tls_handshake_timeout_ms: TimeLimit,
    public_base_url: Option<String>,
    public_virtual_host_enabled: bool,
    cors_fallback: &'static str,
    signed_host_port: &'static str,
    /// Whose signatures `signed_host_port=lenient` covers: `all`, or only `test-signer` by
    /// default, where a registered key still names the port. Absent while it is exact.
    #[serde(skip_serializing_if = "Option::is_none")]
    signed_host_port_signers: Option<&'static str>,
    api_base_url: String,
}

/// Where a ready server accepts connections.
pub(super) enum ReadyTransport {
    /// The primary listener first, then the `scheme=both` HTTP listener, then gRPC.
    Tcp {
        listen: SocketAddr,
        listeners: Vec<ReadyListener>,
    },
    /// The private Unix socket, the only listener.
    #[cfg(unix)]
    Unix { socket: String },
}

impl ReadyTransport {
    fn api_base_url(&self, config: &Config) -> String {
        match self {
            Self::Tcp { listen, .. } => config.effective_api_base_url(*listen),
            #[cfg(unix)]
            Self::Unix { .. } => config
                .api_base_url()
                .unwrap_or("http://localhost")
                .to_owned(),
        }
    }
}

/// What startup produced that readiness reports, beside the configuration and authentication.
pub(super) struct Readiness {
    transport: ReadyTransport,
    trusted_listen: Option<SocketAddr>,
    data_directory: Option<ReadyDataDirectory>,
    seed: SeedOutcome,
    buckets: InitOutcome,
    api_base_url: String,
}

/// The ready event line and the API base URL it announces.
pub(super) struct Ready {
    pub(super) event: String,
    pub(super) api_base_url: String,
}

impl ReadyEvent {
    fn new(config: &Config, auth: &Auth, readiness: Readiness) -> Self {
        let Readiness {
            transport,
            trusted_listen,
            data_directory,
            seed,
            buckets,
            api_base_url,
        } = readiness;
        let (message, listen, listeners, transport, unix_socket) = match transport {
            ReadyTransport::Tcp { listen, listeners } => (
                format!("server started at {api_base_url}"),
                Some(listen),
                listeners,
                "tcp",
                None,
            ),
            #[cfg(unix)]
            ReadyTransport::Unix { socket } => (
                "server started on a private Unix socket".to_owned(),
                None,
                Vec::new(),
                "unix",
                Some(socket),
            ),
        };
        Self {
            event: Event::Ready,
            executable: "gcs-mimic",
            version: crate::VERSION,
            healthcheck_path: Config::HEALTHCHECK_PATH,
            admin_enabled: config.admin_enabled(),
            lifecycle_execution: config.lifecycle_execution().as_str(),
            message,
            listen,
            listeners,
            trusted_listen,
            trusted_principal: trusted_listen
                .and_then(|_| auth.trusted_principal())
                .map(str::to_owned),
            transport,
            unix_socket,
            data_directory,
            max_connections: config.max_connections(),
            max_object_bytes: config.max_object_bytes(),
            backend: config.backend().as_str(),
            memory_max_bytes: config.memory_max_bytes(),
            memory_catalog_max_bytes: config.memory_catalog_max_bytes(),
            worker_threads: config.worker_threads(),
            max_blocking_threads: config.max_blocking_threads(),
            header_read_timeout_ms: config.header_read_timeout(),
            body_inactivity_timeout_ms: config.body_inactivity_timeout(),
            request_timeout_ms: config.request_timeout(),
            keep_alive_timeout_ms: config.keep_alive_timeout(),
            object_request_timeout_ms: config.object_request_timeout(),
            catalog_wait_timeout_ms: config.catalog_wait_timeout(),
            shutdown_timeout_ms: config.shutdown_timeout(),
            auth_mode: auth.mode().as_str(),
            identities: auth.identity_count(),
            test_signer: auth.test_signer().as_str(),
            signed_urls: auth.signed_urls().as_str(),
            seed,
            buckets,
            scheme: config.scheme().as_str(),
            grpc_scheme: config.grpc_scheme().map(GrpcScheme::as_str),
            tls_handshake_timeout_ms: config.tls_handshake_timeout(),
            public_base_url: config
                .public_base_url()
                .as_ref()
                .map(|origin| origin.as_str().to_owned()),
            public_virtual_host_enabled: config.public_virtual_host_enabled(),
            cors_fallback: config.cors_fallback().fallback().as_str(),
            signed_host_port: auth.host_port_policy().setting().as_str(),
            signed_host_port_signers: auth.host_port_policy().lenient_signers(),
            api_base_url,
        }
    }
}

/// The bound listeners in the order readiness reports them. A Unix socket is the only listener
/// its configuration permits.
pub(super) fn ready_transport(
    config: &Config,
    listeners: &BoundListeners,
) -> Result<ReadyTransport, Diagnostics> {
    match &listeners.primary {
        #[cfg(unix)]
        PrimaryListener::Unix { path, .. } => Ok(ReadyTransport::Unix {
            socket: path.to_string_lossy().into_owned(),
        }),
        PrimaryListener::Tcp(primary) => {
            let listen = ListenerSetting::Listen.local_addr(primary)?;
            let mut entries = vec![ReadyListener {
                listen,
                scheme: config.scheme().primary(),
            }];
            if let Some(http) = &listeners.http {
                entries.push(ReadyListener {
                    listen: ListenerSetting::ListenHttp.local_addr(http)?,
                    scheme: "http",
                });
            }
            if let Some(BoundGrpcListener { listener, scheme }) = &listeners.grpc {
                entries.push(ReadyListener {
                    listen: ListenerSetting::GrpcListen.local_addr(listener)?,
                    scheme: scheme.listener_scheme(),
                });
            }
            Ok(ReadyTransport::Tcp {
                listen,
                listeners: entries,
            })
        }
    }
}

pub(super) fn ready_event(
    config: &Config,
    auth: &Auth,
    catalog: &Catalog,
    listeners: &BoundListeners,
    seed: SeedOutcome,
    buckets: InitOutcome,
) -> Result<Ready, Diagnostics> {
    let transport = ready_transport(config, listeners)?;
    let trusted_listen = listeners
        .trusted
        .as_ref()
        .map(|listener| ListenerSetting::TrustedListen.local_addr(listener))
        .transpose()?;
    let api_base_url = transport.api_base_url(config);
    let data_directory =
        catalog
            .data_directory()
            .map(|(path, data_dir_state)| ReadyDataDirectory {
                data_dir: path.to_string_lossy().into_owned(),
                data_dir_state,
            });
    let event = ReadyEvent::new(
        config,
        auth,
        Readiness {
            transport,
            trusted_listen,
            data_directory,
            seed,
            buckets,
            api_base_url: api_base_url.clone(),
        },
    );
    let event = serde_json::to_string(&event).map_err(|_| {
        Diagnostics::error(
            DiagnosticSource::Runtime,
            "ready",
            "Cannot encode ready event; inspect startup configuration.",
        )
    })?;
    Ok(Ready {
        event,
        api_base_url,
    })
}
