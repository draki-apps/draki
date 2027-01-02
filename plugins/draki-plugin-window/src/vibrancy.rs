use std::sync::Arc;

use draki_runtime::WindowHandleRef;
use draki_runtime::mock_io::MockIoHub;

use crate::{VibrancyEffect, WindowError};

/// Pluggable backend for applying window vibrancy or backdrop blur effects.
pub trait VibrancyBackend: Send + Sync {
    fn apply_vibrancy(
        &self,
        window: &WindowHandleRef<'_>,
        effect: VibrancyEffect,
    ) -> Result<(), WindowError>;
}

/// Default native vibrancy backend delegating to [`apply_vibrancy_effect`].
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeVibrancyBackend;

impl VibrancyBackend for NativeVibrancyBackend {
    fn apply_vibrancy(
        &self,
        window: &WindowHandleRef<'_>,
        effect: VibrancyEffect,
    ) -> Result<(), WindowError> {
        apply_vibrancy_effect(window, effect)
    }
}

/// Deterministic Mock IO vibrancy backend recording effects in [`MockIoHub`] without FFI.
#[derive(Debug, Clone)]
pub struct MockIoVibrancyBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoVibrancyBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl VibrancyBackend for MockIoVibrancyBackend {
    fn apply_vibrancy(
        &self,
        window: &WindowHandleRef<'_>,
        effect: VibrancyEffect,
    ) -> Result<(), WindowError> {
        let name = match effect {
            VibrancyEffect::None => "none",
            VibrancyEffect::HudWindow => "hud-window",
            VibrancyEffect::Sidebar => "sidebar",
            VibrancyEffect::Mica => "mica",
            VibrancyEffect::Acrylic => "acrylic",
            VibrancyEffect::Blur => "blur",
        };
        self.hub.window_set_vibrancy(window.window_id(), name);
        Ok(())
    }
}

/// Applies a platform vibrancy or backdrop blur effect to a native window handle.
pub fn apply_vibrancy_effect(
    window: &WindowHandleRef<'_>,
    effect: VibrancyEffect,
) -> Result<(), WindowError> {
    if effect == VibrancyEffect::None {
        return Ok(());
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = window;
        Err(WindowError::VibrancyUnsupported {
            effect,
            reason: "window vibrancy is not supported on wasm32".to_string(),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        apply_desktop_vibrancy(window, effect)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_desktop_vibrancy(
    window: &WindowHandleRef<'_>,
    effect: VibrancyEffect,
) -> Result<(), WindowError> {
    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
    };
    use window_vibrancy::NSVisualEffectMaterial;

    if window.raw_window_handle().is_none() {
        return Err(WindowError::MissingWindowHandle {
            window_id: window.window_id().to_string(),
        });
    }

    struct BorrowedWindow<'a> {
        raw_window: raw_window_handle::RawWindowHandle,
        raw_display: Option<raw_window_handle::RawDisplayHandle>,
        _marker: std::marker::PhantomData<&'a ()>,
    }

    impl HasWindowHandle for BorrowedWindow<'_> {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            // SAFETY: WindowHandleRef borrows a live native window for the duration of on_window_ready.
            Ok(unsafe { WindowHandle::borrow_raw(self.raw_window) })
        }
    }

    impl HasDisplayHandle for BorrowedWindow<'_> {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            let raw = self.raw_display.ok_or(HandleError::Unavailable)?;
            // SAFETY: WindowHandleRef borrows a live native display for the duration of on_window_ready.
            Ok(unsafe { DisplayHandle::borrow_raw(raw) })
        }
    }

    let raw_window = window.raw_window_handle().expect("checked non-none above");
    let target_raw_window = resolve_vibrancy_target_handle(window.window_id(), effect, raw_window)?;
    let borrowed = BorrowedWindow {
        raw_window: target_raw_window,
        raw_display: window.raw_display_handle(),
        _marker: std::marker::PhantomData,
    };
    let outcome = match effect {
        VibrancyEffect::None => return Ok(()),
        VibrancyEffect::HudWindow => window_vibrancy::apply_vibrancy(
            &borrowed,
            NSVisualEffectMaterial::HudWindow,
            None,
            None,
        ),
        VibrancyEffect::Sidebar => {
            window_vibrancy::apply_vibrancy(&borrowed, NSVisualEffectMaterial::Sidebar, None, None)
        }
        VibrancyEffect::Mica => window_vibrancy::apply_mica(&borrowed, None),
        VibrancyEffect::Acrylic => window_vibrancy::apply_acrylic(&borrowed, None),
        VibrancyEffect::Blur => apply_platform_blur(&borrowed),
    };

    outcome.map_err(|err| map_vibrancy_error(window.window_id(), effect, err))
}

#[cfg(target_os = "macos")]
fn resolve_vibrancy_target_handle(
    _window_id: &str,
    effect: VibrancyEffect,
    raw_window: raw_window_handle::RawWindowHandle,
) -> Result<raw_window_handle::RawWindowHandle, WindowError> {
    use objc2_app_kit::NSView;
    use objc2_foundation::MainThreadMarker;
    use raw_window_handle::{AppKitWindowHandle, RawWindowHandle};
    use std::ffi::c_void;
    use std::ptr::NonNull;

    let RawWindowHandle::AppKit(handle) = raw_window else {
        return Ok(raw_window);
    };

    if MainThreadMarker::new().is_none() {
        return Err(WindowError::VibrancyFailed {
            effect,
            reason: "macOS vibrancy must be applied on the main thread".to_string(),
        });
    }

    // SAFETY: AppKitWindowHandle borrows a live NSView on the main thread during on_window_ready.
    let (superview, content_view, wants_layer, view_ptr) = unsafe {
        let view: &NSView = handle.ns_view.cast().as_ref();
        (
            view.superview(),
            view.window().and_then(|win| win.contentView()),
            view.wantsLayer(),
            view as *const NSView,
        )
    };

    // When the Metal rendering view is a child of NSWindow.contentView (e.g. GPUIView),
    // attach NSVisualEffectView to contentView so `NSWindowOrderingMode::Below` places it
    // behind the Metal view instead of occluding its CAMetalLayer as a front subview.
    if let (Some(superview), Some(content)) = (superview, content_view.as_ref()) {
        let super_ptr: *const NSView = &*superview;
        let content_ptr: *const NSView = &**content;
        if std::ptr::eq(super_ptr, content_ptr) {
            let ptr = NonNull::new(content_ptr as *mut c_void).ok_or_else(|| {
                WindowError::VibrancyFailed {
                    effect,
                    reason: "NSWindow.contentView pointer was null".to_string(),
                }
            })?;
            return Ok(RawWindowHandle::AppKit(AppKitWindowHandle::new(ptr)));
        }
    }

    // When ns_view IS NSWindow.contentView itself and hosts a CAMetalLayer directly (e.g. winit/wgpu),
    // adding an NSVisualEffectView subview onto ns_view composites opaque glass on top of the Metal layer.
    if content_view
        .as_ref()
        .is_some_and(|content| std::ptr::eq(&**content as *const NSView, view_ptr))
        && wants_layer
    {
        return Err(WindowError::VibrancyUnsupported {
            effect,
            reason: "NSVisualEffectView subview would occlude a layer-backed macOS contentView; configure window.blurredBackground in draki.json instead".to_string(),
        });
    }

    Ok(raw_window)
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "macos")))]
fn resolve_vibrancy_target_handle(
    _window_id: &str,
    _effect: VibrancyEffect,
    raw_window: raw_window_handle::RawWindowHandle,
) -> Result<raw_window_handle::RawWindowHandle, WindowError> {
    Ok(raw_window)
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_platform_blur<W>(window: &W) -> Result<(), window_vibrancy::Error>
where
    W: raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle,
{
    #[cfg(target_os = "windows")]
    {
        window_vibrancy::apply_blur(window, None)
    }
    #[cfg(target_os = "macos")]
    {
        window_vibrancy::apply_vibrancy(
            window,
            window_vibrancy::NSVisualEffectMaterial::UnderWindowBackground,
            None,
            None,
        )
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        window_vibrancy::apply_wayland_blur(window, None)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn map_vibrancy_error(
    window_id: &str,
    effect: VibrancyEffect,
    err: window_vibrancy::Error,
) -> WindowError {
    match err {
        window_vibrancy::Error::UnsupportedPlatform(reason)
        | window_vibrancy::Error::UnsupportedPlatformVersion(reason) => {
            WindowError::VibrancyUnsupported {
                effect,
                reason: reason.to_string(),
            }
        }
        window_vibrancy::Error::NoWindowHandle(_) => WindowError::MissingWindowHandle {
            window_id: window_id.to_string(),
        },
        other => WindowError::VibrancyFailed {
            effect,
            reason: other.to_string(),
        },
    }
}
