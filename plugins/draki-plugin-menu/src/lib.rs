//! Native application menu bar and context menu plugin for Draki applications.

mod accelerator;
mod backend;
mod config;
mod error;
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod payload;

use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use draki_runtime::PluginEventPump;
use draki_runtime::{
    AppHandle, BootContext, DrakiPlugin, EngineKind, PluginError, PluginEvent,
    StructuredPluginError, SystemEvent, TargetPlatform, WindowHandleRef,
};
use serde::{Deserialize, Serialize};

pub use accelerator::{Accelerator, AcceleratorKey, AcceleratorModifiers, MAX_ACCELERATOR_BYTES};
pub use backend::{
    ChannelMenuEventSource, ContextMenuPopupRecord, CreatedMenu,
    DEFAULT_WEB_POPUP_HISTORY_CAPACITY, InMemoryItemKind, InMemoryItemState, InMemoryMenuBackend,
    InlineMenuDispatcher, MAX_POPUP_HISTORY_CAPACITY, MenuBackend, MenuEventSource, MenuHandle,
    MockIoMenuBackend, WebMenuBackend,
};
pub use config::{
    ContextMenuConfig, MAX_MENU_ID_BYTES, MAX_MENU_ITEMS, MAX_MENU_LABEL_BYTES, MAX_SUBMENU_DEPTH,
    MenuBarConfig, MenuConfig, MenuItem, PredefinedMenuItem,
};
pub use error::MenuError;
#[cfg(not(target_arch = "wasm32"))]
pub use native::NativeMenuBackend;
pub use payload::MAX_MENU_PAYLOAD_BYTES;

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "menu";

/// High-level events emitted when a user interacts with a menu bar or context menu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MenuEvent {
    ItemClicked {
        id: String,
    },
    CheckToggled {
        id: String,
        checked: bool,
    },
    ContextMenuOpened {
        id: String,
        x: Option<f32>,
        y: Option<f32>,
    },
}

impl MenuEvent {
    pub const fn event_kind(&self) -> &'static str {
        match self {
            Self::ItemClicked { .. } => "item_clicked",
            Self::CheckToggled { .. } => "check_toggled",
            Self::ContextMenuOpened { .. } => "context_menu_opened",
        }
    }
}

/// Observer notified whenever a menu interaction occurs.
pub trait MenuEventListener: Send + Sync {
    fn on_menu_event(&self, event: &MenuEvent);
}

/// Null Object implementation of [`MenuEventListener`] discarding all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyMenuEventListener;

impl MenuEventListener for DummyMenuEventListener {
    fn on_menu_event(&self, _event: &MenuEvent) {}
}

struct ActiveMenu {
    // Field order matters: stop the background pump before destroying the native menu handle.
    #[cfg(not(target_arch = "wasm32"))]
    pump: Option<PluginEventPump>,
    inline_source: Option<Box<dyn MenuEventSource>>,
    handle: Box<dyn MenuHandle>,
}

/// Draki plugin managing native and web application menu bars, context menus, and runtime updates.
pub struct MenuPlugin {
    config: MenuConfig,
    backend: Box<dyn MenuBackend>,
    listener: Arc<dyn MenuEventListener>,
    app_handle: Option<AppHandle>,
    active: Option<ActiveMenu>,
}

impl MenuPlugin {
    /// Creates a menu plugin backed by the native desktop [`NativeMenuBackend`], automatically
    /// routing through [`MockIoMenuBackend`] when [`draki_runtime::mock_io::global_hub()`] is
    /// active.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(config: MenuConfig) -> Result<Self, MenuError> {
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            return Self::with_backend(config, Box::new(MockIoMenuBackend::new(hub)));
        }
        Self::with_backend(config, Box::new(NativeMenuBackend::new()))
    }

    /// Creates a menu plugin backed by [`WebMenuBackend`] for Web / WASM runtimes.
    pub fn web(config: MenuConfig) -> Result<Self, MenuError> {
        Self::with_backend(config, Box::new(WebMenuBackend::new()))
    }

    /// Creates a menu plugin backed by a custom [`MenuBackend`] (such as [`InMemoryMenuBackend`]).
    pub fn with_backend(
        config: MenuConfig,
        backend: Box<dyn MenuBackend>,
    ) -> Result<Self, MenuError> {
        config.validate()?;
        Ok(Self {
            config,
            backend,
            listener: Arc::new(DummyMenuEventListener),
            app_handle: None,
            active: None,
        })
    }

    /// Registers a [`MenuEventListener`] to observe menu events alongside [`AppHandle`].
    pub fn with_listener(mut self, listener: Arc<dyn MenuEventListener>) -> Self {
        self.listener = listener;
        self
    }

    pub fn config(&self) -> &MenuConfig {
        &self.config
    }

    /// Enables or disables a menu item or submenu by ID.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), MenuError> {
        let active = self.active.as_mut().ok_or(MenuError::NotInitialized)?;
        config::validate_identifier(id, false)?;
        active.handle.set_enabled(id, enabled)
    }

    /// Updates the checked state of a [`MenuItem::Check`] entry by ID.
    pub fn set_checked(&mut self, id: &str, checked: bool) -> Result<(), MenuError> {
        let active = self.active.as_mut().ok_or(MenuError::NotInitialized)?;
        config::validate_identifier(id, false)?;
        active.handle.set_checked(id, checked)
    }

    /// Updates the visible label of a menu item or submenu by ID.
    pub fn set_label(&mut self, id: &str, label: &str) -> Result<(), MenuError> {
        config::validate_menu_label(id, label)?;
        let active = self.active.as_mut().ok_or(MenuError::NotInitialized)?;
        config::validate_identifier(id, false)?;
        active.handle.set_label(id, label)
    }

    /// Pops up a registered context menu at an optional logical `(x, y)` coordinate.
    pub fn popup_context_menu(
        &mut self,
        menu_id: &str,
        position: Option<(f32, f32)>,
    ) -> Result<(), MenuError> {
        payload::validate_finite_position("popup", position)?;
        let active = self.active.as_mut().ok_or(MenuError::NotInitialized)?;
        config::validate_identifier(menu_id, true)?;
        active.handle.popup_context_menu(menu_id, position)?;
        self.drain_inline_events();
        Ok(())
    }

    /// Triggers a menu action item or toggles a check item by ID through the active backend.
    pub fn trigger_item(&mut self, id: &str) -> Result<bool, MenuError> {
        let active = self.active.as_mut().ok_or(MenuError::NotInitialized)?;
        config::validate_identifier(id, false)?;
        let triggered = active.handle.trigger_item(id)?;
        self.drain_inline_events();
        Ok(triggered)
    }

    /// Drains any pending queued menu events synchronously when running without a background OS
    /// event pump (e.g. on `TargetPlatform::Wasm`).
    pub fn drain_inline_events(&self) {
        let Some(active) = &self.active else {
            return;
        };
        let Some(source) = &active.inline_source else {
            return;
        };
        while let Some(event) = source.try_recv_event() {
            self.listener.on_menu_event(&event);
            if let Some(handle) = &self.app_handle
                && let Ok(payload) = serde_json::to_string(&event)
            {
                let _ = handle.emit_plugin_event(PLUGIN_NAME, event.event_kind(), payload);
            }
        }
    }

    fn teardown(&mut self) {
        self.app_handle = None;
        if let Some(mut active) = self.active.take() {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(mut pump) = active.pump.take() {
                pump.stop();
            }
            let _ = active.inline_source.take();
            let _ = active.handle.set_inline_dispatcher(None);
        }
    }

    fn handle_plugin_event(&mut self, ctx: &BootContext, plugin_event: &PluginEvent) {
        let outcome = match plugin_event.kind.as_str() {
            "popup" => payload::parse_popup_payload(&plugin_event.payload)
                .and_then(|(id, pos)| self.popup_context_menu(&id, pos)),
            "set_enabled" => payload::parse_bool_mutation_payload(
                payload::BoolMutationKind::Enabled,
                &plugin_event.payload,
            )
            .and_then(|(id, enabled)| self.set_enabled(&id, enabled)),
            "set_checked" => payload::parse_bool_mutation_payload(
                payload::BoolMutationKind::Checked,
                &plugin_event.payload,
            )
            .and_then(|(id, checked)| self.set_checked(&id, checked)),
            "set_label" => payload::parse_label_payload(&plugin_event.payload)
                .and_then(|(id, label)| self.set_label(&id, &label)),
            "trigger" => payload::parse_id_payload("trigger", &plugin_event.payload)
                .and_then(|id| self.trigger_item(&id).map(|_| ())),
            "predefined" => payload::parse_id_payload("predefined", &plugin_event.payload)
                .and_then(|id| self.trigger_item(&id).map(|_| ())),
            _ => return,
        };

        if let Err(err) = outcome {
            let payload = plugin_protocol_error_payload(
                &plugin_event.kind,
                &err.to_string(),
                &plugin_event.payload,
            );
            let _ = ctx
                .handle()
                .emit_plugin_event(PLUGIN_NAME, "error", payload);
        }
    }
}

fn plugin_protocol_error_payload(kind: &str, error: &str, raw_payload: &str) -> String {
    StructuredPluginError::new(error)
        .with_kind(kind)
        .with_command(kind)
        .with_correlation_from_payload(raw_payload)
        .to_json_string()
}

impl Drop for MenuPlugin {
    fn drop(&mut self) {
        self.teardown();
    }
}

impl DrakiPlugin for MenuPlugin {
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
        self.config
            .validate_for_platform(ctx.target())
            .map_err(|err| PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            })?;
        let mut created =
            self.backend
                .create(&self.config)
                .map_err(|err| PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                })?;

        let attach_inline = |handle: &mut Box<dyn MenuHandle>,
                             event_source: Box<dyn MenuEventSource>|
         -> Option<Box<dyn MenuEventSource>> {
            let dispatch_handle = ctx.handle().clone();
            let dispatch_listener = Arc::clone(&self.listener);
            let dispatcher: InlineMenuDispatcher = Arc::new(move |event: &MenuEvent| {
                dispatch_listener.on_menu_event(event);
                if let Ok(payload) = serde_json::to_string(event) {
                    let _ =
                        dispatch_handle.emit_plugin_event(PLUGIN_NAME, event.event_kind(), payload);
                }
            });
            if handle.set_inline_dispatcher(Some(dispatcher)) {
                None
            } else {
                Some(event_source)
            }
        };

        #[cfg(not(target_arch = "wasm32"))]
        let (pump, inline_source) = if !ctx.target().is_desktop() {
            (
                None,
                attach_inline(&mut created.handle, created.event_source),
            )
        } else {
            let source = created.event_source;
            let handle = ctx.handle().clone();
            let listener = Arc::clone(&self.listener);
            let pump = PluginEventPump::start("draki-menu-pump", move |stop_rx| {
                while let Some(event) = source.wait_event(&stop_rx) {
                    listener.on_menu_event(&event);
                    if let Ok(payload) = serde_json::to_string(&event) {
                        let _ = handle.emit_plugin_event(PLUGIN_NAME, event.event_kind(), payload);
                    }
                }
            })
            .map_err(|err| PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: MenuError::BackendFailed(err.to_string()).to_string(),
            })?;
            (Some(pump), None)
        };

        #[cfg(target_arch = "wasm32")]
        let inline_source = attach_inline(&mut created.handle, created.event_source);

        self.app_handle = Some(ctx.handle().clone());
        self.active = Some(ActiveMenu {
            #[cfg(not(target_arch = "wasm32"))]
            pump,
            inline_source,
            handle: created.handle,
        });
        Ok(())
    }

    fn on_window_ready(
        &mut self,
        _ctx: &BootContext,
        window: &WindowHandleRef<'_>,
    ) -> Result<(), PluginError> {
        if let Some(active) = &mut self.active {
            active
                .handle
                .attach_window(window)
                .map_err(|err| PluginError::OperationFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                })?;
        }
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        match event {
            SystemEvent::WindowClosed { window_id } => {
                if let Some(active) = &mut self.active {
                    active.handle.detach_window(window_id);
                }
            }
            SystemEvent::Plugin(plugin_event) if plugin_event.plugin == PLUGIN_NAME => {
                self.handle_plugin_event(ctx, plugin_event);
            }
            _ => {}
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.teardown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_runtime::{
        ALL_TARGETS, AppCommand, AppLifecycle, EngineKind, GUI_ENGINES, PluginEvent,
    };
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    struct RecordingMenuListener {
        events: Arc<Mutex<Vec<MenuEvent>>>,
        notify_tx: flume::Sender<()>,
    }

    impl MenuEventListener for RecordingMenuListener {
        fn on_menu_event(&self, event: &MenuEvent) {
            {
                let mut guard = self
                    .events
                    .lock()
                    .expect("recorded menu events mutex poisoned");
                guard.push(event.clone());
            }
            self.notify_tx
                .send(())
                .expect("menu listener notify channel unexpectedly closed");
        }
    }

    struct OrderingHandle {
        dropped: Arc<AtomicBool>,
        drop_log: Arc<Mutex<Vec<&'static str>>>,
        fail_attach: Option<String>,
    }

    impl Drop for OrderingHandle {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
            let mut guard = self.drop_log.lock().expect("drop log mutex poisoned");
            guard.push("handle_dropped");
        }
    }

    impl MenuHandle for OrderingHandle {
        fn attach_window(&mut self, _window: &WindowHandleRef<'_>) -> Result<(), MenuError> {
            if let Some(msg) = &self.fail_attach {
                return Err(MenuError::BackendFailed(msg.clone()));
            }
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
            let mut guard = self.drop_log.lock().expect("drop log mutex poisoned");
            guard.push("pump_stopped");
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
        fail_create: Option<String>,
        fail_attach: Option<String>,
    }

    impl OrderingBackend {
        fn new(rx: flume::Receiver<MenuEvent>) -> Self {
            Self {
                rx: Mutex::new(Some(rx)),
                dropped: Arc::new(AtomicBool::new(false)),
                drop_log: Arc::new(Mutex::new(Vec::new())),
                fail_create: None,
                fail_attach: None,
            }
        }
    }

    impl MenuBackend for OrderingBackend {
        fn create(&self, config: &MenuConfig) -> Result<CreatedMenu, MenuError> {
            if let Some(msg) = &self.fail_create {
                return Err(MenuError::BackendFailed(msg.clone()));
            }
            config.validate()?;
            let rx = {
                let mut guard = self.rx.lock().expect("ordering backend rx mutex poisoned");
                guard
                    .take()
                    .ok_or_else(|| MenuError::BackendFailed("already created".to_string()))?
            };
            Ok(CreatedMenu {
                handle: Box::new(OrderingHandle {
                    dropped: Arc::clone(&self.dropped),
                    drop_log: Arc::clone(&self.drop_log),
                    fail_attach: self.fail_attach.clone(),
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
            .with_menu_bar(MenuBarConfig::new(vec![
                MenuItem::Submenu {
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
                },
                MenuItem::Submenu {
                    id: "edit".to_string(),
                    label: "Edit".to_string(),
                    enabled: true,
                    items: vec![
                        MenuItem::Predefined(PredefinedMenuItem::Undo),
                        MenuItem::Predefined(PredefinedMenuItem::Redo),
                        MenuItem::Separator,
                        MenuItem::Predefined(PredefinedMenuItem::Cut),
                        MenuItem::Predefined(PredefinedMenuItem::Copy),
                        MenuItem::Predefined(PredefinedMenuItem::Paste),
                        MenuItem::Predefined(PredefinedMenuItem::SelectAll),
                    ],
                },
            ]))
            .with_context_menu(ContextMenuConfig::new(
                "editor-context",
                vec![
                    MenuItem::Action {
                        id: "ctx.format".to_string(),
                        label: "Format Document".to_string(),
                        accelerator: Some("Ctrl+Shift+P".to_string()),
                        enabled: true,
                    },
                    MenuItem::Check {
                        id: "ctx.pin".to_string(),
                        label: "Pin Tab".to_string(),
                        accelerator: None,
                        enabled: true,
                        checked: true,
                    },
                ],
            ))
    }

    #[test]
    fn accelerator_parser_handles_cross_platform_modifiers_keys_and_strict_rejections() {
        let mac = Accelerator::parse_for_platform("CmdOrCtrl+S", TargetPlatform::Macos)
            .expect("CmdOrCtrl+S must parse on macOS");
        assert_eq!(
            mac,
            Accelerator::new(AcceleratorModifiers::META, AcceleratorKey::KeyS)
        );
        assert_eq!(mac.to_string(), "Meta+S");

        for platform in [
            TargetPlatform::Linux,
            TargetPlatform::Windows,
            TargetPlatform::Wasm,
        ] {
            let parsed = Accelerator::parse_for_platform("CmdOrCtrl+Shift+P", platform)
                .expect("CmdOrCtrl+Shift+P must parse on non-macOS");
            assert_eq!(
                parsed,
                Accelerator::new(
                    AcceleratorModifiers::CONTROL.union(AcceleratorModifiers::SHIFT),
                    AcceleratorKey::KeyP,
                )
            );
            assert_eq!(parsed.to_string(), "Ctrl+Shift+P");
        }

        let cases = [
            (
                "Alt+F4",
                AcceleratorModifiers::ALT,
                AcceleratorKey::F4,
                "Alt+F4",
            ),
            (
                "Meta+K",
                AcceleratorModifiers::META,
                AcceleratorKey::KeyK,
                "Meta+K",
            ),
            ("F1", AcceleratorModifiers::NONE, AcceleratorKey::F1, "F1"),
            (
                "F12",
                AcceleratorModifiers::NONE,
                AcceleratorKey::F12,
                "F12",
            ),
            (
                "Control+Option+Shift+Super+Enter",
                AcceleratorModifiers::META
                    .union(AcceleratorModifiers::CONTROL)
                    .union(AcceleratorModifiers::ALT)
                    .union(AcceleratorModifiers::SHIFT),
                AcceleratorKey::Enter,
                "Meta+Ctrl+Alt+Shift+Enter",
            ),
            (
                "Ctrl+Comma",
                AcceleratorModifiers::CONTROL,
                AcceleratorKey::Comma,
                "Ctrl+Comma",
            ),
            (
                "Alt+ArrowUp",
                AcceleratorModifiers::ALT,
                AcceleratorKey::ArrowUp,
                "Alt+ArrowUp",
            ),
        ];
        for (input, mods, key, display) in cases {
            let parsed = Accelerator::parse_for_platform(input, TargetPlatform::Linux)
                .unwrap_or_else(|err| panic!("failed to parse `{input}`: {err}"));
            assert_eq!(parsed.modifiers(), mods);
            assert_eq!(parsed.key(), key);
            assert_eq!(parsed.to_string(), display);
            assert_eq!(
                Accelerator::parse_for_platform(&parsed.to_string(), TargetPlatform::Linux)
                    .unwrap(),
                parsed
            );
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            use muda::accelerator::{Code, Modifiers};
            let muda_cases = [
                (
                    "Ctrl+Shift+P",
                    TargetPlatform::Linux,
                    Modifiers::CONTROL | Modifiers::SHIFT,
                    Code::KeyP,
                ),
                ("Alt+F4", TargetPlatform::Windows, Modifiers::ALT, Code::F4),
                (
                    "CmdOrCtrl+S",
                    TargetPlatform::Macos,
                    Modifiers::META,
                    Code::KeyS,
                ),
                ("F12", TargetPlatform::Linux, Modifiers::empty(), Code::F12),
            ];
            for (raw, platform, expected_mods, expected_code) in muda_cases {
                let muda_acc = Accelerator::parse_for_platform(raw, platform)
                    .unwrap()
                    .to_muda_accelerator();
                assert_eq!(muda_acc.modifiers(), expected_mods, "modifiers for `{raw}`");
                assert_eq!(muda_acc.key(), expected_code, "key for `{raw}`");
            }
        }

        assert!(matches!(
            Accelerator::parse_for_platform("   ", TargetPlatform::Macos),
            Err(MenuError::EmptyAccelerator)
        ));

        let invalid = [
            ("Ctrl+Shift", TargetPlatform::Macos, "non-modifier main key"),
            (
                "Ctrl+Control+S",
                TargetPlatform::Macos,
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
            ("Ctrl+A+B", TargetPlatform::Macos, "multiple main keys"),
            ("Ctrl++S", TargetPlatform::Macos, "empty token"),
            ("+S", TargetPlatform::Macos, "empty token"),
            ("Ctrl+S+", TargetPlatform::Macos, "empty token"),
            (
                "Ctrl+HyperKey",
                TargetPlatform::Macos,
                "unrecognized modifier or key",
            ),
        ];
        for (input, platform, expected) in invalid {
            let err = Accelerator::parse_for_platform(input, platform)
                .expect_err(&format!("`{input}` must be rejected"));
            assert!(
                matches!(
                    err,
                    MenuError::InvalidAccelerator { input: ref actual, ref reason }
                        if actual == input && reason.contains(expected)
                ),
                "unexpected error for `{input}`: {err:?}"
            );
        }
    }

    #[test]
    fn config_validation_and_serde_roundtrip_enforce_all_invariants() {
        let valid = sample_menu_config();
        valid.validate().expect("sample menu config must validate");

        let json = serde_json::to_string(&valid).expect("MenuConfig must serialize");
        let roundtripped: MenuConfig =
            serde_json::from_str(&json).expect("MenuConfig must deserialize");
        assert_eq!(roundtripped, valid);
        roundtripped.validate().unwrap();

        let all_predefined = MenuBarConfig::new(vec![
            MenuItem::Predefined(PredefinedMenuItem::Copy),
            MenuItem::Predefined(PredefinedMenuItem::Cut),
            MenuItem::Predefined(PredefinedMenuItem::Paste),
            MenuItem::Predefined(PredefinedMenuItem::SelectAll),
            MenuItem::Predefined(PredefinedMenuItem::Undo),
            MenuItem::Predefined(PredefinedMenuItem::Redo),
            MenuItem::Predefined(PredefinedMenuItem::Minimize),
            MenuItem::Predefined(PredefinedMenuItem::Maximize),
            MenuItem::Predefined(PredefinedMenuItem::CloseWindow),
            MenuItem::Predefined(PredefinedMenuItem::Quit),
            MenuItem::Predefined(PredefinedMenuItem::About),
            MenuItem::Predefined(PredefinedMenuItem::Hide),
            MenuItem::Predefined(PredefinedMenuItem::HideOthers),
            MenuItem::Predefined(PredefinedMenuItem::ShowAll),
        ]);
        let predefined_cfg = MenuConfig::new().with_menu_bar(all_predefined);
        let predefined_json = serde_json::to_string(&predefined_cfg).unwrap();
        assert_eq!(
            serde_json::from_str::<MenuConfig>(&predefined_json).unwrap(),
            predefined_cfg
        );

        assert!(matches!(
            MenuConfig::new()
                .with_context_menu(ContextMenuConfig::new("  ", vec![]))
                .validate(),
            Err(MenuError::EmptyMenuId)
        ));

        assert!(matches!(
            MenuConfig::new()
                .with_context_menu(ContextMenuConfig::new("ctx", vec![]))
                .with_context_menu(ContextMenuConfig::new("ctx", vec![]))
                .validate(),
            Err(MenuError::DuplicateMenuId { ref id }) if id == "ctx"
        ));

        assert!(matches!(
            MenuConfig::new()
                .with_menu_bar(MenuBarConfig::new(vec![MenuItem::Action {
                    id: "  ".to_string(),
                    label: "Open".to_string(),
                    accelerator: None,
                    enabled: true,
                }]))
                .validate(),
            Err(MenuError::EmptyItemId)
        ));

        assert!(matches!(
            MenuConfig::new()
                .with_menu_bar(MenuBarConfig::new(vec![MenuItem::Action {
                    id: "open".to_string(),
                    label: "   ".to_string(),
                    accelerator: None,
                    enabled: true,
                }]))
                .validate(),
            Err(MenuError::EmptyLabel { ref id }) if id == "open"
        ));

        assert!(matches!(
            MenuConfig::new()
                .with_menu_bar(MenuBarConfig::new(vec![MenuItem::Submenu {
                    id: "file".to_string(),
                    label: "File".to_string(),
                    enabled: true,
                    items: vec![MenuItem::Action {
                        id: "dup".to_string(),
                        label: "Save".to_string(),
                        accelerator: None,
                        enabled: true,
                    }],
                }]))
                .with_context_menu(ContextMenuConfig::new(
                    "ctx",
                    vec![MenuItem::Check {
                        id: "dup".to_string(),
                        label: "Duplicate in Context".to_string(),
                        accelerator: None,
                        enabled: true,
                        checked: false,
                    }],
                ))
                .validate(),
            Err(MenuError::DuplicateItemId { ref id }) if id == "dup"
        ));

        assert!(matches!(
            MenuConfig::new()
                .with_menu_bar(MenuBarConfig::new(vec![MenuItem::Check {
                    id: "bad-accel".to_string(),
                    label: "Bad Accel".to_string(),
                    accelerator: Some("Ctrl+UnknownKey".to_string()),
                    enabled: true,
                    checked: false,
                }]))
                .validate(),
            Err(MenuError::InvalidAccelerator { ref input, ref reason })
                if input == "Ctrl+UnknownKey" && reason.contains("unrecognized modifier or key")
        ));

        // Constructing MenuPlugin with invalid config fails immediately without creating backend.
        let uncalled_backend = InMemoryMenuBackend::new();
        let invalid_cfg = MenuConfig::new().with_context_menu(ContextMenuConfig::new(" ", vec![]));
        assert!(matches!(
            MenuPlugin::with_backend(invalid_cfg, Box::new(uncalled_backend.clone())),
            Err(MenuError::EmptyMenuId)
        ));
        assert_eq!(uncalled_backend.create_count(), 0);

        // Verify helper indexers collect clickable items and initial check states accurately.
        assert_eq!(
            valid.collect_clickable_item_ids(),
            std::collections::HashSet::from([
                "file.save".to_string(),
                "view.wrap".to_string(),
                "ctx.format".to_string(),
                "ctx.pin".to_string(),
            ])
        );
        assert_eq!(
            valid.collect_check_item_states(),
            std::collections::HashMap::from([
                ("view.wrap".to_string(), false),
                ("ctx.pin".to_string(), true),
            ])
        );
    }

    #[test]
    fn bdd_in_memory_lifecycle_mutations_events_and_plugin_event_bus_work_end_to_end() {
        let backend = InMemoryMenuBackend::new();
        assert!(matches!(
            backend.trigger_item("file.save"),
            Err(MenuError::NotInitialized)
        ));

        let (seen_tx, seen_rx) = flume::bounded(16);
        let recorded = Arc::new(Mutex::new(Vec::new()));

        let mut plugin = MenuPlugin::with_backend(sample_menu_config(), Box::new(backend.clone()))
            .expect("valid config must construct plugin")
            .with_listener(Arc::new(RecordingMenuListener {
                events: Arc::clone(&recorded),
                notify_tx: seen_tx,
            }));

        assert!(matches!(
            plugin.set_enabled("file.save", false),
            Err(MenuError::NotInitialized)
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "MenuApp",
            "dev.draki.menu",
            EngineKind::Iced,
            TargetPlatform::Macos,
            32,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();
        assert_eq!(backend.create_count(), 1);
        assert!(backend.is_active());

        host.notify_window_ready(&WindowHandleRef::headless("main"))
            .unwrap();
        assert_eq!(backend.attached_windows(), vec!["main".to_string()]);

        // Trigger action, check, unknown, and submenu items via headless backend.
        assert!(backend.trigger_item("file.save").unwrap());
        assert!(backend.trigger_item("view.wrap").unwrap());
        assert!(matches!(
            backend.trigger_item("missing.item"),
            Err(MenuError::ItemNotFound { ref id }) if id == "missing.item"
        ));
        assert!(matches!(
            backend.trigger_item("file"),
            Err(MenuError::BackendFailed(ref msg)) if msg.contains("submenu `file`")
        ));

        // Mutate via SystemEvent::Plugin using both pluginEffect newline format and JSON format.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_enabled",
            "file.save\nfalse",
        )));
        assert!(!backend.item_state("file.save").unwrap().enabled);
        assert!(!backend.trigger_item("file.save").unwrap());

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_enabled",
            r#"{"id":"file.save","enabled":true}"#,
        )));
        assert!(backend.item_state("file.save").unwrap().enabled);

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_checked",
            "view.wrap\nfalse",
        )));
        assert_eq!(
            backend.item_state("view.wrap").unwrap().checked,
            Some(false)
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_checked",
            r#"{"id":"ctx.pin","checked":false}"#,
        )));
        assert_eq!(backend.item_state("ctx.pin").unwrap().checked, Some(false));

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_label",
            "file.save\nSave Changes",
        )));
        assert_eq!(
            backend.item_state("file.save").unwrap().label,
            "Save Changes"
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_label",
            r#"{"id":"file.save","label":"Save Document"}"#,
        )));
        assert_eq!(
            backend.item_state("file.save").unwrap().label,
            "Save Document"
        );

        // Exercise all three popup wire encodings: plain id, 3-line pluginEffect id\nx\ny, and JSON.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "popup",
            "editor-context",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "popup",
            "editor-context\n64.0\n96.5",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "popup",
            r#"{"id":"editor-context","x":120.5,"y":240.0}"#,
        )));

        // Outbound event kinds and unrelated plugins must not trigger feedback loops.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "item_clicked",
            r#"{"kind":"item_clicked","id":"file.save"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "other-plugin",
            "popup",
            "editor-context",
        )));

        let expected_events = vec![
            MenuEvent::ItemClicked {
                id: "file.save".to_string(),
            },
            MenuEvent::CheckToggled {
                id: "view.wrap".to_string(),
                checked: true,
            },
            MenuEvent::ContextMenuOpened {
                id: "editor-context".to_string(),
                x: None,
                y: None,
            },
            MenuEvent::ContextMenuOpened {
                id: "editor-context".to_string(),
                x: Some(64.0),
                y: Some(96.5),
            },
            MenuEvent::ContextMenuOpened {
                id: "editor-context".to_string(),
                x: Some(120.5),
                y: Some(240.0),
            },
        ];

        for expected in &expected_events {
            seen_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("menu event must reach listener");
            let cmd = cmd_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("menu event must reach AppHandle");
            match cmd {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, expected.event_kind());
                    assert_eq!(
                        serde_json::from_str::<MenuEvent>(&pe.payload).unwrap(),
                        *expected
                    );
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
        }

        // Invalid plugin commands emit structured `"error"` events with exact failure causes.
        let invalid_dispatches = [
            ("set_checked", "file.save\ntrue", "is not a check item"),
            (
                "popup",
                "nonexistent-menu",
                "context menu `nonexistent-menu` was not found",
            ),
            ("popup", "", "menu id must not be empty"),
            ("popup", "editor-context\n10", "expected menu id"),
            (
                "popup",
                "editor-context\nNaN\n10",
                "coordinates must be finite",
            ),
            (
                "popup",
                r#"{"id":"editor-context","x":10}"#,
                "x and y must both be finite numbers or both omitted",
            ),
            ("set_label", "file.save\n   ", "label must not be empty"),
            (
                "set_enabled",
                "bad-payload-without-newline",
                "expected `id\\n<enabled>` or JSON object",
            ),
            ("set_enabled", "file.save\nyes", "invalid boolean `yes`"),
        ];
        for (kind, payload, _) in &invalid_dispatches {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                *kind,
                *payload,
            )));
        }

        for (expected_kind, _, expected_msg) in &invalid_dispatches {
            match cmd_rx.try_recv().expect("expected error event on bus") {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "error");
                    let body: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(body["kind"].as_str(), Some(*expected_kind));
                    let msg = body["error"]
                        .as_str()
                        .expect("error field must be a string");
                    assert!(
                        msg.contains(expected_msg),
                        "unexpected error for `{expected_kind}`: {msg}"
                    );
                }
                other => panic!("expected error AppCommand::Plugin, got {other:?}"),
            }
        }
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "no stray commands should remain on bus"
        );
        assert_eq!(
            seen_rx.try_recv(),
            Err(flume::TryRecvError::Empty),
            "no stray listener notifications should remain"
        );

        assert_eq!(
            backend.popup_history(),
            vec![
                ContextMenuPopupRecord {
                    menu_id: "editor-context".to_string(),
                    position: None,
                },
                ContextMenuPopupRecord {
                    menu_id: "editor-context".to_string(),
                    position: Some((64.0, 96.5)),
                },
                ContextMenuPopupRecord {
                    menu_id: "editor-context".to_string(),
                    position: Some((120.5, 240.0)),
                },
            ]
        );
        assert_eq!(
            *recorded
                .lock()
                .expect("recorded menu events mutex poisoned"),
            expected_events
        );

        drop(host);
        assert!(
            !backend.is_active(),
            "dropping AppLifecycle must tear down active menu handle"
        );
    }

    #[test]
    fn enforces_web_and_desktop_targets_boot_errors_and_raii_drop_stops_pump_before_handle() {
        let wasm_plugin = MenuPlugin::web(sample_menu_config()).unwrap();
        assert_eq!(wasm_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(wasm_plugin.supported_engines(), GUI_ENGINES);
        assert!(wasm_plugin.metadata().supports_engine(EngineKind::Gpui));
        assert!(wasm_plugin.metadata().supports_target(TargetPlatform::Wasm));

        #[cfg(not(target_arch = "wasm32"))]
        {
            use draki_runtime::NATIVE_GUI_ENGINES;

            for native_plugin in [
                MenuPlugin::new(sample_menu_config()).unwrap(),
                MenuPlugin::with_backend(sample_menu_config(), Box::new(NativeMenuBackend::new()))
                    .unwrap(),
            ] {
                assert_eq!(
                    native_plugin.supported_targets(),
                    &[TargetPlatform::Macos, TargetPlatform::Windows]
                );
                assert!(
                    !native_plugin
                        .metadata()
                        .supports_target(TargetPlatform::Linux)
                );
                assert_eq!(native_plugin.supported_engines(), NATIVE_GUI_ENGINES);
                assert!(
                    !native_plugin
                        .metadata()
                        .supports_target(TargetPlatform::Wasm)
                );
                let mut reject_wasm = AppLifecycle::with_target_and_capacity(
                    "WebRejectNativeMenu",
                    "dev.draki.webrejectnativemenu",
                    EngineKind::Gpui,
                    TargetPlatform::Wasm,
                    4,
                );
                assert!(matches!(
                    reject_wasm.register_plugin(native_plugin),
                    Err(PluginError::UnsupportedPlatform {
                        plugin: PLUGIN_NAME,
                        target: TargetPlatform::Wasm,
                    })
                ));
            }
        }

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebMenu",
            "dev.draki.webmenu",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        wasm_host
            .register_plugin(wasm_plugin)
            .expect("menu plugin must support EngineKind::Gpui + TargetPlatform::Wasm");
        wasm_host
            .boot()
            .expect("web menu boot must succeed without spawning an OS event pump thread");

        let (_, rx_fail) = flume::bounded(1);
        let mut failing = OrderingBackend::new(rx_fail);
        failing.fail_create = Some("native menu unavailable".to_string());
        let fail_plugin =
            MenuPlugin::with_backend(sample_menu_config(), Box::new(failing)).unwrap();
        let mut fail_host = AppLifecycle::with_target_and_capacity(
            "FailMenu",
            "dev.draki.failmenu",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        fail_host.register_plugin(fail_plugin).unwrap();
        let boot_err = fail_host
            .boot()
            .expect_err("backend creation error must fail boot");
        assert!(matches!(
            boot_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message,
            } if message.contains("native menu unavailable")
        ));

        // Direct drop of MenuPlugin without explicit on_shutdown stops pump BEFORE handle drops.
        let (_tx, rx) = flume::bounded(1);
        let backend = OrderingBackend::new(rx);
        let dropped = Arc::clone(&backend.dropped);
        let drop_log = Arc::clone(&backend.drop_log);
        let mut direct_plugin =
            MenuPlugin::with_backend(sample_menu_config(), Box::new(backend)).unwrap();

        let mut lifecycle = AppLifecycle::with_target_and_capacity(
            "DirectDrop",
            "dev.draki.direct",
            EngineKind::Iced,
            TargetPlatform::Macos,
            4,
        );
        let booted_ctx = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&booted_ctx);
        lifecycle.on_boot(move |ctx| {
            let mut guard = slot.lock().expect("ctx mutex poisoned");
            *guard = Some(ctx.clone());
            Ok(())
        });
        lifecycle.boot().unwrap();
        let ctx = {
            let mut guard = booted_ctx.lock().expect("ctx mutex poisoned");
            guard.take().unwrap()
        };

        direct_plugin.on_boot(&ctx).unwrap();
        assert!(!dropped.load(Ordering::SeqCst));
        drop(direct_plugin);

        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(
            *drop_log.lock().expect("drop log mutex poisoned"),
            vec!["pump_stopped", "handle_dropped"],
            "event pump must stop completely before menu handle is dropped"
        );

        // Explicit on_shutdown also stops pump before dropping handle and marks plugin inactive,
        // and on_window_ready propagates backend attach failures as PluginError::OperationFailed.
        let (_tx2, rx2) = flume::bounded(1);
        let mut shutdown_backend = OrderingBackend::new(rx2);
        shutdown_backend.fail_attach = Some("hwnd rejected".to_string());
        let shutdown_log = Arc::clone(&shutdown_backend.drop_log);
        let mut shutdown_plugin =
            MenuPlugin::with_backend(sample_menu_config(), Box::new(shutdown_backend)).unwrap();
        shutdown_plugin.on_boot(&ctx).unwrap();
        let attach_err = shutdown_plugin
            .on_window_ready(&ctx, &WindowHandleRef::headless("win"))
            .expect_err("attach_window failure must propagate");
        assert!(matches!(
            attach_err,
            PluginError::OperationFailed {
                plugin: PLUGIN_NAME,
                ref message,
            } if message.contains("hwnd rejected")
        ));

        shutdown_plugin.on_shutdown(&ctx);
        assert_eq!(
            *shutdown_log.lock().expect("drop log mutex poisoned"),
            vec!["pump_stopped", "handle_dropped"]
        );
        assert!(matches!(
            shutdown_plugin.set_enabled("file.save", true),
            Err(MenuError::NotInitialized)
        ));
    }

    #[test]
    fn direct_plugin_mutation_methods_update_state_and_reject_invalid_targets() {
        let backend = InMemoryMenuBackend::new();
        let mut plugin =
            MenuPlugin::with_backend(sample_menu_config(), Box::new(backend.clone())).unwrap();

        let mut lifecycle = AppLifecycle::with_target_and_capacity(
            "DirectMut",
            "dev.draki.directmut",
            EngineKind::Gpui,
            TargetPlatform::Windows,
            8,
        );
        let booted_ctx = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&booted_ctx);
        lifecycle.on_boot(move |ctx| {
            let mut guard = slot.lock().expect("ctx mutex poisoned");
            *guard = Some(ctx.clone());
            Ok(())
        });
        lifecycle.boot().unwrap();
        let ctx = {
            let mut guard = booted_ctx.lock().expect("ctx mutex poisoned");
            guard.take().unwrap()
        };

        // Calling MenuPlugin::on_boot directly twice must be idempotent without re-creating backend.
        plugin.on_boot(&ctx).unwrap();
        plugin.on_boot(&ctx).unwrap();
        assert_eq!(backend.create_count(), 1);
        assert!(backend.is_active());

        // Disabling submenu "file" blocks descendant triggers in InMemoryMenuBackend without toggling checks!
        plugin.set_enabled("file", false).unwrap();
        assert!(!backend.item_state("file").unwrap().enabled);
        assert!(!plugin.trigger_item("file.save").unwrap());
        assert!(!plugin.trigger_item("view.wrap").unwrap());
        assert_eq!(
            backend.item_state("view.wrap").unwrap().checked,
            Some(false),
            "check item under disabled submenu must not toggle"
        );
        plugin.set_enabled("file", true).unwrap();

        plugin.set_checked("view.wrap", true).unwrap();
        assert_eq!(backend.item_state("view.wrap").unwrap().checked, Some(true));

        plugin.set_label("view.wrap", "Soft Wrap").unwrap();
        assert_eq!(backend.item_state("view.wrap").unwrap().label, "Soft Wrap");

        plugin
            .popup_context_menu("editor-context", Some((10.0, 20.0)))
            .unwrap();
        assert_eq!(
            backend.popup_history(),
            vec![ContextMenuPopupRecord {
                menu_id: "editor-context".to_string(),
                position: Some((10.0, 20.0)),
            }]
        );

        assert!(matches!(
            plugin.set_enabled("missing", true),
            Err(MenuError::ItemNotFound { ref id }) if id == "missing"
        ));
        assert!(matches!(
            plugin.set_checked("file.save", true),
            Err(MenuError::ItemNotCheckable { ref id }) if id == "file.save"
        ));
        assert!(matches!(
            plugin.set_label("file.save", "  "),
            Err(MenuError::EmptyLabel { ref id }) if id == "file.save"
        ));
        assert!(matches!(
            plugin.popup_context_menu("unknown", None),
            Err(MenuError::ContextMenuNotFound { ref id }) if id == "unknown"
        ));
    }

    #[test]
    fn deserializes_typescript_serialize_menu_config_wire_format() {
        let ts_json = r#"{
            "menu_bar": {
                "items": [
                    {
                        "kind": "submenu",
                        "id": "file",
                        "label": "File",
                        "enabled": true,
                        "items": [
                            {
                                "kind": "action",
                                "id": "file.save",
                                "label": "Save",
                                "accelerator": "CmdOrCtrl+S",
                                "enabled": true
                            },
                            {
                                "kind": "check",
                                "id": "view.wrap",
                                "label": "Word Wrap",
                                "accelerator": null,
                                "enabled": true,
                                "checked": true
                            },
                            { "kind": "separator" },
                            { "kind": "predefined", "predefined": "quit" }
                        ]
                    }
                ]
            },
            "context_menus": [
                {
                    "id": "editor-ctx",
                    "items": [
                        { "kind": "predefined", "predefined": "copy" },
                        { "kind": "predefined", "predefined": "paste" }
                    ]
                }
            ]
        }"#;

        let expected = MenuConfig::new()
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
                        accelerator: None,
                        enabled: true,
                        checked: true,
                    },
                    MenuItem::Separator,
                    MenuItem::Predefined(PredefinedMenuItem::Quit),
                ],
            }]))
            .with_context_menu(ContextMenuConfig::new(
                "editor-ctx",
                vec![
                    MenuItem::Predefined(PredefinedMenuItem::Copy),
                    MenuItem::Predefined(PredefinedMenuItem::Paste),
                ],
            ));

        let parsed: MenuConfig = serde_json::from_str(ts_json)
            .expect("TypeScript wire JSON must deserialize into Rust MenuConfig");
        parsed
            .validate_for_platform(TargetPlatform::Macos)
            .expect("deserialized config must validate");
        assert_eq!(parsed, expected);

        let empty_wire: MenuConfig =
            serde_json::from_str(r#"{"menu_bar":null,"context_menus":[]}"#).unwrap();
        assert_eq!(empty_wire, MenuConfig::new());

        // Minimal wire JSON omitting optional fields must populate serde defaults accurately.
        let defaulted: MenuConfig = serde_json::from_str(
            r#"{"menu_bar":{"items":[{"kind":"action","id":"a","label":"A"},{"kind":"check","id":"c","label":"C"},{"kind":"submenu","id":"s","label":"S"}]}}"#,
        )
        .unwrap();
        assert_eq!(
            defaulted,
            MenuConfig::new().with_menu_bar(MenuBarConfig::new(vec![
                MenuItem::Action {
                    id: "a".to_string(),
                    label: "A".to_string(),
                    accelerator: None,
                    enabled: true,
                },
                MenuItem::Check {
                    id: "c".to_string(),
                    label: "C".to_string(),
                    accelerator: None,
                    enabled: true,
                    checked: false,
                },
                MenuItem::Submenu {
                    id: "s".to_string(),
                    label: "S".to_string(),
                    enabled: true,
                    items: vec![],
                },
            ]))
        );

        let all_predefined_wire = [
            ("copy", PredefinedMenuItem::Copy),
            ("cut", PredefinedMenuItem::Cut),
            ("paste", PredefinedMenuItem::Paste),
            ("select_all", PredefinedMenuItem::SelectAll),
            ("undo", PredefinedMenuItem::Undo),
            ("redo", PredefinedMenuItem::Redo),
            ("minimize", PredefinedMenuItem::Minimize),
            ("maximize", PredefinedMenuItem::Maximize),
            ("close_window", PredefinedMenuItem::CloseWindow),
            ("quit", PredefinedMenuItem::Quit),
            ("about", PredefinedMenuItem::About),
            ("hide", PredefinedMenuItem::Hide),
            ("hide_others", PredefinedMenuItem::HideOthers),
            ("show_all", PredefinedMenuItem::ShowAll),
        ];
        for (wire_name, expected_variant) in all_predefined_wire {
            let json = format!(r#"{{"kind":"predefined","predefined":"{wire_name}"}}"#);
            let parsed_item: MenuItem = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed_item, MenuItem::Predefined(expected_variant));
            assert_eq!(serde_json::to_string(&parsed_item).unwrap(), json);
        }
    }

    #[test]
    fn enforces_trigger_command_finite_popup_coords_modifier_deser_and_payload_boundaries() {
        let bad_mods: Result<AcceleratorModifiers, _> = serde_json::from_str("255");
        assert!(bad_mods.is_err(), "unknown modifier bits must be rejected");
        let parsed_from_str: Accelerator = "Alt+F4".parse().expect("FromStr must parse Alt+F4");
        assert_eq!(parsed_from_str.to_string(), "Alt+F4");

        // Rejects untrimmed / newline / curly-prefixed identifiers uniformly.
        for bad_id in [" save", "save ", "a\nb", "{json}"] {
            let cfg = MenuConfig::new().with_menu_bar(MenuBarConfig::new(vec![MenuItem::Action {
                id: bad_id.to_string(),
                label: "Save".to_string(),
                accelerator: None,
                enabled: true,
            }]));
            assert!(
                matches!(cfg.validate(), Err(MenuError::InvalidPayload { .. })),
                "bad id `{bad_id:?}` must be rejected"
            );
        }

        // Direct non-finite popup coords fail fast before backend.
        let backend = InMemoryMenuBackend::new();
        let mut plugin =
            MenuPlugin::with_backend(sample_menu_config(), Box::new(backend.clone())).unwrap();
        assert!(matches!(
            plugin.set_checked("view.wrap", true),
            Err(MenuError::NotInitialized)
        ));
        assert!(matches!(
            plugin.set_label("file.save", "X"),
            Err(MenuError::NotInitialized)
        ));
        assert!(matches!(
            plugin.popup_context_menu("editor-context", None),
            Err(MenuError::NotInitialized)
        ));
        assert!(matches!(
            plugin.popup_context_menu("editor-context", Some((f32::NAN, 10.0))),
            Err(MenuError::InvalidPayload { ref kind, .. }) if kind == "popup"
        ));
        assert!(matches!(
            plugin.popup_context_menu("editor-context", Some((10.0, f32::INFINITY))),
            Err(MenuError::InvalidPayload { ref kind, .. }) if kind == "popup"
        ));

        // End-to-end "trigger" and set_checked(true) over SystemEvent::Plugin.
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let (notify_tx, notify_rx) = flume::bounded(16);
        let plugin = plugin.with_listener(Arc::new(RecordingMenuListener {
            events: Arc::clone(&recorded),
            notify_tx,
        }));
        let mut host = AppLifecycle::with_target_and_capacity(
            "TriggerTest",
            "dev.draki.trigger",
            EngineKind::Iced,
            TargetPlatform::Macos,
            32,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "trigger",
            "file.save",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "trigger",
            "view.wrap",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_checked",
            "view.wrap\ntrue",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "popup",
            "editor-context\n-12.5\n-4.0",
        )));

        for _ in 0..3 {
            notify_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("menu event must arrive");
        }
        assert_eq!(
            *recorded.lock().expect("recorded mutex poisoned"),
            vec![
                MenuEvent::ItemClicked {
                    id: "file.save".to_string()
                },
                MenuEvent::CheckToggled {
                    id: "view.wrap".to_string(),
                    checked: true
                },
                MenuEvent::ContextMenuOpened {
                    id: "editor-context".to_string(),
                    x: Some(-12.5),
                    y: Some(-4.0),
                },
            ]
        );
        assert_eq!(backend.item_state("view.wrap").unwrap().checked, Some(true));

        // Malformed payloads must emit structured error events rather than panicking.
        for (kind, bad_payload) in [
            ("popup", "{bad-json"),
            ("popup", "editor-context\nabc\n10"),
            ("set_enabled", " \ntrue"),
            ("set_checked", "view.wrap\nmaybe"),
            ("set_label", "file.save"),
            ("trigger", "file\nsave"),
        ] {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                kind,
                bad_payload,
            )));
        }

        let mut error_kinds = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let AppCommand::Plugin(pe) = cmd
                && pe.kind == "error"
            {
                let v: serde_json::Value = serde_json::from_str(&pe.payload).unwrap();
                error_kinds.push(v["kind"].as_str().unwrap().to_string());
            }
        }
        assert_eq!(
            error_kinds,
            vec![
                "popup",
                "popup",
                "set_enabled",
                "set_checked",
                "set_label",
                "trigger",
            ]
        );
    }

    #[test]
    fn web_menu_backend_stores_trees_matches_accelerators_and_fires_callbacks_without_threads() {
        let callback_events = Arc::new(Mutex::new(Vec::new()));
        let cb_log = Arc::clone(&callback_events);
        let backend = WebMenuBackend::new().with_on_event(move |ev| {
            cb_log
                .lock()
                .expect("callback log mutex poisoned")
                .push(ev.clone());
        });

        let listener_events = Arc::new(Mutex::new(Vec::new()));
        let (notify_tx, _notify_rx) = flume::bounded(16);
        let plugin = MenuPlugin::with_backend(sample_menu_config(), Box::new(backend.clone()))
            .unwrap()
            .with_listener(Arc::new(RecordingMenuListener {
                events: Arc::clone(&listener_events),
                notify_tx,
            }));

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebMenuDemo",
            "dev.draki.webmenudemo",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        assert!(backend.is_active());
        assert!(backend.menu_bar().is_some());
        assert_eq!(backend.context_menus().len(), 1);
        assert!(backend.context_menu("editor-context").is_some());

        // Match and trigger accelerator shortcuts synchronously without OS threads.
        let save_accel = Accelerator::parse("CmdOrCtrl+S").unwrap();
        assert_eq!(
            backend.match_accelerator(save_accel).as_deref(),
            Some("file.save")
        );
        assert_eq!(
            backend.handle_accelerator(save_accel).unwrap().as_deref(),
            Some("file.save")
        );

        let wrap_accel = Accelerator::parse("Alt+Z").unwrap();
        assert_eq!(
            backend
                .handle_key_event(wrap_accel.key(), wrap_accel.modifiers())
                .unwrap()
                .as_deref(),
            Some("view.wrap")
        );
        assert_eq!(backend.item_state("view.wrap").unwrap().checked, Some(true));

        // Disabling an item stops accelerator matching and updates the stored menu tree.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_enabled",
            "file.save\nfalse",
        )));
        assert_eq!(backend.match_accelerator(save_accel), None);
        assert_eq!(backend.handle_accelerator(save_accel).unwrap(), None);

        // Updating labels and triggering / opening context menus over the bus drains inline events.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_label",
            "view.wrap\nToggle Wrap",
        )));
        assert_eq!(
            backend.item_state("view.wrap").unwrap().label,
            "Toggle Wrap"
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "popup",
            "editor-context\n10.0\n20.0",
        )));
        assert_eq!(
            backend.active_context_menu(),
            Some(ContextMenuPopupRecord {
                menu_id: "editor-context".to_string(),
                position: Some((10.0, 20.0)),
            })
        );
        backend.dismiss_context_menu();
        assert!(backend.active_context_menu().is_none());

        let cb_snapshot = callback_events
            .lock()
            .expect("callback log mutex poisoned")
            .clone();
        assert_eq!(
            cb_snapshot,
            vec![
                MenuEvent::ItemClicked {
                    id: "file.save".to_string(),
                },
                MenuEvent::CheckToggled {
                    id: "view.wrap".to_string(),
                    checked: true,
                },
                MenuEvent::ContextMenuOpened {
                    id: "editor-context".to_string(),
                    x: Some(10.0),
                    y: Some(20.0),
                },
            ]
        );

        // Inline draining delivered all 3 events synchronously to the listener and AppHandle.
        assert_eq!(
            *listener_events
                .lock()
                .expect("listener events mutex poisoned"),
            cb_snapshot
        );
        let bus_events: Vec<MenuEvent> = cmd_rx
            .try_iter()
            .filter_map(|cmd| match cmd {
                AppCommand::Plugin(pe) if pe.plugin == PLUGIN_NAME => {
                    serde_json::from_str::<MenuEvent>(&pe.payload).ok()
                }
                _ => None,
            })
            .collect();
        assert_eq!(bus_events, cb_snapshot);
    }

    #[test]
    fn window_closed_detaches_windows_individually_without_dropping_live_siblings() {
        let backend = InMemoryMenuBackend::new();
        let plugin =
            MenuPlugin::with_backend(sample_menu_config(), Box::new(backend.clone())).unwrap();
        let mut host = AppLifecycle::with_target_and_capacity(
            "MultiWinMenu",
            "dev.draki.multiwinmenu",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        host.notify_window_ready(&WindowHandleRef::headless("main"))
            .unwrap();
        host.notify_window_ready(&WindowHandleRef::headless("inspector"))
            .unwrap();
        assert_eq!(
            backend.attached_windows(),
            vec!["main".to_string(), "inspector".to_string()]
        );

        // Closing one window detaches only that window while preserving live siblings.
        host.dispatch_event(&SystemEvent::WindowClosed {
            window_id: "inspector".to_string(),
        });
        assert_eq!(backend.attached_windows(), vec!["main".to_string()]);

        // Closing an unknown or already-closed window is a safe no-op.
        host.dispatch_event(&SystemEvent::WindowClosed {
            window_id: "inspector".to_string(),
        });
        assert_eq!(backend.attached_windows(), vec!["main".to_string()]);

        // Closing the final window leaves no attached windows.
        host.dispatch_event(&SystemEvent::WindowClosed {
            window_id: "main".to_string(),
        });
        assert!(backend.attached_windows().is_empty());
    }

    #[test]
    fn web_menu_dispatches_inline_immediately_enforces_ancestor_submenus_and_bounds_popup_history()
    {
        // Build a 2-level nested submenu tree so we test both direct parent and grandparent disablement.
        let nested_cfg = MenuConfig::new()
            .with_menu_bar(MenuBarConfig::new(vec![MenuItem::Submenu {
                id: "file".to_string(),
                label: "File".to_string(),
                enabled: true,
                items: vec![MenuItem::Submenu {
                    id: "file.export".to_string(),
                    label: "Export".to_string(),
                    enabled: true,
                    items: vec![
                        MenuItem::Action {
                            id: "file.export.pdf".to_string(),
                            label: "Export PDF".to_string(),
                            accelerator: Some("Ctrl+E".to_string()),
                            enabled: true,
                        },
                        MenuItem::Check {
                            id: "file.export.embed".to_string(),
                            label: "Embed Fonts".to_string(),
                            accelerator: Some("Ctrl+Shift+E".to_string()),
                            enabled: true,
                            checked: false,
                        },
                    ],
                }],
            }]))
            .with_context_menu(ContextMenuConfig::new("ctx-1", vec![]))
            .with_context_menu(ContextMenuConfig::new("ctx-2", vec![]))
            .with_context_menu(ContextMenuConfig::new("ctx-3", vec![]))
            .with_context_menu(ContextMenuConfig::new("ctx-4", vec![]));

        let backend = WebMenuBackend::with_popup_history_capacity(2);
        // Re-entrancy check (Rule 16): callback queries backend state without deadlocking.
        let state_check_backend = backend.clone();
        let observed_during_cb = Arc::new(Mutex::new(Vec::new()));
        let cb_capture = Arc::clone(&observed_during_cb);
        backend.on_event(move |ev| {
            let active = state_check_backend.is_active();
            cb_capture
                .lock()
                .expect("cb capture mutex poisoned")
                .push((ev.clone(), active));
        });

        let listener_events = Arc::new(Mutex::new(Vec::new()));
        let (notify_tx, _notify_rx) = flume::bounded(16);
        let plugin = MenuPlugin::with_backend(nested_cfg, Box::new(backend.clone()))
            .unwrap()
            .with_listener(Arc::new(RecordingMenuListener {
                events: Arc::clone(&listener_events),
                notify_tx,
            }));

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebMenuImmediate",
            "dev.draki.webmenu.immediate",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            32,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        let assert_next_menu_event = |expected: MenuEvent| match cmd_rx
            .try_recv()
            .expect("inline web menu must emit immediately to AppHandle")
        {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, expected.event_kind());
                assert_eq!(
                    serde_json::from_str::<MenuEvent>(&pe.payload).unwrap(),
                    expected
                );
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        };

        // 1. handle_accelerator, handle_key_event, and trigger_item dispatch IMMEDIATELY
        //    to listener AND AppHandle without calling popup_context_menu or drain_inline_events!
        let pdf_accel = Accelerator::parse("Ctrl+E").unwrap();
        assert_eq!(
            backend.handle_accelerator(pdf_accel).unwrap().as_deref(),
            Some("file.export.pdf")
        );
        assert_eq!(
            *listener_events
                .lock()
                .expect("listener events mutex poisoned"),
            vec![MenuEvent::ItemClicked {
                id: "file.export.pdf".to_string()
            }]
        );
        assert_next_menu_event(MenuEvent::ItemClicked {
            id: "file.export.pdf".to_string(),
        });

        let embed_accel = Accelerator::parse("Ctrl+Shift+E").unwrap();
        assert_eq!(
            backend
                .handle_key_event(embed_accel.key(), embed_accel.modifiers())
                .unwrap()
                .as_deref(),
            Some("file.export.embed")
        );
        assert_next_menu_event(MenuEvent::CheckToggled {
            id: "file.export.embed".to_string(),
            checked: true,
        });

        assert!(backend.trigger_item("file.export.pdf").unwrap());
        assert_next_menu_event(MenuEvent::ItemClicked {
            id: "file.export.pdf".to_string(),
        });
        assert_eq!(
            *observed_during_cb
                .lock()
                .expect("cb capture mutex poisoned"),
            vec![
                (
                    MenuEvent::ItemClicked {
                        id: "file.export.pdf".to_string(),
                    },
                    true,
                ),
                (
                    MenuEvent::CheckToggled {
                        id: "file.export.embed".to_string(),
                        checked: true,
                    },
                    true,
                ),
                (
                    MenuEvent::ItemClicked {
                        id: "file.export.pdf".to_string(),
                    },
                    true,
                ),
            ]
        );

        // 2. Disabling grandparent submenu "file" blocks all nested descendant items & accelerators,
        //    while directly triggering a submenu (even when disabled) still returns a submenu error.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_enabled",
            "file\nfalse",
        )));
        assert!(matches!(
            backend.trigger_item("file"),
            Err(MenuError::BackendFailed(ref msg)) if msg.contains("submenu")
        ));
        assert!(matches!(
            backend.trigger_item("file.export"),
            Err(MenuError::BackendFailed(ref msg)) if msg.contains("submenu")
        ));
        assert_eq!(backend.match_accelerator(pdf_accel), None);
        assert_eq!(backend.match_accelerator(embed_accel), None);
        assert_eq!(backend.handle_accelerator(pdf_accel).unwrap(), None);
        assert!(!backend.trigger_item("file.export.pdf").unwrap());
        assert!(!backend.trigger_item("file.export.embed").unwrap());
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // 3. Re-enabling "file" while disabling immediate parent "file.export" still blocks leaves.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_enabled",
            "file\ntrue",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_enabled",
            "file.export\nfalse",
        )));
        assert_eq!(backend.match_accelerator(pdf_accel), None);
        assert!(!backend.trigger_item("file.export.pdf").unwrap());
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // Re-enabling "file.export" restores matching and triggering.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_enabled",
            "file.export\ntrue",
        )));
        assert_eq!(
            backend.match_accelerator(pdf_accel).as_deref(),
            Some("file.export.pdf")
        );
        assert!(backend.trigger_item("file.export.pdf").unwrap());
        assert_next_menu_event(MenuEvent::ItemClicked {
            id: "file.export.pdf".to_string(),
        });

        // 4. Popup history is bounded as a FIFO ring buffer (capacity 2) and capacity 0 clamps to 1.
        for menu_id in ["ctx-1", "ctx-2", "ctx-3", "ctx-4"] {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "popup",
                menu_id,
            )));
            assert_next_menu_event(MenuEvent::ContextMenuOpened {
                id: menu_id.to_string(),
                x: None,
                y: None,
            });
        }
        let history_ids: Vec<String> = backend
            .popup_history()
            .into_iter()
            .map(|r| r.menu_id)
            .collect();
        assert_eq!(history_ids, vec!["ctx-3", "ctx-4"]);

        // 5. Shutdown detaches inline dispatcher and deactivates backend cleanly.
        host.shutdown();
        assert!(!backend.is_active());
        assert!(matches!(
            backend.trigger_item("file.export.pdf"),
            Err(MenuError::NotInitialized)
        ));
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // Capacity 0 clamps safely to 1.
        let cap_zero = WebMenuBackend::with_popup_history_capacity(0);
        let cap_cfg = MenuConfig::new()
            .with_context_menu(ContextMenuConfig::new("a", vec![]))
            .with_context_menu(ContextMenuConfig::new("b", vec![]));
        let mut cap_created = cap_zero.create(&cap_cfg).unwrap();
        cap_created.handle.popup_context_menu("a", None).unwrap();
        cap_created.handle.popup_context_menu("b", None).unwrap();
        assert_eq!(
            cap_zero
                .popup_history()
                .into_iter()
                .map(|r| r.menu_id)
                .collect::<Vec<_>>(),
            vec!["b"]
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn mock_io_routes_new_with_all_targets_and_journals_register_and_popup() {
        use draki_runtime::mock_io::{MockIoHub, install_scoped};

        let hub = Arc::new(MockIoHub::new());
        {
            let _guard = install_scoped(Arc::clone(&hub));

            let plugin = MenuPlugin::new(sample_menu_config()).expect("create mock menu plugin");
            assert_eq!(plugin.supported_targets(), ALL_TARGETS);
            assert_eq!(plugin.supported_engines(), GUI_ENGINES);

            // Works on Linux CI as well as macOS, Windows, and Wasm!
            let mut host = AppLifecycle::with_target_and_capacity(
                "MockMenuLinux",
                "dev.draki.mockmenu.linux",
                EngineKind::Gpui,
                TargetPlatform::Linux,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(plugin)
                .expect("mock menu plugin must register on Linux/ALL_TARGETS");
            host.boot().expect("boot mock menu plugin");

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "popup",
                r#"{"id":"editor-context","x":48.0,"y":96.0}"#,
            )));
            match rx
                .recv_timeout(Duration::from_secs(5))
                .expect("expected ContextMenuOpened event")
            {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "context_menu_opened");
                    let decoded: MenuEvent = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(
                        decoded,
                        MenuEvent::ContextMenuOpened {
                            id: "editor-context".to_string(),
                            x: Some(48.0),
                            y: Some(96.0),
                        }
                    );
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }

            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "trigger",
                "file.save",
            )));
            match rx
                .recv_timeout(Duration::from_secs(5))
                .expect("expected ItemClicked event")
            {
                AppCommand::Plugin(pe) => {
                    assert_eq!(pe.plugin, PLUGIN_NAME);
                    assert_eq!(pe.kind, "item_clicked");
                    let decoded: MenuEvent = serde_json::from_str(&pe.payload).unwrap();
                    assert_eq!(
                        decoded,
                        MenuEvent::ItemClicked {
                            id: "file.save".to_string()
                        }
                    );
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
        }

        let snap = hub.menu_snapshot();
        assert_eq!(snap.registered_menus.len(), 1);
        assert_eq!(snap.popups.len(), 1);
        assert!(snap.popups[0].contains("editor-context"));

        let journal = hub.journal();
        assert_eq!(journal.len(), 2);
        assert_eq!(journal[0].seq, 1);
        assert_eq!(journal[0].plugin, "menu");
        assert_eq!(journal[0].op, "register");
        assert_eq!(journal[1].seq, 2);
        assert_eq!(journal[1].plugin, "menu");
        assert_eq!(journal[1].op, "popup");
    }

    #[test]
    fn enforces_submenu_recursion_depth_item_count_bounds_and_iterative_collectors() {
        fn nested_chain(levels: usize) -> MenuItem {
            let mut current = MenuItem::Check {
                id: "leaf.check".to_string(),
                label: "Leaf Check".to_string(),
                accelerator: Some("CmdOrCtrl+L".to_string()),
                enabled: true,
                checked: true,
            };
            for depth in (1..=levels).rev() {
                current = MenuItem::Submenu {
                    id: format!("sub.{depth}"),
                    label: format!("Submenu {depth}"),
                    enabled: true,
                    items: vec![current],
                };
            }
            current
        }

        // Exact MAX_SUBMENU_DEPTH (16) validates cleanly.
        let max_valid_cfg = MenuConfig::new()
            .with_menu_bar(MenuBarConfig::new(vec![nested_chain(MAX_SUBMENU_DEPTH)]));
        max_valid_cfg
            .validate_for_platform(TargetPlatform::Macos)
            .expect("MAX_SUBMENU_DEPTH must validate");
        assert_eq!(
            max_valid_cfg.collect_clickable_item_ids(),
            std::collections::HashSet::from(["leaf.check".to_string()])
        );
        assert_eq!(
            max_valid_cfg.collect_check_item_states(),
            std::collections::HashMap::from([("leaf.check".to_string(), true)])
        );

        // MAX_SUBMENU_DEPTH + 1 (17) fails deterministically with SubmenuDepthExceeded.
        let too_deep_cfg = MenuConfig::new().with_menu_bar(MenuBarConfig::new(vec![nested_chain(
            MAX_SUBMENU_DEPTH + 1,
        )]));
        assert_eq!(
            too_deep_cfg.validate_for_platform(TargetPlatform::Linux),
            Err(MenuError::SubmenuDepthExceeded {
                id: format!("sub.{}", MAX_SUBMENU_DEPTH + 1),
                max_depth: MAX_SUBMENU_DEPTH,
            })
        );

        // Even a 256-level unvalidated chain never stack-overflows in iterative collectors.
        let synthetic_deep =
            MenuConfig::new().with_menu_bar(MenuBarConfig::new(vec![nested_chain(256)]));
        assert_eq!(synthetic_deep.collect_clickable_item_ids().len(), 1);
        assert_eq!(synthetic_deep.collect_check_item_states().len(), 1);

        // Total item count > MAX_MENU_ITEMS fails with TooManyItems.
        let oversized_items: Vec<MenuItem> = (0..=MAX_MENU_ITEMS)
            .map(|i| MenuItem::Action {
                id: format!("item.{i}"),
                label: format!("Item {i}"),
                accelerator: None,
                enabled: true,
            })
            .collect();
        let too_many_cfg = MenuConfig::new().with_menu_bar(MenuBarConfig::new(oversized_items));
        assert_eq!(
            too_many_cfg.validate(),
            Err(MenuError::TooManyItems {
                max_items: MAX_MENU_ITEMS,
            })
        );
    }

    #[test]
    fn hardens_accelerators_ids_labels_payload_bounds_and_cross_os_cmd_or_ctrl_parity() {
        // 1. Control-char, NUL, bidi-override, and oversized accelerator rejection.
        for bad_accel in [
            "Ctrl+\0S".to_string(),
            "Ctrl+\nS".to_string(),
            "Ctrl+S\r\n".to_string(),
            "\tAlt+F4".to_string(),
            "Ctrl+\x0bS".to_string(),
            "Ctrl+\x1bS".to_string(),
            "Ctrl+\u{202E}S".to_string(),
            format!("Ctrl+{}", "A".repeat(MAX_ACCELERATOR_BYTES + 1)),
        ] {
            for target in ALL_TARGETS {
                assert!(
                    matches!(
                        Accelerator::parse_for_platform(&bad_accel, *target),
                        Err(MenuError::InvalidAccelerator { .. })
                    ),
                    "expected InvalidAccelerator on {target} for {bad_accel:?}"
                );
            }
        }

        // 2. Control-char, NUL, bidi-override, and oversized IDs and labels rejected in config & runtime.
        for bad_id in [
            "save\0item".to_string(),
            "save\titem".to_string(),
            "save\x07item".to_string(),
            "save\u{202E}item".to_string(),
            "i".repeat(MAX_MENU_ID_BYTES + 1),
        ] {
            let cfg = MenuConfig::new().with_menu_bar(MenuBarConfig::new(vec![MenuItem::Action {
                id: bad_id.clone(),
                label: "Valid".to_string(),
                accelerator: None,
                enabled: true,
            }]));
            assert!(
                matches!(cfg.validate(), Err(MenuError::InvalidPayload { .. })),
                "expected InvalidPayload for id {bad_id:?}"
            );
        }

        for bad_label in [
            "Save\0Now".to_string(),
            "Save\nNow".to_string(),
            "Save\tNow".to_string(),
            "Save\u{202E}Now".to_string(),
            "L".repeat(MAX_MENU_LABEL_BYTES + 1),
        ] {
            let cfg = MenuConfig::new().with_menu_bar(MenuBarConfig::new(vec![MenuItem::Action {
                id: "save".to_string(),
                label: bad_label.clone(),
                accelerator: None,
                enabled: true,
            }]));
            assert!(
                matches!(cfg.validate(), Err(MenuError::InvalidPayload { .. })),
                "expected InvalidPayload for label {bad_label:?}"
            );
        }

        // 3. Cross-OS CmdOrCtrl normalization + shared-accelerator fallback across Macos/Windows/Linux/Wasm.
        let shared_cfg = MenuConfig::new()
            .with_menu_bar(MenuBarConfig::new(vec![MenuItem::Action {
                id: "bar.save".to_string(),
                label: "Save".to_string(),
                accelerator: Some("CmdOrCtrl+Alt+S".to_string()),
                enabled: true,
            }]))
            .with_context_menu(ContextMenuConfig::new(
                "ctx",
                vec![MenuItem::Action {
                    id: "ctx.save".to_string(),
                    label: "Quick Save".to_string(),
                    accelerator: Some("CmdOrCtrl+Alt+S".to_string()),
                    enabled: true,
                }],
            ));

        for (target, expected_mods) in [
            (
                TargetPlatform::Macos,
                AcceleratorModifiers::META.union(AcceleratorModifiers::ALT),
            ),
            (
                TargetPlatform::Windows,
                AcceleratorModifiers::CONTROL.union(AcceleratorModifiers::ALT),
            ),
            (
                TargetPlatform::Linux,
                AcceleratorModifiers::CONTROL.union(AcceleratorModifiers::ALT),
            ),
            (
                TargetPlatform::Wasm,
                AcceleratorModifiers::CONTROL.union(AcceleratorModifiers::ALT),
            ),
        ] {
            let web = WebMenuBackend::for_platform(target);
            assert_eq!(web.platform(), target);
            let mut created = web.create(&shared_cfg).unwrap();
            let expected_accel = Accelerator::new(expected_mods, AcceleratorKey::KeyS);
            assert_eq!(
                web.match_accelerator(expected_accel).as_deref(),
                Some("bar.save")
            );
            // Disabling bar.save falls back cleanly to enabled ctx.save sharing the shortcut!
            created.handle.set_enabled("bar.save", false).unwrap();
            assert_eq!(
                web.match_accelerator(expected_accel).as_deref(),
                Some("ctx.save")
            );
        }

        // 4. Burst popup history bounds on InMemoryMenuBackend & oversized/NUL bus payload errors.
        let mem_backend = InMemoryMenuBackend::with_popup_history_capacity(3);
        let plugin =
            MenuPlugin::with_backend(sample_menu_config(), Box::new(mem_backend.clone())).unwrap();
        let mut host = AppLifecycle::with_target_and_capacity(
            "MenuHardeningBus",
            "dev.draki.menu.hardening",
            EngineKind::Iced,
            TargetPlatform::Macos,
            32,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        for i in 0..10u32 {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "popup",
                format!("editor-context\n{i}.0\n0.0"),
            )));
        }
        let coords: Vec<Option<(f32, f32)>> = mem_backend
            .popup_history()
            .into_iter()
            .map(|r| r.position)
            .collect();
        assert_eq!(
            coords,
            vec![Some((7.0, 0.0)), Some((8.0, 0.0)), Some((9.0, 0.0))]
        );
        while cmd_rx.try_recv().is_ok() {}

        let huge_payload = "x".repeat(MAX_MENU_PAYLOAD_BYTES + 1);
        for (kind, bad) in [
            ("popup", huge_payload.as_str()),
            ("popup", "editor\0context"),
            ("set_label", "file.save\nBad\0Label"),
            ("set_label", "file.save\nBad\x1bLabel"),
            ("set_enabled", "file\0save\ntrue"),
            ("trigger", "file\tsave"),
        ] {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                kind,
                bad,
            )));
        }

        let mut err_count = 0usize;
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let AppCommand::Plugin(pe) = cmd
                && pe.plugin == PLUGIN_NAME
                && pe.kind == "error"
            {
                err_count += 1;
            }
        }
        assert_eq!(err_count, 6);
    }
}
