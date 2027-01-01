use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::{self, MockIoHub};
use draki_runtime::{ALL_TARGETS, EngineKind, GUI_ENGINES, TargetPlatform};
#[cfg(not(target_arch = "wasm32"))]
use draki_runtime::{DESKTOP_TARGETS, NATIVE_GUI_ENGINES};

use crate::ScreenshotError;
use crate::image_ops::{CapturedImage, MonitorInfo, WindowCaptureInfo};

/// Platform capture abstraction enabling deterministic unit testing without OS GUI popups.
pub trait CaptureBackend: Send + Sync {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError>;
    fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError>;
    fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError>;
    fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError>;
    fn has_screen_permission(&self) -> bool;

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    /// Declares the rendering engines supported by this backend.
    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
    }
}

/// Browser `<canvas>` capture backend for `wasm32` (`TargetPlatform::Wasm`) applications.
///
/// On `wasm32`, resolves an `HtmlCanvasElement` (by optional `canvas_id` or first `<canvas>`
/// element in `document`) and reads RGBA pixels via `CanvasRenderingContext2d::get_image_data`.
/// Real DOM errors (missing `<canvas>`, non-2D context, tainted cross-origin canvas) are
/// propagated as `Err(ScreenshotError::CaptureFailed(...))` unless the caller explicitly opts in
/// to a synthetic fallback surface via [`Self::with_fallback_surface`].
///
/// On non-`wasm32` targets, returns the configured synthetic [`CapturedImage`] surface for
/// deterministic headless unit testing.
pub struct WebCanvasCaptureBackend {
    canvas_id: Option<String>,
    surface: Mutex<CapturedImage>,
    wasm_fallback_enabled: bool,
    permission_granted: AtomicBool,
}

impl Default for WebCanvasCaptureBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WebCanvasCaptureBackend {
    /// Creates a web canvas capture backend that captures the browser DOM `<canvas>` on `wasm32`
    /// and propagates DOM capture errors directly (no silent synthetic fallback on `wasm32`).
    pub fn new() -> Self {
        let default_surface = CapturedImage::new(
            2,
            2,
            vec![
                16, 24, 39, 255, 30, 41, 59, 255, // row 0
                51, 65, 85, 255, 71, 85, 105, 255, // row 1
            ],
        )
        .expect("default 2x2 synthetic RGBA surface is valid");
        Self {
            canvas_id: None,
            surface: Mutex::new(default_surface),
            wasm_fallback_enabled: false,
            permission_granted: AtomicBool::new(true),
        }
    }

    /// Creates a web canvas capture backend targeting a specific DOM `<canvas id="...">`.
    pub fn for_canvas_id(canvas_id: impl Into<String>) -> Self {
        Self {
            canvas_id: Some(canvas_id.into()),
            ..Self::new()
        }
    }

    /// Creates a web canvas capture backend pre-populated with a custom surface for non-`wasm32`
    /// tests (still propagates real DOM capture errors on `wasm32`).
    pub fn with_surface(surface: CapturedImage) -> Self {
        Self {
            canvas_id: None,
            surface: Mutex::new(surface),
            wasm_fallback_enabled: false,
            permission_granted: AtomicBool::new(true),
        }
    }

    /// Explicitly opts in to returning `surface` when DOM `<canvas>` capture fails on `wasm32`
    /// (intended for headless WASM tests without a DOM `<canvas>`).
    pub fn with_fallback_surface(surface: CapturedImage) -> Self {
        Self {
            canvas_id: None,
            surface: Mutex::new(surface),
            wasm_fallback_enabled: true,
            permission_granted: AtomicBool::new(true),
        }
    }

    /// Returns `true` when an explicit synthetic fallback surface was opted into for `wasm32`.
    pub fn has_wasm_fallback(&self) -> bool {
        self.wasm_fallback_enabled
    }

    /// Configures whether browser screen/canvas capture permission is granted.
    pub fn with_permission(self, granted: bool) -> Self {
        self.permission_granted.store(granted, Ordering::Relaxed);
        self
    }

    pub fn canvas_id(&self) -> Option<&str> {
        self.canvas_id.as_deref()
    }

    /// Replaces the fallback/test capture surface after validating RGBA buffer invariants.
    pub fn set_surface(&self, surface: CapturedImage) -> Result<(), ScreenshotError> {
        surface.validate()?;
        let mut guard = self
            .surface
            .lock()
            .expect("web canvas capture surface mutex poisoned");
        *guard = surface;
        Ok(())
    }

    fn surface_snapshot(&self) -> CapturedImage {
        let guard = self
            .surface
            .lock()
            .expect("web canvas capture surface mutex poisoned");
        guard.clone()
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn resolve_wasm_capture(
        &self,
        dom_result: Result<CapturedImage, ScreenshotError>,
    ) -> Result<CapturedImage, ScreenshotError> {
        match dom_result {
            Ok(captured) => Ok(captured),
            Err(_) if self.wasm_fallback_enabled => {
                let fallback = self.surface_snapshot();
                fallback.validate()?;
                Ok(fallback)
            }
            Err(err) => Err(err),
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn resolve_dom_canvas(
    canvas_id: Option<&str>,
) -> Result<web_sys::HtmlCanvasElement, ScreenshotError> {
    use wasm_bindgen::JsCast;

    let window = web_sys::window().ok_or_else(|| {
        ScreenshotError::CaptureFailed("browser window is unavailable".to_string())
    })?;
    let document = window.document().ok_or_else(|| {
        ScreenshotError::CaptureFailed("browser document is unavailable".to_string())
    })?;
    let element = match canvas_id {
        Some(id) => document.get_element_by_id(id).ok_or_else(|| {
            ScreenshotError::CaptureFailed(format!("canvas element `#{id}` was not found"))
        })?,
        None => document
            .query_selector("canvas")
            .map_err(|err| {
                ScreenshotError::CaptureFailed(format!("querySelector failed: {err:?}"))
            })?
            .ok_or_else(|| {
                ScreenshotError::CaptureFailed("no <canvas> element found in document".to_string())
            })?,
    };
    element
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .map_err(|_| {
            ScreenshotError::CaptureFailed(
                "resolved DOM element is not an HtmlCanvasElement".to_string(),
            )
        })
}

#[cfg(target_arch = "wasm32")]
fn capture_dom_canvas(canvas_id: Option<&str>) -> Result<CapturedImage, ScreenshotError> {
    use wasm_bindgen::JsCast;

    let canvas = resolve_dom_canvas(canvas_id)?;
    let width = canvas.width();
    let height = canvas.height();
    let ctx_obj = canvas
        .get_context("2d")
        .map_err(|err| ScreenshotError::CaptureFailed(format!("getContext(2d) failed: {err:?}")))?
        .ok_or_else(|| {
            ScreenshotError::CaptureFailed(
                "2D rendering context is unavailable on target <canvas>".to_string(),
            )
        })?;
    let ctx2d = ctx_obj
        .dyn_into::<web_sys::CanvasRenderingContext2d>()
        .map_err(|_| {
            ScreenshotError::CaptureFailed(
                "canvas context is not a CanvasRenderingContext2d".to_string(),
            )
        })?;
    let image_data = ctx2d
        .get_image_data(0.0, 0.0, f64::from(width), f64::from(height))
        .map_err(|err| {
            ScreenshotError::CaptureFailed(format!("canvas getImageData failed: {err:?}"))
        })?;
    CapturedImage::new(width, height, image_data.data().0)
}

impl CaptureBackend for WebCanvasCaptureBackend {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
        #[cfg(target_arch = "wasm32")]
        let (width, height, scale_factor) = {
            let scale = web_sys::window()
                .map(|w| w.device_pixel_ratio() as f32)
                .unwrap_or(1.0);
            match resolve_dom_canvas(self.canvas_id.as_deref()) {
                Ok(canvas) => (canvas.width(), canvas.height(), scale),
                Err(_) if self.wasm_fallback_enabled => {
                    let surface = self.surface_snapshot();
                    (surface.width, surface.height, scale)
                }
                Err(err) => return Err(err),
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        let (width, height, scale_factor) = {
            let surface = self.surface_snapshot();
            (surface.width, surface.height, 1.0)
        };

        let name = match &self.canvas_id {
            Some(id) => format!("Canvas #{id}"),
            None => "Browser Viewport".to_string(),
        };
        Ok(vec![MonitorInfo {
            id: 0,
            name,
            x: 0,
            y: 0,
            width,
            height,
            scale_factor,
            is_primary: true,
        }])
    }

    fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
        if !self.has_screen_permission() {
            return Err(ScreenshotError::PermissionDenied);
        }
        if monitor_id != 0 {
            return Err(ScreenshotError::MonitorNotFound { id: monitor_id });
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.resolve_wasm_capture(capture_dom_canvas(self.canvas_id.as_deref()))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let surface = self.surface_snapshot();
            surface.validate()?;
            Ok(surface)
        }
    }

    fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
        let monitor = self
            .list_monitors()?
            .into_iter()
            .next()
            .ok_or(ScreenshotError::NoMonitors)?;
        Ok(vec![WindowCaptureInfo {
            id: 0,
            title: monitor.name,
            app_name: "web".to_string(),
            width: monitor.width,
            height: monitor.height,
        }])
    }

    fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
        if !self.has_screen_permission() {
            return Err(ScreenshotError::PermissionDenied);
        }
        if window_id != 0 {
            return Err(ScreenshotError::WindowNotFound { id: window_id });
        }
        self.capture_monitor(0)
    }

    fn has_screen_permission(&self) -> bool {
        self.permission_granted.load(Ordering::Relaxed)
    }
}

/// Native desktop capture backend powered by `xcap`.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, Default)]
pub struct XcapBackend;

#[cfg(not(target_arch = "wasm32"))]
impl XcapBackend {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

#[cfg(not(target_arch = "wasm32"))]
impl CaptureBackend for XcapBackend {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
        let monitors =
            xcap::Monitor::all().map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?;
        let mut out = Vec::with_capacity(monitors.len());
        for monitor in monitors {
            out.push(MonitorInfo {
                id: monitor
                    .id()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                name: monitor
                    .name()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                x: monitor
                    .x()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                y: monitor
                    .y()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                width: monitor
                    .width()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                height: monitor
                    .height()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                scale_factor: monitor
                    .scale_factor()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                is_primary: monitor
                    .is_primary()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
            });
        }
        Ok(out)
    }

    fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
        if !self.has_screen_permission() {
            return Err(ScreenshotError::PermissionDenied);
        }
        let monitors =
            xcap::Monitor::all().map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?;
        for monitor in monitors {
            let id = monitor
                .id()
                .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?;
            if id == monitor_id {
                let image = monitor
                    .capture_image()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?;
                let (width, height) = image.dimensions();
                return CapturedImage::new(width, height, image.into_raw());
            }
        }
        Err(ScreenshotError::MonitorNotFound { id: monitor_id })
    }

    fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
        let windows =
            xcap::Window::all().map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?;
        let mut out = Vec::with_capacity(windows.len());
        for window in windows {
            out.push(WindowCaptureInfo {
                id: window
                    .id()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                title: window
                    .title()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                app_name: window
                    .app_name()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                width: window
                    .width()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
                height: window
                    .height()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?,
            });
        }
        Ok(out)
    }

    fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
        if !self.has_screen_permission() {
            return Err(ScreenshotError::PermissionDenied);
        }
        let windows =
            xcap::Window::all().map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?;
        for window in windows {
            let id = window
                .id()
                .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?;
            if id == window_id {
                let image = window
                    .capture_image()
                    .map_err(|err| ScreenshotError::CaptureFailed(err.to_string()))?;
                let (width, height) = image.dimensions();
                return CapturedImage::new(width, height, image.into_raw());
            }
        }
        Err(ScreenshotError::WindowNotFound { id: window_id })
    }

    fn has_screen_permission(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            // SAFETY: `CGPreflightScreenCaptureAccess` is a read-only CoreGraphics status probe
            // taking no arguments and returning a boolean without prompting the user.
            unsafe { CGPreflightScreenCaptureAccess() }
        }
        #[cfg(not(target_os = "macos"))]
        {
            true
        }
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }
}

/// Virtual display id reported by [`MockIoCaptureBackend`].
pub const MOCK_MONITOR_ID: u32 = 0;
/// Virtual window id reported by [`MockIoCaptureBackend`].
pub const MOCK_WINDOW_ID: u32 = 1;

/// [`CaptureBackend`] producing deterministic synthetic frames from a shared [`MockIoHub`].
///
/// Exposes one primary monitor (`id 0`) and one window (`id 1`) sized from the hub's screenshot
/// configuration. Every capture goes through [`MockIoHub::screenshot_capture`] (monotonic
/// sequence + journal) and never touches `xcap` or macOS screen-recording (TCC) permission.
#[derive(Debug, Clone)]
pub struct MockIoCaptureBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoCaptureBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    /// Returns a backend bound to [`mock_io::global_hub`] when Mock IO is active.
    pub fn from_global() -> Option<Self> {
        mock_io::global_hub().map(Self::new)
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }

    fn capture(&self, label: &str) -> Result<CapturedImage, ScreenshotError> {
        let capture = self.hub.screenshot_capture(label);
        CapturedImage::new(capture.width, capture.height, capture.rgba)
    }
}

impl CaptureBackend for MockIoCaptureBackend {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
        let state = self.hub.screenshot_snapshot();
        Ok(vec![MonitorInfo {
            id: MOCK_MONITOR_ID,
            name: "Mock Display".to_string(),
            x: 0,
            y: 0,
            width: state.width.max(1),
            height: state.height.max(1),
            scale_factor: 1.0,
            is_primary: true,
        }])
    }

    fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
        if monitor_id != MOCK_MONITOR_ID {
            return Err(ScreenshotError::MonitorNotFound { id: monitor_id });
        }
        self.capture("primary")
    }

    fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
        let state = self.hub.screenshot_snapshot();
        Ok(vec![WindowCaptureInfo {
            id: MOCK_WINDOW_ID,
            title: "Mock Window".to_string(),
            app_name: "Mock App".to_string(),
            width: state.width.max(1),
            height: state.height.max(1),
        }])
    }

    fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
        if window_id != MOCK_WINDOW_ID {
            return Err(ScreenshotError::WindowNotFound { id: window_id });
        }
        self.capture("window-1")
    }

    fn has_screen_permission(&self) -> bool {
        true
    }
}
