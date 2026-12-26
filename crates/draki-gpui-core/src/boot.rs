//! Application bootstrap for GPUI 0.3 + `gpui-component 1.1` with unified glass titlebar
//! defaults and full [`draki_runtime::AppLifecycle`] integration.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use draki_runtime::{
    AppCommand, AppLifecycle, HostWindowConfig, SystemEvent, ThemeMessage, ThemeMode,
    WindowCommand, WindowHandleRef,
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Entity, Render, TaskExt as _,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    point, px, size,
};
use gpui_component::Root;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::theme::{apply_theme, from_gpui_theme_mode, sync_system_theme};

/// Declarative window and theme configuration passed to [`run_app`] and [`run_app_with_lifecycle`].
#[derive(Debug, Clone)]
pub struct WindowConfig {
    pub title: String,
    pub app_id: Option<String>,
    pub width: f32,
    pub height: f32,
    pub min_size: Option<(f32, f32)>,
    pub decorations: bool,
    pub resizable: bool,
    pub always_on_top: bool,
    pub transparent_titlebar: bool,
    pub blurred_background: bool,
    pub traffic_light_position: Option<(f32, f32)>,
    pub default_theme: ThemeMode,
    pub embedded_fonts: Vec<Cow<'static, [u8]>>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Draki App".to_string(),
            app_id: None,
            width: 1280.0,
            height: 820.0,
            min_size: None,
            decorations: true,
            resizable: true,
            always_on_top: false,
            transparent_titlebar: true,
            blurred_background: true,
            traffic_light_position: Some((14.0, 14.0)),
            default_theme: ThemeMode::Dark,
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
            min_size: host.min_size,
            decorations: host.decorations,
            resizable: host.resizable,
            always_on_top: host.always_on_top,
            transparent_titlebar: host.transparent_titlebar,
            blurred_background: host.blurred_background,
            traffic_light_position,
            default_theme: ThemeMode::Dark,
            embedded_fonts: Vec::new(),
        }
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

/// Builds GPUI [`WindowOptions`] from a [`WindowConfig`].
pub fn build_window_options(config: &WindowConfig, cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(config.width), px(config.height)), cx);
    let traffic_light_position = if config.transparent_titlebar {
        config
            .traffic_light_position
            .map(|(x, y)| point(px(x), px(y)))
    } else {
        None
    };

    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: if config.decorations {
            Some(TitlebarOptions {
                title: Some(config.title.clone().into()),
                appears_transparent: config.transparent_titlebar,
                traffic_light_position,
            })
        } else {
            None
        },
        kind: if config.always_on_top {
            WindowKind::PopUp
        } else {
            WindowKind::Normal
        },
        is_resizable: config.resizable,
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

/// Applies an engine-agnostic [`WindowCommand`] to a live GPUI [`Window`].
pub fn apply_window_command(command: WindowCommand, window: &mut Window, cx: &mut App) {
    match command {
        WindowCommand::SetTitle(title) => window.set_window_title(&title),
        WindowCommand::SetSize { width, height } => window.resize(size(px(width), px(height))),
        WindowCommand::SetMinimized(true) => window.minimize_window(),
        WindowCommand::SetMinimized(false) => window.activate_window(),
        WindowCommand::SetMaximized(_) => window.zoom_window(),
        WindowCommand::SetVisible(false) => cx.hide(),
        WindowCommand::SetVisible(true) | WindowCommand::Focus => {
            cx.activate(true);
            window.activate_window();
        }
        WindowCommand::Close => window.remove_window(),
        WindowCommand::SetPosition { .. }
        | WindowCommand::SetAlwaysOnTop(_)
        | WindowCommand::SetDecorations(_)
        | WindowCommand::RequestScreenshot { .. } => {}
    }
}

fn notify_window_ready(window: &Window, lifecycle: &Arc<Mutex<AppLifecycle>>) {
    let raw_win = HasWindowHandle::window_handle(window)
        .ok()
        .map(|h| h.as_raw());
    let raw_disp = HasDisplayHandle::display_handle(window)
        .ok()
        .map(|h| h.as_raw());
    let handle_ref = if raw_win.is_some() || raw_disp.is_some() {
        WindowHandleRef::new("main", raw_win, raw_disp)
    } else {
        WindowHandleRef::headless("main")
    };
    let res = {
        let mut guard = lifecycle
            .lock()
            .expect("gpui app lifecycle mutex poisoned");
        guard.notify_window_ready(&handle_ref)
    };
    if let Err(err) = res {
        eprintln!("draki gpui on_window_ready failed: {err}");
    }
}

fn apply_standalone_theme_command(
    msg: ThemeMessage,
    window: &mut Window,
    cx: &mut App,
    lifecycle: &Arc<Mutex<AppLifecycle>>,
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
    let mut guard = lifecycle
        .lock()
        .expect("gpui app lifecycle mutex poisoned");
    guard.dispatch_event(&SystemEvent::ThemeChanged(resolved));
}

fn dispatch_command<V, H>(
    command: AppCommand,
    any_window: AnyWindowHandle,
    view_entity: Option<&Entity<V>>,
    lifecycle: &Arc<Mutex<AppLifecycle>>,
    on_command: &mut H,
    cx: &mut AsyncApp,
) -> bool
where
    V: Render + 'static,
    H: FnMut(&mut V, AppCommand, &mut Window, &mut Context<V>) + 'static,
{
    match command {
        AppCommand::Exit => {
            {
                let mut guard = lifecycle
                    .lock()
                    .expect("gpui app lifecycle mutex poisoned");
                guard.shutdown();
            }
            cx.update(|cx| cx.quit());
            true
        }
        AppCommand::Window(win_cmd) => {
            let _ = cx.update_window(any_window, |_root, window, cx| {
                apply_window_command(win_cmd, window, cx);
            });
            false
        }
        AppCommand::Plugin(event) => {
            {
                let mut guard = lifecycle
                    .lock()
                    .expect("gpui app lifecycle mutex poisoned");
                guard.dispatch_event(&SystemEvent::Plugin(event.clone()));
            }
            if let Some(view) = view_entity {
                let _ = cx.update_window(any_window, |_root, window, cx| {
                    view.update(cx, |v, cx| {
                        on_command(v, AppCommand::Plugin(event), window, cx)
                    });
                });
            }
            false
        }
        other => {
            if let Some(view) = view_entity {
                let _ = cx.update_window(any_window, |_root, window, cx| {
                    view.update(cx, |v, cx| on_command(v, other, window, cx));
                });
            }
            false
        }
    }
}

/// Launches a GPUI 0.3 application, initializes `gpui-component 1.1`, opens the main window
/// wrapped in [`gpui_component::Root`], and mounts the user's root view.
pub fn run_app<V, F>(config: WindowConfig, build_view: F)
where
    V: Render + 'static,
    F: FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
{
    gpui_platform::application().run(move |cx: &mut App| {
        gpui_component::init(cx);
        crate::inspector::init(cx);

        if !config.embedded_fonts.is_empty() {
            let _ = cx.text_system().add_fonts(config.embedded_fonts.clone());
        }

        apply_theme(config.default_theme, None, cx);

        let options = build_window_options(&config, cx);
        let mut build_slot = Some(build_view);
        cx.open_window(options, move |window, cx| {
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
    let theme_lifecycle = Arc::clone(&shared);
    run_app_with_shared_lifecycle(
        config,
        shared,
        build_view,
        move |_view, cmd, window, cx| {
            if let AppCommand::Theme(theme_msg) = cmd {
                apply_standalone_theme_command(theme_msg, window, cx, &theme_lifecycle);
            }
        },
    );
}

/// Launches a GPUI 0.3 application with an [`AppLifecycle`] and a custom view command handler
/// for route navigation, theme switching, and plugin events.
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
    run_app_with_shared_lifecycle(config, Arc::new(Mutex::new(lifecycle)), build_view, on_command);
}

/// Launches a GPUI 0.3 application with a shared [`Arc<Mutex<AppLifecycle>>`] and custom view
/// command handler, allowing the root view to also emit lifecycle events directly.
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
    gpui_platform::application().run(move |cx: &mut App| {
        gpui_component::init(cx);
        crate::inspector::init(cx);

        if !config.embedded_fonts.is_empty() {
            let _ = cx.text_system().add_fonts(config.embedded_fonts.clone());
        }

        apply_theme(config.default_theme, None, cx);

        let boot_result = {
            let mut guard = lifecycle
                .lock()
                .expect("gpui app lifecycle mutex poisoned");
            guard.boot()
        };
        if let Err(err) = boot_result {
            eprintln!("draki gpui boot failed: {err}");
            cx.quit();
            return;
        }

        let quit_lifecycle = Arc::clone(&lifecycle);
        cx.on_app_quit(move |_cx| {
            let lc = Arc::clone(&quit_lifecycle);
            async move {
                let mut guard = lc.lock().expect("gpui app lifecycle mutex poisoned");
                guard.shutdown();
            }
        })
        .detach();

        let rx = {
            let guard = lifecycle
                .lock()
                .expect("gpui app lifecycle mutex poisoned");
            guard.command_receiver()
        };

        let options = build_window_options(&config, cx);
        let ready_lifecycle = Arc::clone(&lifecycle);
        let view_slot: Arc<Mutex<Option<Entity<V>>>> = Arc::new(Mutex::new(None));
        let view_slot_init = Arc::clone(&view_slot);
        let mut build_slot = Some(build_view);

        let open_task = cx.open_window(options, move |window, cx| {
            notify_window_ready(window, &ready_lifecycle);
            let build = build_slot
                .take()
                .expect("window builder invoked more than once");
            let view = cx.new(|cx| build(window, cx));
            *view_slot_init
                .lock()
                .expect("gpui view slot mutex poisoned") = Some(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        });

        let cmd_lifecycle = Arc::clone(&lifecycle);
        cx.spawn(async move |cx: &mut AsyncApp| {
            let win_handle = match open_task.await {
                Ok(handle) => handle,
                Err(err) => {
                    eprintln!("draki gpui failed to open main window: {err}");
                    return;
                }
            };
            let any_window: AnyWindowHandle = *win_handle;
            let view_entity = view_slot
                .lock()
                .expect("gpui view slot mutex poisoned")
                .take();

            while let Ok(cmd) = rx.recv_async().await {
                if dispatch_command(
                    cmd,
                    any_window,
                    view_entity.as_ref(),
                    &cmd_lifecycle,
                    &mut on_command,
                    cx,
                ) {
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
    use super::*;
    use draki_runtime::{EngineKind, Location, PluginEvent, SystemEventListener, TargetPlatform};

    struct EventCollector(Arc<Mutex<Vec<SystemEvent>>>);

    impl SystemEventListener for EventCollector {
        fn on_system_event(&self, event: &SystemEvent) {
            self.0
                .lock()
                .expect("events mutex poisoned")
                .push(event.clone());
        }
    }

    #[test]
    fn converts_host_window_config_preserving_chrome_and_constraints() {
        let host = HostWindowConfig {
            title: Some("Typora GPUI".to_string()),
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
            .app_id("dev.draki.typora")
            .default_theme(ThemeMode::Light);

        assert_eq!(cfg.title, "Typora GPUI");
        assert_eq!(cfg.app_id.as_deref(), Some("dev.draki.typora"));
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

        // Frameless windows omit macOS traffic lights and fall back to fallback_title when title is None.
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
    fn gpui_lifecycle_bridges_commands_and_shuts_down_cleanly() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut lc = AppLifecycle::with_target_and_capacity(
            "GPUI App",
            "dev.draki.gpui",
            EngineKind::Gpui,
            TargetPlatform::current(),
            8,
        );
        lc.add_listener(Arc::new(EventCollector(Arc::clone(&events))));
        lc.boot().unwrap();
        lc.notify_window_ready(&WindowHandleRef::headless("main"))
            .unwrap();

        let handle = lc.handle();
        let rx = lc.command_receiver();
        handle.navigate("/projects").unwrap();
        handle
            .window(WindowCommand::SetTitle("Projects".to_string()))
            .unwrap();
        handle
            .emit_plugin_event("notification", "send", "Saved")
            .unwrap();
        handle.exit().unwrap();

        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Navigate(Location::parse("/projects"))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::SetTitle("Projects".to_string()))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new("notification", "send", "Saved"))
        );
        assert_eq!(rx.try_recv().unwrap(), AppCommand::Exit);

        drop(lc);
        let recorded = events.lock().expect("events mutex poisoned");
        assert!(recorded.contains(&SystemEvent::Booted));
        assert!(recorded.contains(&SystemEvent::WindowReady {
            window_id: "main".to_string()
        }));
        assert!(recorded.contains(&SystemEvent::ShuttingDown));
    }
}
