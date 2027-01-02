//! Embedded `xidl-jsonrpc` IPC server hosting generated `StateApi` and `ControlApi` services
//! with RAII lifecycle management and release capability gating.

use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use draki_runtime::ChartOverride;
use tokio::sync::{Semaphore, oneshot};
use xidl_jsonrpc::{
    Error as RpcError, ErrorCode, Listener, PeerInfo, Server as RpcServer, Stream, TransportOptions,
};

use crate::export::ExportCancelToken;
use crate::hub::{
    ActiveServerGuard, CommandDispatchError, DevToolsHub, InspectError, ScreenshotRequestError,
};
use crate::protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsInputEvent, DevToolsSnapshot, DiagnosticsSnapshot,
    InspectNode, InspectSnapshot, LayoutAnomaly, LiveNodeBounds, LiveNodesSnapshot, LiveWindowInfo,
    LiveWindowsSnapshot, PerfSummary, RouterSnapshot, SourceLocation, StyleOverride, ThemeSnapshot,
};
use crate::recorder::RecorderStatusSnapshot;
use crate::registry::{DEVTOOLS_PROTOCOL_VERSION, InstanceDescriptor, InstanceLease};
use crate::rpc::{
    ActionLogEntryDto, ControlApi, ControlApiServer, DiagnosticsDto, ExportResult, HealthInfo,
    InspectNodeDto, InspectSnapshotDto, LayoutAnomalyDto, LiveNodeBoundsDto, LiveNodesSnapshotDto,
    LiveWindowInfoDto, LiveWindowsSnapshotDto, PerfSummaryDto, RecorderStatusDto,
    RouterSnapshotDto, ScreenshotResult, SnapshotDto, SourceLocationDto, StateApi, StateApiServer,
    StateApiWatchSnapshotsResult, StyleOverrideDto, SyncOptions, ThemeSnapshotDto,
};
use crate::security::{self, CapabilityMode};

#[cfg(feature = "client")]
pub use crate::OPENRPC_SPEC_JSON;

/// JSON-RPC error code when a requested window label is not registered.
pub const ERR_WINDOW_NOT_FOUND: i64 = -32001;
/// JSON-RPC error code when a screenshot capture backend cannot fulfill the request.
pub const ERR_SCREENSHOT_UNAVAILABLE: i64 = -32002;
/// JSON-RPC error code when exporting a recording/trace fails validation or I/O.
pub const ERR_EXPORT_FAILED: i64 = -32003;
/// JSON-RPC error code when strict `StateApi.inspect` fails due to a CodeMap path/parse error.
pub const ERR_CODEMAP_ERROR: i64 = -32004;
/// JSON-RPC error code when strict `StateApi.inspect` fails due to a CodeMap `build_id` mismatch.
pub const ERR_CODEMAP_MISMATCH: i64 = -32005;
/// JSON-RPC error code when a control command cannot be enqueued because the host queue is full.
pub const ERR_COMMAND_QUEUE_FULL: i64 = -32006;
/// JSON-RPC error code when a control command cannot be enqueued because the host queue is closed.
pub const ERR_COMMAND_QUEUE_CLOSED: i64 = -32007;

const DEFAULT_AWAIT_FRAME_TIMEOUT_MS: u64 = 2_000;
const MIN_AWAIT_FRAME_TIMEOUT_MS: u64 = 50;
const MAX_AWAIT_FRAME_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(2);
const SERVER_READ_TIMEOUT: Duration = Duration::from_secs(30);
const SERVER_WRITE_TIMEOUT: Duration = Duration::from_secs(15);
const SERVER_SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_millis(100);
const RUNTIME_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(100);
const SERVER_DROP_JOIN_TIMEOUT: Duration = Duration::from_millis(850);
const DEFAULT_WATCH_INSPECT_INTERVAL_MS: u32 = 250;
const MIN_WATCH_INSPECT_INTERVAL_MS: u32 = 50;
const MAX_WATCH_INSPECT_INTERVAL_MS: u32 = 10_000;
/// Default maximum JSON-RPC frame length (overridable via `DRAKI_DEVTOOLS_MAX_FRAME_MB`, `1..=64`).
pub const DEFAULT_DEVTOOLS_MAX_FRAME_LEN: usize = 16 * 1024 * 1024;
/// Default maximum JSON-RPC frame length recommended for external clients (such as `draki-cli`).
pub const DEFAULT_CLIENT_MAX_FRAME_LEN: usize = DEFAULT_DEVTOOLS_MAX_FRAME_LEN;
const MAX_FRAME_MB_LIMIT: usize = 64;
/// Maximum UTF-8 byte length accepted for `InsertText`/`KeyDown.text`/`TypeInto` payloads.
pub const MAX_INPUT_TEXT_BYTES: usize = 64 * 1024;
const MAX_CONCURRENT_CONNECTIONS: usize = 64;
const MAX_CONCURRENT_SCREENSHOTS: usize = 4;
/// Headroom reserved for JSON envelope/metadata when trimming `StateApi.trace` frames.
const TRACE_FRAME_HEADROOM: usize = 1024 * 1024;
const REDACTED_STATE: &str = "[redacted in release read_only mode]";
const REDACTED_VALUE: &str = "[redacted]";

/// Resolves the JSON-RPC max frame length from `DRAKI_DEVTOOLS_MAX_FRAME_MB` (clamped `1..=64`).
pub(crate) fn resolve_max_frame_len(get: impl Fn(&str) -> Option<String>) -> usize {
    get("DRAKI_DEVTOOLS_MAX_FRAME_MB")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|mb| mb.clamp(1, MAX_FRAME_MB_LIMIT) * 1024 * 1024)
        .unwrap_or(DEFAULT_DEVTOOLS_MAX_FRAME_LEN)
}

/// Local JSON-RPC 2.0 DevTools server over IPC (Unix domain socket / Windows named pipe).
///
/// Dropping the server cancels the accept loop, closes active snapshot streams, drains in-flight
/// sessions, removes any bound Unix socket file, and joins the dedicated runtime thread.
pub struct DevToolsServer {
    endpoint: String,
    mode: CapabilityMode,
    hub: Arc<DevToolsHub>,
    _active_guard: ActiveServerGuard,
    instance_lease: Option<InstanceLease>,
    export_cancel: ExportCancelToken,
    closable_listener: ClosableListener,
    shutdown_tx: Option<oneshot::Sender<()>>,
    stopped_rx: flume::Receiver<()>,
    worker_thread: Option<JoinHandle<()>>,
}

impl DevToolsServer {
    /// Starts a JSON-RPC server on `endpoint` with full [`CapabilityMode::Control`] access.
    pub fn start(endpoint: impl Into<String>, hub: Arc<DevToolsHub>) -> io::Result<Self> {
        Self::start_with_mode(endpoint, hub, CapabilityMode::Control)
    }

    /// Starts a JSON-RPC server on `endpoint` with the specified [`CapabilityMode`].
    pub fn start_with_mode(
        endpoint: impl Into<String>,
        hub: Arc<DevToolsHub>,
        mode: CapabilityMode,
    ) -> io::Result<Self> {
        let requested_endpoint = endpoint.into();
        let (ready_tx, ready_rx) = flume::bounded::<io::Result<(String, ClosableListener)>>(1);
        let (stopped_tx, stopped_rx) = flume::bounded::<()>(1);
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let export_cancel = hub.export_coordinator().child_cancel_token();

        let thread_hub = Arc::clone(&hub);
        let thread_export_cancel = export_cancel.clone();
        let worker_thread = thread::Builder::new()
            .name("draki-devtools-rpc".to_string())
            .spawn(move || {
                run_rpc_runtime(
                    requested_endpoint,
                    thread_hub,
                    mode,
                    thread_export_cancel,
                    ready_tx,
                    shutdown_rx,
                    stopped_tx,
                );
            })?;

        match ready_rx.recv() {
            Ok(Ok((bound_endpoint, closable_listener))) => {
                let active_guard = hub.register_active_server();
                let instance_lease = Self::publish_instance(&hub, &bound_endpoint, mode);
                Ok(Self {
                    endpoint: bound_endpoint,
                    mode,
                    hub,
                    _active_guard: active_guard,
                    instance_lease,
                    export_cancel,
                    closable_listener,
                    shutdown_tx: Some(shutdown_tx),
                    stopped_rx,
                    worker_thread: Some(worker_thread),
                })
            }
            Ok(Err(err)) => {
                join_worker_with_log(worker_thread, "startup failure");
                Err(err)
            }
            Err(_) => {
                join_worker_with_log(worker_thread, "premature runtime exit");
                Err(io::Error::other(
                    "draki-devtools rpc runtime thread terminated before bind completed",
                ))
            }
        }
    }

    /// Returns the bound transport endpoint URI (e.g. `ipc:///...` or `tcp://127.0.0.1:...`).
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Returns the active [`CapabilityMode`] exposed by this server.
    pub fn mode(&self) -> CapabilityMode {
        self.mode
    }

    /// Returns the shared [`DevToolsHub`] backing this server.
    pub fn hub(&self) -> &Arc<DevToolsHub> {
        &self.hub
    }

    /// Returns the discovery descriptor published for this server (only `ipc://` endpoints).
    pub fn instance_descriptor(&self) -> Option<&InstanceDescriptor> {
        self.instance_lease.as_ref().map(InstanceLease::descriptor)
    }

    /// Returns the registry file backing this server's discovery lease, if published.
    pub fn instance_registry_path(&self) -> Option<&Path> {
        self.instance_lease.as_ref().map(InstanceLease::path)
    }

    /// Deterministically drains and shuts down the RPC server without cancelling already-running
    /// exports initiated through this server.
    pub fn close(mut self) {
        self.shutdown_inner(false);
    }

    /// Asynchronously drains and shuts down the RPC server without blocking the caller's Tokio
    /// runtime thread.
    pub async fn close_async(mut self) {
        self.shutdown_inner_async(false).await;
    }

    pub(crate) fn shutdown_inner(&mut self, cancel_exports: bool) {
        self.closable_listener.close();
        self.unpublish_lease();
        if cancel_exports {
            self.export_cancel.cancel();
        }
        self.hub.close_subscribers();
        self.hub.wake_frame_waiters();
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.worker_thread.take() {
            if self
                .stopped_rx
                .recv_timeout(SERVER_DROP_JOIN_TIMEOUT)
                .is_ok()
            {
                join_worker_with_log(handle, &self.endpoint);
            } else {
                eprintln!(
                    "[draki-devtools] warning: RPC worker thread on {} did not exit within {:?}; detaching without blocking UI thread",
                    self.endpoint, SERVER_DROP_JOIN_TIMEOUT
                );
            }
        }
    }

    pub(crate) async fn shutdown_inner_async(&mut self, cancel_exports: bool) {
        self.closable_listener.close();
        self.unpublish_lease();
        if cancel_exports {
            self.export_cancel.cancel();
        }
        self.hub.close_subscribers();
        self.hub.wake_frame_waiters();
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.worker_thread.take() {
            if tokio::time::timeout(SERVER_DROP_JOIN_TIMEOUT, self.stopped_rx.recv_async())
                .await
                .is_ok()
            {
                join_worker_with_log(handle, &self.endpoint);
            } else {
                eprintln!(
                    "[draki-devtools] warning: RPC worker thread on {} did not exit within {:?}; detaching",
                    self.endpoint, SERVER_DROP_JOIN_TIMEOUT
                );
            }
        }
    }

    fn unpublish_lease(&mut self) {
        if let Some(lease) = self.instance_lease.take()
            && let Err(err) = lease.release()
        {
            eprintln!(
                "[draki-devtools] warning: failed to release instance discovery lease for {}: {err}",
                self.endpoint
            );
        }
    }

    /// Publishes a discovery registry entry for `ipc://` servers; failures are logged and non-fatal.
    fn publish_instance(
        hub: &DevToolsHub,
        endpoint: &str,
        mode: CapabilityMode,
    ) -> Option<InstanceLease> {
        if !endpoint.to_ascii_lowercase().starts_with("ipc://") {
            return None;
        }
        let descriptor = InstanceDescriptor::for_current_process(
            hub.engine(),
            hub.app_title(),
            endpoint,
            mode.as_str(),
            hub.build_id(),
        );
        let registry_dir = crate::registry::default_registry_dir();
        match InstanceLease::acquire(&registry_dir, descriptor) {
            Ok(lease) => Some(lease),
            Err(err) => {
                eprintln!(
                    "[draki-devtools] warning: failed to publish instance discovery lease in {}: {err}",
                    registry_dir.display()
                );
                None
            }
        }
    }
}

impl Drop for DevToolsServer {
    fn drop(&mut self) {
        self.shutdown_inner(true);
    }
}

fn join_worker_with_log(handle: JoinHandle<()>, context: &str) {
    if handle.join().is_err() {
        eprintln!("[draki-devtools] warning: RPC runtime thread panicked ({context})");
    }
}

fn run_rpc_runtime(
    requested_endpoint: String,
    hub: Arc<DevToolsHub>,
    mode: CapabilityMode,
    export_cancel: ExportCancelToken,
    ready_tx: flume::Sender<io::Result<(String, ClosableListener)>>,
    shutdown_rx: oneshot::Receiver<()>,
    stopped_tx: flume::Sender<()>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            let _ = stopped_tx.try_send(());
            return;
        }
    };

    runtime.block_on(async move {
        let endpoint_slot: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
        let max_frame_len = resolve_max_frame_len(|key| std::env::var(key).ok());
        let (raw_listener, bound_endpoint) = match TransportOptions::new()
            .with_max_frame_len(max_frame_len)
            .bind(&requested_endpoint)
            .await
        {
            Ok(bound) => bound.into_parts(),
            Err(err) => {
                let _ = ready_tx.send(Err(err));
                return;
            }
        };
        let _ = endpoint_slot.set(bound_endpoint.clone());
        let closable_listener = ClosableListener::new(raw_listener, bound_endpoint.clone());
        let shutdown_listener = closable_listener.clone();

        let state_service = StateService {
            hub: Arc::clone(&hub),
            endpoint: Arc::clone(&endpoint_slot),
            fallback_endpoint: bound_endpoint.clone(),
            mode,
            max_frame_len,
            screenshot_permits: Arc::new(Semaphore::new(MAX_CONCURRENT_SCREENSHOTS)),
            export_cancel: export_cancel.clone(),
        };

        let mut builder = RpcServer::builder()
            .with_listener(closable_listener.clone())
            .with_max_connections(MAX_CONCURRENT_CONNECTIONS)
            .with_max_frame_len(max_frame_len)
            .with_read_timeout(SERVER_READ_TIMEOUT)
            .with_write_timeout(SERVER_WRITE_TIMEOUT)
            .with_shutdown_grace_period(SERVER_SHUTDOWN_GRACE_PERIOD)
            .with_accept_filter(allow_peer)
            .with_service(StateApiServer::new(state_service));

        if mode == CapabilityMode::Control {
            builder = builder.with_service(ControlApiServer::new(ControlService {
                hub: Arc::clone(&hub),
                export_cancel,
            }));
        }

        let server = match builder.build().await {
            Ok(srv) => srv,
            Err(err) => {
                closable_listener.close();
                drain_cancelled_transport_io().await;
                let _ = ready_tx.send(Err(rpc_error_to_io(err)));
                return;
            }
        };

        let endpoint_for_log = bound_endpoint.clone();
        if ready_tx
            .send(Ok((bound_endpoint, closable_listener.clone())))
            .is_err()
        {
            drop(server);
            closable_listener.close();
            drain_cancelled_transport_io().await;
            return;
        }

        if let Err(err) = server
            .serve_with_shutdown(async move {
                let _ = shutdown_rx.await;
                shutdown_listener.close();
            })
            .await
        {
            eprintln!(
                "[draki-devtools] warning: JSON-RPC transport on {endpoint_for_log} terminated with error: {err}"
            );
        }
        closable_listener.close();
        drain_cancelled_transport_io().await;
    });

    // Never allow wedged `spawn_blocking` tasks to block Tokio runtime Drop indefinitely.
    runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
    let _ = stopped_tx.try_send(());
}

type AcceptOutput = io::Result<(Box<dyn Stream + Unpin + Send + 'static>, PeerInfo)>;
type BoxAcceptFuture = Pin<Box<dyn Future<Output = AcceptOutput> + Send>>;

struct ClosableListenerState {
    listener: Option<Arc<dyn Listener>>,
    in_flight: Option<(u64, BoxAcceptFuture)>,
    accept_waker: Option<Waker>,
    next_generation: u64,
}

/// Listener wrapper that releases BOTH the underlying OS transport handle and any in-flight
/// `Listener::accept` future synchronously on `close()`, so kernel-level accepts (`UnixListener`,
/// `NamedPipeServer`, `TcpListener`) stop immediately on the caller thread before session drain.
#[derive(Clone)]
struct ClosableListener {
    state: Arc<Mutex<ClosableListenerState>>,
    endpoint: String,
}

impl ClosableListener {
    fn new(listener: Box<dyn Listener>, endpoint: String) -> Self {
        let listener: Arc<dyn Listener> = Arc::from(listener);
        Self {
            state: Arc::new(Mutex::new(ClosableListenerState {
                listener: Some(listener),
                in_flight: None,
                accept_waker: None,
                next_generation: 1,
            })),
            endpoint,
        }
    }

    fn close(&self) {
        let (in_flight, listener, waker) = {
            let mut state = crate::sync::lock_or_recover(&self.state);
            (
                state.in_flight.take(),
                state.listener.take(),
                state.accept_waker.take(),
            )
        };
        drop(in_flight);
        drop(listener);
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

struct ClosableAcceptFuture<'a> {
    closable: &'a ClosableListener,
    generation: Option<u64>,
}

impl Future for ClosableAcceptFuture<'_> {
    type Output = AcceptOutput;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut stale_in_flight = None;
        let (poll_res, completed_in_flight) = {
            let mut state = crate::sync::lock_or_recover(&self.closable.state);
            let Some(listener_ref) = state.listener.as_ref() else {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "devtools listener closed",
                )));
            };

            let need_new = match (self.generation, state.in_flight.as_ref()) {
                (Some(generation), Some((active_gen, _))) => generation != *active_gen,
                _ => true,
            };
            if need_new {
                let listener = Arc::clone(listener_ref);
                let generation = state.next_generation;
                state.next_generation = state.next_generation.wrapping_add(1);
                self.generation = Some(generation);
                stale_in_flight = state
                    .in_flight
                    .replace((generation, Box::pin(async move { listener.accept().await })));
            }

            let poll_out = match state.in_flight.as_mut() {
                Some((_, fut)) => fut.as_mut().poll(cx),
                None => Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "devtools listener closed",
                ))),
            };

            match poll_out {
                Poll::Ready(res) => {
                    let completed = state.in_flight.take();
                    state.accept_waker = None;
                    self.generation = None;
                    (Poll::Ready(res), completed)
                }
                Poll::Pending => {
                    match state.accept_waker.as_mut() {
                        Some(existing) if existing.will_wake(cx.waker()) => {}
                        Some(existing) => existing.clone_from(cx.waker()),
                        None => state.accept_waker = Some(cx.waker().clone()),
                    }
                    (Poll::Pending, None)
                }
            }
        };
        drop(stale_in_flight);
        drop(completed_in_flight);
        poll_res
    }
}

impl Drop for ClosableAcceptFuture<'_> {
    fn drop(&mut self) {
        let Some(generation) = self.generation.take() else {
            return;
        };
        let cancelled = {
            let mut state = crate::sync::lock_or_recover(&self.closable.state);
            if state
                .in_flight
                .as_ref()
                .is_some_and(|(active_gen, _)| *active_gen == generation)
            {
                state.accept_waker = None;
                state.in_flight.take()
            } else {
                None
            }
        };
        drop(cancelled);
    }
}

#[async_trait::async_trait]
impl Listener for ClosableListener {
    async fn accept(&self) -> AcceptOutput {
        ClosableAcceptFuture {
            closable: self,
            generation: None,
        }
        .await
    }

    fn endpoint(&self) -> Option<String> {
        Some(self.endpoint.clone())
    }
}

/// Drives the Tokio I/O reactor after dropping transport listeners and aborted session streams so
/// cancelled overlapped IOCP operations (`CancelIoEx` on Windows named pipes) dequeue their
/// completion packets and run `CloseHandle` before `runtime.block_on` exits — even when a wedged
/// `spawn_blocking` task keeps the runtime's `mio` selector handle alive past `shutdown_timeout`.
async fn drain_cancelled_transport_io() {
    #[cfg(windows)]
    {
        for _ in 0..3 {
            tokio::task::yield_now().await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    #[cfg(not(windows))]
    {
        tokio::task::yield_now().await;
    }
}

fn allow_peer(peer: &PeerInfo) -> bool {
    match peer {
        #[cfg(unix)]
        PeerInfo::Unix { uid, .. } => *uid == security::current_uid(),
        #[cfg(not(unix))]
        PeerInfo::Unix { .. } => false,
        PeerInfo::WindowsPipe { .. } | PeerInfo::Inproc => true,
        PeerInfo::Tcp(addr) => addr.ip().is_loopback(),
        PeerInfo::Other => false,
    }
}

fn inspect_error_to_rpc(err: InspectError) -> RpcError {
    match err {
        InspectError::WindowNotFound(msg) => domain_rpc_error(ERR_WINDOW_NOT_FOUND, msg),
        InspectError::CodeMapError(msg) => domain_rpc_error(ERR_CODEMAP_ERROR, msg),
        InspectError::CodeMapMismatch(msg) => domain_rpc_error(ERR_CODEMAP_MISMATCH, msg),
    }
}

fn clamp_watch_inspect_interval(min_interval_ms: Option<u32>) -> Duration {
    let ms = min_interval_ms
        .unwrap_or(DEFAULT_WATCH_INSPECT_INTERVAL_MS)
        .clamp(MIN_WATCH_INSPECT_INTERVAL_MS, MAX_WATCH_INSPECT_INTERVAL_MS);
    Duration::from_millis(u64::from(ms))
}

fn is_anomalous_dto(node: &InspectNodeDto) -> bool {
    let a = &node.anomalies;
    a.clipped || a.zero_size || a.overflow_x > 0.0 || a.overflow_y > 0.0
}

fn prepare_watch_inspect_dto(snap: InspectSnapshot, anomalies_only: bool) -> InspectSnapshotDto {
    let mut dto = inspect_to_dto(snap);
    if anomalies_only {
        dto.nodes.retain(is_anomalous_dto);
    }
    dto
}

struct WatchInspectCursor {
    anomalies_only: bool,
    frame_seq: u64,
    anomaly_count: u32,
    codemap_status: String,
    last_sent_at: tokio::time::Instant,
}

impl WatchInspectCursor {
    fn from_initial(dto: &InspectSnapshotDto, anomalies_only: bool) -> Self {
        Self {
            anomalies_only,
            frame_seq: dto.frame_seq,
            anomaly_count: dto.anomaly_count,
            codemap_status: dto.codemap_status.clone(),
            last_sent_at: tokio::time::Instant::now(),
        }
    }

    fn should_emit(&self, dto: &InspectSnapshotDto) -> bool {
        let frame_or_anomalies_changed =
            dto.frame_seq != self.frame_seq || dto.anomaly_count != self.anomaly_count;
        if self.anomalies_only && dto.nodes.is_empty() && !frame_or_anomalies_changed {
            return false;
        }
        frame_or_anomalies_changed || dto.codemap_status != self.codemap_status
    }

    fn record_emitted(&mut self, dto: &InspectSnapshotDto) {
        self.frame_seq = dto.frame_seq;
        self.anomaly_count = dto.anomaly_count;
        self.codemap_status = dto.codemap_status.clone();
        self.last_sent_at = tokio::time::Instant::now();
    }
}

/// Waits until `deadline` elapses, coalescing incoming notifications and returning `false`
/// immediately if `notify_rx` disconnects (for example on server shutdown).
async fn wait_until_deadline_or_close(
    deadline: tokio::time::Instant,
    notify_rx: &flume::Receiver<()>,
) -> bool {
    if tokio::time::Instant::now() >= deadline {
        return true;
    }
    loop {
        let sleep = tokio::time::sleep_until(deadline);
        tokio::pin!(sleep);
        tokio::select! {
            biased;
            _ = &mut sleep => return true,
            res = notify_rx.recv_async() => {
                if res.is_err() {
                    return false;
                }
            }
        }
    }
}

fn rpc_error_to_io(err: RpcError) -> io::Error {
    match err {
        RpcError::Io(io_err) => io_err,
        other => io::Error::other(other.to_string()),
    }
}

fn domain_rpc_error(code: i64, message: impl Into<String>) -> RpcError {
    RpcError::Rpc {
        code: ErrorCode::from(code),
        message: message.into(),
        data: None,
    }
}

fn internal_rpc_error(message: impl Into<String>) -> RpcError {
    RpcError::Rpc {
        code: ErrorCode::InternalError,
        message: message.into(),
        data: None,
    }
}

fn command_dispatch_error_to_rpc(err: CommandDispatchError) -> RpcError {
    match err {
        CommandDispatchError::QueueFull { capacity } => RpcError::Rpc {
            code: ErrorCode::from(ERR_COMMAND_QUEUE_FULL),
            message: err.to_string(),
            data: Some(serde_json::json!({
                "reason": "queue_full",
                "capacity": capacity,
            })),
        },
        CommandDispatchError::QueueClosed => RpcError::Rpc {
            code: ErrorCode::from(ERR_COMMAND_QUEUE_CLOSED),
            message: err.to_string(),
            data: Some(serde_json::json!({
                "reason": "queue_closed",
            })),
        },
    }
}

struct SubscriptionGuard {
    hub: Arc<DevToolsHub>,
    sub_id: u64,
}

impl Drop for SubscriptionGuard {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.sub_id);
    }
}

struct StateService {
    hub: Arc<DevToolsHub>,
    endpoint: Arc<std::sync::OnceLock<String>>,
    fallback_endpoint: String,
    mode: CapabilityMode,
    max_frame_len: usize,
    screenshot_permits: Arc<Semaphore>,
    export_cancel: ExportCancelToken,
}

impl StateService {
    fn snapshot_dto(&self) -> SnapshotDto {
        let _consumer = self.hub.register_state_debug_consumer();
        let mut dto = snapshot_to_dto(self.hub.snapshot());
        if self.hub.redact_sensitive() {
            redact_snapshot_dto(&mut dto);
        }
        dto
    }
}

#[async_trait::async_trait]
impl StateApi for StateService {
    async fn health<'a>(&'a self) -> Result<HealthInfo, RpcError> {
        let endpoint = self
            .endpoint
            .get()
            .cloned()
            .unwrap_or_else(|| self.fallback_endpoint.clone());
        let mut capabilities = vec![
            "inspect".to_string(),
            "diagnostics".to_string(),
            "screenshot".to_string(),
            "watch_snapshots".to_string(),
            "watch_inspect".to_string(),
        ];
        if self.mode == CapabilityMode::Control {
            capabilities.extend([
                "control".to_string(),
                "recorder".to_string(),
                "export".to_string(),
            ]);
        }
        if self.hub.codemap().is_some() {
            capabilities.push("codemap".to_string());
        }
        Ok(HealthInfo {
            ok: true,
            engine: self.hub.engine(),
            endpoint,
            mode: self.mode.as_str().to_string(),
            build_id: self.hub.build_id(),
            build_id_hex: self.hub.build_id_hex(),
            codemap_status: self.hub.codemap_status().as_str().to_string(),
            pid: std::process::id(),
            app_title: self.hub.app_title(),
            protocol_version: DEVTOOLS_PROTOCOL_VERSION.to_string(),
            uptime_ms: self.hub.uptime_ms(),
            window_count: self.hub.window_count(),
            capabilities,
        })
    }

    async fn snapshot<'a>(&'a self) -> Result<SnapshotDto, RpcError> {
        Ok(self.snapshot_dto())
    }

    async fn nodes<'a>(
        &'a self,
        window_label: Option<String>,
    ) -> Result<LiveNodesSnapshotDto, RpcError> {
        Ok(nodes_to_dto(
            self.hub.live_nodes_for(window_label.as_deref()),
        ))
    }

    async fn inspect<'a>(
        &'a self,
        window_label: Option<String>,
        strict: Option<bool>,
    ) -> Result<InspectSnapshotDto, RpcError> {
        let snap = self
            .hub
            .inspect(window_label.as_deref(), strict.unwrap_or(false))
            .map_err(inspect_error_to_rpc)?;
        Ok(inspect_to_dto(snap))
    }

    async fn windows<'a>(&'a self) -> Result<LiveWindowsSnapshotDto, RpcError> {
        let _consumer = self.hub.register_state_debug_consumer();
        let mut dto = windows_to_dto(self.hub.live_windows());
        if self.hub.redact_sensitive() {
            redact_windows_dto(&mut dto);
        }
        Ok(dto)
    }

    async fn screenshot<'a>(
        &'a self,
        window_label: Option<String>,
        output_path: Option<String>,
        inline_base64: Option<bool>,
    ) -> Result<ScreenshotResult, RpcError> {
        let clean_output = output_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if clean_output.is_some() && self.mode == CapabilityMode::ReadOnly {
            return Err(domain_rpc_error(
                ERR_EXPORT_FAILED,
                "screenshot file export requires control mode",
            ));
        }

        let _permit = tokio::time::timeout(
            DEFAULT_SCREENSHOT_TIMEOUT,
            Arc::clone(&self.screenshot_permits).acquire_owned(),
        )
        .await
        .map_err(|_| {
            domain_rpc_error(
                ERR_SCREENSHOT_UNAVAILABLE,
                "too many concurrent screenshot requests",
            )
        })?
        .map_err(|_| internal_rpc_error("screenshot limiter closed"))?;

        let png_bytes = self
            .hub
            .request_screenshot_async(window_label.as_deref(), DEFAULT_SCREENSHOT_TIMEOUT)
            .await
            .map_err(|err| match err {
                ScreenshotRequestError::WindowNotFound(msg) => {
                    domain_rpc_error(ERR_WINDOW_NOT_FOUND, msg)
                }
                ScreenshotRequestError::Unavailable(msg) => {
                    domain_rpc_error(ERR_SCREENSHOT_UNAVAILABLE, msg)
                }
            })?;

        let (width, height) = parse_png_dimensions(&png_bytes).unwrap_or((0, 0));
        let byte_len = png_bytes.len() as u64;

        let saved_path = if let Some(raw_path) = clean_output {
            let saved = self
                .hub
                .export_screenshot_bytes_async(
                    raw_path,
                    png_bytes.clone(),
                    DEFAULT_SCREENSHOT_TIMEOUT,
                    Some(self.export_cancel.child()),
                )
                .await
                .map_err(|msg| domain_rpc_error(ERR_EXPORT_FAILED, msg))?;
            Some(saved.display().to_string())
        } else {
            None
        };

        let emit_base64 = inline_base64.unwrap_or(saved_path.is_none());
        let png_base64 = emit_base64.then(|| BASE64_STANDARD.encode(&png_bytes));

        Ok(ScreenshotResult {
            path: saved_path,
            width,
            height,
            byte_len,
            png_base64,
        })
    }

    async fn diagnostics<'a>(&'a self) -> Result<DiagnosticsDto, RpcError> {
        Ok(diagnostics_to_dto(self.hub.diagnostics_snapshot()))
    }

    async fn trace<'a>(&'a self) -> Result<serde_json::Value, RpcError> {
        let hub = Arc::clone(&self.hub);
        let redact = self.hub.redact_sensitive();
        let frame_budget = self
            .max_frame_len
            .saturating_sub(TRACE_FRAME_HEADROOM)
            .max(self.max_frame_len / 2);
        let bundle = tokio::task::spawn_blocking(move || {
            let mut bundle = hub.export_trace_bundle();
            bundle.truncate_frames_to_budget(frame_budget);
            if redact {
                redact_trace_bundle(&mut bundle);
            }
            bundle
        })
        .await
        .map_err(|err| internal_rpc_error(format!("trace export task failed: {err}")))?;
        serde_json::to_value(bundle).map_err(RpcError::Json)
    }

    async fn watch_snapshots<'a>(
        &'a self,
    ) -> Result<xidl_jsonrpc::stream::BoxStream<'a, StateApiWatchSnapshotsResult>, RpcError> {
        let hub = Arc::clone(&self.hub);
        let (sub_id, notify_rx) = hub.subscribe();
        let state_consumer = hub.register_state_debug_consumer();
        let stream = xidl_jsonrpc::async_stream::try_stream! {
            let _state_consumer = state_consumer;
            let _guard = SubscriptionGuard {
                hub: Arc::clone(&hub),
                sub_id,
            };
            let make_dto = || {
                let mut dto = snapshot_to_dto(hub.snapshot());
                if hub.redact_sensitive() {
                    redact_snapshot_dto(&mut dto);
                }
                dto
            };
            yield StateApiWatchSnapshotsResult {
                snapshot: make_dto(),
            };
            while notify_rx.recv_async().await.is_ok() {
                yield StateApiWatchSnapshotsResult {
                    snapshot: make_dto(),
                };
            }
        };
        Ok(xidl_jsonrpc::stream::boxed(stream))
    }

    async fn watch_inspect<'a>(
        &'a self,
        window_label: Option<String>,
        anomalies_only: Option<bool>,
        min_interval_ms: Option<u32>,
    ) -> Result<xidl_jsonrpc::stream::BoxStream<'a, InspectSnapshotDto>, RpcError> {
        // Validate explicit window_label before allocating a subscriber slot.
        let _ = self
            .hub
            .inspect(window_label.as_deref(), false)
            .map_err(inspect_error_to_rpc)?;

        let hub = Arc::clone(&self.hub);
        let anomalies_only = anomalies_only.unwrap_or(false);
        let min_interval = clamp_watch_inspect_interval(min_interval_ms);
        let (sub_id, notify_rx) = hub.subscribe();

        let stream = xidl_jsonrpc::async_stream::try_stream! {
            let _guard = SubscriptionGuard {
                hub: Arc::clone(&hub),
                sub_id,
            };
            let mut last_hub_frame_seq = hub.frame_seq();
            let initial_snap = hub
                .inspect(window_label.as_deref(), false)
                .map_err(inspect_error_to_rpc)?;
            let initial_dto = prepare_watch_inspect_dto(initial_snap, anomalies_only);
            let mut cursor = WatchInspectCursor::from_initial(&initial_dto, anomalies_only);
            yield initial_dto;

            let frame_notify = hub.frame_notify();
            loop {
                if notify_rx.is_disconnected() {
                    break;
                }
                let notified = frame_notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();

                if hub.frame_seq() == last_hub_frame_seq {
                    tokio::select! {
                        biased;
                        res = notify_rx.recv_async() => {
                            if res.is_err() {
                                break;
                            }
                        }
                        _ = &mut notified => {
                            if notify_rx.is_disconnected() {
                                break;
                            }
                        }
                    }
                }

                if !wait_until_deadline_or_close(cursor.last_sent_at + min_interval, &notify_rx).await {
                    break;
                }

                while notify_rx.try_recv().is_ok() {}
                if notify_rx.is_disconnected() {
                    break;
                }
                last_hub_frame_seq = hub.frame_seq();

                let next_snap = match hub.inspect(window_label.as_deref(), false) {
                    Ok(snap) => snap,
                    Err(InspectError::WindowNotFound(_)) => break,
                    Err(err) => Err(inspect_error_to_rpc(err))?,
                };
                let next_dto = prepare_watch_inspect_dto(next_snap, anomalies_only);
                if !cursor.should_emit(&next_dto) {
                    continue;
                }
                cursor.record_emitted(&next_dto);
                yield next_dto;
            }
        };
        Ok(xidl_jsonrpc::stream::boxed(stream))
    }
}

struct ControlService {
    hub: Arc<DevToolsHub>,
    export_cancel: ExportCancelToken,
}

fn check_input_text_len(field: &str, text: &str) -> Result<(), RpcError> {
    if text.len() > MAX_INPUT_TEXT_BYTES {
        return Err(RpcError::invalid_params(format!(
            "{field} is {} bytes; maximum is {MAX_INPUT_TEXT_BYTES} bytes",
            text.len()
        )));
    }
    Ok(())
}

impl ControlService {
    async fn apply(
        &self,
        cmd: DevToolsCommand,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        let await_frame = sync.as_ref().and_then(|s| s.await_frame).unwrap_or(false);
        let timeout_ms = sync
            .as_ref()
            .and_then(|s| s.timeout_ms)
            .unwrap_or(DEFAULT_AWAIT_FRAME_TIMEOUT_MS)
            .clamp(MIN_AWAIT_FRAME_TIMEOUT_MS, MAX_AWAIT_FRAME_TIMEOUT_MS);

        let (cmd_id, seq_before) = self
            .hub
            .dispatch_command_tracked(cmd)
            .map_err(command_dispatch_error_to_rpc)?;
        if await_frame {
            let _ = self
                .hub
                .wait_for_command_frame_async(cmd_id, seq_before, Duration::from_millis(timeout_ms))
                .await;
        }
        Ok(snapshot_to_dto(self.hub.snapshot()))
    }
}

#[async_trait::async_trait]
impl ControlApi for ControlService {
    async fn router_push<'a>(
        &'a self,
        url: String,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::RouterPush { url }, sync).await
    }

    async fn router_replace<'a>(
        &'a self,
        url: String,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::RouterReplace { url }, sync)
            .await
    }

    async fn router_back<'a>(&'a self, sync: Option<SyncOptions>) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::RouterBack, sync).await
    }

    async fn router_forward<'a>(
        &'a self,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::RouterForward, sync).await
    }

    async fn router_jump<'a>(
        &'a self,
        index: u64,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        let idx = usize::try_from(index)
            .map_err(|_| RpcError::invalid_params("router index exceeds usize"))?;
        self.apply(DevToolsCommand::RouterJump { index: idx }, sync)
            .await
    }

    async fn theme_set<'a>(
        &'a self,
        mode: String,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::ThemeSet { mode }, sync).await
    }

    async fn set_style_override<'a>(
        &'a self,
        node_id: String,
        patch: StyleOverrideDto,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(
            DevToolsCommand::SetStyleOverride {
                node_id,
                patch: style_override_from_dto(patch),
            },
            sync,
        )
        .await
    }

    async fn clear_style_override<'a>(
        &'a self,
        node_id: Option<String>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::ClearStyleOverride { node_id }, sync)
            .await
    }

    async fn select_element<'a>(
        &'a self,
        node_id: Option<String>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::SelectElement { node_id }, sync)
            .await
    }

    async fn hover_element<'a>(
        &'a self,
        node_id: Option<String>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::HoverElement { node_id }, sync)
            .await
    }

    async fn toggle_layout_explain<'a>(
        &'a self,
        enabled: bool,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::ToggleLayoutExplain { enabled }, sync)
            .await
    }

    async fn clear_logs<'a>(&'a self, sync: Option<SyncOptions>) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::ClearLogs, sync).await
    }

    async fn anim_set_paused<'a>(
        &'a self,
        paused: bool,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::AnimSetPaused { paused }, sync)
            .await
    }

    async fn anim_set_time_scale<'a>(
        &'a self,
        scale: f64,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(
            DevToolsCommand::AnimSetTimeScale {
                scale: scale as f32,
            },
            sync,
        )
        .await
    }

    async fn anim_set_scrub<'a>(
        &'a self,
        secs: Option<f64>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(
            DevToolsCommand::AnimSetScrub {
                secs: secs.map(|v| v as f32),
            },
            sync,
        )
        .await
    }

    async fn anim_replay<'a>(&'a self, sync: Option<SyncOptions>) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::AnimReplay, sync).await
    }

    async fn anim_reset<'a>(&'a self, sync: Option<SyncOptions>) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::AnimReset, sync).await
    }

    async fn chart_set_override<'a>(
        &'a self,
        chart_id: String,
        patch: serde_json::Value,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        let parsed: ChartOverride = serde_json::from_value(patch)
            .map_err(|err| RpcError::invalid_params(format!("invalid chart override: {err}")))?;
        self.apply(
            DevToolsCommand::ChartSetOverride {
                chart_id,
                patch: parsed,
            },
            sync,
        )
        .await
    }

    async fn chart_clear_override<'a>(
        &'a self,
        chart_id: Option<String>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::ChartClearOverride { chart_id }, sync)
            .await
    }

    async fn record_start<'a>(
        &'a self,
        fps: Option<u32>,
        show_overlay: Option<bool>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::RecordStart { fps, show_overlay }, sync)
            .await
    }

    async fn record_stop<'a>(&'a self, sync: Option<SyncOptions>) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::RecordStop, sync).await
    }

    async fn record_clear<'a>(
        &'a self,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::RecordClear, sync).await
    }

    async fn record_toggle_overlay<'a>(
        &'a self,
        enabled: bool,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::RecordToggleOverlay { enabled }, sync)
            .await
    }

    async fn record_export<'a>(
        &'a self,
        format: String,
        path: Option<String>,
        draw_cursor: Option<bool>,
    ) -> Result<ExportResult, RpcError> {
        let draw = draw_cursor.unwrap_or(true);
        let saved = self
            .hub
            .export_recording_async(
                format,
                path.map(std::path::PathBuf::from),
                draw,
                Some(self.export_cancel.child()),
            )
            .await
            .map_err(|msg| domain_rpc_error(ERR_EXPORT_FAILED, msg))?;

        Ok(ExportResult {
            ok: true,
            path: saved.display().to_string(),
        })
    }

    async fn inject_input<'a>(
        &'a self,
        event: serde_json::Value,
        window_label: Option<String>,
        test_id: Option<String>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        let parsed: DevToolsInputEvent = serde_json::from_value(event)
            .map_err(|err| RpcError::invalid_params(format!("invalid input event: {err}")))?;
        match &parsed {
            DevToolsInputEvent::InsertText { text } => {
                check_input_text_len("InsertText.text", text)?
            }
            DevToolsInputEvent::KeyDown {
                text: Some(text), ..
            } => check_input_text_len("KeyDown.text", text)?,
            _ => {}
        }
        self.apply(
            DevToolsCommand::InjectInput {
                event: parsed,
                window_label,
                test_id,
            },
            sync,
        )
        .await
    }

    async fn focus_window<'a>(
        &'a self,
        label: String,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::FocusWindow { label }, sync)
            .await
    }

    async fn close_window<'a>(
        &'a self,
        label: String,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::CloseWindow { label }, sync)
            .await
    }

    async fn focus_input<'a>(
        &'a self,
        id: String,
        window_label: Option<String>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(DevToolsCommand::FocusInput { id, window_label }, sync)
            .await
    }

    async fn click_node<'a>(
        &'a self,
        test_id: String,
        button: Option<String>,
        window_label: Option<String>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        self.apply(
            DevToolsCommand::ClickNode {
                test_id,
                button,
                window_label,
            },
            sync,
        )
        .await
    }

    async fn type_into<'a>(
        &'a self,
        test_id: String,
        text: String,
        clear: Option<bool>,
        window_label: Option<String>,
        sync: Option<SyncOptions>,
    ) -> Result<SnapshotDto, RpcError> {
        check_input_text_len("TypeInto.text", &text)?;
        self.apply(
            DevToolsCommand::TypeInto {
                test_id,
                text,
                clear,
                window_label,
            },
            sync,
        )
        .await
    }
}

fn parse_png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if png.len() < 24 || &png[..8] != PNG_SIG || &png[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let height = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    Some((width, height))
}

fn style_override_from_dto(dto: StyleOverrideDto) -> StyleOverride {
    StyleOverride {
        bg: dto.bg,
        color: dto.color,
        border_color: dto.border_color,
        border_width: dto.border_width.map(|v| v as f32),
        padding: dto.padding.map(|v| v as f32),
        radius: dto.radius.map(|v| v as f32),
        opacity: dto.opacity.map(|v| v as f32),
        hidden: dto.hidden,
    }
}

fn style_override_to_dto(ov: StyleOverride) -> StyleOverrideDto {
    StyleOverrideDto {
        bg: ov.bg,
        color: ov.color,
        border_color: ov.border_color,
        border_width: ov.border_width.map(f64::from),
        padding: ov.padding.map(f64::from),
        radius: ov.radius.map(f64::from),
        opacity: ov.opacity.map(f64::from),
        hidden: ov.hidden,
    }
}

fn router_to_dto(r: RouterSnapshot) -> RouterSnapshotDto {
    RouterSnapshotDto {
        current_url: r.current_url,
        pathname: r.pathname,
        query: r.query,
        hash: r.hash,
        matched_route: r.matched_route,
        history: r.history,
        cursor: r.cursor as u64,
        can_go_back: r.can_go_back,
        can_go_forward: r.can_go_forward,
        active_layouts: r.active_layouts,
        active_slots: r.active_slots,
    }
}

fn theme_to_dto(t: ThemeSnapshot) -> ThemeSnapshotDto {
    ThemeSnapshotDto {
        mode: t.mode,
        preference: t.preference,
    }
}

fn action_to_dto(a: ActionLogEntry) -> ActionLogEntryDto {
    ActionLogEntryDto {
        seq: a.seq,
        timestamp_ms: a.timestamp_ms,
        kind: a.kind,
        label: a.label,
        duration_us: a.duration_us,
        route_before: a.route_before,
        route_after: a.route_after,
    }
}

fn perf_to_dto(p: PerfSummary) -> PerfSummaryDto {
    PerfSummaryDto {
        total_actions: p.total_actions,
        avg_us: p.avg_us,
        p95_us: p.p95_us,
        max_us: p.max_us,
        recent_us: p.recent_us,
    }
}

fn recorder_to_dto(r: RecorderStatusSnapshot) -> RecorderStatusDto {
    RecorderStatusDto {
        recording: r.recording,
        overlay_enabled: r.overlay_enabled,
        fps: r.fps,
        started_at_ms: r.started_at_ms,
        duration_ms: r.duration_ms,
        frame_count: r.frame_count as u64,
        event_count: r.event_count as u64,
        click_count: r.click_count,
        last_export_path: r.last_export_path,
        last_export_error: r.last_export_error,
        ffmpeg_available: r.ffmpeg_available,
    }
}

fn snapshot_to_dto(snap: DevToolsSnapshot) -> SnapshotDto {
    let style_overrides: BTreeMap<String, StyleOverrideDto> = snap
        .style_overrides
        .into_iter()
        .map(|(k, v)| (k, style_override_to_dto(v)))
        .collect();
    SnapshotDto {
        engine: snap.engine,
        app_title: snap.app_title,
        build_id: snap.build_id,
        build_id_hex: snap.build_id_hex,
        codemap_status: snap.codemap_status,
        manifest: snap.manifest,
        router: router_to_dto(snap.router),
        theme: theme_to_dto(snap.theme),
        page_state_debug: snap.page_state_debug,
        layouts_state_debug: snap.layouts_state_debug,
        slots_state_debug: snap.slots_state_debug,
        actions: snap.actions.into_iter().map(action_to_dto).collect(),
        perf: perf_to_dto(snap.perf),
        style_overrides,
        selected_node: snap.selected_node,
        hovered_node: snap.hovered_node,
        layout_explain: snap.layout_explain,
        anim_debug: serde_json::to_value(snap.anim_debug).unwrap_or(serde_json::Value::Null),
        live_charts: serde_json::to_value(snap.live_charts).unwrap_or(serde_json::Value::Null),
        chart_overrides: serde_json::to_value(snap.chart_overrides)
            .unwrap_or(serde_json::Value::Null),
        recorder: recorder_to_dto(snap.recorder),
    }
}

fn node_to_dto(n: LiveNodeBounds) -> LiveNodeBoundsDto {
    LiveNodeBoundsDto {
        uid: n.uid,
        loop_key: n.loop_key,
        parent_idx: n.parent_idx,
        node_id: n.node_id,
        test_id: n.test_id,
        tag: n.tag,
        text: n.text,
        window_label: n.window_label,
        x: f64::from(n.x),
        y: f64::from(n.y),
        width: f64::from(n.width),
        height: f64::from(n.height),
        clip_children: n.clip_children,
    }
}

fn nodes_to_dto(n: LiveNodesSnapshot) -> LiveNodesSnapshotDto {
    LiveNodesSnapshotDto {
        build_id: n.build_id,
        build_id_hex: n.build_id_hex,
        frame_seq: n.frame_seq,
        viewport_width: f64::from(n.viewport_width),
        viewport_height: f64::from(n.viewport_height),
        nodes: n.nodes.into_iter().map(node_to_dto).collect(),
    }
}

fn source_to_dto(s: SourceLocation) -> SourceLocationDto {
    SourceLocationDto {
        file: s.file,
        line: s.line,
        col: s.col,
    }
}

fn anomaly_to_dto(a: LayoutAnomaly) -> LayoutAnomalyDto {
    LayoutAnomalyDto {
        clipped: a.clipped,
        overflow_x: f64::from(a.overflow_x),
        overflow_y: f64::from(a.overflow_y),
        zero_size: a.zero_size,
    }
}

fn inspect_node_to_dto(n: InspectNode) -> InspectNodeDto {
    InspectNodeDto {
        index: n.index,
        parent_idx: n.parent_idx,
        children: n.children,
        depth: n.depth,
        uid: n.uid,
        loop_key: n.loop_key,
        node_id: n.node_id,
        test_id: n.test_id,
        scope: n.scope,
        tag: n.tag,
        text: n.text,
        window_label: n.window_label,
        x: f64::from(n.x),
        y: f64::from(n.y),
        width: f64::from(n.width),
        height: f64::from(n.height),
        clip_children: n.clip_children,
        source: n.source.map(source_to_dto),
        component_stack: n.component_stack,
        class_name: n.class_name,
        props: n.props,
        anomalies: anomaly_to_dto(n.anomalies),
    }
}

fn inspect_to_dto(s: InspectSnapshot) -> InspectSnapshotDto {
    InspectSnapshotDto {
        engine: s.engine,
        build_id: s.build_id,
        build_id_hex: s.build_id_hex,
        frame_seq: s.frame_seq,
        viewport_width: f64::from(s.viewport_width),
        viewport_height: f64::from(s.viewport_height),
        symbolized: s.symbolized,
        codemap_status: s.codemap_status,
        codemap_error: s.codemap_error,
        anomaly_count: s.anomaly_count,
        nodes: s.nodes.into_iter().map(inspect_node_to_dto).collect(),
    }
}

fn window_to_dto(w: LiveWindowInfo) -> LiveWindowInfoDto {
    LiveWindowInfoDto {
        label: w.label,
        title: w.title,
        route: w.route,
        visible: w.visible,
        focused: w.focused,
        viewport_width: f64::from(w.viewport_width),
        viewport_height: f64::from(w.viewport_height),
        frame_seq: w.frame_seq,
        page_state_debug: w.page_state_debug,
    }
}

fn redact_url(url: &str) -> String {
    let (before_hash, hash) = match url.split_once('#') {
        Some((prefix, frag)) => (prefix, Some(frag)),
        None => (url, None),
    };
    let (path, query) = match before_hash.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (before_hash, None),
    };
    let mut out = String::with_capacity(url.len());
    out.push_str(path);
    if let Some(q) = query {
        out.push('?');
        for (idx, pair) in q.split('&').enumerate() {
            if idx > 0 {
                out.push('&');
            }
            if pair.is_empty() {
                continue;
            }
            match pair.split_once('=') {
                Some((key, _)) => {
                    out.push_str(key);
                    out.push('=');
                    out.push_str(REDACTED_VALUE);
                }
                None => out.push_str(pair),
            }
        }
    }
    if let Some(frag) = hash {
        out.push('#');
        if !frag.is_empty() {
            out.push_str(REDACTED_VALUE);
        }
    }
    out
}

fn redact_snapshot_dto(dto: &mut SnapshotDto) {
    if !dto.page_state_debug.is_empty() {
        dto.page_state_debug = REDACTED_STATE.to_string();
    }
    if !dto.layouts_state_debug.is_empty() {
        dto.layouts_state_debug = REDACTED_STATE.to_string();
    }
    if !dto.slots_state_debug.is_empty() {
        dto.slots_state_debug = REDACTED_STATE.to_string();
    }
    for val in dto.router.query.values_mut() {
        *val = REDACTED_VALUE.to_string();
    }
    if let Some(ref mut hash) = dto.router.hash
        && !hash.is_empty()
    {
        *hash = REDACTED_VALUE.to_string();
    }
    dto.router.current_url = redact_url(&dto.router.current_url);
    for entry in &mut dto.router.history {
        *entry = redact_url(entry);
    }
    for action in &mut dto.actions {
        action.route_before = redact_url(&action.route_before);
        action.route_after = redact_url(&action.route_after);
    }
}

fn redact_windows_dto(dto: &mut LiveWindowsSnapshotDto) {
    for win in &mut dto.windows {
        if !win.page_state_debug.is_empty() {
            win.page_state_debug = REDACTED_STATE.to_string();
        }
        win.route = redact_url(&win.route);
    }
}

fn redact_trace_bundle(bundle: &mut crate::recorder::DrakiTraceBundle) {
    bundle.redact_key_input();
    for ev in &mut bundle.events {
        ev.route = redact_url(&ev.route);
    }
    for frame in &mut bundle.frames {
        frame.route = redact_url(&frame.route);
    }
    for action in &mut bundle.actions {
        action.route_before = redact_url(&action.route_before);
        action.route_after = redact_url(&action.route_after);
    }
}

fn diagnostics_to_dto(d: DiagnosticsSnapshot) -> DiagnosticsDto {
    DiagnosticsDto {
        uptime_ms: d.uptime_ms,
        frame_count: d.frame_count,
        fps: d.fps,
        avg_frame_ms: d.avg_frame_ms,
        p95_frame_ms: d.p95_frame_ms,
        max_frame_ms: d.max_frame_ms,
        slow_frame_count: d.slow_frame_count,
        jank_threshold_ms: d.jank_threshold_ms,
        total_live_nodes: u32::try_from(d.total_live_nodes).unwrap_or(u32::MAX),
        window_count: d.window_count,
        active_subscribers: d.active_subscribers,
        pending_commands: u32::try_from(d.pending_commands).unwrap_or(u32::MAX),
        recorder_bytes: d.recorder_bytes,
    }
}

/// Converts a wire [`DiagnosticsDto`] returned by `StateApi.diagnostics` back into
/// [`DiagnosticsSnapshot`].
pub fn diagnostics_from_dto(dto: &DiagnosticsDto) -> DiagnosticsSnapshot {
    DiagnosticsSnapshot {
        uptime_ms: dto.uptime_ms,
        frame_count: dto.frame_count,
        fps: dto.fps,
        avg_frame_ms: dto.avg_frame_ms,
        p95_frame_ms: dto.p95_frame_ms,
        max_frame_ms: dto.max_frame_ms,
        slow_frame_count: dto.slow_frame_count,
        jank_threshold_ms: dto.jank_threshold_ms,
        total_live_nodes: u64::from(dto.total_live_nodes),
        window_count: dto.window_count,
        active_subscribers: dto.active_subscribers,
        pending_commands: u64::from(dto.pending_commands),
        recorder_bytes: dto.recorder_bytes,
    }
}

fn source_from_dto(dto: &SourceLocationDto) -> SourceLocation {
    SourceLocation {
        file: dto.file.clone(),
        line: dto.line,
        col: dto.col,
    }
}

fn anomaly_from_dto(dto: &LayoutAnomalyDto) -> LayoutAnomaly {
    LayoutAnomaly {
        clipped: dto.clipped,
        overflow_x: dto.overflow_x as f32,
        overflow_y: dto.overflow_y as f32,
        zero_size: dto.zero_size,
    }
}

fn inspect_node_from_dto(dto: &InspectNodeDto) -> InspectNode {
    InspectNode {
        index: dto.index,
        parent_idx: dto.parent_idx,
        children: dto.children.clone(),
        depth: dto.depth,
        uid: dto.uid,
        loop_key: dto.loop_key.clone(),
        node_id: dto.node_id.clone(),
        test_id: dto.test_id.clone(),
        scope: dto.scope.clone(),
        tag: dto.tag.clone(),
        text: dto.text.clone(),
        window_label: dto.window_label.clone(),
        x: dto.x as f32,
        y: dto.y as f32,
        width: dto.width as f32,
        height: dto.height as f32,
        clip_children: dto.clip_children,
        source: dto.source.as_ref().map(source_from_dto),
        component_stack: dto.component_stack.clone(),
        class_name: dto.class_name.clone(),
        props: dto.props.clone(),
        anomalies: anomaly_from_dto(&dto.anomalies),
    }
}

/// Converts a wire [`InspectSnapshotDto`] returned by `StateApi.inspect` or
/// `StateApi.watch_inspect` back into [`InspectSnapshot`].
pub fn inspect_from_dto(dto: &InspectSnapshotDto) -> InspectSnapshot {
    InspectSnapshot {
        engine: dto.engine.clone(),
        build_id: dto.build_id,
        build_id_hex: dto.build_id_hex.clone(),
        frame_seq: dto.frame_seq,
        viewport_width: dto.viewport_width as f32,
        viewport_height: dto.viewport_height as f32,
        symbolized: dto.symbolized,
        codemap_status: dto.codemap_status.clone(),
        codemap_error: dto.codemap_error.clone(),
        anomaly_count: dto.anomaly_count,
        nodes: dto.nodes.iter().map(inspect_node_from_dto).collect(),
    }
}

/// Converts a wire [`LiveNodeBoundsDto`] back into [`LiveNodeBounds`].
pub fn live_node_from_dto(dto: &LiveNodeBoundsDto) -> LiveNodeBounds {
    LiveNodeBounds {
        uid: dto.uid,
        loop_key: dto.loop_key.clone(),
        parent_idx: dto.parent_idx,
        node_id: dto.node_id.clone(),
        test_id: dto.test_id.clone(),
        tag: dto.tag.clone(),
        text: dto.text.clone(),
        window_label: dto.window_label.clone(),
        x: dto.x as f32,
        y: dto.y as f32,
        width: dto.width as f32,
        height: dto.height as f32,
        clip_children: dto.clip_children,
    }
}

/// Converts a wire [`LiveNodesSnapshotDto`] returned by `StateApi.nodes` into
/// [`LiveNodesSnapshot`] so external tools (such as `draki-cli`) can pass RPC responses directly
/// to [`crate::CodeMap::symbolize_live_nodes`].
pub fn live_nodes_from_dto(dto: &LiveNodesSnapshotDto) -> LiveNodesSnapshot {
    LiveNodesSnapshot {
        build_id: dto.build_id,
        build_id_hex: dto.build_id_hex.clone(),
        frame_seq: dto.frame_seq,
        viewport_width: dto.viewport_width as f32,
        viewport_height: dto.viewport_height as f32,
        nodes: dto.nodes.iter().map(live_node_from_dto).collect(),
    }
}

fn windows_to_dto(w: LiveWindowsSnapshot) -> LiveWindowsSnapshotDto {
    LiveWindowsSnapshotDto {
        focused_window: w.focused_window,
        windows: w.windows.into_iter().map(window_to_dto).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compositor::encode_rgba_to_png;
    use crate::rpc::{ControlApiClient, StateApiClient};
    use crate::test_support::{RuntimeDebugGuard, TempDirGuard};

    struct TestEndpointGuard {
        uri: String,
        #[cfg(unix)]
        sock_path: std::path::PathBuf,
    }

    impl TestEndpointGuard {
        fn new(tag: &str) -> Self {
            let uri = security::default_ipc_endpoint(&format!("test-{tag}"));
            #[cfg(unix)]
            let sock_path =
                std::path::PathBuf::from(uri.strip_prefix("ipc://").expect("unix ipc uri"));
            Self {
                uri,
                #[cfg(unix)]
                sock_path,
            }
        }

        fn as_str(&self) -> &str {
            &self.uri
        }
    }

    impl Drop for TestEndpointGuard {
        fn drop(&mut self) {
            #[cfg(unix)]
            let _ = std::fs::remove_file(&self.sock_path);
        }
    }

    #[test]
    fn ipc_server_roundtrips_state_control_screenshots_and_release_read_only_mode() {
        let _guard = RuntimeDebugGuard::lock();
        let export_dir = TempDirGuard::new("rpc-server");
        let hub = DevToolsHub::new("gpui", "RPC Test", r#"{"version":1}"#)
            .with_allowed_export_dir(export_dir.path());
        hub.begin_frame_nodes(800.0, 600.0);
        hub.record_node_bounds(LiveNodeBounds {
            uid: 1,
            loop_key: None,
            parent_idx: None,
            node_id: "page:Home#0".into(),
            test_id: Some("hero".into()),
            tag: Some("Column".into()),
            text: Some("Hello".into()),
            window_label: "main".into(),
            x: 10.0,
            y: 20.0,
            width: 200.0,
            height: 40.0,
            clip_children: false,
        });
        hub.commit_frame_nodes();
        hub.begin_frame_nodes_for("no-shot", 100.0, 100.0);
        hub.commit_frame_nodes_for("no-shot");
        let sample_png = encode_rgba_to_png(16, 12, &vec![0x44u8; 16 * 12 * 4]).expect("png");
        hub.set_window_screenshot_png("main", sample_png.clone());

        let ep_ctrl = TestEndpointGuard::new("ctrl");
        let server = DevToolsServer::start_with_mode(
            ep_ctrl.as_str(),
            Arc::clone(&hub),
            CapabilityMode::Control,
        )
        .expect("start control rpc server");
        let bound = server.endpoint().to_string();
        assert_eq!(bound, ep_ctrl.as_str());

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test tokio rt");
        let idle_clients = rt.block_on(async {
            let state_client = StateApiClient::builder()
                .with_endpoint(&bound)
                .build()
                .await
                .expect("connect state client");
            let health = state_client.health().await.expect("health");
            assert!(health.ok);
            assert_eq!(health.engine, "gpui");
            assert_eq!(health.mode, "control");

            let nodes = state_client.nodes(None).await.expect("nodes");
            assert_eq!(nodes.frame_seq, 2);
            assert_eq!(nodes.nodes[0].test_id.as_deref(), Some("hero"));

            let shot = state_client
                .screenshot(Some("main".into()), Some("cap.png".into()), Some(false))
                .await
                .expect("file screenshot");
            assert_eq!((shot.width, shot.height), (16, 12));
            assert!(shot.png_base64.is_none());
            let saved_path = shot.path.expect("saved screenshot path");
            assert!(Path::new(&saved_path).starts_with(export_dir.path()));
            assert_eq!(
                std::fs::read(&saved_path).expect("read saved png"),
                sample_png
            );

            // Unknown window returns ERR_WINDOW_NOT_FOUND (-32001).
            match state_client
                .screenshot(Some("missing-win".into()), None, Some(true))
                .await
                .expect_err("unknown window must return ERR_WINDOW_NOT_FOUND")
            {
                RpcError::Rpc { code, .. } => assert_eq!(code.code(), ERR_WINDOW_NOT_FOUND),
                other => panic!("expected RPC error, got {other:?}"),
            }

            // Registered window without captured frame returns ERR_SCREENSHOT_UNAVAILABLE (-32002).
            match state_client
                .screenshot(Some("no-shot".into()), None, Some(true))
                .await
                .expect_err("window without screenshot must return ERR_SCREENSHOT_UNAVAILABLE")
            {
                RpcError::Rpc { code, .. } => assert_eq!(code.code(), ERR_SCREENSHOT_UNAVAILABLE),
                other => panic!("expected RPC error, got {other:?}"),
            }

            // Path traversal on output_path returns ERR_EXPORT_FAILED (-32003).
            match state_client
                .screenshot(
                    Some("main".into()),
                    Some("../escape.png".into()),
                    Some(false),
                )
                .await
                .expect_err("traversal output_path must return ERR_EXPORT_FAILED")
            {
                RpcError::Rpc { code, .. } => assert_eq!(code.code(), ERR_EXPORT_FAILED),
                other => panic!("expected RPC error, got {other:?}"),
            }

            let control_client = ControlApiClient::builder()
                .with_endpoint(&bound)
                .build()
                .await
                .expect("connect control client");
            let updated = control_client
                .theme_set("light".into(), None)
                .await
                .expect("theme_set");
            assert_eq!(updated.theme.mode, "light");

            // Invalid chart override payload returns InvalidParams (-32602).
            match control_client
                .chart_set_override("c1".into(), serde_json::json!("bad"), None)
                .await
                .expect_err("invalid chart override must return InvalidParams")
            {
                RpcError::Rpc { code, .. } => {
                    assert_eq!(code.code(), ErrorCode::InvalidParams.code())
                }
                other => panic!("expected InvalidParams RPC error, got {other:?}"),
            }

            // SyncOptions.await_frame waits deterministically for a post-command frame commit.
            let (sub_id, notify_rx) = hub.subscribe();
            let poller = hub.register_live_poller();
            let hub_for_frame = Arc::clone(&hub);
            let frame_driver = tokio::spawn(async move {
                let _ = notify_rx.recv_async().await;
                let _ = hub_for_frame.drain_commands();
                hub_for_frame.update_state("after-sync-frame".into(), String::new(), String::new());
                hub_for_frame.begin_frame_nodes(800.0, 600.0);
                hub_for_frame.commit_frame_nodes();
                drop(poller);
                hub_for_frame.unsubscribe(sub_id);
            });
            let synced = control_client
                .theme_set(
                    "dark".into(),
                    Some(SyncOptions {
                        await_frame: Some(true),
                        timeout_ms: Some(1_000),
                    }),
                )
                .await
                .expect("await_frame theme_set");
            frame_driver.await.expect("frame driver join");
            assert_eq!(synced.page_state_debug, "after-sync-frame");

            let export = control_client
                .record_export(
                    "trace".into(),
                    Some("out.draki-trace.json".into()),
                    Some(true),
                )
                .await
                .expect("record_export");
            assert!(export.ok);
            let export_path = Path::new(&export.path);
            assert!(
                export_path.starts_with(export_dir.path()),
                "export escaped allowed_export_dir: {}",
                export_path.display()
            );
            let loaded =
                crate::DrakiTraceBundle::load_from_path(export_path).expect("valid trace json");
            assert_eq!(loaded.engine, "gpui");
            assert_eq!(loaded.app_title, "RPC Test");

            (state_client, control_client)
        });
        // Hold live client handles open across `drop(server)` to genuinely exercise bounded drain.
        drop(server);
        drop(idle_clients);

        let reconnect_err = rt
            .block_on(xidl_jsonrpc::connect(&bound))
            .err()
            .expect("closed server endpoint must reject new connections");
        assert!(
            matches!(
                reconnect_err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ),
            "unexpected reconnect error after server drop: {reconnect_err:?}"
        );
        #[cfg(unix)]
        assert!(
            !Path::new(bound.strip_prefix("ipc://").expect("ipc uri")).exists(),
            "Unix socket file must be unlinked on DevToolsServer::drop"
        );

        // ReadOnly mode serves StateApi but rejects ControlApi with -32601 Method not found.
        let ep_ro = TestEndpointGuard::new("ro");
        let ro_server = DevToolsServer::start_with_mode(
            ep_ro.as_str(),
            Arc::clone(&hub),
            CapabilityMode::ReadOnly,
        )
        .expect("start readonly rpc server");
        let ro_bound = ro_server.endpoint().to_string();
        rt.block_on(async {
            let state_client = StateApiClient::builder()
                .with_endpoint(&ro_bound)
                .build()
                .await
                .expect("connect ro state client");
            let health = state_client.health().await.expect("ro health");
            assert_eq!(health.mode, "read_only");

            let control_client = ControlApiClient::builder()
                .with_endpoint(&ro_bound)
                .build()
                .await
                .expect("connect ro control client");
            match control_client
                .theme_set("dark".into(), None)
                .await
                .expect_err("readonly server must reject ControlApi.theme_set")
            {
                RpcError::Rpc { code, .. } => {
                    assert_eq!(code.code(), ErrorCode::MethodNotFound.code())
                }
                other => panic!("expected MethodNotFound RPC error, got {other:?}"),
            }
            match control_client
                .record_export(
                    "trace".into(),
                    Some("ro-blocked.draki-trace.json".into()),
                    Some(false),
                )
                .await
                .expect_err("readonly server must reject ControlApi.record_export")
            {
                RpcError::Rpc { code, .. } => {
                    assert_eq!(code.code(), ErrorCode::MethodNotFound.code())
                }
                other => panic!("expected MethodNotFound RPC error, got {other:?}"),
            }
            assert!(
                !export_dir
                    .path()
                    .join("ro-blocked.draki-trace.json")
                    .exists()
            );
        });
        drop(ro_server);
    }

    #[test]
    fn watch_snapshots_streams_initial_and_live_updates() {
        let _guard = RuntimeDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Stream Test", r#"{"version":1}"#);
        let ep = TestEndpointGuard::new("stream");
        let server = DevToolsServer::start_with_mode(
            ep.as_str(),
            Arc::clone(&hub),
            CapabilityMode::ReadOnly,
        )
        .expect("start streaming rpc server");
        let bound = server.endpoint().to_string();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test tokio rt");
        rt.block_on(async {
            let state_client = StateApiClient::builder()
                .with_endpoint(&bound)
                .build()
                .await
                .expect("connect stream state client");
            let mut stream = state_client
                .watch_snapshots()
                .await
                .expect("open watch_snapshots stream");

            let first = tokio::time::timeout(Duration::from_secs(2), stream.read())
                .await
                .expect("initial snapshot frame timeout")
                .expect("stream yielded none")
                .expect("initial snapshot frame ok");
            assert_eq!(first.snapshot.engine, "iced");
            assert_eq!(first.snapshot.theme.mode, "dark");

            hub.apply_command(DevToolsCommand::ThemeSet {
                mode: "light".into(),
            });

            let second = tokio::time::timeout(Duration::from_secs(2), stream.read())
                .await
                .expect("updated snapshot frame timeout")
                .expect("stream yielded none on update")
                .expect("updated snapshot frame ok");
            assert_eq!(second.snapshot.theme.mode, "light");

            // Dropping the server must close subscriber channels and drain active streams promptly.
            let drop_started = std::time::Instant::now();
            drop(server);
            let closed = tokio::time::timeout(Duration::from_secs(2), stream.read())
                .await
                .expect("stream close timeout after server drop");
            assert!(
                closed.is_none(),
                "expected watch_snapshots stream to terminate on server drop, got {closed:?}"
            );
            assert!(
                drop_started.elapsed() < Duration::from_secs(2),
                "server shutdown with active stream took too long: {:?}",
                drop_started.elapsed()
            );
        });
    }

    #[test]
    fn ipc_inspect_supports_unsymbolized_symbolized_mismatch_degradation_and_strict_errors() {
        let dir = TempDirGuard::new("rpc-inspect");
        let build_id: u64 = 0x1122_3344_5566_7788;
        let hub = DevToolsHub::with_build_id("gpui", "Inspect RPC", build_id);
        assert!(!hub.is_active(), "fresh hub starts dormant");

        // Record a 2-level hierarchy using panic-safe FrameNodeGuard scopes.
        hub.begin_frame_nodes_for("main", 320.0, 200.0);
        {
            let _parent_guard = hub.push_node_bounds(LiveNodeBounds {
                uid: 1,
                loop_key: None,
                parent_idx: None,
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 200.0,
                clip_children: true,
            });
            let _child_guard = hub.push_node_bounds(LiveNodeBounds {
                uid: 2,
                loop_key: Some("0".into()),
                parent_idx: None,
                node_id: String::new(),
                test_id: Some("wide-btn".into()),
                tag: None,
                text: Some("Wide".into()),
                window_label: "main".into(),
                x: 10.0,
                y: 10.0,
                width: 140.0,
                height: 30.0,
                clip_children: false,
            });
        }
        hub.commit_frame_nodes_for("main");

        let ep = TestEndpointGuard::new("inspect");
        let server = DevToolsServer::start_with_mode(
            ep.as_str(),
            Arc::clone(&hub),
            CapabilityMode::ReadOnly,
        )
        .expect("start read_only rpc server");
        assert!(hub.is_active(), "running server activates hub");

        let matching_path = dir.path().join("app.draki-codemap.json");
        let matching_json = serde_json::json!({
            "version": 1,
            "buildId": "1122334455667788",
            "engine": "gpui",
            "routes": [],
            "nodes": [
                {
                    "uid": 1,
                    "id": "page:Home#0",
                    "scope": "page:Home",
                    "tag": "Container",
                    "componentStack": ["HomePage"],
                    "source": { "file": "app/page.tsx", "line": 4, "col": 5 },
                    "clipChildren": true,
                    "props": { "clip": "true" },
                    "hasDark": false,
                    "hasHover": false,
                    "dataAttrs": []
                },
                {
                    "uid": 2,
                    "id": "page:Home#1",
                    "parentUid": 1,
                    "testId": "wide-btn",
                    "scope": "page:Home",
                    "tag": "Button",
                    "componentStack": ["HomePage", "ActionBtn"],
                    "source": { "file": "app/page.tsx", "line": 5, "col": 7 },
                    "className": "w-36",
                    "clipChildren": false,
                    "props": { "on_press": "action:Run" },
                    "hasDark": false,
                    "hasHover": true,
                    "dataAttrs": []
                }
            ]
        })
        .to_string();
        std::fs::write(&matching_path, &matching_json).expect("write matching codemap");

        let mismatch_path = dir.path().join("stale.draki-codemap.json");
        std::fs::write(
            &mismatch_path,
            matching_json.replace("1122334455667788", "9988776655443322"),
        )
        .expect("write mismatched codemap");

        let bound = server.endpoint().to_string();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("inspect test rt");
        rt.block_on(async {
            let client = StateApiClient::builder()
                .with_endpoint(&bound)
                .build()
                .await
                .expect("connect state client");

            // Verify HealthInfo & LiveNodesSnapshotDto carry build_id / codemap_status / uid over RPC.
            let health = client.health().await.expect("health");
            assert_eq!(health.build_id, build_id);
            assert_eq!(health.build_id_hex, "1122334455667788");
            assert_eq!(health.codemap_status, "none");

            let rpc_nodes = client.nodes(None).await.expect("nodes");
            assert_eq!(rpc_nodes.build_id, build_id);
            assert_eq!(rpc_nodes.build_id_hex, "1122334455667788");
            assert_eq!(rpc_nodes.nodes[1].uid, 2);
            assert_eq!(rpc_nodes.nodes[1].parent_idx, Some(0));
            assert_eq!(rpc_nodes.nodes[1].loop_key.as_deref(), Some("0"));
            assert!(rpc_nodes.nodes[0].clip_children);

            // 1. Unsymbolized mode (no DRAKI_CODEMAP): raw tree + build_id + anomalies.
            let raw = client.inspect(None, None).await.expect("raw inspect");
            assert!(!raw.symbolized);
            assert_eq!(raw.codemap_status, "none");
            assert_eq!(raw.build_id, build_id);
            assert_eq!(raw.build_id_hex, "1122334455667788");
            assert_eq!(raw.anomaly_count, 1);
            assert_eq!(raw.nodes.len(), 2);
            assert_eq!(raw.nodes[0].node_id, "uid:1");
            assert_eq!(raw.nodes[0].children, vec![1]);
            assert_eq!(raw.nodes[1].node_id, "uid:2[0]");
            assert_eq!(raw.nodes[1].parent_idx, Some(0));
            assert!(raw.nodes[1].anomalies.clipped);
            assert!((raw.nodes[1].anomalies.overflow_x - 50.0).abs() < 1e-3);

            // Offline symbolization using live_nodes() + sidecar CodeMap matches build_id.
            let cm = crate::codemap::CodeMap::load_from_path(&matching_path, Some(raw.build_id))
                .expect("load offline codemap");
            let offline = cm
                .symbolize_live_nodes("gpui", &hub.live_nodes(), Some("main"))
                .expect("offline symbolize");
            assert!(offline.symbolized);
            assert_eq!(offline.nodes[1].node_id, "page:Home#1[0]");

            // 2. Loaded matching CodeMap: in-process StateApi.inspect returns symbolized tree.
            hub.load_codemap_from_path(&matching_path)
                .expect("load matching codemap on hub");
            let sym = client
                .inspect(Some("main".into()), Some(true))
                .await
                .expect("symbolized strict inspect");
            assert!(sym.symbolized);
            assert_eq!(sym.codemap_status, "loaded");
            assert_eq!(sym.nodes[1].node_id, "page:Home#1[0]");
            assert_eq!(sym.nodes[1].tag.as_deref(), Some("Button"));
            assert_eq!(sym.nodes[1].source.as_ref().map(|s| s.line), Some(5));
            assert_eq!(sym.nodes[1].component_stack, vec!["HomePage", "ActionBtn"]);

            // 3. Mismatched CodeMap: default degrades gracefully, strict returns ERR_CODEMAP_MISMATCH.
            assert!(matches!(
                hub.load_codemap_from_path(&mismatch_path),
                Err(crate::CodeMapError::BuildIdMismatch {
                    expected: 0x1122_3344_5566_7788,
                    actual: 0x9988_7766_5544_3322,
                })
            ));
            let degraded = client
                .inspect(None, Some(false))
                .await
                .expect("degraded inspect on mismatch");
            assert!(!degraded.symbolized);
            assert_eq!(degraded.codemap_status, "build_id_mismatch");
            assert!(
                degraded
                    .codemap_error
                    .as_deref()
                    .is_some_and(|m| m.contains("1122334455667788") && m.contains("9988776655443322"))
            );

            let strict_err = client
                .inspect(None, Some(true))
                .await
                .expect_err("strict inspect must error on mismatch");
            match strict_err {
                RpcError::Rpc { code, message, .. } => {
                    assert_eq!(code, ErrorCode::Custom(ERR_CODEMAP_MISMATCH));
                    assert!(
                        message.contains("1122334455667788") && message.contains("9988776655443322"),
                        "mismatch RPC error should include expected and actual build_ids, got: {message}"
                    );
                }
                other => panic!("expected ERR_CODEMAP_MISMATCH, got {other:?}"),
            }

            // 4. Corrupt CodeMap: default degrades with status="error", strict returns ERR_CODEMAP_ERROR.
            let corrupt_path = dir.path().join("corrupt.draki-codemap.json");
            std::fs::write(&corrupt_path, "{ not-json").expect("write corrupt codemap");
            assert!(matches!(
                hub.load_codemap_from_path(&corrupt_path),
                Err(crate::CodeMapError::Parse(_))
            ));
            let err_degraded = client
                .inspect(None, Some(false))
                .await
                .expect("degraded inspect on corrupt codemap");
            assert!(!err_degraded.symbolized);
            assert_eq!(err_degraded.codemap_status, "error");
            assert!(
                err_degraded
                    .codemap_error
                    .as_deref()
                    .is_some_and(|m| m.contains("parse codemap JSON"))
            );

            match client
                .inspect(None, Some(true))
                .await
                .expect_err("strict inspect must error on corrupt codemap")
            {
                RpcError::Rpc { code, message, .. } => {
                    assert_eq!(code, ErrorCode::Custom(ERR_CODEMAP_ERROR));
                    assert!(
                        message.contains("parse codemap JSON"),
                        "expected parse diagnostic in ERR_CODEMAP_ERROR, got: {message}"
                    );
                }
                other => panic!("expected ERR_CODEMAP_ERROR, got {other:?}"),
            }

            // 5. Missing window_label returns ERR_WINDOW_NOT_FOUND.
            let win_err = client
                .inspect(Some("missing-win".into()), Some(false))
                .await
                .expect_err("missing window must error");
            match win_err {
                RpcError::Rpc { code, message, .. } => {
                    assert_eq!(code, ErrorCode::Custom(ERR_WINDOW_NOT_FOUND));
                    assert!(message.contains("missing-win"));
                }
                other => panic!("expected ERR_WINDOW_NOT_FOUND, got {other:?}"),
            }
        });

        drop(server);
        assert!(!hub.is_active(), "dropping server returns hub to dormant");
    }

    #[test]
    fn ipc_server_enforces_readonly_screenshot_fence_pii_redaction_input_caps_registry_and_dto_conversion()
     {
        let _guard = RuntimeDebugGuard::lock();
        let export_dir = TempDirGuard::new("rpc-sec-hardening");
        let build_id = 0xaabb_ccdd_1122_3344_u64;
        let hub = DevToolsHub::with_build_id("gpui", "Redacted App", build_id)
            .with_allowed_export_dir(export_dir.path());
        hub.set_redact_sensitive(true);

        let mut router = draki_runtime::Router::new(draki_runtime::Location::parse(
            "/auth?token=supersecret&tab=profile#session-xyz",
        ));
        router.push(draki_runtime::Location::parse(
            "/vault?api_key=live_999&view=all#anchor-secret",
        ));
        hub.update_router(&router, Some("/vault".into()), vec![], vec![]);
        hub.update_state(
            "PageState { password: \"hunter2\" }".into(),
            "LayoutState { token: \"abc\" }".into(),
            String::new(), // empty fields stay empty even when redacted
        );
        hub.record_action(
            "nav",
            "Navigate".into(),
            50,
            "/auth?token=supersecret#session-xyz".into(),
            "/vault?api_key=live_999#anchor-secret".into(),
        );
        hub.upsert_window_info(LiveWindowInfo {
            label: "main".into(),
            title: "Main".into(),
            route: "/vault?api_key=live_999#anchor-secret".into(),
            visible: true,
            focused: true,
            viewport_width: 800.0,
            viewport_height: 600.0,
            frame_seq: 1,
            page_state_debug: "WindowSecret { pin: 1234 }".into(),
        });
        hub.begin_frame_nodes(800.0, 600.0);
        hub.record_node_bounds(LiveNodeBounds {
            uid: 7,
            loop_key: Some("row-0".into()),
            parent_idx: None,
            node_id: String::new(),
            test_id: None,
            tag: None,
            text: Some("Submit".into()),
            window_label: "main".into(),
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 30.0,
            clip_children: false,
        });
        hub.commit_frame_nodes();
        let sample_png = encode_rgba_to_png(8, 8, &[0x77u8; 8 * 8 * 4]).expect("png");
        hub.set_window_screenshot_png("main", sample_png.clone());

        // Record keyboard + pointer input for trace redaction verification.
        hub.start_recording(crate::RecorderConfig::default());
        hub.record_key_down("P".into(), vec!["Shift".into()]);
        hub.record_key_up("P".into());
        hub.record_pointer_down(15.0, 25.0, crate::PointerButton::Left, Some("login".into()));
        hub.stop_recording();

        let ep_ro = TestEndpointGuard::new("ro-sec");
        let ro_server = DevToolsServer::start_with_mode(
            ep_ro.as_str(),
            Arc::clone(&hub),
            CapabilityMode::ReadOnly,
        )
        .expect("start readonly hardened server");
        let ro_bound = ro_server.endpoint().to_string();

        // 1. IPC server publishes a live InstanceLease discoverable via list_live_instances().
        let lease_path = ro_server
            .instance_registry_path()
            .expect("ipc server must acquire instance lease")
            .to_path_buf();
        assert!(lease_path.exists());
        let desc = ro_server
            .instance_descriptor()
            .expect("descriptor present")
            .clone();
        assert_eq!(desc.pid, std::process::id());
        assert_eq!(desc.endpoint, ro_bound);
        assert_eq!(desc.mode, "read_only");
        assert_eq!(desc.build_id, build_id);
        assert_eq!(desc.protocol_version, "1.0.0");
        assert!(
            crate::registry::list_live_instances()
                .iter()
                .any(|item| item.endpoint == ro_bound),
            "live server must appear in list_live_instances()"
        );

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        rt.block_on(async {
            let client = StateApiClient::builder()
                .with_endpoint(&ro_bound)
                .build()
                .await
                .expect("connect ro client");

            // 2. ReadOnly screenshot rejects file export with ERR_EXPORT_FAILED, allows inline_base64.
            match client
                .screenshot(
                    Some("main".into()),
                    Some("forbidden.png".into()),
                    Some(false),
                )
                .await
                .expect_err("ReadOnly screenshot file export must be rejected")
            {
                RpcError::Rpc { code, message, .. } => {
                    assert_eq!(code.code(), ERR_EXPORT_FAILED);
                    assert_eq!(message, "screenshot file export requires control mode");
                }
                other => panic!("expected ERR_EXPORT_FAILED, got {other:?}"),
            }
            assert!(!export_dir.path().join("forbidden.png").exists());

            let inline_shot = client
                .screenshot(Some("main".into()), None, Some(true))
                .await
                .expect("ReadOnly inline_base64 screenshot must succeed");
            assert!(inline_shot.path.is_none());
            assert_eq!((inline_shot.width, inline_shot.height), (8, 8));
            assert_eq!(inline_shot.byte_len, sample_png.len() as u64);
            let decoded_png = BASE64_STANDARD
                .decode(
                    inline_shot
                        .png_base64
                        .as_deref()
                        .expect("inline png_base64"),
                )
                .expect("valid base64 png");
            assert_eq!(decoded_png, sample_png);

            // 3. Snapshot redacts non-empty state debug strings, query values (keeping keys), and hash.
            let snap = client.snapshot().await.expect("snapshot");
            assert_eq!(snap.page_state_debug, REDACTED_STATE);
            assert_eq!(snap.layouts_state_debug, REDACTED_STATE);
            assert_eq!(snap.slots_state_debug, "");
            assert_eq!(snap.router.pathname, "/vault");
            assert_eq!(
                snap.router.query.get("api_key").map(String::as_str),
                Some(REDACTED_VALUE)
            );
            assert_eq!(
                snap.router.query.get("view").map(String::as_str),
                Some(REDACTED_VALUE)
            );
            assert_eq!(snap.router.hash.as_deref(), Some(REDACTED_VALUE));
            assert!(!snap.router.current_url.contains("live_999"));
            assert!(!snap.router.current_url.contains("anchor-secret"));
            assert!(
                snap.router
                    .history
                    .iter()
                    .all(|h| !h.contains("supersecret"))
            );

            // 4. Windows redacts non-empty page_state_debug and route query/hash.
            let wins = client.windows().await.expect("windows");
            let main_win = wins
                .windows
                .iter()
                .find(|w| w.label == "main")
                .expect("main window");
            assert_eq!(main_win.page_state_debug, REDACTED_STATE);
            assert!(!main_win.route.contains("live_999"));

            // 5. Trace redacts keyboard input keys while preserving pointer events.
            let trace_val = client.trace().await.expect("trace");
            let trace_bundle: crate::DrakiTraceBundle =
                serde_json::from_value(trace_val).expect("deserialize trace");
            assert_eq!(trace_bundle.events.len(), 3);
            assert_eq!(
                trace_bundle.events[0].event,
                crate::RecordedInputKind::KeyDown {
                    key: REDACTED_VALUE.into(),
                    modifiers: Vec::new(),
                }
            );
            assert_eq!(
                trace_bundle.events[1].event,
                crate::RecordedInputKind::KeyUp {
                    key: REDACTED_VALUE.into(),
                }
            );
            assert!(matches!(
                trace_bundle.events[2].event,
                crate::RecordedInputKind::PointerDown { .. }
            ));
            assert!(!trace_bundle.events[2].route.contains("live_999"));

            // 6. Reverse DTO converter (`live_nodes_from_dto`) roundtrips cleanly into CodeMap::symbolize_live_nodes.
            let nodes_dto = client.nodes(None).await.expect("nodes");
            let local_nodes = live_nodes_from_dto(&nodes_dto);
            assert_eq!(local_nodes.build_id, build_id);
            assert_eq!(local_nodes.nodes.len(), 1);
            assert_eq!(local_nodes.nodes[0].uid, 7);
            let cm = crate::CodeMap::from_json_str(
                &serde_json::json!({
                    "version": 1,
                    "buildId": format!("{build_id:016x}"),
                    "engine": "gpui",
                    "nodes": [
                        {
                            "uid": 7,
                            "id": "page:Vault#7",
                            "testId": "submit-btn",
                            "scope": "page:Vault",
                            "tag": "Button",
                            "componentStack": ["VaultPage"],
                            "clipChildren": false,
                            "props": {},
                            "hasDark": false,
                            "hasHover": false,
                            "dataAttrs": []
                        }
                    ]
                })
                .to_string(),
            )
            .expect("parse codemap");
            let inspected = cm
                .symbolize_live_nodes("gpui", &local_nodes, None)
                .expect("symbolize converted live nodes");
            assert!(inspected.symbolized);
            assert_eq!(inspected.nodes.len(), 1);
            assert_eq!(inspected.nodes[0].node_id, "page:Vault#7[row-0]");
            assert_eq!(inspected.nodes[0].test_id.as_deref(), Some("submit-btn"));
            assert_eq!(inspected.nodes[0].tag.as_deref(), Some("Button"));
        });

        drop(ro_server);
        assert!(
            !lease_path.exists(),
            "dropping DevToolsServer must remove its instance lease file"
        );

        // 7. ControlService input text length cap over IPC.
        let ep_ctrl = TestEndpointGuard::new("ctrl-cap");
        let ctrl_server = DevToolsServer::start_with_mode(
            ep_ctrl.as_str(),
            Arc::clone(&hub),
            CapabilityMode::Control,
        )
        .expect("start ipc control server");
        let ctrl_bound = ctrl_server.endpoint().to_string();
        rt.block_on(async {
            let control_client = ControlApiClient::builder()
                .with_endpoint(&ctrl_bound)
                .build()
                .await
                .expect("connect control client");
            let oversized = "x".repeat(MAX_INPUT_TEXT_BYTES + 1);
            match control_client
                .type_into("field".into(), oversized.clone(), None, None, None)
                .await
                .expect_err("oversized TypeInto text must fail with InvalidParams")
            {
                RpcError::Rpc { code, message, .. } => {
                    assert_eq!(code.code(), ErrorCode::InvalidParams.code());
                    assert!(
                        message.contains("TypeInto.text") && message.contains("maximum is"),
                        "expected TypeInto length-cap diagnostic, got: {message}"
                    );
                }
                other => panic!("expected InvalidParams, got {other:?}"),
            }
            match control_client
                .inject_input(
                    serde_json::json!({ "action": "insert_text", "text": oversized }),
                    None,
                    None,
                    None,
                )
                .await
                .expect_err("oversized InsertText must fail with InvalidParams")
            {
                RpcError::Rpc { code, message, .. } => {
                    assert_eq!(code.code(), ErrorCode::InvalidParams.code());
                    assert!(
                        message.contains("InsertText.text") && message.contains("maximum is"),
                        "expected InsertText length-cap diagnostic, got: {message}"
                    );
                }
                other => panic!("expected InvalidParams, got {other:?}"),
            }
            match control_client
                .inject_input(
                    serde_json::json!({ "action": "key_down", "key": "a", "text": oversized }),
                    None,
                    None,
                    None,
                )
                .await
                .expect_err("oversized KeyDown.text must fail with InvalidParams")
            {
                RpcError::Rpc { code, message, .. } => {
                    assert_eq!(code.code(), ErrorCode::InvalidParams.code());
                    assert!(
                        message.contains("KeyDown.text") && message.contains("maximum is"),
                        "expected KeyDown length-cap diagnostic, got: {message}"
                    );
                }
                other => panic!("expected InvalidParams, got {other:?}"),
            }
            // Exact cap succeeds cleanly.
            let at_limit = "a".repeat(MAX_INPUT_TEXT_BYTES);
            control_client
                .type_into("field".into(), at_limit.clone(), Some(true), None, None)
                .await
                .expect("text at MAX_INPUT_TEXT_BYTES succeeds");
            control_client
                .inject_input(
                    serde_json::json!({ "action": "insert_text", "text": at_limit }),
                    None,
                    None,
                    None,
                )
                .await
                .expect("InsertText at MAX_INPUT_TEXT_BYTES succeeds");
        });
        drop(ctrl_server);

        // 8. TCP server does not publish an IPC discovery lease.
        #[cfg(feature = "tcp")]
        {
            let tcp_server = DevToolsServer::start_with_mode(
                "tcp://127.0.0.1:0",
                Arc::clone(&hub),
                CapabilityMode::Control,
            )
            .expect("start tcp control server");
            assert!(
                tcp_server.instance_descriptor().is_none(),
                "non-ipc servers must not publish an IPC discovery lease"
            );
            drop(tcp_server);
        }
    }

    #[test]
    fn health_nodes_window_filter_and_diagnostics_roundtrip() {
        let _guard = RuntimeDebugGuard::lock();
        let dir = TempDirGuard::new("rpc-health-diag");
        let build_id: u64 = 0x0102_0304_0506_0708;
        let hub = DevToolsHub::with_build_id("gpui", "Identity App", build_id);

        hub.begin_frame_nodes_for("main", 1024.0, 768.0);
        hub.record_node_bounds(LiveNodeBounds {
            uid: 1,
            loop_key: None,
            parent_idx: None,
            node_id: "page:Main#0".into(),
            test_id: Some("main-title".into()),
            tag: Some("Text".into()),
            text: Some("Main".into()),
            window_label: "main".into(),
            x: 8.0,
            y: 8.0,
            width: 120.0,
            height: 24.0,
            clip_children: false,
        });
        hub.commit_frame_nodes_for("main");

        hub.begin_frame_nodes_for("secondary", 480.0, 320.0);
        hub.record_node_bounds(LiveNodeBounds {
            uid: 2,
            loop_key: None,
            parent_idx: None,
            node_id: "page:Secondary#0".into(),
            test_id: Some("sec-btn".into()),
            tag: Some("Button".into()),
            text: Some("Action".into()),
            window_label: "secondary".into(),
            x: 12.0,
            y: 16.0,
            width: 96.0,
            height: 32.0,
            clip_children: false,
        });
        hub.commit_frame_nodes_for("secondary");
        // Second commit on secondary so its frame_seq (2) differs from main (1) and global (3).
        hub.begin_frame_nodes_for("secondary", 480.0, 320.0);
        hub.record_node_bounds(LiveNodeBounds {
            uid: 2,
            loop_key: None,
            parent_idx: None,
            node_id: "page:Secondary#0".into(),
            test_id: Some("sec-btn".into()),
            tag: Some("Button".into()),
            text: Some("Action".into()),
            window_label: "secondary".into(),
            x: 12.0,
            y: 16.0,
            width: 96.0,
            height: 32.0,
            clip_children: false,
        });
        hub.commit_frame_nodes_for("secondary");

        let ep_ro = TestEndpointGuard::new("health-ro");
        let ro_server = DevToolsServer::start_with_mode(
            ep_ro.as_str(),
            Arc::clone(&hub),
            CapabilityMode::ReadOnly,
        )
        .expect("start ro server");
        let ro_bound = ro_server.endpoint().to_string();

        // Record frame timings (while server keeps hub active), a recorder frame, and a queued command.
        hub.record_frame_duration_us(8_000);
        hub.record_frame_duration_us(25_000);
        hub.start_recording(crate::RecorderConfig::default());
        hub.record_frame_rgba(4, 4, &[0x22u8; 64]);
        hub.stop_recording();
        let _ = hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        rt.block_on(async {
            let client = StateApiClient::builder()
                .with_endpoint(&ro_bound)
                .build()
                .await
                .expect("connect ro client");

            let health = client.health().await.expect("ro health");
            assert!(health.ok);
            assert_eq!(health.pid, std::process::id());
            assert_eq!(health.app_title, "Identity App");
            assert_eq!(health.protocol_version, DEVTOOLS_PROTOCOL_VERSION);
            assert_eq!(health.window_count, 2);
            assert_eq!(
                health.capabilities,
                vec![
                    "inspect",
                    "diagnostics",
                    "screenshot",
                    "watch_snapshots",
                    "watch_inspect",
                ]
            );

            // Loading a matching codemap advertises "codemap" in capabilities.
            let cm_path = dir.path().join("id.draki-codemap.json");
            std::fs::write(
                &cm_path,
                serde_json::json!({
                    "version": 1,
                    "buildId": "0102030405060708",
                    "engine": "gpui",
                    "nodes": []
                })
                .to_string(),
            )
            .expect("write codemap");
            hub.load_codemap_from_path(&cm_path).expect("load codemap");
            let health_cm = client.health().await.expect("health with codemap");
            assert!(health_cm.capabilities.iter().any(|c| c == "codemap"));
            assert!(!health_cm.capabilities.iter().any(|c| c == "control"));

            // Window-filtered StateApi.nodes(Some("secondary")) returns only secondary's nodes & viewport.
            let all_nodes = client.nodes(None).await.expect("all nodes");
            assert_eq!(all_nodes.nodes.len(), 2);
            let sec_nodes = client
                .nodes(Some("secondary".into()))
                .await
                .expect("secondary nodes");
            assert_eq!(sec_nodes.build_id, build_id);
            assert_eq!(sec_nodes.frame_seq, 2);
            assert_eq!(
                (sec_nodes.viewport_width, sec_nodes.viewport_height),
                (480.0, 320.0)
            );
            assert_eq!(sec_nodes.nodes.len(), 1);
            assert_eq!(sec_nodes.nodes[0].window_label, "secondary");
            assert_eq!(sec_nodes.nodes[0].test_id.as_deref(), Some("sec-btn"));

            let missing_nodes = client
                .nodes(Some("does-not-exist".into()))
                .await
                .expect("unknown window returns empty snapshot");
            assert_eq!(missing_nodes.build_id, build_id);
            assert_eq!(missing_nodes.frame_seq, 0);
            assert!(missing_nodes.nodes.is_empty());

            // Open a single live subscriber so diagnostics reports exact counts.
            let mut snap_stream = client.watch_snapshots().await.expect("watch_snapshots");
            let _initial = tokio::time::timeout(Duration::from_secs(2), snap_stream.read())
                .await
                .expect("initial watch_snapshots frame timeout")
                .expect("initial watch_snapshots frame present")
                .expect("initial watch_snapshots frame ok");

            let expected_png = encode_rgba_to_png(4, 4, &[0x22u8; 64]).expect("png");
            let expected_recorder_bytes = BASE64_STANDARD.encode(&expected_png).len() as u64;

            let diag_dto = client.diagnostics().await.expect("diagnostics");
            let diag = diagnostics_from_dto(&diag_dto);
            assert_eq!(diag.frame_count, 2);
            assert!((diag.avg_frame_ms - 16.5).abs() < 1e-6);
            assert!((diag.p95_frame_ms - 25.0).abs() < 1e-6);
            assert!((diag.max_frame_ms - 25.0).abs() < 1e-6);
            assert_eq!(diag.slow_frame_count, 1);
            assert!((diag.jank_threshold_ms - crate::JANK_THRESHOLD_MS).abs() < 1e-6);
            assert_eq!(diag.total_live_nodes, 2);
            assert_eq!(diag.window_count, 2);
            assert_eq!(diag.active_subscribers, 1);
            assert_eq!(diag.pending_commands, 1);
            assert_eq!(diag.recorder_bytes, expected_recorder_bytes);
            drop(snap_stream);
        });
        drop(ro_server);

        // Control mode advertises control/recorder/export alongside read-only + codemap capabilities.
        let ep_ctrl = TestEndpointGuard::new("health-ctrl");
        let ctrl_server = DevToolsServer::start_with_mode(
            ep_ctrl.as_str(),
            Arc::clone(&hub),
            CapabilityMode::Control,
        )
        .expect("start ctrl server");
        let ctrl_bound = ctrl_server.endpoint().to_string();
        rt.block_on(async {
            let client = StateApiClient::builder()
                .with_endpoint(&ctrl_bound)
                .build()
                .await
                .expect("connect ctrl client");
            let health = client.health().await.expect("ctrl health");
            assert_eq!(health.mode, "control");
            assert_eq!(
                health.capabilities,
                vec![
                    "inspect",
                    "diagnostics",
                    "screenshot",
                    "watch_snapshots",
                    "watch_inspect",
                    "control",
                    "recorder",
                    "export",
                    "codemap",
                ]
            );
        });
        drop(ctrl_server);
    }

    #[test]
    fn watch_inspect_streams_anomalies_only_and_cleans_up_on_disconnect() {
        let _guard = RuntimeDebugGuard::lock();
        let hub = DevToolsHub::with_build_id("iced", "Watch Inspect", 0xfeed_face);

        let record_frame = |overflow_width: f32, include_zero_size: bool| {
            hub.begin_frame_nodes_for("main", 320.0, 200.0);
            {
                let _parent = hub.push_node_bounds(LiveNodeBounds {
                    uid: 1,
                    loop_key: None,
                    parent_idx: None,
                    node_id: String::new(),
                    test_id: Some("container".into()),
                    tag: Some("Container".into()),
                    text: None,
                    window_label: "main".into(),
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                    clip_children: true,
                });
                let _child = hub.push_node_bounds(LiveNodeBounds {
                    uid: 2,
                    loop_key: None,
                    parent_idx: None,
                    node_id: String::new(),
                    test_id: Some("child".into()),
                    tag: Some("Button".into()),
                    text: Some("Clip".into()),
                    window_label: "main".into(),
                    x: 0.0,
                    y: 0.0,
                    width: overflow_width,
                    height: 30.0,
                    clip_children: false,
                });
                if include_zero_size {
                    let _zero = hub.push_node_bounds(LiveNodeBounds {
                        uid: 3,
                        loop_key: None,
                        parent_idx: None,
                        node_id: String::new(),
                        test_id: Some("empty".into()),
                        tag: Some("Box".into()),
                        text: None,
                        window_label: "main".into(),
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                        clip_children: false,
                    });
                }
            }
            hub.commit_frame_nodes_for("main");
        };

        record_frame(160.0, false);

        let ep = TestEndpointGuard::new("watch-inspect");
        let server = DevToolsServer::start_with_mode(
            ep.as_str(),
            Arc::clone(&hub),
            CapabilityMode::ReadOnly,
        )
        .expect("start watch_inspect server");
        let bound = server.endpoint().to_string();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        rt.block_on(async {
            let client = StateApiClient::builder()
                .with_endpoint(&bound)
                .build()
                .await
                .expect("connect watch_inspect client");

            // Invalid window_label yields ERR_WINDOW_NOT_FOUND without allocating a subscriber slot.
            let mut bad_stream = client
                .watch_inspect(Some("missing-win".into()), Some(true), Some(50))
                .await
                .expect("open stream for invalid window");
            let bad_item = tokio::time::timeout(Duration::from_secs(2), bad_stream.read())
                .await
                .expect("bad stream error timeout")
                .expect("bad stream yielded item");
            match bad_item.expect_err("missing window must return ERR_WINDOW_NOT_FOUND") {
                RpcError::Rpc { code, message, .. } => {
                    assert_eq!(code.code(), ERR_WINDOW_NOT_FOUND);
                    assert!(message.contains("missing-win"));
                }
                other => panic!("expected ERR_WINDOW_NOT_FOUND, got {other:?}"),
            }
            assert_eq!(
                hub.active_subscribers(),
                0,
                "invalid watch_inspect window_label must not leak a subscriber"
            );
            drop(bad_stream);

            let mut stream = client
                .watch_inspect(None, Some(true), Some(50))
                .await
                .expect("open watch_inspect stream");

            // Initial snapshot contains only the clipped child (healthy container is filtered out).
            let first = tokio::time::timeout(Duration::from_secs(2), stream.read())
                .await
                .expect("initial watch_inspect timeout")
                .expect("initial item")
                .expect("initial ok");
            assert_eq!(first.frame_seq, 1);
            assert_eq!(first.anomaly_count, 1);
            assert_eq!(first.nodes.len(), 1);
            assert_eq!(first.nodes[0].test_id.as_deref(), Some("child"));
            assert!(first.nodes[0].anomalies.clipped);
            let roundtripped = inspect_from_dto(&first);
            assert_eq!(roundtripped.nodes.len(), 1);
            assert!(roundtripped.nodes[0].anomalies.clipped);

            // Unrelated hub state change must NOT emit a duplicate inspect frame.
            hub.apply_command(DevToolsCommand::ThemeSet {
                mode: "light".into(),
            });
            assert!(
                tokio::time::timeout(Duration::from_millis(120), stream.read())
                    .await
                    .is_err(),
                "unrelated hub notification must not emit duplicate watch_inspect update"
            );

            // Fixing the anomaly emits an update because frame_seq and anomaly_count changed.
            record_frame(80.0, false);
            let cleared = tokio::time::timeout(Duration::from_secs(2), stream.read())
                .await
                .expect("cleared watch_inspect timeout")
                .expect("cleared item")
                .expect("cleared ok");
            assert_eq!(cleared.frame_seq, 2);
            assert_eq!(cleared.anomaly_count, 0);
            assert!(cleared.nodes.is_empty());

            // Another unrelated hub event while empty must NOT emit an empty duplicate.
            hub.apply_command(DevToolsCommand::ThemeSet {
                mode: "dark".into(),
            });
            assert!(
                tokio::time::timeout(Duration::from_millis(120), stream.read())
                    .await
                    .is_err(),
                "empty duplicate update must be skipped when frame_seq and anomaly_count are unchanged"
            );

            // Introducing a zero-size node emits only that anomalous node.
            record_frame(80.0, true);
            let zero_frame = tokio::time::timeout(Duration::from_secs(2), stream.read())
                .await
                .expect("zero-size watch_inspect timeout")
                .expect("zero-size item")
                .expect("zero-size ok");
            assert_eq!(zero_frame.frame_seq, 3);
            assert_eq!(zero_frame.anomaly_count, 1);
            assert_eq!(zero_frame.nodes.len(), 1);
            assert_eq!(zero_frame.nodes[0].test_id.as_deref(), Some("empty"));
            assert!(zero_frame.nodes[0].anomalies.zero_size);

            assert_eq!(hub.active_subscribers(), 1);
            drop(stream);

            // Dropping the client stream must tear down the server subscriber promptly.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
            while hub.active_subscribers() > 0 && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert_eq!(
                hub.active_subscribers(),
                0,
                "dropping watch_inspect stream must release server subscriber cleanly"
            );
        });
        drop(server);
    }

    #[test]
    fn client_builder_max_frame_len_clone_raw_client_and_close_roundtrip() {
        let _guard = RuntimeDebugGuard::lock();
        let hub = DevToolsHub::with_build_id("gpui", "Client Builder Test", 0xabcd_1234);
        // Populate a 2 MiB state payload so max_frame_len enforcement is genuinely exercised.
        let large_state = "s".repeat(2 * 1024 * 1024);
        hub.update_state(large_state.clone(), String::new(), String::new());
        let ep = TestEndpointGuard::new("client-builder");
        let server = DevToolsServer::start_with_mode(
            ep.as_str(),
            Arc::clone(&hub),
            CapabilityMode::ReadOnly,
        )
        .expect("start server");
        let bound = server.endpoint().to_string();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        rt.block_on(async {
            // A tight max_frame_len rejects oversized responses rather than ignoring the setting.
            let tiny_client = StateApiClient::builder()
                .with_endpoint(&bound)
                .with_max_frame_len(1024)
                .build()
                .await
                .expect("build tiny-frame client");
            let frame_err = tiny_client
                .snapshot()
                .await
                .expect_err("snapshot exceeding 1024-byte max_frame_len must fail");
            assert!(
                !matches!(frame_err, RpcError::Rpc { .. }),
                "expected client-side frame limit error, got {frame_err:?}"
            );
            let _ = tiny_client.close().await;

            // Raising max_frame_len to DEFAULT_CLIENT_MAX_FRAME_LEN receives the 2 MiB frame cleanly.
            let client = StateApiClient::builder()
                .with_endpoint(&bound)
                .with_max_frame_len(DEFAULT_CLIENT_MAX_FRAME_LEN)
                .build()
                .await
                .expect("build client with custom max_frame_len");
            let cloned = client.clone();

            let snap = client
                .snapshot()
                .await
                .expect("2 MiB snapshot succeeds with DEFAULT_CLIENT_MAX_FRAME_LEN");
            assert_eq!(snap.page_state_debug.len(), large_state.len());

            let health_a = client.health().await.expect("health via original client");
            let health_b = cloned.health().await.expect("health via cloned client");
            assert_eq!(health_a.app_title, "Client Builder Test");
            assert_eq!(health_b.build_id, 0xabcd_1234);

            let raw_resp: serde_json::Value = client
                .raw_client()
                .call("StateApi.health", serde_json::json!({}))
                .await
                .expect("raw_client call");
            assert_eq!(raw_resp["return"]["app_title"], "Client Builder Test");

            assert!(!client.is_closed());
            client.close().await.expect("close client");
            assert!(client.is_closed());
            assert!(cloned.is_closed());
            let closed_err = cloned
                .health()
                .await
                .expect_err("calls on closed cloned client must fail");
            assert!(
                !matches!(closed_err, RpcError::Rpc { .. } | RpcError::Json(_)),
                "expected transport/closed error after close(), got {closed_err:?}"
            );
        });
        drop(server);
    }

    #[test]
    fn watch_inspect_cursor_dedup_filter_and_inspect_from_dto_roundtrip() {
        let snap = InspectSnapshot {
            engine: "iced".into(),
            build_id: 0xfeed_face,
            build_id_hex: "00000000feedface".into(),
            frame_seq: 4,
            viewport_width: 320.0,
            viewport_height: 200.0,
            symbolized: true,
            codemap_status: "loaded".into(),
            codemap_error: Some("warn".into()),
            anomaly_count: 1,
            nodes: vec![
                InspectNode {
                    index: 0,
                    parent_idx: None,
                    children: vec![1],
                    depth: 0,
                    uid: 1,
                    loop_key: None,
                    node_id: "page:Home#0".into(),
                    test_id: Some("container".into()),
                    scope: Some("page:Home".into()),
                    tag: Some("Container".into()),
                    text: None,
                    window_label: "main".into(),
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                    clip_children: true,
                    source: Some(SourceLocation {
                        file: "app/page.tsx".into(),
                        line: 10,
                        col: Some(3),
                    }),
                    component_stack: vec!["HomePage".into()],
                    class_name: Some("w-24".into()),
                    props: BTreeMap::from([("clip".into(), "true".into())]),
                    anomalies: LayoutAnomaly::default(),
                },
                InspectNode {
                    index: 1,
                    parent_idx: Some(0),
                    children: Vec::new(),
                    depth: 1,
                    uid: 2,
                    loop_key: Some("k0".into()),
                    node_id: "page:Home#1[k0]".into(),
                    test_id: Some("tall".into()),
                    scope: Some("page:Home".into()),
                    tag: Some("Text".into()),
                    text: Some("Overflow".into()),
                    window_label: "main".into(),
                    x: 0.0,
                    y: 0.0,
                    width: 50.0,
                    height: 140.0,
                    clip_children: false,
                    source: None,
                    component_stack: vec!["HomePage".into(), "Badge".into()],
                    class_name: None,
                    props: BTreeMap::new(),
                    anomalies: LayoutAnomaly {
                        clipped: false,
                        overflow_x: 0.0,
                        overflow_y: 40.0,
                        zero_size: false,
                    },
                },
            ],
        };

        let full_dto = inspect_to_dto(snap.clone());
        assert_eq!(inspect_from_dto(&full_dto), snap);

        let filtered = prepare_watch_inspect_dto(snap.clone(), true);
        assert_eq!(filtered.nodes.len(), 1);
        assert_eq!(filtered.nodes[0].test_id.as_deref(), Some("tall"));
        assert_eq!(prepare_watch_inspect_dto(snap, false).nodes.len(), 2);

        let cursor_anomalies = WatchInspectCursor::from_initial(&filtered, true);
        let cursor_all = WatchInspectCursor::from_initial(&full_dto, false);
        assert!(!cursor_anomalies.should_emit(&filtered));
        assert!(!cursor_all.should_emit(&full_dto));

        // Codemap status transitions emit when nodes are present or anomalies_only is false.
        let mut codemap_changed = filtered.clone();
        codemap_changed.codemap_status = "none".into();
        assert!(cursor_anomalies.should_emit(&codemap_changed));
        let mut full_codemap_changed = full_dto.clone();
        full_codemap_changed.codemap_status = "none".into();
        assert!(cursor_all.should_emit(&full_codemap_changed));

        // Empty anomalies_only snapshot skips codemap-only updates, but emits on frame advance.
        let mut empty = filtered.clone();
        empty.nodes.clear();
        empty.anomaly_count = 0;
        let mut empty_cursor = WatchInspectCursor::from_initial(&empty, true);
        let mut empty_codemap = empty.clone();
        empty_codemap.codemap_status = "none".into();
        assert!(!empty_cursor.should_emit(&empty_codemap));
        empty.frame_seq = 5;
        assert!(empty_cursor.should_emit(&empty));
        empty_cursor.record_emitted(&empty);
        assert!(!empty_cursor.should_emit(&empty));
    }

    #[test]
    fn accept_filter_and_watch_inspect_interval_clamping() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

        #[cfg(unix)]
        {
            let me = security::current_uid();
            assert!(allow_peer(&PeerInfo::Unix {
                uid: me,
                gid: 0,
                pid: Some(std::process::id() as i32),
            }));
            assert!(!allow_peer(&PeerInfo::Unix {
                uid: me.wrapping_add(1),
                gid: 0,
                pid: None,
            }));
        }
        assert!(allow_peer(&PeerInfo::WindowsPipe { pid: Some(42) }));
        assert!(allow_peer(&PeerInfo::Inproc));
        assert!(allow_peer(&PeerInfo::Tcp(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            9229,
        ))));
        assert!(allow_peer(&PeerInfo::Tcp(SocketAddr::new(
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            9229,
        ))));
        assert!(!allow_peer(&PeerInfo::Tcp(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            9229,
        ))));
        assert!(!allow_peer(&PeerInfo::Tcp(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
            9229,
        ))));
        assert!(!allow_peer(&PeerInfo::Other));

        assert_eq!(
            clamp_watch_inspect_interval(None),
            Duration::from_millis(250)
        );
        assert_eq!(
            clamp_watch_inspect_interval(Some(0)),
            Duration::from_millis(50)
        );
        assert_eq!(
            clamp_watch_inspect_interval(Some(120)),
            Duration::from_millis(120)
        );
        assert_eq!(
            clamp_watch_inspect_interval(Some(99_999)),
            Duration::from_millis(10_000)
        );

        #[cfg(feature = "client")]
        {
            let spec: serde_json::Value =
                serde_json::from_str(OPENRPC_SPEC_JSON).expect("valid embedded openrpc.json");
            let methods: Vec<&str> = spec["methods"]
                .as_array()
                .expect("openrpc methods array")
                .iter()
                .filter_map(|m| m["name"].as_str())
                .collect();
            for expected in [
                "StateApi.health",
                "StateApi.nodes",
                "StateApi.diagnostics",
                "StateApi.watch_snapshots",
                "StateApi.watch_inspect",
            ] {
                assert!(
                    methods.contains(&expected),
                    "openrpc.json missing method {expected}"
                );
            }
        }
    }

    #[test]
    fn resolve_max_frame_len_defaults_to_16mb_and_clamps_env_override() {
        assert_eq!(DEFAULT_DEVTOOLS_MAX_FRAME_LEN, 16 * 1024 * 1024);
        assert_eq!(resolve_max_frame_len(|_| None), 16 * 1024 * 1024);
        assert_eq!(
            resolve_max_frame_len(|_| Some("not-a-number".into())),
            16 * 1024 * 1024
        );
        assert_eq!(resolve_max_frame_len(|_| Some("0".into())), 1024 * 1024);
        assert_eq!(
            resolve_max_frame_len(|_| Some("32".into())),
            32 * 1024 * 1024
        );
        assert_eq!(
            resolve_max_frame_len(|_| Some("999".into())),
            64 * 1024 * 1024
        );
    }

    #[test]
    fn closable_listener_releases_ipc_synchronously_while_accept_suspended_and_recovers_poison() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::task::Wake;

        struct CountingWake(AtomicUsize);
        impl Wake for CountingWake {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        struct InFlightAcceptGuard(Arc<AtomicUsize>);
        impl Drop for InFlightAcceptGuard {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::AcqRel);
            }
        }

        struct PendingSpyListener {
            dropped: Arc<AtomicBool>,
            in_flight_accepts: Arc<AtomicUsize>,
        }

        impl Drop for PendingSpyListener {
            fn drop(&mut self) {
                self.dropped.store(true, Ordering::Release);
            }
        }

        #[async_trait::async_trait]
        impl Listener for PendingSpyListener {
            async fn accept(&self) -> AcceptOutput {
                self.in_flight_accepts.fetch_add(1, Ordering::AcqRel);
                let _guard = InFlightAcceptGuard(Arc::clone(&self.in_flight_accepts));
                std::future::pending().await
            }
        }

        fn is_closed_ipc_err(err: &io::Error) -> bool {
            #[cfg(windows)]
            if matches!(err.raw_os_error(), Some(5 | 231)) {
                return true;
            }
            matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            )
        }

        async fn expect_closed_ipc_connect(
            endpoint: &str,
            accept_err: impl Fn(&io::Error) -> bool,
            context: &str,
        ) {
            // On Windows, dropping `NamedPipeServer` with an in-flight overlapped `ConnectNamedPipe`
            // issues `CancelIoEx` synchronously and defers `CloseHandle` until the owning IOCP
            // reactor ticks, whereas `xidl_jsonrpc::connect` invokes `ClientOptions::open`
            // synchronously before yielding.
            drain_cancelled_transport_io().await;
            #[cfg(not(windows))]
            {
                let err = xidl_jsonrpc::connect(endpoint).await.err().expect(context);
                assert!(
                    accept_err(&err),
                    "{context}: unexpected IPC connect error: {err:?}"
                );
            }
            #[cfg(windows)]
            {
                let deadline = std::time::Instant::now() + Duration::from_millis(500);
                loop {
                    match xidl_jsonrpc::connect(endpoint).await {
                        Err(err) if accept_err(&err) => break,
                        Err(err) if std::time::Instant::now() >= deadline => {
                            panic!(
                                "{context}: unexpected IPC connect error after IOCP drain: {err:?}"
                            );
                        }
                        Ok(_) if std::time::Instant::now() >= deadline => {
                            panic!(
                                "{context}: IPC endpoint still accepted connection after IOCP drain"
                            );
                        }
                        _ => tokio::time::sleep(Duration::from_millis(5)).await,
                    }
                }
            }
        }

        // 1. Verify poisoned-lock recovery across:
        //    (a) in-flight `ClosableAcceptFuture::drop` cancellation + generation handoff, and
        //    (b) synchronous caller-thread `close()` + waker notification while suspended.
        let spy_dropped = Arc::new(AtomicBool::new(false));
        let in_flight_accepts = Arc::new(AtomicUsize::new(0));
        let spy_closable = ClosableListener::new(
            Box::new(PendingSpyListener {
                dropped: Arc::clone(&spy_dropped),
                in_flight_accepts: Arc::clone(&in_flight_accepts),
            }),
            "ipc:///spy-endpoint".into(),
        );
        assert_eq!(
            spy_closable.endpoint().as_deref(),
            Some("ipc:///spy-endpoint")
        );

        let wake_counter = Arc::new(CountingWake(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&wake_counter));
        let mut cx = Context::from_waker(&waker);

        let mut cancelled_accept = Box::pin(spy_closable.accept());
        assert!(matches!(
            cancelled_accept.as_mut().poll(&mut cx),
            Poll::Pending
        ));
        assert_eq!(in_flight_accepts.load(Ordering::Acquire), 1);

        let poison_handle = spy_closable.clone();
        let poison_res = thread::spawn(move || {
            let _guard = poison_handle.state.lock().expect("unpoisoned before panic");
            panic!("simulate panic while holding ClosableListener state lock");
        })
        .join();
        assert!(poison_res.is_err());
        assert!(spy_closable.state.is_poisoned());

        // Dropping an active `ClosableAcceptFuture` before `close()` must recover the poisoned
        // lock, drop `state.in_flight`, clear `accept_waker`, and keep the listener open.
        drop(cancelled_accept);
        assert_eq!(
            in_flight_accepts.load(Ordering::Acquire),
            0,
            "dropping ClosableAcceptFuture must drop the inner in-flight accept future"
        );
        assert!(!spy_dropped.load(Ordering::Acquire));

        let mut superseded_accept = Box::pin(spy_closable.accept());
        assert!(matches!(
            superseded_accept.as_mut().poll(&mut cx),
            Poll::Pending
        ));
        assert_eq!(in_flight_accepts.load(Ordering::Acquire), 1);

        let mut spy_accept = Box::pin(spy_closable.accept());
        assert!(matches!(spy_accept.as_mut().poll(&mut cx), Poll::Pending));
        assert_eq!(
            in_flight_accepts.load(Ordering::Acquire),
            1,
            "polling a new generation must synchronously drop the replaced stale in-flight future"
        );
        drop(superseded_accept);
        assert_eq!(
            in_flight_accepts.load(Ordering::Acquire),
            1,
            "dropping a superseded ClosableAcceptFuture must not cancel the newer active generation"
        );
        assert_eq!(wake_counter.0.load(Ordering::SeqCst), 0);

        let closer = spy_closable.clone();
        thread::spawn(move || {
            closer.close();
        })
        .join()
        .expect("caller-thread close() must recover poisoned lock without panicking");

        assert_eq!(in_flight_accepts.load(Ordering::Acquire), 0);
        assert!(
            spy_dropped.load(Ordering::Acquire),
            "underlying Listener must be dropped synchronously on caller thread before accept() is re-polled"
        );
        assert_eq!(
            wake_counter.0.load(Ordering::SeqCst),
            1,
            "close() must wake the parked accept task"
        );

        match spy_accept.as_mut().poll(&mut cx) {
            Poll::Ready(Err(err)) => {
                assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
                assert!(err.to_string().contains("devtools listener closed"));
            }
            Poll::Ready(Ok(_)) => panic!("closed listener must not yield a stream"),
            Poll::Pending => panic!("closed listener must resolve immediately to BrokenPipe"),
        }
        drop(spy_accept);
        spy_closable.close();
        let mut post_close_accept = Box::pin(spy_closable.accept());
        assert!(matches!(
            post_close_accept.as_mut().poll(&mut cx),
            Poll::Ready(Err(ref err)) if err.kind() == io::ErrorKind::BrokenPipe
        ));
        drop(post_close_accept);

        // 2. Verify real OS IPC socket/named-pipe closes synchronously on `ClosableListener::close()`
        //    while the in-flight `accept()` future is still parked and unpolled.
        let ep = TestEndpointGuard::new("sync-close-unpolled");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        rt.block_on(async {
            let (raw_listener, bound) = TransportOptions::new()
                .bind(ep.as_str())
                .await
                .expect("bind ipc endpoint")
                .into_parts();
            let ipc_closable = ClosableListener::new(raw_listener, bound.clone());

            let ipc_wake = Arc::new(CountingWake(AtomicUsize::new(0)));
            let ipc_waker = Waker::from(Arc::clone(&ipc_wake));
            let mut ipc_cx = Context::from_waker(&ipc_waker);
            let mut ipc_accept = Box::pin(ipc_closable.accept());
            assert!(matches!(
                ipc_accept.as_mut().poll(&mut ipc_cx),
                Poll::Pending
            ));

            // Close synchronously BEFORE polling or dropping `ipc_accept`.
            ipc_closable.close();
            assert_eq!(ipc_wake.0.load(Ordering::SeqCst), 1);

            #[cfg(unix)]
            assert!(
                !Path::new(bound.strip_prefix("ipc://").expect("ipc uri")).exists(),
                "Unix socket file must be unlinked synchronously inside close() before accept() is re-polled"
            );

            expect_closed_ipc_connect(
                &bound,
                |err| {
                    matches!(
                        err.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    )
                },
                "IPC endpoint must reject connections immediately after synchronous close()",
            )
            .await;

            match ipc_accept.as_mut().poll(&mut ipc_cx) {
                Poll::Ready(Err(err)) => assert_eq!(err.kind(), io::ErrorKind::BrokenPipe),
                Poll::Ready(Ok(_)) => panic!("closed IPC listener must not accept a connection"),
                Poll::Pending => panic!("closed IPC accept future must resolve to BrokenPipe"),
            }
        });

        // 3. Verify `DevToolsServer` itself closes IPC + lease on the caller thread even when
        //    `shutdown_tx` is held unsent and an active session prevents `serve_with_shutdown`
        //    from exiting on the worker thread.
        let hub = DevToolsHub::with_build_id("gpui", "CallerThreadClose", 0xCAFE);
        let ep_srv = TestEndpointGuard::new("server-caller-close");
        let mut server =
            DevToolsServer::start_with_mode(ep_srv.as_str(), hub, CapabilityMode::ReadOnly)
                .expect("start ipc server");
        let srv_bound = server.endpoint().to_string();
        let lease_path = server
            .instance_registry_path()
            .expect("ipc server lease")
            .to_path_buf();
        assert!(lease_path.exists());
        let held_shutdown_tx = server.shutdown_tx.take().expect("active shutdown_tx");

        rt.block_on(async {
            let active_client = StateApiClient::builder()
                .with_endpoint(&srv_bound)
                .build()
                .await
                .expect("open active client session");
            let _ = active_client.health().await.expect("session established");

            let mut noop_cx = Context::from_waker(Waker::noop());
            let mut shutdown_fut = Box::pin(server.shutdown_inner_async(false));
            let first_poll = shutdown_fut.as_mut().poll(&mut noop_cx);

            assert!(
                !lease_path.exists(),
                "DevToolsServer must unpublish lease on caller thread before worker shutdown_rx fires"
            );
            #[cfg(unix)]
            assert!(
                !Path::new(srv_bound.strip_prefix("ipc://").expect("ipc uri")).exists(),
                "DevToolsServer must unlink Unix socket on caller thread before worker shutdown_rx fires"
            );
            expect_closed_ipc_connect(
                &srv_bound,
                is_closed_ipc_err,
                "DevToolsServer must close IPC on caller thread without worker shutdown_rx",
            )
            .await;

            let _ = active_client.close().await;
            drop(active_client);
            let _ = held_shutdown_tx.send(());
            if matches!(first_poll, Poll::Pending) {
                shutdown_fut.await;
            }

            expect_closed_ipc_connect(
                &srv_bound,
                |err| {
                    matches!(
                        err.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    )
                },
                "IPC endpoint remains closed after session drain",
            )
            .await;
        });
    }
}
