//! Desktop system tray icon and menu plugin for Draki applications.

mod backend;
mod config;

use std::sync::Arc;
use std::thread::JoinHandle;

use draki_runtime::{
    AppHandle, BootContext, DESKTOP_TARGETS, DrakiPlugin, EngineKind, NATIVE_GUI_ENGINES,
    PluginError, TargetPlatform,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[cfg(not(target_arch = "wasm32"))]
pub use backend::{NativeTrayBackend, TrayEventHandlerGuard};
pub use backend::{
    ChannelTrayEventSource, CreatedTray, TrayBackend, TrayEventSource, TrayInstance,
};
pub use config::{TrayConfig, TrayIconData, TrayMenuItem};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "tray";

/// Typed errors produced by tray configuration validation and backend lifecycle.
#[derive(Debug, Error)]
pub enum TrayError {
    #[error("tray icon id must not be empty")]
    EmptyTrayId,

    #[error("tray menu action item id must not be empty")]
    EmptyMenuItemId,

    #[error("duplicate tray menu item id `{id}`")]
    DuplicateMenuItemId { id: String },

    #[error("tray submenu label must not be empty")]
    EmptySubmenuLabel,

    #[error(
        "invalid tray icon RGBA dimensions {width}x{height}: expected {expected_bytes} bytes, got {actual_bytes}"
    )]
    InvalidIconDimensions {
        width: u32,
        height: u32,
        actual_bytes: usize,
        expected_bytes: usize,
    },

    #[error("tray icon dimensions {width}x{height} overflow RGBA byte size")]
    IconDimensionsOverflow { width: u32, height: u32 },

    #[error("failed to initialize native tray backend: {0}")]
    BackendInitFailed(String),
}

/// High-level events emitted when a user interacts with the tray icon or menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrayEvent {
    LeftClick,
    RightClick,
    DoubleClick,
    MenuItemClicked { id: String },
}

impl TrayEvent {
    pub const fn event_kind(&self) -> &'static str {
        match self {
            Self::LeftClick => "left_click",
            Self::RightClick => "right_click",
            Self::DoubleClick => "double_click",
            Self::MenuItemClicked { .. } => "menu_item_clicked",
        }
    }
}

/// Observer notified whenever a tray icon or menu interaction occurs.
pub trait TrayEventListener: Send + Sync {
    fn on_tray_event(&self, event: &TrayEvent);
}

/// Null Object implementation of [`TrayEventListener`] discarding all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyTrayEventListener;

impl TrayEventListener for DummyTrayEventListener {
    fn on_tray_event(&self, _event: &TrayEvent) {}
}

struct TrayEventPump {
    stop_tx: Option<flume::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl TrayEventPump {
    fn start(
        source: Box<dyn TrayEventSource>,
        handle: AppHandle,
        listener: Arc<dyn TrayEventListener>,
    ) -> Result<Self, TrayError> {
        let (stop_tx, stop_rx) = flume::bounded::<()>(1);
        let worker = std::thread::Builder::new()
            .name("draki-tray-pump".to_string())
            .spawn(move || {
                while let Some(event) = source.wait_event(&stop_rx) {
                    listener.on_tray_event(&event);
                    let payload = serde_json::to_string(&event)
                        .unwrap_or_else(|_| "{}".to_string());
                    let _ = handle.emit_plugin_event(PLUGIN_NAME, event.event_kind(), payload);
                }
            })
            .map_err(|err| TrayError::BackendInitFailed(err.to_string()))?;

        Ok(Self {
            stop_tx: Some(stop_tx),
            worker: Some(worker),
        })
    }

    fn stop(&mut self) {
        if let Some(stop_tx) = self.stop_tx.take() {
            let _ = stop_tx.try_send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for TrayEventPump {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ActiveTray {
    // Field declaration order matters: stop the pump before destroying the native tray handle.
    pump: TrayEventPump,
    _instance: Box<dyn TrayInstance>,
}

/// Draki plugin managing a system tray icon, declarative menu, and background event pump.
pub struct TrayPlugin {
    config: TrayConfig,
    backend: Box<dyn TrayBackend>,
    listener: Arc<dyn TrayEventListener>,
    active: Option<ActiveTray>,
}

impl TrayPlugin {
    /// Creates a tray plugin backed by the native desktop [`NativeTrayBackend`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(config: TrayConfig) -> Result<Self, TrayError> {
        Self::with_backend(config, Box::new(NativeTrayBackend::new()))
    }

    /// Creates a tray plugin backed by a custom [`TrayBackend`].
    pub fn with_backend(
        config: TrayConfig,
        backend: Box<dyn TrayBackend>,
    ) -> Result<Self, TrayError> {
        config.validate()?;
        Ok(Self {
            config,
            backend,
            listener: Arc::new(DummyTrayEventListener),
            active: None,
        })
    }

    /// Registers a [`TrayEventListener`] to observe tray events alongside [`AppHandle`].
    pub fn with_listener(mut self, listener: Arc<dyn TrayEventListener>) -> Self {
        self.listener = listener;
        self
    }

    pub fn config(&self) -> &TrayConfig {
        &self.config
    }

    fn teardown(&mut self) {
        if let Some(mut active) = self.active.take() {
            active.pump.stop();
        }
    }
}

impl Drop for TrayPlugin {
    fn drop(&mut self) {
        self.teardown();
    }
}

impl DrakiPlugin for TrayPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        if self.active.is_some() {
            return Ok(());
        }
        let created =
            self.backend
                .create(&self.config)
                .map_err(|err| PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                })?;

        let pump = TrayEventPump::start(
            created.event_source,
            ctx.handle().clone(),
            Arc::clone(&self.listener),
        )
        .map_err(|err| PluginError::InitFailed {
            plugin: PLUGIN_NAME,
            message: err.to_string(),
        })?;

        self.active = Some(ActiveTray {
            pump,
            _instance: created.instance,
        });
        Ok(())
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.teardown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_runtime::{AppCommand, AppLifecycle, EngineKind};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    struct MockTrayInstance {
        dropped: Arc<AtomicBool>,
        drop_log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Drop for MockTrayInstance {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
            self.drop_log
                .lock()
                .expect("drop log mutex poisoned")
                .push("instance_dropped");
        }
    }

    impl TrayInstance for MockTrayInstance {}

    struct TrackingEventSource {
        inner: ChannelTrayEventSource,
        drop_log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Drop for TrackingEventSource {
        fn drop(&mut self) {
            self.drop_log
                .lock()
                .expect("drop log mutex poisoned")
                .push("pump_stopped");
        }
    }

    impl TrayEventSource for TrackingEventSource {
        fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<TrayEvent> {
            self.inner.wait_event(stop_rx)
        }
    }

    struct MockTrayBackend {
        rx: Mutex<Option<flume::Receiver<TrayEvent>>>,
        dropped_flag: Arc<AtomicBool>,
        drop_log: Arc<Mutex<Vec<&'static str>>>,
        create_calls: Arc<std::sync::atomic::AtomicUsize>,
        fail_create: Option<String>,
    }

    impl MockTrayBackend {
        fn new(rx: flume::Receiver<TrayEvent>) -> Self {
            Self {
                rx: Mutex::new(Some(rx)),
                dropped_flag: Arc::new(AtomicBool::new(false)),
                drop_log: Arc::new(Mutex::new(Vec::new())),
                create_calls: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                fail_create: None,
            }
        }
    }

    impl TrayBackend for MockTrayBackend {
        fn create(&self, config: &TrayConfig) -> Result<CreatedTray, TrayError> {
            self.create_calls.fetch_add(1, Ordering::SeqCst);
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
                    dropped: Arc::clone(&self.dropped_flag),
                    drop_log: Arc::clone(&self.drop_log),
                }),
                event_source: Box::new(TrackingEventSource {
                    inner: ChannelTrayEventSource::new(rx),
                    drop_log: Arc::clone(&self.drop_log),
                }),
            })
        }
    }

    struct RecordingListener {
        events: Arc<Mutex<Vec<TrayEvent>>>,
        notify_tx: flume::Sender<()>,
    }

    impl TrayEventListener for RecordingListener {
        fn on_tray_event(&self, event: &TrayEvent) {
            {
                let mut guard = self.events.lock().expect("recording events mutex poisoned");
                guard.push(event.clone());
            }
            self.notify_tx
                .send(())
                .expect("test listener notify channel unexpectedly closed");
        }
    }

    #[test]
    fn icon_data_validates_rgba_byte_length_zero_dimensions_and_overflow() {
        let valid = TrayIconData::from_rgba(vec![255; 16], 2, 2)
            .expect("2x2 RGBA requires 16 bytes and must succeed");
        assert_eq!(valid.width(), 2);
        assert_eq!(valid.height(), 2);
        assert_eq!(valid.rgba().len(), 16);

        let short = TrayIconData::from_rgba(vec![0; 12], 2, 2)
            .expect_err("truncated RGBA buffer must fail");
        assert!(matches!(
            short,
            TrayError::InvalidIconDimensions {
                width: 2,
                height: 2,
                actual_bytes: 12,
                expected_bytes: 16
            }
        ));

        let oversized = TrayIconData::from_rgba(vec![0; 20], 2, 2)
            .expect_err("oversized RGBA buffer must fail");
        assert!(matches!(
            oversized,
            TrayError::InvalidIconDimensions {
                width: 2,
                height: 2,
                actual_bytes: 20,
                expected_bytes: 16
            }
        ));

        let zero_w = TrayIconData::from_rgba(Vec::new(), 0, 4)
            .expect_err("zero-width icon must fail");
        assert!(matches!(
            zero_w,
            TrayError::InvalidIconDimensions {
                width: 0,
                height: 4,
                actual_bytes: 0,
                expected_bytes: 0,
            }
        ));

        let zero_h = TrayIconData::from_rgba(Vec::new(), 4, 0)
            .expect_err("zero-height icon must fail");
        assert!(matches!(
            zero_h,
            TrayError::InvalidIconDimensions {
                width: 4,
                height: 0,
                actual_bytes: 0,
                expected_bytes: 0,
            }
        ));

        let overflow = TrayIconData::from_rgba(Vec::new(), u32::MAX, u32::MAX)
            .expect_err("overflowing dimensions must fail");
        assert!(matches!(
            overflow,
            TrayError::IconDimensionsOverflow {
                width: u32::MAX,
                height: u32::MAX,
            }
        ));
    }

    #[test]
    fn config_validation_rejects_empty_tray_id_bad_deserialized_icon_and_duplicate_menu_ids() {
        assert!(matches!(
            TrayConfig::new("   ").validate(),
            Err(TrayError::EmptyTrayId)
        ));

        let bad_icon_json = r#"{"id":"tray","tooltip":null,"icon":{"width":2,"height":2,"rgba":[1,2,3]},"menu":[],"show_menu_on_left_click":true}"#;
        let deserialized: TrayConfig = serde_json::from_str(bad_icon_json).unwrap();
        assert!(matches!(
            deserialized.validate(),
            Err(TrayError::InvalidIconDimensions {
                width: 2,
                height: 2,
                actual_bytes: 3,
                expected_bytes: 16,
            })
        ));

        let valid_cfg = TrayConfig::new("draki-main").with_menu(vec![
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
        valid_cfg.validate().expect("valid nested menu must pass");
        assert_eq!(
            valid_cfg.collect_menu_item_ids(),
            std::collections::HashSet::from(["open".to_string(), "capture".to_string()])
        );

        let empty_id_cfg = TrayConfig::new("draki-main").with_menu(vec![TrayMenuItem::Action {
            id: "   ".to_string(),
            label: "Broken".to_string(),
            enabled: true,
        }]);
        assert!(matches!(
            empty_id_cfg.validate(),
            Err(TrayError::EmptyMenuItemId)
        ));

        let duplicate_nested_cfg = TrayConfig::new("draki-main").with_menu(vec![
            TrayMenuItem::Action {
                id: "quit".to_string(),
                label: "Quit".to_string(),
                enabled: true,
            },
            TrayMenuItem::Submenu {
                label: "File".to_string(),
                items: vec![TrayMenuItem::Action {
                    id: "quit".to_string(),
                    label: "Quit Again".to_string(),
                    enabled: true,
                }],
            },
        ]);
        assert!(matches!(
            duplicate_nested_cfg.validate(),
            Err(TrayError::DuplicateMenuItemId { ref id }) if id == "quit"
        ));

        let empty_submenu_cfg = TrayConfig::new("draki-main").with_menu(vec![
            TrayMenuItem::Submenu {
                label: "".to_string(),
                items: Vec::new(),
            },
        ]);
        assert!(matches!(
            empty_submenu_cfg.validate(),
            Err(TrayError::EmptySubmenuLabel)
        ));

        let (_, rx) = flume::bounded(1);
        let err = TrayPlugin::with_backend(empty_id_cfg, Box::new(MockTrayBackend::new(rx)))
            .err()
            .expect("with_backend must validate config");
        assert!(matches!(err, TrayError::EmptyMenuItemId));
    }

    #[test]
    fn forwards_all_tray_events_to_listener_and_app_handle_and_stops_pump_before_instance_drop() {
        let (event_tx, event_rx) = flume::bounded(8);
        let (seen_tx, seen_rx) = flume::bounded(8);
        let backend = MockTrayBackend::new(event_rx);
        let dropped = Arc::clone(&backend.dropped_flag);
        let drop_log = Arc::clone(&backend.drop_log);
        let create_calls = Arc::clone(&backend.create_calls);
        let recorded = Arc::new(Mutex::new(Vec::new()));

        let config = TrayConfig::new("app-tray")
            .with_tooltip("Draki")
            .with_icon(TrayIconData::from_rgba(vec![0; 4], 1, 1).unwrap())
            .with_menu(vec![TrayMenuItem::Action {
                id: "show".to_string(),
                label: "Show Window".to_string(),
                enabled: true,
            }]);

        let plugin = TrayPlugin::with_backend(config, Box::new(backend))
            .expect("valid tray config must construct plugin")
            .with_listener(Arc::new(RecordingListener {
                events: Arc::clone(&recorded),
                notify_tx: seen_tx,
            }));

        let sent_events = vec![
            TrayEvent::LeftClick,
            TrayEvent::RightClick,
            TrayEvent::DoubleClick,
            TrayEvent::MenuItemClicked {
                id: "show".to_string(),
            },
        ];

        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "TrayApp",
                "dev.draki.tray",
                EngineKind::Iced,
                TargetPlatform::Macos,
                16,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(plugin).unwrap();
            host.boot().unwrap();
            // Second boot is an idempotent no-op.
            host.boot().unwrap();
            assert_eq!(create_calls.load(Ordering::SeqCst), 1);

            for ev in &sent_events {
                event_tx.send(ev.clone()).unwrap();
            }

            for expected in &sent_events {
                seen_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("event must reach listener");

                let cmd = cmd_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("event must reach AppHandle");
                match cmd {
                    AppCommand::Plugin(pe) => {
                        assert_eq!(pe.plugin, PLUGIN_NAME);
                        assert_eq!(pe.kind, expected.event_kind());
                        assert_eq!(
                            serde_json::from_str::<TrayEvent>(&pe.payload).unwrap(),
                            *expected
                        );
                    }
                    other => panic!("expected Plugin command, got {other:?}"),
                }
            }

            assert!(!dropped.load(Ordering::SeqCst));
        }

        assert!(
            dropped.load(Ordering::SeqCst),
            "RAII drop of AppLifecycle must stop pump and release native tray instance"
        );
        assert_eq!(
            *drop_log.lock().expect("drop log mutex poisoned"),
            vec!["pump_stopped", "instance_dropped"],
            "event pump must fully stop before native tray instance drops"
        );
        assert_eq!(
            *recorded.lock().expect("recorded events mutex poisoned"),
            sent_events
        );
    }

    #[test]
    fn enforces_desktop_targets_propagates_boot_error_and_tears_down_on_direct_drop() {
        let (_, rx) = flume::bounded(1);
        let mut failing_backend = MockTrayBackend::new(rx);
        failing_backend.fail_create = Some("status bar unavailable".to_string());
        let plugin = TrayPlugin::with_backend(TrayConfig::new("t1"), Box::new(failing_backend))
            .unwrap();

        let mut host = AppLifecycle::with_target_and_capacity(
            "FailTray",
            "dev.draki.failtray",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        host.register_plugin(plugin).unwrap();
        let err = host.boot().expect_err("backend create error must fail boot");
        assert!(matches!(
            err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message,
            } if message.contains("status bar unavailable")
        ));

        let (_, rx2) = flume::bounded(1);
        let wasm_plugin =
            TrayPlugin::with_backend(TrayConfig::new("t2"), Box::new(MockTrayBackend::new(rx2)))
                .unwrap();
        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebTray",
            "dev.draki.webtray",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        assert!(matches!(
            wasm_host.register_plugin(wasm_plugin),
            Err(PluginError::UnsupportedPlatform {
                plugin: PLUGIN_NAME,
                target: TargetPlatform::Wasm,
            })
        ));

        // Direct Drop of TrayPlugin (without explicit on_shutdown) stops pump and drops instance.
        let (_event_tx, event_rx) = flume::bounded(1);
        let drop_backend = MockTrayBackend::new(event_rx);
        let drop_log = Arc::clone(&drop_backend.drop_log);
        let mut direct_plugin =
            TrayPlugin::with_backend(TrayConfig::new("t3"), Box::new(drop_backend)).unwrap();
        let mut lifecycle = AppLifecycle::with_target_and_capacity(
            "DirectDrop",
            "dev.draki.direct",
            EngineKind::Iced,
            TargetPlatform::Macos,
            4,
        );
        let booted_ctx = Arc::new(Mutex::new(None));
        let ctx_slot = Arc::clone(&booted_ctx);
        lifecycle.on_boot(move |ctx| {
            *ctx_slot.lock().expect("ctx mutex poisoned") = Some(ctx.clone());
            Ok(())
        });
        lifecycle.boot().unwrap();
        let ctx = booted_ctx
            .lock()
            .expect("ctx mutex poisoned")
            .take()
            .unwrap();
        direct_plugin.on_boot(&ctx).unwrap();
        drop(direct_plugin);

        assert_eq!(
            *drop_log.lock().expect("drop log mutex poisoned"),
            vec!["pump_stopped", "instance_dropped"]
        );
    }

    #[test]
    fn declares_native_gui_engines_and_rejects_web_and_tui_engines() {
        let (_, rx) = flume::bounded(1);
        let plugin =
            TrayPlugin::with_backend(TrayConfig::new("t-meta"), Box::new(MockTrayBackend::new(rx)))
                .unwrap();

        assert_eq!(plugin.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(plugin.supported_engines(), NATIVE_GUI_ENGINES);
        let meta = plugin.metadata();
        assert!(!meta.supports_engine(EngineKind::Web));
        assert!(!meta.supports_engine(EngineKind::Tui));
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));

        let mut tui_host = AppLifecycle::with_target_and_capacity(
            "TuiApp",
            "dev.draki.tui",
            EngineKind::Tui,
            TargetPlatform::Linux,
            8,
        );
        assert!(matches!(
            tui_host.register_plugin(plugin),
            Err(PluginError::UnsupportedEngine {
                plugin: PLUGIN_NAME,
                engine: EngineKind::Tui,
            })
        ));

        let (_, rx_web) = flume::bounded(1);
        let web_plugin = TrayPlugin::with_backend(
            TrayConfig::new("t-web"),
            Box::new(MockTrayBackend::new(rx_web)),
        )
        .unwrap();
        let mut web_host = AppLifecycle::with_target_and_capacity(
            "WebApp",
            "dev.draki.web",
            EngineKind::Web,
            TargetPlatform::Linux,
            8,
        );
        assert!(matches!(
            web_host.register_plugin(web_plugin),
            Err(PluginError::UnsupportedEngine {
                plugin: PLUGIN_NAME,
                engine: EngineKind::Web,
            })
        ));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn map_native_tray_event_filters_id_and_maps_buttons_accurately() {
        use tray_icon::dpi::PhysicalPosition;
        use tray_icon::{MouseButton, MouseButtonState, Rect, TrayIconEvent, TrayIconId};

        let make_click = |id: &str, button: MouseButton, state: MouseButtonState| {
            TrayIconEvent::Click {
                id: TrayIconId::new(id),
                position: PhysicalPosition::default(),
                rect: Rect::default(),
                button,
                button_state: state,
                activation_token: None,
            }
        };

        assert_eq!(
            backend::map_native_tray_event(
                "main",
                make_click("main", MouseButton::Left, MouseButtonState::Up)
            ),
            Some(TrayEvent::LeftClick)
        );
        assert_eq!(
            backend::map_native_tray_event(
                "main",
                make_click("main", MouseButton::Right, MouseButtonState::Up)
            ),
            Some(TrayEvent::RightClick)
        );
        assert_eq!(
            backend::map_native_tray_event(
                "main",
                make_click("main", MouseButton::Left, MouseButtonState::Down)
            ),
            None
        );
        assert_eq!(
            backend::map_native_tray_event(
                "main",
                make_click("main", MouseButton::Middle, MouseButtonState::Up)
            ),
            None
        );
        assert_eq!(
            backend::map_native_tray_event(
                "main",
                make_click("other", MouseButton::Left, MouseButtonState::Up)
            ),
            None
        );
        assert_eq!(
            backend::map_native_tray_event(
                "main",
                TrayIconEvent::DoubleClick {
                    id: TrayIconId::new("main"),
                    position: PhysicalPosition::default(),
                    rect: Rect::default(),
                    button: MouseButton::Left,
                }
            ),
            Some(TrayEvent::DoubleClick)
        );
        assert_eq!(
            backend::map_native_tray_event(
                "main",
                TrayIconEvent::DoubleClick {
                    id: TrayIconId::new("main"),
                    position: PhysicalPosition::default(),
                    rect: Rect::default(),
                    button: MouseButton::Right,
                }
            ),
            None
        );
        assert_eq!(
            backend::map_native_tray_event(
                "main",
                TrayIconEvent::Enter {
                    id: TrayIconId::new("main"),
                    position: PhysicalPosition::default(),
                    rect: Rect::default(),
                }
            ),
            None
        );
    }
}
