//! Screen, window, and web canvas capture plugin for Draki applications.

mod backend;
mod image_ops;

#[cfg(not(target_arch = "wasm32"))]
use std::io::Write as _;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Component;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(not(target_arch = "wasm32"))]
use draki_runtime::PluginTaskWorker;
#[cfg(not(target_arch = "wasm32"))]
use draki_runtime::mock_io;
use draki_runtime::mock_io::MockIoHub;
use draki_runtime::{
    AppHandle, BootContext, DrakiPlugin, EngineKind, PluginBundleMetadata, SystemEvent,
    TargetPlatform,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[cfg(not(target_arch = "wasm32"))]
pub use backend::XcapBackend;
pub use backend::{
    CaptureBackend, MOCK_MONITOR_ID, MOCK_WINDOW_ID, MockIoCaptureBackend, WebCanvasCaptureBackend,
};
pub use image_ops::{CapturedImage, MonitorInfo, WindowCaptureInfo};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "screenshot";

/// Default macOS `NSScreenCaptureUsageDescription` plist message.
pub const DEFAULT_PERMISSION_REASON: &str =
    "This application captures screen content for screenshots.";

/// Maximum permitted capture width or height in pixels (16,384 px).
pub const MAX_CAPTURE_DIMENSION: u32 = 16_384;

/// Maximum permitted raw RGBA buffer size in bytes (256 MiB).
pub const MAX_CAPTURE_RGBA_BYTES: usize = 256 * 1024 * 1024;

/// Maximum permitted byte length for an event-dispatched screenshot output path payload.
pub const MAX_OUTPUT_PATH_PAYLOAD_BYTES: usize = 4096;

/// Typed errors returned by screenshot enumeration, capture, cropping, and encoding.
#[derive(Debug, Error)]
pub enum ScreenshotError {
    #[error("no monitors available for capture")]
    NoMonitors,

    #[error("monitor with id {id} was not found")]
    MonitorNotFound { id: u32 },

    #[error("window with id {id} was not found")]
    WindowNotFound { id: u32 },

    #[error("screen capture permission denied")]
    PermissionDenied,

    #[error(
        "invalid crop region ({x}, {y}, {width}x{height}) for {image_width}x{image_height} image"
    )]
    InvalidCropRegion {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        image_width: u32,
        image_height: u32,
    },

    #[error("failed to encode captured image: {0}")]
    EncodeFailed(String),

    #[error("I/O error while saving screenshot: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid screenshot output path: {0}")]
    InvalidOutputPath(String),

    #[error("screen capture failed: {0}")]
    CaptureFailed(String),
}

/// Cloneable, runtime-agnostic handle for performing screen and window captures from any thread.
#[derive(Clone)]
pub struct ScreenshotClient {
    backend: Arc<dyn CaptureBackend>,
}

impl ScreenshotClient {
    pub fn new(backend: Arc<dyn CaptureBackend>) -> Self {
        Self { backend }
    }

    pub fn has_screen_permission(&self) -> bool {
        self.backend.has_screen_permission()
    }

    pub fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
        self.backend.list_monitors()
    }

    pub fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
        self.backend.list_windows()
    }

    pub fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
        if !self.backend.has_screen_permission() {
            return Err(ScreenshotError::PermissionDenied);
        }
        self.backend.capture_monitor(monitor_id)
    }

    /// Captures the primary monitor, falling back to the first enumerated monitor if none is marked primary.
    pub fn capture_primary(&self) -> Result<CapturedImage, ScreenshotError> {
        if !self.backend.has_screen_permission() {
            return Err(ScreenshotError::PermissionDenied);
        }
        let monitors = self.backend.list_monitors()?;
        let selected = monitors
            .iter()
            .find(|monitor| monitor.is_primary)
            .or_else(|| monitors.first())
            .ok_or(ScreenshotError::NoMonitors)?;
        self.backend.capture_monitor(selected.id)
    }

    /// Captures the primary monitor and writes the PNG-encoded output to `path`.
    pub fn capture_primary_to_file(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<CapturedImage, ScreenshotError> {
        let captured = self.capture_primary()?;
        captured.save_png(path)?;
        Ok(captured)
    }

    /// Captures the window matching `window_id`.
    pub fn capture_window_by_id(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
        if !self.backend.has_screen_permission() {
            return Err(ScreenshotError::PermissionDenied);
        }
        self.backend.capture_window(window_id)
    }
}

/// JSON payload emitted for `"captured"` plugin events on `wasm32` / `TargetPlatform::Wasm`
/// where screenshots are encoded in memory instead of written to the local filesystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebCapturedPayload {
    pub width: u32,
    pub height: u32,
    pub byte_len: usize,
    pub png_base64: String,
}

#[cfg(unix)]
fn current_uid() -> u32 {
    draki_runtime::unix_euid()
}

/// Returns the default directory permitted for event-triggered screenshot output files.
pub fn default_output_dir() -> PathBuf {
    #[cfg(unix)]
    {
        std::env::temp_dir().join(format!("draki-screenshots-uid-{}", current_uid()))
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir().join("draki-screenshots")
    }
}

/// Draki plugin providing desktop screen and browser canvas capture plus macOS Info.plist metadata.
pub struct ScreenshotPlugin {
    client: ScreenshotClient,
    permission_reason: String,
    allowed_output_dir: Option<PathBuf>,
    /// Hub captured by [`ScreenshotPlugin::new`] when Mock IO is active; routes
    /// `capture_primary` events through deterministic mock output instead of the host FS.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    mock_hub: Option<Arc<MockIoHub>>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: PluginTaskWorker,
}

impl ScreenshotPlugin {
    /// Creates a screenshot plugin backed by the native desktop `XcapBackend`.
    ///
    /// When `draki_runtime::mock_io::global_hub()` is active (e.g. `DRAKI_MOCK_IO=1`), the plugin
    /// is backed by [`MockIoCaptureBackend`] instead (no `xcap`, no macOS screen-recording
    /// permission), and `capture_primary` events write no files under `/tmp`: frames go to
    /// `<hub output dir>/screenshots/capture-NNNN.png` when the hub has an output directory,
    /// otherwise a virtual `mock://screenshots/capture-NNNN.png` path is reported.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Self {
        if let Some(hub) = mock_io::global_hub() {
            let mut plugin =
                Self::with_backend(Arc::new(MockIoCaptureBackend::new(Arc::clone(&hub))));
            plugin.mock_hub = Some(hub);
            return plugin;
        }
        Self::with_backend(Arc::new(XcapBackend::new()))
    }

    /// Creates a screenshot plugin backed by the browser [`WebCanvasCaptureBackend`].
    pub fn web() -> Self {
        Self::with_backend(Arc::new(WebCanvasCaptureBackend::new()))
    }

    /// Creates a screenshot plugin backed by a custom [`CaptureBackend`].
    pub fn with_backend(backend: Arc<dyn CaptureBackend>) -> Self {
        Self {
            client: ScreenshotClient::new(backend),
            permission_reason: DEFAULT_PERMISSION_REASON.to_string(),
            allowed_output_dir: None,
            mock_hub: None,
            #[cfg(not(target_arch = "wasm32"))]
            worker: PluginTaskWorker::new("draki-screenshot-worker"),
        }
    }

    /// Sets the `NSScreenCaptureUsageDescription` string merged into macOS bundles.
    pub fn with_permission_reason(mut self, reason: impl Into<String>) -> Self {
        self.permission_reason = reason.into();
        self
    }

    /// Restricts `on_event("screenshot", "capture_primary", ...)` file writes to `dir`.
    /// When unset, defaults to [`default_output_dir`].
    pub fn with_allowed_output_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.allowed_output_dir = Some(dir.into());
        self
    }

    /// Returns the effective directory allowed for event-triggered screenshot writes.
    pub fn allowed_output_dir(&self) -> PathBuf {
        self.allowed_output_dir
            .clone()
            .unwrap_or_else(default_output_dir)
    }

    /// Returns a cloneable, thread-safe client usable from sync or async threads.
    pub fn client(&self) -> ScreenshotClient {
        self.client.clone()
    }

    pub fn has_screen_permission(&self) -> bool {
        self.client.has_screen_permission()
    }

    pub fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
        self.client.list_monitors()
    }

    pub fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
        self.client.list_windows()
    }

    pub fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
        self.client.capture_monitor(monitor_id)
    }

    pub fn capture_primary(&self) -> Result<CapturedImage, ScreenshotError> {
        self.client.capture_primary()
    }

    pub fn capture_primary_to_file(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<CapturedImage, ScreenshotError> {
        self.client.capture_primary_to_file(path)
    }

    pub fn capture_window_by_id(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
        self.client.capture_window_by_id(window_id)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for ScreenshotPlugin {
    fn default() -> Self {
        Self::new()
    }
}

/// RAII cleanup guard that deletes an uncommitted temporary or staging PNG file on error or drop,
/// while refusing to unlink symlinks or directories.
#[cfg(not(target_arch = "wasm32"))]
struct TempPngGuard {
    path: PathBuf,
    armed: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl TempPngGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for TempPngGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&self.path)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Captures the primary mock display through `hub` and returns the reported location.
///
/// Writes `<hub output dir>/screenshots/capture-NNNN.png` when the hub has an output directory,
/// otherwise performs no I/O and returns the virtual `mock://screenshots/capture-NNNN.png`.
#[cfg(not(target_arch = "wasm32"))]
fn capture_primary_via_mock_hub(hub: &MockIoHub) -> Result<String, ScreenshotError> {
    let capture = hub.screenshot_capture("primary");
    let file_name = format!("capture-{:04}.png", capture.seq);
    let Some(output_dir) = hub.output_dir() else {
        return Ok(format!("mock://screenshots/{file_name}"));
    };
    let target = output_dir.join("screenshots").join(&file_name);
    let path_text = target.to_str().map(str::to_string).ok_or_else(|| {
        ScreenshotError::InvalidOutputPath("screenshot path is not valid UTF-8".to_string())
    })?;
    let png = CapturedImage::new(capture.width, capture.height, capture.rgba)?.to_png_bytes()?;
    write_png_no_symlink_follow(&target, false, &png)?;
    Ok(path_text)
}

#[cfg(not(target_arch = "wasm32"))]
fn next_temp_screenshot_path(output_dir: &Path) -> PathBuf {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    output_dir.join(format!("draki-screenshot-{}-{seq}.png", std::process::id()))
}

fn encode_base64_std(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
fn next_staging_path(parent: &Path) -> PathBuf {
    static STAGING_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".draki-screenshot-tmp-{}-{seq}.png",
        std::process::id()
    ))
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn ensure_secure_output_dir(dir: &Path) -> Result<PathBuf, ScreenshotError> {
    use std::io::ErrorKind;

    match draki_runtime::ensure_secure_unix_dir(dir) {
        Ok(()) => Ok(std::fs::canonicalize(dir)?),
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::PermissionDenied | ErrorKind::NotADirectory
            ) =>
        {
            Err(ScreenshotError::InvalidOutputPath(format!(
                "allowed_output_dir {err}"
            )))
        }
        Err(err) => Err(err.into()),
    }
}

#[cfg(all(not(unix), not(target_arch = "wasm32")))]
fn ensure_secure_output_dir(dir: &Path) -> Result<PathBuf, ScreenshotError> {
    std::fs::create_dir_all(dir)?;
    Ok(std::fs::canonicalize(dir)?)
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_output_path_payload_len(raw_payload: &str) -> Result<(), ScreenshotError> {
    if raw_payload.len() > MAX_OUTPUT_PATH_PAYLOAD_BYTES {
        return Err(ScreenshotError::InvalidOutputPath(format!(
            "output path payload exceeds maximum length ({} > {MAX_OUTPUT_PATH_PAYLOAD_BYTES} bytes)",
            raw_payload.len()
        )));
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve_and_validate_output_path(
    allowed_dir: &Path,
    raw_payload: &str,
) -> Result<(PathBuf, bool), ScreenshotError> {
    validate_output_path_payload_len(raw_payload)?;
    let canonical_base = ensure_secure_output_dir(allowed_dir)?;

    let trimmed = raw_payload.trim();
    if trimmed.is_empty() {
        let auto_path = next_temp_screenshot_path(&canonical_base);
        if auto_path.to_str().is_none() {
            return Err(ScreenshotError::InvalidOutputPath(
                "output path is not valid UTF-8".to_string(),
            ));
        }
        return Ok((auto_path, true));
    }

    if trimmed.chars().any(char::is_control) {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path must not contain control characters".to_string(),
        ));
    }

    let requested = PathBuf::from(trimmed);
    if requested
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path must not contain parent directory traversal (`..`)".to_string(),
        ));
    }

    let has_png_extension = requested
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
    if !has_png_extension {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path must have a `.png` file extension".to_string(),
        ));
    }

    let candidate = if requested.is_absolute() {
        requested
    } else {
        canonical_base.join(&requested)
    };

    let Some(file_name) = candidate.file_name() else {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path must include a file name".to_string(),
        ));
    };
    let Some(parent) = candidate.parent() else {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path must have a parent directory inside allowed_output_dir".to_string(),
        ));
    };

    // Walk ancestors using `symlink_metadata` so dangling symlinks are detected and rejected
    // rather than treated as missing directories.
    let mut existing_ancestor = parent;
    let mut missing_segments: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        match std::fs::symlink_metadata(existing_ancestor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(ScreenshotError::InvalidOutputPath(
                        "output path must not traverse a symlink".to_string(),
                    ));
                }
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let Some(segment) = existing_ancestor.file_name() else {
                    return Err(ScreenshotError::InvalidOutputPath(
                        "output path resolves outside allowed_output_dir".to_string(),
                    ));
                };
                missing_segments.push(segment);
                let Some(next) = existing_ancestor.parent() else {
                    return Err(ScreenshotError::InvalidOutputPath(
                        "output path resolves outside allowed_output_dir".to_string(),
                    ));
                };
                existing_ancestor = next;
            }
            Err(source) => return Err(ScreenshotError::Io(source)),
        }
    }

    let canonical_ancestor = std::fs::canonicalize(existing_ancestor)?;
    if !canonical_ancestor.starts_with(&canonical_base) {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path resolves outside allowed_output_dir".to_string(),
        ));
    }

    let mut resolved_parent = canonical_ancestor;
    for segment in missing_segments.into_iter().rev() {
        resolved_parent.push(segment);
    }
    let resolved = resolved_parent.join(file_name);

    if let Ok(meta) = std::fs::symlink_metadata(&resolved) {
        if meta.file_type().is_symlink() {
            return Err(ScreenshotError::InvalidOutputPath(
                "output path must not be a symlink".to_string(),
            ));
        }
        if meta.is_dir() {
            return Err(ScreenshotError::InvalidOutputPath(
                "output path must be a file, not a directory".to_string(),
            ));
        }
    }

    if resolved.to_str().is_none() {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path is not valid UTF-8".to_string(),
        ));
    }

    Ok((resolved, false))
}

#[cfg(not(target_arch = "wasm32"))]
fn create_new_private_file(path: &Path) -> Result<std::fs::File, ScreenshotError> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    Ok(opts.open(path)?)
}

#[cfg(not(target_arch = "wasm32"))]
fn ensure_output_parent(target_path: &Path) -> Result<(), ScreenshotError> {
    let Some(parent) = target_path.parent() else {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path missing parent directory".to_string(),
        ));
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(parent)?;
    if std::fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path must not traverse a symlink".to_string(),
        ));
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn write_png_in_existing_parent(
    target_path: &Path,
    effective_parent: &Path,
    is_auto: bool,
    png_bytes: &[u8],
) -> Result<(), ScreenshotError> {
    if is_auto {
        let mut file = create_new_private_file(target_path)?;
        let mut guard = TempPngGuard::new(target_path.to_path_buf());
        file.write_all(png_bytes)?;
        file.flush()?;
        drop(file);
        guard.disarm();
        return Ok(());
    }

    let staging_path = next_staging_path(effective_parent);
    let mut staging = create_new_private_file(&staging_path)?;
    let mut guard = TempPngGuard::new(staging_path.clone());
    staging.write_all(png_bytes)?;
    staging.flush()?;
    drop(staging);

    if let Ok(meta) = std::fs::symlink_metadata(target_path) {
        if meta.file_type().is_symlink() {
            return Err(ScreenshotError::InvalidOutputPath(
                "output path must not be a symlink".to_string(),
            ));
        }
        if meta.is_dir() {
            return Err(ScreenshotError::InvalidOutputPath(
                "output path must be a file, not a directory".to_string(),
            ));
        }
    }

    std::fs::rename(&staging_path, target_path)?;
    guard.disarm();
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn save_png_atomic_existing_parent(
    target_path: &Path,
    png_bytes: &[u8],
) -> Result<(), ScreenshotError> {
    if target_path.as_os_str().is_empty() {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path must not be empty".to_string(),
        ));
    }
    let raw_parent = target_path.parent().ok_or_else(|| {
        ScreenshotError::InvalidOutputPath("output path missing parent directory".to_string())
    })?;
    let effective_parent = if raw_parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        raw_parent
    };

    let parent_meta = std::fs::symlink_metadata(effective_parent)?;
    if parent_meta.file_type().is_symlink() {
        return Err(ScreenshotError::InvalidOutputPath(
            "output path must not traverse a symlink".to_string(),
        ));
    }
    if !parent_meta.is_dir() {
        return Err(ScreenshotError::Io(std::io::Error::new(
            std::io::ErrorKind::NotADirectory,
            "parent path is not a directory",
        )));
    }

    if let Ok(meta) = std::fs::symlink_metadata(target_path) {
        if meta.file_type().is_symlink() {
            return Err(ScreenshotError::InvalidOutputPath(
                "output path must not be a symlink".to_string(),
            ));
        }
        if meta.is_dir() {
            return Err(ScreenshotError::InvalidOutputPath(
                "output path must be a file, not a directory".to_string(),
            ));
        }
    }

    write_png_in_existing_parent(target_path, effective_parent, false, png_bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn write_png_no_symlink_follow(
    target_path: &Path,
    is_auto: bool,
    png_bytes: &[u8],
) -> Result<(), ScreenshotError> {
    ensure_output_parent(target_path)?;
    let raw_parent = target_path.parent().ok_or_else(|| {
        ScreenshotError::InvalidOutputPath("output path missing parent directory".to_string())
    })?;
    let effective_parent = if raw_parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        raw_parent
    };
    write_png_in_existing_parent(target_path, effective_parent, is_auto, png_bytes)
}

impl DrakiPlugin for ScreenshotPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.client.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.client.backend.supported_engines()
    }

    fn bundle_metadata(&self) -> PluginBundleMetadata {
        PluginBundleMetadata {
            macos_info_plist: vec![(
                "NSScreenCaptureUsageDescription".to_string(),
                self.permission_reason.clone(),
            )],
            ..Default::default()
        }
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME || plugin_event.kind != "capture_primary" {
            return;
        }

        if plugin_event.payload.len() > MAX_OUTPUT_PATH_PAYLOAD_BYTES {
            let err_msg = ScreenshotError::InvalidOutputPath(format!(
                "output path payload exceeds maximum length ({} > {MAX_OUTPUT_PATH_PAYLOAD_BYTES} bytes)",
                plugin_event.payload.len()
            ))
            .to_string();
            #[cfg(not(target_arch = "wasm32"))]
            {
                let handle = ctx.handle().clone();
                if let Err(submit_err) = self.worker.submit(move || {
                    let _ = handle.emit_plugin_event(PLUGIN_NAME, "error", err_msg);
                }) {
                    let _ = ctx.handle().emit_plugin_event(
                        PLUGIN_NAME,
                        "error",
                        submit_err.to_string(),
                    );
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "error", err_msg);
            }
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let use_in_memory = !ctx.target().is_desktop();
            let client = self.client.clone();
            let handle = ctx.handle().clone();
            let mock_hub = self.mock_hub.clone();
            let allowed_dir = self.allowed_output_dir();
            let payload = plugin_event.payload.clone();
            if let Err(err) = self.worker.submit(move || {
                execute_capture_primary(
                    &client,
                    &handle,
                    use_in_memory,
                    mock_hub.as_deref(),
                    &allowed_dir,
                    &payload,
                );
            }) {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            execute_in_memory_capture_primary(&self.client, ctx.handle());
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        #[cfg(not(target_arch = "wasm32"))]
        self.worker.stop();
    }
}

fn execute_in_memory_capture_primary(client: &ScreenshotClient, handle: &AppHandle) {
    let outcome = client.capture_primary().and_then(|captured| {
        let png = captured.to_png_bytes()?;
        Ok(WebCapturedPayload {
            width: captured.width,
            height: captured.height,
            byte_len: png.len(),
            png_base64: encode_base64_std(&png),
        })
    });
    match outcome {
        Ok(web_payload) => match serde_json::to_string(&web_payload) {
            Ok(serialized) => {
                let _ = handle.emit_plugin_event(PLUGIN_NAME, "captured", serialized);
            }
            Err(err) => {
                let _ = handle.emit_plugin_event(
                    PLUGIN_NAME,
                    "error",
                    format!("failed to serialize web screenshot payload: {err}"),
                );
            }
        },
        Err(err) => {
            let _ = handle.emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn execute_capture_primary(
    client: &ScreenshotClient,
    handle: &AppHandle,
    use_in_memory: bool,
    mock_hub: Option<&MockIoHub>,
    allowed_dir: &Path,
    payload: &str,
) {
    if let Err(err) = validate_output_path_payload_len(payload) {
        let _ = handle.emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
        return;
    }

    if use_in_memory {
        execute_in_memory_capture_primary(client, handle);
        return;
    }

    if let Some(hub) = mock_hub {
        match capture_primary_via_mock_hub(hub) {
            Ok(location) => {
                let serialized = format!("\"{}\"", draki_runtime::json_escape_string(&location));
                let _ = handle.emit_plugin_event(PLUGIN_NAME, "captured", serialized);
            }
            Err(err) => {
                let _ = handle.emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
            }
        }
        return;
    }

    let (target_path, is_auto) = match resolve_and_validate_output_path(allowed_dir, payload) {
        Ok(resolved) => resolved,
        Err(err) => {
            let _ = handle.emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
            return;
        }
    };

    // Verify UTF-8 serializability BEFORE writing any PNG bytes to disk so non-UTF-8 paths
    // can never leave orphaned screenshot files behind.
    let Some(path_text) = target_path.to_str().map(str::to_string) else {
        let _ = handle.emit_plugin_event(
            PLUGIN_NAME,
            "error",
            "failed to serialize screenshot path: path is not valid UTF-8",
        );
        return;
    };

    let write_result = client
        .capture_primary()
        .and_then(|captured| captured.to_png_bytes())
        .and_then(|bytes| write_png_no_symlink_follow(&target_path, is_auto, &bytes));

    match write_result {
        Ok(()) => {
            let serialized = format!("\"{}\"", draki_runtime::json_escape_string(&path_text));
            let _ = handle.emit_plugin_event(PLUGIN_NAME, "captured", serialized);
        }
        Err(err) => {
            let _ = handle.emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_runtime::{
        ALL_TARGETS, AppCommand, AppLifecycle, CommandTryRecvError, DESKTOP_TARGETS, EngineKind,
        GUI_ENGINES, NATIVE_GUI_ENGINES, PluginEvent,
    };
    use std::collections::HashMap;

    struct MockCaptureBackend {
        permission_granted: bool,
        monitors: Vec<MonitorInfo>,
        monitor_images: HashMap<u32, CapturedImage>,
        windows: Vec<WindowCaptureInfo>,
        window_images: HashMap<u32, CapturedImage>,
    }

    impl CaptureBackend for MockCaptureBackend {
        fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
            Ok(self.monitors.clone())
        }

        fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
            self.monitor_images
                .get(&monitor_id)
                .cloned()
                .ok_or(ScreenshotError::MonitorNotFound { id: monitor_id })
        }

        fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
            Ok(self.windows.clone())
        }

        fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
            self.window_images
                .get(&window_id)
                .cloned()
                .ok_or(ScreenshotError::WindowNotFound { id: window_id })
        }

        fn has_screen_permission(&self) -> bool {
            self.permission_granted
        }
    }

    fn sample_image_4x3() -> CapturedImage {
        let mut rgba = Vec::with_capacity(4 * 3 * 4);
        for y in 0..3u8 {
            for x in 0..4u8 {
                rgba.extend_from_slice(&[x * 50, y * 80, x + y, 255]);
            }
        }
        CapturedImage::new(4, 3, rgba).expect("4x3 RGBA image must be valid")
    }

    fn unique_temp_png_path(label: &str) -> std::path::PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "draki-screenshot-{label}-{}-{seq}.png",
            std::process::id()
        ))
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "draki-screenshot-{label}-{}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create unique temp test dir");
        path
    }

    #[test]
    fn png_and_jpeg_encoding_and_image_validation_boundaries() {
        let original = sample_image_4x3();
        let encoded_png = original.to_png_bytes().expect("PNG encoding must succeed");
        let decoded_png =
            image::load_from_memory_with_format(&encoded_png, image::ImageFormat::Png)
                .expect("encoded bytes must decode as PNG")
                .to_rgba8();
        assert_eq!(decoded_png.dimensions(), (original.width, original.height));
        assert_eq!(decoded_png.into_raw(), original.rgba);

        for quality in [0u8, 85, 200] {
            let encoded_jpg = original
                .to_jpeg_bytes(quality)
                .expect("JPEG encoding must succeed with clamped quality");
            let decoded_jpg =
                image::load_from_memory_with_format(&encoded_jpg, image::ImageFormat::Jpeg)
                    .expect("encoded bytes must decode as JPEG");
            assert_eq!(
                (decoded_jpg.width(), decoded_jpg.height()),
                (original.width, original.height)
            );
        }

        assert!(matches!(
            CapturedImage::new(0, 2, Vec::new()),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("non-zero")
        ));
        assert!(matches!(
            CapturedImage::new(2, 0, Vec::new()),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("non-zero")
        ));
        assert!(matches!(
            CapturedImage::new(2, 2, vec![0; 12]),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("expected 16 bytes, got 12")
        ));
        assert!(matches!(
            CapturedImage::new(u32::MAX, u32::MAX, Vec::new()),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("overflow")
        ));
        assert!(matches!(
            CapturedImage::new(MAX_CAPTURE_DIMENSION + 1, 1, Vec::new()),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("exceeds maximum allowed bounds")
        ));
        assert!(matches!(
            CapturedImage::new(1, MAX_CAPTURE_DIMENSION + 1, Vec::new()),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("exceeds maximum allowed bounds")
        ));
        assert!(matches!(
            CapturedImage::new(MAX_CAPTURE_DIMENSION, 4097, Vec::new()),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("exceeds maximum allowed bounds")
        ));

        let mut corrupted = original;
        corrupted.rgba.pop();
        assert!(matches!(
            corrupted.to_png_bytes(),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("mismatch")
        ));
        assert!(matches!(
            corrupted.to_jpeg_bytes(80),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("mismatch")
        ));
        assert!(matches!(
            corrupted.crop(0, 0, 1, 1),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("mismatch")
        ));
    }

    #[test]
    fn raii_temp_png_guard_and_atomic_save_leave_zero_orphaned_pngs_on_failure() {
        let dir = unique_temp_dir("raii-cleanup");
        scopeguard::defer! {
            let _ = std::fs::remove_dir_all(&dir);
        }

        // 1. Armed TempPngGuard removes uncommitted temp PNG on drop.
        let armed_temp = dir.join("uncommitted.png");
        std::fs::write(&armed_temp, b"partial-png").expect("create partial png");
        {
            let _guard = TempPngGuard::new(armed_temp.clone());
            assert!(armed_temp.exists());
        }
        assert!(
            !armed_temp.exists(),
            "armed TempPngGuard must delete partial PNG on scope exit"
        );

        // 2. Disarmed TempPngGuard preserves committed PNG.
        let committed = dir.join("committed.png");
        std::fs::write(&committed, b"valid-png").expect("create committed png");
        {
            let mut guard = TempPngGuard::new(committed.clone());
            guard.disarm();
        }
        assert!(committed.is_file());

        // 3. save_png refuses directory targets and cleans up staging files.
        let img = sample_image_4x3();
        let dir_target = dir.join("subdir.png");
        std::fs::create_dir(&dir_target).expect("create dir named subdir.png");
        assert!(matches!(
            img.save_png(&dir_target),
            Err(ScreenshotError::InvalidOutputPath(ref msg)) if msg.contains("not a directory")
        ));
        assert!(matches!(
            img.save_png(""),
            Err(ScreenshotError::InvalidOutputPath(ref msg)) if msg.contains("empty")
        ));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            // TempPngGuard must never unlink a symlink or its target.
            let outside_target = dir.join("sentinel.png");
            std::fs::write(&outside_target, b"keep-me").expect("write sentinel");
            let sym_guard_path = dir.join("symlink-guard.png");
            symlink(&outside_target, &sym_guard_path).expect("create symlink");
            {
                let _guard = TempPngGuard::new(sym_guard_path.clone());
            }
            assert!(
                std::fs::symlink_metadata(&sym_guard_path)
                    .expect("symlink metadata")
                    .file_type()
                    .is_symlink(),
                "TempPngGuard must not unlink symlinks"
            );
            assert_eq!(std::fs::read(&outside_target).unwrap(), b"keep-me");

            // save_png refuses symlink target without touching target and leaves zero staging files.
            assert!(matches!(
                img.save_png(&sym_guard_path),
                Err(ScreenshotError::InvalidOutputPath(ref msg)) if msg.contains("symlink")
            ));
            assert_eq!(std::fs::read(&outside_target).unwrap(), b"keep-me");
        }

        // Verify zero orphaned `.draki-screenshot-tmp-*` files exist in `dir`.
        let orphans: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(".draki-screenshot-tmp-"))
            })
            .collect();
        assert!(
            orphans.is_empty(),
            "expected zero orphaned staging PNGs, found {orphans:?}"
        );

        // 4. Oversized event payload is rejected cleanly without touching disk.
        let oversized = format!("{}.png", "a".repeat(MAX_OUTPUT_PATH_PAYLOAD_BYTES));
        assert!(matches!(
            resolve_and_validate_output_path(&dir, &oversized),
            Err(ScreenshotError::InvalidOutputPath(ref msg)) if msg.contains("exceeds maximum length")
        ));
    }

    #[test]
    fn crop_validates_bounds_and_extracts_exact_subregion_pixels() {
        let image = sample_image_4x3();

        assert_eq!(
            image
                .crop(0, 0, 4, 3)
                .expect("full-image crop must match original"),
            image
        );

        let bottom_right = image
            .crop(3, 2, 1, 1)
            .expect("1x1 bottom-right crop must succeed");
        assert_eq!(bottom_right.rgba, vec![150, 160, 5, 255]);

        let cropped = image.crop(1, 1, 2, 2).expect("in-bounds crop must succeed");
        assert_eq!(cropped.width, 2);
        assert_eq!(cropped.height, 2);
        // Expected pixels: (1,1), (2,1), (1,2), (2,2) from [x*50, y*80, x+y, 255].
        assert_eq!(
            cropped.rgba,
            vec![
                50, 80, 2, 255, 100, 80, 3, 255, // row y = 1
                50, 160, 3, 255, 100, 160, 4, 255, // row y = 2
            ]
        );

        let invalid_cases = [
            (0, 0, 0, 2),
            (0, 0, 2, 0),
            (3, 0, 2, 1),
            (0, 2, 1, 2),
            (u32::MAX, 0, 2, 1),
            (0, u32::MAX, 1, 2),
        ];
        for (x, y, width, height) in invalid_cases {
            let err = image
                .crop(x, y, width, height)
                .expect_err("out-of-bounds or zero crop must fail");
            assert!(
                matches!(
                    err,
                    ScreenshotError::InvalidCropRegion {
                        x: ex,
                        y: ey,
                        width: ew,
                        height: eh,
                        image_width: 4,
                        image_height: 3,
                    } if (ex, ey, ew, eh) == (x, y, width, height)
                ),
                "unexpected error for ({x}, {y}, {width}, {height}): {err:?}"
            );
        }
    }

    #[test]
    fn capture_primary_windows_monitors_cross_thread_client_and_save_errors() {
        let secondary = MonitorInfo {
            id: 10,
            name: "Secondary".to_string(),
            x: 0,
            y: 0,
            width: 4,
            height: 3,
            scale_factor: 1.0,
            is_primary: false,
        };
        let primary = MonitorInfo {
            id: 20,
            name: "Primary".to_string(),
            x: 1920,
            y: 0,
            width: 2,
            height: 1,
            scale_factor: 2.0,
            is_primary: true,
        };
        let window_info = WindowCaptureInfo {
            id: 42,
            title: "Editor".to_string(),
            app_name: "Draki".to_string(),
            width: 2,
            height: 1,
        };

        let img_10 = sample_image_4x3();
        let img_20 = CapturedImage::new(2, 1, vec![10, 20, 30, 255, 40, 50, 60, 255]).unwrap();
        let img_win = CapturedImage::new(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]).unwrap();

        let backend_with_primary = Arc::new(MockCaptureBackend {
            permission_granted: true,
            monitors: vec![secondary.clone(), primary.clone()],
            monitor_images: HashMap::from([(10, img_10.clone()), (20, img_20.clone())]),
            windows: vec![window_info.clone()],
            window_images: HashMap::from([(42, img_win.clone())]),
        });
        let plugin = ScreenshotPlugin::with_backend(backend_with_primary);

        assert!(plugin.has_screen_permission());
        assert_eq!(
            plugin.list_monitors().unwrap(),
            vec![secondary.clone(), primary]
        );
        assert_eq!(plugin.list_windows().unwrap(), vec![window_info]);
        assert_eq!(plugin.capture_primary().unwrap(), img_20);
        assert_eq!(plugin.capture_monitor(10).unwrap(), img_10);
        assert_eq!(plugin.capture_window_by_id(42).unwrap(), img_win);

        // Runtime-agnostic client works from background worker threads without Tokio.
        let client = plugin.client();
        let threaded = std::thread::spawn(move || client.capture_primary())
            .join()
            .expect("worker thread must not panic")
            .expect("cross-thread capture must succeed");
        assert_eq!(threaded, img_20);

        let fallback_backend = Arc::new(MockCaptureBackend {
            permission_granted: true,
            monitors: vec![secondary],
            monitor_images: HashMap::from([(10, img_10.clone())]),
            windows: Vec::new(),
            window_images: HashMap::new(),
        });
        let fallback_plugin = ScreenshotPlugin::with_backend(fallback_backend);
        let temp_path = unique_temp_png_path("fallback");
        scopeguard::defer! {
            let _ = std::fs::remove_file(&temp_path);
        }

        let captured = fallback_plugin
            .capture_primary_to_file(&temp_path)
            .expect("fallback primary capture and PNG save must succeed");
        assert_eq!(captured, img_10);

        let disk_bytes = std::fs::read(&temp_path).expect("saved PNG must exist on disk");
        let decoded = image::load_from_memory_with_format(&disk_bytes, image::ImageFormat::Png)
            .expect("saved file must be a valid PNG")
            .to_rgba8();
        assert_eq!(decoded.into_raw(), img_10.rgba);

        let missing_dir_path = std::env::temp_dir()
            .join(format!("draki-nonexistent-dir-{}", std::process::id()))
            .join("out.png");
        assert!(matches!(
            img_10.save_png(&missing_dir_path),
            Err(ScreenshotError::Io(_))
        ));
    }

    #[test]
    fn reports_no_monitors_missing_monitor_missing_window_and_permission_denied() {
        let empty_backend = Arc::new(MockCaptureBackend {
            permission_granted: true,
            monitors: Vec::new(),
            monitor_images: HashMap::new(),
            windows: Vec::new(),
            window_images: HashMap::new(),
        });
        let plugin = ScreenshotPlugin::with_backend(empty_backend);

        assert!(matches!(
            plugin.capture_primary(),
            Err(ScreenshotError::NoMonitors)
        ));
        assert!(matches!(
            plugin.capture_monitor(99),
            Err(ScreenshotError::MonitorNotFound { id: 99 })
        ));
        assert!(matches!(
            plugin.capture_window_by_id(77),
            Err(ScreenshotError::WindowNotFound { id: 77 })
        ));

        let denied_backend = Arc::new(MockCaptureBackend {
            permission_granted: false,
            monitors: vec![MonitorInfo {
                id: 1,
                name: "Main".to_string(),
                x: 0,
                y: 0,
                width: 2,
                height: 2,
                scale_factor: 1.0,
                is_primary: true,
            }],
            monitor_images: HashMap::from([(1, sample_image_4x3())]),
            windows: vec![WindowCaptureInfo {
                id: 5,
                title: "Editor".to_string(),
                app_name: "Draki".to_string(),
                width: 2,
                height: 2,
            }],
            window_images: HashMap::from([(5, sample_image_4x3())]),
        });
        let denied_plugin = ScreenshotPlugin::with_backend(denied_backend);
        assert!(!denied_plugin.has_screen_permission());
        assert!(matches!(
            denied_plugin.capture_primary(),
            Err(ScreenshotError::PermissionDenied)
        ));
        assert!(matches!(
            denied_plugin.capture_monitor(1),
            Err(ScreenshotError::PermissionDenied)
        ));
        assert!(matches!(
            denied_plugin.capture_window_by_id(5),
            Err(ScreenshotError::PermissionDenied)
        ));
    }

    #[test]
    fn bundle_metadata_contributes_plist_reason_and_supports_gui_and_web_engines() {
        let default_plugin = ScreenshotPlugin::web();
        assert_eq!(default_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(default_plugin.supported_engines(), GUI_ENGINES);
        let meta_info = default_plugin.metadata();
        assert!(meta_info.supports_target(TargetPlatform::Wasm));
        assert!(meta_info.supports_engine(EngineKind::Iced));
        assert!(meta_info.supports_engine(EngineKind::Gpui));
        assert_eq!(
            default_plugin.bundle_metadata().macos_info_plist,
            vec![(
                "NSScreenCaptureUsageDescription".to_string(),
                DEFAULT_PERMISSION_REASON.to_string(),
            )]
        );

        let custom_reason = "Capture workspace snapshots for bug reports.";
        let plugin = ScreenshotPlugin::with_backend(Arc::new(MockCaptureBackend {
            permission_granted: true,
            monitors: Vec::new(),
            monitor_images: HashMap::new(),
            windows: Vec::new(),
            window_images: HashMap::new(),
        }))
        .with_permission_reason(custom_reason);

        let mut host = AppLifecycle::with_target_and_capacity(
            "SnapTool",
            "dev.draki.snap",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        host.register_plugin(plugin)
            .expect("screenshot plugin must register on macOS");

        let meta = host.merged_bundle_metadata();
        assert_eq!(
            meta.macos_info_plist,
            vec![(
                "NSScreenCaptureUsageDescription".to_string(),
                custom_reason.to_string()
            )]
        );

        // Registers cleanly on EngineKind::Gpui + TargetPlatform::Wasm.
        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "SnapToolWeb",
            "dev.draki.snap.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        wasm_host
            .register_plugin(ScreenshotPlugin::web())
            .expect("screenshot plugin must support EngineKind::Gpui on Wasm");
    }

    #[test]
    fn web_canvas_backend_and_web_on_event_encode_png_in_memory_without_touching_filesystem() {
        let custom_surface = sample_image_4x3();
        let expected_png = custom_surface.to_png_bytes().unwrap();

        let backend = Arc::new(WebCanvasCaptureBackend::with_surface(
            custom_surface.clone(),
        ));
        assert!(backend.has_screen_permission());
        let monitors = backend.list_monitors().unwrap();
        assert_eq!(monitors.len(), 1);
        assert_eq!(
            (monitors[0].id, monitors[0].width, monitors[0].height),
            (0, 4, 3)
        );
        assert!(monitors[0].is_primary);
        assert_eq!(backend.capture_monitor(0).unwrap(), custom_surface);
        assert_eq!(backend.capture_window(0).unwrap(), custom_surface);
        assert!(matches!(
            backend.capture_monitor(9),
            Err(ScreenshotError::MonitorNotFound { id: 9 })
        ));
        assert!(matches!(
            backend.capture_window(9),
            Err(ScreenshotError::WindowNotFound { id: 9 })
        ));

        let named_backend = WebCanvasCaptureBackend::for_canvas_id("draki-stage");
        assert_eq!(named_backend.canvas_id(), Some("draki-stage"));
        assert_eq!(
            named_backend.list_monitors().unwrap()[0].name,
            "Canvas #draki-stage"
        );

        let denied_backend = WebCanvasCaptureBackend::new().with_permission(false);
        assert!(matches!(
            denied_backend.capture_monitor(0),
            Err(ScreenshotError::PermissionDenied)
        ));
        let mut denied_web_host = AppLifecycle::with_target_and_capacity(
            "WebSnapDenied",
            "dev.draki.websnap.denied",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let denied_rx = denied_web_host.command_receiver();
        denied_web_host
            .register_plugin(ScreenshotPlugin::with_backend(Arc::new(denied_backend)))
            .expect("register denied web screenshot plugin");
        denied_web_host.boot().expect("boot denied web lifecycle");
        denied_web_host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            "",
        )));
        match denied_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected web permission error")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, "error");
                assert_eq!(payload, ScreenshotError::PermissionDenied.to_string());
            }
            other => panic!("expected AppCommand::Plugin error, got {other:?}"),
        }

        let mut web_host = AppLifecycle::with_target_and_capacity(
            "WebSnap",
            "dev.draki.websnap",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let cmd_rx = web_host.command_receiver();
        web_host
            .register_plugin(ScreenshotPlugin::with_backend(backend))
            .expect("register web screenshot plugin");
        web_host.boot().expect("boot web lifecycle");

        // Even if payload contains a path, web mode captures in memory and NEVER writes to disk.
        let non_created_path = unique_temp_png_path("web-never-created");
        web_host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            non_created_path.to_string_lossy(),
        )));

        assert!(
            !non_created_path.exists(),
            "web capture_primary must never write to filesystem"
        );
        match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected web captured event")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, "captured");
                let decoded: WebCapturedPayload =
                    serde_json::from_str(&payload).expect("valid WebCapturedPayload JSON");
                assert_eq!(decoded.width, 4);
                assert_eq!(decoded.height, 3);
                assert_eq!(decoded.byte_len, expected_png.len());

                // Verify custom base64 encoder against RFC 4648 Section 10 test vectors.
                assert_eq!(encode_base64_std(b""), "");
                assert_eq!(encode_base64_std(b"f"), "Zg==");
                assert_eq!(encode_base64_std(b"fo"), "Zm8=");
                assert_eq!(encode_base64_std(b"foo"), "Zm9v");
                assert_eq!(encode_base64_std(b"foobar"), "Zm9vYmFy");

                // Independently decode payload base64 and assert exact PNG byte round-trip.
                assert!(decoded.png_base64.starts_with("iVBORw0KGgo"));
                let decoded_bytes = decode_base64_for_test(&decoded.png_base64);
                assert_eq!(decoded_bytes, expected_png);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
    }

    fn decode_base64_for_test(input: &str) -> Vec<u8> {
        assert_eq!(input.len() % 4, 0, "base64 length must be a multiple of 4");
        let val = |b: u8| -> u8 {
            match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                other => panic!("invalid base64 byte: {other:?}"),
            }
        };
        let mut out = Vec::with_capacity(input.len() / 4 * 3);
        for chunk in input.as_bytes().as_chunks::<4>().0 {
            let a = val(chunk[0]);
            let b = val(chunk[1]);
            out.push((a << 2) | (b >> 4));
            if chunk[2] != b'=' {
                let c = val(chunk[2]);
                out.push((b << 4) | (c >> 2));
                if chunk[3] != b'=' {
                    let d = val(chunk[3]);
                    out.push((c << 6) | d);
                }
            }
        }
        out
    }

    #[test]
    fn on_event_captures_primary_to_explicit_and_generated_temp_paths_and_emits_captured() {
        let primary_img = sample_image_4x3();
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: true,
            monitors: vec![MonitorInfo {
                id: 1,
                name: "Primary".to_string(),
                x: 0,
                y: 0,
                width: 4,
                height: 3,
                scale_factor: 2.0,
                is_primary: true,
            }],
            monitor_images: HashMap::from([(1, primary_img.clone())]),
            windows: Vec::new(),
            window_images: HashMap::new(),
        });

        let temp_dir = unique_temp_dir("on-event-dir");
        scopeguard::defer! {
            let _ = std::fs::remove_dir_all(&temp_dir);
        }
        let canonical_temp_dir = std::fs::canonicalize(&temp_dir).expect("canonicalize temp dir");

        let mut host = AppLifecycle::with_target_and_capacity(
            "SnapEvents",
            "dev.draki.snap.events",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(
            ScreenshotPlugin::with_backend(backend).with_allowed_output_dir(&temp_dir),
        )
        .expect("register screenshot plugin");
        host.boot().expect("boot lifecycle");

        // 1. Explicit target path inside the configured allowed output directory.
        let explicit_path = temp_dir.join("explicit.png");

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            format!("  {}  ", explicit_path.display()),
        )));

        match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected captured event")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, "captured");
                let emitted_path: PathBuf =
                    serde_json::from_str(&payload).expect("captured payload must be JSON path");
                assert_eq!(emitted_path, canonical_temp_dir.join("explicit.png"));
                let disk_bytes =
                    std::fs::read(&emitted_path).expect("explicit PNG file must exist on disk");
                let decoded =
                    image::load_from_memory_with_format(&disk_bytes, image::ImageFormat::Png)
                        .expect("explicit output must be a valid PNG")
                        .to_rgba8();
                assert_eq!(decoded.into_raw(), primary_img.rgba);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        // Nested paths such as captures/shot.png must create the parent under allowed_output_dir.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            "captures/shot.png",
        )));
        match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected nested captured event")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, "captured");
                let emitted_path: PathBuf =
                    serde_json::from_str(&payload).expect("valid JSON PathBuf");
                assert_eq!(emitted_path, canonical_temp_dir.join("captures/shot.png"));
                assert!(emitted_path.is_file(), "nested PNG parent must be created");
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        // 2. Relative filename (including uppercase `.PNG`) resolves inside allowed_output_dir cleanly.
        for filename in ["relative-shot.png", "UPPERCASE.PNG"] {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "capture_primary",
                filename,
            )));
            match cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("expected relative captured event")
            {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, "captured");
                    let emitted_path: PathBuf =
                        serde_json::from_str(&payload).expect("valid JSON PathBuf");
                    assert_eq!(emitted_path, canonical_temp_dir.join(filename));
                    assert!(emitted_path.exists());
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
        }

        // 3. Empty/whitespace payload generates unique PNG paths inside allowed_output_dir.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            "   ",
        )));
        let first_auto_path: PathBuf = match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected auto captured")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, "captured");
                serde_json::from_str(&payload).expect("valid JSON PathBuf")
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        };
        assert!(first_auto_path.starts_with(&canonical_temp_dir));
        let first_bytes = std::fs::read(&first_auto_path).expect("auto PNG must exist on disk");
        let first_decoded =
            image::load_from_memory_with_format(&first_bytes, image::ImageFormat::Png)
                .expect("auto output must be a valid PNG")
                .to_rgba8();
        assert_eq!(first_decoded.into_raw(), primary_img.rgba);

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            "",
        )));
        let second_auto_path: PathBuf = match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected 2nd auto captured")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, "captured");
                serde_json::from_str(&payload).expect("valid JSON PathBuf")
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        };
        assert_ne!(
            first_auto_path, second_auto_path,
            "successive empty-payload captures must generate unique temp paths"
        );
        assert!(second_auto_path.starts_with(&canonical_temp_dir));
        assert!(second_auto_path.exists());

        // 4. Unrelated or non-capture_primary events must be ignored.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "captured",
            "",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "other-plugin",
            "capture_primary",
            "",
        )));
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
    }

    #[test]
    fn on_event_emits_error_when_screen_permission_is_denied() {
        let denied_backend = Arc::new(MockCaptureBackend {
            permission_granted: false,
            monitors: vec![MonitorInfo {
                id: 1,
                name: "Primary".to_string(),
                x: 0,
                y: 0,
                width: 4,
                height: 3,
                scale_factor: 1.0,
                is_primary: true,
            }],
            monitor_images: HashMap::from([(1, sample_image_4x3())]),
            windows: Vec::new(),
            window_images: HashMap::new(),
        });

        let allowed_dir = unique_temp_dir("denied-dir");
        scopeguard::defer! {
            let _ = std::fs::remove_dir_all(&allowed_dir);
        }

        let mut host = AppLifecycle::with_target_and_capacity(
            "SnapDenied",
            "dev.draki.snap.denied",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            8,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(
            ScreenshotPlugin::with_backend(denied_backend).with_allowed_output_dir(&allowed_dir),
        )
        .expect("register screenshot plugin");
        host.boot().expect("boot lifecycle");

        let unused_path = allowed_dir.join("denied.png");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            unused_path.to_string_lossy(),
        )));

        match cmd_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected error event")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, "error");
                assert_eq!(payload, ScreenshotError::PermissionDenied.to_string());
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
        assert!(
            !unused_path.exists(),
            "denied capture must not create an output file"
        );
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
    }

    #[test]
    fn on_event_rejects_traversal_outside_paths_non_png_and_symlinks() {
        let primary_img = sample_image_4x3();
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: true,
            monitors: vec![MonitorInfo {
                id: 1,
                name: "Primary".to_string(),
                x: 0,
                y: 0,
                width: 4,
                height: 3,
                scale_factor: 1.0,
                is_primary: true,
            }],
            monitor_images: HashMap::from([(1, primary_img)]),
            windows: Vec::new(),
            window_images: HashMap::new(),
        });

        let root_dir = unique_temp_dir("security");
        let allowed_dir = root_dir.join("allowed");
        let outside_dir = root_dir.join("outside");
        std::fs::create_dir_all(&allowed_dir).expect("create allowed dir");
        std::fs::create_dir_all(&outside_dir).expect("create outside dir");
        scopeguard::defer! {
            let _ = std::fs::remove_dir_all(&root_dir);
        }

        let existing_dir_named_png = allowed_dir.join("existing_dir.png");
        std::fs::create_dir(&existing_dir_named_png).expect("create existing_dir.png");

        let plugin = ScreenshotPlugin::with_backend(backend);
        assert_eq!(plugin.allowed_output_dir(), default_output_dir());
        #[cfg(unix)]
        assert!(
            default_output_dir()
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == format!("draki-screenshots-uid-{}", current_uid())),
            "default output dir must be per-UID on Unix"
        );
        let plugin = plugin.with_allowed_output_dir(&allowed_dir);

        let mut host = AppLifecycle::with_target_and_capacity(
            "SnapSec",
            "dev.draki.snap.sec",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin)
            .expect("register screenshot plugin");
        host.boot().expect("boot lifecycle");

        let outside_png = outside_dir.join("escaped.png");
        let nonexistent_external = outside_dir.join("missing_nested/deep/escaped.png");
        let oversized_payload = format!("{}.png", "x".repeat(MAX_OUTPUT_PATH_PAYLOAD_BYTES));
        let rejected_payloads = [
            (
                "../outside/escaped.png".to_string(),
                "parent directory traversal",
            ),
            (
                "nested/../../outside/escaped.png".to_string(),
                "parent directory traversal",
            ),
            (
                outside_png.to_string_lossy().into_owned(),
                "outside allowed_output_dir",
            ),
            (
                nonexistent_external.to_string_lossy().into_owned(),
                "outside allowed_output_dir",
            ),
            ("existing_dir.png".to_string(), "not a directory"),
            ("payload.txt".to_string(), ".png"),
            ("no_extension".to_string(), ".png"),
            ("bad\0name.png".to_string(), "control characters"),
            (oversized_payload, "exceeds maximum length"),
        ];

        for (payload, expected_substr) in rejected_payloads {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "capture_primary",
                payload.clone(),
            )));
            match cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("expected rejection error event")
            {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload: err_msg,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, "error");
                    assert!(
                        err_msg.contains(expected_substr),
                        "payload `{payload}` expected `{expected_substr}`, got `{err_msg}`"
                    );
                }
                other => panic!("expected AppCommand::Plugin error, got {other:?}"),
            }
        }
        assert!(
            !outside_png.exists(),
            "rejected traversal must never write outside file"
        );
        assert!(existing_dir_named_png.is_dir());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let linked_dir = allowed_dir.join("escape_link");
            symlink(&outside_dir, &linked_dir).expect("create symlinked dir");
            let dangling_dir = allowed_dir.join("dangling_link");
            symlink(outside_dir.join("missing_target"), &dangling_dir)
                .expect("create dangling symlinked dir");
            let linked_file = allowed_dir.join("file_link.png");
            let target_outside = outside_dir.join("symlink_target.png");
            std::fs::write(&target_outside, b"sentinel").expect("create target file");
            symlink(&target_outside, &linked_file).expect("create symlinked file");

            for (payload, expected_substr) in [
                ("escape_link/pwn.png", "symlink"),
                ("dangling_link/sub/pwn.png", "symlink"),
                ("file_link.png", "symlink"),
            ] {
                host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "capture_primary",
                    payload,
                )));
                match cmd_rx
                    .recv_timeout(std::time::Duration::from_secs(2))
                    .expect("expected symlink rejection error")
                {
                    AppCommand::Plugin(PluginEvent {
                        plugin,
                        kind,
                        payload: err_msg,
                    }) => {
                        assert_eq!(plugin, PLUGIN_NAME);
                        assert_eq!(kind, "error");
                        assert!(
                            err_msg.contains(expected_substr),
                            "payload `{payload}` expected `{expected_substr}`, got `{err_msg}`"
                        );
                    }
                    other => panic!("expected AppCommand::Plugin error, got {other:?}"),
                }
            }
            assert!(!outside_dir.join("pwn.png").exists());
            assert_eq!(
                std::fs::read(&target_outside).expect("sentinel intact"),
                b"sentinel"
            );

            // Direct write_png_no_symlink_follow refuses symlink destinations in both explicit and
            // auto modes and removes any staging file on failure.
            let explicit_err = write_png_no_symlink_follow(&linked_file, false, b"PNG")
                .expect_err("explicit write must reject symlink destination");
            assert!(matches!(
                explicit_err,
                ScreenshotError::InvalidOutputPath(ref msg) if msg.contains("symlink")
            ));
            let auto_err = write_png_no_symlink_follow(&linked_file, true, b"PNG")
                .expect_err("auto create_new write must reject existing symlink");
            assert!(matches!(auto_err, ScreenshotError::Io(_)));
            assert_eq!(
                std::fs::read(&target_outside).expect("symlink target untouched"),
                b"sentinel"
            );
            let leftover_staging: Vec<_> = std::fs::read_dir(&allowed_dir)
                .expect("read allowed dir")
                .filter_map(Result::ok)
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|name| name.starts_with(".draki-screenshot-tmp-"))
                })
                .collect();
            assert!(
                leftover_staging.is_empty(),
                "staging files must be cleaned up on rejection: {leftover_staging:?}"
            );
        }

        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
    }

    #[test]
    fn web_canvas_propagates_dom_errors_by_default_and_restricts_fallback_to_opt_in_constructor() {
        let default_backend = WebCanvasCaptureBackend::new();
        assert!(!default_backend.has_wasm_fallback());
        let dom_err = ScreenshotError::CaptureFailed("no <canvas> element found".to_string());
        assert!(matches!(
            default_backend.resolve_wasm_capture(Err(dom_err)),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg == "no <canvas> element found"
        ));

        let surface_only = WebCanvasCaptureBackend::with_surface(sample_image_4x3());
        assert!(!surface_only.has_wasm_fallback());
        assert!(matches!(
            surface_only.resolve_wasm_capture(Err(ScreenshotError::CaptureFailed(
                "2D context unavailable".to_string()
            ))),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg == "2D context unavailable"
        ));

        let custom_fallback = sample_image_4x3();
        let opt_in = WebCanvasCaptureBackend::with_fallback_surface(custom_fallback.clone());
        assert!(opt_in.has_wasm_fallback());
        assert_eq!(
            opt_in
                .resolve_wasm_capture(Err(ScreenshotError::CaptureFailed(
                    "headless test".to_string()
                )))
                .expect("explicit opt-in fallback returns synthetic surface on DOM failure"),
            custom_fallback
        );
        let live_frame = CapturedImage::new(1, 1, vec![9, 8, 7, 255]).unwrap();
        assert_eq!(
            opt_in
                .resolve_wasm_capture(Ok(live_frame.clone()))
                .expect("live DOM capture wins over fallback"),
            live_frame
        );

        // Corrupt fallback surface fails validation inside resolve_wasm_capture instead of returning junk.
        let corrupt_fallback = CapturedImage {
            width: 2,
            height: 2,
            rgba: vec![0; 4],
        };
        let corrupt_opt_in = WebCanvasCaptureBackend::with_fallback_surface(corrupt_fallback);
        assert!(matches!(
            corrupt_opt_in.resolve_wasm_capture(Err(ScreenshotError::CaptureFailed(
                "dom unavailable".to_string()
            ))),
            Err(ScreenshotError::CaptureFailed(ref msg)) if msg.contains("RGBA buffer length mismatch")
        ));

        // Native XcapBackend is desktop-only and rejects Web/Wasm via AppLifecycle.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let native_plugin = ScreenshotPlugin::new();
            assert_eq!(native_plugin.supported_targets(), DESKTOP_TARGETS);
            assert_eq!(native_plugin.supported_engines(), NATIVE_GUI_ENGINES);
            assert!(
                !native_plugin
                    .metadata()
                    .supports_target(TargetPlatform::Wasm)
            );
            let mut wasm_host = AppLifecycle::with_target_and_capacity(
                "WebSnapRejectNative",
                "dev.draki.websnaprejectnative",
                EngineKind::Gpui,
                TargetPlatform::Wasm,
                4,
            );
            assert!(matches!(
                wasm_host.register_plugin(native_plugin),
                Err(draki_runtime::PluginError::UnsupportedPlatform {
                    plugin: PLUGIN_NAME,
                    target: TargetPlatform::Wasm,
                })
            ));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn on_event_offloads_capture_and_png_write_without_stalling_caller_thread() {
        struct GatedCaptureBackend {
            entered_tx: std::sync::mpsc::SyncSender<()>,
            release_rx: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
            image: CapturedImage,
        }

        impl CaptureBackend for GatedCaptureBackend {
            fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
                let _ = self.entered_tx.send(());
                let _ = draki_runtime::lock_or_recover(&self.release_rx).recv();
                Ok(vec![MonitorInfo {
                    id: 1,
                    name: "Primary".to_string(),
                    x: 0,
                    y: 0,
                    width: self.image.width,
                    height: self.image.height,
                    scale_factor: 1.0,
                    is_primary: true,
                }])
            }

            fn capture_monitor(&self, _monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
                Ok(self.image.clone())
            }

            fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
                Ok(Vec::new())
            }

            fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
                Err(ScreenshotError::WindowNotFound { id: window_id })
            }

            fn has_screen_permission(&self) -> bool {
                true
            }
        }

        let dir = unique_temp_dir("nonblocking-shot");
        scopeguard::defer! {
            let _ = std::fs::remove_dir_all(&dir);
        }

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
        let mut host = AppLifecycle::with_target_and_capacity(
            "NonBlockingShot",
            "dev.draki.nonblocking.shot",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            8,
        );
        let rx = host.command_receiver();
        host.register_plugin(
            ScreenshotPlugin::with_backend(Arc::new(GatedCaptureBackend {
                entered_tx,
                release_rx: std::sync::Mutex::new(release_rx),
                image: sample_image_4x3(),
            }))
            .with_allowed_output_dir(&dir),
        )
        .unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            "gated.png",
        )));
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker must enter capture while UI caller thread is already free");
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

        release_tx.send(()).unwrap();
        match rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("captured event must arrive once released")
        {
            AppCommand::Plugin(ev) => {
                assert_eq!(ev.plugin, PLUGIN_NAME);
                assert_eq!(ev.kind, "captured");
                let emitted: PathBuf = serde_json::from_str(&ev.payload).unwrap();
                assert!(emitted.is_file());
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
    }
}
