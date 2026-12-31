use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser;
use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_cli::bundle::format_targets_output;
use draki_cli::cli::{Cli, Commands};
use draki_cli::config::{ConfigError, DrakiConfig, Engine, ThemeMode};
use draki_cli::dev::{
    CargoDebugArgs, RecordEnvConfig, build_cargo_debug_args, build_devtools_env_with_recording,
    format_debug_banner_with_recording, is_watched_source_path,
};
use draki_cli::manifest::{
    CargoAddAction, CrateSource, DrakiPackageManifest, ExistingCrateDep, ManifestError,
    PackageManifestEntry, extract_package_name, is_draki_package_name, parse_cargo_dependencies,
    plan_crate_sync,
};
use draki_cli::normalize_argv;
use draki_cli::runner::{
    AmbientRustflags, CARGO_ENCODED_RUSTFLAGS_ENV, build_engine_cfg_env,
    prepare_resolved_codegen_config,
};
use draki_cli::scaffold::init_project;
use draki_runtime::{BundleFormat, PluginBundleMetadata, TargetPlatform};
use tempfile::TempDir;

#[derive(Default)]
struct CliWorld {
    argv_cases: Vec<(Vec<OsString>, Vec<OsString>)>,
    normalized_results: Vec<Vec<OsString>>,
    temp_dir: Option<TempDir>,
    scaffold_result: Option<Result<String, String>>,
    raw_config_json: Option<String>,
    parsed_config: Option<DrakiConfig>,
    resolved_configs: Vec<DrakiConfig>,
    plugin_meta: Option<PluginBundleMetadata>,
    pkg_cases: Vec<(String, bool, String)>,
    pkg_results: Vec<(bool, String)>,
    existing_deps: BTreeMap<String, ExistingCrateDep>,
    manifest_entries: Vec<PackageManifestEntry>,
    sync_actions: Vec<CargoAddAction>,
    cfg_env: Option<(String, String)>,
    targets_text: Option<String>,
    targets_json: Option<String>,
    debug_args: Vec<String>,
    devtools_env: Vec<(String, String)>,
    record_cfg: Option<RecordEnvConfig>,
    parsed_engine_cmds: Vec<Commands>,
    engine_conflict_err: Option<clap::error::ErrorKind>,
}

fn parse_engine(raw: &str) -> Engine {
    match raw {
        "iced" => Engine::Iced,
        "gpui" => Engine::Gpui,
        "web" => Engine::Web,
        other => panic!("unknown engine `{other}`"),
    }
}

fn os_words(line: &str) -> Vec<OsString> {
    line.split_whitespace().map(OsString::from).collect()
}

fn quoted_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let end = after
            .find('"')
            .unwrap_or_else(|| panic!("unterminated quote in step: {text}"));
        out.push(after[..end].to_string());
        rest = &after[end + 1..];
    }
    out
}

fn exec_cli_step(world: &mut CliWorld, step: &Step) {
    let text = step.text.as_str();
    match text {
        "CLI argv normalization cases:" => {
            world.argv_cases = step
                .table_maps()
                .into_iter()
                .map(|row| (os_words(&row["argv"]), os_words(&row["expected"])))
                .collect();
        }
        "each argv sequence is normalized" => {
            world.normalized_results = world
                .argv_cases
                .iter()
                .map(|(input, _)| normalize_argv(input.clone()))
                .collect();
        }
        "every normalized argv sequence matches its expected output" => {
            assert_eq!(world.normalized_results.len(), world.argv_cases.len());
            for (actual, (_, expected)) in
                world.normalized_results.iter().zip(world.argv_cases.iter())
            {
                assert_eq!(actual, expected);
            }
        }
        r#"clap parses direct "draki" and "cargo draki" build flags identically"# => {
            let direct = Cli::try_parse_from(normalize_argv(os_words(
                "draki build --codegen-only --release --devtools",
            )))
            .expect("direct draki build parses");
            let via_cargo = Cli::try_parse_from(normalize_argv(os_words(
                "cargo-draki draki build --codegen-only --release --devtools",
            )))
            .expect("cargo draki build parses");
            match (direct.command, via_cargo.command) {
                (
                    Commands::Build {
                        config: c1,
                        engine: e1,
                        all_engines: ae1,
                        codegen_only: co1,
                        release: r1,
                        devtools: d1,
                    },
                    Commands::Build {
                        config: c2,
                        engine: e2,
                        all_engines: ae2,
                        codegen_only: co2,
                        release: r2,
                        devtools: d2,
                    },
                ) => {
                    assert_eq!(c1, c2);
                    assert_eq!(e1, e2);
                    assert_eq!(ae1, ae2);
                    assert_eq!(co1, co2);
                    assert_eq!(r1, r2);
                    assert_eq!(d1, d2);
                    assert_eq!(e1, None);
                    assert!(!ae1);
                    assert!(co1 && r1 && d1);
                }
                _ => panic!("expected Build subcommand"),
            }
        }
        r#"clap parses the "update" visible alias as Sync with dry-run"# => {
            let parsed = Cli::try_parse_from(normalize_argv(os_words(
                "cargo-draki draki update --dry-run",
            )))
            .expect("update alias parses");
            assert!(matches!(
                parsed.command,
                Commands::Sync { dry_run: true, .. }
            ));
        }
        "an empty temporary project directory" => {
            world.temp_dir = Some(TempDir::new().expect("create temp dir"));
        }
        _ if text.starts_with("init_project scaffolds engine ") => {
            let args = quoted_args(text);
            assert_eq!(
                args.len(),
                2,
                "expected engine and package name in `{text}`"
            );
            let engine = parse_engine(&args[0]);
            let dir = world
                .temp_dir
                .as_ref()
                .expect("temp_dir initialized")
                .path();
            let res = init_project(dir, engine, Some(&args[1]));
            assert!(res.is_ok(), "init_project failed: {res:?}");
            world.scaffold_result = Some(res.map_err(|e| e.to_string()));
        }
        _ if text.starts_with("init_project attempts to scaffold engine ") => {
            let args = quoted_args(text);
            let engine = parse_engine(&args[0]);
            let dir = world
                .temp_dir
                .as_ref()
                .expect("temp_dir initialized")
                .path();
            world.scaffold_result =
                Some(init_project(dir, engine, None).map_err(|e| e.to_string()));
        }
        r#"the scaffolded project contains "draki.json", "Cargo.toml", "package.json", "tsconfig.json", and "src/main.rs""# =>
        {
            let dir = world.temp_dir.as_ref().expect("temp_dir").path();
            for rel in [
                "draki.json",
                "Cargo.toml",
                "package.json",
                "tsconfig.json",
                ".gitignore",
                "app/layout.tsx",
                "app/page.rs",
                "app/page.tsx",
                "src/main.rs",
            ] {
                assert!(dir.join(rel).is_file(), "expected scaffold file `{rel}`");
            }
            let _: serde_json::Value = serde_json::from_str(
                &fs::read_to_string(dir.join("tsconfig.json")).expect("read tsconfig.json"),
            )
            .expect("valid tsconfig.json");
        }
        r#"the scaffolded project does not generate a "build.rs" file"# => {
            let dir = world.temp_dir.as_ref().expect("temp_dir").path();
            assert!(!dir.join("build.rs").exists(), "must not generate build.rs");
        }
        _ if text.starts_with("the scaffolded draki.json configures engine ") => {
            let expected = parse_engine(&quoted_args(text)[0]);
            let dir = world.temp_dir.as_ref().expect("temp_dir").path();
            let cfg = DrakiConfig::load(&dir.join("draki.json")).expect("load draki.json");
            assert_eq!(cfg.engine, expected);
        }
        _ if text.starts_with("the scaffolded Cargo.toml depends on ") => {
            let dep = &quoted_args(text)[0];
            let dir = world.temp_dir.as_ref().expect("temp_dir").path();
            let raw = fs::read_to_string(dir.join("Cargo.toml")).expect("read Cargo.toml");
            let doc: toml::Value = toml::from_str(&raw).expect("valid Cargo.toml");
            assert!(
                doc["dependencies"].get(dep).is_some(),
                "expected dependency `{dep}` in Cargo.toml"
            );
        }
        _ if text.starts_with("the scaffolded package.json depends on ") => {
            let pkg = &quoted_args(text)[0];
            let dir = world.temp_dir.as_ref().expect("temp_dir").path();
            let raw = fs::read_to_string(dir.join("package.json")).expect("read package.json");
            let doc: serde_json::Value = serde_json::from_str(&raw).expect("valid package.json");
            assert!(
                doc["dependencies"].get(pkg).is_some(),
                "expected npm dependency `{pkg}` in package.json"
            );
        }
        _ if text.starts_with("the scaffolded src/main.rs contains ") => {
            let marker = &quoted_args(text)[0];
            let dir = world.temp_dir.as_ref().expect("temp_dir").path();
            let main_rs = fs::read_to_string(dir.join("src/main.rs")).expect("read main.rs");
            assert!(
                main_rs.contains(marker),
                "expected `{marker}` in src/main.rs:\n{main_rs}"
            );
        }
        "the scaffolding fails with an existing draki.json error" => {
            let err = world
                .scaffold_result
                .as_ref()
                .expect("scaffold result recorded")
                .as_ref()
                .expect_err("expected existing draki.json error");
            assert!(
                err.contains("already contains a draki.json"),
                "unexpected error message: {err}"
            );
        }
        "a draki.json configuration document:" => {
            world.raw_config_json = Some(
                step.docstring
                    .clone()
                    .expect("expected draki.json docstring"),
            );
        }
        _ if text.starts_with(
            "DrakiConfig parses the document and resolves plugin bundle metadata for ",
        ) =>
        {
            let fallback_bin = &quoted_args(text)[0];
            let raw = world
                .raw_config_json
                .as_deref()
                .expect("raw_config_json set");
            let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
                .expect("valid draki.json config");
            let meta = cfg.resolve_plugin_bundle_metadata(fallback_bin);
            world.parsed_config = Some(cfg);
            world.plugin_meta = Some(meta);
        }
        r#"the parsed config uses engine "gpui" with default theme "light" and devtools enabled"# =>
        {
            let cfg = world.parsed_config.as_ref().expect("parsed_config");
            assert_eq!(cfg.engine, Engine::Gpui);
            assert_eq!(cfg.default_theme, ThemeMode::Light);
            assert!(cfg.devtools);
            let win = cfg.window.as_ref().expect("window config");
            assert_eq!(win.title.as_deref(), Some("Studio"));
            assert_eq!(win.width, Some(1440.0));
            assert_eq!(win.height, Some(900.0));
            assert_eq!(win.transparent_titlebar, Some(true));
        }
        r#"the resolved macOS Info.plist includes "NSScreenCaptureUsageDescription", "NSUserNotificationAlertStyle", and "NSAppleEventsUsageDescription""# =>
        {
            let meta = world.plugin_meta.as_ref().expect("plugin_meta");
            let keys: Vec<&str> = meta
                .macos_info_plist
                .iter()
                .map(|(k, _)| k.as_str())
                .collect();
            for required in [
                "NSScreenCaptureUsageDescription",
                "NSUserNotificationAlertStyle",
                "NSAppleEventsUsageDescription",
            ] {
                assert!(
                    keys.contains(&required),
                    "missing Info.plist key `{required}` in {keys:?}"
                );
            }
        }
        r#"the resolved URL schemes include "drakistudio" and "studio-link" across macOS, Linux, and Windows"# =>
        {
            let meta = world.plugin_meta.as_ref().expect("plugin_meta");
            for scheme in ["drakistudio", "studio-link"] {
                assert!(meta.macos_url_schemes.iter().any(|s| s == scheme));
                assert!(meta.windows_url_schemes.iter().any(|s| s == scheme));
                assert!(
                    meta.linux_mime_types
                        .iter()
                        .any(|m| m == &format!("x-scheme-handler/{scheme}"))
                );
            }
        }
        "parsing malformed draki.json returns a ConfigError::ParseFailed error" => {
            let err = DrakiConfig::parse_str("{ not valid json", Path::new("draki.json"))
                .expect_err("malformed json must fail");
            assert!(matches!(err, ConfigError::ParseFailed { .. }));
        }
        "npm package prefix test cases:" => {
            world.pkg_cases = step
                .table_maps()
                .into_iter()
                .map(|row| {
                    (
                        row["package"].clone(),
                        row["is_draki"] == "true",
                        row["bare_name"].clone(),
                    )
                })
                .collect();
        }
        "package prefix classification and name extraction run" => {
            world.pkg_results = world
                .pkg_cases
                .iter()
                .map(|(spec, _, _)| {
                    let bare = extract_package_name(spec);
                    (is_draki_package_name(bare), bare.to_string())
                })
                .collect();
        }
        "every package classification and extracted bare name matches" => {
            assert_eq!(world.pkg_results.len(), world.pkg_cases.len());
            for ((actual_match, actual_bare), (spec, expected_match, expected_bare)) in
                world.pkg_results.iter().zip(world.pkg_cases.iter())
            {
                assert_eq!(actual_bare, expected_bare, "bare name for `{spec}`");
                assert_eq!(actual_match, expected_match, "is_draki for `{spec}`");
            }
        }
        r#"a GPUI-only package manifest is rejected for an "iced" project"# => {
            let manifest: DrakiPackageManifest =
                serde_json::from_str(r#"{"engine": "gpui", "crates": {"gpui": "0.3"}}"#)
                    .expect("parse manifest");
            let err = manifest
                .check_engine_compatibility("@draki/gpui-core", Engine::Iced)
                .expect_err("gpui package must fail for iced");
            assert!(matches!(
                err,
                ManifestError::IncompatibleEngine {
                    project_engine: Engine::Iced,
                    ..
                }
            ));
        }
        r#"a WASM-only package manifest is rejected for target "macos""# => {
            let manifest: DrakiPackageManifest =
                serde_json::from_str(r#"{"engine": "web", "targets": ["wasm"]}"#)
                    .expect("parse manifest");
            let err = manifest
                .check_target_compatibility("@draki/web-core", TargetPlatform::Macos)
                .expect_err("wasm-only package must fail on macos");
            assert!(matches!(
                err,
                ManifestError::IncompatibleTarget {
                    target: TargetPlatform::Macos,
                    ..
                }
            ));
        }
        "a project Cargo.toml with existing path and workspace dependencies" => {
            let cargo_toml = r#"
[package]
name = "demo"
version = "0.1.0"
edition = "2024"

[dependencies]
draki-iced-core = { path = "../../crates/draki-iced-core", features = ["motion"] }
iced = { workspace = true, features = ["svg"] }
"#;
            world.existing_deps = parse_cargo_dependencies(cargo_toml, Path::new("Cargo.toml"))
                .expect("parse Cargo.toml deps");
        }
        "Draki package manifests requiring merged features and a new crate" => {
            let pkg_a: DrakiPackageManifest = serde_json::from_str(
                r#"{
                    "engine": "iced",
                    "crates": {
                        "draki-iced-core": { "version": "0.1", "features": ["motion", "chart"] },
                        "iced": { "version": "0.14", "features": ["svg", "image"] },
                        "draki-ext-widgets": "0.2"
                    }
                }"#,
            )
            .expect("parse pkg_a");
            let pkg_b: DrakiPackageManifest = serde_json::from_str(
                r#"{
                    "engines": ["iced", "gpui"],
                    "crates": {
                        "iced": { "version": "0.14", "features": ["image", "canvas"] },
                        "tiny-skia": { "version": "0.11", "defaultFeatures": false }
                    }
                }"#,
            )
            .expect("parse pkg_b");
            world.manifest_entries = vec![
                PackageManifestEntry {
                    package_name: "@draki/iced-core".to_string(),
                    manifest: pkg_a,
                },
                PackageManifestEntry {
                    package_name: "@acme/draki-charts".to_string(),
                    manifest: pkg_b,
                },
            ];
        }
        _ if text.starts_with("plan_crate_sync computes Cargo sync actions for engine ") => {
            let engine = parse_engine(&quoted_args(text)[0]);
            let dir = world.temp_dir.as_ref().expect("temp_dir").path();
            world.sync_actions =
                plan_crate_sync(engine, &world.manifest_entries, &world.existing_deps, dir)
                    .expect("plan_crate_sync succeeds");
        }
        "existing path and workspace crate sources are preserved with only missing features added" =>
        {
            let iced_core_action = world
                .sync_actions
                .iter()
                .find(|a| a.crate_name == "draki-iced-core")
                .expect("draki-iced-core update action");
            assert!(iced_core_action.is_update_existing);
            assert_eq!(
                iced_core_action.source,
                CrateSource::Path("../../crates/draki-iced-core".to_string())
            );
            assert_eq!(iced_core_action.features_to_add, vec!["chart"]);

            let iced_action = world
                .sync_actions
                .iter()
                .find(|a| a.crate_name == "iced")
                .expect("iced update action");
            assert!(iced_action.is_update_existing);
            assert_eq!(iced_action.source, CrateSource::Workspace);
        }
        "duplicate features across packages are merged and sorted without duplication" => {
            let iced_action = world
                .sync_actions
                .iter()
                .find(|a| a.crate_name == "iced")
                .expect("iced update action");
            assert_eq!(iced_action.features_to_add, vec!["canvas", "image"]);
            assert_eq!(
                iced_action.to_cargo_args(),
                vec!["add", "--features", "canvas,image", "--", "iced",]
            );
        }
        "missing registry crates are planned with their version and flags" => {
            let ext = world
                .sync_actions
                .iter()
                .find(|a| a.crate_name == "draki-ext-widgets")
                .expect("draki-ext-widgets add action");
            assert_eq!(
                ext.to_cargo_args(),
                vec!["add", "--", "draki-ext-widgets@0.2"]
            );

            let skia = world
                .sync_actions
                .iter()
                .find(|a| a.crate_name == "tiny-skia")
                .expect("tiny-skia add action");
            assert_eq!(
                skia.to_cargo_args(),
                vec!["add", "--no-default-features", "--", "tiny-skia@0.11"]
            );
        }
        r#"build_engine_cfg_env runs for engine "gpui" with ambient encoded flags "-C\u001fopt-level=2" and fallback RUSTFLAGS "-D warnings""# =>
        {
            let ambient = AmbientRustflags {
                encoded: Some("-C\x1fopt-level=2".to_string()),
                rustflags: Some("-D warnings".to_string()),
            };
            world.cfg_env = Some(build_engine_cfg_env(Engine::Gpui, &ambient));
        }
        r#"CARGO_ENCODED_RUSTFLAGS preserves "-C" and "opt-level=2" with precedence over RUSTFLAGS"# =>
        {
            let (key, val) = world.cfg_env.as_ref().expect("cfg_env");
            assert_eq!(key, CARGO_ENCODED_RUSTFLAGS_ENV);
            let parts: Vec<&str> = val.split('\x1f').collect();
            assert_eq!(parts[0], "-C");
            assert_eq!(parts[1], "opt-level=2");
            assert!(
                !parts.contains(&"-D"),
                "RUSTFLAGS must be ignored when encoded is set"
            );
        }
        r#"build_engine_cfg_env runs for engine "web" with only ambient RUSTFLAGS "-C target-feature=+simd128""# =>
        {
            let ambient = AmbientRustflags {
                encoded: None,
                rustflags: Some("-C target-feature=+simd128".to_string()),
            };
            world.cfg_env = Some(build_engine_cfg_env(Engine::Web, &ambient));
        }
        r#"CARGO_ENCODED_RUSTFLAGS preserves "-C" and "target-feature=+simd128""# => {
            let (key, val) = world.cfg_env.as_ref().expect("cfg_env");
            assert_eq!(key, CARGO_ENCODED_RUSTFLAGS_ENV);
            let parts: Vec<&str> = val.split('\x1f').collect();
            assert_eq!(parts[0], "-C");
            assert_eq!(parts[1], "target-feature=+simd128");
        }
        _ if text.starts_with("CARGO_ENCODED_RUSTFLAGS emits engine cfg flags for ") => {
            let engine_name = &quoted_args(text)[0];
            let (_, val) = world.cfg_env.as_ref().expect("cfg_env");
            let parts: Vec<&str> = val.split('\x1f').collect();
            assert!(parts.contains(&"--cfg"));
            assert!(parts.contains(&"--check-cfg"));
            assert!(
                parts
                    .iter()
                    .any(|p| *p == format!(r#"engine="{engine_name}""#)),
                "expected engine=\"{engine_name}\" in {parts:?}"
            );
            assert!(
                parts.contains(&engine_name.as_str()),
                "expected `{engine_name}` cfg in {parts:?}"
            );
            assert!(
                parts
                    .iter()
                    .any(|p| p.contains(&format!("cfg({engine_name})"))),
                "expected check-cfg for `{engine_name}` in {parts:?}"
            );
        }
        "format_targets_output runs for all engines in text mode" => {
            world.targets_text =
                Some(format_targets_output(None, false).expect("format targets text"));
        }
        r#"the text targets report lists "iced", "gpui", and "web""# => {
            let text_out = world.targets_text.as_deref().expect("targets_text");
            for engine in ["iced", "gpui", "web"] {
                assert!(
                    text_out.contains(&format!("Engine: {engine} (")),
                    "expected `{engine}` in targets text report:\n{text_out}"
                );
            }
        }
        r#"format_targets_output runs filtered to engine "web" in JSON mode"# => {
            world.targets_json =
                Some(format_targets_output(Some(Engine::Web), true).expect("format targets json"));
        }
        r#"the JSON targets report contains only engine "web" with wasm bundle support"# => {
            let json_out = world.targets_json.as_deref().expect("targets_json");
            let arr: serde_json::Value =
                serde_json::from_str(json_out).expect("valid JSON targets report");
            let list = arr.as_array().expect("JSON array");
            assert_eq!(list.len(), 1);
            assert_eq!(list[0]["engine"], "web");
            assert_eq!(list[0]["supportsWasmBundle"], true);
            assert_eq!(list[0]["targets"][0]["platform"], "wasm");
        }
        "build_cargo_debug_args runs for Iced with devtools and time-travel enabled" => {
            world.debug_args = build_cargo_debug_args(&CargoDebugArgs {
                subcommand: "run",
                engine: Engine::Iced,
                release: false,
                devtools: true,
                iced_debug: true,
                time_travel: true,
            });
        }
        r#"the Cargo args include "--features" with "draki-iced-core/devtools,iced/time-travel""# =>
        {
            assert_eq!(
                world.debug_args,
                vec![
                    "run",
                    "--features",
                    "draki-iced-core/devtools,iced/time-travel"
                ]
            );
        }
        r#"build_devtools_env_with_recording runs with record_out "trace.mp4" and record_fps 120"# =>
        {
            let record = RecordEnvConfig {
                record: false,
                record_out: Some(PathBuf::from("trace.mp4")),
                record_fps: Some(120),
                pointer_overlay: false,
            };
            world.devtools_env = build_devtools_env_with_recording(false, None, &record);
            world.record_cfg = Some(record);
        }
        r#"the environment enables DRAKI_DEVTOOLS, DRAKI_DEVTOOLS_RECORD, DRAKI_DEVTOOLS_OVERLAY, and clamps FPS to "60""# =>
        {
            let map: BTreeMap<&str, &str> = world
                .devtools_env
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            assert_eq!(map.get("DRAKI_DEVTOOLS"), Some(&"1"));
            assert_eq!(map.get("DRAKI_DEVTOOLS_PORT"), Some(&"9229"));
            assert_eq!(map.get("DRAKI_DEVTOOLS_RECORD"), Some(&"1"));
            assert_eq!(map.get("DRAKI_DEVTOOLS_RECORD_OUT"), Some(&"trace.mp4"));
            assert_eq!(map.get("DRAKI_DEVTOOLS_RECORD_FPS"), Some(&"60"));
            assert_eq!(map.get("DRAKI_DEVTOOLS_OVERLAY"), Some(&"1"));
        }
        r#"watched source filtering accepts "app/page.tsx" and rejects "src/generated/mod.rs" and "node_modules/pkg/index.ts""# =>
        {
            assert!(is_watched_source_path(Path::new("app/page.tsx")));
            assert!(is_watched_source_path(Path::new("app/docs/guide.mdx")));
            assert!(!is_watched_source_path(Path::new("src/generated/mod.rs")));
            assert!(!is_watched_source_path(Path::new(
                "node_modules/pkg/index.ts"
            )));
            assert!(!is_watched_source_path(Path::new("target/debug/app.rs")));
            assert!(!is_watched_source_path(Path::new("app/.draki/page.gen.ts")));
        }
        "the formatted debug banner includes the active recording output path and pointer overlay status" =>
        {
            let record = world.record_cfg.as_ref().expect("record_cfg");
            let banner =
                format_debug_banner_with_recording(Engine::Iced, Some(9229), false, true, record);
            assert!(banner.contains("http://127.0.0.1:9229"));
            assert!(banner.contains("60 fps -> trace.mp4"));
            assert!(banner.contains("pointer overlay on"));
        }
        "DrakiConfig parses the multi-engine document and resolves all configured engines" => {
            let raw = world
                .raw_config_json
                .as_deref()
                .expect("raw_config_json set");
            let cfg = DrakiConfig::parse_str(raw, Path::new("draki.json"))
                .expect("multi-engine draki.json parses");
            let resolved = cfg
                .resolve_all_engines()
                .expect("resolve_all_engines succeeds");
            world.parsed_config = Some(cfg);
            world.resolved_configs = resolved;
        }
        r#"configured_engines lists "iced", "gpui", and "web""# => {
            let cfg = world.parsed_config.as_ref().expect("parsed_config");
            assert_eq!(
                cfg.configured_engines(),
                vec![Engine::Iced, Engine::Gpui, Engine::Web]
            );
        }
        "each resolved target isolates its outDir, plugins, devtools, and bundle settings" => {
            assert_eq!(world.resolved_configs.len(), 3);
            let iced = &world.resolved_configs[0];
            assert_eq!(iced.engine, Engine::Iced);
            assert_eq!(iced.out_dir, "./src/generated/iced");
            assert_eq!(iced.file_name, "iced_mod.rs");
            assert!(iced.devtools);
            assert_eq!(iced.plugins, vec!["mdx", "screenshot"]);
            assert!(iced.targets.is_empty());
            assert_eq!(
                iced.bundle.as_ref().and_then(|b| b.identifier.as_deref()),
                Some("dev.draki.multi")
            );

            let gpui = &world.resolved_configs[1];
            assert_eq!(gpui.engine, Engine::Gpui);
            assert_eq!(gpui.out_dir, "./src/generated/gpui");
            assert_eq!(gpui.default_theme, ThemeMode::Light);
            assert!(gpui.devtools);
            assert_eq!(gpui.plugins, vec!["mdx", "global-hotkey"]);
            assert!(gpui.targets.is_empty());
            assert_eq!(
                gpui.bundle.as_ref().and_then(|b| b.product_name.as_deref()),
                Some("Draki Multi")
            );

            let web = &world.resolved_configs[2];
            assert_eq!(web.engine, Engine::Web);
            assert_eq!(web.out_dir, "./src/generated/web");
            assert!(!web.devtools);
            assert!(web.plugins.is_empty());
            assert!(web.targets.is_empty());
            let web_cfg = web.web.as_ref().expect("web config");
            assert_eq!(web_cfg.mount_id.as_deref(), Some("multi-root"));
            assert_eq!(web_cfg.use_hash_routing, Some(true));
            let web_bundle = web.bundle.as_ref().expect("web bundle merged");
            assert_eq!(web_bundle.identifier.as_deref(), Some("dev.draki.multi"));
            assert_eq!(web_bundle.targets, vec![BundleFormat::Wasm]);
        }
        "a targets-only draki.json defaults to its first canonical engine and rejects unconfigured engines" =>
        {
            let targets_only = DrakiConfig::parse_str(
                r#"{
                    "targets": {
                        "web": { "outDir": "./src/gen/web" },
                        "gpui": { "outDir": "./src/gen/gpui" }
                    }
                }"#,
                Path::new("draki.json"),
            )
            .expect("targets-only config parses");
            assert_eq!(targets_only.engine, Engine::Gpui);
            let default_resolved = targets_only.resolve_for_engine(None).unwrap();
            assert_eq!(default_resolved.engine, Engine::Gpui);
            assert_eq!(default_resolved.out_dir, "./src/gen/gpui");
            let err = targets_only
                .resolve_for_engine(Some(Engine::Iced))
                .expect_err("unconfigured engine must fail");
            assert!(matches!(
                err,
                ConfigError::UnconfiguredEngine {
                    requested: Engine::Iced,
                    ref configured,
                } if configured == &[Engine::Gpui, Engine::Web]
            ));
        }
        "resolve_all_engines rejects colliding output paths across configured engines" => {
            let colliding = DrakiConfig::parse_str(
                r#"{
                    "engine": "iced",
                    "targets": {
                        "iced": { "outDir": "./src/generated" },
                        "web": { "outDir": "src/generated/" }
                    }
                }"#,
                Path::new("draki.json"),
            )
            .expect("colliding config parses");
            let err = colliding
                .resolve_all_engines()
                .expect_err("colliding output paths must fail");
            assert!(matches!(
                err,
                ConfigError::ConflictingOutputPath {
                    first: Engine::Iced,
                    second: Engine::Web,
                    ref path,
                } if path == Path::new("src/generated/mod.rs")
            ));
        }
        r#"clap parses "--engine" and "--all-engines" flags across build, run, dev, bundle, and eval"# =>
        {
            world.parsed_engine_cmds = [
                "cargo-draki draki build --engine web --codegen-only",
                "draki build --all-engines --codegen-only",
                "draki run --engine gpui",
                "draki dev --engine web",
                "draki bundle --engine web --dry-run",
                "draki eval --entry app/page.tsx --engine web --xml",
                "draki add @draki/ui --engine gpui --dry-run",
                "draki sync --engine web --dry-run",
            ]
            .into_iter()
            .map(|line| {
                Cli::try_parse_from(normalize_argv(os_words(line)))
                    .unwrap_or_else(|e| panic!("failed to parse `{line}`: {e}"))
                    .command
            })
            .collect();

            world.engine_conflict_err = Some(
                Cli::try_parse_from(normalize_argv(os_words(
                    "draki build --engine iced --all-engines",
                )))
                .expect_err("--engine and --all-engines must conflict")
                .kind(),
            );
        }
        r#"every subcommand captures its engine override and rejects conflicting "--engine" with "--all-engines""# =>
        {
            assert_eq!(world.parsed_engine_cmds.len(), 8);
            assert!(matches!(
                world.parsed_engine_cmds[0],
                Commands::Build {
                    engine: Some(Engine::Web),
                    all_engines: false,
                    codegen_only: true,
                    ..
                }
            ));
            assert!(matches!(
                world.parsed_engine_cmds[1],
                Commands::Build {
                    engine: None,
                    all_engines: true,
                    codegen_only: true,
                    ..
                }
            ));
            assert!(matches!(
                world.parsed_engine_cmds[2],
                Commands::Run {
                    engine: Some(Engine::Gpui),
                    ..
                }
            ));
            assert!(matches!(
                world.parsed_engine_cmds[3],
                Commands::Dev {
                    engine: Some(Engine::Web),
                    ..
                }
            ));
            assert!(matches!(
                world.parsed_engine_cmds[4],
                Commands::Bundle {
                    engine: Some(Engine::Web),
                    dry_run: true,
                    ..
                }
            ));
            assert!(matches!(
                world.parsed_engine_cmds[5],
                Commands::Eval {
                    engine: Some(Engine::Web),
                    xml: true,
                    ..
                }
            ));
            assert!(matches!(
                world.parsed_engine_cmds[6],
                Commands::Add {
                    engine: Some(Engine::Gpui),
                    dry_run: true,
                    ..
                }
            ));
            assert!(matches!(
                world.parsed_engine_cmds[7],
                Commands::Sync {
                    engine: Some(Engine::Web),
                    dry_run: true,
                    ..
                }
            ));
            assert_eq!(
                world.engine_conflict_err,
                Some(clap::error::ErrorKind::ArgumentConflict)
            );
        }
        "prepare_resolved_codegen_config materializes an isolated single-engine JSON config and removes it on drop" =>
        {
            let dir = world.temp_dir.as_ref().expect("temp_dir").path();
            let config_path = dir.join("draki.json");
            let raw_json = r#"{
                "engine": "iced",
                "plugins": ["screenshot", "mdx"],
                "targets": {
                    "iced": { "outDir": "./src/gen/iced" },
                    "web": {
                        "outDir": "./src/gen/web",
                        "plugins": ["mdx"],
                        "web": { "mountId": "bdd-web-root" }
                    }
                }
            }"#;
            fs::write(&config_path, raw_json).expect("write draki.json");
            let raw_cfg = DrakiConfig::load(&config_path).expect("load draki.json");
            let web_cfg = raw_cfg
                .resolve_for_engine(Some(Engine::Web))
                .expect("resolve web");

            let materialized_path = {
                let prepared = prepare_resolved_codegen_config(
                    dir,
                    &config_path,
                    Some(&raw_cfg),
                    Some(&web_cfg),
                )
                .expect("materialize resolved web config");
                assert!(prepared.is_materialized());
                let json: serde_json::Value = serde_json::from_str(
                    &fs::read_to_string(prepared.path()).expect("read materialized config"),
                )
                .expect("valid materialized JSON");
                assert_eq!(json["engine"], "web");
                assert_eq!(json["outDir"], "./src/gen/web");
                assert_eq!(json["plugins"], serde_json::json!(["mdx"]));
                assert_eq!(json["web"]["mountId"], "bdd-web-root");
                assert!(json.get("targets").is_none());
                prepared.path().to_path_buf()
            };
            assert!(
                !materialized_path.exists(),
                "materialized codegen config must be removed on drop"
            );
        }
        other => panic!("Unrecognized @cli BDD step (line {}): {other}", step.line),
    }
}

#[test]
fn bdd_cli_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_cli_and_bundler.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<CliWorld>(&feature, "@cli", exec_cli_step);
    assert_eq!(executed, 13);
}
