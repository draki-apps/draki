//! Engine-agnostic plugin trait, system event listener, commands, and bundle metadata.

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::lifecycle::AppHandle;
use crate::router::Location;
use crate::target::{DESKTOP_TARGETS, EngineKind, TargetPlatform};
use crate::theme::{ThemeMessage, ThemeMode};

/// Errors produced by Draki lifecycle management and plugins.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin `{plugin}` does not support target platform `{target}`")]
    UnsupportedPlatform {
        plugin: &'static str,
        target: TargetPlatform,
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

/// Engine-agnostic window operations dispatched through [`AppHandle`].
#[derive(Debug, Clone, PartialEq)]
pub enum WindowCommand {
    SetTitle(String),
    SetSize { width: f32, height: f32 },
    SetPosition { x: f32, y: f32 },
    SetMinimized(bool),
    SetMaximized(bool),
    SetVisible(bool),
    SetAlwaysOnTop(bool),
    SetDecorations(bool),
    Focus,
    Close,
    RequestScreenshot { request_id: u64 },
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemEvent {
    Booted,
    WindowReady { window_id: String },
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
    pub fn new(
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

    pub fn headless(window_id: &'a str) -> Self {
        Self::new(window_id, None, None)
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

/// Read-only context passed to plugin and user lifecycle hooks.
#[derive(Debug, Clone)]
pub struct BootContext {
    handle: AppHandle,
}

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

/// Cross-engine plugin interface executed by `draki-iced-core`, `draki-gpui-core`, and WASM hosts.
pub trait DrakiPlugin: Send + 'static {
    /// Unique lowercase plugin identifier (e.g. `"screenshot"`, `"tray"`).
    fn name(&self) -> &'static str;

    /// Target platforms supported by this plugin. Defaults to desktop platforms.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    /// Optional packaging metadata merged into platform manifests by `draki bundle`.
    fn bundle_metadata(&self) -> PluginBundleMetadata {
        PluginBundleMetadata::default()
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
