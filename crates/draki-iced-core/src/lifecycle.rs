//! Iced 0.14 host lifecycle bridge: `HostWindowConfig` mapping, `WindowCommand` task translation,
//! bounded `AppCommand` subscription streaming, and RAII shutdown management.

use std::sync::{Arc, Mutex};

pub use draki_runtime::{
    AppCommand, AppHandle, AppLifecycle, BootContext, DrakiPlugin, DummySystemEventListener,
    EngineKind, HostWindowConfig, PluginError, PluginEvent, SystemEvent, SystemEventListener,
    TargetPlatform, WindowCommand, WindowHandleRef,
};

/// Mutable host window state tracked alongside an Iced application to support idempotent
/// window commands (`SetTitle`, `SetDecorations`) and one-shot `on_window_ready` delivery.
#[derive(Debug, Clone)]
pub struct IcedWindowState {
    pub title_override: Option<String>,
    pub decorations_enabled: bool,
    #[cfg(feature = "host")]
    pub primary_window: Option<iced::window::Id>,
    pub window_ready_notified: bool,
}

impl IcedWindowState {
    /// Initializes window tracking state from an engine-agnostic [`HostWindowConfig`].
    pub fn from_config(config: &HostWindowConfig) -> Self {
        Self {
            title_override: config.title.clone(),
            decorations_enabled: config.decorations,
            #[cfg(feature = "host")]
            primary_window: None,
            window_ready_notified: false,
        }
    }

    /// Applies an explicit title override and returns whether the title changed.
    pub fn set_title(&mut self, title: String) -> bool {
        if self.title_override.as_deref() == Some(title.as_str()) {
            return false;
        }
        self.title_override = Some(title);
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
}

/// Converts a target-agnostic [`HostWindowConfig`] into Iced 0.14 [`iced::window::Settings`].
#[cfg(feature = "host")]
pub fn window_settings_from_host(config: &HostWindowConfig) -> iced::window::Settings {
    iced::window::Settings {
        size: iced::Size::new(config.width, config.height),
        min_size: config.min_size.map(|(w, h)| iced::Size::new(w, h)),
        decorations: config.decorations,
        resizable: config.resizable,
        transparent: config.transparent_titlebar || config.blurred_background,
        blur: config.blurred_background,
        level: if config.always_on_top {
            iced::window::Level::AlwaysOnTop
        } else {
            iced::window::Level::Normal
        },
        ..Default::default()
    }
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
/// for title overrides and idempotent decoration toggling.
#[cfg(feature = "host")]
pub fn window_command_to_task<M: Send + 'static>(
    state: &mut IcedWindowState,
    command: WindowCommand,
    on_screenshot: Option<fn(u64, iced::window::Screenshot) -> M>,
) -> iced::Task<M> {
    let primary = state.primary_window;
    match command {
        WindowCommand::SetTitle(title) => {
            state.set_title(title);
            iced::Task::none()
        }
        WindowCommand::SetSize { width, height } => for_target_window(primary, move |id| {
            iced::window::resize(id, iced::Size::new(width, height))
        }),
        WindowCommand::SetPosition { x, y } => for_target_window(primary, move |id| {
            iced::window::move_to(id, iced::Point::new(x, y))
        }),
        WindowCommand::SetMinimized(minimized) => {
            for_target_window(primary, move |id| iced::window::minimize(id, minimized))
        }
        WindowCommand::SetMaximized(maximized) => {
            for_target_window(primary, move |id| iced::window::maximize(id, maximized))
        }
        WindowCommand::SetVisible(visible) => {
            let mode = if visible {
                iced::window::Mode::Windowed
            } else {
                iced::window::Mode::Hidden
            };
            for_target_window(primary, move |id| iced::window::set_mode(id, mode))
        }
        WindowCommand::SetAlwaysOnTop(on_top) => {
            let level = if on_top {
                iced::window::Level::AlwaysOnTop
            } else {
                iced::window::Level::Normal
            };
            for_target_window(primary, move |id| iced::window::set_level(id, level))
        }
        WindowCommand::SetDecorations(desired) => {
            if state.apply_decorations(desired) {
                for_target_window(primary, iced::window::toggle_decorations)
            } else {
                iced::Task::none()
            }
        }
        WindowCommand::Focus => for_target_window(primary, iced::window::gain_focus),
        WindowCommand::Close => for_target_window(primary, iced::window::close),
        WindowCommand::RequestScreenshot { request_id } => {
            if let Some(callback) = on_screenshot {
                for_target_window(primary, move |id| {
                    iced::window::screenshot(id).map(move |shot| callback(request_id, shot))
                })
            } else {
                iced::Task::none()
            }
        }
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
/// [`AppLifecycle::notify_window_ready`].
#[cfg(feature = "host")]
pub fn notify_window_ready_task<M: Send + Clone + 'static>(
    id: iced::window::Id,
    lifecycle: Arc<Mutex<AppLifecycle>>,
    done: M,
) -> iced::Task<M> {
    iced::window::run(id, move |win| {
        let raw_win = win.window_handle().ok().map(|h| h.as_raw());
        let raw_disp = win.display_handle().ok().map(|h| h.as_raw());
        let win_id = format!("{id:?}");
        let handle_ref = WindowHandleRef::new(&win_id, raw_win, raw_disp);
        let mut guard = lifecycle.lock().expect("iced lifecycle mutex poisoned");
        let _ = guard.notify_window_ready(&handle_ref);
    })
    .map(move |()| done.clone())
}

/// RAII host wrapper pairing an [`AppLifecycle`], [`HostWindowConfig`], and [`IcedWindowState`].
pub struct IcedLifecycleHost {
    lifecycle: Arc<Mutex<AppLifecycle>>,
    window_config: HostWindowConfig,
    window_state: IcedWindowState,
}

impl IcedLifecycleHost {
    /// Wraps an already-configured [`AppLifecycle`] and [`HostWindowConfig`].
    pub fn new(lifecycle: AppLifecycle, window_config: HostWindowConfig) -> Self {
        let window_state = IcedWindowState::from_config(&window_config);
        Self {
            lifecycle: Arc::new(Mutex::new(lifecycle)),
            window_config,
            window_state,
        }
    }

    pub fn handle(&self) -> AppHandle {
        self.lifecycle
            .lock()
            .expect("iced lifecycle mutex poisoned")
            .handle()
    }

    pub fn shared_lifecycle(&self) -> Arc<Mutex<AppLifecycle>> {
        Arc::clone(&self.lifecycle)
    }

    pub fn window_config(&self) -> &HostWindowConfig {
        &self.window_config
    }

    pub fn window_state(&self) -> &IcedWindowState {
        &self.window_state
    }

    pub fn window_state_mut(&mut self) -> &mut IcedWindowState {
        &mut self.window_state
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
        window_command_to_task(&mut self.window_state, command, on_screenshot)
    }

    /// Returns a subscription streaming [`AppCommand`]s from the bounded lifecycle queue.
    #[cfg(feature = "host")]
    pub fn command_subscription<M: Send + 'static>(
        &self,
        map: fn(AppCommand) -> M,
    ) -> iced::Subscription<M> {
        command_subscription(&self.lifecycle, map)
    }
}

impl Drop for IcedLifecycleHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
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
        let cfg = HostWindowConfig {
            title: Some("Draki Studio".to_string()),
            width: 1440.0,
            height: 900.0,
            min_size: Some((800.0, 600.0)),
            decorations: false,
            transparent_titlebar: true,
            blurred_background: true,
            resizable: false,
            always_on_top: true,
        };

        let settings = window_settings_from_host(&cfg);
        assert_eq!(settings.size, iced::Size::new(1440.0, 900.0));
        assert_eq!(settings.min_size, Some(iced::Size::new(800.0, 600.0)));
        assert!(!settings.decorations);
        assert!(!settings.resizable);
        assert!(settings.transparent);
        assert!(settings.blur);
        assert_eq!(settings.level, iced::window::Level::AlwaysOnTop);
    }

    #[test]
    fn host_bridges_bounded_commands_tracks_window_state_and_shuts_down_on_drop() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let shutdown_ran = Arc::new(Mutex::new(false));
        let shutdown_flag = Arc::clone(&shutdown_ran);

        {
            let mut lc = AppLifecycle::with_target_and_capacity(
                "Draki Iced",
                "dev.draki.iced",
                EngineKind::Iced,
                TargetPlatform::current(),
                4,
            );
            lc.add_listener(Arc::new(EventRecorder(Arc::clone(&events))));
            lc.on_shutdown(move |_ctx| {
                *shutdown_flag.lock().expect("flag mutex poisoned") = true;
            });

            let cfg = HostWindowConfig {
                title: Some("Initial".to_string()),
                decorations: true,
                ..Default::default()
            };
            let mut host = IcedLifecycleHost::new(lc, cfg);
            host.boot().unwrap();

            // Window state updates are idempotent for title & decorations.
            assert!(host.window_state_mut().set_title("Updated".to_string()));
            assert!(!host.window_state_mut().set_title("Updated".to_string()));
            assert!(!host.window_state_mut().apply_decorations(true));
            assert!(host.window_state_mut().apply_decorations(false));
            assert!(!host.window_state_mut().apply_decorations(false));

            // Commands enqueued through AppHandle flow FIFO through the lifecycle receiver.
            let handle = host.handle();
            handle.navigate("/settings?tab=general").unwrap();
            handle.set_theme(ThemeMessage::Toggle).unwrap();
            handle
                .emit_plugin_event("opener", "open_url", "https://draki.dev")
                .unwrap();

            let rx = host
                .shared_lifecycle()
                .lock()
                .expect("iced lifecycle mutex poisoned")
                .command_receiver();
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

            host.dispatch_event(&SystemEvent::ThemeChanged(ThemeMode::Light));
        }

        assert!(*shutdown_ran.lock().expect("flag mutex poisoned"));
        let recorded = events.lock().expect("event recorder mutex poisoned");
        assert!(recorded.contains(&SystemEvent::Booted));
        assert!(recorded.contains(&SystemEvent::ThemeChanged(ThemeMode::Light)));
        assert!(recorded.contains(&SystemEvent::ShuttingDown));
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
        assert_eq!(
            host.window_state().title_override.as_deref(),
            Some("Renamed")
        );

        let _task: iced::Task<()> =
            host.handle_window_command(WindowCommand::SetDecorations(false), None);
        assert!(!host.window_state().decorations_enabled);
    }

    #[cfg(feature = "host")]
    #[test]
    fn command_stream_yields_enqueued_host_commands_in_order() {
        use iced::futures::StreamExt as _;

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

        let shared = host.shared_lifecycle();
        let key = CommandSubKey {
            id: Arc::as_ptr(&shared) as usize,
            lifecycle: shared,
            map: |cmd| cmd,
        };
        let stream = command_stream(&key);
        iced::futures::pin_mut!(stream);

        let received = iced::futures::executor::block_on(async {
            let mut out = Vec::new();
            for _ in 0..3 {
                out.push(stream.next().await.expect("expected command from stream"));
            }
            out
        });

        assert_eq!(
            received,
            vec![
                AppCommand::Navigate(Location::parse("/projects")),
                AppCommand::Window(WindowCommand::Focus),
                AppCommand::Exit,
            ]
        );
    }
}
