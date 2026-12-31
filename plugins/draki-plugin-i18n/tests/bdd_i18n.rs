//! Executable Gherkin BDD runner for `tests/bdd/features/11_i18n_dynamic.feature` (`@rust`).

use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_plugin_i18n::{
    FormatValue, I18nEngine, I18nError, I18nEvent, I18nEventListener, I18nPlugin, Locale,
    MissingKeyPolicy, PLUGIN_NAME, PluralCategory, TextDirection, format_template, i18n_args,
    plural_category,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, EngineKind, PluginEvent,
    SystemEvent, TargetPlatform,
};
use serde_json::Value;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempCatalogFile {
    path: PathBuf,
}

impl TempCatalogFile {
    fn new(name: &str, content: &str) -> Self {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "draki_i18n_bdd_{}_{}_{}",
            std::process::id(),
            seq,
            name
        ));
        std::fs::write(&path, content).expect("write temp catalog JSON");
        Self { path }
    }
}

impl Drop for TempCatalogFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

struct RecordingI18nListener {
    events: Arc<Mutex<Vec<I18nEvent>>>,
}

impl I18nEventListener for RecordingI18nListener {
    fn on_i18n_event(&self, event: &I18nEvent) {
        self.events
            .lock()
            .expect("recording i18n events mutex poisoned")
            .push(event.clone());
    }
}

fn drain_plugin_events(rx: &CommandReceiver) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let AppCommand::Plugin(pe) = cmd {
            assert_eq!(pe.plugin, PLUGIN_NAME);
            let parsed: Value =
                serde_json::from_str(&pe.payload).expect("i18n plugin payload must be valid JSON");
            out.push((pe.kind, parsed));
        }
    }
    assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
    out
}

#[derive(Default)]
struct I18nWorld {
    engine: Option<I18nEngine>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    listener_events: Option<Arc<Mutex<Vec<I18nEvent>>>>,
    temp_file: Option<TempCatalogFile>,
    plural_template_en: String,
    select_template: String,
    en_plural_two: Option<String>,
    missing_policy_results: Vec<String>,
}

impl I18nWorld {
    fn engine(&self) -> &I18nEngine {
        self.engine
            .as_ref()
            .expect("I18nEngine must be initialized by Given step")
    }
}

fn execute_step(world: &mut I18nWorld, step: &Step) {
    match step.text.as_str() {
        "an I18nEngine formatting ICU plural and select templates" => {
            world.engine = Some(I18nEngine::new("en").expect("init en engine"));
            world.plural_template_en = "{count, plural, =0 {Exact zero} =1 {Exact one} zero {Zero branch} one {# item} other {# items}}".to_string();
            world.select_template = "{role, select, admin {Administrator ({name})} editor {Editor {{literal}}} other {Guest}}".to_string();
        }
        "cardinal plural and select templates are evaluated across language families" => {
            let en = Locale::parse("en").expect("en");
            let formatted =
                format_template(&en, &world.plural_template_en, &i18n_args!("count" => 2))
                    .expect("format en plural");
            world.en_plural_two = Some(formatted);
        }
        "English and German match 1 as one and 0 or 2+ as other while honoring explicit zero and =0/=1 exact matches" =>
        {
            assert_eq!(world.en_plural_two.as_deref(), Some("2 items"));
            let en = Locale::parse("en").expect("en");
            let de = Locale::parse("de").expect("de");
            for loc in [&en, &de] {
                assert_eq!(plural_category(loc, 1.0), PluralCategory::One);
                assert_eq!(plural_category(loc, 0.0), PluralCategory::Other);
                assert_eq!(plural_category(loc, 2.0), PluralCategory::Other);
                assert_eq!(plural_category(loc, 5.0), PluralCategory::Other);
            }
            assert_eq!(
                format_template(&en, &world.plural_template_en, &i18n_args!("count" => 0))
                    .expect("=0 exact"),
                "Exact zero"
            );
            assert_eq!(
                format_template(&en, &world.plural_template_en, &i18n_args!("count" => 1))
                    .expect("=1 exact"),
                "Exact one"
            );
            let zero_branch_tpl = "{count, plural, zero {No items} one {# item} other {# items}}";
            assert_eq!(
                format_template(&en, zero_branch_tpl, &i18n_args!("count" => 0))
                    .expect("explicit zero branch"),
                "No items"
            );
            assert_eq!(
                format_template(&de, zero_branch_tpl, &i18n_args!("count" => 1)).expect("de one"),
                "1 item"
            );
        }
        "East Asian locales zh, ja, and ko always resolve to other" => {
            for tag in ["zh", "zh-Hans", "ja", "ko"] {
                let loc = Locale::parse(tag).expect("valid East Asian locale");
                for n in [0.0, 1.0, 2.0, 5.0, 42.0] {
                    assert_eq!(
                        plural_category(&loc, n),
                        PluralCategory::Other,
                        "{tag}({n}) must resolve to Other"
                    );
                }
            }
        }
        "French treats 0 and 1 as one and 2+ as other" => {
            let fr = Locale::parse("fr").expect("fr");
            assert_eq!(plural_category(&fr, 0.0), PluralCategory::One);
            assert_eq!(plural_category(&fr, 1.0), PluralCategory::One);
            assert_eq!(plural_category(&fr, 2.0), PluralCategory::Other);
            assert_eq!(plural_category(&fr, 10.0), PluralCategory::Other);
        }
        "Russian resolves one (1, 21), few (2-4, 22-24), many (0, 5-20, 11-14), and other (non-integers)" =>
        {
            let ru = Locale::parse("ru").expect("ru");
            for n in [1.0, 21.0] {
                assert_eq!(plural_category(&ru, n), PluralCategory::One);
            }
            for n in [2.0, 3.0, 4.0, 22.0, 23.0, 24.0] {
                assert_eq!(plural_category(&ru, n), PluralCategory::Few);
            }
            for n in [0.0, 5.0, 11.0, 12.0, 14.0, 20.0] {
                assert_eq!(plural_category(&ru, n), PluralCategory::Many);
            }
            assert_eq!(plural_category(&ru, 1.5), PluralCategory::Other);
        }
        "Polish resolves one (1), few (2-4, 22-24), many (0, 5-21, 12-14), and other (non-integers)" =>
        {
            let pl = Locale::parse("pl").expect("pl");
            assert_eq!(plural_category(&pl, 1.0), PluralCategory::One);
            for n in [2.0, 3.0, 4.0, 22.0, 23.0, 24.0] {
                assert_eq!(plural_category(&pl, n), PluralCategory::Few);
            }
            for n in [0.0, 5.0, 12.0, 14.0, 21.0] {
                assert_eq!(plural_category(&pl, n), PluralCategory::Many);
            }
            assert_eq!(plural_category(&pl, 2.5), PluralCategory::Other);
        }
        "Arabic resolves zero (0), one (1), two (2), few (n % 100 in 3-10), many (n % 100 in 11-99), and other (100, 101, 102, 200, non-integers)" =>
        {
            let ar = Locale::parse("ar").expect("ar");
            assert_eq!(plural_category(&ar, 0.0), PluralCategory::Zero);
            assert_eq!(plural_category(&ar, 1.0), PluralCategory::One);
            assert_eq!(plural_category(&ar, 2.0), PluralCategory::Two);
            for n in [3.0, 7.0, 10.0, 103.0, 110.0] {
                assert_eq!(plural_category(&ar, n), PluralCategory::Few);
            }
            for n in [11.0, 25.0, 99.0, 111.0, 199.0] {
                assert_eq!(plural_category(&ar, n), PluralCategory::Many);
            }
            for n in [100.0, 101.0, 102.0, 200.0, 1.5] {
                assert_eq!(plural_category(&ar, n), PluralCategory::Other);
            }
        }
        "select blocks interpolate nested variables and escaped {{literal}} braces cleanly" => {
            let en = Locale::parse("en").expect("en");
            assert_eq!(
                format_template(
                    &en,
                    &world.select_template,
                    &i18n_args!("role" => "admin", "name" => "Ada")
                )
                .expect("select admin"),
                "Administrator (Ada)"
            );
            assert_eq!(
                format_template(&en, &world.select_template, &i18n_args!("role" => "editor"))
                    .expect("select editor"),
                "Editor {literal}"
            );
            assert_eq!(
                format_template(&en, &world.select_template, &i18n_args!("role" => "viewer"))
                    .expect("select other"),
                "Guest"
            );
        }
        "a running Draki AppLifecycle with I18nPlugin registered" => {
            let engine = I18nEngine::new("en").expect("init engine");
            let events = Arc::new(Mutex::new(Vec::new()));
            engine.add_listener(Arc::new(RecordingI18nListener {
                events: Arc::clone(&events),
            }));
            let mut host = AppLifecycle::with_target_and_capacity(
                "I18nDynamicBdd",
                "dev.draki.i18n.dynamic",
                EngineKind::Iced,
                TargetPlatform::Wasm,
                32,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(I18nPlugin::with_engine(engine.clone()))
                .expect("register I18nPlugin");
            host.boot().expect("boot AppLifecycle");

            world.engine = Some(engine);
            world.host = Some(host);
            world.cmd_rx = Some(cmd_rx);
            world.listener_events = Some(events);
        }
        r#"load_catalog_json or pluginEffect("i18n", "load_json", [locale, json]) loads nested JSON for a new locale"# =>
        {
            let host = world.host.as_mut().expect("host");
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "load_json",
                "fr\n{\"nav\":{\"home\":\"Accueil\",\"settings\":\"Paramètres\"},\"greeting\":\"Bonjour, {name}!\"}",
            )));
        }
        r#"load_catalog_file or pluginEffect("i18n", "load_file", [locale, path]) loads a JSON file from disk"# =>
        {
            let temp = TempCatalogFile::new(
                "ja.json",
                r#"{"nav":{"home":"ホーム","settings":"設定"},"greeting":"こんにちは、{name}！"}"#,
            );
            world
                .engine()
                .set_allowed_roots(vec![temp.path.parent().unwrap().to_path_buf()]);
            let payload = format!("ja\n{}", temp.path.display());
            let host = world.host.as_mut().expect("host");
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "load_file",
                payload,
            )));
            world.temp_file = Some(temp);
        }
        "nested JSON objects are flattened into dot-keys and made available immediately" => {
            let engine = world.engine();
            engine.set_locale("fr").expect("switch to fr");
            assert_eq!(engine.t("nav.home"), "Accueil");
            assert_eq!(engine.t("nav.settings"), "Paramètres");
            assert_eq!(
                engine
                    .format("greeting", &i18n_args!("name" => "Ada"))
                    .expect("format fr"),
                "Bonjour, Ada!"
            );

            engine.set_locale("ja").expect("switch to ja");
            assert_eq!(engine.t("nav.home"), "ホーム");
            assert_eq!(engine.t("nav.settings"), "設定");
            assert_eq!(
                engine
                    .format("greeting", &i18n_args!("name" => "Ada"))
                    .expect("format ja"),
                "こんにちは、Ada！"
            );
        }
        "a CatalogLoaded event is delivered to listeners and broadcast as a PluginEvent" => {
            let listener_events = world
                .listener_events
                .as_ref()
                .expect("listener events")
                .lock()
                .expect("listener mutex")
                .clone();
            assert!(listener_events.contains(&I18nEvent::CatalogLoaded {
                locale: Locale::parse("fr").expect("fr"),
                key_count: 3,
            }));
            assert!(listener_events.contains(&I18nEvent::CatalogLoaded {
                locale: Locale::parse("ja").expect("ja"),
                key_count: 3,
            }));

            let received = drain_plugin_events(world.cmd_rx.as_ref().expect("cmd_rx"));
            assert!(received.contains(&(
                "catalog_loaded".to_string(),
                serde_json::json!({"locale": "fr", "key_count": 3}),
            )));
            assert!(received.contains(&(
                "catalog_loaded".to_string(),
                serde_json::json!({"locale": "ja", "key_count": 3}),
            )));
        }
        "an I18nEngine with loaded startup and dynamic catalogs" => {
            let engine = I18nEngine::new("en").expect("init en engine");
            engine
                .load_catalog_json(
                    "en",
                    r#"{"nav":{"home":"Startup Home"},"files":"{count, plural, one {# file for {name}} other {# files for {name}}}"}"#,
                )
                .expect("load startup en");
            engine
                .load_catalog_json("fr", r#"{"nav":{"home":"Accueil Dynamique"}}"#)
                .expect("load dynamic fr");

            let mut host = AppLifecycle::with_target_and_capacity(
                "I18nOverrideBdd",
                "dev.draki.i18n.override",
                EngineKind::Gpui,
                TargetPlatform::Linux,
                32,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(I18nPlugin::with_engine(engine.clone()))
                .expect("register I18nPlugin");
            host.boot().expect("boot lifecycle");

            world.engine = Some(engine);
            world.host = Some(host);
            world.cmd_rx = Some(cmd_rx);
        }
        r#"set_override or pluginEffect("i18n", "set_override", [locale, key, template]) installs an OTA patch"# =>
        {
            let host = world.host.as_mut().expect("host");
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_override",
                "en\nnav.home\nOTA Patched Home",
            )));
            world
                .engine()
                .set_override("fr", "nav.home", "Accueil OTA")
                .expect("set fr override");
        }
        "translations resolve the override before the underlying catalog entry" => {
            let engine = world.engine();
            assert_eq!(engine.t("nav.home"), "OTA Patched Home");
            engine.set_locale("fr").expect("fr");
            assert_eq!(engine.t("nav.home"), "Accueil OTA");
            engine.set_locale("en").expect("back to en");
        }
        r#"tDynamic(key, targetSetter, params) dispatches pluginEffect("i18n", "resolve", ...) and writes the formatted reply into targetSetter"# =>
        {
            let _ = drain_plugin_events(world.cmd_rx.as_ref().expect("cmd_rx"));
            let host = world.host.as_mut().expect("host");
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "resolve",
                "files\ncount:num\n3\nname:str\nAda",
            )));
            let received = drain_plugin_events(world.cmd_rx.as_ref().expect("cmd_rx"));
            assert_eq!(
                received,
                vec![(
                    "resolve_result".to_string(),
                    serde_json::json!("3 files for Ada"),
                )]
            );
        }
        "remove_override or clear_overrides (per-locale or global) restores the underlying catalog values" =>
        {
            world
                .host
                .as_mut()
                .expect("host")
                .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "remove_override",
                    "en\nnav.home",
                )));
            assert_eq!(world.engine().t("nav.home"), "Startup Home");

            // Per-locale clear_overrides
            world
                .engine()
                .set_override("en", "nav.home", "Temp EN")
                .expect("re-set en override");
            assert_eq!(
                world
                    .engine()
                    .clear_overrides(Some("en"))
                    .expect("clear en overrides"),
                1
            );
            assert_eq!(world.engine().t("nav.home"), "Startup Home");
            // Global clear_overrides removes remaining fr override too
            world
                .host
                .as_mut()
                .expect("host")
                .dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "clear_overrides",
                    "",
                )));
            world.engine().set_locale("fr").expect("fr");
            assert_eq!(world.engine().t("nav.home"), "Accueil Dynamique");
        }
        r#"catalogs loaded for "en" (default), "zh", "zh-Hant", and "zh-Hant-TW""# => {
            let engine = I18nEngine::new("en").expect("init en");
            engine
                .load_catalog_json(
                    "en",
                    r#"{"only_en":"English Fallback","only_zh":"EN ZH","only_hant":"EN Hant","tw_key":"EN TW"}"#,
                )
                .expect("load en");
            engine
                .load_catalog_json(
                    "zh",
                    r#"{"only_zh":"简体中文","only_hant":"ZH Hant","tw_key":"ZH TW"}"#,
                )
                .expect("load zh");
            engine
                .load_catalog_json("zh-Hant", r#"{"only_hant":"繁體中文","tw_key":"Hant TW"}"#)
                .expect("load zh-Hant");
            engine
                .load_catalog_json("zh-Hant-TW", r#"{"tw_key":"臺灣正體"}"#)
                .expect("load zh-Hant-TW");
            world.engine = Some(engine);
        }
        r#"the active locale is set to "zh_hant_tw""# => {
            world
                .engine()
                .set_locale("zh_hant_tw")
                .expect("set zh_hant_tw");
        }
        r#"the locale canonicalizes to "zh-Hant-TW""# => {
            assert_eq!(world.engine().current_locale().as_str(), "zh-Hant-TW");
            assert_eq!(
                Locale::parse("zh_hant_tw").expect("parse").as_str(),
                "zh-Hant-TW"
            );
        }
        r#"key lookups walk "zh-Hant-TW" -> "zh-Hant" -> "zh" -> "en" in order"# => {
            let engine = world.engine();
            let default_en = Locale::parse("en").expect("en");
            let chain: Vec<String> = engine
                .current_locale()
                .fallback_chain(Some(&default_en))
                .into_iter()
                .map(|l| l.to_string())
                .collect();
            assert_eq!(chain, vec!["zh-Hant-TW", "zh-Hant", "zh", "en"]);
            assert_eq!(engine.t("tw_key"), "臺灣正體");
            assert_eq!(engine.t("only_hant"), "繁體中文");
            assert_eq!(engine.t("only_zh"), "简体中文");
            assert_eq!(engine.t("only_en"), "English Fallback");
        }
        "per-locale direction overrides inherit across subtag fallbacks until cleared" => {
            let engine = world.engine();
            assert_eq!(
                engine.direction_for("ar-EG").expect("ar-EG default"),
                TextDirection::Rtl
            );
            engine
                .set_direction_override("ar", TextDirection::Ltr)
                .expect("override ar -> Ltr");
            assert_eq!(
                engine.direction_for("ar-EG").expect("ar-EG inherits ar"),
                TextDirection::Ltr
            );
            assert_eq!(
                engine.direction_for("ar-SA").expect("ar-SA inherits ar"),
                TextDirection::Ltr
            );
            assert!(
                engine
                    .clear_direction_override("ar")
                    .expect("clear ar override")
            );
            assert_eq!(
                engine.direction_for("ar-EG").expect("ar-EG restored"),
                TextDirection::Rtl
            );
        }
        "an I18nEngine with an I18nEventListener and AppHandle attached" => {
            let engine = I18nEngine::new("en").expect("init en");
            let events = Arc::new(Mutex::new(Vec::new()));
            engine.add_listener(Arc::new(RecordingI18nListener {
                events: Arc::clone(&events),
            }));
            let mut host = AppLifecycle::with_target_and_capacity(
                "I18nPolicyBdd",
                "dev.draki.i18n.policy",
                EngineKind::Iced,
                TargetPlatform::Macos,
                32,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(I18nPlugin::with_engine(engine.clone()))
                .expect("register I18nPlugin");
            host.boot().expect("boot lifecycle");

            world.engine = Some(engine);
            world.host = Some(host);
            world.cmd_rx = Some(cmd_rx);
            world.listener_events = Some(events);
        }
        "a missing translation key is requested under ReturnKey, ReturnEmpty, and CustomPlaceholder policies" =>
        {
            let engine = world.engine();
            engine.set_missing_key_policy(MissingKeyPolicy::ReturnKey);
            let r1 = engine.t("missing.alpha");
            engine.set_missing_key_policy(MissingKeyPolicy::ReturnEmpty);
            let r2 = engine.t("missing.beta");
            engine.set_missing_key_policy(MissingKeyPolicy::CustomPlaceholder(
                "[[{key}]]".to_string(),
            ));
            let r3 = engine.t("missing.gamma");
            world.missing_policy_results = vec![r1, r2, r3];
        }
        "each policy returns the configured fallback text and emits MissingKey events" => {
            assert_eq!(
                world.missing_policy_results,
                vec![
                    "missing.alpha".to_string(),
                    String::new(),
                    "[[missing.gamma]]".to_string(),
                ]
            );
            let en = Locale::parse("en").expect("en");
            let recorded = world
                .listener_events
                .as_ref()
                .expect("listener events")
                .lock()
                .expect("listener mutex")
                .clone();
            assert_eq!(
                recorded,
                vec![
                    I18nEvent::MissingKey {
                        locale: en.clone(),
                        key: "missing.alpha".to_string(),
                    },
                    I18nEvent::MissingKey {
                        locale: en.clone(),
                        key: "missing.beta".to_string(),
                    },
                    I18nEvent::MissingKey {
                        locale: en,
                        key: "missing.gamma".to_string(),
                    },
                ]
            );
            let host_events = drain_plugin_events(world.cmd_rx.as_ref().expect("cmd_rx"));
            assert_eq!(host_events.len(), 3);
            assert!(host_events.iter().all(|(k, _)| k == "missing_key"));
        }
        r#"malformed JSON, missing catalog files, invalid keys, and malformed plugin command payloads report typed I18nError or "error" PluginEvent messages without panicking"# =>
        {
            let engine = world.engine();
            assert!(matches!(
                engine.load_catalog_json("en", "{bad-json"),
                Err(I18nError::InvalidJson { ref locale, .. }) if locale == "en"
            ));
            let missing_seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
            let missing = std::env::temp_dir().join(format!(
                "draki_i18n_missing_{}_{}.json",
                std::process::id(),
                missing_seq
            ));
            let _ = std::fs::remove_file(&missing);
            engine.set_allowed_roots(vec![std::env::temp_dir()]);
            match engine.load_catalog_file("en", &missing) {
                Err(I18nError::Io { path, source }) => {
                    assert_eq!(path, missing);
                    assert_eq!(source.kind(), ErrorKind::NotFound);
                }
                other => panic!("expected I18nError::Io(NotFound), got {other:?}"),
            }
            assert!(matches!(
                engine.set_override("en", "   ", "val"),
                Err(I18nError::InvalidKey { .. })
            ));
            engine
                .set_override("en", "broken.tpl", "{unclosed")
                .expect("install malformed template");
            assert!(matches!(
                engine.format("broken.tpl", &[("x", FormatValue::from(1))]),
                Err(I18nError::MessageSyntax { .. })
            ));
            // Drain the `override_updated` event from installing `broken.tpl`.
            let _ = drain_plugin_events(world.cmd_rx.as_ref().expect("cmd_rx"));

            let host = world.host.as_mut().expect("host");
            for (cmd, bad_payload) in [
                ("set_locale", "bad--locale"),
                ("load_json", "en\n{malformed"),
                ("resolve", ""),
                ("unknown_cmd", "payload"),
            ] {
                host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    cmd,
                    bad_payload,
                )));
            }
            let received = drain_plugin_events(world.cmd_rx.as_ref().expect("cmd_rx"));
            assert_eq!(received.len(), 4);
            assert!(received.iter().all(|(kind, body)| {
                kind == "error" && body["error"].as_str().is_some_and(|s| !s.is_empty())
            }));
        }
        "shutting down the lifecycle or dropping I18nPlugin detaches the AppHandle cleanly via RAII" =>
        {
            let engine = world.engine().clone();
            let mut host = world.host.take().expect("host");
            let cmd_rx = world.cmd_rx.as_ref().expect("cmd_rx");
            host.shutdown();

            // After lifecycle shutdown, mutating engine must NOT emit onto the still-open channel.
            engine
                .load_catalog_json("de", r#"{"ok":"OK"}"#)
                .expect("engine still usable standalone");
            assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));

            // Dropping the lifecycle drops the last AppHandle; since I18nPlugin detached its clone,
            // the command channel disconnects cleanly.
            drop(host);
            assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Disconnected));
        }
        other => panic!("Unmatched Rust BDD step on line {}: {:?}", step.line, other),
    }
}

#[test]
fn bdd_i18n_dynamic_rust_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/features/11_i18n_dynamic.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<I18nWorld>(&feature, "rust", execute_step);
    assert_eq!(
        executed, 5,
        "expected all 5 @rust scenarios in 11_i18n_dynamic.feature"
    );
}
