//! CLI orchestration for `draki targets` and `draki bundle`.

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use draki_bundler::{
    BuildCommandSpec, BuildRunner, BundleConfig, BundleOptions, BundlePlan, BundlePlanRequest,
    bundle_project_with_codemap, execute_build_step_with_env, host_target_triple, plan_bundle,
};
use draki_runtime::{BundleFormat, PluginBundleMetadata, TargetPlatform};
use serde::Serialize;

use crate::config::{DrakiConfig, Engine};
use crate::dev::{resolve_codemap_file_name, resolve_codemap_path};
use crate::manifest::discover_project_draki_packages;
use crate::runner::{
    AmbientRustflags, build_engine_cfg_env, resolve_abs_path, run_codegen_for_config_with_target,
    strip_windows_verbatim_prefix,
};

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
#[derive(Debug, Clone, Default)]
pub struct BundleCliArgs {
    pub config: PathBuf,
    pub engine: Option<Engine>,
    pub target: Option<String>,
    pub bundles: Option<Vec<BundleFormat>>,
    pub runner: CliBuildRunner,
    pub out_dir: Option<PathBuf>,
    pub binary: Option<PathBuf>,
    pub skip_codegen: bool,
    pub debug: bool,
    pub profile: Option<String>,
    pub devtools: bool,
    pub codemap: Option<PathBuf>,
    pub no_sign: bool,
    pub updater: bool,
    pub dry_run: bool,
}

/// Fully resolved plan + merged metadata ready for execution or dry-run reporting.
#[derive(Debug, Clone)]
pub struct ResolvedBundleExecution {
    pub project_dir: PathBuf,
    pub abs_config: PathBuf,
    pub raw_config: DrakiConfig,
    pub config: DrakiConfig,
    pub effective_devtools: bool,
    pub strip_abs_paths: bool,
    pub explicit_codemap: Option<PathBuf>,
    pub package_name: Option<String>,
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

fn is_debug_bundle_profile(args: &BundleCliArgs) -> bool {
    args.debug || matches!(args.profile.as_deref().map(str::trim), Some("dev" | "test"))
}

fn resolve_bundle_execution_with_target_dir(
    args: &BundleCliArgs,
    target_dir_override: Option<PathBuf>,
) -> Result<ResolvedBundleExecution> {
    let abs_config = resolve_abs_path(&args.config)?;
    let raw_config = DrakiConfig::load(&abs_config)?;
    let config = raw_config.resolve_for_engine(args.engine)?;
    let effective_devtools = args.devtools || config.devtools;
    let is_debug = is_debug_bundle_profile(args);
    let strip_abs_paths = config.devtools_strip_abs_paths(!is_debug);
    let project_dir = abs_config
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let explicit_codemap = match &args.codemap {
        Some(path) => Some(resolve_explicit_codemap_path(&project_dir, path)?),
        None => None,
    };

    let cargo_meta = read_cargo_package_meta(&project_dir.join("Cargo.toml"))?;
    let package_name = cargo_meta.package_name.clone();
    let explicit_binary = match &args.binary {
        Some(path) => Some(resolve_abs_path(path)?),
        None => None,
    };

    let wasm_target = args.target.as_deref().is_some_and(|target| {
        let lower = target.trim().to_ascii_lowercase();
        lower == "wasm" || lower.starts_with("wasm32")
    });
    let binary_name = if wasm_target {
        cargo_meta
            .lib_name
            .clone()
            .or_else(|| cargo_meta.package_name.clone())
            .or_else(|| cargo_meta.bin_name.clone())
    } else {
        cargo_meta
            .bin_name
            .clone()
            .or_else(|| cargo_meta.package_name.clone())
    }
    .or_else(|| {
        explicit_binary
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .map(ToString::to_string)
    })
    .unwrap_or_else(|| "draki-app".to_string());

    let mut bundle_config = config.bundle.clone().unwrap_or_default();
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
        project_dir: Some(project_dir.clone()),
        release: !is_debug,
        profile: args.profile.clone(),
        emit_updater_manifest: args.updater || bundle_config.updater.is_enabled(),
    })?;

    if effective_devtools && plan.target_platform == TargetPlatform::Wasm {
        bail!(
            "cannot build a WebAssembly bundle with `--devtools` or `\"devtools\": true` in {}; \
             DevTools is desktop-only — omit `--devtools` and set `\"devtools\": false` to bundle for WASM",
            abs_config.display()
        );
    }

    if effective_devtools && let Some(build_cmd) = plan.build_command.as_mut() {
        let devtools_feature = match config.engine {
            Engine::Iced => "draki-iced-core/devtools",
            Engine::Gpui => "draki-gpui-core/devtools",
        };
        append_cargo_feature(&mut build_cmd.args, devtools_feature);
    }

    auto_include_externalized_assets(
        &project_dir,
        &config.out_dir,
        plan.target_platform,
        &mut bundle_config,
    );

    let mut plugin_metadata = config.resolve_plugin_bundle_metadata(&binary_name);
    merge_installed_package_metadata(
        &project_dir,
        config.engine,
        raw_config.is_multi_engine(),
        plan.target_platform,
        &mut plugin_metadata,
    )?;

    Ok(ResolvedBundleExecution {
        project_dir,
        abs_config,
        raw_config,
        config,
        effective_devtools,
        strip_abs_paths,
        explicit_codemap,
        package_name,
        binary_name,
        bundle_config,
        plugin_metadata,
        plan,
    })
}

fn resolve_explicit_codemap_path(project_dir: &Path, raw: &Path) -> Result<PathBuf> {
    let raw_str = raw.to_string_lossy();
    if raw.as_os_str().is_empty() || raw_str.trim().is_empty() || raw_str.contains('\0') {
        bail!("`--codemap` path must not be empty");
    }
    if raw
        .components()
        .any(|comp| matches!(comp, Component::ParentDir))
        || raw_str.split(['/', '\\']).any(|seg| seg == "..")
    {
        bail!(
            "refusing `--codemap` path `{}` containing `..` traversal",
            raw.display()
        );
    }

    let candidate = if raw.is_absolute() {
        strip_windows_verbatim_prefix(raw.to_path_buf())
    } else {
        let cwd = std::env::current_dir().context("failed to read current working directory")?;
        let cwd_cand = strip_windows_verbatim_prefix(cwd.join(raw));
        if fs::symlink_metadata(&cwd_cand).is_ok() {
            cwd_cand
        } else {
            let proj_cand = strip_windows_verbatim_prefix(project_dir.join(raw));
            if fs::symlink_metadata(&proj_cand).is_ok() {
                proj_cand
            } else {
                cwd_cand
            }
        }
    };

    let meta = match fs::symlink_metadata(&candidate) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            bail!("sidecar CodeMap file not found at {}", candidate.display());
        }
        Err(err) => {
            bail!(
                "failed to inspect sidecar CodeMap at {}: {err}",
                candidate.display()
            );
        }
    };
    if meta.file_type().is_symlink() {
        bail!(
            "refusing symlinked sidecar CodeMap at {}",
            candidate.display()
        );
    }
    if !meta.is_file() {
        bail!(
            "sidecar CodeMap at {} must be a regular file",
            candidate.display()
        );
    }
    Ok(candidate)
}

/// Auto-discovers a generated sidecar CodeMap inside `<project_dir>/.draki/<engine>/`,
/// checking `<binary_name>.draki-codemap.json`, `<package_name>.draki-codemap.json`,
/// the slug-sanitized default filename, or a single `*.draki-codemap.json` file.
pub fn discover_sidecar_codemap(
    project_dir: &Path,
    engine: Engine,
    binary_name: &str,
    package_name: Option<&str>,
) -> Result<Option<PathBuf>> {
    let engine_dir = project_dir.join(".draki").join(engine.as_str());
    if !engine_dir.is_dir() {
        return Ok(None);
    }

    let mut preferred_names = vec![format!("{binary_name}.draki-codemap.json")];
    if let Some(pkg) = package_name.filter(|s| !s.is_empty()) {
        let pkg_file = format!("{pkg}.draki-codemap.json");
        if !preferred_names.contains(&pkg_file) {
            preferred_names.push(pkg_file);
        }
    }
    let slug_file = resolve_codemap_file_name(project_dir);
    if !preferred_names.contains(&slug_file) {
        preferred_names.push(slug_file);
    }

    for name in &preferred_names {
        let cand = engine_dir.join(name);
        if fs::symlink_metadata(&cand).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
            return Ok(Some(cand));
        }
    }

    let mut discovered: Vec<PathBuf> = fs::read_dir(&engine_dir)
        .with_context(|| format!("failed to read {}", engine_dir.display()))?
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            let file_name = entry.file_name();
            let text = file_name.to_str()?;
            if !text.to_ascii_lowercase().ends_with(".draki-codemap.json") {
                return None;
            }
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).ok()?;
            (meta.is_file() && !meta.file_type().is_symlink()).then_some(path)
        })
        .collect();
    discovered.sort();

    match discovered.len() {
        0 => Ok(None),
        1 => Ok(discovered.into_iter().next()),
        _ => {
            let names: Vec<String> = discovered
                .iter()
                .filter_map(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(ToOwned::to_owned)
                })
                .collect();
            bail!(
                "multiple sidecar CodeMaps found in {} ({}); pass `--codemap <PATH>` to select one",
                engine_dir.display(),
                names.join(", ")
            );
        }
    }
}

fn resolve_bundle_codemap_path(resolved: &ResolvedBundleExecution) -> Result<Option<PathBuf>> {
    if let Some(ref explicit) = resolved.explicit_codemap {
        return Ok(Some(explicit.clone()));
    }
    if !resolved.effective_devtools || !resolved.config.devtools_codemap_enabled() {
        return Ok(None);
    }
    discover_sidecar_codemap(
        &resolved.project_dir,
        resolved.config.engine,
        &resolved.binary_name,
        resolved.package_name.as_deref(),
    )
}

fn planned_dry_run_codemap_path(resolved: &ResolvedBundleExecution) -> Option<PathBuf> {
    if let Some(ref explicit) = resolved.explicit_codemap {
        return Some(explicit.clone());
    }
    if !resolved.effective_devtools || !resolved.config.devtools_codemap_enabled() {
        return None;
    }
    discover_sidecar_codemap(
        &resolved.project_dir,
        resolved.config.engine,
        &resolved.binary_name,
        resolved.package_name.as_deref(),
    )
    .ok()
    .flatten()
    .or_else(|| {
        Some(resolve_codemap_path(
            &resolved.project_dir,
            resolved.config.engine,
        ))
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
    cmd_bundle_with_tool_paths(args, None)
}

fn auto_include_externalized_assets(
    project_dir: &Path,
    out_dir_cfg: &str,
    target_platform: TargetPlatform,
    bundle_config: &mut BundleConfig,
) {
    if !target_platform.is_desktop() {
        return;
    }
    let trimmed = out_dir_cfg.trim();
    let base_out = if trimmed.is_empty() {
        Path::new("src/generated")
    } else {
        Path::new(trimmed)
    };
    let rel = base_out.join("draki-assets");
    let abs = if rel.is_absolute() {
        rel.clone()
    } else {
        project_dir.join(&rel)
    };
    if !abs.is_dir() {
        return;
    }
    let target_canon = fs::canonicalize(&abs).unwrap_or_else(|_| abs.clone());
    let already_listed = bundle_config.resources.iter().any(|existing| {
        let cand = if existing.is_absolute() {
            existing.clone()
        } else {
            project_dir.join(existing)
        };
        let cand_canon = fs::canonicalize(&cand).unwrap_or(cand);
        cand_canon == target_canon
    });
    if !already_listed {
        let entry = abs
            .strip_prefix(project_dir)
            .map(Path::to_path_buf)
            .unwrap_or(rel);
        bundle_config.resources.push(entry);
    }
}

fn cmd_bundle_with_tool_paths(
    args: &BundleCliArgs,
    tool_search_paths: Option<Vec<PathBuf>>,
) -> Result<()> {
    let mut resolved = resolve_bundle_execution(args)?;

    if args.dry_run {
        print_dry_run_plan(&resolved, args);
        return Ok(());
    }

    let mut binary_path = resolved.plan.binary_path.clone();
    let is_debug = is_debug_bundle_profile(args);
    if let Some(build_spec) = &resolved.plan.build_command {
        if !args.skip_codegen {
            crate::doctor::validate_app_routes(&resolved.project_dir, &resolved.config)?;
            run_codegen_for_config_with_target(
                &resolved.project_dir,
                &resolved.abs_config,
                Some(&resolved.raw_config),
                Some(&resolved.config),
                Some(resolved.plan.target_platform),
                resolved.effective_devtools,
                !is_debug,
            )?;
            auto_include_externalized_assets(
                &resolved.project_dir,
                &resolved.config.out_dir,
                resolved.plan.target_platform,
                &mut resolved.bundle_config,
            );
        }
        println!("Running: {}", build_spec.display_command());
        let ambient = AmbientRustflags::from_env();
        binary_path = execute_bundle_build_step(&resolved, build_spec, &ambient, &[])
            .map_err(enrich_bundle_toolchain_error)?;
    }

    let codemap_path = resolve_bundle_codemap_path(&resolved)?;
    let signing_private_key = std::env::var("DRAKI_SIGNING_PRIVATE_KEY")
        .ok()
        .map(|val| val.trim().to_string())
        .filter(|val| !val.is_empty());
    let flat_asset_urls = std::env::var("DRAKI_UPDATER_FLAT_URLS")
        .ok()
        .map(|val| matches!(val.trim(), "1" | "true" | "TRUE" | "yes" | "YES"));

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
        signing_private_key,
        flat_asset_urls,
        tool_search_paths,
    };

    let output =
        bundle_project_with_codemap(&options, codemap_path.as_deref(), resolved.strip_abs_paths)
            .map_err(|err| enrich_bundle_toolchain_error(anyhow::Error::new(err)))?;
    for artifact in &output.artifacts {
        println!("[{}] {}", artifact.format, artifact.path.display());
        for note in &artifact.notes {
            println!("  note: {note}");
        }
    }
    if let Some(symbol) = &output.symbol_artifact {
        println!("[symbols] {}", symbol.path.display());
        if symbol.stripped_abs_paths > 0 {
            println!(
                "  note: stripped {} absFile source path(s)",
                symbol.stripped_abs_paths
            );
        }
        println!("[symbols-sha256] {}", symbol.sha256_path.display());
    }
    if let Some(manifest_path) = &output.updater_manifest {
        println!("[updater] {}", manifest_path.display());
    }

    Ok(())
}

fn enrich_bundle_toolchain_error(err: anyhow::Error) -> anyhow::Error {
    let text = format!("{err:#}");
    if text.contains("wasm-bindgen") && !text.contains("wasm-bindgen-cli") {
        err.context(
            "missing or failed `wasm-bindgen` toolchain — install via `cargo install -f wasm-bindgen-cli` and `rustup target add wasm32-unknown-unknown` (or run `draki doctor --target wasm`)",
        )
    } else if text.contains("wasm32-unknown-unknown")
        && text.contains("can't find crate for `core`")
    {
        err.context(
            "missing Rust `wasm32-unknown-unknown` target — install it via `rustup target add wasm32-unknown-unknown`",
        )
    } else {
        err
    }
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

/// Formats the `draki bundle --dry-run` execution plan.
pub fn format_dry_run_plan(resolved: &ResolvedBundleExecution, args: &BundleCliArgs) -> String {
    let mut out = String::new();
    let formats: Vec<&str> = resolved.plan.formats.iter().map(|f| f.as_str()).collect();
    out.push_str(&format!(
        "[dry-run] engine={} target={} ({}) bundles=[{}]\n",
        resolved.plan.engine,
        resolved.plan.target_triple,
        resolved.plan.target_platform,
        formats.join(", ")
    ));
    if let Some(build_spec) = &resolved.plan.build_command {
        if !args.skip_codegen {
            let devtools_flag = if resolved.effective_devtools {
                " --devtools"
            } else {
                ""
            };
            let engine_note = if resolved.raw_config.targets.is_empty()
                && resolved.raw_config == resolved.config
            {
                String::new()
            } else {
                format!(
                    " --engine {} (outDir={})",
                    resolved.config.engine, resolved.config.out_dir
                )
            };
            out.push_str(&format!(
                "[dry-run] codegen: draki-core build --config {}{engine_note}{devtools_flag}\n",
                resolved.abs_config.display()
            ));
        }
        out.push_str(&format!(
            "[dry-run] cfg: engine=\"{}\", {}\n",
            resolved.config.engine, resolved.config.engine
        ));
        out.push_str(&format!(
            "[dry-run] compile: {}\n",
            build_spec.display_command()
        ));
    } else {
        out.push_str(&format!(
            "[dry-run] binary: {} (compile skipped)\n",
            resolved.plan.binary_path.display()
        ));
    }
    out.push_str(&format!(
        "[dry-run] out-dir: {}\n",
        resolved.plan.out_dir.display()
    ));
    if let Some(codemap_source) = planned_dry_run_codemap_path(resolved) {
        out.push_str(&format!(
            "[dry-run] symbols: {} -> {}/ (stripAbsPaths={})\n",
            codemap_source.display(),
            resolved.plan.out_dir.join("symbols").display(),
            resolved.strip_abs_paths
        ));
    }
    if resolved.plan.emit_updater_manifest {
        out.push_str(&format!(
            "[dry-run] updater: {}\n",
            resolved.plan.out_dir.join("update-manifest.json").display()
        ));
    }
    out
}

fn print_dry_run_plan(resolved: &ResolvedBundleExecution, args: &BundleCliArgs) {
    print!("{}", format_dry_run_plan(resolved, args));
}

#[derive(Debug, Default)]
struct CargoPackageMeta {
    package_name: Option<String>,
    bin_name: Option<String>,
    lib_name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    homepage: Option<String>,
}

fn read_cargo_package_meta(cargo_toml_path: &Path) -> Result<CargoPackageMeta> {
    if !cargo_toml_path.is_file() {
        return Ok(CargoPackageMeta::default());
    }
    let raw = fs::read_to_string(cargo_toml_path).with_context(|| {
        format!(
            "failed to read Cargo manifest {}",
            cargo_toml_path.display()
        )
    })?;
    let doc: toml::Value = toml::from_str(&raw).with_context(|| {
        format!(
            "failed to parse Cargo manifest {}",
            cargo_toml_path.display()
        )
    })?;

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

    let package_name = pkg
        .and_then(|t| t.get("name"))
        .and_then(toml::Value::as_str)
        .map(ToString::to_string);
    let lib_table = doc.get("lib").and_then(toml::Value::as_table);
    let has_lib = lib_table.is_some()
        || cargo_toml_path
            .parent()
            .is_some_and(|dir| dir.join("src/lib.rs").is_file());
    let lib_name = if has_lib {
        lib_table
            .and_then(|table| table.get("name"))
            .and_then(toml::Value::as_str)
            .map(ToString::to_string)
            .or_else(|| package_name.clone())
    } else {
        None
    };

    Ok(CargoPackageMeta {
        package_name,
        bin_name: first_bin,
        lib_name,
        version: resolve_pkg_string_field(
            pkg,
            "version",
            &mut workspace_pkg_cache,
            cargo_toml_path,
        ),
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
    })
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
            return ws.get("package").and_then(toml::Value::as_table).cloned();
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
    active_engine: Engine,
    is_multi_engine: bool,
    target_platform: TargetPlatform,
    out_meta: &mut PluginBundleMetadata,
) -> Result<()> {
    if !project_dir.join("package.json").is_file() {
        return Ok(());
    }
    let discovered = discover_project_draki_packages(project_dir)?;
    for entry in discovered.entries {
        if is_multi_engine
            && entry
                .manifest
                .check_engine_compatibility(&entry.package_name, active_engine)
                .is_err()
        {
            continue;
        }
        entry
            .manifest
            .check_target_compatibility(&entry.package_name, target_platform)?;
        if let Some(bundle_meta) = entry.manifest.bundle_metadata {
            out_meta.merge_from(bundle_meta);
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
    fn targets_output_renders_all_engines_in_text_and_json() {
        let all_text = format_targets_output(None, false).expect("render all targets table");
        let iced_text =
            format_targets_output(Some(Engine::Iced), false).expect("render iced targets table");
        let gpui_text =
            format_targets_output(Some(Engine::Gpui), false).expect("render gpui targets table");
        assert_eq!(all_text, format!("{iced_text}\n{gpui_text}"));

        assert!(iced_text.contains("Engine: iced"));
        assert!(iced_text.contains("wasm-bundle=true"));
        assert!(iced_text.contains("wasm32-unknown-unknown"));
        assert!(iced_text.contains("- wasm"));
        assert!(iced_text.contains("dmg"));
        assert!(iced_text.contains("deb"));

        assert!(gpui_text.contains("Engine: gpui"));
        assert!(gpui_text.contains("wasm-bundle=true"));
        assert!(gpui_text.contains("wasm32-unknown-unknown"));
        assert!(gpui_text.contains("- wasm"));
        assert!(gpui_text.contains("dmg"));
        assert!(gpui_text.contains("deb"));

        let all_json_str = format_targets_output(None, true).expect("render all json");
        let all_parsed: serde_json::Value = serde_json::from_str(&all_json_str).unwrap();
        let all_arr = all_parsed.as_array().expect("all json array");
        assert_eq!(all_arr.len(), 2);
        assert_eq!(all_arr[0]["engine"], "iced");
        assert_eq!(all_arr[0]["supportsWasmBundle"], true);
        assert_eq!(all_arr[1]["engine"], "gpui");
        assert_eq!(all_arr[1]["supportsWasmBundle"], true);

        let gpui_json_str = format_targets_output(Some(Engine::Gpui), true).expect("render json");
        let gpui_parsed: serde_json::Value = serde_json::from_str(&gpui_json_str).unwrap();
        let gpui_arr = gpui_parsed.as_array().expect("json array");
        assert_eq!(gpui_arr.len(), 1);
        assert_eq!(gpui_arr[0]["engine"], "gpui");
        assert_eq!(gpui_arr[0]["supportsWasmBundle"], true);
        let gpui_platforms: Vec<&str> = gpui_arr[0]["targets"]
            .as_array()
            .expect("gpui targets array")
            .iter()
            .filter_map(|t| t["platform"].as_str())
            .collect();
        assert_eq!(gpui_platforms, vec!["macos", "linux", "windows", "wasm"]);

        let iced_json_str = format_targets_output(Some(Engine::Iced), true).expect("render json");
        let iced_parsed: serde_json::Value = serde_json::from_str(&iced_json_str).unwrap();
        let iced_arr = iced_parsed.as_array().expect("json array");
        assert_eq!(iced_arr.len(), 1);
        assert_eq!(iced_arr[0]["engine"], "iced");
        assert_eq!(iced_arr[0]["supportsWasmBundle"], true);
        let iced_platforms: Vec<&str> = iced_arr[0]["targets"]
            .as_array()
            .expect("iced targets array")
            .iter()
            .filter_map(|t| t["platform"].as_str())
            .collect();
        assert_eq!(iced_platforms, vec!["macos", "linux", "windows", "wasm"]);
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
            engine: None,
            target: Some("wasm".to_string()),
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: Some(out_dir.clone()),
            binary: None,
            skip_codegen: true,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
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
            engine: None,
            target: Some("x86_64-unknown-linux-gnu".to_string()),
            bundles: Some(vec![BundleFormat::Dmg]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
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
            engine: None,
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: Some(out_dir.clone()),
            binary: Some(fake_bin),
            skip_codegen: true,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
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
            engine: None,
            target: Some("x86_64-pc-windows-msvc".to_string()),
            bundles: Some(vec![BundleFormat::PortableZip]),
            runner: CliBuildRunner::Auto,
            out_dir: Some(zip_out.clone()),
            binary: Some(project.join("my-notes-bin")),
            skip_codegen: true,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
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
            engine: None,
            target: Some("wasm".to_string()),
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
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
            engine: None,
            target: Some("wasm".to_string()),
            bundles: Some(vec![BundleFormat::Wasm]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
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
                engine: None,
                target: None,
                bundles: None,
                runner: CliBuildRunner::Cargo,
                out_dir: Some(tmp.path().join("dist")),
                binary: None,
                skip_codegen: true,
                debug: true,
                profile: None,
                devtools: false,
                codemap: None,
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
    fn allows_release_bundle_when_devtools_enabled_in_draki_json() {
        let tmp = TempDir::new().expect("temp dir");
        for (engine, expected_feature) in [
            ("iced", "draki-iced-core/devtools"),
            ("gpui", "draki-gpui-core/devtools"),
        ] {
            let project = tmp.path().join(format!("release-devtools-{engine}"));
            fs::create_dir_all(&project).unwrap();
            fs::write(
                project.join("draki.json"),
                format!(r#"{{"engine": "{engine}", "devtools": true}}"#),
            )
            .unwrap();

            let resolved = resolve_bundle_execution(&BundleCliArgs {
                config: project.join("draki.json"),
                engine: None,
                target: Some("aarch64-apple-darwin".to_string()),
                bundles: Some(vec![BundleFormat::App]),
                runner: CliBuildRunner::Auto,
                out_dir: None,
                binary: None,
                skip_codegen: false,
                debug: false,
                profile: None,
                devtools: false,
                codemap: None,
                no_sign: true,
                updater: false,
                dry_run: true,
            })
            .expect("release desktop bundle with devtools: true should resolve cleanly");

            let cmd = resolved
                .plan
                .build_command
                .expect("release build command planned");
            assert!(cmd.args.iter().any(|a| a == "--release"));
            assert!(
                cmd.args
                    .windows(2)
                    .any(|w| w == ["--features", expected_feature]),
                "expected `--features {expected_feature}` in {:?}",
                cmd.args
            );
        }
    }

    #[test]
    fn validates_targets_and_merges_bundle_metadata_for_transitive_draki_packages() {
        let tmp = TempDir::new().expect("temp dir");
        let project = tmp.path().join("app");
        let suite_dir = project.join("node_modules/@acme/draki-suite");
        let camera_dir = suite_dir.join("node_modules/@draki/plugin-camera");
        fs::create_dir_all(&camera_dir).unwrap();

        fs::write(
            project.join("draki.json"),
            r#"{
                "engine": "iced",
                "plugins": ["screenshot", "deep-link:acmecam"],
                "bundle": { "productName": "Acme Studio" }
            }"#,
        )
        .unwrap();
        fs::write(
            project.join("package.json"),
            r#"{"name": "app-ui", "dependencies": {"@acme/draki-suite": "0.1.0"}}"#,
        )
        .unwrap();
        fs::write(
            suite_dir.join("package.json"),
            r#"{
                "name": "@acme/draki-suite",
                "dependencies": {
                    "@draki/plugin-camera": "0.1.0",
                    "lodash": "4.17.21"
                },
                "draki": {
                    "bundleMetadata": {
                        "macosInfoPlist": [["NSLocationWhenInUseUsageDescription", "Suite location"]]
                    }
                }
            }"#,
        )
        .unwrap();
        fs::write(
            camera_dir.join("package.json"),
            r#"{
                "name": "@draki/plugin-camera",
                "draki": {
                    "targets": ["macos", "linux", "windows"],
                    "bundleMetadata": {
                        "macosInfoPlist": [["NSCameraUsageDescription", "Capture photos"]],
                        "macosUrlSchemes": ["acmecam"],
                        "linuxMimeTypes": ["x-scheme-handler/acmecam"],
                        "windowsUrlSchemes": ["acmecam"]
                    }
                }
            }"#,
        )
        .unwrap();

        // Desktop bundle merges and deduplicates metadata across draki.json plugins, direct, and transitive Draki packages.
        let macos_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            engine: None,
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("desktop bundle with transitive plugin should resolve");

        assert_eq!(macos_resolved.plugin_metadata.macos_info_plist.len(), 3);
        assert!(
            macos_resolved
                .plugin_metadata
                .macos_info_plist
                .iter()
                .any(|(k, v)| k == "NSScreenCaptureUsageDescription" && v.contains("Acme Studio"))
        );
        assert!(
            macos_resolved
                .plugin_metadata
                .macos_info_plist
                .iter()
                .any(|(k, v)| k == "NSLocationWhenInUseUsageDescription" && v == "Suite location")
        );
        assert!(
            macos_resolved
                .plugin_metadata
                .macos_info_plist
                .iter()
                .any(|(k, v)| k == "NSCameraUsageDescription" && v == "Capture photos")
        );
        assert_eq!(
            macos_resolved.plugin_metadata.macos_url_schemes,
            vec!["acmecam"]
        );
        assert_eq!(
            macos_resolved.plugin_metadata.linux_mime_types,
            vec!["x-scheme-handler/acmecam"]
        );
        assert_eq!(
            macos_resolved.plugin_metadata.windows_url_schemes,
            vec!["acmecam"]
        );

        // WASM bundle rejects the transitive desktop-only Draki package upfront.
        let wasm_err = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            engine: None,
            target: Some("wasm".to_string()),
            bundles: Some(vec![BundleFormat::Wasm]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: true,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect_err("transitive desktop-only package must block wasm bundle");

        assert!(matches!(
            wasm_err.downcast_ref::<crate::manifest::ManifestError>(),
            Some(crate::manifest::ManifestError::IncompatibleTarget {
                package,
                target: TargetPlatform::Wasm,
                ..
            }) if package == "@draki/plugin-camera"
        ));
    }

    #[test]
    fn forwards_devtools_feature_only_for_debug_bundles_with_devtools_enabled() {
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
            engine: None,
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: true,
            profile: None,
            devtools: false,
            codemap: None,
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

        // 2. GPUI + --debug + devtools: true => adds `--features draki-gpui-core/devtools` and omits `--release`.
        let gpui_dev = tmp.path().join("gpui-devtools");
        fs::create_dir_all(&gpui_dev).unwrap();
        fs::write(
            gpui_dev.join("draki.json"),
            r#"{"engine": "gpui", "devtools": true}"#,
        )
        .unwrap();

        let gpui_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: gpui_dev.join("draki.json"),
            engine: None,
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: true,
            profile: None,
            devtools: false,
            codemap: None,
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
            gpui_cmd
                .args
                .windows(2)
                .any(|w| w == ["--features", "draki-gpui-core/devtools"]),
            "expected `--features draki-gpui-core/devtools` in {:?}",
            gpui_cmd.args
        );

        // 3. Iced & GPUI + devtools: false (both debug and release) => never adds `--features`.
        for engine in ["iced", "gpui"] {
            let plain_dir = tmp.path().join(format!("{engine}-no-devtools"));
            fs::create_dir_all(&plain_dir).unwrap();
            fs::write(
                plain_dir.join("draki.json"),
                format!(r#"{{"engine": "{engine}", "devtools": false}}"#),
            )
            .unwrap();

            for debug in [true, false] {
                let plain_resolved = resolve_bundle_execution(&BundleCliArgs {
                    config: plain_dir.join("draki.json"),
                    engine: None,
                    target: Some("aarch64-apple-darwin".to_string()),
                    bundles: Some(vec![BundleFormat::App]),
                    runner: CliBuildRunner::Auto,
                    out_dir: None,
                    binary: None,
                    skip_codegen: false,
                    debug,
                    profile: None,
                    devtools: false,
                    codemap: None,
                    no_sign: true,
                    updater: false,
                    dry_run: true,
                })
                .expect("bundle without devtools should resolve");

                let plain_cmd = plain_resolved
                    .plan
                    .build_command
                    .expect("build command planned");
                assert_eq!(
                    plain_cmd.args.iter().any(|a| a == "--release"),
                    !debug,
                    "{engine} (debug={debug}) release flag mismatch: {:?}",
                    plain_cmd.args
                );
                assert!(
                    !plain_cmd.args.iter().any(|a| a == "--features"),
                    "{engine} (debug={debug}) without devtools must not add devtools feature: {:?}",
                    plain_cmd.args
                );
            }
        }

        // 4. Explicit `--binary` + --debug + devtools: true => skips compile (`build_command` is None).
        let explicit_bin = gpui_dev.join("prebuilt-gpui");
        fs::write(&explicit_bin, b"#!/bin/sh\n").unwrap();
        let prebuilt_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: gpui_dev.join("draki.json"),
            engine: None,
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: Some(explicit_bin),
            skip_codegen: false,
            debug: true,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("explicit binary debug bundle with devtools: true should resolve");
        assert!(prebuilt_resolved.plan.build_command.is_none());
    }

    #[test]
    fn rejects_wasm_bundle_with_devtools_enabled_even_in_debug_mode() {
        let tmp = TempDir::new().expect("temp dir");

        // Iced supports WASM in general, so `devtools: true` fails with the WASM devtools guard.
        let iced_project = tmp.path().join("wasm-devtools-iced");
        fs::create_dir_all(&iced_project).unwrap();
        fs::write(
            iced_project.join("draki.json"),
            r#"{"engine": "iced", "devtools": true}"#,
        )
        .unwrap();

        let iced_err = resolve_bundle_execution(&BundleCliArgs {
            config: iced_project.join("draki.json"),
            engine: None,
            target: Some("wasm".to_string()),
            bundles: Some(vec![BundleFormat::Wasm]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: true,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect_err("debug Iced WASM bundle with devtools: true must fail fast");

        let iced_msg = iced_err.to_string();
        assert!(
            iced_msg.contains("WebAssembly") && iced_msg.contains("\"devtools\": true"),
            "unexpected wasm devtools error for iced: {iced_msg}"
        );

        // GPUI also supports WASM, so `devtools: true` fails with the WASM devtools guard.
        let gpui_project = tmp.path().join("wasm-devtools-gpui");
        fs::create_dir_all(&gpui_project).unwrap();
        fs::write(
            gpui_project.join("draki.json"),
            r#"{"engine": "gpui", "devtools": true}"#,
        )
        .unwrap();

        let gpui_err = resolve_bundle_execution(&BundleCliArgs {
            config: gpui_project.join("draki.json"),
            engine: None,
            target: Some("wasm".to_string()),
            bundles: Some(vec![BundleFormat::Wasm]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: true,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect_err("debug GPUI WASM bundle with devtools: true must fail fast");

        let gpui_msg = gpui_err.to_string();
        assert!(
            gpui_msg.contains("WebAssembly") && gpui_msg.contains("\"devtools\": true"),
            "unexpected wasm devtools error for gpui: {gpui_msg}"
        );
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

        // Merges into `-F`, `-F=`, `--features=`, and empty feature values; deduplicates space-delimited lists.
        let mut with_short = vec!["build".to_string(), "-F".to_string(), "beta".to_string()];
        append_cargo_feature(&mut with_short, "draki-iced-core/devtools");
        assert_eq!(
            with_short,
            vec!["build", "-F", "beta,draki-iced-core/devtools"]
        );

        let mut with_short_eq = vec!["build".to_string(), "-F=delta".to_string()];
        append_cargo_feature(&mut with_short_eq, "draki-iced-core/devtools");
        assert_eq!(
            with_short_eq,
            vec!["build", "-F=delta,draki-iced-core/devtools"]
        );

        let mut with_eq = vec!["build".to_string(), "--features=gamma".to_string()];
        append_cargo_feature(&mut with_eq, "draki-iced-core/devtools");
        assert_eq!(
            with_eq,
            vec!["build", "--features=gamma,draki-iced-core/devtools"]
        );

        let mut with_empty_eq = vec!["build".to_string(), "--features=".to_string()];
        append_cargo_feature(&mut with_empty_eq, "draki-iced-core/devtools");
        assert_eq!(
            with_empty_eq,
            vec!["build", "--features=draki-iced-core/devtools"]
        );

        let mut with_empty_separate =
            vec!["build".to_string(), "--features".to_string(), String::new()];
        append_cargo_feature(&mut with_empty_separate, "draki-iced-core/devtools");
        assert_eq!(
            with_empty_separate,
            vec!["build", "--features", "draki-iced-core/devtools"]
        );

        let mut with_space_dup = vec![
            "build".to_string(),
            "--features".to_string(),
            "alpha draki-iced-core/devtools".to_string(),
        ];
        append_cargo_feature(&mut with_space_dup, "draki-iced-core/devtools");
        assert_eq!(
            with_space_dup,
            vec!["build", "--features", "alpha draki-iced-core/devtools"]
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

    #[test]
    fn resolves_multi_engine_bundle_targets_with_isolated_plugins_devtools_and_packages() {
        let tmp = TempDir::new().expect("temp dir");
        let project = tmp.path().join("multi-app");
        let gpui_wasm_dir = project.join("node_modules/@draki/plugin-gpui-wasm");
        let iced_tray_dir = project.join("node_modules/@draki/plugin-iced-tray");
        fs::create_dir_all(&gpui_wasm_dir).unwrap();
        fs::create_dir_all(&iced_tray_dir).unwrap();

        fs::write(
            project.join("Cargo.toml"),
            "[package]\nname = \"multi-app\"\nversion = \"1.5.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            project.join("package.json"),
            r#"{
                "name": "multi-app",
                "dependencies": {
                    "@draki/plugin-iced-tray": "0.1.0",
                    "@draki/plugin-gpui-wasm": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        // Desktop-only iced package with bundleMetadata: must be skipped when bundling `gpui`,
        // and merged when bundling `iced`.
        fs::write(
            iced_tray_dir.join("package.json"),
            r#"{
                "name": "@draki/plugin-iced-tray",
                "draki": {
                    "engine": "iced",
                    "targets": ["macos", "linux", "windows"],
                    "bundleMetadata": {
                        "macosInfoPlist": [["NSIcedTrayMarker", "iced-only"]]
                    }
                }
            }"#,
        )
        .unwrap();
        // WASM-only gpui package with bundleMetadata: must be skipped when bundling `iced`.
        fs::write(
            gpui_wasm_dir.join("package.json"),
            r#"{
                "name": "@draki/plugin-gpui-wasm",
                "draki": {
                    "engine": "gpui",
                    "targets": ["wasm"],
                    "bundleMetadata": {
                        "macosInfoPlist": [["NSGpuiWasmMarker", "gpui-wasm-only"]]
                    }
                }
            }"#,
        )
        .unwrap();
        fs::write(
            project.join("draki.json"),
            r#"{
                "engine": "iced",
                "devtools": true,
                "plugins": ["screenshot", "deep-link:multiapp"],
                "bundle": {
                    "identifier": "dev.acme.multi",
                    "productName": "Acme Multi"
                },
                "targets": {
                    "iced": {
                        "outDir": "./src/generated/iced"
                    },
                    "gpui": {
                        "outDir": "./src/generated/gpui",
                        "devtools": false,
                        "plugins": [],
                        "bundle": { "targets": ["wasm"], "wasm": { "mountId": "multi-wasm-root" } }
                    }
                }
            }"#,
        )
        .unwrap();

        // 1. `--engine gpui --target wasm` overrides `devtools: false` so release WASM succeeds,
        //    skips iced-only desktop package (target check + metadata), and drops desktop plugins.
        let gpui_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            engine: Some(Engine::Gpui),
            target: Some("wasm".to_string()),
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("multi-engine gpui release wasm bundle should resolve cleanly");
        assert_eq!(gpui_resolved.config.engine, Engine::Gpui);
        assert_eq!(gpui_resolved.config.out_dir, "./src/generated/gpui");
        assert!(!gpui_resolved.config.devtools);
        assert_eq!(gpui_resolved.plan.target_platform, TargetPlatform::Wasm);
        assert_eq!(gpui_resolved.plan.formats, vec![BundleFormat::Wasm]);
        assert_eq!(
            gpui_resolved.bundle_config.wasm.mount_id.as_deref(),
            Some("multi-wasm-root")
        );
        assert_eq!(
            gpui_resolved.bundle_config.identifier.as_deref(),
            Some("dev.acme.multi")
        );
        assert_eq!(
            gpui_resolved.plugin_metadata.macos_info_plist,
            vec![("NSGpuiWasmMarker".to_string(), "gpui-wasm-only".to_string())]
        );
        assert!(gpui_resolved.plugin_metadata.macos_url_schemes.is_empty());
        assert!(gpui_resolved.plugin_metadata.windows_url_schemes.is_empty());
        assert!(gpui_resolved.plugin_metadata.linux_mime_types.is_empty());

        // 2. `--engine iced` inherits `devtools: true`, so both release and `--debug` succeed,
        //    forwarding `draki-iced-core/devtools`, keeping iced metadata, and excluding gpui-only package.
        let iced_release = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            engine: Some(Engine::Iced),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("iced target inheriting devtools: true should allow release bundle");
        let iced_release_cmd = iced_release
            .plan
            .build_command
            .as_ref()
            .expect("release build command planned");
        assert!(iced_release_cmd.args.iter().any(|a| a == "--release"));
        assert!(
            iced_release_cmd
                .args
                .windows(2)
                .any(|w| w == ["--features", "draki-iced-core/devtools"])
        );

        let iced_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            engine: Some(Engine::Iced),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: true,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect("multi-engine iced debug bundle should ignore gpui-only engine package");
        assert_eq!(iced_resolved.config.engine, Engine::Iced);
        assert_eq!(iced_resolved.config.out_dir, "./src/generated/iced");
        assert!(iced_resolved.config.devtools);
        let iced_cmd = iced_resolved
            .plan
            .build_command
            .as_ref()
            .expect("build command planned");
        assert!(
            iced_cmd
                .args
                .windows(2)
                .any(|w| w == ["--features", "draki-iced-core/devtools"])
        );
        assert!(
            iced_resolved
                .plugin_metadata
                .macos_info_plist
                .iter()
                .any(|(k, _)| k == "NSScreenCaptureUsageDescription")
        );
        assert!(
            iced_resolved
                .plugin_metadata
                .macos_info_plist
                .iter()
                .any(|(k, v)| k == "NSIcedTrayMarker" && v == "iced-only")
        );
        assert!(
            !iced_resolved
                .plugin_metadata
                .macos_info_plist
                .iter()
                .any(|(k, _)| k == "NSGpuiWasmMarker"),
            "gpui-only package metadata must not leak into iced target"
        );
        assert_eq!(
            iced_resolved.plugin_metadata.macos_url_schemes,
            vec!["multiapp"]
        );

        // 3. Negative control: an engine-agnostic desktop-only package still blocks WASM bundling.
        let shared_desktop_dir = project.join("node_modules/@draki/plugin-shared-fs");
        fs::create_dir_all(&shared_desktop_dir).unwrap();
        fs::write(
            shared_desktop_dir.join("package.json"),
            r#"{
                "name": "@draki/plugin-shared-fs",
                "draki": { "targets": ["macos", "linux", "windows"] }
            }"#,
        )
        .unwrap();
        fs::write(
            project.join("package.json"),
            r#"{
                "name": "multi-app",
                "dependencies": {
                    "@draki/plugin-iced-tray": "0.1.0",
                    "@draki/plugin-gpui-wasm": "0.1.0",
                    "@draki/plugin-shared-fs": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        let shared_err = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            engine: Some(Engine::Gpui),
            target: Some("wasm".to_string()),
            bundles: None,
            runner: CliBuildRunner::Auto,
            out_dir: None,
            binary: None,
            skip_codegen: false,
            debug: false,
            profile: None,
            devtools: false,
            codemap: None,
            no_sign: true,
            updater: false,
            dry_run: true,
        })
        .expect_err("engine-agnostic desktop-only package must still block wasm bundle");
        assert!(matches!(
            shared_err.downcast_ref::<crate::manifest::ManifestError>(),
            Some(crate::manifest::ManifestError::IncompatibleTarget {
                package,
                target: TargetPlatform::Wasm,
                ..
            }) if package == "@draki/plugin-shared-fs"
        ));
    }

    #[test]
    fn cli_devtools_flag_and_codemap_sidecar_packaging_emit_symbols_and_dry_run_plan() {
        let tmp = TempDir::new().expect("temp dir");
        let project = tmp.path().join("cli-devtools-bundle");
        let out_dir = tmp.path().join("dist-symbols");
        fs::create_dir_all(project.join(".draki/gpui")).unwrap();

        fs::write(
            project.join("Cargo.toml"),
            r#"[package]
name = "studio-app"
version = "1.2.0"
edition = "2024"
"#,
        )
        .unwrap();
        let original_draki_json = r#"{"engine": "gpui", "devtools": false}"#;
        fs::write(project.join("draki.json"), original_draki_json).unwrap();

        let fake_bin = project.join("studio-app-bin");
        fs::write(&fake_bin, b"#!/bin/sh\necho hi\n").unwrap();

        // 1. `--devtools` on WASM fails fast even when `draki.json` has `"devtools": false`.
        let wasm_err = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("wasm".to_string()),
            devtools: true,
            dry_run: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect_err("CLI --devtools on WASM must fail");
        assert!(wasm_err.to_string().contains("WebAssembly"));

        // 2. Explicit `--codemap` pointing to a missing file fails upfront.
        let missing_cm_err = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            devtools: true,
            codemap: Some(project.join("missing.draki-codemap.json")),
            dry_run: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect_err("missing --codemap must fail clearly");
        assert!(
            missing_cm_err
                .to_string()
                .contains("sidecar CodeMap file not found"),
            "unexpected missing codemap error: {missing_cm_err}"
        );

        // 3. Dry-run with `--devtools` injects `draki-gpui-core/devtools`, shows `--devtools` codegen
        //    and planned `[dry-run] symbols:` step, and never mutates `draki.json`.
        let dry_args = BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            out_dir: Some(out_dir.clone()),
            devtools: true,
            no_sign: true,
            dry_run: true,
            ..BundleCliArgs::default()
        };
        let dry_resolved = resolve_bundle_execution(&dry_args).expect("resolve --devtools dry-run");
        assert!(dry_resolved.effective_devtools);
        assert!(dry_resolved.strip_abs_paths);
        let build_cmd = dry_resolved
            .plan
            .build_command
            .as_ref()
            .expect("planned build command");
        assert!(
            build_cmd
                .args
                .windows(2)
                .any(|w| w == ["--features", "draki-gpui-core/devtools"])
        );
        let dry_text = format_dry_run_plan(&dry_resolved, &dry_args);
        assert!(
            dry_text.contains("--devtools"),
            "dry-run missing --devtools:\n{dry_text}"
        );
        assert!(
            dry_text.contains("[dry-run] symbols:")
                && dry_text.contains("studio-app.draki-codemap.json")
                && dry_text.contains("(stripAbsPaths=true)"),
            "dry-run missing symbols plan:\n{dry_text}"
        );
        assert_eq!(
            fs::read_to_string(project.join("draki.json")).unwrap(),
            original_draki_json,
            "draki.json must never be mutated by --devtools"
        );

        // 4. Auto-discovery finds `.draki/gpui/studio-app.draki-codemap.json`, strips `absFile` in release,
        //    and emits `<out_dir>/symbols/*.draki-codemap.json` + `.sha256`.
        let sidecar_path = project.join(".draki/gpui/studio-app.draki-codemap.json");
        fs::write(
            &sidecar_path,
            r#"{
                "version": 1,
                "buildId": "0123456789abcdef",
                "engine": "gpui",
                "routes": [],
                "nodes": [
                    {
                        "uid": 1,
                        "id": "page:Home#0",
                        "scope": "page:Home",
                        "tag": "Container",
                        "source": {
                            "file": "app/page.tsx",
                            "absFile": "/opt/secret-build/studio-app/app/page.tsx",
                            "line": 8
                        }
                    }
                ]
            }"#,
        )
        .unwrap();

        cmd_bundle(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            out_dir: Some(out_dir.clone()),
            binary: Some(fake_bin.clone()),
            skip_codegen: true,
            devtools: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect("bundle with auto-discovered codemap should succeed");

        let expected_sym = out_dir.join(
            "symbols/studio-app-1.2.0-aarch64-apple-darwin-0123456789abcdef.draki-codemap.json",
        );
        let expected_sha = out_dir.join(
            "symbols/studio-app-1.2.0-aarch64-apple-darwin-0123456789abcdef.draki-codemap.json.sha256",
        );
        assert!(
            expected_sym.is_file(),
            "expected symbol file at {}",
            expected_sym.display()
        );
        assert!(
            expected_sha.is_file(),
            "expected sha256 file at {}",
            expected_sha.display()
        );
        let sym_contents = fs::read_to_string(&expected_sym).unwrap();
        assert!(!sym_contents.contains("absFile"));
        assert!(!sym_contents.contains("/opt/secret-build"));
        let sha_contents = fs::read_to_string(&expected_sha).unwrap();
        assert!(sha_contents.contains(&draki_bundler::sha256_bytes(sym_contents.as_bytes())));

        // 5. Object-form `devtools` in `draki.json` (`{"enabled": true, "codemap": false}` vs `stripAbsPaths: false`)
        //    and single-file fallback discovery in `.draki/<engine>/`.
        let out_no_cm = tmp.path().join("dist-no-cm");
        fs::write(
            project.join("draki.json"),
            r#"{"engine": "gpui", "devtools": {"enabled": true, "codemap": false}}"#,
        )
        .unwrap();
        cmd_bundle(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            out_dir: Some(out_no_cm.clone()),
            binary: Some(fake_bin.clone()),
            skip_codegen: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect("bundle with codemap: false should succeed without emitting symbols");
        assert!(!out_no_cm.join("symbols").exists());

        // Single `*.draki-codemap.json` fallback + `stripAbsPaths: false` preserves `absFile`.
        let single_fallback = project.join(".draki/gpui/custom-slug.draki-codemap.json");
        fs::rename(&sidecar_path, &single_fallback).unwrap();
        fs::write(
            project.join("draki.json"),
            r#"{"engine": "gpui", "devtools": {"enabled": true, "codemap": true, "stripAbsPaths": false}}"#,
        )
        .unwrap();
        let out_keep_abs = tmp.path().join("dist-keep-abs");
        cmd_bundle(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            out_dir: Some(out_keep_abs.clone()),
            binary: Some(fake_bin),
            skip_codegen: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect("bundle with single fallback codemap and stripAbsPaths: false should succeed");
        let kept_sym = out_keep_abs.join(
            "symbols/studio-app-1.2.0-aarch64-apple-darwin-0123456789abcdef.draki-codemap.json",
        );
        assert!(fs::read_to_string(&kept_sym).unwrap().contains("absFile"));
    }

    #[test]
    fn auto_includes_externalized_draki_assets_into_desktop_bundles() {
        let tmp = TempDir::new().unwrap();
        let project = tmp.path().join("ext-assets-app");
        fs::create_dir_all(project.join("src/generated/draki-assets/images")).unwrap();
        fs::write(
            project.join("Cargo.toml"),
            "[package]\nname = \"ext-assets-app\"\nversion = \"0.2.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            project.join("src/generated/draki-assets/images/hero.png"),
            vec![0x89; 20_000],
        )
        .unwrap();
        fs::write(
            project.join("draki.json"),
            r#"{"engine": "gpui", "bundle": {"identifier": "dev.draki.extassets", "productName": "ExtAssets", "inlineAssetMaxBytes": 16384}}"#,
        )
        .unwrap();
        let fake_bin = project.join("fake-ext-bin");
        fs::write(&fake_bin, b"fake-macho").unwrap();

        let resolved = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            binary: Some(fake_bin.clone()),
            skip_codegen: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect("resolve_bundle_execution should succeed");
        assert_eq!(resolved.bundle_config.inline_asset_max_bytes, Some(16_384));
        assert!(
            resolved
                .bundle_config
                .resources
                .iter()
                .any(|p| p.ends_with("draki-assets")),
            "expected draki-assets to be auto-added to bundle resources, got {:?}",
            resolved.bundle_config.resources
        );

        let out_dir = tmp.path().join("dist-ext");
        cmd_bundle(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            out_dir: Some(out_dir.clone()),
            binary: Some(fake_bin.clone()),
            skip_codegen: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect("cmd_bundle should copy externalized draki-assets into .app Resources");
        assert!(
            out_dir
                .join("macos/ExtAssets.app/Contents/Resources/draki-assets/images/hero.png")
                .is_file()
        );

        // Deduplication when `bundle.resources` already lists `src/generated/draki-assets`,
        // and non-inclusion on WASM targets (`!target_platform.is_desktop()`).
        fs::write(
            project.join("draki.json"),
            r#"{"engine": "iced", "bundle": {"identifier": "dev.draki.extassets", "productName": "ExtAssets", "inlineAssetMaxBytes": 16384, "resources": ["src/generated/draki-assets"]}}"#,
        )
        .unwrap();
        let dedup_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            binary: Some(fake_bin.clone()),
            skip_codegen: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect("deduplicated draki-assets resolution");
        assert_eq!(dedup_resolved.bundle_config.resources.len(), 1);

        fs::write(
            project.join("draki.json"),
            r#"{"engine": "iced", "bundle": {"identifier": "dev.draki.extassets", "productName": "ExtAssets", "inlineAssetMaxBytes": 16384}}"#,
        )
        .unwrap();
        let wasm_resolved = resolve_bundle_execution(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("wasm".to_string()),
            bundles: Some(vec![BundleFormat::Wasm]),
            binary: Some(fake_bin.clone()),
            skip_codegen: true,
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect("WASM bundle resolution");
        assert!(
            wasm_resolved.bundle_config.resources.is_empty(),
            "WASM targets must not auto-include desktop draki-assets"
        );

        // Explicit `--codemap` happy path + traversal/directory/symlink/ambiguity guards.
        for (bad_path, expected_msg) in [
            (PathBuf::from("   "), "must not be empty"),
            (
                PathBuf::from("../escape.draki-codemap.json"),
                "containing `..` traversal",
            ),
            (project.join("src/generated"), "must be a regular file"),
        ] {
            let err = resolve_bundle_execution(&BundleCliArgs {
                config: project.join("draki.json"),
                target: Some("aarch64-apple-darwin".to_string()),
                bundles: Some(vec![BundleFormat::App]),
                codemap: Some(bad_path),
                dry_run: true,
                no_sign: true,
                ..BundleCliArgs::default()
            })
            .expect_err("unsafe --codemap path must be rejected");
            assert!(
                err.to_string().contains(expected_msg),
                "expected `{expected_msg}`, got `{err}`"
            );
        }

        let explicit_cm = project.join("custom/explicit.draki-codemap.json");
        fs::create_dir_all(explicit_cm.parent().unwrap()).unwrap();
        fs::write(
            &explicit_cm,
            r#"{"version":1,"buildId":"fedcba9876543210","engine":"iced","routes":[],"nodes":[]}"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            let link_cm = project.join("custom/link.draki-codemap.json");
            std::os::unix::fs::symlink(&explicit_cm, &link_cm).unwrap();
            let err = resolve_bundle_execution(&BundleCliArgs {
                config: project.join("draki.json"),
                target: Some("aarch64-apple-darwin".to_string()),
                bundles: Some(vec![BundleFormat::App]),
                codemap: Some(link_cm),
                dry_run: true,
                no_sign: true,
                ..BundleCliArgs::default()
            })
            .expect_err("symlinked --codemap must fail");
            assert!(
                err.to_string()
                    .contains("refusing symlinked sidecar CodeMap")
            );
        }

        let out_explicit_cm = tmp.path().join("dist-explicit-cm");
        cmd_bundle(&BundleCliArgs {
            config: project.join("draki.json"),
            target: Some("aarch64-apple-darwin".to_string()),
            bundles: Some(vec![BundleFormat::App]),
            out_dir: Some(out_explicit_cm.clone()),
            binary: Some(fake_bin),
            skip_codegen: true,
            codemap: Some(explicit_cm),
            no_sign: true,
            ..BundleCliArgs::default()
        })
        .expect("explicit --codemap must package sidecar symbols");
        assert!(
            out_explicit_cm
                .join(
                    "symbols/extassets-0.2.0-aarch64-apple-darwin-fedcba9876543210.draki-codemap.json"
                )
                .is_file()
        );

        let ambig_dir = project.join(".draki/iced");
        fs::create_dir_all(&ambig_dir).unwrap();
        fs::write(ambig_dir.join("alpha.draki-codemap.json"), "{}").unwrap();
        fs::write(ambig_dir.join("beta.draki-codemap.json"), "{}").unwrap();
        let ambig_err = discover_sidecar_codemap(
            &project,
            Engine::Iced,
            "ext-assets-app",
            Some("ext-assets-app"),
        )
        .expect_err("multiple non-preferred codemaps must fail closed");
        assert!(
            ambig_err
                .to_string()
                .contains("multiple sidecar CodeMaps found")
        );
    }
}
