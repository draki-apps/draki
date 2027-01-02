//! Executable Gherkin BDD runner for `tests/bdd/specs/plugin_dialog.feature`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_dialog::{
    DialogBackend, DialogError, DialogPlugin, FileDialogOptions, FileFilter, MessageButtons,
    MessageDialogOptions, MessageDialogResult, WebDialogBackend,
};
use draki_runtime::{
    AppCommand, AppLifecycle, BootContext, CommandReceiver, CommandTryRecvError, DrakiPlugin,
    EngineKind, PluginError, PluginEvent, SystemEvent, TargetPlatform,
};

#[derive(Default)]
struct MockState {
    next_file: Option<PathBuf>,
    next_files: Option<Vec<PathBuf>>,
    next_folder: Option<PathBuf>,
    next_save: Option<PathBuf>,
    next_message: Option<MessageDialogResult>,
    next_error: Option<String>,
    invocations: usize,
}

#[derive(Default)]
struct MockDialogBackend {
    state: Mutex<MockState>,
}

impl MockDialogBackend {
    fn set_next_file(&self, path: Option<PathBuf>) {
        self.state.lock().expect("mock dialog mutex").next_file = path;
    }

    fn set_next_files(&self, paths: Option<Vec<PathBuf>>) {
        self.state.lock().expect("mock dialog mutex").next_files = paths;
    }

    fn set_next_folder(&self, path: Option<PathBuf>) {
        self.state.lock().expect("mock dialog mutex").next_folder = path;
    }

    fn set_next_save(&self, path: Option<PathBuf>) {
        self.state.lock().expect("mock dialog mutex").next_save = path;
    }

    fn set_next_message(&self, result: MessageDialogResult) {
        self.state.lock().expect("mock dialog mutex").next_message = Some(result);
    }

    fn set_next_error(&self, error: Option<&str>) {
        self.state.lock().expect("mock dialog mutex").next_error = error.map(str::to_string);
    }

    fn invocations(&self) -> usize {
        self.state.lock().expect("mock dialog mutex").invocations
    }
}

impl DialogBackend for MockDialogBackend {
    fn pick_file(&self, _options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        let mut guard = self.state.lock().expect("mock dialog mutex");
        guard.invocations += 1;
        if let Some(msg) = guard.next_error.clone() {
            return Err(DialogError::Backend(msg));
        }
        Ok(guard.next_file.clone())
    }

    fn pick_files(
        &self,
        _options: &FileDialogOptions,
    ) -> Result<Option<Vec<PathBuf>>, DialogError> {
        let mut guard = self.state.lock().expect("mock dialog mutex");
        guard.invocations += 1;
        if let Some(msg) = guard.next_error.clone() {
            return Err(DialogError::Backend(msg));
        }
        Ok(guard.next_files.clone())
    }

    fn pick_folder(&self, _options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        let mut guard = self.state.lock().expect("mock dialog mutex");
        guard.invocations += 1;
        if let Some(msg) = guard.next_error.clone() {
            return Err(DialogError::Backend(msg));
        }
        Ok(guard.next_folder.clone())
    }

    fn save_file(&self, _options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        let mut guard = self.state.lock().expect("mock dialog mutex");
        guard.invocations += 1;
        if let Some(msg) = guard.next_error.clone() {
            return Err(DialogError::Backend(msg));
        }
        Ok(guard.next_save.clone())
    }

    fn message(&self, _options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        let mut guard = self.state.lock().expect("mock dialog mutex");
        guard.invocations += 1;
        if let Some(msg) = guard.next_error.clone() {
            return Err(DialogError::Backend(msg));
        }
        Ok(guard
            .next_message
            .clone()
            .unwrap_or(MessageDialogResult::Cancel))
    }
}

#[derive(Default)]
struct DialogWorld {
    filter: Option<FileFilter>,
    invalid_filter_results: Vec<(String, String)>,
    mock: Option<Arc<MockDialogBackend>>,
    expected_pick_files: Option<Vec<PathBuf>>,
    host: Option<AppLifecycle>,
    rx: Option<CommandReceiver>,
    direct_plugin: Option<DialogPlugin<Arc<MockDialogBackend>>>,
    direct_ctx: Option<BootContext>,
    expected_direct_path: Option<PathBuf>,
    last_direct_pick: Option<Option<PathBuf>>,
    last_message_result: Option<MessageDialogResult>,
    web_plugin: Option<DialogPlugin<WebDialogBackend>>,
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

fn parse_buttons(raw: &str) -> MessageButtons {
    match raw {
        "Ok" => MessageButtons::Ok,
        "OkCancel" => MessageButtons::OkCancel,
        "YesNo" => MessageButtons::YesNo,
        "YesNoCancel" => MessageButtons::YesNoCancel,
        other => panic!("unknown MessageButtons `{other}`"),
    }
}

fn parse_message_result(raw: &str) -> MessageDialogResult {
    match raw {
        "Yes" => MessageDialogResult::Yes,
        "No" => MessageDialogResult::No,
        "Ok" => MessageDialogResult::Ok,
        "Cancel" => MessageDialogResult::Cancel,
        "Custom" => MessageDialogResult::Custom("Later".to_string()),
        other => panic!("unknown MessageDialogResult `{other}`"),
    }
}

fn error_variant(err: &DialogError) -> &'static str {
    match err {
        DialogError::EmptyFilterName => "EmptyFilterName",
        DialogError::InvalidFilterName { .. } => "InvalidFilterName",
        DialogError::EmptyFilterExtensions { .. } => "EmptyFilterExtensions",
        DialogError::InvalidExtension { .. } => "InvalidExtension",
        DialogError::Unsupported(_) => "Unsupported",
        DialogError::Backend(_) => "Backend",
        DialogError::Serialization(_) => "Serialization",
        DialogError::EventDispatch(_) => "EventDispatch",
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

fn execute_step(world: &mut DialogWorld, step: &Step) {
    let text = step.text.as_str();

    if let Some(name) = text
        .strip_prefix("I construct a FileFilter named \"")
        .and_then(|s| s.strip_suffix("\" with extensions:"))
    {
        let exts = step.table_column("ext");
        let filter = FileFilter::new(name, exts).expect("valid FileFilter");
        world.filter = Some(filter);
        return;
    }

    if let Some(expected_name) = text
        .strip_prefix("the normalized filter name is \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        assert_eq!(
            world.filter.as_ref().expect("filter must exist").name,
            expected_name
        );
        return;
    }

    if let Some(expected_csv) = text
        .strip_prefix("the normalized filter extensions equal \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let expected: Vec<String> = expected_csv.split(',').map(str::to_string).collect();
        assert_eq!(
            world.filter.as_ref().expect("filter must exist").extensions,
            expected
        );
        return;
    }

    if text == "I validate invalid file filter inputs:" {
        world.invalid_filter_results.clear();
        for row in step.table_maps() {
            let err = match row["case"].as_str() {
                "empty_name" => FileFilter::new("", ["rs"]),
                "blank_name" => FileFilter::new("   ", ["rs"]),
                "nul_name" => FileFilter::new("Docs\0evil", ["rs"]),
                "no_extensions" => FileFilter::new("Images", Vec::<&str>::new()),
                "empty_ext" => FileFilter::new("Strict", [""]),
                "dots_only" => FileFilter::new("Strict", ["..."]),
                "trailing_dot" => FileFilter::new("Strict", ["rs."]),
                "wildcard_ext" => FileFilter::new("Strict", ["*.rs"]),
                "forward_slash" => FileFilter::new("Strict", ["foo/bar"]),
                "backslash" => FileFilter::new("Strict", ["foo\\bar"]),
                "traversal" => FileFilter::new("Strict", ["tar..gz"]),
                "whitespace_ext" => FileFilter::new("Strict", ["tar gz"]),
                "nul_ext" => FileFilter::new("Strict", ["rs\0"]),
                other => panic!("unknown invalid filter case `{other}`"),
            }
            .expect_err("invalid FileFilter must fail");
            world.invalid_filter_results.push((
                error_variant(&err).to_string(),
                row["expected_error"].clone(),
            ));
        }
        return;
    }

    if text == "every invalid filter check matched its expected error variant" {
        assert!(!world.invalid_filter_results.is_empty());
        for (actual, expected) in &world.invalid_filter_results {
            assert_eq!(actual, expected);
        }
        return;
    }

    if text == "a booted DialogPlugin host backed by a mock DialogBackend with responses:" {
        let mock = Arc::new(MockDialogBackend::default());
        for row in step.table_maps() {
            let val = row["value"].as_str();
            match row["command"].as_str() {
                "pick_file" => mock.set_next_file(Some(PathBuf::from(val))),
                "pick_files" => {
                    let paths: Vec<PathBuf> = val.split(',').map(PathBuf::from).collect();
                    world.expected_pick_files = Some(paths.clone());
                    mock.set_next_files(Some(paths));
                }
                "pick_folder" => mock.set_next_folder(Some(PathBuf::from(val))),
                "save_file" => mock.set_next_save(Some(PathBuf::from(val))),
                "message" => mock.set_next_message(parse_message_result(val)),
                other => panic!("unknown mock dialog command `{other}`"),
            }
        }
        let mut host = AppLifecycle::with_target_and_capacity(
            "BddDialog",
            "dev.draki.bdd.dialog",
            EngineKind::Iced,
            TargetPlatform::Linux,
            32,
        );
        let rx = host.command_receiver();
        host.register_plugin(DialogPlugin::new(Arc::clone(&mock)))
            .expect("register dialog plugin");
        host.boot().expect("boot dialog plugin");
        world.mock = Some(mock);
        world.host = Some(host);
        world.rx = Some(rx);
        return;
    }

    if text == "a booted DialogPlugin host backed by an empty mock DialogBackend" {
        let mock = Arc::new(MockDialogBackend::default());
        let mut host = AppLifecycle::with_target_and_capacity(
            "BddDialogErr",
            "dev.draki.bdd.dialog.err",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            32,
        );
        let rx = host.command_receiver();
        host.register_plugin(DialogPlugin::new(Arc::clone(&mock)))
            .expect("register dialog plugin");
        host.boot().expect("boot dialog plugin");
        world.mock = Some(mock);
        world.host = Some(host);
        world.rx = Some(rx);
        return;
    }

    if let Some((kind, payload)) = parse_quoted_two(
        text,
        "the bus dispatches dialog command \"",
        "\" with payload \"",
        "\"",
    ) {
        world
            .host
            .as_mut()
            .expect("host must exist")
            .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                "dialog", kind, payload,
            )));
        return;
    }

    if let Some(kind) = text
        .strip_prefix("the bus dispatches dialog command \"")
        .and_then(|s| s.strip_suffix("\":"))
    {
        let payload = step
            .docstring
            .as_deref()
            .expect("dialog command requires docstring payload");
        world
            .host
            .as_mut()
            .expect("host must exist")
            .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                "dialog", kind, payload,
            )));
        return;
    }

    if let Some(err_msg) = text
        .strip_prefix("the mock dialog backend is configured to fail with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        world
            .mock
            .as_ref()
            .expect("mock must exist")
            .set_next_error(Some(err_msg));
        return;
    }

    if let Some(rest) = text.strip_prefix("the bus dispatches a foreign plugin event \"") {
        let (foreign_plugin, tail) = rest.split_once("\" / \"").expect("plugin / kind");
        let (foreign_kind, unknown_kind) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" and unknown dialog kind \""))
            .expect("unknown kind");
        let host = world.host.as_mut().expect("host must exist");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            foreign_plugin,
            foreign_kind,
            "{}",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            unknown_kind,
            "{}",
        )));
        return;
    }

    if text == "the dialog result events match:" {
        let rx = world.rx.as_ref().expect("rx must exist");
        let expected = step.table_maps();
        let mut events: Vec<PluginEvent> = Vec::with_capacity(expected.len());
        while events.len() < expected.len() {
            if let AppCommand::Plugin(ev) = rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("timed out waiting for dialog result event")
            {
                events.push(ev);
            }
        }
        assert_eq!(events.len(), expected.len(), "events: {events:?}");
        for (ev, row) in events.iter().zip(expected.iter()) {
            assert_eq!(ev.plugin, "dialog");
            assert_eq!(ev.kind, row["kind"]);
            let parsed: serde_json::Value = serde_json::from_str(&ev.payload)
                .expect("dialog result event payload must be valid JSON");
            match ev.kind.as_str() {
                "pick_file_result" | "pick_folder_result" | "save_file_result" => {
                    assert_eq!(parsed, serde_json::Value::String(row["contains"].clone()));
                    let path: Option<PathBuf> =
                        serde_json::from_value(parsed).expect("Option<PathBuf> JSON");
                    assert_eq!(path, Some(PathBuf::from(&row["contains"])));
                }
                "pick_files_result" => {
                    let arr = parsed
                        .as_array()
                        .expect("pick_files_result must be a JSON array");
                    assert!(
                        arr.contains(&serde_json::Value::String(row["contains"].clone())),
                        "expected `{}` in JSON array {parsed}",
                        row["contains"]
                    );
                    let paths: Option<Vec<PathBuf>> =
                        serde_json::from_value(parsed).expect("Option<Vec<PathBuf>> JSON");
                    assert_eq!(paths, world.expected_pick_files);
                }
                "message_result" => {
                    let expected_json: serde_json::Value = serde_json::from_str(&row["contains"])
                        .expect("expected message_result value must be valid JSON");
                    assert_eq!(parsed, expected_json);
                    let res: MessageDialogResult =
                        serde_json::from_value(parsed).expect("MessageDialogResult JSON");
                    assert_eq!(res, MessageDialogResult::Ok);
                }
                other => panic!("unexpected dialog result event kind `{other}`"),
            }
        }
        return;
    }

    if text == "the emitted dialog error events contain:" {
        let rx = world.rx.as_ref().expect("rx must exist");
        let expected = step.table_column("substring");
        let mut events: Vec<PluginEvent> = Vec::with_capacity(expected.len());
        while events.len() < expected.len() {
            if let AppCommand::Plugin(ev) = rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("timed out waiting for dialog error event")
            {
                events.push(ev);
            }
        }
        assert_eq!(events.len(), expected.len(), "events: {events:?}");
        for (ev, needle) in events.iter().zip(expected.iter()) {
            assert_eq!(ev.plugin, "dialog");
            assert_eq!(ev.kind, "error");
            assert!(
                ev.payload.contains(needle),
                "expected `{needle}` in `{}`",
                ev.payload
            );
        }
        return;
    }

    if text == "the mock dialog backend was invoked only 1 time" {
        assert_eq!(
            world.mock.as_ref().expect("mock must exist").invocations(),
            1
        );
        return;
    }

    if let Some(variant) = text
        .strip_prefix("I evaluate MessageDialogResult variant \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        world.last_message_result = Some(parse_message_result(variant));
        return;
    }

    if let Some(confirmed_str) = text
        .strip_prefix("is_confirmed equals \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let expected: bool = confirmed_str.parse().expect("bool");
        let actual = world
            .last_message_result
            .as_ref()
            .expect("message result must exist")
            .is_confirmed();
        assert_eq!(actual, expected);
        return;
    }

    if let Some(confirm_str) = text
        .strip_prefix("a WebDialogBackend with default_confirm \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let default_confirm: bool = confirm_str.parse().expect("bool");
        world.web_plugin = Some(DialogPlugin::new(WebDialogBackend::with_default_confirm(
            default_confirm,
        )));
        return;
    }

    if text == "I display web message dialogs:" {
        let plugin = world.web_plugin.as_ref().expect("web_plugin must exist");
        for row in step.table_maps() {
            let opts = MessageDialogOptions::new()
                .title(&row["title"])
                .buttons(parse_buttons(&row["buttons"]));
            let actual = plugin.message(&opts).expect("web message dialog");
            assert_eq!(actual, parse_message_result(&row["expected_result"]));
        }
        return;
    }

    if let Some(count_str) = text
        .strip_prefix("the web dialog backend recorded ")
        .and_then(|s| s.strip_suffix(" message requests"))
    {
        let expected: usize = count_str.parse().expect("count");
        let plugin = world.web_plugin.as_ref().expect("web_plugin must exist");
        assert_eq!(plugin.backend().history().len(), expected);
        return;
    }

    if text
        == "web filesystem dialog operations pick_file, pick_files, pick_folder, and save_file all fail with \"Unsupported\""
    {
        let plugin = world.web_plugin.as_ref().expect("web_plugin must exist");
        let opts = FileDialogOptions::new();
        assert_eq!(
            error_variant(&plugin.pick_file(&opts).expect_err("pick_file unsupported")),
            "Unsupported"
        );
        assert_eq!(
            error_variant(
                &plugin
                    .pick_files(&opts)
                    .expect_err("pick_files unsupported")
            ),
            "Unsupported"
        );
        assert_eq!(
            error_variant(
                &plugin
                    .pick_folder(&opts)
                    .expect_err("pick_folder unsupported")
            ),
            "Unsupported"
        );
        assert_eq!(
            error_variant(&plugin.save_file(&opts).expect_err("save_file unsupported")),
            "Unsupported"
        );
        return;
    }

    if let Some(path_str) = text
        .strip_prefix("a directly booted DialogPlugin backed by a mock DialogBackend returning \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let mock = Arc::new(MockDialogBackend::default());
        mock.set_next_file(Some(PathBuf::from(path_str)));
        let mut host = AppLifecycle::with_target_and_capacity(
            "DirectDialog",
            "dev.draki.direct.dialog",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let rx = host.command_receiver();
        let captured = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&captured);
        host.on_boot(move |ctx| {
            *slot.lock().expect("ctx mutex") = Some(ctx.clone());
            Ok(())
        });
        host.boot().expect("boot host");
        let ctx = captured
            .lock()
            .expect("ctx mutex")
            .take()
            .expect("boot ctx");
        let mut plugin = DialogPlugin::new(Arc::clone(&mock));
        plugin.on_boot(&ctx).expect("boot dialog plugin");

        world.mock = Some(mock);
        world.host = Some(host);
        world.rx = Some(rx);
        world.direct_ctx = Some(ctx);
        world.expected_direct_path = Some(PathBuf::from(path_str));
        world.direct_plugin = Some(plugin);
        return;
    }

    if text == "I call direct pick_file before shutdown"
        || text == "I call direct pick_file after shutdown"
    {
        let plugin = world
            .direct_plugin
            .as_ref()
            .expect("direct_plugin must exist");
        let picked = plugin
            .pick_file(&FileDialogOptions::new())
            .expect("direct pick_file succeeds");
        world.last_direct_pick = Some(picked);
        return;
    }

    if let Some(kind) = text
        .strip_prefix("the host received 1 \"")
        .and_then(|s| s.strip_suffix("\" event"))
    {
        let rx = world.rx.as_ref().expect("rx must exist");
        let cmd = rx.try_recv().expect("expected dialog event");
        match cmd {
            AppCommand::Plugin(ev) => {
                assert_eq!(ev.plugin, "dialog");
                assert_eq!(ev.kind, kind);
                let parsed: serde_json::Value = serde_json::from_str(&ev.payload)
                    .expect("direct dialog event payload must be valid JSON");
                let path: Option<PathBuf> =
                    serde_json::from_value(parsed).expect("Option<PathBuf> JSON");
                assert_eq!(path, world.expected_direct_path);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
        return;
    }

    if text == "I invoke on_shutdown on the DialogPlugin" {
        let ctx = world.direct_ctx.as_ref().expect("direct_ctx must exist");
        world
            .direct_plugin
            .as_mut()
            .expect("direct_plugin must exist")
            .on_shutdown(ctx);
        return;
    }

    if text == "the direct call succeeds and emits 0 new plugin events" {
        assert!(world.last_direct_pick.is_some());
        let rx = world.rx.as_ref().expect("rx must exist");
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "I register DialogPlugin on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let mut host = AppLifecycle::with_target_and_capacity(
            "EngineDialog",
            "dev.draki.dialog.engine",
            parse_engine(engine),
            parse_target(target),
            8,
        );
        world.last_register_result = Some(
            host.register_plugin(DialogPlugin::new(WebDialogBackend::new()))
                .map(|_| ()),
        );
        return;
    }

    if text == "dialog plugin registration result is \"ok\"" {
        world
            .last_register_result
            .take()
            .expect("register result")
            .expect("dialog plugin supports ALL_ENGINES");
        return;
    }

    panic!("unrecognized BDD step at line {}: {}", step.line, step.text);
}

#[test]
fn bdd_plugin_dialog_feature() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_dialog.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<DialogWorld>(&feature, execute_step);
    assert_eq!(executed, 14);
}
