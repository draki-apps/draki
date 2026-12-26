//! Companion runtime & GPUI 0.3 / `gpui-component 1.1` bridge for Draki.

pub mod boot;
pub mod color;
pub mod devtools;
pub mod inspector;
pub mod markdown;
#[cfg(feature = "motion")]
pub mod motion;
pub mod recorder;
pub mod theme;
pub mod widgets;

pub use boot::{
    WindowConfig, apply_window_command, build_window_options, run_app,
    run_app_with_command_handler, run_app_with_lifecycle, run_app_with_shared_lifecycle,
};
pub use color::{draki_lerp_color, image_from_bytes, rgb_u8, rgba_f32, rgba_u32};
pub use draki_devtools;
pub use draki_runtime::{
    AnimClock, AppCommand, AppHandle, AppLifecycle, BootContext, DrakiPlugin, DrakiRoute,
    DummySystemEventListener, EngineKind, HostWindowConfig, Location, PluginError, PluginEvent,
    RouteEvent, Router, RouterMessage, SystemEvent, SystemEventListener, TargetPlatform,
    ThemeContext, ThemeMessage, ThemeMode, ThemePreference, WindowCommand, WindowHandleRef,
};
pub use gpui;
pub use gpui_component;
pub use markdown::{MarkdownBlock, parse_markdown_blocks, render_markdown, render_markdown_blocks};
pub use theme::{
    apply_theme, from_gpui_theme_mode, from_window_appearance, sync_system_theme,
    to_gpui_theme_mode,
};
pub use widgets::{InputChangeCallback, InputHost, InputSubmitCallback, TextBuffer};
