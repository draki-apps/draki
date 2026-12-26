use crate::image_ops::{CapturedImage, MonitorInfo, WindowCaptureInfo};
use crate::ScreenshotError;

/// Platform capture abstraction enabling deterministic unit testing without OS GUI popups.
pub trait CaptureBackend: Send + Sync {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError>;
    fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError>;
    fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError>;
    fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError>;
    fn has_screen_permission(&self) -> bool;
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
}
