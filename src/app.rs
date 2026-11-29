//! The `gcs-mimic` command line: the server, the helper commands and their exit status. It lives
//! in the library so that the rest of the crate can stay private; `src/main.rs` only sets the
//! process-wide allocator and paging policy before calling [`main`].

use crate::{
    clock::{Clock, SystemClock},
    config::{Config, help},
    config_input::{Fix as UrlFix, MAX_CLI_ARGS, UrlStyle, option_pairs},
    diagnostics::{Diagnostic, DiagnosticSource, Diagnostics},
    tls,
};
use local_server::{InvalidOrigin, Origin, Untrusted};
use std::{
    collections::{BTreeMap, btree_map},
    io,
    path::Path,
    process::ExitCode,
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
mod buckets_cli;
mod healthcheck;
mod local_server;
mod seed_cli;
mod startup;
mod url_cli;

use healthcheck::*;
use url_cli::*;

const REMOVED_SYNC: &str = "gcs-mimic sync was removed with directory synchronization. seed_dir reads a folder without writing to it; start the server with --seed-dir DIRECTORY instead.";

const TEST_SIGNER_HELP: &str = "Usage: gcs-mimic test-signer credentials

Prints a service account key file for the built-in test signer test-signer@gcs-mimic.invalid:
type, project_id local-project, client_email, private_key and the non-Google universe_domain
gcs-emulator.invalid, which keeps Google auth libraries from requesting tokens from Google.
The private key is published with gcs-mimic, so anyone can sign as this identity; use it only
for local tests. The server accepts its signatures in permissive mode with signed_urls=verify,
and in strict mode with test_signer=enabled or when the identity document declares this id.
No configuration, environment or network is read.";

/// Runs the command line from the process arguments and returns its exit status.
pub fn main() -> ExitCode {
    command_exit(run())
}

fn command_exit(result: Result<(), CliError>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let fallback = Diagnostics::error(
                DiagnosticSource::Runtime,
                "runtime",
                "Command failed; check --help and the configured local resources.",
            );
            let diagnostics = error.diagnostics().unwrap_or(&fallback);
            let _ = diagnostics.write(io::stderr().lock());
            ExitCode::FAILURE
        }
    }
}

/// A command failure. Only its diagnostics reach the user; any other failure is reported as a
/// generic runtime diagnostic so internal error text never replaces actionable advice.
#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error(transparent)]
    Diagnostics(Diagnostics),
    /// Authentication setup failed at startup: its diagnostics are reported, and its catalog
    /// cause remains the error's source. Box the diagnostics and cause together to keep
    /// unrelated command results small.
    #[error(transparent)]
    Authentication(Box<startup::CatalogAuthenticationFailure>),
    /// A failure without advice of its own, such as a closed standard stream.
    #[error(transparent)]
    Io(io::Error),
    #[error(transparent)]
    Import(crate::import::ImportError),
    /// A request to a running server got no answer the command can read: the diagnostics name
    /// the server and what to check, and the failure remains the error's source.
    #[error("{0}")]
    Unanswered(Diagnostics, #[source] seed_cli::ExchangeFailure),
}

impl CliError {
    fn diagnostics(&self) -> Option<&Diagnostics> {
        match self {
            Self::Diagnostics(diagnostics)
            | Self::Import(crate::import::ImportError::Diagnostics(diagnostics))
            | Self::Unanswered(diagnostics, _) => Some(diagnostics),
            Self::Authentication(failure) => Some(failure.diagnostics()),
            Self::Import(_) | Self::Io(_) => None,
        }
    }
}

impl From<Diagnostics> for CliError {
    fn from(diagnostics: Diagnostics) -> Self {
        Self::Diagnostics(diagnostics)
    }
}

impl From<startup::CatalogAuthenticationFailure> for CliError {
    fn from(failure: startup::CatalogAuthenticationFailure) -> Self {
        Self::Authentication(Box::new(failure))
    }
}

impl From<io::Error> for CliError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<crate::import::ImportError> for CliError {
    fn from(error: crate::import::ImportError) -> Self {
        Self::Import(error)
    }
}

fn cli_args() -> Result<Vec<String>, Diagnostics> {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .take(MAX_CLI_ARGS)
        .map(|arg| {
            arg.into_string().map_err(|_| {
                Diagnostics::error(
                    DiagnosticSource::Cli,
                    "input",
                    "Options and values must be valid UTF-8; correct the supplied argument.",
                )
            })
        })
        .collect::<Result<_, _>>()?;
    if args.len() == MAX_CLI_ARGS {
        return Err(Diagnostics::error(
            DiagnosticSource::Cli,
            "input_limit",
            "Configuration accepts at most 1024 supplied settings; remove excess arguments.",
        ));
    }
    Ok(args)
}

/// What the arguments ask for. Parsing settles it once, in the order the shared option check
/// needs: commands whose switches that check would misread come first, then `--version`, then
/// server options, and only then the commands that follow the shared check.
enum Command<'a> {
    RemovedSync,
    Import(&'a [String]),
    BucketsNewHelp,
    BucketsNew(&'a [String]),
    BucketsInvalid,
    Seed(&'a [String]),
    Version,
    Serve(&'a [String]),
    /// The shared option check refused the arguments before any command word was read.
    Rejected(Diagnostics),
    Missing,
    Healthcheck(&'a [String]),
    TlsCa,
    UrlPublicHelp,
    UrlPublic(&'a [String]),
    UrlSignHelp,
    UrlSign(&'a [String]),
    TestSignerHelp,
    TestSignerCredentials,
    TestSignerInvalid,
    Unknown,
}

impl<'a> Command<'a> {
    fn parse(args: &'a [String]) -> Self {
        let words: Vec<_> = args.iter().map(String::as_str).collect();
        let after_command = args.get(1..).unwrap_or_default();
        let after_subcommand = args.get(2..).unwrap_or_default();
        match words.as_slice() {
            // A script written for an older release fails with what replaced the command.
            ["sync", ..] => return Self::RemovedSync,
            ["import", "fake-gcs-server", ..] => return Self::Import(after_subcommand),
            // Valueless bucket settings would read as options missing a value in the shared check.
            ["buckets", "new", "--help"] => return Self::BucketsNewHelp,
            ["buckets", "new", ..] => return Self::BucketsNew(after_subcommand),
            ["buckets", ..] => return Self::BucketsInvalid,
            // Its switch would read as an option missing a value in the shared check.
            ["seed", ..] => return Self::Seed(after_command),
            _ => (),
        }
        if crate::config_input::requests_version(args) {
            return Self::Version;
        }
        if let Some(options) = crate::config_input::server_arguments(args) {
            return Self::Serve(options);
        }
        let diagnostics = crate::config_input::cli_diagnostics(args);
        if diagnostics.is_err() {
            return Self::Rejected(diagnostics);
        }
        match words.as_slice() {
            [] => Self::Missing,
            ["healthcheck", ..] => Self::Healthcheck(after_command),
            ["tls", "ca"] => Self::TlsCa,
            ["url", "public", "--help"] => Self::UrlPublicHelp,
            ["url", "public", ..] => Self::UrlPublic(after_subcommand),
            ["url", "sign", "--help"] => Self::UrlSignHelp,
            ["url", "sign", ..] => Self::UrlSign(after_subcommand),
            ["test-signer", "--help"] => Self::TestSignerHelp,
            ["test-signer", "credentials"] => Self::TestSignerCredentials,
            ["test-signer", ..] => Self::TestSignerInvalid,
            _ => Self::Unknown,
        }
    }
}

fn command_failure(key: &'static str, message: impl Into<String>) -> CliError {
    Diagnostics::error(DiagnosticSource::Cli, key, message.into()).into()
}

fn run() -> Result<(), CliError> {
    let args = cli_args()?;
    match Command::parse(&args) {
        Command::RemovedSync => Err(command_failure("command", REMOVED_SYNC)),
        Command::Import(rest) => crate::import::cli(rest).map_err(CliError::from),
        Command::BucketsNewHelp => {
            println!("{}", buckets_cli::HELP);
            Ok(())
        }
        Command::BucketsNew(rest) => buckets_cli::run(rest),
        Command::BucketsInvalid => Err(command_failure(
            "command",
            "Invalid buckets command; use gcs-mimic buckets new, see gcs-mimic buckets new --help.",
        )),
        Command::Seed(rest) => seed_cli::run(rest),
        Command::Version => {
            println!("gcs-mimic {}", crate::VERSION);
            Ok(())
        }
        Command::Serve(options) => serve(options),
        Command::Rejected(diagnostics) => Err(diagnostics.into()),
        Command::Missing => Err(command_failure(
            "command",
            "No command given; start the emulator with gcs-mimic serve, or see gcs-mimic --help.",
        )),
        Command::Healthcheck(rest) => Ok(healthcheck(rest)?),
        Command::TlsCa => {
            print!("{}", tls::DEVELOPMENT_CA_PEM);
            Ok(())
        }
        Command::UrlPublicHelp => {
            println!("{URL_PUBLIC_HELP}");
            Ok(())
        }
        Command::UrlPublic(rest) => url_command(rest, url_public),
        Command::UrlSignHelp => {
            println!("{URL_SIGN_HELP}");
            Ok(())
        }
        Command::UrlSign(rest) => url_command(rest, url_sign),
        Command::TestSignerHelp => {
            println!("{TEST_SIGNER_HELP}");
            Ok(())
        }
        Command::TestSignerCredentials => {
            println!("{}", crate::auth::test_signer::service_account_json());
            Ok(())
        }
        Command::TestSignerInvalid => Err(command_failure(
            "command",
            format!(
                "Invalid test-signer command; use gcs-mimic test-signer credentials.\n{TEST_SIGNER_HELP}"
            ),
        )),
        Command::Unknown => Err(command_failure(
            "command",
            "Invalid command; use gcs-mimic --help for supported native commands.",
        )),
    }
}

fn serve(rest: &[String]) -> Result<(), CliError> {
    if crate::config_input::requests_help(rest) {
        println!("{}", help());
        return Ok(());
    }
    let mut report = Config::preflight_os(rest, std::env::vars_os());
    crate::diagnostics::set_log_level(report.log_level());
    // Validate supplied TLS material before touching the catalog, seed or listener.
    let security = report.load_tls();
    // Load the registry before binding so a bad identity document never reaches readiness.
    let mut auth = report.load_auth();
    report.resolve_default_seed();
    // Before the catalog opens, so that a refused start changes nothing.
    if let Err(diagnostic) = crate::seed::refuse_retired_sync(report.seed_dir()) {
        report.record_error(diagnostic);
    }
    let (config, mut diagnostics) = report.into_config()?;
    // The fake-gcs-server profile keeps project-owner objects, as fake-gcs-server does.
    if config.compat_profile() == crate::profile::CompatProfile::Native
        && let Some(email) = config.local_creator_email()
    {
        auth = auth.with_local_creator_email(email);
    }
    auth = auth.with_verifier_budget(config.max_blocking_threads());
    diagnostics
        .warnings
        .extend(crate::fd_limit::raise_for_connections(
            config.max_connections(),
            config.grpc_listen().map(|_| config.max_grpc_streams()),
        ));
    diagnostics.write(io::stderr().lock())?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.worker_threads())
        .max_blocking_threads(config.max_blocking_threads())
        .enable_all()
        .build()
        .map_err(|_| {
            Diagnostics::error(
                DiagnosticSource::Runtime,
                "runtime",
                "Cannot create runtime; check worker limits and available system resources.",
            )
        })?;
    runtime.block_on(async move {
        #[cfg(unix)]
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .map_err(|_| signal_unavailable("termination"))?;
        #[cfg(unix)]
        let mut interrupt =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
                .map_err(|_| signal_unavailable("interrupt"))?;
        #[cfg(windows)]
        let mut terminate =
            tokio::signal::windows::ctrl_break().map_err(|_| signal_unavailable("termination"))?;
        #[cfg(windows)]
        let mut interrupt =
            tokio::signal::windows::ctrl_c().map_err(|_| signal_unavailable("interrupt"))?;
        let shutdown = async {
            #[cfg(any(unix, windows))]
            tokio::select! { _ = interrupt.recv() => Ok(()), _ = terminate.recv() => Ok(()) }
            #[cfg(not(any(unix, windows)))]
            tokio::signal::ctrl_c().await
        };
        startup::serve(config, auth, security, shutdown).await
    })
}

#[cfg(any(unix, windows))]
fn signal_unavailable(signal: &str) -> Diagnostics {
    Diagnostics::error(
        DiagnosticSource::Runtime,
        "signal",
        format!("Cannot register {signal} signal; check the local runtime environment."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Options that cannot run are reported as usage before anything is probed or PID 1 is read,
    /// without the advice for an unreachable server, which only a failed probe gets.
    #[test]
    fn healthcheck_usage_errors_come_before_any_probe() {
        let args = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        let ready = "http://127.0.0.1:1/_internal/ready";
        for (given, usage) in [
            (
                args(&["--require-sync", "true"]),
                HealthcheckUsage::Unknown("--require-sync".to_owned()),
            ),
            (args(&["--url"]), HealthcheckUsage::Pairs),
            (
                args(&["--url", ""]),
                HealthcheckUsage::Empty("--url".to_owned()),
            ),
            (
                args(&["--url", ready, "--url", ready]),
                HealthcheckUsage::Duplicate("--url".to_owned()),
            ),
            (
                args(&["--url", "http://127.0.0.1:1/anything"]),
                HealthcheckUsage::Url(InvalidProbeUrl),
            ),
            (
                args(&["--url", "http://127.0.0.1/_internal/ready"]),
                HealthcheckUsage::Url(InvalidProbeUrl),
            ),
            (
                args(&["--url", ready, "--ca-cert", "ca.pem"]),
                HealthcheckUsage::CaCertNeedsHttps,
            ),
        ] {
            assert_eq!(
                HealthcheckArgs::try_from(given.as_slice()).unwrap_err(),
                usage
            );
            let diagnostics = healthcheck(&given).unwrap_err();
            let [error] = diagnostics.errors.as_slice() else {
                panic!("{diagnostics:?}");
            };
            assert_eq!(
                error.fix,
                format!("Invalid healthcheck options: {usage}. Usage: {HEALTHCHECK_USAGE}")
            );
        }
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let url = format!("http://{closed}/_internal/ready");
        let diagnostics = healthcheck(&args(&["--url", &url])).unwrap_err();
        let [error] = diagnostics.errors.as_slice() else {
            panic!("{diagnostics:?}");
        };
        assert!(
            error
                .fix
                .starts_with(&format!("Healthcheck {url} failed: ")),
            "{}",
            error.fix
        );
    }

    #[test]
    fn signing_durations_preserve_the_cli_grammar() {
        for (duration, accepted) in [
            ("+5s", false),
            ("5ms", false),
            ("", false),
            ("s", false),
            ("18446744073709551615m", false),
            ("300", true),
            ("5d", true),
        ] {
            let args = [
                "--base-url",
                "https://localhost:4443",
                "--bucket",
                "example-bucket",
                "--object",
                "body",
                "--method",
                "GET",
                "--expires",
                duration,
                "--signer",
                "local-viewer@example.invalid",
                "--private-key",
                "fixtures/signing/test-only-private.pem",
                "--timestamp",
                "20261023T120000Z",
            ]
            .map(str::to_owned);
            let result = url_sign(&args, None);
            assert_eq!(result.is_ok(), accepted, "{duration}: {result:?}");
            if !accepted {
                assert_eq!(result.unwrap_err().0, "invalid signing duration");
            }
        }
    }

    #[test]
    fn signing_defaults_to_the_built_in_test_signer_only_without_both_credentials() {
        let base = [
            "--base-url",
            "http://localhost:4443",
            "--bucket",
            "example-bucket",
            "--object",
            "body",
            "--method",
            "GET",
            "--expires",
            "60",
            "--timestamp",
            "20261023T120000Z",
        ]
        .map(str::to_owned);
        let url = url_sign(&base, None).unwrap();
        assert!(
            url.contains("X-Goog-Credential=test-signer%40gcs-mimic.invalid%2F20261023%2F"),
            "{url}"
        );
        let mut explicit = base.to_vec();
        explicit.extend(
            [
                "--signer",
                "test-signer@gcs-mimic.invalid",
                "--private-key",
                "fixtures/signing/test-only-private.pem",
            ]
            .map(str::to_owned),
        );
        // RSA PKCS#1 v1.5 is deterministic, so the same key and input give the same URL.
        assert_eq!(url_sign(&explicit, None).unwrap(), url);
        for extra in [
            ["--signer", "test-signer@gcs-mimic.invalid"],
            ["--private-key", "fixtures/signing/test-only-private.pem"],
        ] {
            let mut args = base.to_vec();
            args.extend(extra.map(str::to_owned));
            let error = url_sign(&args, None).unwrap_err().0;
            assert!(
                error.starts_with("--signer and --private-key must be given together"),
                "{error}"
            );
        }
    }

    #[test]
    fn helper_parsers_preserve_the_first_rejected_pair_and_its_diagnostic() {
        let args = ["--unknown", "value", "--trailing"].map(str::to_owned);
        assert_eq!(
            url_public(&args, None).unwrap_err().0,
            format!("unknown url public option: --unknown\n{URL_PUBLIC_HELP}")
        );
        assert_eq!(
            url_sign(&args, None).unwrap_err().0,
            "unknown url sign option: --unknown"
        );
        let args = ["--bucket"].map(str::to_owned);
        assert_eq!(
            url_public(&args, None).unwrap_err().0,
            format!("url public options require --name VALUE pairs\n{URL_PUBLIC_HELP}")
        );
        assert_eq!(
            url_sign(&args, None).unwrap_err().0,
            format!("url sign options require --name VALUE pairs\n{URL_SIGN_HELP}")
        );
        // Both helpers share the once-only options and the missing-option text with its help.
        let args = ["--bucket", "a", "--bucket", "b"].map(str::to_owned);
        assert_eq!(
            url_public(&args, None).unwrap_err().0,
            "duplicate option: --bucket"
        );
        assert_eq!(
            url_sign(&args, None).unwrap_err().0,
            "duplicate option: --bucket"
        );
        // The base is checked before the bucket and object, so it is supplied here.
        let args = ["--base-url", "http://localhost:4443", "--bucket", "a"].map(str::to_owned);
        assert_eq!(
            url_public(&args, None).unwrap_err().0,
            format!("missing required option: --object\n{URL_PUBLIC_HELP}")
        );
        assert_eq!(
            url_sign(&args, None).unwrap_err().0,
            format!("missing required option: --object\n{URL_SIGN_HELP}")
        );
    }
}

#[cfg(test)]
#[test]
fn error_text_and_sources() {
    let error = HealthcheckUsage::Duplicate("option".into());
    assert_eq!(error.to_string(), "option is given more than once");
    assert!(std::error::Error::source(&error).is_none());
    let diagnostics = || Diagnostics::error(DiagnosticSource::Cli, "seed", "select an endpoint");
    for error in [
        CliError::Diagnostics(diagnostics()),
        CliError::Import(crate::import::ImportError::Diagnostics(diagnostics())),
    ] {
        assert_eq!(error.to_string(), "seed: select an endpoint");
        assert!(std::error::Error::source(&error).is_none());
    }
    let io = CliError::Io(io::Error::new(io::ErrorKind::BrokenPipe, "closed output"));
    assert_eq!(io.to_string(), "closed output");
    assert!(std::error::Error::source(&io).is_none());
    let error = CliError::Unanswered(diagnostics(), seed_cli::ExchangeFailure::CaCertOverHttp);
    assert_eq!(error.to_string(), "seed: select an endpoint");
    assert!(
        std::error::Error::source(&error)
            .unwrap()
            .is::<seed_cli::ExchangeFailure>()
    );
}
