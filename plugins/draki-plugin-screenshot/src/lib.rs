//! Desktop screen and window capture plugin for Draki applications.

mod backend;
mod image_ops;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use draki_runtime::{
    BootContext, DESKTOP_TARGETS, DrakiPlugin, PluginBundleMetadata, SystemEvent, TargetPlatform,
};
use thiserror::Error;

pub use backend::CaptureBackend;
#[cfg(not(target_arch = "wasm32"))]
pub use backend::XcapBackend;
pub use image_ops::{CapturedImage, MonitorInfo, WindowCaptureInfo};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "screenshot";

/// Default macOS `NSScreenCaptureUsageDescription` plist message.
pub const DEFAULT_PERMISSION_REASON: &str =
    "This application captures screen content for screenshots.";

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

/// Draki plugin providing desktop screen capture and macOS Info.plist permission metadata.
pub struct ScreenshotPlugin {
    client: ScreenshotClient,
    permission_reason: String,
}

impl ScreenshotPlugin {
    /// Creates a screenshot plugin backed by the native desktop `XcapBackend`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Self {
        Self::with_backend(Arc::new(XcapBackend::new()))
    }

    /// Creates a screenshot plugin backed by a custom [`CaptureBackend`].
    pub fn with_backend(backend: Arc<dyn CaptureBackend>) -> Self {
        Self {
            client: ScreenshotClient::new(backend),
            permission_reason: DEFAULT_PERMISSION_REASON.to_string(),
        }
    }

    /// Sets the `NSScreenCaptureUsageDescription` string merged into macOS bundles.
    pub fn with_permission_reason(mut self, reason: impl Into<String>) -> Self {
        self.permission_reason = reason.into();
        self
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

fn next_temp_screenshot_path() -> PathBuf {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "draki-screenshot-{}-{seq}.png",
        std::process::id()
    ))
}

impl DrakiPlugin for ScreenshotPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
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

        let trimmed = plugin_event.payload.trim();
        let target_path = if trimmed.is_empty() {
            next_temp_screenshot_path()
        } else {
            PathBuf::from(trimmed)
        };

        match self.capture_primary_to_file(&target_path) {
            Ok(_) => match serde_json::to_string(&target_path) {
                Ok(serialized) => {
                    let _ = ctx
                        .handle()
                        .emit_plugin_event(PLUGIN_NAME, "captured", serialized);
                }
                Err(err) => {
                    let _ = ctx.handle().emit_plugin_event(
                        PLUGIN_NAME,
                        "error",
                        format!("failed to serialize screenshot path: {err}"),
                    );
                }
            },
            Err(err) => {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_runtime::{
        AppCommand, AppLifecycle, CommandTryRecvError, EngineKind, PluginEvent,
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

    #[test]
    fn png_and_jpeg_encoding_and_image_validation_boundaries() {
        let original = sample_image_4x3();
        let encoded_png = original.to_png_bytes().expect("PNG encoding must succeed");
        let decoded_png = image::load_from_memory_with_format(&encoded_png, image::ImageFormat::Png)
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
    fn crop_validates_bounds_and_extracts_exact_subregion_pixels() {
        let image = sample_image_4x3();

        assert_eq!(
            image.crop(0, 0, 4, 3).expect("full-image crop must match original"),
            image
        );

        let bottom_right = image
            .crop(3, 2, 1, 1)
            .expect("1x1 bottom-right crop must succeed");
        assert_eq!(bottom_right.rgba, vec![150, 160, 5, 255]);

        let cropped = image
            .crop(1, 1, 2, 2)
            .expect("in-bounds crop must succeed");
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
        assert_eq!(plugin.list_monitors().unwrap(), vec![secondary.clone(), primary]);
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
    fn bundle_metadata_contributes_plist_reason_and_enforces_desktop_only_targets() {
        let default_plugin = ScreenshotPlugin::with_backend(Arc::new(MockCaptureBackend {
            permission_granted: true,
            monitors: Vec::new(),
            monitor_images: HashMap::new(),
            windows: Vec::new(),
            window_images: HashMap::new(),
        }));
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

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "SnapToolWeb",
            "dev.draki.snap.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let wasm_plugin = ScreenshotPlugin::with_backend(Arc::new(MockCaptureBackend {
            permission_granted: true,
            monitors: Vec::new(),
            monitor_images: HashMap::new(),
            windows: Vec::new(),
            window_images: HashMap::new(),
        }));
        assert!(matches!(
            wasm_host.register_plugin(wasm_plugin),
            Err(draki_runtime::PluginError::UnsupportedPlatform {
                plugin: PLUGIN_NAME,
                target: TargetPlatform::Wasm,
            })
        ));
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

        let mut host = AppLifecycle::with_target_and_capacity(
            "SnapEvents",
            "dev.draki.snap.events",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(ScreenshotPlugin::with_backend(backend))
            .expect("register screenshot plugin");
        host.boot().expect("boot lifecycle");

        // 1. Explicit target path in a dedicated temp directory.
        let temp_dir = std::env::temp_dir().join(format!(
            "draki-screenshot-on-event-dir-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&temp_dir).expect("create temp capture dir");
        scopeguard::defer! {
            let _ = std::fs::remove_dir_all(&temp_dir);
        }
        let explicit_path = temp_dir.join("explicit.png");

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            format!("  {}  ", explicit_path.display()),
        )));

        match cmd_rx.try_recv().expect("expected captured event") {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, "captured");
                let emitted_path: PathBuf =
                    serde_json::from_str(&payload).expect("captured payload must be JSON path");
                assert_eq!(emitted_path, explicit_path);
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

        // 2. Empty/whitespace payload generates unique temp PNG paths inside temp_dir().
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            "   ",
        )));
        let first_auto_path: PathBuf = match cmd_rx.try_recv().expect("expected auto captured") {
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
        scopeguard::defer! {
            let _ = std::fs::remove_file(&first_auto_path);
        }
        assert!(first_auto_path.starts_with(std::env::temp_dir()));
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
        let second_auto_path: PathBuf = match cmd_rx.try_recv().expect("expected 2nd auto captured")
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
        scopeguard::defer! {
            let _ = std::fs::remove_file(&second_auto_path);
        }
        assert_ne!(
            first_auto_path, second_auto_path,
            "successive empty-payload captures must generate unique temp paths"
        );
        assert!(second_auto_path.exists());

        // 3. Unrelated or non-capture_primary events must be ignored.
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

        let mut host = AppLifecycle::with_target_and_capacity(
            "SnapDenied",
            "dev.draki.snap.denied",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            8,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(ScreenshotPlugin::with_backend(denied_backend))
            .expect("register screenshot plugin");
        host.boot().expect("boot lifecycle");

        let unused_path = unique_temp_png_path("denied");
        scopeguard::defer! {
            let _ = std::fs::remove_file(&unused_path);
        }
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "capture_primary",
            unused_path.to_string_lossy(),
        )));

        match cmd_rx.try_recv().expect("expected error event") {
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
}
