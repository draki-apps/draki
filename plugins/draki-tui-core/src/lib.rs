//! Ratatui + Crossterm TUI rendering engine plugin for Draki.
//!
//! Provides an RAII terminal guard, declarative [`TuiNode`] widget tree, focus/hit-test
//! renderer, host [`draki_runtime::AppLifecycle`] bridge, and headless [`TuiTestDriver`]
//! backed by `ratatui::backend::TestBackend`.

pub mod error;
pub mod markdown;
pub mod renderer;
pub mod runtime;
pub mod style;
pub mod terminal;
pub mod widgets;

pub use crossterm;
pub use draki_runtime::{
    AnimClock, AppCommand, AppHandle, AppLifecycle, BootContext, DEFAULT_MAX_REDIRECT_HOPS,
    DrakiPlugin, DrakiRoute, DummySystemEventListener, EngineKind, GuardDecision, HostWindowConfig,
    Location, NavigationResult, PluginError, PluginEvent, RouteEvent, RouteGuard, Router,
    RouterMessage, SystemEvent, SystemEventListener, TargetPlatform, ThemeContext, ThemeMessage,
    ThemeMode, ThemePreference, WindowCommand, WindowHandleRef,
};
pub use error::TuiError;
pub use ratatui;
pub use renderer::{
    FocusAction, FocusEntry, HitRegion, RenderFrameState, UiRuntimeState, render_tree,
    sanitize_terminal_text,
};
pub use runtime::{
    DEFAULT_TUI_EVENT_CAPACITY, DummyTuiEventListener, MAX_CONCURRENT_SPAWNS,
    MAX_MESSAGES_PER_PUMP, MAX_PENDING_PLUGIN_RESULTS, TUI_ENGINE_NAME, TuiApp, TuiAppBuilder,
    TuiAppConfig, TuiApplication, TuiEffect, TuiEvent, TuiEventListener, TuiTestDriver,
    buffer_to_text,
};
pub use style::{
    TuiAlign, TuiBorder, TuiBorderSides, TuiColor, TuiLength, TuiPadding, TuiStyle, rgb_u8,
    rgba_f32,
};
pub use terminal::{
    CrosstermTerminalOps, RawModeGuard, TerminalGuard, TerminalLifecycleOps,
    ensure_panic_hook_installed,
};
pub use widgets::{
    TextBuffer, TuiChartKind, TuiNode, TuiSpan, ValueCallback, button, button_with_child, chart,
    checkbox, column, container, divider, empty, grid, input, markdown, mouse_area,
    normalized_ratio, opaque, progress, radio, rich_text, row, scroll_area, select, slider, spacer,
    stack, switch, table, text, text_editor, tooltip, tui_box, tui_gauge, tui_list, tui_sparkline,
    tui_status_bar,
};
