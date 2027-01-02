use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use draki_plugin_i18n::{
    CatalogFormat, I18nEngine, I18nError, I18nPlugin, Locale, PLUGIN_NAME, TextDirection,
    i18n_args, include_i18n_engine, include_locales, negotiate_locale, normalize_posix_locale_tag,
};
use draki_runtime::mock_io::{MockIoHub, install_scoped};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, EngineKind, PluginEvent,
    SystemEvent, TargetPlatform,
};
use serde_json::Value;

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempLocalesDir {
    root: PathBuf,
}

impl TempLocalesDir {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "draki_i18n_locales_{}_{}_{}",
            prefix,
            std::process::id(),
            seq
        ));
        std::fs::create_dir_all(&root).expect("create temp locales dir");
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(full, content).expect("write locale fixture");
    }
}

impl Drop for TempLocalesDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn drain_plugin_events(rx: &CommandReceiver) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let AppCommand::Plugin(pe) = cmd {
            assert_eq!(pe.plugin, PLUGIN_NAME);
            let parsed: Value =
                serde_json::from_str(&pe.payload).expect("plugin payload must be valid JSON");
            out.push((pe.kind, parsed));
        }
    }
    assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
    out
}

#[test]
fn compile_time_include_locales_macro_embeds_external_json_yaml_toml_and_v2_files() {
    let plugin = include_locales!(
        default = "en",
        "en" => "fixtures/locales/en.json",
        "zh-CN" => "fixtures/locales/zh-CN.yml",
        "ja" => "fixtures/locales/ja.toml",
    )
    .expect("compile-time include_locales! must validate and load external locale files");

    let engine = plugin.engine();
    let avail: Vec<String> = engine
        .available_locales()
        .into_iter()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(avail, vec!["en", "ja", "zh-CN"]);

    assert_eq!(engine.t("settings.appearance"), "Appearance");
    assert_eq!(
        engine
            .format("items.count", &i18n_args!("count" => 1))
            .unwrap(),
        "1 item"
    );

    engine.set_locale("zh-CN").unwrap();
    assert_eq!(engine.t("settings.appearance"), "外观");
    assert_eq!(engine.t("app.tagline"), "原生 TSX 桌面界面");
    assert_eq!(
        engine
            .format("greeting", &i18n_args!("name" => "Ada"))
            .unwrap(),
        "你好，Ada！"
    );

    engine.set_locale("ja").unwrap();
    assert_eq!(engine.t("settings.title"), "設定");
    assert_eq!(
        engine
            .format("items.count", &i18n_args!("count" => 5))
            .unwrap(),
        "5 件"
    );

    let shared_engine = include_i18n_engine!(
        default = "en",
        shared = "fixtures/shared_v2.yml",
    )
    .expect("compile-time include_i18n_engine! must load rust-i18n _version 2 catalog");

    assert_eq!(shared_engine.t("tray.show"), "Show Window");
    shared_engine.set_locale("zh-CN").unwrap();
    assert_eq!(shared_engine.t("tray.show"), "显示主窗口");
    assert_eq!(
        shared_engine
            .format("tray.quit", &i18n_args!("app" => "Spark"))
            .unwrap(),
        "退出 Spark"
    );
}

#[test]
fn discovers_flat_and_namespaced_locales_directories_across_json_yaml_and_toml() {
    let dir = TempLocalesDir::new("mixed");
    dir.write(
        "en/index.json",
        r#"{"greeting":"Hello, {name}!","notes":"Line 1\nLine 2"}"#,
    );
    dir.write(
        "en/settings/general.yml",
        "---\ntitle: General Settings\nlanguage: Language\n",
    );
    dir.write(
        "zh_CN/index.yml",
        "greeting: \"你好，{name}！\"\nnotes: |-\n  第一行\n  第二行\n",
    );
    dir.write(
        "zh_CN/settings/general.toml",
        "title = \"通用设置\"\nlanguage = '界面语言'\n",
    );
    dir.write(
        "ar.yaml",
        "greeting: \"مرحباً، {name}!\"\nnotes: \"سطر 1\\nسطر 2\"\nsettings:\n  general:\n    title: الإعدادات العامة\n    language: اللغة\n",
    );

    let plugin = I18nPlugin::from_locales_dir(&dir.root, "en").expect("from_locales_dir");
    let engine = plugin.engine();
    engine
        .validate_catalogs(false)
        .expect("all three locales share identical key sets and placeholders");

    assert_eq!(engine.t("settings.general.title"), "General Settings");
    assert_eq!(engine.t("notes"), "Line 1\nLine 2");

    engine.set_locale("zh-CN").unwrap();
    assert_eq!(engine.t("settings.general.title"), "通用设置");
    assert_eq!(engine.t("settings.general.language"), "界面语言");
    assert_eq!(engine.t("notes"), "第一行\n第二行");

    // Verify YAML 1.2 folded block scalar empty-line folding parity with TypeScript.
    engine
        .load_catalog_yaml("zh-CN", "folded_summary: >-\n  甲\n  乙\n\n  丙\n")
        .unwrap();
    assert_eq!(engine.t("folded_summary"), "甲 乙\n丙");

    engine.set_locale("ar").unwrap();
    assert_eq!(engine.direction(), TextDirection::Rtl);
    assert_eq!(engine.t("settings.general.language"), "اللغة");
}

#[test]
fn mock_io_discovers_locales_dir_negotiates_system_locale_and_runs_dual_engine_plugin_commands() {
    let hub = Arc::new(MockIoHub::new());
    hub.i18n_set_system_locale(Some("zh_CN.UTF-8".to_string()));
    hub.i18n_set_file(
        "/virtual/app/locales/en.json",
        r#"{"tray":{"show":"Show","quit":"Quit {app}"},"only_en":"Fallback EN"}"#,
    );
    hub.i18n_set_file(
        "/virtual/app/locales/zh-CN.yml",
        "tray:\n  show: 显示窗口\n  quit: \"退出 {app}\"\n",
    );
    let _guard = install_scoped(Arc::clone(&hub));

    let engine = I18nEngine::from_locales_dir("/virtual/app/locales", "en")
        .expect("from_locales_dir via MockIoHub with zero disk I/O");

    // Partial locale diagnostic reports `only_en` missing in `zh-CN`, while fallback resolves it cleanly.
    let diag = engine.diagnose_catalogs().unwrap();
    assert!(!diag.is_clean(false));
    assert!(diag.is_clean(true));
    assert_eq!(
        diag.missing_keys.get(&Locale::parse("zh-CN").unwrap()),
        Some(&vec!["only_en".to_string()])
    );

    // Negotiate `"system"` -> MockIoHub `"zh_CN.UTF-8"` -> `"zh-CN"`.
    let negotiated = engine.set_negotiated_locale("system").unwrap();
    assert_eq!(negotiated.as_str(), "zh-CN");
    assert_eq!(engine.t("tray.show"), "显示窗口");
    assert_eq!(engine.t("only_en"), "Fallback EN");

    // Verify dual-engine parity (both GPUI and Iced) for load_yaml, load_toml, load_dir, and resolve.
    for engine_kind in [EngineKind::Gpui, EngineKind::Iced] {
        let local_engine = I18nEngine::new("en").unwrap();
        let mut host = AppLifecycle::with_target_and_capacity(
            "DualEngineLocaleFiles",
            "dev.draki.i18n.files",
            engine_kind,
            TargetPlatform::Macos,
            32,
        );
        let rx = host.command_receiver();
        host.register_plugin(I18nPlugin::with_engine(local_engine.clone()))
            .unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "load_dir",
            r#"{"path":"/virtual/app/locales"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "load_yaml",
            r#"{"locale":"fr","yaml":"tray:\n  show: Afficher\n  quit: \"Quitter {app}\"\n"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "load_toml",
            r#"{"locale":"ja","toml":"[tray]\nshow = \"表示\"\nquit = \"{app} を終了\"\n"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set_locale",
            r#"{"locale":"ja"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "resolve",
            r#"{"key":"tray.quit","args":{"app":"Draki"}}"#,
        )));
        // Missing directory emits `load_file_error` rather than `error`.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "load_dir",
            r#"{"path":"/virtual/nonexistent"}"#,
        )));

        let events = drain_plugin_events(&rx);
        assert!(
            events
                .iter()
                .any(|(k, v)| k == "resolve_result" && v == &serde_json::json!("Draki を終了")),
            "expected resolve_result on {engine_kind:?}, got {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|(k, v)| k == "load_file_error" && v["command"] == "load_dir"),
            "expected load_file_error for missing load_dir on {engine_kind:?}"
        );
        host.shutdown();
    }
}

#[test]
fn validates_missing_keys_placeholder_mismatches_duplicate_files_and_locale_negotiation() {
    // 1. Missing key rejected when allow_partial_locales = false
    let engine = I18nEngine::new("en").unwrap();
    engine
        .load_catalog_yaml("en", "a: Alpha\nb: Beta\n")
        .unwrap();
    engine.load_catalog_toml("zh-CN", "a = \"甲\"\n").unwrap();
    let err = engine.validate_catalogs(false).unwrap_err();
    assert!(
        matches!(err, I18nError::CatalogValidation { ref reason } if reason.contains("zh-CN") && reason.contains("b")),
        "unexpected error: {err:?}"
    );
    assert!(engine.validate_catalogs(true).is_ok());

    // 2. Placeholder mismatch rejected even when allow_partial_locales = true
    let mismatch_engine = I18nEngine::new("en").unwrap();
    mismatch_engine
        .load_catalog_json("en", r#"{"greet":"Hello, {name}!"}"#)
        .unwrap();
    mismatch_engine
        .load_catalog_yaml("zh-CN", "greet: \"你好，{user}！\"\n")
        .unwrap();
    let mismatch_err = mismatch_engine.validate_catalogs(true).unwrap_err();
    assert!(
        matches!(mismatch_err, I18nError::CatalogValidation { ref reason } if reason.contains("placeholder mismatch") && reason.contains("greet")),
        "unexpected error: {mismatch_err:?}"
    );

    // 3. Invalid ICU syntax inside external catalog caught by validate_catalogs
    let bad_icu = I18nEngine::new("en").unwrap();
    bad_icu
        .load_catalog_toml("en", "broken = \"{count, plural, one {#}}\"\n")
        .unwrap();
    assert!(matches!(
        bad_icu.validate_catalogs(true),
        Err(I18nError::MessageSyntax { .. })
    ));

    // 4. Duplicate top-level locale files (`en.json` and `en.yml`) rejected in load_locales_dir
    let dup_dir = TempLocalesDir::new("dup");
    dup_dir.write("en.json", r#"{"k":"1"}"#);
    dup_dir.write("en.yml", "k: '1'\n");
    assert!(matches!(
        I18nEngine::from_locales_dir(&dup_dir.root, "en"),
        Err(I18nError::CatalogFormat { ref reason, .. }) if reason.contains("duplicate top-level locale files")
    ));

    // 5. POSIX normalization and locale negotiation edge cases
    assert_eq!(
        normalize_posix_locale_tag("zh_CN.UTF-8"),
        Some("zh-CN".to_string())
    );
    assert_eq!(
        normalize_posix_locale_tag("en_US@euro"),
        Some("en-US".to_string())
    );
    assert_eq!(normalize_posix_locale_tag("C"), None);
    assert_eq!(normalize_posix_locale_tag("POSIX"), None);

    let en = Locale::parse("en").unwrap();
    let zh_cn = Locale::parse("zh-CN").unwrap();
    let available = vec![en.clone(), zh_cn.clone()];
    assert_eq!(negotiate_locale("zh_CN.UTF-8", &available, &en), zh_cn);
    assert_eq!(negotiate_locale("zh-Hans-CN", &available, &en), zh_cn);
    assert_eq!(negotiate_locale("en-GB", &available, &en), en);
    assert_eq!(negotiate_locale("fr-FR", &available, &en), en);
    assert_eq!(negotiate_locale("system", &available, &en), en);

    // Format detection helpers
    assert_eq!(
        CatalogFormat::from_extension(".yml"),
        Some(CatalogFormat::Yaml)
    );
    assert_eq!(
        CatalogFormat::from_extension("TOML"),
        Some(CatalogFormat::Toml)
    );
    assert_eq!(CatalogFormat::from_extension("txt"), None);
}
