//! Executable Gherkin BDD runner for `draki-runtime` core subsystems
//! (`tests/bdd/specs/core_runtime.feature`).

use std::sync::{Arc, Mutex, MutexGuard};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_runtime::mock_io::{
    DEFAULT_MOCK_PICK_FILE, MockIoHub, MockIoJournalEntry, MockIoScopeGuard, MockNotificationEntry,
    global_hub, install_scoped, is_mock_io_enabled,
};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AnimClock, AnimDebugSnapshot, AppCommand, AppHandle, AppLifecycle,
    BootContext, BundleFormat, CARGO_ENCODED_RUSTFLAGS_SEP, ChartOverride, CommandReceiver,
    CommandTryRecvError, DESKTOP_TARGETS, DrakiPlugin, EngineCapabilities, EngineKind,
    LiveChartSeries, LiveChartSnapshot, Location, PluginBundleMetadata, PluginError, PluginEvent,
    SystemEvent, SystemEventListener, TargetPlatform, ThemeContext, ThemeMessage, ThemeMode,
    ThemePreference, WindowCommand, WindowHandleRef, WindowOpenOptions, all_chart_overrides,
    anim_debug_snapshot, anim_replay_epoch, anim_scrub_secs, anim_time_scale, clear_chart_override,
    clear_live_charts, get_chart_override, is_anim_paused, live_charts, report_live_chart,
    reset_anim_debug, set_anim_paused, set_anim_scrub_secs, set_anim_time_scale,
    set_chart_override, trigger_anim_replay,
};

static GLOBAL_DEBUG_LOCK: Mutex<()> = Mutex::new(());

struct RuntimeDebugGuard {
    _lock: MutexGuard<'static, ()>,
}

impl RuntimeDebugGuard {
    fn lock() -> Self {
        let lock = GLOBAL_DEBUG_LOCK
            .lock()
            .expect("GLOBAL_DEBUG_LOCK mutex poisoned");
        Self::reset_globals();
        Self { _lock: lock }
    }

    fn reset_globals() {
        reset_anim_debug();
        clear_chart_override(None);
        clear_live_charts();
    }
}

impl Drop for RuntimeDebugGuard {
    fn drop(&mut self) {
        Self::reset_globals();
    }
}

struct StubPlugin {
    name: &'static str,
    targets: &'static [TargetPlatform],
    engines: &'static [EngineKind],
    fail_boot: bool,
    log: Arc<Mutex<Vec<String>>>,
    meta: PluginBundleMetadata,
}

impl DrakiPlugin for StubPlugin {
    fn name(&self) -> &'static str {
        self.name
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.targets
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.engines
    }

    fn bundle_metadata(&self) -> PluginBundleMetadata {
        self.meta.clone()
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        self.log
            .lock()
            .expect("log mutex")
            .push(format!("boot:{}:{}", self.name, ctx.app_id()));
        if self.fail_boot {
            return Err(PluginError::InitFailed {
                plugin: self.name,
                message: "simulated boot error".to_string(),
            });
        }
        Ok(())
    }

    fn on_window_ready(
        &mut self,
        _ctx: &BootContext,
        window: &WindowHandleRef<'_>,
    ) -> Result<(), PluginError> {
        self.log
            .lock()
            .expect("log mutex")
            .push(format!("window:{}:{}", self.name, window.window_id()));
        Ok(())
    }

    fn on_event(&mut self, _ctx: &BootContext, event: &SystemEvent) {
        if let SystemEvent::RouteChanged { pathname } = event {
            self.log
                .lock()
                .expect("log mutex")
                .push(format!("route:{}:{pathname}", self.name));
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.log
            .lock()
            .expect("log mutex")
            .push(format!("shutdown:{}", self.name));
    }
}

struct RecordingListener(Arc<Mutex<Vec<SystemEvent>>>);

impl SystemEventListener for RecordingListener {
    fn on_system_event(&self, event: &SystemEvent) {
        self.0
            .lock()
            .expect("listener mutex")
            .push(event.clone());
    }
}

struct EngineInspectionOutputs {
    parsed_triples: Vec<Option<TargetPlatform>>,
    parsed_bundles: Vec<Option<BundleFormat>>,
    iced_targets: [bool; 4],
    gpui_targets: [bool; 4],
    iced_caps: EngineCapabilities,
    gpui_caps: EngineCapabilities,
    iced_cfg_flags: Vec<String>,
    switched_rustflags: String,
    twice_rustflags: String,
}

struct AnimDebugOutputs {
    c0_pulse: f32,
    c0_bounce: f32,
    c0_spin: f32,
    cmid_pulse: f32,
    cmid_bounce: f32,
    cmid_spin: f32,
    cneg_pulse: f32,
    cneg_bounce: f32,
    cneg_spin: f32,
    scaled_elapsed: f32,
    scrubbed_elapsed: f32,
    replay_before: u64,
    replay_after: u64,
    paused_after_set: bool,
    scale_low_clamped: f32,
    scale_high_clamped: f32,
    scale_after_non_finite: f32,
    scrub_neg_clamped: Option<f32>,
    scrub_nan_cleared: Option<f32>,
    snapshot_before_reset: AnimDebugSnapshot,
    paused_after_reset: bool,
    scale_after_reset: f32,
    scrub_after_reset: Option<f32>,
}

struct ChartDebugOutputs {
    global_before_clear: Option<ChartOverride>,
    rev_before_clear: Option<ChartOverride>,
    charts_after_upsert: Vec<LiveChartSnapshot>,
    rev_after_single_clear: Option<ChartOverride>,
    global_after_single_clear: Option<ChartOverride>,
    overrides_empty_after_clear_all: bool,
    charts_empty_after_clear: bool,
}

struct MockIoOutputs {
    clipboard_after_write: String,
    dialog_picks: Vec<Option<String>>,
    notifications_sent: Vec<MockNotificationEntry>,
    opened_urls: Vec<String>,
    bare_secret: Option<String>,
    scoped_secret: Option<String>,
    deleted_secret_found: bool,
    screenshot_seq: u64,
    screenshot_dims: (u32, u32, usize),
    journal_entries: Vec<MockIoJournalEntry>,
    jsonl_entries: Vec<MockIoJournalEntry>,
}

#[derive(Default)]
struct RuntimeWorld {
    lifecycle: Option<AppLifecycle>,
    handle: Option<AppHandle>,
    receiver: Option<CommandReceiver>,
    last_reg_err: Option<PluginError>,
    last_cond_reg: Option<bool>,
    dup_first_ok: bool,
    dup_second_err: Option<PluginError>,
    log: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Vec<SystemEvent>>>,
    merged_meta: Option<PluginBundleMetadata>,
    last_boot_err: Option<PluginError>,
    queued_results: Vec<Result<(), PluginError>>,
    drained_cmds: Vec<AppCommand>,
    closed_send_err: Option<PluginError>,
    theme_mode: Option<ThemeMode>,
    theme_modes_seen: Vec<ThemeMode>,
    theme_contexts: Vec<ThemeContext>,
    debug_guard: Option<RuntimeDebugGuard>,
    engine_inspection: Option<EngineInspectionOutputs>,
    anim_debug_out: Option<AnimDebugOutputs>,
    chart_debug_out: Option<ChartDebugOutputs>,
    mock_io_guard: Option<MockIoScopeGuard>,
    mock_io_temp_dir: Option<std::path::PathBuf>,
    mock_io_journal_path: Option<std::path::PathBuf>,
    mock_io_out: Option<MockIoOutputs>,
}

impl Drop for RuntimeWorld {
    fn drop(&mut self) {
        self.mock_io_guard = None;
        if let Some(dir) = self.mock_io_temp_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl RuntimeWorld {
    fn execute(&mut self, step: &Step) {
        match step.text.as_str() {
            "an AppLifecycle configured for engine \"gpui\" and target \"wasm\" with queue capacity 4" =>
            {
                self.lifecycle = Some(AppLifecycle::with_target_and_capacity(
                    "WebApp",
                    "dev.draki.web",
                    EngineKind::Gpui,
                    TargetPlatform::Wasm,
                    4,
                ));
            }
            "a desktop-only plugin is registered strictly via register_plugin" => {
                let lc = self.lifecycle.as_mut().expect("lifecycle");
                self.last_reg_err = lc
                    .register_plugin(StubPlugin {
                        name: "tray",
                        targets: DESKTOP_TARGETS,
                        engines: ALL_ENGINES,
                        fail_boot: false,
                        log: Arc::clone(&self.log),
                        meta: PluginBundleMetadata::default(),
                    })
                    .err();
            }
            "registration fails with PluginError::UnsupportedPlatform" => {
                assert!(matches!(
                    self.last_reg_err,
                    Some(PluginError::UnsupportedPlatform {
                        plugin: "tray",
                        target: TargetPlatform::Wasm,
                    })
                ));
            }
            "the desktop-only plugin is registered conditionally via register_plugin_if_supported" =>
            {
                let lc = self.lifecycle.as_mut().expect("lifecycle");
                self.last_cond_reg = Some(
                    lc.register_plugin_if_supported(StubPlugin {
                        name: "tray",
                        targets: DESKTOP_TARGETS,
                        engines: ALL_ENGINES,
                        fail_boot: false,
                        log: Arc::clone(&self.log),
                        meta: PluginBundleMetadata::default(),
                    })
                    .expect("conditional registration must not error"),
                );
            }
            "conditional registration returns false without error" => {
                assert_eq!(self.last_cond_reg, Some(false));
            }
            "an engine-restricted plugin for \"iced\" is registered strictly on engine \"gpui\"" => {
                static ICED_ONLY: &[EngineKind] = &[EngineKind::Iced];
                let lc = self.lifecycle.as_mut().expect("lifecycle");
                self.last_reg_err = lc
                    .register_plugin(StubPlugin {
                        name: "iced-ext",
                        targets: ALL_TARGETS,
                        engines: ICED_ONLY,
                        fail_boot: false,
                        log: Arc::clone(&self.log),
                        meta: PluginBundleMetadata::default(),
                    })
                    .err();
            }
            "registration fails with PluginError::UnsupportedEngine" => {
                assert!(matches!(
                    self.last_reg_err,
                    Some(PluginError::UnsupportedEngine {
                        plugin: "iced-ext",
                        engine: EngineKind::Gpui,
                    })
                ));
            }
            "a compatible plugin \"metrics\" is registered twice" => {
                let lc = self.lifecycle.as_mut().expect("lifecycle");
                let first = lc.register_plugin_if_supported(StubPlugin {
                    name: "metrics",
                    targets: ALL_TARGETS,
                    engines: ALL_ENGINES,
                    fail_boot: false,
                    log: Arc::clone(&self.log),
                    meta: PluginBundleMetadata::default(),
                });
                self.dup_first_ok = matches!(first, Ok(true));
                self.dup_second_err = lc
                    .register_plugin(StubPlugin {
                        name: "metrics",
                        targets: ALL_TARGETS,
                        engines: ALL_ENGINES,
                        fail_boot: false,
                        log: Arc::clone(&self.log),
                        meta: PluginBundleMetadata::default(),
                    })
                    .err();
                assert_eq!(lc.plugin_names(), vec!["metrics"]);
                let metas = lc.plugin_metadata();
                assert_eq!(metas.len(), 1);
                assert!(metas[0].supports_target(TargetPlatform::Wasm));
                assert!(metas[0].supports_engine(EngineKind::Gpui));
            }
            "the first registration succeeds and the second fails with PluginError::DuplicatePlugin" =>
            {
                assert!(self.dup_first_ok);
                assert!(matches!(
                    self.dup_second_err,
                    Some(PluginError::DuplicatePlugin { name: "metrics" })
                ));
            }
            "an AppLifecycle with plugins \"alpha\" and \"beta\" where \"beta\" fails during boot" =>
            {
                self.log = Arc::new(Mutex::new(Vec::new()));
                let mut lc = AppLifecycle::with_target_and_capacity(
                    "App",
                    "dev.draki.app",
                    EngineKind::Gpui,
                    TargetPlatform::Linux,
                    4,
                );
                lc.register_plugin(StubPlugin {
                    name: "alpha",
                    targets: ALL_TARGETS,
                    engines: ALL_ENGINES,
                    fail_boot: false,
                    log: Arc::clone(&self.log),
                    meta: PluginBundleMetadata::default(),
                })
                .expect("register alpha");
                lc.register_plugin(StubPlugin {
                    name: "beta",
                    targets: ALL_TARGETS,
                    engines: ALL_ENGINES,
                    fail_boot: true,
                    log: Arc::clone(&self.log),
                    meta: PluginBundleMetadata::default(),
                })
                .expect("register beta");
                self.lifecycle = Some(lc);
            }
            "boot() is invoked" => {
                let lc = self.lifecycle.as_mut().expect("lifecycle");
                self.last_boot_err = lc.boot().err();
            }
            "boot() returns PluginError::InitFailed for \"beta\" and \"alpha\" is rolled back via on_shutdown" =>
            {
                assert!(matches!(
                    self.last_boot_err,
                    Some(PluginError::InitFailed { plugin: "beta", .. })
                ));
                let lc = self.lifecycle.take().expect("lifecycle");
                drop(lc);
                assert_eq!(
                    *self.log.lock().expect("log mutex"),
                    vec![
                        "boot:alpha:dev.draki.app",
                        "boot:beta:dev.draki.app",
                        "shutdown:alpha",
                    ]
                );
            }
            "an AppLifecycle with plugin \"alpha\" and a failing user on_boot hook" => {
                self.log = Arc::new(Mutex::new(Vec::new()));
                let mut lc = AppLifecycle::with_target_and_capacity(
                    "App",
                    "dev.draki.app",
                    EngineKind::Iced,
                    TargetPlatform::Macos,
                    4,
                );
                lc.register_plugin(StubPlugin {
                    name: "alpha",
                    targets: ALL_TARGETS,
                    engines: ALL_ENGINES,
                    fail_boot: false,
                    log: Arc::clone(&self.log),
                    meta: PluginBundleMetadata::default(),
                })
                .expect("register alpha");
                lc.on_boot(|_ctx| {
                    Err(PluginError::InitFailed {
                        plugin: "user",
                        message: "missing config".to_string(),
                    })
                });
                self.lifecycle = Some(lc);
            }
            "boot() returns PluginError::InitFailed for \"user\" and \"alpha\" is rolled back via on_shutdown" =>
            {
                assert!(matches!(
                    self.last_boot_err,
                    Some(PluginError::InitFailed { plugin: "user", .. })
                ));
                assert_eq!(
                    *self.log.lock().expect("log mutex"),
                    vec!["boot:alpha:dev.draki.app", "shutdown:alpha"]
                );
            }
            "boot() is invoked on an already shut down AppLifecycle" => {
                let mut stopped = AppLifecycle::with_target_and_capacity(
                    "Stopped",
                    "dev.draki.stopped",
                    EngineKind::Iced,
                    TargetPlatform::Macos,
                    2,
                );
                stopped.shutdown();
                self.last_boot_err = stopped.boot().err();
            }
            "boot() fails with PluginError::OperationFailed" => {
                assert!(matches!(
                    self.last_boot_err,
                    Some(PluginError::OperationFailed {
                        plugin: "lifecycle",
                        ..
                    })
                ));
            }
            "an AppLifecycle with two recording plugins, a SystemEventListener, user boot/shutdown hooks, and bundle metadata" =>
            {
                self.log = Arc::new(Mutex::new(Vec::new()));
                self.events = Arc::new(Mutex::new(Vec::new()));
                let mut lc = AppLifecycle::with_target_and_capacity(
                    "DrakiMark",
                    "dev.draki.mark",
                    EngineKind::Iced,
                    TargetPlatform::Macos,
                    8,
                );
                lc.add_listener(Arc::new(RecordingListener(Arc::clone(&self.events))));
                lc.register_plugin(StubPlugin {
                    name: "first",
                    targets: ALL_TARGETS,
                    engines: ALL_ENGINES,
                    fail_boot: false,
                    log: Arc::clone(&self.log),
                    meta: PluginBundleMetadata {
                        macos_url_schemes: vec!["draki".to_string()],
                        ..Default::default()
                    },
                })
                .expect("first");
                lc.register_plugin(StubPlugin {
                    name: "second",
                    targets: ALL_TARGETS,
                    engines: ALL_ENGINES,
                    fail_boot: false,
                    log: Arc::clone(&self.log),
                    meta: PluginBundleMetadata {
                        macos_url_schemes: vec!["draki".to_string(), "drakimark".to_string()],
                        macos_info_plist: vec![(
                            "NSScreenCaptureUsageDescription".to_string(),
                            "Capture".to_string(),
                        )],
                        ..Default::default()
                    },
                })
                .expect("second");
                let boot_log = Arc::clone(&self.log);
                lc.on_boot(move |_ctx| {
                    boot_log.lock().expect("log").push("boot:user".to_string());
                    Ok(())
                });
                let sd_log = Arc::clone(&self.log);
                lc.on_shutdown(move |_ctx| {
                    sd_log.lock().expect("log").push("shutdown:user".to_string());
                });
                self.merged_meta = Some(lc.merged_bundle_metadata());
                self.lifecycle = Some(lc);
            }
            "boot() is called twice, notify_window_ready(\"main\") fires, route and theme events are dispatched, and the lifecycle is dropped" =>
            {
                let mut lc = self.lifecycle.take().expect("lifecycle");
                lc.boot().expect("first boot");
                lc.boot().expect("idempotent second boot");
                lc.notify_window_ready(&WindowHandleRef::headless("main"))
                    .expect("window ready");
                lc.dispatch_event(&SystemEvent::RouteChanged {
                    pathname: "/settings".to_string(),
                });
                lc.dispatch_event(&SystemEvent::ThemeChanged(ThemeMode::Dark));
                // Explicit shutdown + Drop proves shutdown is idempotent.
                lc.shutdown();
                drop(lc);
            }
            "bundle metadata deduplicates URL schemes and preserves plist entries" => {
                let meta = self.merged_meta.as_ref().expect("merged metadata");
                assert_eq!(meta.macos_url_schemes, vec!["draki", "drakimark"]);
                assert_eq!(meta.macos_info_plist.len(), 1);
            }
            "hooks execute in order boot(first, second, user), window(first, second), route(first, second), and reverse shutdown(user, second, first)" =>
            {
                assert_eq!(
                    *self.log.lock().expect("log"),
                    vec![
                        "boot:first:dev.draki.mark",
                        "boot:second:dev.draki.mark",
                        "boot:user",
                        "window:first:main",
                        "window:second:main",
                        "route:first:/settings",
                        "route:second:/settings",
                        "shutdown:user",
                        "shutdown:second",
                        "shutdown:first",
                    ]
                );
            }
            "the SystemEventListener observes Booted, WindowReady, RouteChanged, ThemeChanged, and ShuttingDown exactly once" =>
            {
                let evs = self.events.lock().expect("events").clone();
                assert_eq!(
                    evs.iter().filter(|e| **e == SystemEvent::Booted).count(),
                    1
                );
                assert_eq!(
                    evs.iter()
                        .filter(|e| **e == SystemEvent::WindowReady {
                            window_id: "main".to_string()
                        })
                        .count(),
                    1
                );
                assert_eq!(
                    evs.iter()
                        .filter(|e| **e == SystemEvent::RouteChanged {
                            pathname: "/settings".to_string()
                        })
                        .count(),
                    1
                );
                assert_eq!(
                    evs.iter()
                        .filter(|e| **e == SystemEvent::ThemeChanged(ThemeMode::Dark))
                        .count(),
                    1
                );
                assert_eq!(
                    evs.iter()
                        .filter(|e| **e == SystemEvent::ShuttingDown)
                        .count(),
                    1
                );
            }
            "an AppLifecycle with command queue capacity 2" => {
                let lc = AppLifecycle::with_target_and_capacity(
                    "QueueApp",
                    "dev.draki.queue",
                    EngineKind::Iced,
                    TargetPlatform::Linux,
                    2,
                );
                self.handle = Some(lc.handle());
                self.receiver = Some(lc.command_receiver());
                self.lifecycle = Some(lc);
            }
            "two commands are sent via AppHandle navigation, theme, window, and plugin helpers" => {
                let h = self.handle.as_ref().expect("handle");
                self.queued_results.push(h.navigate("/docs?tab=api"));
                self.queued_results.push(h.set_theme(ThemeMessage::Toggle));
                self.queued_results.push(h.exit());
            }
            "both commands succeed and a third send fails with PluginError::CommandQueueFull" => {
                assert!(self.queued_results[0].is_ok());
                assert!(self.queued_results[1].is_ok());
                assert!(matches!(
                    self.queued_results[2],
                    Err(PluginError::CommandQueueFull)
                ));
            }
            "the CommandReceiver drains all queued commands" => {
                let rx = self.receiver.as_ref().expect("receiver");
                self.drained_cmds = rx.try_iter().collect();
                // Also verify window/plugin helpers fit cleanly once space is freed.
                let h = self.handle.as_ref().expect("handle");
                h.open_window(WindowOpenOptions::new("inspector").route("/inspect"))
                    .expect("open_window");
                h.emit_plugin_event("notify", "send", "hello")
                    .expect("emit_plugin_event");
                let extra: Vec<AppCommand> = rx.try_iter().collect();
                assert_eq!(extra.len(), 2);
                assert!(matches!(
                    extra[0],
                    AppCommand::Window(WindowCommand::Open(ref opts))
                        if opts.label == "inspector" && opts.route == "/inspect"
                ));
                assert_eq!(
                    extra[1],
                    AppCommand::Plugin(PluginEvent::new("notify", "send", "hello"))
                );
            }
            "drained commands match the exact enqueued order and further try_recv returns CommandTryRecvError::Empty" =>
            {
                assert_eq!(
                    self.drained_cmds,
                    vec![
                        AppCommand::Navigate(Location::parse("/docs?tab=api")),
                        AppCommand::Theme(ThemeMessage::Toggle),
                    ]
                );
                let rx = self.receiver.as_ref().expect("receiver");
                assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
            }
            "the lifecycle and all receivers are dropped" => {
                self.receiver = None;
                self.lifecycle = None;
                let h = self.handle.as_ref().expect("handle");
                self.closed_send_err = h.replace_route("/after-drop").err();
            }
            "sending on AppHandle fails with PluginError::CommandChannelClosed" => {
                assert!(matches!(
                    self.closed_send_err,
                    Some(PluginError::CommandChannelClosed)
                ));
            }
            "a default ThemeMode" => {
                self.theme_mode = Some(ThemeMode::default());
            }
            "ThemeMode is toggled twice and ThemeContext snapshots are built for System, Light, and Dark preferences" =>
            {
                let mut mode = self.theme_mode.expect("theme mode");
                self.theme_modes_seen.push(mode);
                mode.toggle();
                self.theme_modes_seen.push(mode);
                mode.toggle();
                self.theme_modes_seen.push(mode);

                self.theme_contexts = vec![
                    ThemeContext {
                        mode: ThemeMode::Light,
                        preference: ThemePreference::System,
                    },
                    ThemeContext {
                        mode: ThemeMode::Light,
                        preference: ThemePreference::Light,
                    },
                    ThemeContext {
                        mode: ThemeMode::Dark,
                        preference: ThemePreference::Dark,
                    },
                ];
            }
            "ThemeMode starts Dark, toggles to Light and back to Dark, and ThemeContext reports is_dark, is_light, is_system, and as_str accurately" =>
            {
                assert_eq!(
                    self.theme_modes_seen,
                    vec![ThemeMode::Dark, ThemeMode::Light, ThemeMode::Dark]
                );
                let sys = self.theme_contexts[0];
                assert!(sys.is_light() && !sys.is_dark() && sys.is_system());
                assert_eq!(sys.as_str(), "light");

                let light = self.theme_contexts[1];
                assert!(light.is_light() && !light.is_system());
                assert_eq!(light.as_str(), "light");

                let dark = self.theme_contexts[2];
                assert!(dark.is_dark() && !dark.is_light() && !dark.is_system());
                assert_eq!(dark.as_str(), "dark");
            }
            "all supported Draki engines and target triples" => {
                assert_eq!(
                    EngineKind::all(),
                    &[
                        EngineKind::Iced,
                        EngineKind::Gpui,
                    ]
                );
                self.engine_inspection = None;
            }
            "target triples, bundle formats, engine capabilities, and rustc_cfg_flags are inspected" =>
            {
                let sep = CARGO_ENCODED_RUSTFLAGS_SEP;
                let encoded_in = [
                    "-C",
                    "link-arg=/my path/libfoo.a",
                    "--cfg=iced",
                    "--cfg=iced_custom",
                ]
                .join(&sep.to_string());
                let switched_rustflags = EngineKind::Gpui
                    .merge_cargo_encoded_rustflags(Some(&encoded_in), Some("-D ignored"));
                let twice_rustflags = EngineKind::Gpui
                    .merge_cargo_encoded_rustflags(Some(&switched_rustflags), None);

                self.engine_inspection = Some(EngineInspectionOutputs {
                    parsed_triples: vec![
                        TargetPlatform::from_triple("aarch64-apple-darwin"),
                        TargetPlatform::from_triple("x86_64-unknown-linux-gnu"),
                        TargetPlatform::from_triple("x86_64-pc-windows-msvc"),
                        TargetPlatform::from_triple("wasm32-unknown-unknown"),
                        TargetPlatform::from_triple("freebsd-amd64"),
                    ],
                    parsed_bundles: vec![
                        BundleFormat::parse("dmg"),
                        BundleFormat::parse("AppImage"),
                        BundleFormat::parse("zip"),
                        BundleFormat::parse("web"),
                        BundleFormat::parse("unknown"),
                    ],
                    iced_targets: [
                        EngineKind::Iced.supports_target(TargetPlatform::Macos),
                        EngineKind::Iced.supports_target(TargetPlatform::Linux),
                        EngineKind::Iced.supports_target(TargetPlatform::Windows),
                        EngineKind::Iced.supports_target(TargetPlatform::Wasm),
                    ],
                    gpui_targets: [
                        EngineKind::Gpui.supports_target(TargetPlatform::Macos),
                        EngineKind::Gpui.supports_target(TargetPlatform::Linux),
                        EngineKind::Gpui.supports_target(TargetPlatform::Windows),
                        EngineKind::Gpui.supports_target(TargetPlatform::Wasm),
                    ],
                    iced_caps: EngineKind::Iced.capabilities(),
                    gpui_caps: EngineKind::Gpui.capabilities(),
                    iced_cfg_flags: EngineKind::Iced.rustc_cfg_flags(),
                    switched_rustflags,
                    twice_rustflags,
                });
            }
            "TargetPlatform::from_triple and BundleFormat::parse map valid inputs and reject unknown strings" =>
            {
                let out = self
                    .engine_inspection
                    .as_ref()
                    .expect("engine inspection executed");
                assert_eq!(
                    out.parsed_triples,
                    vec![
                        Some(TargetPlatform::Macos),
                        Some(TargetPlatform::Linux),
                        Some(TargetPlatform::Windows),
                        Some(TargetPlatform::Wasm),
                        None,
                    ]
                );
                assert_eq!(
                    out.parsed_bundles,
                    vec![
                        Some(BundleFormat::Dmg),
                        Some(BundleFormat::AppImage),
                        Some(BundleFormat::PortableZip),
                        Some(BundleFormat::Wasm),
                        None,
                    ]
                );
            }
            "Iced and Gpui support desktop plus Wasm" =>
            {
                let out = self
                    .engine_inspection
                    .as_ref()
                    .expect("engine inspection executed");
                assert_eq!(out.iced_targets, [true, true, true, true]);
                assert_eq!(out.gpui_targets, [true, true, true, true]);
                assert!(out.iced_caps.supports_raw_window_handle && out.iced_caps.supports_wasm_bundle);
                assert!(out.gpui_caps.supports_raw_window_handle && out.gpui_caps.supports_wasm_bundle);
            }
            "merge_cargo_encoded_rustflags respects CARGO_ENCODED_RUSTFLAGS precedence, preserves user flags and lookalikes, and stays idempotent across engine switches" =>
            {
                let out = self
                    .engine_inspection
                    .as_ref()
                    .expect("engine inspection executed");
                assert!(out.iced_cfg_flags.contains(&"engine=\"iced\"".to_string()));
                assert!(out.iced_cfg_flags.contains(&"cfg(gpui)".to_string()));

                let parts: Vec<&str> = out
                    .switched_rustflags
                    .split(CARGO_ENCODED_RUSTFLAGS_SEP)
                    .collect();
                assert!(parts.contains(&"link-arg=/my path/libfoo.a"));
                assert!(parts.contains(&"--cfg=iced_custom"));
                assert!(!parts.contains(&"--cfg=iced"));
                assert!(!parts.contains(&"-D"));
                assert!(parts.contains(&"engine=\"gpui\""));

                assert_eq!(out.twice_rustflags, out.switched_rustflags);
            }
            "a reset global anim_debug controller" => {
                self.debug_guard = Some(RuntimeDebugGuard::lock());
                assert!(!is_anim_paused());
                assert!((anim_time_scale() - 1.0).abs() < 1e-6);
                assert_eq!(anim_scrub_secs(), None);
                self.anim_debug_out = None;
            }
            "AnimClock waveforms are sampled at key elapsed phases and anim_debug applies scale, pause, scrub, non-finite inputs, and replay" =>
            {
                let c0 = AnimClock {
                    elapsed: 0.0,
                    dark_t: 0.0,
                };
                let c_mid = AnimClock {
                    elapsed: 0.5,
                    dark_t: 0.5,
                };
                let c_neg = AnimClock {
                    elapsed: -0.25,
                    dark_t: 0.25,
                };

                set_anim_time_scale(0.5);
                let scaled_elapsed = AnimClock::effective(2.0, 0.5).elapsed;

                set_anim_scrub_secs(Some(3.75));
                let scrubbed_elapsed = AnimClock::effective(10.0, 1.0).elapsed;

                let replay_before = anim_replay_epoch();
                let replay_after = trigger_anim_replay();

                set_anim_paused(true);
                let paused_after_set = is_anim_paused();

                set_anim_time_scale(0.001);
                let scale_low_clamped = anim_time_scale();
                set_anim_time_scale(99.0);
                let scale_high_clamped = anim_time_scale();
                set_anim_time_scale(0.75);
                set_anim_time_scale(f32::NAN);
                set_anim_time_scale(f32::INFINITY);
                let scale_after_non_finite = anim_time_scale();

                set_anim_scrub_secs(Some(-3.0));
                let scrub_neg_clamped = anim_scrub_secs();
                set_anim_scrub_secs(Some(f32::NAN));
                let scrub_nan_cleared = anim_scrub_secs();

                let snapshot_before_reset = anim_debug_snapshot();

                reset_anim_debug();
                let paused_after_reset = is_anim_paused();
                let scale_after_reset = anim_time_scale();
                let scrub_after_reset = anim_scrub_secs();

                self.anim_debug_out = Some(AnimDebugOutputs {
                    c0_pulse: c0.pulse(),
                    c0_bounce: c0.bounce_offset(),
                    c0_spin: c0.spin_radians(),
                    cmid_pulse: c_mid.pulse(),
                    cmid_bounce: c_mid.bounce_offset(),
                    cmid_spin: c_mid.spin_radians(),
                    cneg_pulse: c_neg.pulse(),
                    cneg_bounce: c_neg.bounce_offset(),
                    cneg_spin: c_neg.spin_radians(),
                    scaled_elapsed,
                    scrubbed_elapsed,
                    replay_before,
                    replay_after,
                    paused_after_set,
                    scale_low_clamped,
                    scale_high_clamped,
                    scale_after_non_finite,
                    scrub_neg_clamped,
                    scrub_nan_cleared,
                    snapshot_before_reset,
                    paused_after_reset,
                    scale_after_reset,
                    scrub_after_reset,
                });
            }
            "AnimClock::pulse, bounce_offset, and spin_radians stay within exact analytical ranges" =>
            {
                let out = self.anim_debug_out.as_ref().expect("anim_debug executed");
                assert!((out.c0_pulse - 1.0).abs() < 1e-5);
                assert!((out.c0_bounce - 0.0).abs() < 1e-5);
                assert!((out.c0_spin - 0.0).abs() < 1e-5);

                assert!((out.cmid_pulse - 0.75).abs() < 1e-5);
                assert!((out.cmid_bounce - 6.0).abs() < 1e-5);
                assert!((out.cmid_spin - std::f32::consts::PI).abs() < 1e-4);

                assert!((0.5..=1.0).contains(&out.cneg_pulse));
                assert!((0.0..=6.0).contains(&out.cneg_bounce));
                assert!((0.0..std::f32::consts::TAU).contains(&out.cneg_spin));
            }
            "anim_debug clamps time_scale into [0.05, 8.0], rejects NaN/Inf, clamps scrub >= 0, increments replay_epoch monotonically, and resets cleanly" =>
            {
                let out = self.anim_debug_out.as_ref().expect("anim_debug executed");
                assert!((out.scaled_elapsed - 1.0).abs() < 1e-6);
                assert!((out.scrubbed_elapsed - 3.75).abs() < 1e-6);
                assert_eq!(out.replay_after, out.replay_before + 1);
                assert!(out.paused_after_set);

                assert!((out.scale_low_clamped - 0.05).abs() < 1e-6);
                assert!((out.scale_high_clamped - 8.0).abs() < 1e-6);
                assert!((out.scale_after_non_finite - 0.75).abs() < 1e-6);

                assert_eq!(out.scrub_neg_clamped, Some(0.0));
                assert_eq!(out.scrub_nan_cleared, None);

                assert!(out.snapshot_before_reset.paused);
                assert!((out.snapshot_before_reset.time_scale - 0.75).abs() < 1e-6);
                assert_eq!(out.snapshot_before_reset.replay_epoch, out.replay_after);

                assert!(!out.paused_after_reset);
                assert!((out.scale_after_reset - 1.0).abs() < 1e-6);
                assert_eq!(out.scrub_after_reset, None);
            }
            "cleared global chart_debug overrides and live chart stores" => {
                self.debug_guard = Some(RuntimeDebugGuard::lock());
                assert!(all_chart_overrides().is_empty());
                assert!(live_charts().is_empty());
                self.chart_debug_out = None;
            }
            "global and per-chart ChartOverride patches and LiveChartSnapshot updates are recorded and cleared" =>
            {
                set_chart_override(
                    "__global__".to_string(),
                    ChartOverride {
                        show_grid: Some(false),
                        show_legend: Some(false),
                        ..Default::default()
                    },
                );
                set_chart_override(
                    "chart-revenue".to_string(),
                    ChartOverride {
                        show_grid: Some(true),
                        ..Default::default()
                    },
                );
                set_chart_override(
                    "chart-revenue".to_string(),
                    ChartOverride {
                        smooth: Some(false),
                        ..Default::default()
                    },
                );

                let snap = LiveChartSnapshot {
                    chart_id: "chart-revenue".to_string(),
                    chart_type: "line".to_string(),
                    labels: vec!["Mon".into(), "Tue".into()],
                    series: vec![LiveChartSeries {
                        label: "rev".into(),
                        color: "#38bdf8".into(),
                        values: vec![10.0, 20.0],
                        min: 10.0,
                        max: 20.0,
                        avg: 15.0,
                        sum: 30.0,
                    }],
                    smooth: true,
                    show_grid: true,
                    show_axes: true,
                    show_legend: false,
                    show_tooltip: true,
                    animate: true,
                };
                report_live_chart(snap.clone());
                let mut updated = snap;
                updated.smooth = false;
                report_live_chart(updated);

                let global_before_clear = get_chart_override("__global__");
                let rev_before_clear = get_chart_override("chart-revenue");
                let charts_after_upsert = live_charts();

                clear_chart_override(Some("chart-revenue"));
                let rev_after_single_clear = get_chart_override("chart-revenue");
                let global_after_single_clear = get_chart_override("__global__");

                clear_chart_override(None);
                let overrides_empty_after_clear_all = all_chart_overrides().is_empty();

                clear_live_charts();
                let charts_empty_after_clear = live_charts().is_empty();

                self.chart_debug_out = Some(ChartDebugOutputs {
                    global_before_clear,
                    rev_before_clear,
                    charts_after_upsert,
                    rev_after_single_clear,
                    global_after_single_clear,
                    overrides_empty_after_clear_all,
                    charts_empty_after_clear,
                });
            }
            "overrides merge non-None fields incrementally, clear single or all entries cleanly, and live snapshots upsert by chart_id" =>
            {
                let out = self.chart_debug_out.as_ref().expect("chart_debug executed");
                let global = out
                    .global_before_clear
                    .as_ref()
                    .expect("global override")
                    .clone();
                assert_eq!(global.show_grid, Some(false));
                assert_eq!(global.show_legend, Some(false));

                let rev = out
                    .rev_before_clear
                    .as_ref()
                    .expect("revenue override")
                    .clone();
                assert_eq!(rev.show_grid, Some(true));
                assert_eq!(rev.smooth, Some(false));
                assert_eq!(rev.show_axes, None);

                let mut effective = global;
                effective.merge_from(rev);
                assert_eq!(effective.show_grid, Some(true));
                assert_eq!(effective.show_legend, Some(false));
                assert_eq!(effective.smooth, Some(false));

                assert_eq!(out.charts_after_upsert.len(), 1);
                assert!(!out.charts_after_upsert[0].smooth);

                assert!(out.rev_after_single_clear.is_none());
                assert!(out.global_after_single_clear.is_some());
                assert!(out.overrides_empty_after_clear_all);
                assert!(out.charts_empty_after_clear);
            }
            "a scoped MockIoHub initialized from a JSON seed with clipboard, FIFO dialog queues including cancel, secret store, and JSONL journal output" =>
            {
                use std::sync::atomic::{AtomicU64, Ordering};

                static NEXT_BDD_DIR_ID: AtomicU64 = AtomicU64::new(0);
                // Drop any previous guard before installing a new one to preserve LIFO restoration.
                self.mock_io_guard = None;
                if let Some(prev_dir) = self.mock_io_temp_dir.take() {
                    let _ = std::fs::remove_dir_all(prev_dir);
                }

                let dir_id = NEXT_BDD_DIR_ID.fetch_add(1, Ordering::Relaxed);
                let temp_dir = std::env::temp_dir()
                    .join(format!("draki-bdd-mock-io-{}-{dir_id}", std::process::id()));
                let journal_path = temp_dir.join("mock_io.jsonl");
                let seed = r#"{
                    "clipboard": { "text": "bdd-initial" },
                    "dialog": { "pick_file": [null, "/bdd/seeded.md"] },
                    "opener": { "existing_paths": ["/bdd/seeded.md"] },
                    "secret_store": {
                        "api_token": "bdd-bare-secret",
                        "dev.draki.bdd::token": "bdd-scoped-secret"
                    },
                    "screenshot": { "width": 4, "height": 4 }
                }"#;
                let hub = Arc::new(
                    MockIoHub::from_seed_json(seed)
                        .expect("valid mock io seed")
                        .with_journal_path(&journal_path),
                );
                self.mock_io_temp_dir = Some(temp_dir);
                self.mock_io_journal_path = Some(journal_path);
                self.mock_io_guard = Some(install_scoped(hub));
                assert!(is_mock_io_enabled());
            }
            "clipboard, dialog, notification, opener, secret store, and screenshot mock operations are executed through global_hub()" =>
            {
                let hub = global_hub().expect("scoped global_hub");
                assert_eq!(hub.clipboard_read(), "bdd-initial");
                hub.clipboard_write("bdd-next");
                let clipboard_after_write = hub.clipboard_snapshot().text;

                let dialog_picks = vec![
                    hub.dialog_pick_file(),
                    hub.dialog_pick_file(),
                    hub.dialog_pick_file(),
                ];

                hub.notification_send(MockNotificationEntry {
                    title: "BDD Alert".to_string(),
                    body: Some("Mocked cleanly".to_string()),
                    ..Default::default()
                })
                .expect("notification send");
                let notifications_sent = hub.notification_snapshot().sent;

                assert!(hub.opener_path_exists("/bdd/seeded.md"));
                hub.opener_open_url("https://draki.dev/docs");
                let opened_urls = hub.opener_snapshot().opened_urls;

                let bare_secret = hub.secret_get("any.svc", "api_token");
                let scoped_secret = hub.secret_get("dev.draki.bdd", "token");
                assert!(hub.secret_delete("any.svc", "api_token"));
                let deleted_secret_found = hub.secret_has("any.svc", "api_token");

                let capture = hub.screenshot_capture("main");
                let journal_entries = hub.journal();
                let journal_path = self.mock_io_journal_path.as_ref().expect("journal path");
                let raw_jsonl =
                    std::fs::read_to_string(journal_path).expect("read flushed jsonl journal");
                let jsonl_entries: Vec<MockIoJournalEntry> = raw_jsonl
                    .lines()
                    .map(|line| serde_json::from_str(line).expect("parse jsonl line"))
                    .collect();

                self.mock_io_out = Some(MockIoOutputs {
                    clipboard_after_write,
                    dialog_picks,
                    notifications_sent,
                    opened_urls,
                    bare_secret,
                    scoped_secret,
                    deleted_secret_found,
                    screenshot_seq: capture.seq,
                    screenshot_dims: (capture.width, capture.height, capture.rgba.len()),
                    journal_entries,
                    jsonl_entries,
                });
            }
            "dialog pops seeded responses including explicit cancel before falling back to defaults" =>
            {
                let out = self.mock_io_out.as_ref().expect("mock_io executed");
                assert_eq!(out.clipboard_after_write, "bdd-next");
                assert_eq!(
                    out.dialog_picks,
                    vec![
                        None,
                        Some("/bdd/seeded.md".to_string()),
                        Some(DEFAULT_MOCK_PICK_FILE.to_string()),
                    ]
                );
                assert_eq!(
                    out.notifications_sent,
                    vec![MockNotificationEntry {
                        title: "BDD Alert".to_string(),
                        body: Some("Mocked cleanly".to_string()),
                        ..Default::default()
                    }]
                );
                assert_eq!(out.opened_urls, vec!["https://draki.dev/docs"]);
                assert_eq!(out.screenshot_seq, 1);
                assert_eq!(out.screenshot_dims, (4, 4, 4 * 4 * 4));
            }
            "secret store resolves bare and service-scoped keys without leaking secret values into the journal" =>
            {
                let out = self.mock_io_out.as_ref().expect("mock_io executed");
                assert_eq!(out.bare_secret.as_deref(), Some("bdd-bare-secret"));
                assert_eq!(out.scoped_secret.as_deref(), Some("bdd-scoped-secret"));
                assert!(!out.deleted_secret_found);
                assert!(
                    out.journal_entries
                        .iter()
                        .any(|e| e.plugin == "secret_store" && e.op == "get")
                );
                for entry in &out.journal_entries {
                    let line = serde_json::to_string(entry).expect("serialize journal entry");
                    assert!(!line.contains("bdd-bare-secret"));
                    assert!(!line.contains("bdd-scoped-secret"));
                }
            }
            "the in-memory journal and flushed JSONL file record strictly monotonic sequence numbers matching every operation" =>
            {
                let out = self.mock_io_out.as_ref().expect("mock_io executed");
                assert_eq!(out.journal_entries, out.jsonl_entries);
                let recorded_ops: Vec<(u64, &str, &str)> = out
                    .journal_entries
                    .iter()
                    .map(|e| (e.seq, e.plugin.as_str(), e.op.as_str()))
                    .collect();
                assert_eq!(
                    recorded_ops,
                    vec![
                        (1, "clipboard", "read"),
                        (2, "clipboard", "write"),
                        (3, "dialog", "pick_file"),
                        (4, "dialog", "pick_file"),
                        (5, "dialog", "pick_file"),
                        (6, "notification", "send"),
                        (7, "opener", "open_url"),
                        (8, "secret_store", "get"),
                        (9, "secret_store", "get"),
                        (10, "secret_store", "delete"),
                        (11, "secret_store", "has"),
                        (12, "screenshot", "capture"),
                    ]
                );
            }
            other => panic!("Unhandled BDD step on line {}: {}", step.line, other),
        }
    }
}

#[test]
fn bdd_core_runtime() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_runtime.feature",
    );
    let feature = parse_feature_file(&path);
    let count = run_feature_with_tag::<RuntimeWorld>(&feature, "runtime", |world, step| {
        world.execute(step);
    });
    assert_eq!(count, 9, "expected 9 @runtime scenarios");
}
