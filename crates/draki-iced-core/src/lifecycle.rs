//! Iced 0.14 host lifecycle bridge: `HostWindowConfig` mapping, `WindowCommand` task translation,
//! bounded `AppCommand` subscription streaming, and RAII shutdown management.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub use draki_runtime::{
    AppCommand, AppHandle, AppLifecycle, BootContext, CommandReceiver, DrakiPlugin,
    DummySystemEventListener, EngineKind, HostWindowConfig, PRIMARY_WINDOW_LABEL, PluginError,
    PluginEvent, SystemEvent, SystemEventListener, TargetPlatform, WindowCommand, WindowHandleRef,
    WindowOpenOptions,
};

type PluginEventHook = fn(&str, &str, &str) -> bool;

static PLUGIN_EVENT_HOOKS: Mutex<Vec<PluginEventHook>> = Mutex::new(Vec::new());

/// Registers a callback for host plugin events that are not command results or errors.
///
/// Returning `true` indicates that external state observed by the application changed.
pub fn register_plugin_event_hook(hook: PluginEventHook) {
    PLUGIN_EVENT_HOOKS
        .lock()
        .expect("iced plugin event hook mutex poisoned")
        .push(hook);
}

/// Invokes every hook registered with [`register_plugin_event_hook`].
///
/// Returns `true` when any hook reports an update.
pub fn dispatch_plugin_event_hooks(plugin: &str, kind: &str, payload: &str) -> bool {
    let hooks = PLUGIN_EVENT_HOOKS
        .lock()
        .expect("iced plugin event hook mutex poisoned")
        .clone();
    let mut updated = false;
    for hook in hooks {
        if hook(plugin, kind, payload) {
            updated = true;
        }
    }
    updated
}

#[cfg(test)]
pub(crate) fn reset_plugin_event_hooks_for_test() {
    PLUGIN_EVENT_HOOKS
        .lock()
        .expect("iced plugin event hook mutex poisoned")
        .clear();
}

/// Unfocuses all focusable widgets in the active Iced widget tree.
#[cfg(feature = "host")]
pub fn unfocus_all<M: Send + 'static>() -> iced::Task<M> {
    iced::widget::operation::focus(iced::widget::Id::new("\0__draki_unfocus_all__\0"))
}

#[derive(Debug, Clone)]
struct TrackedWindow {
    #[cfg(feature = "host")]
    id: iced::window::Id,
    title_override: Option<String>,
    decorations_enabled: bool,
    window_ready_notified: bool,
}

/// Mutable host window state tracked alongside an Iced application to support idempotent
/// window commands (`SetTitle`, `SetDecorations`), multi-window label mapping, and one-shot
/// `on_window_ready` delivery per window.
#[derive(Debug, Clone)]
pub struct IcedWindowState {
    title_override: Option<String>,
    decorations_enabled: bool,
    #[cfg(feature = "host")]
    primary_window: Option<iced::window::Id>,
    primary_window_closed: bool,
    window_ready_notified: bool,
    secondary_windows: BTreeMap<String, TrackedWindow>,
}

impl IcedWindowState {
    /// Initializes window tracking state from an engine-agnostic [`HostWindowConfig`].
    pub fn from_config(config: &HostWindowConfig) -> Self {
        Self {
            title_override: config.title.clone(),
            decorations_enabled: config.decorations,
            #[cfg(feature = "host")]
            primary_window: None,
            primary_window_closed: false,
            window_ready_notified: false,
            secondary_windows: BTreeMap::new(),
        }
    }

    /// Returns whether the primary `"main"` window has been closed and not reopened.
    pub fn is_primary_window_closed(&self) -> bool {
        self.primary_window_closed
    }

    /// Returns the explicit window title override, if set.
    pub fn title_override(&self) -> Option<&str> {
        self.title_override.as_deref()
    }

    /// Returns the explicit window title override for a named window, if set.
    pub fn title_override_for(&self, label: &str) -> Option<&str> {
        if label == PRIMARY_WINDOW_LABEL {
            return self.title_override.as_deref();
        }
        self.secondary_windows
            .get(label)
            .and_then(|w| w.title_override.as_deref())
    }

    /// Returns whether window decorations are currently enabled.
    pub fn decorations_enabled(&self) -> bool {
        self.decorations_enabled
    }

    /// Returns whether decorations are currently enabled for a named window.
    pub fn decorations_enabled_for(&self, label: &str) -> Option<bool> {
        if label == PRIMARY_WINDOW_LABEL {
            return Some(self.decorations_enabled);
        }
        self.secondary_windows
            .get(label)
            .map(|w| w.decorations_enabled)
    }

    /// Returns the tracked primary window identifier, if a window has opened.
    #[cfg(feature = "host")]
    pub fn primary_window(&self) -> Option<iced::window::Id> {
        self.primary_window
    }

    /// Resolves the Iced window identifier for a logical label (`"main"` or secondary).
    #[cfg(feature = "host")]
    pub fn window_id_for(&self, label: &str) -> Option<iced::window::Id> {
        if label == PRIMARY_WINDOW_LABEL {
            return self.primary_window;
        }
        self.secondary_windows.get(label).map(|w| w.id)
    }

    /// Resolves the logical label for an Iced window identifier, if tracked.
    #[cfg(feature = "host")]
    pub fn label_for_window(&self, id: iced::window::Id) -> Option<&str> {
        if self.primary_window == Some(id) {
            return Some(PRIMARY_WINDOW_LABEL);
        }
        self.secondary_windows
            .iter()
            .find_map(|(label, entry)| (entry.id == id).then_some(label.as_str()))
    }

    /// Returns whether `on_window_ready` has already been dispatched for the primary window.
    pub fn window_ready_notified(&self) -> bool {
        self.window_ready_notified
    }

    /// Records the primary Iced window identifier.
    #[cfg(feature = "host")]
    pub fn set_primary_window(&mut self, id: iced::window::Id) {
        self.primary_window = Some(id);
        self.primary_window_closed = false;
    }

    /// Registers a secondary Iced window under `label`.
    #[cfg(feature = "host")]
    pub fn register_secondary_window(
        &mut self,
        label: impl Into<String>,
        id: iced::window::Id,
        options: &WindowOpenOptions,
    ) {
        self.secondary_windows.insert(
            label.into(),
            TrackedWindow {
                id,
                title_override: options.title.clone(),
                decorations_enabled: options.decorations,
                window_ready_notified: false,
            },
        );
    }

    /// Removes a tracked secondary window by label.
    pub fn remove_secondary_window(&mut self, label: &str) -> bool {
        self.secondary_windows.remove(label).is_some()
    }

    /// Marks `on_window_ready` as notified and returns `true` only on the first call.
    pub fn mark_window_ready(&mut self) -> bool {
        if self.window_ready_notified {
            return false;
        }
        self.window_ready_notified = true;
        true
    }

    /// Marks `on_window_ready` as notified for a named window and returns `true` only once.
    pub fn mark_window_ready_for(&mut self, label: &str) -> bool {
        if label == PRIMARY_WINDOW_LABEL {
            return self.mark_window_ready();
        }
        let Some(entry) = self.secondary_windows.get_mut(label) else {
            return false;
        };
        if entry.window_ready_notified {
            return false;
        }
        entry.window_ready_notified = true;
        true
    }

    /// Applies an explicit title override and returns whether the title changed.
    pub fn set_title(&mut self, title: String) -> bool {
        if self.title_override.as_deref() == Some(title.as_str()) {
            return false;
        }
        self.title_override = Some(title);
        true
    }

    /// Applies an explicit title override for a named window and returns whether it changed.
    pub fn set_title_for(&mut self, label: &str, title: String) -> bool {
        if label == PRIMARY_WINDOW_LABEL {
            return self.set_title(title);
        }
        let Some(entry) = self.secondary_windows.get_mut(label) else {
            return false;
        };
        if entry.title_override.as_deref() == Some(title.as_str()) {
            return false;
        }
        entry.title_override = Some(title);
        true
    }

    /// Updates tracked decorations state and returns `true` only when a toggle is needed.
    pub fn apply_decorations(&mut self, desired: bool) -> bool {
        if self.decorations_enabled == desired {
            return false;
        }
        self.decorations_enabled = desired;
        true
    }

    /// Updates tracked decorations state for a named window and returns `true` only when toggling.
    pub fn apply_decorations_for(&mut self, label: &str, desired: bool) -> bool {
        if label == PRIMARY_WINDOW_LABEL {
            return self.apply_decorations(desired);
        }
        let Some(entry) = self.secondary_windows.get_mut(label) else {
            return false;
        };
        if entry.decorations_enabled == desired {
            return false;
        }
        entry.decorations_enabled = desired;
        true
    }
}

/// Converts a target-agnostic [`HostWindowConfig`] into Iced 0.14 [`iced::window::Settings`].
#[cfg(feature = "host")]
pub fn window_settings_from_host(config: &HostWindowConfig) -> iced::window::Settings {
    iced::window::Settings {
        size: iced::Size::new(config.width, config.height),
        min_size: config.min_size.map(|(w, h)| iced::Size::new(w, h)),
        decorations: config.decorations,
        resizable: config.resizable,
        transparent: config.blurred_background,
        blur: config.blurred_background,
        level: if config.always_on_top {
            iced::window::Level::AlwaysOnTop
        } else {
            iced::window::Level::Normal
        },
        #[cfg(target_os = "macos")]
        platform_specific: iced::window::settings::PlatformSpecific {
            title_hidden: config.transparent_titlebar,
            titlebar_transparent: config.transparent_titlebar,
            fullsize_content_view: config.transparent_titlebar,
        },
        ..Default::default()
    }
}

/// Converts [`WindowOpenOptions`] into Iced 0.14 [`iced::window::Settings`].
#[cfg(feature = "host")]
pub fn window_settings_from_open_options(options: &WindowOpenOptions) -> iced::window::Settings {
    let mut settings = window_settings_from_host(&options.to_host_window_config());
    if let (Some(x), Some(y)) = (options.x, options.y) {
        settings.position = iced::window::Position::Specific(iced::Point::new(x, y));
    }
    settings
}

#[cfg(feature = "host")]
fn for_target_window<M, F>(primary: Option<iced::window::Id>, f: F) -> iced::Task<M>
where
    M: Send + 'static,
    F: Fn(iced::window::Id) -> iced::Task<M> + Send + 'static,
{
    if let Some(id) = primary {
        f(id)
    } else {
        iced::window::oldest().then(move |opt| match opt {
            Some(id) => f(id),
            None => iced::Task::none(),
        })
    }
}

/// Translates a [`WindowCommand`] into an Iced 0.14 [`iced::Task`], updating [`IcedWindowState`]
/// for title overrides, multi-window targeting, and idempotent decoration toggling.
#[cfg(feature = "host")]
pub fn window_command_to_task<M: Send + 'static>(
    state: &mut IcedWindowState,
    command: WindowCommand,
    on_screenshot: Option<fn(u64, iced::window::Screenshot) -> M>,
) -> iced::Task<M> {
    window_command_for_label_to_task(state, PRIMARY_WINDOW_LABEL, command, on_screenshot)
}

#[cfg(feature = "host")]
fn dispatch_for_label<M, F>(
    label: &str,
    primary_closed: bool,
    target: Option<iced::window::Id>,
    f: F,
) -> iced::Task<M>
where
    M: Send + 'static,
    F: Fn(iced::window::Id) -> iced::Task<M> + Send + 'static,
{
    if label == PRIMARY_WINDOW_LABEL {
        if primary_closed && target.is_none() {
            iced::Task::none()
        } else {
            for_target_window(target, f)
        }
    } else if let Some(id) = target {
        f(id)
    } else {
        iced::Task::none()
    }
}

#[cfg(feature = "host")]
fn window_command_for_label_to_task<M: Send + 'static>(
    state: &mut IcedWindowState,
    label: &str,
    command: WindowCommand,
    on_screenshot: Option<fn(u64, iced::window::Screenshot) -> M>,
) -> iced::Task<M> {
    let target = state.window_id_for(label);
    let primary_closed = state.primary_window_closed;
    match command {
        WindowCommand::Target {
            label: inner_label,
            command: inner_cmd,
        } => window_command_for_label_to_task(state, &inner_label, *inner_cmd, on_screenshot),
        WindowCommand::Open(options) => {
            if let Some(existing) = state.window_id_for(&options.label) {
                return if options.focus_if_exists {
                    iced::window::gain_focus(existing)
                } else {
                    iced::Task::none()
                };
            }
            if options.label == PRIMARY_WINDOW_LABEL && !state.primary_window_closed {
                return if options.focus_if_exists {
                    dispatch_for_label(
                        PRIMARY_WINDOW_LABEL,
                        false,
                        state.primary_window,
                        iced::window::gain_focus,
                    )
                } else {
                    iced::Task::none()
                };
            }
            let settings = window_settings_from_open_options(&options);
            let (id, open_task) = iced::window::open(settings);
            if options.label == PRIMARY_WINDOW_LABEL {
                state.set_primary_window(id);
                state.title_override = options.title.clone();
                state.decorations_enabled = options.decorations;
                state.window_ready_notified = false;
            } else {
                state.register_secondary_window(options.label.clone(), id, &options);
            }
            open_task.discard()
        }
        WindowCommand::NavigateWindow { .. } => iced::Task::none(),
        WindowCommand::SetTitle(title) => {
            if !(label == PRIMARY_WINDOW_LABEL && primary_closed && target.is_none()) {
                state.set_title_for(label, title);
            }
            iced::Task::none()
        }
        WindowCommand::SetSize { width, height } => {
            let sz = iced::Size::new(width, height);
            dispatch_for_label(label, primary_closed, target, move |id| {
                iced::window::resize(id, sz)
            })
        }
        WindowCommand::SetPosition { x, y } => {
            let pt = iced::Point::new(x, y);
            dispatch_for_label(label, primary_closed, target, move |id| {
                iced::window::move_to(id, pt)
            })
        }
        WindowCommand::SetMinimized(minimized) => {
            dispatch_for_label(label, primary_closed, target, move |id| {
                iced::window::minimize(id, minimized)
            })
        }
        WindowCommand::SetMaximized(maximized) => {
            dispatch_for_label(label, primary_closed, target, move |id| {
                iced::window::maximize(id, maximized)
            })
        }
        WindowCommand::SetVisible(visible) => {
            let mode = if visible {
                iced::window::Mode::Windowed
            } else {
                iced::window::Mode::Hidden
            };
            dispatch_for_label(label, primary_closed, target, move |id| {
                iced::window::set_mode(id, mode)
            })
        }
        WindowCommand::SetAlwaysOnTop(on_top) => {
            let level = if on_top {
                iced::window::Level::AlwaysOnTop
            } else {
                iced::window::Level::Normal
            };
            dispatch_for_label(label, primary_closed, target, move |id| {
                iced::window::set_level(id, level)
            })
        }
        WindowCommand::SetDecorations(desired) => {
            if label == PRIMARY_WINDOW_LABEL && primary_closed && target.is_none() {
                iced::Task::none()
            } else if state.apply_decorations_for(label, desired) {
                dispatch_for_label(
                    label,
                    primary_closed,
                    target,
                    iced::window::toggle_decorations,
                )
            } else {
                iced::Task::none()
            }
        }
        WindowCommand::Focus => {
            dispatch_for_label(label, primary_closed, target, iced::window::gain_focus)
        }
        WindowCommand::Close => {
            dispatch_for_label(label, primary_closed, target, iced::window::close)
        }
        WindowCommand::RequestScreenshot { request_id } => {
            if let Some(callback) = on_screenshot {
                dispatch_for_label(label, primary_closed, target, move |id| {
                    iced::window::screenshot(id).map(move |shot| callback(request_id, shot))
                })
            } else {
                iced::Task::none()
            }
        }
        WindowCommand::FocusInput { id } => {
            if target.is_some() || (label == PRIMARY_WINDOW_LABEL && !primary_closed) {
                iced::widget::operation::focus(iced::widget::Id::from(id))
            } else {
                iced::Task::none()
            }
        }
        WindowCommand::BlurInput => {
            if target.is_some() || (label == PRIMARY_WINDOW_LABEL && !primary_closed) {
                unfocus_all()
            } else {
                iced::Task::none()
            }
        }
        WindowCommand::PreviewFile { .. }
        | WindowCommand::DismissPreviewFile
        | WindowCommand::ScrollToItem { .. } => iced::Task::none(),
    }
}

#[cfg(feature = "host")]
struct CommandSubKey<M: 'static> {
    id: usize,
    lifecycle: Arc<Mutex<AppLifecycle>>,
    map: fn(AppCommand) -> M,
}

#[cfg(feature = "host")]
impl<M: 'static> std::hash::Hash for CommandSubKey<M> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        (self.map as usize).hash(state);
    }
}

#[cfg(feature = "host")]
fn command_stream<M: Send + 'static>(
    key: &CommandSubKey<M>,
) -> impl iced::futures::Stream<Item = M> + Send + use<M> {
    let rx = key
        .lifecycle
        .lock()
        .expect("iced lifecycle mutex poisoned")
        .command_receiver();
    let map = key.map;
    iced::futures::stream::unfold((rx, map), |(rx, map)| async move {
        rx.recv_async().await.ok().map(|cmd| (map(cmd), (rx, map)))
    })
}

/// Bridges an [`AppLifecycle`]'s bounded command receiver into an Iced [`iced::Subscription`].
#[cfg(feature = "host")]
pub fn command_subscription<M: Send + 'static>(
    lifecycle: &Arc<Mutex<AppLifecycle>>,
    map: fn(AppCommand) -> M,
) -> iced::Subscription<M> {
    let key = CommandSubKey {
        id: Arc::as_ptr(lifecycle) as usize,
        lifecycle: Arc::clone(lifecycle),
        map,
    };
    iced::Subscription::run_with(key, command_stream)
}

/// Captures the native [`raw_window_handle`] for `id` on the UI thread and invokes
/// [`AppLifecycle::notify_window_ready`] with the logical window `label`.
#[cfg(feature = "host")]
pub fn notify_window_ready_for_label_task<M: Send + Clone + 'static>(
    id: iced::window::Id,
    label: impl Into<String>,
    lifecycle: Arc<Mutex<AppLifecycle>>,
    done: M,
) -> iced::Task<M> {
    let label = label.into();
    iced::window::run(id, move |win| {
        let raw_win = win.window_handle().ok().map(|h| h.as_raw());
        let raw_disp = win.display_handle().ok().map(|h| h.as_raw());
        // SAFETY: `win` is borrowed for this UI-thread callback and outlives `handle_ref`.
        let handle_ref = unsafe { WindowHandleRef::new(&label, raw_win, raw_disp) };
        let res = {
            let mut guard = lifecycle.lock().expect("iced lifecycle mutex poisoned");
            guard.notify_window_ready(&handle_ref)
        };
        if let Err(err) = res {
            eprintln!("draki iced on_window_ready failed: {err}");
        }
    })
    .map(move |()| done.clone())
}

/// Captures the native [`raw_window_handle`] for `id` on the UI thread and invokes
/// [`AppLifecycle::notify_window_ready`].
#[cfg(feature = "host")]
pub fn notify_window_ready_task<M: Send + Clone + 'static>(
    id: iced::window::Id,
    lifecycle: Arc<Mutex<AppLifecycle>>,
    done: M,
) -> iced::Task<M> {
    notify_window_ready_for_label_task(id, PRIMARY_WINDOW_LABEL, lifecycle, done)
}

/// RAII host wrapper pairing an [`AppLifecycle`], [`HostWindowConfig`], and [`IcedWindowState`].
pub struct IcedLifecycleHost {
    lifecycle: Arc<Mutex<AppLifecycle>>,
    window_config: HostWindowConfig,
    window_state: Arc<Mutex<IcedWindowState>>,
}

impl IcedLifecycleHost {
    /// Wraps an already-configured [`AppLifecycle`] and [`HostWindowConfig`].
    pub fn new(lifecycle: AppLifecycle, window_config: HostWindowConfig) -> Self {
        let window_state = IcedWindowState::from_config(&window_config);
        Self {
            lifecycle: Arc::new(Mutex::new(lifecycle)),
            window_config,
            window_state: Arc::new(Mutex::new(window_state)),
        }
    }

    pub fn handle(&self) -> AppHandle {
        self.lifecycle
            .lock()
            .expect("iced lifecycle mutex poisoned")
            .handle()
    }

    pub fn command_receiver(&self) -> CommandReceiver {
        self.lifecycle
            .lock()
            .expect("iced lifecycle mutex poisoned")
            .command_receiver()
    }

    pub fn window_config(&self) -> &HostWindowConfig {
        &self.window_config
    }

    pub fn window_state(&self) -> std::sync::MutexGuard<'_, IcedWindowState> {
        self.window_state
            .lock()
            .expect("iced window state mutex poisoned")
    }

    pub fn window_state_mut(&mut self) -> std::sync::MutexGuard<'_, IcedWindowState> {
        self.window_state()
    }

    #[cfg(feature = "host")]
    pub fn window_settings(&self) -> iced::window::Settings {
        window_settings_from_host(&self.window_config)
    }

    /// Runs main-thread boot hooks for all plugins and user callbacks.
    pub fn boot(&self) -> Result<(), PluginError> {
        self.lifecycle
            .lock()
            .expect("iced lifecycle mutex poisoned")
            .boot()
    }

    /// Dispatches a [`SystemEvent`] to registered plugins, hooks, and listeners.
    pub fn dispatch_event(&self, event: &SystemEvent) {
        self.lifecycle
            .lock()
            .expect("iced lifecycle mutex poisoned")
            .dispatch_event(event);
        if let SystemEvent::Plugin(reply) = event
            && !draki_runtime::is_plugin_result_kind(&reply.kind)
            && !draki_runtime::is_plugin_error_kind(&reply.kind)
        {
            let _ = dispatch_plugin_event_hooks(&reply.plugin, &reply.kind, &reply.payload);
        }
    }

    /// Triggers idempotent graceful shutdown across hooks and plugins.
    pub fn shutdown(&self) {
        self.lifecycle
            .lock()
            .expect("iced lifecycle mutex poisoned")
            .shutdown();
    }

    /// Translates a [`WindowCommand`] into an Iced task using this host's tracked window state.
    #[cfg(feature = "host")]
    pub fn handle_window_command<M: Send + 'static>(
        &mut self,
        command: WindowCommand,
        on_screenshot: Option<fn(u64, iced::window::Screenshot) -> M>,
    ) -> iced::Task<M> {
        let mut state = self
            .window_state
            .lock()
            .expect("iced window state mutex poisoned");
        window_command_to_task(&mut state, command, on_screenshot)
    }

    /// Returns a subscription streaming [`AppCommand`]s from the bounded lifecycle queue.
    #[cfg(feature = "host")]
    pub fn command_subscription<M: Send + 'static>(
        &self,
        map: fn(AppCommand) -> M,
    ) -> iced::Subscription<M> {
        command_subscription(&self.lifecycle, map)
    }

    /// Records `id` as the primary window and, on the first call, dispatches
    /// [`AppLifecycle::notify_window_ready`] with the native window handle.
    #[cfg(feature = "host")]
    pub fn notify_window_ready_task<M: Send + Clone + 'static>(
        &mut self,
        id: iced::window::Id,
        done: M,
    ) -> iced::Task<M> {
        let mut state = self
            .window_state
            .lock()
            .expect("iced window state mutex poisoned");
        state.set_primary_window(id);
        if !state.mark_window_ready() {
            return iced::Task::none();
        }
        notify_window_ready_task(id, Arc::clone(&self.lifecycle), done)
    }

    /// Untracks `id` and emits [`SystemEvent::WindowClosed`] when it was a known window.
    #[cfg(feature = "host")]
    pub fn note_window_closed(&self, id: iced::window::Id) -> Option<SystemEvent> {
        note_tracked_window_closed(&self.window_state, &self.lifecycle, id)
    }

    /// Subscribes to native window closes, untracks them, and emits [`SystemEvent::WindowClosed`].
    #[cfg(feature = "host")]
    pub fn window_close_subscription(&self) -> iced::Subscription<SystemEvent> {
        let watch = CloseWatch {
            windows: Arc::clone(&self.window_state),
            lifecycle: Arc::clone(&self.lifecycle),
        };
        // `filter_map` cannot capture, so the watch is attached with `with`.
        iced::window::close_events()
            .with(watch)
            .filter_map(|(watch, id)| {
                note_tracked_window_closed(&watch.windows, &watch.lifecycle, id)
            })
    }
}

#[cfg(feature = "host")]
#[derive(Clone)]
struct CloseWatch {
    windows: Arc<Mutex<IcedWindowState>>,
    lifecycle: Arc<Mutex<AppLifecycle>>,
}

#[cfg(feature = "host")]
impl std::hash::Hash for CloseWatch {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.lifecycle).hash(state);
    }
}

#[cfg(feature = "host")]
fn note_tracked_window_closed(
    windows: &Mutex<IcedWindowState>,
    lifecycle: &Mutex<AppLifecycle>,
    id: iced::window::Id,
) -> Option<SystemEvent> {
    let label = {
        let mut state = windows.lock().expect("iced window state mutex poisoned");
        let label = state.label_for_window(id)?.to_string();
        if label == PRIMARY_WINDOW_LABEL {
            state.primary_window = None;
            state.primary_window_closed = true;
            state.window_ready_notified = false;
        } else {
            state.remove_secondary_window(&label);
        }
        label
    };
    let event = SystemEvent::WindowClosed { window_id: label };
    lifecycle
        .lock()
        .expect("iced lifecycle mutex poisoned")
        .dispatch_event(&event);
    Some(event)
}

impl Drop for IcedLifecycleHost {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use draki_runtime::{Location, ThemeMessage, ThemeMode};

    struct EventRecorder(Arc<Mutex<Vec<SystemEvent>>>);

    impl SystemEventListener for EventRecorder {
        fn on_system_event(&self, event: &SystemEvent) {
            self.0
                .lock()
                .expect("event recorder mutex poisoned")
                .push(event.clone());
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn maps_host_window_config_to_iced_window_settings() {
        let defaults = window_settings_from_host(&HostWindowConfig::default());
        assert_eq!(defaults.size, iced::Size::new(1280.0, 820.0));
        assert_eq!(defaults.min_size, None);
        assert!(defaults.decorations);
        assert!(defaults.resizable);
        assert!(!defaults.transparent);
        assert!(!defaults.blur);
        assert_eq!(defaults.level, iced::window::Level::Normal);
        #[cfg(target_os = "macos")]
        {
            assert!(!defaults.platform_specific.title_hidden);
            assert!(!defaults.platform_specific.titlebar_transparent);
            assert!(!defaults.platform_specific.fullsize_content_view);
        }

        // transparent_titlebar=true without blur enables macOS frameless titlebar while keeping opaque rendering.
        let titlebar_only = window_settings_from_host(&HostWindowConfig {
            transparent_titlebar: true,
            blurred_background: false,
            ..Default::default()
        });
        assert!(!titlebar_only.transparent);
        assert!(!titlebar_only.blur);
        #[cfg(target_os = "macos")]
        {
            assert!(titlebar_only.platform_specific.title_hidden);
            assert!(titlebar_only.platform_specific.titlebar_transparent);
            assert!(titlebar_only.platform_specific.fullsize_content_view);
        }

        // blurred_background=true without transparent_titlebar enables transparent + blur only.
        let blur_only = window_settings_from_host(&HostWindowConfig {
            title: Some("Draki Studio".to_string()),
            width: 1440.0,
            height: 900.0,
            min_size: Some((800.0, 600.0)),
            decorations: false,
            transparent_titlebar: false,
            blurred_background: true,
            resizable: false,
            always_on_top: true,
        });
        assert_eq!(blur_only.size, iced::Size::new(1440.0, 900.0));
        assert_eq!(blur_only.min_size, Some(iced::Size::new(800.0, 600.0)));
        assert!(!blur_only.decorations);
        assert!(!blur_only.resizable);
        assert!(blur_only.transparent);
        assert!(blur_only.blur);
        assert_eq!(blur_only.level, iced::window::Level::AlwaysOnTop);
        #[cfg(target_os = "macos")]
        {
            assert!(!blur_only.platform_specific.title_hidden);
            assert!(!blur_only.platform_specific.titlebar_transparent);
            assert!(!blur_only.platform_specific.fullsize_content_view);
        }
    }

    #[test]
    fn host_bridges_bounded_commands_tracks_window_state_and_shuts_down_once() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let shutdown_count = Arc::new(AtomicUsize::new(0));
        let shutdown_counter = Arc::clone(&shutdown_count);

        {
            let mut lc = AppLifecycle::with_target_and_capacity(
                "Draki Iced",
                "dev.draki.iced",
                EngineKind::Iced,
                TargetPlatform::current(),
                3,
            );
            lc.add_listener(Arc::new(EventRecorder(Arc::clone(&events))));
            lc.on_shutdown(move |_ctx| {
                shutdown_counter.fetch_add(1, Ordering::SeqCst);
            });

            let cfg = HostWindowConfig {
                title: None,
                decorations: true,
                ..Default::default()
            };
            let mut host = IcedLifecycleHost::new(lc, cfg);
            host.boot().unwrap();

            assert_eq!(host.window_state().title_override(), None);
            assert!(host.window_state().decorations_enabled());
            assert!(!host.window_state().window_ready_notified());
            assert!(host.window_state_mut().mark_window_ready());
            assert!(!host.window_state_mut().mark_window_ready());
            assert!(host.window_state().window_ready_notified());
            assert!(host.window_state_mut().set_title("Updated".to_string()));
            assert!(!host.window_state_mut().set_title("Updated".to_string()));
            assert!(!host.window_state_mut().apply_decorations(true));
            assert!(host.window_state_mut().apply_decorations(false));
            assert!(!host.window_state_mut().apply_decorations(false));

            // Bounded queue preserves FIFO order and rejects overflow at capacity 3.
            let handle = host.handle();
            handle.navigate("/settings?tab=general").unwrap();
            handle.set_theme(ThemeMessage::Toggle).unwrap();
            handle
                .emit_plugin_event("opener", "open_url", "https://draki.dev")
                .unwrap();
            assert!(matches!(handle.exit(), Err(PluginError::CommandQueueFull)));

            let rx = host.command_receiver();
            assert_eq!(
                rx.try_recv().unwrap(),
                AppCommand::Navigate(Location::parse("/settings?tab=general"))
            );
            assert_eq!(
                rx.try_recv().unwrap(),
                AppCommand::Theme(ThemeMessage::Toggle)
            );
            assert_eq!(
                rx.try_recv().unwrap(),
                AppCommand::Plugin(PluginEvent::new("opener", "open_url", "https://draki.dev"))
            );
            assert_eq!(
                rx.try_recv(),
                Err(draki_runtime::CommandTryRecvError::Empty)
            );

            host.dispatch_event(&SystemEvent::ThemeChanged(ThemeMode::Light));
            // Explicit shutdown + Drop must run shutdown hooks exactly once.
            host.shutdown();
        }

        assert_eq!(shutdown_count.load(Ordering::SeqCst), 1);
        let recorded = events.lock().expect("event recorder mutex poisoned");
        assert_eq!(
            *recorded,
            vec![
                SystemEvent::Booted,
                SystemEvent::ThemeChanged(ThemeMode::Light),
                SystemEvent::ShuttingDown,
            ]
        );
    }

    #[test]
    fn host_propagates_boot_failure_and_skips_shutdown_when_unbooted() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let shutdown_count = Arc::new(AtomicUsize::new(0));
        let shutdown_counter = Arc::clone(&shutdown_count);

        {
            let mut lc = AppLifecycle::new("FailApp", "dev.draki.fail", EngineKind::Iced);
            lc.add_listener(Arc::new(EventRecorder(Arc::clone(&events))));
            lc.on_boot(|_ctx| {
                Err(PluginError::InitFailed {
                    plugin: "test-hook",
                    message: "boom".to_string(),
                })
            });
            lc.on_shutdown(move |_ctx| {
                shutdown_counter.fetch_add(1, Ordering::SeqCst);
            });

            let host = IcedLifecycleHost::new(lc, HostWindowConfig::default());
            let err = host.boot().expect_err("boot failure must propagate");
            assert!(matches!(
                err,
                PluginError::InitFailed {
                    plugin: "test-hook",
                    ref message,
                } if message == "boom"
            ));
        }

        assert_eq!(shutdown_count.load(Ordering::SeqCst), 0);
        assert!(
            events
                .lock()
                .expect("event recorder mutex poisoned")
                .is_empty()
        );
    }

    #[cfg(feature = "host")]
    #[test]
    fn window_command_updates_title_and_decorations_in_host_state() {
        let lc = AppLifecycle::new("Draki", "dev.draki.test", EngineKind::Iced);
        let cfg = HostWindowConfig {
            title: Some("Start".to_string()),
            decorations: true,
            ..Default::default()
        };
        let mut host = IcedLifecycleHost::new(lc, cfg);
        let _task: iced::Task<()> =
            host.handle_window_command(WindowCommand::SetTitle("Renamed".to_string()), None);
        assert_eq!(host.window_state().title_override(), Some("Renamed"));

        let _task: iced::Task<()> =
            host.handle_window_command(WindowCommand::SetDecorations(false), None);
        assert!(!host.window_state().decorations_enabled());

        let _task: iced::Task<()> =
            host.handle_window_command(WindowCommand::SetDecorations(false), None);
        assert!(!host.window_state().decorations_enabled());

        let _task: iced::Task<()> =
            host.handle_window_command(WindowCommand::SetDecorations(true), None);
        assert!(host.window_state().decorations_enabled());
    }

    #[cfg(feature = "host")]
    #[test]
    fn command_stream_maps_commands_hashes_by_mapper_and_terminates_on_drop() {
        use std::hash::{DefaultHasher, Hash, Hasher};

        use iced::futures::StreamExt as _;

        #[derive(Debug, PartialEq)]
        enum Msg {
            Primary(AppCommand),
            Secondary(AppCommand),
        }

        fn hash_key<M: 'static>(key: &CommandSubKey<M>) -> u64 {
            let mut h = DefaultHasher::new();
            key.hash(&mut h);
            h.finish()
        }

        let lc = AppLifecycle::with_target_and_capacity(
            "StreamApp",
            "dev.draki.stream",
            EngineKind::Iced,
            TargetPlatform::current(),
            4,
        );
        let host = IcedLifecycleHost::new(lc, HostWindowConfig::default());
        let handle = host.handle();
        handle.navigate("/projects").unwrap();
        handle.window(WindowCommand::Focus).unwrap();
        handle.exit().unwrap();

        let key_primary = CommandSubKey {
            id: Arc::as_ptr(&host.lifecycle) as usize,
            lifecycle: Arc::clone(&host.lifecycle),
            map: Msg::Primary,
        };
        let key_primary_same = CommandSubKey {
            id: Arc::as_ptr(&host.lifecycle) as usize,
            lifecycle: Arc::clone(&host.lifecycle),
            map: Msg::Primary,
        };
        let key_secondary = CommandSubKey {
            id: Arc::as_ptr(&host.lifecycle) as usize,
            lifecycle: Arc::clone(&host.lifecycle),
            map: Msg::Secondary,
        };
        assert_eq!(hash_key(&key_primary), hash_key(&key_primary_same));
        assert_ne!(hash_key(&key_primary), hash_key(&key_secondary));

        let stream = command_stream(&key_primary);
        // Drop all sender owners before draining so stream must yield None after buffered items.
        drop(key_primary);
        drop(key_primary_same);
        drop(key_secondary);
        drop(handle);
        drop(host);

        iced::futures::pin_mut!(stream);
        let received: Vec<Msg> = iced::futures::executor::block_on(stream.collect());

        assert_eq!(
            received,
            vec![
                Msg::Primary(AppCommand::Navigate(Location::parse("/projects"))),
                Msg::Primary(AppCommand::Window(WindowCommand::Focus)),
                Msg::Primary(AppCommand::Exit),
            ]
        );
    }

    #[cfg(feature = "host")]
    #[test]
    fn maps_window_open_options_and_tracks_secondary_window_titles_and_decorations() {
        let opts = WindowOpenOptions::new("inspector")
            .route("/inspector")
            .title("Live Inspector")
            .size(520.0, 440.0)
            .position(120.0, 90.0)
            .min_size(320.0, 240.0)
            .decorations(false)
            .resizable(false)
            .always_on_top(true);

        let settings = window_settings_from_open_options(&opts);
        assert_eq!(settings.size, iced::Size::new(520.0, 440.0));
        assert!(matches!(
            settings.position,
            iced::window::Position::Specific(pt) if pt == iced::Point::new(120.0, 90.0)
        ));
        assert_eq!(settings.min_size, Some(iced::Size::new(320.0, 240.0)));
        assert!(!settings.decorations);
        assert!(!settings.resizable);
        assert_eq!(settings.level, iced::window::Level::AlwaysOnTop);

        let lc = AppLifecycle::new("MultiIced", "dev.draki.multi.iced", EngineKind::Iced);
        let mut host = IcedLifecycleHost::new(lc, HostWindowConfig::default());

        let _open_task: iced::Task<()> =
            host.handle_window_command(WindowCommand::Open(opts), None);
        assert_eq!(
            host.window_state().title_override_for("inspector"),
            Some("Live Inspector")
        );
        assert_eq!(
            host.window_state().decorations_enabled_for("inspector"),
            Some(false)
        );
        let sec_id = host
            .window_state()
            .window_id_for("inspector")
            .expect("secondary window id must be tracked");
        assert_eq!(
            host.window_state().label_for_window(sec_id),
            Some("inspector")
        );

        let _rename: iced::Task<()> = host.handle_window_command(
            WindowCommand::for_window("inspector", WindowCommand::SetTitle("Renamed".to_string())),
            None,
        );
        assert_eq!(
            host.window_state().title_override_for("inspector"),
            Some("Renamed")
        );
        assert_eq!(host.window_state().title_override(), None);

        assert!(
            !host
                .window_state_mut()
                .apply_decorations_for("inspector", false)
        );
        let _enable_dec: iced::Task<()> = host.handle_window_command(
            WindowCommand::for_window("inspector", WindowCommand::SetDecorations(true)),
            None,
        );
        assert_eq!(
            host.window_state().decorations_enabled_for("inspector"),
            Some(true)
        );
        assert!(host.window_state().decorations_enabled());

        assert!(
            !host
                .window_state_mut()
                .set_title_for("inspector", "Renamed".to_string())
        );
        assert!(
            !host
                .window_state_mut()
                .set_title_for("missing", "Noop".to_string())
        );
        assert!(
            !host
                .window_state_mut()
                .apply_decorations_for("missing", false)
        );
        assert!(!host.window_state_mut().mark_window_ready_for("missing"));
        assert_eq!(host.window_state().title_override_for("missing"), None);
        assert_eq!(host.window_state().decorations_enabled_for("missing"), None);

        assert!(host.window_state_mut().mark_window_ready_for("inspector"));
        assert!(!host.window_state_mut().mark_window_ready_for("inspector"));
        assert!(host.window_state_mut().remove_secondary_window("inspector"));
        assert!(!host.window_state_mut().remove_secondary_window("inspector"));
        assert_eq!(host.window_state().window_id_for("inspector"), None);
        assert_eq!(host.window_state().label_for_window(sec_id), None);
    }

    #[cfg(feature = "host")]
    #[test]
    fn open_focus_if_exists_reuses_window_and_close_emits_window_closed() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut lc = AppLifecycle::with_target_and_capacity(
            "Focus",
            "dev.draki.focus",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        lc.add_listener(Arc::new(EventRecorder(Arc::clone(&events))));
        let mut host = IcedLifecycleHost::new(lc, HostWindowConfig::default());
        host.boot().unwrap();
        let opts = WindowOpenOptions::new("inspector").title("Inspector");
        let _open: iced::Task<()> = host.handle_window_command(WindowCommand::Open(opts), None);
        let first = host
            .window_state()
            .window_id_for("inspector")
            .expect("opened");
        let again = WindowOpenOptions::new("inspector").focus_if_exists(true);
        let _focus: iced::Task<()> = host.handle_window_command(WindowCommand::Open(again), None);
        assert_eq!(host.window_state().window_id_for("inspector"), Some(first));
        let event = host.note_window_closed(first).expect("known window");
        assert_eq!(
            event,
            SystemEvent::WindowClosed {
                window_id: "inspector".into()
            }
        );
        assert_eq!(host.window_state().window_id_for("inspector"), None);
        assert!(events.lock().expect("events").iter().any(|ev| {
            matches!(ev, SystemEvent::WindowClosed { window_id } if window_id == "inspector")
        }));
        assert!(host.note_window_closed(first).is_none());
    }

    #[test]
    fn drop_during_unwind_does_not_abort() {
        let result = std::panic::catch_unwind(|| {
            let mut lc = AppLifecycle::with_target_and_capacity(
                "Panic",
                "dev.draki.panic",
                EngineKind::Iced,
                TargetPlatform::Linux,
                4,
            );
            lc.on_shutdown(|_| panic!("shutdown must not run during unwind"));
            let host = IcedLifecycleHost::new(lc, HostWindowConfig::default());
            host.boot().unwrap();
            panic!("primary failure");
        });
        assert!(result.is_err());
    }

    static PLUGIN_HOOK_TEST_LOCK: Mutex<()> = Mutex::new(());
    static PLUGIN_HOOK_CALLS: AtomicUsize = AtomicUsize::new(0);
    static TRAILING_HOOK_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn sample_refresh_hook(plugin: &str, kind: &str, payload: &str) -> bool {
        PLUGIN_HOOK_CALLS.fetch_add(1, Ordering::SeqCst);
        plugin == "multi-window" && kind == "broadcast" && payload == r#"{"ok":true}"#
    }

    fn trailing_observer_hook(_plugin: &str, _kind: &str, _payload: &str) -> bool {
        TRAILING_HOOK_CALLS.fetch_add(1, Ordering::SeqCst);
        false
    }

    struct ResetPluginHooksOnDrop;

    impl Drop for ResetPluginHooksOnDrop {
        fn drop(&mut self) {
            super::reset_plugin_event_hooks_for_test();
            PLUGIN_HOOK_CALLS.store(0, Ordering::SeqCst);
            TRAILING_HOOK_CALLS.store(0, Ordering::SeqCst);
        }
    }

    #[test]
    fn plugin_event_hooks_fire_for_live_events_and_skip_command_results_or_errors() {
        let _serial = PLUGIN_HOOK_TEST_LOCK
            .lock()
            .expect("hook test mutex poisoned");
        super::reset_plugin_event_hooks_for_test();
        PLUGIN_HOOK_CALLS.store(0, Ordering::SeqCst);
        TRAILING_HOOK_CALLS.store(0, Ordering::SeqCst);
        let _cleanup = ResetPluginHooksOnDrop;

        register_plugin_event_hook(sample_refresh_hook);
        register_plugin_event_hook(trailing_observer_hook);
        assert!(!dispatch_plugin_event_hooks("updater", "progress", "50"));
        assert!(dispatch_plugin_event_hooks(
            "multi-window",
            "broadcast",
            r#"{"ok":true}"#
        ));
        assert_eq!(PLUGIN_HOOK_CALLS.load(Ordering::SeqCst), 2);
        assert_eq!(TRAILING_HOOK_CALLS.load(Ordering::SeqCst), 2);

        let lc = AppLifecycle::with_target_and_capacity(
            "HookHost",
            "dev.draki.hookhost",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        let host = IcedLifecycleHost::new(lc, HostWindowConfig::default());
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "multi-window",
            "broadcast",
            r#"{"ok":true}"#,
        )));
        assert_eq!(PLUGIN_HOOK_CALLS.load(Ordering::SeqCst), 3);
        assert_eq!(TRAILING_HOOK_CALLS.load(Ordering::SeqCst), 3);

        for (plugin, suppressed_kind, payload) in [
            ("secret-store", "get_result", r#""tok""#),
            ("autostart", "result", "true"),
            ("dialog", "picked", "/tmp/a.txt"),
            ("dialog", "saved", "/tmp/b.txt"),
            ("screenshot", "captured", "/tmp/c.png"),
            ("updater", "error", "network down"),
            ("secret-store", "failed", "denied"),
            ("secret-store", "get_error", "missing"),
            ("updater", "check_error", "timeout"),
        ] {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                plugin,
                suppressed_kind,
                payload,
            )));
        }
        assert_eq!(PLUGIN_HOOK_CALLS.load(Ordering::SeqCst), 3);
        assert_eq!(TRAILING_HOOK_CALLS.load(Ordering::SeqCst), 3);
    }

    #[cfg(feature = "host")]
    #[test]
    fn closed_primary_window_rejects_stale_primary_mutations_and_duplicate_open_without_focus_keeps_existing_id()
     {
        let lc = AppLifecycle::with_target_and_capacity(
            "ClosedPrimary",
            "dev.draki.closedprimary",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        let mut host = IcedLifecycleHost::new(lc, HostWindowConfig::default());
        host.boot().unwrap();

        let main_id = iced::window::Id::unique();
        let _ = host.notify_window_ready_task(main_id, ());
        assert!(!host.window_state().is_primary_window_closed());

        let sec_opts = WindowOpenOptions::new("inspector").focus_if_exists(false);
        let open_sec: iced::Task<()> =
            host.handle_window_command(WindowCommand::Open(sec_opts), None);
        assert!(open_sec.units() > 0);
        let sec_id = host
            .window_state()
            .window_id_for("inspector")
            .expect("secondary opened");

        // Duplicate Open with focus_if_exists = false must NOT overwrite or leak the existing window ID.
        let dup_opts = WindowOpenOptions::new("inspector")
            .title("Should Not Replace")
            .focus_if_exists(false);
        let dup_task: iced::Task<()> =
            host.handle_window_command(WindowCommand::Open(dup_opts), None);
        assert_eq!(dup_task.units(), 0);
        assert_eq!(host.window_state().window_id_for("inspector"), Some(sec_id));
        assert_eq!(host.window_state().title_override_for("inspector"), None);

        // Closing "main" marks primary_window_closed and blocks stale commands targeting "main".
        let closed_ev = host.note_window_closed(main_id);
        assert_eq!(
            closed_ev,
            Some(SystemEvent::WindowClosed {
                window_id: PRIMARY_WINDOW_LABEL.to_string(),
            })
        );
        assert!(host.window_state().is_primary_window_closed());
        let prev_dec = host.window_state().decorations_enabled();
        let stale_title: iced::Task<()> =
            host.handle_window_command(WindowCommand::SetTitle("Ghost Main".to_string()), None);
        let stale_dec: iced::Task<()> =
            host.handle_window_command(WindowCommand::SetDecorations(!prev_dec), None);
        let stale_blur: iced::Task<()> = host.handle_window_command(WindowCommand::BlurInput, None);
        let stale_focus_input: iced::Task<()> = host.handle_window_command(
            WindowCommand::FocusInput {
                id: "q".to_string(),
            },
            None,
        );
        let stale_close: iced::Task<()> = host.handle_window_command(WindowCommand::Close, None);
        assert_eq!(stale_title.units(), 0);
        assert_eq!(stale_dec.units(), 0);
        assert_eq!(stale_blur.units(), 0);
        assert_eq!(stale_focus_input.units(), 0);
        assert_eq!(stale_close.units(), 0);
        assert_eq!(host.window_state().title_override(), None);
        assert_eq!(host.window_state().decorations_enabled(), prev_dec);

        // Surviving secondary window still executes FocusInput / BlurInput operations normally.
        let sec_blur: iced::Task<()> = host.handle_window_command(
            WindowCommand::for_window("inspector", WindowCommand::BlurInput),
            None,
        );
        let sec_focus_input: iced::Task<()> = host.handle_window_command(
            WindowCommand::for_window(
                "inspector",
                WindowCommand::FocusInput {
                    id: "search".to_string(),
                },
            ),
            None,
        );
        assert_eq!(sec_blur.units(), 1);
        assert_eq!(sec_focus_input.units(), 1);

        // Reopening "main" via WindowCommand::Open restores primary_window and clears primary_window_closed.
        let reopen_main = WindowOpenOptions::new(PRIMARY_WINDOW_LABEL).title("Reopened Main");
        let reopen_task: iced::Task<()> =
            host.handle_window_command(WindowCommand::Open(reopen_main), None);
        assert!(reopen_task.units() > 0);
        assert!(!host.window_state().is_primary_window_closed());
        assert!(host.window_state().primary_window().is_some());
        assert_eq!(host.window_state().title_override(), Some("Reopened Main"));
    }
}
