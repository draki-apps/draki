//! Window state persistence, vibrancy effects, and command controller plugin for Draki.

mod controller;
mod error;
mod state;
mod vibrancy;

use std::path::PathBuf;
use std::sync::Arc;

use draki_runtime::{
    BootContext, DrakiPlugin, EngineKind, PRIMARY_WINDOW_LABEL, PluginError, TargetPlatform,
    WindowHandleRef,
};

pub use controller::WindowController;
pub use error::WindowError;
pub use state::{
    FileWindowStateStore, InMemoryWindowStateStore, MAX_WINDOW_DIMENSION, MAX_WINDOW_POSITION,
    MAX_WINDOW_TITLE_CHARS, MIN_WINDOW_DIMENSION, MockIoWindowStateStore, VibrancyEffect,
    WEB_STORAGE_KEY_PREFIX, WebWindowStateStore, WindowState, WindowStateStore, WindowStateTracker,
    sanitize_window_title,
};
pub use vibrancy::{
    MockIoVibrancyBackend, NativeVibrancyBackend, VibrancyBackend, apply_vibrancy_effect,
};

/// Updates the browser tab title via `document.title` on `wasm32` (no-op on native targets).
pub fn apply_web_window_title(title: &str) -> Result<(), WindowError> {
    let sanitized = sanitize_window_title(title);
    #[cfg(target_arch = "wasm32")]
    {
        let window = web_sys::window().ok_or_else(|| WindowError::WebStorage {
            operation: "set_title",
            reason: "browser window is unavailable".to_string(),
        })?;
        let document = window.document().ok_or_else(|| WindowError::WebStorage {
            operation: "set_title",
            reason: "browser document is unavailable".to_string(),
        })?;
        document.set_title(&sanitized);
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = sanitized;
        Ok(())
    }
}

/// GUI plugin that restores saved window geometry on boot, applies vibrancy on window ready,
/// and persists window state on shutdown (with RAII `Drop` fallback).
pub struct WindowPlugin<S: WindowStateStore = FileWindowStateStore> {
    store: S,
    store_override: Option<Arc<dyn WindowStateStore>>,
    vibrancy_backend: Arc<dyn VibrancyBackend>,
    tracker: WindowStateTracker,
    strict_vibrancy: bool,
    booted: bool,
    persisted: bool,
}

impl WindowPlugin<FileWindowStateStore> {
    pub fn with_file(path: impl Into<PathBuf>) -> Self {
        let mut plugin = Self::new(FileWindowStateStore::new(path));
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            plugin.store_override = Some(Arc::new(MockIoWindowStateStore::new(Arc::clone(&hub))));
            plugin.vibrancy_backend = Arc::new(MockIoVibrancyBackend::new(hub));
        }
        plugin
    }

    pub fn for_app(app_id: &str) -> Result<Self, WindowError> {
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            let trimmed = app_id.trim();
            if draki_runtime::validate_app_id(app_id).is_err() || app_id != trimmed {
                return Err(WindowError::InvalidAppId {
                    app_id: app_id.to_string(),
                });
            }
            let mut plugin = Self::new(FileWindowStateStore::new(format!(
                "/mock/{trimmed}/window-state.json"
            )));
            plugin.store_override = Some(Arc::new(MockIoWindowStateStore::new(Arc::clone(&hub))));
            plugin.vibrancy_backend = Arc::new(MockIoVibrancyBackend::new(hub));
            return Ok(plugin);
        }
        Ok(Self::new(FileWindowStateStore::for_app(app_id)?))
    }
}

impl WindowPlugin<WebWindowStateStore> {
    /// Creates a web-ready window plugin backed by [`WebWindowStateStore`].
    pub fn web(app_id: &str) -> Result<Self, WindowError> {
        Ok(Self::new(WebWindowStateStore::new(app_id)?))
    }
}

impl<S: WindowStateStore> WindowPlugin<S> {
    pub fn new(store: S) -> Self {
        let vibrancy_backend: Arc<dyn VibrancyBackend> = match draki_runtime::mock_io::global_hub()
        {
            Some(hub) => Arc::new(MockIoVibrancyBackend::new(hub)),
            None => Arc::new(NativeVibrancyBackend),
        };
        Self {
            store,
            store_override: None,
            vibrancy_backend,
            tracker: WindowStateTracker::new(WindowState::default()),
            strict_vibrancy: false,
            booted: false,
            persisted: false,
        }
    }

    /// Overrides the [`VibrancyBackend`] used in `on_window_ready`.
    pub fn with_vibrancy_backend<V: VibrancyBackend + 'static>(mut self, backend: V) -> Self {
        self.vibrancy_backend = Arc::new(backend);
        self
    }

    fn active_store(&self) -> &dyn WindowStateStore {
        self.store_override.as_deref().unwrap_or(&self.store)
    }

    pub fn with_default_state(self, default_state: WindowState) -> Result<Self, WindowError> {
        self.tracker.replace(default_state)?;
        Ok(self)
    }

    /// When enabled, unsupported or missing native handles fail `on_window_ready` instead of
    /// emitting a non-fatal diagnostic event.
    pub fn with_strict_vibrancy(mut self, strict: bool) -> Self {
        self.strict_vibrancy = strict;
        self
    }

    pub fn tracker(&self) -> WindowStateTracker {
        self.tracker.clone()
    }

    fn persist_if_needed(&mut self) -> Result<(), WindowError> {
        if !self.booted || self.persisted {
            return Ok(());
        }
        let snapshot = self.tracker.snapshot();
        self.persisted = true;
        self.active_store().save(&snapshot)
    }
}

impl<S: WindowStateStore> Drop for WindowPlugin<S> {
    fn drop(&mut self) {
        let _ = self.persist_if_needed();
    }
}

impl<S: WindowStateStore + 'static> DrakiPlugin for WindowPlugin<S> {
    fn name(&self) -> &'static str {
        "window"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.active_store().supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.active_store().supported_engines()
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        let loaded = self
            .active_store()
            .load()
            .map_err(|err| PluginError::InitFailed {
                plugin: self.name(),
                message: err.to_string(),
            })?;

        let state = match loaded {
            Some(persisted) => {
                self.tracker
                    .replace(persisted.clone())
                    .map_err(|err| PluginError::InitFailed {
                        plugin: self.name(),
                        message: err.to_string(),
                    })?;
                persisted
            }
            None => {
                let fallback = self.tracker.snapshot();
                fallback.validate().map_err(|err| PluginError::InitFailed {
                    plugin: self.name(),
                    message: err.to_string(),
                })?;
                fallback
            }
        };

        let controller = WindowController::new(ctx.handle().clone());
        let map_cmd_err = |err: WindowError| PluginError::InitFailed {
            plugin: "window",
            message: err.to_string(),
        };

        controller
            .set_size(state.width, state.height)
            .map_err(map_cmd_err)?;
        if let (Some(x), Some(y)) = (state.x, state.y) {
            controller.set_position(x, y).map_err(map_cmd_err)?;
        }
        controller
            .set_decorations(state.decorations)
            .map_err(map_cmd_err)?;
        controller
            .set_always_on_top(state.always_on_top)
            .map_err(map_cmd_err)?;
        if state.maximized {
            controller.maximize().map_err(map_cmd_err)?;
        }

        self.booted = true;
        self.persisted = false;
        Ok(())
    }

    fn on_window_ready(
        &mut self,
        ctx: &BootContext,
        window: &WindowHandleRef<'_>,
    ) -> Result<(), PluginError> {
        if window.window_id() != PRIMARY_WINDOW_LABEL {
            return Ok(());
        }
        let effect = self.tracker.snapshot().vibrancy;
        if effect == VibrancyEffect::None {
            return Ok(());
        }

        match self.vibrancy_backend.apply_vibrancy(window, effect) {
            Ok(()) => Ok(()),
            Err(err)
                if !self.strict_vibrancy
                    && matches!(
                        err,
                        WindowError::MissingWindowHandle { .. }
                            | WindowError::VibrancyUnsupported { .. }
                    ) =>
            {
                let _ = ctx.handle().emit_plugin_event(
                    "window",
                    "vibrancy_unavailable",
                    err.to_string(),
                );
                Ok(())
            }
            Err(err) => Err(PluginError::OperationFailed {
                plugin: self.name(),
                message: err.to_string(),
            }),
        }
    }

    fn on_shutdown(&mut self, ctx: &BootContext) {
        if let Err(err) = self.persist_if_needed() {
            let _ = ctx
                .handle()
                .emit_plugin_event("window", "persist_error", err.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use draki_runtime::sync::lock_or_recover;
    use draki_runtime::{
        ALL_TARGETS, AppCommand, AppLifecycle, CommandTryRecvError, DESKTOP_TARGETS, EngineKind,
        GUI_ENGINES, NATIVE_GUI_ENGINES, WindowCommand,
    };
    use tempfile::TempDir;

    use super::*;

    struct CountingStore {
        state: Mutex<Option<WindowState>>,
        saves: AtomicUsize,
    }

    impl CountingStore {
        fn new(initial: Option<WindowState>) -> Self {
            Self {
                state: Mutex::new(initial),
                saves: AtomicUsize::new(0),
            }
        }

        fn save_count(&self) -> usize {
            self.saves.load(Ordering::SeqCst)
        }
    }

    impl WindowStateStore for CountingStore {
        fn load(&self) -> Result<Option<WindowState>, WindowError> {
            let guard = lock_or_recover(&self.state);
            Ok(guard.clone())
        }

        fn save(&self, state: &WindowState) -> Result<(), WindowError> {
            state.validate()?;
            let mut guard = lock_or_recover(&self.state);
            *guard = Some(state.clone());
            self.saves.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn file_store_roundtrips_and_overwrites_atomically_without_leaving_temp_files() {
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("nested").join("window-state.json");
        let store = FileWindowStateStore::new(&path);

        assert_eq!(store.load().expect("missing file returns None"), None);

        let initial = WindowState::default()
            .with_size(1440.0, 900.0)
            .with_position(-120.0, -40.0)
            .with_maximized(true)
            .with_always_on_top(true)
            .with_decorations(false)
            .with_vibrancy(VibrancyEffect::HudWindow);

        store.save(&initial).expect("save valid window state");
        assert_eq!(
            store.load().expect("load saved state"),
            Some(initial.clone())
        );

        // Failed save must NOT corrupt or overwrite the previously persisted valid file.
        let invalid = WindowState::default().with_size(f32::NAN, 600.0);
        assert!(matches!(
            store.save(&invalid),
            Err(WindowError::InvalidDimensions { width, height })
                if width.is_nan() && height == 600.0
        ));
        assert_eq!(
            store
                .load()
                .expect("valid state preserved after failed save"),
            Some(initial)
        );

        // Second valid save replaces existing file atomically with zero stray temp files.
        let updated = WindowState::default()
            .with_size(1920.0, 1080.0)
            .with_position(0.0, 24.0)
            .with_vibrancy(VibrancyEffect::Blur);
        store.save(&updated).expect("atomic overwrite");
        assert_eq!(store.load().expect("load overwritten state"), Some(updated));

        let entries: Vec<_> = fs::read_dir(path.parent().expect("parent dir"))
            .expect("read store directory")
            .map(|entry| entry.expect("dir entry").file_name())
            .collect();
        assert_eq!(entries, vec!["window-state.json"]);
    }

    #[test]
    fn file_store_rejects_corrupted_json_invalid_geometry_and_unsafe_app_ids() {
        let dir = TempDir::new().expect("create temp dir");

        let corrupt_path = dir.path().join("corrupt.json");
        fs::write(&corrupt_path, "{ not valid json").expect("write corrupt fixture");
        let err = FileWindowStateStore::new(&corrupt_path)
            .load()
            .expect_err("corrupted JSON must fail");
        assert!(matches!(err, WindowError::Serialization(_)));

        let zero_path = dir.path().join("zero.json");
        fs::write(
            &zero_path,
            r#"{"width":0.0,"height":800.0,"maximized":false,"alwaysOnTop":false,"decorations":true,"vibrancy":"none"}"#,
        )
        .expect("write zero-width fixture");
        assert!(matches!(
            FileWindowStateStore::new(&zero_path).load(),
            Err(WindowError::InvalidDimensions {
                width,
                height
            }) if width == 0.0 && height == 800.0
        ));

        let neg_path = dir.path().join("negative.json");
        fs::write(
            &neg_path,
            r#"{"width":1024.0,"height":-50.0,"maximized":false,"alwaysOnTop":false,"decorations":true,"vibrancy":"none"}"#,
        )
        .expect("write negative-height fixture");
        assert!(matches!(
            FileWindowStateStore::new(&neg_path).load(),
            Err(WindowError::InvalidDimensions {
                width,
                height
            }) if width == 1024.0 && height == -50.0
        ));

        let nan_store = FileWindowStateStore::new(dir.path().join("nan.json"));
        assert!(matches!(
            nan_store.save(&WindowState::default().with_size(1000.0, f32::NAN)),
            Err(WindowError::InvalidDimensions { width, height })
                if width == 1000.0 && height.is_nan()
        ));
        assert!(matches!(
            nan_store.save(&WindowState::default().with_size(f32::INFINITY, 600.0)),
            Err(WindowError::InvalidDimensions { width, height })
                if width.is_infinite() && height == 600.0
        ));
        assert!(!nan_store.path().exists());

        assert!(matches!(
            nan_store.save(&WindowState::default().with_position(f32::INFINITY, 10.0)),
            Err(WindowError::InvalidPosition { x, y }) if x.is_infinite() && y == 10.0
        ));
        assert!(matches!(
            (WindowState {
                x: Some(42.0),
                y: None,
                ..WindowState::default()
            })
            .validate(),
            Err(WindowError::IncompletePosition)
        ));
        assert!(matches!(
            (WindowState {
                x: None,
                y: Some(42.0),
                ..WindowState::default()
            })
            .validate(),
            Err(WindowError::IncompletePosition)
        ));

        for bad_id in [
            "",
            "   ",
            ".",
            "..",
            "../escape",
            "a/b",
            "a\\b",
            "bad\0id",
            "D:escape",
            "app:bad",
            "a\nb",
            "a\tb",
            "a*b",
            "a?b",
            "a\"b",
            "a<b",
            "a>b",
            "a|b",
        ] {
            assert!(
                matches!(
                    FileWindowStateStore::for_app(bad_id),
                    Err(WindowError::InvalidAppId { ref app_id }) if app_id == bad_id
                ),
                "expected InvalidAppId for `{bad_id:?}`"
            );
        }
    }

    #[test]
    fn window_plugin_restores_state_in_order_handles_headless_vibrancy_and_persists_once() {
        let dir = TempDir::new().expect("create temp dir");
        let state_path = dir.path().join("state.json");
        let store = FileWindowStateStore::new(&state_path);

        let saved = WindowState::default()
            .with_size(1100.0, 720.0)
            .with_position(64.0, 48.0)
            .with_decorations(false)
            .with_always_on_top(true)
            .with_maximized(true)
            .with_vibrancy(VibrancyEffect::Sidebar);
        store.save(&saved).expect("seed saved state");

        let plugin = WindowPlugin::with_file(&state_path);
        let tracker = plugin.tracker();

        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "DrakiEditor",
                "dev.draki.editor",
                EngineKind::Iced,
                TargetPlatform::Macos,
                32,
            );
            let rx = host.command_receiver();
            host.register_plugin(plugin)
                .expect("window plugin supports desktop");

            host.boot().expect("boot restores saved state");

            let commands: Vec<AppCommand> = rx.try_iter().collect();
            assert_eq!(
                commands,
                vec![
                    AppCommand::Window(WindowCommand::SetSize {
                        width: 1100.0,
                        height: 720.0,
                    }),
                    AppCommand::Window(WindowCommand::SetPosition { x: 64.0, y: 48.0 }),
                    AppCommand::Window(WindowCommand::SetDecorations(false)),
                    AppCommand::Window(WindowCommand::SetAlwaysOnTop(true)),
                    AppCommand::Window(WindowCommand::SetMaximized(true)),
                ]
            );

            // Headless window degrades gracefully with a descriptive diagnostic event.
            host.notify_window_ready(&WindowHandleRef::headless("main"))
                .expect("headless vibrancy degrades gracefully");
            let ready_events: Vec<AppCommand> = rx.try_iter().collect();
            assert_eq!(ready_events.len(), 1);
            assert!(matches!(
                &ready_events[0],
                AppCommand::Plugin(ev)
                    if ev.plugin == "window"
                        && ev.kind == "vibrancy_unavailable"
                        && ev.payload.contains("main")
                        && ev.payload.contains("no native handle")
            ));

            // Invalid tracker update must roll back and leave previous snapshot untouched.
            assert!(matches!(
                tracker.update(|s| s.width = -1.0),
                Err(WindowError::InvalidDimensions { width, .. }) if width == -1.0
            ));
            assert_eq!(tracker.snapshot(), saved);

            tracker
                .update(|s| {
                    s.width = 1600.0;
                    s.height = 960.0;
                    s.x = Some(200.0);
                    s.y = Some(150.0);
                    s.maximized = false;
                })
                .expect("update live window state");
        }

        let reloaded = store
            .load()
            .expect("reload persisted state")
            .expect("state file must exist after shutdown");
        let expected_reloaded = saved
            .with_size(1600.0, 960.0)
            .with_position(200.0, 150.0)
            .with_maximized(false);
        assert_eq!(reloaded, expected_reloaded);

        // Verify explicit shutdown + Drop persists exactly once (idempotent persistence).
        let counting_store = Arc::new(CountingStore::new(None));
        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "OnceApp",
                "dev.draki.once",
                EngineKind::Gpui,
                TargetPlatform::Linux,
                16,
            );
            let rx = host.command_receiver();
            let plugin = WindowPlugin::new(Arc::clone(&counting_store))
                .with_default_state(WindowState::default().with_size(900.0, 600.0))
                .expect("valid default state")
                .with_strict_vibrancy(true);
            host.register_plugin(plugin).expect("register plugin");
            host.boot().expect("empty-store boot succeeds");

            // Empty store omits SetPosition and SetMaximized when defaults have none/false.
            let boot_cmds: Vec<AppCommand> = rx.try_iter().collect();
            assert_eq!(
                boot_cmds,
                vec![
                    AppCommand::Window(WindowCommand::SetSize {
                        width: 900.0,
                        height: 600.0,
                    }),
                    AppCommand::Window(WindowCommand::SetDecorations(true)),
                    AppCommand::Window(WindowCommand::SetAlwaysOnTop(false)),
                ]
            );

            // VibrancyEffect::None succeeds silently even under strict vibrancy mode.
            host.notify_window_ready(&WindowHandleRef::headless("main"))
                .expect("VibrancyEffect::None succeeds silently");
            assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

            host.shutdown();
            assert_eq!(counting_store.save_count(), 1);
        }
        assert_eq!(counting_store.save_count(), 1);
    }

    #[test]
    fn failed_boot_propagates_init_error_without_clobbering_corrupt_state_file() {
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("window-state.json");
        fs::write(&path, "{corrupt").expect("seed corrupt file");

        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "App",
                "dev.draki.app",
                EngineKind::Iced,
                TargetPlatform::Macos,
                16,
            );
            host.register_plugin(WindowPlugin::with_file(&path))
                .expect("register window plugin");
            let err = host.boot().expect_err("corrupt file must fail boot");
            assert!(matches!(
                err,
                PluginError::InitFailed {
                    plugin: "window",
                    ref message
                } if message.contains("serialize or deserialize")
            ));
        }

        // Drop must NOT overwrite the corrupt state file with defaults when boot failed.
        assert_eq!(fs::read_to_string(&path).expect("read file"), "{corrupt");

        // Reject invalid default state upfront as well.
        let store = InMemoryWindowStateStore::new(None).expect("empty store");
        let err = WindowPlugin::new(store)
            .with_default_state(WindowState::default().with_size(0.0, 400.0))
            .err()
            .expect("invalid default state must be rejected");
        assert!(matches!(err, WindowError::InvalidDimensions { .. }));
    }

    #[test]
    fn window_plugin_supports_web_and_gui_engines_and_strict_vibrancy_errors_when_headless() {
        let web_plugin = WindowPlugin::web("dev.draki.web").expect("valid web app_id");
        assert_eq!(web_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(web_plugin.supported_engines(), GUI_ENGINES);
        let meta = web_plugin.metadata();
        assert!(meta.supports_target(TargetPlatform::Wasm));
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));

        // WASM target registers, boots, and shuts down cleanly.
        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebApp",
            "dev.draki.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let rx = wasm_host.command_receiver();
        wasm_host
            .register_plugin(web_plugin)
            .expect("window plugin supports web engine on wasm");
        wasm_host.boot().expect("web window plugin boot succeeds");
        let cmds: Vec<AppCommand> = rx.try_iter().collect();
        assert_eq!(
            cmds,
            vec![
                AppCommand::Window(WindowCommand::SetSize {
                    width: 1280.0,
                    height: 820.0,
                }),
                AppCommand::Window(WindowCommand::SetDecorations(true)),
                AppCommand::Window(WindowCommand::SetAlwaysOnTop(false)),
            ]
        );
        wasm_host.shutdown();

        let strict_store = InMemoryWindowStateStore::new(Some(
            WindowState::default().with_vibrancy(VibrancyEffect::Mica),
        ))
        .expect("seed strict store");
        let mut desktop_host = AppLifecycle::with_target_and_capacity(
            "DesktopApp",
            "dev.draki.desktop",
            EngineKind::Gpui,
            TargetPlatform::Windows,
            16,
        );
        desktop_host
            .register_plugin(WindowPlugin::new(strict_store).with_strict_vibrancy(true))
            .expect("register strict window plugin");
        desktop_host.boot().expect("boot succeeds");
        let err = desktop_host
            .notify_window_ready(&WindowHandleRef::headless("main"))
            .expect_err("strict vibrancy must error without raw window handle");
        assert!(matches!(
            err,
            PluginError::OperationFailed {
                plugin: "window",
                ref message,
            } if message.contains("main") && message.contains("no native handle")
        ));
    }

    #[test]
    fn web_window_state_store_persists_with_prefix_validates_inputs_and_applies_web_title() {
        assert!(matches!(
            WebWindowStateStore::new("../escape"),
            Err(WindowError::InvalidAppId { .. })
        ));
        assert!(matches!(
            WindowPlugin::web("   "),
            Err(WindowError::InvalidAppId { .. })
        ));

        let store = WebWindowStateStore::new("dev.draki.web-editor").expect("valid web app id");
        assert_eq!(store.storage_key(), "draki:window:dev.draki.web-editor");
        assert_eq!(store.load().expect("empty web store returns None"), None);

        let initial = WindowState::default()
            .with_size(1366.0, 768.0)
            .with_position(12.0, 24.0)
            .with_maximized(true);
        store.save(&initial).expect("save valid state");

        // Cloned store shares the same backing localStorage map.
        let cloned = store.clone();
        assert_eq!(
            cloned.load().expect("reload from web store"),
            Some(initial.clone())
        );

        // Invalid state is rejected without overwriting previously saved state.
        assert!(matches!(
            store.save(&WindowState::default().with_size(-10.0, 500.0)),
            Err(WindowError::InvalidDimensions { .. })
        ));
        assert_eq!(
            store.load().expect("previous valid state preserved"),
            Some(initial)
        );

        // WindowPlugin with shared WebWindowStateStore restores and persists updated state on shutdown.
        let plugin = WindowPlugin::new(store.clone());
        let tracker = plugin.tracker();
        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "WebEditor",
                "dev.draki.web-editor",
                EngineKind::Gpui,
                TargetPlatform::Wasm,
                16,
            );
            host.register_plugin(plugin)
                .expect("register web window plugin");
            host.boot().expect("boot restores saved state");
            assert_eq!(tracker.snapshot().width, 1366.0);
            tracker
                .update(|s| {
                    s.width = 1600.0;
                    s.height = 900.0;
                })
                .expect("update tracker");
            host.shutdown();
        }
        let persisted = store.load().expect("load persisted web state").unwrap();
        assert_eq!((persisted.width, persisted.height), (1600.0, 900.0));
    }

    #[test]
    fn window_controller_validates_inputs_dispatches_tray_commands_and_reports_queue_full() {
        let host = AppLifecycle::with_target_and_capacity(
            "App",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Linux,
            7,
        );
        let rx = host.command_receiver();
        let ctrl = WindowController::new(host.handle());

        assert!(matches!(
            ctrl.set_size(0.0, 500.0),
            Err(WindowError::InvalidDimensions { width, height })
                if width == 0.0 && height == 500.0
        ));
        assert!(matches!(
            ctrl.set_position(f32::NAN, 10.0),
            Err(WindowError::InvalidPosition { x, y }) if x.is_nan() && y == 10.0
        ));

        ctrl.set_title("Hello").expect("set title");
        ctrl.minimize().expect("minimize");
        ctrl.hide_to_tray().expect("hide to tray");
        ctrl.restore_from_tray().expect("restore from tray");
        ctrl.close().expect("close");

        // Capacity is 7 and 7 commands were enqueued; the 8th must fail with CommandQueueFull.
        assert!(matches!(
            ctrl.focus(),
            Err(WindowError::CommandDispatch(PluginError::CommandQueueFull))
        ));

        let commands: Vec<AppCommand> = rx.try_iter().collect();
        assert_eq!(
            commands,
            vec![
                AppCommand::Window(WindowCommand::SetTitle("Hello".to_string())),
                AppCommand::Window(WindowCommand::SetMinimized(true)),
                AppCommand::Window(WindowCommand::SetVisible(false)),
                AppCommand::Window(WindowCommand::SetVisible(true)),
                AppCommand::Window(WindowCommand::SetMinimized(false)),
                AppCommand::Window(WindowCommand::Focus),
                AppCommand::Window(WindowCommand::Close),
            ]
        );
    }

    #[test]
    fn on_shutdown_emits_persist_error_when_store_save_fails() {
        struct FailingSaveStore;

        impl WindowStateStore for FailingSaveStore {
            fn load(&self) -> Result<Option<WindowState>, WindowError> {
                Ok(None)
            }

            fn save(&self, _state: &WindowState) -> Result<(), WindowError> {
                Err(WindowError::Io {
                    path: PathBuf::from("/readonly/window-state.json"),
                    source: std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "read-only state store",
                    ),
                })
            }
        }

        let mut host = AppLifecycle::with_target_and_capacity(
            "PersistFailApp",
            "dev.draki.persistfail",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(WindowPlugin::new(FailingSaveStore))
            .expect("register window plugin");
        host.boot().expect("boot succeeds with empty store");
        // Drain initial geometry restore commands.
        let _boot_cmds: Vec<_> = rx.try_iter().collect();

        host.shutdown();

        let shutdown_cmds: Vec<AppCommand> = rx.try_iter().collect();
        assert_eq!(shutdown_cmds.len(), 1);
        assert!(matches!(
            &shutdown_cmds[0],
            AppCommand::Plugin(ev)
                if ev.plugin == "window"
                    && ev.kind == "persist_error"
                    && ev.payload.contains("read-only state store")
        ));
    }

    #[test]
    fn window_plugin_targets_and_engines_are_backend_driven() {
        let dir = TempDir::new().expect("create temp dir");
        let file_plugin = WindowPlugin::with_file(dir.path().join("window-state.json"));
        assert_eq!(file_plugin.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(file_plugin.supported_engines(), NATIVE_GUI_ENGINES);
        assert!(!file_plugin.metadata().supports_target(TargetPlatform::Wasm));

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebFileStoreReject",
            "dev.draki.webfilestorereject",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            4,
        );
        assert!(matches!(
            wasm_host.register_plugin(file_plugin),
            Err(PluginError::UnsupportedPlatform {
                plugin: "window",
                target: TargetPlatform::Wasm,
            })
        ));

        let web_plugin = WindowPlugin::web("dev.draki.window.web").unwrap();
        assert_eq!(web_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(web_plugin.supported_engines(), GUI_ENGINES);

        let mem_plugin = WindowPlugin::new(InMemoryWindowStateStore::new(None).unwrap());
        assert_eq!(mem_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(mem_plugin.supported_engines(), GUI_ENGINES);
    }

    #[test]
    fn mock_io_routes_for_app_and_with_file_and_scopes_window_ready_to_main() {
        use draki_runtime::mock_io::{MockIoHub, MockIoSeed, WindowMockState, install_scoped};

        let seeded = WindowState::default()
            .with_size(1440.0, 900.0)
            .with_vibrancy(VibrancyEffect::HudWindow);
        let hub = Arc::new(MockIoHub::from_seed(MockIoSeed {
            window: WindowMockState {
                initial_state_json: Some(serde_json::to_string(&seeded).unwrap()),
                ..Default::default()
            },
            ..Default::default()
        }));
        let _guard = install_scoped(Arc::clone(&hub));

        let nonexistent_path = PathBuf::from("/nonexistent-mock-dir/window-state.json");
        let plugin = WindowPlugin::with_file(&nonexistent_path);
        let tracker = plugin.tracker();
        let mut host = AppLifecycle::with_target_and_capacity(
            "MockWindow",
            "dev.draki.mockwindow",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        host.register_plugin(plugin).unwrap();
        host.boot().expect("boot loads seeded state from MockIoHub");
        assert_eq!(tracker.snapshot().width, 1440.0);

        // Secondary window ready must be ignored so primary state/vibrancy are not overwritten.
        host.notify_window_ready(&WindowHandleRef::headless("settings"))
            .unwrap();
        assert!(hub.window_snapshot().vibrancy_effects.is_empty());

        // Primary window ("main") routes vibrancy through MockIoVibrancyBackend with zero FFI.
        host.notify_window_ready(&WindowHandleRef::headless(PRIMARY_WINDOW_LABEL))
            .unwrap();
        assert_eq!(
            hub.window_snapshot().vibrancy_effects,
            vec![("main".to_string(), "hud-window".to_string())]
        );

        tracker
            .update(|s| {
                s.width = 1680.0;
                s.height = 1050.0;
            })
            .unwrap();
        host.shutdown();
        assert!(!nonexistent_path.exists());

        let saved_json = hub
            .window_snapshot()
            .saved_state_json
            .expect("shutdown saved state to MockIoHub");
        let saved: WindowState = serde_json::from_str(&saved_json).unwrap();
        assert_eq!((saved.width, saved.height), (1680.0, 1050.0));

        // for_app also routes exclusively through MockIoHub and validates app_id.
        assert!(matches!(
            WindowPlugin::for_app("../bad"),
            Err(WindowError::InvalidAppId { .. })
        ));
        let for_app_plugin = WindowPlugin::for_app("dev.draki.mockapp").unwrap();
        let for_app_tracker = for_app_plugin.tracker();
        let mut host2 = AppLifecycle::with_target_and_capacity(
            "MockWindow2",
            "dev.draki.mockapp",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            16,
        );
        host2.register_plugin(for_app_plugin).unwrap();
        host2.boot().unwrap();
        assert_eq!(
            (
                for_app_tracker.snapshot().width,
                for_app_tracker.snapshot().height
            ),
            (1680.0, 1050.0)
        );
        host2.shutdown();

        let journal = hub.journal();
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == "window" && e.op == "load_state")
        );
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == "window" && e.op == "set_vibrancy")
        );
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == "window" && e.op == "save_state")
        );
        for pair in journal.windows(2) {
            assert!(pair[0].seq < pair[1].seq);
        }
    }

    #[test]
    fn callback_reentrancy_and_panic_safety_in_window_state_tracker() {
        let plugin = WindowPlugin::new(InMemoryWindowStateStore::new(None).unwrap());
        let tracker = plugin.tracker();
        let tracker_inside = tracker.clone();
        tracker
            .update(|s| {
                let current = tracker_inside.snapshot();
                s.width = current.width + 120.0;
            })
            .expect("re-entrant snapshot inside tracker.update must not deadlock");
        assert_eq!(tracker.snapshot().width, 1400.0);

        let tracker_panic = tracker.clone();
        let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _ = tracker_panic.update(|s| {
                s.width = 9999.0;
                panic!("simulated user callback panic");
            });
        }));
        assert!(panic_res.is_err());
        assert_eq!(tracker.snapshot().width, 1400.0);
    }

    #[test]
    fn bounds_clamping_and_title_sanitization_guard_against_extreme_values_and_control_chars() {
        let host = AppLifecycle::with_target_and_capacity(
            "ClampHost",
            "dev.draki.clamp",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let rx = host.command_receiver();
        let ctrl = WindowController::new(host.handle());

        ctrl.set_size(0.25, 999_999.0)
            .expect("clamp valid extremes");
        ctrl.set_position(-500_000.0, 250_000.0)
            .expect("clamp extreme finite coordinates");
        ctrl.set_title("Draki\0Studio\nLine2\tTab\u{202E}Spoof")
            .expect("sanitize title");

        let cmds: Vec<AppCommand> = rx.try_iter().collect();
        assert_eq!(
            cmds,
            vec![
                AppCommand::Window(WindowCommand::SetSize {
                    width: MIN_WINDOW_DIMENSION,
                    height: MAX_WINDOW_DIMENSION,
                }),
                AppCommand::Window(WindowCommand::SetPosition {
                    x: -MAX_WINDOW_POSITION,
                    y: MAX_WINDOW_POSITION,
                }),
                AppCommand::Window(WindowCommand::SetTitle(
                    "DrakiStudio Line2 TabSpoof".to_string()
                )),
            ]
        );

        let huge_title = "a".repeat(MAX_WINDOW_TITLE_CHARS + 200);
        assert_eq!(
            sanitize_window_title(&huge_title).chars().count(),
            MAX_WINDOW_TITLE_CHARS
        );

        assert!(matches!(
            ctrl.set_size(-0.0, 400.0),
            Err(WindowError::InvalidDimensions { .. })
        ));
        assert!(matches!(
            ctrl.set_size(400.0, f32::NEG_INFINITY),
            Err(WindowError::InvalidDimensions { .. })
        ));

        let store = InMemoryWindowStateStore::new(Some(
            WindowState::default()
                .with_size(0.1, 100_000.0)
                .with_position(-100_000.0, 100_000.0),
        ))
        .expect("extreme finite geometry clamps in store");
        let snap = store.load().unwrap().unwrap();
        assert_eq!(
            (snap.width, snap.height),
            (MIN_WINDOW_DIMENSION, MAX_WINDOW_DIMENSION)
        );
        assert_eq!(
            (snap.x, snap.y),
            (Some(-MAX_WINDOW_POSITION), Some(MAX_WINDOW_POSITION))
        );
    }
}
