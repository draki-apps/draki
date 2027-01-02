//! Executable BDD runner for `tests/bdd/specs/plugin_autostart.feature`.

use std::path::PathBuf;
use std::sync::Arc;

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_autostart::{
    AutostartBackend, AutostartConfig, AutostartError, AutostartPlugin, AutostartStatus,
    EVENT_ERROR, EVENT_STATUS, InMemoryAutostartBackend, PLUGIN_NAME,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, DESKTOP_ENGINES, DESKTOP_TARGETS, DrakiPlugin,
    EngineKind, PluginError, PluginEvent, SystemEvent, TargetPlatform,
};

fn cross_platform_abs_path(filename: &str) -> PathBuf {
    std::env::temp_dir().join(filename)
}

struct FailingAutostartBackend;

impl AutostartBackend for FailingAutostartBackend {
    fn enable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
        Err(AutostartError::BackendFailed {
            operation: "enable",
            message: "simulated enable failure".to_string(),
        })
    }

    fn disable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
        Err(AutostartError::BackendFailed {
            operation: "disable",
            message: "simulated disable failure".to_string(),
        })
    }

    fn is_enabled(&self, _config: &AutostartConfig) -> Result<bool, AutostartError> {
        Err(AutostartError::BackendFailed {
            operation: "is_enabled",
            message: "simulated query failure".to_string(),
        })
    }
}

#[derive(Default)]
struct AutostartWorld {
    backend: Arc<InMemoryAutostartBackend>,
    app_a: Option<AutostartPlugin<Arc<InMemoryAutostartBackend>>>,
    app_b: Option<AutostartPlugin<Arc<InMemoryAutostartBackend>>>,
    reconcile_name: String,
    last_command: String,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
}

impl AutostartWorld {
    fn plugin_by_name(&self, name: &str) -> &AutostartPlugin<Arc<InMemoryAutostartBackend>> {
        if let Some(a) = &self.app_a
            && a.config().app_name() == name
        {
            return a;
        }
        if let Some(b) = &self.app_b
            && b.config().app_name() == name
        {
            return b;
        }
        panic!("unknown app `{name}`");
    }

    fn exec_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        match text {
            "AutostartConfig rejects invalid application names:" => {
                let valid_exe = cross_platform_abs_path("draki-app");
                for raw in step.table_column("app_name") {
                    let candidate = match raw.as_str() {
                        "blank" => "   ",
                        "padded" => " Draki ",
                        "control" => "Bad\nName",
                        other => other,
                    };
                    let err = AutostartConfig::new(candidate, &valid_exe)
                        .expect_err(&format!("invalid app_name `{candidate:?}` must fail"));
                    assert!(matches!(err, AutostartError::InvalidAppName { .. }));
                }
                return;
            }
            "AutostartConfig rejects empty, relative, and NUL executable paths" => {
                let mut nul_path = cross_platform_abs_path("draki-bin").into_os_string();
                nul_path.push("\0evil");
                for bad_path in [
                    PathBuf::new(),
                    PathBuf::from("relative/bin/draki"),
                    PathBuf::from(nul_path),
                ] {
                    let err = AutostartConfig::new("Draki", bad_path)
                        .expect_err("invalid exe path must fail");
                    assert!(matches!(err, AutostartError::InvalidExecutablePath { .. }));
                }
                return;
            }
            "AutostartConfig rejects launch arguments containing NUL, CR, or LF" => {
                let valid_exe = cross_platform_abs_path("draki-bin");
                for bad_arg in ["--a\0b", "--a\rb", "--a\nb"] {
                    let err = AutostartConfig::new("Draki", &valid_exe)
                        .unwrap()
                        .with_arg(bad_arg)
                        .expect_err("invalid arg must fail");
                    assert!(matches!(err, AutostartError::InvalidArg { .. }));
                }
                return;
            }
            "AutostartConfig deduplicates \"--hidden\" in effective_args and verifies existing executables" =>
            {
                let valid_exe = cross_platform_abs_path("draki-bin");
                let injected = AutostartConfig::new("Draki", &valid_exe)
                    .unwrap()
                    .with_args(["--tray"])
                    .unwrap()
                    .with_hidden(true);
                assert_eq!(injected.effective_args(), vec!["--tray", "--hidden"]);

                let dedup = AutostartConfig::new("Draki", &valid_exe)
                    .unwrap()
                    .with_args(["--hidden", "--tray"])
                    .unwrap()
                    .with_hidden(true);
                assert_eq!(dedup.effective_args(), vec!["--hidden", "--tray"]);

                let current_exe = std::env::current_exe().expect("resolve current_exe");
                AutostartConfig::new("Draki", current_exe)
                    .unwrap()
                    .verify_executable_exists()
                    .expect("current test executable must exist");
                return;
            }
            "AutostartPlugin accepts desktop engines \"Iced\" and \"Gpui\"" => {
                let cfg = AutostartConfig::new("Draki", cross_platform_abs_path("draki")).unwrap();
                for engine in [EngineKind::Iced, EngineKind::Gpui] {
                    let plugin = AutostartPlugin::with_backend(
                        cfg.clone(),
                        Arc::new(InMemoryAutostartBackend::new()),
                    );
                    assert_eq!(plugin.supported_targets(), DESKTOP_TARGETS);
                    assert_eq!(plugin.supported_engines(), DESKTOP_ENGINES);
                    let mut host = AppLifecycle::with_target_and_capacity(
                        "DeskAuto",
                        "dev.draki.deskauto",
                        engine,
                        TargetPlatform::Linux,
                        8,
                    );
                    host.register_plugin(plugin)
                        .expect("desktop engine must accept AutostartPlugin");
                }
                return;
            }
            "AutostartPlugin rejects target \"Wasm\" with UnsupportedPlatform" => {
                let cfg = AutostartConfig::new("Draki", cross_platform_abs_path("draki")).unwrap();
                let plugin =
                    AutostartPlugin::with_backend(cfg, Arc::new(InMemoryAutostartBackend::new()));
                let mut host = AppLifecycle::with_target_and_capacity(
                    "WasmAuto",
                    "dev.draki.wasmauto",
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

        if text.starts_with("an InMemoryAutostartBackend with apps \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            self.backend = Arc::new(InMemoryAutostartBackend::new());
            let exe = cross_platform_abs_path("draki-bin");
            let cfg_a = AutostartConfig::new(quoted[1], &exe).unwrap();
            let cfg_b = AutostartConfig::new(quoted[3], &exe).unwrap();
            self.app_a = Some(AutostartPlugin::with_backend(
                cfg_a,
                Arc::clone(&self.backend),
            ));
            self.app_b = Some(AutostartPlugin::with_backend(
                cfg_b,
                Arc::clone(&self.backend),
            ));
            return;
        }

        if let Some(rest) = text.strip_prefix("I enable \"")
            && let Some(name) = rest.strip_suffix('"')
        {
            self.plugin_by_name(name).enable().unwrap();
            self.plugin_by_name(name).enable().unwrap(); // idempotent
            return;
        }

        if text.contains("\" is enabled and \"") && text.ends_with("\" remains disabled") {
            let quoted: Vec<&str> = text.split('"').collect();
            assert!(self.plugin_by_name(quoted[1]).is_enabled().unwrap());
            assert!(!self.plugin_by_name(quoted[3]).is_enabled().unwrap());
            assert!(self.backend.registered_config(quoted[1]).is_some());
            return;
        }

        if let Some(rest) = text.strip_prefix("I toggle \"")
            && let Some(name) = rest.strip_suffix("\" twice")
        {
            let first = self.plugin_by_name(name).toggle().unwrap();
            let second = self.plugin_by_name(name).toggle().unwrap();
            assert_ne!(first, second);
            return;
        }

        if let Some(rest) = text.strip_prefix("I disable \"")
            && let Some(name) = rest.strip_suffix("\" twice")
        {
            self.plugin_by_name(name).disable().unwrap();
            self.plugin_by_name(name).disable().unwrap(); // idempotent
            return;
        }

        if let Some(rest) = text.strip_prefix('"')
            && let Some(name) = rest.strip_suffix("\" is enabled")
        {
            assert!(self.plugin_by_name(name).is_enabled().unwrap());
            return;
        }

        if let Some(rest) = text.strip_prefix('"')
            && let Some(name) = rest.strip_suffix("\" is disabled")
        {
            assert!(!self.plugin_by_name(name).is_enabled().unwrap());
            return;
        }

        if let Some(rest) = text.strip_prefix("an InMemoryAutostartBackend with app \"")
            && let Some(name) = rest.strip_suffix("\" initially disabled")
        {
            self.backend = Arc::new(InMemoryAutostartBackend::new());
            self.reconcile_name = name.to_string();
            return;
        }

        if text == "I boot AutostartPlugin with desired_on_boot true"
            || text
                == "I boot a second AutostartPlugin with desired_on_boot false on the same backend"
        {
            let desired = text.contains("true");
            let cfg = AutostartConfig::new(
                &self.reconcile_name,
                cross_platform_abs_path("draki-reconcile"),
            )
            .unwrap();
            let mut host = AppLifecycle::with_target_and_capacity(
                "ReconcileHost",
                "dev.draki.reconcile",
                EngineKind::Iced,
                TargetPlatform::Linux,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(
                AutostartPlugin::with_backend(cfg, Arc::clone(&self.backend))
                    .with_desired_on_boot(desired),
            )
            .unwrap();
            host.boot().expect("boot reconciliation must succeed");
            self.host = Some(host);
            self.cmd_rx = Some(rx);
            return;
        }

        if text.starts_with("the backend reports \"")
            && text.contains("AppHandle receives status enabled=")
        {
            let quoted: Vec<&str> = text.split('"').collect();
            let app_name = quoted[1];
            let expected: bool = text.rsplit('=').next().unwrap().parse().unwrap();
            let cfg =
                AutostartConfig::new(app_name, cross_platform_abs_path("draki-reconcile")).unwrap();
            assert_eq!(self.backend.is_enabled(&cfg).unwrap(), expected);
            let rx = self.cmd_rx.as_ref().expect("cmd_rx");
            match rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("expected status event")
            {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, EVENT_STATUS);
                    let status: AutostartStatus = serde_json::from_str(&payload).unwrap();
                    assert_eq!(
                        status,
                        AutostartStatus {
                            app_name: app_name.to_string(),
                            enabled: expected,
                        }
                    );
                }
                other => panic!("expected AppCommand::Plugin status, got {other:?}"),
            }
            return;
        }

        if let Some(rest) = text.strip_prefix(
            "a booted desktop AutostartPlugin lifecycle backed by InMemoryAutostartBackend for \"",
        ) && let Some(app_name) = rest.strip_suffix('"')
        {
            self.backend = Arc::new(InMemoryAutostartBackend::new());
            let cfg = AutostartConfig::new(app_name, cross_platform_abs_path("draki-bus")).unwrap();
            let mut host = AppLifecycle::with_target_and_capacity(
                "AutostartBus",
                "dev.draki.autostart.bus",
                EngineKind::Iced,
                TargetPlatform::Linux,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(AutostartPlugin::with_backend(
                cfg,
                Arc::clone(&self.backend),
            ))
            .unwrap();
            host.boot().unwrap();
            self.host = Some(host);
            self.cmd_rx = Some(rx);
            return;
        }

        if let Some(rest) = text.strip_prefix(
            "a booted desktop AutostartPlugin lifecycle backed by a failing backend for \"",
        ) && let Some(app_name) = rest.strip_suffix('"')
        {
            let cfg = AutostartConfig::new(app_name, cross_platform_abs_path("draki-err")).unwrap();
            let mut host = AppLifecycle::with_target_and_capacity(
                "AutostartErr",
                "dev.draki.autostart.err",
                EngineKind::Gpui,
                TargetPlatform::Linux,
                16,
            );
            let rx = host.command_receiver();
            host.register_plugin(AutostartPlugin::with_backend(cfg, FailingAutostartBackend))
                .unwrap();
            host.boot().unwrap();
            self.host = Some(host);
            self.cmd_rx = Some(rx);
            return;
        }

        if let Some(rest) = text.strip_prefix("I dispatch autostart plugin command \"")
            && let Some(cmd) = rest.strip_suffix('"')
        {
            self.last_command = cmd.to_string();
            self.host
                .as_mut()
                .expect("host")
                .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(PLUGIN_NAME, cmd, "")));
            return;
        }

        if text.starts_with("AppHandle receives autostart status enabled=") {
            let quoted: Vec<&str> = text.split('"').collect();
            let expected_app = quoted[1];
            let expected_enabled: bool = quoted[0]
                .split_whitespace()
                .find_map(|tok| tok.strip_prefix("enabled="))
                .unwrap()
                .parse()
                .unwrap();
            let rx = self.cmd_rx.as_ref().expect("cmd_rx");
            match rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("expected status event")
            {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, EVENT_STATUS);
                    let status: AutostartStatus = serde_json::from_str(&payload).unwrap();
                    assert_eq!(
                        status,
                        AutostartStatus {
                            app_name: expected_app.to_string(),
                            enabled: expected_enabled,
                        }
                    );
                }
                other => panic!("expected AppCommand::Plugin status, got {other:?}"),
            }
            let expected_result_kind = format!("{}_result", self.last_command);
            match rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("expected command result event")
            {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, expected_result_kind);
                    assert!(draki_runtime::is_plugin_result_kind(&kind));
                    assert_eq!(payload, expected_enabled.to_string());
                }
                other => panic!("expected AppCommand::Plugin result, got {other:?}"),
            }
            return;
        }

        if let Some(rest) = text.strip_prefix("AppHandle receives autostart error containing \"")
            && let Some(needle) = rest.strip_suffix('"')
        {
            let rx = self.cmd_rx.as_ref().expect("cmd_rx");
            match rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("expected error event")
            {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, EVENT_ERROR);
                    assert!(
                        payload.contains(needle),
                        "expected error containing `{needle}`, got `{payload}`"
                    );
                }
                other => panic!("expected AppCommand::Plugin error, got {other:?}"),
            }
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_plugin_autostart_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_autostart.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<AutostartWorld>(&feature, |world, step| world.exec_step(step));
    assert_eq!(
        executed, 5,
        "expected all 5 autostart BDD scenarios to execute"
    );
}
