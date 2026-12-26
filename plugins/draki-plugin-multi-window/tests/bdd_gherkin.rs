//! Executable Gherkin BDD runner for `tests/bdd/specs/plugin_multi_window.feature`.

use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_multi_window::{
    ClosePolicy, MultiWindowConfig, MultiWindowError, MultiWindowEvent, MultiWindowEventListener,
    MultiWindowPlugin, PLUGIN_NAME, WebMultiWindowBridge, WebPopupRecord, WindowMessage,
    WindowRegistry, validate_label, validate_route, validate_secondary_label,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, EngineKind, Location,
    PluginError, PluginEvent, SystemEvent, TargetPlatform, WindowCommand, WindowHandleRef,
    WindowOpenOptions,
};

struct EventLog(Arc<Mutex<Vec<MultiWindowEvent>>>);

impl MultiWindowEventListener for EventLog {
    fn on_window_event(&self, event: &MultiWindowEvent) {
        self.0
            .lock()
            .expect("bdd event log mutex poisoned")
            .push(event.clone());
    }
}

#[derive(Default)]
struct MultiWindowWorld {
    pending_config: Option<MultiWindowConfig>,
    host: Option<AppLifecycle>,
    rx: Option<CommandReceiver>,
    registry: Option<WindowRegistry>,
    events: Arc<Mutex<Vec<MultiWindowEvent>>>,
    drained: Vec<AppCommand>,
    exit_emitted: bool,
    secondary_close_emitted: bool,
    validation_verified: bool,
    bridge: Option<WebMultiWindowBridge>,
    last_popup: Option<WebPopupRecord>,
    last_bridge_err: Option<MultiWindowError>,
    last_register_result: Option<Result<(), PluginError>>,
}

impl MultiWindowWorld {
    fn collect_pending(&mut self) {
        if let Some(rx) = &self.rx {
            for cmd in rx.try_iter() {
                if matches!(cmd, AppCommand::Exit) {
                    self.exit_emitted = true;
                }
                if matches!(
                    &cmd,
                    AppCommand::Window(WindowCommand::Target {
                        label,
                        command,
                    }) if label != "main" && matches!(**command, WindowCommand::Close)
                ) {
                    self.secondary_close_emitted = true;
                }
                self.drained.push(cmd);
            }
        }
    }
}

fn parse_engine(raw: &str) -> EngineKind {
    match raw {
        "Iced" => EngineKind::Iced,
        "Gpui" => EngineKind::Gpui,
        "Web" => EngineKind::Web,
        "Tui" => EngineKind::Tui,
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

fn parse_policy(raw: &str) -> ClosePolicy {
    match raw {
        "ExitOnPrimaryClose" => ClosePolicy::ExitOnPrimaryClose,
        "ExitWhenAllClosed" => ClosePolicy::ExitWhenAllClosed,
        "KeepAlive" => ClosePolicy::KeepAlive,
        other => panic!("unknown close policy `{other}`"),
    }
}

fn parse_size(raw: &str) -> (f32, f32) {
    let (w, h) = raw
        .split_once('x')
        .unwrap_or_else(|| panic!("invalid size `{raw}`"));
    (
        w.parse::<f32>().expect("width"),
        h.parse::<f32>().expect("height"),
    )
}

fn parse_pos(raw: &str) -> (f32, f32) {
    let (x, y) = raw
        .split_once(',')
        .unwrap_or_else(|| panic!("invalid pos `{raw}`"));
    (
        x.parse::<f32>().expect("x"),
        y.parse::<f32>().expect("y"),
    )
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

fn error_variant(err: &MultiWindowError) -> &'static str {
    match err {
        MultiWindowError::InvalidLabel { .. } => "InvalidLabel",
        MultiWindowError::ReservedPrimaryLabel => "ReservedPrimaryLabel",
        MultiWindowError::InvalidRoute { .. } => "InvalidRoute",
        MultiWindowError::InvalidDimensions { .. } => "InvalidDimensions",
        MultiWindowError::InvalidPosition { .. } => "InvalidPosition",
        MultiWindowError::IncompletePosition => "IncompletePosition",
        MultiWindowError::InvalidMinSize { .. } => "InvalidMinSize",
        MultiWindowError::InvalidMaxWindows { .. } => "InvalidMaxWindows",
        MultiWindowError::DuplicateWindow { .. } => "DuplicateWindow",
        MultiWindowError::WindowNotFound { .. } => "WindowNotFound",
        MultiWindowError::MaxWindowsReached { .. } => "MaxWindowsReached",
        MultiWindowError::InvalidTopic { .. } => "InvalidTopic",
        MultiWindowError::NotBooted => "NotBooted",
        MultiWindowError::InvalidPayload(_) => "InvalidPayload",
        MultiWindowError::CommandDispatch(_) => "CommandDispatch",
        MultiWindowError::WebBridge(_) => "WebBridge",
    }
}

fn boot_host(world: &mut MultiWindowWorld, config: MultiWindowConfig, engine: EngineKind, target: TargetPlatform) {
    let plugin = MultiWindowPlugin::with_config(config)
        .expect("valid multi-window config")
        .with_listener(Arc::new(EventLog(Arc::clone(&world.events))));
    let registry = plugin.registry();
    let mut host = AppLifecycle::with_target_and_capacity(
        "BddMultiWindow",
        "dev.draki.bdd.multi",
        engine,
        target,
        64,
    );
    let rx = host.command_receiver();
    host.register_plugin(plugin)
        .expect("register multi-window plugin");
    host.boot().expect("boot multi-window host");
    world.registry = Some(registry);
    world.host = Some(host);
    world.rx = Some(rx);
}

fn execute_step(world: &mut MultiWindowWorld, step: &Step) {
    let text = step.text.as_str();

    if let Some(rest) =
        text.strip_prefix("a MultiWindowPlugin configured with max_windows ")
    {
        let (max_str, tail) = rest
            .split_once(" and initial secondary window \"")
            .expect("max_windows clause");
        let (label, tail) = tail.split_once("\" on \"").expect("label on route");
        let (route, tail) = tail.split_once("\" titled \"").expect("route titled");
        let (title, size_str) = tail.split_once("\" sized ").expect("title sized");
        let max_windows: usize = max_str.parse().expect("max_windows");
        let (w, h) = parse_size(size_str);
        world.pending_config = Some(
            MultiWindowConfig::new()
                .with_max_windows(max_windows)
                .with_initial_window(
                    WindowOpenOptions::new(label)
                        .route(route)
                        .title(title)
                        .size(w, h),
                ),
        );
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "the multi-window host boots on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let cfg = world.pending_config.take().unwrap_or_default();
        boot_host(world, cfg, parse_engine(engine), parse_target(target));
        return;
    }

    if let Some((w1, w2)) =
        parse_quoted_two(text, "windows \"", "\" and \"", "\" report ready")
    {
        let host = world.host.as_mut().expect("host must exist");
        host.notify_window_ready(&WindowHandleRef::headless(w1))
            .expect("first window ready");
        host.notify_window_ready(&WindowHandleRef::headless(w2))
            .expect("second window ready");
        return;
    }

    if let Some((label, route)) = parse_quoted_two(
        text,
        "the runtime received an Open window command for \"",
        "\" on \"",
        "\"",
    ) {
        world.collect_pending();
        let found = world.drained.iter().any(|cmd| {
            matches!(
                cmd,
                AppCommand::Window(WindowCommand::Open(opts))
                    if opts.label == label && opts.route == route
            )
        });
        assert!(
            found,
            "expected Open command for `{label}` on `{route}`, got {:?}",
            world.drained
        );
        return;
    }

    if let Some(expected_csv) = text
        .strip_prefix("the registry tracks labels \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let expected: Vec<String> = expected_csv.split(',').map(str::to_string).collect();
        let actual = world
            .registry
            .as_ref()
            .expect("registry must exist")
            .labels();
        assert_eq!(actual, expected);
        return;
    }

    if let Some((w1, w2)) = parse_quoted_two(
        text,
        "window \"",
        "\" is marked ready and window \"",
        "\" is marked ready",
    ) {
        let reg = world.registry.as_ref().expect("registry must exist");
        assert!(reg.get(w1).expect("w1 info").ready);
        assert!(reg.get(w2).expect("w2 info").ready);
        return;
    }

    if text == "the listener recorded multi-window events:" {
        let recorded = world.events.lock().expect("events mutex poisoned").clone();
        let actual: Vec<(String, String, String)> = recorded
            .into_iter()
            .map(|ev| match ev {
                MultiWindowEvent::Opened { label, route } => {
                    ("opened".to_string(), label, route)
                }
                MultiWindowEvent::Ready { label } => ("ready".to_string(), label, String::new()),
                MultiWindowEvent::Closed { label } => ("closed".to_string(), label, String::new()),
                MultiWindowEvent::Focused { label } => {
                    ("focused".to_string(), label, String::new())
                }
                MultiWindowEvent::Navigated { label, route } => {
                    ("navigated".to_string(), label, route)
                }
                MultiWindowEvent::TitleChanged { label, title } => {
                    ("title_changed".to_string(), label, title)
                }
                MultiWindowEvent::Message(msg) => ("message".to_string(), msg.from, msg.topic),
            })
            .collect();
        let expected: Vec<(String, String, String)> = step
            .table_maps()
            .into_iter()
            .map(|r| (r["kind"].clone(), r["label"].clone(), r["detail"].clone()))
            .collect();
        assert_eq!(actual, expected);
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "a booted default MultiWindowPlugin host on engine \"",
        "\" and target \"",
        "\"",
    ) {
        boot_host(
            world,
            MultiWindowConfig::default(),
            parse_engine(engine),
            parse_target(target),
        );
        return;
    }

    if let Some(kind) = text
        .strip_prefix("the bus receives multi-window command \"")
        .and_then(|s| s.strip_suffix("\":"))
    {
        let payload = step
            .docstring
            .as_deref()
            .expect("multi-window bus command requires docstring payload");
        let host = world.host.as_mut().expect("host must exist");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            kind,
            payload,
        )));
        return;
    }

    if let Some((kind, payload)) = parse_quoted_two(
        text,
        "the bus receives multi-window command \"",
        "\" with payload \"",
        "\"",
    ) {
        let host = world.host.as_mut().expect("host must exist");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            kind,
            payload,
        )));
        return;
    }

    if let Some(rest) = text.strip_prefix("the runtime emits plugin event \"") {
        let (plugin_name, tail) = rest.split_once("\" / \"").expect("plugin / kind");
        let (kind, expected_value) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" with JSON string \""))
            .expect("kind with JSON string");
        world.collect_pending();
        let expected_payload = serde_json::to_string(expected_value).expect("json string");
        let matched = world.drained.iter().any(|cmd| {
            matches!(
                cmd,
                AppCommand::Plugin(ev)
                    if ev.plugin == plugin_name
                        && ev.kind == kind
                        && ev.payload == expected_payload
            )
        });
        assert!(
            matched,
            "expected plugin event {plugin_name}/{kind} payload={expected_payload}, got {:?}",
            world.drained
        );
        return;
    }

    if text == "pending commands are cleared" {
        world.collect_pending();
        world.drained.clear();
        return;
    }

    if let Some(rest) = text.strip_prefix("the runtime emitted message from \"") {
        let (from, tail) = rest.split_once("\" to \"").expect("from to");
        let (to, tail) = tail.split_once("\" on topic \"").expect("to on topic");
        let (topic, payload) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" with payload \""))
            .expect("topic with payload");
        world.collect_pending();
        let expected = WindowMessage {
            from: from.to_string(),
            to: Some(to.to_string()),
            topic: topic.to_string(),
            payload: payload.to_string(),
        };
        let found = world.drained.iter().any(|cmd| match cmd {
            AppCommand::Plugin(ev) if ev.plugin == PLUGIN_NAME && ev.kind == "message" => {
                serde_json::from_str::<WindowMessage>(&ev.payload)
                    .map(|msg| msg == expected)
                    .unwrap_or(false)
            }
            _ => false,
        });
        assert!(found, "expected targeted message {expected:?} in {:?}", world.drained);
        return;
    }

    if let Some(rest) = text.strip_prefix("the runtime emitted broadcast from \"") {
        let (from, tail) = rest.split_once("\" on topic \"").expect("from on topic");
        let (topic, payload) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" with payload \""))
            .expect("topic with payload");
        world.collect_pending();
        let expected = WindowMessage {
            from: from.to_string(),
            to: None,
            topic: topic.to_string(),
            payload: payload.to_string(),
        };
        let found = world.drained.iter().any(|cmd| match cmd {
            AppCommand::Plugin(ev) if ev.plugin == PLUGIN_NAME && ev.kind == "message" => {
                serde_json::from_str::<WindowMessage>(&ev.payload)
                    .map(|msg| msg == expected)
                    .unwrap_or(false)
            }
            _ => false,
        });
        assert!(found, "expected broadcast {expected:?} in {:?}", world.drained);
        return;
    }

    if let Some(needle) = text
        .strip_prefix("the runtime emitted error containing \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        world.collect_pending();
        let found = world.drained.iter().any(|cmd| {
            matches!(
                cmd,
                AppCommand::Plugin(ev)
                    if ev.plugin == PLUGIN_NAME && ev.kind == "error" && ev.payload.contains(needle)
            )
        });
        assert!(
            found,
            "expected error event containing `{needle}`, got {:?}",
            world.drained
        );
        return;
    }

    if let Some((route, label)) = parse_quoted_two(
        text,
        "the runtime received Focus and NavigateWindow \"",
        "\" for \"",
        "\"",
    ) {
        world.collect_pending();
        let has_focus = world.drained.contains(&AppCommand::Window(
            WindowCommand::for_window(label, WindowCommand::Focus),
        ));
        let has_nav = world.drained.contains(&AppCommand::Window(
            WindowCommand::NavigateWindow {
                label: label.to_string(),
                location: Location::parse(route),
            },
        ));
        assert!(
            has_focus && has_nav,
            "expected Focus + NavigateWindow `{route}` for `{label}`, got {:?}",
            world.drained
        );
        return;
    }

    if let Some(rest) = text.strip_prefix("registry metadata for \"") {
        let (label, tail) = rest.split_once("\" reflects route \"").expect("label route");
        let (route, tail) = tail.split_once("\", title \"").expect("title");
        let (title, tail) = tail.split_once("\", size ").expect("size");
        let (size_str, tail) = tail.split_once(", position ").expect("position");
        let (pos_str, tail) = tail.split_once(", and always_on_top \"").expect("always_on_top");
        let aot_str = tail.strip_suffix('"').expect("closing quote");
        let (w, h) = parse_size(size_str);
        let (x, y) = parse_pos(pos_str);
        let aot: bool = aot_str.parse().expect("bool");
        let info = world
            .registry
            .as_ref()
            .expect("registry")
            .get(label)
            .expect("window must exist");
        assert_eq!(info.route, route);
        assert_eq!(info.title.as_deref(), Some(title));
        assert_eq!((info.width, info.height), (w, h));
        assert_eq!((info.x, info.y), (Some(x), Some(y)));
        assert_eq!(info.always_on_top, aot);
        return;
    }

    if let Some((label, route)) =
        parse_quoted_two(text, "registry route for \"", "\" equals \"", "\"")
    {
        let info = world
            .registry
            .as_ref()
            .expect("registry")
            .get(label)
            .expect("window must exist");
        assert_eq!(info.route, route);
        return;
    }

    if let Some(label) = text
        .strip_prefix("the runtime received Focus only for \"")
        .and_then(|s| s.strip_suffix("\" without NavigateWindow"))
    {
        world.collect_pending();
        let has_focus = world.drained.contains(&AppCommand::Window(
            WindowCommand::for_window(label, WindowCommand::Focus),
        ));
        let has_nav = world
            .drained
            .iter()
            .any(|c| matches!(c, AppCommand::Window(WindowCommand::NavigateWindow { .. })));
        assert!(has_focus, "expected Focus for `{label}`");
        assert!(!has_nav, "expected no NavigateWindow, got {:?}", world.drained);
        return;
    }

    if let Some((policy, label)) = parse_quoted_two(
        text,
        "a booted MultiWindowPlugin host with close policy \"",
        "\" and initial secondary window \"",
        "\"",
    ) {
        let cfg = MultiWindowConfig::new()
            .with_close_policy(parse_policy(policy))
            .with_initial_window(WindowOpenOptions::new(label).route(format!("/{label}")));
        boot_host(world, cfg, EngineKind::Iced, TargetPlatform::Linux);
        // Drain initial Open command.
        world.collect_pending();
        world.drained.clear();
        return;
    }

    if let Some(label) = text
        .strip_prefix("window \"")
        .and_then(|s| s.strip_suffix("\" closes"))
    {
        world
            .host
            .as_mut()
            .expect("host must exist")
            .dispatch_event(&SystemEvent::WindowClosed {
                window_id: label.to_string(),
            });
        world.collect_pending();
        return;
    }

    if let Some((exit_str, sec_str)) = parse_quoted_two(
        text,
        "exit command emitted so far is \"",
        "\" and secondary close emitted is \"",
        "\"",
    ) {
        assert_eq!(world.exit_emitted, exit_str.parse::<bool>().expect("bool"));
        assert_eq!(
            world.secondary_close_emitted,
            sec_str.parse::<bool>().expect("bool")
        );
        return;
    }

    if let Some(exit_str) = text
        .strip_prefix("exit command emitted so far is \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        assert_eq!(world.exit_emitted, exit_str.parse::<bool>().expect("bool"));
        return;
    }

    if text == "I validate multi-window rules:" {
        for row in step.table_maps() {
            let err = match row["check"].as_str() {
                "reserved_primary_label" => {
                    validate_secondary_label("main").expect_err("reserved main")
                }
                "invalid_label_space" => validate_label("bad label").expect_err("space in label"),
                "invalid_label_slash" => validate_label("a/b").expect_err("slash in label"),
                "invalid_route_no_slash" => {
                    validate_route("settings").expect_err("route missing slash")
                }
                "max_windows_reached" => MultiWindowPlugin::with_config(
                    MultiWindowConfig::new()
                        .with_max_windows(2)
                        .with_initial_window(WindowOpenOptions::new("a"))
                        .with_initial_window(WindowOpenOptions::new("b")),
                )
                .err()
                .expect("over max_windows"),
                "duplicate_window" => MultiWindowPlugin::with_config(
                    MultiWindowConfig::new()
                        .with_initial_window(WindowOpenOptions::new("dup"))
                        .with_initial_window(WindowOpenOptions::new("dup")),
                )
                .err()
                .expect("duplicate initial window"),
                other => panic!("unknown validation check `{other}`"),
            };
            assert_eq!(error_variant(&err), row["expected_error"].as_str());
        }
        world.validation_verified = true;
        return;
    }

    if text == "every multi-window validation check matched its expected error variant" {
        assert!(world.validation_verified);
        return;
    }

    if text == "the bus receives loopback and foreign events:" {
        let host = world.host.as_mut().expect("host must exist");
        for row in step.table_maps() {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                row["plugin"].as_str(),
                row["kind"].as_str(),
                row["payload"].as_str(),
            )));
        }
        return;
    }

    if text == "no commands are emitted to the runtime" {
        let rx = world.rx.as_ref().expect("rx must exist");
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
        return;
    }

    if let Some(channel) = text
        .strip_prefix("a WebMultiWindowBridge configured with channel \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        world.bridge = Some(
            WebMultiWindowBridge::new()
                .with_channel_name(channel)
                .expect("valid channel name"),
        );
        return;
    }

    if let Some(rest) = text.strip_prefix("I open a web popup \"") {
        let (label, tail) = rest.split_once("\" on \"").expect("label on route");
        let (route, tail) = tail.split_once("\" sized ").expect("route sized");
        let (size_str, pos_str) = tail.split_once(" at ").expect("size at pos");
        let (w, h) = parse_size(size_str);
        let (x, y) = parse_pos(pos_str);
        let opts = WindowOpenOptions::new(label)
            .route(route)
            .size(w, h)
            .position(x, y);
        let record = world
            .bridge
            .as_ref()
            .expect("bridge must exist")
            .open_popup(&opts)
            .expect("open web popup");
        world.last_popup = Some(record);
        return;
    }

    if let Some((url, features)) = parse_quoted_two(
        text,
        "the recorded web popup has url \"",
        "\" and features \"",
        "\"",
    ) {
        let record = world.last_popup.as_ref().expect("popup record must exist");
        assert_eq!(record.url, url);
        assert_eq!(record.features, features);
        let popups = world
            .bridge
            .as_ref()
            .expect("bridge must exist")
            .opened_popups();
        assert_eq!(popups, vec![record.clone()]);
        return;
    }

    if let Some(rest) = text.strip_prefix("I post a web cross-window message from \"") {
        let (from, tail) = rest.split_once("\" to \"").expect("from to");
        let (to, tail) = tail.split_once("\" on topic \"").expect("to on topic");
        let (topic, payload) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" with payload \""))
            .expect("topic with payload");
        let msg = WindowMessage {
            from: from.to_string(),
            to: Some(to.to_string()),
            topic: topic.to_string(),
            payload: payload.to_string(),
        };
        world
            .bridge
            .as_ref()
            .expect("bridge must exist")
            .post_message(&msg)
            .expect("post web message");
        return;
    }

    if let Some(channel) = text
        .strip_prefix("the bridge recorded 1 posted message on channel \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let posted = world
            .bridge
            .as_ref()
            .expect("bridge must exist")
            .posted_messages();
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0].0, channel);
        return;
    }

    if let Some(label) = text
        .strip_prefix("I attempt to open a web popup with reserved label \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let err = world
            .bridge
            .as_ref()
            .expect("bridge must exist")
            .open_popup(&WindowOpenOptions::new(label))
            .expect_err("reserved label must fail");
        world.last_bridge_err = Some(err);
        return;
    }

    if text == "I attempt to post a message on an unconfigured WebMultiWindowBridge" {
        let bare = WebMultiWindowBridge::new();
        let msg = WindowMessage {
            from: "main".to_string(),
            to: None,
            topic: "ping".to_string(),
            payload: String::new(),
        };
        let err = bare
            .post_message(&msg)
            .expect_err("unconfigured channel must fail");
        world.last_bridge_err = Some(err);
        return;
    }

    if let Some(expected_variant) = text
        .strip_prefix("the last bridge operation failed with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let err = world
            .last_bridge_err
            .as_ref()
            .expect("last_bridge_err must exist");
        assert_eq!(error_variant(err), expected_variant);
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "I register MultiWindowPlugin on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let mut host = AppLifecycle::with_target_and_capacity(
            "EngineCheck",
            "dev.draki.multi.engine",
            parse_engine(engine),
            parse_target(target),
            8,
        );
        world.last_register_result =
            Some(host.register_plugin(MultiWindowPlugin::new()).map(|_| ()));
        return;
    }

    if let Some(outcome) = text
        .strip_prefix("multi-window plugin registration result is \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let res = world
            .last_register_result
            .take()
            .expect("register result must exist");
        match outcome {
            "ok" => res.expect("registration should succeed"),
            "UnsupportedEngine" => {
                assert!(matches!(
                    res,
                    Err(PluginError::UnsupportedEngine {
                        plugin: PLUGIN_NAME,
                        engine: EngineKind::Tui,
                    })
                ));
            }
            other => panic!("unknown registration outcome `{other}`"),
        }
        return;
    }

    panic!("unrecognized BDD step at line {}: {}", step.line, step.text);
}

#[test]
fn bdd_plugin_multi_window_feature() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_multi_window.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<MultiWindowWorld>(&feature, execute_step);
    assert_eq!(executed, 14);
}
