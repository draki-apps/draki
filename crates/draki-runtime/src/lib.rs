//! Target-agnostic core runtime primitives shared across all Draki engines (Iced, GPUI, WASM).

pub mod anim_debug;
pub mod chart_debug;
pub mod clock;
pub mod lifecycle;
pub mod mock_io;
pub mod plugin;
pub mod plugin_util;
pub mod resources;
pub mod router;
pub mod shortcut;
pub mod stack;
pub mod sync;
pub mod target;
pub mod theme;

pub use anim_debug::{
    AnimDebugSnapshot, anim_debug_snapshot, anim_replay_epoch, anim_scrub_secs, anim_time_scale,
    is_anim_paused, reset_anim_debug, set_anim_paused, set_anim_scrub_secs, set_anim_time_scale,
    trigger_anim_replay,
};
pub use chart_debug::{
    ChartOverride, LiveChartSeries, LiveChartSnapshot, active_chart_debug_count,
    all_chart_overrides, clear_chart_override, clear_live_charts, decrement_active_chart_debug,
    get_chart_override, increment_active_chart_debug, is_chart_debug_active, live_charts,
    report_live_chart, reset_chart_debug_active, set_chart_debug_active, set_chart_override,
};
pub use clock::AnimClock;
pub use lifecycle::{
    AppHandle, AppLifecycle, CommandReceiver, CommandRecvError, CommandRecvTimeoutError,
    CommandTryRecvError, DEFAULT_COMMAND_CAPACITY, HostWindowConfig, ListenerGuard, ListenerId,
};
pub use mock_io::{MockIoHub, MockIoJournalEntry, MockIoScopeGuard, MockIoSeed, TypeMap};
pub use plugin::{
    AppCommand, BootContext, ClosePolicy, DrakiPlugin, DummySystemEventListener,
    PRIMARY_WINDOW_LABEL, PluginBundleMetadata, PluginError, PluginEvent, PluginMetadata,
    RuntimeContext, SystemEvent, SystemEventListener, WindowCommand, WindowHandleRef,
    WindowOpenOptions, with_menu_event_handler_lock,
};
#[cfg(not(target_arch = "wasm32"))]
pub use plugin_util::{
    DEFAULT_PLUGIN_WORKER_CAPACITY, PluginEventPump, PluginTaskSubmitError, PluginTaskWorker,
};
pub use plugin_util::{
    StructuredPluginError, extract_plugin_correlation_id, is_plugin_error_kind,
    is_plugin_result_kind, json_escape_string, parse_plugin_result_payload,
    plugin_event_matches_command, validate_app_id,
};
#[cfg(unix)]
pub use plugin_util::{ensure_secure_unix_dir, ensure_secure_unix_dir_for_uid, unix_euid};
pub use resources::{DRAKI_RESOURCE_DIR_ENV, resolve_resource_path_with, resource_path};
pub use router::{
    DEFAULT_MAX_REDIRECT_HOPS, DrakiRoute, GuardDecision, Location, NavigationResult, RouteEvent,
    RouteGuard, Router, RouterMessage,
};
pub use shortcut::{
    KeyCode, Shortcut, ShortcutBinding, ShortcutKeyEvent, ShortcutModifiers, ShortcutParseError,
};
pub use stack::{
    BOX_FUTURE_THRESHOLD, box_pin_future, should_box_future, with_boxed_future_if_large,
};
pub use sync::{lock_or_recover, read_or_recover, write_or_recover};
pub use target::{
    ALL_ENGINES, ALL_TARGETS, BundleFormat, CARGO_ENCODED_RUSTFLAGS_SEP, DESKTOP_ENGINES,
    DESKTOP_TARGETS, EngineCapabilities, EngineKind, GUI_ENGINES, NATIVE_GUI_ENGINES,
    TargetPlatform, WASM_TARGETS,
};
pub use theme::{ThemeContext, ThemeMessage, ThemeMode, ThemePreference};
