//! Embedded `xidl-jsonrpc` IPC server hosting generated `StateApi` and `ControlApi` services
//! with RAII lifecycle management and release capability gating.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use draki_runtime::ChartOverride;
use tokio::sync::{Semaphore, oneshot};
use xidl_jsonrpc::{Error as RpcError, ErrorCode, Server as RpcServer};

use crate::hub::{ActiveServerGuard, DevToolsHub, InspectError, ScreenshotRequestError};
use crate::protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsInputEvent, DevToolsSnapshot, InspectNode,
    InspectSnapshot, LayoutAnomaly, LiveNodeBounds, LiveNodesSnapshot, LiveWindowInfo,
    LiveWindowsSnapshot, PerfSummary, RouterSnapshot, SourceLocation, StyleOverride,
    ThemeSnapshot,
};
use crate::recorder::RecorderStatusSnapshot;
use crate::registry::{InstanceDescriptor, InstanceLease};
use crate::rpc::{
    ActionLogEntryDto, ControlApi, ControlApiServer, ExportResult, HealthInfo, InspectNodeDto,
    InspectSnapshotDto, LayoutAnomalyDto, LiveNodeBoundsDto, LiveNodesSnapshotDto,
    LiveWindowInfoDto, LiveWindowsSnapshotDto, PerfSummaryDto, RecorderStatusDto,
    RouterSnapshotDto, ScreenshotResult, SnapshotDto, SourceLocationDto, StateApi, StateApiServer,
    StateApiwatchSnapshotsResult, StyleOverrideDto, SyncOptions, ThemeSnapshotDto,
};
use crate::security::{self, CapabilityMode};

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

const DEFAULT_AWAIT_FRAME_TIMEOUT_MS: u64 = 2_000;
const MIN_AWAIT_FRAME_TIMEOUT_MS: u64 = 50;
const MAX_AWAIT_FRAME_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(2);
const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_millis(200);
/// Default maximum JSON-RPC frame length (overridable via `DRAKI_DEVTOOLS_MAX_FRAME_MB`, `1..=64`).
pub const DEFAULT_DEVTOOLS_MAX_FRAME_LEN: usize = 16 * 1024 * 1024;
const MAX_FRAME_MB_LIMIT: usize = 64;
/// Maximum UTF-8 byte length accepted for `InsertText`/`KeyDown.text`/`TypeInto` payloads.
pub const MAX_INPUT_TEXT_BYTES: usize = 64 * 1024;
const MAX_CONCURRENT_CONNECTIONS: usize = 64;
const MAX_CONCURRENT_SCREENSHOTS: usize = 4;
const MAX_CONCURRENT_EXPORTS: usize = 1;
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
    shutdown_tx: Option<oneshot::Sender<()>>,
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
        let (ready_tx, ready_rx) = flume::bounded::<io::Result<String>>(1);
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let thread_hub = Arc::clone(&hub);
        let worker_thread = thread::Builder::new()
            .name("draki-devtools-rpc".to_string())
            .spawn(move || {
                run_rpc_runtime(requested_endpoint, thread_hub, mode, ready_tx, shutdown_rx);
            })?;

        match ready_rx.recv() {
            Ok(Ok(bound_endpoint)) => {
                let active_guard = hub.register_active_server();
                let instance_lease = Self::publish_instance(&hub, &bound_endpoint, mode);
                Ok(Self {
                    endpoint: bound_endpoint,
                    mode,
                    hub,
                    _active_guard: active_guard,
                    instance_lease,
                    shutdown_tx: Some(shutdown_tx),
                    worker_thread: Some(worker_thread),
                })
            }
            Ok(Err(err)) => {
                let _ = worker_thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = worker_thread.join();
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

    /// Publishes a discovery registry entry for `ipc://` servers; failures are non-fatal.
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
        InstanceLease::acquire(&crate::registry::default_registry_dir(), descriptor).ok()
    }
}

impl Drop for DevToolsServer {
    fn drop(&mut self) {
        // Unpublish first so discovery never returns an instance that is shutting down.
        drop(self.instance_lease.take());
        self.hub.close_subscribers();
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.worker_thread.take() {
            let _ = handle.join();
        }
    }
}

fn run_rpc_runtime(
    requested_endpoint: String,
    hub: Arc<DevToolsHub>,
    mode: CapabilityMode,
    ready_tx: flume::Sender<io::Result<String>>,
    shutdown_rx: oneshot::Receiver<()>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };

    runtime.block_on(async move {
        let endpoint_slot: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
        let max_frame_len = resolve_max_frame_len(|key| std::env::var(key).ok());
        let state_service = StateService {
            hub: Arc::clone(&hub),
            endpoint: Arc::clone(&endpoint_slot),
            fallback_endpoint: requested_endpoint.clone(),
            mode,
            max_frame_len,
            screenshot_permits: Arc::new(Semaphore::new(MAX_CONCURRENT_SCREENSHOTS)),
        };

        let mut builder = RpcServer::builder()
            .with_endpoint(&requested_endpoint)
            .with_max_connections(MAX_CONCURRENT_CONNECTIONS)
            .with_max_frame_len(max_frame_len)
            .with_service(StateApiServer::new(state_service));

        if mode == CapabilityMode::Control {
            builder = builder.with_service(ControlApiServer::new(ControlService {
                hub: Arc::clone(&hub),
                export_permits: Arc::new(Semaphore::new(MAX_CONCURRENT_EXPORTS)),
            }));
        }

        let server = match builder.build().await {
            Ok(srv) => srv,
            Err(err) => {
                let _ = ready_tx.send(Err(rpc_error_to_io(err)));
                return;
            }
        };

        let bound_endpoint = server
            .endpoint()
            .map(str::to_string)
            .unwrap_or(requested_endpoint);
        let _ = endpoint_slot.set(bound_endpoint.clone());
        let _ = ready_tx.send(Ok(bound_endpoint));

        let (drain_tx, drain_rx) = oneshot::channel::<()>();
        let serve_fut = server.serve_with_shutdown(async move {
            let _ = shutdown_rx.await;
            let _ = drain_tx.send(());
        });
        tokio::pin!(serve_fut);
        tokio::select! {
            _ = &mut serve_fut => {}
            _ = async {
                let _ = drain_rx.await;
                tokio::time::sleep(SHUTDOWN_DRAIN_TIMEOUT).await;
            } => {}
        }
    });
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
}

impl StateService {
    fn snapshot_dto(&self) -> SnapshotDto {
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
        Ok(HealthInfo {
            ok: true,
            engine: self.hub.engine(),
            endpoint,
            mode: self.mode.as_str().to_string(),
            build_id: self.hub.build_id(),
            build_id_hex: self.hub.build_id_hex(),
            codemap_status: self.hub.codemap_status().as_str().to_string(),
        })
    }

    async fn snapshot<'a>(&'a self) -> Result<SnapshotDto, RpcError> {
        Ok(self.snapshot_dto())
    }

    async fn nodes<'a>(&'a self) -> Result<LiveNodesSnapshotDto, RpcError> {
        Ok(nodes_to_dto(self.hub.live_nodes()))
    }

    async fn inspect<'a>(
        &'a self,
        window_label: Option<String>,
        strict: Option<bool>,
    ) -> Result<InspectSnapshotDto, RpcError> {
        let snap = self
            .hub
            .inspect(window_label.as_deref(), strict.unwrap_or(false))
            .map_err(|err| match err {
                InspectError::WindowNotFound(msg) => domain_rpc_error(ERR_WINDOW_NOT_FOUND, msg),
                InspectError::CodeMapError(msg) => domain_rpc_error(ERR_CODEMAP_ERROR, msg),
                InspectError::CodeMapMismatch(msg) => domain_rpc_error(ERR_CODEMAP_MISMATCH, msg),
            })?;
        Ok(inspect_to_dto(snap))
    }

    async fn windows<'a>(&'a self) -> Result<LiveWindowsSnapshotDto, RpcError> {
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
            let hub_for_io = Arc::clone(&self.hub);
            let bytes_for_io = png_bytes.clone();
            let resolved = tokio::task::spawn_blocking(move || -> Result<String, String> {
                let allowed_dir = hub_for_io.allowed_export_dir();
                let target = security::resolve_safe_export_path(
                    &allowed_dir,
                    Some(Path::new(&raw_path)),
                    "png",
                )?;
                security::write_file_atomically_no_symlink(&target, &bytes_for_io)
                    .map_err(|err| format!("failed to write screenshot: {err}"))?;
                Ok(target.display().to_string())
            })
            .await
            .map_err(|err| internal_rpc_error(format!("screenshot write task failed: {err}")))?
            .map_err(|msg| domain_rpc_error(ERR_EXPORT_FAILED, msg))?;
            Some(resolved)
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

    async fn trace<'a>(&'a self) -> Result<serde_json::Value, RpcError> {
        let hub = Arc::clone(&self.hub);
        let redact = self.hub.redact_sensitive();
        let frame_budget = self.max_frame_len.saturating_sub(TRACE_FRAME_HEADROOM).max(self.max_frame_len / 2);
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
    ) -> Result<xidl_jsonrpc::stream::BoxStream<'a, serde_json::Value>, RpcError> {
        let hub = Arc::clone(&self.hub);
        let (sub_id, notify_rx) = hub.subscribe();
        let stream = xidl_jsonrpc::async_stream::try_stream! {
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
            let initial = StateApiwatchSnapshotsResult {
                snapshot: make_dto(),
            };
            yield serde_json::to_value(initial)?;
            while notify_rx.recv_async().await.is_ok() {
                let next = StateApiwatchSnapshotsResult {
                    snapshot: make_dto(),
                };
                yield serde_json::to_value(next)?;
            }
        };
        Ok(xidl_jsonrpc::stream::boxed(stream))
    }
}

struct ControlService {
    hub: Arc<DevToolsHub>,
    export_permits: Arc<Semaphore>,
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

        let (snap, cmd_id, seq_before) = self.hub.apply_command_tracked(cmd);
        if !await_frame {
            return Ok(snapshot_to_dto(snap));
        }

        let _ = self
            .hub
            .wait_for_command_frame_async(cmd_id, seq_before, Duration::from_millis(timeout_ms))
            .await;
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
        let hub = Arc::clone(&self.hub);
        let draw = draw_cursor.unwrap_or(true);
        let _permit = Arc::clone(&self.export_permits)
            .try_acquire_owned()
            .map_err(|_| {
                domain_rpc_error(
                    ERR_EXPORT_FAILED,
                    "another recording export is already in progress",
                )
            })?;
        let saved = tokio::task::spawn_blocking(move || {
            hub.export_recording(&format, path.as_deref().map(Path::new), draw)
        })
        .await
        .map_err(|err| internal_rpc_error(format!("record export task failed: {err}")))?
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
            DevToolsInputEvent::InsertText { text } => check_input_text_len("InsertText.text", text)?,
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

            let nodes = state_client.nodes().await.expect("nodes");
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
        use xidl_jsonrpc::futures_util::StreamExt as _;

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

            let first_val = tokio::time::timeout(Duration::from_secs(2), stream.next())
                .await
                .expect("initial snapshot frame timeout")
                .expect("stream yielded none")
                .expect("initial snapshot frame ok");
            let first: StateApiwatchSnapshotsResult =
                serde_json::from_value(first_val).expect("decode initial watch_snapshots payload");
            assert_eq!(first.snapshot.engine, "iced");
            assert_eq!(first.snapshot.theme.mode, "dark");

            hub.apply_command(DevToolsCommand::ThemeSet {
                mode: "light".into(),
            });

            let second_val = tokio::time::timeout(Duration::from_secs(2), stream.next())
                .await
                .expect("updated snapshot frame timeout")
                .expect("stream yielded none on update")
                .expect("updated snapshot frame ok");
            let second: StateApiwatchSnapshotsResult =
                serde_json::from_value(second_val).expect("decode updated watch_snapshots payload");
            assert_eq!(second.snapshot.theme.mode, "light");

            // Dropping the server must close subscriber channels and terminate active streams cleanly.
            drop(server);
            let closed = tokio::time::timeout(Duration::from_secs(2), stream.next())
                .await
                .expect("stream close timeout after server drop");
            assert!(
                closed.is_none(),
                "expected watch_snapshots stream to terminate on server drop, got {closed:?}"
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
        let server =
            DevToolsServer::start_with_mode(ep.as_str(), Arc::clone(&hub), CapabilityMode::ReadOnly)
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

            let rpc_nodes = client.nodes().await.expect("nodes");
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
            assert!(inline_shot.png_base64.is_some());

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
            assert!(snap.router.history.iter().all(|h| !h.contains("supersecret")));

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
            let nodes_dto = client.nodes().await.expect("nodes");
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

        // 7. ControlService input text length cap + TCP server does not publish an IPC lease.
        let ctrl_server = DevToolsServer::start_with_mode(
            "tcp://127.0.0.1:0",
            Arc::clone(&hub),
            CapabilityMode::Control,
        )
        .expect("start tcp control server");
        assert!(
            ctrl_server.instance_descriptor().is_none(),
            "non-ipc servers must not publish an IPC discovery lease"
        );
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
                RpcError::Rpc { code, .. } => {
                    assert_eq!(code.code(), ErrorCode::InvalidParams.code())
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
                RpcError::Rpc { code, .. } => {
                    assert_eq!(code.code(), ErrorCode::InvalidParams.code())
                }
                other => panic!("expected InvalidParams, got {other:?}"),
            }
            // Exact cap succeeds cleanly.
            let at_limit = "a".repeat(MAX_INPUT_TEXT_BYTES);
            control_client
                .type_into("field".into(), at_limit, Some(true), None, None)
                .await
                .expect("text at MAX_INPUT_TEXT_BYTES succeeds");
        });
        drop(ctrl_server);
    }

    #[test]
    fn resolve_max_frame_len_defaults_to_16mb_and_clamps_env_override() {
        assert_eq!(DEFAULT_DEVTOOLS_MAX_FRAME_LEN, 16 * 1024 * 1024);
        assert_eq!(resolve_max_frame_len(|_| None), 16 * 1024 * 1024);
        assert_eq!(
            resolve_max_frame_len(|_| Some("not-a-number".into())),
            16 * 1024 * 1024
        );
        assert_eq!(
            resolve_max_frame_len(|_| Some("0".into())),
            1024 * 1024
        );
        assert_eq!(
            resolve_max_frame_len(|_| Some("32".into())),
            32 * 1024 * 1024
        );
        assert_eq!(
            resolve_max_frame_len(|_| Some("999".into())),
            64 * 1024 * 1024
        );
    }
}
