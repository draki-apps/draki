//! Executable BDD runner for `tests/bdd/specs/plugin_single_instance.feature`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_single_instance::{
    DummySecondInstanceListener, EVENT_SECOND_INSTANCE, PLUGIN_NAME, SecondInstanceListener,
    SecondInstancePayload, SingleInstanceConfig, SingleInstanceError, SingleInstanceGuard,
    SingleInstanceStatus, WebInstanceLease, WebSingleInstanceCoordinator, WebSingleInstanceGuard,
    validate_app_id,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, EngineKind, PluginEvent,
    TargetPlatform, WindowCommand,
};

struct ChannelListener {
    tx: flume::Sender<SecondInstancePayload>,
}

impl SecondInstanceListener for ChannelListener {
    fn on_second_instance(&self, payload: &SecondInstancePayload) {
        let _ = self.tx.send(payload.clone());
    }
}

fn desktop_host(app_id: &str) -> AppLifecycle {
    AppLifecycle::with_target_and_capacity(
        "SingleInstanceBdd",
        app_id,
        EngineKind::Iced,
        TargetPlatform::current(),
        16,
    )
}

fn web_host(app_id: &str) -> AppLifecycle {
    AppLifecycle::with_target_and_capacity(
        "WebSingleInstanceBdd",
        app_id,
        EngineKind::Gpui,
        TargetPlatform::Wasm,
        16,
    )
}

fn split_args(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        Vec::new()
    } else {
        raw.split(',').map(str::to_string).collect()
    }
}

#[derive(Default)]
struct SingleInstanceWorld {
    temp_dir: Option<tempfile::TempDir>,
    app_id: String,
    primary_host: Option<AppLifecycle>,
    primary_cmd_rx: Option<CommandReceiver>,
    primary_listener_rx: Option<flume::Receiver<SecondInstancePayload>>,
    primary_guard: Option<SingleInstanceGuard>,
    endpoint_path: Option<PathBuf>,
    last_secondary_err: Option<SingleInstanceError>,
    web_coord: Option<WebSingleInstanceCoordinator>,
    web_host_a: Option<AppLifecycle>,
    web_cmd_rx_a: Option<CommandReceiver>,
    web_listener_rx_a: Option<flume::Receiver<SecondInstancePayload>>,
    web_guard_a: Option<WebSingleInstanceGuard>,
    web_guard_b: Option<WebSingleInstanceGuard>,
    last_web_err: Option<SingleInstanceError>,
    last_web_payload: Option<SecondInstancePayload>,
}

impl SingleInstanceWorld {
    fn exec_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        match text {
            "validate_app_id rejects invalid identifiers:" => {
                for row in step.table_maps() {
                    let bad = if row["app_id"] == "spaces" {
                        " dev.draki.app"
                    } else {
                        row["app_id"].as_str()
                    };
                    let expected_reason = &row["reason_fragment"];
                    let err = validate_app_id(bad).expect_err("invalid app_id must fail");
                    assert!(
                        matches!(
                            err,
                            SingleInstanceError::InvalidAppId { ref app_id, ref reason }
                                if app_id == bad && reason.contains(expected_reason)
                        ),
                        "unexpected error for `{bad}`: {err:?}"
                    );
                }
                return;
            }
            "the secondary acquisition fails with AlreadyRunning forwarded=true" => {
                assert!(matches!(
                    self.last_secondary_err,
                    Some(SingleInstanceError::AlreadyRunning { forwarded: true })
                ));
                return;
            }
            "the primary AppHandle receives event \"second-instance\" followed by WindowCommand::Focus" =>
            {
                let cmd_rx = self.primary_cmd_rx.as_ref().expect("primary cmd_rx");
                match cmd_rx
                    .recv_timeout(Duration::from_secs(3))
                    .expect("expected second-instance plugin event")
                {
                    AppCommand::Plugin(PluginEvent {
                        plugin,
                        kind,
                        payload,
                    }) => {
                        assert_eq!(plugin, PLUGIN_NAME);
                        assert_eq!(kind, EVENT_SECOND_INSTANCE);
                        let _decoded: SecondInstancePayload =
                            serde_json::from_str(&payload).expect("valid payload JSON");
                    }
                    other => panic!("expected AppCommand::Plugin, got {other:?}"),
                }
                assert_eq!(
                    cmd_rx
                        .recv_timeout(Duration::from_secs(3))
                        .expect("expected WindowCommand::Focus"),
                    AppCommand::Window(WindowCommand::Focus)
                );
                return;
            }
            "the primary AppHandle receives event \"second-instance\" without WindowCommand::Focus" =>
            {
                let cmd_rx = self.primary_cmd_rx.as_ref().expect("primary cmd_rx");
                match cmd_rx
                    .recv_timeout(Duration::from_secs(3))
                    .expect("expected second-instance plugin event")
                {
                    AppCommand::Plugin(PluginEvent { plugin, kind, .. }) => {
                        assert_eq!(plugin, PLUGIN_NAME);
                        assert_eq!(kind, EVENT_SECOND_INSTANCE);
                    }
                    other => panic!("expected AppCommand::Plugin, got {other:?}"),
                }
                assert_eq!(
                    cmd_rx.try_recv(),
                    Err(CommandTryRecvError::Empty),
                    "WindowCommand::Focus must not be emitted when disabled"
                );
                return;
            }
            "the primary SingleInstanceGuard is dropped" => {
                self.primary_guard.take();
                return;
            }
            "the IPC endpoint is removed and a new primary acquires the lock cleanly" => {
                let endpoint = self.endpoint_path.as_ref().expect("endpoint path");
                assert!(
                    !endpoint.exists(),
                    "endpoint file must be removed immediately when SingleInstanceGuard drops"
                );
                let dir = self.temp_dir.as_ref().expect("temp dir");
                let host = desktop_host(&self.app_id);
                let cfg = SingleInstanceConfig::new(&self.app_id)
                    .unwrap()
                    .with_socket_dir(dir.path());
                let replacement = SingleInstanceGuard::acquire(
                    &cfg,
                    host.handle(),
                    Arc::new(DummySecondInstanceListener),
                )
                .expect("new primary must acquire lock after previous guard dropped");
                assert!(replacement.endpoint_path().exists());
                drop(replacement);
                assert!(!endpoint.exists());
                return;
            }
            "a stale single-instance lock or socket artifact exists at the endpoint path" => {
                let dir = self.temp_dir.as_ref().expect("temp dir");
                let cfg = SingleInstanceConfig::new(&self.app_id)
                    .unwrap()
                    .with_socket_dir(dir.path());
                let endpoint = cfg.endpoint_path();
                #[cfg(unix)]
                {
                    use std::os::unix::net::UnixListener;
                    let _stale = UnixListener::bind(&endpoint).expect("bind stale unix socket");
                }
                #[cfg(windows)]
                {
                    let addr_path = endpoint.with_extension("addr");
                    std::fs::write(&endpoint, b"stale-lock").expect("write stale lock");
                    std::fs::write(&addr_path, b"65535 deadbeefdeadbeefdeadbeefdeadbeef\n")
                        .expect("write stale addr");
                }
                assert!(
                    endpoint.exists(),
                    "stale artifact must exist before recovery"
                );
                return;
            }
            "web tab \"tab-b\" fails with AlreadyRunning forwarded=true and tab-a receives the payload" =>
            {
                assert!(matches!(
                    self.last_web_err,
                    Some(SingleInstanceError::AlreadyRunning { forwarded: true })
                ));
                let expected = self.last_web_payload.as_ref().expect("web payload");
                let listener_rx = self.web_listener_rx_a.as_ref().expect("web listener rx");
                assert_eq!(listener_rx.try_recv().unwrap(), *expected);
                let cmd_rx = self.web_cmd_rx_a.as_ref().expect("web cmd rx");
                match cmd_rx.try_recv().expect("web PluginEvent") {
                    AppCommand::Plugin(PluginEvent {
                        plugin,
                        kind,
                        payload,
                    }) => {
                        assert_eq!(plugin, PLUGIN_NAME);
                        assert_eq!(kind, EVENT_SECOND_INSTANCE);
                        let decoded: SecondInstancePayload =
                            serde_json::from_str(&payload).unwrap();
                        assert_eq!(decoded, *expected);
                    }
                    other => panic!("expected AppCommand::Plugin, got {other:?}"),
                }
                assert_eq!(
                    cmd_rx.try_recv().unwrap(),
                    AppCommand::Window(WindowCommand::Focus)
                );
                return;
            }
            "stale web guard \"tab-a\" is dropped" => {
                self.web_guard_a.take();
                return;
            }
            "web guard \"tab-b\" is dropped" => {
                self.web_guard_b.take();
                return;
            }
            "no active web lease remains" => {
                let coord = self.web_coord.as_ref().expect("web coord");
                assert_eq!(coord.current_lease().unwrap(), None);
                return;
            }
            _ => {}
        }

        if let Some(rest) = text.strip_prefix("validate_app_id accepts \"")
            && let Some(valid) = rest.strip_suffix('"')
        {
            validate_app_id(valid).expect("valid app_id must pass");
            let cfg = SingleInstanceConfig::new(valid).expect("valid config");
            assert_eq!(cfg.app_id(), valid);
            return;
        }

        if let Some(rest) = text.strip_prefix("an isolated temporary socket directory for app \"")
            && let Some(app_id) = rest.strip_suffix('"')
        {
            self.temp_dir = Some(tempfile::tempdir().expect("create tempdir"));
            self.app_id = app_id.to_string();
            return;
        }

        if let Some(rest) = text.strip_prefix(
            "a primary instance acquires the single-instance lock with focus_on_second_instance ",
        ) {
            let focus: bool = rest.parse().unwrap();
            let dir = self.temp_dir.as_ref().expect("temp dir");
            let host = desktop_host(&self.app_id);
            let cmd_rx = host.command_receiver();
            let (tx, rx) = flume::bounded(8);
            let cfg = SingleInstanceConfig::new(&self.app_id)
                .unwrap()
                .with_socket_dir(dir.path())
                .with_focus_on_second_instance(focus);
            let guard =
                SingleInstanceGuard::acquire(&cfg, host.handle(), Arc::new(ChannelListener { tx }))
                    .expect("primary must acquire lock");
            self.endpoint_path = Some(guard.endpoint_path().to_path_buf());
            assert!(guard.endpoint_path().exists());
            self.primary_host = Some(host);
            self.primary_cmd_rx = Some(cmd_rx);
            self.primary_listener_rx = Some(rx);
            self.primary_guard = Some(guard);
            return;
        }

        if text.starts_with("a secondary instance attempts to acquire with args \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let payload = SecondInstancePayload::new(split_args(quoted[1]), quoted[3]);
            let dir = self.temp_dir.as_ref().expect("temp dir");
            let secondary_host = desktop_host(&self.app_id);
            let cfg = SingleInstanceConfig::new(&self.app_id)
                .unwrap()
                .with_socket_dir(dir.path())
                .with_payload(payload);
            self.last_secondary_err = SingleInstanceGuard::acquire(
                &cfg,
                secondary_host.handle(),
                Arc::new(DummySecondInstanceListener),
            )
            .err();
            return;
        }

        if text.starts_with("the primary listener receives args \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let expected = SecondInstancePayload::new(split_args(quoted[1]), quoted[3]);
            let rx = self.primary_listener_rx.as_ref().expect("listener rx");
            let received = rx
                .recv_timeout(Duration::from_secs(3))
                .expect("primary listener must receive payload");
            assert_eq!(received, expected);
            return;
        }

        if text.starts_with("another secondary uses acquire_or_forward with args \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let payload = SecondInstancePayload::new(split_args(quoted[1]), quoted[3]);
            let dir = self.temp_dir.as_ref().expect("temp dir");
            let secondary_host = desktop_host(&self.app_id);
            let cfg = SingleInstanceConfig::new(&self.app_id)
                .unwrap()
                .with_socket_dir(dir.path())
                .with_payload(payload);
            let outcome = SingleInstanceGuard::acquire_or_forward(
                &cfg,
                secondary_host.handle(),
                Arc::new(DummySecondInstanceListener),
            )
            .expect("acquire_or_forward must report SecondaryForwarded");
            assert_eq!(outcome.status(), SingleInstanceStatus::SecondaryForwarded);
            return;
        }

        if text.starts_with(
            "acquire_or_forward reports SecondaryForwarded and primary receives args \"",
        ) {
            let quoted: Vec<&str> = text.split('"').collect();
            let expected = SecondInstancePayload::new(split_args(quoted[1]), quoted[3]);
            let rx = self.primary_listener_rx.as_ref().expect("listener rx");
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(3))
                    .expect("primary must receive forwarded payload"),
                expected
            );
            return;
        }

        if text.starts_with("the primary lock is active and accepts forwarded args \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let payload = SecondInstancePayload::new(split_args(quoted[1]), quoted[3]);
            let dir = self.temp_dir.as_ref().expect("temp dir");
            let secondary_host = desktop_host(&self.app_id);
            let cfg = SingleInstanceConfig::new(&self.app_id)
                .unwrap()
                .with_socket_dir(dir.path())
                .with_payload(payload.clone());
            let outcome = SingleInstanceGuard::acquire_or_forward(
                &cfg,
                secondary_host.handle(),
                Arc::new(DummySecondInstanceListener),
            )
            .expect("recovered primary must accept forwarded payload");
            assert_eq!(outcome.status(), SingleInstanceStatus::SecondaryForwarded);
            let rx = self.primary_listener_rx.as_ref().expect("listener rx");
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(3))
                    .expect("listener receives recovered payload"),
                payload
            );
            return;
        }

        if text.starts_with("a WebSingleInstanceCoordinator for app \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let app_id = quoted[1];
            let ttl_ms: u64 = quoted[2]
                .split_whitespace()
                .find_map(|tok| tok.parse().ok())
                .expect("lease ttl ms");
            self.app_id = app_id.to_string();
            self.web_coord = Some(
                WebSingleInstanceCoordinator::new(app_id)
                    .expect("valid web coordinator")
                    .with_lease_ttl_ms(ttl_ms),
            );
            return;
        }

        if text.starts_with("web tab \"tab-a\" acquires the lease at t=") {
            let now_ms: u64 = text.rsplit('=').next().unwrap().parse().unwrap();
            let coord = self.web_coord.as_ref().expect("web coord");
            let host = web_host(&self.app_id);
            let cmd_rx = host.command_receiver();
            let (tx, rx) = flume::bounded(8);
            let guard = coord
                .acquire_at(
                    "tab-a",
                    now_ms,
                    &SecondInstancePayload::new(vec![], "/"),
                    host.handle(),
                    Arc::new(ChannelListener { tx }),
                    true,
                )
                .expect("tab-a acquires web lease");
            self.web_host_a = Some(host);
            self.web_cmd_rx_a = Some(cmd_rx);
            self.web_listener_rx_a = Some(rx);
            self.web_guard_a = Some(guard);
            return;
        }

        if text.starts_with("web tab \"tab-b\" attempts to acquire at t=") {
            let quoted: Vec<&str> = text.split('"').collect();
            let t_part = quoted[2]
                .split_whitespace()
                .find_map(|tok| tok.strip_prefix("t="))
                .unwrap();
            let now_ms: u64 = t_part.parse().unwrap();
            let payload = SecondInstancePayload::new(split_args(quoted[3]), quoted[5]);
            let coord = self.web_coord.as_ref().expect("web coord");
            let host_b = web_host(&self.app_id);
            self.last_web_payload = Some(payload.clone());
            self.last_web_err = coord
                .acquire_at(
                    "tab-b",
                    now_ms,
                    &payload,
                    host_b.handle(),
                    Arc::new(DummySecondInstanceListener),
                    true,
                )
                .err();
            return;
        }

        if text.starts_with("web tab \"tab-a\" renews its lease at t=") {
            let now_ms: u64 = text.rsplit('=').next().unwrap().parse().unwrap();
            let renewed = self
                .web_guard_a
                .as_ref()
                .expect("web guard a")
                .renew(now_ms)
                .expect("renew lease");
            assert!(renewed, "tab-a lease renewal must succeed");
            return;
        }

        if text.starts_with("web tab \"tab-b\" acquires the expired lease at t=") {
            let now_ms: u64 = text.rsplit('=').next().unwrap().parse().unwrap();
            let coord = self.web_coord.as_ref().expect("web coord");
            let host_b = web_host(&self.app_id);
            let guard_b = coord
                .acquire_at(
                    "tab-b",
                    now_ms,
                    &SecondInstancePayload::new(vec![], "/"),
                    host_b.handle(),
                    Arc::new(DummySecondInstanceListener),
                    true,
                )
                .expect("tab-b must take over expired lease");
            self.web_guard_b = Some(guard_b);
            return;
        }

        if text.starts_with("the active web lease belongs to \"")
            || text.starts_with("the active web lease still belongs to \"")
        {
            let quoted: Vec<&str> = text.split('"').collect();
            let expected_id = quoted[1];
            let expected_exp: u64 = quoted[2]
                .split_whitespace()
                .last()
                .unwrap()
                .parse()
                .unwrap();
            let coord = self.web_coord.as_ref().expect("web coord");
            assert_eq!(
                coord.current_lease().unwrap(),
                Some(WebInstanceLease {
                    instance_id: expected_id.to_string(),
                    expires_at_ms: expected_exp,
                })
            );
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_plugin_single_instance_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_single_instance.feature",
    );
    let feature = parse_feature_file(&path);
    let executed =
        run_feature::<SingleInstanceWorld>(&feature, |world, step| world.exec_step(step));
    assert_eq!(
        executed, 5,
        "expected all 5 single-instance BDD scenarios to execute"
    );
}
