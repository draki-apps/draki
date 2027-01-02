//! Executable Gherkin BDD runner for `tests/bdd/specs/plugin_notification.feature`.

use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_notification::{
    NotificationBackend, NotificationError, NotificationPlugin, NotificationRequest,
    NotificationUrgency, PLUGIN_NAME, WebNotificationBackend,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, EngineKind, PluginError, PluginEvent, SystemEvent,
    TargetPlatform,
};

#[derive(Default)]
struct MockNotificationBackend {
    delivered: Mutex<Vec<NotificationRequest>>,
    fail_message: Mutex<Option<String>>,
}

impl MockNotificationBackend {
    fn set_fail(&self, msg: Option<&str>) {
        *self.fail_message.lock().expect("mock notify mutex") = msg.map(str::to_string);
    }

    fn delivered(&self) -> Vec<NotificationRequest> {
        self.delivered.lock().expect("mock notify mutex").clone()
    }
}

impl NotificationBackend for MockNotificationBackend {
    fn send(&self, request: &NotificationRequest) -> Result<(), NotificationError> {
        if let Some(msg) = self.fail_message.lock().expect("mock notify mutex").clone() {
            return Err(NotificationError::DeliveryFailed(msg));
        }
        self.delivered
            .lock()
            .expect("mock notify mutex")
            .push(request.clone());
        Ok(())
    }
}

#[derive(Default)]
struct NotificationWorld {
    built_request: Option<NotificationRequest>,
    last_build_err: Option<NotificationError>,
    mock: Option<Arc<MockNotificationBackend>>,
    host: Option<AppLifecycle>,
    rx: Option<CommandReceiver>,
    pending_bus_events: usize,
    buffered_events: Vec<PluginEvent>,
    web_plugin: Option<NotificationPlugin<WebNotificationBackend>>,
    last_register_result: Option<Result<(), PluginError>>,
}

fn parse_engine(raw: &str) -> EngineKind {
    match raw {
        "Iced" => EngineKind::Iced,
        "Gpui" => EngineKind::Gpui,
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

fn parse_urgency(raw: &str) -> NotificationUrgency {
    match raw {
        "Low" => NotificationUrgency::Low,
        "Normal" => NotificationUrgency::Normal,
        "Critical" => NotificationUrgency::Critical,
        other => panic!("unknown NotificationUrgency `{other}`"),
    }
}

fn error_variant(err: &NotificationError) -> &'static str {
    match err {
        NotificationError::EmptyTitle => "EmptyTitle",
        NotificationError::DeliveryFailed(_) => "DeliveryFailed",
        NotificationError::UnsupportedPlatform => "UnsupportedPlatform",
        NotificationError::InvalidPayload(_) => "InvalidPayload",
    }
}

fn parse_quoted_two<'a>(
    text: &'a str,
    prefix: &str,
    mid: &str,
    suffix: &str,
) -> Option<(&'a str, &'a str)> {
    let rest = text.strip_prefix(prefix)?;
    let (first, rest) = rest.split_once(mid)?;
    let second = rest.strip_suffix(suffix)?;
    Some((first, second))
}

fn parse_full_notification_clause(
    rest: &str,
) -> (&str, &str, &str, &str, u32, NotificationUrgency) {
    // Format: `"<title>", body "<body>", subtitle "<sub >", sound "<snd>", timeout <ms>, and urgency "<urg>"`
    let rest = rest.strip_prefix('"').expect("opening title quote");
    let (title, rest) = rest.split_once("\", body \"").expect("body");
    let (body, rest) = rest.split_once("\", subtitle \"").expect("subtitle");
    let (subtitle, rest) = rest.split_once("\", sound \"").expect("sound");
    let (sound, rest) = rest.split_once("\", timeout ").expect("timeout");
    let (timeout_str, rest) = rest.split_once(", and urgency \"").expect("urgency");
    let urgency_str = rest.strip_suffix('"').expect("closing urgency quote");
    let timeout_ms: u32 = timeout_str.parse().expect("u32 timeout");
    (
        title,
        body,
        subtitle,
        sound,
        timeout_ms,
        parse_urgency(urgency_str),
    )
}

fn execute_step(world: &mut NotificationWorld, step: &Step) {
    let text = step.text.as_str();

    if let Some(rest) = text.strip_prefix("I build a NotificationRequest with title ") {
        let (title, body, subtitle, sound, timeout_ms, urgency) =
            parse_full_notification_clause(rest);
        let req = NotificationRequest::builder(title)
            .body(body)
            .subtitle(subtitle)
            .sound(sound)
            .timeout_ms(timeout_ms)
            .urgency(urgency)
            .build()
            .expect("valid NotificationRequest");
        world.built_request = Some(req);
        return;
    }

    if let Some(rest) = text.strip_prefix("the built notification has title ") {
        let (title, body, subtitle, sound, timeout_ms, urgency) =
            parse_full_notification_clause(rest);
        let req = world
            .built_request
            .as_ref()
            .expect("built_request must exist");
        assert_eq!(req.title(), title);
        assert_eq!(req.body(), Some(body));
        assert_eq!(req.subtitle(), Some(subtitle));
        assert_eq!(req.sound(), Some(sound));
        assert_eq!(req.timeout_ms(), Some(timeout_ms));
        assert_eq!(req.urgency(), urgency);
        return;
    }

    if let Some(token) = text
        .strip_prefix("I attempt to build a NotificationRequest with title \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let raw_title = match token {
            "empty" => "",
            "spaces" => "   ",
            "tabs" => "\t\n  ",
            other => other,
        };
        let err = NotificationRequest::builder(raw_title)
            .build()
            .expect_err("blank title must fail");
        world.last_build_err = Some(err);
        return;
    }

    if let Some(variant) = text
        .strip_prefix("the notification build fails with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let err = world
            .last_build_err
            .as_ref()
            .expect("last_build_err must exist");
        assert_eq!(error_variant(err), variant);
        return;
    }

    if text == "a booted NotificationPlugin host backed by a mock NotificationBackend" {
        let mock = Arc::new(MockNotificationBackend::default());
        let mut host = AppLifecycle::with_target_and_capacity(
            "BddNotify",
            "dev.draki.bdd.notify",
            EngineKind::Iced,
            TargetPlatform::Linux,
            32,
        );
        let rx = host.command_receiver();
        host.register_plugin(NotificationPlugin::with_backend(Arc::clone(&mock)))
            .expect("register notification plugin");
        host.boot().expect("boot notification plugin");
        world.mock = Some(mock);
        world.host = Some(host);
        world.rx = Some(rx);
        return;
    }

    if let Some(kind) = text
        .strip_prefix("the bus dispatches notification \"")
        .and_then(|s| s.strip_suffix("\":"))
    {
        let payload = step
            .docstring
            .as_deref()
            .expect("notification bus command requires docstring");
        world
            .host
            .as_mut()
            .expect("host")
            .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                kind,
                payload,
            )));
        if kind == "send" {
            world.pending_bus_events += 1;
        }
        return;
    }

    if let Some((kind, raw_payload)) = parse_quoted_two(
        text,
        "the bus dispatches notification \"",
        "\" with raw payload \"",
        "\"",
    ) {
        world
            .host
            .as_mut()
            .expect("host")
            .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                kind,
                raw_payload,
            )));
        if kind == "send" {
            world.pending_bus_events += 1;
        }
        return;
    }

    if let Some(msg) = text
        .strip_prefix("the mock notification backend is configured to fail with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        if let Some(rx) = world.rx.as_ref() {
            while world.pending_bus_events > 0 {
                if let Ok(AppCommand::Plugin(ev)) =
                    rx.recv_timeout(std::time::Duration::from_secs(2))
                {
                    world.buffered_events.push(ev);
                    world.pending_bus_events -= 1;
                } else {
                    break;
                }
            }
        }
        world.mock.as_ref().expect("mock").set_fail(Some(msg));
        return;
    }

    if let Some(rest) = text.strip_prefix("the bus dispatches loopback notification events \"") {
        let (lb1, tail) = rest.split_once("\" and \"").expect("lb1 and lb2");
        let (lb2, tail) = tail
            .split_once("\" and foreign plugin event \"")
            .expect("and foreign plugin event");
        let (for_plugin, for_kind) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" / \""))
            .expect("foreign plugin / kind");
        let host = world.host.as_mut().expect("host");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            lb1,
            r#"{"title":"Loopback1"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            lb2,
            r#"{"error":"Loopback2"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            for_plugin,
            for_kind,
            r#"{"title":"Ignored"}"#,
        )));
        return;
    }

    if let Some(expected_title) = text
        .strip_prefix("the mock notification backend delivered 1 notification titled \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let mock = world.mock.as_ref().expect("mock");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while mock.delivered().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let sent = mock.delivered();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].title(), expected_title);
        return;
    }

    if text == "the emitted notification events match:" {
        let rx = world.rx.as_ref().expect("rx");
        let expected = step.table_maps();
        let mut events = std::mem::take(&mut world.buffered_events);
        world.pending_bus_events = 0;
        while events.len() < expected.len() {
            match rx.recv_timeout(std::time::Duration::from_secs(2)) {
                Ok(AppCommand::Plugin(ev)) => events.push(ev),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        events.extend(rx.try_iter().filter_map(|cmd| match cmd {
            AppCommand::Plugin(ev) => Some(ev),
            _ => None,
        }));
        assert_eq!(events.len(), expected.len(), "events: {events:?}");
        for (ev, row) in events.iter().zip(expected.iter()) {
            assert_eq!(ev.plugin, PLUGIN_NAME);
            assert_eq!(ev.kind, row["kind"]);
            let body: serde_json::Value = serde_json::from_str(&ev.payload)
                .expect("notification plugin event payload must be valid JSON");
            match ev.kind.as_str() {
                "delivered" => {
                    assert_eq!(body, serde_json::json!({ "title": row["contains"] }));
                }
                "failed" => {
                    let obj = body
                        .as_object()
                        .expect("failed notification payload must be a JSON object");
                    assert_eq!(obj.len(), 1, "unexpected fields in failed payload: {body}");
                    let err_msg = obj
                        .get("error")
                        .and_then(serde_json::Value::as_str)
                        .expect("failed notification payload must have string `error` field");
                    assert!(
                        err_msg.contains(&row["contains"]),
                        "expected `{}` in error message `{err_msg}`",
                        row["contains"]
                    );
                }
                other => panic!("unexpected notification event kind `{other}`"),
            }
        }
        return;
    }

    if text == "a WebNotificationBackend plugin" {
        world.web_plugin = Some(NotificationPlugin::web());
        return;
    }

    if let Some(rest) = text.strip_prefix("I send web notification titled \"") {
        let (title, tail) = rest.split_once("\" with body \"").expect("title body");
        let (body, urgency_str) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" and urgency \""))
            .expect("body urgency");
        let req = NotificationRequest::builder(title)
            .body(body)
            .urgency(parse_urgency(urgency_str))
            .build()
            .expect("valid web notification");
        world
            .web_plugin
            .as_ref()
            .expect("web_plugin")
            .send(&req)
            .expect("web notification send");
        return;
    }

    if let Some(rest) = text.strip_prefix("WebNotificationBackend recorded ") {
        let plugin = world.web_plugin.as_ref().expect("web_plugin");
        let delivered = plugin.backend().delivered();
        if let Some(titles_csv) = rest
            .strip_prefix("2 notifications with titles \"")
            .and_then(|s| s.strip_suffix('"'))
        {
            let actual: Vec<&str> = delivered.iter().map(NotificationRequest::title).collect();
            let expected: Vec<&str> = titles_csv.split(',').collect();
            assert_eq!(actual, expected);
            return;
        }
        if rest == "0 notifications" {
            assert!(delivered.is_empty());
            return;
        }
    }

    if text == "I clear WebNotificationBackend delivered notifications" {
        world
            .web_plugin
            .as_ref()
            .expect("web_plugin")
            .backend()
            .clear_delivered();
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "I register NotificationPlugin on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let mut host = AppLifecycle::with_target_and_capacity(
            "EngineNotify",
            "dev.draki.notify.engine",
            parse_engine(engine),
            parse_target(target),
            8,
        );
        world.last_register_result =
            Some(host.register_plugin(NotificationPlugin::web()).map(|_| ()));
        return;
    }

    if text == "notification plugin registration result is \"ok\"" {
        world
            .last_register_result
            .take()
            .expect("register result")
            .expect("notification plugin supports ALL_ENGINES");
        return;
    }

    panic!("unrecognized BDD step at line {}: {}", step.line, step.text);
}

#[test]
fn bdd_plugin_notification_feature() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_notification.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<NotificationWorld>(&feature, execute_step);
    assert_eq!(executed, 12);
}
