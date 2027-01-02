//! Executable Gherkin BDD runner for `tests/bdd/features/09_menu_plugin.feature` (`@rust`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_plugin_menu::{
    Accelerator, AcceleratorKey, AcceleratorModifiers, ChannelMenuEventSource, ContextMenuConfig,
    CreatedMenu, InMemoryMenuBackend, MenuBackend, MenuBarConfig, MenuConfig, MenuError, MenuEvent,
    MenuEventListener, MenuEventSource, MenuHandle, MenuItem, MenuPlugin, PLUGIN_NAME,
    PredefinedMenuItem, WebMenuBackend,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, DrakiPlugin, EngineKind,
    PluginEvent, SystemEvent, TargetPlatform, WindowHandleRef,
};

struct RecordingMenuListener {
    events: Arc<Mutex<Vec<MenuEvent>>>,
    notify_tx: Option<flume::Sender<()>>,
}

impl MenuEventListener for RecordingMenuListener {
    fn on_menu_event(&self, event: &MenuEvent) {
        self.events
            .lock()
            .expect("recording menu events mutex poisoned")
            .push(event.clone());
        if let Some(tx) = &self.notify_tx {
            let _ = tx.try_send(());
        }
    }
}

struct OrderingHandle {
    dropped: Arc<AtomicBool>,
    drop_log: Arc<Mutex<Vec<&'static str>>>,
}

impl Drop for OrderingHandle {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
        self.drop_log
            .lock()
            .expect("drop log mutex poisoned")
            .push("handle_dropped");
    }
}

impl MenuHandle for OrderingHandle {
    fn attach_window(&mut self, _window: &WindowHandleRef<'_>) -> Result<(), MenuError> {
        Ok(())
    }
    fn set_enabled(&mut self, _id: &str, _enabled: bool) -> Result<(), MenuError> {
        Ok(())
    }
    fn set_checked(&mut self, _id: &str, _checked: bool) -> Result<(), MenuError> {
        Ok(())
    }
    fn set_label(&mut self, _id: &str, _label: &str) -> Result<(), MenuError> {
        Ok(())
    }
    fn popup_context_menu(
        &mut self,
        _menu_id: &str,
        _position: Option<(f32, f32)>,
    ) -> Result<(), MenuError> {
        Ok(())
    }
    fn trigger_item(&mut self, _id: &str) -> Result<bool, MenuError> {
        Ok(true)
    }
}

struct OrderingEventSource {
    inner: ChannelMenuEventSource,
    drop_log: Arc<Mutex<Vec<&'static str>>>,
}

impl Drop for OrderingEventSource {
    fn drop(&mut self) {
        self.drop_log
            .lock()
            .expect("drop log mutex poisoned")
            .push("pump_stopped");
    }
}

impl MenuEventSource for OrderingEventSource {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<MenuEvent> {
        self.inner.wait_event(stop_rx)
    }
}

struct OrderingBackend {
    rx: Mutex<Option<flume::Receiver<MenuEvent>>>,
    dropped: Arc<AtomicBool>,
    drop_log: Arc<Mutex<Vec<&'static str>>>,
}

impl OrderingBackend {
    fn new(rx: flume::Receiver<MenuEvent>) -> Self {
        Self {
            rx: Mutex::new(Some(rx)),
            dropped: Arc::new(AtomicBool::new(false)),
            drop_log: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl MenuBackend for OrderingBackend {
    fn create(&self, config: &MenuConfig) -> Result<CreatedMenu, MenuError> {
        config.validate()?;
        let rx = self
            .rx
            .lock()
            .expect("ordering backend rx mutex poisoned")
            .take()
            .ok_or_else(|| MenuError::BackendFailed("already created".to_string()))?;
        Ok(CreatedMenu {
            handle: Box::new(OrderingHandle {
                dropped: Arc::clone(&self.dropped),
                drop_log: Arc::clone(&self.drop_log),
            }),
            event_source: Box::new(OrderingEventSource {
                inner: ChannelMenuEventSource::new(rx),
                drop_log: Arc::clone(&self.drop_log),
            }),
        })
    }
}

fn sample_menu_config() -> MenuConfig {
    MenuConfig::new()
        .with_menu_bar(MenuBarConfig::new(vec![MenuItem::Submenu {
            id: "file".to_string(),
            label: "File".to_string(),
            enabled: true,
            items: vec![
                MenuItem::Action {
                    id: "file.save".to_string(),
                    label: "Save".to_string(),
                    accelerator: Some("CmdOrCtrl+S".to_string()),
                    enabled: true,
                },
                MenuItem::Check {
                    id: "view.wrap".to_string(),
                    label: "Word Wrap".to_string(),
                    accelerator: Some("Alt+Z".to_string()),
                    enabled: true,
                    checked: false,
                },
                MenuItem::Separator,
                MenuItem::Predefined(PredefinedMenuItem::Quit),
            ],
        }]))
        .with_context_menu(ContextMenuConfig::new(
            "editor-context",
            vec![MenuItem::Action {
                id: "ctx.format".to_string(),
                label: "Format Document".to_string(),
                accelerator: Some("Ctrl+Shift+P".to_string()),
                enabled: true,
            }],
        ))
}

#[derive(Default)]
struct MenuWorld {
    raw_accelerators: Vec<String>,
    parsed_by_platform: BTreeMap<(&'static str, String), Accelerator>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    in_memory_backend: Option<InMemoryMenuBackend>,
    listener_events: Option<Arc<Mutex<Vec<MenuEvent>>>>,
    listener_notify_rx: Option<flume::Receiver<()>>,
    web_backend: Option<WebMenuBackend>,
    web_callback_events: Option<Arc<Mutex<Vec<MenuEvent>>>>,
    web_accel_result: Option<Option<String>>,
    direct_drop_log: Vec<&'static str>,
    shutdown_drop_log: Vec<&'static str>,
    direct_handle_dropped: bool,
    shutdown_handle_dropped: bool,
}

fn execute_step(world: &mut MenuWorld, step: &Step) {
    match step.text.as_str() {
        r#"menu accelerator definitions "CmdOrCtrl+S", "Ctrl+Shift+P", "Alt+F4", "Meta+K", and "F12""# =>
        {
            world.raw_accelerators = vec![
                "CmdOrCtrl+S".to_string(),
                "Ctrl+Shift+P".to_string(),
                "Alt+F4".to_string(),
                "Meta+K".to_string(),
                "F12".to_string(),
            ];
        }
        "accelerators are parsed for macOS, Linux, and Windows targets" => {
            let platforms = [
                ("macos", TargetPlatform::Macos),
                ("linux", TargetPlatform::Linux),
                ("windows", TargetPlatform::Windows),
            ];
            for (name, platform) in platforms {
                for raw in &world.raw_accelerators {
                    let parsed = Accelerator::parse_for_platform(raw, platform)
                        .unwrap_or_else(|err| panic!("failed to parse `{raw}` on {name}: {err}"));
                    world.parsed_by_platform.insert((name, raw.clone()), parsed);
                }
            }
        }
        r#""CmdOrCtrl+S" resolves to "Meta+S" on macOS and "Ctrl+S" on Linux and Windows"# => {
            let mac = &world.parsed_by_platform[&("macos", "CmdOrCtrl+S".to_string())];
            assert_eq!(
                *mac,
                Accelerator::new(AcceleratorModifiers::META, AcceleratorKey::KeyS)
            );
            assert_eq!(mac.to_string(), "Meta+S");

            for plat in ["linux", "windows"] {
                let non_mac = &world.parsed_by_platform[&(plat, "CmdOrCtrl+S".to_string())];
                assert_eq!(
                    *non_mac,
                    Accelerator::new(AcceleratorModifiers::CONTROL, AcceleratorKey::KeyS)
                );
                assert_eq!(non_mac.to_string(), "Ctrl+S");
            }

            assert_eq!(
                world.parsed_by_platform[&("linux", "Ctrl+Shift+P".to_string())],
                Accelerator::new(
                    AcceleratorModifiers::CONTROL.union(AcceleratorModifiers::SHIFT),
                    AcceleratorKey::KeyP,
                )
            );
            assert_eq!(
                world.parsed_by_platform[&("windows", "Alt+F4".to_string())],
                Accelerator::new(AcceleratorModifiers::ALT, AcceleratorKey::F4)
            );
            assert_eq!(
                world.parsed_by_platform[&("macos", "Meta+K".to_string())],
                Accelerator::new(AcceleratorModifiers::META, AcceleratorKey::KeyK)
            );
            assert_eq!(
                world.parsed_by_platform[&("linux", "F12".to_string())],
                Accelerator::new(AcceleratorModifiers::NONE, AcceleratorKey::F12)
            );
        }
        "malformed inputs with duplicate modifiers, modifier-after-key, empty tokens, or unknown keys are rejected" =>
        {
            assert!(matches!(
                Accelerator::parse_for_platform("   ", TargetPlatform::Macos),
                Err(MenuError::EmptyAccelerator)
            ));
            let invalid = [
                (
                    "Ctrl+Control+S",
                    TargetPlatform::Linux,
                    "duplicate modifier",
                ),
                (
                    "CmdOrCtrl+Cmd+S",
                    TargetPlatform::Macos,
                    "duplicate modifier",
                ),
                (
                    "CmdOrCtrl+Ctrl+S",
                    TargetPlatform::Linux,
                    "duplicate modifier",
                ),
                ("Ctrl+S+Shift", TargetPlatform::Macos, "before the main key"),
                ("Ctrl++S", TargetPlatform::Windows, "empty token"),
                ("+S", TargetPlatform::Linux, "empty token"),
                ("Ctrl+S+", TargetPlatform::Macos, "empty token"),
                (
                    "Ctrl+UnknownKey",
                    TargetPlatform::Linux,
                    "unrecognized modifier or key",
                ),
            ];
            for (raw, platform, reason_needle) in invalid {
                let err = Accelerator::parse_for_platform(raw, platform)
                    .expect_err(&format!("`{raw}` must be rejected"));
                assert!(
                    matches!(
                        err,
                        MenuError::InvalidAccelerator { ref input, ref reason }
                            if input == raw && reason.contains(reason_needle)
                    ),
                    "unexpected error for `{raw}`: {err:?}"
                );
            }
        }
        r#"a booted MenuPlugin using InMemoryMenuBackend with item "file.save" and check item "view.wrap""# =>
        {
            let backend = InMemoryMenuBackend::new();
            let plugin = MenuPlugin::with_backend(sample_menu_config(), Box::new(backend.clone()))
                .expect("valid sample menu config");
            let mut host = AppLifecycle::with_target_and_capacity(
                "MenuBdd",
                "dev.draki.menu.bdd",
                EngineKind::Iced,
                TargetPlatform::Macos,
                32,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(plugin).expect("register menu plugin");
            host.boot().expect("boot menu plugin");
            assert!(backend.is_active());
            world.host = Some(host);
            world.cmd_rx = Some(cmd_rx);
            world.in_memory_backend = Some(backend);
        }
        r#"set_enabled("file.save", false), set_checked("view.wrap", true), and set_label("file.save", "Save Changes") are dispatched via SystemEvent::Plugin"# =>
        {
            let host = world.host.as_mut().expect("host booted");
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_enabled",
                "file.save\nfalse",
            )));
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_checked",
                "view.wrap\ntrue",
            )));
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_label",
                "file.save\nSave Changes",
            )));
        }
        r#""file.save" becomes disabled with label "Save Changes" and ignores subsequent click triggers"# =>
        {
            let backend = world.in_memory_backend.as_ref().expect("backend");
            let state = backend.item_state("file.save").expect("file.save exists");
            assert!(!state.enabled, "file.save must be disabled");
            assert_eq!(state.label, "Save Changes");
            assert!(
                !backend
                    .trigger_item("file.save")
                    .expect("trigger on disabled item must return Ok(false)"),
                "disabled item must ignore click triggers"
            );
        }
        r#""view.wrap" reflects checked state true"# => {
            let backend = world.in_memory_backend.as_ref().expect("backend");
            let state = backend.item_state("view.wrap").expect("view.wrap exists");
            assert_eq!(state.checked, Some(true));
        }
        r#"calling set_checked on a non-checkable action item emits a structured menu "error" plugin event"# =>
        {
            let host = world.host.as_mut().expect("host booted");
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_checked",
                "file.save\ntrue",
            )));
            let cmd_rx = world.cmd_rx.as_ref().expect("cmd_rx");
            match cmd_rx
                .try_recv()
                .expect("expected structured menu error event")
            {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "error");
                    let body: serde_json::Value =
                        serde_json::from_str(&pe.payload).expect("valid error JSON");
                    assert_eq!(body["kind"].as_str(), Some("set_checked"));
                    let msg = body["error"].as_str().expect("error string");
                    assert!(
                        msg.contains("not a check item"),
                        "unexpected error message: {msg}"
                    );
                }
                other => panic!("expected AppCommand::Plugin error, got {other:?}"),
            }
        }
        "a booted MenuPlugin with a registered MenuEventListener on AppLifecycle" => {
            let backend = InMemoryMenuBackend::new();
            let events = Arc::new(Mutex::new(Vec::new()));
            let (notify_tx, notify_rx) = flume::bounded(16);
            let plugin = MenuPlugin::with_backend(sample_menu_config(), Box::new(backend.clone()))
                .expect("valid sample menu config")
                .with_listener(Arc::new(RecordingMenuListener {
                    events: Arc::clone(&events),
                    notify_tx: Some(notify_tx),
                }));
            let mut host = AppLifecycle::with_target_and_capacity(
                "MenuEventsBdd",
                "dev.draki.menu.events",
                EngineKind::Gpui,
                TargetPlatform::Linux,
                32,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(plugin).expect("register menu plugin");
            host.boot().expect("boot menu plugin");

            world.host = Some(host);
            world.cmd_rx = Some(cmd_rx);
            world.in_memory_backend = Some(backend);
            world.listener_events = Some(events);
            world.listener_notify_rx = Some(notify_rx);
        }
        r#"action item "file.save" is triggered, check item "view.wrap" is toggled, and context menu "editor-context" is popped up at (120.5, 240.0)"# =>
        {
            let backend = world.in_memory_backend.as_ref().expect("backend");
            assert!(backend.trigger_item("file.save").expect("trigger save"));
            assert!(backend.trigger_item("view.wrap").expect("toggle wrap"));
            let host = world.host.as_mut().expect("host");
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "popup",
                r#"{"id":"editor-context","x":120.5,"y":240.0}"#,
            )));
        }
        "both the MenuEventListener and AppHandle command receiver receive ItemClicked, CheckToggled, and ContextMenuOpened events in order" =>
        {
            let expected = vec![
                MenuEvent::ItemClicked {
                    id: "file.save".to_string(),
                },
                MenuEvent::CheckToggled {
                    id: "view.wrap".to_string(),
                    checked: true,
                },
                MenuEvent::ContextMenuOpened {
                    id: "editor-context".to_string(),
                    x: Some(120.5),
                    y: Some(240.0),
                },
            ];
            let notify_rx = world.listener_notify_rx.as_ref().expect("notify_rx");
            let cmd_rx = world.cmd_rx.as_ref().expect("cmd_rx");
            for expected_ev in &expected {
                notify_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("listener notification must arrive");
                let cmd = cmd_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("AppHandle command must arrive");
                match cmd {
                    AppCommand::Plugin(pe) => {
                        assert_eq!(pe.plugin, PLUGIN_NAME);
                        assert_eq!(pe.kind, expected_ev.event_kind());
                        let decoded: MenuEvent =
                            serde_json::from_str(&pe.payload).expect("valid MenuEvent JSON");
                        assert_eq!(decoded, *expected_ev);
                    }
                    other => panic!("expected AppCommand::Plugin, got {other:?}"),
                }
            }
            assert_eq!(
                *world
                    .listener_events
                    .as_ref()
                    .expect("listener events")
                    .lock()
                    .expect("listener mutex"),
                expected
            );
            assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
        }
        "a MenuPlugin registered on a Web engine and WASM target platform with WebMenuBackend" => {
            let web_callbacks = Arc::new(Mutex::new(Vec::new()));
            let web_callbacks_ref = Arc::clone(&web_callbacks);
            let web_backend = WebMenuBackend::new().with_on_event(move |ev| {
                web_callbacks_ref
                    .lock()
                    .expect("web callback mutex poisoned")
                    .push(ev.clone());
            });
            let listener_events = Arc::new(Mutex::new(Vec::new()));
            let plugin =
                MenuPlugin::with_backend(sample_menu_config(), Box::new(web_backend.clone()))
                    .expect("valid sample menu config")
                    .with_listener(Arc::new(RecordingMenuListener {
                        events: Arc::clone(&listener_events),
                        notify_tx: None,
                    }));
            assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
            assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

            let mut host = AppLifecycle::with_target_and_capacity(
                "WebMenuBdd",
                "dev.draki.webmenu.bdd",
                EngineKind::Gpui,
                TargetPlatform::Wasm,
                16,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(plugin)
                .expect("MenuPlugin must register on Web + WASM");
            host.boot()
                .expect("Web MenuPlugin boot must succeed inline without pump thread");
            assert!(web_backend.is_active());

            world.host = Some(host);
            world.cmd_rx = Some(cmd_rx);
            world.web_backend = Some(web_backend);
            world.web_callback_events = Some(web_callbacks);
            world.listener_events = Some(listener_events);
        }
        "a keyboard accelerator and plugin command are dispatched on the web menu" => {
            let web_backend = world.web_backend.as_ref().expect("web_backend");
            let accel = Accelerator::parse("CmdOrCtrl+S").expect("parse CmdOrCtrl+S");
            assert_eq!(
                web_backend.match_accelerator(accel),
                Some("file.save".to_string())
            );
            let triggered = web_backend
                .handle_accelerator(accel)
                .expect("handle_accelerator must succeed");
            world.web_accel_result = Some(triggered);

            let host = world.host.as_mut().expect("web host");
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "popup",
                "editor-context\n16.0\n32.5",
            )));
        }
        "the web menu drains events inline without a background thread and matches keyboard shortcuts" =>
        {
            assert_eq!(
                world.web_accel_result,
                Some(Some("file.save".to_string())),
                "CmdOrCtrl+S shortcut must trigger file.save"
            );

            let expected = vec![
                MenuEvent::ItemClicked {
                    id: "file.save".to_string(),
                },
                MenuEvent::ContextMenuOpened {
                    id: "editor-context".to_string(),
                    x: Some(16.0),
                    y: Some(32.5),
                },
            ];

            assert_eq!(
                *world
                    .web_callback_events
                    .as_ref()
                    .expect("web callbacks")
                    .lock()
                    .expect("web callbacks mutex"),
                expected
            );
            // Inline draining must deliver both events synchronously before try_recv returns.
            assert_eq!(
                *world
                    .listener_events
                    .as_ref()
                    .expect("listener events")
                    .lock()
                    .expect("listener mutex"),
                expected
            );
            let cmd_rx = world.cmd_rx.as_ref().expect("cmd_rx");
            let mut host_events = Vec::new();
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    AppCommand::Plugin(pe) => {
                        assert_eq!(pe.plugin, PLUGIN_NAME);
                        host_events.push(
                            serde_json::from_str::<MenuEvent>(&pe.payload)
                                .expect("valid MenuEvent JSON"),
                        );
                    }
                    other => panic!("unexpected AppCommand: {other:?}"),
                }
            }
            assert_eq!(host_events, expected);
        }
        "a booted desktop MenuPlugin is dropped or shut down" => {
            let mut lifecycle = AppLifecycle::with_target_and_capacity(
                "DesktopTeardownBdd",
                "dev.draki.menu.teardown",
                EngineKind::Iced,
                TargetPlatform::Macos,
                8,
            );
            let ctx_slot = Arc::new(Mutex::new(None));
            let ctx_clone = Arc::clone(&ctx_slot);
            lifecycle.on_boot(move |ctx| {
                *ctx_clone.lock().expect("ctx slot mutex") = Some(ctx.clone());
                Ok(())
            });
            lifecycle.boot().expect("boot helper lifecycle");
            let ctx = ctx_slot
                .lock()
                .expect("ctx slot mutex")
                .take()
                .expect("BootContext captured");

            // Case 1: direct Drop
            let (_tx1, rx1) = flume::bounded(1);
            let drop_backend = OrderingBackend::new(rx1);
            let dropped1 = Arc::clone(&drop_backend.dropped);
            let log1 = Arc::clone(&drop_backend.drop_log);
            let mut direct_plugin =
                MenuPlugin::with_backend(sample_menu_config(), Box::new(drop_backend))
                    .expect("valid menu config");
            direct_plugin.on_boot(&ctx).expect("boot direct plugin");
            assert!(!dropped1.load(Ordering::SeqCst));
            drop(direct_plugin);
            world.direct_handle_dropped = dropped1.load(Ordering::SeqCst);
            world.direct_drop_log = log1.lock().expect("log1 mutex").clone();

            // Case 2: explicit on_shutdown
            let (_tx2, rx2) = flume::bounded(1);
            let shutdown_backend = OrderingBackend::new(rx2);
            let dropped2 = Arc::clone(&shutdown_backend.dropped);
            let log2 = Arc::clone(&shutdown_backend.drop_log);
            let mut shutdown_plugin =
                MenuPlugin::with_backend(sample_menu_config(), Box::new(shutdown_backend))
                    .expect("valid menu config");
            shutdown_plugin.on_boot(&ctx).expect("boot shutdown plugin");
            shutdown_plugin.on_shutdown(&ctx);
            world.shutdown_handle_dropped = dropped2.load(Ordering::SeqCst);
            world.shutdown_drop_log = log2.lock().expect("log2 mutex").clone();
        }
        "the bounded background event pump stops completely before the underlying menu handle is released" =>
        {
            assert!(world.direct_handle_dropped);
            assert_eq!(
                world.direct_drop_log,
                vec!["pump_stopped", "handle_dropped"],
                "direct drop must stop pump before dropping menu handle"
            );
            assert!(world.shutdown_handle_dropped);
            assert_eq!(
                world.shutdown_drop_log,
                vec!["pump_stopped", "handle_dropped"],
                "on_shutdown must stop pump before dropping menu handle"
            );
        }
        other => panic!("Unmatched Rust BDD step on line {}: {:?}", step.line, other),
    }
}

#[test]
fn bdd_menu_plugin_rust_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/features/09_menu_plugin.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<MenuWorld>(&feature, "rust", execute_step);
    assert_eq!(
        executed, 4,
        "expected all 4 @rust scenarios in 09_menu_plugin.feature"
    );
}
