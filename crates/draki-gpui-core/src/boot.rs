//! Application bootstrap for GPUI 0.3 + `gpui-component 1.1` with unified glass titlebar
//! defaults and full [`draki_runtime::AppLifecycle`] integration.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use draki_runtime::{
    AppCommand, AppLifecycle, HostWindowConfig, PRIMARY_WINDOW_LABEL, SystemEvent, ThemeMessage,
    ThemeMode, WindowCommand, WindowHandleRef, WindowOpenOptions,
};
#[cfg(not(target_family = "wasm"))]
use gpui::WindowBounds;
use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Entity, Pixels, Render,
    TaskExt as _, TitlebarOptions, Window, WindowBackgroundAppearance, WindowId, WindowKind,
    WindowOptions, point, px, size,
};
use gpui_component::Root;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::theme::{apply_theme, from_gpui_theme_mode, sync_system_theme};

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
fn create_gpui_application() -> gpui::Application {
    #[cfg(target_family = "wasm")]
    {
        gpui_platform::web_init();
        gpui_platform::single_threaded_web()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        gpui_platform::application()
    }
}

/// Builds GPUI [`WindowOptions`] from a [`WindowConfig`] using precomputed window bounds.
fn build_window_options_with_bounds(
    config: &WindowConfig,
    bounds: Bounds<Pixels>,
) -> WindowOptions {
    let traffic_light_position = if config.transparent_titlebar {
        config
            .traffic_light_position
            .map(|(x, y)| point(px(x), px(y)))
    } else {
        None
    };

    #[cfg(target_family = "wasm")]
    let (window_bounds, kind) = {
        let _ = bounds;
        (None, WindowKind::Normal)
    };
    #[cfg(not(target_family = "wasm"))]
    let (window_bounds, kind) = (
        Some(WindowBounds::Windowed(bounds)),
        if config.always_on_top {
            WindowKind::PopUp
        } else {
            WindowKind::Normal
        },
    );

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

/// Builds GPUI [`WindowOptions`] from a [`WindowConfig`].
pub fn build_window_options(config: &WindowConfig, cx: &App) -> WindowOptions {
    let bounds = if let Some((x, y)) = config.position {
        Bounds::new(point(px(x), px(y)), size(px(config.width), px(config.height)))
    } else {
        Bounds::centered(None, size(px(config.width), px(config.height)), cx)
    };
    build_window_options_with_bounds(config, bounds)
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
        | WindowCommand::RequestScreenshot { .. }
        | WindowCommand::Open(_)
        | WindowCommand::Target { .. }
        | WindowCommand::NavigateWindow { .. } => {}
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
        WindowHandleRef::new(label, raw_win, raw_disp)
    } else {
        WindowHandleRef::headless(label)
    };
    let res = {
        let mut guard = lifecycle
            .lock()
            .expect("gpui app lifecycle mutex poisoned");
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

struct CommandDispatchContext<'a, V: Render + 'static> {
    any_window: AnyWindowHandle,
    view_entity: Option<&'a Entity<V>>,
    lifecycle: &'a Arc<Mutex<AppLifecycle>>,
}

#[derive(Debug, PartialEq)]
struct CommandDispatchPlan {
    window_cmd: Option<WindowCommand>,
    view_cmd: Option<AppCommand>,
    should_quit: bool,
}

fn plan_command_dispatch(
    command: AppCommand,
    lifecycle: &Arc<Mutex<AppLifecycle>>,
) -> CommandDispatchPlan {
    match command {
        AppCommand::Exit => {
            {
                let mut guard = lifecycle
                    .lock()
                    .expect("gpui app lifecycle mutex poisoned");
                guard.shutdown();
            }
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: None,
                should_quit: true,
            }
        }
        AppCommand::Window(win_cmd) => {
            let view_cmd = matches!(win_cmd, WindowCommand::SetTitle(_))
                .then(|| AppCommand::Window(win_cmd.clone()));
            CommandDispatchPlan {
                window_cmd: Some(win_cmd),
                view_cmd,
                should_quit: false,
            }
        }
        AppCommand::Plugin(event) => {
            {
                let mut guard = lifecycle
                    .lock()
                    .expect("gpui app lifecycle mutex poisoned");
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
                apply_window_command(win_cmd, window, cx);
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
    create_gpui_application().run(move |cx: &mut App| {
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
    create_gpui_application().run(move |cx: &mut App| {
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
                    {
                        let mut guard = cmd_lifecycle
                            .lock()
                            .expect("gpui app lifecycle mutex poisoned");
                        guard.shutdown();
                    }
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            let any_window: AnyWindowHandle = *win_handle;
            let view_entity = view_slot
                .lock()
                .expect("gpui view slot mutex poisoned")
                .take();
            let dispatch_ctx = CommandDispatchContext {
                any_window,
                view_entity: view_entity.as_ref(),
                lifecycle: &cmd_lifecycle,
            };

            while let Ok(cmd) = rx.recv_async().await {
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
}

impl<Id: Copy + Eq + std::hash::Hash, E> Default for WindowSlotMap<Id, E> {
    fn default() -> Self {
        Self {
            by_label: HashMap::new(),
            by_id: HashMap::new(),
        }
    }
}

impl<Id: Copy + Eq + std::hash::Hash, E> WindowSlotMap<Id, E> {
    fn insert(&mut self, label: String, id: Id, entry: E) {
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
    let view_cmd = matches!(win_cmd, WindowCommand::SetTitle(_))
        .then(|| AppCommand::Window(win_cmd.clone()));
    let _ = cx.update_window(any_window, |_root, window, cx| {
        apply_window_command(win_cmd, window, cx);
        if let Some(vc) = view_cmd {
            view.update(cx, |v, cx| on_command(v, vc, window, cx));
        }
    });
}

fn build_tracked_root<V, F>(
    open_ctx: WindowOpenContext,
    lifecycle: &Arc<Mutex<AppLifecycle>>,
    build_view: &Arc<F>,
    view_slot: &Arc<Mutex<Option<Entity<V>>>>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Root>
where
    V: Render + 'static,
    F: Fn(WindowOpenContext, &mut Window, &mut Context<V>) -> V + 'static,
{
    notify_window_ready_with_label(&open_ctx.label, window, lifecycle);
    let focus_lc = Arc::clone(lifecycle);
    let focus_label = open_ctx.label.clone();
    let view = cx.new(|cx| {
        cx.observe_window_activation(window, move |_v, window, _cx| {
            if window.is_window_active() {
                let mut guard = focus_lc
                    .lock()
                    .expect("gpui app lifecycle mutex poisoned");
                guard.dispatch_event(&SystemEvent::WindowFocused {
                    window_id: focus_label.clone(),
                });
            }
        })
        .detach();
        build_view(open_ctx, window, cx)
    });
    *view_slot.lock().expect("gpui view slot mutex poisoned") = Some(view.clone());
    cx.new(|cx| Root::new(view, window, cx))
}

struct MultiWindowLoopContext<V: Render + 'static, F> {
    primary_app_id: Option<String>,
    primary_title: String,
    lifecycle: Arc<Mutex<AppLifecycle>>,
    registry: Arc<Mutex<GpuiWindowRegistry<V>>>,
    build_view: Arc<F>,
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
            {
                let mut guard = ctx
                    .lifecycle
                    .lock()
                    .expect("gpui app lifecycle mutex poisoned");
                guard.shutdown();
            }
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
            let sec_options = cx.update(|cx| build_window_options(&sec_cfg, cx));
            let sec_label = opts.label.clone();
            let open_ctx = WindowOpenContext {
                label: sec_label.clone(),
                initial_route: Some(opts.route),
                title_override: opts.title,
            };
            let sec_lc = Arc::clone(&ctx.lifecycle);
            let sec_builder = Arc::clone(&ctx.build_view);
            let sec_slot: Arc<Mutex<Option<Entity<V>>>> = Arc::new(Mutex::new(None));
            let sec_slot_init = Arc::clone(&sec_slot);

            let open_sec = cx.open_window(sec_options, move |window, cx| {
                build_tracked_root(open_ctx, &sec_lc, &sec_builder, &sec_slot_init, window, cx)
            });

            match open_sec.await {
                Ok(handle) => {
                    if let Some(view) = sec_slot.lock().expect("gpui view slot mutex poisoned").take() {
                        let any_handle: AnyWindowHandle = *handle;
                        let mut guard = ctx
                            .registry
                            .lock()
                            .expect("gpui window registry mutex poisoned");
                        guard.insert(
                            sec_label,
                            any_handle.window_id(),
                            ManagedGpuiWindow {
                                handle: any_handle,
                                view,
                            },
                        );
                    }
                }
                Err(err) => {
                    eprintln!("draki gpui failed to open secondary window `{sec_label}`: {err}");
                }
            }
        }
        AppCommand::Window(WindowCommand::Target { label, command }) => {
            dispatch_targeted_window_command(&label, *command, &ctx.registry, on_command, cx);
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
                &ctx.registry,
                on_command,
                cx,
            );
        }
        AppCommand::Theme(theme_msg) => {
            for (any_window, view) in registry_all(&ctx.registry) {
                let _ = cx.update_window(any_window, |_root, window, cx| {
                    view.update(cx, |v, cx| {
                        on_command(v, AppCommand::Theme(theme_msg), window, cx);
                    });
                });
            }
        }
        AppCommand::Plugin(event) => {
            {
                let mut guard = ctx
                    .lifecycle
                    .lock()
                    .expect("gpui app lifecycle mutex poisoned");
                guard.dispatch_event(&SystemEvent::Plugin(event.clone()));
            }
            for (any_window, view) in registry_all(&ctx.registry) {
                let ev = event.clone();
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

    create_gpui_application().run(move |cx: &mut App| {
        gpui_component::init(cx);
        crate::inspector::init(cx);

        if !primary_config.embedded_fonts.is_empty() {
            let _ = cx
                .text_system()
                .add_fonts(primary_config.embedded_fonts.clone());
        }

        apply_theme(primary_config.default_theme, None, cx);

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

        let registry: Arc<Mutex<GpuiWindowRegistry<V>>> =
            Arc::new(Mutex::new(GpuiWindowRegistry::default()));

        let close_registry = Arc::clone(&registry);
        let close_lifecycle = Arc::clone(&lifecycle);
        cx.on_window_closed(move |cx, window_id| {
            let (closed_label, remaining) = {
                let mut guard = close_registry
                    .lock()
                    .expect("gpui window registry mutex poisoned");
                let label = guard.remove_by_id(window_id);
                (label, guard.len())
            };
            if let Some(label) = closed_label {
                let has_multi_window = {
                    let mut guard = close_lifecycle
                        .lock()
                        .expect("gpui app lifecycle mutex poisoned");
                    let has = guard.plugin_names().contains(&"multi-window");
                    guard.dispatch_event(&SystemEvent::WindowClosed { window_id: label });
                    has
                };
                if !has_multi_window && remaining == 0 {
                    cx.quit();
                }
            }
        })
        .detach();

        let rx = {
            let guard = lifecycle
                .lock()
                .expect("gpui app lifecycle mutex poisoned");
            guard.command_receiver()
        };

        let loop_ctx = MultiWindowLoopContext {
            primary_app_id: primary_config.app_id.clone(),
            primary_title: primary_config.title.clone(),
            lifecycle: Arc::clone(&lifecycle),
            registry: Arc::clone(&registry),
            build_view: Arc::clone(&build_view),
        };

        let primary_options = build_window_options(&primary_config, cx);
        let primary_slot: Arc<Mutex<Option<Entity<V>>>> = Arc::new(Mutex::new(None));
        let primary_slot_init = Arc::clone(&primary_slot);
        let primary_lc = Arc::clone(&lifecycle);
        let primary_builder = Arc::clone(&build_view);

        let open_primary = cx.open_window(primary_options, move |window, cx| {
            let open_ctx = WindowOpenContext {
                label: PRIMARY_WINDOW_LABEL.to_string(),
                initial_route: None,
                title_override: None,
            };
            build_tracked_root(open_ctx, &primary_lc, &primary_builder, &primary_slot_init, window, cx)
        });

        cx.spawn(async move |cx: &mut AsyncApp| {
            let primary_handle = match open_primary.await {
                Ok(handle) => handle,
                Err(err) => {
                    eprintln!("draki gpui failed to open primary window: {err}");
                    {
                        let mut guard = loop_ctx
                            .lifecycle
                            .lock()
                            .expect("gpui app lifecycle mutex poisoned");
                        guard.shutdown();
                    }
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            if let Some(view) = primary_slot
                .lock()
                .expect("gpui view slot mutex poisoned")
                .take()
            {
                let any_handle: AnyWindowHandle = *primary_handle;
                let mut guard = loop_ctx
                    .registry
                    .lock()
                    .expect("gpui window registry mutex poisoned");
                guard.insert(
                    PRIMARY_WINDOW_LABEL.to_string(),
                    any_handle.window_id(),
                    ManagedGpuiWindow {
                        handle: any_handle,
                        view,
                    },
                );
            }

            while let Ok(cmd) = rx.recv_async().await {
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

        // Decorated opaque windows omit transparent traffic lights and use opaque appearance.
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
    fn builds_window_options_for_decorated_opaque_transparent_and_frameless_configs() {
        let bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(1200.0), px(800.0)));

        // Transparent, blurred, floating popup window
        let popup_cfg = WindowConfig::new("Draki Notes")
            .app_id("dev.draki.notes")
            .min_size(640.0, 400.0)
            .resizable(false)
            .always_on_top(true)
            .decorations(true)
            .transparent_titlebar(true)
            .blurred_background(true);
        let popup_opts = build_window_options_with_bounds(&popup_cfg, bounds);
        assert_eq!(popup_opts.window_bounds, Some(WindowBounds::Windowed(bounds)));
        assert_eq!(popup_opts.kind, WindowKind::PopUp);
        assert!(!popup_opts.is_resizable);
        assert_eq!(popup_opts.app_id.as_deref(), Some("dev.draki.notes"));
        assert_eq!(popup_opts.window_min_size, Some(size(px(640.0), px(400.0))));
        assert_eq!(
            popup_opts.window_background,
            WindowBackgroundAppearance::Blurred
        );
        let titlebar = popup_opts
            .titlebar
            .expect("decorated transparent window must include TitlebarOptions");
        assert!(titlebar.title.is_none());
        assert!(titlebar.appears_transparent);
        assert_eq!(titlebar.traffic_light_position, Some(point(px(14.0), px(14.0))));

        // Standard opaque decorated window
        let opaque_cfg = WindowConfig::new("Draki Notes")
            .decorations(true)
            .transparent_titlebar(false)
            .blurred_background(false)
            .always_on_top(false);
        let opaque_opts = build_window_options_with_bounds(&opaque_cfg, bounds);
        assert_eq!(opaque_opts.kind, WindowKind::Normal);
        assert!(opaque_opts.is_resizable);
        assert_eq!(
            opaque_opts.window_background,
            WindowBackgroundAppearance::Opaque
        );
        let opaque_bar = opaque_opts
            .titlebar
            .expect("decorated opaque window must include TitlebarOptions");
        assert_eq!(opaque_bar.title.as_deref(), Some("Draki Notes"));
        assert!(!opaque_bar.appears_transparent);
        assert_eq!(opaque_bar.traffic_light_position, None);

        // Frameless window omits titlebar completely
        let frameless_cfg = WindowConfig::new("Frameless")
            .decorations(false)
            .transparent_titlebar(true);
        let frameless_opts = build_window_options_with_bounds(&frameless_cfg, bounds);
        assert!(frameless_opts.titlebar.is_none());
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

        // SetTitle must BOTH apply to the native window AND forward to the view command handler
        // so App.title_override & last_title stay synchronized across renders.
        let title_plan = plan_command_dispatch(
            AppCommand::Window(WindowCommand::SetTitle("Projects".to_string())),
            &shared,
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

        // Other window commands apply to the native window without redundant view dispatch.
        let focus_plan = plan_command_dispatch(AppCommand::Window(WindowCommand::Focus), &shared);
        assert_eq!(
            focus_plan,
            CommandDispatchPlan {
                window_cmd: Some(WindowCommand::Focus),
                view_cmd: None,
                should_quit: false,
            }
        );

        // Route commands forward directly to the view handler.
        let nav_plan =
            plan_command_dispatch(AppCommand::Navigate(Location::parse("/projects")), &shared);
        assert_eq!(
            nav_plan,
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: Some(AppCommand::Navigate(Location::parse("/projects"))),
                should_quit: false,
            }
        );

        // Plugin commands broadcast SystemEvent::Plugin to lifecycle AND forward to the view.
        let plugin_ev = PluginEvent::new("dialog", "pick_file_result", "\"/tmp/a.md\"");
        let plugin_plan = plan_command_dispatch(AppCommand::Plugin(plugin_ev.clone()), &shared);
        assert_eq!(
            plugin_plan,
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: Some(AppCommand::Plugin(plugin_ev.clone())),
                should_quit: false,
            }
        );

        // Exit shuts down the lifecycle and requests app quit.
        let exit_plan = plan_command_dispatch(AppCommand::Exit, &shared);
        assert_eq!(
            exit_plan,
            CommandDispatchPlan {
                window_cmd: None,
                view_cmd: None,
                should_quit: true,
            }
        );

        let recorded = events.lock().expect("events mutex poisoned");
        assert!(recorded.contains(&SystemEvent::Booted));
        assert!(recorded.contains(&SystemEvent::Plugin(plugin_ev)));
        assert!(recorded.contains(&SystemEvent::ShuttingDown));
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
        assert_eq!(WindowConfig::from_open_options(&partial_x, "P1").position, None);
        let partial_y = WindowOpenOptions {
            x: None,
            y: Some(200.0),
            ..WindowOpenOptions::new("p2")
        };
        assert_eq!(WindowConfig::from_open_options(&partial_y, "P2").position, None);

        let glass = WindowOpenOptions::new("glass")
            .decorations(true)
            .transparent_titlebar(true);
        assert_eq!(
            WindowConfig::from_open_options(&glass, "Glass").traffic_light_position,
            Some((14.0, 14.0))
        );
        assert_eq!(
            WindowConfig::new("Positioned").position(40.0, 50.0).position,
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
}
