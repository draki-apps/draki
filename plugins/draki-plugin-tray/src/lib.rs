//! Desktop system tray icon and menu plugin for Draki applications.

mod backend;
mod config;

use std::sync::Arc;

use draki_runtime::{
    BootContext, DrakiPlugin, EngineKind, PluginError, PluginEvent, SystemEvent, TargetPlatform,
    extract_plugin_correlation_id, json_escape_string,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use backend::{
    ChannelTrayEventSource, CreatedTray, InMemoryTrayBackend, MockIoTrayBackend, TrayBackend,
    TrayEventSource, TrayInstance,
};
#[cfg(not(target_arch = "wasm32"))]
pub use backend::{NativeTrayBackend, TrayEventHandlerGuard};
pub use config::{TrayConfig, TrayIconData, TrayMenuItem};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "tray";

/// Plugin command kind replacing the active tray menu at runtime.
pub const SET_MENU_COMMAND: &str = "set-menu";

/// Plugin command kind updating or clearing the active tray tooltip at runtime.
pub const SET_TOOLTIP_COMMAND: &str = "set-tooltip";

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

struct ActiveTray {
    // Field declaration order matters: stop the pump before destroying the native tray handle.
    pump: draki_runtime::PluginEventPump,
    instance: Box<dyn TrayInstance>,
}

/// Draki plugin managing a system tray icon, declarative menu, and background event pump.
pub struct TrayPlugin {
    config: TrayConfig,
    backend: Box<dyn TrayBackend>,
    listener: Arc<dyn TrayEventListener>,
    active: Option<ActiveTray>,
}

impl TrayPlugin {
    /// Creates a tray plugin backed by the native desktop [`NativeTrayBackend`], automatically
    /// routing through [`MockIoTrayBackend`] when [`draki_runtime::mock_io::global_hub()`] is
    /// active.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(config: TrayConfig) -> Result<Self, TrayError> {
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            return Self::with_backend(config, Box::new(MockIoTrayBackend::new(hub)));
        }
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

    /// Registers a [`TrayEventListener`] to observe tray events alongside [`draki_runtime::AppHandle`].
    pub fn with_listener(mut self, listener: Arc<dyn TrayEventListener>) -> Self {
        self.listener = listener;
        self
    }

    pub fn config(&self) -> &TrayConfig {
        &self.config
    }

    /// Replaces the tray menu items at runtime (or updates the pending config before boot).
    pub fn set_menu(&mut self, items: Vec<TrayMenuItem>) -> Result<(), TrayError> {
        config::validate_menu(&items)?;
        if let Some(active) = &mut self.active {
            active.instance.set_menu(&items)?;
        }
        self.config.menu = items;
        Ok(())
    }

    /// Replaces or clears the tray tooltip at runtime (or updates the pending config before boot).
    pub fn set_tooltip(&mut self, tooltip: Option<String>) -> Result<(), TrayError> {
        if let Some(active) = &mut self.active {
            active.instance.set_tooltip(tooltip.as_deref())?;
        }
        self.config.tooltip = tooltip;
        Ok(())
    }

    /// Builds a validated JSON payload for the `"set-menu"` plugin command.
    pub fn set_menu_event_payload(items: &[TrayMenuItem]) -> Result<String, TrayError> {
        config::validate_menu(items)?;
        serde_json::to_string(items).map_err(|err| TrayError::BackendInitFailed(err.to_string()))
    }

    /// Builds a JSON payload for the `"set-tooltip"` plugin command (`Some(text)` sets the
    /// tooltip, `None` clears it).
    pub fn set_tooltip_event_payload(tooltip: Option<&str>) -> String {
        serde_json::json!({ "tooltip": tooltip }).to_string()
    }

    fn emit_tray_event(&self, ctx: &BootContext, tray_event: &TrayEvent) {
        self.listener.on_tray_event(tray_event);
        let payload = serde_json::to_string(tray_event).unwrap_or_else(|_| "{}".to_string());
        let _ = ctx
            .handle()
            .emit_plugin_event(PLUGIN_NAME, tray_event.event_kind(), payload);
    }

    fn handle_plugin_event(&mut self, ctx: &BootContext, plugin_event: &PluginEvent) {
        let outcome = match plugin_event.kind.as_str() {
            SET_MENU_COMMAND | "set_menu" => parse_set_menu_payload(&plugin_event.payload)
                .and_then(|items| self.set_menu(items).map_err(|err| err.to_string())),
            SET_TOOLTIP_COMMAND | "set_tooltip" => parse_set_tooltip_payload(&plugin_event.payload)
                .and_then(|tooltip| self.set_tooltip(tooltip).map_err(|err| err.to_string())),
            "simulate_click" if draki_runtime::mock_io::global_hub().is_some() => {
                parse_simulate_click_payload(&plugin_event.payload)
                    .map(|tray_event| self.emit_tray_event(ctx, &tray_event))
            }
            "simulate_menu_click" if draki_runtime::mock_io::global_hub().is_some() => {
                parse_simulate_menu_click_payload(&plugin_event.payload).map(|id| {
                    self.emit_tray_event(ctx, &TrayEvent::MenuItemClicked { id });
                })
            }
            _ => return,
        };

        if let Err(err) = outcome {
            let payload =
                plugin_protocol_error_payload(&plugin_event.kind, &err, &plugin_event.payload);
            let _ = ctx
                .handle()
                .emit_plugin_event(PLUGIN_NAME, "error", payload);
        }
    }

    fn teardown(&mut self) {
        if let Some(mut active) = self.active.take() {
            active.pump.stop();
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SetMenuPayload {
    Items(Vec<TrayMenuItem>),
    WrappedItems { items: Vec<TrayMenuItem> },
    WrappedMenu { menu: Vec<TrayMenuItem> },
}

fn parse_set_menu_payload(raw: &str) -> Result<Vec<TrayMenuItem>, String> {
    let parsed: SetMenuPayload = serde_json::from_str(raw.trim()).map_err(|err| {
        format!("invalid `set-menu` JSON payload (expected TrayMenuItem[] or {{\"items\": [...]}}): {err}")
    })?;
    Ok(match parsed {
        SetMenuPayload::Items(items)
        | SetMenuPayload::WrappedItems { items }
        | SetMenuPayload::WrappedMenu { menu: items } => items,
    })
}

fn parse_set_tooltip_payload(raw: &str) -> Result<Option<String>, String> {
    let parsed: serde_json::Value = serde_json::from_str(raw.trim()).map_err(|err| {
        format!(
            "invalid `set-tooltip` JSON payload (expected {{\"tooltip\": string | null}}, string, or null): {err}"
        )
    })?;
    match parsed {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(text) => Ok(Some(text)),
        serde_json::Value::Object(map) => match map.get("tooltip") {
            Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
            Some(serde_json::Value::Null) => Ok(None),
            _ => Err(
                "invalid `set-tooltip` JSON payload (expected `tooltip` to be a string or null)"
                    .to_string(),
            ),
        },
        _ => Err(
            "invalid `set-tooltip` JSON payload (expected {\"tooltip\": string | null}, string, or null)"
                .to_string(),
        ),
    }
}

fn parse_simulate_click_payload(raw: &str) -> Result<TrayEvent, String> {
    let trimmed = raw.trim();
    let kind_str = if trimmed.is_empty() {
        "left_click".to_string()
    } else if trimmed.starts_with('{') {
        let parsed: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|err| format!("invalid `simulate_click` JSON payload: {err}"))?;
        parsed
            .get("kind")
            .or_else(|| parsed.get("button"))
            .or_else(|| parsed.get("click"))
            .and_then(|v| v.as_str())
            .unwrap_or("left_click")
            .trim()
            .to_ascii_lowercase()
    } else if trimmed.starts_with('"') {
        serde_json::from_str::<String>(trimmed)
            .map_err(|err| format!("invalid `simulate_click` JSON string payload: {err}"))?
            .trim()
            .to_ascii_lowercase()
    } else {
        trimmed.to_ascii_lowercase()
    };

    match kind_str.as_str() {
        "left_click" | "left" => Ok(TrayEvent::LeftClick),
        "right_click" | "right" => Ok(TrayEvent::RightClick),
        "double_click" | "double" => Ok(TrayEvent::DoubleClick),
        other => Err(format!(
            "invalid `simulate_click` kind `{other}` (expected `left_click`, `right_click`, or `double_click`)"
        )),
    }
}

fn parse_simulate_menu_click_payload(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let id = if trimmed.starts_with('{') {
        let parsed: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|err| format!("invalid `simulate_menu_click` JSON payload: {err}"))?;
        parsed
            .get("id")
            .or_else(|| parsed.get("menu_id"))
            .or_else(|| parsed.get("itemId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    } else if trimmed.starts_with('"') {
        serde_json::from_str::<String>(trimmed)
            .map_err(|err| format!("invalid `simulate_menu_click` JSON string payload: {err}"))?
            .trim()
            .to_string()
    } else {
        trimmed.to_string()
    };
    if id.is_empty() {
        return Err("invalid `simulate_menu_click` payload: menu item id must not be empty".into());
    }
    Ok(id)
}

fn quote_json(value: &str) -> String {
    format!("\"{}\"", json_escape_string(value))
}

fn plugin_protocol_error_payload(kind: &str, error: &str, raw_payload: &str) -> String {
    let mut json = format!(
        "{{\"kind\":{},\"error\":{}}}",
        quote_json(kind),
        quote_json(error),
    );
    if let Some(correlation_id) = extract_plugin_correlation_id(raw_payload) {
        json.pop();
        json.push_str(",\"correlationId\":");
        json.push_str(&quote_json(&correlation_id));
        json.push('}');
    }
    json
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
        self.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.backend.supported_engines()
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        if self.active.is_some() {
            return Ok(());
        }
        let created = self
            .backend
            .create(&self.config)
            .map_err(|err| PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            })?;

        let source = created.event_source;
        let handle = ctx.handle().clone();
        let listener = Arc::clone(&self.listener);
        let pump = draki_runtime::PluginEventPump::start("draki-tray-pump", move |stop_rx| {
            while let Some(event) = source.wait_event(&stop_rx) {
                listener.on_tray_event(&event);
                let payload = serde_json::to_string(&event).unwrap_or_else(|_| "{}".to_string());
                let _ = handle.emit_plugin_event(PLUGIN_NAME, event.event_kind(), payload);
            }
        })
        .map_err(|err| PluginError::InitFailed {
            plugin: PLUGIN_NAME,
            message: TrayError::BackendInitFailed(err.to_string()).to_string(),
        })?;

        self.active = Some(ActiveTray {
            pump,
            instance: created.instance,
        });
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        if let SystemEvent::Plugin(plugin_event) = event
            && plugin_event.plugin == PLUGIN_NAME
        {
            self.handle_plugin_event(ctx, plugin_event);
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.teardown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_config_icon_as_template_defaults_false_and_roundtrips() {
        let config = TrayConfig::new("spark");
        assert!(!config.icon_as_template);
        let templated = config.clone().with_icon_as_template(true);
        assert!(templated.icon_as_template);
        assert!(!config.icon_as_template);

        let json = serde_json::to_string(&templated).expect("serialize tray config");
        let parsed: TrayConfig = serde_json::from_str(&json).expect("deserialize tray config");
        assert!(parsed.icon_as_template);

        let legacy =
            r#"{"id":"spark","tooltip":null,"icon":null,"menu":[],"show_menu_on_left_click":true}"#;
        let legacy_cfg: TrayConfig = serde_json::from_str(legacy).expect("legacy tray json");
        assert!(!legacy_cfg.icon_as_template);
        legacy_cfg.validate().expect("legacy config stays valid");
    }

    use draki_runtime::{
        ALL_TARGETS, AppCommand, AppLifecycle, DESKTOP_TARGETS, EngineKind, NATIVE_GUI_ENGINES,
    };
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

        let zero_w =
            TrayIconData::from_rgba(Vec::new(), 0, 4).expect_err("zero-width icon must fail");
        assert!(matches!(
            zero_w,
            TrayError::InvalidIconDimensions {
                width: 0,
                height: 4,
                actual_bytes: 0,
                expected_bytes: 0,
            }
        ));

        let zero_h =
            TrayIconData::from_rgba(Vec::new(), 4, 0).expect_err("zero-height icon must fail");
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

        let empty_submenu_cfg =
            TrayConfig::new("draki-main").with_menu(vec![TrayMenuItem::Submenu {
                label: "".to_string(),
                items: Vec::new(),
            }]);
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
        let plugin =
            TrayPlugin::with_backend(TrayConfig::new("t1"), Box::new(failing_backend)).unwrap();

        let mut host = AppLifecycle::with_target_and_capacity(
            "FailTray",
            "dev.draki.failtray",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        host.register_plugin(plugin).unwrap();
        let err = host
            .boot()
            .expect_err("backend create error must fail boot");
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
    fn declares_native_gui_engines_and_rejects_web_engine() {
        let (_, rx) = flume::bounded(1);
        let plugin = TrayPlugin::with_backend(
            TrayConfig::new("t-meta"),
            Box::new(MockTrayBackend::new(rx)),
        )
        .unwrap();

        assert_eq!(plugin.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(plugin.supported_engines(), NATIVE_GUI_ENGINES);
        let meta = plugin.metadata();
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));
        assert!(!meta.supports_target(TargetPlatform::Wasm));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn map_native_tray_event_filters_id_and_maps_buttons_accurately() {
        use tray_icon::dpi::PhysicalPosition;
        use tray_icon::{MouseButton, MouseButtonState, Rect, TrayIconEvent, TrayIconId};

        let make_click =
            |id: &str, button: MouseButton, state: MouseButtonState| TrayIconEvent::Click {
                id: TrayIconId::new(id),
                position: PhysicalPosition::default(),
                rect: Rect::default(),
                button,
                button_state: state,
                activation_token: None,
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

    #[test]
    fn runtime_set_menu_replaces_menu_in_place_dispatches_events_and_handles_set_menu_command() {
        #[derive(Clone)]
        struct StatefulMockTrayBackend {
            active_menus: Arc<Mutex<Vec<Vec<TrayMenuItem>>>>,
            fail_next_set_menu: Arc<AtomicBool>,
            event_tx: Arc<Mutex<Option<flume::Sender<TrayEvent>>>>,
        }

        struct StatefulMockTrayInstance {
            active_menus: Arc<Mutex<Vec<Vec<TrayMenuItem>>>>,
            fail_next_set_menu: Arc<AtomicBool>,
        }

        impl TrayInstance for StatefulMockTrayInstance {
            fn set_menu(&mut self, items: &[TrayMenuItem]) -> Result<(), TrayError> {
                if self.fail_next_set_menu.swap(false, Ordering::SeqCst) {
                    return Err(TrayError::BackendInitFailed(
                        "os menu rebuild failed".to_string(),
                    ));
                }
                self.active_menus
                    .lock()
                    .expect("active menus mutex poisoned")
                    .push(items.to_vec());
                Ok(())
            }
        }

        impl StatefulMockTrayBackend {
            fn new() -> Self {
                Self {
                    active_menus: Arc::new(Mutex::new(Vec::new())),
                    fail_next_set_menu: Arc::new(AtomicBool::new(false)),
                    event_tx: Arc::new(Mutex::new(None)),
                }
            }

            fn trigger_menu_click(&self, id: &str) -> bool {
                let latest_items = self
                    .active_menus
                    .lock()
                    .expect("active menus mutex poisoned")
                    .last()
                    .cloned()
                    .unwrap_or_default();
                let active_ids = config::collect_menu_item_ids(&latest_items);
                if !active_ids.contains(id) {
                    return false;
                }
                if let Some(tx) = self
                    .event_tx
                    .lock()
                    .expect("event_tx mutex poisoned")
                    .as_ref()
                {
                    tx.send(TrayEvent::MenuItemClicked { id: id.to_string() })
                        .expect("send menu click");
                    return true;
                }
                false
            }
        }

        impl TrayBackend for StatefulMockTrayBackend {
            fn create(&self, cfg: &TrayConfig) -> Result<CreatedTray, TrayError> {
                cfg.validate()?;
                self.active_menus
                    .lock()
                    .expect("active menus mutex poisoned")
                    .push(cfg.menu.clone());
                let (tx, rx) = flume::bounded(16);
                *self.event_tx.lock().expect("event_tx mutex poisoned") = Some(tx);
                Ok(CreatedTray {
                    instance: Box::new(StatefulMockTrayInstance {
                        active_menus: Arc::clone(&self.active_menus),
                        fail_next_set_menu: Arc::clone(&self.fail_next_set_menu),
                    }),
                    event_source: Box::new(ChannelTrayEventSource::new(rx)),
                })
            }
        }

        let backend = StatefulMockTrayBackend::new();
        let (seen_tx, seen_rx) = flume::bounded(16);
        let recorded = Arc::new(Mutex::new(Vec::new()));

        let en_menu = vec![
            TrayMenuItem::Action {
                id: "toggle_launcher".to_string(),
                label: "Toggle Spark".to_string(),
                enabled: true,
            },
            TrayMenuItem::Separator,
            TrayMenuItem::Action {
                id: "quit".to_string(),
                label: "Quit".to_string(),
                enabled: true,
            },
        ];

        let mut plugin = TrayPlugin::with_backend(
            TrayConfig::new("spark-tray").with_menu(vec![TrayMenuItem::Action {
                id: "placeholder".to_string(),
                label: "Placeholder".to_string(),
                enabled: true,
            }]),
            Box::new(backend.clone()),
        )
        .unwrap()
        .with_listener(Arc::new(RecordingListener {
            events: Arc::clone(&recorded),
            notify_tx: seen_tx,
        }));

        // 1. Pre-boot `set_menu` updates config in-place and validates before boot.
        assert!(matches!(
            plugin.set_menu(vec![TrayMenuItem::Action {
                id: " ".to_string(),
                label: "Bad".to_string(),
                enabled: true,
            }]),
            Err(TrayError::EmptyMenuItemId)
        ));
        assert_eq!(plugin.config().menu.len(), 1);
        plugin.set_menu(en_menu.clone()).unwrap();
        assert_eq!(plugin.config().menu, en_menu);

        // 2. Direct post-boot `plugin.set_menu(...)` updates both active backend instance and `plugin.config()`,
        //    and rolls back `plugin.config()` when validation or backend fails.
        {
            let direct_backend = StatefulMockTrayBackend::new();
            let mut direct_plugin = TrayPlugin::with_backend(
                TrayConfig::new("direct-tray").with_menu(en_menu.clone()),
                Box::new(direct_backend.clone()),
            )
            .unwrap();
            let mut lc = AppLifecycle::with_target_and_capacity(
                "DirectSetMenu",
                "dev.draki.directsetmenu",
                EngineKind::Gpui,
                TargetPlatform::Macos,
                8,
            );
            let ctx_slot = Arc::new(Mutex::new(None));
            let slot_clone = Arc::clone(&ctx_slot);
            lc.on_boot(move |ctx| {
                *slot_clone.lock().expect("ctx slot poisoned") = Some(ctx.clone());
                Ok(())
            });
            lc.boot().unwrap();
            let boot_ctx = ctx_slot.lock().expect("ctx slot poisoned").take().unwrap();
            direct_plugin.on_boot(&boot_ctx).unwrap();

            let ja_menu = vec![TrayMenuItem::Action {
                id: "toggle_launcher".to_string(),
                label: "Spark を表示".to_string(),
                enabled: true,
            }];
            direct_plugin.set_menu(ja_menu.clone()).unwrap();
            assert_eq!(direct_plugin.config().menu, ja_menu);

            direct_backend
                .fail_next_set_menu
                .store(true, Ordering::SeqCst);
            let err = direct_plugin
                .set_menu(Vec::new())
                .expect_err("backend failure must return Err");
            assert!(matches!(err, TrayError::BackendInitFailed(_)));
            assert_eq!(
                direct_plugin.config().menu,
                ja_menu,
                "failed backend set_menu must not overwrite stored config"
            );
        }

        // 3. End-to-end runtime localization via `"set-menu"` (and `"set_menu"`) over `AppLifecycle` + event dispatch!
        let mut host = AppLifecycle::with_target_and_capacity(
            "SparkTray",
            "dev.draki.spark.tray",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            32,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        assert!(backend.trigger_menu_click("toggle_launcher"));
        seen_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("initial click must reach listener");
        match cmd_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("initial click must reach AppHandle")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "menu_item_clicked");
                assert_eq!(
                    serde_json::from_str::<TrayEvent>(&pe.payload).unwrap(),
                    TrayEvent::MenuItemClicked {
                        id: "toggle_launcher".to_string(),
                    }
                );
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        // Dynamically switch locale to Simplified Chinese with a direct JSON array payload ("set-menu").
        let zh_menu = vec![
            TrayMenuItem::Action {
                id: "open_settings".to_string(),
                label: "偏好设置…".to_string(),
                enabled: true,
            },
            TrayMenuItem::Submenu {
                label: "语言".to_string(),
                items: vec![TrayMenuItem::Action {
                    id: "lang_zh".to_string(),
                    label: "简体中文".to_string(),
                    enabled: true,
                }],
            },
            TrayMenuItem::Separator,
            TrayMenuItem::Action {
                id: "quit".to_string(),
                label: "退出 Spark".to_string(),
                enabled: true,
            },
        ];
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SET_MENU_COMMAND,
            serde_json::to_string(&zh_menu).unwrap(),
        )));

        // Old item `toggle_launcher` was replaced; new items `open_settings` and nested `lang_zh` dispatch cleanly!
        assert!(!backend.trigger_menu_click("toggle_launcher"));
        assert!(backend.trigger_menu_click("open_settings"));
        assert!(backend.trigger_menu_click("lang_zh"));

        for expected_id in ["open_settings", "lang_zh"] {
            seen_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("localized click must reach listener");
            match cmd_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("localized click must reach AppHandle")
            {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "menu_item_clicked");
                    assert_eq!(
                        serde_json::from_str::<TrayEvent>(&pe.payload).unwrap(),
                        TrayEvent::MenuItemClicked {
                            id: expected_id.to_string(),
                        }
                    );
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
        }

        // Also supports `{"items": [...]}` wrapper and `"set_menu"` snake_case command alias.
        let wrapped_payload = serde_json::json!({
            "items": [
                { "kind": "action", "id": "quit", "label": "Quitter", "enabled": true }
            ]
        })
        .to_string();
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_menu",
            wrapped_payload,
        )));
        assert!(!backend.trigger_menu_click("open_settings"));
        assert!(backend.trigger_menu_click("quit"));
        seen_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let _ = cmd_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        // Outgoing tray events echoed back through `on_event` and unrelated plugins are safely ignored.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "menu_item_clicked",
            r#"{"kind":"menu_item_clicked","id":"quit"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "left_click",
            r#"{"kind":"left_click"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "other-plugin",
            SET_MENU_COMMAND,
            "not-json",
        )));
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // Invalid JSON or duplicate menu IDs emit structured `"error"` PluginEvents (preserving correlationId)
        // and leave the active menu intact!
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SET_MENU_COMMAND,
            r#"{"correlationId":"req-42","items":[{"kind":"action","id":"dup","label":"A","enabled":true},{"kind":"action","id":"dup","label":"B","enabled":true}]}"#,
        )));
        match cmd_rx
            .try_recv()
            .expect("duplicate menu ID must emit structured error event")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "error");
                let err_json: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(err_json["kind"].as_str(), Some(SET_MENU_COMMAND));
                assert_eq!(err_json["correlationId"].as_str(), Some("req-42"));
                assert!(
                    err_json["error"]
                        .as_str()
                        .unwrap()
                        .contains("duplicate tray menu item id `dup`")
                );
            }
            other => panic!("expected error AppCommand::Plugin, got {other:?}"),
        }

        // Previous French menu (`quit` = "Quitter") remains active after failed update.
        let history = backend
            .active_menus
            .lock()
            .expect("active menus mutex poisoned")
            .clone();
        assert_eq!(history.len(), 3);
        assert_eq!(
            history.last().unwrap(),
            &vec![TrayMenuItem::Action {
                id: "quit".to_string(),
                label: "Quitter".to_string(),
                enabled: true,
            }]
        );
    }

    #[test]
    fn runtime_set_tooltip_and_event_payload_helpers_validate_and_dispatch_cleanly() {
        #[derive(Clone)]
        struct TooltipMockBackend {
            tooltips: Arc<Mutex<Vec<Option<String>>>>,
            fail_next: Arc<AtomicBool>,
        }

        struct TooltipMockInstance {
            tooltips: Arc<Mutex<Vec<Option<String>>>>,
            fail_next: Arc<AtomicBool>,
        }

        impl TrayInstance for TooltipMockInstance {
            fn set_tooltip(&mut self, tooltip: Option<&str>) -> Result<(), TrayError> {
                if self.fail_next.swap(false, Ordering::SeqCst) {
                    return Err(TrayError::BackendInitFailed(
                        "os tooltip update failed".to_string(),
                    ));
                }
                self.tooltips
                    .lock()
                    .expect("tooltips mutex poisoned")
                    .push(tooltip.map(ToOwned::to_owned));
                Ok(())
            }
        }

        impl TrayBackend for TooltipMockBackend {
            fn create(&self, cfg: &TrayConfig) -> Result<CreatedTray, TrayError> {
                cfg.validate()?;
                self.tooltips
                    .lock()
                    .expect("tooltips mutex poisoned")
                    .push(cfg.tooltip.clone());
                let (_tx, rx) = flume::bounded(4);
                Ok(CreatedTray {
                    instance: Box::new(TooltipMockInstance {
                        tooltips: Arc::clone(&self.tooltips),
                        fail_next: Arc::clone(&self.fail_next),
                    }),
                    event_source: Box::new(ChannelTrayEventSource::new(rx)),
                })
            }
        }

        // Typed payload helpers validate menus and serialize canonical JSON.
        let valid_items = vec![TrayMenuItem::Action {
            id: "open".to_string(),
            label: "Open Spark".to_string(),
            enabled: true,
        }];
        let menu_payload = TrayPlugin::set_menu_event_payload(&valid_items)
            .expect("valid menu payload serializes");
        assert_eq!(parse_set_menu_payload(&menu_payload).unwrap(), valid_items);

        let dup_items = vec![
            TrayMenuItem::Action {
                id: "dup".to_string(),
                label: "One".to_string(),
                enabled: true,
            },
            TrayMenuItem::Action {
                id: "dup".to_string(),
                label: "Two".to_string(),
                enabled: true,
            },
        ];
        assert!(matches!(
            TrayPlugin::set_menu_event_payload(&dup_items),
            Err(TrayError::DuplicateMenuItemId { ref id }) if id == "dup"
        ));

        let tooltip_set_payload = TrayPlugin::set_tooltip_event_payload(Some("Spark — Ready"));
        assert_eq!(tooltip_set_payload, r#"{"tooltip":"Spark — Ready"}"#);
        assert_eq!(
            parse_set_tooltip_payload(&tooltip_set_payload).unwrap(),
            Some("Spark — Ready".to_string())
        );

        let tooltip_clear_payload = TrayPlugin::set_tooltip_event_payload(None);
        assert_eq!(tooltip_clear_payload, r#"{"tooltip":null}"#);
        assert_eq!(
            parse_set_tooltip_payload(&tooltip_clear_payload).unwrap(),
            None
        );

        // Pre-boot direct `set_tooltip` updates config.
        let backend = TooltipMockBackend {
            tooltips: Arc::new(Mutex::new(Vec::new())),
            fail_next: Arc::new(AtomicBool::new(false)),
        };
        let mut plugin =
            TrayPlugin::with_backend(TrayConfig::new("spark-tip"), Box::new(backend.clone()))
                .unwrap();
        plugin
            .set_tooltip(Some("Initial Tooltip".to_string()))
            .unwrap();
        assert_eq!(plugin.config().tooltip.as_deref(), Some("Initial Tooltip"));

        // Post-boot `"set-tooltip"` and `"set_tooltip"` events update active backend, clear on null,
        // and emit structured errors (with correlationId) on malformed payloads or backend errors.
        let mut host = AppLifecycle::with_target_and_capacity(
            "SparkTip",
            "dev.draki.spark.tip",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SET_TOOLTIP_COMMAND,
            tooltip_set_payload,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_tooltip",
            r#""Direct String""#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SET_TOOLTIP_COMMAND,
            tooltip_clear_payload,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_tooltip",
            "null",
        )));

        assert_eq!(
            *backend.tooltips.lock().expect("tooltips mutex poisoned"),
            vec![
                Some("Initial Tooltip".to_string()),
                Some("Spark — Ready".to_string()),
                Some("Direct String".to_string()),
                None,
                None,
            ]
        );
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // Direct parser rejection coverage for all invalid payload shapes.
        for (raw, expected_substr) in [
            ("{not-json", "invalid `set-tooltip` JSON payload"),
            (
                "42",
                "expected {\"tooltip\": string | null}, string, or null",
            ),
            (
                "[]",
                "expected {\"tooltip\": string | null}, string, or null",
            ),
            (
                r#"{"tooltip":123}"#,
                "expected `tooltip` to be a string or null",
            ),
        ] {
            let err =
                parse_set_tooltip_payload(raw).expect_err("malformed tooltip payload must fail");
            assert!(
                err.contains(expected_substr),
                "expected `{expected_substr}` for `{raw}`, got `{err}`"
            );
        }

        // Missing `tooltip` field in JSON object is rejected and preserves correlationId.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SET_TOOLTIP_COMMAND,
            r#"{"correlationId":"tip-99"}"#,
        )));
        match cmd_rx
            .try_recv()
            .expect("missing tooltip field must emit structured error")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "error");
                let err_json: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(err_json["kind"].as_str(), Some(SET_TOOLTIP_COMMAND));
                assert_eq!(err_json["correlationId"].as_str(), Some("tip-99"));
                assert!(
                    err_json["error"]
                        .as_str()
                        .unwrap()
                        .contains("expected `tooltip` to be a string or null")
                );
            }
            other => panic!("expected error AppCommand::Plugin, got {other:?}"),
        }

        // Backend failure emits error, preserves kind and correlationId, and leaves history unchanged.
        let before_len = backend
            .tooltips
            .lock()
            .expect("tooltips mutex poisoned")
            .len();
        backend.fail_next.store(true, Ordering::SeqCst);
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SET_TOOLTIP_COMMAND,
            r#"{"correlationId":"tip-100","tooltip":"Will Fail"}"#,
        )));
        match cmd_rx
            .try_recv()
            .expect("backend failure must emit structured error")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "error");
                let err_json: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(err_json["kind"].as_str(), Some(SET_TOOLTIP_COMMAND));
                assert_eq!(err_json["correlationId"].as_str(), Some("tip-100"));
                assert!(
                    err_json["error"]
                        .as_str()
                        .unwrap()
                        .contains("os tooltip update failed")
                );
            }
            other => panic!("expected error AppCommand::Plugin, got {other:?}"),
        }
        assert_eq!(
            backend
                .tooltips
                .lock()
                .expect("tooltips mutex poisoned")
                .len(),
            before_len,
            "failed tooltip update must not append to backend history"
        );

        // Direct post-boot `set_tooltip` preserves `config.tooltip` when the backend rejects the update.
        {
            let direct_backend = TooltipMockBackend {
                tooltips: Arc::new(Mutex::new(Vec::new())),
                fail_next: Arc::new(AtomicBool::new(false)),
            };
            let mut direct_plugin = TrayPlugin::with_backend(
                TrayConfig::new("direct-tip").with_tooltip("Stable"),
                Box::new(direct_backend.clone()),
            )
            .unwrap();
            let mut lc = AppLifecycle::with_target_and_capacity(
                "DirectTip",
                "dev.draki.directtip",
                EngineKind::Gpui,
                TargetPlatform::Macos,
                4,
            );
            let ctx_slot = Arc::new(Mutex::new(None));
            let slot_clone = Arc::clone(&ctx_slot);
            lc.on_boot(move |ctx| {
                *slot_clone.lock().expect("ctx slot poisoned") = Some(ctx.clone());
                Ok(())
            });
            lc.boot().unwrap();
            let boot_ctx = ctx_slot.lock().expect("ctx slot poisoned").take().unwrap();
            direct_plugin.on_boot(&boot_ctx).unwrap();

            direct_backend.fail_next.store(true, Ordering::SeqCst);
            let err = direct_plugin
                .set_tooltip(Some("Broken".to_string()))
                .expect_err("backend failure must propagate");
            assert!(matches!(err, TrayError::BackendInitFailed(_)));
            assert_eq!(
                direct_plugin.config().tooltip.as_deref(),
                Some("Stable"),
                "failed backend set_tooltip must not overwrite stored config"
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn mock_io_routes_new_journals_updates_and_gates_simulated_clicks() {
        use draki_runtime::mock_io::{MockIoHub, install_scoped};

        let hub = Arc::new(MockIoHub::new());
        {
            let _guard = install_scoped(Arc::clone(&hub));

            let cfg = TrayConfig::new("mock-tray")
                .with_tooltip("Initial Tip")
                .with_menu(vec![TrayMenuItem::Action {
                    id: "open".to_string(),
                    label: "Open".to_string(),
                    enabled: true,
                }]);
            let plugin = TrayPlugin::new(cfg).expect("create mock tray plugin");
            assert_eq!(plugin.supported_targets(), ALL_TARGETS);
            assert_eq!(plugin.supported_engines(), NATIVE_GUI_ENGINES);

            let mut host = AppLifecycle::with_target_and_capacity(
                "MockTray",
                "dev.draki.mocktray",
                EngineKind::Iced,
                TargetPlatform::Wasm,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(plugin)
                .expect("mock tray must register on ALL_TARGETS");
            host.boot().expect("boot mock tray");

            // Runtime tooltip and menu updates journal into MockIoHub.
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                SET_TOOLTIP_COMMAND,
                TrayPlugin::set_tooltip_event_payload(Some("Updated Tip")),
            )));
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                SET_MENU_COMMAND,
                TrayPlugin::set_menu_event_payload(&[TrayMenuItem::Action {
                    id: "quit".to_string(),
                    label: "Quit".to_string(),
                    enabled: true,
                }])
                .unwrap(),
            )));

            // Simulated clicks and menu clicks emit exact TrayEvent plugin events.
            for (payload, expected_kind, expected_event) in [
                ("left_click", "left_click", TrayEvent::LeftClick),
                (
                    r#"{"kind":"right_click"}"#,
                    "right_click",
                    TrayEvent::RightClick,
                ),
                (r#""double_click""#, "double_click", TrayEvent::DoubleClick),
            ] {
                host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "simulate_click",
                    payload,
                )));
                match rx.try_recv().expect("expected simulated click event") {
                    AppCommand::Plugin(pe) => {
                        assert_eq!(pe.plugin, PLUGIN_NAME);
                        assert_eq!(pe.kind, expected_kind);
                        assert_eq!(
                            serde_json::from_str::<TrayEvent>(&pe.payload).unwrap(),
                            expected_event
                        );
                    }
                    other => panic!("expected AppCommand::Plugin, got {other:?}"),
                }
            }

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "simulate_menu_click",
                r#"{"id":"quit"}"#,
            )));
            match rx.try_recv().expect("expected simulated menu click event") {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "menu_item_clicked");
                    assert_eq!(
                        serde_json::from_str::<TrayEvent>(&pe.payload).unwrap(),
                        TrayEvent::MenuItemClicked {
                            id: "quit".to_string()
                        }
                    );
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
        }

        let snap = hub.tray_snapshot();
        assert_eq!(snap.tooltip.as_deref(), Some("Updated Tip"));
        assert_eq!(snap.menu_updates.len(), 2);
        let journal = hub.journal();
        assert_eq!(journal.len(), 4);
        assert_eq!(
            journal.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
        assert_eq!(
            journal.iter().map(|e| e.op.as_str()).collect::<Vec<_>>(),
            vec!["set_tooltip", "update_menu", "set_tooltip", "update_menu"]
        );

        // When mock_io is inactive, simulate_click and simulate_menu_click are ignored.
        let plugin = TrayPlugin::with_backend(
            TrayConfig::new("inmem"),
            Box::new(InMemoryTrayBackend::new()),
        )
        .unwrap();
        let mut host = AppLifecycle::with_target_and_capacity(
            "NoMockTray",
            "dev.draki.nomocktray",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "simulate_click",
            "left_click",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "simulate_menu_click",
            "quit",
        )));
        assert_eq!(
            rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );
    }
}
