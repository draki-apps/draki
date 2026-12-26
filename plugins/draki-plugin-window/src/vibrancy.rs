use draki_runtime::WindowHandleRef;

use crate::{VibrancyEffect, WindowError};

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

    struct BorrowedWindow<'a>(&'a WindowHandleRef<'a>);

    impl HasWindowHandle for BorrowedWindow<'_> {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let raw = self.0.raw_window_handle().ok_or(HandleError::Unavailable)?;
            // SAFETY: WindowHandleRef borrows a live native window for the duration of on_window_ready.
            Ok(unsafe { WindowHandle::borrow_raw(raw) })
        }
    }

    impl HasDisplayHandle for BorrowedWindow<'_> {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            let raw = self
                .0
                .raw_display_handle()
                .ok_or(HandleError::Unavailable)?;
            // SAFETY: WindowHandleRef borrows a live native display for the duration of on_window_ready.
            Ok(unsafe { DisplayHandle::borrow_raw(raw) })
        }
    }

    let borrowed = BorrowedWindow(window);
    let outcome = match effect {
        VibrancyEffect::None => return Ok(()),
        VibrancyEffect::HudWindow => {
            window_vibrancy::apply_vibrancy(&borrowed, NSVisualEffectMaterial::HudWindow, None, None)
        }
        VibrancyEffect::Sidebar => {
            window_vibrancy::apply_vibrancy(&borrowed, NSVisualEffectMaterial::Sidebar, None, None)
        }
        VibrancyEffect::Mica => window_vibrancy::apply_mica(&borrowed, None),
        VibrancyEffect::Acrylic => window_vibrancy::apply_acrylic(&borrowed, None),
        VibrancyEffect::Blur => apply_platform_blur(&borrowed),
    };

    outcome.map_err(|err| map_vibrancy_error(window.window_id(), effect, err))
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
