//! Executable Gherkin BDD runner for `tests/bdd/specs/plugin_opener.feature`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_opener::{AllowedSchemes, OpenerBackend, OpenerError, OpenerPlugin, WebOpener};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, EngineKind, PluginError, PluginEvent, SystemEvent,
    TargetPlatform,
};
use tempfile::TempDir;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordedAction {
    Url(String),
    Path(PathBuf),
    Reveal(PathBuf),
}

#[derive(Default)]
struct MockOpenerBackend {
    actions: Mutex<Vec<RecordedAction>>,
    next_error: Mutex<Option<String>>,
}

impl MockOpenerBackend {
    fn actions(&self) -> Vec<RecordedAction> {
        self.actions.lock().expect("mock opener mutex").clone()
    }

    fn set_next_error(&self, error: Option<&str>) {
        *self.next_error.lock().expect("mock opener mutex") = error.map(str::to_string);
    }

    fn check_error(&self, target: String) -> Result<(), OpenerError> {
        let maybe_err = self.next_error.lock().expect("mock opener mutex").clone();
        if let Some(message) = maybe_err {
            return Err(OpenerError::ExecutionFailed { target, message });
        }
        Ok(())
    }
}

impl OpenerBackend for MockOpenerBackend {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
        self.check_error(url.to_string())?;
        self.actions
            .lock()
            .expect("mock opener mutex")
            .push(RecordedAction::Url(url.to_string()));
        Ok(())
    }

    fn open_path(&self, path: &Path) -> Result<(), OpenerError> {
        self.check_error(path.display().to_string())?;
        self.actions
            .lock()
            .expect("mock opener mutex")
            .push(RecordedAction::Path(path.to_path_buf()));
        Ok(())
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError> {
        self.check_error(path.display().to_string())?;
        self.actions
            .lock()
            .expect("mock opener mutex")
            .push(RecordedAction::Reveal(path.to_path_buf()));
        Ok(())
    }
}

#[derive(Default)]
struct OpenerWorld {
    mock: Option<Arc<MockOpenerBackend>>,
    plugin: Option<OpenerPlugin<Arc<MockOpenerBackend>>>,
    web_plugin: Option<OpenerPlugin<WebOpener>>,
    host: Option<AppLifecycle>,
    rx: Option<CommandReceiver>,
    temp_dir: Option<TempDir>,
    existing_file: Option<PathBuf>,
    missing_file: Option<PathBuf>,
    last_result: Option<Result<(), OpenerError>>,
    last_register_result: Option<Result<(), PluginError>>,
    pending_bus_events: usize,
    buffered_events: Vec<PluginEvent>,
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

fn error_variant(err: &OpenerError) -> &'static str {
    match err {
        OpenerError::InvalidUrl { .. } => "InvalidUrl",
        OpenerError::BlockedScheme { .. } => "BlockedScheme",
        OpenerError::PathNotFound { .. } => "PathNotFound",
        OpenerError::ExecutionFailed { .. } => "ExecutionFailed",
        OpenerError::BlockedExecutable { .. } => "BlockedExecutable",
        OpenerError::OutsideAllowedRoot { .. } => "OutsideAllowedRoot",
        OpenerError::Unsupported(_) => "Unsupported",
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

fn create_temp_fixtures(world: &mut OpenerWorld) {
    let dir = TempDir::new().expect("create temp dir");
    let existing = dir.path().join("notes.md");
    let missing = dir.path().join("missing.md");
    fs::write(&existing, "# Notes").expect("write temp fixture");
    world.existing_file = Some(existing);
    world.missing_file = Some(missing);
    world.temp_dir = Some(dir);
}

fn execute_step(world: &mut OpenerWorld, step: &Step) {
    let text = step.text.as_str();

    if text == "an OpenerPlugin with default AllowedSchemes and a mock OpenerBackend" {
        let mock = Arc::new(MockOpenerBackend::default());
        world.plugin = Some(OpenerPlugin::new(Arc::clone(&mock)));
        world.mock = Some(mock);
        return;
    }

    if let Some(scheme) = text
        .strip_prefix("an OpenerPlugin allowing custom scheme \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let mock = Arc::new(MockOpenerBackend::default());
        world.plugin = Some(OpenerPlugin::new(Arc::clone(&mock)).allow_scheme(scheme));
        world.mock = Some(mock);
        return;
    }

    if let Some(scheme) = text
        .strip_prefix("an OpenerPlugin with AllowedSchemes restricted to \"")
        .and_then(|s| s.strip_suffix("\" only"))
    {
        let mock = Arc::new(MockOpenerBackend::default());
        world.plugin = Some(
            OpenerPlugin::new(Arc::clone(&mock))
                .with_allowed_schemes(AllowedSchemes::from_schemes([scheme])),
        );
        world.mock = Some(mock);
        return;
    }

    if let Some(raw_url) = text
        .strip_prefix("I call open_url with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let res = world
            .plugin
            .as_ref()
            .expect("plugin must exist")
            .open_url(raw_url);
        world.last_result = Some(res);
        return;
    }

    if let Some(expected) = text
        .strip_prefix("the opener result is \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let res = world.last_result.take().expect("last_result must exist");
        match expected {
            "ok" => res.expect("opener call should succeed"),
            variant => {
                let err = res.expect_err("opener call should fail");
                assert_eq!(error_variant(&err), variant);
            }
        }
        return;
    }

    if text == "an OpenerPlugin with a mock OpenerBackend and a temporary fixture directory" {
        create_temp_fixtures(world);
        let mock = Arc::new(MockOpenerBackend::default());
        world.plugin = Some(OpenerPlugin::new(Arc::clone(&mock)));
        world.mock = Some(mock);
        return;
    }

    if text == "I call open_path on a missing fixture file" {
        let missing = world.missing_file.as_ref().expect("missing file");
        world.last_result = Some(world.plugin.as_ref().expect("plugin").open_path(missing));
        return;
    }

    if text == "I call reveal_path on a missing fixture file" {
        let missing = world.missing_file.as_ref().expect("missing file");
        world.last_result = Some(world.plugin.as_ref().expect("plugin").reveal_path(missing));
        return;
    }

    if text == "I call open_path on an existing fixture file" {
        let existing = world.existing_file.as_ref().expect("existing file");
        world
            .plugin
            .as_ref()
            .expect("plugin")
            .open_path(existing)
            .expect("open existing file");
        return;
    }

    if text == "I call reveal_path on an existing fixture file" {
        let existing = world.existing_file.as_ref().expect("existing file");
        world
            .plugin
            .as_ref()
            .expect("plugin")
            .reveal_path(existing)
            .expect("reveal existing file");
        return;
    }

    if text == "I call open_path on the temporary fixture directory" {
        let dir = world.temp_dir.as_ref().expect("temp dir");
        world
            .plugin
            .as_ref()
            .expect("plugin")
            .open_path(dir.path())
            .expect("open existing dir");
        return;
    }

    if let Some(count_str) = text
        .strip_prefix("the mock opener backend recorded ")
        .and_then(|s| s.strip_suffix(" actions"))
    {
        let expected: usize = count_str.parse().expect("count");
        assert_eq!(world.mock.as_ref().expect("mock").actions().len(), expected);
        return;
    }

    if text == "a booted OpenerPlugin host with a mock OpenerBackend and a temporary fixture file" {
        create_temp_fixtures(world);
        let mock = Arc::new(MockOpenerBackend::default());
        let mut host = AppLifecycle::with_target_and_capacity(
            "BddOpener",
            "dev.draki.bdd.opener",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            32,
        );
        let rx = host.command_receiver();
        host.register_plugin(OpenerPlugin::new(Arc::clone(&mock)))
            .expect("register opener plugin");
        host.boot().expect("boot opener plugin");
        world.mock = Some(mock);
        world.host = Some(host);
        world.rx = Some(rx);
        return;
    }

    if let Some((kind, payload)) = parse_quoted_two(
        text,
        "the bus dispatches opener command \"",
        "\" with payload \"",
        "\"",
    ) {
        world
            .host
            .as_mut()
            .expect("host")
            .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                "opener", kind, payload,
            )));
        world.pending_bus_events += 1;
        return;
    }

    if let Some(kind) = text
        .strip_prefix("the bus dispatches opener command \"")
        .and_then(|s| s.strip_suffix("\" for the fixture file"))
    {
        let path = world
            .existing_file
            .as_ref()
            .expect("existing file")
            .to_string_lossy()
            .to_string();
        world
            .host
            .as_mut()
            .expect("host")
            .dispatch_event(&SystemEvent::Plugin(PluginEvent::new("opener", kind, path)));
        world.pending_bus_events += 1;
        return;
    }

    if let Some(kind) = text
        .strip_prefix("the bus dispatches opener command \"")
        .and_then(|s| s.strip_suffix("\" for a missing fixture file"))
    {
        let path = world
            .missing_file
            .as_ref()
            .expect("missing file")
            .to_string_lossy()
            .to_string();
        world
            .host
            .as_mut()
            .expect("host")
            .dispatch_event(&SystemEvent::Plugin(PluginEvent::new("opener", kind, path)));
        world.pending_bus_events += 1;
        return;
    }

    if let Some(msg) = text
        .strip_prefix("the mock opener backend is configured to fail with \"")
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
        world.mock.as_ref().expect("mock").set_next_error(Some(msg));
        return;
    }

    if let Some(rest) = text.strip_prefix("the bus dispatches loopback event \"") {
        let (lb_plugin, tail) = rest.split_once("\" / \"").expect("lb plugin / kind");
        let (lb_kind, tail) = tail
            .split_once("\" and foreign event \"")
            .expect("and foreign event");
        let (for_plugin, for_kind) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" / \""))
            .expect("foreign plugin / kind");
        let host = world.host.as_mut().expect("host");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            lb_plugin,
            lb_kind,
            "https://example.com",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            for_plugin,
            for_kind,
            "https://ignored.example",
        )));
        return;
    }

    if text == "the emitted opener plugin events match:" {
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
        let existing_file = world.existing_file.as_ref().expect("existing file");
        let missing_file = world.missing_file.as_ref().expect("missing file");
        let existing_str = existing_file.to_string_lossy();
        assert_eq!(events.len(), expected.len(), "events: {events:?}");
        for (ev, row) in events.iter().zip(expected.iter()) {
            assert_eq!(ev.plugin, "opener");
            assert_eq!(ev.kind, row["kind"]);
            // OpenerPlugin emits plain-text target strings for "opened"/"revealed" and
            // `OpenerError::to_string()` for "error" (not JSON envelopes).
            match ev.kind.as_str() {
                "opened" | "revealed" => {
                    if row["contains"] == "notes.md" {
                        assert_eq!(ev.payload, existing_str.as_ref());
                    } else {
                        assert_eq!(ev.payload, row["contains"]);
                    }
                }
                "error" => match row["contains"].as_str() {
                    "javascript" => assert_eq!(
                        ev.payload,
                        OpenerError::BlockedScheme {
                            scheme: "javascript".to_string(),
                            url: "javascript:void(0)".to_string(),
                        }
                        .to_string()
                    ),
                    "does not exist" => assert_eq!(
                        ev.payload,
                        OpenerError::PathNotFound {
                            path: missing_file.clone(),
                        }
                        .to_string()
                    ),
                    "launcher crashed" => assert_eq!(
                        ev.payload,
                        OpenerError::ExecutionFailed {
                            target: "https://failing.example/".to_string(),
                            message: "launcher crashed".to_string(),
                        }
                        .to_string()
                    ),
                    needle => assert!(
                        ev.payload.contains(needle),
                        "expected `{needle}` in `{}`",
                        ev.payload
                    ),
                },
                other => panic!("unexpected opener event kind `{other}`"),
            }
        }
        assert_eq!(
            world.mock.as_ref().expect("mock").actions(),
            vec![
                RecordedAction::Url("https://example.com/".to_string()),
                RecordedAction::Path(existing_file.clone()),
                RecordedAction::Reveal(existing_file.clone()),
            ]
        );
        return;
    }

    if text == "a WebOpener plugin and an existing temporary fixture file" {
        create_temp_fixtures(world);
        world.web_plugin = Some(OpenerPlugin::web());
        return;
    }

    if let Some(raw_url) = text
        .strip_prefix("I open web URL \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let res = world
            .web_plugin
            .as_ref()
            .expect("web_plugin")
            .open_url(raw_url);
        world.last_result = Some(res);
        return;
    }

    if let Some(expected_csv) = text
        .strip_prefix("WebOpener recorded opened URLs \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        if let Some(res) = world.last_result.take() {
            res.expect("web open_url should succeed");
        }
        let expected: Vec<String> = expected_csv.split(',').map(str::to_string).collect();
        assert_eq!(
            world
                .web_plugin
                .as_ref()
                .expect("web_plugin")
                .backend()
                .opened_urls(),
            expected
        );
        return;
    }

    if text == "I call web open_path on the existing fixture file" {
        let existing = world.existing_file.as_ref().expect("existing file");
        world.last_result = Some(
            world
                .web_plugin
                .as_ref()
                .expect("web_plugin")
                .open_path(existing),
        );
        return;
    }

    if text == "I call web reveal_path on the existing fixture file" {
        let existing = world.existing_file.as_ref().expect("existing file");
        world.last_result = Some(
            world
                .web_plugin
                .as_ref()
                .expect("web_plugin")
                .reveal_path(existing),
        );
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "I register OpenerPlugin on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let mut host = AppLifecycle::with_target_and_capacity(
            "EngineOpener",
            "dev.draki.opener.engine",
            parse_engine(engine),
            parse_target(target),
            8,
        );
        world.last_register_result = Some(host.register_plugin(OpenerPlugin::web()).map(|_| ()));
        return;
    }

    if text == "opener plugin registration result is \"ok\"" {
        world
            .last_register_result
            .take()
            .expect("register result")
            .expect("opener plugin supports ALL_ENGINES");
        return;
    }

    panic!("unrecognized BDD step at line {}: {}", step.line, step.text);
}

#[test]
fn bdd_plugin_opener_feature() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_opener.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<OpenerWorld>(&feature, execute_step);
    assert_eq!(executed, 16);
}
