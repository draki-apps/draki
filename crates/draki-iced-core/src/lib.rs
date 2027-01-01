//! Iced 0.14 companion host lifecycle and feature-gated widgets (`motion`, `chart`, `lottie`, `devtools`)
//! for Draki.
//!
//! Widget and DevTools modules (`motion`, `chart`, `lottie`, `devtools`) remain opt-in so apps
//! that only use native Iced widgets do not compile custom `advanced::Widget`, GPU `canvas::Program`,
//! or embedded DevTools server code.

pub mod lifecycle;

pub use lifecycle::{dispatch_plugin_event_hooks, register_plugin_event_hook};

#[cfg(feature = "host")]
pub use lifecycle::unfocus_all;

#[cfg(feature = "motion")]
pub mod motion;

#[cfg(feature = "chart")]
pub mod chart;

#[cfg(feature = "lottie")]
pub mod lottie;

#[cfg(feature = "devtools")]
pub mod devtools;

#[cfg(feature = "devtools")]
pub mod recorder;

#[cfg(feature = "devtools")]
pub use draki_devtools;
pub use draki_runtime::{
    BOX_FUTURE_THRESHOLD, box_pin_future, should_box_future, with_boxed_future_if_large,
};

/// Creates an `iced::Task::perform` task, automatically `Box::pin`-boxing `future` when
/// `size_of::<F>() > BOX_FUTURE_THRESHOLD` (Tokio-style Debug stack protection).
#[cfg(feature = "host")]
#[inline]
pub fn perform_boxed_if_large<F, T, M>(
    future: F,
    map: impl FnOnce(T) -> M + Send + 'static,
) -> iced::Task<M>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
    M: Send + 'static,
{
    if should_box_future::<F>() {
        iced::Task::perform(box_pin_future(future), map)
    } else {
        iced::Task::perform(future, map)
    }
}

/// Creates an `iced::Task::future` task, automatically `Box::pin`-boxing `future` when
/// `size_of::<F>() > BOX_FUTURE_THRESHOLD`.
#[cfg(feature = "host")]
#[inline]
pub fn future_boxed_if_large<F, M>(future: F) -> iced::Task<M>
where
    F: std::future::Future<Output = M> + Send + 'static,
    M: Send + 'static,
{
    if should_box_future::<F>() {
        iced::Task::future(box_pin_future(future))
    } else {
        iced::Task::future(future)
    }
}

/// Platform-safe default [`iced::Font`] for Iced 0.14 (`cosmic-text 0.15` + `fontdb 0.23`).
///
/// Upstream `cosmic-text 0.15` maps `Family::SansSerif` to `"Open Sans"`, which is absent on
/// stock Windows. At weights without an exact `"Segoe UI"` face (such as `Weight::Medium` / `500`),
/// `FontFallbackIter` misses `common_fallback` and falls through to Windows' `Marlett` symbol font
/// (`usWeightClass = 500`), garbling ASCII labels into window-caption glyphs. Naming `"Segoe UI"`
/// explicitly on Windows routes weight matching through `fontdb::Database::query` CSS Fonts 3 rules.
#[cfg(feature = "host")]
pub const DEFAULT_FONT: iced::Font = if cfg!(target_os = "windows") {
    iced::Font::with_name("Segoe UI")
} else {
    iced::Font::DEFAULT
};

#[cfg(all(test, feature = "host"))]
mod default_font_tests {
    use super::DEFAULT_FONT;

    #[test]
    fn default_font_resolves_segoe_ui_on_windows_and_sans_serif_elsewhere() {
        assert_eq!(DEFAULT_FONT.weight, iced::font::Weight::Normal);
        assert_eq!(DEFAULT_FONT.style, iced::font::Style::Normal);
        assert_eq!(DEFAULT_FONT.stretch, iced::font::Stretch::Normal);
        if cfg!(target_os = "windows") {
            assert_eq!(DEFAULT_FONT.family, iced::font::Family::Name("Segoe UI"));
        } else {
            assert_eq!(DEFAULT_FONT.family, iced::font::Family::SansSerif);
        }
    }
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard};

    static ANIM_DEBUG_LOCK: Mutex<()> = Mutex::new(());
    static CHART_DEBUG_LOCK: Mutex<()> = Mutex::new(());

    pub(crate) struct AnimDebugGuard {
        _guard: MutexGuard<'static, ()>,
    }

    impl AnimDebugGuard {
        pub(crate) fn lock() -> Self {
            let guard = ANIM_DEBUG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            draki_runtime::anim_debug::reset_anim_debug();
            Self { _guard: guard }
        }
    }

    impl Drop for AnimDebugGuard {
        fn drop(&mut self) {
            draki_runtime::anim_debug::reset_anim_debug();
        }
    }

    pub(crate) struct ChartDebugGuard {
        _guard: MutexGuard<'static, ()>,
    }

    impl ChartDebugGuard {
        pub(crate) fn lock() -> Self {
            let guard = CHART_DEBUG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            draki_runtime::chart_debug::clear_chart_override(None);
            draki_runtime::chart_debug::clear_live_charts();
            draki_runtime::chart_debug::set_chart_debug_active(false);
            Self { _guard: guard }
        }
    }

    impl Drop for ChartDebugGuard {
        fn drop(&mut self) {
            draki_runtime::chart_debug::clear_chart_override(None);
            draki_runtime::chart_debug::clear_live_charts();
            draki_runtime::chart_debug::reset_chart_debug_active();
        }
    }
}
