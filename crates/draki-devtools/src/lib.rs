//! Embedded JSON-RPC 2.0 DevTools IPC server and runtime hub for Draki applications.

pub mod codemap;
pub mod compositor;
pub mod export;
pub mod hub;
pub mod macos_input;
pub mod protocol;
pub mod recorder;
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
pub mod registry;
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
#[allow(clippy::all, dead_code, unused_imports, non_snake_case)]
#[path = "gen.rs"]
pub mod rpc;
pub mod security;
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
pub mod server;
mod sync;
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
pub use xidl_jsonrpc;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
use std::time::Duration;

/// Embedded OpenRPC schema for the DevTools JSON-RPC 2.0 protocol.
///
/// Only compiled when the `client` feature is enabled so Release app binaries never embed it.
#[cfg(feature = "client")]
pub const OPENRPC_SPEC_JSON: &str = include_str!("../openrpc.json");

pub use codemap::{
    CODEMAP_SCHEMA_VERSION, CodeMap, CodeMapError, CodeMapNode, CodeMapRoute,
    CodeMapSourceLocation, CodeMapStatus, LAYOUT_ANOMALY_EPSILON, MAX_CODEMAP_BYTES,
    WindowInspectInput, build_inspect_snapshot, format_build_id_hex, format_fallback_node_id,
    parse_build_id_hex, parse_uid_from_node_id, read_safe_codemap_file,
};
pub use compositor::{
    VideoFormat, cached_ffmpeg_available, composite_pointer_overlay, decode_png_to_rgba,
    downsample_rgba, encode_rgba_to_png, export_video_with_ffmpeg,
    export_video_with_ffmpeg_cancellable, is_ffmpeg_available, warm_ffmpeg_availability_async,
};
pub use export::{
    DEFAULT_EXPORT_CONCURRENCY, DEFAULT_EXPORT_QUEUE_CAPACITY, ExportCancelToken,
    ExportCoordinator, ExportError, ExportTicket,
};
pub use hub::{
    COMMAND_CHANNEL_CAPACITY, CommandDispatchError, DevToolsHub, FRAME_TIMING_WINDOW,
    FrameNodeGuard, InspectError, InspectorActiveGuard, JANK_THRESHOLD_MS, LivePollerGuard,
    MAX_ACTION_LOG_ENTRIES, MAX_LAZY_STATE_DEBUG_BYTES, MAX_LIVE_NODES_PER_WINDOW, MAX_SUBSCRIBERS,
    PendingScreenshotRequest, PollerWakeSubscription, ScreenshotRequestError,
    StateDebugConsumerGuard,
};
pub use protocol::{
    ActionLogEntry, CompactLoopKey, DevToolsCommand, DevToolsInputEvent, DevToolsSnapshot,
    DiagnosticsSnapshot, InspectNode, InspectSnapshot, LayoutAnomaly, LiveNodeBounds,
    LiveNodesSnapshot, LiveWindowInfo, LiveWindowsSnapshot, PerfSummary, RouterSnapshot,
    SourceLocation, StagedNodeBounds, StyleOverride, ThemeSnapshot, parse_hex_rgba,
    parse_pointer_button,
};
pub use recorder::{
    ClickRipple, DrakiTraceBundle, EnvRecordSettings, KEY_BADGE_LIFETIME_MS, KeyBadge,
    LivePointerTrailState, MAX_RECORDER_TOTAL_BYTES, PointerButton, REDACTED_SECRET_INPUT,
    RIPPLE_LIFETIME_MS, RecordedFrame, RecordedInputEvent, RecordedInputKind, RecorderConfig,
    RecorderStatusSnapshot, RetainPolicy, TRAIL_LIFETIME_MS, TestRecordOptions, TestRecorderGuard,
    TrailPoint, build_overlay_at_time, redact_masked_key_event, redact_masked_key_up,
};
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
pub use registry::{
    DEVTOOLS_PROTOCOL_VERSION, InstanceDescriptor, InstanceLease, REGISTRY_PROTOCOL_VERSION,
    default_registry_dir, is_pid_alive, list_live_instances, list_live_instances_in,
    sweep_stale_instances, sweep_stale_unix_sockets,
};
pub use security::{CapabilityMode, default_export_dir, resolve_redact_sensitive};
#[cfg(not(target_arch = "wasm32"))]
pub use security::{
    default_ipc_dir, default_ipc_endpoint, validate_endpoint_for_release, validate_env_endpoint,
};
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
pub use server::{
    DEFAULT_CLIENT_MAX_FRAME_LEN, DEFAULT_DEVTOOLS_MAX_FRAME_LEN, DevToolsServer,
    ERR_CODEMAP_ERROR, ERR_CODEMAP_MISMATCH, ERR_COMMAND_QUEUE_CLOSED, ERR_COMMAND_QUEUE_FULL,
    ERR_EXPORT_FAILED, ERR_SCREENSHOT_UNAVAILABLE, ERR_WINDOW_NOT_FOUND, MAX_INPUT_TEXT_BYTES,
    diagnostics_from_dto, inspect_from_dto, live_node_from_dto, live_nodes_from_dto,
};

#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
const SESSION_DROP_EXPORT_TIMEOUT: Duration = Duration::from_millis(200);

#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
struct AutoExportSubmission {
    target: PathBuf,
    ticket: Result<ExportTicket<PathBuf>, String>,
}

/// Active DevTools server session owned by the running Draki application shell.
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
pub struct DevToolsSession {
    server: Option<DevToolsServer>,
    hub: Arc<DevToolsHub>,
    endpoint: String,
    mode: CapabilityMode,
    auto_export_path: Option<PathBuf>,
}

/// Stub session used on `wasm32` or when the `server` feature is disabled.
#[cfg(any(target_arch = "wasm32", not(feature = "server")))]
pub struct DevToolsSession {
    hub: Arc<DevToolsHub>,
}

#[cfg(any(target_arch = "wasm32", not(feature = "server")))]
impl DevToolsSession {
    pub fn start_from_env(_engine: &str, _app_title: &str, _manifest_json: &str) -> Option<Self> {
        None
    }

    pub fn start_from_env_with_build_id(
        _engine: &str,
        _app_title: &str,
        _build_id: u64,
    ) -> Option<Self> {
        None
    }

    pub fn start_on_endpoint(
        _endpoint: &str,
        _mode: CapabilityMode,
        _engine: &str,
        _app_title: &str,
        _manifest_json: &str,
    ) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "embedded DevTools IPC server is unavailable on this target or feature configuration",
        ))
    }

    pub fn start_on_endpoint_with_build_id(
        _endpoint: &str,
        _mode: CapabilityMode,
        _engine: &str,
        _app_title: &str,
        _build_id: u64,
    ) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "embedded DevTools IPC server is unavailable on this target or feature configuration",
        ))
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        &self.hub
    }

    pub fn endpoint(&self) -> &str {
        ""
    }

    pub fn mode(&self) -> CapabilityMode {
        CapabilityMode::ReadOnly
    }

    pub fn close(self) -> Result<Option<PathBuf>, String> {
        Ok(None)
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
impl DevToolsSession {
    /// Starts a DevTools JSON-RPC IPC session identified by a compact deterministic `build_id`
    /// (zero embedded manifest JSON) and optionally loads `DRAKI_CODEMAP` when configured.
    pub fn start_from_env_with_build_id(
        engine: &str,
        app_title: &str,
        build_id: u64,
    ) -> Option<Self> {
        Self::start_from_lookup_inner(
            cfg!(debug_assertions),
            engine,
            app_title,
            build_id,
            None,
            |key| std::env::var(key).ok(),
        )
    }

    /// Starts a DevTools JSON-RPC IPC session when `DRAKI_DEVTOOLS` is truthy (`1`/`true`/`yes`),
    /// `DRAKI_DEVTOOLS_ENDPOINT` is set, or any recording/overlay toggle (`DRAKI_DEVTOOLS_RECORD`,
    /// `DRAKI_DEVTOOLS_RECORD_OUT`, `DRAKI_DEVTOOLS_OVERLAY`) is active.
    ///
    /// Release builds are supported out of the box over per-user IPC sockets and default to
    /// [`CapabilityMode::ReadOnly`] unless `DRAKI_DEVTOOLS_CONTROL` is explicitly truthy.
    pub fn start_from_env(engine: &str, app_title: &str, manifest_json: &str) -> Option<Self> {
        Self::start_from_lookup_inner(
            cfg!(debug_assertions),
            engine,
            app_title,
            0,
            Some(manifest_json),
            |key| std::env::var(key).ok(),
        )
    }

    #[cfg(test)]
    pub(crate) fn start_from_lookup(
        is_debug_build: bool,
        engine: &str,
        app_title: &str,
        manifest_json: &str,
        get: impl Fn(&str) -> Option<String>,
    ) -> Option<Self> {
        Self::start_from_lookup_inner(
            is_debug_build,
            engine,
            app_title,
            0,
            Some(manifest_json),
            get,
        )
    }

    #[cfg(test)]
    pub(crate) fn start_from_lookup_with_build_id(
        is_debug_build: bool,
        engine: &str,
        app_title: &str,
        build_id: u64,
        get: impl Fn(&str) -> Option<String>,
    ) -> Option<Self> {
        Self::start_from_lookup_inner(is_debug_build, engine, app_title, build_id, None, get)
    }

    fn start_from_lookup_inner(
        is_debug_build: bool,
        engine: &str,
        app_title: &str,
        build_id: u64,
        manifest_json: Option<&str>,
        get: impl Fn(&str) -> Option<String>,
    ) -> Option<Self> {
        let endpoint_env = get("DRAKI_DEVTOOLS_ENDPOINT")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let flag_enabled = get("DRAKI_DEVTOOLS").is_some_and(|v| security::is_truthy_env(&v));
        let mut env_record = EnvRecordSettings::from_lookup(&get);
        let allow_control =
            get("DRAKI_DEVTOOLS_CONTROL").is_some_and(|v| security::is_truthy_env(&v));
        let mode = CapabilityMode::resolve(is_debug_build, allow_control);

        // Release ReadOnly sessions must never write to disk or alter app visuals implicitly:
        // recording/overlay/auto-export toggles require DRAKI_DEVTOOLS_CONTROL=1.
        if !is_debug_build
            && mode == CapabilityMode::ReadOnly
            && (env_record.auto_start || env_record.overlay || env_record.output_path.is_some())
        {
            eprintln!(
                "[draki-devtools] ignoring DRAKI_DEVTOOLS_RECORD/RECORD_OUT/OVERLAY in release \
                 read_only mode (set DRAKI_DEVTOOLS_CONTROL=1 to enable recording)"
            );
            env_record.auto_start = false;
            env_record.overlay = false;
            env_record.output_path = None;
        }

        if !flag_enabled && endpoint_env.is_none() && !env_record.auto_start && !env_record.overlay
        {
            return None;
        }

        // Best-effort GC of registry entries and sockets left behind by crashed processes.
        registry::sweep_stale_instances(&registry::default_registry_dir());
        #[cfg(unix)]
        registry::sweep_stale_unix_sockets(&security::default_ipc_dir());

        let endpoint = match endpoint_env {
            Some(ep) => {
                if let Err(err) = security::validate_env_endpoint(&ep, is_debug_build, &get) {
                    eprintln!("[draki-devtools] refused DRAKI_DEVTOOLS_ENDPOINT `{ep}`: {err}");
                    return None;
                }
                ep
            }
            None => match security::try_default_ipc_endpoint(engine) {
                Ok(ep) => ep,
                Err(err) => {
                    eprintln!("[draki-devtools] refused to prepare default IPC directory: {err}");
                    return None;
                }
            },
        };

        let hub = match manifest_json {
            Some(json) => DevToolsHub::new(engine, app_title, json),
            None => DevToolsHub::with_build_id(engine, app_title, build_id),
        };
        let expose_state =
            get("DRAKI_DEVTOOLS_EXPOSE_STATE").is_some_and(|v| security::is_truthy_env(&v));
        hub.set_redact_sensitive(security::resolve_redact_sensitive(
            is_debug_build,
            mode,
            expose_state,
        ));
        let _ = hub.load_codemap_from_lookup(&get);
        if let Some(export_dir) = get("DRAKI_DEVTOOLS_EXPORT_DIR")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        {
            hub.set_allowed_export_dir(PathBuf::from(export_dir));
        }
        if env_record.auto_start {
            hub.start_recording(RecorderConfig {
                fps: env_record.fps,
                show_overlay: env_record.overlay,
                ..RecorderConfig::default()
            });
        } else if env_record.overlay {
            hub.set_pointer_overlay(true);
        }

        let server = match DevToolsServer::start_with_mode(&endpoint, hub, mode) {
            Ok(server) => server,
            Err(err) => {
                eprintln!("[draki-devtools] failed to start JSON-RPC server on {endpoint}: {err}");
                return None;
            }
        };
        eprintln!(
            "[draki-devtools] DevTools JSON-RPC ready at {} (mode={})",
            server.endpoint(),
            server.mode().as_str()
        );
        Some(Self::from_server(server, env_record.output_path))
    }

    /// Explicitly starts a DevTools JSON-RPC server on `endpoint` with `mode` and compact `build_id`.
    ///
    /// Release builds enforce the same endpoint rules as `DRAKI_DEVTOOLS_ENDPOINT`
    /// ([`security::validate_env_endpoint`]) and redact sensitive state in `read_only` mode.
    pub fn start_on_endpoint_with_build_id(
        endpoint: &str,
        mode: CapabilityMode,
        engine: &str,
        app_title: &str,
        build_id: u64,
    ) -> io::Result<Self> {
        Self::validate_explicit_endpoint(endpoint)?;
        let hub = DevToolsHub::with_build_id(engine, app_title, build_id);
        Self::apply_default_redaction(&hub, mode);
        let _ = hub.load_codemap_from_env();
        let server = DevToolsServer::start_with_mode(endpoint, hub, mode)?;
        Ok(Self::from_server(server, None))
    }

    /// Explicitly starts a DevTools JSON-RPC server on `endpoint` with `mode`.
    pub fn start_on_endpoint(
        endpoint: &str,
        mode: CapabilityMode,
        engine: &str,
        app_title: &str,
        manifest_json: &str,
    ) -> io::Result<Self> {
        Self::validate_explicit_endpoint(endpoint)?;
        let hub = DevToolsHub::new(engine, app_title, manifest_json);
        Self::apply_default_redaction(&hub, mode);
        let server = DevToolsServer::start_with_mode(endpoint, hub, mode)?;
        Ok(Self::from_server(server, None))
    }

    fn from_server(server: DevToolsServer, auto_export_path: Option<PathBuf>) -> Self {
        let hub = Arc::clone(server.hub());
        let endpoint = server.endpoint().to_string();
        let mode = server.mode();
        Self {
            server: Some(server),
            hub,
            endpoint,
            mode,
            auto_export_path,
        }
    }

    fn validate_explicit_endpoint(endpoint: &str) -> io::Result<()> {
        security::validate_env_endpoint(endpoint, cfg!(debug_assertions), |key| {
            std::env::var(key).ok()
        })
        .map_err(|msg| io::Error::new(io::ErrorKind::PermissionDenied, msg))
    }

    fn apply_default_redaction(hub: &DevToolsHub, mode: CapabilityMode) {
        let expose_state =
            std::env::var("DRAKI_DEVTOOLS_EXPOSE_STATE").is_ok_and(|v| security::is_truthy_env(&v));
        hub.set_redact_sensitive(security::resolve_redact_sensitive(
            cfg!(debug_assertions),
            mode,
            expose_state,
        ));
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        &self.hub
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn mode(&self) -> CapabilityMode {
        self.mode
    }

    /// Deterministically finalizes any configured `DRAKI_DEVTOOLS_RECORD_OUT` auto-export to
    /// completion through [`ExportCoordinator`] and shuts down the embedded JSON-RPC server.
    pub fn close(mut self) -> Result<Option<PathBuf>, String> {
        let export_res = match self.begin_auto_export_ticket(None) {
            Some(AutoExportSubmission {
                target,
                ticket: Ok(ticket),
            }) => match ticket.wait() {
                Ok(saved) => {
                    eprintln!(
                        "[draki-devtools] Auto-exported recording to {}",
                        saved.display()
                    );
                    Ok(Some(saved))
                }
                Err(err) => {
                    let msg = err.to_string();
                    eprintln!(
                        "[draki-devtools] Auto-export to {} failed: {msg}",
                        target.display()
                    );
                    Err(msg)
                }
            },
            Some(AutoExportSubmission {
                target,
                ticket: Err(msg),
            }) => {
                eprintln!(
                    "[draki-devtools] Auto-export to {} failed: {msg}",
                    target.display()
                );
                Err(msg)
            }
            None => Ok(None),
        };
        if let Some(mut server) = self.server.take() {
            server.shutdown_inner(false);
        }
        export_res
    }

    /// Asynchronous variant of [`Self::close`] that awaits `DRAKI_DEVTOOLS_RECORD_OUT`
    /// finalization and RPC server teardown without blocking any Tokio worker thread.
    pub async fn close_async(mut self) -> Result<Option<PathBuf>, String> {
        let export_res = match self.begin_auto_export_ticket(None) {
            Some(AutoExportSubmission {
                target,
                ticket: Ok(ticket),
            }) => match ticket.wait_async().await {
                Ok(saved) => {
                    eprintln!(
                        "[draki-devtools] Auto-exported recording to {}",
                        saved.display()
                    );
                    Ok(Some(saved))
                }
                Err(err) => {
                    let msg = err.to_string();
                    eprintln!(
                        "[draki-devtools] Auto-export to {} failed: {msg}",
                        target.display()
                    );
                    Err(msg)
                }
            },
            Some(AutoExportSubmission {
                target,
                ticket: Err(msg),
            }) => {
                eprintln!(
                    "[draki-devtools] Auto-export to {} failed: {msg}",
                    target.display()
                );
                Err(msg)
            }
            None => Ok(None),
        };
        if let Some(mut server) = self.server.take() {
            server.shutdown_inner_async(false).await;
        }
        export_res
    }

    fn begin_auto_export_ticket(
        &mut self,
        cancel: Option<ExportCancelToken>,
    ) -> Option<AutoExportSubmission> {
        let raw_path = self.auto_export_path.take()?;
        let status = self.hub.recorder_status();
        if status.frame_count == 0 && status.event_count == 0 {
            return None;
        }
        let (format, target) = recorder::resolve_auto_export_target(&raw_path);
        let ticket = self
            .hub
            .submit_local_export(format.to_string(), target.clone(), true, cancel);
        Some(AutoExportSubmission { target, ticket })
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
impl Drop for DevToolsSession {
    fn drop(&mut self) {
        let drop_cancel = ExportCancelToken::new();
        if let Some(submitted) = self.begin_auto_export_ticket(Some(drop_cancel)) {
            match submitted.ticket {
                Ok(ticket) => match ticket.wait_timeout(SESSION_DROP_EXPORT_TIMEOUT) {
                    Ok(saved) => eprintln!(
                        "[draki-devtools] Auto-exported recording to {}",
                        saved.display()
                    ),
                    Err(ExportError::TimedOut(budget)) => eprintln!(
                        "[draki-devtools] Auto-export to {} exceeded Drop budget ({budget:?}) and was cancelled to avoid blocking UI shutdown; call DevToolsSession::close() for deterministic video finalization",
                        submitted.target.display()
                    ),
                    Err(err) => eprintln!(
                        "[draki-devtools] Auto-export to {} failed: {err}",
                        submitted.target.display()
                    ),
                },
                Err(err) => eprintln!(
                    "[draki-devtools] Auto-export to {} failed: {err}",
                    submitted.target.display()
                ),
            }
        }
        if let Some(mut server) = self.server.take() {
            server.shutdown_inner(true);
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    #[cfg(not(target_arch = "wasm32"))]
    use std::sync::{Mutex, MutexGuard};

    #[cfg(not(target_arch = "wasm32"))]
    static GLOBAL_RUNTIME_DEBUG_LOCK: Mutex<()> = Mutex::new(());
    static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

    /// RAII temporary directory removed automatically on drop (even during unwinding).
    pub(crate) struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        pub(crate) fn new(prefix: &str) -> Self {
            let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let raw_path = std::env::temp_dir().join(format!(
                "draki-devtools-{prefix}-{}-{seq}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&raw_path);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&raw_path)
                    .expect("create temp test dir");
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir_all(&raw_path).expect("create temp test dir");
            }
            let path = std::fs::canonicalize(&raw_path).unwrap_or(raw_path);
            Self { path }
        }

        pub(crate) fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    /// Serializes tests mutating global `draki_runtime::{anim_debug, chart_debug}` state
    /// and resets both registries on lock acquisition and drop.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) struct RuntimeDebugGuard {
        _lock: MutexGuard<'static, ()>,
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl RuntimeDebugGuard {
        pub(crate) fn lock() -> Self {
            let lock = GLOBAL_RUNTIME_DEBUG_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            reset_all();
            Self { _lock: lock }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl Drop for RuntimeDebugGuard {
        fn drop(&mut self) {
            reset_all();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn reset_all() {
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
    }
}

#[cfg(all(test, not(target_arch = "wasm32"), feature = "server"))]
mod tests {
    use super::*;

    #[test]
    fn start_from_lookup_allows_release_read_only_and_opt_in_control() {
        use std::collections::HashMap;

        let export_dir = test_support::TempDirGuard::new("env-export-dir");

        // Disabled or falsy toggles must never bind an IPC listener.
        for disabled_env in [
            HashMap::new(),
            HashMap::from([("DRAKI_DEVTOOLS", "0")]),
            HashMap::from([
                ("DRAKI_DEVTOOLS", "false"),
                ("DRAKI_DEVTOOLS_ENDPOINT", "   "),
            ]),
        ] {
            assert!(
                DevToolsSession::start_from_lookup(false, "gpui", "Disabled", "{}", |k| {
                    disabled_env.get(k).map(|s| (*s).to_string())
                })
                .is_none(),
                "expected no session for {disabled_env:?}"
            );
        }

        // Release build stays ReadOnly by default (including explicit falsy DRAKI_DEVTOOLS_CONTROL).
        let release_ro =
            HashMap::from([("DRAKI_DEVTOOLS", "1"), ("DRAKI_DEVTOOLS_CONTROL", "false")]);
        let ro_session =
            DevToolsSession::start_from_lookup(false, "gpui", "ReleaseRO", "{}", |k| {
                release_ro.get(k).map(|s| (*s).to_string())
            })
            .expect("release session starts in read_only mode");
        assert_eq!(ro_session.mode(), CapabilityMode::ReadOnly);
        assert!(ro_session.endpoint().starts_with("ipc://"));
        drop(ro_session);

        // Release build upgrades to Control mode when DRAKI_DEVTOOLS_CONTROL=1.
        let mut release_ctrl = HashMap::new();
        release_ctrl.insert("DRAKI_DEVTOOLS", "1");
        release_ctrl.insert("DRAKI_DEVTOOLS_CONTROL", "1");
        release_ctrl.insert(
            "DRAKI_DEVTOOLS_EXPORT_DIR",
            export_dir.path().to_str().expect("utf8 export dir"),
        );
        let ctrl_session =
            DevToolsSession::start_from_lookup(false, "gpui", "ReleaseCtrl", "{}", |k| {
                release_ctrl.get(k).map(|s| (*s).to_string())
            })
            .expect("release session with control opt-in");
        assert_eq!(ctrl_session.mode(), CapabilityMode::Control);
        assert_eq!(
            ctrl_session.hub().allowed_export_dir().as_path(),
            export_dir.path()
        );
        drop(ctrl_session);

        // Debug build defaults to Control mode.
        let mut debug_env = HashMap::new();
        debug_env.insert("DRAKI_DEVTOOLS", "1");
        let debug_session = DevToolsSession::start_from_lookup(true, "iced", "Debug", "{}", |k| {
            debug_env.get(k).map(|s| (*s).to_string())
        })
        .expect("debug session starts in control mode");
        assert_eq!(debug_session.mode(), CapabilityMode::Control);
        drop(debug_session);

        // Invalid endpoint URI scheme must fail cleanly with Err.
        let bind_err = DevToolsSession::start_on_endpoint(
            "invalid://bad-scheme",
            CapabilityMode::ReadOnly,
            "gpui",
            "BadEp",
            "{}",
        )
        .err()
        .expect("invalid endpoint scheme must return Err");
        assert!(!bind_err.to_string().is_empty());
    }

    #[test]
    fn session_starts_on_endpoint_and_auto_exports_trace_on_drop() {
        use std::collections::HashMap;

        let dir = test_support::TempDirGuard::new("session-autodrop");
        let out_path = dir.path().join("capture");
        let expected_path = dir.path().join("capture.draki-trace.json");
        let ep = security::default_ipc_endpoint("gpui");
        let env = HashMap::from([
            ("DRAKI_DEVTOOLS_ENDPOINT", ep.clone()),
            (
                "DRAKI_DEVTOOLS_RECORD_OUT",
                out_path.to_str().expect("utf8 out path").to_string(),
            ),
        ]);

        {
            let session = DevToolsSession::start_from_lookup(true, "gpui", "AutoDrop", "{}", |k| {
                env.get(k).cloned()
            })
            .expect("start session from DRAKI_DEVTOOLS_RECORD_OUT");
            assert_eq!(session.endpoint(), ep);
            assert!(
                session.hub().is_recording(),
                "DRAKI_DEVTOOLS_RECORD_OUT must auto-start recording"
            );
            session.hub().record_pointer_down(
                12.0,
                34.0,
                PointerButton::Left,
                Some("ok-btn".into()),
            );
        }

        let loaded = DrakiTraceBundle::load_from_path(&expected_path).expect("load auto trace");
        assert_eq!(loaded.engine, "gpui");
        assert_eq!(loaded.app_title, "AutoDrop");
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.events[0].target_node.as_deref(), Some("ok-btn"));

        // Empty recording must not create an empty file on drop.
        let empty_out = dir.path().join("empty.draki-trace.json");
        let ep2 = security::default_ipc_endpoint("gpui");
        let empty_env = HashMap::from([
            ("DRAKI_DEVTOOLS_ENDPOINT", ep2.clone()),
            (
                "DRAKI_DEVTOOLS_RECORD_OUT",
                empty_out.to_str().expect("utf8 empty path").to_string(),
            ),
        ]);
        {
            let session =
                DevToolsSession::start_from_lookup(true, "gpui", "EmptyDrop", "{}", |k| {
                    empty_env.get(k).cloned()
                })
                .expect("start empty auto-export session");
            assert_eq!(session.endpoint(), ep2);
            assert!(session.hub().is_recording());
        }
        assert!(!empty_out.exists());
    }

    #[test]
    fn start_from_lookup_with_build_id_loads_matching_codemap_and_flags_mismatch() {
        use std::collections::HashMap;

        let dir = test_support::TempDirGuard::new("session-codemap");
        let cm_path = dir.path().join("app.draki-codemap.json");
        std::fs::write(
            &cm_path,
            serde_json::json!({
                "version": 1,
                "buildId": "0011223344556677",
                "engine": "iced",
                "nodes": [
                    {
                        "uid": 1,
                        "id": "page:Home#0",
                        "scope": "page:Home",
                        "tag": "Column",
                        "componentStack": ["HomePage"],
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
        .expect("write codemap");

        let env = HashMap::from([
            ("DRAKI_DEVTOOLS", "1".to_string()),
            (
                "DRAKI_CODEMAP",
                cm_path.to_str().expect("utf8 path").to_string(),
            ),
        ]);
        let ok_session = DevToolsSession::start_from_lookup_with_build_id(
            false,
            "iced",
            "CodeMap OK",
            0x0011_2233_4455_6677,
            |k| env.get(k).cloned(),
        )
        .expect("session starts with matching codemap");
        assert_eq!(ok_session.mode(), CapabilityMode::ReadOnly);
        assert_eq!(ok_session.hub().codemap_status(), CodeMapStatus::Loaded);
        assert!(ok_session.hub().codemap().is_some());
        drop(ok_session);

        let mismatch_session = DevToolsSession::start_from_lookup_with_build_id(
            false,
            "iced",
            "CodeMap Stale",
            0x7766_5544_3322_1100,
            |k| env.get(k).cloned(),
        )
        .expect("session still starts on mismatch while recording status");
        assert_eq!(
            mismatch_session.hub().codemap_status(),
            CodeMapStatus::BuildIdMismatch {
                expected: 0x7766_5544_3322_1100,
                actual: 0x0011_2233_4455_6677,
            }
        );
        assert!(mismatch_session.hub().codemap().is_none());
    }

    #[test]
    fn release_read_only_fences_recording_overlay_auto_export_and_endpoints() {
        use std::collections::HashMap;

        let dir = test_support::TempDirGuard::new("release-ro-fence");
        let out_path = dir.path().join("blocked.draki-trace.json");

        // 1. In Release ReadOnly (no DRAKI_DEVTOOLS_CONTROL), recording/overlay env vars alone
        // must NOT start a session.
        for env in [
            HashMap::from([("DRAKI_DEVTOOLS_RECORD", "1".to_string())]),
            HashMap::from([("DRAKI_DEVTOOLS_OVERLAY", "1".to_string())]),
            HashMap::from([(
                "DRAKI_DEVTOOLS_RECORD_OUT",
                out_path.to_str().expect("utf8").to_string(),
            )]),
        ] {
            assert!(
                DevToolsSession::start_from_lookup(false, "gpui", "Blocked", "{}", |k| {
                    env.get(k).cloned()
                })
                .is_none(),
                "release read_only must ignore recording/overlay toggles: {env:?}"
            );
        }

        // 2. When DRAKI_DEVTOOLS=1 is also set in Release ReadOnly, recording & overlay stay off,
        // redaction is enabled, and dropping does NOT auto-export to DRAKI_DEVTOOLS_RECORD_OUT.
        {
            let env = HashMap::from([
                ("DRAKI_DEVTOOLS", "1".to_string()),
                ("DRAKI_DEVTOOLS_RECORD", "1".to_string()),
                ("DRAKI_DEVTOOLS_OVERLAY", "1".to_string()),
                (
                    "DRAKI_DEVTOOLS_RECORD_OUT",
                    out_path.to_str().expect("utf8").to_string(),
                ),
            ]);
            let session = DevToolsSession::start_from_lookup(false, "gpui", "ROFence", "{}", |k| {
                env.get(k).cloned()
            })
            .expect("release read_only session starts with DRAKI_DEVTOOLS=1");
            assert_eq!(session.mode(), CapabilityMode::ReadOnly);
            assert!(!session.hub().is_recording());
            assert!(!session.hub().is_overlay_enabled());
            assert!(session.hub().redact_sensitive());
            // Even if frames/events existed, auto_export_path is None so drop writes nothing.
            session.hub().start_recording(RecorderConfig::default());
            session
                .hub()
                .record_pointer_down(5.0, 5.0, PointerButton::Left, None);
        }
        assert!(
            !out_path.exists(),
            "release read_only must never auto-export on drop"
        );

        // 3. DRAKI_DEVTOOLS_EXPOSE_STATE=1 opts out of redaction while staying ReadOnly.
        {
            let env = HashMap::from([
                ("DRAKI_DEVTOOLS", "1".to_string()),
                ("DRAKI_DEVTOOLS_EXPOSE_STATE", "1".to_string()),
            ]);
            let session =
                DevToolsSession::start_from_lookup(false, "gpui", "ExposeState", "{}", |k| {
                    env.get(k).cloned()
                })
                .expect("release read_only session with expose_state");
            assert_eq!(session.mode(), CapabilityMode::ReadOnly);
            assert!(!session.hub().redact_sensitive());
        }

        // 4. Release + DRAKI_DEVTOOLS_CONTROL=1 lifts the fence and disables redaction.
        let allowed_out = dir.path().join("allowed.draki-trace.json");
        {
            let env = HashMap::from([
                ("DRAKI_DEVTOOLS_CONTROL", "1".to_string()),
                (
                    "DRAKI_DEVTOOLS_RECORD_OUT",
                    allowed_out.to_str().expect("utf8").to_string(),
                ),
            ]);
            let session =
                DevToolsSession::start_from_lookup(false, "gpui", "ReleaseCtrlRec", "{}", |k| {
                    env.get(k).cloned()
                })
                .expect("release control session starts from RECORD_OUT");
            assert_eq!(session.mode(), CapabilityMode::Control);
            assert!(session.hub().is_recording());
            assert!(!session.hub().redact_sensitive());
            session
                .hub()
                .record_pointer_down(10.0, 20.0, PointerButton::Left, None);
        }
        assert!(allowed_out.exists());

        // 5. Release endpoint validation refuses TCP/wildcard without opt-in and allows strict
        // loopback TCP with DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP=1.
        for bad_ep in ["tcp://0.0.0.0:0", "tcp://127.0.0.1:0", "0.0.0.0:9999"] {
            let env = HashMap::from([("DRAKI_DEVTOOLS_ENDPOINT", bad_ep.to_string())]);
            assert!(
                DevToolsSession::start_from_lookup(false, "gpui", "BadEp", "{}", |k| {
                    env.get(k).cloned()
                })
                .is_none(),
                "release session must refuse {bad_ep}"
            );
        }
        let wildcard_env = HashMap::from([
            ("DRAKI_DEVTOOLS_ENDPOINT", "tcp://0.0.0.0:0".to_string()),
            ("DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP", "1".to_string()),
        ]);
        assert!(
            DevToolsSession::start_from_lookup(false, "gpui", "Wildcard", "{}", |k| {
                wildcard_env.get(k).cloned()
            })
            .is_none(),
            "release session must refuse 0.0.0.0 even with DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP=1"
        );
        #[cfg(feature = "tcp")]
        {
            let loopback_env = HashMap::from([
                ("DRAKI_DEVTOOLS_ENDPOINT", "tcp://127.0.0.1:0".to_string()),
                ("DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP", "1".to_string()),
            ]);
            let loopback_session =
                DevToolsSession::start_from_lookup(false, "gpui", "Loopback", "{}", |k| {
                    loopback_env.get(k).cloned()
                })
                .expect("release session accepts loopback TCP with explicit opt-in");
            assert!(loopback_session.endpoint().starts_with("tcp://127.0.0.1:"));
        }
    }

    #[test]
    fn session_drop_never_hangs_on_stalled_auto_export_while_explicit_close_completes() {
        use std::collections::HashMap;
        use std::time::Instant;

        struct ReleaseOnDrop(flume::Sender<()>);
        impl Drop for ReleaseOnDrop {
            fn drop(&mut self) {
                let _ = self.0.try_send(());
            }
        }

        let dir = test_support::TempDirGuard::new("session-drop-bounded");

        // 1. Implicit Drop cancels auto-export within bounded budget instead of hanging UI thread.
        let stalled_out = dir.path().join("stalled-drop.draki-trace.json");
        let ep_drop = security::default_ipc_endpoint("gpui");
        let drop_env = HashMap::from([
            ("DRAKI_DEVTOOLS_ENDPOINT", ep_drop),
            (
                "DRAKI_DEVTOOLS_RECORD_OUT",
                stalled_out.to_str().expect("utf8 path").to_string(),
            ),
        ]);
        let session = DevToolsSession::start_from_lookup(true, "gpui", "BoundedDrop", "{}", |k| {
            drop_env.get(k).cloned()
        })
        .expect("start session for bounded drop test");
        session
            .hub()
            .record_pointer_down(15.0, 25.0, PointerButton::Left, Some("cta".into()));

        let hub_for_cleanup = Arc::clone(session.hub());
        let (entered_tx, entered_rx) = flume::bounded(1);
        let (release_tx, release_rx) = flume::bounded(1);
        let _guard = ReleaseOnDrop(release_tx.clone());
        let blocker = hub_for_cleanup
            .export_coordinator()
            .submit_exclusive(None, move |_cancel| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(10));
                Ok(())
            })
            .expect("occupy export coordinator");
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("blocker running on export worker");

        let drop_start = Instant::now();
        drop(session);
        let drop_elapsed = drop_start.elapsed();
        assert!(
            drop_elapsed < Duration::from_millis(1200),
            "DevToolsSession::drop must complete within bounded time, took {drop_elapsed:?}"
        );

        let _ = release_tx.try_send(());
        blocker.wait().expect("blocker finished");
        assert!(
            hub_for_cleanup
                .export_coordinator()
                .wait_for_idle(Duration::from_secs(2))
        );
        assert!(
            !stalled_out.exists(),
            "cancelled timed-out Drop auto-export must not write stale artifact afterwards"
        );

        // 2. Explicit close() and close_async() wait deterministically past Drop's 200ms budget
        // and shut down their embedded JSON-RPC servers.
        let close_out = dir.path().join("explicit-close.draki-trace.json");
        let ep_close = security::default_ipc_endpoint("gpui");
        let close_env = HashMap::from([
            ("DRAKI_DEVTOOLS_ENDPOINT", ep_close.clone()),
            (
                "DRAKI_DEVTOOLS_RECORD_OUT",
                close_out.to_str().expect("utf8 path").to_string(),
            ),
        ]);
        let close_session =
            DevToolsSession::start_from_lookup(true, "gpui", "ExplicitClose", "{}", |k| {
                close_env.get(k).cloned()
            })
            .expect("start session for explicit close()");
        let bound_close_ep = close_session.endpoint().to_string();
        close_session.hub().record_pointer_down(
            42.0,
            64.0,
            PointerButton::Right,
            Some("finish-btn".into()),
        );
        let (c_entered_tx, c_entered_rx) = flume::bounded(1);
        let (c_release_tx, c_release_rx) = flume::bounded(1);
        let _c_guard = ReleaseOnDrop(c_release_tx.clone());
        let slow_job = close_session
            .hub()
            .export_coordinator()
            .submit_exclusive(None, move |_cancel| {
                let _ = c_entered_tx.send(());
                let _ = c_release_rx.recv_timeout(Duration::from_secs(5));
                Ok(())
            })
            .expect("submit slow precursor job");
        c_entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("slow precursor running");

        let (close_ready_tx, close_ready_rx) = flume::bounded(1);
        let (close_done_tx, close_done_rx) = flume::bounded(1);
        let close_thread = std::thread::spawn(move || {
            let _ = close_ready_tx.send(());
            let _ = close_done_tx.send(close_session.close());
        });
        close_ready_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("close thread scheduled");
        assert!(
            matches!(
                close_done_rx.recv_timeout(SESSION_DROP_EXPORT_TIMEOUT + Duration::from_millis(80)),
                Err(flume::RecvTimeoutError::Timeout)
            ),
            "explicit close() must remain waiting past SESSION_DROP_EXPORT_TIMEOUT while precursor runs"
        );
        let _ = c_release_tx.try_send(());
        let saved = close_done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("close() finishes after precursor releases")
            .expect("explicit close() succeeds")
            .expect("close() exported trace path");
        close_thread.join().expect("join close thread");
        slow_job.wait().expect("precursor ok");
        assert_eq!(saved, close_out);
        let loaded = DrakiTraceBundle::load_from_path(&close_out).expect("load closed trace");
        assert_eq!(loaded.app_title, "ExplicitClose");
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.events[0].target_node.as_deref(), Some("finish-btn"));

        // 3. Explicit close_async() also waits past Drop's 200ms budget and tears down RPC.
        let async_out = dir.path().join("explicit-close-async.draki-trace.json");
        let ep_async = security::default_ipc_endpoint("iced");
        let async_env = HashMap::from([
            ("DRAKI_DEVTOOLS_ENDPOINT", ep_async.clone()),
            (
                "DRAKI_DEVTOOLS_RECORD_OUT",
                async_out.to_str().expect("utf8 path").to_string(),
            ),
        ]);
        let async_session =
            DevToolsSession::start_from_lookup(true, "iced", "AsyncClose", "{}", |k| {
                async_env.get(k).cloned()
            })
            .expect("start session for close_async()");
        let bound_async_ep = async_session.endpoint().to_string();
        async_session.hub().record_pointer_down(
            8.0,
            12.0,
            PointerButton::Left,
            Some("async-btn".into()),
        );
        let (a_entered_tx, a_entered_rx) = flume::bounded(1);
        let (a_release_tx, a_release_rx) = flume::bounded(1);
        let _a_guard = ReleaseOnDrop(a_release_tx.clone());
        let async_slow_job = async_session
            .hub()
            .export_coordinator()
            .submit_exclusive(None, move |_cancel| {
                let _ = a_entered_tx.send(());
                let _ = a_release_rx.recv_timeout(Duration::from_secs(5));
                Ok(())
            })
            .expect("submit async precursor job");
        a_entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("async precursor running");

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        assert!(
            rt.block_on(xidl_jsonrpc::connect(&bound_close_ep)).is_err(),
            "close() must shut down embedded IPC server"
        );

        let mut close_fut = Box::pin(async_session.close_async());
        assert!(
            rt.block_on(async {
                tokio::time::timeout(
                    SESSION_DROP_EXPORT_TIMEOUT + Duration::from_millis(80),
                    &mut close_fut,
                )
                .await
                .is_err()
            }),
            "close_async() must remain pending past SESSION_DROP_EXPORT_TIMEOUT while precursor runs"
        );
        let _ = a_release_tx.try_send(());
        let saved_async = rt
            .block_on(close_fut)
            .expect("close_async succeeds")
            .expect("close_async exported path");
        async_slow_job.wait().expect("async precursor ok");
        assert_eq!(saved_async, async_out);
        assert!(
            rt.block_on(xidl_jsonrpc::connect(&bound_async_ep)).is_err(),
            "close_async() must shut down embedded IPC server"
        );
        let async_bundle =
            DrakiTraceBundle::load_from_path(&async_out).expect("load close_async trace");
        assert_eq!(async_bundle.app_title, "AsyncClose");
        assert_eq!(async_bundle.events.len(), 1);
    }

    #[test]
    fn session_caches_metadata_without_server_unwrap_and_closes_ipc_synchronously() {
        use std::future::Future;
        use std::path::Path;
        use std::task::{Context, Poll, Waker};

        struct IpcEndpointGuard {
            uri: String,
            #[cfg(unix)]
            sock_path: PathBuf,
        }

        impl IpcEndpointGuard {
            fn new(tag: &str) -> Self {
                let uri = security::default_ipc_endpoint(tag);
                #[cfg(unix)]
                let sock_path =
                    PathBuf::from(uri.strip_prefix("ipc://").expect("unix ipc endpoint"));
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

        impl Drop for IpcEndpointGuard {
            fn drop(&mut self) {
                #[cfg(unix)]
                let _ = std::fs::remove_file(&self.sock_path);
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

        let ep1 = IpcEndpointGuard::new("gpui-cached");
        let build_id = 0x55AA_1234_9900_CAFE_u64;
        let mut session = DevToolsSession::start_on_endpoint_with_build_id(
            ep1.as_str(),
            CapabilityMode::ReadOnly,
            "gpui",
            "CachedSession",
            build_id,
        )
        .expect("start explicit session with build_id");
        let bound1 = session.endpoint().to_string();
        let lease1 = session
            .server
            .as_ref()
            .expect("active server")
            .instance_registry_path()
            .expect("ipc discovery lease")
            .to_path_buf();
        assert!(lease1.exists());
        assert_eq!(session.mode(), CapabilityMode::ReadOnly);
        assert_eq!(session.hub().build_id(), build_id);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(async {
            let client = rpc::StateApiClient::builder()
                .with_endpoint(&bound1)
                .build()
                .await
                .expect("connect state client");
            let health = rpc::StateApi::health(&client).await.expect("health");
            assert_eq!(health.build_id, build_id);
            assert_eq!(health.mode, "read_only");
            assert_eq!(health.app_title, "CachedSession");
            client.close().await.expect("close client");
        });

        // 1. Mid-teardown state (`session.server == None`): verify `shutdown_inner(false)` BEFORE
        //    dropping `taken_server` so `DevToolsServer::drop` (`shutdown_inner(true)`) cannot mask it.
        let mut taken_server = session.server.take().expect("active server");
        taken_server.shutdown_inner(false);
        assert!(
            !lease1.exists() && taken_server.instance_registry_path().is_none(),
            "shutdown_inner(false) must remove the discovery lease file before Drop"
        );
        #[cfg(unix)]
        assert!(
            !Path::new(bound1.strip_prefix("ipc://").expect("ipc uri")).exists(),
            "shutdown_inner(false) must unlink the Unix socket file, not merely close the fd"
        );

        let err_after_shutdown = rt
            .block_on(xidl_jsonrpc::connect(&bound1))
            .err()
            .expect("IPC endpoint must reject connections after shutdown_inner(false)");
        assert!(
            matches!(
                err_after_shutdown.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ),
            "unexpected connect error after shutdown_inner(false): {err_after_shutdown:?}"
        );

        assert_eq!(session.endpoint(), bound1);
        assert_eq!(session.mode(), CapabilityMode::ReadOnly);
        assert_eq!(session.hub().build_id(), build_id);
        let hub1 = Arc::clone(session.hub());
        assert_eq!(session.close(), Ok(None));
        drop(taken_server);

        // Verify `close_async()` is equally unwrap-free when `server` is already `None`.
        let orphan_async = DevToolsSession {
            server: None,
            hub: hub1,
            endpoint: bound1.clone(),
            mode: CapabilityMode::ReadOnly,
            auto_export_path: None,
        };
        assert_eq!(orphan_async.endpoint(), bound1);
        assert_eq!(rt.block_on(orphan_async.close_async()), Ok(None));

        // 2. `close_async()` unbinds IPC and removes lease synchronously on its FIRST poll while
        //    an active client connection is still open and draining on the worker thread.
        let ep2 = IpcEndpointGuard::new("iced-async-sync");
        let session2 = DevToolsSession::start_on_endpoint(
            ep2.as_str(),
            CapabilityMode::ReadOnly,
            "iced",
            "AsyncSyncClose",
            "{}",
        )
        .expect("start session for close_async first-poll check");
        let bound2 = session2.endpoint().to_string();
        let lease2 = session2
            .server
            .as_ref()
            .expect("active server")
            .instance_registry_path()
            .expect("ipc discovery lease")
            .to_path_buf();
        let hub2 = Arc::clone(session2.hub());
        rt.block_on(async {
            let active_client = rpc::StateApiClient::builder()
                .with_endpoint(&bound2)
                .build()
                .await
                .expect("open active client session");
            let _ = rpc::StateApi::health(&active_client)
                .await
                .expect("health before close_async");

            let mut cx = Context::from_waker(Waker::noop());
            let mut close_fut = Box::pin(session2.close_async());
            let first_poll = close_fut.as_mut().poll(&mut cx);

            assert!(
                !lease2.exists(),
                "close_async() must unpublish discovery lease synchronously on first poll"
            );
            #[cfg(unix)]
            assert!(
                !Path::new(bound2.strip_prefix("ipc://").expect("ipc uri")).exists(),
                "close_async() must unlink Unix socket synchronously on first poll while client drains"
            );
            let err = xidl_jsonrpc::connect(&bound2)
                .await
                .err()
                .expect("IPC endpoint must reject new connections immediately on first poll");
            assert!(
                is_closed_ipc_err(&err),
                "unexpected connect error during close_async() drain: {err:?}"
            );

            let _ = active_client.close().await;
            drop(active_client);
            let close_res = match first_poll {
                Poll::Ready(res) => res,
                Poll::Pending => close_fut.await,
            };
            assert_eq!(close_res, Ok(None));

            let post_close_err = xidl_jsonrpc::connect(&bound2)
                .await
                .err()
                .expect("IPC endpoint remains closed after client closes");
            assert!(matches!(
                post_close_err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ));
        });
        assert!(!hub2.is_active());

        // 3. Explicit `drop(session)` on `start_on_endpoint` unlinks socket + lease and deactivates hub.
        let ep3 = IpcEndpointGuard::new("iced-drop-sync");
        let session3 = DevToolsSession::start_on_endpoint(
            ep3.as_str(),
            CapabilityMode::ReadOnly,
            "iced",
            "DropSyncClose",
            "{}",
        )
        .expect("start explicit session");
        let bound3 = session3.endpoint().to_string();
        let lease3 = session3
            .server
            .as_ref()
            .expect("active server")
            .instance_registry_path()
            .expect("ipc discovery lease")
            .to_path_buf();
        let hub3 = Arc::clone(session3.hub());
        assert!(hub3.is_active());
        drop(session3);
        assert!(!hub3.is_active());
        assert!(!lease3.exists());
        #[cfg(unix)]
        assert!(
            !Path::new(bound3.strip_prefix("ipc://").expect("ipc uri")).exists(),
            "DevToolsSession::drop must unlink Unix socket file"
        );

        let err_after_drop = rt
            .block_on(xidl_jsonrpc::connect(&bound3))
            .err()
            .expect("IPC endpoint must reject connections after DevToolsSession::drop");
        assert!(
            matches!(
                err_after_drop.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ),
            "unexpected connect error after DevToolsSession::drop: {err_after_drop:?}"
        );
    }
}
