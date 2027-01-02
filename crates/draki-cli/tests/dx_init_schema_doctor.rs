use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser;
use draki_cli::bundle::CliBuildRunner;
use draki_cli::cli::{Cli, Commands, dispatch};
use draki_cli::config::{ConfigError, DrakiConfig, Engine, TextDirection};
use draki_cli::dev::is_watched_source_path;
use draki_cli::doctor::{
    CheckStatus, DoctorCli, DoctorReport, MockToolchainProbe, render_doctor_report,
    run_doctor_with_probe, validate_app_routes, validate_eval_entry_path,
};
use draki_cli::normalize_argv;
use draki_cli::runner::prepare_resolved_codegen_config;
use draki_cli::scaffold::{
    InitOptions, InitTemplate, UPDATER_PLUS_VERSION, init_project, init_project_with_options,
};
use tempfile::TempDir;

fn collect_files_recursively(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("read directory");
    for entry in entries {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursively(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

fn install_mock_draki_node_modules(project_dir: &Path, pkgs: &[&str], ts_runner: bool) {
    for pkg in pkgs {
        let pkg_dir = project_dir.join("node_modules").join(pkg);
        fs::create_dir_all(&pkg_dir).unwrap();
        fs::write(
            pkg_dir.join("package.json"),
            format!(r#"{{"name": "{pkg}", "version": "0.3.0"}}"#),
        )
        .unwrap();
    }
    if ts_runner {
        let src_dir = project_dir.join("node_modules/@draki/core/src");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("runner.ts"), "export {};\n").unwrap();
    } else {
        let dist_dir = project_dir.join("node_modules/@draki/core/dist");
        fs::create_dir_all(&dist_dir).unwrap();
        fs::write(dist_dir.join("runner.js"), "export {};\n").unwrap();
    }
}

#[test]
fn init_templates_emit_clean_v03_configs_locales_updater_081_and_zero_legacy_strings() {
    let tmp = TempDir::new().expect("tempdir");

    for engine in [Engine::Iced, Engine::Gpui] {
        for template in [
            InitTemplate::Minimal,
            InitTemplate::I18n,
            InitTemplate::Desktop,
        ] {
            let label = format!("{}-{}", engine.as_str(), template.as_str());
            let proj_dir = tmp.path().join(&label);

            let cli = Cli::try_parse_from(normalize_argv(
                [
                    "cargo-draki",
                    "draki",
                    "init",
                    proj_dir.to_str().unwrap(),
                    "--engine",
                    engine.as_str(),
                    "--template",
                    template.as_str(),
                    "--name",
                    &format!("app-{label}"),
                ]
                .into_iter()
                .map(OsString::from),
            ))
            .expect("parse draki init flags");
            dispatch(cli).expect("dispatch draki init");

            let cfg = DrakiConfig::load(&proj_dir.join("draki.json")).expect("load draki.json");
            cfg.validate().expect("scaffolded draki.json must validate");
            assert_eq!(cfg.engine, engine);

            assert!(!proj_dir.join("build.rs").exists());
            assert!(!proj_dir.join("src/lib.rs").exists());
            assert!(!proj_dir.join("uni.config.ts").exists());

            let cargo_doc: toml::Value =
                toml::from_str(&fs::read_to_string(proj_dir.join("Cargo.toml")).unwrap())
                    .expect("valid Cargo.toml");
            assert_eq!(cargo_doc["package"]["edition"].as_str(), Some("2024"));
            assert!(
                cargo_doc["dependencies"]
                    .get(engine.companion_crate())
                    .is_some()
            );

            let pkg_doc: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(proj_dir.join("package.json")).unwrap())
                    .expect("valid package.json");
            assert!(pkg_doc["dependencies"].get(engine.package_name()).is_some());
            assert_eq!(pkg_doc["scripts"]["doctor"].as_str(), Some("draki doctor"));
            assert_eq!(pkg_doc["scripts"]["bundle"].as_str(), Some("draki bundle"));

            if template.includes_i18n() {
                let i18n = cfg.i18n.as_ref().expect("i18n section configured");
                assert_eq!(i18n.locales_dir.as_deref(), Some("./locales"));
                assert_eq!(i18n.default_locale.as_deref(), Some("en"));
                assert!(proj_dir.join("locales/en.json").is_file());
                assert!(proj_dir.join("locales/zh-CN.json").is_file());
                assert!(proj_dir.join("app/i18n.ts").is_file());
                let i18n_ts = fs::read_to_string(proj_dir.join("app/i18n.ts")).unwrap();
                assert!(i18n_ts.contains("@draki/i18n"));
                assert!(i18n_ts.contains("defineI18n"));
                assert!(pkg_doc["dependencies"].get("@draki/i18n").is_some());
            } else {
                assert!(cfg.i18n.is_none());
                assert!(!proj_dir.join("locales").exists());
            }

            if template.includes_updater() {
                assert_eq!(UPDATER_PLUS_VERSION, "0.8.1");
                assert_eq!(
                    cargo_doc["dependencies"]["updater-plus"]["version"].as_str(),
                    Some("0.8.1")
                );
                assert_eq!(
                    cargo_doc["dependencies"]["updater-plus"]["default-features"].as_bool(),
                    Some(false)
                );
                assert!(
                    cargo_doc["dependencies"]
                        .get("draki-plugin-updater")
                        .is_some()
                );
                assert!(
                    pkg_doc["dependencies"]
                        .get("@draki/plugin-updater")
                        .is_some()
                );
                assert!(cfg.plugins.contains(&"updater".to_string()));
                assert!(cfg.bundle.as_ref().is_some_and(|b| b.updater.is_enabled()));
            }

            // Verify zero stale `@uni-ui/*` or `uni.config.ts` strings in any emitted file.
            let mut files = Vec::new();
            collect_files_recursively(&proj_dir, &mut files);
            assert!(!files.is_empty());
            for file in files {
                let text = fs::read_to_string(&file).expect("utf-8 scaffold file");
                for forbidden in ["@uni-ui", "uni-plugin-", "uni.config", "uni-ui"] {
                    assert!(
                        !text.contains(forbidden),
                        "scaffolded file {} leaked stale `{forbidden}`:\n{text}",
                        file.display()
                    );
                }
            }
        }
    }

    // Minimal template with explicit `--i18n --updater` flags enables both cleanly.
    let custom_dir = tmp.path().join("minimal-plus-flags");
    init_project_with_options(
        &custom_dir,
        Engine::Iced,
        &InitOptions {
            explicit_name: Some("iced-flagged"),
            template: InitTemplate::Minimal,
            i18n: true,
            updater: true,
        },
    )
    .expect("minimal + i18n + updater flags");
    let custom_cfg = DrakiConfig::load(&custom_dir.join("draki.json")).unwrap();
    custom_cfg.validate().unwrap();
    assert!(custom_cfg.i18n.is_some());
    assert!(custom_dir.join("locales/en.json").is_file());
    let custom_cargo = fs::read_to_string(custom_dir.join("Cargo.toml")).unwrap();
    assert!(
        custom_cargo.contains("updater-plus = { version = \"0.8.1\", default-features = false }")
    );

    // Legacy `uni.config.ts` blocks `draki init` with an actionable migration message.
    let legacy_dir = tmp.path().join("legacy-uni");
    fs::create_dir_all(&legacy_dir).unwrap();
    fs::write(legacy_dir.join("uni.config.ts"), "export default {};\n").unwrap();
    let legacy_err = init_project(&legacy_dir, Engine::Gpui, Some("migrated"))
        .expect_err("legacy uni.config.ts must block init");
    let legacy_msg = legacy_err.to_string();
    assert!(legacy_msg.contains("uni.config.ts") && legacy_msg.contains("@draki/*"));
}

#[test]
fn draki_json_schema_edge_cases_and_workspace_examples_compatibility() {
    // 1. Every workspace `examples/*/draki.json` must parse and validate cleanly under strict schema rules.
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let examples_dir = workspace_root.join("examples");
    if examples_dir.is_dir() {
        let mut checked_examples = 0usize;
        for entry in fs::read_dir(&examples_dir).unwrap() {
            let path = entry.unwrap().path().join("draki.json");
            if path.is_file() {
                let cfg = DrakiConfig::load(&path)
                    .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));
                cfg.validate()
                    .unwrap_or_else(|e| panic!("failed to validate {}: {e}", path.display()));
                checked_examples += 1;
            }
        }
        assert!(
            checked_examples >= 5,
            "expected workspace example configs to be validated, found {checked_examples}"
        );
    }

    // 2. Unknown fields & camelCase typo suggestions.
    for (bad_json, expected_hint) in [
        (r#"{"engine": "iced", "app_dir": "./ui"}"#, "\"appDir\""),
        (r#"{"engine": "iced", "out_dir": "./gen"}"#, "\"outDir\""),
        (
            r#"{"engine": "iced", "default_theme": "light"}"#,
            "\"defaultTheme\"",
        ),
        (
            r#"{"engine": "iced", "file_name": "app.rs"}"#,
            "\"fileName\"",
        ),
        (r#"{"engine": "iced", "target": {}}"#, "\"targets\""),
        (
            r#"{"engine": "iced", "window": {"min_width": 400, "minHeight": 300}}"#,
            "\"minWidth\"",
        ),
        (
            r#"{"engine": "iced", "i18n": {"locales_dir": "./locales"}}"#,
            "\"localesDir\"",
        ),
        (
            r#"{"engine": "iced", "mdx": {"prose": {"max_width": "max-w-3xl"}}}"#,
            "\"maxWidth\"",
        ),
        (
            r#"{"engine": "iced", "uni": {"legacy": true}}"#,
            "Draki v0.3",
        ),
        (
            r#"{"engine": "iced", "mdx": {"unknownMdxKey": true}}"#,
            "unknown field `unknownMdxKey`",
        ),
    ] {
        let err = DrakiConfig::parse_str(bad_json, Path::new("draki.json"))
            .expect_err(&format!("expected `{bad_json}` to be rejected"));
        let msg = err.to_string();
        assert!(
            msg.contains(expected_hint),
            "expected `{expected_hint}` in error for `{bad_json}`, got:\n{msg}"
        );
    }

    // 3. Semantic field validation edge cases in `resolve_for_engine` / `validate`.
    let invalid_cases: &[(&str, &str)] = &[
        (
            r#"{"engine": "iced", "appDir": "./app", "outDir": "./app"}"#,
            "outDir",
        ),
        (
            r#"{"engine": "iced", "appDir": ".\\app\\", "outDir": "./app"}"#,
            "outDir",
        ),
        (
            r#"{"engine": "iced", "fileName": "nested/mod.rs"}"#,
            "fileName",
        ),
        (
            r#"{"engine": "iced", "fileName": "nested\\mod.rs"}"#,
            "fileName",
        ),
        (r#"{"engine": "iced", "fileName": "router.ts"}"#, "fileName"),
        (
            r#"{"engine": "gpui", "enginePackage": "@uni-ui/gpui-core"}"#,
            "enginePackage",
        ),
        (
            r#"{"engine": "gpui", "stylePlugin": "@uni-ui/tailwind"}"#,
            "stylePlugin",
        ),
        (
            r#"{"engine": "iced", "plugins": ["@uni-ui/plugin-mdx"]}"#,
            "plugins",
        ),
        (r#"{"engine": "iced", "plugins": ["   "]}"#, "plugins"),
        (r#"{"engine": "iced", "css": "   "}"#, "css"),
        (
            r#"{"engine": "gpui", "window": {"title": "   "}}"#,
            "window.title",
        ),
        (
            r#"{"engine": "gpui", "window": {"width": 0}}"#,
            "window.width",
        ),
        (
            r#"{"engine": "gpui", "window": {"height": -200}}"#,
            "window.height",
        ),
        (
            r#"{"engine": "gpui", "window": {"minWidth": 640}}"#,
            "window.minWidth",
        ),
        (
            r#"{"engine": "gpui", "window": {"width": 500, "minWidth": 640, "minHeight": 400}}"#,
            "window.width",
        ),
        (
            r#"{"engine": "gpui", "window": {"height": 300, "minWidth": 640, "minHeight": 400}}"#,
            "window.height",
        ),
        (
            r#"{"engine": "gpui", "mdx": {"prose": {"size": "2xl"}}}"#,
            "mdx.prose.size",
        ),
        (
            r#"{"engine": "gpui", "i18n": {"localesDir": "  "}}"#,
            "i18n.localesDir",
        ),
        (
            r#"{"engine": "gpui", "i18n": {"defaultLocale": "../en"}}"#,
            "i18n.defaultLocale",
        ),
        (
            r#"{"engine": "gpui", "i18n": {"typesOutFile": "./src/generated/i18n.rs"}}"#,
            "i18n.typesOutFile",
        ),
        (
            r#"{"engine": "gpui", "i18n": {"rustOutFile": "./src/generated/i18n.ts"}}"#,
            "i18n.rustOutFile",
        ),
        (
            r#"{"engine": "gpui", "bundle": {"identifier": "singleword"}}"#,
            "bundle.identifier",
        ),
        (
            r#"{"engine": "gpui", "bundle": {"urlSchemes": ["123bad"]}}"#,
            "bundle.urlSchemes",
        ),
        (
            r#"{"engine": "gpui", "bundle": {"updater": {"endpoints": ["relative/releases.json"]}}}"#,
            "bundle.updater.endpoints",
        ),
    ];

    for (raw, expected_field) in invalid_cases {
        let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
            .unwrap_or_else(|e| panic!("expected JSON syntax parse for `{raw}`, got {e}"));
        let err = cfg.validate().expect_err(&format!(
            "expected semantic failure on `{expected_field}` for `{raw}`"
        ));
        match err {
            ConfigError::InvalidField { field, .. } => {
                assert_eq!(field, *expected_field, "wrong invalid field for `{raw}`");
            }
            other => panic!("expected InvalidField(`{expected_field}`), got {other:?}"),
        }
    }

    // 4. Missing `draki.json` in a folder containing legacy `uni.config.ts` surfaces migration note.
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("uni.config.ts"), "export default {};\n").unwrap();
    let not_found_err = DrakiConfig::load(&tmp.path().join("draki.json"))
        .expect_err("missing draki.json must fail");
    let not_found_msg = not_found_err.to_string();
    assert!(not_found_msg.contains("draki init ."));
    assert!(not_found_msg.contains("uni.config.ts"));

    // 5. Full round-trip serialization preserves `$schema`, `devtools` object, `i18n`, and `mdx.compile`,
    //    and `prepare_resolved_codegen_config` forwards `i18n` into materialized `.draki.resolved.*.json`.
    let rich_raw = r#"{
        "$schema": "./draki.schema.json",
        "engine": "iced",
        "devtools": { "enabled": true, "codemap": true, "stripAbsPaths": false },
        "i18n": {
            "localesDir": "./locales",
            "defaultLocale": "en",
            "directionOverrides": { "ar": "rtl" }
        },
        "mdx": {
            "compile": { "development": true }
        },
        "targets": {
            "iced": { "outDir": "./src/gen/iced" },
            "gpui": {
                "outDir": "./src/gen/gpui",
                "i18n": { "defaultLocale": "zh-CN" }
            }
        }
    }"#;
    let rich_cfg = DrakiConfig::parse_str(rich_raw, &tmp.path().join("draki.json")).unwrap();
    rich_cfg.validate().unwrap();
    let roundtrip_str = serde_json::to_string_pretty(&rich_cfg).unwrap();
    let reparsed = DrakiConfig::parse_str(&roundtrip_str, &tmp.path().join("draki.json")).unwrap();
    assert_eq!(reparsed, rich_cfg);

    let gpui_resolved = rich_cfg.resolve_for_engine(Some(Engine::Gpui)).unwrap();
    assert_eq!(
        gpui_resolved
            .i18n
            .as_ref()
            .and_then(|i| i.direction_overrides.get("ar")),
        Some(&TextDirection::Rtl)
    );
    let guard = prepare_resolved_codegen_config(
        tmp.path(),
        &tmp.path().join("draki.json"),
        Some(&rich_cfg),
        Some(&gpui_resolved),
    )
    .unwrap();
    let mat_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(guard.path()).unwrap()).unwrap();
    assert_eq!(mat_json["i18n"]["localesDir"], "./locales");
    assert_eq!(mat_json["i18n"]["defaultLocale"], "zh-CN");
    assert_eq!(mat_json["i18n"]["directionOverrides"]["ar"], "rtl");
}

#[test]
fn doctor_diagnostics_cover_healthy_missing_toolchains_wasm_cross_legacy_and_strict_json() {
    let tmp = TempDir::new().expect("tempdir");
    let proj = tmp.path().join("doctor-proj");
    init_project_with_options(
        &proj,
        Engine::Gpui,
        &InitOptions {
            explicit_name: Some("doctor-proj"),
            template: InitTemplate::Desktop,
            i18n: false,
            updater: false,
        },
    )
    .unwrap();
    install_mock_draki_node_modules(
        &proj,
        &[
            "@draki/core",
            "@draki/tailwind",
            "@draki/gpui-core",
            "@draki/i18n",
            "@draki/plugin-updater",
        ],
        false,
    );

    // 1. Healthy baseline passes `--strict` and renders valid JSON + human-readable report.
    let parsed_doc_cli = Cli::try_parse_from(normalize_argv(
        [
            "cargo-draki",
            "draki",
            "doctor",
            "--config",
            proj.join("draki.json").to_str().unwrap(),
            "--strict",
            "--json",
        ]
        .into_iter()
        .map(OsString::from),
    ))
    .expect("parse `cargo draki doctor` flags");
    let base_cli = match parsed_doc_cli.command {
        Commands::Doctor(doc) => doc,
        other => panic!("expected Commands::Doctor, got {other:?}"),
    };
    let healthy_probe = MockToolchainProbe::healthy_desktop();
    let healthy_report = run_doctor_with_probe(&base_cli, &healthy_probe).unwrap();
    assert!(healthy_report.ok);
    assert_eq!(healthy_report.fail_count, 0);
    assert_eq!(healthy_report.warn_count, 0);

    let mut json_buf = Vec::new();
    render_doctor_report(&healthy_report, true, &mut json_buf).unwrap();
    let decoded: DoctorReport =
        serde_json::from_slice(&json_buf).expect("doctor --json must deserialize cleanly");
    assert_eq!(decoded, healthy_report);

    let mut text_buf = Vec::new();
    render_doctor_report(&healthy_report, false, &mut text_buf).unwrap();
    let rendered_text = String::from_utf8(text_buf).unwrap();
    assert!(rendered_text.contains("Draki Doctor"));
    assert!(rendered_text.contains("[PASS]"));

    // 2. Missing `cargo`, outdated `rustc`, missing `node`, and Node 18 warning under `--strict`.
    let no_cargo = MockToolchainProbe::healthy_desktop().with_tool_missing("cargo");
    let rep_no_cargo = run_doctor_with_probe(&base_cli, &no_cargo).unwrap();
    assert!(!rep_no_cargo.ok);
    let rust_chk = rep_no_cargo
        .checks
        .iter()
        .find(|c| c.id == "rust-toolchain")
        .unwrap();
    assert_eq!(rust_chk.status, CheckStatus::Fail);
    assert!(rust_chk.hint.as_deref().unwrap().contains("rustup"));

    let old_rustc =
        MockToolchainProbe::healthy_desktop().with_tool_available("rustc", "rustc 1.82.0");
    let rep_old_rustc = run_doctor_with_probe(&base_cli, &old_rustc).unwrap();
    assert!(!rep_old_rustc.ok);
    assert!(
        rep_old_rustc
            .checks
            .iter()
            .any(|c| c.id == "rust-toolchain" && c.status == CheckStatus::Fail)
    );

    let no_node = MockToolchainProbe::healthy_desktop().with_tool_missing("node");
    let rep_no_node = run_doctor_with_probe(&base_cli, &no_node).unwrap();
    assert!(!rep_no_node.ok);
    assert!(
        rep_no_node
            .checks
            .iter()
            .any(|c| c.id == "node-toolchain" && c.status == CheckStatus::Fail)
    );

    let node18 = MockToolchainProbe::healthy_desktop().with_tool_available("node", "v18.20.4");
    let non_strict_cli = DoctorCli {
        strict: false,
        ..base_cli.clone()
    };
    let rep_node18_loose = run_doctor_with_probe(&non_strict_cli, &node18).unwrap();
    assert!(
        rep_node18_loose.ok,
        "Node 18 warning should pass without --strict"
    );
    assert_eq!(rep_node18_loose.warn_count, 1);
    let rep_node18_strict = run_doctor_with_probe(&base_cli, &node18).unwrap();
    assert!(
        !rep_node18_strict.ok,
        "Node 18 warning must fail when --strict is set"
    );

    // 3. WASM target checks: missing rustup target, missing `wasm-bindgen`, WASM + `--devtools` conflict, and healthy WASM setup.
    let wasm_devtools_cli = DoctorCli {
        target: Some("wasm".to_string()),
        devtools: true,
        strict: false,
        ..base_cli.clone()
    };
    let rep_wasm_missing = run_doctor_with_probe(&wasm_devtools_cli, &healthy_probe).unwrap();
    assert!(!rep_wasm_missing.ok);
    for expected_fail_id in ["wasm-devtools", "wasm-rustup-target", "wasm-bindgen"] {
        let chk = rep_wasm_missing
            .checks
            .iter()
            .find(|c| c.id == expected_fail_id)
            .unwrap_or_else(|| panic!("missing check `{expected_fail_id}`"));
        assert_eq!(chk.status, CheckStatus::Fail);
        assert!(chk.hint.is_some());
    }

    let wasm_ready_probe = MockToolchainProbe::healthy_desktop()
        .with_rustup_targets(vec!["aarch64-apple-darwin", "wasm32-unknown-unknown"])
        .with_tool_available("wasm-bindgen", "wasm-bindgen 0.2.100")
        .with_tool_available("wasm-opt", "wasm-opt version 121");
    let wasm_clean_cli = DoctorCli {
        target: Some("wasm".to_string()),
        devtools: false,
        strict: true,
        ..base_cli.clone()
    };
    let rep_wasm_ok = run_doctor_with_probe(&wasm_clean_cli, &wasm_ready_probe).unwrap();
    assert!(
        rep_wasm_ok.ok,
        "WASM-ready probe should pass: {rep_wasm_ok:#?}"
    );

    // 4. Cross-compilation checks (`cross` for Linux target, `cargo-xwin` for Windows target from macOS host).
    let linux_cross_cli = DoctorCli {
        target: Some("x86_64-unknown-linux-gnu".to_string()),
        runner: CliBuildRunner::Auto,
        strict: false,
        ..base_cli.clone()
    };
    let rep_missing_cross = run_doctor_with_probe(&linux_cross_cli, &healthy_probe).unwrap();
    assert!(!rep_missing_cross.ok);
    let cross_chk = rep_missing_cross
        .checks
        .iter()
        .find(|c| c.id == "cross-runner")
        .unwrap();
    assert_eq!(cross_chk.status, CheckStatus::Fail);
    assert!(
        cross_chk
            .hint
            .as_deref()
            .unwrap()
            .contains("cargo install cross")
    );

    let win_xwin_cli = DoctorCli {
        target: Some("x86_64-pc-windows-msvc".to_string()),
        runner: CliBuildRunner::Auto,
        strict: false,
        ..base_cli.clone()
    };
    let rep_missing_xwin = run_doctor_with_probe(&win_xwin_cli, &healthy_probe).unwrap();
    assert!(!rep_missing_xwin.ok);
    let xwin_chk = rep_missing_xwin
        .checks
        .iter()
        .find(|c| c.id == "cargo-xwin-runner")
        .unwrap();
    assert_eq!(xwin_chk.status, CheckStatus::Fail);
    assert!(
        xwin_chk
            .hint
            .as_deref()
            .unwrap()
            .contains("cargo install cargo-xwin")
    );

    // 5. Legacy `@uni-ui/*`, `uni.config.ts`, outdated `updater-plus`, TypeScript `runner.ts` without `tsx`, and missing `defaultLocale` catalog.
    let dirty = tmp.path().join("dirty-proj");
    init_project_with_options(
        &dirty,
        Engine::Iced,
        &InitOptions {
            explicit_name: Some("dirty-proj"),
            template: InitTemplate::I18n,
            i18n: false,
            updater: true,
        },
    )
    .unwrap();
    install_mock_draki_node_modules(
        &dirty,
        &[
            "@draki/core",
            "@draki/tailwind",
            "@draki/iced-core",
            "@draki/i18n",
            "@draki/plugin-updater",
        ],
        true,
    );

    // First verify outdated `updater-plus = "0.7.4"` triggers a warning.
    let cargo_toml_path = dirty.join("Cargo.toml");
    let outdated_cargo = fs::read_to_string(&cargo_toml_path)
        .unwrap()
        .replace("\"0.8.1\"", "\"0.7.4\"");
    fs::write(&cargo_toml_path, outdated_cargo).unwrap();
    let dirty_cli = DoctorCli {
        config: dirty.join("draki.json"),
        strict: false,
        ..DoctorCli::default()
    };
    let rep_outdated_updater = run_doctor_with_probe(&dirty_cli, &healthy_probe).unwrap();
    let mig_warn = rep_outdated_updater
        .checks
        .iter()
        .find(|c| c.id == "legacy-migration")
        .unwrap();
    assert_eq!(mig_warn.status, CheckStatus::Warn);
    assert!(mig_warn.hint.as_deref().unwrap().contains("0.8.1"));

    // Now inject `uni.config.ts`, `@uni-ui/core` in `package.json`, remove `locales/en.json`, and remove `tsx`.
    fs::write(dirty.join("uni.config.ts"), "export default {};\n").unwrap();
    fs::write(
        dirty.join("package.json"),
        r#"{"name": "dirty-ui", "dependencies": {"@uni-ui/core": "0.2.0", "@draki/core": "^0.3.0"}}"#,
    )
    .unwrap();
    fs::remove_file(dirty.join("locales/en.json")).unwrap();

    let no_tsx_probe = MockToolchainProbe::healthy_desktop().with_tool_missing("tsx");
    let rep_dirty = run_doctor_with_probe(&dirty_cli, &no_tsx_probe).unwrap();
    assert!(!rep_dirty.ok);
    assert!(
        rep_dirty
            .checks
            .iter()
            .any(|c| c.id == "legacy-migration" && c.status == CheckStatus::Fail)
    );
    assert!(
        rep_dirty
            .checks
            .iter()
            .any(|c| c.id == "app-routes" && c.status == CheckStatus::Fail)
    );
    assert!(
        rep_dirty
            .checks
            .iter()
            .any(|c| c.id == "ts-runner" && c.status == CheckStatus::Fail)
    );
}

#[test]
fn route_and_eval_entry_preflight_and_watcher_locale_handling() {
    let tmp = TempDir::new().expect("tempdir");
    let proj = tmp.path().join("routes-check");
    init_project(&proj, Engine::Iced, Some("routes-check")).unwrap();
    let cfg = DrakiConfig::load(&proj.join("draki.json")).unwrap();

    assert_eq!(validate_app_routes(&proj, &cfg).unwrap(), 1);

    // Orphaned `page.rs` without companion `page.tsx` fails with clear binding hint.
    fs::create_dir_all(proj.join("app/settings")).unwrap();
    fs::write(proj.join("app/settings/page.rs"), "pub struct State;\n").unwrap();
    let orphan_err = validate_app_routes(&proj, &cfg)
        .expect_err("orphaned page.rs must fail preflight route check");
    assert!(orphan_err.to_string().contains("settings/page.tsx"));
    fs::remove_dir_all(proj.join("app/settings")).unwrap();

    // Unbalanced dynamic route segment `[id` fails clearly.
    fs::create_dir_all(proj.join("app/users/[id")).unwrap();
    fs::write(
        proj.join("app/users/[id/page.tsx"),
        "export default function P() { return null; }\n",
    )
    .unwrap();
    let bracket_err =
        validate_app_routes(&proj, &cfg).expect_err("unbalanced dynamic route folder must fail");
    assert!(bracket_err.to_string().contains("unbalanced"));
    fs::remove_dir_all(proj.join("app/users")).unwrap();

    // Valid dynamic route `[id]` and catch-all `[...slug]` pass.
    fs::create_dir_all(proj.join("app/docs/[...slug]")).unwrap();
    fs::write(proj.join("app/docs/[...slug]/page.mdx"), "# Docs\n").unwrap();
    assert_eq!(validate_app_routes(&proj, &cfg).unwrap(), 2);

    // `validate_eval_entry_path`: missing file, directory suggesting `page.tsx`, bad extension, and valid `.tsx`.
    let dir_err = validate_eval_entry_path(&proj.join("app"))
        .expect_err("directory --entry must suggest page.tsx");
    assert!(dir_err.to_string().contains("page.tsx"));

    let ext_err = validate_eval_entry_path(&proj.join("Cargo.toml"))
        .expect_err("Cargo.toml --entry must fail");
    assert!(ext_err.to_string().contains(".tsx"));

    let missing_err = validate_eval_entry_path(&proj.join("app/missing.tsx"))
        .expect_err("missing --entry must fail");
    assert!(missing_err.to_string().contains("not found"));

    assert!(validate_eval_entry_path(&proj.join("app/page.tsx")).is_ok());

    // `draki dev` watcher accepts `.json`, `.yml`, `.yaml`, `.toml` locale catalogs while ignoring `pnpm-lock.yaml` & `Cargo.lock`.
    for watched_locale in [
        "locales/en.json",
        "locales/zh-CN.yml",
        "locales/ja.yaml",
        "locales/de.toml",
    ] {
        assert!(
            is_watched_source_path(Path::new(watched_locale)),
            "expected `{watched_locale}` to be watched by `draki dev`"
        );
    }
    assert!(!is_watched_source_path(Path::new("pnpm-lock.yaml")));
    assert!(!is_watched_source_path(Path::new("Cargo.lock")));
}

#[test]
fn crate_sources_contain_zero_panicking_production_unwraps_and_zero_host_user_path_leaks() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let forbidden_macos_prefix = format!("/{}/", "Users");
    let forbidden_linux_prefix = format!("/{}/", "home");

    let mut all_files = Vec::new();
    collect_files_recursively(&crate_root.join("src"), &mut all_files);
    collect_files_recursively(&crate_root.join("tests"), &mut all_files);

    for file in &all_files {
        let Ok(content) = fs::read_to_string(file) else {
            continue;
        };
        assert!(
            !content.contains(&forbidden_macos_prefix),
            "file {} leaked host macOS user path prefix",
            file.display()
        );
        assert!(
            !content.contains(&forbidden_linux_prefix),
            "file {} leaked host Linux home path prefix",
            file.display()
        );
    }

    // Production CLI source code (everything before `#[cfg(test)]` in `src/*.rs`) must not contain `.unwrap(` or `.expect(`.
    for entry in fs::read_dir(crate_root.join("src")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let content = fs::read_to_string(&path).unwrap();
        let prod_section = content
            .split("\n#[cfg(test)]")
            .next()
            .unwrap_or(content.as_str());
        for (line_no, line) in prod_section.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                !trimmed.contains(".unwrap(") && !trimmed.contains(".expect("),
                "panicking unwrap/expect found in production CLI code {}:{}: `{trimmed}`",
                path.display(),
                line_no + 1
            );
        }
    }
}
