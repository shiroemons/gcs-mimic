use crate::{
    auth::Auth,
    bucket::CatalogError,
    clock::{Clock, SystemClock},
    config::Config,
    diagnostics::{
        DiagnosticSource, Diagnostics, Event, combine_shutdown_results as merge_close_result,
    },
    server,
    service::state::State,
    storage::{Catalog, CatalogOpenError, CatalogOpenFailure, CatalogOptions, RecoveredCatalog},
};
use std::{borrow::Cow, future::Future, io, pin::Pin, sync::Arc};

mod authentication;
mod listeners;
mod ready;
mod seed_advice;
pub(crate) use authentication::Failure as CatalogAuthenticationFailure;
use listeners::{
    BoundGrpcListener, BoundListeners, BoundStartup, ListenerSetting, PrimaryListener,
    bind_configured_listener, bind_optional, bind_primary,
};
use ready::ready_event;
use seed_advice::seed_failure;

pub(crate) enum PhaseResult<T> {
    Complete(T),
    Stopped,
}

// Only reviewed request waits may be dropped; their effects retain catalog-owned permits.
struct CancelSafe<F>(F);

async fn race<T>(
    work: CancelSafe<impl Future<Output = T>>,
    shutdown: Pin<&mut impl Future<Output = io::Result<()>>>,
) -> Result<PhaseResult<T>, Diagnostics> {
    tokio::select! {
        biased;
        signal = shutdown => shutdown_result(signal).map(|_| PhaseResult::Stopped),
        result = work.0 => Ok(PhaseResult::Complete(result)),
    }
}

async fn open_catalog(
    config: &Config,
    auth: &Auth,
    clock: Arc<dyn Clock>,
    mut shutdown: std::pin::Pin<&mut impl std::future::Future<Output = io::Result<()>>>,
    stopped: impl FnOnce(),
) -> Result<PhaseResult<Catalog>, super::CliError> {
    let options = CatalogOptions::for_server(config, auth, clock);
    let opening = async {
        let recovered = RecoveredCatalog::recover(config.into(), options)
            .await
            .map_err(|cause| catalog_open_failure(&cause))?;
        if let Some(path) = recovered.created_directory() {
            crate::diagnostics::emit(
                crate::diagnostics::LogLevel::Info,
                Event::DataDirCreated,
                serde_json::json!({"data_dir":path.to_string_lossy(),"message":format!("created a new empty catalog at {}", path.display())}),
            );
        }
        Ok::<_, Diagnostics>(recovered)
    };
    tokio::pin!(opening);
    let recovered = match race(CancelSafe(opening.as_mut()), shutdown.as_mut()).await {
        Ok(PhaseResult::Complete(result)) => result?,
        interrupted => {
            let recovered = opening.await?;
            merge_close_result(interrupted.map(|_| ()), recovered.close().await)?;
            stopped();
            return Ok(PhaseResult::Stopped);
        }
    };
    // Once reconciliation starts, its failure must reach the operator even if a signal arrives.
    let result = match recovered.finish().await {
        Err(error)
            if matches!(
                error.failure,
                CatalogOpenFailure::Authentication(_) | CatalogOpenFailure::Storage(_)
            ) =>
        {
            return Err(open_failure(error));
        }
        other => other,
    };
    // Poll the signal once before accepting the result of the post-authentication checks.
    match race(CancelSafe(std::future::ready(())), shutdown).await {
        Ok(PhaseResult::Complete(())) => result.map(PhaseResult::Complete).map_err(open_failure),
        interrupted => {
            let signal = interrupted.map(|_| ());
            match result {
                Ok(catalog) => close_startup(&catalog, signal).await?,
                Err(error) => {
                    merge_close_result(signal, error.cleanup.map_or(Ok(()), |close| Err(*close)))?
                }
            }
            stopped();
            Ok(PhaseResult::Stopped)
        }
    }
}

fn open_failure(error: CatalogOpenError) -> super::CliError {
    let mut diagnostics = match error.failure {
        CatalogOpenFailure::Storage(cause) => catalog_open_failure(&cause),
        CatalogOpenFailure::Authentication(cause) => {
            return authentication::Failure::new(cause, error.cleanup.map(|close| *close)).into();
        }
        CatalogOpenFailure::ImportState(_) => Diagnostics::error(
            DiagnosticSource::Catalog,
            "data_dir",
            "Cannot inspect import state; inspect the native catalog before restarting.",
        ),
        CatalogOpenFailure::ImportInProgress => Diagnostics::error(
            DiagnosticSource::Catalog,
            "data_dir",
            "Import is incomplete; resume the same unchanged source export with the import command before serving this destination. Do not remove the import marker.",
        ),
        CatalogOpenFailure::ParentPolicy(_) => Diagnostics::error(
            DiagnosticSource::Catalog,
            "data_dir",
            "Cannot configure catalog policy; inspect the native catalog and identity policy before restarting.",
        ),
    };
    if let Some(close) = error.cleanup {
        diagnostics
            .errors
            .push(crate::diagnostics::catalog_close_failure(&*close));
    }
    diagnostics.into()
}

/// The diagnostic for a catalog that could not be opened. Only a newer schema has its own remedy.
fn catalog_open_failure(error: &CatalogError) -> Diagnostics {
    let fix: Cow<'static, str> = match error {
        CatalogError::NewerSchema { version, supported } => format!("catalog schema version {version} was written by a newer gcs-mimic release; this release reads schema {supported} and older. Start a release that supports schema {version}, restore a backup taken before the upgrade, or choose a different data directory; migrated catalogs cannot be downgraded.").into(),
        CatalogError::Io(_)
        | CatalogError::Corrupt(_)
        | CatalogError::Unavailable(_)
        // Request outcomes that opening never produces share the same advice.
        | CatalogError::AlreadyExists
        | CatalogError::NotFound
        | CatalogError::NotEmpty
        | CatalogError::RestoreConflict
        | CatalogError::PreconditionFailed
        | CatalogError::NotModified
        | CatalogError::PublicAccessPrevention
        | CatalogError::Denied(_)
        | CatalogError::Forbidden
        | CatalogError::RetentionPolicyLocked(_)
        | CatalogError::RetentionPolicyNotSet
        | CatalogError::InvalidMetadata(_)
        | CatalogError::Metadata(_)
        | CatalogError::UnsupportedMetadata(_) => Cow::Borrowed("catalog unavailable or already in use; use a writable compatible native data directory owned by only one server and inspect its recovery state."),
    };
    Diagnostics::error(DiagnosticSource::Catalog, "data_dir", fix)
}

async fn prepare_startup(
    catalog: &Catalog,
    config: &Config,
    clock: Arc<dyn Clock>,
    mut shutdown: Pin<&mut impl Future<Output = io::Result<()>>>,
) -> Result<PhaseResult<BoundStartup>, Diagnostics> {
    macro_rules! complete {
        ($work:expr) => {
            match race(CancelSafe($work), shutdown.as_mut()).await? {
                PhaseResult::Complete(result) => result,
                PhaseResult::Stopped => return Ok(PhaseResult::Stopped),
            }
        };
    }
    complete!(catalog.start_notifications(config))
        // The generic diagnostic names the error kind; a catalog error has none of its own.
        .map_err(|error| Diagnostics::startup_failure(&error))?;
    // Loading has no effects; submitted administrative jobs retain their permits through close.
    let buckets = complete!(crate::bucket_init::apply(catalog, config, clock.clone()))?;
    // Seed drops only source reads/request waits; publication and cleanup own upload permits.
    let seed = complete!(async {
        crate::seed::import(catalog, config, &clock)
            .await
            .map_err(|error| {
                Diagnostics::error(DiagnosticSource::Seed, "seed_dir", seed_failure(&error))
            })
    })?;
    // Bind/TIME_WAIT has no catalog effects and owns its socket locally.
    let listeners = complete!(async {
        let primary = bind_primary(config).await?;
        let http = bind_optional(config.listen_http(), ListenerSetting::ListenHttp).await?;
        let trusted =
            bind_optional(config.trusted_listen(), ListenerSetting::TrustedListen).await?;
        let grpc = match config.grpc_listener() {
            Some((address, scheme)) => Some(BoundGrpcListener {
                listener: bind_configured_listener(address, ListenerSetting::GrpcListen).await?,
                scheme,
            }),
            None => None,
        };
        Ok::<_, Diagnostics>(BoundListeners {
            primary,
            http,
            trusted,
            grpc,
        })
    })?;
    Ok(PhaseResult::Complete(BoundStartup {
        listeners,
        seed,
        buckets: buckets.outcome,
        buckets_document: buckets.document,
    }))
}

async fn close_startup(
    catalog: &Catalog,
    result: Result<(), Diagnostics>,
) -> Result<(), Diagnostics> {
    merge_close_result(result, catalog.close().await)
}

async fn finish_startup(
    catalog: &Catalog,
    result: Result<(), Diagnostics>,
) -> Result<(), Diagnostics> {
    close_startup(catalog, result).await?;
    report_stopped();
    Ok(())
}

fn report_stopped() {
    println!("{{\"event\":\"{}\"}}", Event::Stopped.as_str());
}

fn shutdown_result(signal: io::Result<()>) -> Result<(), Diagnostics> {
    signal.map_err(|_| {
        Diagnostics::error(
            DiagnosticSource::Runtime,
            "signal",
            "Cannot receive shutdown signal; check the runtime environment.",
        )
    })?;
    crate::diagnostics::emit(
        crate::diagnostics::LogLevel::Info,
        Event::Stopping,
        serde_json::json!({}),
    );
    Ok(())
}

pub(crate) async fn serve(
    mut config: Config,
    auth: Auth,
    security: crate::tls::ServerSecurity,
    shutdown: impl std::future::Future<Output = io::Result<()>>,
) -> Result<(), super::CliError> {
    tokio::pin!(shutdown);
    let clock = Arc::new(SystemClock);
    let opened = open_catalog(
        &config,
        &auth,
        clock.clone(),
        shutdown.as_mut(),
        report_stopped,
    )
    .await?;
    let catalog = match opened {
        PhaseResult::Complete(catalog) => catalog,
        PhaseResult::Stopped => return Ok(()),
    };
    let BoundStartup {
        listeners,
        seed,
        buckets,
        buckets_document,
    } = match prepare_startup(&catalog, &config, clock.clone(), shutdown.as_mut()).await {
        Ok(PhaseResult::Complete(bound)) => bound,
        result => return Ok(finish_startup(&catalog, result.map(|_| ())).await?),
    };
    // Only a reset to the startup state reads the document again, so a server without local
    // administration does not keep a document of up to 1 GiB for its lifetime.
    if config.admin_enabled() {
        config.set_startup_buckets(buckets_document.map(crate::config::DocumentSource::Parsed));
    }
    let ready = match ready_event(&config, &auth, &catalog, &listeners, seed, buckets) {
        Ok(ready) => ready,
        Err(error) => return Ok(close_startup(&catalog, Err(error)).await?),
    };
    catalog.start_resumable_maintenance();
    // The passes start with the listeners: the startup replay has just read the tree.
    crate::seed::watch(&catalog, &config, clock.clone());
    let state = Arc::new(State::new(
        &config,
        catalog,
        clock,
        ready.api_base_url,
        auth,
    ));
    // Readiness must follow every fallible startup step.
    println!("{}", ready.event);
    let BoundListeners {
        primary,
        http,
        trusted,
        grpc,
    } = listeners;
    let crate::tls::ServerSecurity {
        primary: primary_security,
        grpc: grpc_security,
    } = security;
    let listeners = match primary {
        PrimaryListener::Tcp(listener) => {
            let mut public = vec![(listener, primary_security)];
            public.extend(http.map(|listener| (listener, crate::tls::ListenerSecurity::Plain)));
            server::Listeners::from(server::TcpListeners {
                public,
                trusted,
                grpc: grpc.map(
                    |BoundGrpcListener { listener, scheme }| server::GrpcListener {
                        listener,
                        security: grpc_security,
                        scheme,
                    },
                ),
            })
        }
        #[cfg(unix)]
        PrimaryListener::Unix { listener, .. } => server::Listeners::from(listener),
    };
    server::serve(listeners, config, state, server::Stop::on(shutdown)).await?;
    report_stopped();
    Ok(())
}

#[cfg(test)]
mod tests {
    mod opening;
    mod shutdown;
    use super::*;
    use crate::seed::SeedError;
    use crate::storage::admin::AdminError;
    use crate::test_support::TestDir;
    use crate::{
        clock::{Clock, SystemClock},
        storage::Catalog,
    };
    use std::{
        fs::{self, File},
        sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
        time::{Duration, SystemTime},
    };

    #[test]
    fn seed_diagnostics_follow_typed_causes_through_context() {
        use crate::storage::admin::AdminError;
        for (error, message) in [
            (
                SeedError::EntryLimit { limit: 10_000 },
                "seed import: fixture exceeds 10000 entries; raise max_seed_entries or reduce the tree.",
            ),
            (
                SeedError::DepthLimit { limit: 32 },
                "seed import: fixture exceeds 32 directory levels below a bucket; raise max_seed_depth or flatten the tree.",
            ),
            (
                SeedError::BucketLimit { limit: 1000 },
                "seed import: fixture exceeds 1000 buckets; raise max_buckets_per_batch or reduce the tree.",
            ),
        ] {
            let error = SeedError::Import(Box::new(SeedError::Entry {
                label: "fixture".into(),
                source: Box::new(error),
            }));
            assert_eq!(seed_failure(&error), message);
        }
        for (error, reason) in [
            (SeedError::NotDirectory, "not a symlink"),
            (SeedError::Overlap, "must not overlap"),
            (SeedError::NonUtf8Name, "must be UTF-8"),
            (SeedError::UnsupportedFile, "only regular files"),
            (SeedError::FileLimit, "max_object_bytes"),
            (
                SeedError::Admin(AdminError::SeedProjectMismatch),
                "belongs to another project",
            ),
            (
                SeedError::BucketName(AdminError::Invalid("Invalid bucket name".into())),
                "Invalid bucket name",
            ),
            (
                SeedError::WalkStopped,
                "unreadable or invalid fixture input",
            ),
            (
                SeedError::MissingRoot,
                "unreadable or invalid fixture input",
            ),
            (
                SeedError::Admin(AdminError::Closed),
                "unreadable or invalid fixture input",
            ),
            (
                SeedError::Io(io::ErrorKind::InvalidFilename.into()),
                "a fixture path exceeds this platform's path length limit",
            ),
        ] {
            let error = SeedError::Import(Box::new(SeedError::Entry {
                label: "fixture".into(),
                source: Box::new(error),
            }));
            assert_eq!(
                seed_failure(&error),
                format!(
                    "seed import: {reason}; correct seed_dir fixtures and their permissions, names, project, overlap and configured limits before restarting."
                )
            );
        }
        assert_eq!(
            seed_failure(&SeedError::Admin(AdminError::Hold)),
            "seed import: a changed fixture is protected by a hold or retention; the entire seed was left unapplied. Restart without seed_dir to release the hold through the API, or wait for retention to expire, then retry."
        );
        // A full disk names the data directory only; the memory budgets are covered end to end,
        // since only the library can mark which one ran out.
        let disk_full = seed_failure(&SeedError::Import(Box::new(SeedError::Entry {
            label: "fixture".into(),
            source: Box::new(SeedError::Admin(AdminError::DiskFull(
                io::ErrorKind::StorageFull.into(),
            ))),
        })));
        assert_eq!(
            disk_full,
            "seed import: storage capacity exhausted; free space in the data directory before restarting."
        );
        let error = SeedError::Io(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
        let error = SeedError::Import(Box::new(error));
        use std::error::Error;
        assert!(
            matches!(error.source().unwrap().downcast_ref::<SeedError>(), Some(SeedError::Io(cause)) if cause.kind() == io::ErrorKind::PermissionDenied)
        );
        assert!(error.source().unwrap().source().is_none());
    }

    #[test]
    fn seed_limits_the_catalog_enforces_name_the_setting_to_raise() {
        for (error, message) in [
            (
                AdminError::SeedMetadataBudget { mib: 4 },
                "seed import: fixture metadata exceeds 4 MiB; raise max_seed_entries or reduce the tree.",
            ),
            (
                AdminError::TooLarge,
                "seed import: a fixture file exceeds max_object_bytes; raise max_object_bytes or use a smaller file.",
            ),
        ] {
            let error = SeedError::Import(Box::new(SeedError::Entry {
                label: "fixture".into(),
                source: Box::new(SeedError::Admin(error)),
            }));
            assert_eq!(seed_failure(&error), message);
        }
    }

    #[test]
    fn catalog_open_failures_name_a_newer_schema_and_share_other_advice() {
        let diagnostics = catalog_open_failure(&CatalogError::NewerSchema {
            version: 9,
            supported: 8,
        });
        let error = only_error(&diagnostics);
        assert_eq!(error.source, DiagnosticSource::Catalog);
        assert_eq!(error.key, "data_dir");
        assert!(
            error.fix.starts_with(
                "catalog schema version 9 was written by a newer gcs-mimic release; this release reads schema 8 and older"
            ),
            "{}",
            error.fix
        );
        let diagnostics = catalog_open_failure(&CatalogError::from(io::Error::from(
            io::ErrorKind::PermissionDenied,
        )));
        let error = only_error(&diagnostics);
        assert_eq!(error.key, "data_dir");
        assert_eq!(
            error.fix,
            "catalog unavailable or already in use; use a writable compatible native data directory owned by only one server and inspect its recovery state."
        );
    }

    #[test]
    fn seed_io_diagnostics_ignore_words_in_fixture_paths() {
        let error = SeedError::Entry {
            label: "bucket/max_object_bytes".into(),
            source: Box::new(SeedError::Io(io::ErrorKind::PermissionDenied.into())),
        };
        assert_eq!(
            seed_failure(&error),
            "seed import: unreadable or invalid fixture input; correct seed_dir fixtures and their permissions, names, project, overlap and configured limits before restarting."
        );
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn unix_startup_does_not_bind_the_configured_default_tcp_address() {
        use std::os::unix::fs::PermissionsExt;
        let directory = TestDir::new();
        fs::set_permissions(&directory.0, fs::Permissions::from_mode(0o700)).unwrap();
        // Unix settings reject an explicit TCP address. Occupy the implicit address to prove
        // that Unix startup succeeds even when the ordinary TCP bind would fail.
        let _occupied = match std::net::TcpListener::bind(Config::default().listen()) {
            Ok(listener) => Some(listener),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => None,
            Err(error) => panic!("{error}"),
        };
        let catalog = Catalog::open(&directory.0).await.unwrap();
        let socket = directory.0.join("s");
        let config = test_config(
            &directory.0,
            &["--scheme=http", "--unix-socket", socket.to_str().unwrap()],
        );
        let shutdown = std::future::pending();
        tokio::pin!(shutdown);
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            prepare_startup(&catalog, &config, Arc::new(SystemClock), shutdown.as_mut()),
        )
        .await
        .unwrap()
        .unwrap();
        let PhaseResult::Complete(bound) = result else {
            panic!("unexpected shutdown")
        };
        let listeners = bound.listeners;
        assert!(listeners.http.is_none() && listeners.grpc.is_none());
        assert!(listeners.trusted.is_none());
        let PrimaryListener::Unix { listener, path } = listeners.primary else {
            panic!("TCP fallback")
        };
        assert_eq!(Some(path.as_path()), config.unix_socket());
        listener.close().await.unwrap();
        catalog.close().await.unwrap();
    }

    #[tokio::test]
    async fn grpc_listener_disabled_by_default_and_bound_after_initialization() {
        let dir = TestDir::new();
        let catalog = Catalog::open(&dir.0).await.unwrap();
        let config = dir.config();
        let shutdown = std::future::pending();
        tokio::pin!(shutdown);
        let PhaseResult::Complete(bound) =
            prepare_startup(&catalog, &config, Arc::new(SystemClock), shutdown.as_mut())
                .await
                .unwrap()
        else {
            panic!("unexpected stop");
        };
        assert!(bound.listeners.grpc.is_none());
        assert!(bound.listeners.trusted.is_none());
        drop(bound);
        let missing = dir.0.join("missing-buckets.json");
        let config = test_config(
            &dir.0,
            &[
                "--listen=127.0.0.1:0",
                "--grpc-listen=127.0.0.1:0",
                "--buckets-file",
                missing.to_str().unwrap(),
            ],
        );
        let error = prepare_startup(&catalog, &config, Arc::new(SystemClock), shutdown.as_mut())
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains("buckets_file"));
        let config = test_config(
            &dir.0,
            &["--listen=127.0.0.1:0", "--grpc-listen=127.0.0.1:0"],
        );
        let PhaseResult::Complete(bound) =
            prepare_startup(&catalog, &config, Arc::new(SystemClock), shutdown.as_mut())
                .await
                .unwrap()
        else {
            panic!("unexpected stop");
        };
        let listener = bound.listeners.grpc.as_ref().unwrap();
        let address = listener.listener.local_addr().unwrap();
        let failure = bind_configured_listener(address, ListenerSetting::GrpcListen)
            .await
            .unwrap_err();
        assert!(
            failure.to_string().contains("grpc_listen")
                && failure.to_string().contains("127.0.0.1:4444")
        );
        drop(bound);
        catalog.close().await.unwrap();
    }

    /// The only error of a diagnostic that reports one failure.
    fn only_error(diagnostics: &Diagnostics) -> &crate::diagnostics::Diagnostic {
        assert!(diagnostics.info.is_empty() && diagnostics.warnings.is_empty());
        let [error] = diagnostics.errors.as_slice() else {
            panic!("one error expected: {:?}", diagnostics.errors);
        };
        error
    }

    #[test]
    fn listener_bind_failures_name_the_setting_and_its_flag() {
        for (setting, key, in_use, denied) in [
            (
                ListenerSetting::Listen,
                "listen",
                "Address already in use; choose a free --listen IP:PORT.",
                "Cannot bind listener; check --listen IP:PORT and local network permissions.",
            ),
            (
                ListenerSetting::ListenHttp,
                "listen_http",
                "Address already in use; choose a free --listen-http IP:PORT.",
                "Cannot bind listener; check --listen-http IP:PORT and local network permissions.",
            ),
            (
                ListenerSetting::TrustedListen,
                "trusted_listen",
                "Address already in use; choose a free --trusted-listen IP:PORT.",
                "Cannot bind listener; check --trusted-listen IP:PORT and local network permissions.",
            ),
            (
                ListenerSetting::GrpcListen,
                "grpc_listen",
                "Cannot bind grpc_listen (AddrInUse); stop the process using that port or choose a free separate address, for example --grpc-listen 127.0.0.1:4444.",
                "Cannot bind grpc_listen (PermissionDenied); stop the process using that port or choose a free separate address, for example --grpc-listen 127.0.0.1:4444.",
            ),
        ] {
            for (kind, fix) in [
                (io::ErrorKind::AddrInUse, in_use),
                (io::ErrorKind::PermissionDenied, denied),
            ] {
                let diagnostics = setting.bind_failure(&kind.into());
                let error = only_error(&diagnostics);
                assert_eq!(error.source, DiagnosticSource::Listener, "{setting:?}");
                assert_eq!(error.key, key, "{setting:?}");
                assert_eq!(error.fix, fix, "{setting:?} {kind:?}");
            }
        }
    }

    #[test]
    fn unreadable_listener_addresses_name_the_listener() {
        for (setting, key, fix) in [
            (
                ListenerSetting::Listen,
                "listen",
                "Cannot inspect listener address; check the local network environment.",
            ),
            (
                ListenerSetting::ListenHttp,
                "listen_http",
                "Cannot inspect HTTP listener address; check the local network environment.",
            ),
            (
                ListenerSetting::TrustedListen,
                "trusted_listen",
                "Cannot inspect trusted listener address; check the local network environment.",
            ),
            (
                ListenerSetting::GrpcListen,
                "grpc_listen",
                "Cannot inspect gRPC listener address; check the local network environment.",
            ),
        ] {
            let diagnostics = setting.address_unreadable();
            let error = only_error(&diagnostics);
            assert_eq!(error.source, DiagnosticSource::Listener, "{setting:?}");
            assert_eq!(error.key, key, "{setting:?}");
            assert_eq!(error.fix, fix, "{setting:?}");
        }
    }

    #[tokio::test]
    async fn unfinished_import_blocks_startup_before_policy_seed_and_bind() {
        let dir = TestDir::new();
        let catalog = Catalog::open(&dir.0).await.unwrap();
        let binding = crate::storage::import_journal::ImportBinding {
            source: [1; 32],
            fingerprint: [2; 32],
            expected_elements: 0,
        };
        catalog
            .import_journal()
            .begin(binding.clone())
            .await
            .unwrap();
        let shutdown = std::future::pending();
        tokio::pin!(shutdown);
        let missing_seed = dir.0.join("missing-seed");
        let config = test_config(
            &dir.0,
            &[
                "--listen=127.0.0.1:0",
                "--seed-dir",
                missing_seed.to_str().unwrap(),
            ],
        );
        catalog.close().await.unwrap();
        let failure = open_catalog(
            &config,
            &Auth::permissive(),
            Arc::new(SystemClock),
            shutdown.as_mut(),
            report_stopped,
        )
        .await
        .err()
        .unwrap();
        assert!(failure.to_string().contains("Import is incomplete"));
        let reopened = Catalog::open(&dir.0).await.unwrap();
        assert!(reopened.import_journal().in_progress().await.unwrap());
        reopened.import_journal().finish(binding).await.unwrap();
        // The missing root above proves the import gate runs before seeding; replay now reads
        // the seed root on every start, so the completed startup needs an existing one.
        let seed = TestDir::new();
        let config = test_config(
            &dir.0,
            &[
                "--listen=127.0.0.1:0",
                "--seed-dir",
                seed.0.to_str().unwrap(),
            ],
        );
        let started = prepare_startup(&reopened, &config, Arc::new(SystemClock), shutdown.as_mut())
            .await
            .unwrap();
        assert!(matches!(started, PhaseResult::Complete(_)));
        drop(started);
        reopened.close().await.unwrap();
    }

    impl TestDir {
        fn config(&self) -> Config {
            test_config(&self.0, &["--listen=127.0.0.1:0"])
        }
    }

    fn test_config(data_dir: &std::path::Path, options: &[&str]) -> Config {
        let mut args = vec!["--data-dir".into(), data_dir.to_str().unwrap().to_owned()];
        args.extend(options.iter().map(|option| (*option).to_owned()));
        Config::load(&args, &Default::default()).unwrap()
    }

    #[tokio::test]
    async fn shutdown_wins_before_starting_the_next_phase() {
        let shutdown = async { Ok(()) };
        tokio::pin!(shutdown);
        assert!(matches!(
            race::<()>(
                CancelSafe(std::future::poll_fn(|_| panic!("phase must not start"))),
                shutdown.as_mut()
            )
            .await,
            Ok(PhaseResult::Stopped)
        ));
    }

    #[tokio::test]
    async fn phase_completion_and_signal_errors_are_preserved() {
        let shutdown = std::future::pending();
        tokio::pin!(shutdown);
        assert!(matches!(
            race(CancelSafe(async { 42 }), shutdown.as_mut()).await,
            Ok(PhaseResult::Complete(42))
        ));
        assert!(matches!(
            race(
                CancelSafe(async { Err::<(), _>(io::Error::other("work failure")) }),
                shutdown.as_mut()
            )
            .await,
            Ok(PhaseResult::Complete(Err(_)))
        ));
        let shutdown = async { Err(io::Error::other("signal failure")) };
        tokio::pin!(shutdown);
        assert!(
            race(
                CancelSafe(std::future::pending::<io::Result<()>>()),
                shutdown.as_mut()
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn catalog_open_failure_preserves_diagnostics_without_repolling() {
        let dir = TestDir::new();
        let catalog = Catalog::open(&dir.0).await.unwrap();
        let shutdown = std::future::pending();
        tokio::pin!(shutdown);
        let error = open_catalog(
            &dir.config(),
            &Auth::permissive(),
            Arc::new(SystemClock),
            shutdown.as_mut(),
            report_stopped,
        )
        .await
        .err()
        .expect("live owner must reject open");
        let diagnostics = error.diagnostics().unwrap();
        assert_eq!(diagnostics.errors[0].source, DiagnosticSource::Catalog);
        assert_eq!(diagnostics.errors[0].key, "data_dir");
        assert!(catalog.is_healthy());
        catalog.close().await.unwrap();
    }

    struct RecoveryClock {
        skip_recovery: AtomicBool,
        entered: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl Clock for RecoveryClock {
        fn now(&self) -> SystemTime {
            if self
                .skip_recovery
                .swap(false, std::sync::atomic::Ordering::AcqRel)
            {
                return SystemTime::now();
            }
            if let Some(entered) = self.entered.lock().unwrap().take() {
                let _ = entered.send(());
                let _ = self
                    .release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10));
            }
            SystemTime::now()
        }
    }

    #[tokio::test]
    async fn shutdown_during_recovery_drains_open_before_unlocking() {
        let dir = TestDir::new();
        use crate::storage::admin::{BucketDefinition, BucketName, Origin};
        let catalog = Catalog::open(&dir.0).await.unwrap();
        let name = BucketName::new("broken-bucket").unwrap();
        catalog
            .admin(Origin::Seed)
            .ensure_bucket(BucketDefinition::default_for(&name, "project", &SystemClock).unwrap())
            .await
            .unwrap();
        catalog.close().await.unwrap();
        // Starting reconciliation after the signal would fail on this legacy ACL.
        rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap().execute_batch(
            "UPDATE buckets SET acl_policy_bound=0; INSERT OR REPLACE INTO acl_bucket_entries VALUES ('broken-bucket','bucket','[{}]');"
        ).unwrap();
        let config = dir.config();
        let (entered, recovering) = tokio::sync::oneshot::channel();
        let (release, released) = mpsc::channel();
        let clock = Arc::new(RecoveryClock {
            skip_recovery: AtomicBool::new(false),
            entered: Mutex::new(Some(entered)),
            release: Mutex::new(released),
        });
        let (signal, shutdown) = tokio::sync::oneshot::channel();
        let (observed, stopping) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let shutdown = async {
                shutdown.await.map_err(io::Error::other)?;
                observed.send(()).unwrap();
                Ok(())
            };
            tokio::pin!(shutdown);
            open_catalog(
                &config,
                &Auth::permissive(),
                clock,
                shutdown.as_mut(),
                report_stopped,
            )
            .await
        });
        // Hang guards only: opening the catalog on a loaded Windows runner disk
        // has exceeded five seconds before recovery began.
        let hang_guard = Duration::from_secs(30);
        tokio::time::timeout(hang_guard, recovering)
            .await
            .unwrap()
            .unwrap();
        signal.send(()).unwrap();
        stopping.await.unwrap();
        assert!(!task.is_finished());
        assert!(Catalog::open(&dir.0).await.is_err());
        release.send(()).unwrap();
        assert!(matches!(
            tokio::time::timeout(hang_guard, task)
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            PhaseResult::Stopped
        ));
        let reopened = Catalog::open(&dir.0).await.unwrap();
        reopened.close().await.unwrap();
    }

    #[tokio::test]
    async fn shutdown_during_reconciliation_drains_before_seed() {
        use crate::storage::admin::{BucketDefinition, BucketName, Origin};
        let dir = TestDir::new();
        let seed = dir.0.join("fixtures");
        let data = dir.0.join("data");
        let config = test_config(
            &data,
            &["--listen=127.0.0.1:0", "--seed-dir", seed.to_str().unwrap()],
        );
        fs::create_dir_all(seed.join("seed-bucket")).unwrap();
        let catalog = Catalog::open(&data).await.unwrap();
        let name = BucketName::new("existing-bucket").unwrap();
        catalog
            .admin(Origin::Seed)
            .ensure_bucket(BucketDefinition::default_for(&name, "project", &SystemClock).unwrap())
            .await
            .unwrap();
        catalog.close().await.unwrap();

        let (entered, configuring) = tokio::sync::oneshot::channel();
        let (release, released) = mpsc::channel();
        let clock = Arc::new(RecoveryClock {
            skip_recovery: AtomicBool::new(true),
            entered: Mutex::new(Some(entered)),
            release: Mutex::new(released),
        });
        let (signal, shutdown) = tokio::sync::oneshot::channel();
        let work = tokio::spawn(async move {
            let mut report = Config::preflight_os(&["--auth-mode=strict".into(), "--identities".into(), r#"{"identities":[{"id":"reader@example.test","tokens":[]}],"public_access_prevention_projects":["project"]}"#.into()], []);
            let auth = report.load_auth();
            report.into_config().unwrap();
            let shutdown = async {
                shutdown.await.map_err(io::Error::other)?;
                Ok(())
            };
            tokio::pin!(shutdown);
            open_catalog(&config, &auth, clock, shutdown.as_mut(), report_stopped).await
        });
        let guard = Duration::from_secs(30);
        tokio::time::timeout(guard, configuring)
            .await
            .unwrap()
            .unwrap();
        signal.send(()).unwrap();
        assert!(!work.is_finished());
        assert!(matches!(
            File::open(data.join("catalog.lock")).unwrap().try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        release.send(()).unwrap();
        assert!(matches!(
            tokio::time::timeout(guard, work)
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            PhaseResult::Stopped
        ));
        let reopened = Catalog::open(&data).await.unwrap();
        assert!(
            reopened
                .admin(Origin::Seed)
                .get_bucket(&BucketName::new("seed-bucket").unwrap())
                .await
                .unwrap()
                .is_none()
        );
        reopened.close().await.unwrap();
        let connection = rusqlite::Connection::open(data.join("catalog.sqlite3")).unwrap();
        assert_eq!(
            connection
                .query_row("SELECT complete FROM startup_seed", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn shutdown_during_initializer_validation_never_publishes_or_runs_seed() {
        let dir = TestDir::new();
        let buckets = dir.0.join("buckets.json");
        fs::write(
            &buckets,
            r#"{"version":1,"buckets":[{"name":"pending-bucket"}]}"#,
        )
        .unwrap();
        let config = test_config(
            &dir.0.join("data"),
            &[
                "--listen=127.0.0.1:0",
                "--buckets-file",
                buckets.to_str().unwrap(),
            ],
        );
        let catalog = Catalog::open(config.data_dir()).await.unwrap();
        let (entered, validating) = tokio::sync::oneshot::channel();
        let (release, released) = mpsc::channel();
        let clock = Arc::new(RecoveryClock {
            skip_recovery: AtomicBool::new(false),
            entered: Mutex::new(Some(entered)),
            release: Mutex::new(released),
        });
        let (signal, shutdown) = tokio::sync::oneshot::channel();
        let shutdown = async { shutdown.await.map_err(io::Error::other) };
        tokio::pin!(shutdown);
        {
            let work = prepare_startup(&catalog, &config, clock, shutdown.as_mut());
            tokio::pin!(work);
            tokio::select! {
                _ = validating => {},
                _ = &mut work => panic!("startup completed before validation was released"),
            }
            signal.send(()).unwrap();
            assert!(matches!(work.await, Ok(PhaseResult::Stopped)));
        }
        release.send(()).unwrap();
        close_startup(&catalog, Ok(())).await.unwrap();
        let reopened = Catalog::open(config.data_dir()).await.unwrap();
        assert!(
            reopened
                .admin(crate::storage::admin::Origin::BucketInit)
                .get_bucket(&crate::storage::admin::BucketName::new("pending-bucket").unwrap())
                .await
                .unwrap()
                .is_none()
        );
        reopened.close().await.unwrap();
    }

    #[tokio::test]
    async fn startup_failures_close_catalog_even_with_live_handles() {
        let dir = TestDir::new();
        let shutdown = std::future::pending();
        tokio::pin!(shutdown);
        let error = open_failure(CatalogOpenError {
            failure: CatalogOpenFailure::ParentPolicy(CatalogError::InvalidMetadata(
                "Invalid parent policy project".into(),
            )),
            cleanup: None,
        });
        let diagnostics = error.diagnostics().unwrap();
        assert_eq!(diagnostics.errors[0].source, DiagnosticSource::Catalog);
        assert_eq!(diagnostics.errors[0].key, "data_dir");
        assert!(
            error
                .to_string()
                .contains("Cannot configure catalog policy")
        );
        let reopened = Catalog::open(&dir.0).await.unwrap();
        let retained = reopened.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let listen = listener.local_addr().unwrap().to_string();
        let config = test_config(&dir.0, &["--listen", &listen]);
        let failure = prepare_startup(&reopened, &config, Arc::new(SystemClock), shutdown.as_mut())
            .await
            .err()
            .expect("bind failure");
        assert!(failure.to_string().contains("Address already in use"));
        finish_startup(&reopened, Err(failure)).await.unwrap_err();
        assert!(!retained.is_healthy());
        let latest = Catalog::open(&dir.0).await.unwrap();
        latest.close().await.unwrap();
    }
}
