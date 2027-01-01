use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};

use draki_runtime::{
    ALL_TARGETS, AppCommand, AppLifecycle, CommandTryRecvError, EngineKind, PluginEvent,
    SystemEvent, TargetPlatform,
};
use serde_json::Value;

use super::*;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    fn new(file_name: &str, content: &str) -> Self {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "draki_i18n_test_{}_{}_{}",
            std::process::id(),
            seq,
            file_name
        ));
        let guard = Self { path };
        std::fs::write(&guard.path, content).expect("write temp catalog file");
        guard
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

struct RecordingListener {
    events: Arc<Mutex<Vec<I18nEvent>>>,
}

impl I18nEventListener for RecordingListener {
    fn on_i18n_event(&self, event: &I18nEvent) {
        let mut guard = self.events.lock().expect("events mutex poisoned");
        guard.push(event.clone());
    }
}

fn drain_plugin_events(rx: &draki_runtime::CommandReceiver) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let AppCommand::Plugin(pe) = cmd {
            assert_eq!(pe.plugin, PLUGIN_NAME);
            let parsed: Value =
                serde_json::from_str(&pe.payload).expect("plugin event payload must be valid JSON");
            out.push((pe.kind, parsed));
        }
    }
    assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));
    out
}

#[test]
fn bcp47_locale_parsing_canonicalization_fallback_chains_and_direction() {
    let tw = Locale::parse("zh_hant_tw").unwrap();
    assert_eq!(tw.as_str(), "zh-Hant-TW");
    assert_eq!(tw.language(), "zh");
    assert_eq!(tw.script(), Some("Hant"));
    assert_eq!(tw.region(), Some("TW"));
    assert_eq!(tw.default_direction(), TextDirection::Ltr);

    let en_us = Locale::parse("en_US").unwrap();
    assert_eq!(en_us.as_str(), "en-US");
    assert_eq!(en_us.language(), "en");
    assert_eq!(en_us.script(), None);
    assert_eq!(en_us.region(), Some("US"));

    let default_en = Locale::parse("en").unwrap();
    let chain: Vec<String> = tw
        .fallback_chain(Some(&default_en))
        .into_iter()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(chain, vec!["zh-Hant-TW", "zh-Hant", "zh", "en"]);

    // Shared prefix with default_locale is deduplicated while preserving order.
    let en_gb = Locale::parse("en-GB").unwrap();
    let dedup_chain: Vec<String> = en_gb
        .fallback_chain(Some(&en_us))
        .into_iter()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(dedup_chain, vec!["en-GB", "en", "en-US"]);

    // Extlang, numeric UN M.49 region, variant, and private-use subtags.
    let ext = Locale::parse("zh-CMN-hans-cn").unwrap();
    assert_eq!(ext.as_str(), "zh-cmn-Hans-CN");
    let es_419 = Locale::parse("ES_419").unwrap();
    assert_eq!(es_419.as_str(), "es-419");
    assert_eq!(es_419.region(), Some("419"));
    let de_variant = Locale::parse("DE-1996").unwrap();
    assert_eq!(de_variant.as_str(), "de-1996");

    // Private-use fallback skips the dangling singleton (`en-x`).
    let custom = Locale::parse("en-x-custom").unwrap();
    assert_eq!(custom.as_str(), "en-x-custom");
    let custom_chain: Vec<String> = custom
        .fallback_chain(None)
        .into_iter()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(custom_chain, vec!["en-x-custom", "en"]);

    for rtl_tag in [
        "ar", "ar-EG", "he", "he-IL", "fa", "ur", "ps", "sd", "yi", "ug", "dv",
    ] {
        let loc = Locale::parse(rtl_tag).unwrap();
        assert_eq!(
            loc.default_direction(),
            TextDirection::Rtl,
            "{rtl_tag} must default to RTL"
        );
    }
    assert_eq!(
        Locale::parse("ku-arab").unwrap().default_direction(),
        TextDirection::Rtl
    );

    // Private-use 1-char subtags (`en-x-1`, `en-x-a-b`) are valid and preserve `en-x-a` in fallback.
    assert_eq!(Locale::parse("en-x-1").unwrap().as_str(), "en-x-1");
    let priv_chain: Vec<String> = Locale::parse("en-x-a-b")
        .unwrap()
        .fallback_chain(None)
        .into_iter()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(priv_chain, vec!["en-x-a-b", "en-x-a", "en"]);

    for bad in [
        "",
        "   ",
        " en",
        "en ",
        "123",
        "e",
        "en-",
        "-en",
        "en--US",
        "en__US",
        "en US",
        "en-!@#",
        "en-toolongsubtag",
        "en-x",
        "en-u-x-foo",
        "en-a-b-c",
    ] {
        assert!(
            matches!(Locale::parse(bad), Err(I18nError::InvalidLocale { .. })),
            "expected invalid locale error for `{bad}`"
        );
    }
}

#[test]
fn cldr_cardinal_plural_rules_across_language_families_and_boundaries() {
    let en = Locale::parse("en").unwrap();
    let de = Locale::parse("de").unwrap();
    assert_eq!(plural_category(&en, 0.0), PluralCategory::Other);
    assert_eq!(plural_category(&en, 1.0), PluralCategory::One);
    assert_eq!(plural_category(&en, -1.0), PluralCategory::One);
    assert_eq!(plural_category(&en, 2.0), PluralCategory::Other);
    assert_eq!(plural_category(&en, 1.5), PluralCategory::Other);
    assert_eq!(plural_category(&en, f64::NAN), PluralCategory::Other);
    assert_eq!(plural_category(&en, f64::INFINITY), PluralCategory::Other);
    assert_eq!(plural_category(&de, 1.0), PluralCategory::One);
    assert_eq!(plural_category(&de, 0.0), PluralCategory::Other);

    for ea in ["zh-Hans", "ja", "ko"] {
        let loc = Locale::parse(ea).unwrap();
        for n in [0.0, 1.0, 2.0, 5.0, 100.0] {
            assert_eq!(plural_category(&loc, n), PluralCategory::Other);
        }
    }

    let fr = Locale::parse("fr").unwrap();
    assert_eq!(plural_category(&fr, 0.0), PluralCategory::One);
    assert_eq!(plural_category(&fr, 0.5), PluralCategory::One);
    assert_eq!(plural_category(&fr, 1.0), PluralCategory::One);
    assert_eq!(plural_category(&fr, 1.5), PluralCategory::One);
    assert_eq!(plural_category(&fr, 2.0), PluralCategory::Other);
    assert_eq!(plural_category(&fr, 10.0), PluralCategory::Other);

    let ru = Locale::parse("ru").unwrap();
    assert_eq!(plural_category(&ru, 0.0), PluralCategory::Many);
    assert_eq!(plural_category(&ru, 1.0), PluralCategory::One);
    assert_eq!(plural_category(&ru, 2.0), PluralCategory::Few);
    assert_eq!(plural_category(&ru, 4.0), PluralCategory::Few);
    assert_eq!(plural_category(&ru, 5.0), PluralCategory::Many);
    assert_eq!(plural_category(&ru, 11.0), PluralCategory::Many);
    assert_eq!(plural_category(&ru, 12.0), PluralCategory::Many);
    assert_eq!(plural_category(&ru, 14.0), PluralCategory::Many);
    assert_eq!(plural_category(&ru, 21.0), PluralCategory::One);
    assert_eq!(plural_category(&ru, 22.0), PluralCategory::Few);
    assert_eq!(plural_category(&ru, 25.0), PluralCategory::Many);
    assert_eq!(plural_category(&ru, 1.5), PluralCategory::Other);

    // Polish diverges from Russian on 21 (Many in Polish vs One in Russian).
    let pl = Locale::parse("pl").unwrap();
    assert_eq!(plural_category(&pl, 0.0), PluralCategory::Many);
    assert_eq!(plural_category(&pl, 1.0), PluralCategory::One);
    assert_eq!(plural_category(&pl, 2.0), PluralCategory::Few);
    assert_eq!(plural_category(&pl, 12.0), PluralCategory::Many);
    assert_eq!(plural_category(&pl, 21.0), PluralCategory::Many);
    assert_eq!(plural_category(&pl, 22.0), PluralCategory::Few);
    assert_eq!(plural_category(&pl, 1.5), PluralCategory::Other);

    let ar = Locale::parse("ar").unwrap();
    assert_eq!(plural_category(&ar, 0.0), PluralCategory::Zero);
    assert_eq!(plural_category(&ar, 1.0), PluralCategory::One);
    assert_eq!(plural_category(&ar, 2.0), PluralCategory::Two);
    assert_eq!(plural_category(&ar, -2.0), PluralCategory::Two);
    assert_eq!(plural_category(&ar, 3.0), PluralCategory::Few);
    assert_eq!(plural_category(&ar, 10.0), PluralCategory::Few);
    assert_eq!(plural_category(&ar, 11.0), PluralCategory::Many);
    assert_eq!(plural_category(&ar, 99.0), PluralCategory::Many);
    assert_eq!(plural_category(&ar, 100.0), PluralCategory::Other);
    assert_eq!(plural_category(&ar, 101.0), PluralCategory::Other);
    assert_eq!(plural_category(&ar, 102.0), PluralCategory::Other);
    assert_eq!(plural_category(&ar, 103.0), PluralCategory::Few);
    assert_eq!(plural_category(&ar, 115.0), PluralCategory::Many);
    assert_eq!(plural_category(&ar, 1.5), PluralCategory::Other);
    // Finite integers >= 2^64 must not saturate to u64::MAX (...615).
    assert_eq!(plural_category(&ar, 1e20), PluralCategory::Other);
    assert_eq!(plural_category(&ru, 1e20), PluralCategory::Many);
    assert_eq!(plural_category(&pl, 1e20), PluralCategory::Many);
}

#[test]
fn icu_message_formatter_handles_variables_escapes_plurals_selects_and_boundaries() {
    let en = Locale::parse("en").unwrap();
    let ar = Locale::parse("ar").unwrap();

    assert_eq!(
        format_template(&en, "Static text", &i18n_args!()).unwrap(),
        "Static text"
    );
    assert_eq!(
        format_template(&en, "Hello, {name}!", &i18n_args!("name" => "Ada")).unwrap(),
        "Hello, Ada!"
    );
    // Duplicate argument keys resolve to the last binding.
    assert_eq!(
        format_template(
            &en,
            "Hello, {name}!",
            &i18n_args!("name" => "First", "name" => "Second")
        )
        .unwrap(),
        "Hello, Second!"
    );
    assert_eq!(
        format_template(
            &en,
            "Use {{literal}} braces for {var}.",
            &i18n_args!("var" => "x")
        )
        .unwrap(),
        "Use {literal} braces for x."
    );
    assert_eq!(
        format_template(
            &en,
            "Active={active}, ratio={ratio}",
            &i18n_args!("active" => true, "ratio" => 1.5_f64)
        )
        .unwrap(),
        "Active=true, ratio=1.5"
    );

    let plural_tpl = "{count, plural, zero {No files for {name}} one {# file for {name}} other {# files for {name}}}";
    assert_eq!(
        format_template(&en, plural_tpl, &i18n_args!("count" => 0, "name" => "Ada")).unwrap(),
        "No files for Ada"
    );
    assert_eq!(
        format_template(&en, plural_tpl, &i18n_args!("count" => 1, "name" => "Ada")).unwrap(),
        "1 file for Ada"
    );
    assert_eq!(
        format_template(
            &en,
            plural_tpl,
            &i18n_args!("count" => "2", "name" => "Ada")
        )
        .unwrap(),
        "2 files for Ada"
    );
    // Missing or non-numeric plural variable falls back to `other` with literal `#`.
    assert_eq!(
        format_template(&en, plural_tpl, &i18n_args!("name" => "Ada")).unwrap(),
        "# files for Ada"
    );
    assert_eq!(
        format_template(
            &en,
            plural_tpl,
            &i18n_args!("count" => "nan", "name" => "Ada")
        )
        .unwrap(),
        "# files for Ada"
    );

    // Exact matches (=0, =1) and offset:1 including adjusted==0 selecting `zero`.
    let exact_tpl = "{count, plural, offset:1 =0 {Nobody liked this} zero {{name} liked this} one {{name} and # other liked this} other {{name} and # others liked this}}";
    assert_eq!(
        format_template(&en, exact_tpl, &i18n_args!("count" => 0, "name" => "Ada")).unwrap(),
        "Nobody liked this"
    );
    assert_eq!(
        format_template(&en, exact_tpl, &i18n_args!("count" => 1, "name" => "Ada")).unwrap(),
        "Ada liked this"
    );
    assert_eq!(
        format_template(&en, exact_tpl, &i18n_args!("count" => 2, "name" => "Ada")).unwrap(),
        "Ada and 1 other liked this"
    );
    assert_eq!(
        format_template(&en, exact_tpl, &i18n_args!("count" => 5, "name" => "Ada")).unwrap(),
        "Ada and 4 others liked this"
    );

    // Nested select inside plural branch + Arabic 6-form plural.
    let nested_tpl = "{count, plural, one {{role, select, admin {Admin added # file} other {User added # file}}} other {{role, select, admin {Admin added # files} other {User added # files}}}}";
    assert_eq!(
        format_template(
            &en,
            nested_tpl,
            &i18n_args!("count" => 1, "role" => "admin")
        )
        .unwrap(),
        "Admin added 1 file"
    );
    assert_eq!(
        format_template(
            &en,
            nested_tpl,
            &i18n_args!("count" => 3, "role" => "guest")
        )
        .unwrap(),
        "User added 3 files"
    );

    let ar_plural = "{count, plural, zero {لا ملفات} one {ملف واحد} two {ملفان} few {# ملفات} many {# ملفاً} other {# ملف}}";
    assert_eq!(
        format_template(&ar, ar_plural, &i18n_args!("count" => 0)).unwrap(),
        "لا ملفات"
    );
    assert_eq!(
        format_template(&ar, ar_plural, &i18n_args!("count" => 1)).unwrap(),
        "ملف واحد"
    );
    assert_eq!(
        format_template(&ar, ar_plural, &i18n_args!("count" => 2)).unwrap(),
        "ملفان"
    );
    assert_eq!(
        format_template(&ar, ar_plural, &i18n_args!("count" => 5)).unwrap(),
        "5 ملفات"
    );
    assert_eq!(
        format_template(&ar, ar_plural, &i18n_args!("count" => 15)).unwrap(),
        "15 ملفاً"
    );
    assert_eq!(
        format_template(&ar, ar_plural, &i18n_args!("count" => 100)).unwrap(),
        "100 ملف"
    );

    let select_tpl =
        "{role, select, admin {Administrator ({name})} editor {Editor {{edit}}} other {Guest}}";
    assert_eq!(
        format_template(
            &en,
            select_tpl,
            &i18n_args!("role" => "admin", "name" => "Ada")
        )
        .unwrap(),
        "Administrator (Ada)"
    );
    assert_eq!(
        format_template(&en, select_tpl, &i18n_args!("role" => "editor")).unwrap(),
        "Editor {edit}"
    );
    assert_eq!(
        format_template(&en, select_tpl, &i18n_args!("role" => "viewer")).unwrap(),
        "Guest"
    );
    // Escaped braces inside branches: trailing `{{`, unpaired `}}`, and `\\#` inside plurals.
    assert_eq!(
        format_template(
            &en,
            "{role, select, other {open {{}}",
            &i18n_args!("role" => "x")
        )
        .unwrap(),
        "open {"
    );
    assert_eq!(
        format_template(
            &en,
            "{role, select, other {close }} here}}",
            &i18n_args!("role" => "x")
        )
        .unwrap(),
        "close } here"
    );
    assert_eq!(
        format_template(
            &en,
            "{role, select, a {close }} here} other {x}}",
            &i18n_args!("role" => "a")
        )
        .unwrap(),
        "close } here"
    );
    assert_eq!(
        format_template(
            &en,
            "{count, plural, other {path\\\\#}}",
            &i18n_args!("count" => 7)
        )
        .unwrap(),
        "path\\7"
    );
    // Escaped braces wrapping ICU blocks and inside nested plural/select branches.
    assert_eq!(
        format_template(
            &en,
            "{{ {a, select, x {hi} other {lo}} }}",
            &i18n_args!("a" => "x")
        )
        .unwrap(),
        "{ hi }"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {a, select, x {hi} other {lo}} }}",
            &i18n_args!("a" => "y")
        )
        .unwrap(),
        "{ lo }"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {a, select, x {hi} other {lo}}}}",
            &i18n_args!("a" => "x")
        )
        .unwrap(),
        "{ hi}"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {a, select, x {hi} other {lo}}}}",
            &i18n_args!("a" => "y")
        )
        .unwrap(),
        "{ lo}"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {n, plural, one {# item} other {# items}} }}",
            &i18n_args!("n" => 1)
        )
        .unwrap(),
        "{ 1 item }"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {n, plural, one {# item} other {# items}}}}",
            &i18n_args!("n" => 3)
        )
        .unwrap(),
        "{ 3 items}"
    );
    assert_eq!(
        format_template(
            &en,
            "{n, plural, one {{{ {r, select, a {A #} other {B #}} }}} other {{{ # }}}}",
            &i18n_args!("n" => 1, "r" => "a")
        )
        .unwrap(),
        "{ A 1 }"
    );
    assert_eq!(
        format_template(
            &en,
            "{n, plural, one {{{ {r, select, a {A #} other {B #}} }}} other {{{ # }}}}",
            &i18n_args!("n" => 5, "r" => "a")
        )
        .unwrap(),
        "{ 5 }"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {n, plural, one {{{ {r, select, a {A #} other {B #}} }}} other {{{ # }}}} }}",
            &i18n_args!("n" => 1, "r" => "b")
        )
        .unwrap(),
        "{ { B 1 } }"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {n, plural, one {{{ {r, select, a {A #} other {B #}} }}} other {{{ # }}}} }}",
            &i18n_args!("n" => 4, "r" => "b")
        )
        .unwrap(),
        "{ { 4 } }"
    );
    assert_eq!(
        format_template(
            &en,
            "{{foo}} {role, select, other {close }} here}}",
            &i18n_args!("role" => "x")
        )
        .unwrap(),
        "{foo} close } here"
    );
    assert_eq!(
        format_template(
            &en,
            "{{{{ {a, select, x {hi} other {lo}} }}}}",
            &i18n_args!("a" => "x")
        )
        .unwrap(),
        "{{ hi }}"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {a, select, x {hi} other {lo}} }} {{ {b, select, y {1} other {2}} }}",
            &i18n_args!("a" => "x", "b" => "z")
        )
        .unwrap(),
        "{ hi } { 2 }"
    );
    // Lookahead separates local `{{` from enclosing `{{` across sibling branches.
    assert_eq!(
        format_template(
            &en,
            "{{ {n, plural, one {a}}} other {b}}",
            &i18n_args!("n" => 1)
        )
        .unwrap(),
        "{ a}"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {n, plural, one {a}}} other {b}}",
            &i18n_args!("n" => 2)
        )
        .unwrap(),
        "{ b"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {n, plural, one {a}}} other {open {{}} }}",
            &i18n_args!("n" => 1)
        )
        .unwrap(),
        "{ a} }"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {n, plural, one {a}}} other {open {{}} }}",
            &i18n_args!("n" => 2)
        )
        .unwrap(),
        "{ open { }"
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {role, select, a {x}} } other {y}}",
            &i18n_args!("role" => "a")
        )
        .unwrap(),
        "{ x} "
    );
    assert_eq!(
        format_template(
            &en,
            "{{ {role, select, a {x}} } other {y}}",
            &i18n_args!("role" => "other")
        )
        .unwrap(),
        "{ y"
    );
    // 2^63 (`i64::MAX as f64`) must not saturate down to `i64::MAX` (`9223372036854775807`).
    let pow63 = 9_223_372_036_854_775_808.0_f64;
    let rendered_pow63 =
        format_template(&en, "{n, plural, other {#}}", &i18n_args!("n" => pow63)).unwrap();
    assert_eq!(rendered_pow63, format!("{pow63}"));
    assert_ne!(rendered_pow63, i64::MAX.to_string());

    let vars = extract_placeholders(nested_tpl).unwrap();
    assert_eq!(
        vars.into_iter().collect::<Vec<_>>(),
        vec!["count".to_string(), "role".to_string()]
    );

    let huge_digits = format!("1{}", "0".repeat(349));
    let huge_exact = format!("{{count, plural, ={huge_digits} {{huge}} other {{#}}}}");
    let huge_offset = format!("{{count, plural, offset:{huge_digits} other {{#}}}}");

    for bad in [
        "Hello {unclosed",
        "Stray } brace",
        "{{ {a, select, x {hi} other {lo}} }",
        "{count, plural, one {# item}}",
        "{role, select, admin {Admin}}",
        "{x, unknown, a {b}}",
        huge_exact.as_str(),
        huge_offset.as_str(),
    ] {
        assert!(
            matches!(
                format_template(&en, bad, &[]),
                Err(I18nError::MessageSyntax { .. })
            ),
            "expected syntax error for `{bad}`"
        );
    }
}

#[test]
fn engine_supports_nested_json_files_fallbacks_overrides_direction_and_missing_policies() {
    let engine = I18nEngine::new("en").unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    engine.add_listener(Arc::new(DummyI18nEventListener));
    engine.add_listener(Arc::new(RecordingListener {
        events: Arc::clone(&events),
    }));

    assert_eq!(
        engine
            .load_catalog_json(
                "en",
                r#"{"nav":{"home":"Home","settings":"Settings"},"greeting":"Hello, {name}!","broken":"{unclosed"}"#,
            )
            .unwrap(),
        4
    );
    assert_eq!(
        engine
            .load_catalog_json("zh", r#"{"nav":{"home":"首页"}}"#)
            .unwrap(),
        1
    );
    assert_eq!(
        engine
            .load_catalog_json("zh-Hant", r#"{"nav":{"home":"首頁"}}"#)
            .unwrap(),
        1
    );

    let temp_tw = TempFileGuard::new("zh_hant_tw.json", r#"{"greeting":"哈囉，{name}！"}"#);
    engine.set_allowed_roots(vec![temp_tw.path.parent().unwrap().to_path_buf()]);
    assert_eq!(
        engine
            .load_catalog_file("zh_hant_tw", &temp_tw.path)
            .unwrap(),
        1
    );

    engine.set_locale("zh_hant_tw").unwrap();
    // Re-setting the already-active locale must be idempotent (no duplicate LocaleChanged).
    engine.set_locale("zh-Hant-TW").unwrap();
    assert_eq!(engine.current_locale().as_str(), "zh-Hant-TW");
    assert_eq!(engine.direction(), TextDirection::Ltr);

    assert_eq!(
        engine
            .format("greeting", &i18n_args!("name" => "Ada"))
            .unwrap(),
        "哈囉，Ada！"
    );
    assert_eq!(engine.t("nav.home"), "首頁");
    assert_eq!(engine.t("nav.settings"), "Settings");
    assert!(engine.has_key("nav.settings"));
    assert!(!engine.has_key("does.not.exist"));

    // Malformed template returns Err(MessageSyntax) from format() and raw template from t().
    assert!(matches!(
        engine.format("broken", &[]),
        Err(I18nError::MessageSyntax { .. })
    ));
    assert_eq!(engine.t("broken"), "{unclosed");

    // OTA override priority and removal.
    engine
        .set_override("zh-Hant-TW", "nav.home", "工作區首頁")
        .unwrap();
    assert_eq!(engine.t("nav.home"), "工作區首頁");
    assert!(engine.remove_override("zh-Hant-TW", "nav.home").unwrap());
    assert!(!engine.remove_override("zh-Hant-TW", "nav.home").unwrap());
    assert_eq!(engine.t("nav.home"), "首頁");

    // Override-only locale appears in available_locales().
    engine.set_override("ko", "nav.home", "홈").unwrap();
    assert!(
        engine
            .available_locales()
            .iter()
            .any(|l| l.as_str() == "ko")
    );
    assert_eq!(engine.clear_overrides(Some("ko")).unwrap(), 1);

    // Direction auto-detection + parent-locale override inheritance + unload clearing direction.
    engine.set_locale("ar-EG").unwrap();
    assert_eq!(engine.direction(), TextDirection::Rtl);
    engine
        .set_direction_override("ar", TextDirection::Ltr)
        .unwrap();
    assert_eq!(engine.direction(), TextDirection::Ltr);
    assert_eq!(engine.direction_for("ar-SA").unwrap(), TextDirection::Ltr);
    assert!(engine.clear_direction_override("ar").unwrap());
    assert_eq!(engine.direction(), TextDirection::Rtl);

    // Unloading removes catalog, overrides, and direction overrides for that locale.
    engine
        .set_direction_override("zh-Hant-TW", TextDirection::Rtl)
        .unwrap();
    assert!(engine.unload_locale("zh-Hant-TW").unwrap());
    assert!(!engine.unload_locale("zh-Hant-TW").unwrap());
    assert_eq!(
        engine.direction_for("zh-Hant-TW").unwrap(),
        TextDirection::Ltr
    );
    let avail: Vec<String> = engine
        .available_locales()
        .into_iter()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(avail, vec!["en", "zh", "zh-Hant"]);

    // Missing-key policies.
    engine.set_missing_key_policy(MissingKeyPolicy::ReturnKey);
    assert_eq!(engine.t("missing.key"), "missing.key");
    engine.set_missing_key_policy(MissingKeyPolicy::ReturnEmpty);
    assert_eq!(engine.t("missing.key"), "");
    engine.set_missing_key_policy(MissingKeyPolicy::CustomPlaceholder("[[{key}]]".to_string()));
    assert_eq!(engine.t("missing.key"), "[[missing.key]]");

    // Structured error checks with exact field inspection.
    assert!(matches!(
        engine.load_catalog_json("en", "{bad json"),
        Err(I18nError::InvalidJson { ref locale, .. }) if locale == "en"
    ));
    assert!(matches!(
        engine.load_catalog_json("en", r#"{"bad": 42}"#),
        Err(I18nError::CatalogFormat { ref locale, ref reason })
            if locale == "en" && reason.contains("bad")
    ));
    assert!(matches!(
        engine.load_catalog_json("en", r#"{"a.b": "flat", "a": {"b": "nested"}}"#),
        Err(I18nError::CatalogFormat { ref locale, ref reason })
            if locale == "en" && reason.contains("duplicate flattened key")
    ));
    assert!(matches!(
        engine.load_catalog_file(
            "bad--locale",
            Path::new("/nonexistent/should_not_read.json")
        ),
        Err(I18nError::InvalidLocale { .. })
    ));
    let missing_path = Path::new("/nonexistent/draki/i18n/catalog.json");
    engine.set_allowed_roots(vec![PathBuf::from("/")]);
    match engine.load_catalog_file("en", missing_path) {
        Err(I18nError::Io { path, source }) => {
            assert_eq!(path, missing_path);
            assert_eq!(source.kind(), ErrorKind::NotFound);
        }
        other => panic!("expected I18nError::Io(NotFound), got {other:?}"),
    }

    // Assert exact ordered sequence of every I18nEvent emitted (verifying no duplicate LocaleChanged).
    let loc = |s: &str| Locale::parse(s).unwrap();
    let recorded = events.lock().expect("events mutex poisoned").clone();
    assert_eq!(
        recorded,
        vec![
            I18nEvent::CatalogLoaded {
                locale: loc("en"),
                key_count: 4,
            },
            I18nEvent::CatalogLoaded {
                locale: loc("zh"),
                key_count: 1,
            },
            I18nEvent::CatalogLoaded {
                locale: loc("zh-Hant"),
                key_count: 1,
            },
            I18nEvent::CatalogLoaded {
                locale: loc("zh-Hant-TW"),
                key_count: 1,
            },
            I18nEvent::LocaleChanged {
                from: loc("en"),
                to: loc("zh-Hant-TW"),
                direction: TextDirection::Ltr,
            },
            I18nEvent::OverrideUpdated {
                locale: loc("zh-Hant-TW"),
                key: "nav.home".to_string(),
            },
            I18nEvent::OverrideRemoved {
                locale: loc("zh-Hant-TW"),
                key: "nav.home".to_string(),
            },
            I18nEvent::OverrideUpdated {
                locale: loc("ko"),
                key: "nav.home".to_string(),
            },
            I18nEvent::OverridesCleared {
                locale: Some(loc("ko")),
                cleared: 1,
            },
            I18nEvent::LocaleChanged {
                from: loc("zh-Hant-TW"),
                to: loc("ar-EG"),
                direction: TextDirection::Rtl,
            },
            I18nEvent::MissingKey {
                locale: loc("ar-EG"),
                key: "missing.key".to_string(),
            },
            I18nEvent::MissingKey {
                locale: loc("ar-EG"),
                key: "missing.key".to_string(),
            },
            I18nEvent::MissingKey {
                locale: loc("ar-EG"),
                key: "missing.key".to_string(),
            },
        ]
    );
}

#[test]
fn plugin_integrates_with_lifecycle_and_handles_plugin_effect_commands_across_targets() {
    for target in ALL_TARGETS {
        let mut host = AppLifecycle::with_target_and_capacity(
            "I18nTest",
            "dev.draki.i18n.test",
            EngineKind::Iced,
            *target,
            8,
        );
        host.register_plugin(I18nPlugin::new("en").unwrap())
            .unwrap_or_else(|err| panic!("i18n plugin must support {target}: {err}"));
    }

    let engine = I18nEngine::new("en").unwrap();
    engine
        .load_catalog_json("en", r#"{"banner":"Default Banner"}"#)
        .unwrap();

    let temp_ja = TempFileGuard::new(
        "ja.json",
        r#"{"banner":"動的カタログ","items":"{count, plural, other {# 件}}"}"#,
    );
    engine.set_allowed_roots(vec![temp_ja.path.parent().unwrap().to_path_buf()]);

    let mut host = AppLifecycle::with_target_and_capacity(
        "DrakiI18nApp",
        "dev.draki.i18n",
        EngineKind::Gpui,
        TargetPlatform::Wasm,
        32,
    );
    let cmd_rx = host.command_receiver();
    host.register_plugin(I18nPlugin::with_engine(engine.clone()))
        .unwrap();
    host.boot().unwrap();

    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "load_json",
        "fr\n{\"banner\":\"Bannière\",\"files\":\"{count, plural, one {# fichier} other {# fichiers}}\"}",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "load_file",
        format!("ja\n{}", temp_ja.path.display()),
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_locale",
        "fr",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        "files\ncount:num\n1",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_override",
        "fr\nbanner\nBannière OTA",
    )));
    assert_eq!(engine.t("banner"), "Bannière OTA");
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "remove_override",
        "fr\nbanner",
    )));
    assert_eq!(engine.t("banner"), "Bannière");
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_override",
        "fr\nbanner\nBannière OTA 2",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "clear_overrides",
        "",
    )));
    assert_eq!(engine.t("banner"), "Bannière");
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_locale",
        "bad--locale",
    )));

    // Outbound loopback and unrelated plugin events must produce zero emitted events or state changes.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "locale_changed",
        r#"{"from":"en","to":"fr","direction":"ltr"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        "other-plugin",
        "set_locale",
        "ja",
    )));
    assert_eq!(engine.current_locale().as_str(), "fr");

    let received = drain_plugin_events(&cmd_rx);
    assert_eq!(
        received,
        vec![
            (
                "catalog_loaded".to_string(),
                serde_json::json!({"locale": "fr", "key_count": 2}),
            ),
            (
                "catalog_loaded".to_string(),
                serde_json::json!({"locale": "ja", "key_count": 2}),
            ),
            (
                "locale_changed".to_string(),
                serde_json::json!({"from": "en", "to": "fr", "direction": "ltr"}),
            ),
            ("resolve_result".to_string(), serde_json::json!("1 fichier"),),
            (
                "override_updated".to_string(),
                serde_json::json!({"locale": "fr", "key": "banner"}),
            ),
            (
                "override_removed".to_string(),
                serde_json::json!({"locale": "fr", "key": "banner"}),
            ),
            (
                "override_updated".to_string(),
                serde_json::json!({"locale": "fr", "key": "banner"}),
            ),
            (
                "overrides_cleared".to_string(),
                serde_json::json!({"locale": null, "cleared": 1}),
            ),
            (
                "error".to_string(),
                serde_json::json!({
                    "command": "set_locale",
                    "error": "invalid BCP-47 locale `bad--locale`: locale tag contains an empty subtag"
                }),
            ),
        ]
    );

    // Dropping host triggers RAII shutdown & detaches AppHandle so later mutations enqueue nothing.
    drop(host);
    engine.set_locale("ja").unwrap();
    assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Disconnected));
}

#[test]
fn json_plugin_payloads_typed_arg_hints_drop_raii_and_concurrent_access() {
    let engine = I18nEngine::new("en").unwrap();
    let mut initial = BTreeMap::new();
    initial.insert(
        "tag_count".to_string(),
        "{count, plural, one {Item \\#1 {{tag}}} other {Item \\# # {{tag}}}}".to_string(),
    );
    initial.insert("hello".to_string(), "Hi {name} ({code})!".to_string());
    assert_eq!(engine.load_catalog_map("en", initial).unwrap(), 2);

    assert_eq!(
        engine
            .format("tag_count", &i18n_args!("count" => 1))
            .unwrap(),
        "Item #1 {tag}"
    );
    assert_eq!(
        engine
            .format("tag_count", &i18n_args!("count" => 4))
            .unwrap(),
        "Item # 4 {tag}"
    );
    assert_eq!(engine.format("hello", &[]).unwrap(), "Hi {name} ({code})!");
    assert_eq!(
        engine
            .format_for(
                "en",
                "hello",
                &i18n_args!("name" => "Grace", "code" => "007")
            )
            .unwrap(),
        "Hi Grace (007)!"
    );
    assert_eq!(
        engine.resolve_raw("hello").as_deref(),
        Some("Hi {name} ({code})!")
    );
    assert!(engine.has_key_for("en-US", "hello").unwrap());
    assert!(validate_template("{count, plural, =0 {Zero} other {#}}").is_ok());

    let owned_args = format_args_vec([
        ("name", FormatValue::from("Linus")),
        ("code", FormatValue::from("42")),
    ]);
    assert_eq!(
        engine
            .format_owned(Some("en"), "hello", &owned_args)
            .unwrap(),
        "Hi Linus (42)!"
    );

    // Typed argument hints preserve string-formatted codes and parse numeric/boolean hints accurately.
    assert_eq!(
        parse_typed_arg_pair("code:str", "0042"),
        ("code".to_string(), FormatValue::Str("0042".to_string()))
    );
    assert_eq!(
        parse_typed_arg_pair("count:int", "7"),
        ("count".to_string(), FormatValue::Int(7))
    );
    assert_eq!(
        parse_typed_arg_pair("ratio:float", "2.5"),
        ("ratio".to_string(), FormatValue::Float(2.5))
    );
    assert_eq!(
        parse_typed_arg_pair("active:bool", "true"),
        ("active".to_string(), FormatValue::Bool(true))
    );
    assert_eq!(
        parse_typed_arg_pair("untyped_int", "9"),
        ("untyped_int".to_string(), FormatValue::Int(9))
    );
    assert_eq!(
        parse_typed_arg_pair("untyped_bool", "false"),
        ("untyped_bool".to_string(), FormatValue::Bool(false))
    );
    // Parse failure on a recognized type hint strips the suffix instead of leaking `key:hint`,
    // and non-finite floats (`NaN`, `inf`) degrade to strings rather than invalid Float values.
    assert_eq!(
        parse_typed_arg_pair("count:num", "abc"),
        ("count".to_string(), FormatValue::Str("abc".to_string()))
    );
    assert_eq!(
        parse_typed_arg_pair("count:num", "NaN"),
        ("count".to_string(), FormatValue::Str("NaN".to_string()))
    );
    assert_eq!(
        parse_typed_arg_pair("count:num", "inf"),
        ("count".to_string(), FormatValue::Str("inf".to_string()))
    );
    assert_eq!(
        parse_typed_arg_pair("flag:bool", "yes"),
        ("flag".to_string(), FormatValue::Str("yes".to_string()))
    );
    assert_eq!(
        parse_typed_arg_pair("untyped_nan", "NaN"),
        (
            "untyped_nan".to_string(),
            FormatValue::Str("NaN".to_string())
        )
    );

    // Direct Drop of I18nPlugin without prior on_shutdown() detaches AppHandle via RAII.
    {
        let drop_engine = I18nEngine::new("en").unwrap();
        let drop_host = AppLifecycle::with_target_and_capacity(
            "DropTest",
            "dev.draki.i18n.drop",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let drop_rx = drop_host.command_receiver();
        drop_engine.attach_handle(drop_host.handle().clone());
        let plugin = I18nPlugin::with_engine(drop_engine.clone());
        drop(plugin);
        drop_engine.set_locale("fr").unwrap();
        assert_eq!(drop_rx.try_recv(), Err(CommandTryRecvError::Empty));
    }

    // Locale serde roundtrip and error diagnostics.
    let loc_json = serde_json::to_string(&Locale::parse("zh_hant_tw").unwrap()).unwrap();
    assert_eq!(loc_json, "\"zh-Hant-TW\"");
    let parsed_loc: Locale = serde_json::from_str(&loc_json).unwrap();
    assert_eq!(parsed_loc.as_str(), "zh-Hant-TW");
    let serde_err = serde_json::from_str::<Locale>("\"bad--tag\"").unwrap_err();
    assert!(
        serde_err
            .to_string()
            .contains("invalid BCP-47 locale `bad--tag`"),
        "unexpected serde error: {serde_err}"
    );

    for bad_key in ["", "   ", " lead", "trail ", "bad\nkey"] {
        assert!(matches!(
            engine.set_override("en", bad_key, "x"),
            Err(I18nError::InvalidKey { .. })
        ));
    }
    assert!(matches!(
        engine.load_catalog_json("en", r#"["not", "object"]"#),
        Err(I18nError::CatalogFormat { .. })
    ));

    let mut host = AppLifecycle::with_target_and_capacity(
        "JsonI18n",
        "dev.draki.i18n.json",
        EngineKind::Iced,
        TargetPlatform::Macos,
        32,
    );
    let cmd_rx = host.command_receiver();
    host.register_plugin(I18nPlugin::with_engine(engine.clone()))
        .unwrap();
    host.boot().unwrap();

    let temp_de = TempFileGuard::new("de.json", r#"{"hello":"Hallo {name} ({code})!"}"#);
    engine.set_allowed_roots(vec![temp_de.path.parent().unwrap().to_path_buf()]);

    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "load_json",
        r#"{"locale":"es","catalog":{"hello":"Hola {name} ({code})!"}}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "load_json",
        r#"{"locale":"it","json":"{\"hello\":\"Ciao {name} ({code})!\"}"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "load_file",
        serde_json::json!({"locale": "de", "path": temp_de.path.to_string_lossy()}).to_string(),
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_locale",
        r#"{"locale":"de"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_override",
        r#"{"locale":"de","key":"hello","template":"Servus {name} ({code})!"}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        r#"{"locale":"de","key":"hello","args":{"name":"Ada","code":7}}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "remove_override",
        r#"{"locale":"de","key":"hello"}"#,
    )));
    assert_eq!(
        engine
            .format("hello", &i18n_args!("name" => "Ada", "code" => "01"))
            .unwrap(),
        "Hallo Ada (01)!"
    );

    // Install overrides across two locales and verify global clear_overrides("{}") clears both.
    engine
        .set_override("es", "hello", "Buenas {name} ({code})!")
        .unwrap();
    engine
        .set_override("de", "hello", "Moin {name} ({code})!")
        .unwrap();
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "clear_overrides",
        "{}",
    )));
    assert_eq!(
        engine
            .format_for("es", "hello", &i18n_args!("name" => "Ada", "code" => "01"))
            .unwrap(),
        "Hola Ada (01)!"
    );
    assert_eq!(
        engine
            .format_for("de", "hello", &i18n_args!("name" => "Ada", "code" => "01"))
            .unwrap(),
        "Hallo Ada (01)!"
    );

    // Verify all valid JSON command events emitted cleanly (zero errors so far).
    let valid_events = drain_plugin_events(&cmd_rx);
    assert_eq!(
        valid_events,
        vec![
            (
                "catalog_loaded".to_string(),
                serde_json::json!({"locale": "es", "key_count": 1}),
            ),
            (
                "catalog_loaded".to_string(),
                serde_json::json!({"locale": "it", "key_count": 1}),
            ),
            (
                "catalog_loaded".to_string(),
                serde_json::json!({"locale": "de", "key_count": 1}),
            ),
            (
                "locale_changed".to_string(),
                serde_json::json!({"from": "en", "to": "de", "direction": "ltr"}),
            ),
            (
                "override_updated".to_string(),
                serde_json::json!({"locale": "de", "key": "hello"}),
            ),
            (
                "resolve_result".to_string(),
                serde_json::json!("Servus Ada (7)!"),
            ),
            (
                "override_removed".to_string(),
                serde_json::json!({"locale": "de", "key": "hello"}),
            ),
            (
                "override_updated".to_string(),
                serde_json::json!({"locale": "es", "key": "hello"}),
            ),
            (
                "override_updated".to_string(),
                serde_json::json!({"locale": "de", "key": "hello"}),
            ),
            (
                "overrides_cleared".to_string(),
                serde_json::json!({"locale": null, "cleared": 2}),
            ),
        ]
    );

    // Dispatch malformed payloads and inspect each emitted error command & reason.
    for (cmd, bad_payload) in [
        ("load_json", "missing-newline"),
        ("set_override", "en\nonly-two-lines"),
        ("resolve", "hello\ndangling_key_without_value"),
        ("unknown_cmd", "payload"),
    ] {
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            cmd,
            bad_payload,
        )));
    }
    let error_events = drain_plugin_events(&cmd_rx);
    assert_eq!(error_events.len(), 4);
    for ev in &error_events {
        assert_eq!(ev.0, "error");
    }
    assert_eq!(error_events[0].1["command"], "load_json");
    assert!(
        error_events[0].1["error"]
            .as_str()
            .unwrap()
            .contains("expected `<locale>\\n<json>`")
    );
    assert_eq!(error_events[1].1["command"], "set_override");
    assert!(
        error_events[1].1["error"]
            .as_str()
            .unwrap()
            .contains("expected `<locale>\\n<key>\\n<template>`")
    );
    assert_eq!(error_events[2].1["command"], "resolve");
    assert!(
        error_events[2].1["error"]
            .as_str()
            .unwrap()
            .contains("key/value pairs")
    );
    assert_eq!(error_events[3].1["command"], "unknown_cmd");
    assert!(
        error_events[3].1["error"]
            .as_str()
            .unwrap()
            .contains("unknown i18n command `unknown_cmd`")
    );

    // Detach host before multi-threaded stress test and synchronize start with a Barrier.
    host.shutdown();
    let barrier = Arc::new(Barrier::new(4));
    let mut handles = Vec::new();
    for idx in 0..4 {
        let shared = engine.clone();
        let start = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            start.wait();
            for step in 0..100 {
                let target = if (idx + step) % 2 == 0 { "es" } else { "de" };
                shared.set_locale(target).unwrap();
                let rendered = shared
                    .format("hello", &i18n_args!("name" => "Team", "code" => "ok"))
                    .unwrap();
                assert!(rendered == "Hola Team (ok)!" || rendered == "Hallo Team (ok)!");
            }
        }));
    }
    for handle in handles {
        handle.join().expect("worker thread must not panic");
    }

    let dbg = format!("{engine:?}");
    assert!(dbg.contains("default_locale") && dbg.contains("en"));
    assert!(dbg.contains("catalog_count: 4"));
}

#[test]
fn i18n_supports_web_engine_and_navigator_locale_detection() {
    use draki_runtime::ALL_ENGINES;

    let plugin = I18nPlugin::new("en").unwrap();
    assert_eq!(plugin.supported_engines(), ALL_ENGINES);
    assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
    assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

    // On non-wasm targets, detect_web_locales returns an empty vector cleanly.
    assert!(detect_web_locales().is_empty());

    let web_engine = I18nEngine::with_web_navigator_locale("en-US").unwrap();
    assert_eq!(web_engine.default_locale().as_str(), "en-US");
    assert_eq!(web_engine.current_locale().as_str(), "en-US");
    assert!(matches!(
        I18nEngine::with_web_navigator_locale("bad--tag"),
        Err(I18nError::InvalidLocale { .. })
    ));

    // Preferred-locale selection picks the first valid BCP-47 tag while preserving fallback.
    let preferred = vec![
        "invalid--tag".to_string(),
        "fr_CA".to_string(),
        "de-DE".to_string(),
    ];
    let resolved = I18nEngine::from_preferred_locales(&preferred, "en").unwrap();
    assert_eq!(resolved.default_locale().as_str(), "en");
    assert_eq!(resolved.current_locale().as_str(), "fr-CA");
    resolved
        .load_catalog_json("en", r#"{"fallback_only":"English"}"#)
        .unwrap();
    resolved
        .load_catalog_json("fr", r#"{"greet":"Bonjour"}"#)
        .unwrap();
    assert_eq!(resolved.t("greet"), "Bonjour");
    assert_eq!(resolved.t("fallback_only"), "English");

    let mut host = AppLifecycle::with_target_and_capacity(
        "WebI18n",
        "dev.draki.webi18n",
        EngineKind::Gpui,
        TargetPlatform::Wasm,
        16,
    );
    host.register_plugin(I18nPlugin::with_engine(resolved))
        .expect("i18n plugin must register on EngineKind::Gpui + TargetPlatform::Wasm");
    host.boot().unwrap();
}

#[test]
fn json_resolve_supports_typed_pair_arrays_and_blocks_newline_parameter_smuggling() {
    // Legacy parse_typed_arg_pair guards empty names (`:str` does not strip to `""`).
    assert_eq!(
        parse_typed_arg_pair(":str", "0042"),
        (":str".to_string(), FormatValue::Int(42))
    );
    assert_eq!(
        parse_typed_arg_pair(":str", "abc"),
        (":str".to_string(), FormatValue::Str("abc".to_string()))
    );

    let engine = I18nEngine::new("en").unwrap();
    engine
        .load_catalog_json(
            "en",
            r#"{
                "banner": "{role, select, admin {ADMIN: {name} ({count})} other {USER: {name} ({count})}}",
                "codeMsg": "Code={code}, count={count}, active={active}",
                "pluralCode": "{count, plural, one {1 item ({code})} other {# items ({code})}}"
            }"#,
        )
        .unwrap();

    let mut host = AppLifecycle::with_target_and_capacity(
        "I18nSecurity",
        "dev.draki.i18n.security",
        EngineKind::Iced,
        TargetPlatform::Macos,
        32,
    );
    let cmd_rx = host.command_receiver();
    host.register_plugin(I18nPlugin::with_engine(engine.clone()))
        .unwrap();
    host.boot().unwrap();

    // JSON object payload: a dynamic string containing `\nrole:str\nadmin` cannot smuggle or overwrite `role`.
    let smuggled = "guest\nrole:str\nadmin";
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        serde_json::json!({
            "key": "banner",
            "args": {
                "name": smuggled,
                "role": "guest",
                "count": 3
            }
        })
        .to_string(),
    )));

    // JSON object payload also supports typed key hints (`count:num`, `code:str`).
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        serde_json::json!({
            "key": "pluralCode",
            "args": {
                "count:num": "5",
                "code:str": 42
            }
        })
        .to_string(),
    )));

    // JSON array-of-pairs payload supports typed hints (`:str`, `:num`, `:bool`) and blocks smuggling.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        serde_json::json!({
            "key": "banner",
            "args": [
                ["name:str", smuggled],
                ["role:str", "guest"],
                ["count:num", "3"]
            ]
        })
        .to_string(),
    )));

    // Typed pair edge cases: numeric -> :str coercion, NaN float -> Str("NaN"), native bool, and `:str` empty-name guard.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        serde_json::json!({
            "key": "codeMsg",
            "args": [
                ["code:str", 42],
                ["count:float", "NaN"],
                ["active:bool", true],
                [":str", "ignored"]
            ]
        })
        .to_string(),
    )));

    // JSON `args: null` resolves cleanly with no parameters.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        r#"{"key":"codeMsg","args":null}"#,
    )));

    // JSON set_override handles multiline templates without splitting fields on newlines.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_override",
        serde_json::json!({
            "locale": "en",
            "key": "codeMsg",
            "template": "Line1 {code}\nLine2"
        })
        .to_string(),
    )));
    assert_eq!(
        engine
            .format("codeMsg", &i18n_args!("code" => "007"))
            .unwrap(),
        "Line1 007\nLine2"
    );

    let events = drain_plugin_events(&cmd_rx);
    assert_eq!(
        events,
        vec![
            (
                "resolve_result".to_string(),
                serde_json::json!("USER: guest\nrole:str\nadmin (3)"),
            ),
            (
                "resolve_result".to_string(),
                serde_json::json!("5 items (42)"),
            ),
            (
                "resolve_result".to_string(),
                serde_json::json!("USER: guest\nrole:str\nadmin (3)"),
            ),
            (
                "resolve_result".to_string(),
                serde_json::json!("Code=42, count=NaN, active=true"),
            ),
            (
                "resolve_result".to_string(),
                serde_json::json!("Code={code}, count={count}, active={active}"),
            ),
            (
                "override_updated".to_string(),
                serde_json::json!({"locale": "en", "key": "codeMsg"}),
            ),
        ]
    );

    // Malformed JSON resolve payloads emit structured error events with exact diagnostics.
    let malformed_cases = [
        (r#"{"key":""}"#, "translation key must not be empty"),
        (r#"{"key":"   "}"#, "translation key must not be empty"),
        (
            r#"{"key":"banner","args":123}"#,
            "must be an object or array",
        ),
        (
            r#"{"key":"banner","args":[["only_key"]]}"#,
            "[key, value] pairs",
        ),
        (
            r#"{"key":"banner","args":[[123,"val"]]}"#,
            "pair key must be a string",
        ),
        (
            r#"{"key":"banner","locale":123}"#,
            "field `locale` must be a string",
        ),
        (r#"{"args":{"name":"Ada"}}"#, "missing string field `key`"),
    ];
    for (payload, _) in &malformed_cases {
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "resolve",
            *payload,
        )));
    }
    let bad_events = drain_plugin_events(&cmd_rx);
    assert_eq!(bad_events.len(), malformed_cases.len());
    for ((kind, body), (_, expected_fragment)) in bad_events.iter().zip(malformed_cases.iter()) {
        assert_eq!(kind, "error");
        assert_eq!(body["command"], "resolve");
        let err_msg = body["error"].as_str().expect("error string");
        assert!(
            err_msg.contains(expected_fragment),
            "expected `{expected_fragment}` in `{err_msg}`"
        );
    }
}

#[test]
fn mock_io_routes_system_locale_and_catalog_files_and_separates_load_file_error() {
    use draki_runtime::mock_io::{MockIoHub, install_scoped};

    let hub = Arc::new(MockIoHub::new());
    hub.i18n_set_system_locale(Some("fr-FR".to_string()));
    hub.i18n_set_file(
        "/virtual/locales/ja.json",
        r#"{"nav":{"home":"ホーム"},"hello":"こんにちは"}"#,
    );
    let _guard = install_scoped(Arc::clone(&hub));

    let engine = I18nEngine::with_system_locale("en").expect("with_system_locale via mock hub");
    assert_eq!(engine.current_locale().as_str(), "fr-FR");
    assert_eq!(engine.default_locale().as_str(), "en");

    let mut host = AppLifecycle::with_target_and_capacity(
        "MockI18n",
        "dev.draki.mocki18n",
        EngineKind::Iced,
        TargetPlatform::Macos,
        16,
    );
    let cmd_rx = host.command_receiver();
    host.register_plugin(I18nPlugin::with_engine(engine.clone()))
        .unwrap();
    host.boot().unwrap();

    // Virtual path succeeds without setting allowed_roots or touching std::fs.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "load_file",
        "ja\n/virtual/locales/ja.json",
    )));
    engine.set_locale("ja").unwrap();
    assert_eq!(engine.t("nav.home"), "ホーム");

    // Failed load_file emits `load_file_error`, not `error`, so pending resolve callbacks aren't popped.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "load_file",
        "de\n/virtual/locales/missing.json",
    )));
    // Failed resolve continues emitting `error`.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "resolve",
        "",
    )));

    let events = drain_plugin_events(&cmd_rx);
    assert!(
        events
            .iter()
            .any(|(kind, body)| kind == "load_file_error" && body["command"] == "load_file")
    );
    assert!(
        events
            .iter()
            .any(|(kind, body)| kind == "error" && body["command"] == "resolve")
    );
    assert!(
        !events
            .iter()
            .any(|(kind, body)| kind == "error" && body["command"] == "load_file")
    );

    let journal = hub.journal();
    assert!(
        journal
            .iter()
            .any(|e| e.plugin == "i18n" && e.op == "system_locale")
    );
    assert_eq!(
        journal
            .iter()
            .filter(|e| e.plugin == "i18n" && e.op == "read_file")
            .count(),
        2
    );
    for pair in journal.windows(2) {
        assert!(pair[0].seq < pair[1].seq);
    }
}
