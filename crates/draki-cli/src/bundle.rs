//! CLI orchestration for `draki targets` and `draki bundle`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use clap::ValueEnum;
use draki_bundler::{
    BuildCommandSpec, BuildRunner, BundleConfig, BundleOptions, BundlePlan, BundlePlanRequest,
    bundle_project, execute_build_step_with_env, host_target_triple, plan_bundle,
};
use draki_runtime::{BundleFormat, PluginBundleMetadata, TargetPlatform};
use serde::Serialize;

use crate::config::{DrakiConfig, Engine};
use crate::manifest::{is_draki_package_name, read_package_json};
use crate::runner::{AmbientRustflags, build_engine_cfg_env, resolve_abs_path, run_codegen};

/// CLI-facing wrapper around [`draki_bundler::BuildRunner`] implementing [`clap::ValueEnum`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum CliBuildRunner {
    #[default]
    Auto,
    Cargo,
    Cross,
    #[value(name = "cargo-xwin")]
    CargoXwin,
}

impl From<CliBuildRunner> for BuildRunner {
    fn from(value: CliBuildRunner) -> Self {
        match value {
            CliBuildRunner::Auto => Self::Auto,
            CliBuildRunner::Cargo => Self::Cargo,
            CliBuildRunner::Cross => Self::Cross,
            CliBuildRunner::CargoXwin => Self::CargoXwin,
        }
    }
}

/// Parsed CLI options for `draki bundle`.
#[derive(Debug, Clone)]
pub struct BundleCliArgs {
    pub config: PathBuf,
    pub target: Option<String>,
    pub bundles: Option<Vec<BundleFormat>>,
    pub runner: CliBuildRunner,
    pub out_dir: Option<PathBuf>,
    pub binary: Option<PathBuf>,
    pub skip_codegen: bool,
    pub debug: bool,
    pub no_sign: bool,
    pub updater: bool,
    pub dry_run: bool,
}

/// Fully resolved plan + merged metadata ready for execution or dry-run reporting.
#[derive(Debug, Clone)]
pub struct ResolvedBundleExecution {
    pub project_dir: PathBuf,
    pub abs_config: PathBuf,
    pub config: DrakiConfig,
    pub binary_name: String,
    pub bundle_config: BundleConfig,
    pub plugin_metadata: PluginBundleMetadata,
    pub plan: BundlePlan,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EngineTargetsReport {
    engine: &'static str,
    package: &'static str,
    companion_crate: &'static str,
    supports_raw_window_handle: bool,
    supports_wasm_bundle: bool,
    targets: Vec<TargetBundlesReport>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TargetBundlesReport {
    platform: &'static str,
    default_triple: &'static str,
    supported_bundles: Vec<&'static str>,
    default_bundles: Vec<&'static str>,
}

/// Renders the `draki targets` report in either human-readable table or JSON format.
pub fn format_targets_output(engine_filter: Option<Engine>, as_json: bool) -> Result<String> {
    let engines: Vec<Engine> = match engine_filter {
        Some(engine) => vec![engine],
        None => Engine::all().to_vec(),
    };

    let reports: Vec<EngineTargetsReport> = engines
        .into_iter()
        .map(|engine| {
            let caps = engine.capabilities();
            let targets = engine
                .supported_targets()
                .iter()
                .map(|&platform| TargetBundlesReport {
                    platform: platform.as_str(),
                    default_triple: platform.default_triple(),
                    supported_bundles: engine
                        .supported_bundles(platform)
                        .iter()
                        .map(|b| b.as_str())
                        .collect(),
                    default_bundles: engine
                        .default_bundles(platform)
                        .iter()
                        .map(|b| b.as_str())
                        .collect(),
                })
                .collect();

            EngineTargetsReport {
                engine: engine.as_str(),
                package: engine.package_name(),
                companion_crate: engine.companion_crate(),
                supports_raw_window_handle: caps.supports_raw_window_handle,
                supports_wasm_bundle: caps.supports_wasm_bundle,
                targets,
            }
        })
        .collect();

    if as_json {
        return Ok(serde_json::to_string_pretty(&reports)?);
    }

    let mut out = String::new();
    for (idx, report) in reports.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&format!(
            "Engine: {} ({} / {})\n",
            report.engine, report.package, report.companion_crate
        ));
        out.push_str(&format!(
            "  Capabilities: raw-window-handle={}, wasm-bundle={}\n",
            report.supports_raw_window_handle, report.supports_wasm_bundle
        ));
        for target in &report.targets {
            out.push_str(&format!(
                "  - {:<8} ({:<26}) bundles=[{}] default=[{}]\n",
                target.platform,
                target.default_triple,
                target.supported_bundles.join(", "),
                target.default_bundles.join(", "),
            ));
        }
    }
    Ok(out)
}

/// Prints the `draki targets` report to stdout.
pub fn cmd_targets(engine_filter: Option<Engine>, as_json: bool) -> Result<()> {
    let output = format_targets_output(engine_filter, as_json)?;
    print!("{output}");
    if as_json {
        println!();
    }
    Ok(())
}

/// Resolves config, Cargo metadata, plugin bundle metadata, and validated [`BundlePlan`]
/// without executing compilation or packaging.
pub fn resolve_bundle_execution(args: &BundleCliArgs) -> Result<ResolvedBundleExecution> {
    resolve_bundle_execution_with_target_dir(args, None)
}

fn resolve_bundle_execution_with_target_dir(
    args: &BundleCliArgs,
    target_dir_override: Option<PathBuf>,
) -> Result<ResolvedBundleExecution> {
    let abs_config = resolve_abs_path(&args.config)?;
    let config = DrakiConfig::load(&abs_config)?;
    if !args.debug && config.devtools {
        bail!(
            "cannot build a release bundle with `\"devtools\": true` in {}; \
             disable `\"devtools\"` for release builds or pass `--debug` for a debug bundle",
            abs_config.display()
        );
    }
    let project_dir = abs_config
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let cargo_meta = read_cargo_package_meta(&project_dir.join("Cargo.toml"));
    let explicit_binary = match &args.binary {
        Some(path) => Some(resolve_abs_path(path)?),
        None => None,
    };

    let binary_name = cargo_meta
        .bin_name
        .clone()
        .or_else(|| cargo_meta.package_name.clone())
        .or_else(|| {
            explicit_binary
                .as_ref()
                .and_then(|p| p.file_stem())
                .and_then(|s| s.to_str())
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| "draki-app".to_string());

    let mut bundle_config = config.bundle.clone().unwrap_or_default();
    if config.engine == Engine::Web && bundle_config.wasm.mount_id.is_none() {
        bundle_config.wasm.mount_id = Some("draki-app".to_string());
    }
    if bundle_config.version.is_none() {
        bundle_config.version = cargo_meta.version;
    }
    if bundle_config.description.is_none() {
        bundle_config.description = cargo_meta.description;
    }
    if bundle_config.homepage.is_none() {
        bundle_config.homepage = cargo_meta.homepage;
    }

    let requested_formats = match &args.bundles {
        Some(list) if list.is_empty() => {
            bail!("`--bundles` must specify at least one bundle format");
        }
        Some(list) => Some(list.clone()),
        None => None,
    };

    let target_dir = target_dir_override.unwrap_or_else(|| resolve_cargo_target_dir(&project_dir));
    let out_dir = match &args.out_dir {
        Some(dir) => Some(resolve_abs_path(dir)?),
        None => None,
    };

    let mut plan = plan_bundle(&BundlePlanRequest {
        engine: config.engine.kind(),
        target_dir,
        binary_name: binary_name.clone(),
        host_triple: host_target_triple().to_string(),
        target: args.target.clone(),
        requested_formats,
        configured_formats: bundle_config.targets.clone(),
        runner: args.runner.into(),
        out_dir,
        explicit_binary,
        release: !args.debug,
        emit_updater_manifest: args.updater || bundle_config.updater.enabled,
    })?;

    if config.devtools && plan.target_platform == TargetPlatform::Wasm {
        bail!(
            "cannot build a WebAssembly bundle with `\"devtools\": true` in {}; \
             DevTools is desktop-only — set `\"devtools\": false` to bundle for WASM",
            abs_config.display()
        );
    }

    if args.debug
        && config.devtools
        && config.engine == Engine::Iced
        && let Some(build_cmd) = plan.build_command.as_mut()
    {
        append_cargo_feature(&mut build_cmd.args, "draki-iced-core/devtools");
    }

    let mut plugin_metadata = config.resolve_plugin_bundle_metadata(&binary_name);
    merge_installed_package_metadata(&project_dir, plan.target_platform, &mut plugin_metadata)?;

    Ok(ResolvedBundleExecution {
        project_dir,
        abs_config,
        config,
        binary_name,
        bundle_config,
        plugin_metadata,
        plan,
    })
}

fn execute_bundle_build_step(
    resolved: &ResolvedBundleExecution,
    build_spec: &BuildCommandSpec,
    ambient: &AmbientRustflags,
    extra_envs: &[(String, String)],
) -> Result<PathBuf> {
    let mut cargo_env = Vec::with_capacity(1 + extra_envs.len());
    cargo_env.push(build_engine_cfg_env(resolved.config.engine, ambient));
    cargo_env.extend(extra_envs.iter().cloned());
    execute_build_step_with_env(&resolved.project_dir, build_spec, &cargo_env)?;
    Ok(draki_bundler::runner::resolve_built_binary_path(
        build_spec,
        &resolved.binary_name,
    ))
}

/// Runs `draki bundle`: validates engine/target/bundle capabilities, runs optional TSX codegen
/// and Cargo/cross/cargo-xwin build, then invokes `draki-bundler`.
pub fn cmd_bundle(args: &BundleCliArgs) -> Result<()> {
    let resolved = resolve_bundle_execution(args)?;

    if args.dry_run {
        print_dry_run_plan(&resolved, args);
        return Ok(());
    }

    let mut binary_path = resolved.plan.binary_path.clone();
    if let Some(build_spec) = &resolved.plan.build_command {
        if !args.skip_codegen {
            run_codegen(
                &resolved.project_dir,
                &resolved.abs_config,
                resolved.config.devtools,
            )?;
        }
        println!("Running: {}", build_spec.display_command());
        let ambient = AmbientRustflags::from_env();
        binary_path = execute_bundle_build_step(&resolved, build_spec, &ambient, &[])?;
    }

    let options = BundleOptions {
        project_dir: resolved.project_dir,
        binary_path,
        binary_name: resolved.binary_name,
        out_dir: resolved.plan.out_dir,
        target_triple: resolved.plan.target_triple,
        target_platform: resolved.plan.target_platform,
        formats: resolved.plan.formats,
        config: resolved.bundle_config,
        plugin_metadata: resolved.plugin_metadata,
        no_sign: args.no_sign,
        emit_updater_manifest: resolved.plan.emit_updater_manifest,
        tool_search_paths: None,
    };

    let output = bundle_project(&options)?;
    for artifact in &output.artifacts {
        println!("[{}] {}", artifact.format, artifact.path.display());
        for note in &artifact.notes {
            println!("  note: {note}");
        }
    }
    if let Some(manifest_path) = &output.updater_manifest {
        println!("[updater] {}", manifest_path.display());
    }

    Ok(())
}

fn append_cargo_feature(args: &mut Vec<String>, feature: &str) {
    let passthrough_pos = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());

    let mut idx = 0;
    while idx < passthrough_pos {
        if (args[idx] == "--features" || args[idx] == "-F") && idx + 1 < passthrough_pos {
            let existing = &mut args[idx + 1];
            if !existing
                .split([',', ' '])
                .any(|f| !f.is_empty() && f == feature)
            {
                if !existing.is_empty() {
                    existing.push(',');
                }
                existing.push_str(feature);
            }
            return;
        }
        if let Some(rest) = args[idx]
            .strip_prefix("--features=")
            .or_else(|| args[idx].strip_prefix("-F="))
        {
            if !rest
                .split([',', ' '])
                .any(|f| !f.is_empty() && f == feature)
            {
                if rest.is_empty() {
                    args[idx].push_str(feature);
                } else {
                    args[idx].push(',');
                    args[idx].push_str(feature);
                }
            }
            return;
        }
        idx += 1;
    }

    args.splice(
        passthrough_pos..passthrough_pos,
        ["--features".to_string(), feature.to_string()],
    );
}

fn print_dry_run_plan(resolved: &ResolvedBundleExecution, args: &BundleCliArgs) {
    let formats: Vec<&str> = resolved.plan.formats.iter().map(|f| f.as_str()).collect();
    println!(
        "[dry-run] engine={} target={} ({}) bundles=[{}]",
        resolved.plan.engine,
        resolved.plan.target_triple,
        resolved.plan.target_platform,
        formats.join(", ")
    );
    if let Some(build_spec) = &resolved.plan.build_command {
        if !args.skip_codegen {
            let devtools_flag = if resolved.config.devtools {
                " --devtools"
            } else {
                ""
            };
            println!(
                "[dry-run] codegen: draki-core build --config {}{devtools_flag}",
                resolved.abs_config.display()
            );
        }
        println!(
            "[dry-run] cfg: engine=\"{}\", {}",
            resolved.config.engine, resolved.config.engine
        );
        println!("[dry-run] compile: {}", build_spec.display_command());
    } else {
        println!(
            "[dry-run] binary: {} (compile skipped)",
            resolved.plan.binary_path.display()
        );
    }
    println!("[dry-run] out-dir: {}", resolved.plan.out_dir.display());
    if resolved.plan.emit_updater_manifest {
        println!(
            "[dry-run] updater: {}",
            resolved.plan.out_dir.join("update-manifest.json").display()
        );
    }
}

#[derive(Debug, Default)]
struct CargoPackageMeta {
    package_name: Option<String>,
    bin_name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    homepage: Option<String>,
}

fn read_cargo_package_meta(cargo_toml_path: &Path) -> CargoPackageMeta {
    let Ok(raw) = fs::read_to_string(cargo_toml_path) else {
        return CargoPackageMeta::default();
    };
    let Ok(doc) = toml::from_str::<toml::Value>(&raw) else {
        return CargoPackageMeta::default();
    };

    let pkg = doc.get("package").and_then(toml::Value::as_table);
    let first_bin = doc
        .get("bin")
        .and_then(toml::Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(toml::Value::as_table)
        .and_then(|tbl| tbl.get("name"))
        .and_then(toml::Value::as_str)
        .map(ToString::to_string);

    let mut workspace_pkg_cache = None;

    CargoPackageMeta {
        package_name: pkg
            .and_then(|t| t.get("name"))
            .and_then(toml::Value::as_str)
            .map(ToString::to_string),
        bin_name: first_bin,
        version: resolve_pkg_string_field(pkg, "version", &mut workspace_pkg_cache, cargo_toml_path),
        description: resolve_pkg_string_field(
            pkg,
            "description",
            &mut workspace_pkg_cache,
            cargo_toml_path,
        ),
        homepage: resolve_pkg_string_field(
            pkg,
            "homepage",
            &mut workspace_pkg_cache,
            cargo_toml_path,
        ),
    }
}

fn resolve_pkg_string_field(
    pkg: Option<&toml::map::Map<String, toml::Value>>,
    field: &str,
    workspace_pkg: &mut Option<Option<toml::map::Map<String, toml::Value>>>,
    cargo_toml_path: &Path,
) -> Option<String> {
    let val = pkg?.get(field)?;
    if let Some(s) = val.as_str() {
        return Some(s.to_string());
    }
    let inherits_workspace = val
        .as_table()
        .and_then(|t| t.get("workspace"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    if !inherits_workspace {
        return None;
    }
    let ws_pkg = workspace_pkg
        .get_or_insert_with(|| find_workspace_package_table(cargo_toml_path))
        .as_ref()?;
    ws_pkg
        .get(field)
        .and_then(toml::Value::as_str)
        .map(ToString::to_string)
}

fn find_workspace_package_table(
    cargo_toml_path: &Path,
) -> Option<toml::map::Map<String, toml::Value>> {
    let start = cargo_toml_path.parent()?;
    for ancestor in start.ancestors() {
        let candidate = ancestor.join("Cargo.toml");
        let Ok(raw) = fs::read_to_string(&candidate) else {
            continue;
        };
        let Ok(doc) = toml::from_str::<toml::Value>(&raw) else {
            continue;
        };
        if let Some(ws) = doc.get("workspace").and_then(toml::Value::as_table) {
            return ws
                .get("package")
                .and_then(toml::Value::as_table)
                .cloned();
        }
    }
    None
}

fn resolve_cargo_target_dir(project_dir: &Path) -> PathBuf {
    if let Some(env_dir) = std::env::var_os("CARGO_TARGET_DIR") {
        let path = PathBuf::from(env_dir);
        if !path.as_os_str().is_empty() {
            return resolve_abs_path(&path).unwrap_or(path);
        }
    }

    for ancestor in project_dir.ancestors() {
        let cargo_toml = ancestor.join("Cargo.toml");
        if let Ok(raw) = fs::read_to_string(&cargo_toml)
            && let Ok(doc) = toml::from_str::<toml::Value>(&raw)
            && doc.get("workspace").is_some()
        {
            return ancestor.join("target");
        }
    }

    project_dir.join("target")
}

fn merge_installed_package_metadata(
    project_dir: &Path,
    target_platform: TargetPlatform,
    out_meta: &mut PluginBundleMetadata,
) -> Result<()> {
    let pkg_json_path = project_dir.join("package.json");
    if !pkg_json_path.is_file() {
        return Ok(());
    }
    let pkg_json = read_package_json(&pkg_json_path)?;
    for pkg_name in pkg_json
        .dependencies
        .keys()
        .chain(pkg_json.dev_dependencies.keys())
        .filter(|name| is_draki_package_name(name))
    {
        for ancestor in project_dir.ancestors() {
            let mut candidate = ancestor.join("node_modules");
            for seg in pkg_name.split('/') {
                candidate.push(seg);
            }
            candidate.push("package.json");
            if candidate.is_file() {
                let installed = read_package_json(&candidate)?;
                if let Some(manifest) = installed.draki {
                    manifest.check_target_compatibility(pkg_name, target_platform)?;
                    if let Some(bundle_meta) = manifest.bundle_metadata {
                        out_meta.merge_from(bundle_meta);
                    }
                }
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_bundler::{BundlerError, UpdateManifest};
    use tempfile::TempDir;

    #[test]
    fn targets_output_renders_both_engines_in_text_and_json() {
        let text = format_targets_output(None, false).expect("render targets table");
        assert!(text.contains("Engine: iced"));
        assert!(text.contains("Engine: gpui"));
        assert!(text.contains("Engine: tui"));
        assert!(text.contains("Engine: web"));
        assert!(text.contains("wasm32-unknown-unknown"));
        assert!(text.contains("dmg"));
        assert!(text.contains("deb"));

        let json_str = format_targets_output(Some(Engine::Gpui), true).expect("render json");
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        let arr = parsed.as_array().expect("json array");
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["engine"], "gpui");
        assert_eq!(arr[0]["supportsWasmBundle"], true);

        let web_json = format_targets_output(Some(Engine::Web), true).expect("render web json");
        let web_parsed: serde_json::Value = serde_json::from_str(&web_json).unwrap();
        let web_arr = web_parsed.as_array().expect("json array");
        assert_eq!(web_arr.len(), 1);
        assert_eq!(web_arr[0]["engine"], "web");
        assert_eq!(web_arr[0]["package"], "@draki/web-core");
        assert_eq!(web_arr[0]["companionCrate"], "draki-web-core");
        assert_eq!(web_arr[0]["supportsWasmBundle"], true);
        assert_eq!(web_arr[0]["supportsRawWindowHandle"], false);
        let targets = web_arr[0]["targets"].as_array().expect("targets array");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0]["platform"], "wasm");
    }

    #[test]
    fn web_engine_bundle_defaults_to_wasm_dom_mount_and_rejects_desktop_targets() {
        let tmp = TempDir::new().expect("temp dir");
        let project = tmp.path().join("web-demo");
        let out_dir = tmp.path().join("dist");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("Cargo.toml"),
            "[package]\nname = \"web-demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(project.join("draki.json"), r#"{"engine": "web"}"#).unwrap();

        let fake_wasm = project.join("web_demo.wasm");
        fs::write(&fake_wasm, b"\0asm\x01\0\0\0").unwrap();

        let plan = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: None,
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: Some(out_dir.clone()),
            binary: None,
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("web engine should default to wasm target");
        assert_eq!(plan.plan.target_platform, TargetPlatform::Wasm);
        assert_eq!(plan.plan.target_triple, "wasm32-unknown-unknown");
        assert_eq!(plan.plan.formats, vec![BundleFormat::Wasm]);
        assert_eq!(plan.bundle_config.wasm.mount_id.as_deref(), Some("draki-app"));

        let bad_target = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("macos".to_string()),
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect_err("web engine must reject macos target");
        assert!(matches!(
            bad_target.downcast_ref::<BundlerError>(),
            Some(BundlerError::EngineUnsupportedTarget {
                engine: draki_runtime::EngineKind::Web,
                target: TargetPlatform::Macos,
            })
        ));

        cmd_bundle(&BundleCliArgs {
            config: project.join("draki.json"),
            target: None,
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: Some(out_dir.clone()),
            binary: Some(fake_wasm),
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: false,
            dry_run: false,
        })
        .expect("web engine bundle with explicit wasm binary should succeed");

        let html = fs::read_to_string(out_dir.join("wasm/index.html")).expect("read index.html");
        assert!(html.contains("<div id=\"draki-app\"></div>"));
        assert!(!html.contains("<canvas"));
    }

    #[test]
    fn resolves_bundle_plan_and_executes_with_explicit_binary_and_plugin_metadata() {
        let tmp = TempDir::new().expect("temp dir");
        let project = tmp.path().join("my-app");
        let out_dir = tmp.path().join("dist");
        fs::create_dir_all(&project).unwrap();

        fs::write(
            project.join("Cargo.toml"),
            r#"[package]
name = "my-notes"
version = "2.1.0"
edition = "2024"
description = "Cross-platform notes"
"#,
        )
        .unwrap();

        fs::write(
            project.join("draki.json"),
            r#"{
                "engine": "iced",
                "plugins": ["screenshot", "deep-link"],
                "bundle": {
                    "productName": "My Notes",
                    "identifier": "dev.draki.mynotes",
                    "urlSchemes": ["mynotes"]
                }
            }"#,
        )
        .unwrap();

        let fake_bin = project.join("my-notes-bin");
        fs::write(&fake_bin, b"#!/bin/sh\necho hi\n").unwrap();

        // Dry-run / plan check for WASM target.
        let wasm_plan = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("wasm".to_string()),
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: Some(out_dir.clone()),
            binary: None,
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: true,
            dry_run: true,
        })
        .expect("wasm bundle plan should succeed");
        assert_eq!(wasm_plan.plan.target_triple, "wasm32-unknown-unknown");
        assert_eq!(wasm_plan.plan.target_platform, TargetPlatform::Wasm);
        assert_eq!(wasm_plan.plan.formats, vec![BundleFormat::Wasm]);
        assert_eq!(wasm_plan.bundle_config.version.as_deref(), Some("2.1.0"));
        assert!(wasm_plan.plan.emit_updater_manifest);

        // Incompatible bundle format fails BEFORE compile.
        let bad_err = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("x86_64-unknown-linux-gnu".to_string()),
            bundles: Some(vec![BundleFormat::Dmg]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect_err("dmg on linux target must be rejected upfront");
        assert!(matches!(
            bad_err.downcast_ref::<BundlerError>(),
            Some(BundlerError::IncompatibleBundleFormat {
                format: BundleFormat::Dmg,
                target: TargetPlatform::Linux,
            })
        ));

        // End-to-end execution with `--binary` for macOS `.app` verifies merged plugin Info.plist.
        cmd_bundle(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: Some(out_dir.clone()),
            binary: Some(fake_bin),
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: true,
            dry_run: false,
        })
        .expect("cmd_bundle with --binary should succeed");

        let plist_path = out_dir.join("macos/My Notes.app/Contents/Info.plist");
        let plist_val = plist::Value::from_file(&plist_path).expect("parse generated Info.plist");
        let dict = plist_val.as_dictionary().unwrap();
        assert_eq!(
            dict.get("CFBundleIdentifier")
                .and_then(plist::Value::as_string),
            Some("dev.draki.mynotes")
        );
        assert_eq!(
            dict.get("CFBundleShortVersionString")
                .and_then(plist::Value::as_string),
            Some("2.1.0")
        );
        assert!(
            dict.get("NSScreenCaptureUsageDescription")
                .and_then(plist::Value::as_string)
                .is_some_and(|s| s.contains("My Notes")),
            "screenshot plugin must inject NSScreenCaptureUsageDescription into Info.plist"
        );
        let url_types = dict
            .get("CFBundleURLTypes")
            .and_then(plist::Value::as_array)
            .expect("CFBundleURLTypes must be present");
        let url_dict = url_types[0]
            .as_dictionary()
            .expect("CFBundleURLTypes entry must be a dictionary");
        assert_eq!(
            url_dict
                .get("CFBundleURLName")
                .and_then(plist::Value::as_string),
            Some("dev.draki.mynotes")
        );
        let schemes: Vec<&str> = url_dict
            .get("CFBundleURLSchemes")
            .and_then(plist::Value::as_array)
            .expect("CFBundleURLSchemes array")
            .iter()
            .filter_map(plist::Value::as_string)
            .collect();
        assert_eq!(schemes, vec!["mynotes"]);

        let manifest_raw = fs::read_to_string(out_dir.join("update-manifest.json"))
            .expect("read update-manifest.json");
        let manifest: UpdateManifest =
            serde_json::from_str(&manifest_raw).expect("parse update-manifest.json");
        assert_eq!(manifest.version, "2.1.0");
        assert_eq!(manifest.product_name, "My Notes");
        assert_eq!(manifest.identifier, "dev.draki.mynotes");
        assert_eq!(manifest.target, "aarch64-apple-darwin");
        assert_eq!(manifest.platform, TargetPlatform::Macos);
        assert_eq!(manifest.artifacts.len(), 1);
        assert_eq!(manifest.artifacts[0].format, BundleFormat::App);
        assert_eq!(manifest.artifacts[0].kind, "directory");
        assert_eq!(manifest.artifacts[0].relative_path, "macos/My Notes.app");
        assert_eq!(manifest.artifacts[0].sha256.len(), 64);
        assert!(manifest.artifacts[0].size > 0);
        assert!(
            manifest.platforms.is_empty(),
            "directory-only .app bundle must not emit single-file entries into platforms"
        );

        // File-artifact bundle (`.zip`) populates `platforms[target]` with percent-encoded relative URL and blockmap.
        let zip_out = tmp.path().join("dist-zip");
        cmd_bundle(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("x86_64-pc-windows-msvc".to_string()),
            bundles: Some(vec![BundleFormat::PortableZip]),
            runner: CliBuildRunner::Auto,
            out_dir: Some(zip_out.clone()),
            binary: Some(project.join("my-notes-bin")),
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: true,
            dry_run: false,
        })
        .expect("cmd_bundle for portable zip should succeed");

        let zip_file_path = zip_out.join("zip/My Notes_2.1.0_x86_64.zip");
        let zip_bm_path = zip_out.join("zip/My Notes_2.1.0_x86_64.zip.blockmap");
        let zip_bytes = fs::read(&zip_file_path).expect("read generated zip");
        let zip_bm_bytes = fs::read(&zip_bm_path).expect("read generated zip blockmap");
        let expected_zip_sha = draki_bundler::sha256_bytes(&zip_bytes);
        let expected_bm_sha = draki_bundler::sha256_bytes(&zip_bm_bytes);
        let expected_zip_size = zip_bytes.len() as u64;

        let zip_manifest: UpdateManifest = serde_json::from_str(
            &fs::read_to_string(zip_out.join("update-manifest.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(zip_manifest.artifacts.len(), 1);
        let zip_artifact = &zip_manifest.artifacts[0];
        assert_eq!(zip_artifact.format, BundleFormat::PortableZip);
        assert_eq!(zip_artifact.kind, "file");
        assert_eq!(zip_artifact.relative_path, "zip/My Notes_2.1.0_x86_64.zip");
        assert_eq!(zip_artifact.sha256, expected_zip_sha);
        assert_eq!(zip_artifact.size, expected_zip_size);
        assert_eq!(
            zip_artifact.blockmap_file.as_deref(),
            Some("zip/My Notes_2.1.0_x86_64.zip.blockmap")
        );
        assert_eq!(
            zip_artifact.blockmap_sha256.as_deref(),
            Some(expected_bm_sha.as_str())
        );

        let zip_platform = zip_manifest
            .platforms
            .get("x86_64-pc-windows-msvc")
            .expect("file artifact bundle must populate platforms[target]");
        assert_eq!(zip_platform.url, "zip/My%20Notes_2.1.0_x86_64.zip");
        assert_eq!(zip_platform.sha256, expected_zip_sha);
        assert_eq!(zip_platform.size, expected_zip_size);
        assert_eq!(
            zip_platform.blockmap_url.as_deref(),
            Some("zip/My%20Notes_2.1.0_x86_64.zip.blockmap")
        );
        assert_eq!(
            zip_platform.blockmap_sha256.as_deref(),
            Some(expected_bm_sha.as_str())
        );
        assert_eq!(zip_platform.signature, None);
    }

    #[test]
    fn inherits_workspace_package_version_description_and_homepage() {
        let tmp = TempDir::new().expect("temp dir");
        let ws_root = tmp.path().join("workspace");
        let app_dir = ws_root.join("apps/demo");
        fs::create_dir_all(&app_dir).unwrap();

        fs::write(
            ws_root.join("Cargo.toml"),
            r#"[workspace]
members = ["apps/demo"]

[workspace.package]
version = "3.7.1"
description = "Inherited workspace description"
homepage = "https://workspace.draki.dev"
"#,
        )
        .unwrap();

        fs::write(
            app_dir.join("Cargo.toml"),
            r#"[package]
name = "demo-ws-app"
version.workspace = true
description.workspace = true
homepage.workspace = true
edition = "2024"
"#,
        )
        .unwrap();

        fs::write(app_dir.join("draki.json"), r#"{"engine": "iced"}"#).unwrap();

        let resolved = resolve_bundle_execution(&BundleCliArgs {
            config: app_dir.join("draki.json"),
            target: Some("wasm".to_string()),
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("workspace-inherited Cargo.toml should resolve cleanly");

        assert_eq!(resolved.binary_name, "demo-ws-app");
        assert_eq!(resolved.bundle_config.version.as_deref(), Some("3.7.1"));
        assert_eq!(
            resolved.bundle_config.description.as_deref(),
            Some("Inherited workspace description")
        );
        assert_eq!(
            resolved.bundle_config.homepage.as_deref(),
            Some("https://workspace.draki.dev")
        );
    }

    #[test]
    fn rejects_desktop_only_draki_package_when_bundling_wasm() {
        let tmp = TempDir::new().expect("temp dir");
        let project = tmp.path().join("app");
        let pkg_dir = project.join("node_modules/@draki/plugin-screenshot");
        fs::create_dir_all(&pkg_dir).unwrap();

        fs::write(project.join("draki.json"), r#"{"engine": "iced"}"#).unwrap();
        fs::write(
            project.join("package.json"),
            r#"{"name": "app-ui", "dependencies": {"@draki/plugin-screenshot": "0.1.0"}}"#,
        )
        .unwrap();
        fs::write(
            pkg_dir.join("package.json"),
            r#"{
                "name": "@draki/plugin-screenshot",
                "draki": {
                    "targets": ["macos", "linux", "windows"],
                    "crates": { "draki-plugin-screenshot": "0.1" }
                }
            }"#,
        )
        .unwrap();

        let err = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("wasm".to_string()),
            bundles: Some(vec![BundleFormat::Wasm]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect_err("desktop-only package must block wasm bundle");

        assert!(matches!(
            err.downcast_ref::<crate::manifest::ManifestError>(),
            Some(crate::manifest::ManifestError::IncompatibleTarget {
                package,
                target: TargetPlatform::Wasm,
                ..
            }) if package == "@draki/plugin-screenshot"
        ));
    }
    #[test]
    fn bundle_build_step_injects_engine_cfg_flags_end_to_end() {
        let tmp = TempDir::new().expect("temp dir");
        let project = tmp.path().join("bundle-cfg-app");
        let target_dir = tmp.path().join("target");
        fs::create_dir_all(project.join("src")).unwrap();

        fs::write(
            project.join("Cargo.toml"),
            r#"[workspace]

[package]
name = "bundle-cfg-app"
version = "0.1.0"
edition = "2024"
"#,
        )
        .unwrap();
        fs::write(
            project.join("src/main.rs"),
            r#"#![deny(unexpected_cfgs)]

#[cfg(all(
    engine = "gpui",
    gpui,
    not(engine = "iced"),
    not(iced),
    bundle_user_flag,
))]
fn main() {
    println!("bundle-gpui-ok");
}
"#,
        )
        .unwrap();
        fs::write(project.join("draki.json"), r#"{"engine": "gpui"}"#).unwrap();

        let resolved = resolve_bundle_execution_with_target_dir(
            &BundleCliArgs {
                config: project.join("draki.json"),
                target: None,
                bundles: None,
                runner: CliBuildRunner::Cargo,
                out_dir: Some(tmp.path().join("dist")),
                binary: None,
                skip_codegen: true,
                debug: true,
                no_sign: true,
                updater: false,
                dry_run: false,
            },
            Some(target_dir.clone()),
        )
        .expect("resolve bundle execution");

        let build_spec = resolved
            .plan
            .build_command
            .as_ref()
            .expect("build command planned");
        let built_bin = execute_bundle_build_step(
            &resolved,
            build_spec,
            &AmbientRustflags {
                encoded: None,
                rustflags: Some(
                    "--cfg bundle_user_flag --check-cfg cfg(bundle_user_flag)".to_string(),
                ),
            },
            &[
                (
                    "CARGO_TARGET_DIR".to_string(),
                    target_dir.to_string_lossy().into_owned(),
                ),
                ("CARGO_INCREMENTAL".to_string(), "0".to_string()),
            ],
        )
        .expect("bundler compile with engine cfg flags should succeed");

        assert!(
            built_bin.is_file(),
            "expected compiled binary at {}",
            built_bin.display()
        );
        let run_out = std::process::Command::new(&built_bin)
            .output()
            .expect("execute compiled bundle binary");
        assert!(
            run_out.status.success(),
            "compiled binary failed: {}",
            String::from_utf8_lossy(&run_out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&run_out.stdout).trim(),
            "bundle-gpui-ok"
        );
    }

    #[test]
    fn rejects_release_bundle_when_devtools_enabled_in_draki_json() {
        let tmp = TempDir::new().expect("temp dir");
        for engine in ["iced", "gpui"] {
            let project = tmp.path().join(format!("release-devtools-{engine}"));
            fs::create_dir_all(&project).unwrap();
            fs::write(
                project.join("draki.json"),
                format!(r#"{{"engine": "{engine}", "devtools": true}}"#),
            )
            .unwrap();

            let err = resolve_bundle_execution(&BundleCliArgs {
                config: project.join("draki.json"),
                target: Some("aarch64-apple-darwin".to_string()),
                bundles: Some(vec![BundleFormat::App]),
                runner: CliBuildRunner::Auto,
                out_dir: None,
                binary: None,
                skip_codegen: false,
                debug: false,
                no_sign: true,
                updater: false,
                dry_run: true,
            })
            .expect_err("release bundle with devtools: true must fail fast");

            let msg = err.to_string();
            assert!(
                msg.contains("release bundle")
                    && msg.contains("\"devtools\": true")
                    && msg.contains("--debug"),
                "unexpected error message for {engine}: {msg}"
            );
        }
    }

    #[test]
    fn forwards_iced_devtools_feature_only_for_debug_iced_bundles_with_devtools_enabled() {
        let tmp = TempDir::new().expect("temp dir");

        // 1. Iced + --debug + devtools: true => adds `--features draki-iced-core/devtools` and omits `--release`.
        let iced_dev = tmp.path().join("iced-devtools");
        fs::create_dir_all(&iced_dev).unwrap();
        fs::write(
            iced_dev.join("Cargo.toml"),
            "[package]\nname = \"iced-demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            iced_dev.join("draki.json"),
            r#"{"engine": "iced", "devtools": true}"#,
        )
        .unwrap();

        let iced_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: iced_dev.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: true,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("debug iced bundle with devtools: true should resolve");

        let iced_cmd = iced_resolved
            .plan
            .build_command
            .expect("build command planned");
        assert!(!iced_cmd.args.iter().any(|a| a == "--release"));
        assert!(
            iced_cmd
                .args
                .windows(2)
                .any(|w| w == ["--features", "draki-iced-core/devtools"]),
            "expected `--features draki-iced-core/devtools` in {:?}",
            iced_cmd.args
        );

        // 2. GPUI + --debug + devtools: true => succeeds without `draki-iced-core/devtools`.
        let gpui_dev = tmp.path().join("gpui-devtools");
        fs::create_dir_all(&gpui_dev).unwrap();
        fs::write(
            gpui_dev.join("draki.json"),
            r#"{"engine": "gpui", "devtools": true}"#,
        )
        .unwrap();

        let gpui_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: gpui_dev.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: true,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("debug gpui bundle with devtools: true should resolve");

        let gpui_cmd = gpui_resolved
            .plan
            .build_command
            .expect("build command planned");
        assert!(!gpui_cmd.args.iter().any(|a| a == "--release"));
        assert!(
            !gpui_cmd.args.iter().any(|a| a == "--features"),
            "gpui debug bundle must not pass iced devtools feature: {:?}",
            gpui_cmd.args
        );

        // 3. Iced + --debug + devtools: false => does NOT pass `draki-iced-core/devtools`.
        let iced_plain = tmp.path().join("iced-no-devtools");
        fs::create_dir_all(&iced_plain).unwrap();
        fs::write(
            iced_plain.join("draki.json"),
            r#"{"engine": "iced", "devtools": false}"#,
        )
        .unwrap();

        let plain_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: iced_plain.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: true,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("debug iced bundle without devtools should resolve");

        let plain_cmd = plain_resolved
            .plan
            .build_command
            .expect("build command planned");
        assert!(
            !plain_cmd.args.iter().any(|a| a == "--features"),
            "iced debug bundle without devtools must not add devtools feature: {:?}",
            plain_cmd.args
        );
    }

    #[test]
    fn rejects_wasm_bundle_with_devtools_enabled_even_in_debug_mode() {
        let tmp = TempDir::new().expect("temp dir");
        for engine in ["iced", "gpui"] {
            let project = tmp.path().join(format!("wasm-devtools-{engine}"));
            fs::create_dir_all(&project).unwrap();
            fs::write(
                project.join("draki.json"),
                format!(r#"{{"engine": "{engine}", "devtools": true}}"#),
            )
            .unwrap();

            let err = resolve_bundle_execution(&BundleCliArgs {
                config: project.join("draki.json"),
                target: Some("wasm".to_string()),
                bundles: Some(vec![BundleFormat::Wasm]),
                runner: CliBuildRunner::Auto,
                out_dir: None,
                binary: None,
                skip_codegen: false,
                debug: true,
                no_sign: true,
                updater: false,
                dry_run: true,
            })
            .expect_err("debug WASM bundle with devtools: true must fail fast");

            let msg = err.to_string();
            assert!(
                msg.contains("WebAssembly") && msg.contains("\"devtools\": true"),
                "unexpected wasm devtools error for {engine}: {msg}"
            );
        }
    }

    #[test]
    fn append_cargo_feature_merges_existing_feature_flags_and_respects_passthrough_separator() {
        let mut plain = vec!["build".to_string(), "--bin".to_string(), "app".to_string()];
        append_cargo_feature(&mut plain, "draki-iced-core/devtools");
        assert_eq!(
            plain,
            vec![
                "build",
                "--bin",
                "app",
                "--features",
                "draki-iced-core/devtools"
            ]
        );

        // Merges into existing `--features` and stays idempotent.
        let mut with_long = vec![
            "build".to_string(),
            "--features".to_string(),
            "alpha".to_string(),
        ];
        append_cargo_feature(&mut with_long, "draki-iced-core/devtools");
        assert_eq!(
            with_long,
            vec!["build", "--features", "alpha,draki-iced-core/devtools"]
        );
        append_cargo_feature(&mut with_long, "draki-iced-core/devtools");
        assert_eq!(
            with_long,
            vec!["build", "--features", "alpha,draki-iced-core/devtools"]
        );

        // Merges into `-F` and `--features=`.
        let mut with_short = vec!["build".to_string(), "-F".to_string(), "beta".to_string()];
        append_cargo_feature(&mut with_short, "draki-iced-core/devtools");
        assert_eq!(
            with_short,
            vec!["build", "-F", "beta,draki-iced-core/devtools"]
        );

        let mut with_eq = vec!["build".to_string(), "--features=gamma".to_string()];
        append_cargo_feature(&mut with_eq, "draki-iced-core/devtools");
        assert_eq!(
            with_eq,
            vec!["build", "--features=gamma,draki-iced-core/devtools"]
        );

        // Inserts before `--` and ignores `--features` appearing after `--`.
        let mut with_sep = vec![
            "build".to_string(),
            "--".to_string(),
            "--features".to_string(),
            "passthrough".to_string(),
        ];
        append_cargo_feature(&mut with_sep, "draki-iced-core/devtools");
        assert_eq!(
            with_sep,
            vec![
                "build",
                "--features",
                "draki-iced-core/devtools",
                "--",
                "--features",
                "passthrough",
            ]
        );
    }
}
