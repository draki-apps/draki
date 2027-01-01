//! Embedded JSON-RPC 2.0 DevTools IPC server and runtime hub for Draki applications.

pub mod codemap;
pub mod compositor;
pub mod hub;
pub mod macos_input;
pub mod protocol;
pub mod recorder;
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::all, dead_code, unused_imports, non_snake_case)]
#[path = "gen.rs"]
pub mod rpc;
pub mod security;
#[cfg(not(target_arch = "wasm32"))]
pub mod server;

use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::Arc;

pub use codemap::{
    CODEMAP_SCHEMA_VERSION, CodeMap, CodeMapError, CodeMapNode, CodeMapRoute,
    CodeMapSourceLocation, CodeMapStatus, LAYOUT_ANOMALY_EPSILON, MAX_CODEMAP_BYTES,
    WindowInspectInput, build_inspect_snapshot, format_build_id_hex, format_fallback_node_id,
    parse_build_id_hex, parse_uid_from_node_id, read_safe_codemap_file,
};
pub use compositor::{
    VideoFormat, cached_ffmpeg_available, composite_pointer_overlay, decode_png_to_rgba,
    downsample_rgba, encode_rgba_to_png, export_video_with_ffmpeg, is_ffmpeg_available,
    warm_ffmpeg_availability_async,
};
pub use hub::{
    COMMAND_CHANNEL_CAPACITY, DevToolsHub, FrameNodeGuard, InspectError, LivePollerGuard,
    MAX_ACTION_LOG_ENTRIES, PendingScreenshotRequest, ScreenshotRequestError,
};
pub use protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsInputEvent, DevToolsSnapshot, InspectNode,
    InspectSnapshot, LayoutAnomaly, LiveNodeBounds, LiveNodesSnapshot, LiveWindowInfo,
    LiveWindowsSnapshot, PerfSummary, RouterSnapshot, SourceLocation, StyleOverride,
    ThemeSnapshot, parse_hex_rgba, parse_pointer_button,
};
pub use recorder::{
    ClickRipple, DrakiTraceBundle, EnvRecordSettings, KEY_BADGE_LIFETIME_MS, KeyBadge,
    LivePointerTrailState, PointerButton, RIPPLE_LIFETIME_MS, RecordedFrame, RecordedInputEvent,
    RecordedInputKind, RecorderConfig, RecorderStatusSnapshot, RetainPolicy, TRAIL_LIFETIME_MS,
    TestRecordOptions, TestRecorderGuard, TrailPoint, build_overlay_at_time,
};
pub use security::{CapabilityMode, default_export_dir};
#[cfg(not(target_arch = "wasm32"))]
pub use security::{default_ipc_dir, default_ipc_endpoint};
#[cfg(not(target_arch = "wasm32"))]
pub use server::{
    DevToolsServer, ERR_CODEMAP_ERROR, ERR_CODEMAP_MISMATCH, ERR_EXPORT_FAILED,
    ERR_SCREENSHOT_UNAVAILABLE, ERR_WINDOW_NOT_FOUND,
};

/// Active DevTools server session owned by the running Draki application shell.
#[cfg(not(target_arch = "wasm32"))]
pub struct DevToolsSession {
    server: DevToolsServer,
    auto_export_path: Option<PathBuf>,
}

/// WebAssembly stub session (no embedded IPC server on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub struct DevToolsSession {
    hub: Arc<DevToolsHub>,
}

#[cfg(target_arch = "wasm32")]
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
            "embedded DevTools IPC server is unavailable on wasm32",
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
            "embedded DevTools IPC server is unavailable on wasm32",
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
}

#[cfg(not(target_arch = "wasm32"))]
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
        let env_record = EnvRecordSettings::from_lookup(&get);

        if !flag_enabled && endpoint_env.is_none() && !env_record.auto_start && !env_record.overlay
        {
            return None;
        }

        let allow_control =
            get("DRAKI_DEVTOOLS_CONTROL").is_some_and(|v| security::is_truthy_env(&v));
        let mode = CapabilityMode::resolve(is_debug_build, allow_control);
        let endpoint = match endpoint_env {
            Some(ep) => ep,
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
        Some(Self {
            server,
            auto_export_path: env_record.output_path,
        })
    }

    /// Explicitly starts a DevTools JSON-RPC server on `endpoint` with `mode` and compact `build_id`.
    pub fn start_on_endpoint_with_build_id(
        endpoint: &str,
        mode: CapabilityMode,
        engine: &str,
        app_title: &str,
        build_id: u64,
    ) -> io::Result<Self> {
        let hub = DevToolsHub::with_build_id(engine, app_title, build_id);
        let _ = hub.load_codemap_from_env();
        let server = DevToolsServer::start_with_mode(endpoint, hub, mode)?;
        Ok(Self {
            server,
            auto_export_path: None,
        })
    }

    /// Explicitly starts a DevTools JSON-RPC server on `endpoint` with `mode`.
    pub fn start_on_endpoint(
        endpoint: &str,
        mode: CapabilityMode,
        engine: &str,
        app_title: &str,
        manifest_json: &str,
    ) -> io::Result<Self> {
        let hub = DevToolsHub::new(engine, app_title, manifest_json);
        let server = DevToolsServer::start_with_mode(endpoint, hub, mode)?;
        Ok(Self {
            server,
            auto_export_path: None,
        })
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        self.server.hub()
    }

    pub fn endpoint(&self) -> &str {
        self.server.endpoint()
    }

    pub fn mode(&self) -> CapabilityMode {
        self.server.mode()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for DevToolsSession {
    fn drop(&mut self) {
        let Some(ref raw_path) = self.auto_export_path else {
            return;
        };
        let status = self.server.hub().recorder_status();
        if status.frame_count == 0 && status.event_count == 0 {
            return;
        }
        let (format, target) = recorder::resolve_auto_export_target(raw_path);
        match self
            .server
            .hub()
            .export_recording_to_local_path(format, &target, true)
        {
            Ok(saved) => eprintln!(
                "[draki-devtools] Auto-exported recording to {}",
                saved.display()
            ),
            Err(err) => eprintln!(
                "[draki-devtools] Auto-export to {} failed: {err}",
                target.display()
            ),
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
                .expect("runtime debug test lock poisoned");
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

#[cfg(all(test, not(target_arch = "wasm32")))]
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
        let release_ro = HashMap::from([
            ("DRAKI_DEVTOOLS", "1"),
            ("DRAKI_DEVTOOLS_CONTROL", "false"),
        ]);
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
            let session =
                DevToolsSession::start_from_lookup(true, "gpui", "AutoDrop", "{}", |k| {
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
}
