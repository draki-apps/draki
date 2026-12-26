//! Executable BDD runner for `tests/bdd/specs/plugin_tray.feature`.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_tray::{
    ChannelTrayEventSource, CreatedTray, PLUGIN_NAME, TrayBackend, TrayConfig, TrayError,
    TrayEvent, TrayEventListener, TrayEventSource, TrayIconData, TrayInstance, TrayMenuItem,
    TrayPlugin,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, DESKTOP_TARGETS, DrakiPlugin, EngineKind,
    NATIVE_GUI_ENGINES, PluginError, TargetPlatform,
};

struct MockTrayInstance {
    dropped: Arc<AtomicBool>,
    teardown_log: Arc<Mutex<Vec<&'static str>>>,
}

impl Drop for MockTrayInstance {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
        self.teardown_log
            .lock()
            .expect("teardown log mutex poisoned")
            .push("instance_dropped");
    }
}

impl TrayInstance for MockTrayInstance {}

struct TrackingTrayEventSource {
    inner: ChannelTrayEventSource,
    teardown_log: Arc<Mutex<Vec<&'static str>>>,
}

impl Drop for TrackingTrayEventSource {
    fn drop(&mut self) {
        self.teardown_log
            .lock()
            .expect("teardown log mutex poisoned")
            .push("pump_stopped");
    }
}

impl TrayEventSource for TrackingTrayEventSource {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<TrayEvent> {
        self.inner.wait_event(stop_rx)
    }
}

struct MockTrayBackend {
    rx: Mutex<Option<flume::Receiver<TrayEvent>>>,
    dropped: Arc<AtomicBool>,
    teardown_log: Arc<Mutex<Vec<&'static str>>>,
    fail_create: Option<String>,
}

impl MockTrayBackend {
    fn new(
        rx: flume::Receiver<TrayEvent>,
        dropped: Arc<AtomicBool>,
        teardown_log: Arc<Mutex<Vec<&'static str>>>,
    ) -> Self {
        Self {
            rx: Mutex::new(Some(rx)),
            dropped,
            teardown_log,
            fail_create: None,
        }
    }
}

impl TrayBackend for MockTrayBackend {
    fn create(&self, config: &TrayConfig) -> Result<CreatedTray, TrayError> {
        if let Some(msg) = &self.fail_create {
            return Err(TrayError::BackendInitFailed(msg.clone()));
        }
        config.validate()?;
        let rx = {
            let mut guard = self.rx.lock().expect("mock tray rx mutex poisoned");
            guard
                .take()
                .ok_or_else(|| TrayError::BackendInitFailed("already created".to_string()))?
        };
        Ok(CreatedTray {
            instance: Box::new(MockTrayInstance {
                dropped: Arc::clone(&self.dropped),
                teardown_log: Arc::clone(&self.teardown_log),
            }),
            event_source: Box::new(TrackingTrayEventSource {
                inner: ChannelTrayEventSource::new(rx),
                teardown_log: Arc::clone(&self.teardown_log),
            }),
        })
    }
}

struct RecordingTrayListener {
    events: Arc<Mutex<Vec<TrayEvent>>>,
    notify_tx: flume::Sender<()>,
}

impl TrayEventListener for RecordingTrayListener {
    fn on_tray_event(&self, event: &TrayEvent) {
        {
            let mut guard = self.events.lock().expect("recording events mutex poisoned");
            guard.push(event.clone());
        }
        let _ = self.notify_tx.send(());
    }
}

fn parse_engine(raw: &str) -> EngineKind {
    match raw {
        "Iced" => EngineKind::Iced,
        "Gpui" => EngineKind::Gpui,
        "Web" => EngineKind::Web,
        "Tui" => EngineKind::Tui,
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

#[derive(Default)]
struct TrayWorld {
    plugin: Option<TrayPlugin>,
    event_tx: Option<flume::Sender<TrayEvent>>,
    seen_rx: Option<flume::Receiver<()>>,
    recorded_events: Arc<Mutex<Vec<TrayEvent>>>,
    sent_events: Vec<TrayEvent>,
    dropped: Arc<AtomicBool>,
    teardown_log: Arc<Mutex<Vec<&'static str>>>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    last_boot_err: Option<PluginError>,
}

impl TrayWorld {
    fn exec_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        match text {
            "TrayConfig rejects blank tray IDs with EmptyTrayId" => {
                assert!(matches!(
                    TrayConfig::new("   ").validate(),
                    Err(TrayError::EmptyTrayId)
                ));
                return;
            }
            "TrayConfig rejects blank menu item IDs with EmptyMenuItemId" => {
                let cfg = TrayConfig::new("draki-tray").with_menu(vec![TrayMenuItem::Action {
                    id: "  ".to_string(),
                    label: "Broken".to_string(),
                    enabled: true,
                }]);
                assert!(matches!(cfg.validate(), Err(TrayError::EmptyMenuItemId)));
                let (_, rx) = flume::bounded(1);
                let backend = MockTrayBackend::new(rx, Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Vec::new())));
                let err = TrayPlugin::with_backend(cfg, Box::new(backend))
                    .err()
                    .expect("with_backend must validate config");
                assert!(matches!(err, TrayError::EmptyMenuItemId));
                return;
            }
            "TrayConfig rejects empty submenu labels with EmptySubmenuLabel" => {
                let cfg = TrayConfig::new("draki-tray").with_menu(vec![TrayMenuItem::Submenu {
                    label: "   ".to_string(),
                    items: Vec::new(),
                }]);
                assert!(matches!(cfg.validate(), Err(TrayError::EmptySubmenuLabel)));
                return;
            }
            "TrayIconData rejects invalid and overflowing icon dimensions:" => {
                for row in step.table_maps() {
                    let width: u32 = row["width"].parse().unwrap();
                    let height: u32 = row["height"].parse().unwrap();
                    let byte_len: usize = row["byte_len"].parse().unwrap();
                    let err = TrayIconData::from_rgba(vec![0; byte_len], width, height)
                        .expect_err("invalid icon dimensions must fail");
                    match row["expected_error"].as_str() {
                        "InvalidIconDimensions" => {
                            assert!(matches!(err, TrayError::InvalidIconDimensions { .. }));
                        }
                        "IconDimensionsOverflow" => {
                            assert!(matches!(err, TrayError::IconDimensionsOverflow { .. }));
                        }
                        other => panic!("unexpected expected_error `{other}`"),
                    }
                }
                return;
            }
            "the tray emits events:" => {
                let tx = self.event_tx.as_ref().expect("event_tx");
                self.sent_events.clear();
                for row in step.table_maps() {
                    let ev = match row["kind"].as_str() {
                        "left_click" => TrayEvent::LeftClick,
                        "right_click" => TrayEvent::RightClick,
                        "double_click" => TrayEvent::DoubleClick,
                        "menu_item_clicked" => TrayEvent::MenuItemClicked {
                            id: row["menu_id"].clone(),
                        },
                        other => panic!("unknown tray event kind `{other}`"),
                    };
                    tx.send(ev.clone()).expect("send tray event");
                    self.sent_events.push(ev);
                }
                return;
            }
            "both TrayEventListener and AppHandle receive all 4 tray events in order" => {
                assert_eq!(self.sent_events.len(), 4);
                let seen_rx = self.seen_rx.as_ref().expect("seen_rx");
                let cmd_rx = self.cmd_rx.as_ref().expect("cmd_rx");
                for expected in &self.sent_events {
                    seen_rx
                        .recv_timeout(Duration::from_secs(5))
                        .expect("listener must receive tray event");
                    match cmd_rx
                        .recv_timeout(Duration::from_secs(5))
                        .expect("AppHandle must receive tray event")
                    {
                        AppCommand::Plugin(pe) => {
                            assert_eq!(pe.plugin, PLUGIN_NAME);
                            assert_eq!(pe.kind, expected.event_kind());
                            let decoded: TrayEvent =
                                serde_json::from_str(&pe.payload).expect("valid TrayEvent JSON");
                            assert_eq!(decoded, *expected);
                        }
                        other => panic!("expected AppCommand::Plugin, got {other:?}"),
                    }
                }
                assert_eq!(
                    *self
                        .recorded_events
                        .lock()
                        .expect("recorded events mutex poisoned"),
                    self.sent_events
                );
                assert!(!self.dropped.load(Ordering::SeqCst));
                return;
            }
            "the tray lifecycle is dropped" => {
                self.host.take();
                return;
            }
            "teardown stops the event pump strictly before dropping TrayInstance" => {
                assert!(
                    self.dropped.load(Ordering::SeqCst),
                    "TrayInstance must have been dropped"
                );
                assert_eq!(
                    *self
                        .teardown_log
                        .lock()
                        .expect("teardown log mutex poisoned"),
                    vec!["pump_stopped", "instance_dropped"]
                );
                return;
            }
            "TrayPlugin is booted directly and dropped without explicit shutdown" => {
                let mut direct_plugin = self.plugin.take().expect("tray plugin");
                let mut lifecycle = AppLifecycle::with_target_and_capacity(
                    "DirectTray",
                    "dev.draki.directtray",
                    EngineKind::Iced,
                    TargetPlatform::Macos,
                    8,
                );
                let booted_ctx = Arc::new(Mutex::new(None));
                let slot = Arc::clone(&booted_ctx);
                lifecycle.on_boot(move |ctx| {
                    *slot.lock().expect("ctx mutex poisoned") = Some(ctx.clone());
                    Ok(())
                });
                lifecycle.boot().unwrap();
                let ctx = booted_ctx.lock().expect("ctx mutex poisoned").take().unwrap();
                direct_plugin.on_boot(&ctx).expect("direct tray boot");
                drop(direct_plugin);
                return;
            }
            "TrayPlugin accepts native desktop GUI engines \"Iced\" and \"Gpui\"" => {
                for engine in [EngineKind::Iced, EngineKind::Gpui] {
                    let (_, rx) = flume::bounded(1);
                    let backend = MockTrayBackend::new(
                        rx,
                        Arc::new(AtomicBool::new(false)),
                        Arc::new(Mutex::new(Vec::new())),
                    );
                    let plugin =
                        TrayPlugin::with_backend(TrayConfig::new("ok"), Box::new(backend)).unwrap();
                    assert_eq!(plugin.supported_targets(), DESKTOP_TARGETS);
                    assert_eq!(plugin.supported_engines(), NATIVE_GUI_ENGINES);
                    let mut host = AppLifecycle::with_target_and_capacity(
                        "DesktopTray",
                        "dev.draki.desktoptray",
                        engine,
                        TargetPlatform::Linux,
                        8,
                    );
                    host.register_plugin(plugin)
                        .expect("native GUI engine must accept TrayPlugin");
                }
                return;
            }
            "TrayPlugin rejects target \"Wasm\" with UnsupportedPlatform" => {
                let (_, rx) = flume::bounded(1);
                let backend = MockTrayBackend::new(
                    rx,
                    Arc::new(AtomicBool::new(false)),
                    Arc::new(Mutex::new(Vec::new())),
                );
                let plugin =
                    TrayPlugin::with_backend(TrayConfig::new("wasm"), Box::new(backend)).unwrap();
                let mut host = AppLifecycle::with_target_and_capacity(
                    "WasmTray",
                    "dev.draki.wasmtray",
                    EngineKind::Gpui,
                    TargetPlatform::Wasm,
                    8,
                );
                assert!(matches!(
                    host.register_plugin(plugin),
                    Err(PluginError::UnsupportedPlatform {
                        plugin: PLUGIN_NAME,
                        target: TargetPlatform::Wasm,
                    })
                ));
                return;
            }
            _ => {}
        }

        if let Some(rest) = text.strip_prefix(
            "TrayConfig rejects duplicate menu item IDs across nested submenus with DuplicateMenuItemId \"",
        ) && let Some(dup_id) = rest.strip_suffix('"')
        {
            let cfg = TrayConfig::new("draki-tray").with_menu(vec![
                TrayMenuItem::Action {
                    id: dup_id.to_string(),
                    label: "Top".to_string(),
                    enabled: true,
                },
                TrayMenuItem::Submenu {
                    label: "File".to_string(),
                    items: vec![TrayMenuItem::Action {
                        id: dup_id.to_string(),
                        label: "Nested".to_string(),
                        enabled: true,
                    }],
                },
            ]);
            assert!(matches!(
                cfg.validate(),
                Err(TrayError::DuplicateMenuItemId { ref id }) if id == dup_id
            ));
            return;
        }

        if let Some(rest) = text.strip_prefix("a valid nested TrayConfig collects menu item IDs \"")
            && let Some(ids_raw) = rest.strip_suffix('"')
        {
            let cfg = TrayConfig::new("draki-tray")
                .with_tooltip("Draki")
                .with_icon(TrayIconData::from_rgba(vec![255; 16], 2, 2).unwrap())
                .with_menu(vec![
                    TrayMenuItem::Action {
                        id: "open".to_string(),
                        label: "Open".to_string(),
                        enabled: true,
                    },
                    TrayMenuItem::Separator,
                    TrayMenuItem::Submenu {
                        label: "Tools".to_string(),
                        items: vec![TrayMenuItem::Action {
                            id: "capture".to_string(),
                            label: "Capture".to_string(),
                            enabled: true,
                        }],
                    },
                ]);
            cfg.validate().expect("valid nested config must pass");
            let expected: HashSet<String> = ids_raw.split(',').map(str::to_string).collect();
            assert_eq!(cfg.collect_menu_item_ids(), expected);
            return;
        }

        if let Some(rest) =
            text.strip_prefix("a mock tray backend with ChannelTrayEventSource and valid config \"")
            && let Some(tray_id) = rest.strip_suffix('"')
        {
            let (event_tx, event_rx) = flume::bounded(16);
            let (seen_tx, seen_rx) = flume::bounded(16);
            self.dropped = Arc::new(AtomicBool::new(false));
            self.teardown_log = Arc::new(Mutex::new(Vec::new()));
            self.recorded_events = Arc::new(Mutex::new(Vec::new()));

            let backend = MockTrayBackend::new(
                event_rx,
                Arc::clone(&self.dropped),
                Arc::clone(&self.teardown_log),
            );
            let cfg = TrayConfig::new(tray_id)
                .with_tooltip("Draki")
                .with_icon(TrayIconData::from_rgba(vec![0; 4], 1, 1).unwrap())
                .with_menu(vec![TrayMenuItem::Action {
                    id: "show".to_string(),
                    label: "Show Window".to_string(),
                    enabled: true,
                }]);
            let plugin = TrayPlugin::with_backend(cfg, Box::new(backend))
                .expect("valid tray config")
                .with_listener(Arc::new(RecordingTrayListener {
                    events: Arc::clone(&self.recorded_events),
                    notify_tx: seen_tx,
                }));

            self.plugin = Some(plugin);
            self.event_tx = Some(event_tx);
            self.seen_rx = Some(seen_rx);
            return;
        }

        if let Some(rest) = text.strip_prefix("a failing mock tray backend with message \"")
            && let Some(msg) = rest.strip_suffix('"')
        {
            let (_, event_rx) = flume::bounded(1);
            let mut backend = MockTrayBackend::new(
                event_rx,
                Arc::clone(&self.dropped),
                Arc::clone(&self.teardown_log),
            );
            backend.fail_create = Some(msg.to_string());
            self.plugin =
                Some(TrayPlugin::with_backend(TrayConfig::new("fail-tray"), Box::new(backend)).unwrap());
            return;
        }

        if text.starts_with("the tray lifecycle boots on engine \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let engine = parse_engine(quoted[1]);
            let target = parse_target(quoted[3]);
            let mut host =
                AppLifecycle::with_target_and_capacity("TrayBdd", "dev.draki.tray.bdd", engine, target, 16);
            let rx = host.command_receiver();
            host.register_plugin(self.plugin.take().expect("tray plugin"))
                .expect("register TrayPlugin");
            host.boot().expect("boot TrayPlugin");
            self.host = Some(host);
            self.cmd_rx = Some(rx);
            return;
        }

        if text.starts_with("the tray lifecycle attempts to boot on engine \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let engine = parse_engine(quoted[1]);
            let target = parse_target(quoted[3]);
            let mut host = AppLifecycle::with_target_and_capacity(
                "TrayFailBdd",
                "dev.draki.tray.fail",
                engine,
                target,
                8,
            );
            host.register_plugin(self.plugin.take().expect("tray plugin"))
                .expect("register TrayPlugin");
            self.last_boot_err = host.boot().err();
            return;
        }

        if let Some(rest) = text.strip_prefix("boot fails with InitFailed containing \"")
            && let Some(needle) = rest.strip_suffix('"')
        {
            let err = self.last_boot_err.as_ref().expect("expected boot error");
            assert!(matches!(
                err,
                PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message,
                } if message.contains(needle)
            ));
            return;
        }

        if let Some(rest) = text.strip_prefix("TrayPlugin rejects engine \"")
            && let Some(engine_str) = rest.strip_suffix("\" with UnsupportedEngine")
        {
            let engine = parse_engine(engine_str);
            let (_, rx) = flume::bounded(1);
            let backend = MockTrayBackend::new(
                rx,
                Arc::new(AtomicBool::new(false)),
                Arc::new(Mutex::new(Vec::new())),
            );
            let plugin =
                TrayPlugin::with_backend(TrayConfig::new("reject"), Box::new(backend)).unwrap();
            let mut host = AppLifecycle::with_target_and_capacity(
                "RejectEngine",
                "dev.draki.rejectengine",
                engine,
                TargetPlatform::Linux,
                8,
            );
            let err = host
                .register_plugin(plugin)
                .err()
                .expect("unsupported engine must fail registration");
            assert!(matches!(
                err,
                PluginError::UnsupportedEngine {
                    plugin: PLUGIN_NAME,
                    engine: actual,
                } if actual == engine
            ));
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_plugin_tray_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_tray.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<TrayWorld>(&feature, |world, step| world.exec_step(step));
    assert_eq!(executed, 5, "expected all 5 tray BDD scenarios to execute");
}
