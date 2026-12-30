//! Executable BDD runner for `tests/bdd/specs/plugin_global_hotkey.feature`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_global_hotkey::{
    ChannelHotkeyEventSource, GlobalHotkeyPlugin, HotkeyBackend, HotkeyError, HotkeyEvent,
    HotkeyEventSource, HotkeyListener, HotkeyPressState, KeyCode, PLUGIN_NAME, RawHotkeyEvent,
    Shortcut, WebHotkeyBackend,
};
use draki_runtime::{
    ALL_TARGETS, AppCommand, AppLifecycle, BootContext, CommandReceiver, DrakiPlugin, EngineKind,
    GUI_ENGINES, PluginError, TargetPlatform,
};

struct TrackingHotkeyEventSource {
    inner: ChannelHotkeyEventSource,
    teardown_log: Arc<Mutex<Vec<String>>>,
}

impl Drop for TrackingHotkeyEventSource {
    fn drop(&mut self) {
        self.teardown_log
            .lock()
            .expect("teardown log mutex poisoned")
            .push("pump_stopped".to_string());
    }
}

impl HotkeyEventSource for TrackingHotkeyEventSource {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<RawHotkeyEvent> {
        self.inner.wait_event(stop_rx)
    }
}

struct MockHotkeyBackend {
    next_id: AtomicU32,
    fail_on_key: Option<KeyCode>,
    fail_unregister_id: Mutex<Option<u32>>,
    registered_log: Arc<Mutex<Vec<(u32, Shortcut)>>>,
    unregistered_log: Arc<Mutex<Vec<u32>>>,
    teardown_log: Arc<Mutex<Vec<String>>>,
    event_rx: Mutex<Option<flume::Receiver<RawHotkeyEvent>>>,
}

impl MockHotkeyBackend {
    fn new(event_rx: flume::Receiver<RawHotkeyEvent>, fail_on_key: Option<KeyCode>) -> Self {
        Self {
            next_id: AtomicU32::new(100),
            fail_on_key,
            fail_unregister_id: Mutex::new(None),
            registered_log: Arc::new(Mutex::new(Vec::new())),
            unregistered_log: Arc::new(Mutex::new(Vec::new())),
            teardown_log: Arc::new(Mutex::new(Vec::new())),
            event_rx: Mutex::new(Some(event_rx)),
        }
    }
}

impl HotkeyBackend for MockHotkeyBackend {
    fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError> {
        if self.fail_on_key == Some(shortcut.key()) {
            return Err(HotkeyError::RegistrationFailed {
                shortcut: shortcut.to_string(),
                message: "simulated OS conflict".to_string(),
            });
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.registered_log
            .lock()
            .expect("registered log mutex poisoned")
            .push((id, *shortcut));
        Ok(id)
    }

    fn unregister(&self, native_id: u32) -> Result<(), HotkeyError> {
        let should_fail = *self
            .fail_unregister_id
            .lock()
            .expect("fail_unregister_id mutex poisoned")
            == Some(native_id);
        if should_fail {
            return Err(HotkeyError::RegistrationFailed {
                shortcut: native_id.to_string(),
                message: "simulated unregister failure".to_string(),
            });
        }
        self.unregistered_log
            .lock()
            .expect("unregistered log mutex poisoned")
            .push(native_id);
        self.teardown_log
            .lock()
            .expect("teardown log mutex poisoned")
            .push(format!("unregister:{native_id}"));
        Ok(())
    }

    fn event_source(&self) -> Box<dyn HotkeyEventSource> {
        let rx = self
            .event_rx
            .lock()
            .expect("event_rx mutex poisoned")
            .take()
            .unwrap_or_else(|| flume::bounded(1).1);
        Box::new(TrackingHotkeyEventSource {
            inner: ChannelHotkeyEventSource::new(rx),
            teardown_log: Arc::clone(&self.teardown_log),
        })
    }
}

struct RecordingHotkeyListener {
    events: Arc<Mutex<Vec<HotkeyEvent>>>,
    notify_tx: flume::Sender<()>,
}

impl HotkeyListener for RecordingHotkeyListener {
    fn on_hotkey(&self, event: &HotkeyEvent) {
        self.events
            .lock()
            .expect("hotkey events mutex poisoned")
            .push(event.clone());
        let _ = self.notify_tx.send(());
    }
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

fn parse_key(raw: &str) -> KeyCode {
    KeyCode::parse_token(&raw.to_ascii_uppercase())
        .unwrap_or_else(|| panic!("unknown key `{raw}`"))
}

#[derive(Default)]
struct HotkeyWorld {
    mock_backend: Option<Arc<MockHotkeyBackend>>,
    web_backend: Option<Arc<WebHotkeyBackend>>,
    plugin: Option<GlobalHotkeyPlugin>,
    event_tx: Option<flume::Sender<RawHotkeyEvent>>,
    seen_rx: Option<flume::Receiver<()>>,
    recorded_events: Arc<Mutex<Vec<HotkeyEvent>>>,
    staged_order: Vec<(String, Shortcut)>,
    expected_events: Vec<HotkeyEvent>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    direct_ctx: Option<BootContext>,
    last_boot_err: Option<PluginError>,
    last_web_raw: Option<RawHotkeyEvent>,
}

impl HotkeyWorld {
    fn init_mock(&mut self, fail_on_key: Option<KeyCode>) {
        let (event_tx, event_rx) = flume::bounded(16);
        let (seen_tx, seen_rx) = flume::bounded(16);
        let backend = Arc::new(MockHotkeyBackend::new(event_rx, fail_on_key));
        self.recorded_events = Arc::new(Mutex::new(Vec::new()));
        let plugin = GlobalHotkeyPlugin::with_backend(Arc::clone(&backend) as Arc<dyn HotkeyBackend>)
            .with_listener(Arc::new(RecordingHotkeyListener {
                events: Arc::clone(&self.recorded_events),
                notify_tx: seen_tx,
            }));
        self.mock_backend = Some(backend);
        self.web_backend = None;
        self.plugin = Some(plugin);
        self.event_tx = Some(event_tx);
        self.seen_rx = Some(seen_rx);
    }

    fn native_id_for_logical_id(&self, logical_id: &str) -> u32 {
        let idx = self
            .staged_order
            .iter()
            .position(|(id, _)| id == logical_id)
            .unwrap_or_else(|| panic!("unknown logical hotkey id `{logical_id}`"));
        let backend = self.mock_backend.as_ref().expect("mock backend");
        backend
            .registered_log
            .lock()
            .expect("registered log mutex poisoned")[idx]
            .0
    }

    fn exec_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        match text {
            "a GlobalHotkeyPlugin backed by a mock hotkey backend" => {
                self.init_mock(None);
                return;
            }
            "a GlobalHotkeyPlugin backed by WebHotkeyBackend" => {
                let (seen_tx, seen_rx) = flume::bounded(16);
                let backend = Arc::new(WebHotkeyBackend::new());
                self.recorded_events = Arc::new(Mutex::new(Vec::new()));
                let plugin = GlobalHotkeyPlugin::with_backend(
                    Arc::clone(&backend) as Arc<dyn HotkeyBackend>,
                )
                .with_listener(Arc::new(RecordingHotkeyListener {
                    events: Arc::clone(&self.recorded_events),
                    notify_tx: seen_tx,
                }));
                self.web_backend = Some(backend);
                self.mock_backend = None;
                self.plugin = Some(plugin);
                self.seen_rx = Some(seen_rx);
                return;
            }
            "hotkey boot fails with InitFailed" => {
                assert!(matches!(
                    self.last_boot_err,
                    Some(PluginError::InitFailed {
                        plugin: PLUGIN_NAME,
                        ..
                    })
                ));
                return;
            }
            "the mock backend rolled back the 2 registered hotkeys in reverse order" => {
                let backend = self.mock_backend.as_ref().expect("mock backend");
                let reg_ids: Vec<u32> = backend
                    .registered_log
                    .lock()
                    .expect("registered log mutex poisoned")
                    .iter()
                    .map(|(id, _)| *id)
                    .collect();
                assert_eq!(reg_ids.len(), 2);
                assert_eq!(
                    *backend
                        .unregistered_log
                        .lock()
                        .expect("unregistered log mutex poisoned"),
                    vec![reg_ids[1], reg_ids[0]]
                );
                return;
            }
            "raw hotkey events arrive including an unknown native ID:" => {
                let tx = self.event_tx.as_ref().expect("event_tx");
                self.expected_events.clear();
                for row in step.table_maps() {
                    let state = match row["state"].as_str() {
                        "pressed" => HotkeyPressState::Pressed,
                        "released" => HotkeyPressState::Released,
                        other => panic!("unknown press state `{other}`"),
                    };
                    if row["target"] == "unknown" {
                        tx.send(RawHotkeyEvent {
                            native_id: u32::MAX,
                            state,
                        })
                        .unwrap();
                    } else {
                        let id = &row["target"];
                        let native_id = self.native_id_for_logical_id(id);
                        let shortcut = self
                            .staged_order
                            .iter()
                            .find(|(k, _)| k == id)
                            .unwrap()
                            .1;
                        tx.send(RawHotkeyEvent { native_id, state }).unwrap();
                        self.expected_events.push(HotkeyEvent {
                            id: id.clone(),
                            shortcut,
                            state,
                        });
                    }
                }
                return;
            }
            "both HotkeyListener and AppHandle receive 2 triggered HotkeyEvents in order" => {
                assert_eq!(self.expected_events.len(), 2);
                let seen_rx = self.seen_rx.as_ref().expect("seen_rx");
                let cmd_rx = self.cmd_rx.as_ref().expect("cmd_rx");
                for expected in &self.expected_events {
                    seen_rx
                        .recv_timeout(Duration::from_secs(5))
                        .expect("listener must receive hotkey");
                    match cmd_rx
                        .recv_timeout(Duration::from_secs(5))
                        .expect("AppHandle must receive triggered plugin event")
                    {
                        AppCommand::Plugin(pe) => {
                            assert_eq!(pe.plugin, PLUGIN_NAME);
                            assert_eq!(pe.kind, "triggered");
                            let decoded: HotkeyEvent =
                                serde_json::from_str(&pe.payload).expect("valid HotkeyEvent JSON");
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
                    self.expected_events
                );
                return;
            }
            "the hotkey lifecycle is dropped" => {
                self.host.take();
                return;
            }
            "teardown stopped the hotkey pump strictly before unregistering hotkeys in reverse order" => {
                let backend = self.mock_backend.as_ref().expect("mock backend");
                let reg_ids: Vec<u32> = backend
                    .registered_log
                    .lock()
                    .expect("registered log mutex poisoned")
                    .iter()
                    .map(|(id, _)| *id)
                    .collect();
                assert_eq!(reg_ids.len(), 2);
                let expected_log = vec![
                    "pump_stopped".to_string(),
                    format!("unregister:{}", reg_ids[1]),
                    format!("unregister:{}", reg_ids[0]),
                ];
                assert_eq!(
                    *backend
                        .teardown_log
                        .lock()
                        .expect("teardown log mutex poisoned"),
                    expected_log
                );
                return;
            }
            "the mock backend unregister failure is cleared" => {
                let backend = self.mock_backend.as_ref().expect("mock backend");
                *backend
                    .fail_unregister_id
                    .lock()
                    .expect("fail_unregister_id mutex poisoned") = None;
                return;
            }
            "the hotkey plugin has no active OS pump thread" => {
                let plugin = self.plugin.as_ref().expect("direct plugin");
                assert!(
                    !plugin.has_active_pump(),
                    "EngineKind::Web must never spawn an OS hotkey pump thread"
                );
                return;
            }
            "the direct hotkey plugin shuts down" => {
                let ctx = self.direct_ctx.as_ref().expect("direct ctx");
                self.plugin.as_mut().expect("direct plugin").on_shutdown(ctx);
                return;
            }
            "WebHotkeyBackend has 0 registered shortcuts remaining" => {
                let web = self.web_backend.as_ref().expect("web backend");
                assert!(web.registered_shortcuts().is_empty());
                return;
            }
            "GlobalHotkeyPlugin accepts engines \"Iced\", \"Gpui\", and \"Web\" on web and rejects Web and Wasm on native backends" => {
                let probe = GlobalHotkeyPlugin::web();
                assert_eq!(probe.supported_targets(), ALL_TARGETS);
                assert_eq!(probe.supported_engines(), GUI_ENGINES);
                for (engine, target) in [
                    (EngineKind::Iced, TargetPlatform::Linux),
                    (EngineKind::Gpui, TargetPlatform::Macos),
                    (EngineKind::Web, TargetPlatform::Wasm),
                ] {
                    let mut host = AppLifecycle::with_target_and_capacity(
                        "GuiHotkeys",
                        "dev.draki.guihotkeys",
                        engine,
                        target,
                        8,
                    );
                    host.register_plugin(GlobalHotkeyPlugin::web())
                        .expect("GUI engine must accept GlobalHotkeyPlugin");
                }

                #[cfg(not(target_arch = "wasm32"))]
                {
                    use draki_runtime::{DESKTOP_TARGETS, NATIVE_GUI_ENGINES};

                    let native_probe = GlobalHotkeyPlugin::new();
                    assert_eq!(native_probe.supported_targets(), DESKTOP_TARGETS);
                    assert_eq!(native_probe.supported_engines(), NATIVE_GUI_ENGINES);

                    let mut wasm_host = AppLifecycle::with_target_and_capacity(
                        "WasmRejectNativeHotkeys",
                        "dev.draki.wasmrejectnativehotkeys",
                        EngineKind::Web,
                        TargetPlatform::Wasm,
                        4,
                    );
                    assert!(matches!(
                        wasm_host.register_plugin(native_probe),
                        Err(PluginError::UnsupportedPlatform {
                            plugin: PLUGIN_NAME,
                            target: TargetPlatform::Wasm,
                        })
                    ));

                    let mut web_linux_host = AppLifecycle::with_target_and_capacity(
                        "WebLinuxRejectNativeHotkeys",
                        "dev.draki.weblinuxrejectnativehotkeys",
                        EngineKind::Web,
                        TargetPlatform::Linux,
                        4,
                    );
                    assert!(matches!(
                        web_linux_host.register_plugin(GlobalHotkeyPlugin::new()),
                        Err(PluginError::UnsupportedEngine {
                            plugin: PLUGIN_NAME,
                            engine: EngineKind::Web,
                        })
                    ));
                }
                return;
            }
            _ => {}
        }

        if let Some(rest) = text.strip_prefix("a mock hotkey backend configured to fail on key \"")
            && let Some(key_name) = rest.strip_suffix('"')
        {
            self.init_mock(Some(parse_key(key_name)));
            return;
        }

        if text.starts_with("staging hotkey id \"") && text.ends_with(" fails with InvalidShortcut") {
            let quoted: Vec<&str> = text.split('"').collect();
            let err = self
                .plugin
                .as_mut()
                .expect("plugin")
                .register(quoted[1], quoted[3])
                .err()
                .expect("empty id must fail");
            assert!(matches!(err, HotkeyError::InvalidShortcut { .. }));
            return;
        }

        if text.starts_with("staging hotkey id \"") && text.ends_with(" fails with EmptyShortcut") {
            let quoted: Vec<&str> = text.split('"').collect();
            let err = self
                .plugin
                .as_mut()
                .expect("plugin")
                .register(quoted[1], quoted[3])
                .err()
                .expect("empty shortcut must fail");
            assert!(matches!(err, HotkeyError::EmptyShortcut));
            return;
        }

        if text.starts_with("I stage hotkey id \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let id = quoted[1];
            let shortcut_raw = quoted[3];
            let target = parse_target(quoted[5]);
            let parsed = Shortcut::parse_for_platform(shortcut_raw, target).unwrap();
            self.plugin
                .as_mut()
                .expect("plugin")
                .register_shortcut(id, parsed)
                .expect("stage hotkey");
            self.staged_order.push((id.to_string(), parsed));
            return;
        }

        if (text.starts_with("staging duplicate hotkey id \"")
            || text.starts_with("staging conflicting shortcut id \""))
            && text.ends_with(" fails with DuplicateShortcut")
        {
            let quoted: Vec<&str> = text.split('"').collect();
            let id = quoted[1];
            let shortcut_raw = quoted[3];
            let parsed = Shortcut::parse_for_platform(shortcut_raw, TargetPlatform::Linux).unwrap();
            let err = self
                .plugin
                .as_mut()
                .expect("plugin")
                .register_shortcut(id, parsed)
                .err()
                .expect("duplicate/conflicting hotkey must fail");
            assert!(matches!(
                err,
                HotkeyError::DuplicateShortcut { id: ref err_id, .. } if err_id == id
            ));
            return;
        }

        if text.starts_with("I stage hotkeys for target \"") && text.ends_with("\":") {
            let quoted: Vec<&str> = text.split('"').collect();
            let target = parse_target(quoted[1]);
            for row in step.table_maps() {
                let id = row["id"].clone();
                let parsed = Shortcut::parse_for_platform(&row["shortcut"], target).unwrap();
                self.plugin
                    .as_mut()
                    .expect("plugin")
                    .register_shortcut(id.clone(), parsed)
                    .expect("stage hotkey");
                self.staged_order.push((id, parsed));
            }
            return;
        }

        if text.starts_with("I attempt to boot GlobalHotkeyPlugin on engine \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let engine = parse_engine(quoted[1]);
            let target = parse_target(quoted[3]);
            let mut host = AppLifecycle::with_target_and_capacity(
                "HotkeyFail",
                "dev.draki.hotkeyfail",
                engine,
                target,
                16,
            );
            host.register_plugin(self.plugin.take().expect("plugin"))
                .unwrap();
            self.last_boot_err = host.boot().err();
            return;
        }

        if text.starts_with("I boot GlobalHotkeyPlugin on engine \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let engine = parse_engine(quoted[1]);
            let target = parse_target(quoted[3]);
            let mut host = AppLifecycle::with_target_and_capacity(
                "HotkeyBdd",
                "dev.draki.hotkeybdd",
                engine,
                target,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(self.plugin.take().expect("plugin"))
                .unwrap();
            host.boot().expect("boot GlobalHotkeyPlugin");
            self.host = Some(host);
            self.cmd_rx = Some(rx);
            return;
        }

        if text.starts_with("I boot GlobalHotkeyPlugin directly on engine \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let engine = parse_engine(quoted[1]);
            let target = parse_target(quoted[3]);
            let mut host = AppLifecycle::with_target_and_capacity(
                "DirectHotkey",
                "dev.draki.directhotkey",
                engine,
                target,
                16,
            );
            let rx = host.command_receiver();
            let booted_ctx = Arc::new(Mutex::new(None));
            let slot = Arc::clone(&booted_ctx);
            host.on_boot(move |ctx| {
                *slot.lock().expect("ctx mutex poisoned") = Some(ctx.clone());
                Ok(())
            });
            host.boot().unwrap();
            let ctx = booted_ctx.lock().expect("ctx mutex poisoned").take().unwrap();
            self.plugin
                .as_mut()
                .expect("direct plugin")
                .on_boot(&ctx)
                .expect("direct on_boot must succeed");
            self.host = Some(host);
            self.cmd_rx = Some(rx);
            self.direct_ctx = Some(ctx);
            return;
        }

        if let Some(rest) = text.strip_prefix("unregister_by_id \"")
            && let Some(id) = rest.strip_suffix("\" fails with NotRegistered")
        {
            let err = self
                .plugin
                .as_mut()
                .expect("plugin")
                .unregister_by_id(id)
                .expect_err("unregistered id must fail");
            assert!(matches!(err, HotkeyError::NotRegistered { id: ref actual } if actual == id));
            return;
        }

        if let Some(rest) = text.strip_prefix("the mock backend is set to fail unregister for \"")
            && let Some(id) = rest.strip_suffix('"')
        {
            let native_id = self.native_id_for_logical_id(id);
            let backend = self.mock_backend.as_ref().expect("mock backend");
            *backend
                .fail_unregister_id
                .lock()
                .expect("fail_unregister_id mutex poisoned") = Some(native_id);
            return;
        }

        if let Some(rest) = text.strip_prefix("unregister_by_id \"")
            && let Some(id) =
                rest.strip_suffix("\" fails with RegistrationFailed while keeping the registry intact")
        {
            let err = self
                .plugin
                .as_mut()
                .expect("plugin")
                .unregister_by_id(id)
                .expect_err("simulated backend failure must return error");
            assert!(matches!(err, HotkeyError::RegistrationFailed { .. }));
            return;
        }

        if let Some(rest) = text.strip_prefix("unregister_by_id \"")
            && let Some(id) =
                rest.strip_suffix("\" succeeds and subsequent unregister fails with NotRegistered")
        {
            let plugin = self.plugin.as_mut().expect("plugin");
            plugin
                .unregister_by_id(id)
                .expect("retry after clearing failure must succeed");
            assert!(matches!(
                plugin.unregister_by_id(id),
                Err(HotkeyError::NotRegistered { id: ref actual }) if actual == id
            ));
            return;
        }

        if text.starts_with("re-staging \"")
            && text.ends_with(" succeeds without double-unregister on shutdown")
        {
            let quoted: Vec<&str> = text.split('"').collect();
            let id = quoted[1];
            let sc = Shortcut::parse_for_platform(quoted[3], TargetPlatform::Linux).unwrap();
            let native_id = self.native_id_for_logical_id(id);
            let plugin = self.plugin.as_mut().expect("plugin");
            plugin
                .register_shortcut(id, sc)
                .expect("re-staging unregistered shortcut must succeed");
            let ctx = self.direct_ctx.as_ref().expect("direct ctx");
            plugin.on_shutdown(ctx);
            let backend = self.mock_backend.as_ref().expect("mock backend");
            assert_eq!(
                *backend
                    .unregistered_log
                    .lock()
                    .expect("unregistered log mutex poisoned"),
                vec![native_id],
                "shutdown must not double-unregister an already-unregistered shortcut"
            );
            return;
        }

        if text.starts_with("WebHotkeyBackend dispatches key \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let key = parse_key(quoted[1]);
            let flags = quoted[2];
            let parse_flag = |name: &str| -> bool {
                flags
                    .split_whitespace()
                    .find_map(|tok| tok.strip_prefix(&format!("{name}=")))
                    .unwrap_or_else(|| panic!("missing flag `{name}` in `{flags}`"))
                    .parse()
                    .unwrap()
            };
            let web = self.web_backend.as_ref().expect("web backend");
            let raw = web
                .dispatch_key_event(
                    key,
                    parse_flag("ctrl"),
                    parse_flag("alt"),
                    parse_flag("shift"),
                    parse_flag("meta"),
                )
                .expect("expected WebHotkeyBackend key match");
            // Inline dispatch delivers immediately without queuing into the undrained channel.
            assert_eq!(web.try_recv_event(), None);
            self.last_web_raw = Some(raw);
            return;
        }

        if let Some(rest) = text.strip_prefix(
            "inline dispatch_raw_event notifies HotkeyListener and AppHandle with hotkey \"",
        ) && let Some(expected_id) = rest.strip_suffix('"')
        {
            let raw = self.last_web_raw.expect("web raw event");
            let rx = self.cmd_rx.as_ref().expect("cmd_rx");
            // First delivery already arrived inline from WebHotkeyBackend::dispatch_key_event.
            let inline_event = {
                let recorded = self
                    .recorded_events
                    .lock()
                    .expect("recorded events mutex poisoned");
                assert_eq!(recorded.len(), 1);
                assert_eq!(recorded[0].id, expected_id);
                recorded[0].clone()
            };
            match rx.try_recv().expect("expected inline triggered plugin event") {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "triggered");
                    let decoded: HotkeyEvent = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(decoded, inline_event);
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
            assert!(
                rx.try_recv().is_err(),
                "inline dispatch must emit exactly one AppCommand"
            );
            // Direct dispatch_raw_event also notifies HotkeyListener and AppHandle cleanly.
            let dispatched = self
                .plugin
                .as_ref()
                .expect("direct plugin")
                .dispatch_raw_event(raw)
                .expect("dispatch_raw_event must resolve registered shortcut");
            assert_eq!(dispatched.id, expected_id);
            assert_eq!(
                *self
                    .recorded_events
                    .lock()
                    .expect("recorded events mutex poisoned"),
                vec![inline_event, dispatched.clone()],
                "direct dispatch_raw_event must append a second listener event"
            );
            match rx.try_recv().expect("expected direct triggered plugin event") {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "triggered");
                    let decoded: HotkeyEvent = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(decoded, dispatched);
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
            assert!(
                rx.try_recv().is_err(),
                "direct dispatch_raw_event must emit exactly one AppCommand"
            );
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_plugin_global_hotkey_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_global_hotkey.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<HotkeyWorld>(&feature, |world, step| world.exec_step(step));
    assert_eq!(executed, 6, "expected all 6 global-hotkey BDD scenarios to execute");
}
