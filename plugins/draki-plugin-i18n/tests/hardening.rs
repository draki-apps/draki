use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use draki_plugin_i18n::{
    CatalogFileLoader, CatalogFormat, DiscoveredLocaleFile, I18nEngine, I18nError, I18nEvent,
    I18nEventListener, I18nPlugin, Locale, MissingKeyPolicy, PLUGIN_NAME, TextDirection, i18n_args,
    include_i18n_engine, include_locales, negotiate_locale, negotiate_locales,
    normalize_posix_locale_tag,
};
use draki_runtime::mock_io::{MockIoHub, install_scoped};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, EngineKind, PluginEvent,
    SystemEvent, TargetPlatform,
};
use serde_json::Value;

static HARDENING_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard {
    root: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let seq = HARDENING_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "draki_i18n_hardening_{}_{}_{}",
            tag,
            std::process::id(),
            seq
        ));
        std::fs::create_dir_all(&root).expect("create temp dir");
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(&full, content).expect("write temp file");
        full
    }
}

impl Drop for TempDirGuard {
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

struct ReentrantAndPanicListener {
    engine: I18nEngine,
    should_panic: AtomicBool,
}

impl I18nEventListener for ReentrantAndPanicListener {
    fn on_i18n_event(&self, event: &I18nEvent) {
        // Verify re-entrant read access does not deadlock during event emission.
        let _ = self.engine.current_locale();
        let _ = self.engine.direction();
        if matches!(event, I18nEvent::MissingKey { .. })
            && self.should_panic.swap(false, Ordering::SeqCst)
        {
            panic!("simulated listener panic");
        }
    }
}

struct MultiLocaleSystemLoader {
    locales: Vec<String>,
}

impl CatalogFileLoader for MultiLocaleSystemLoader {
    fn read_catalog_file(
        &self,
        path: &Path,
        _allowed_roots: &[PathBuf],
    ) -> Result<String, I18nError> {
        Err(I18nError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(ErrorKind::NotFound, "unused"),
        })
    }

    fn list_locale_files(
        &self,
        dir: &Path,
        _allowed_roots: &[PathBuf],
    ) -> Result<Vec<DiscoveredLocaleFile>, I18nError> {
        Err(I18nError::Io {
            path: dir.to_path_buf(),
            source: std::io::Error::new(ErrorKind::NotFound, "unused"),
        })
    }

    fn system_locale(&self) -> Option<String> {
        self.locales.first().cloned()
    }

    fn system_locales(&self) -> Vec<String> {
        self.locales.clone()
    }
}

#[test]
fn hot_path_t_and_t_with_args_fast_paths_static_and_interpolated_lookups_with_reentrant_safety() {
    let engine = I18nEngine::new("en").unwrap();
    engine
        .load_catalog_json(
            "en",
            r#"{
                "static_title": "Draki Workspace",
                "escaped_braces": "Literal {{braces}} ok",
                "greet": "Hello, {name}!",
                "count_msg": "{count, plural, one {# file} other {# files}}"
            }"#,
        )
        .unwrap();
    engine
        .load_catalog_json(
            "zh-CN",
            r#"{
                "static_title": "Draki 工作区",
                "greet": "你好，{name}！"
            }"#,
        )
        .unwrap();
    engine
        .load_catalog_json(
            "zh-Hans-CN",
            r#"{
                "greet": "欢迎回来，{name}！"
            }"#,
        )
        .unwrap();

    let listener = Arc::new(ReentrantAndPanicListener {
        engine: engine.clone(),
        should_panic: AtomicBool::new(true),
    });
    engine.add_listener(Arc::clone(&listener) as Arc<dyn I18nEventListener>);

    // Fast-path static literal (with and without extra args)
    assert_eq!(engine.t("static_title"), "Draki Workspace");
    assert_eq!(
        engine.t_with_args("static_title", &i18n_args!("unused" => "ignored")),
        "Draki Workspace"
    );
    assert_eq!(engine.t("escaped_braces"), "Literal {braces} ok");
    assert_eq!(
        engine.t_with_args("greet", &i18n_args!("name" => "Ada")),
        "Hello, Ada!"
    );
    assert_eq!(
        engine.t_with_args("count_msg", &i18n_args!("count" => 1)),
        "1 file"
    );

    // Extended lookup chain on active locale: `zh-Hans-CN` -> `zh-Hans` -> `zh-CN` -> `zh` -> `en`
    engine.set_locale("zh-Hans-CN").unwrap();
    assert_eq!(
        engine.t_with_args("greet", &i18n_args!("name" => "Ada")),
        "欢迎回来，Ada！"
    );
    // `static_title` is absent in `zh-Hans-CN`, must resolve from regional `zh-CN` before `en`!
    assert_eq!(engine.t("static_title"), "Draki 工作区");
    // `count_msg` is absent in both `zh-Hans-CN` and `zh-CN`, falls back to `en`!
    assert_eq!(
        engine.t_with_args("count_msg", &i18n_args!("count" => 3)),
        "3 files"
    );
    assert!(engine.has_key_for("zh-Hans-CN", "static_title").unwrap());
    assert_eq!(
        engine
            .format_for("zh-Hans-CN", "static_title", &[])
            .unwrap(),
        "Draki 工作区"
    );

    // Malformed OTA override degrades gracefully to raw template in `t_with_args` while `format` returns `Err`
    engine
        .set_override("zh-Hans-CN", "bad_ota", "Broken {unclosed")
        .unwrap();
    assert_eq!(
        engine.t_with_args("bad_ota", &i18n_args!("name" => "Ada")),
        "Broken {unclosed"
    );
    assert!(matches!(
        engine.format("bad_ota", &[]),
        Err(I18nError::MessageSyntax { .. })
    ));

    // Panic in a listener on a worker thread does not poison or break subsequent engine operations
    engine.set_missing_key_policy(MissingKeyPolicy::CustomPlaceholder("<{key}>".to_string()));
    let panic_engine = engine.clone();
    let join_res = std::thread::spawn(move || {
        let _ = panic_engine.t_with_args("nonexistent.key", &[]);
    })
    .join();
    assert!(join_res.is_err(), "expected simulated listener panic");

    // Engine remains 100% operational across reads, writes, and Debug formatting
    assert_eq!(
        engine.t_with_args("nonexistent.key", &[]),
        "<nonexistent.key>"
    );
    assert_eq!(engine.t("static_title"), "Draki 工作区");
    let dbg = format!("{engine:?}");
    assert!(dbg.contains("zh-Hans-CN"));

    // Multi-threaded hot-path stress across concurrent readers & locale switchers
    let barrier = Arc::new(Barrier::new(4));
    let mut threads = Vec::new();
    for tid in 0..4usize {
        let shared = engine.clone();
        let b = Arc::clone(&barrier);
        threads.push(std::thread::spawn(move || {
            b.wait();
            for i in 0..250usize {
                if tid == 0 && i % 25 == 0 {
                    let next = if (i / 25) % 2 == 0 {
                        "zh-Hans-CN"
                    } else {
                        "en"
                    };
                    shared.set_locale(next).unwrap();
                } else {
                    let title = shared.t("static_title");
                    assert!(title == "Draki Workspace" || title == "Draki 工作区");
                    let greet = shared.t_with_args("greet", &i18n_args!("name" => "Linus"));
                    assert!(greet.contains("Linus"));
                }
            }
        }));
    }
    for th in threads {
        th.join().expect("hot-path worker must succeed");
    }
}

#[test]
fn bcp47_posix_negotiation_chinese_script_affinity_and_rtl_script_precedence() {
    // Public `fallback_chain` contract remains unchanged while `extended_lookup_chain` adds `<lang>-<region>`
    let en = Locale::parse("en").unwrap();
    let zh_hans_cn = Locale::parse("zh_hans_cn").unwrap();
    let std_chain: Vec<String> = zh_hans_cn
        .fallback_chain(Some(&en))
        .into_iter()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(std_chain, vec!["zh-Hans-CN", "zh-Hans", "zh", "en"]);

    let ext_chain: Vec<String> = zh_hans_cn
        .extended_lookup_chain(Some(&en))
        .into_iter()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(
        ext_chain,
        vec!["zh-Hans-CN", "zh-Hans", "zh-CN", "zh", "en"]
    );

    // Chinese script-region affinity prevents `zh-Hant` / `zh-HK` from matching `zh-CN` when `zh-TW` exists
    let zh_cn = Locale::parse("zh-CN").unwrap();
    let zh_tw = Locale::parse("zh-TW").unwrap();
    let zh_hant = Locale::parse("zh-Hant").unwrap();
    let avail_cn_tw = vec![en.clone(), zh_cn.clone(), zh_tw.clone()];
    assert_eq!(negotiate_locale("zh-Hans-CN", &avail_cn_tw, &en), zh_cn);
    assert_eq!(negotiate_locale("zh-Hant", &avail_cn_tw, &en), zh_tw);
    assert_eq!(negotiate_locale("zh_HK.UTF-8", &avail_cn_tw, &en), zh_tw);

    let avail_cn_hant = vec![en.clone(), zh_cn.clone(), zh_hant.clone()];
    assert_eq!(
        negotiate_locale("zh_TW.UTF-8", &avail_cn_hant, &en),
        zh_hant
    );

    // Ordered multi-locale negotiation (`negotiate_locales` & `system_locales`)
    assert_eq!(
        negotiate_locales(
            &["system", "C.UTF-8", "fr_CA.UTF-8", "zh_Hans_CN.UTF-8"],
            &avail_cn_tw,
            &en
        ),
        zh_cn
    );
    assert_eq!(
        normalize_posix_locale_tag("en_US.UTF-8"),
        Some("en-US".to_string())
    );
    assert_eq!(normalize_posix_locale_tag("C.UTF-8"), None);
    assert_eq!(normalize_posix_locale_tag("posix"), None);

    // `from_preferred_locales` normalizes POSIX strings and skips C/POSIX/system
    let pref_engine = I18nEngine::from_preferred_locales(
        &[
            "system".to_string(),
            "C.UTF-8".to_string(),
            "en_US.UTF-8".to_string(),
        ],
        "en",
    )
    .unwrap();
    assert_eq!(pref_engine.current_locale().as_str(), "en-US");

    // Multi-locale `system_locales()` negotiation skips unsupported `fr-CA` to match `zh-CN`
    let multi_sys_engine =
        I18nEngine::new("en")
            .unwrap()
            .with_catalog_loader(Arc::new(MultiLocaleSystemLoader {
                locales: vec!["fr_CA.UTF-8".to_string(), "zh_Hans_CN.UTF-8".to_string()],
            }));
    multi_sys_engine
        .load_catalog_json("en", r#"{"k":"EN"}"#)
        .unwrap();
    multi_sys_engine
        .load_catalog_json("zh-CN", r#"{"k":"ZH"}"#)
        .unwrap();
    assert_eq!(
        multi_sys_engine.negotiate_locale("system").as_str(),
        "zh-CN"
    );

    // RTL detection: RTL languages + explicit script precedence (`ar-Latn` -> LTR, `ku-Arab` -> RTL)
    for rtl_tag in [
        "ar", "ar-SA", "he", "fa", "ur", "ckb", "iw", "ji", "ku-Arab",
    ] {
        assert_eq!(
            Locale::parse(rtl_tag).unwrap().default_direction(),
            TextDirection::Rtl,
            "{rtl_tag} should be RTL"
        );
    }
    for ltr_tag in ["en", "en-AR", "ar-Latn", "he-Latn", "ug-Latn"] {
        assert_eq!(
            Locale::parse(ltr_tag).unwrap().default_direction(),
            TextDirection::Ltr,
            "{ltr_tag} should be LTR"
        );
    }
}

#[test]
fn catches_flattened_key_collisions_duplicate_json_keys_bom_duplicate_locales_and_placeholder_parity()
 {
    let engine = I18nEngine::new("en").unwrap();

    // 1. Duplicate literal JSON keys (including `\uXXXX` unicode escape equivalents)
    assert!(matches!(
        engine.load_catalog_json("en", "{\"a\":\"1\",\"a\":\"2\"}"),
        Err(I18nError::CatalogFormat { ref reason, .. }) if reason.contains("duplicate JSON key `a`")
    ));
    assert!(matches!(
        engine.load_catalog_json("en", "{\"a\":\"1\",\"\\u0061\":\"2\"}"),
        Err(I18nError::CatalogFormat { ref reason, .. }) if reason.contains("duplicate JSON key `a`")
    ));
    assert!(matches!(
        engine.load_catalog_json("en", "\u{feff}   \n "),
        Err(I18nError::InvalidJson { ref message, .. }) if message.contains("empty")
    ));

    // 2. Prefix-vs-leaf flattened key collisions in single-file, load_catalog_map, _version: 2, and cross-file
    assert!(matches!(
        engine.load_catalog_json("en", r#"{"a":"leaf","a.b":"nested"}"#),
        Err(I18nError::CatalogFormat { ref reason, .. })
            if reason.contains("duplicate flattened key") && reason.contains("a.b")
    ));
    assert!(matches!(
        engine.load_catalog_json("en", r#"{"a.b":"nested","a":"leaf"}"#),
        Err(I18nError::CatalogFormat { ref reason, .. })
            if reason.contains("duplicate flattened key") && reason.contains("a.b")
    ));

    let mut bad_map = BTreeMap::new();
    bad_map.insert("nav".to_string(), "Nav".to_string());
    bad_map.insert("nav.home".to_string(), "Home".to_string());
    assert!(matches!(
        engine.load_catalog_map("en", bad_map),
        Err(I18nError::CatalogFormat { ref reason, .. }) if reason.contains("duplicate flattened key")
    ));

    assert!(matches!(
        engine.load_shared_catalog_str(
            CatalogFormat::Yaml,
            "_version: 2\nnav:\n  en: Leaf\n\"nav.home\":\n  en: Nested\n"
        ),
        Err(I18nError::CatalogFormat { ref reason, .. }) if reason.contains("duplicate flattened key")
    ));

    // Duplicate canonical locales in `_version: 2`
    assert!(matches!(
        engine.load_shared_catalog_str(
            CatalogFormat::Yaml,
            "_version: 2\ngreet:\n  zh_CN: 你好\n  zh-CN: 您好\n"
        ),
        Err(I18nError::CatalogFormat { ref locale, ref reason })
            if locale == "zh-CN" && reason.contains("both canonicalize to `zh-CN`")
    ));

    // Cross-file prefix-vs-leaf collision (`en/index.json` + `en/settings.yml`)
    let cross_dir = TempDirGuard::new("cross_collision");
    cross_dir.write("en/index.json", r#"{"settings":"Leaf"}"#);
    cross_dir.write("en/settings.yml", "theme: Dark\n");
    assert!(matches!(
        I18nEngine::from_locales_dir(&cross_dir.root, "en"),
        Err(I18nError::CatalogFormat { ref reason, .. })
            if reason.contains("duplicate flattened key") && reason.contains("settings.theme")
    ));

    // Duplicate canonical locale directories (`zh_CN/` vs `zh-CN/`) and file+dir (`zh_CN.json` vs `zh-CN/`)
    let dup_dirs = TempDirGuard::new("dup_dirs");
    dup_dirs.write("en.json", r#"{"a":"1","b":"2"}"#);
    dup_dirs.write("zh_CN/a.json", r#"{"a":"甲"}"#);
    dup_dirs.write("zh-CN/b.json", r#"{"b":"乙"}"#);
    assert!(matches!(
        I18nEngine::from_locales_dir(&dup_dirs.root, "en"),
        Err(I18nError::CatalogFormat { ref locale, ref reason })
            if locale == "zh-CN" && reason.contains("duplicate locale directories")
    ));

    let dup_mixed = TempDirGuard::new("dup_mixed");
    dup_mixed.write("en.json", r#"{"a":"1","b.c":"2"}"#);
    dup_mixed.write("zh_CN.json", r#"{"a":"甲"}"#);
    dup_mixed.write("zh-CN/b.json", r#"{"c":"乙"}"#);
    assert!(matches!(
        I18nEngine::from_locales_dir(&dup_mixed.root, "en"),
        Err(I18nError::CatalogFormat { ref locale, ref reason })
            if locale == "zh-CN" && reason.contains("duplicate locale sources")
    ));

    // Duplicate canonical locales rejected in `include_locales!` / `include_i18n_engine!`
    let dup_macro_res = include_locales!(
        default = "en",
        "en" => "fixtures/locales/en.json",
        "zh_CN" => "fixtures/locales/zh-CN.yml",
        "zh-CN" => "fixtures/locales/zh-CN.yml",
    );
    assert!(matches!(
        dup_macro_res,
        Err(I18nError::CatalogFormat { ref locale, ref reason })
            if locale == "zh-CN" && reason.contains("include_locales!")
    ));

    let shared_partial = include_i18n_engine!(
        default = "en",
        allow_partial = true,
        shared = "fixtures/shared_v2.yml",
    );
    assert!(shared_partial.is_ok());

    // UTF-8 BOM stripping on JSON, YAML, TOML files + empty non-locale dir ignored + plugin command payloads
    let bom_dir = TempDirGuard::new("bom");
    bom_dir.write("en.json", "\u{feff}{\"count_msg\":\"{count} items\"}");
    bom_dir.write("zh-CN.yml", "\u{feff}count_msg: \"{cnt} 个\"\n");
    std::fs::create_dir_all(bom_dir.root.join("unused_empty_folder")).unwrap();

    // Placeholder parity mismatch reports exact `[zh-CN:count_msg]` diagnostic
    let parity_err = I18nEngine::from_locales_dir(&bom_dir.root, "en").unwrap_err();
    assert!(
        matches!(parity_err, I18nError::CatalogValidation { ref reason } if reason.contains("[zh-CN:count_msg]")),
        "expected [zh-CN:count_msg] diagnostic, got {parity_err:?}"
    );

    // Fix placeholder and verify BOM-prefixed command payloads through I18nPlugin
    bom_dir.write("zh-CN.yml", "\u{feff}count_msg: \"{count} 个\"\n");
    let plugin = I18nPlugin::from_locales_dir(&bom_dir.root, "en").unwrap();
    let mut host = AppLifecycle::with_target_and_capacity(
        "BomPluginTest",
        "dev.draki.i18n.bom",
        EngineKind::Gpui,
        TargetPlatform::Macos,
        16,
    );
    let rx = host.command_receiver();
    host.register_plugin(plugin).unwrap();
    host.boot().unwrap();

    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_locale",
        "\u{feff}{\"locale\":\"zh-CN\"}",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        "\u{feff}{\"key\":\"count_msg\",\"args\":{\"count\":5}}",
    )));
    let events = drain_plugin_events(&rx);
    assert!(
        events
            .iter()
            .any(|(k, v)| k == "resolve_result" && v == &serde_json::json!("5 个")),
        "expected BOM-prefixed command payloads to resolve cleanly, got {events:?}"
    );
}

#[test]
fn enforces_symlink_traversal_and_parent_dir_safety_in_fs_and_mock_loaders() {
    // 1. MockIoCatalogLoader blocks `..` parent traversal
    {
        let hub = Arc::new(MockIoHub::new());
        hub.i18n_set_file("/virtual/secret.json", r#"{"k":"secret"}"#);
        hub.i18n_set_file("/virtual/app/locales/en.json", r#"{"k":"ok"}"#);
        let _guard = install_scoped(Arc::clone(&hub));

        let engine = I18nEngine::from_locales_dir("/virtual/app/locales", "en").unwrap();
        assert!(matches!(
            engine.load_catalog_file("en", "/virtual/app/locales/../../secret.json"),
            Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::PermissionDenied
        ));
        assert!(matches!(
            engine.load_locales_dir("/virtual/app/locales/.."),
            Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::PermissionDenied
        ));
    }

    // 2. Native FsCatalogLoader parent-dir traversal, non-regular file, and Unix symlink checks
    let sandbox = TempDirGuard::new("fs_security");
    let locales_root = sandbox.root.join("locales");
    std::fs::create_dir_all(&locales_root).unwrap();
    let outside_file = sandbox.write("outside.json", r#"{"leak":"nope"}"#);
    sandbox.write("locales/en.json", r#"{"ok":"yes"}"#);
    std::fs::create_dir_all(locales_root.join("subdir_not_file.json")).unwrap();

    let engine = I18nEngine::new("en").unwrap();
    engine.set_allowed_roots(vec![locales_root.clone()]);

    // `..` traversal rejected
    assert!(matches!(
        engine.load_catalog_file("en", locales_root.join("../outside.json")),
        Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::PermissionDenied
    ));
    // Directory masquerading as `.json` rejected on `load_catalog_file`
    assert!(matches!(
        engine.load_catalog_file("en", locales_root.join("subdir_not_file.json")),
        Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::InvalidInput
    ));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        // Leaf file symlink pointing outside allowed root -> rejected
        let leaf_link = locales_root.join("fr.json");
        symlink(&outside_file, &leaf_link).unwrap();
        assert!(matches!(
            engine.load_catalog_file("fr", &leaf_link),
            Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::PermissionDenied
        ));
        assert!(matches!(
            engine.load_locales_dir(&locales_root),
            Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::PermissionDenied
        ));
        std::fs::remove_file(&leaf_link).unwrap();

        // Intermediate directory symlink inside allowed root (even pointing to another dir inside root!) -> rejected
        let real_ns = locales_root.join("en");
        std::fs::create_dir_all(&real_ns).unwrap();
        std::fs::write(real_ns.join("common.json"), r#"{"a":"1"}"#).unwrap();

        let symlink_ns = locales_root.join("en-US");
        symlink(&real_ns, &symlink_ns).unwrap();
        assert!(matches!(
            engine.load_catalog_file("en-US", symlink_ns.join("common.json")),
            Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::PermissionDenied
        ));
        assert!(matches!(
            engine.load_locales_dir(&locales_root),
            Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::PermissionDenied
        ));
        std::fs::remove_file(&symlink_ns).unwrap();

        // Root directory symlink -> rejected
        let root_link = sandbox.root.join("locales_link");
        symlink(&locales_root, &root_link).unwrap();
        assert!(matches!(
            I18nEngine::from_locales_dir(&root_link, "en"),
            Err(I18nError::Io { ref source, .. }) if source.kind() == ErrorKind::PermissionDenied
        ));
    }
}
