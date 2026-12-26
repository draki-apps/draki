//! Iced 0.14 host lifecycle bridge: `HostWindowConfig` mapping, `WindowCommand` task translation,
//! bounded `AppCommand` subscription streaming, and RAII shutdown management.

use std::sync::{Arc, Mutex};

pub use draki_runtime::{
    AppCommand, AppHandle, AppLifecycle, BootContext, CommandReceiver, DrakiPlugin,
    DummySystemEventListener, EngineKind, HostWindowConfig, PluginError, PluginEvent, SystemEvent,
    SystemEventListener, TargetPlatform, WindowCommand, WindowHandleRef,
};

/// Mutable host window state tracked alongside an Iced application to support idempotent
/// window commands (`SetTitle`, `SetDecorations`) and one-shot `on_window_ready` delivery.
#[derive(Debug, Clone)]
pub struct IcedWindowState {
    title_override: Option<String>,
    decorations_enabled: bool,
    #[cfg(feature = "host")]
    primary_window: Option<iced::window::Id>,
    window_ready_notified: bool,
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

    /// Returns the explicit window title override, if set.
    pub fn title_override(&self) -> Option<&str> {
        self.title_override.as_deref()
    }

    /// Returns whether window decorations are currently enabled.
    pub fn decorations_enabled(&self) -> bool {
        self.decorations_enabled
    }

    /// Returns the tracked primary window identifier, if a window has opened.
    #[cfg(feature = "host")]
    pub fn primary_window(&self) -> Option<iced::window::Id> {
        self.primary_window
    }

    /// Returns whether `on_window_ready` has already been dispatched.
    pub fn window_ready_notified(&self) -> bool {
        self.window_ready_notified
    }

    /// Records the primary Iced window identifier.
    #[cfg(feature = "host")]
    pub fn set_primary_window(&mut self, id: iced::window::Id) {
        self.primary_window = Some(id);
    }

    /// Marks `on_window_ready` as notified and returns `true` only on the first call.
    pub fn mark_window_ready(&mut self) -> bool {
        if self.window_ready_notified {
            return false;
        }
        self.window_ready_notified = true;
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

    pub fn command_receiver(&self) -> CommandReceiver {
        self.lifecycle
            .lock()
            .expect("iced lifecycle mutex poisoned")
            .command_receiver()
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

    /// Records `id` as the primary window and, on the first call, dispatches
    /// [`AppLifecycle::notify_window_ready`] with the native window handle.
    #[cfg(feature = "host")]
    pub fn notify_window_ready_task<M: Send + Clone + 'static>(
        &mut self,
        id: iced::window::Id,
        done: M,
    ) -> iced::Task<M> {
        self.window_state.set_primary_window(id);
        if !self.window_state.mark_window_ready() {
            return iced::Task::none();
        }
        notify_window_ready_task(id, Arc::clone(&self.lifecycle), done)
    }
}

impl Drop for IcedLifecycleHost {
    fn drop(&mut self) {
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
        assert!(events.lock().expect("event recorder mutex poisoned").is_empty());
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
}
