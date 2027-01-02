//! Executable BDD runner for `tests/bdd/specs/plugin_deep_link.feature`.

use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_deep_link::{
    DeepLinkConfig, DeepLinkError, DeepLinkListener, DeepLinkPlugin, DeepLinkUrl, EVENT_OPENED,
    PLUGIN_NAME, parse_web_location, validate_scheme,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, DrakiPlugin, EngineKind,
    Location, PluginBundleMetadata, PluginEvent, SystemEvent, TargetPlatform,
};

#[derive(Clone, Default)]
struct RecordingListener {
    received: Arc<Mutex<Vec<DeepLinkUrl>>>,
}

impl RecordingListener {
    fn snapshot(&self) -> Vec<DeepLinkUrl> {
        self.received
            .lock()
            .expect("recording listener mutex poisoned")
            .clone()
    }
}

impl DeepLinkListener for RecordingListener {
    fn on_deep_link(&self, url: &DeepLinkUrl) {
        self.received
            .lock()
            .expect("recording listener mutex poisoned")
            .push(url.clone());
    }
}

#[derive(Default)]
struct DeepLinkWorld {
    schemes: Vec<String>,
    initial_args: Vec<String>,
    web_location: Option<String>,
    engine: Option<EngineKind>,
    target: Option<TargetPlatform>,
    listener: RecordingListener,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    bundle_meta: Option<PluginBundleMetadata>,
}

impl DeepLinkWorld {
    fn exec_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        match text {
            "DeepLinkConfig rejects an empty scheme list with EmptySchemes" => {
                let err = DeepLinkConfig::new(Vec::<String>::new()).unwrap_err();
                assert_eq!(err, DeepLinkError::EmptySchemes);
                return;
            }
            "validate_scheme rejects invalid or default-blocked schemes:" => {
                for raw in step.table_column("scheme") {
                    let err = validate_scheme(&raw, false)
                        .expect_err(&format!("scheme `{raw}` must be rejected"));
                    assert!(matches!(err, DeepLinkError::InvalidScheme { .. }));
                }
                return;
            }
            "initial launch args:" => {
                self.initial_args = step.table_column("arg");
                return;
            }
            "the deep-link lifecycle boots" => {
                let engine = self.engine.unwrap_or(EngineKind::Iced);
                let target = self.target.unwrap_or(TargetPlatform::Macos);
                let mut host = AppLifecycle::with_target_and_capacity(
                    "DeepLinkBdd",
                    "dev.draki.deeplink.bdd",
                    engine,
                    target,
                    32,
                );
                let rx = host.command_receiver();
                self.listener = RecordingListener::default();
                let mut plugin = DeepLinkPlugin::new(&self.schemes)
                    .expect("valid schemes")
                    .with_initial_args(self.initial_args.clone())
                    .with_listener(self.listener.clone())
                    .with_route_mapper(|url: &DeepLinkUrl| {
                        if let Some(host_seg) = url.host.as_deref() {
                            Some(format!("/{host_seg}{}", url.path))
                        } else {
                            Some(url.path.clone())
                        }
                    });
                if let Some(loc) = &self.web_location {
                    plugin = plugin.with_web_location(loc.clone());
                }
                host.register_plugin(plugin)
                    .expect("register DeepLinkPlugin");
                host.boot().expect("boot DeepLinkPlugin");
                self.host = Some(host);
                self.cmd_rx = Some(rx);
                return;
            }
            "a single-instance \"second-instance\" event arrives with args:" => {
                let args = step.table_column("arg");
                let payload = serde_json::json!({ "args": args, "cwd": "/tmp" }).to_string();
                self.host
                    .as_mut()
                    .expect("host")
                    .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                        "single-instance",
                        "second-instance",
                        payload,
                    )));
                return;
            }
            "malformed and unrelated single-instance events arrive" => {
                let host = self.host.as_mut().expect("host");
                host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    "single-instance",
                    "second-instance",
                    "{not-json",
                )));
                host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    "single-instance",
                    "other-kind",
                    r#"{"args":["draki://ignored-kind"]}"#,
                )));
                host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    "unrelated",
                    "second-instance",
                    r#"{"args":["draki://ignored-plugin"]}"#,
                )));
                return;
            }
            "DeepLinkListener observed 3 deep links in order and no extra commands remain" => {
                let rx = self.cmd_rx.as_ref().expect("cmd_rx");
                assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
                let observed = self.listener.snapshot();
                assert_eq!(observed.len(), 3);
                assert_eq!(observed[0].raw, "draki://docs/intro");
                assert_eq!(observed[1].raw, "draki://notes/99?mode=preview");
                assert_eq!(observed[2].raw, "draki://projects/alpha");
                return;
            }
            "parse_web_location extracts query and hash routes while rejecting disallowed schemes:" =>
            {
                let schemes = vec!["draki".to_string(), "drakimark".to_string()];
                for row in step.table_maps() {
                    let href = &row["href"];
                    let matched: bool = row["matched"].parse().unwrap();
                    let parsed = parse_web_location(href, &schemes);
                    if matched {
                        let ev = parsed.unwrap_or_else(|| panic!("expected match for `{href}`"));
                        assert_eq!(ev.scheme, row["expected_scheme"]);
                        assert_eq!(ev.path, row["expected_path"]);
                    } else {
                        assert_eq!(parsed, None, "expected None for `{href}`");
                    }
                }
                return;
            }
            _ => {}
        }

        if text.starts_with("validate_scheme normalizes \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            assert_eq!(validate_scheme(quoted[1], false).unwrap(), quoted[3]);
            assert_eq!(validate_scheme(quoted[5], false).unwrap(), quoted[7]);
            return;
        }

        if text.starts_with("DeepLinkConfig deduplicates schemes \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let input: Vec<&str> = quoted[1].split(',').collect();
            let expected: Vec<String> = quoted[3].split(',').map(str::to_string).collect();
            let cfg = DeepLinkConfig::new(input).unwrap();
            assert_eq!(cfg.schemes(), expected.as_slice());
            return;
        }

        if text.starts_with("DeepLinkConfig with_http_policy allows \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let scheme = quoted[1];
            let url_raw = quoted[3];
            let cfg = DeepLinkConfig::with_http_policy([scheme], true).unwrap();
            let plugin = DeepLinkPlugin::from_config(cfg);
            let parsed = plugin
                .parse_url(url_raw)
                .expect("allowed https URL must parse");
            assert_eq!(parsed.scheme, scheme.to_ascii_lowercase());
            assert_eq!(parsed.query_param("v"), Some("2"));
            assert_eq!(parsed.fragment.as_deref(), Some("install"));
            return;
        }

        if text.starts_with("a desktop lifecycle with DeepLinkPlugin for scheme \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            self.schemes = vec![quoted[1].to_string()];
            self.engine = Some(EngineKind::Iced);
            self.target = Some(TargetPlatform::Macos);
            return;
        }

        if text.starts_with("a web lifecycle on engine \"Gpui\" and target \"Wasm\" with DeepLinkPlugin and web location \"")
        {
            let quoted: Vec<&str> = text.split('"').collect();
            self.schemes = vec!["draki".to_string()];
            self.engine = Some(EngineKind::Gpui);
            self.target = Some(TargetPlatform::Wasm);
            self.web_location = Some(quoted[5].to_string());
            return;
        }

        if text.starts_with("AppHandle receives deep-link opened \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let expected_raw = quoted[1];
            let expected_route = quoted[3];
            let rx = self.cmd_rx.as_ref().expect("cmd_rx");
            match rx.try_recv().expect("expected deep-link opened event") {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, EVENT_OPENED);
                    let decoded: DeepLinkUrl = serde_json::from_str(&payload).unwrap();
                    assert_eq!(decoded.raw, expected_raw);
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
            assert_eq!(
                rx.try_recv().expect("expected Navigate command"),
                AppCommand::Navigate(Location::parse(expected_route))
            );
            return;
        }

        if text.starts_with("AppHandle receives deep-link opened path \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let expected_path = quoted[1];
            let (q_key, q_val) = quoted[3].split_once('=').unwrap();
            let expected_route = quoted[5];
            let rx = self.cmd_rx.as_ref().expect("cmd_rx");
            match rx.try_recv().expect("expected web deep-link opened event") {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, EVENT_OPENED);
                    let decoded: DeepLinkUrl = serde_json::from_str(&payload).unwrap();
                    assert_eq!(decoded.path, expected_path);
                    assert_eq!(decoded.query_param(q_key), Some(q_val));
                }
                other => panic!("expected AppCommand::Plugin, got {other:?}"),
            }
            assert_eq!(
                rx.try_recv().expect("expected Navigate command"),
                AppCommand::Navigate(Location::parse(expected_route))
            );
            assert_eq!(self.listener.snapshot().len(), 1);
            return;
        }

        if let Some(rest) =
            text.strip_prefix("I inspect bundle metadata for DeepLinkPlugin schemes \"")
            && let Some(schemes_raw) = rest.strip_suffix('"')
        {
            let schemes: Vec<&str> = schemes_raw.split(',').collect();
            let plugin = DeepLinkPlugin::new(schemes).unwrap();
            self.bundle_meta = Some(plugin.bundle_metadata());
            return;
        }

        if let Some(rest) = text.strip_prefix("macos_url_schemes equals \"")
            && let Some(raw) = rest.strip_suffix('"')
        {
            let expected: Vec<String> = raw.split(',').map(str::to_string).collect();
            assert_eq!(
                self.bundle_meta.as_ref().unwrap().macos_url_schemes,
                expected
            );
            return;
        }

        if let Some(rest) = text.strip_prefix("linux_mime_types equals \"")
            && let Some(raw) = rest.strip_suffix('"')
        {
            let expected: Vec<String> = raw.split(',').map(str::to_string).collect();
            assert_eq!(
                self.bundle_meta.as_ref().unwrap().linux_mime_types,
                expected
            );
            return;
        }

        if let Some(rest) = text.strip_prefix("windows_url_schemes equals \"")
            && let Some(raw) = rest.strip_suffix('"')
        {
            let expected: Vec<String> = raw.split(',').map(str::to_string).collect();
            assert_eq!(
                self.bundle_meta.as_ref().unwrap().windows_url_schemes,
                expected
            );
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_plugin_deep_link_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_deep_link.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<DeepLinkWorld>(&feature, |world, step| world.exec_step(step));
    assert_eq!(
        executed, 4,
        "expected all 4 deep-link BDD scenarios to execute"
    );
}
