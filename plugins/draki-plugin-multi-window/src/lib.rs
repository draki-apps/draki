//! Multi-window lifecycle, routing, registry, and cross-window messaging plugin for Draki.

mod error;
mod manager;
mod registry;
mod spec;
mod web;

use std::sync::Arc;

use draki_runtime::{
    ALL_TARGETS, BootContext, DrakiPlugin, EngineKind, GUI_ENGINES, PRIMARY_WINDOW_LABEL,
    PluginError, PluginEvent, SystemEvent, TargetPlatform, WindowHandleRef, WindowOpenOptions,
    json_escape_string, parse_plugin_result_payload,
};
use serde::Deserialize;

pub use error::MultiWindowError;
pub use manager::MultiWindowManager;
pub use registry::WindowRegistry;
pub use spec::{
    ClosePolicy, DEFAULT_MAX_WINDOWS, DummyMultiWindowEventListener, MAX_WINDOW_DIMENSION,
    MAX_WINDOW_POSITION, MAX_WINDOW_TITLE_CHARS, MIN_WINDOW_DIMENSION, MultiWindowConfig,
    MultiWindowEvent, MultiWindowEventListener, WindowInfo, WindowMessage, sanitize_window_title,
    validate_dimensions, validate_label, validate_open_options, validate_position, validate_route,
    validate_secondary_label, validate_topic,
};
pub use web::{DEFAULT_WEB_LOG_CAPACITY, WebMultiWindowBridge, WebPopupRecord};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "multi-window";

#[derive(Deserialize)]
struct LabelPayload {
    label: String,
}

#[derive(Deserialize)]
struct NavigatePayload {
    label: String,
    route: String,
}

#[derive(Deserialize)]
struct TitlePayload {
    label: String,
    title: String,
}

#[derive(Deserialize)]
struct SizePayload {
    label: String,
    width: f32,
    height: f32,
}

#[derive(Deserialize)]
struct PositionPayload {
    label: String,
    x: f32,
    y: f32,
}

#[derive(Deserialize)]
struct BoolLabelPayload {
    label: String,
    value: bool,
}

#[derive(Deserialize)]
struct BroadcastPayload {
    #[serde(default = "default_sender")]
    from: String,
    topic: String,
    #[serde(default)]
    payload: String,
}

#[derive(Deserialize)]
struct SendMessagePayload {
    #[serde(default = "default_sender")]
    from: String,
    to: String,
    topic: String,
    #[serde(default)]
    payload: String,
}

fn default_sender() -> String {
    PRIMARY_WINDOW_LABEL.to_string()
}

/// Desktop plugin coordinating multiple named Draki windows, close policies, and cross-window messaging.
pub struct MultiWindowPlugin {
    config: MultiWindowConfig,
    registry: WindowRegistry,
    listener: Arc<dyn MultiWindowEventListener>,
    manager: Option<MultiWindowManager>,
    web_bridge: Option<WebMultiWindowBridge>,
}

impl Default for MultiWindowPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiWindowPlugin {
    /// Creates a multi-window plugin with default configuration (`max_windows = 16`, `ExitOnPrimaryClose`).
    pub fn new() -> Self {
        let config = MultiWindowConfig::default();
        let registry = WindowRegistry::new(config.max_windows);
        Self {
            config,
            registry,
            listener: Arc::new(DummyMultiWindowEventListener),
            manager: None,
            web_bridge: None,
        }
    }

    /// Creates a multi-window plugin after validating `config`.
    pub fn with_config(config: MultiWindowConfig) -> Result<Self, MultiWindowError> {
        config.validate()?;
        let registry = WindowRegistry::new(config.max_windows);
        Ok(Self {
            config,
            registry,
            listener: Arc::new(DummyMultiWindowEventListener),
            manager: None,
            web_bridge: None,
        })
    }

    /// Routes web open/focus/close/broadcast commands through `bridge`.
    ///
    /// On [`TargetPlatform::Wasm`], a bridge is installed automatically
    /// during boot when one was not configured.
    pub fn with_web_bridge(mut self, bridge: WebMultiWindowBridge) -> Self {
        self.web_bridge = Some(bridge);
        self
    }

    /// Returns the web bridge used after boot, if web multi-window routing is active.
    pub fn web_bridge(&self) -> Option<&WebMultiWindowBridge> {
        self.web_bridge.as_ref()
    }

    /// Attaches a [`MultiWindowEventListener`] observing window lifecycle and cross-window messages.
    pub fn with_listener(mut self, listener: Arc<dyn MultiWindowEventListener>) -> Self {
        self.listener = listener;
        self
    }

    pub fn config(&self) -> &MultiWindowConfig {
        &self.config
    }

    /// Returns a cloneable live [`WindowRegistry`] handle.
    pub fn registry(&self) -> WindowRegistry {
        self.registry.clone()
    }

    /// Returns a cloneable [`MultiWindowManager`] once the plugin has booted.
    pub fn manager(&self) -> Result<MultiWindowManager, MultiWindowError> {
        self.manager.clone().ok_or(MultiWindowError::NotBooted)
    }

    fn ensure_web_bridge(&mut self, ctx: &BootContext) {
        if self.web_bridge.is_some() {
            return;
        }
        let use_web = ctx.target() == TargetPlatform::Wasm;
        if !use_web {
            return;
        }
        let raw_channel = format!("draki:multi-window:{}", ctx.app_id());
        let channel = if raw_channel.trim().is_empty()
            || raw_channel.trim() != raw_channel
            || raw_channel.chars().any(char::is_control)
        {
            "draki:multi-window".to_string()
        } else {
            raw_channel
        };
        self.web_bridge = Some(
            WebMultiWindowBridge::new()
                .with_channel_name(channel)
                .unwrap_or_else(|_| WebMultiWindowBridge::new()),
        );
    }

    fn handle_window_closed(&mut self, ctx: &BootContext, window_id: &str) {
        if self.registry.remove(window_id).is_none() {
            return;
        }
        self.listener.on_window_event(&MultiWindowEvent::Closed {
            label: window_id.to_string(),
        });

        match self.config.close_policy {
            ClosePolicy::ExitOnPrimaryClose => {
                if window_id == PRIMARY_WINDOW_LABEL {
                    if let Some(manager) = &self.manager {
                        let _ = manager.close_all_secondary();
                    }
                    let _ = ctx.handle().exit();
                } else if self.registry.is_empty() {
                    let _ = ctx.handle().exit();
                }
            }
            ClosePolicy::ExitWhenAllClosed => {
                if self.registry.is_empty() {
                    let _ = ctx.handle().exit();
                }
            }
            ClosePolicy::KeepAlive => {}
        }
    }

    fn handle_plugin_command(&self, ctx: &BootContext, event: &PluginEvent) {
        // Ignore outbound notification/result events to prevent loopback recursion.
        if event.kind.ends_with("_result")
            || matches!(
                event.kind.as_str(),
                "error" | "message" | "opened" | "closed" | "focused" | "ready"
            )
        {
            return;
        }

        let manager = self.manager.clone().unwrap_or_else(|| {
            MultiWindowManager::with_listener(
                ctx.handle().clone(),
                self.registry.clone(),
                Arc::clone(&self.listener),
            )
        });

        let outcome = dispatch_plugin_command(
            &manager,
            &event.kind,
            &event.payload,
            self.web_bridge.as_ref(),
        );
        match outcome {
            Ok(Some((result_kind, result_payload))) => {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, result_kind, result_payload);
            }
            Ok(None) => {}
            Err(err) => {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "error", err.to_string());
            }
        }
    }
}

fn parse_label_arg(raw: &str) -> Result<String, MultiWindowError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: LabelPayload = serde_json::from_str(trimmed)
            .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
        return Ok(parsed.label);
    }
    if trimmed.starts_with('"') {
        let decoded = parse_plugin_result_payload(trimmed);
        let roundtrip = format!("\"{}\"", json_escape_string(&decoded));
        if roundtrip == trimmed {
            return Ok(decoded);
        }
        let parsed: String = serde_json::from_str(trimmed)
            .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
        return Ok(parsed);
    }
    Ok(trimmed.to_string())
}

fn json_string(value: &str) -> String {
    format!("\"{}\"", json_escape_string(value))
}

fn mirror_web(
    bridge: Option<&WebMultiWindowBridge>,
    op: impl FnOnce(&WebMultiWindowBridge) -> Result<(), MultiWindowError>,
) -> Result<(), MultiWindowError> {
    if let Some(bridge) = bridge {
        op(bridge)?;
    }
    Ok(())
}

fn dispatch_plugin_command(
    manager: &MultiWindowManager,
    kind: &str,
    payload: &str,
    bridge: Option<&WebMultiWindowBridge>,
) -> Result<Option<(&'static str, String)>, MultiWindowError> {
    match kind {
        "open" => {
            let opts: WindowOpenOptions = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let (info, created_new) = manager.open_with_outcome(opts.clone())?;
            if created_new {
                if let Err(err) = mirror_web(bridge, |bridge| bridge.open_popup(&opts).map(|_| ()))
                {
                    let _ = manager.close(&info.label);
                    let _ = manager.registry().remove(&info.label);
                    return Err(err);
                }
            } else {
                mirror_web(bridge, |bridge| bridge.focus_popup(&info.label))?;
            }
            Ok(Some(("open_result", json_string(&info.label))))
        }
        "close" => {
            let label = parse_label_arg(payload)?;
            manager.close(&label)?;
            mirror_web(bridge, |bridge| bridge.close_popup(&label))?;
            Ok(Some(("close_result", json_string(&label))))
        }
        "close_all" => {
            let labels = manager.registry().secondary_labels();
            let closed = manager.close_all_secondary()?;
            mirror_web(bridge, |bridge| {
                for label in &labels {
                    bridge.close_popup(label)?;
                }
                Ok(())
            })?;
            Ok(Some(("close_all_result", json_string(&closed.to_string()))))
        }
        "focus" => {
            let label = parse_label_arg(payload)?;
            manager.focus(&label)?;
            mirror_web(bridge, |bridge| bridge.focus_popup(&label))?;
            Ok(Some(("focus_result", json_string(&label))))
        }
        "navigate" => {
            let req: NavigatePayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let info = manager.navigate(&req.label, &req.route)?;
            Ok(Some(("navigate_result", json_string(&info.route))))
        }
        "set_title" => {
            let req: TitlePayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let info = manager.set_title(&req.label, req.title)?;
            Ok(Some((
                "set_title_result",
                json_string(info.title.as_deref().unwrap_or("")),
            )))
        }
        "set_size" => {
            let req: SizePayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let info = manager.set_size(&req.label, req.width, req.height)?;
            Ok(Some((
                "set_size_result",
                json_string(&format!(
                    "{}x{}",
                    info.width.round() as i32,
                    info.height.round() as i32
                )),
            )))
        }
        "set_position" => {
            let req: PositionPayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let _ = manager.set_position(&req.label, req.x, req.y)?;
            Ok(Some(("set_position_result", json_string(&req.label))))
        }
        "set_visible" => {
            let req: BoolLabelPayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            manager.set_visible(&req.label, req.value)?;
            Ok(Some(("set_visible_result", json_string(&req.label))))
        }
        "set_always_on_top" => {
            let req: BoolLabelPayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let _ = manager.set_always_on_top(&req.label, req.value)?;
            Ok(Some(("set_always_on_top_result", json_string(&req.label))))
        }
        "set_decorations" => {
            let req: BoolLabelPayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let _ = manager.set_decorations(&req.label, req.value)?;
            Ok(Some(("set_decorations_result", json_string(&req.label))))
        }
        "set_minimized" => {
            let req: BoolLabelPayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            manager.set_minimized(&req.label, req.value)?;
            Ok(Some(("set_minimized_result", json_string(&req.label))))
        }
        "set_maximized" => {
            let req: BoolLabelPayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            manager.set_maximized(&req.label, req.value)?;
            Ok(Some(("set_maximized_result", json_string(&req.label))))
        }
        "broadcast" => {
            let req: BroadcastPayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let message = manager.broadcast(req.from, req.topic, req.payload)?;
            mirror_web(bridge, |bridge| bridge.post_message(&message))?;
            Ok(None)
        }
        "send_message" => {
            let req: SendMessagePayload = serde_json::from_str(payload)
                .map_err(|err| MultiWindowError::InvalidPayload(err.to_string()))?;
            let message = manager.send_message(req.from, &req.to, req.topic, req.payload)?;
            mirror_web(bridge, |bridge| bridge.post_message(&message))?;
            Ok(None)
        }
        "list" => {
            let labels = manager.registry().labels().join(",");
            Ok(Some(("list_result", json_string(&labels))))
        }
        "count" => {
            let count = manager.count().to_string();
            Ok(Some(("count_result", json_string(&count))))
        }
        _ => Ok(None),
    }
}

impl DrakiPlugin for MultiWindowPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        if self.manager.is_some() {
            return Ok(());
        }
        self.config
            .validate()
            .map_err(|err| PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            })?;
        self.ensure_web_bridge(ctx);
        self.registry.ensure_primary();
        let manager = MultiWindowManager::with_listener(
            ctx.handle().clone(),
            self.registry.clone(),
            Arc::clone(&self.listener),
        );
        let mut opened_labels: Vec<String> = Vec::with_capacity(self.config.initial_windows.len());
        for window in &self.config.initial_windows {
            match manager.open(window.clone()) {
                Ok(info) => {
                    if let Some(bridge) = &self.web_bridge
                        && let Err(err) = bridge.open_popup(window)
                    {
                        for label in opened_labels.iter().rev() {
                            let _ = manager.close(label);
                        }
                        let _ = manager.close(&info.label);
                        self.registry.clear();
                        return Err(PluginError::InitFailed {
                            plugin: PLUGIN_NAME,
                            message: err.to_string(),
                        });
                    }
                    opened_labels.push(info.label);
                }
                Err(err) => {
                    for label in opened_labels.iter().rev() {
                        let _ = manager.close(label);
                    }
                    self.registry.clear();
                    return Err(PluginError::InitFailed {
                        plugin: PLUGIN_NAME,
                        message: err.to_string(),
                    });
                }
            }
        }
        self.manager = Some(manager);
        Ok(())
    }

    fn on_window_ready(
        &mut self,
        _ctx: &BootContext,
        window: &WindowHandleRef<'_>,
    ) -> Result<(), PluginError> {
        let label = window.window_id();
        if self.registry.mark_ready(label).is_some() {
            self.listener.on_window_event(&MultiWindowEvent::Ready {
                label: label.to_string(),
            });
        }
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        match event {
            SystemEvent::WindowClosed { window_id } => {
                self.handle_window_closed(ctx, window_id);
            }
            SystemEvent::WindowFocused { window_id } => {
                if self.registry.mark_focused(window_id) {
                    self.listener.on_window_event(&MultiWindowEvent::Focused {
                        label: window_id.clone(),
                    });
                }
            }
            SystemEvent::WindowBlurred { window_id } => {
                let _ = self.registry.mark_blurred(window_id);
            }
            SystemEvent::Plugin(plugin_event) if plugin_event.plugin == PLUGIN_NAME => {
                self.handle_plugin_command(ctx, plugin_event);
            }
            _ => {}
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.manager = None;
        self.registry.clear();
    }
}

impl Drop for MultiWindowPlugin {
    fn drop(&mut self) {
        self.manager = None;
        self.registry.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use draki_runtime::sync::lock_or_recover;
    use draki_runtime::{
        AppCommand, AppLifecycle, CommandTryRecvError, EngineKind, Location, WindowCommand,
    };

    use super::*;

    struct RecordingListener(Arc<Mutex<Vec<MultiWindowEvent>>>);

    impl MultiWindowEventListener for RecordingListener {
        fn on_window_event(&self, event: &MultiWindowEvent) {
            lock_or_recover(&self.0).push(event.clone());
        }
    }

    #[test]
    fn validation_rejects_bad_labels_routes_dimensions_positions_and_config_limits() {
        for bad_label in ["", "   ", "main ", "bad label", "a/b", "a:b", "a\nb"] {
            assert!(
                matches!(
                    validate_label(bad_label),
                    Err(MultiWindowError::InvalidLabel { .. })
                ),
                "expected InvalidLabel for {bad_label:?}"
            );
        }
        assert!(matches!(
            validate_label(&"a".repeat(65)),
            Err(MultiWindowError::InvalidLabel { .. })
        ));
        assert_eq!(
            validate_label("inspector-1_a.b").unwrap(),
            "inspector-1_a.b"
        );

        assert!(matches!(
            validate_secondary_label("main"),
            Err(MultiWindowError::ReservedPrimaryLabel)
        ));

        for bad_route in ["", "   ", "settings", "/bad\nroute"] {
            assert!(
                matches!(
                    validate_route(bad_route),
                    Err(MultiWindowError::InvalidRoute { .. })
                ),
                "expected InvalidRoute for {bad_route:?}"
            );
        }
        assert_eq!(
            validate_route("/settings?tab=1").unwrap(),
            "/settings?tab=1"
        );

        assert!(matches!(
            validate_open_options(&WindowOpenOptions::new("w1").size(0.0, 500.0)),
            Err(MultiWindowError::InvalidDimensions { .. })
        ));
        assert!(matches!(
            validate_open_options(&WindowOpenOptions::new("w1").size(500.0, f32::NAN)),
            Err(MultiWindowError::InvalidDimensions { .. })
        ));
        assert!(matches!(
            validate_open_options(&WindowOpenOptions::new("w1").position(f32::INFINITY, 10.0)),
            Err(MultiWindowError::InvalidPosition { .. })
        ));
        assert!(matches!(
            validate_open_options(&WindowOpenOptions {
                x: Some(10.0),
                y: None,
                ..WindowOpenOptions::new("w1")
            }),
            Err(MultiWindowError::IncompletePosition)
        ));
        assert!(matches!(
            validate_open_options(&WindowOpenOptions::new("w1").min_size(-10.0, 200.0)),
            Err(MultiWindowError::InvalidMinSize { .. })
        ));

        assert!(matches!(
            MultiWindowPlugin::with_config(MultiWindowConfig::new().with_max_windows(0)),
            Err(MultiWindowError::InvalidMaxWindows { max: 0 })
        ));

        let dup_cfg = MultiWindowConfig::new()
            .with_initial_window(WindowOpenOptions::new("notes"))
            .with_initial_window(WindowOpenOptions::new("notes"));
        assert!(matches!(
            MultiWindowPlugin::with_config(dup_cfg),
            Err(MultiWindowError::DuplicateWindow { ref label }) if label == "notes"
        ));

        let over_limit = MultiWindowConfig::new()
            .with_max_windows(2)
            .with_initial_window(WindowOpenOptions::new("a"))
            .with_initial_window(WindowOpenOptions::new("b"));
        assert!(matches!(
            MultiWindowPlugin::with_config(over_limit),
            Err(MultiWindowError::MaxWindowsReached { max: 2 })
        ));
    }

    #[test]
    fn opens_secondary_windows_enforces_limits_and_supports_focus_if_exists_and_rollback() {
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let cfg = MultiWindowConfig::new()
            .with_max_windows(3)
            .with_initial_window(
                WindowOpenOptions::new("inspector")
                    .route("/inspector")
                    .title("Inspector")
                    .size(480.0, 640.0),
            );
        let plugin = MultiWindowPlugin::with_config(cfg)
            .expect("valid config")
            .with_listener(Arc::new(RecordingListener(Arc::clone(&recorded))));
        let registry = plugin.registry();

        let mut host = AppLifecycle::with_target_and_capacity(
            "Studio",
            "dev.draki.studio",
            EngineKind::Iced,
            TargetPlatform::Linux,
            16,
        );
        let rx = host.command_receiver();
        let handle = host.handle();
        host.register_plugin(plugin).expect("register plugin");
        host.boot().expect("boot opens initial window");

        assert_eq!(registry.labels(), vec!["inspector", "main"]);
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Open(
                WindowOpenOptions::new("inspector")
                    .route("/inspector")
                    .title("Inspector")
                    .size(480.0, 640.0)
            ))
        );

        let manager = MultiWindowManager::with_listener(
            handle.clone(),
            registry.clone(),
            Arc::new(RecordingListener(Arc::clone(&recorded))),
        );

        // Duplicate without focus_if_exists is rejected.
        assert!(matches!(
            manager.open(WindowOpenOptions::new("inspector").route("/settings")),
            Err(MultiWindowError::DuplicateWindow { ref label }) if label == "inspector"
        ));

        // Duplicate WITH focus_if_exists focuses and navigates existing window.
        let focused = manager
            .open(
                WindowOpenOptions::new("inspector")
                    .route("/settings")
                    .focus_if_exists(true),
            )
            .expect("focus_if_exists must succeed");
        assert_eq!(focused.route, "/settings");
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::for_window("inspector", WindowCommand::Focus))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::NavigateWindow {
                label: "inspector".to_string(),
                location: Location::parse("/settings"),
            })
        );

        // Opening third window hits max_windows = 3; fourth must fail.
        manager
            .open(WindowOpenOptions::new("preview").route("/preview"))
            .expect("third window fits max_windows=3");
        let _ = rx.try_recv().unwrap();
        assert!(matches!(
            manager.open(WindowOpenOptions::new("overflow")),
            Err(MultiWindowError::MaxWindowsReached { max: 3 })
        ));

        // Window ready, focused, and closed lifecycle events keep registry synchronized.
        host.notify_window_ready(&WindowHandleRef::headless("inspector"))
            .unwrap();
        assert!(registry.get("inspector").unwrap().ready);

        host.dispatch_event(&SystemEvent::WindowFocused {
            window_id: "preview".to_string(),
        });
        assert_eq!(registry.focused_label().as_deref(), Some("preview"));
        assert!(registry.get("preview").unwrap().focused);
        assert!(!registry.get("main").unwrap().focused);

        host.dispatch_event(&SystemEvent::WindowClosed {
            window_id: "preview".to_string(),
        });
        assert!(!registry.exists("preview"));
        assert_eq!(registry.len(), 2);
        assert_eq!(registry.focused_label(), None);

        let emitted = lock_or_recover(&recorded).clone();
        assert_eq!(
            emitted,
            vec![
                MultiWindowEvent::Opened {
                    label: "inspector".to_string(),
                    route: "/inspector".to_string(),
                },
                MultiWindowEvent::Navigated {
                    label: "inspector".to_string(),
                    route: "/settings".to_string(),
                },
                MultiWindowEvent::Opened {
                    label: "preview".to_string(),
                    route: "/preview".to_string(),
                },
                MultiWindowEvent::Ready {
                    label: "inspector".to_string(),
                },
                MultiWindowEvent::Focused {
                    label: "preview".to_string(),
                },
                MultiWindowEvent::Closed {
                    label: "preview".to_string(),
                },
            ]
        );

        // Command queue full during open must roll back registry reservation cleanly.
        let tiny_host = AppLifecycle::with_target_and_capacity(
            "Tiny",
            "dev.draki.tiny",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            1,
        );
        let _tiny_rx = tiny_host.command_receiver();
        let tiny_reg = WindowRegistry::new(4);
        tiny_reg.ensure_primary();
        let tiny_mgr = MultiWindowManager::new(tiny_host.handle(), tiny_reg.clone());
        tiny_mgr
            .open(WindowOpenOptions::new("first"))
            .expect("first fits capacity 1");
        assert!(matches!(
            tiny_mgr.open(WindowOpenOptions::new("second")),
            Err(MultiWindowError::CommandDispatch(
                PluginError::CommandQueueFull
            ))
        ));
        assert!(
            !tiny_reg.exists("second"),
            "failed open command must roll back registry reservation"
        );
    }

    #[test]
    fn close_policies_control_exit_and_secondary_teardown() {
        // 1. ExitOnPrimaryClose: closing primary closes secondary windows and exits.
        {
            let plugin = MultiWindowPlugin::with_config(
                MultiWindowConfig::new()
                    .with_close_policy(ClosePolicy::ExitOnPrimaryClose)
                    .with_initial_window(WindowOpenOptions::new("tools")),
            )
            .unwrap();
            let mut host = AppLifecycle::with_target_and_capacity(
                "PrimaryExit",
                "dev.draki.primary",
                EngineKind::Iced,
                TargetPlatform::Linux,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(plugin).unwrap();
            host.boot().unwrap();
            let _ = rx.try_recv().unwrap(); // Open("tools")

            host.dispatch_event(&SystemEvent::WindowClosed {
                window_id: "main".to_string(),
            });
            let cmds: Vec<AppCommand> = rx.try_iter().collect();
            assert_eq!(
                cmds,
                vec![
                    AppCommand::Window(WindowCommand::for_window("tools", WindowCommand::Close)),
                    AppCommand::Exit,
                ]
            );
        }

        // 2. ExitWhenAllClosed: closing primary keeps running while secondary stays open,
        // then exits once the last secondary closes.
        {
            let plugin = MultiWindowPlugin::with_config(
                MultiWindowConfig::new()
                    .with_close_policy(ClosePolicy::ExitWhenAllClosed)
                    .with_initial_window(WindowOpenOptions::new("editor")),
            )
            .unwrap();
            let mut host = AppLifecycle::with_target_and_capacity(
                "AllClosedExit",
                "dev.draki.allclosed",
                EngineKind::Gpui,
                TargetPlatform::Macos,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(plugin).unwrap();
            host.boot().unwrap();
            let _ = rx.try_recv().unwrap();

            host.dispatch_event(&SystemEvent::WindowClosed {
                window_id: "main".to_string(),
            });
            assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

            host.dispatch_event(&SystemEvent::WindowClosed {
                window_id: "editor".to_string(),
            });
            assert_eq!(rx.try_recv().unwrap(), AppCommand::Exit);
        }

        // 3. KeepAlive: never exits even after all windows close.
        {
            let plugin = MultiWindowPlugin::with_config(
                MultiWindowConfig::new().with_close_policy(ClosePolicy::KeepAlive),
            )
            .unwrap();
            let mut host = AppLifecycle::with_target_and_capacity(
                "TrayDaemon",
                "dev.draki.daemon",
                EngineKind::Iced,
                TargetPlatform::Windows,
                8,
            );
            let rx = host.command_receiver();
            host.register_plugin(plugin).unwrap();
            host.boot().unwrap();

            host.dispatch_event(&SystemEvent::WindowClosed {
                window_id: "main".to_string(),
            });
            assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
        }
    }

    #[test]
    fn plugin_event_bus_handles_open_navigate_title_message_list_count_close_and_errors() {
        let mut host = AppLifecycle::with_target_and_capacity(
            "BusApp",
            "dev.draki.bus",
            EngineKind::Iced,
            TargetPlatform::Linux,
            32,
        );
        let rx = host.command_receiver();
        let plugin = MultiWindowPlugin::new();
        let registry = plugin.registry();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "open",
            r#"{"label":"notes","route":"/notes","title":"Scratchpad","width":640,"height":480}"#,
        )));
        assert!(registry.exists("notes"));
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Open(
                WindowOpenOptions::new("notes")
                    .route("/notes")
                    .title("Scratchpad")
                    .size(640.0, 480.0)
            ))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "open_result", "\"notes\""))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "navigate",
            r#"{"label":"notes","route":"/settings"}"#,
        )));
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::NavigateWindow {
                label: "notes".to_string(),
                location: Location::parse("/settings"),
            })
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "navigate_result",
                "\"/settings\""
            ))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_title",
            r#"{"label":"notes","title":"Settings Pane"}"#,
        )));
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::for_window(
                "notes",
                WindowCommand::SetTitle("Settings Pane".to_string())
            ))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_title_result",
                "\"Settings Pane\""
            ))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "broadcast",
            r#"{"from":"main","topic":"sync","payload":"doc-42"}"#,
        )));
        let msg_cmd = rx.try_recv().unwrap();
        match msg_cmd {
            AppCommand::Plugin(ev) => {
                assert_eq!(ev.plugin, PLUGIN_NAME);
                assert_eq!(ev.kind, "message");
                let parsed: WindowMessage = serde_json::from_str(&ev.payload).unwrap();
                assert_eq!(parsed.from, "main");
                assert_eq!(parsed.to, None);
                assert_eq!(parsed.topic, "sync");
                assert_eq!(parsed.payload, "doc-42");
            }
            other => panic!("expected message plugin event, got {other:?}"),
        }

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "list",
            "",
        )));
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "list_result",
                "\"main,notes\""
            ))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "count",
            "",
        )));
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "count_result", "\"2\""))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "close",
            "notes",
        )));
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::for_window("notes", WindowCommand::Close))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "close_result", "\"notes\""))
        );

        // Outbound result events must not loop back.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "open_result",
            "\"notes\"",
        )));
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

        // Malformed payload emits an error event without panicking.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "open",
            "{invalid json",
        )));
        match rx.try_recv().unwrap() {
            AppCommand::Plugin(ev) => {
                assert_eq!(ev.plugin, PLUGIN_NAME);
                assert_eq!(ev.kind, "error");
                assert!(
                    ev.payload
                        .contains("invalid multi-window plugin event payload")
                );
            }
            other => panic!("expected error plugin event, got {other:?}"),
        }
    }

    #[test]
    fn supports_web_engine_and_wasm_target_and_web_bridge_works() {
        let plugin = MultiWindowPlugin::new();
        assert_eq!(plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(plugin.supported_engines(), GUI_ENGINES);
        let meta = plugin.metadata();
        assert!(meta.supports_target(TargetPlatform::Wasm));
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));

        // Registers, boots, opens/navigates/messages/closes cleanly on Wasm.
        let mut web_host = AppLifecycle::with_target_and_capacity(
            "WebMulti",
            "dev.draki.web.multi",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            32,
        );
        let rx = web_host.command_receiver();
        let registry = plugin.registry();
        web_host
            .register_plugin(plugin)
            .expect("multi-window supports EngineKind::Gpui on Wasm");
        web_host.boot().expect("web boot succeeds");
        assert_eq!(registry.labels(), vec!["main"]);

        web_host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "open",
            r#"{"label":"preview","route":"/preview","title":"Preview","width":800,"height":600}"#,
        )));
        assert!(registry.exists("preview"));
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Open(
                WindowOpenOptions::new("preview")
                    .route("/preview")
                    .title("Preview")
                    .size(800.0, 600.0)
            ))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "open_result", "\"preview\""))
        );

        web_host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "broadcast",
            r#"{"from":"main","topic":"state.sync","payload":"v1"}"#,
        )));
        assert!(matches!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(ev) if ev.plugin == PLUGIN_NAME && ev.kind == "message"
        ));

        // WebMultiWindowBridge opens popups deterministically and posts cross-tab messages.
        let bare_bridge = WebMultiWindowBridge::new();
        assert_eq!(bare_bridge.channel_name(), None);
        let msg = WindowMessage {
            from: "main".to_string(),
            to: Some("preview".to_string()),
            topic: "doc.sync".to_string(),
            payload: "hello".to_string(),
        };
        assert!(matches!(
            bare_bridge.post_message(&msg),
            Err(MultiWindowError::WebBridge(ref m)) if m.contains("not configured")
        ));
        assert!(matches!(
            WebMultiWindowBridge::new().with_channel_name("   "),
            Err(MultiWindowError::WebBridge(_))
        ));

        let bridge = WebMultiWindowBridge::new()
            .with_channel_name("draki:multi-window:dev.draki.web")
            .expect("valid channel name");
        assert_eq!(
            bridge.channel_name(),
            Some("draki:multi-window:dev.draki.web")
        );

        let opts = WindowOpenOptions::new("inspector")
            .route("/inspector")
            .size(640.0, 480.0)
            .position(100.0, 80.0);
        let record = bridge.open_popup(&opts).expect("open popup record");
        assert_eq!(record.label, "inspector");
        assert_eq!(record.url, "/inspector");
        assert_eq!(
            record.features,
            "width=640,height=480,resizable=yes,popup=yes,left=100,top=80,noopener,noreferrer"
        );
        assert_eq!(bridge.opened_popups(), vec![record]);

        // Rejects invalid options (reserved primary label).
        assert!(matches!(
            bridge.open_popup(&WindowOpenOptions::new("main")),
            Err(MultiWindowError::ReservedPrimaryLabel)
        ));

        bridge
            .post_message(&msg)
            .expect("post message over BroadcastChannel");
        assert_eq!(
            bridge.posted_messages(),
            vec![("draki:multi-window:dev.draki.web".to_string(), msg)]
        );
    }

    #[test]
    fn web_open_focus_close_and_broadcast_flow_through_bridge() {
        let bridge = WebMultiWindowBridge::new()
            .with_channel_name("draki:multi-window:e2e")
            .expect("channel");
        let plugin = MultiWindowPlugin::new().with_web_bridge(bridge.clone());
        assert!(plugin.web_bridge().is_some());

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebBridge",
            "dev.draki.web.bridge",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            32,
        );
        let captured = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&captured);
        host.on_boot(move |ctx| {
            *lock_or_recover(&slot) = Some(ctx.clone());
            Ok(())
        });
        host.boot().expect("boot host");
        let ctx = lock_or_recover(&captured).take().expect("boot context");

        let mut plugin = plugin;
        plugin.on_boot(&ctx).expect("boot plugin");
        assert_eq!(
            plugin.web_bridge().and_then(|bridge| bridge.channel_name()),
            Some("draki:multi-window:e2e")
        );

        plugin.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "open",
                r#"{"label":"preview","route":"/preview","width":640,"height":480}"#,
            )),
        );
        assert_eq!(
            bridge
                .opened_popups()
                .iter()
                .map(|popup| popup.label.as_str())
                .collect::<Vec<_>>(),
            vec!["preview"]
        );

        plugin.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "focus", "preview")),
        );
        assert_eq!(bridge.focused_labels(), vec!["preview".to_string()]);

        plugin.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "broadcast",
                r#"{"from":"main","topic":"state.sync","payload":"v1"}"#,
            )),
        );
        assert_eq!(bridge.posted_messages().len(), 1);
        assert_eq!(bridge.posted_messages()[0].1.topic, "state.sync");
        assert_eq!(bridge.posted_messages()[0].1.payload, "v1");

        plugin.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "close", "preview")),
        );
        assert_eq!(bridge.closed_labels(), vec!["preview".to_string()]);

        let mut auto = MultiWindowPlugin::new();
        auto.on_boot(&ctx).expect("auto web bridge boot");
        let auto_bridge = auto
            .web_bridge()
            .expect("web boot installs a bridge")
            .clone();
        auto.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "open",
                r#"{"label":"notes","route":"/notes"}"#,
            )),
        );
        assert_eq!(
            auto_bridge
                .opened_popups()
                .iter()
                .map(|popup| popup.label.as_str())
                .collect::<Vec<_>>(),
            vec!["notes"]
        );
        auto.on_event(
            &ctx,
            &SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "broadcast",
                r#"{"from":"main","topic":"notes.sync","payload":"hi"}"#,
            )),
        );
        assert_eq!(
            auto_bridge.posted_messages()[0].0,
            "draki:multi-window:dev.draki.web.bridge"
        );
    }

    #[test]
    fn covers_validation_boundaries_manager_lifecycle_idempotency_and_bus_variants() {
        let max_label = "a".repeat(64);
        assert_eq!(validate_label(&max_label).unwrap(), max_label);
        let normalized = validate_open_options(
            &WindowOpenOptions::new(&max_label)
                .title("   ")
                .position(-120.0, -40.0),
        )
        .unwrap();
        assert_eq!(normalized.title, None);
        assert_eq!((normalized.x, normalized.y), (Some(-120.0), Some(-40.0)));

        assert!(matches!(
            validate_open_options(&WindowOpenOptions {
                x: None,
                y: Some(10.0),
                ..WindowOpenOptions::new("w1")
            }),
            Err(MultiWindowError::IncompletePosition)
        ));
        assert!(matches!(
            validate_open_options(&WindowOpenOptions::new("w1").position(f32::NAN, 0.0)),
            Err(MultiWindowError::InvalidPosition { .. })
        ));
        for bad_topic in ["", "   ", "sync\nmsg"] {
            assert!(matches!(
                validate_topic(bad_topic),
                Err(MultiWindowError::InvalidTopic { .. })
            ));
        }

        // Direct on_boot / on_shutdown verify manager() NotBooted -> Ok -> NotBooted.
        let mut lifecycle_host = AppLifecycle::with_target_and_capacity(
            "MgrLife",
            "dev.draki.mgrlife",
            EngineKind::Iced,
            TargetPlatform::Linux,
            32,
        );
        let ctx_slot = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&ctx_slot);
        lifecycle_host.on_boot(move |ctx| {
            *lock_or_recover(&capture) = Some(ctx.clone());
            Ok(())
        });
        lifecycle_host.boot().unwrap();
        let boot_ctx = lock_or_recover(&ctx_slot).take().unwrap();
        let rx = lifecycle_host.command_receiver();

        let mut direct = MultiWindowPlugin::with_config(
            MultiWindowConfig::new()
                .with_max_windows(2)
                .with_close_policy(ClosePolicy::ExitOnPrimaryClose),
        )
        .unwrap();
        assert!(matches!(direct.manager(), Err(MultiWindowError::NotBooted)));
        direct.on_boot(&boot_ctx).unwrap();
        let mgr = direct.manager().expect("manager available after boot");

        mgr.open(WindowOpenOptions::new("aux").route("/aux"))
            .unwrap();
        let _ = rx.try_recv().unwrap();

        // focus_if_exists(true) with SAME route emits ONLY Focus (no NavigateWindow).
        let same = mgr
            .open(
                WindowOpenOptions::new("aux")
                    .route("/aux")
                    .focus_if_exists(true),
            )
            .unwrap();
        assert_eq!(same.route, "/aux");
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::for_window("aux", WindowCommand::Focus))
        );
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

        // Bus handles set_visible, focus via JSON object & quoted JSON string, suppresses loopback,
        // and ignores foreign plugins.
        direct.on_event(
            &boot_ctx,
            &SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_visible",
                r#"{"label":"aux","value":false}"#,
            )),
        );
        direct.on_event(
            &boot_ctx,
            &SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "focus", r#"{"label":"aux"}"#)),
        );
        direct.on_event(
            &boot_ctx,
            &SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "focus", r#""aux""#)),
        );
        direct.on_event(
            &boot_ctx,
            &SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "error", "ignored")),
        );
        direct.on_event(
            &boot_ctx,
            &SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, "message", "{}")),
        );
        direct.on_event(
            &boot_ctx,
            &SystemEvent::Plugin(PluginEvent::new("other", "close", "aux")),
        );
        let bus_cmds: Vec<AppCommand> = rx.try_iter().collect();
        assert_eq!(
            bus_cmds,
            vec![
                AppCommand::Window(WindowCommand::for_window(
                    "aux",
                    WindowCommand::SetVisible(false)
                )),
                AppCommand::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "set_visible_result",
                    "\"aux\""
                )),
                AppCommand::Window(WindowCommand::for_window("aux", WindowCommand::Focus)),
                AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "focus_result", "\"aux\"")),
                AppCommand::Window(WindowCommand::for_window("aux", WindowCommand::Focus)),
                AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "focus_result", "\"aux\"")),
            ]
        );

        // Closing secondary under ExitOnPrimaryClose does NOT exit; duplicate close is a no-op.
        direct.on_event(
            &boot_ctx,
            &SystemEvent::WindowClosed {
                window_id: "aux".to_string(),
            },
        );
        direct.on_event(
            &boot_ctx,
            &SystemEvent::WindowClosed {
                window_id: "aux".to_string(),
            },
        );
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
        assert_eq!(direct.registry().labels(), vec!["main"]);

        direct.on_shutdown(&boot_ctx);
        assert!(matches!(direct.manager(), Err(MultiWindowError::NotBooted)));
        assert!(
            direct.registry().is_empty(),
            "on_shutdown must clear all tracked entries from registry"
        );
        assert_eq!(direct.registry().focused_label(), None);
    }

    #[test]
    fn partial_on_boot_failure_rolls_back_registry_and_closes_already_opened_windows() {
        use std::sync::atomic::{AtomicBool, Ordering};

        // 1. Small command queue capacity (1) causes the 2nd initial window to fail with CommandQueueFull.
        let cfg = MultiWindowConfig::new()
            .with_max_windows(4)
            .with_initial_window(WindowOpenOptions::new("first").route("/first"))
            .with_initial_window(WindowOpenOptions::new("second").route("/second"));
        let mut plugin = MultiWindowPlugin::with_config(cfg).expect("valid config");
        let registry = plugin.registry();

        let mut tiny_host = AppLifecycle::with_target_and_capacity(
            "TinyBoot",
            "dev.draki.tinyboot",
            EngineKind::Iced,
            TargetPlatform::Linux,
            1,
        );
        let ctx_slot = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&ctx_slot);
        tiny_host.on_boot(move |ctx| {
            *lock_or_recover(&capture) = Some(ctx.clone());
            Ok(())
        });
        tiny_host.boot().unwrap();
        let tiny_ctx = lock_or_recover(&ctx_slot).take().unwrap();
        let tiny_rx = tiny_host.command_receiver();

        let err = plugin
            .on_boot(&tiny_ctx)
            .expect_err("2nd initial window must fail when command channel capacity is 1");
        assert!(matches!(
            err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message,
            } if message.contains("command queue is full")
        ));
        assert!(matches!(plugin.manager(), Err(MultiWindowError::NotBooted)));
        assert!(
            registry.is_empty(),
            "partial on_boot failure must roll back primary and previously opened windows"
        );
        assert_eq!(registry.focused_label(), None);
        // Exactly one Open("first") command was queued before the 2nd failed.
        assert_eq!(
            tiny_rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Open(
                WindowOpenOptions::new("first").route("/first")
            ))
        );
        assert_eq!(tiny_rx.try_recv(), Err(CommandTryRecvError::Empty));

        // 2. Open 2 initial windows ("first", "second"), inject "blocker" on "second" open to hit
        //    max_windows = 4 before "third", and verify reverse-order Close + full rollback.
        struct FillSlotsOnSecondOpen {
            handle: draki_runtime::AppHandle,
            registry: WindowRegistry,
            injected_ok: Arc<AtomicBool>,
        }
        impl MultiWindowEventListener for FillSlotsOnSecondOpen {
            fn on_window_event(&self, event: &MultiWindowEvent) {
                if matches!(event, MultiWindowEvent::Opened { label, .. } if label == "second") {
                    let mgr = MultiWindowManager::new(self.handle.clone(), self.registry.clone());
                    let opened = mgr
                        .open(WindowOpenOptions::new("blocker").route("/blocker"))
                        .is_ok();
                    self.injected_ok.store(opened, Ordering::SeqCst);
                }
            }
        }

        let mut host = AppLifecycle::with_target_and_capacity(
            "RollbackClose",
            "dev.draki.rollbackclose",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let ctx_slot2 = Arc::new(Mutex::new(None));
        let capture2 = Arc::clone(&ctx_slot2);
        host.on_boot(move |ctx| {
            *lock_or_recover(&capture2) = Some(ctx.clone());
            Ok(())
        });
        host.boot().unwrap();
        let boot_ctx2 = lock_or_recover(&ctx_slot2).take().unwrap();
        let rx = host.command_receiver();

        let injected_ok = Arc::new(AtomicBool::new(false));
        let cfg2 = MultiWindowConfig::new()
            .with_max_windows(4)
            .with_initial_window(WindowOpenOptions::new("first").route("/first"))
            .with_initial_window(WindowOpenOptions::new("second").route("/second"))
            .with_initial_window(WindowOpenOptions::new("third").route("/third"));
        let mut plugin2 = MultiWindowPlugin::with_config(cfg2).unwrap();
        let reg2 = plugin2.registry();
        plugin2 = plugin2.with_listener(Arc::new(FillSlotsOnSecondOpen {
            handle: host.handle(),
            registry: reg2.clone(),
            injected_ok: Arc::clone(&injected_ok),
        }));

        let err2 = plugin2
            .on_boot(&boot_ctx2)
            .expect_err("3rd initial window must fail once max_windows is reached");
        assert!(
            injected_ok.load(Ordering::SeqCst),
            "blocker open must succeed"
        );
        assert!(matches!(
            err2,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message,
            } if message.contains("maximum open window limit (4) reached")
        ));
        assert!(matches!(
            plugin2.manager(),
            Err(MultiWindowError::NotBooted)
        ));
        assert!(reg2.is_empty());
        assert_eq!(reg2.focused_label(), None);

        let cmds: Vec<AppCommand> = rx.try_iter().collect();
        assert_eq!(
            cmds,
            vec![
                AppCommand::Window(WindowCommand::Open(
                    WindowOpenOptions::new("first").route("/first")
                )),
                AppCommand::Window(WindowCommand::Open(
                    WindowOpenOptions::new("second").route("/second")
                )),
                AppCommand::Window(WindowCommand::Open(
                    WindowOpenOptions::new("blocker").route("/blocker")
                )),
                AppCommand::Window(WindowCommand::for_window("second", WindowCommand::Close)),
                AppCommand::Window(WindowCommand::for_window("first", WindowCommand::Close)),
            ]
        );
    }

    #[test]
    fn repeated_on_boot_is_idempotent_and_preserves_registered_windows() {
        let mut host = AppLifecycle::with_target_and_capacity(
            "IdempotentBoot",
            "dev.draki.idempotentboot",
            EngineKind::Iced,
            TargetPlatform::Linux,
            16,
        );
        let ctx_slot = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&ctx_slot);
        host.on_boot(move |ctx| {
            *lock_or_recover(&capture) = Some(ctx.clone());
            Ok(())
        });
        host.boot().unwrap();
        let boot_ctx = lock_or_recover(&ctx_slot).take().unwrap();
        let rx = host.command_receiver();

        let cfg = MultiWindowConfig::new()
            .with_initial_window(WindowOpenOptions::new("inspector").route("/inspector"));
        let mut plugin = MultiWindowPlugin::with_config(cfg).unwrap();
        let registry = plugin.registry();

        plugin.on_boot(&boot_ctx).unwrap();
        let _ = rx.try_recv().unwrap(); // Open("inspector")
        plugin
            .manager()
            .unwrap()
            .open(WindowOpenOptions::new("notes").route("/notes"))
            .unwrap();
        let _ = rx.try_recv().unwrap(); // Open("notes")

        // Second on_boot must be a clean no-op that neither duplicates commands nor wipes registry.
        plugin.on_boot(&boot_ctx).unwrap();
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
        assert_eq!(registry.labels(), vec!["inspector", "main", "notes"]);
    }

    #[test]
    fn on_shutdown_clears_primary_and_secondary_registry_entries() {
        let cfg = MultiWindowConfig::new()
            .with_initial_window(WindowOpenOptions::new("inspector").route("/inspector"));
        let plugin = MultiWindowPlugin::with_config(cfg).unwrap();
        let registry = plugin.registry();

        let mut host = AppLifecycle::with_target_and_capacity(
            "ShutdownClean",
            "dev.draki.shutdownclean",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();
        assert_eq!(registry.labels(), vec!["inspector", "main"]);
        assert_eq!(registry.focused_label().as_deref(), Some("main"));

        host.shutdown();
        assert!(registry.is_empty());
        assert_eq!(registry.focused_label(), None);
    }

    #[test]
    fn rejects_unsafe_routes_reserved_html_targets_and_bounds_web_bridge_logs() {
        for bad_route in [
            "//evil.com",
            "//evil.com/path",
            "/\\evil.com",
            "/settings\\secret",
            "\t/settings",
            "/settings\r\n",
            "/settings\0",
            "/settings\x1f",
            "/settings\x7f",
        ] {
            assert!(
                matches!(
                    validate_route(bad_route),
                    Err(MultiWindowError::InvalidRoute { .. })
                ),
                "expected InvalidRoute for `{bad_route:?}`"
            );
        }

        let bridge = WebMultiWindowBridge::with_log_capacity(2)
            .with_channel_name("draki:multi-window:bounded")
            .unwrap();
        for reserved in [
            "_blank", "_BLANK", "_self", "_Self", "_parent", "_PARENT", "_top", "_ToP",
        ] {
            assert!(
                matches!(
                    validate_secondary_label(reserved),
                    Err(MultiWindowError::InvalidLabel { .. })
                ),
                "expected InvalidLabel for reserved target `{reserved}`"
            );
            assert!(
                matches!(
                    bridge.open_popup(&WindowOpenOptions::new(reserved).route("/ok")),
                    Err(MultiWindowError::InvalidLabel { .. })
                ),
                "open_popup must reject reserved target `{reserved}`"
            );
        }
        assert!(
            bridge.opened_popups().is_empty(),
            "rejected popups must not enter bridge log"
        );

        // format_window_features always appends noopener,noreferrer with or without position.
        let no_pos = WebMultiWindowBridge::format_window_features(
            &WindowOpenOptions::new("panel").size(400.0, 300.0),
        );
        assert_eq!(
            no_pos,
            "width=400,height=300,resizable=yes,popup=yes,noopener,noreferrer"
        );

        // Ring buffer enforces strict FIFO eviction on both opened_popups and posted_messages.
        for idx in 1..=4 {
            bridge
                .open_popup(&WindowOpenOptions::new(format!("win-{idx}")).route(format!("/{idx}")))
                .unwrap();
            bridge
                .post_message(&WindowMessage {
                    from: "main".to_string(),
                    to: Some(format!("win-{idx}")),
                    topic: "sync".to_string(),
                    payload: format!("msg-{idx}"),
                })
                .unwrap();
        }
        let popup_labels: Vec<String> = bridge
            .opened_popups()
            .into_iter()
            .map(|rec| rec.label)
            .collect();
        assert_eq!(popup_labels, vec!["win-3", "win-4"]);

        let msg_payloads: Vec<String> = bridge
            .posted_messages()
            .into_iter()
            .map(|(_, msg)| msg.payload)
            .collect();
        assert_eq!(msg_payloads, vec!["msg-3", "msg-4"]);

        // Capacity 0 safely clamps BOTH opened_popups and posted_messages to 1.
        let cap_one = WebMultiWindowBridge::with_log_capacity(0)
            .with_channel_name("draki:multi-window:cap-one")
            .unwrap();
        cap_one
            .open_popup(&WindowOpenOptions::new("a").route("/a"))
            .unwrap();
        cap_one
            .open_popup(&WindowOpenOptions::new("b").route("/b"))
            .unwrap();
        assert_eq!(
            cap_one
                .opened_popups()
                .into_iter()
                .map(|r| r.label)
                .collect::<Vec<_>>(),
            vec!["b"]
        );
        cap_one
            .post_message(&WindowMessage {
                from: "main".to_string(),
                to: None,
                topic: "sync".to_string(),
                payload: "first".to_string(),
            })
            .unwrap();
        cap_one
            .post_message(&WindowMessage {
                from: "main".to_string(),
                to: None,
                topic: "sync".to_string(),
                payload: "second".to_string(),
            })
            .unwrap();
        assert_eq!(
            cap_one
                .posted_messages()
                .into_iter()
                .map(|(_, m)| m.payload)
                .collect::<Vec<_>>(),
            vec!["second"]
        );
    }

    #[test]
    fn bounds_clamping_min_size_floor_title_sanitization_blur_drop_and_web_dedup() {
        let bridge = WebMultiWindowBridge::new()
            .with_channel_name("draki:multi-window:hardening")
            .unwrap();
        let plugin = MultiWindowPlugin::new().with_web_bridge(bridge.clone());
        let registry = plugin.registry();

        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "HardenedMulti",
                "dev.draki.hardened.multi",
                EngineKind::Gpui,
                TargetPlatform::Wasm,
                64,
            );
            let rx = host.command_receiver();
            host.register_plugin(plugin).unwrap();
            host.boot().unwrap();

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "open",
                r#"{"label":"inspector","route":"/inspector","title":"Inspector\u0000\nPane\u202e","width":120,"height":999999,"minSize":[320,240],"x":-500000,"y":500000,"focusIfExists":true}"#,
            )));
            let info = registry.get("inspector").expect("inspector registered");
            assert_eq!((info.width, info.height), (320.0, MAX_WINDOW_DIMENSION));
            assert_eq!(
                (info.x, info.y),
                (Some(-MAX_WINDOW_POSITION), Some(MAX_WINDOW_POSITION))
            );
            assert_eq!(info.title.as_deref(), Some("Inspector Pane"));
            assert_eq!(bridge.opened_popups().len(), 1);
            let _ = rx.try_iter().count();

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "open",
                r#"{"label":"inspector","route":"/inspector","focusIfExists":true}"#,
            )));
            assert_eq!(
                bridge.opened_popups().len(),
                1,
                "focusIfExists must not open a duplicate browser popup"
            );
            assert_eq!(bridge.focused_labels(), vec!["inspector".to_string()]);
            let _ = rx.try_iter().count();

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_size",
                r#"{"label":"inspector","width":80,"height":100}"#,
            )));
            assert_eq!(
                rx.try_recv().unwrap(),
                AppCommand::Window(WindowCommand::for_window(
                    "inspector",
                    WindowCommand::SetSize {
                        width: 320.0,
                        height: 240.0,
                    },
                ))
            );
            assert_eq!(
                rx.try_recv().unwrap(),
                AppCommand::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "set_size_result",
                    "\"320x240\""
                ))
            );

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_decorations",
                r#"{"label":"inspector","value":false}"#,
            )));
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_minimized",
                r#"{"label":"inspector","value":true}"#,
            )));
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_maximized",
                r#"{"label":"inspector","value":true}"#,
            )));
            assert!(!registry.get("inspector").unwrap().decorations);
            let parity_cmds: Vec<AppCommand> = rx.try_iter().collect();
            assert_eq!(
                parity_cmds,
                vec![
                    AppCommand::Window(WindowCommand::for_window(
                        "inspector",
                        WindowCommand::SetDecorations(false)
                    )),
                    AppCommand::Plugin(PluginEvent::new(
                        PLUGIN_NAME,
                        "set_decorations_result",
                        "\"inspector\""
                    )),
                    AppCommand::Window(WindowCommand::for_window(
                        "inspector",
                        WindowCommand::SetMinimized(true)
                    )),
                    AppCommand::Plugin(PluginEvent::new(
                        PLUGIN_NAME,
                        "set_minimized_result",
                        "\"inspector\""
                    )),
                    AppCommand::Window(WindowCommand::for_window(
                        "inspector",
                        WindowCommand::SetMaximized(true)
                    )),
                    AppCommand::Plugin(PluginEvent::new(
                        PLUGIN_NAME,
                        "set_maximized_result",
                        "\"inspector\""
                    )),
                ]
            );

            host.dispatch_event(&SystemEvent::WindowFocused {
                window_id: "inspector".to_string(),
            });
            assert_eq!(registry.focused_label().as_deref(), Some("inspector"));
            host.dispatch_event(&SystemEvent::WindowBlurred {
                window_id: "inspector".to_string(),
            });
            assert_eq!(registry.focused_label(), None);
            assert!(!registry.get("inspector").unwrap().focused);

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_visible",
                r#"{"label":"inspector","value":false}"#,
            )));
            let _ = rx.try_iter().count();
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "send_message",
                r#"{"from":"main","to":"inspector","topic":"ping","payload":"hidden-ok"}"#,
            )));
            assert!(matches!(
                rx.try_recv().unwrap(),
                AppCommand::Plugin(ev) if ev.kind == "message"
            ));

            host.dispatch_event(&SystemEvent::WindowClosed {
                window_id: "inspector".to_string(),
            });
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "broadcast",
                r#"{"from":"inspector","topic":"after.close","payload":"safe"}"#,
            )));
            assert!(matches!(
                rx.try_recv().unwrap(),
                AppCommand::Plugin(ev) if ev.kind == "message"
            ));
        }

        assert!(registry.is_empty());
    }
}
