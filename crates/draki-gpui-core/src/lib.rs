//! Companion runtime & GPUI 0.3 / `gpui-component 1.1` bridge for Draki.

pub mod boot;
#[cfg(feature = "chart")]
pub mod chart;
pub mod color;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod inspector;
pub mod lottie;
pub mod markdown;
pub mod media;
#[cfg(feature = "motion")]
pub mod motion;
pub mod qrcode;
#[cfg(feature = "devtools")]
pub mod recorder;
pub mod shortcut;
pub mod svg;
pub mod theme;
pub mod widgets;

pub use boot::{
    WindowConfig, WindowOpenContext, apply_window_command, build_window_options,
    dispatch_plugin_event_hooks, register_plugin_event_hook, run_app, run_app_with_command_handler,
    run_app_with_lifecycle, run_app_with_shared_lifecycle, run_multi_window_app,
};
pub use color::{draki_lerp_color, image_from_bytes, rgb_u8, rgba_f32, rgba_u32};
#[cfg(feature = "devtools")]
pub use draki_devtools;
pub use draki_runtime::{
    AnimClock, AppCommand, AppHandle, AppLifecycle, BOX_FUTURE_THRESHOLD, BootContext,
    DEFAULT_MAX_REDIRECT_HOPS, DrakiPlugin, DrakiRoute, DummySystemEventListener, EngineKind,
    GuardDecision, HostWindowConfig, KeyCode, Location, NavigationResult, PRIMARY_WINDOW_LABEL,
    PluginError, PluginEvent, RouteEvent, RouteGuard, Router, RouterMessage, Shortcut,
    ShortcutBinding, ShortcutKeyEvent, ShortcutModifiers, ShortcutParseError, SystemEvent,
    SystemEventListener, TargetPlatform, ThemeContext, ThemeMessage, ThemeMode, ThemePreference,
    WindowCommand, WindowHandleRef, WindowOpenOptions, box_pin_future, should_box_future,
    with_boxed_future_if_large,
};
pub use gpui;
pub use gpui_component;
pub use lottie::{DrakiLottie, DrakiLottieShape, DrakiLottieSpec};
pub use markdown::{
    MarkdownBlock, parse_markdown_blocks, render_markdown, render_markdown_blocks,
    render_markdown_with_size,
};
pub use media::{
    render_img_compact, render_svg_icon, spawn_background_boxed_if_large,
    spawn_foreground_boxed_if_large,
};
#[cfg(feature = "devtools")]
pub use media::{render_img_compact_devtools, render_svg_icon_devtools};
pub use qrcode::{DrakiQrCode, encode_qr_matrix};
pub use svg::{DrakiStaticSvg, static_svg};
pub use theme::{
    apply_theme, current_theme_preference, from_gpui_theme_mode, from_window_appearance,
    reset_current_theme_preference, set_current_theme_preference, sync_system_theme,
    theme_preference_from_message, to_gpui_theme_mode,
};
pub use widgets::{
    InputChangeCallback, InputHost, InputSubmitCallback, SelectConfirmCallback,
    SliderChangeCallback, TextBuffer, element_tooltip, scroll_handle_by_id,
    set_scroll_handle_observer,
};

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
