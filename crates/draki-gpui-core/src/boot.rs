//! Application bootstrap for GPUI 0.3 + `gpui-component 1.1` with unified glass titlebar
//! defaults and full [`draki_runtime::AppLifecycle`] integration.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::future::Future as _;
use std::sync::{Arc, Mutex, Weak};
use std::task::{Poll, Waker};

use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, HostWindowConfig, PRIMARY_WINDOW_LABEL, SystemEvent,
    ThemeMessage, ThemeMode, ThemePreference, WindowCommand, WindowHandleRef, WindowOpenOptions,
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Entity, Pixels, Render,
    TaskExt as _, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowId, WindowKind, WindowOptions, point, px, size,
};
use gpui_component::Root;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::theme::{
    apply_theme, current_theme_preference, from_gpui_theme_mode, set_current_theme_preference,
    sync_system_theme, theme_preference_from_message,
};

gpui::actions!(draki_quick_look, [DrakiQuickLookClose]);

struct ActivePreview {
    lifecycle: Weak<Mutex<AppLifecycle>>,
    window_label: Option<String>,
}

static ACTIVE_PREVIEW: Mutex<Option<ActivePreview>> = Mutex::new(None);

#[cfg(any(target_os = "macos", test))]
fn set_active_preview(lifecycle: Weak<Mutex<AppLifecycle>>, window_label: Option<String>) {
    *ACTIVE_PREVIEW
        .lock()
        .expect("gpui active preview mutex poisoned") = Some(ActivePreview {
        lifecycle,
        window_label,
    });
}

fn emit_preview_closed_if_active() -> bool {
    let active = ACTIVE_PREVIEW
        .lock()
        .expect("gpui active preview mutex poisoned")
        .take();
    let Some(active) = active else {
        return false;
    };
    if let Some(lc) = active.lifecycle.upgrade() {
        let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
        guard.dispatch_event(&SystemEvent::PreviewClosed {
            window_label: active.window_label,
        });
    }
    true
}

fn notify_preview_dismissed(
    dismissed: bool,
    window_label: &str,
    lifecycle: &Weak<Mutex<AppLifecycle>>,
) {
    if emit_preview_closed_if_active() || !dismissed {
        return;
    }
    if let Some(lc) = lifecycle.upgrade() {
        let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
        guard.dispatch_event(&SystemEvent::PreviewClosed {
            window_label: Some(window_label.to_string()),
        });
    }
}

#[cfg(test)]
pub(crate) fn reset_active_preview_for_test() {
    *ACTIVE_PREVIEW
        .lock()
        .expect("gpui active preview mutex poisoned") = None;
}

type PluginEventHook = fn(&str, &str, &str) -> bool;

static PLUGIN_EVENT_HOOKS: Mutex<Vec<PluginEventHook>> = Mutex::new(Vec::new());

/// Registers a callback for host plugin events that are not results or errors.
///
/// Returning `true` asks the generated view to redraw. Apps can use this to
/// refresh UI from plugin events without patching generated command handlers.
pub fn register_plugin_event_hook(hook: PluginEventHook) {
    PLUGIN_EVENT_HOOKS
        .lock()
        .expect("plugin event hook mutex poisoned")
        .push(hook);
}

/// Invokes every hook registered with [`register_plugin_event_hook`].
///
/// Returns `true` when any hook requests a redraw.
pub fn dispatch_plugin_event_hooks(plugin: &str, kind: &str, payload: &str) -> bool {
    let hooks = {
        let guard = PLUGIN_EVENT_HOOKS
            .lock()
            .expect("plugin event hook mutex poisoned");
        if guard.is_empty() {
            return false;
        }
        guard.clone()
    };
    let mut refresh = false;
    for hook in hooks {
        if hook(plugin, kind, payload) {
            refresh = true;
        }
    }
    refresh
}

/// Returns `true` when at least one process-wide plugin event hook is registered.
pub fn has_plugin_event_hooks() -> bool {
    !PLUGIN_EVENT_HOOKS
        .lock()
        .expect("plugin event hook mutex poisoned")
        .is_empty()
}

#[cfg(test)]
pub(crate) fn reset_plugin_event_hooks_for_test() {
    PLUGIN_EVENT_HOOKS
        .lock()
        .expect("plugin event hook mutex poisoned")
        .clear();
}

type WindowThemeSyncFn = Box<dyn Fn(ThemePreference, ThemeMode, ThemeMode, &mut App)>;

/// Per-window predicate deciding whether a host [`draki_runtime::PluginEvent`] applies to a
/// given window (e.g. matching in-flight plugin request waiters or subscribed page hooks),
/// allowing unrelated/hidden windows to skip `PluginEvent` cloning and GPUI window wakeups.
pub type WindowPluginEventFilter = Box<dyn Fn(&draki_runtime::PluginEvent) -> bool>;

thread_local! {
    static GPUI_WINDOW_THEME_LISTENERS: std::cell::RefCell<Vec<(WindowId, WindowThemeSyncFn)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static GPUI_WINDOW_PLUGIN_FILTERS: std::cell::RefCell<Vec<(WindowId, WindowPluginEventFilter)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Registers a per-window predicate filtering which [`draki_runtime::PluginEvent`]s wake `window_id`.
pub fn register_window_plugin_filter(
    window_id: WindowId,
    filter: impl Fn(&draki_runtime::PluginEvent) -> bool + 'static,
) {
    GPUI_WINDOW_PLUGIN_FILTERS.with(|cell| {
        let mut list = cell.borrow_mut();
        list.retain(|(id, _)| *id != window_id);
        list.push((window_id, Box::new(filter)));
    });
}

/// Unregisters a window's plugin event filter on window close.
pub fn unregister_window_plugin_filter(window_id: WindowId) {
    GPUI_WINDOW_PLUGIN_FILTERS.with(|cell| {
        cell.borrow_mut().retain(|(id, _)| *id != window_id);
    });
}

/// Returns whether `window_id` has registered a per-window plugin event filter.
pub fn has_window_plugin_filter(window_id: WindowId) -> bool {
    GPUI_WINDOW_PLUGIN_FILTERS.with(|cell| cell.borrow().iter().any(|(id, _)| *id == window_id))
}

/// Returns `true` when `event` should wake and dispatch to `window_id`.
///
/// Windows without a registered [`WindowPluginEventFilter`] default to `true` for full
/// backwards compatibility; when process-wide [`register_plugin_event_hook`] callbacks are
/// installed, events are also delivered so global hooks can request redraws.
pub fn should_deliver_plugin_event_to_window(
    window_id: WindowId,
    event: &draki_runtime::PluginEvent,
) -> bool {
    if has_plugin_event_hooks() {
        return true;
    }
    GPUI_WINDOW_PLUGIN_FILTERS.with(|cell| {
        let list = cell.borrow();
        match list.iter().find(|(id, _)| *id == window_id) {
            Some((_, filter)) => filter(event),
            None => true,
        }
    })
}

/// Registers a per-window callback invoked whenever another window updates the process-wide theme.
pub fn register_window_theme_listener(
    window_id: WindowId,
    listener: impl Fn(ThemePreference, ThemeMode, ThemeMode, &mut App) + 'static,
) {
    GPUI_WINDOW_THEME_LISTENERS.with(|cell| {
        let mut list = cell.borrow_mut();
        list.retain(|(id, _)| *id != window_id);
        list.push((window_id, Box::new(listener)));
    });
}

/// Unregisters a window's theme sync listener on window close.
pub fn unregister_window_theme_listener(window_id: WindowId) {
    GPUI_WINDOW_THEME_LISTENERS.with(|cell| {
        cell.borrow_mut().retain(|(id, _)| *id != window_id);
    });
}

/// Returns whether `window_id` has registered a live theme sync listener.
pub fn has_window_theme_listener(window_id: WindowId) -> bool {
    GPUI_WINDOW_THEME_LISTENERS.with(|cell| cell.borrow().iter().any(|(id, _)| *id == window_id))
}

/// Broadcasts a resolved theme change to all registered windows except `origin`.
pub fn broadcast_theme_to_other_windows(
    origin: Option<WindowId>,
    pref: ThemePreference,
    mode: ThemeMode,
    system_mode: ThemeMode,
    cx: &mut App,
) {
    let target_ids: Vec<WindowId> = GPUI_WINDOW_THEME_LISTENERS.with(|cell| {
        cell.borrow()
            .iter()
            .filter(|(id, _)| Some(*id) != origin)
            .map(|(id, _)| *id)
            .collect()
    });
    for target_id in target_ids {
        let entry = GPUI_WINDOW_THEME_LISTENERS.with(|cell| {
            let mut list = cell.borrow_mut();
            list.iter()
                .position(|(id, _)| *id == target_id)
                .map(|idx| list.swap_remove(idx))
        });
        if let Some((id, cb)) = entry {
            cb(pref, mode, system_mode, cx);
            GPUI_WINDOW_THEME_LISTENERS.with(|cell| {
                let mut list = cell.borrow_mut();
                if !list.iter().any(|(existing, _)| *existing == id) {
                    list.push((id, cb));
                }
            });
        }
    }
}

pub(crate) fn resolve_concrete_theme_message(
    msg: ThemeMessage,
    current_mode: ThemeMode,
) -> ThemeMessage {
    match msg {
        ThemeMessage::Toggle => {
            if current_mode.is_dark() {
                ThemeMessage::SetLight
            } else {
                ThemeMessage::SetDark
            }
        }
        other => other,
    }
}

/// Declarative window and theme configuration passed to [`run_app`], [`run_app_with_lifecycle`],
/// and [`run_multi_window_app`].
#[derive(Debug, Clone)]
pub struct WindowConfig {
    pub title: String,
    pub app_id: Option<String>,
    pub width: f32,
    pub height: f32,
    pub position: Option<(f32, f32)>,
    pub min_size: Option<(f32, f32)>,
    pub decorations: bool,
    pub resizable: bool,
    pub always_on_top: bool,
    pub transparent_titlebar: bool,
    pub blurred_background: bool,
    pub traffic_light_position: Option<(f32, f32)>,
    pub default_theme: ThemeMode,
    /// When `true` on macOS, the process starts as [`gpui::ActivationPolicy::Accessory`]
    /// (no Dock icon) without switching the platform into a headless renderer.
    pub accessory: bool,
    /// When `true` on macOS, excludes the window from Mission Control / window switcher cycling
    /// and the Window menu, keeping it available across Spaces and full-screen apps.
    pub exclude_from_switcher: bool,
    pub embedded_fonts: Vec<Cow<'static, [u8]>>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Draki App".to_string(),
            app_id: None,
            width: 1280.0,
            height: 820.0,
            position: None,
            min_size: None,
            decorations: true,
            resizable: true,
            always_on_top: false,
            transparent_titlebar: true,
            blurred_background: true,
            traffic_light_position: Some((14.0, 14.0)),
            default_theme: ThemeMode::Dark,
            accessory: false,
            exclude_from_switcher: false,
            embedded_fonts: Vec::new(),
        }
    }
}

impl WindowConfig {
    /// Creates a new [`WindowConfig`] with the specified window title.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    /// Converts an engine-agnostic [`HostWindowConfig`] into a GPUI [`WindowConfig`].
    pub fn from_host_config(host: &HostWindowConfig, fallback_title: impl Into<String>) -> Self {
        let traffic_light_position = if host.decorations && host.transparent_titlebar {
            Some((14.0, 14.0))
        } else {
            None
        };
        Self {
            title: host.title.clone().unwrap_or_else(|| fallback_title.into()),
            app_id: None,
            width: host.width,
            height: host.height,
            position: None,
            min_size: host.min_size,
            decorations: host.decorations,
            resizable: host.resizable,
            always_on_top: host.always_on_top,
            transparent_titlebar: host.transparent_titlebar,
            blurred_background: host.blurred_background,
            traffic_light_position,
            default_theme: ThemeMode::Dark,
            accessory: false,
            exclude_from_switcher: false,
            embedded_fonts: Vec::new(),
        }
    }

    /// Converts [`WindowOpenOptions`] into a GPUI [`WindowConfig`], preserving explicit position.
    pub fn from_open_options(
        options: &WindowOpenOptions,
        fallback_title: impl Into<String>,
    ) -> Self {
        let mut cfg = Self::from_host_config(&options.to_host_window_config(), fallback_title);
        if let (Some(x), Some(y)) = (options.x, options.y) {
            cfg.position = Some((x, y));
        }
        cfg.exclude_from_switcher = options.exclude_from_switcher;
        cfg
    }

    /// Sets the desktop application identifier used by window managers.
    pub fn app_id(mut self, id: impl Into<String>) -> Self {
        self.app_id = Some(id.into());
        self
    }

    /// Sets the initial window dimensions in logical pixels.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Sets the initial window top-left position in logical screen coordinates.
    pub fn position(mut self, x: f32, y: f32) -> Self {
        self.position = Some((x, y));
        self
    }

    /// Sets the minimum window dimensions in logical pixels.
    pub fn min_size(mut self, width: f32, height: f32) -> Self {
        self.min_size = Some((width, height));
        self
    }

    /// Enables or disables standard window titlebar / chrome decorations.
    pub fn decorations(mut self, enabled: bool) -> Self {
        self.decorations = enabled;
        self
    }

    /// Enables or disables user window resizing.
    pub fn resizable(mut self, enabled: bool) -> Self {
        self.resizable = enabled;
        self
    }

    /// Controls whether the window floats above normal application windows.
    pub fn always_on_top(mut self, enabled: bool) -> Self {
        self.always_on_top = enabled;
        self
    }

    /// Sets the initial [`ThemeMode`].
    pub fn default_theme(mut self, mode: ThemeMode) -> Self {
        self.default_theme = mode;
        self
    }

    /// On macOS, starts the app as an accessory (no Dock icon) when `enabled`.
    ///
    /// This only sets the initial activation policy. Windows still open and render.
    /// Other platforms ignore the flag.
    pub fn accessory(mut self, enabled: bool) -> Self {
        self.accessory = enabled;
        self
    }

    /// On macOS, excludes the window from Mission Control / switcher cycling and the Window menu.
    ///
    /// Other platforms ignore the flag.
    pub fn exclude_from_switcher(mut self, enabled: bool) -> Self {
        self.exclude_from_switcher = enabled;
        self
    }

    /// Enables or disables the macOS/Windows unified transparent titlebar.
    pub fn transparent_titlebar(mut self, enabled: bool) -> Self {
        self.transparent_titlebar = enabled;
        self
    }

    /// Enables or disables blurred translucent vibrancy behind the window surface.
    pub fn blurred_background(mut self, enabled: bool) -> Self {
        self.blurred_background = enabled;
        self
    }

    /// Attaches embedded font payloads loaded via `cx.text_system().add_fonts(...)`.
    pub fn embedded_fonts(mut self, fonts: Vec<Cow<'static, [u8]>>) -> Self {
        self.embedded_fonts = fonts;
        self
    }
}

/// Builds the platform-appropriate GPUI [`gpui::Application`].
///
/// On WebAssembly (`wasm32`), installs panic/logging hooks via `gpui_platform::web_init()` and
/// boots the single-threaded browser platform so apps work on static hosts (including GitHub
/// Pages) without requiring `SharedArrayBuffer` / COOP+COEP headers.
/// macOS accessory startup uses [`gpui::WindowingRequest::Headless`], which sets
/// [`gpui::ActivationPolicy::Accessory`] before `run` without `state.headless = true`.
fn startup_windowing_request(accessory: bool) -> Option<gpui::WindowingRequest> {
    #[cfg(all(target_os = "macos", not(target_family = "wasm")))]
    {
        if accessory {
            return Some(gpui::WindowingRequest::Headless);
        }
        None
    }
    #[cfg(not(all(target_os = "macos", not(target_family = "wasm"))))]
    {
        let _ = accessory;
        None
    }
}

/// Builds the platform-appropriate GPUI [`gpui::Application`].
///
/// On WebAssembly (`wasm32`), installs panic/logging hooks via `gpui_platform::web_init()` and
/// boots the single-threaded browser platform so apps work on static hosts (including GitHub
/// Pages) without requiring `SharedArrayBuffer` / COOP+COEP headers.
fn create_gpui_application(accessory: bool) -> gpui::Application {
    let request = startup_windowing_request(accessory);
    #[cfg(target_family = "wasm")]
    {
        let _ = request;
        gpui_platform::web_init();
        gpui_platform::single_threaded_web()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let app = gpui_platform::application();
        match request {
            Some(request) => app.with_windowing(request),
            None => app,
        }
    }
}

/// Chooses the GPUI [`WindowKind`] for `always_on_top` desktop windows.
///
/// Linux maps `always_on_top` to [`WindowKind::Floating`] because [`WindowKind::PopUp`] sets
/// X11 `override_redirect = true`, which breaks keyboard focus under Linux window managers.
fn always_on_top_window_kind(is_linux: bool) -> WindowKind {
    if is_linux {
        WindowKind::Floating
    } else {
        WindowKind::PopUp
    }
}

/// Builds GPUI [`WindowOptions`] from a [`WindowConfig`] for either desktop (`is_wasm = false`)
/// or WebAssembly (`is_wasm = true`) targets using precomputed window bounds.
fn build_window_options_for_target(
    config: &WindowConfig,
    bounds: Bounds<Pixels>,
    is_wasm: bool,
) -> WindowOptions {
    let traffic_light_position = if config.transparent_titlebar {
        config
            .traffic_light_position
            .map(|(x, y)| point(px(x), px(y)))
    } else {
        None
    };

    let (window_bounds, kind) = if is_wasm {
        (None, WindowKind::Normal)
    } else {
        (
            Some(WindowBounds::Windowed(bounds)),
            if config.always_on_top {
                always_on_top_window_kind(cfg!(target_os = "linux"))
            } else {
                WindowKind::Normal
            },
        )
    };

    WindowOptions {
        window_bounds,
        titlebar: if config.decorations {
            Some(TitlebarOptions {
                title: if config.transparent_titlebar {
                    None
                } else {
                    Some(config.title.clone().into())
                },
                appears_transparent: config.transparent_titlebar,
                traffic_light_position,
            })
        } else {
            None
        },
        kind,
        is_resizable: config.resizable,
        window_decorations: if config.decorations {
            None
        } else {
            Some(WindowDecorations::Client)
        },
        app_id: config.app_id.clone(),
        window_min_size: config.min_size.map(|(w, h)| size(px(w), px(h))),
        window_background: if config.blurred_background {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        },
        ..Default::default()
    }
}

/// Builds GPUI [`WindowOptions`] from a [`WindowConfig`] using precomputed window bounds.
fn build_window_options_with_bounds(
    config: &WindowConfig,
    bounds: Bounds<Pixels>,
) -> WindowOptions {
    build_window_options_for_target(config, bounds, cfg!(target_family = "wasm"))
}

/// Builds GPUI [`WindowOptions`] from a [`WindowConfig`].
pub fn build_window_options(config: &WindowConfig, cx: &App) -> WindowOptions {
    let bounds = if let Some((x, y)) = config.position {
        Bounds::new(
            point(px(x), px(y)),
            size(px(config.width), px(config.height)),
        )
    } else {
        Bounds::centered(None, size(px(config.width), px(config.height)), cx)
    };
    build_window_options_with_bounds(config, bounds)
}

trait WindowCommandTarget {
    fn set_title(&mut self, title: &str);
    fn resize(&mut self, width: f32, height: f32);
    fn minimize(&mut self);
    fn activate(&mut self);
    fn is_maximized(&self) -> bool;
    fn zoom(&mut self);
    /// Hides only this target window. Must not hide the process or any other window.
    fn hide_window(&mut self);
    fn activate_app_and_window(&mut self);
    fn close(&mut self);
    fn preview_file(&mut self, path: &str);
    fn dismiss_preview_file(&mut self);
    fn blur_input(&mut self);
}

impl WindowCommandTarget for (&mut Window, &mut App) {
    fn set_title(&mut self, title: &str) {
        self.0.set_window_title(title);
    }

    fn resize(&mut self, width: f32, height: f32) {
        self.0.resize(size(px(width), px(height)));
    }

    fn minimize(&mut self) {
        self.0.minimize_window();
    }

    fn activate(&mut self) {
        self.0.activate_window();
    }

    fn is_maximized(&self) -> bool {
        self.0.is_maximized()
    }

    fn zoom(&mut self) {
        self.0.zoom_window();
    }

    fn hide_window(&mut self) {
        // Never call `cx.hide()` / `platform.hide()`: on macOS that is `NSApplication::hide`
        // and would order out every window, including an independently opened Settings window.
        hide_target_window(self.0);
    }

    fn activate_app_and_window(&mut self) {
        self.1.activate(true);
        self.0.activate_window();
    }

    fn close(&mut self) {
        self.0.remove_window();
    }

    fn preview_file(&mut self, path: &str) {
        preview_target_file(self.0, path);
    }

    fn dismiss_preview_file(&mut self) {
        let _ = dismiss_target_preview_file(self.0);
        let _ = emit_preview_closed_if_active();
    }

    fn blur_input(&mut self) {
        self.0.blur(self.1);
    }
}

fn apply_window_command_to(command: WindowCommand, target: &mut impl WindowCommandTarget) {
    match command {
        WindowCommand::SetTitle(title) => target.set_title(&title),
        WindowCommand::SetSize { width, height } => target.resize(width, height),
        WindowCommand::SetMinimized(true) => target.minimize(),
        WindowCommand::SetMinimized(false) => target.activate(),
        WindowCommand::SetMaximized(maximize) => {
            if target.is_maximized() != maximize {
                target.zoom();
            }
        }
        WindowCommand::SetVisible(false) => target.hide_window(),
        WindowCommand::SetVisible(true) | WindowCommand::Focus => target.activate_app_and_window(),
        WindowCommand::Close => target.close(),
        WindowCommand::PreviewFile { path } => target.preview_file(&path),
        WindowCommand::DismissPreviewFile => target.dismiss_preview_file(),
        WindowCommand::BlurInput => target.blur_input(),
        WindowCommand::SetPosition { .. }
        | WindowCommand::SetAlwaysOnTop(_)
        | WindowCommand::SetDecorations(_)
        | WindowCommand::RequestScreenshot { .. }
        | WindowCommand::Open(_)
        | WindowCommand::Target { .. }
        | WindowCommand::NavigateWindow { .. }
        | WindowCommand::FocusInput { .. }
        | WindowCommand::ScrollToItem { .. } => {}
    }
}

/// Applies an engine-agnostic [`WindowCommand`] to a live GPUI [`Window`].
pub fn apply_window_command(command: WindowCommand, window: &mut Window, cx: &mut App) {
    let mut target = (window, cx);
    apply_window_command_to(command, &mut target);
}

fn apply_window_command_with_lifecycle(
    command: WindowCommand,
    window: &mut Window,
    cx: &mut App,
    window_label: &str,
    lifecycle: &Weak<Mutex<AppLifecycle>>,
) {
    match command {
        WindowCommand::PreviewFile { path } => {
            preview_target_file(window, &path);
            sync_active_preview_after_open(window_label, lifecycle);
        }
        WindowCommand::DismissPreviewFile => {
            let dismissed = dismiss_target_preview_file(window);
            notify_preview_dismissed(dismissed, window_label, lifecycle);
        }
        other => apply_window_command(other, window, cx),
    }
}

/// Presents a native file preview. macOS uses Quick Look; other platforms no-op.
fn preview_target_file(window: &Window, path: &str) {
    #[cfg(target_os = "macos")]
    {
        window.preview_file(std::path::Path::new(path), &DrakiQuickLookClose);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, path, DrakiQuickLookClose);
    }
}

/// Dismisses an active native file preview and restores focus to `window`.
///
/// Returns `true` when a visible preview panel was dismissed. Non-macOS targets no-op.
fn dismiss_target_preview_file(window: &Window) -> bool {
    #[cfg(target_os = "macos")]
    {
        dismiss_preview_file_macos(window)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        false
    }
}

fn sync_active_preview_after_open(window_label: &str, lifecycle: &Weak<Mutex<AppLifecycle>>) {
    #[cfg(target_os = "macos")]
    {
        if is_quick_look_panel_visible_macos() {
            ensure_quick_look_close_observer_macos();
            set_active_preview(Weak::clone(lifecycle), Some(window_label.to_string()));
        } else {
            let _ = emit_preview_closed_if_active();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window_label, lifecycle);
    }
}

fn sync_preview_closed_on_activation() {
    #[cfg(target_os = "macos")]
    {
        if !is_quick_look_panel_visible_macos() {
            let _ = emit_preview_closed_if_active();
        }
    }
}

fn close_quick_look_and_notify() {
    #[cfg(target_os = "macos")]
    {
        order_out_quick_look_panel_macos();
    }
    let _ = emit_preview_closed_if_active();
}

#[cfg(target_os = "macos")]
fn shared_quick_look_panel_if_exists_macos() -> Option<*mut objc2::runtime::AnyObject> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    let panel_class = AnyClass::get(c"QLPreviewPanel")?;
    // SAFETY: Main thread only; `sharedPreviewPanelExists` guards against lazy initialization.
    unsafe {
        let exists: bool = msg_send![panel_class, sharedPreviewPanelExists];
        if !exists {
            return None;
        }
        let panel: *mut AnyObject = msg_send![panel_class, sharedPreviewPanel];
        (!panel.is_null()).then_some(panel)
    }
}

#[cfg(target_os = "macos")]
fn native_ns_window_macos(window: &Window) -> Option<*mut objc2::runtime::AnyObject> {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use raw_window_handle::RawWindowHandle;

    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    let ns_view = appkit.ns_view.as_ptr() as *mut AnyObject;
    // SAFETY: `ns_view` is the live GPUI NSView for `window` on the main thread.
    let ns_window: *mut AnyObject = unsafe { msg_send![ns_view, window] };
    (!ns_window.is_null()).then_some(ns_window)
}

#[cfg(target_os = "macos")]
fn is_quick_look_panel_visible_macos() -> bool {
    use objc2::msg_send;

    let Some(panel) = shared_quick_look_panel_if_exists_macos() else {
        return false;
    };
    // SAFETY: Main thread only; `panel` is a non-null live `QLPreviewPanel`.
    unsafe { msg_send![panel, isVisible] }
}

#[cfg(target_os = "macos")]
fn order_out_quick_look_panel_macos() -> bool {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    let Some(panel) = shared_quick_look_panel_if_exists_macos() else {
        return false;
    };
    // SAFETY: Main thread only; `panel` is a non-null live `QLPreviewPanel`.
    unsafe {
        let was_visible: bool = msg_send![panel, isVisible];
        let _: () = msg_send![panel, orderOut: std::ptr::null_mut::<AnyObject>()];
        was_visible
    }
}

#[cfg(target_os = "macos")]
fn dismiss_preview_file_macos(window: &Window) -> bool {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    let was_visible = order_out_quick_look_panel_macos();
    if let Some(ns_window) = native_ns_window_macos(window) {
        // SAFETY: `ns_window` is the live NSWindow for `window` on the main thread.
        unsafe {
            let _: () = msg_send![
                ns_window,
                makeKeyAndOrderFront: std::ptr::null_mut::<AnyObject>()
            ];
        }
    }
    window.activate_window();
    was_visible
}

#[cfg(target_os = "macos")]
fn ensure_quick_look_close_observer_macos() {
    use std::ffi::c_char;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
    use objc2::{msg_send, sel};

    static OBSERVER_PTR: OnceLock<usize> = OnceLock::new();
    static OBSERVED_PANEL_PTR: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn on_preview_panel_will_close(
        _this: &AnyObject,
        _sel: Sel,
        _notification: *mut AnyObject,
    ) {
        let _ = emit_preview_closed_if_active();
    }

    let Some(panel) = shared_quick_look_panel_if_exists_macos() else {
        return;
    };
    let panel_ptr = panel as usize;

    let observer_ptr = *OBSERVER_PTR.get_or_init(|| {
        let cls = AnyClass::get(c"DrakiQuickLookCloseObserver").unwrap_or_else(|| {
            let superclass =
                AnyClass::get(c"NSObject").expect("NSObject class must exist on macOS");
            let mut builder = ClassBuilder::new(c"DrakiQuickLookCloseObserver", superclass)
                .expect("DrakiQuickLookCloseObserver class registration must succeed");
            // SAFETY: Signature matches `-(void)onPreviewPanelWillClose:(NSNotification *)`.
            unsafe {
                builder.add_method(
                    sel!(onPreviewPanelWillClose:),
                    on_preview_panel_will_close as extern "C" fn(_, _, _),
                );
            }
            builder.register()
        });
        // SAFETY: Allocates a process-lifetime singleton NSObject subclass instance.
        unsafe {
            let obj: *mut AnyObject = msg_send![cls, new];
            obj as usize
        }
    });
    if observer_ptr == 0 {
        return;
    }

    let previous = OBSERVED_PANEL_PTR.swap(panel_ptr, Ordering::AcqRel);
    if previous == panel_ptr {
        return;
    }

    let Some(center_class) = AnyClass::get(c"NSNotificationCenter") else {
        OBSERVED_PANEL_PTR.store(previous, Ordering::Release);
        return;
    };
    let Some(ns_string_class) = AnyClass::get(c"NSString") else {
        OBSERVED_PANEL_PTR.store(previous, Ordering::Release);
        return;
    };
    // SAFETY: Main thread only. Registers the singleton observer for `NSWindowWillCloseNotification`
    // scoped to the live `QLPreviewPanel` instance.
    unsafe {
        let center: *mut AnyObject = msg_send![center_class, defaultCenter];
        let notif_name: *mut AnyObject = msg_send![
            ns_string_class,
            stringWithUTF8String: c"NSWindowWillCloseNotification".as_ptr() as *const c_char
        ];
        if center.is_null() || notif_name.is_null() {
            OBSERVED_PANEL_PTR.store(previous, Ordering::Release);
            return;
        }
        let observer = observer_ptr as *mut AnyObject;
        if previous != 0 {
            let _: () = msg_send![
                center,
                removeObserver: observer,
                name: notif_name,
                object: previous as *mut AnyObject
            ];
        }
        let _: () = msg_send![
            center,
            addObserver: observer,
            selector: sel!(onPreviewPanelWillClose:),
            name: notif_name,
            object: panel
        ];
    }
}

#[cfg(any(target_os = "macos", test))]
fn switcher_excluded_collection_behavior(current: usize) -> usize {
    const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
    const MOVE_TO_ACTIVE_SPACE: usize = 1 << 1;
    const MANAGED: usize = 1 << 2;
    const TRANSIENT: usize = 1 << 3;
    const STATIONARY: usize = 1 << 4;
    const PARTICIPATES_IN_CYCLE: usize = 1 << 5;
    const IGNORES_CYCLE: usize = 1 << 6;
    const FULL_SCREEN_PRIMARY: usize = 1 << 7;
    const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
    const FULL_SCREEN_NONE: usize = 1 << 9;

    const CLEAR_MASK: usize = MOVE_TO_ACTIVE_SPACE
        | MANAGED
        | STATIONARY
        | PARTICIPATES_IN_CYCLE
        | FULL_SCREEN_PRIMARY
        | FULL_SCREEN_NONE;
    const SET_MASK: usize = CAN_JOIN_ALL_SPACES | TRANSIENT | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY;

    (current & !CLEAR_MASK) | SET_MASK
}

fn apply_window_switcher_exclusion(window: &Window, exclude_from_switcher: bool, accessory: bool) {
    #[cfg(target_os = "macos")]
    {
        if exclude_from_switcher {
            apply_window_switcher_exclusion_macos(window, accessory);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, exclude_from_switcher, accessory);
    }
}

#[cfg(target_os = "macos")]
fn apply_window_switcher_exclusion_macos(window: &Window, accessory: bool) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};

    const NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY: isize = 1;

    if accessory && let Some(app_class) = AnyClass::get(c"NSApplication") {
        // SAFETY: Main thread only; reasserts accessory policy after window creation.
        unsafe {
            let ns_app: *mut AnyObject = msg_send![app_class, sharedApplication];
            if !ns_app.is_null() {
                let _: Bool = msg_send![
                    ns_app,
                    setActivationPolicy: NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY
                ];
            }
        }
    }

    let Some(ns_window) = native_ns_window_macos(window) else {
        return;
    };
    // SAFETY: `ns_window` is the live NSWindow for `window` on the main thread.
    unsafe {
        let current: usize = msg_send![ns_window, collectionBehavior];
        let updated = switcher_excluded_collection_behavior(current);
        let _: () = msg_send![ns_window, setCollectionBehavior: updated];
        let _: () = msg_send![ns_window, setExcludedFromWindowsMenu: Bool::YES];
    }
}

/// Hides `window` alone. Platforms without a single-window hide API no-op instead of hiding the app.
fn hide_target_window(window: &Window) {
    #[cfg(target_os = "macos")]
    hide_target_window_macos(window);
    #[cfg(target_os = "windows")]
    hide_target_window_windows(window);
    #[cfg(target_os = "linux")]
    hide_target_window_linux(window);
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = window;
    }
}

#[cfg(target_os = "linux")]
fn hide_target_window_linux(window: &Window) {
    use raw_window_handle::RawWindowHandle;

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    match handle.as_raw() {
        RawWindowHandle::Xcb(_) | RawWindowHandle::Xlib(_) | RawWindowHandle::Wayland(_) => {
            // Minimizing hides only this window while keeping it mapped for EWMH
            // `_NET_ACTIVE_WINDOW` / xdg-activation so `SetVisible(true)` brings it back cleanly.
            window.minimize_window();
        }
        _ => {}
    }
}

#[cfg(target_os = "macos")]
fn hide_target_window_macos(window: &Window) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    let Some(ns_window) = native_ns_window_macos(window) else {
        return;
    };
    // SAFETY: `ns_window` is the live GPUI NSWindow for `window` on the main thread. `orderOut:`
    // only removes that NSWindow from the screen; it does not hide NSApplication.
    unsafe {
        let _: () = msg_send![ns_window, orderOut: std::ptr::null_mut::<AnyObject>()];
    }
}

#[cfg(target_os = "windows")]
fn hide_target_window_windows(window: &Window) {
    use std::ffi::c_void;

    use raw_window_handle::RawWindowHandle;

    const SW_HIDE: i32 = 0;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ShowWindow(hwnd: *mut c_void, cmd_show: i32) -> i32;
    }

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get() as *mut c_void;
    // SAFETY: `hwnd` is the live GPUI HWND for `window`. SW_HIDE affects only that window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn apply_startup_theme(config_mode: ThemeMode, cx: &mut App) {
    let mode = match current_theme_preference() {
        Some(ThemePreference::Light) => ThemeMode::Light,
        Some(ThemePreference::Dark) => ThemeMode::Dark,
        Some(ThemePreference::System) | None => config_mode,
    };
    apply_theme(mode, None, cx);
}

fn apply_inherited_window_theme(window: &mut Window, cx: &mut App) {
    match current_theme_preference() {
        Some(ThemePreference::Light) => apply_theme(ThemeMode::Light, Some(window), cx),
        Some(ThemePreference::Dark) => apply_theme(ThemeMode::Dark, Some(window), cx),
        Some(ThemePreference::System) | None => {}
    }
}

fn remember_theme_message(msg: ThemeMessage, resolved_mode: ThemeMode) {
    set_current_theme_preference(theme_preference_from_message(msg, resolved_mode));
}

fn release_devtools_window(label: &str) {
    #[cfg(feature = "devtools")]
    crate::devtools::clear_shared_window_nodes(label);
    #[cfg(not(feature = "devtools"))]
    let _ = label;
}

#[derive(Default)]
struct ShutdownState {
    closed: bool,
    waker: Option<Waker>,
}

/// Async cancellation signal stopping the GPUI command loop when the window closes or app quits.
#[derive(Clone, Default)]
struct ShutdownSignal {
    state: Arc<Mutex<ShutdownState>>,
}

impl ShutdownSignal {
    fn new() -> Self {
        Self::default()
    }

    fn trigger(&self) {
        let waker = {
            let mut guard = self
                .state
                .lock()
                .expect("gpui shutdown signal mutex poisoned");
            guard.closed = true;
            guard.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn register_waker(&self, waker: &Waker) -> bool {
        let mut guard = self
            .state
            .lock()
            .expect("gpui shutdown signal mutex poisoned");
        if guard.closed {
            return true;
        }
        if guard
            .waker
            .as_ref()
            .is_none_or(|existing| !existing.will_wake(waker))
        {
            guard.waker = Some(waker.clone());
        }
        false
    }

    fn clear_waker(&self) {
        let _old = {
            let mut guard = self
                .state
                .lock()
                .expect("gpui shutdown signal mutex poisoned");
            guard.waker.take()
        };
    }
}

async fn recv_command_or_shutdown(
    rx: &CommandReceiver,
    shutdown: &ShutdownSignal,
) -> Option<AppCommand> {
    let mut recv_fut = std::pin::pin!(rx.recv_async());
    std::future::poll_fn(|cx| {
        if shutdown.register_waker(cx.waker()) {
            shutdown.clear_waker();
            return Poll::Ready(None);
        }
        match recv_fut.as_mut().poll(cx) {
            Poll::Ready(Ok(cmd)) => {
                shutdown.clear_waker();
                Poll::Ready(Some(cmd))
            }
            Poll::Ready(Err(_)) => {
                shutdown.clear_waker();
                Poll::Ready(None)
            }
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

fn shutdown_weak_lifecycle(lifecycle: &Weak<Mutex<AppLifecycle>>) {
    if let Some(lc) = lifecycle.upgrade() {
        let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
        guard.shutdown();
    }
}

fn notify_window_ready_with_label(
    label: &str,
    window: &Window,
    lifecycle: &Arc<Mutex<AppLifecycle>>,
) {
    let raw_win = HasWindowHandle::window_handle(window)
        .ok()
        .map(|h| h.as_raw());
    let raw_disp = HasDisplayHandle::display_handle(window)
        .ok()
        .map(|h| h.as_raw());
    let handle_ref = if raw_win.is_some() || raw_disp.is_some() {
        // SAFETY: `window` is borrowed for this call and outlives `handle_ref`.
        // The raw handles are only used while that borrow is live.
        unsafe { WindowHandleRef::new(label, raw_win, raw_disp) }
    } else {
        WindowHandleRef::headless(label)
    };
    let res = {
        let mut guard = lifecycle.lock().expect("gpui app lifecycle mutex poisoned");
        guard.notify_window_ready(&handle_ref)
    };
    if let Err(err) = res {
        eprintln!("draki gpui on_window_ready ({label}) failed: {err}");
    }
}

fn notify_window_ready(window: &Window, lifecycle: &Arc<Mutex<AppLifecycle>>) {
    notify_window_ready_with_label(PRIMARY_WINDOW_LABEL, window, lifecycle);
}

fn apply_standalone_theme_command(
    msg: ThemeMessage,
    window: &mut Window,
    cx: &mut App,
    lifecycle: &Weak<Mutex<AppLifecycle>>,
) {
    let resolved = match msg {
        ThemeMessage::SetLight => {
            apply_theme(ThemeMode::Light, Some(window), cx);
            ThemeMode::Light
        }
        ThemeMessage::SetDark => {
            apply_theme(ThemeMode::Dark, Some(window), cx);
            ThemeMode::Dark
        }
        ThemeMessage::SetSystem => sync_system_theme(Some(window), cx),
        ThemeMessage::Toggle => {
            let mut mode = from_gpui_theme_mode(gpui_component::Theme::global(cx).mode);
            mode.toggle();
            apply_theme(mode, Some(window), cx);
            mode
        }
    };
    remember_theme_message(msg, resolved);
    if let Some(lc) = lifecycle.upgrade() {
        let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
        guard.dispatch_event(&SystemEvent::ThemeChanged(resolved));
    }
}

struct CommandDispatchContext<'a, V: Render + 'static> {
    any_window: AnyWindowHandle,
    view_entity: Option<&'a Entity<V>>,
    lifecycle: &'a Weak<Mutex<AppLifecycle>>,
}

#[derive(Debug, PartialEq)]
struct CommandDispatchPlan {
    window_cmd: Option<WindowCommand>,
    view_cmd: Option<AppCommand>,
    should_quit: bool,
}

fn window_activation_event(window_label: &str, active: bool) -> SystemEvent {
    let window_id = window_label.to_string();
    if active {
        SystemEvent::WindowFocused { window_id }
    } else {
        SystemEvent::WindowBlurred { window_id }
    }
}

fn attach_window_activation_observer<V: 'static>(
    window: &mut Window,
    window_label: String,
    lifecycle: Weak<Mutex<AppLifecycle>>,
    cx: &mut Context<V>,
) {
    cx.observe_window_activation(window, move |_v, window, _cx| {
        let active = window.is_window_active();
        sync_preview_closed_on_activation();
        if let Some(lc) = lifecycle.upgrade() {
            // Lock only for the event dispatch; activation callbacks must not run under it.
            let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
            guard.dispatch_event(&window_activation_event(&window_label, active));
        }
    })
    .detach();
}

fn attach_window_should_close_observer(
    window: &Window,
    lifecycle: Weak<Mutex<AppLifecycle>>,
    cx: &App,
) {
    window.on_window_should_close(cx, move |_window, _cx| {
        if let Some(lc) = lifecycle.upgrade() {
            let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
            guard.dispatch_event(&SystemEvent::CloseRequested);
        }
        true
    });
}

fn window_command_updates_view(command: &WindowCommand) -> bool {
    matches!(
        command,
        WindowCommand::SetTitle(_)
            | WindowCommand::FocusInput { .. }
            | WindowCommand::ScrollToItem { .. }
    )
}

fn unwrap_primary_window_command(mut command: WindowCommand) -> WindowCommand {
    while let WindowCommand::Target {
        label,
        command: inner,
    } = command
    {
        if label == PRIMARY_WINDOW_LABEL {
            command = *inner;
        } else {
            return WindowCommand::Target {
                label,
                command: inner,
            };
        }
    }
    command
}

fn plan_command_dispatch(
    command: AppCommand,
    lifecycle: &Weak<Mutex<AppLifecycle>>,
) -> CommandDispatchPlan {
    match command {
        AppCommand::Exit => {
            shutdown_weak_lifecycle(lifecycle);
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: None,
                should_quit: true,
            }
        }
        AppCommand::Window(win_cmd) => {
            let win_cmd = unwrap_primary_window_command(win_cmd);
            let view_cmd =
                window_command_updates_view(&win_cmd).then(|| AppCommand::Window(win_cmd.clone()));
            CommandDispatchPlan {
                window_cmd: Some(win_cmd),
                view_cmd,
                should_quit: false,
            }
        }
        // `AppCommand::Plugin` is broadcast to `AppLifecycle` once here before forwarding
        // to the view handler (e.g. generated `App::handle_host_command`, which only resolves
        // pending result callbacks and does not re-dispatch `SystemEvent::Plugin`).
        AppCommand::Plugin(event) => {
            if let Some(lc) = lifecycle.upgrade() {
                let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
                guard.dispatch_event(&SystemEvent::Plugin(event.clone()));
            }
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: Some(AppCommand::Plugin(event)),
                should_quit: false,
            }
        }
        other => CommandDispatchPlan {
            window_cmd: None,
            view_cmd: Some(other),
            should_quit: false,
        },
    }
}

fn dispatch_command<V, H>(
    command: AppCommand,
    dispatch_ctx: &CommandDispatchContext<'_, V>,
    on_command: &mut H,
    cx: &mut AsyncApp,
) -> bool
where
    V: Render + 'static,
    H: FnMut(&mut V, AppCommand, &mut Window, &mut Context<V>) + 'static,
{
    let plan = plan_command_dispatch(command, dispatch_ctx.lifecycle);
    if plan.should_quit {
        cx.update(|cx| cx.quit());
        return true;
    }
    if plan.window_cmd.is_some() || (plan.view_cmd.is_some() && dispatch_ctx.view_entity.is_some())
    {
        let _ = cx.update_window(dispatch_ctx.any_window, |_root, window, cx| {
            if let Some(win_cmd) = plan.window_cmd {
                apply_window_command_with_lifecycle(
                    win_cmd,
                    window,
                    cx,
                    PRIMARY_WINDOW_LABEL,
                    dispatch_ctx.lifecycle,
                );
            }
            if let (Some(view_cmd), Some(view)) = (plan.view_cmd, dispatch_ctx.view_entity) {
                view.update(cx, |v, cx| on_command(v, view_cmd, window, cx));
            }
        });
    }
    false
}

/// Launches a GPUI 0.3 application, initializes `gpui-component 1.1`, opens the main window
/// wrapped in [`gpui_component::Root`], and mounts the user's root view.
pub fn run_app<V, F>(config: WindowConfig, build_view: F)
where
    V: Render + 'static,
    F: FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
{
    create_gpui_application(config.accessory).run(move |cx: &mut App| {
        gpui_component::init(cx);
        crate::inspector::init(cx);

        if !config.embedded_fonts.is_empty() {
            let _ = cx.text_system().add_fonts(config.embedded_fonts.clone());
        }

        apply_startup_theme(config.default_theme, cx);

        let options = build_window_options(&config, cx);
        let exclude_from_switcher = config.exclude_from_switcher;
        let accessory = config.accessory;
        let mut build_slot = Some(build_view);
        cx.open_window(options, move |window, cx| {
            apply_window_switcher_exclusion(window, exclude_from_switcher, accessory);
            let build = build_slot
                .take()
                .expect("window builder invoked more than once");
            let view = cx.new(|cx| build(window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        })
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}

/// Launches a GPUI 0.3 application wired to an [`AppLifecycle`]: runs `boot()`, notifies
/// `on_window_ready` with the native window handle, consumes bounded [`AppCommand`]s on the
/// main GPUI async loop, and executes `shutdown()` on application quit or drop.
pub fn run_app_with_lifecycle<V, F>(config: WindowConfig, lifecycle: AppLifecycle, build_view: F)
where
    V: Render + 'static,
    F: FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
{
    let shared = Arc::new(Mutex::new(lifecycle));
    let theme_lifecycle = Arc::downgrade(&shared);
    run_app_with_shared_lifecycle(config, shared, build_view, move |_view, cmd, window, cx| {
        if let AppCommand::Theme(theme_msg) = cmd {
            apply_standalone_theme_command(theme_msg, window, cx, &theme_lifecycle);
        }
    });
}

/// Launches a GPUI 0.3 application with an [`AppLifecycle`] and a custom view command handler
/// for route navigation, theme switching, and plugin events.
///
/// `AppCommand::Plugin` is dispatched to [`AppLifecycle`] once by the host loop before being
/// forwarded to `on_command`; view handlers should resolve view-side callbacks without
/// re-dispatching `SystemEvent::Plugin` back to [`AppLifecycle`].
pub fn run_app_with_command_handler<V, F, H>(
    config: WindowConfig,
    lifecycle: AppLifecycle,
    build_view: F,
    on_command: H,
) where
    V: Render + 'static,
    F: FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    H: FnMut(&mut V, AppCommand, &mut Window, &mut Context<V>) + 'static,
{
    run_app_with_shared_lifecycle(
        config,
        Arc::new(Mutex::new(lifecycle)),
        build_view,
        on_command,
    );
}

/// Launches a GPUI 0.3 application with a shared [`Arc<Mutex<AppLifecycle>>`] and custom view
/// command handler, allowing the root view to also emit lifecycle events directly.
///
/// `AppCommand::Plugin` is dispatched to [`AppLifecycle`] once by the host loop before being
/// forwarded to `on_command`; view handlers should resolve view-side callbacks without
/// re-dispatching `SystemEvent::Plugin` back to [`AppLifecycle`].
pub fn run_app_with_shared_lifecycle<V, F, H>(
    config: WindowConfig,
    lifecycle: Arc<Mutex<AppLifecycle>>,
    build_view: F,
    mut on_command: H,
) where
    V: Render + 'static,
    F: FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    H: FnMut(&mut V, AppCommand, &mut Window, &mut Context<V>) + 'static,
{
    create_gpui_application(config.accessory).run(move |cx: &mut App| {
        gpui_component::init(cx);
        crate::inspector::init(cx);

        if !config.embedded_fonts.is_empty() {
            let _ = cx.text_system().add_fonts(config.embedded_fonts.clone());
        }

        apply_startup_theme(config.default_theme, cx);

        let boot_result = {
            let mut guard = lifecycle.lock().expect("gpui app lifecycle mutex poisoned");
            guard.boot()
        };
        if let Err(err) = boot_result {
            eprintln!("draki gpui boot failed: {err}");
            cx.quit();
            return;
        }

        let shutdown = ShutdownSignal::new();
        let main_window_id: Arc<Mutex<Option<WindowId>>> = Arc::new(Mutex::new(None));

        let close_lifecycle = Arc::downgrade(&lifecycle);
        let close_window_id = Arc::clone(&main_window_id);
        let close_shutdown = shutdown.clone();
        cx.on_window_closed(move |cx, closed_id| {
            unregister_window_theme_listener(closed_id);
            unregister_window_plugin_filter(closed_id);
            let is_main = {
                let mut guard = close_window_id
                    .lock()
                    .expect("gpui main window id mutex poisoned");
                let is_main = *guard == Some(closed_id);
                if is_main {
                    *guard = None;
                }
                is_main
            };
            if !is_main {
                return;
            }
            release_devtools_window(PRIMARY_WINDOW_LABEL);
            // Release the lifecycle mutex before `cx.quit()`. `WindowClosed` runs first so
            // plugins (menu) can detach cached native views before shutdown tears them down.
            if let Some(lc) = close_lifecycle.upgrade() {
                let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
                guard.dispatch_event(&SystemEvent::WindowClosed {
                    window_id: PRIMARY_WINDOW_LABEL.to_string(),
                });
                guard.shutdown();
            }
            close_shutdown.trigger();
            cx.quit();
        })
        .detach();

        let quit_lifecycle = Arc::new(Mutex::new(Some(Arc::clone(&lifecycle))));
        let quit_shutdown = shutdown.clone();
        cx.on_app_quit(move |_cx| {
            quit_shutdown.trigger();
            let lc = {
                let mut guard = quit_lifecycle
                    .lock()
                    .expect("gpui quit lifecycle mutex poisoned");
                guard.take()
            };
            async move {
                if let Some(lc) = lc {
                    let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
                    guard.shutdown();
                }
            }
        })
        .detach();

        let rx = {
            let guard = lifecycle.lock().expect("gpui app lifecycle mutex poisoned");
            guard.command_receiver()
        };

        cx.on_action(|_: &DrakiQuickLookClose, _cx| {
            close_quick_look_and_notify();
        });

        let options = build_window_options(&config, cx);
        let exclude_from_switcher = config.exclude_from_switcher;
        let accessory = config.accessory;
        let ready_lifecycle = Arc::clone(&lifecycle);
        let open_window_id = Arc::clone(&main_window_id);
        let view_slot: Arc<Mutex<Option<Entity<V>>>> = Arc::new(Mutex::new(None));
        let view_slot_init = Arc::clone(&view_slot);
        let mut build_slot = Some(build_view);

        let open_task = cx.open_window(options, move |window, cx| {
            apply_window_switcher_exclusion(window, exclude_from_switcher, accessory);
            {
                let mut guard = open_window_id
                    .lock()
                    .expect("gpui main window id mutex poisoned");
                *guard = Some(Window::window_handle(window).window_id());
            }
            notify_window_ready(window, &ready_lifecycle);
            attach_window_should_close_observer(window, Arc::downgrade(&ready_lifecycle), cx);
            let build = build_slot
                .take()
                .expect("window builder invoked more than once");
            let focus_lc = Arc::downgrade(&ready_lifecycle);
            let view = cx.new(|cx| {
                attach_window_activation_observer(
                    window,
                    PRIMARY_WINDOW_LABEL.to_string(),
                    focus_lc,
                    cx,
                );
                build(window, cx)
            });
            {
                let mut guard = view_slot_init
                    .lock()
                    .expect("gpui view slot mutex poisoned");
                *guard = Some(view.clone());
            }
            cx.new(|cx| Root::new(view, window, cx))
        });

        let cmd_lifecycle = Arc::downgrade(&lifecycle);
        let loop_shutdown = shutdown;
        cx.spawn(async move |cx: &mut AsyncApp| {
            let win_handle = match open_task.await {
                Ok(handle) => handle,
                Err(err) => {
                    eprintln!("draki gpui failed to open main window: {err}");
                    loop_shutdown.trigger();
                    shutdown_weak_lifecycle(&cmd_lifecycle);
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            let any_window: AnyWindowHandle = *win_handle;
            let view_entity = {
                let mut guard = view_slot.lock().expect("gpui view slot mutex poisoned");
                guard.take()
            };
            let dispatch_ctx = CommandDispatchContext {
                any_window,
                view_entity: view_entity.as_ref(),
                lifecycle: &cmd_lifecycle,
            };

            while let Some(cmd) = recv_command_or_shutdown(&rx, &loop_shutdown).await {
                if dispatch_command(cmd, &dispatch_ctx, &mut on_command, cx) {
                    break;
                }
            }
        })
        .detach();

        cx.activate(true);
    });
}

/// Context passed into the view factory of [`run_multi_window_app`] when opening any window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowOpenContext {
    pub label: String,
    pub initial_route: Option<String>,
    pub title_override: Option<String>,
}

struct ManagedGpuiWindow<V: Render + 'static> {
    handle: AnyWindowHandle,
    view: Entity<V>,
}

/// Bidirectional map between logical window labels and native window IDs that cleans up stale IDs
/// whenever an existing label is replaced.
struct WindowSlotMap<Id: Copy + Eq + std::hash::Hash, E> {
    by_label: HashMap<String, (Id, E)>,
    by_id: HashMap<Id, String>,
    /// Native ids whose close event arrived before `insert`.
    closed_before_insert: HashSet<Id>,
}

impl<Id: Copy + Eq + std::hash::Hash, E> Default for WindowSlotMap<Id, E> {
    fn default() -> Self {
        Self {
            by_label: HashMap::new(),
            by_id: HashMap::new(),
            closed_before_insert: HashSet::new(),
        }
    }
}

impl<Id: Copy + Eq + std::hash::Hash, E> WindowSlotMap<Id, E> {
    /// Registers `id` unless it already closed. Returns `false` when the close won the race.
    fn insert(&mut self, label: String, id: Id, entry: E) -> bool {
        if self.closed_before_insert.remove(&id) {
            return false;
        }
        if let Some((old_id, _)) = self.by_label.insert(label.clone(), (id, entry))
            && old_id != id
        {
            self.by_id.remove(&old_id);
        }
        if let Some(prev_label) = self.by_id.insert(id, label.clone())
            && prev_label != label
        {
            self.by_label.remove(&prev_label);
        }
        true
    }

    /// Records a close. The id is tombstoned so a later `insert` cannot resurrect it.
    fn note_closed(&mut self, id: Id) -> Option<String> {
        let label = self.remove_by_id(id);
        self.closed_before_insert.insert(id);
        label
    }

    fn get(&self, label: &str) -> Option<&E> {
        self.by_label.get(label).map(|(_, entry)| entry)
    }

    fn values(&self) -> impl Iterator<Item = &E> {
        self.by_label.values().map(|(_, entry)| entry)
    }

    fn remove_by_id(&mut self, id: Id) -> Option<String> {
        let label = self.by_id.remove(&id)?;
        self.by_label.remove(&label);
        Some(label)
    }

    fn len(&self) -> usize {
        self.by_label.len()
    }
}

type GpuiWindowRegistry<V> = WindowSlotMap<WindowId, ManagedGpuiWindow<V>>;

fn registry_get<V: Render + 'static>(
    registry: &Arc<Mutex<GpuiWindowRegistry<V>>>,
    label: &str,
) -> Option<(AnyWindowHandle, Entity<V>)> {
    let guard = registry
        .lock()
        .expect("gpui window registry mutex poisoned");
    guard
        .get(label)
        .map(|entry| (entry.handle, entry.view.clone()))
}

fn registry_all<V: Render + 'static>(
    registry: &Arc<Mutex<GpuiWindowRegistry<V>>>,
) -> Vec<(AnyWindowHandle, Entity<V>)> {
    let guard = registry
        .lock()
        .expect("gpui window registry mutex poisoned");
    guard
        .values()
        .map(|entry| (entry.handle, entry.view.clone()))
        .collect()
}

fn dispatch_targeted_window_command<V, H>(
    label: &str,
    win_cmd: WindowCommand,
    lifecycle: &Weak<Mutex<AppLifecycle>>,
    registry: &Arc<Mutex<GpuiWindowRegistry<V>>>,
    on_command: &mut H,
    cx: &mut AsyncApp,
) where
    V: Render + 'static,
    H: FnMut(&mut V, AppCommand, &mut Window, &mut Context<V>) + 'static,
{
    let Some((any_window, view)) = registry_get(registry, label) else {
        return;
    };
    let view_cmd =
        window_command_updates_view(&win_cmd).then(|| AppCommand::Window(win_cmd.clone()));
    let _ = cx.update_window(any_window, |_root, window, cx| {
        apply_window_command_with_lifecycle(win_cmd, window, cx, label, lifecycle);
        if let Some(vc) = view_cmd {
            view.update(cx, |v, cx| on_command(v, vc, window, cx));
        }
    });
}

fn publish_window_closed(
    label: String,
    remaining: usize,
    lifecycle: &Weak<Mutex<AppLifecycle>>,
    shutdown: &ShutdownSignal,
    cx: &mut App,
) {
    let has_multi_window = if let Some(lc) = lifecycle.upgrade() {
        let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
        let has = guard.plugin_names().contains(&"multi-window");
        guard.dispatch_event(&SystemEvent::WindowClosed { window_id: label });
        has
    } else {
        false
    };
    if !has_multi_window && remaining == 0 {
        shutdown.trigger();
        cx.quit();
    }
}

fn build_tracked_root<V, F>(
    open_ctx: WindowOpenContext,
    lifecycle: &Weak<Mutex<AppLifecycle>>,
    build_view: &Arc<F>,
    registry: &Arc<Mutex<GpuiWindowRegistry<V>>>,
    shutdown: &ShutdownSignal,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Root>
where
    V: Render + 'static,
    F: Fn(WindowOpenContext, &mut Window, &mut Context<V>) -> V + 'static,
{
    apply_inherited_window_theme(window, cx);
    if let Some(lc) = lifecycle.upgrade() {
        notify_window_ready_with_label(&open_ctx.label, window, &lc);
    }
    attach_window_should_close_observer(window, Weak::clone(lifecycle), cx);
    let focus_lc = Weak::clone(lifecycle);
    let focus_label = open_ctx.label.clone();
    let label = open_ctx.label.clone();
    let view = cx.new(|cx| {
        attach_window_activation_observer(window, focus_label, focus_lc, cx);
        build_view(open_ctx, window, cx)
    });
    let any_handle = Window::window_handle(window);
    let (registered, remaining) = {
        let mut guard = registry
            .lock()
            .expect("gpui window registry mutex poisoned");
        let registered = guard.insert(
            label.clone(),
            any_handle.window_id(),
            ManagedGpuiWindow {
                handle: any_handle,
                view: view.clone(),
            },
        );
        (registered, guard.len())
    };
    if !registered {
        publish_window_closed(label, remaining, lifecycle, shutdown, cx);
    }
    cx.new(|cx| Root::new(view, window, cx))
}

struct MultiWindowLoopContext<V: Render + 'static, F> {
    primary_app_id: Option<String>,
    primary_title: String,
    primary_accessory: bool,
    lifecycle: Weak<Mutex<AppLifecycle>>,
    registry: Arc<Mutex<GpuiWindowRegistry<V>>>,
    build_view: Arc<F>,
    shutdown: ShutdownSignal,
}

async fn handle_multi_window_command<V, F, H>(
    cmd: AppCommand,
    ctx: &MultiWindowLoopContext<V, F>,
    on_command: &mut H,
    cx: &mut AsyncApp,
) -> bool
where
    V: Render + 'static,
    F: Fn(WindowOpenContext, &mut Window, &mut Context<V>) -> V + 'static,
    H: FnMut(&mut V, AppCommand, &mut Window, &mut Context<V>) + 'static,
{
    match cmd {
        AppCommand::Exit => {
            shutdown_weak_lifecycle(&ctx.lifecycle);
            cx.update(|cx| cx.quit());
            return true;
        }
        AppCommand::Window(WindowCommand::Open(opts)) => {
            if let Some((any_window, view)) = registry_get(&ctx.registry, &opts.label) {
                if opts.focus_if_exists {
                    let route_loc = draki_runtime::Location::parse(&opts.route);
                    let _ = cx.update_window(any_window, |_root, window, cx| {
                        cx.activate(true);
                        window.activate_window();
                        view.update(cx, |v, cx| {
                            on_command(v, AppCommand::Navigate(route_loc), window, cx);
                        });
                    });
                }
                return false;
            }
            let mut sec_cfg = WindowConfig::from_open_options(&opts, &ctx.primary_title);
            sec_cfg.app_id = ctx.primary_app_id.clone();
            let sec_exclude_from_switcher = sec_cfg.exclude_from_switcher;
            let primary_accessory = ctx.primary_accessory;
            let sec_options = cx.update(|cx| build_window_options(&sec_cfg, cx));
            let sec_label = opts.label.clone();
            let open_ctx = WindowOpenContext {
                label: sec_label.clone(),
                initial_route: Some(opts.route),
                title_override: opts.title,
            };
            let sec_lc = Weak::clone(&ctx.lifecycle);
            let sec_builder = Arc::clone(&ctx.build_view);
            let sec_registry = Arc::clone(&ctx.registry);
            let sec_shutdown = ctx.shutdown.clone();
            // The open callback registers the window before this await resumes, so a close
            // delivered in between cannot insert a stale handle. Tombstoned ids emit WindowClosed.
            let open_sec = cx.open_window(sec_options, move |window, cx| {
                apply_window_switcher_exclusion(
                    window,
                    sec_exclude_from_switcher,
                    primary_accessory,
                );
                build_tracked_root(
                    open_ctx,
                    &sec_lc,
                    &sec_builder,
                    &sec_registry,
                    &sec_shutdown,
                    window,
                    cx,
                )
            });

            match open_sec.await {
                Ok(_) => {}
                Err(err) => {
                    eprintln!("draki gpui failed to open secondary window `{sec_label}`: {err}");
                }
            }
        }
        AppCommand::Window(WindowCommand::Target { label, command }) => {
            dispatch_targeted_window_command(
                &label,
                *command,
                &ctx.lifecycle,
                &ctx.registry,
                on_command,
                cx,
            );
        }
        AppCommand::Window(WindowCommand::NavigateWindow { label, location }) => {
            if let Some((any_window, view)) = registry_get(&ctx.registry, &label) {
                let _ = cx.update_window(any_window, |_root, window, cx| {
                    view.update(cx, |v, cx| {
                        on_command(v, AppCommand::Navigate(location), window, cx);
                    });
                });
            }
        }
        AppCommand::Window(win_cmd) => {
            dispatch_targeted_window_command(
                PRIMARY_WINDOW_LABEL,
                win_cmd,
                &ctx.lifecycle,
                &ctx.registry,
                on_command,
                cx,
            );
        }
        AppCommand::Theme(theme_msg) => {
            let concrete_msg = cx.update(|cx| {
                let current = from_gpui_theme_mode(gpui_component::Theme::global(cx).mode);
                resolve_concrete_theme_message(theme_msg, current)
            });
            match concrete_msg {
                ThemeMessage::SetLight => {
                    set_current_theme_preference(ThemePreference::Light);
                }
                ThemeMessage::SetDark => {
                    set_current_theme_preference(ThemePreference::Dark);
                }
                ThemeMessage::SetSystem => {
                    set_current_theme_preference(ThemePreference::System);
                }
                ThemeMessage::Toggle => {}
            }
            let open_windows = registry_all(&ctx.registry);
            if open_windows.is_empty() {
                let changed_mode = cx.update(|cx| {
                    let prev = from_gpui_theme_mode(gpui_component::Theme::global(cx).mode);
                    let next = match concrete_msg {
                        ThemeMessage::SetLight => {
                            apply_theme(ThemeMode::Light, None, cx);
                            ThemeMode::Light
                        }
                        ThemeMessage::SetDark => {
                            apply_theme(ThemeMode::Dark, None, cx);
                            ThemeMode::Dark
                        }
                        ThemeMessage::SetSystem => sync_system_theme(None, cx),
                        ThemeMessage::Toggle => prev,
                    };
                    (next != prev).then_some(next)
                });
                if let Some(mode) = changed_mode
                    && let Some(lc) = ctx.lifecycle.upgrade()
                {
                    let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
                    guard.dispatch_event(&SystemEvent::ThemeChanged(mode));
                }
            } else {
                let mut dispatched_synced_app = false;
                for (any_window, view) in open_windows {
                    let has_sync =
                        cx.update(|_cx| has_window_theme_listener(any_window.window_id()));
                    if has_sync {
                        if dispatched_synced_app {
                            continue;
                        }
                        dispatched_synced_app = true;
                    }
                    let _ = cx.update_window(any_window, |_root, window, cx| {
                        view.update(cx, |v, cx| {
                            on_command(v, AppCommand::Theme(concrete_msg), window, cx);
                        });
                    });
                }
            }
        }
        AppCommand::Plugin(event) => {
            if let Some(lc) = ctx.lifecycle.upgrade() {
                let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
                guard.dispatch_event(&SystemEvent::Plugin(event.clone()));
            }
            let targets: Vec<(AnyWindowHandle, Entity<V>)> = cx.update(|_cx| {
                registry_all(&ctx.registry)
                    .into_iter()
                    .filter(|(any_window, _)| {
                        should_deliver_plugin_event_to_window(any_window.window_id(), &event)
                    })
                    .collect()
            });
            let mut iter = targets.into_iter().peekable();
            let mut pending_event = Some(event);
            while let Some((any_window, view)) = iter.next() {
                let ev = if iter.peek().is_some() {
                    pending_event
                        .as_ref()
                        .expect("plugin event present")
                        .clone()
                } else {
                    pending_event.take().expect("plugin event present")
                };
                let _ = cx.update_window(any_window, |_root, window, cx| {
                    view.update(cx, |v, cx| {
                        on_command(v, AppCommand::Plugin(ev), window, cx);
                    });
                });
            }
        }
        other => {
            if let Some((any_window, view)) = registry_get(&ctx.registry, PRIMARY_WINDOW_LABEL) {
                let _ = cx.update_window(any_window, |_root, window, cx| {
                    view.update(cx, |v, cx| on_command(v, other, window, cx));
                });
            }
        }
    }
    false
}

/// Launches a multi-window GPUI 0.3 application wired to an [`AppLifecycle`].
///
/// Opens the primary `"main"` window using `primary_config`, dynamically opens and tracks
/// secondary windows on [`WindowCommand::Open`], routes [`WindowCommand::Target`] and
/// [`WindowCommand::NavigateWindow`] by logical label, synchronizes theme updates across all
/// windows, and emits [`SystemEvent::WindowReady`], [`SystemEvent::WindowFocused`], and
/// [`SystemEvent::WindowClosed`] back into [`AppLifecycle`].
pub fn run_multi_window_app<V, F, H>(
    primary_config: WindowConfig,
    lifecycle: Arc<Mutex<AppLifecycle>>,
    build_view: F,
    mut on_command: H,
) where
    V: Render + 'static,
    F: Fn(WindowOpenContext, &mut Window, &mut Context<V>) -> V + 'static,
    H: FnMut(&mut V, AppCommand, &mut Window, &mut Context<V>) + 'static,
{
    let build_view = Arc::new(build_view);

    create_gpui_application(primary_config.accessory).run(move |cx: &mut App| {
        gpui_component::init(cx);
        crate::inspector::init(cx);

        if !primary_config.embedded_fonts.is_empty() {
            let _ = cx
                .text_system()
                .add_fonts(primary_config.embedded_fonts.clone());
        }

        apply_startup_theme(primary_config.default_theme, cx);

        let boot_result = {
            let mut guard = lifecycle.lock().expect("gpui app lifecycle mutex poisoned");
            guard.boot()
        };
        if let Err(err) = boot_result {
            eprintln!("draki gpui boot failed: {err}");
            cx.quit();
            return;
        }

        let shutdown = ShutdownSignal::new();

        let quit_lifecycle = Arc::new(Mutex::new(Some(Arc::clone(&lifecycle))));
        let quit_shutdown = shutdown.clone();
        cx.on_app_quit(move |_cx| {
            quit_shutdown.trigger();
            let lc = {
                let mut guard = quit_lifecycle
                    .lock()
                    .expect("gpui quit lifecycle mutex poisoned");
                guard.take()
            };
            async move {
                if let Some(lc) = lc {
                    let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
                    guard.shutdown();
                }
            }
        })
        .detach();

        let registry: Arc<Mutex<GpuiWindowRegistry<V>>> =
            Arc::new(Mutex::new(GpuiWindowRegistry::default()));

        let close_registry = Arc::clone(&registry);
        let close_lifecycle = Arc::downgrade(&lifecycle);
        let close_shutdown = shutdown.clone();
        cx.on_window_closed(move |cx, window_id| {
            unregister_window_theme_listener(window_id);
            unregister_window_plugin_filter(window_id);
            let (closed_label, remaining) = {
                let mut guard = close_registry
                    .lock()
                    .expect("gpui window registry mutex poisoned");
                let label = guard.note_closed(window_id);
                (label, guard.len())
            };
            if let Some(label) = closed_label {
                // Failed duplicate registration also emits WindowClosed, but it must not
                // drop live nodes for a window that is still open.
                release_devtools_window(&label);
                publish_window_closed(label, remaining, &close_lifecycle, &close_shutdown, cx);
            }
        })
        .detach();

        let rx = {
            let guard = lifecycle.lock().expect("gpui app lifecycle mutex poisoned");
            guard.command_receiver()
        };

        cx.on_action(|_: &DrakiQuickLookClose, _cx| {
            close_quick_look_and_notify();
        });

        let loop_shutdown = shutdown.clone();
        let loop_ctx = MultiWindowLoopContext {
            primary_app_id: primary_config.app_id.clone(),
            primary_title: primary_config.title.clone(),
            primary_accessory: primary_config.accessory,
            lifecycle: Arc::downgrade(&lifecycle),
            registry: Arc::clone(&registry),
            build_view: Arc::clone(&build_view),
            shutdown: shutdown.clone(),
        };

        let primary_options = build_window_options(&primary_config, cx);
        let primary_exclude_from_switcher = primary_config.exclude_from_switcher;
        let primary_accessory = primary_config.accessory;
        let primary_lc = Arc::downgrade(&lifecycle);
        let primary_builder = Arc::clone(&build_view);
        let primary_registry = Arc::clone(&registry);
        let primary_shutdown = shutdown.clone();

        let open_primary = cx.open_window(primary_options, move |window, cx| {
            apply_window_switcher_exclusion(
                window,
                primary_exclude_from_switcher,
                primary_accessory,
            );
            let open_ctx = WindowOpenContext {
                label: PRIMARY_WINDOW_LABEL.to_string(),
                initial_route: None,
                title_override: None,
            };
            build_tracked_root(
                open_ctx,
                &primary_lc,
                &primary_builder,
                &primary_registry,
                &primary_shutdown,
                window,
                cx,
            )
        });

        cx.spawn(async move |cx: &mut AsyncApp| {
            match open_primary.await {
                Ok(_) => {}
                Err(err) => {
                    eprintln!("draki gpui failed to open primary window: {err}");
                    loop_shutdown.trigger();
                    shutdown_weak_lifecycle(&loop_ctx.lifecycle);
                    cx.update(|cx| cx.quit());
                    return;
                }
            }

            while let Some(cmd) = recv_command_or_shutdown(&rx, &loop_shutdown).await {
                if handle_multi_window_command(cmd, &loop_ctx, &mut on_command, cx).await {
                    break;
                }
            }
        })
        .detach();

        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    thread_local! {
        static PLUGIN_HOOK_LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    use super::*;
    use draki_runtime::{EngineKind, Location, PluginEvent, SystemEventListener, TargetPlatform};
    use std::task::{Context as TaskContext, Wake};

    struct EventCollector(Arc<Mutex<Vec<SystemEvent>>>);

    impl SystemEventListener for EventCollector {
        fn on_system_event(&self, event: &SystemEvent) {
            let mut guard = self.0.lock().expect("events mutex poisoned");
            guard.push(event.clone());
        }
    }

    struct FlagWaker(std::sync::atomic::AtomicBool);

    impl Wake for FlagWaker {
        fn wake(self: Arc<Self>) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl ShutdownSignal {
        fn has_waker(&self) -> bool {
            let guard = self
                .state
                .lock()
                .expect("gpui shutdown signal mutex poisoned");
            guard.waker.is_some()
        }
    }

    #[test]
    fn converts_host_window_config_preserving_chrome_and_constraints() {
        let host = HostWindowConfig {
            title: Some("Draki Notes".to_string()),
            width: 1440.0,
            height: 900.0,
            min_size: Some((720.0, 480.0)),
            decorations: true,
            transparent_titlebar: true,
            blurred_background: true,
            resizable: false,
            always_on_top: true,
        };

        let cfg = WindowConfig::from_host_config(&host, "Fallback")
            .app_id("dev.draki.notes")
            .default_theme(ThemeMode::Light);

        assert_eq!(cfg.title, "Draki Notes");
        assert_eq!(cfg.app_id.as_deref(), Some("dev.draki.notes"));
        assert_eq!(cfg.width, 1440.0);
        assert_eq!(cfg.height, 900.0);
        assert_eq!(cfg.min_size, Some((720.0, 480.0)));
        assert!(cfg.decorations);
        assert!(!cfg.resizable);
        assert!(cfg.always_on_top);
        assert!(cfg.transparent_titlebar);
        assert!(cfg.blurred_background);
        assert_eq!(cfg.traffic_light_position, Some((14.0, 14.0)));
        assert_eq!(cfg.default_theme, ThemeMode::Light);

        let opaque = HostWindowConfig {
            title: Some("Opaque Studio".to_string()),
            decorations: true,
            transparent_titlebar: false,
            blurred_background: false,
            always_on_top: false,
            ..Default::default()
        };
        let opaque_cfg = WindowConfig::from_host_config(&opaque, "Unused Fallback");
        assert_eq!(opaque_cfg.title, "Opaque Studio");
        assert!(opaque_cfg.decorations);
        assert!(!opaque_cfg.transparent_titlebar);
        assert!(!opaque_cfg.blurred_background);
        assert!(!opaque_cfg.always_on_top);
        assert_eq!(opaque_cfg.traffic_light_position, None);

        let frameless = HostWindowConfig {
            title: None,
            decorations: false,
            transparent_titlebar: true,
            ..Default::default()
        };
        let frameless_cfg = WindowConfig::from_host_config(&frameless, "Frameless Fallback");
        assert_eq!(frameless_cfg.title, "Frameless Fallback");
        assert!(!frameless_cfg.decorations);
        assert_eq!(frameless_cfg.traffic_light_position, None);
    }

    #[test]
    fn builds_window_options_for_decorated_opaque_transparent_and_frameless_configs() {
        let bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(1200.0), px(800.0)));

        let popup_cfg = WindowConfig::new("Draki Notes")
            .app_id("dev.draki.notes")
            .min_size(640.0, 400.0)
            .resizable(false)
            .always_on_top(true)
            .decorations(true)
            .transparent_titlebar(true)
            .blurred_background(true);
        let opaque_cfg = WindowConfig::new("Draki Notes")
            .decorations(true)
            .transparent_titlebar(false)
            .blurred_background(false)
            .always_on_top(false);
        let frameless_cfg = WindowConfig::new("Frameless")
            .decorations(false)
            .transparent_titlebar(true);

        // Desktop target (`is_wasm = false`): windowed bounds and platform-appropriate always-on-top kind.
        let popup_desktop = build_window_options_for_target(&popup_cfg, bounds, false);
        assert_eq!(
            popup_desktop.window_bounds,
            Some(WindowBounds::Windowed(bounds))
        );
        let expected_always_on_top_kind = if cfg!(target_os = "linux") {
            WindowKind::Floating
        } else {
            WindowKind::PopUp
        };
        assert_eq!(popup_desktop.kind, expected_always_on_top_kind);
        assert_eq!(always_on_top_window_kind(true), WindowKind::Floating);
        assert_eq!(always_on_top_window_kind(false), WindowKind::PopUp);
        assert!(!popup_desktop.is_resizable);
        assert_eq!(popup_desktop.app_id.as_deref(), Some("dev.draki.notes"));
        assert_eq!(
            popup_desktop.window_min_size,
            Some(size(px(640.0), px(400.0)))
        );
        assert_eq!(
            popup_desktop.window_background,
            WindowBackgroundAppearance::Blurred
        );
        assert_eq!(popup_desktop.window_decorations, None);
        let titlebar = popup_desktop
            .titlebar
            .expect("decorated transparent window must include TitlebarOptions");
        assert!(titlebar.title.is_none());
        assert!(titlebar.appears_transparent);
        assert_eq!(
            titlebar.traffic_light_position,
            Some(point(px(14.0), px(14.0)))
        );

        let opaque_desktop = build_window_options_for_target(&opaque_cfg, bounds, false);
        assert_eq!(
            opaque_desktop.window_bounds,
            Some(WindowBounds::Windowed(bounds))
        );
        assert_eq!(opaque_desktop.kind, WindowKind::Normal);
        assert!(opaque_desktop.is_resizable);
        assert_eq!(opaque_desktop.window_decorations, None);
        assert_eq!(
            opaque_desktop.window_background,
            WindowBackgroundAppearance::Opaque
        );
        let opaque_bar = opaque_desktop
            .titlebar
            .expect("decorated opaque window must include TitlebarOptions");
        assert_eq!(opaque_bar.title.as_deref(), Some("Draki Notes"));
        assert!(!opaque_bar.appears_transparent);
        assert_eq!(opaque_bar.traffic_light_position, None);

        let frameless_desktop = build_window_options_for_target(&frameless_cfg, bounds, false);
        assert_eq!(
            frameless_desktop.window_bounds,
            Some(WindowBounds::Windowed(bounds))
        );
        assert_eq!(frameless_desktop.kind, WindowKind::Normal);
        assert!(frameless_desktop.titlebar.is_none());
        assert_eq!(
            frameless_desktop.window_decorations,
            Some(WindowDecorations::Client)
        );

        // WebAssembly target (`is_wasm = true`): browser-managed bounds (`None`) and Normal kind.
        let popup_wasm = build_window_options_for_target(&popup_cfg, bounds, true);
        assert!(popup_wasm.window_bounds.is_none());
        assert_eq!(popup_wasm.kind, WindowKind::Normal);
        assert!(!popup_wasm.is_resizable);
        assert_eq!(popup_wasm.window_decorations, None);
        assert_eq!(popup_wasm.app_id.as_deref(), Some("dev.draki.notes"));
        assert_eq!(popup_wasm.window_min_size, Some(size(px(640.0), px(400.0))));
        assert_eq!(
            popup_wasm.window_background,
            WindowBackgroundAppearance::Blurred
        );
        let wasm_titlebar = popup_wasm
            .titlebar
            .expect("wasm decorated transparent window preserves TitlebarOptions");
        assert!(wasm_titlebar.title.is_none());
        assert!(wasm_titlebar.appears_transparent);
        assert_eq!(
            wasm_titlebar.traffic_light_position,
            Some(point(px(14.0), px(14.0)))
        );

        let opaque_wasm = build_window_options_for_target(&opaque_cfg, bounds, true);
        assert!(opaque_wasm.window_bounds.is_none());
        assert_eq!(opaque_wasm.kind, WindowKind::Normal);
        assert!(opaque_wasm.is_resizable);
        assert_eq!(opaque_wasm.window_decorations, None);
        assert_eq!(
            opaque_wasm.window_background,
            WindowBackgroundAppearance::Opaque
        );
        assert!(opaque_wasm.titlebar.is_some());

        let frameless_wasm = build_window_options_for_target(&frameless_cfg, bounds, true);
        assert!(frameless_wasm.window_bounds.is_none());
        assert_eq!(frameless_wasm.kind, WindowKind::Normal);
        assert!(frameless_wasm.titlebar.is_none());
        assert_eq!(
            frameless_wasm.window_decorations,
            Some(WindowDecorations::Client)
        );

        // Host wrapper delegates using `cfg!(target_family = "wasm")`.
        for cfg in [&popup_cfg, &opaque_cfg, &frameless_cfg] {
            let wrapped = build_window_options_with_bounds(cfg, bounds);
            let expected =
                build_window_options_for_target(cfg, bounds, cfg!(target_family = "wasm"));
            assert_eq!(wrapped.window_bounds, expected.window_bounds);
            assert_eq!(wrapped.kind, expected.kind);
            assert_eq!(wrapped.is_resizable, expected.is_resizable);
            assert_eq!(wrapped.window_decorations, expected.window_decorations);
            assert_eq!(wrapped.window_background, expected.window_background);
            assert_eq!(wrapped.titlebar.is_some(), expected.titlebar.is_some());
        }
    }

    struct MockDesktop {
        app_hidden: bool,
        visible: HashMap<String, bool>,
    }

    struct MockDesktopWindow {
        label: String,
        desktop: Arc<Mutex<MockDesktop>>,
        ops: Vec<String>,
    }

    impl WindowCommandTarget for MockDesktopWindow {
        fn set_title(&mut self, title: &str) {
            self.ops.push(format!("title:{title}"));
        }

        fn resize(&mut self, width: f32, height: f32) {
            self.ops.push(format!("resize:{width}x{height}"));
        }

        fn minimize(&mut self) {
            self.ops.push("minimize".to_string());
        }

        fn activate(&mut self) {
            self.ops.push("activate".to_string());
        }

        fn is_maximized(&self) -> bool {
            false
        }

        fn zoom(&mut self) {
            self.ops.push("zoom".to_string());
        }

        fn hide_window(&mut self) {
            let mut desk = self.desktop.lock().expect("mock desktop mutex poisoned");
            if let Some(visible) = desk.visible.get_mut(&self.label) {
                *visible = false;
            }
            self.ops.push("hide_window".to_string());
        }

        fn activate_app_and_window(&mut self) {
            let mut desk = self.desktop.lock().expect("mock desktop mutex poisoned");
            desk.app_hidden = false;
            if let Some(visible) = desk.visible.get_mut(&self.label) {
                *visible = true;
            }
            self.ops.push("focus".to_string());
        }

        fn close(&mut self) {
            self.ops.push("close".to_string());
        }

        fn preview_file(&mut self, path: &str) {
            self.ops.push(format!("preview:{path}"));
        }

        fn dismiss_preview_file(&mut self) {
            self.ops.push("dismiss_preview".to_string());
        }

        fn blur_input(&mut self) {
            self.ops.push("blur_input".to_string());
        }
    }

    #[derive(Default)]
    struct MockWindowTarget {
        maximized: bool,
        zoom_calls: usize,
        ops: Vec<String>,
    }

    impl WindowCommandTarget for MockWindowTarget {
        fn set_title(&mut self, title: &str) {
            self.ops.push(format!("title:{title}"));
        }

        fn resize(&mut self, width: f32, height: f32) {
            self.ops.push(format!("resize:{width}x{height}"));
        }

        fn minimize(&mut self) {
            self.ops.push("minimize".to_string());
        }

        fn activate(&mut self) {
            self.ops.push("activate".to_string());
        }

        fn is_maximized(&self) -> bool {
            self.maximized
        }

        fn zoom(&mut self) {
            self.zoom_calls += 1;
            self.maximized = !self.maximized;
            self.ops.push(format!("zoom:{}", self.maximized));
        }

        fn hide_window(&mut self) {
            self.ops.push("hide_window".to_string());
        }

        fn activate_app_and_window(&mut self) {
            self.ops.push("focus".to_string());
        }

        fn close(&mut self) {
            self.ops.push("close".to_string());
        }

        fn preview_file(&mut self, path: &str) {
            self.ops.push(format!("preview:{path}"));
        }

        fn dismiss_preview_file(&mut self) {
            self.ops.push("dismiss_preview".to_string());
        }

        fn blur_input(&mut self) {
            self.ops.push("blur_input".to_string());
        }
    }

    #[test]
    fn apply_window_command_makes_set_maximized_idempotent_and_dispatches_window_ops() {
        let mut target = MockWindowTarget::default();

        // SetMaximized(false) while already unmaximized is a no-op.
        apply_window_command_to(WindowCommand::SetMaximized(false), &mut target);
        assert_eq!(target.zoom_calls, 0);
        assert!(!target.maximized);

        // SetMaximized(true) zooms once; repeating SetMaximized(true) is idempotent.
        apply_window_command_to(WindowCommand::SetMaximized(true), &mut target);
        apply_window_command_to(WindowCommand::SetMaximized(true), &mut target);
        assert_eq!(target.zoom_calls, 1);
        assert!(target.maximized);

        // SetMaximized(false) un-zooms once; repeating SetMaximized(false) is idempotent.
        apply_window_command_to(WindowCommand::SetMaximized(false), &mut target);
        apply_window_command_to(WindowCommand::SetMaximized(false), &mut target);
        assert_eq!(target.zoom_calls, 2);
        assert!(!target.maximized);

        apply_window_command_to(WindowCommand::SetTitle("Notes".to_string()), &mut target);
        apply_window_command_to(
            WindowCommand::SetSize {
                width: 800.0,
                height: 600.0,
            },
            &mut target,
        );
        apply_window_command_to(WindowCommand::SetMinimized(true), &mut target);
        apply_window_command_to(WindowCommand::SetMinimized(false), &mut target);
        apply_window_command_to(WindowCommand::SetVisible(false), &mut target);
        apply_window_command_to(WindowCommand::Focus, &mut target);
        apply_window_command_to(
            WindowCommand::PreviewFile {
                path: "/tmp/note.png".to_string(),
            },
            &mut target,
        );
        apply_window_command_to(WindowCommand::DismissPreviewFile, &mut target);
        apply_window_command_to(WindowCommand::BlurInput, &mut target);
        apply_window_command_to(
            WindowCommand::ScrollToItem {
                id: "results".to_string(),
                index: 4,
            },
            &mut target,
        );
        apply_window_command_to(WindowCommand::Close, &mut target);
        assert_eq!(
            target.ops,
            vec![
                "zoom:true",
                "zoom:false",
                "title:Notes",
                "resize:800x600",
                "minimize",
                "activate",
                "hide_window",
                "focus",
                "preview:/tmp/note.png",
                "dismiss_preview",
                "blur_input",
                "close",
            ]
        );
    }

    #[test]
    fn set_visible_false_hides_only_the_target_window_in_multi_window_mode() {
        let desktop = Arc::new(Mutex::new(MockDesktop {
            app_hidden: false,
            visible: HashMap::from([("main".to_string(), true), ("settings".to_string(), true)]),
        }));
        let mut main = MockDesktopWindow {
            label: "main".to_string(),
            desktop: Arc::clone(&desktop),
            ops: Vec::new(),
        };
        let settings = MockDesktopWindow {
            label: "settings".to_string(),
            desktop: Arc::clone(&desktop),
            ops: Vec::new(),
        };

        apply_window_command_to(WindowCommand::SetVisible(false), &mut main);

        let desk = desktop.lock().expect("mock desktop mutex poisoned");
        assert_eq!(desk.visible.get("main"), Some(&false));
        assert_eq!(
            desk.visible.get("settings"),
            Some(&true),
            "hiding the main launcher must not hide the settings window"
        );
        assert!(
            !desk.app_hidden,
            "SetVisible(false) must not hide the whole application"
        );
        assert_eq!(main.ops, vec!["hide_window".to_string()]);
        assert!(settings.ops.is_empty());
    }

    #[test]
    fn plans_command_dispatch_forwarding_set_title_plugin_events_and_shutdown() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut lc = AppLifecycle::with_target_and_capacity(
            "Draki Notes",
            "dev.draki.notes",
            EngineKind::Gpui,
            TargetPlatform::current(),
            8,
        );
        lc.add_listener(Arc::new(EventCollector(Arc::clone(&events))));
        lc.boot().unwrap();
        let shared = Arc::new(Mutex::new(lc));
        let weak = Arc::downgrade(&shared);

        let title_plan = plan_command_dispatch(
            AppCommand::Window(WindowCommand::SetTitle("Projects".to_string())),
            &weak,
        );
        assert_eq!(
            title_plan,
            CommandDispatchPlan {
                window_cmd: Some(WindowCommand::SetTitle("Projects".to_string())),
                view_cmd: Some(AppCommand::Window(WindowCommand::SetTitle(
                    "Projects".to_string()
                ))),
                should_quit: false,
            }
        );

        let focus_plan = plan_command_dispatch(AppCommand::Window(WindowCommand::Focus), &weak);
        assert_eq!(
            focus_plan,
            CommandDispatchPlan {
                window_cmd: Some(WindowCommand::Focus),
                view_cmd: None,
                should_quit: false,
            }
        );

        let focus_input = WindowCommand::FocusInput {
            id: "spark-query".to_string(),
        };
        let focus_input_plan =
            plan_command_dispatch(AppCommand::Window(focus_input.clone()), &weak);
        assert_eq!(
            focus_input_plan,
            CommandDispatchPlan {
                window_cmd: Some(focus_input.clone()),
                view_cmd: Some(AppCommand::Window(focus_input)),
                should_quit: false,
            }
        );

        let scroll_item = WindowCommand::ScrollToItem {
            id: "results".to_string(),
            index: 3,
        };
        let scroll_item_plan = plan_command_dispatch(
            AppCommand::Window(WindowCommand::for_window(
                PRIMARY_WINDOW_LABEL,
                scroll_item.clone(),
            )),
            &weak,
        );
        assert_eq!(
            scroll_item_plan,
            CommandDispatchPlan {
                window_cmd: Some(scroll_item.clone()),
                view_cmd: Some(AppCommand::Window(scroll_item)),
                should_quit: false,
            }
        );

        let dismiss_plan = plan_command_dispatch(
            AppCommand::Window(WindowCommand::for_window(
                PRIMARY_WINDOW_LABEL,
                WindowCommand::DismissPreviewFile,
            )),
            &weak,
        );
        assert_eq!(
            dismiss_plan,
            CommandDispatchPlan {
                window_cmd: Some(WindowCommand::DismissPreviewFile),
                view_cmd: None,
                should_quit: false,
            }
        );

        let blur_plan = plan_command_dispatch(
            AppCommand::Window(WindowCommand::for_window(
                PRIMARY_WINDOW_LABEL,
                WindowCommand::BlurInput,
            )),
            &weak,
        );
        assert_eq!(
            blur_plan,
            CommandDispatchPlan {
                window_cmd: Some(WindowCommand::BlurInput),
                view_cmd: None,
                should_quit: false,
            }
        );

        let secondary_view_cmd = WindowCommand::for_window(
            "settings",
            WindowCommand::ScrollToItem {
                id: "results".to_string(),
                index: 1,
            },
        );
        assert_eq!(
            plan_command_dispatch(AppCommand::Window(secondary_view_cmd.clone()), &weak),
            CommandDispatchPlan {
                window_cmd: Some(secondary_view_cmd),
                view_cmd: None,
                should_quit: false,
            }
        );

        let nested_primary = WindowCommand::for_window(
            PRIMARY_WINDOW_LABEL,
            WindowCommand::for_window(PRIMARY_WINDOW_LABEL, WindowCommand::BlurInput),
        );
        assert_eq!(
            plan_command_dispatch(AppCommand::Window(nested_primary), &weak),
            CommandDispatchPlan {
                window_cmd: Some(WindowCommand::BlurInput),
                view_cmd: None,
                should_quit: false,
            }
        );

        let nav_plan =
            plan_command_dispatch(AppCommand::Navigate(Location::parse("/projects")), &weak);
        assert_eq!(
            nav_plan,
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: Some(AppCommand::Navigate(Location::parse("/projects"))),
                should_quit: false,
            }
        );

        let plugin_ev = PluginEvent::new("dialog", "pick_file_result", "\"/tmp/a.md\"");
        let plugin_plan = plan_command_dispatch(AppCommand::Plugin(plugin_ev.clone()), &weak);
        assert_eq!(
            plugin_plan,
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: Some(AppCommand::Plugin(plugin_ev.clone())),
                should_quit: false,
            }
        );

        let exit_plan = plan_command_dispatch(AppCommand::Exit, &weak);
        assert_eq!(
            exit_plan,
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: None,
                should_quit: true,
            }
        );

        let recorded = {
            let guard = events.lock().expect("events mutex poisoned");
            guard.clone()
        };
        assert!(recorded.contains(&SystemEvent::Booted));
        assert_eq!(
            recorded
                .iter()
                .filter(|ev| **ev == SystemEvent::Plugin(plugin_ev.clone()))
                .count(),
            1
        );
        assert!(recorded.contains(&SystemEvent::ShuttingDown));
        // Expired Weak lifecycle handles Plugin and Exit without panicking.
        drop(shared);
        let expired_plugin = PluginEvent::new("tray", "left_click", "{}");
        assert_eq!(
            plan_command_dispatch(AppCommand::Plugin(expired_plugin.clone()), &weak),
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: Some(AppCommand::Plugin(expired_plugin)),
                should_quit: false,
            }
        );
        assert_eq!(
            plan_command_dispatch(AppCommand::Exit, &weak),
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: None,
                should_quit: true,
            }
        );
    }

    #[test]
    fn command_loop_exits_on_shutdown_signal_clears_waker_and_wakes_on_sender_drop() {
        use std::sync::atomic::Ordering;

        let lc = AppLifecycle::with_target_and_capacity(
            "CycleCheck",
            "dev.draki.cycle",
            EngineKind::Gpui,
            TargetPlatform::current(),
            8,
        );
        let rx = lc.command_receiver();
        let handle = lc.handle();
        let shared = Arc::new(Mutex::new(lc));
        let shutdown = ShutdownSignal::new();

        let flag = Arc::new(FlagWaker(std::sync::atomic::AtomicBool::new(false)));
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = TaskContext::from_waker(&waker);

        // Delivers queued command normally and clears stored waker on Poll::Ready.
        handle.window(WindowCommand::Focus).unwrap();
        {
            let mut fut = std::pin::pin!(recv_command_or_shutdown(&rx, &shutdown));
            assert_eq!(
                fut.as_mut().poll(&mut cx),
                Poll::Ready(Some(AppCommand::Window(WindowCommand::Focus)))
            );
            assert!(
                !shutdown.has_waker(),
                "ShutdownSignal must clear its stored waker on Poll::Ready"
            );
        }
        assert_eq!(Arc::strong_count(&flag), 2);

        // Pending receive wakes and returns None immediately when ShutdownSignal triggers,
        // even though `handle` and `shared` are still alive.
        {
            let mut fut = std::pin::pin!(recv_command_or_shutdown(&rx, &shutdown));
            assert_eq!(fut.as_mut().poll(&mut cx), Poll::Pending);
            assert!(shutdown.has_waker());
            shutdown.trigger();
            assert!(!shutdown.has_waker());
            assert!(flag.0.load(Ordering::SeqCst));
            assert_eq!(fut.as_mut().poll(&mut cx), Poll::Ready(None));
        }
        assert_eq!(Arc::strong_count(&flag), 2);

        // Pre-triggered ShutdownSignal short-circuits even when a command is already buffered.
        handle.window(WindowCommand::Close).unwrap();
        {
            let mut fut = std::pin::pin!(recv_command_or_shutdown(&rx, &shutdown));
            assert_eq!(fut.as_mut().poll(&mut cx), Poll::Ready(None));
        }
        // Drain the buffered command so the next poll genuinely blocks on the channel.
        assert_eq!(rx.try_recv(), Ok(AppCommand::Window(WindowCommand::Close)));

        // Reset waker flag and verify dropping all senders wakes the pending future and terminates it.
        let fresh_shutdown = ShutdownSignal::new();
        flag.0.store(false, Ordering::SeqCst);
        {
            let mut fut = std::pin::pin!(recv_command_or_shutdown(&rx, &fresh_shutdown));
            assert_eq!(fut.as_mut().poll(&mut cx), Poll::Pending);
            assert!(fresh_shutdown.has_waker());
            drop(handle);
            drop(shared);
            assert!(
                flag.0.load(Ordering::SeqCst),
                "dropping AppLifecycle and AppHandle must wake pending command receiver"
            );
            assert_eq!(fut.as_mut().poll(&mut cx), Poll::Ready(None));
            assert!(!fresh_shutdown.has_waker());
        }
        assert_eq!(Arc::strong_count(&flag), 2);
    }

    #[test]
    fn converts_window_open_options_preserving_explicit_position_and_chrome() {
        let opts = WindowOpenOptions::new("inspector")
            .route("/inspector")
            .title("Inspector Pane")
            .size(540.0, 420.0)
            .position(150.0, 95.0)
            .min_size(360.0, 280.0)
            .decorations(true)
            .resizable(false)
            .always_on_top(true)
            .transparent_titlebar(false)
            .blurred_background(true);

        let cfg = WindowConfig::from_open_options(&opts, "Fallback");
        assert_eq!(cfg.title, "Inspector Pane");
        assert_eq!(cfg.width, 540.0);
        assert_eq!(cfg.height, 420.0);
        assert_eq!(cfg.position, Some((150.0, 95.0)));
        assert_eq!(cfg.min_size, Some((360.0, 280.0)));
        assert!(cfg.decorations);
        assert!(!cfg.resizable);
        assert!(cfg.always_on_top);
        assert!(!cfg.transparent_titlebar);
        assert!(cfg.blurred_background);

        let fallback = WindowConfig::from_open_options(&WindowOpenOptions::new("notes"), "Notes");
        assert_eq!(fallback.title, "Notes");
        assert_eq!(fallback.position, None);
        assert_eq!(fallback.traffic_light_position, None);

        let partial_x = WindowOpenOptions {
            x: Some(100.0),
            y: None,
            ..WindowOpenOptions::new("p1")
        };
        assert_eq!(
            WindowConfig::from_open_options(&partial_x, "P1").position,
            None
        );
        let partial_y = WindowOpenOptions {
            x: None,
            y: Some(200.0),
            ..WindowOpenOptions::new("p2")
        };
        assert_eq!(
            WindowConfig::from_open_options(&partial_y, "P2").position,
            None
        );

        let glass = WindowOpenOptions::new("glass")
            .decorations(true)
            .transparent_titlebar(true);
        assert_eq!(
            WindowConfig::from_open_options(&glass, "Glass").traffic_light_position,
            Some((14.0, 14.0))
        );
        assert_eq!(
            WindowConfig::new("Positioned")
                .position(40.0, 50.0)
                .position,
            Some((40.0, 50.0))
        );
    }

    #[test]
    fn window_slot_map_cleans_stale_ids_on_label_overwrite_and_removal() {
        let mut slots: WindowSlotMap<u64, &'static str> = WindowSlotMap::default();
        slots.insert("main".to_string(), 1, "view-main");
        slots.insert("inspector".to_string(), 2, "view-insp-v1");
        assert_eq!(slots.len(), 2);
        assert_eq!(slots.get("inspector"), Some(&"view-insp-v1"));

        // Overwriting "inspector" with a new native ID must evict stale ID 2 from by_id.
        slots.insert("inspector".to_string(), 3, "view-insp-v2");
        assert_eq!(slots.len(), 2);
        assert_eq!(slots.remove_by_id(2), None);
        assert_eq!(slots.get("inspector"), Some(&"view-insp-v2"));

        assert_eq!(slots.remove_by_id(3).as_deref(), Some("inspector"));
        assert_eq!(slots.get("inspector"), None);
        assert_eq!(slots.len(), 1);
    }

    #[test]
    fn window_slot_map_rejects_insert_after_close_and_emits_once() {
        let mut slots: WindowSlotMap<u64, &'static str> = WindowSlotMap::default();
        assert_eq!(slots.note_closed(7), None);
        assert!(!slots.insert("ghost".into(), 7, "closed-view"));
        assert_eq!(slots.get("ghost"), None);
        assert_eq!(slots.len(), 0);
        assert_eq!(slots.note_closed(7), None);

        assert!(slots.insert("main".into(), 8, "live"));
        assert_eq!(slots.note_closed(8).as_deref(), Some("main"));
        assert!(!slots.insert("main".into(), 8, "revived"));
        assert_eq!(slots.len(), 0);
    }

    #[test]
    fn accessory_config_requests_headless_windowing_only_on_macos() {
        let enabled = WindowConfig::new("Spark").accessory(true);
        assert!(enabled.accessory);
        let disabled = WindowConfig::new("Spark");
        assert!(!disabled.accessory);
        assert!(!WindowConfig::default().accessory);

        #[cfg(target_os = "macos")]
        {
            assert!(matches!(
                super::startup_windowing_request(true),
                Some(gpui::WindowingRequest::Headless)
            ));
            assert!(super::startup_windowing_request(false).is_none());
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert!(super::startup_windowing_request(true).is_none());
            assert!(super::startup_windowing_request(false).is_none());
        }
    }

    static PLUGIN_HOOKS_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct PluginHooksTestGuard {
        _guard: std::sync::MutexGuard<'static, ()>,
    }

    impl PluginHooksTestGuard {
        fn lock() -> Self {
            let guard = PLUGIN_HOOKS_TEST_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            super::reset_plugin_event_hooks_for_test();
            Self { _guard: guard }
        }
    }

    impl Drop for PluginHooksTestGuard {
        fn drop(&mut self) {
            super::reset_plugin_event_hooks_for_test();
        }
    }

    fn record_plugin_hook(plugin: &str, kind: &str, payload: &str) -> bool {
        PLUGIN_HOOK_LOG.with(|log| {
            log.borrow_mut().push(format!("{plugin}:{kind}:{payload}"));
        });
        kind == "refresh"
    }

    #[test]
    fn plugin_event_hooks_dispatch_every_hook_and_report_refresh() {
        let _hooks_guard = PluginHooksTestGuard::lock();
        PLUGIN_HOOK_LOG.with(|log| log.borrow_mut().clear());
        register_plugin_event_hook(record_plugin_hook);
        register_plugin_event_hook(record_plugin_hook);
        assert!(!dispatch_plugin_event_hooks("summon", "ready", "{}"));
        assert!(dispatch_plugin_event_hooks("summon", "refresh", "1"));
        let seen = PLUGIN_HOOK_LOG.with(|log| log.borrow().clone());
        assert_eq!(
            seen,
            vec![
                "summon:ready:{}".to_string(),
                "summon:ready:{}".to_string(),
                "summon:refresh:1".to_string(),
                "summon:refresh:1".to_string(),
            ]
        );
        PLUGIN_HOOK_LOG.with(|log| log.borrow_mut().clear());
    }

    #[test]
    fn window_activation_event_emits_focused_and_blurred_with_window_label() {
        assert_eq!(
            super::window_activation_event(PRIMARY_WINDOW_LABEL, true),
            SystemEvent::WindowFocused {
                window_id: "main".to_string(),
            }
        );
        assert_eq!(
            super::window_activation_event(PRIMARY_WINDOW_LABEL, false),
            SystemEvent::WindowBlurred {
                window_id: "main".to_string(),
            }
        );
        assert_eq!(
            super::window_activation_event("settings", false),
            SystemEvent::WindowBlurred {
                window_id: "settings".to_string(),
            }
        );
    }

    static ACTIVE_PREVIEW_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct ActivePreviewTestGuard {
        _guard: std::sync::MutexGuard<'static, ()>,
    }

    impl ActivePreviewTestGuard {
        fn lock() -> Self {
            let guard = ACTIVE_PREVIEW_TEST_LOCK
                .lock()
                .expect("active preview test lock poisoned");
            super::reset_active_preview_for_test();
            Self { _guard: guard }
        }
    }

    impl Drop for ActivePreviewTestGuard {
        fn drop(&mut self) {
            super::reset_active_preview_for_test();
        }
    }

    #[test]
    fn exclude_from_switcher_config_and_macos_collection_behavior_bits() {
        let enabled = WindowConfig::new("Spark").exclude_from_switcher(true);
        assert!(enabled.exclude_from_switcher);
        assert!(!enabled.exclude_from_switcher(false).exclude_from_switcher);
        assert!(!WindowConfig::default().exclude_from_switcher);

        let from_opts_default =
            WindowConfig::from_open_options(&WindowOpenOptions::new("launcher"), "Fallback");
        assert!(!from_opts_default.exclude_from_switcher);
        let from_opts_enabled = WindowConfig::from_open_options(
            &WindowOpenOptions::new("launcher").exclude_from_switcher(true),
            "Fallback",
        );
        assert!(from_opts_enabled.exclude_from_switcher);

        const EXPECTED_SET: usize = (1 << 0) | (1 << 3) | (1 << 6) | (1 << 8);
        const CLEAR_BITS: usize = (1 << 1) | (1 << 2) | (1 << 4) | (1 << 5) | (1 << 7) | (1 << 9);
        const UNRELATED_BIT: usize = 1 << 11;

        assert_eq!(
            super::switcher_excluded_collection_behavior(0),
            EXPECTED_SET
        );
        let updated = super::switcher_excluded_collection_behavior(CLEAR_BITS | UNRELATED_BIT);
        assert_eq!(updated, EXPECTED_SET | UNRELATED_BIT);
        assert_eq!(
            super::switcher_excluded_collection_behavior(updated),
            updated
        );
    }

    #[test]
    fn preview_closed_notification_is_emitted_once_per_active_preview() {
        let _preview_guard = ActivePreviewTestGuard::lock();
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut lc = AppLifecycle::with_target_and_capacity(
            "PreviewTest",
            "dev.draki.preview",
            EngineKind::Gpui,
            TargetPlatform::current(),
            8,
        );
        lc.add_listener(Arc::new(EventCollector(Arc::clone(&events))));
        lc.boot().unwrap();
        let shared = Arc::new(Mutex::new(lc));
        let weak = Arc::downgrade(&shared);

        assert!(!super::emit_preview_closed_if_active());

        // Active preview emits once even when multiple close hooks fire.
        super::set_active_preview(Weak::clone(&weak), Some("main".to_string()));
        assert!(super::emit_preview_closed_if_active());
        assert!(!super::emit_preview_closed_if_active());

        // Dismissing while an active preview is tracked emits the tracked label once and
        // does not emit a duplicate fallback event for the dismiss target.
        super::set_active_preview(Weak::clone(&weak), Some("main".to_string()));
        super::notify_preview_dismissed(true, "inspector", &weak);
        assert!(!super::emit_preview_closed_if_active());

        // Active preview with `window_label: None` is drained even when `dismissed == false`.
        super::set_active_preview(Weak::clone(&weak), None);
        super::notify_preview_dismissed(false, "inspector", &weak);
        assert!(!super::emit_preview_closed_if_active());

        // Dismissed without tracked active state falls back to target window label.
        super::notify_preview_dismissed(true, "inspector", &weak);
        super::notify_preview_dismissed(false, "inspector", &weak);

        let recorded = events.lock().expect("events mutex poisoned").clone();
        assert_eq!(
            recorded,
            vec![
                SystemEvent::Booted,
                SystemEvent::PreviewClosed {
                    window_label: Some("main".to_string()),
                },
                SystemEvent::PreviewClosed {
                    window_label: Some("main".to_string()),
                },
                SystemEvent::PreviewClosed { window_label: None },
                SystemEvent::PreviewClosed {
                    window_label: Some("inspector".to_string()),
                },
            ]
        );

        // Expired Weak lifecycle consumes active state and falls back without panicking.
        drop(shared);
        super::set_active_preview(Weak::clone(&weak), Some("main".to_string()));
        assert!(super::emit_preview_closed_if_active());
        assert!(!super::emit_preview_closed_if_active());
        super::notify_preview_dismissed(true, "inspector", &weak);
    }

    #[test]
    fn resolve_concrete_theme_message_converts_toggle_once_against_current_mode() {
        assert_eq!(
            super::resolve_concrete_theme_message(ThemeMessage::Toggle, ThemeMode::Dark),
            ThemeMessage::SetLight
        );
        assert_eq!(
            super::resolve_concrete_theme_message(ThemeMessage::Toggle, ThemeMode::Light),
            ThemeMessage::SetDark
        );
        assert_eq!(
            super::resolve_concrete_theme_message(ThemeMessage::SetDark, ThemeMode::Dark),
            ThemeMessage::SetDark
        );
        assert_eq!(
            super::resolve_concrete_theme_message(ThemeMessage::SetLight, ThemeMode::Dark),
            ThemeMessage::SetLight
        );
        assert_eq!(
            super::resolve_concrete_theme_message(ThemeMessage::SetSystem, ThemeMode::Light),
            ThemeMessage::SetSystem
        );
    }

    #[test]
    fn window_theme_listener_registry_replaces_duplicates_and_cleans_up_on_unregister() {
        struct CleanupThemeListeners([WindowId; 2]);
        impl Drop for CleanupThemeListeners {
            fn drop(&mut self) {
                for id in self.0 {
                    super::unregister_window_theme_listener(id);
                }
            }
        }

        let w1 = WindowId::from(9001);
        let w2 = WindowId::from(9002);
        let _cleanup = CleanupThemeListeners([w1, w2]);
        super::unregister_window_theme_listener(w1);
        super::unregister_window_theme_listener(w2);

        assert!(!super::has_window_theme_listener(w1));
        assert!(!super::has_window_theme_listener(w2));

        let first_token = Arc::new(());
        let first_hold = Arc::clone(&first_token);
        super::register_window_theme_listener(w1, move |_, _, _, _| {
            let _ = &first_hold;
        });
        assert!(super::has_window_theme_listener(w1));
        assert_eq!(Arc::strong_count(&first_token), 2);

        // Re-registering w1 must replace and drop the previous closure rather than duplicating w1.
        let second_token = Arc::new(());
        let second_hold = Arc::clone(&second_token);
        super::register_window_theme_listener(w1, move |_, _, _, _| {
            let _ = &second_hold;
        });
        assert!(super::has_window_theme_listener(w1));
        assert_eq!(Arc::strong_count(&first_token), 1);
        assert_eq!(Arc::strong_count(&second_token), 2);

        let w2_token = Arc::new(());
        let w2_hold = Arc::clone(&w2_token);
        super::register_window_theme_listener(w2, move |_, _, _, _| {
            let _ = &w2_hold;
        });
        assert!(super::has_window_theme_listener(w2));

        super::unregister_window_theme_listener(w1);
        assert!(!super::has_window_theme_listener(w1));
        assert_eq!(Arc::strong_count(&second_token), 1);
        assert!(super::has_window_theme_listener(w2));
        assert_eq!(Arc::strong_count(&w2_token), 2);
    }

    #[test]
    fn window_plugin_event_filter_targets_registered_waiters_and_cleans_up() {
        let _hooks_guard = PluginHooksTestGuard::lock();
        struct CleanupPluginFilters([WindowId; 3]);
        impl Drop for CleanupPluginFilters {
            fn drop(&mut self) {
                for id in self.0 {
                    super::unregister_window_plugin_filter(id);
                }
            }
        }

        let w_main = WindowId::from(9101);
        let w_settings = WindowId::from(9102);
        let w_legacy = WindowId::from(9103);
        let _cleanup = CleanupPluginFilters([w_main, w_settings, w_legacy]);

        // Only w_main awaits `fs` events; w_settings awaits `clipboard` events; w_legacy has no
        // filter (backwards-compatible default receives all events).
        super::register_window_plugin_filter(w_main, |ev| ev.plugin == "fs");
        super::register_window_plugin_filter(w_settings, |ev| ev.plugin == "clipboard");
        assert!(super::has_window_plugin_filter(w_main));
        assert!(super::has_window_plugin_filter(w_settings));
        assert!(!super::has_window_plugin_filter(w_legacy));

        let fs_ev = PluginEvent::new("fs", "read_result", "{}");
        let tray_ev = PluginEvent::new("tray", "click", "{}");
        assert!(super::should_deliver_plugin_event_to_window(w_main, &fs_ev));
        assert!(!super::should_deliver_plugin_event_to_window(
            w_settings, &fs_ev
        ));
        assert!(super::should_deliver_plugin_event_to_window(
            w_legacy, &fs_ev
        ));

        // Unrelated event skips BOTH filtered windows without cloning or waking them.
        assert!(!super::should_deliver_plugin_event_to_window(
            w_main, &tray_ev
        ));
        assert!(!super::should_deliver_plugin_event_to_window(
            w_settings, &tray_ev
        ));

        // Global plugin event hook overrides per-window filter so redraw hooks still fire.
        super::register_plugin_event_hook(record_plugin_hook);
        assert!(super::should_deliver_plugin_event_to_window(
            w_settings, &fs_ev
        ));
        super::reset_plugin_event_hooks_for_test();

        super::unregister_window_plugin_filter(w_settings);
        assert!(!super::has_window_plugin_filter(w_settings));
        assert!(super::should_deliver_plugin_event_to_window(
            w_settings, &fs_ev
        ));
    }
}
