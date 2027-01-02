//! Engine-agnostic plugin trait, system event listener, commands, and bundle metadata.

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::lifecycle::AppHandle;
use crate::router::Location;
use crate::target::{ALL_ENGINES, DESKTOP_TARGETS, EngineKind, TargetPlatform};
use crate::theme::{ThemeMessage, ThemeMode};

/// Errors produced by Draki lifecycle management and plugins.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin `{plugin}` does not support target platform `{target}`")]
    UnsupportedPlatform {
        plugin: &'static str,
        target: TargetPlatform,
    },

    #[error("plugin `{plugin}` does not support rendering engine `{engine}`")]
    UnsupportedEngine {
        plugin: &'static str,
        engine: EngineKind,
    },

    #[error("duplicate plugin registration for `{name}`")]
    DuplicatePlugin { name: &'static str },

    #[error("app command queue is full (capacity exceeded)")]
    CommandQueueFull,

    #[error("app command channel is closed")]
    CommandChannelClosed,

    #[error("plugin `{plugin}` failed during initialization: {message}")]
    InitFailed {
        plugin: &'static str,
        message: String,
    },

    #[error("plugin `{plugin}` operation failed: {message}")]
    OperationFailed {
        plugin: &'static str,
        message: String,
    },
}

/// Structured event emitted by a plugin into the host application event bus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginEvent {
    pub plugin: String,
    pub kind: String,
    pub payload: String,
}

impl PluginEvent {
    pub fn new(
        plugin: impl Into<String>,
        kind: impl Into<String>,
        payload: impl Into<String>,
    ) -> Self {
        Self {
            plugin: plugin.into(),
            kind: kind.into(),
            payload: payload.into(),
        }
    }
}

/// Logical identifier assigned to the primary application window.
pub const PRIMARY_WINDOW_LABEL: &str = "main";

/// Declarative configuration for opening a named secondary window at runtime.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowOpenOptions {
    pub label: String,
    #[serde(default = "default_window_route")]
    pub route: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default = "default_window_width")]
    pub width: f32,
    #[serde(default = "default_window_height")]
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_size: Option<(f32, f32)>,
    #[serde(default = "default_true")]
    pub decorations: bool,
    #[serde(default = "default_true")]
    pub resizable: bool,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default)]
    pub transparent_titlebar: bool,
    #[serde(default)]
    pub blurred_background: bool,
    #[serde(default)]
    pub exclude_from_switcher: bool,
    #[serde(default)]
    pub focus_if_exists: bool,
}

fn default_window_route() -> String {
    "/".to_string()
}

fn default_window_width() -> f32 {
    960.0
}

fn default_window_height() -> f32 {
    640.0
}

fn default_true() -> bool {
    true
}

impl WindowOpenOptions {
    /// Creates default secondary window options with the given logical `label`.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            route: default_window_route(),
            title: None,
            width: default_window_width(),
            height: default_window_height(),
            x: None,
            y: None,
            min_size: None,
            decorations: true,
            resizable: true,
            always_on_top: false,
            transparent_titlebar: false,
            blurred_background: false,
            exclude_from_switcher: false,
            focus_if_exists: false,
        }
    }

    pub fn route(mut self, route: impl Into<String>) -> Self {
        self.route = route.into();
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    pub fn position(mut self, x: f32, y: f32) -> Self {
        self.x = Some(x);
        self.y = Some(y);
        self
    }

    pub fn min_size(mut self, width: f32, height: f32) -> Self {
        self.min_size = Some((width, height));
        self
    }

    pub fn decorations(mut self, enabled: bool) -> Self {
        self.decorations = enabled;
        self
    }

    pub fn resizable(mut self, enabled: bool) -> Self {
        self.resizable = enabled;
        self
    }

    pub fn always_on_top(mut self, enabled: bool) -> Self {
        self.always_on_top = enabled;
        self
    }

    pub fn transparent_titlebar(mut self, enabled: bool) -> Self {
        self.transparent_titlebar = enabled;
        self
    }

    pub fn blurred_background(mut self, enabled: bool) -> Self {
        self.blurred_background = enabled;
        self
    }

    pub fn exclude_from_switcher(mut self, enabled: bool) -> Self {
        self.exclude_from_switcher = enabled;
        self
    }

    pub fn focus_if_exists(mut self, enabled: bool) -> Self {
        self.focus_if_exists = enabled;
        self
    }

    /// Converts geometry and chrome flags into an engine-agnostic [`crate::HostWindowConfig`].
    pub fn to_host_window_config(&self) -> crate::lifecycle::HostWindowConfig {
        crate::lifecycle::HostWindowConfig {
            title: self.title.clone(),
            width: self.width,
            height: self.height,
            min_size: self.min_size,
            decorations: self.decorations,
            transparent_titlebar: self.transparent_titlebar,
            blurred_background: self.blurred_background,
            resizable: self.resizable,
            always_on_top: self.always_on_top,
        }
    }
}

/// Engine-agnostic window operations dispatched through [`AppHandle`].
#[derive(Debug, Clone, PartialEq)]
pub enum WindowCommand {
    SetTitle(String),
    SetSize {
        width: f32,
        height: f32,
    },
    SetPosition {
        x: f32,
        y: f32,
    },
    SetMinimized(bool),
    SetMaximized(bool),
    SetVisible(bool),
    SetAlwaysOnTop(bool),
    SetDecorations(bool),
    Focus,
    Close,
    RequestScreenshot {
        request_id: u64,
    },
    Open(WindowOpenOptions),
    Target {
        label: String,
        command: Box<WindowCommand>,
    },
    NavigateWindow {
        label: String,
        location: Location,
    },
    /// Presents a native file preview (macOS Quick Look). Other platforms no-op.
    PreviewFile {
        path: String,
    },
    /// Dismisses an active native file preview (macOS Quick Look) and restores focus to the
    /// target window. Other platforms no-op.
    DismissPreviewFile,
    /// Focuses the input widget registered under `id` (for example `"spark-query"`).
    /// Engines without an input host no-op; GPUI applies this in the generated view.
    FocusInput {
        id: String,
    },
    /// Removes focus from all focused input elements within the target window.
    BlurInput,
    /// Scrolls the list or scroll container identified by `id` to item `index`.
    /// Engines without a matching view/scroll host no-op; GPUI forwards this to the view.
    ScrollToItem {
        id: String,
        index: usize,
    },
}

impl WindowCommand {
    /// Wraps `command` so it targets the window identified by `label`.
    pub fn for_window(label: impl Into<String>, command: WindowCommand) -> Self {
        Self::Target {
            label: label.into(),
            command: Box::new(command),
        }
    }
}

/// Host-level command pushed from user hooks, background threads, or plugins into the UI loop.
#[derive(Debug, Clone, PartialEq)]
pub enum AppCommand {
    Navigate(Location),
    Replace(Location),
    Back,
    Forward,
    Theme(ThemeMessage),
    Window(WindowCommand),
    Plugin(PluginEvent),
    Exit,
}

/// Lifecycle and system events broadcast to plugins, user hooks, and [`SystemEventListener`]s.
///
/// Window-scoped variants (`WindowReady`, `WindowClosed`, `WindowFocused`, `WindowBlurred`)
/// store the logical window label (`PRIMARY_WINDOW_LABEL` or a secondary window's label) in
/// `window_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemEvent {
    Booted,
    WindowReady { window_id: String },
    WindowClosed { window_id: String },
    WindowFocused { window_id: String },
    WindowBlurred { window_id: String },
    PreviewClosed { window_label: Option<String> },
    RouteChanged { pathname: String },
    ThemeChanged(ThemeMode),
    Plugin(PluginEvent),
    CloseRequested,
    ShuttingDown,
}

/// Observer interface for receiving lifecycle and plugin events from [`crate::AppLifecycle`].
pub trait SystemEventListener: Send + Sync {
    fn on_system_event(&self, event: &SystemEvent);
}

/// Null Object implementation of [`SystemEventListener`] that discards all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummySystemEventListener;

impl SystemEventListener for DummySystemEventListener {
    fn on_system_event(&self, _event: &SystemEvent) {}
}

/// Non-owning view of a native window handle passed into `on_window_ready` hooks.
#[derive(Debug, Clone, Copy)]
pub struct WindowHandleRef<'a> {
    window_id: &'a str,
    window: Option<RawWindowHandle>,
    display: Option<RawDisplayHandle>,
}

impl<'a> WindowHandleRef<'a> {
    /// Constructs a window handle view that may borrow native window and display handles.
    ///
    /// # Safety
    ///
    /// The caller must guarantee that any [`RawWindowHandle`] or [`RawDisplayHandle`] stored
    /// in this value remains valid for the entire lifetime `'a`. These handles are `Copy` and
    /// do not own their native window or display. Destroying, closing, or otherwise
    /// invalidating the backing objects before `'a` ends is undefined behavior. Pass `None`
    /// for both handles when no native objects are borrowed; [`Self::headless`] is the safe
    /// constructor for that case.
    pub unsafe fn new(
        window_id: &'a str,
        window: Option<RawWindowHandle>,
        display: Option<RawDisplayHandle>,
    ) -> Self {
        Self {
            window_id,
            window,
            display,
        }
    }

    /// Headless handle with no native window or display pointer.
    ///
    /// This is safe because no `RawWindowHandle` or `RawDisplayHandle` is stored.
    pub fn headless(window_id: &'a str) -> Self {
        // SAFETY: both handles are `None`, so this value does not borrow any native object.
        unsafe { Self::new(window_id, None, None) }
    }

    pub fn window_id(&self) -> &'a str {
        self.window_id
    }

    pub fn raw_window_handle(&self) -> Option<RawWindowHandle> {
        self.window
    }

    pub fn raw_display_handle(&self) -> Option<RawDisplayHandle> {
        self.display
    }
}

/// Policy controlling host application behavior when the last window closes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClosePolicy {
    /// Exit the host application when the last open window closes (default).
    #[default]
    QuitOnLastWindow,
    /// Keep the host application event loop running after the last window closes
    /// (for example tray/menubar apps or multi-window background hosts).
    KeepRunningOnLastWindow,
}

impl ClosePolicy {
    /// Returns `true` when closing the last window should terminate the application.
    pub const fn quits_on_last_window(self) -> bool {
        matches!(self, Self::QuitOnLastWindow)
    }

    /// Returns `true` when the application should stay alive after the last window closes.
    pub const fn keeps_running_on_last_window(self) -> bool {
        matches!(self, Self::KeepRunningOnLastWindow)
    }

    pub(crate) const fn to_u8(self) -> u8 {
        match self {
            Self::QuitOnLastWindow => 0,
            Self::KeepRunningOnLastWindow => 1,
        }
    }

    pub(crate) const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::KeepRunningOnLastWindow,
            _ => Self::QuitOnLastWindow,
        }
    }
}

/// Read-only context passed to plugin and user lifecycle hooks.
#[derive(Debug, Clone)]
pub struct BootContext {
    handle: AppHandle,
}

/// Type alias exposing [`BootContext`] as the runtime lifecycle context.
pub type RuntimeContext = BootContext;

impl BootContext {
    pub(crate) fn new(handle: AppHandle) -> Self {
        Self { handle }
    }

    pub fn handle(&self) -> &AppHandle {
        &self.handle
    }

    pub fn engine(&self) -> EngineKind {
        self.handle.engine()
    }

    pub fn target(&self) -> TargetPlatform {
        self.handle.target()
    }

    pub fn app_name(&self) -> &str {
        self.handle.app_name()
    }

    pub fn app_id(&self) -> &str {
        self.handle.app_id()
    }

    /// Returns the active [`ClosePolicy`] for the host application.
    pub fn close_policy(&self) -> ClosePolicy {
        self.handle.close_policy()
    }

    /// Updates the active [`ClosePolicy`] for the host application.
    pub fn set_close_policy(&self, policy: ClosePolicy) {
        self.handle.set_close_policy(policy);
    }
}

/// Platform packaging metadata contributed by a plugin and merged by `draki bundle`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginBundleMetadata {
    #[serde(default)]
    pub macos_info_plist: Vec<(String, String)>,
    #[serde(default)]
    pub macos_url_schemes: Vec<String>,
    #[serde(default)]
    pub linux_mime_types: Vec<String>,
    #[serde(default)]
    pub windows_url_schemes: Vec<String>,
    #[serde(default)]
    pub entitlements: Vec<String>,
}

impl PluginBundleMetadata {
    /// Merges another metadata set into `self`, deduplicating repeated entries while preserving order.
    pub fn merge_from(&mut self, other: Self) {
        for (key, value) in other.macos_info_plist {
            if let Some(existing) = self.macos_info_plist.iter_mut().find(|(k, _)| k == &key) {
                existing.1 = value;
            } else {
                self.macos_info_plist.push((key, value));
            }
        }
        extend_unique(&mut self.macos_url_schemes, other.macos_url_schemes);
        extend_unique(&mut self.linux_mime_types, other.linux_mime_types);
        extend_unique(&mut self.windows_url_schemes, other.windows_url_schemes);
        extend_unique(&mut self.entitlements, other.entitlements);
    }
}

fn extend_unique(target: &mut Vec<String>, incoming: Vec<String>) {
    for item in incoming {
        if !target.contains(&item) {
            target.push(item);
        }
    }
}

/// Static metadata describing a plugin's identity, engine/target compatibility,
/// and optional platform packaging contributions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginMetadata {
    pub name: &'static str,
    pub supported_targets: &'static [TargetPlatform],
    pub supported_engines: &'static [EngineKind],
    pub bundle_metadata: PluginBundleMetadata,
}

impl PluginMetadata {
    /// Returns `true` if this plugin supports the given target platform.
    pub fn supports_target(&self, target: TargetPlatform) -> bool {
        self.supported_targets.contains(&target)
    }

    /// Returns `true` if this plugin supports the given rendering engine.
    pub fn supports_engine(&self, engine: EngineKind) -> bool {
        self.supported_engines.contains(&engine)
    }
}

/// Cross-engine plugin interface executed by `draki-iced-core`, `draki-gpui-core`,
/// hosts.
pub trait DrakiPlugin: Send + 'static {
    /// Unique lowercase plugin identifier (e.g. `"screenshot"`, `"tray"`).
    fn name(&self) -> &'static str;

    /// Target platforms supported by this plugin. Defaults to desktop platforms.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    /// Rendering engines supported by this plugin. Defaults to all engines.
    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }

    /// Optional packaging metadata merged into platform manifests by `draki bundle`.
    fn bundle_metadata(&self) -> PluginBundleMetadata {
        PluginBundleMetadata::default()
    }

    /// Returns a structured metadata snapshot combining identity, target/engine support,
    /// and packaging metadata.
    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: self.name(),
            supported_targets: self.supported_targets(),
            supported_engines: self.supported_engines(),
            bundle_metadata: self.bundle_metadata(),
        }
    }

    /// Optional [`ClosePolicy`] requested when this plugin is registered on [`crate::AppLifecycle`].
    ///
    /// Plugins that manage secondary/background windows or tray residency can override this
    /// to return `Some(ClosePolicy::KeepRunningOnLastWindow)` instead of requiring engines
    /// to hardcode plugin names.
    fn requested_close_policy(&self) -> Option<ClosePolicy> {
        None
    }

    /// Invoked on the host main thread during application boot.
    fn on_boot(&mut self, _ctx: &BootContext) -> Result<(), PluginError> {
        Ok(())
    }

    /// Invoked once the primary native window has been created.
    fn on_window_ready(
        &mut self,
        _ctx: &BootContext,
        _window: &WindowHandleRef<'_>,
    ) -> Result<(), PluginError> {
        Ok(())
    }

    /// Invoked whenever a lifecycle or plugin event is dispatched.
    fn on_event(&mut self, _ctx: &BootContext, _event: &SystemEvent) {}

    /// Invoked during graceful shutdown in reverse registration order.
    fn on_shutdown(&mut self, _ctx: &BootContext) {}
}

/// Serializes installation of `muda::MenuEvent::set_event_handler`.
///
/// `muda` stores a single process-wide handler (`Option<MenuEventHandler>`). Desktop plugins
/// such as menu and tray must hold this lock across the entire swap, capture the previous
/// handler, and chain events they do not handle. Without the lock, two plugins can each observe
/// `None` and the later `set_event_handler` drops the earlier plugin's events.
pub fn with_menu_event_handler_lock<R>(install: impl FnOnce() -> R) -> R {
    use std::sync::Mutex;
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = crate::sync::lock_or_recover(&LOCK);
    install()
}
