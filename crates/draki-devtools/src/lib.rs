//! Embedded HTTP + WebSocket DevTools server and single-file Web UI for Draki applications.

pub mod compositor;
pub mod hub;
pub mod macos_input;
pub mod protocol;
pub mod recorder;
pub mod security;
#[cfg(not(target_arch = "wasm32"))]
pub mod server;
#[cfg(not(target_arch = "wasm32"))]
pub mod ws;

use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::Arc;

pub use compositor::{
    VideoFormat, cached_ffmpeg_available, composite_pointer_overlay, decode_png_to_rgba,
    downsample_rgba, encode_rgba_to_png, export_video_with_ffmpeg, is_ffmpeg_available,
    warm_ffmpeg_availability_async,
};
pub use hub::{
    COMMAND_CHANNEL_CAPACITY, DevToolsHub, LivePollerGuard, MAX_ACTION_LOG_ENTRIES,
    PendingScreenshotRequest, ScreenshotRequestError,
};
pub use protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsInputEvent, DevToolsSnapshot, LiveNodeBounds,
    LiveNodesSnapshot, LiveWindowInfo, LiveWindowsSnapshot, PerfSummary, RouterSnapshot,
    StyleOverride, ThemeSnapshot, parse_hex_rgba, parse_pointer_button,
};
pub use recorder::{
    ClickRipple, DrakiTraceBundle, EnvRecordSettings, KEY_BADGE_LIFETIME_MS, KeyBadge,
    LivePointerTrailState, PointerButton, RIPPLE_LIFETIME_MS, RecordedFrame, RecordedInputEvent,
    RecordedInputKind, RecorderConfig, RecorderStatusSnapshot, RetainPolicy, TRAIL_LIFETIME_MS,
    TestRecordOptions, TestRecorderGuard, TrailPoint, build_overlay_at_time,
};
pub use security::{default_export_dir, should_start_from_env};
#[cfg(not(target_arch = "wasm32"))]
pub use server::DevToolsServer;

#[cfg(not(target_arch = "wasm32"))]
const DEFAULT_DEVTOOLS_PORT: u16 = 9229;
#[cfg(not(target_arch = "wasm32"))]
const PORT_FALLBACK_SPAN: u16 = 10;

/// Active DevTools server session owned by the running Draki application shell.
#[cfg(not(target_arch = "wasm32"))]
pub struct DevToolsSession {
    server: DevToolsServer,
    auto_export_path: Option<PathBuf>,
}

/// WebAssembly stub session (no embedded TCP/WebSocket server on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub struct DevToolsSession {
    hub: Arc<DevToolsHub>,
}

#[cfg(target_arch = "wasm32")]
impl DevToolsSession {
    pub fn start_from_env(_engine: &str, _app_title: &str, _manifest_json: &str) -> Option<Self> {
        None
    }

    pub fn start_on_port(
        _port: u16,
        _engine: &str,
        _app_title: &str,
        _manifest_json: &str,
    ) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "embedded DevTools TCP server is unavailable on wasm32",
        ))
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        &self.hub
    }

    pub fn port(&self) -> u16 {
        0
    }

    pub fn url(&self) -> String {
        String::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl DevToolsSession {
    /// Starts a DevTools session when `DRAKI_DEVTOOLS` is truthy (`1`/`true`/`yes`),
    /// `DRAKI_DEVTOOLS_PORT` is set, or any recording/overlay environment toggle
    /// (`DRAKI_DEVTOOLS_RECORD`, `DRAKI_DEVTOOLS_RECORD_OUT`, `DRAKI_DEVTOOLS_OVERLAY`) is active.
    ///
    /// In release builds (`!cfg!(debug_assertions)`), returns `None` unless
    /// `DRAKI_DEVTOOLS_ALLOW_RELEASE` is explicitly truthy (`1`/`true`/`yes`). If
    /// `DRAKI_DEVTOOLS_TOKEN` is set to a non-empty value, HTTP API and WebSocket endpoints
    /// require bearer/query token authentication.
    ///
    /// Falls back through ports `9229..=9239` and finally an ephemeral port if the default port is
    /// already in use.
    pub fn start_from_env(engine: &str, app_title: &str, manifest_json: &str) -> Option<Self> {
        Self::start_from_lookup(
            cfg!(debug_assertions),
            engine,
            app_title,
            manifest_json,
            |key| std::env::var(key).ok(),
        )
    }

    pub(crate) fn start_from_lookup(
        is_debug_build: bool,
        engine: &str,
        app_title: &str,
        manifest_json: &str,
        get: impl Fn(&str) -> Option<String>,
    ) -> Option<Self> {
        let allow_release =
            get("DRAKI_DEVTOOLS_ALLOW_RELEASE").is_some_and(|v| security::is_truthy_env(&v));
        if !should_start_from_env(is_debug_build, allow_release) {
            return None;
        }

        let port_env = get("DRAKI_DEVTOOLS_PORT")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let flag_enabled = get("DRAKI_DEVTOOLS").is_some_and(|v| security::is_truthy_env(&v));
        let env_record = EnvRecordSettings::from_lookup(&get);

        if !flag_enabled && port_env.is_none() && !env_record.auto_start && !env_record.overlay {
            return None;
        }

        let auth_token = get("DRAKI_DEVTOOLS_TOKEN")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let preferred_port = port_env
            .as_deref()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(DEFAULT_DEVTOOLS_PORT);

        let hub = DevToolsHub::new(engine, app_title, manifest_json);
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

        let server = bind_with_fallback(preferred_port, hub, auth_token).ok()?;
        eprintln!(
            "[draki-devtools] DevTools ready at http://127.0.0.1:{}",
            server.port()
        );
        Some(Self {
            server,
            auto_export_path: env_record.output_path,
        })
    }

    pub fn start_on_port(
        port: u16,
        engine: &str,
        app_title: &str,
        manifest_json: &str,
    ) -> io::Result<Self> {
        let hub = DevToolsHub::new(engine, app_title, manifest_json);
        let server = DevToolsServer::start(port, hub)?;
        Ok(Self {
            server,
            auto_export_path: None,
        })
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        self.server.hub()
    }

    pub fn port(&self) -> u16 {
        self.server.port()
    }

    pub fn url(&self) -> String {
        self.server.url()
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

#[cfg(not(target_arch = "wasm32"))]
fn bind_with_fallback(
    preferred_port: u16,
    hub: Arc<DevToolsHub>,
    auth_token: Option<String>,
) -> io::Result<DevToolsServer> {
    if preferred_port == 0 {
        return DevToolsServer::start_with_token(0, hub, auth_token);
    }

    let end_port = preferred_port.saturating_add(PORT_FALLBACK_SPAN);
    let mut last_err = None;
    for candidate in preferred_port..=end_port {
        match DevToolsServer::start_with_token(candidate, Arc::clone(&hub), auth_token.clone()) {
            Ok(server) => return Ok(server),
            Err(err) => last_err = Some(err),
        }
    }

    DevToolsServer::start_with_token(0, hub, auth_token).map_err(|err| last_err.unwrap_or(err))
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
    fn start_from_lookup_enforces_release_gate_and_wires_env_auth_token() {
        use std::collections::HashMap;
        use std::io::{Read as _, Write as _};
        use std::net::TcpStream;
        use std::time::Duration;

        let exchange = |port: u16, req: &str| -> (u16, String, String) {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .expect("timeout");
            stream.write_all(req.as_bytes()).expect("write");
            stream.flush().expect("flush");
            let mut raw = Vec::new();
            stream.read_to_end(&mut raw).expect("read");
            let split = raw
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .expect("http header separator");
            let head = String::from_utf8_lossy(&raw[..split]).into_owned();
            let status = head
                .lines()
                .next()
                .expect("status line")
                .split_whitespace()
                .nth(1)
                .expect("status code")
                .parse()
                .expect("u16 status");
            let body = String::from_utf8(raw[split + 4..].to_vec()).expect("utf8 body");
            (status, head, body)
        };

        // Release build denies startup when DRAKI_DEVTOOLS_ALLOW_RELEASE is unset.
        let mut release_denied = HashMap::new();
        release_denied.insert("DRAKI_DEVTOOLS", "1");
        release_denied.insert("DRAKI_DEVTOOLS_PORT", "0");
        assert!(
            DevToolsSession::start_from_lookup(false, "gpui", "Denied", "{}", |k| {
                release_denied.get(k).map(|s| (*s).to_string())
            })
            .is_none()
        );

        // Release build starts when DRAKI_DEVTOOLS_ALLOW_RELEASE=1 and wires DRAKI_DEVTOOLS_TOKEN.
        let mut release_allowed = HashMap::new();
        release_allowed.insert("DRAKI_DEVTOOLS", "1");
        release_allowed.insert("DRAKI_DEVTOOLS_PORT", "0");
        release_allowed.insert("DRAKI_DEVTOOLS_ALLOW_RELEASE", "1");
        release_allowed.insert("DRAKI_DEVTOOLS_TOKEN", "env-wired-secret");
        let session = DevToolsSession::start_from_lookup(false, "gpui", "Allowed", "{}", |k| {
            release_allowed.get(k).map(|s| (*s).to_string())
        })
        .expect("release session with explicit allow flag");
        let port = session.port();

        let (status, head, body) = exchange(
            port,
            &format!("GET /api/snapshot HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 401);
        assert!(
            head.contains("WWW-Authenticate: Bearer realm=\"draki-devtools\""),
            "missing WWW-Authenticate header: {head}"
        );
        let err_json: serde_json::Value = serde_json::from_str(&body).expect("401 json");
        assert_eq!(err_json["error"], "unauthorized");

        let (status, _, body) = exchange(
            port,
            &format!(
                "GET /api/snapshot HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Authorization: Bearer env-wired-secret\r\n\r\n"
            ),
        );
        assert_eq!(status, 200);
        let snap: DevToolsSnapshot = serde_json::from_str(&body).expect("200 snapshot json");
        assert_eq!(snap.engine, "gpui");
        assert_eq!(snap.app_title, "Allowed");
        drop(session);

        // Debug build starts without DRAKI_DEVTOOLS_ALLOW_RELEASE and wires DRAKI_DEVTOOLS_EXPORT_DIR.
        let export_dir = test_support::TempDirGuard::new("env-export-dir");
        release_denied.insert(
            "DRAKI_DEVTOOLS_EXPORT_DIR",
            export_dir.path().to_str().expect("utf8 export dir"),
        );
        let debug_session = DevToolsSession::start_from_lookup(true, "iced", "Debug", "{}", |k| {
            release_denied.get(k).map(|s| (*s).to_string())
        })
        .expect("debug session starts from DRAKI_DEVTOOLS=1");
        assert_ne!(debug_session.port(), 0);
        assert_eq!(
            debug_session.hub().allowed_export_dir().as_path(),
            export_dir.path()
        );
    }

    #[test]
    fn session_starts_on_ephemeral_port_and_exposes_url_and_hub() {
        let session =
            DevToolsSession::start_on_port(0, "iced", "Session Test", "{}").expect("start session");
        assert_ne!(session.port(), 0);
        assert_eq!(
            session.url(),
            format!("http://127.0.0.1:{}", session.port())
        );
        assert_eq!(session.hub().snapshot().app_title, "Session Test");
    }

    #[test]
    fn session_auto_exports_trace_on_drop_when_configured() {
        let dir = test_support::TempDirGuard::new("session-autodrop");
        let out_path = dir.path().join("capture");
        let expected_path = dir.path().join("capture.draki-trace.json");

        {
            let mut session =
                DevToolsSession::start_on_port(0, "gpui", "AutoDrop", "{}").expect("start session");
            session.auto_export_path = Some(out_path);
            session.hub().start_recording(RecorderConfig::default());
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
        assert_eq!(
            loaded.events[0].event,
            RecordedInputKind::PointerDown {
                x: 12.0,
                y: 34.0,
                button: PointerButton::Left,
                click_index: 1,
            }
        );

        // Empty recording (0 frames and 0 events) must not create an empty file on drop.
        let empty_out = dir.path().join("empty.draki-trace.json");
        {
            let mut session = DevToolsSession::start_on_port(0, "gpui", "EmptyDrop", "{}")
                .expect("start session");
            session.auto_export_path = Some(empty_out.clone());
            session.hub().start_recording(RecorderConfig::default());
        }
        assert!(!empty_out.exists());
    }
}
