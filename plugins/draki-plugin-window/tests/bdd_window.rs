//! Executable Gherkin BDD runner for `tests/bdd/specs/plugin_window.feature`.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_window::{
    FileWindowStateStore, InMemoryWindowStateStore, VibrancyEffect, WebWindowStateStore,
    WindowController, WindowError, WindowPlugin, WindowState, WindowStateStore, WindowStateTracker,
    apply_web_window_title,
};
use draki_runtime::{
    ALL_TARGETS, AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, DESKTOP_TARGETS,
    DrakiPlugin, EngineKind, GUI_ENGINES, NATIVE_GUI_ENGINES, PluginError, TargetPlatform,
    WindowCommand, WindowHandleRef,
};
use tempfile::TempDir;

struct CountingStore {
    state: Mutex<Option<WindowState>>,
    saves: AtomicUsize,
}

impl CountingStore {
    fn new() -> Self {
        Self {
            state: Mutex::new(None),
            saves: AtomicUsize::new(0),
        }
    }

    fn save_count(&self) -> usize {
        self.saves.load(Ordering::SeqCst)
    }

    fn last_saved(&self) -> Option<WindowState> {
        self.state
            .lock()
            .expect("counting store mutex poisoned")
            .clone()
    }
}

impl WindowStateStore for CountingStore {
    fn load(&self) -> Result<Option<WindowState>, WindowError> {
        Ok(self.last_saved())
    }

    fn save(&self, state: &WindowState) -> Result<(), WindowError> {
        state.validate()?;
        let mut guard = self.state.lock().expect("counting store mutex poisoned");
        *guard = Some(state.clone());
        self.saves.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[derive(Default)]
struct WindowWorld {
    in_memory_store: Option<InMemoryWindowStateStore>,
    temp_dir: Option<TempDir>,
    file_store_path: Option<PathBuf>,
    web_store: Option<WebWindowStateStore>,
    counting_store: Option<Arc<CountingStore>>,
    host: Option<AppLifecycle>,
    rx: Option<CommandReceiver>,
    controller: Option<WindowController>,
    tracker: Option<WindowStateTracker>,
    last_window_err: Option<WindowError>,
    last_plugin_err: Option<PluginError>,
    last_ready_result: Option<Result<(), PluginError>>,
    last_register_result: Option<Result<(), PluginError>>,
    invalid_tracker_verified: bool,
    unsafe_app_ids_verified: bool,
}

fn parse_engine(raw: &str) -> EngineKind {
    match raw {
        "Iced" => EngineKind::Iced,
        "Gpui" => EngineKind::Gpui,
        "Web" => EngineKind::Web,
        other => panic!("unknown engine `{other}`"),
    }
}

fn parse_target(raw: &str) -> TargetPlatform {
    match raw {
        "Macos" => TargetPlatform::Macos,
        "Linux" => TargetPlatform::Linux,
        "Windows" => TargetPlatform::Windows,
        "Wasm" => TargetPlatform::Wasm,
        other => panic!("unknown target `{other}`"),
    }
}

fn parse_vibrancy(raw: &str) -> VibrancyEffect {
    match raw {
        "none" => VibrancyEffect::None,
        "hud-window" => VibrancyEffect::HudWindow,
        "sidebar" => VibrancyEffect::Sidebar,
        "mica" => VibrancyEffect::Mica,
        "acrylic" => VibrancyEffect::Acrylic,
        "blur" => VibrancyEffect::Blur,
        other => panic!("unknown vibrancy `{other}`"),
    }
}

fn parse_size(raw: &str) -> (f32, f32) {
    let (w, h) = raw
        .split_once('x')
        .unwrap_or_else(|| panic!("invalid size `{raw}`"));
    (
        w.parse::<f32>().expect("valid width"),
        h.parse::<f32>().expect("valid height"),
    )
}

fn parse_pos(raw: &str) -> (f32, f32) {
    let (x, y) = raw
        .split_once(',')
        .unwrap_or_else(|| panic!("invalid pos `{raw}`"));
    (
        x.parse::<f32>().expect("valid x"),
        y.parse::<f32>().expect("valid y"),
    )
}

fn parse_quoted_two<'a>(text: &'a str, prefix: &str, mid: &str, suffix: &str) -> Option<(&'a str, &'a str)> {
    let rest = text.strip_prefix(prefix)?;
    let (first, rest) = rest.split_once(mid)?;
    let second = rest.strip_suffix(suffix)?;
    Some((first, second))
}

fn window_error_variant(err: &WindowError) -> &'static str {
    match err {
        WindowError::InvalidDimensions { .. } => "InvalidDimensions",
        WindowError::InvalidPosition { .. } => "InvalidPosition",
        WindowError::IncompletePosition => "IncompletePosition",
        WindowError::InvalidAppId { .. } => "InvalidAppId",
        WindowError::StateDirUnavailable => "StateDirUnavailable",
        WindowError::Io { .. } => "Io",
        WindowError::Serialization(_) => "Serialization",
        WindowError::CommandDispatch(_) => "CommandDispatch",
        WindowError::MissingWindowHandle { .. } => "MissingWindowHandle",
        WindowError::VibrancyUnsupported { .. } => "VibrancyUnsupported",
        WindowError::VibrancyFailed { .. } => "VibrancyFailed",
        WindowError::FileStoreUnsupportedOnWasm => "FileStoreUnsupportedOnWasm",
        WindowError::WebStorage { .. } => "WebStorage",
    }
}

fn format_window_command(cmd: &AppCommand) -> (String, String) {
    match cmd {
        AppCommand::Window(WindowCommand::SetTitle(title)) => {
            ("SetTitle".to_string(), title.clone())
        }
        AppCommand::Window(WindowCommand::SetSize { width, height }) => {
            ("SetSize".to_string(), format!("{}x{}", *width as i32, *height as i32))
        }
        AppCommand::Window(WindowCommand::SetPosition { x, y }) => {
            ("SetPosition".to_string(), format!("{},{}", *x as i32, *y as i32))
        }
        AppCommand::Window(WindowCommand::SetDecorations(val)) => {
            ("SetDecorations".to_string(), val.to_string())
        }
        AppCommand::Window(WindowCommand::SetAlwaysOnTop(val)) => {
            ("SetAlwaysOnTop".to_string(), val.to_string())
        }
        AppCommand::Window(WindowCommand::SetMaximized(val)) => {
            ("SetMaximized".to_string(), val.to_string())
        }
        AppCommand::Window(WindowCommand::SetMinimized(val)) => {
            ("SetMinimized".to_string(), val.to_string())
        }
        AppCommand::Window(WindowCommand::SetVisible(val)) => {
            ("SetVisible".to_string(), val.to_string())
        }
        AppCommand::Window(WindowCommand::Focus) => ("Focus".to_string(), String::new()),
        other => panic!("unexpected runtime command: {other:?}"),
    }
}

fn parse_save_state_clause(rest: &str) -> WindowState {
    // Format: `<w>x<h> at position <x>,<y> with vibrancy "<vib>"`
    let (size_part, tail) = rest
        .split_once(" at position ")
        .expect("missing ` at position `");
    let (pos_part, vib_part) = tail
        .split_once(" with vibrancy \"")
        .expect("missing ` with vibrancy \"`");
    let vib = vib_part.strip_suffix('"').expect("missing closing quote");
    let (w, h) = parse_size(size_part);
    let (x, y) = parse_pos(pos_part);
    WindowState::default()
        .with_size(w, h)
        .with_position(x, y)
        .with_vibrancy(parse_vibrancy(vib))
}

fn execute_step(world: &mut WindowWorld, step: &Step) {
    let text = step.text.as_str();

    if text == "an in-memory window state store seeded with:" {
        let rows = step.table_maps();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        let mut state = WindowState::default()
            .with_size(
                row["width"].parse::<f32>().expect("width"),
                row["height"].parse::<f32>().expect("height"),
            )
            .with_maximized(row["maximized"].parse::<bool>().expect("maximized"))
            .with_always_on_top(row["always_on_top"].parse::<bool>().expect("always_on_top"))
            .with_decorations(row["decorations"].parse::<bool>().expect("decorations"))
            .with_vibrancy(parse_vibrancy(&row["vibrancy"]));
        if !row["x"].is_empty() && !row["y"].is_empty() {
            state = state.with_position(
                row["x"].parse::<f32>().expect("x"),
                row["y"].parse::<f32>().expect("y"),
            );
        }
        world.in_memory_store = Some(
            InMemoryWindowStateStore::new(Some(state)).expect("valid seeded in-memory store"),
        );
        return;
    }

    if let Some((engine, target)) =
        parse_quoted_two(text, "a window plugin boots on engine \"", "\" and target \"", "\"")
    {
        let store = world
            .in_memory_store
            .take()
            .expect("in-memory store must be seeded");
        let mut host = AppLifecycle::with_target_and_capacity(
            "BddWindow",
            "dev.draki.bdd.window",
            parse_engine(engine),
            parse_target(target),
            32,
        );
        let rx = host.command_receiver();
        let plugin = WindowPlugin::new(store);
        world.tracker = Some(plugin.tracker());
        host.register_plugin(plugin)
            .expect("register window plugin");
        host.boot().expect("boot window plugin");
        world.host = Some(host);
        world.rx = Some(rx);
        return;
    }

    if text == "the runtime receives window commands in exact order:" {
        let rx = world.rx.as_ref().expect("command receiver must exist");
        let actual: Vec<(String, String)> = rx.try_iter().map(|c| format_window_command(&c)).collect();
        let expected: Vec<(String, String)> = step
            .table_maps()
            .into_iter()
            .map(|r| (r["command"].clone(), r["detail"].clone()))
            .collect();
        assert_eq!(actual, expected);
        return;
    }

    if text == "a fresh temporary file window state store" {
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("nested").join("window-state.json");
        world.file_store_path = Some(path);
        world.temp_dir = Some(dir);
        return;
    }

    if let Some(rest) = text.strip_prefix("I save a valid window state of size ") {
        if let Some(web_clause) = rest.strip_suffix(" to the web store") {
            let state = parse_save_state_clause(web_clause);
            world
                .web_store
                .as_ref()
                .expect("web store must exist")
                .save(&state)
                .expect("save state to web store");
        } else {
            let state = parse_save_state_clause(rest);
            let path = world
                .file_store_path
                .as_ref()
                .expect("file store path must exist");
            FileWindowStateStore::new(path)
                .save(&state)
                .expect("save valid state to file store");
        }
        return;
    }

    if text == "I attempt to save an invalid window state with NaN width" {
        let path = world
            .file_store_path
            .as_ref()
            .expect("file store path must exist");
        let err = FileWindowStateStore::new(path)
            .save(&WindowState::default().with_size(f32::NAN, 600.0))
            .expect_err("NaN width must fail");
        world.last_window_err = Some(err);
        return;
    }

    if let Some(variant) = text
        .strip_prefix("the last window operation fails with error variant \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let err = world
            .last_window_err
            .as_ref()
            .expect("expected last_window_err");
        assert_eq!(window_error_variant(err), variant);
        return;
    }

    if let Some(rest) = text.strip_prefix("reloading the file window state store returns size ") {
        let expected = parse_save_state_clause(rest);
        let path = world
            .file_store_path
            .as_ref()
            .expect("file store path must exist");
        let loaded = FileWindowStateStore::new(path)
            .load()
            .expect("load file state")
            .expect("saved file state must exist");
        assert_eq!(loaded, expected);
        return;
    }

    if let Some(expected_name) = text
        .strip_prefix("the store directory contains only the file \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let path = world
            .file_store_path
            .as_ref()
            .expect("file store path must exist");
        let parent = path.parent().expect("store parent dir");
        let entries: Vec<String> = fs::read_dir(parent)
            .expect("read store parent dir")
            .map(|e| {
                e.expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        assert_eq!(entries, vec![expected_name.to_string()]);
        return;
    }

    if let Some(app_id) = text
        .strip_prefix("a web window state store for app id \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        world.web_store = Some(WebWindowStateStore::new(app_id).expect("valid web app id"));
        return;
    }

    if let Some(expected_key) = text
        .strip_prefix("the web store key equals \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let store = world.web_store.as_ref().expect("web store must exist");
        assert_eq!(store.storage_key(), expected_key);
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "a window plugin backed by the web store boots on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let store = world
            .web_store
            .as_ref()
            .expect("web store must exist")
            .clone();
        let plugin = WindowPlugin::new(store);
        world.tracker = Some(plugin.tracker());
        let mut host = AppLifecycle::with_target_and_capacity(
            "WebStudio",
            "dev.draki.web-studio",
            parse_engine(engine),
            parse_target(target),
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin)
            .expect("register web window plugin");
        host.boot().expect("boot web window plugin");
        world.host = Some(host);
        world.rx = Some(rx);
        return;
    }

    if let Some(size_str) = text.strip_prefix("the tracker snapshot has size ") {
        let (w, h) = parse_size(size_str);
        let snap = world
            .tracker
            .as_ref()
            .expect("tracker must exist")
            .snapshot();
        assert_eq!((snap.width, snap.height), (w, h));
        return;
    }

    if let Some(size_str) = text.strip_prefix("the live tracker updates size to ") {
        let (w, h) = parse_size(size_str);
        world
            .tracker
            .as_ref()
            .expect("tracker must exist")
            .update(|s| {
                s.width = w;
                s.height = h;
            })
            .expect("update live tracker size");
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "a window plugin backed by the file store boots on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let path = world
            .file_store_path
            .as_ref()
            .expect("file store path must exist");
        let plugin = WindowPlugin::with_file(path);
        world.tracker = Some(plugin.tracker());
        let mut host = AppLifecycle::with_target_and_capacity(
            "FileWindowHost",
            "dev.draki.file.window",
            parse_engine(engine),
            parse_target(target),
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin)
            .expect("register file window plugin");
        host.boot().expect("boot file window plugin");
        world.host = Some(host);
        world.rx = Some(rx);
        return;
    }

    if text == "the host is dropped without calling shutdown" {
        let host = world.host.take().expect("host must exist");
        drop(host);
        return;
    }

    if text == "the host shuts down" {
        world.host.as_mut().expect("host must exist").shutdown();
        return;
    }

    if let Some(size_str) = text.strip_prefix("reloading the web store returns size ") {
        let (w, h) = parse_size(size_str);
        let loaded = world
            .web_store
            .as_ref()
            .expect("web store must exist")
            .load()
            .expect("load web store")
            .expect("web store must contain saved state");
        assert_eq!((loaded.width, loaded.height), (w, h));
        return;
    }

    if let Some(title) = text
        .strip_prefix("applying web window title \"")
        .and_then(|s| s.strip_suffix("\" succeeds"))
    {
        apply_web_window_title(title).expect("apply web window title succeeds");
        return;
    }

    if text == "a headless host with command capacity 16 and a WindowController" {
        let host = AppLifecycle::with_target_and_capacity(
            "ControllerHost",
            "dev.draki.ctrl",
            EngineKind::Iced,
            TargetPlatform::Linux,
            16,
        );
        world.rx = Some(host.command_receiver());
        world.controller = Some(WindowController::new(host.handle()));
        world.host = Some(host);
        return;
    }

    if text == "I dispatch the following WindowController commands:" {
        let ctrl = world
            .controller
            .as_ref()
            .expect("WindowController must exist");
        for row in step.table_maps() {
            match row["action"].as_str() {
                "set_title" => ctrl.set_title(&row["arg"]).expect("set_title"),
                "set_size" => {
                    let (w, h) = parse_size(&row["arg"]);
                    ctrl.set_size(w, h).expect("set_size");
                }
                "set_position" => {
                    let (x, y) = parse_pos(&row["arg"]);
                    ctrl.set_position(x, y).expect("set_position");
                }
                "minimize" => ctrl.minimize().expect("minimize"),
                "unminimize" => ctrl.unminimize().expect("unminimize"),
                "maximize" => ctrl.maximize().expect("maximize"),
                "unmaximize" => ctrl.unmaximize().expect("unmaximize"),
                "focus" => ctrl.focus().expect("focus"),
                "hide_to_tray" => ctrl.hide_to_tray().expect("hide_to_tray"),
                "restore_from_tray" => ctrl.restore_from_tray().expect("restore_from_tray"),
                other => panic!("unknown WindowController action `{other}`"),
            }
        }
        return;
    }

    if text == "I invoke WindowController set_size with 0.0 and 500.0" {
        let ctrl = world
            .controller
            .as_ref()
            .expect("WindowController must exist");
        let err = ctrl.set_size(0.0, 500.0).expect_err("zero width must fail");
        world.last_window_err = Some(err);
        return;
    }

    if text == "I invoke WindowController set_position with NaN and 10.0" {
        let ctrl = world
            .controller
            .as_ref()
            .expect("WindowController must exist");
        let err = ctrl
            .set_position(f32::NAN, 10.0)
            .expect_err("NaN x must fail");
        world.last_window_err = Some(err);
        return;
    }

    if let Some(size_str) = text.strip_prefix("a live WindowStateTracker initialized with size ") {
        let (w, h) = parse_size(size_str);
        let store = InMemoryWindowStateStore::new(None).expect("empty store");
        let plugin = WindowPlugin::new(store)
            .with_default_state(WindowState::default().with_size(w, h))
            .expect("valid default state");
        world.tracker = Some(plugin.tracker());
        return;
    }

    if text == "I update the tracker with invalid geometry cases:" {
        let tracker = world.tracker.as_ref().expect("tracker must exist");
        for row in step.table_maps() {
            let err = match row["case"].as_str() {
                "zero_width" => tracker.update(|s| s.width = 0.0),
                "negative_height" => tracker.update(|s| s.height = -20.0),
                "nan_width" => tracker.update(|s| s.width = f32::NAN),
                "inf_position" => tracker.update(|s| {
                    s.x = Some(f32::INFINITY);
                    s.y = Some(10.0);
                }),
                "incomplete_x_only" => tracker.update(|s| {
                    s.x = Some(10.0);
                    s.y = None;
                }),
                "incomplete_y_only" => tracker.update(|s| {
                    s.x = None;
                    s.y = Some(10.0);
                }),
                other => panic!("unknown invalid geometry case `{other}`"),
            }
            .expect_err("invalid geometry must be rejected");
            assert_eq!(window_error_variant(&err), row["expected_error"].as_str());
        }
        world.invalid_tracker_verified = true;
        return;
    }

    if let Some(size_str) =
        text.strip_prefix("every invalid tracker update is rejected and snapshot stays ")
    {
        assert!(world.invalid_tracker_verified);
        let (w, h) = parse_size(size_str);
        let snap = world
            .tracker
            .as_ref()
            .expect("tracker must exist")
            .snapshot();
        assert_eq!((snap.width, snap.height), (w, h));
        return;
    }

    if text == "I validate unsafe application ids for file and web stores:" {
        for raw_case in step.table_column("app_id") {
            let candidate = match raw_case.as_str() {
                "empty" => "",
                "spaces" => "   ",
                "dotdot" => "..",
                "traversal" => "../escape",
                "slash" => "a/b",
                "backslash" => "a\\b",
                "colon" => "app:bad",
                "pipe_char" => "a|b",
                "nul_char" => "bad\0id",
                other => panic!("unknown unsafe app_id token `{other}`"),
            };
            let file_err = FileWindowStateStore::for_app(candidate)
                .expect_err("file store must reject unsafe app_id");
            assert_eq!(window_error_variant(&file_err), "InvalidAppId");

            let web_err = WebWindowStateStore::new(candidate)
                .expect_err("web store must reject unsafe app_id");
            assert_eq!(window_error_variant(&web_err), "InvalidAppId");
        }
        world.unsafe_app_ids_verified = true;
        return;
    }

    if text == "every unsafe application id is rejected with \"InvalidAppId\"" {
        assert!(world.unsafe_app_ids_verified);
        return;
    }

    if let Some(rest) = text.strip_prefix("a window plugin with strict vibrancy \"") {
        let (strict_str, tail) = rest
            .split_once("\" boots on engine \"")
            .expect("strict vibrancy clause");
        let (engine, target) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" and target \""))
            .expect("engine and target");
        let strict = strict_str.parse::<bool>().expect("bool strict");
        let store = world
            .in_memory_store
            .take()
            .expect("in-memory store must be seeded");
        let plugin = WindowPlugin::new(store).with_strict_vibrancy(strict);
        let mut host = AppLifecycle::with_target_and_capacity(
            "VibrancyHost",
            "dev.draki.vibrancy",
            parse_engine(engine),
            parse_target(target),
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin)
            .expect("register window plugin");
        host.boot().expect("boot window plugin");
        // Drain boot geometry commands so on_window_ready events are isolated.
        let _ = rx.try_iter().count();
        world.host = Some(host);
        world.rx = Some(rx);
        return;
    }

    if let Some(win_id) = text
        .strip_prefix("the host notifies headless window \"")
        .and_then(|s| s.strip_suffix("\" is ready"))
    {
        let host = world.host.as_mut().expect("host must exist");
        world.last_ready_result = Some(host.notify_window_ready(&WindowHandleRef::headless(win_id)));
        return;
    }

    if let Some(rest) = text.strip_prefix("window ready succeeds and emits plugin event \"") {
        let (plugin_name, tail) = rest.split_once("\" / \"").expect("plugin / kind");
        let (kind, needle) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" containing \""))
            .expect("kind containing needle");
        world
            .last_ready_result
            .take()
            .expect("ready result must exist")
            .expect("window ready should succeed");
        let rx = world.rx.as_ref().expect("rx must exist");
        let cmd = rx.try_recv().expect("expected vibrancy diagnostic event");
        match cmd {
            AppCommand::Plugin(ev) => {
                assert_eq!(ev.plugin, plugin_name);
                assert_eq!(ev.kind, kind);
                assert!(
                    ev.payload.contains(needle),
                    "expected `{needle}` in `{}`",
                    ev.payload
                );
            }
            other => panic!("expected plugin event, got {other:?}"),
        }
        return;
    }

    if let Some((err_variant, needle)) = parse_quoted_two(
        text,
        "window ready fails with plugin error \"",
        "\" containing \"",
        "\"",
    ) {
        let err = world
            .last_ready_result
            .take()
            .expect("ready result must exist")
            .expect_err("window ready should fail");
        match (err_variant, &err) {
            ("OperationFailed", PluginError::OperationFailed { plugin, message }) => {
                assert_eq!(*plugin, "window");
                assert!(message.contains(needle), "unexpected message: {message}");
            }
            _ => panic!("expected {err_variant}, got {err:?}"),
        }
        return;
    }

    if text == "window ready succeeds and emits no plugin events" {
        world
            .last_ready_result
            .take()
            .expect("ready result must exist")
            .expect("window ready should succeed");
        let rx = world.rx.as_ref().expect("rx must exist");
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
        return;
    }

    if text == "a counting window state store" {
        world.counting_store = Some(Arc::new(CountingStore::new()));
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "a window plugin backed by the counting store boots on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let store = Arc::clone(
            world
                .counting_store
                .as_ref()
                .expect("counting store must exist"),
        );
        let plugin = WindowPlugin::new(store);
        world.tracker = Some(plugin.tracker());
        let mut host = AppLifecycle::with_target_and_capacity(
            "CountingHost",
            "dev.draki.counting",
            parse_engine(engine),
            parse_target(target),
            16,
        );
        host.register_plugin(plugin)
            .expect("register window plugin");
        host.boot().expect("boot counting window plugin");
        world.host = Some(host);
        return;
    }

    if text == "the host shuts down explicitly and is dropped" {
        let mut host = world.host.take().expect("host must exist");
        host.shutdown();
        drop(host);
        return;
    }

    if let Some(rest) = text.strip_prefix("the counting store recorded exactly 1 save with size ") {
        let (w, h) = parse_size(rest);
        let store = world
            .counting_store
            .as_ref()
            .expect("counting store must exist");
        assert_eq!(store.save_count(), 1);
        let saved = store.last_saved().expect("saved state must exist");
        assert_eq!((saved.width, saved.height), (w, h));
        return;
    }

    if let Some(content) = text
        .strip_prefix("a temporary file window state store containing corrupt JSON \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("window-state.json");
        fs::write(&path, content).expect("seed corrupt file");
        world.file_store_path = Some(path);
        world.temp_dir = Some(dir);
        return;
    }

    if text == "a window plugin backed by the corrupt file attempts to boot and is dropped" {
        let path = world
            .file_store_path
            .as_ref()
            .expect("corrupt file path must exist");
        let mut host = AppLifecycle::with_target_and_capacity(
            "CorruptHost",
            "dev.draki.corrupt",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        host.register_plugin(WindowPlugin::with_file(path))
            .expect("register window plugin");
        let err = host.boot().expect_err("corrupt file must fail boot");
        world.last_plugin_err = Some(err);
        drop(host);
        return;
    }

    if text == "boot fails with plugin error \"InitFailed\"" {
        let err = world
            .last_plugin_err
            .as_ref()
            .expect("expected boot error");
        assert!(matches!(err, PluginError::InitFailed { plugin: "window", .. }));
        return;
    }

    if let Some(expected) = text
        .strip_prefix("the corrupt file still contains \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let path = world
            .file_store_path
            .as_ref()
            .expect("corrupt file path must exist");
        assert_eq!(fs::read_to_string(path).expect("read file"), expected);
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "I register WindowPlugin on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let mut host = AppLifecycle::with_target_and_capacity(
            "EngineCheck",
            "dev.draki.engine",
            parse_engine(engine),
            parse_target(target),
            8,
        );
        let store = InMemoryWindowStateStore::new(None).expect("empty store");
        world.last_register_result =
            Some(host.register_plugin(WindowPlugin::new(store)).map(|_| ()));
        return;
    }

    if text
        == "window plugin registration succeeds with GUI_ENGINES and file-backed WindowPlugin rejects Web and Wasm"
    {
        let res = world
            .last_register_result
            .take()
            .expect("register result must exist");
        res.expect("registration should succeed");

        let probe = WindowPlugin::new(InMemoryWindowStateStore::new(None).expect("empty store"));
        assert_eq!(probe.supported_targets(), ALL_TARGETS);
        assert_eq!(probe.supported_engines(), GUI_ENGINES);

        let dir = TempDir::new().expect("temp dir");
        let file_probe = WindowPlugin::with_file(dir.path().join("window-state.json"));
        assert_eq!(file_probe.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(file_probe.supported_engines(), NATIVE_GUI_ENGINES);

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WasmRejectFileWindow",
            "dev.draki.wasmrejectfilewindow",
            EngineKind::Web,
            TargetPlatform::Wasm,
            4,
        );
        assert!(matches!(
            wasm_host.register_plugin(file_probe),
            Err(PluginError::UnsupportedPlatform {
                plugin: "window",
                target: TargetPlatform::Wasm,
            })
        ));

        let mut web_linux_host = AppLifecycle::with_target_and_capacity(
            "WebLinuxRejectFileWindow",
            "dev.draki.weblinuxrejectfilewindow",
            EngineKind::Web,
            TargetPlatform::Linux,
            4,
        );
        assert!(matches!(
            web_linux_host.register_plugin(WindowPlugin::with_file(
                dir.path().join("window-state-linux.json")
            )),
            Err(PluginError::UnsupportedEngine {
                plugin: "window",
                engine: EngineKind::Web,
            })
        ));
        return;
    }

    panic!("unrecognized BDD step at line {}: {}", step.line, step.text);
}

#[test]
fn bdd_plugin_window_feature() {
    let path = resolve_workspace_file(env!("CARGO_MANIFEST_DIR"), "tests/bdd/specs/plugin_window.feature");
    let feature = parse_feature_file(&path);
    let executed = run_feature::<WindowWorld>(&feature, execute_step);
    assert_eq!(executed, 12);
}
