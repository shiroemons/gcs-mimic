//! The gRPC listener's connection driver: it serves the Storage services on one HTTP/2
//! connection and bounds each phase of it, from the client preface through idle periods and open
//! streams to GOAWAY. Which service answers a call is `grpc::StorageRouter`'s choice.

use super::{
    connection::{CountingIo, ReadActivity},
    slots::{IdleTurn, SlotReclaim},
};
use crate::{
    config::{Config, GrpcScheme},
    diagnostics::Event,
    grpc::StorageRouter,
    service::state::State,
    task::SupervisedExecutor,
    time_limit::TimeLimit,
};
use http_body_util::BodyExt;
use hyper::{body::Incoming, server::conn::http2, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::watch,
    time::Instant,
};

/// The length of the fixed client preface that opens every HTTP/2 connection (RFC 9113 3.4).
const HTTP2_PREFACE_BYTES: u64 = 24;
/// How long a peer gets to answer GOAWAY when `header_read_timeout_ms` is disabled. A drain has
/// to end even then, because a dead peer never answers and may hold an open stream.
///
/// Also the most a connection without streams gets, to open its first one or to answer GOAWAY,
/// however long `header_read_timeout_ms` is. A full server holds one waiting client and leaves
/// the rest in the listen backlog, so a silent peer here delays every client behind that one.
const DRAIN_GRACE: Duration = Duration::from_secs(5);

/// The name hyper's per-stream tasks report a panic under.
const STREAM_TASK: &str = "grpc-stream";

/// A byte stream a gRPC connection runs on: plaintext TCP, or the decrypted side of a TLS
/// session, so that only HTTP/2 bytes count toward the preface.
pub(crate) trait Transport: AsyncRead + AsyncWrite + Unpin + Send + 'static {}

impl<S: AsyncRead + AsyncWrite + Unpin + Send + 'static> Transport for S {}

/// Serves Storage v1 and v2 on one gRPC connection. Its HTTP/2 preface deadline counts from
/// `since`: accept for plaintext, the end of the TLS handshake otherwise.
pub(super) async fn serve_connection(
    stream: impl Transport,
    since: Instant,
    scheme: GrpcScheme,
    config: &Config,
    state: Arc<State>,
    stopping: watch::Receiver<bool>,
    slots: &Arc<SlotReclaim>,
) {
    let router = StorageRouter::new(config, state);
    serve_with_service(
        stream,
        since,
        scheme,
        config,
        stopping,
        slots,
        move |request| router.clone().route(request),
    )
    .await;
}

#[derive(Clone, Copy)]
struct Activity {
    streams: usize,
    last_frame: Instant,
}

/// Records a frame as the connection's latest. With a stream open this wakes nothing: only the
/// streams' silence deadline follows the time, and the connection task rechecks it when that
/// deadline passes, so a busy stream does not wake the task and re-arm its timer every frame. A
/// frame with no stream open, a request frame after its response ended, starts a new idle period,
/// so it still wakes the task.
fn record_frame(activity: &watch::Sender<Activity>) {
    activity.send_if_modified(|activity| {
        activity.last_frame = Instant::now();
        activity.streams == 0
    });
}

#[must_use = "dropping the guard marks the stream inactive"]
struct StreamGuard(watch::Sender<Activity>);

impl StreamGuard {
    fn progress(&self) {
        record_frame(&self.0);
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.0.send_modify(|activity| activity.streams -= 1);
    }
}

struct ResponseBody {
    body: tonic::body::Body,
    active: Option<StreamGuard>,
}

impl hyper::body::Body for ResponseBody {
    type Data = bytes::Bytes;
    type Error = tonic::Status;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        let result = Pin::new(&mut self.body).poll_frame(cx);
        if matches!(result, Poll::Ready(Some(Ok(_))))
            && let Some(guard) = &self.active
        {
            guard.progress();
        }
        if matches!(result, Poll::Ready(None | Some(Err(_)))) || self.body.is_end_stream() {
            self.active.take();
        }
        result
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.body.size_hint()
    }
}

/// How far a connection has come, which selects the limit on its silence.
enum ConnectionPhase {
    /// Waiting for the client preface.
    Handshake,
    /// The preface arrived and no stream has opened yet. A client calls right after connecting,
    /// so this stays out of the idle line for a moment: with more clients than slots, each new
    /// connection would otherwise lose its slot to the next client before its first call, and
    /// none would ever finish one.
    AwaitingFirstStream { since: Instant },
    /// No stream is open. The place in the idle line lives here, so leaving this phase gives it
    /// up, and passes on any wake it received, on every path.
    Idle { turn: IdleTurn },
    /// At least one stream is open.
    Streaming,
    /// GOAWAY went out with no stream open. HTTP/2 serves a stream the peer opened before reading
    /// it, so that stream keeps an open stream's limits instead of this phase's short grace.
    ClosingIdle,
    /// GOAWAY went out after a deadline, and the peer gets a bounded time to finish.
    Draining,
    /// GOAWAY went out because the server is stopping.
    Stopping,
}

impl ConnectionPhase {
    /// Resolves when an idle connection reaches the front of the idle line, and never in other
    /// phases.
    async fn idle_turn(&mut self) {
        match self {
            Self::Idle { turn } => turn.reached().await,
            Self::Handshake
            | Self::AwaitingFirstStream { .. }
            | Self::Streaming
            | Self::ClosingIdle
            | Self::Draining
            | Self::Stopping => std::future::pending().await,
        }
    }

    /// Whether GOAWAY went out after a deadline or for shutdown, so that stream activity no
    /// longer changes the phase or its deadline.
    fn is_draining(&self) -> bool {
        matches!(self, Self::Draining | Self::Stopping)
    }

    /// When the connection's silence ends after `activity`, in a phase that stream activity set.
    fn deadline_after(&self, activity: Activity, config: &Config, idle_grace: Duration) -> Instant {
        match (self, activity.streams) {
            (Self::ClosingIdle, 0) => Instant::now() + idle_grace,
            (_, 0) => config
                .keep_alive_timeout()
                .deadline_from(activity.last_frame),
            (_, _) => config
                .body_inactivity_timeout()
                .deadline_from(activity.last_frame),
        }
    }

    /// The open streams' silence deadline while it is still ahead, or `None` once it passed or
    /// where no open stream's silence bounds this phase. [`record_frame`] moves this deadline
    /// without waking the connection task, so a fired timer may find it moved.
    fn pending_silence(&self, activity: Activity, silence: TimeLimit) -> Option<Instant> {
        let bounded = matches!(
            self,
            Self::Idle { .. } | Self::Streaming | Self::ClosingIdle
        );
        let deadline = silence.deadline_from(activity.last_frame);
        (bounded && activity.streams > 0 && deadline > Instant::now()).then_some(deadline)
    }

    /// Moves to the phase that `streams`, the open stream count after some stream activity, puts
    /// the connection in.
    fn after_stream_activity(&mut self, streams: usize, slots: &Arc<SlotReclaim>) {
        match (&*self, streams) {
            (Self::ClosingIdle | Self::Draining | Self::Stopping, _) => {}
            // Activity with no stream left means one just ended, even when a whole stream ran
            // between two polls and this phase is already `Idle`, so this is a new idle period,
            // at the back of the line.
            (
                Self::Handshake
                | Self::AwaitingFirstStream { .. }
                | Self::Idle { .. }
                | Self::Streaming,
                0,
            ) => {
                *self = Self::Idle {
                    turn: slots.join_line(),
                };
            }
            (
                Self::Handshake
                | Self::AwaitingFirstStream { .. }
                | Self::Idle { .. }
                | Self::Streaming,
                _,
            ) => *self = Self::Streaming,
        }
    }
}

/// How long a stopping server lets open streams finish after GOAWAY. Half the outer drain budget
/// stays reserved for connection cleanup and joining. Neither part can be zero, because zero
/// disables a setting, so a connection always gets to see its GOAWAY before closing.
fn shutdown_grace(peer_wait: Duration, shutdown: TimeLimit) -> Duration {
    shutdown
        .duration()
        .map_or(peer_wait, |budget| peer_wait.min(budget / 2))
}

/// How a client should connect, for the diagnostics of a connection that failed or never sent
/// its preface: the listener's configured scheme decides what it accepts.
fn client_advice(scheme: GrpcScheme) -> &'static str {
    match scheme {
        GrpcScheme::Auto => {
            "connect an h2c gRPC client, or a TLS gRPC client that trusts the server's CA and offers ALPN h2, to grpc_listen, for example 127.0.0.1:4444"
        }
        GrpcScheme::H2c => {
            "connect a plaintext h2c gRPC client to grpc_listen, for example 127.0.0.1:4444, or set grpc_scheme=auto or tls for TLS clients"
        }
        GrpcScheme::Tls => {
            "connect a TLS gRPC client that trusts the server's CA and offers ALPN h2 to grpc_listen, or set grpc_scheme=auto or h2c for plaintext clients"
        }
    }
}

fn http2_builder(config: &Config) -> http2::Builder<SupervisedExecutor> {
    // Each stream runs in a task of its own; a panic in a handler is reported and ends only that
    // stream, which hyper resets.
    let mut builder = http2::Builder::new(SupervisedExecutor::new(STREAM_TASK));
    // When less than 64 KiB remains unsent, h2 may poll the next ReadObject frame. The tail
    // can retain the previous 256 KiB encoded allocation alongside the next 256 KiB read and
    // tonic's encoding scratch. That gives an estimated 768 KiB per stream, or 75 MiB for
    // 100 streams. HTTP and gRPC also share a process-wide pool of up to 8 MiB in spare
    // 256 KiB buffers.
    // HTTP/2 flow control limits unreleased input to 1 MiB per connection. Tonic releases
    // it into messages of up to 4 MiB per stream, so 100 such streams could reach 400 MiB.
    // Each stream holds its encoded response until the client takes it. List pages stay near
    // 2 MiB or hold one bucket, up to the response limit in `v2`. A lower max_grpc_streams
    // reduces the connection's total.
    builder
        .max_concurrent_streams(config.max_grpc_streams().get())
        .max_header_list_size(16 * 1024)
        .max_send_buf_size(64 * 1024)
        .timer(TokioTimer::new());
    // A zero interval would ping in a loop and a zero timeout would fail the first ping, so a
    // disabled wait turns pings off and leaves dead peers to TCP keep-alive.
    match config.header_read_timeout().duration() {
        Some(wait) => builder.keep_alive_interval(wait).keep_alive_timeout(wait),
        None => builder.keep_alive_interval(None::<Duration>),
    };
    builder
}

/// Counts a stream from its request until its response body ends, and records each of its frames
/// as progress.
fn track_stream<S, F>(
    active: &watch::Sender<Activity>,
    service: &S,
    request: hyper::Request<Incoming>,
) -> impl Future<Output = Result<hyper::Response<ResponseBody>, Infallible>> + use<S, F>
where
    S: Fn(hyper::Request<tonic::body::Body>) -> F,
    F: Future<Output = Result<hyper::Response<tonic::body::Body>, Infallible>>,
{
    active.send_modify(|activity| {
        activity.streams += 1;
        activity.last_frame = Instant::now();
    });
    let guard = StreamGuard(active.clone());
    let incoming = active.clone();
    let request = request.map(|body| {
        tonic::body::Body::new(body.map_frame(move |frame| {
            record_frame(&incoming);
            frame
        }))
    });
    let response = service(request);
    async move {
        let response = response.await?;
        guard.progress();
        Ok::<_, Infallible>(response.map(|body| ResponseBody {
            body,
            active: Some(guard),
        }))
    }
}

/// Serves `service` on one HTTP/2 connection whose preface deadline counts from `since`, which
/// the caller passes so that waiting for the first byte or a TLS handshake never extends it.
async fn serve_with_service<S, F>(
    stream: impl Transport,
    since: Instant,
    scheme: GrpcScheme,
    config: &Config,
    mut stopping: watch::Receiver<bool>,
    slots: &Arc<SlotReclaim>,
    service: S,
) where
    S: Fn(hyper::Request<tonic::body::Body>) -> F + Send + Sync + 'static,
    F: Future<Output = Result<hyper::Response<tonic::body::Body>, Infallible>> + Send + 'static,
{
    let (active, mut progress) = watch::channel(Activity {
        streams: 0,
        last_frame: Instant::now(),
    });
    let header_read = config.header_read_timeout();
    let reads = Arc::new(ReadActivity::default());
    let peer_wait = header_read.duration().unwrap_or(DRAIN_GRACE);
    let idle_grace = peer_wait.min(DRAIN_GRACE);
    let connection = http2_builder(config).serve_connection(
        TokioIo::new(CountingIo {
            inner: stream,
            reads: reads.clone(),
        }),
        service_fn(move |request: hyper::Request<Incoming>| {
            track_stream(&active, &service, request)
        }),
    );
    tokio::pin!(connection);
    // The handshake gets the header deadline. Once the client preface has arrived, a connection
    // without streams is idle and gets the keep-alive deadline. Only bytes read through
    // `CountingIo` count toward the preface, and under TLS those are decrypted bytes, so a
    // ClientHello never passes for one.
    let idle = tokio::time::sleep_until(header_read.deadline_from(since));
    tokio::pin!(idle);
    let mut phase = ConnectionPhase::Handshake;
    // rustfmt leaves `select!` input as written, so the arms keep their lines short by hand and
    // leave their diagnostics to the functions below.
    loop {
        tokio::select! {
            biased;
            result = &mut connection => {
                if let Err(error) = result {
                    log_connection_failure(&error, scheme);
                }
                break;
            }
            Ok(()) = stopping.changed() => {
                let grace = shutdown_grace(peer_wait, config.shutdown_timeout());
                let deadline = Instant::now() + grace;
                let deadline = match phase {
                    ConnectionPhase::ClosingIdle | ConnectionPhase::Draining => {
                        idle.deadline().min(deadline)
                    }
                    ConnectionPhase::Handshake
                    | ConnectionPhase::AwaitingFirstStream { .. }
                    | ConnectionPhase::Idle { .. }
                    | ConnectionPhase::Streaming
                    | ConnectionPhase::Stopping => {
                        connection.as_mut().graceful_shutdown();
                        deadline
                    }
                };
                phase = ConnectionPhase::Stopping;
                idle.as_mut().reset(deadline);
            }
            // Runs before the idle turn, so a stream the connection just accepted always leaves
            // the idle line first and never closes for a waiting client.
            Ok(()) = progress.changed(), if !phase.is_draining() => {
                let activity = *progress.borrow_and_update();
                phase.after_stream_activity(activity.streams, slots);
                idle.as_mut().reset(phase.deadline_after(activity, config, idle_grace));
            }
            _ = reads.arrived.notified(), if matches!(phase, ConnectionPhase::Handshake) => {
                if reads.total() >= HTTP2_PREFACE_BYTES {
                    let since = Instant::now();
                    phase = ConnectionPhase::AwaitingFirstStream { since };
                    let deadline = config.keep_alive_timeout().deadline_from(since);
                    idle.as_mut().reset(deadline.min(since + idle_grace));
                }
            }
            () = phase.idle_turn() => {
                if slots.take_request() {
                    log_idle_reclaimed();
                    connection.as_mut().graceful_shutdown();
                    phase = ConnectionPhase::ClosingIdle;
                    idle.as_mut().reset(Instant::now() + idle_grace);
                } else {
                    phase = ConnectionPhase::Idle { turn: slots.join_line() };
                }
            }
            _ = &mut idle => {
                let activity = *progress.borrow();
                let silence = config.body_inactivity_timeout();
                if let Some(deadline) = phase.pending_silence(activity, silence) {
                    idle.as_mut().reset(deadline);
                    continue;
                }
                let (next, wait) = match (&phase, activity.streams) {
                    (ConnectionPhase::AwaitingFirstStream { since }, _) => {
                        // Keep-alive may have run out first, and then this deadline fires at once.
                        idle.as_mut().reset(config.keep_alive_timeout().deadline_from(*since));
                        phase = ConnectionPhase::Idle { turn: slots.join_line() };
                        continue;
                    }
                    (ConnectionPhase::Draining | ConnectionPhase::Stopping, _)
                    | (ConnectionPhase::ClosingIdle, 0) => {
                        log_drain_timeout(&phase);
                        break;
                    }
                    (ConnectionPhase::Handshake, _) => {
                        log_handshake_timeout(scheme);
                        (ConnectionPhase::Draining, peer_wait)
                    }
                    (ConnectionPhase::Idle { .. } | ConnectionPhase::Streaming, 0) => {
                        log_idle_timeout();
                        (ConnectionPhase::ClosingIdle, idle_grace)
                    }
                    (
                        ConnectionPhase::Idle { .. }
                        | ConnectionPhase::Streaming
                        | ConnectionPhase::ClosingIdle,
                        _,
                    ) => {
                        log_stream_inactivity_timeout();
                        (ConnectionPhase::Draining, peer_wait)
                    }
                };
                connection.as_mut().graceful_shutdown();
                phase = next;
                idle.as_mut().reset(Instant::now() + wait);
            }
        }
    }
}

fn log_connection_failure(error: &hyper::Error, scheme: GrpcScheme) {
    let (event, message) = if error.is_timeout() {
        (
            Event::GrpcKeepaliveTimeout,
            "gRPC peer did not acknowledge an HTTP/2 keepalive ping; check the client connection or raise header_read_timeout_ms, for example 60000".to_owned(),
        )
    } else {
        (
            Event::GrpcConnectionFailed,
            format!("gRPC connection failed; {}", client_advice(scheme)),
        )
    };
    crate::diagnostics::emit(
        crate::diagnostics::LogLevel::Warn,
        event,
        serde_json::json!({"message":message,"cause":error.to_string()}),
    );
}

fn log_idle_reclaimed() {
    crate::diagnostics::emit_lazy(
        crate::diagnostics::LogLevel::Debug,
        Event::GrpcIdleReclaimed,
        || serde_json::json!({"message":"gRPC connection was the longest idle while a client waited for a slot; sending GOAWAY; the client reconnects for its next call, or raise max_connections, for example 4096"}),
    );
}

/// `phase` says whether the grace was the one a stopping server gives.
fn log_drain_timeout(phase: &ConnectionPhase) {
    crate::diagnostics::emit(
        crate::diagnostics::LogLevel::Warn,
        Event::GrpcDrainTimeout,
        serde_json::json!({"message":"gRPC GOAWAY grace expired with an incomplete handshake or unfinished stream; finish client streams or raise header_read_timeout_ms, for example 60000; for SIGTERM also raise shutdown_timeout_ms, for example 20000","shutdown":matches!(phase, ConnectionPhase::Stopping)}),
    );
}

fn log_handshake_timeout(scheme: GrpcScheme) {
    crate::diagnostics::emit(
        crate::diagnostics::LogLevel::Info,
        Event::GrpcHandshakeTimeout,
        serde_json::json!({"message":format!("gRPC client sent no HTTP/2 preface before header_read_timeout_ms; sending GOAWAY; {}, or raise header_read_timeout_ms, for example 60000", client_advice(scheme))}),
    );
}

fn log_idle_timeout() {
    crate::diagnostics::emit_lazy(
        crate::diagnostics::LogLevel::Debug,
        Event::GrpcIdleTimeout,
        || serde_json::json!({"message":"gRPC connection idle deadline exceeded; sending GOAWAY; reconnect or raise keep_alive_timeout_ms, for example 300000"}),
    );
}

fn log_stream_inactivity_timeout() {
    crate::diagnostics::emit(
        crate::diagnostics::LogLevel::Info,
        Event::GrpcStreamInactivityTimeout,
        serde_json::json!({"message":"gRPC stream remained open without request or response frames for body_inactivity_timeout_ms; sending GOAWAY; send periodically, close and reopen the stream, or raise the setting (0 disables it)"}),
    );
}

#[cfg(test)]
pub(crate) mod tests;
