use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use draki_runtime::BundleFormat;

use crate::bundle::{BundleCliArgs, CliBuildRunner, cmd_bundle, cmd_targets};
use crate::config::{DrakiConfig, Engine};
use crate::dev::{
    CargoDebugArgs, DevOptions, RecordEnvConfig, ambient_codemap_env_is_set,
    build_cargo_debug_args, build_devtools_env_with_recording, print_debug_banner_with_recording,
    resolve_effective_codemap_path, run_dev_loop, set_or_clear_codemap_env,
};
use crate::doctor::{DoctorCli, cmd_doctor, validate_app_routes, validate_eval_entry_path};
use crate::inspect::{CodemapCli, InspectCli, cmd_codemap, cmd_inspect};
use crate::manifest::{
    extract_package_name, is_draki_package_name, plan_packages_sync_with, plan_project_sync_with,
};
use crate::pm::detect_package_manager;
use crate::runner::{
    AmbientRustflags, apply_cargo_actions, build_engine_cfg_env, invoke_ts_runner,
    resolve_abs_path, run_cargo_with_env, run_codegen_for_config_with_mode,
};
use crate::scaffold::{InitOptions, InitTemplate, init_project_with_options};

#[derive(Debug, Parser)]
#[command(
    name = "draki",
    version,
    about = "Draki compile-time TSX-to-Rust UI toolchain CLI"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Scaffold a new flat Draki v0.3 application project.
    Init {
        /// Directory to initialize.
        dir: PathBuf,
        /// Target native UI engine.
        #[arg(short, long, value_enum, default_value_t = Engine::Iced)]
        engine: Engine,
        /// Package/crate name (defaults to directory name).
        #[arg(short, long)]
        name: Option<String>,
        /// Project starter template (`minimal`, `i18n`, `desktop`).
        #[arg(short, long, value_enum, default_value_t = InitTemplate::Minimal)]
        template: InitTemplate,
        /// Scaffold external `locales/` catalogs and `@draki/i18n` wiring.
        #[arg(long)]
        i18n: bool,
        /// Scaffold `draki-plugin-updater` and `updater-plus` (`0.8.1`) differential auto-updater dependencies.
        #[arg(long)]
        updater: bool,
    },

    /// Diagnose Rust, Node.js, WASM toolchains, `draki.json` schema, and project route health.
    Doctor(DoctorCli),

    /// Add JS/TS packages and sync required Cargo crates from Draki package manifests.
    Add {
        /// Packages to install (e.g. `@draki/ui`, `@acme/draki-webview`).
        #[arg(required = true)]
        packages: Vec<String>,
        /// Install as devDependencies.
        #[arg(short = 'D', long)]
        dev: bool,
        /// Print planned package manager and cargo commands without executing them.
        #[arg(long)]
        dry_run: bool,
        /// Skip syncing Rust crates into Cargo.toml.
        #[arg(long)]
        no_cargo: bool,
        /// Project directory containing `draki.json`, `package.json`, and `Cargo.toml`.
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        /// Target engine override from `draki.json` (useful in multi-engine projects).
        #[arg(short, long, value_enum)]
        engine: Option<Engine>,
    },

    /// Sync Cargo.toml dependencies from installed Draki-prefixed npm packages.
    #[command(visible_alias = "update")]
    Sync {
        /// Print planned `cargo add` commands without modifying Cargo.toml.
        #[arg(long)]
        dry_run: bool,
        /// Project directory containing `draki.json`, `package.json`, and `Cargo.toml`.
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        /// Target engine override from `draki.json` (useful in multi-engine projects).
        #[arg(short, long, value_enum)]
        engine: Option<Engine>,
    },

    /// Compile TSX views to Rust and run `cargo build`.
    Build {
        /// Path to `draki.json` (or legacy `draki.config.ts`).
        #[arg(short, long, default_value = "draki.json")]
        config: PathBuf,
        /// Override or select the target engine configured in `draki.json`.
        #[arg(short, long, value_enum, conflicts_with = "all_engines")]
        engine: Option<Engine>,
        /// Build or generate code for every engine configured in `draki.json`.
        #[arg(long, conflicts_with = "engine")]
        all_engines: bool,
        /// Only generate Rust UI code without invoking `cargo build`.
        #[arg(long)]
        codegen_only: bool,
        /// Build Cargo artifacts in release mode.
        #[arg(long)]
        release: bool,
        /// Emit DevTools instrumentation and sidecar `.draki-codemap.json` metadata.
        #[arg(long)]
        devtools: bool,
    },

    /// Compile TSX views to Rust and run `cargo run`.
    Run {
        /// Path to `draki.json` (or legacy `draki.config.ts`).
        #[arg(short, long, default_value = "draki.json")]
        config: PathBuf,
        /// Override or select the target engine configured in `draki.json`.
        #[arg(short, long, value_enum)]
        engine: Option<Engine>,
        /// Run Cargo binary in release mode.
        #[arg(long)]
        release: bool,
        /// Enable debugging conveniences (enables `--devtools` and prints inspector shortcuts).
        #[arg(long)]
        debug: bool,
        /// Emit DevTools codegen and launch app with `DRAKI_DEVTOOLS=1`.
        #[arg(long)]
        devtools: bool,
        /// Explicit JSON-RPC IPC endpoint URI (defaults to an auto-allocated per-user IPC socket).
        #[arg(long)]
        devtools_endpoint: Option<String>,
        /// Explicit sidecar CodeMap JSON path forwarded via `DRAKI_CODEMAP` (auto-detected when omitted).
        #[arg(long)]
        codemap: Option<PathBuf>,
        /// Enable Iced built-in F12 Comet DevTools (`--features iced/debug`).
        #[arg(long)]
        iced_debug: bool,
        /// Enable Iced time-travel debugging (`--features iced/time-travel`).
        #[arg(long)]
        time_travel: bool,
        /// Auto-start DevTools trace/video recording on launch (implies `--devtools` and enables live pointer trail / click ripple overlay).
        #[arg(long)]
        record: bool,
        /// Output file path to auto-export on exit (`.draki-trace.json`, `.mp4`, or `.gif`; implies `--record`).
        #[arg(long)]
        record_out: Option<PathBuf>,
        /// Target frame capture FPS (`1..=60`, default `15`).
        #[arg(long)]
        record_fps: Option<u32>,
        /// Show real-time mouse trail & click ripple overlay in the native window (implies `--devtools`).
        #[arg(long)]
        pointer_overlay: bool,
    },

    /// Start interactive dev mode: watch TSX/Rust sources, auto-regenerate, and launch with DevTools enabled.
    Dev {
        /// Path to `draki.json` (or legacy `draki.config.ts`).
        #[arg(short, long, default_value = "draki.json")]
        config: PathBuf,
        /// Override or select the target engine configured in `draki.json`.
        #[arg(short, long, value_enum)]
        engine: Option<Engine>,
        /// Explicit JSON-RPC IPC endpoint URI (defaults to an auto-allocated per-user IPC socket).
        #[arg(long)]
        devtools_endpoint: Option<String>,
        /// Explicit sidecar CodeMap JSON path forwarded via `DRAKI_CODEMAP` (auto-detected when omitted).
        #[arg(long)]
        codemap: Option<PathBuf>,
        /// Enable Iced built-in F12 Comet DevTools (`iced/debug`).
        #[arg(long)]
        iced_debug: bool,
        /// Enable Iced time-travel debugging (`iced/time-travel`).
        #[arg(long)]
        time_travel: bool,
        /// Only watch and run TSX->Rust codegen without launching/restarting the native app.
        #[arg(long)]
        codegen_only: bool,
        /// Auto-start DevTools trace/video recording on launch (implies `--devtools` and enables live pointer trail / click ripple overlay).
        #[arg(long)]
        record: bool,
        /// Output file path to auto-export on exit (`.draki-trace.json`, `.mp4`, or `.gif`; implies `--record`).
        #[arg(long)]
        record_out: Option<PathBuf>,
        /// Target frame capture FPS (`1..=60`, default `15`).
        #[arg(long)]
        record_fps: Option<u32>,
        /// Show real-time mouse trail & click ripple overlay in the native window (implies `--devtools`).
        #[arg(long)]
        pointer_overlay: bool,
    },

    /// Show supported target platforms and bundle formats per rendering engine.
    Targets {
        /// Filter output to a specific engine.
        #[arg(short, long, value_enum)]
        engine: Option<Engine>,
        /// Emit structured JSON output.
        #[arg(long)]
        json: bool,
    },

    /// Compile and package a Draki application into distributable native or WASM bundles.
    Bundle {
        /// Path to `draki.json`.
        #[arg(short, long, default_value = "draki.json")]
        config: PathBuf,
        /// Override or select the target engine configured in `draki.json`.
        #[arg(short, long, value_enum)]
        engine: Option<Engine>,
        /// Target Rust triple or short platform name (e.g. `wasm`, `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`).
        #[arg(short, long)]
        target: Option<String>,
        /// Comma-separated bundle formats (e.g. `app,dmg`, `deb,rpm,appimage`, `zip,nsis`, `wasm`).
        #[arg(short, long, value_enum, value_delimiter = ',')]
        bundles: Option<Vec<CliBundleFormat>>,
        /// Compilation runner (`auto`, `cargo`, `cross`, `cargo-xwin`).
        #[arg(long, value_enum, default_value_t = CliBuildRunner::Auto)]
        runner: CliBuildRunner,
        /// Override bundle output directory.
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// Package an existing compiled binary directly, skipping TSX codegen and Cargo compile.
        #[arg(long)]
        binary: Option<PathBuf>,
        /// Skip TSX codegen before compiling.
        #[arg(long)]
        skip_codegen: bool,
        /// Build in debug mode instead of release mode.
        #[arg(long, conflicts_with = "profile")]
        debug: bool,
        /// Build with an explicit Cargo profile (e.g. `wasm-release`).
        #[arg(long, conflicts_with = "debug")]
        profile: Option<String>,
        /// Emit dormant DevTools instrumentation and package sidecar `.draki-codemap.json` symbols under `<out_dir>/symbols/`.
        #[arg(long)]
        devtools: bool,
        /// Explicit sidecar CodeMap JSON path to package under `<out_dir>/symbols/` (auto-discovered when `--devtools` is active).
        #[arg(long)]
        codemap: Option<PathBuf>,
        /// Skip platform codesigning (e.g. macOS `codesign`).
        #[arg(long)]
        no_sign: bool,
        /// Emit `update-manifest.json` with SHA-256 digests for all produced artifacts.
        #[arg(long)]
        updater: bool,
        /// Print planned compile and bundle steps without executing them.
        #[arg(long)]
        dry_run: bool,
    },

    /// Inspect a live running Draki application over DevTools JSON-RPC IPC.
    Inspect(InspectCli),

    /// Validate and inspect sidecar `.draki-codemap.json` symbol files.
    Codemap(CodemapCli),

    /// Evaluate a single TSX page or layout file into IR JSON or XML.
    Eval {
        /// Path to the TSX entry file.
        #[arg(long)]
        entry: PathBuf,
        /// Component kind to evaluate.
        #[arg(long, value_enum, default_value_t = EvalKind::Page)]
        kind: EvalKind,
        /// Target engine for `useEngine()` / `useTarget()` and engine-scoped compiler plugins.
        #[arg(short, long, value_enum)]
        engine: Option<Engine>,
        /// Render the evaluated IR tree as XML instead of JSON.
        #[arg(long)]
        xml: bool,
    },
}

/// CLI-facing wrapper around [`draki_runtime::BundleFormat`] implementing [`clap::ValueEnum`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliBundleFormat {
    #[value(name = "app", alias = "macos")]
    App,
    #[value(
        name = "app-tar-gz",
        alias = "app.tar.gz",
        alias = "apptargz",
        alias = "app_tar_gz"
    )]
    AppTarGz,
    #[value(name = "dmg")]
    Dmg,
    #[value(name = "deb")]
    Deb,
    #[value(name = "rpm")]
    Rpm,
    #[value(name = "appimage")]
    AppImage,
    #[value(name = "nsis")]
    Nsis,
    #[value(name = "msi")]
    Msi,
    #[value(name = "zip", alias = "portable-zip", alias = "portablezip")]
    PortableZip,
    #[value(name = "wasm", alias = "web")]
    Wasm,
}

impl From<CliBundleFormat> for BundleFormat {
    fn from(value: CliBundleFormat) -> Self {
        match value {
            CliBundleFormat::App => Self::App,
            CliBundleFormat::AppTarGz => Self::AppTarGz,
            CliBundleFormat::Dmg => Self::Dmg,
            CliBundleFormat::Deb => Self::Deb,
            CliBundleFormat::Rpm => Self::Rpm,
            CliBundleFormat::AppImage => Self::AppImage,
            CliBundleFormat::Nsis => Self::Nsis,
            CliBundleFormat::Msi => Self::Msi,
            CliBundleFormat::PortableZip => Self::PortableZip,
            CliBundleFormat::Wasm => Self::Wasm,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum EvalKind {
    Page,
    Layout,
}

impl EvalKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Layout => "layout",
        }
    }
}

pub fn dispatch(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::Init {
            dir,
            engine,
            name,
            template,
            i18n,
            updater,
        } => cmd_init(
            &dir,
            engine,
            &InitOptions {
                explicit_name: name.as_deref(),
                template,
                i18n,
                updater,
            },
        ),
        Commands::Doctor(doctor_cli) => cmd_doctor(&doctor_cli),
        Commands::Add {
            packages,
            dev,
            dry_run,
            no_cargo,
            project_dir,
            engine,
        } => cmd_add(&AddOptions {
            project_dir: &project_dir,
            packages: &packages,
            engine,
            dev,
            dry_run,
            no_cargo,
        }),
        Commands::Sync {
            dry_run,
            project_dir,
            engine,
        } => cmd_sync(&project_dir, engine, dry_run),
        Commands::Build {
            config,
            engine,
            all_engines,
            codegen_only,
            release,
            devtools,
        } => cmd_build(&BuildOptions {
            config: &config,
            engine,
            all_engines,
            codegen_only,
            release,
            devtools,
        }),
        Commands::Run {
            config,
            engine,
            release,
            debug,
            devtools,
            devtools_endpoint,
            codemap,
            iced_debug,
            time_travel,
            record,
            record_out,
            record_fps,
            pointer_overlay,
        } => cmd_run(&RunOptions {
            config,
            engine,
            release,
            debug,
            devtools,
            devtools_endpoint,
            codemap,
            iced_debug,
            time_travel,
            record: RecordEnvConfig {
                record,
                record_out,
                record_fps,
                pointer_overlay,
            },
        }),
        Commands::Dev {
            config,
            engine,
            devtools_endpoint,
            codemap,
            iced_debug,
            time_travel,
            codegen_only,
            record,
            record_out,
            record_fps,
            pointer_overlay,
        } => run_dev_loop(&DevOptions {
            config,
            engine,
            devtools_endpoint,
            codemap,
            iced_debug,
            time_travel,
            codegen_only,
            record: RecordEnvConfig {
                record,
                record_out,
                record_fps,
                pointer_overlay,
            },
        }),
        Commands::Targets { engine, json } => cmd_targets(engine, json),
        Commands::Bundle {
            config,
            engine,
            target,
            bundles,
            runner,
            out_dir,
            binary,
            skip_codegen,
            debug,
            profile,
            devtools,
            codemap,
            no_sign,
            updater,
            dry_run,
        } => cmd_bundle(&BundleCliArgs {
            config,
            engine,
            target,
            bundles: bundles.map(|items| items.into_iter().map(BundleFormat::from).collect()),
            runner,
            out_dir,
            binary,
            skip_codegen,
            debug,
            profile,
            devtools,
            codemap,
            no_sign,
            updater,
            dry_run,
        }),
        Commands::Inspect(inspect_cli) => cmd_inspect(&inspect_cli),
        Commands::Codemap(codemap_cli) => cmd_codemap(&codemap_cli),
        Commands::Eval {
            entry,
            kind,
            engine,
            xml,
        } => cmd_eval(&entry, kind, engine, xml),
    }
}

fn cmd_init(dir: &Path, engine: Engine, opts: &InitOptions<'_>) -> Result<()> {
    let pkg_name = init_project_with_options(dir, engine, opts)?;
    println!(
        "Initialized Draki project `{pkg_name}` ({engine}, template={}) in {}",
        opts.template.as_str(),
        dir.display()
    );
    Ok(())
}

struct AddOptions<'a> {
    project_dir: &'a Path,
    packages: &'a [String],
    engine: Option<Engine>,
    dev: bool,
    dry_run: bool,
    no_cargo: bool,
}

fn cmd_add(opts: &AddOptions<'_>) -> Result<()> {
    let pm = detect_package_manager(opts.project_dir);
    let pm_args = pm.add_args(opts.packages, opts.dev);

    if opts.dry_run {
        println!("[dry-run] {} {}", pm.program(), pm_args.join(" "));
        if !opts.no_cargo {
            preview_add_cargo_sync(opts.project_dir, opts.packages, opts.engine)?;
        }
        return Ok(());
    }

    pm.run_add(opts.project_dir, opts.packages, opts.dev)?;
    if opts.no_cargo {
        return Ok(());
    }

    let draki_pkgs: Vec<String> = opts
        .packages
        .iter()
        .map(|spec| extract_package_name(spec).to_string())
        .filter(|name| is_draki_package_name(name))
        .collect();
    if draki_pkgs.is_empty() {
        return Ok(());
    }

    let raw = DrakiConfig::load(&opts.project_dir.join("draki.json"))?;
    let config = raw.resolve_for_engine(opts.engine)?;
    let plan = plan_packages_sync_with(
        opts.project_dir,
        config.engine,
        &draki_pkgs,
        raw.is_multi_engine(),
    )?;
    for missing in &plan.missing_packages {
        eprintln!(
            "warning: Draki package `{missing}` was not found in node_modules; skipping Cargo sync for it"
        );
    }
    apply_cargo_actions(opts.project_dir, &plan.actions, false)
}

fn preview_add_cargo_sync(
    project_dir: &Path,
    packages: &[String],
    engine: Option<Engine>,
) -> Result<()> {
    let draki_pkgs: Vec<String> = packages
        .iter()
        .map(|spec| extract_package_name(spec).to_string())
        .filter(|name| is_draki_package_name(name))
        .collect();
    if draki_pkgs.is_empty() {
        return Ok(());
    }

    let config_path = project_dir.join("draki.json");
    if !config_path.is_file() || !project_dir.join("Cargo.toml").is_file() {
        println!(
            "[dry-run] Cargo crate sync skipped (missing draki.json or Cargo.toml in {})",
            project_dir.display()
        );
        return Ok(());
    }

    let raw = DrakiConfig::load(&config_path)?;
    let config = raw.resolve_for_engine(engine)?;
    let plan = plan_packages_sync_with(
        project_dir,
        config.engine,
        &draki_pkgs,
        raw.is_multi_engine(),
    )?;
    apply_cargo_actions(project_dir, &plan.actions, true)?;
    for missing in &plan.missing_packages {
        println!(
            "[dry-run] `{missing}` is not installed yet; its `draki.crates` will sync after install"
        );
    }
    Ok(())
}

fn cmd_sync(project_dir: &Path, engine: Option<Engine>, dry_run: bool) -> Result<()> {
    let raw = DrakiConfig::load(&project_dir.join("draki.json"))?;
    let config = raw.resolve_for_engine(engine)?;
    let plan = plan_project_sync_with(project_dir, config.engine, raw.is_multi_engine())?;

    for missing in &plan.missing_packages {
        eprintln!(
            "warning: Draki package `{missing}` listed in package.json is not installed in node_modules"
        );
    }

    if plan.actions.is_empty() {
        println!("Cargo.toml is already in sync with Draki packages.");
        return Ok(());
    }

    apply_cargo_actions(project_dir, &plan.actions, dry_run)
}

struct BuildOptions<'a> {
    config: &'a Path,
    engine: Option<Engine>,
    all_engines: bool,
    codegen_only: bool,
    release: bool,
    devtools: bool,
}

struct RunOptions {
    config: PathBuf,
    engine: Option<Engine>,
    release: bool,
    debug: bool,
    devtools: bool,
    devtools_endpoint: Option<String>,
    codemap: Option<PathBuf>,
    iced_debug: bool,
    time_travel: bool,
    record: RecordEnvConfig,
}

#[derive(Debug, PartialEq, Eq)]
struct BuildLaunchPlan {
    engine: Engine,
    effective_devtools: bool,
    cargo_args: Vec<String>,
    env_vars: Vec<(String, String)>,
}

fn plan_build_launch(
    cfg: Option<&DrakiConfig>,
    release: bool,
    devtools: bool,
    ambient: &AmbientRustflags,
) -> BuildLaunchPlan {
    let effective_devtools = devtools || cfg.is_some_and(|c| c.devtools);
    let engine = cfg.map(|c| c.engine).unwrap_or(Engine::Iced);
    let cargo_args = build_cargo_debug_args(&CargoDebugArgs {
        subcommand: "build",
        engine,
        release,
        devtools: effective_devtools,
        iced_debug: false,
        time_travel: false,
    });
    let env_vars = vec![build_engine_cfg_env(engine, ambient)];

    BuildLaunchPlan {
        engine,
        effective_devtools,
        cargo_args,
        env_vars,
    }
}

fn plan_multi_engine_build_launches(
    raw_cfg: &DrakiConfig,
    release: bool,
    devtools: bool,
    ambient: &AmbientRustflags,
) -> Result<Vec<(DrakiConfig, BuildLaunchPlan)>> {
    raw_cfg
        .resolve_all_engines()?
        .into_iter()
        .map(|resolved| {
            let plan = plan_build_launch(Some(&resolved), release, devtools, ambient);
            Ok((resolved, plan))
        })
        .collect()
}

fn cmd_build(opts: &BuildOptions<'_>) -> Result<()> {
    let (project_dir, abs_config, raw_cfg) = prepare_codegen_config(opts.config)?;
    let ambient = AmbientRustflags::from_env();

    if opts.all_engines {
        let Some(raw) = raw_cfg.as_ref() else {
            bail!("--all-engines requires a JSON draki.json configuration");
        };
        let launches =
            plan_multi_engine_build_launches(raw, opts.release, opts.devtools, &ambient)?;
        for (resolved, _) in &launches {
            validate_app_routes(&project_dir, resolved)?;
        }
        for (resolved, plan) in launches {
            run_codegen_for_config_with_mode(
                &project_dir,
                &abs_config,
                Some(raw),
                Some(&resolved),
                plan.effective_devtools,
                opts.release,
            )?;
            if !opts.codegen_only {
                run_cargo_with_env(&project_dir, &plan.cargo_args, &plan.env_vars)?;
            }
        }
        return Ok(());
    }

    if raw_cfg.is_none() && opts.engine.is_some() {
        bail!("--engine is only supported with JSON draki.json configurations");
    }
    let resolved_cfg = raw_cfg
        .as_ref()
        .map(|raw| raw.resolve_for_engine(opts.engine))
        .transpose()?;
    if let Some(cfg) = resolved_cfg.as_ref() {
        validate_app_routes(&project_dir, cfg)?;
    }
    let plan = plan_build_launch(resolved_cfg.as_ref(), opts.release, opts.devtools, &ambient);
    run_codegen_for_config_with_mode(
        &project_dir,
        &abs_config,
        raw_cfg.as_ref(),
        resolved_cfg.as_ref(),
        plan.effective_devtools,
        opts.release,
    )?;

    if !opts.codegen_only {
        run_cargo_with_env(&project_dir, &plan.cargo_args, &plan.env_vars)?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct RunLaunchPlan {
    engine: Engine,
    effective_devtools: bool,
    cargo_args: Vec<String>,
    env_vars: Vec<(String, String)>,
    banner_endpoint: Option<String>,
    show_banner: bool,
}

fn plan_run_launch(
    opts: &RunOptions,
    cfg: Option<&DrakiConfig>,
    ambient: &AmbientRustflags,
) -> RunLaunchPlan {
    let effective_devtools = opts.debug
        || opts.devtools
        || opts.record.implies_devtools()
        || cfg.is_some_and(|c| c.devtools);
    let engine = cfg.map(|c| c.engine).unwrap_or(Engine::Iced);
    let cargo_args = build_cargo_debug_args(&CargoDebugArgs {
        subcommand: "run",
        engine,
        release: opts.release,
        devtools: effective_devtools,
        iced_debug: opts.iced_debug,
        time_travel: opts.time_travel,
    });
    let mut env_vars = build_devtools_env_with_recording(
        effective_devtools,
        opts.devtools_endpoint.as_deref(),
        &opts.record,
    );
    if let Some(codemap_path) = opts.codemap.as_deref() {
        set_or_clear_codemap_env(&mut env_vars, Some(codemap_path));
    }
    env_vars.push(build_engine_cfg_env(engine, ambient));
    let show_banner = effective_devtools || opts.debug || opts.iced_debug || opts.time_travel;
    let banner_endpoint = effective_devtools.then(|| {
        opts.devtools_endpoint
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    });

    RunLaunchPlan {
        engine,
        effective_devtools,
        cargo_args,
        env_vars,
        banner_endpoint,
        show_banner,
    }
}

fn cmd_run(opts: &RunOptions) -> Result<()> {
    let (project_dir, abs_config, raw_cfg) = prepare_codegen_config(&opts.config)?;
    if raw_cfg.is_none() && opts.engine.is_some() {
        bail!("--engine is only supported with JSON draki.json configurations");
    }
    let resolved_cfg = raw_cfg
        .as_ref()
        .map(|raw| raw.resolve_for_engine(opts.engine))
        .transpose()?;
    if let Some(cfg) = resolved_cfg.as_ref() {
        validate_app_routes(&project_dir, cfg)?;
    }
    let ambient = AmbientRustflags::from_env();
    let mut plan = plan_run_launch(opts, resolved_cfg.as_ref(), &ambient);

    run_codegen_for_config_with_mode(
        &project_dir,
        &abs_config,
        raw_cfg.as_ref(),
        resolved_cfg.as_ref(),
        plan.effective_devtools,
        opts.release,
    )?;
    if plan.effective_devtools || opts.codemap.is_some() {
        let effective_codemap = resolve_effective_codemap_path(
            &project_dir,
            plan.engine,
            opts.codemap.as_deref(),
            ambient_codemap_env_is_set(),
        );
        set_or_clear_codemap_env(&mut plan.env_vars, effective_codemap.as_deref());
    }
    if plan.show_banner {
        print_debug_banner_with_recording(
            plan.engine,
            plan.banner_endpoint.as_deref(),
            opts.iced_debug,
            opts.time_travel,
            &opts.record,
        );
    }

    run_cargo_with_env(&project_dir, &plan.cargo_args, &plan.env_vars)
}

fn build_eval_runner_args(
    abs_entry: &Path,
    kind: EvalKind,
    engine: Option<Engine>,
    xml: bool,
) -> Vec<String> {
    let mut args = vec![
        "eval".to_string(),
        "--entry".to_string(),
        abs_entry.to_string_lossy().into_owned(),
        "--kind".to_string(),
        kind.as_str().to_string(),
    ];
    if let Some(engine) = engine {
        args.push("--engine".to_string());
        args.push(engine.as_str().to_string());
    }
    if xml {
        args.push("--xml".to_string());
    }
    args
}

fn cmd_eval(entry: &Path, kind: EvalKind, engine: Option<Engine>, xml: bool) -> Result<()> {
    let abs_entry = validate_eval_entry_path(entry)?;
    let project_dir = find_eval_project_dir(&abs_entry);
    let args = build_eval_runner_args(&abs_entry, kind, engine, xml);
    invoke_ts_runner(&project_dir, &args)
}

fn prepare_codegen_config(config_path: &Path) -> Result<(PathBuf, PathBuf, Option<DrakiConfig>)> {
    let abs_config = resolve_abs_path(config_path)?;
    if let Some(file_name) = abs_config.file_name().and_then(|n| n.to_str())
        && matches!(
            file_name.to_ascii_lowercase().as_str(),
            "uni.config.ts" | "uni.config.js" | "uni.json"
        )
    {
        bail!(
            "legacy `{file_name}` is not supported in Draki v0.3 — migrate `{file_name}` to `draki.json` and replace `@uni-ui/*` imports with `@draki/*`"
        );
    }
    let cfg = if abs_config
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        // Validate draki.json upfront for immediate typed error reporting.
        Some(DrakiConfig::load(&abs_config)?)
    } else {
        None
    };
    let project_dir = abs_config
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok((project_dir, abs_config, cfg))
}

fn find_eval_project_dir(abs_entry: &Path) -> PathBuf {
    let start = abs_entry.parent().unwrap_or(abs_entry);
    for ancestor in start.ancestors() {
        if ancestor.join("draki.json").is_file() || ancestor.join("package.json").is_file() {
            return ancestor.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| start.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_build_with_devtools_flag() {
        let cli = Cli::try_parse_from(["draki", "build", "--devtools"])
            .expect("`draki build --devtools` should parse");

        match cli.command {
            Commands::Build {
                config,
                engine,
                all_engines,
                codegen_only,
                release,
                devtools,
            } => {
                assert_eq!(config, PathBuf::from("draki.json"));
                assert_eq!(engine, None);
                assert!(!all_engines);
                assert!(!codegen_only);
                assert!(!release);
                assert!(devtools);
            }
            other => panic!("expected Build subcommand, got {other:?}"),
        }
    }

    #[test]
    fn parses_run_with_debug_and_custom_devtools_endpoint() {
        let cli = Cli::try_parse_from([
            "draki",
            "run",
            "--debug",
            "--devtools-endpoint",
            "ipc:///tmp/draki.sock",
        ])
        .expect("`draki run --debug --devtools-endpoint` should parse");

        match cli.command {
            Commands::Run {
                config,
                engine,
                release,
                debug,
                devtools,
                devtools_endpoint,
                codemap,
                iced_debug,
                time_travel,
                record,
                record_out,
                record_fps,
                pointer_overlay,
            } => {
                assert_eq!(config, PathBuf::from("draki.json"));
                assert_eq!(engine, None);
                assert!(!release);
                assert!(debug);
                assert!(!devtools);
                assert_eq!(devtools_endpoint.as_deref(), Some("ipc:///tmp/draki.sock"));
                assert_eq!(codemap, None);
                assert!(!iced_debug);
                assert!(!time_travel);
                assert!(!record);
                assert_eq!(record_out, None);
                assert_eq!(record_fps, None);
                assert!(!pointer_overlay);
            }
            other => panic!("expected Run subcommand, got {other:?}"),
        }
    }

    #[test]
    fn parses_run_with_iced_debug_and_time_travel() {
        let cli = Cli::try_parse_from(["draki", "run", "--iced-debug", "--time-travel"])
            .expect("`draki run --iced-debug --time-travel` should parse");

        match cli.command {
            Commands::Run {
                iced_debug,
                time_travel,
                devtools,
                debug,
                devtools_endpoint,
                ..
            } => {
                assert!(iced_debug);
                assert!(time_travel);
                assert!(!devtools);
                assert!(!debug);
                assert_eq!(devtools_endpoint, None);
            }
            other => panic!("expected Run subcommand, got {other:?}"),
        }
    }

    #[test]
    fn parses_dev_with_config_endpoint_and_codegen_only() {
        let cli = Cli::try_parse_from([
            "draki",
            "dev",
            "--config",
            "examples/demo/draki.json",
            "--devtools-endpoint",
            "ipc:///tmp/demo.sock",
            "--codegen-only",
        ])
        .expect("`draki dev` with options should parse");

        match cli.command {
            Commands::Dev {
                config,
                engine,
                devtools_endpoint,
                codemap,
                iced_debug,
                time_travel,
                codegen_only,
                record,
                record_out,
                record_fps,
                pointer_overlay,
            } => {
                assert_eq!(config, PathBuf::from("examples/demo/draki.json"));
                assert_eq!(engine, None);
                assert_eq!(devtools_endpoint.as_deref(), Some("ipc:///tmp/demo.sock"));
                assert_eq!(codemap, None);
                assert!(!iced_debug);
                assert!(!time_travel);
                assert!(codegen_only);
                assert!(!record);
                assert_eq!(record_out, None);
                assert_eq!(record_fps, None);
                assert!(!pointer_overlay);
            }
            other => panic!("expected Dev subcommand, got {other:?}"),
        }
    }

    #[test]
    fn parses_dev_defaults_and_iced_flags() {
        let cli = Cli::try_parse_from(["draki", "dev", "--iced-debug", "--time-travel"])
            .expect("`draki dev` defaults should parse");

        match cli.command {
            Commands::Dev {
                config,
                engine,
                devtools_endpoint,
                codemap,
                iced_debug,
                time_travel,
                codegen_only,
                record,
                record_out,
                record_fps,
                pointer_overlay,
            } => {
                assert_eq!(config, PathBuf::from("draki.json"));
                assert_eq!(engine, None);
                assert_eq!(devtools_endpoint, None);
                assert_eq!(codemap, None);
                assert!(iced_debug);
                assert!(time_travel);
                assert!(!codegen_only);
                assert!(!record);
                assert_eq!(record_out, None);
                assert_eq!(record_fps, None);
                assert!(!pointer_overlay);
            }
            other => panic!("expected Dev subcommand, got {other:?}"),
        }
    }

    #[test]
    fn parses_run_and_dev_with_recording_and_overlay_flags() {
        let run_cli = Cli::try_parse_from([
            "draki",
            "run",
            "--record",
            "--record-out",
            "out.mp4",
            "--record-fps",
            "24",
        ])
        .expect("`draki run` with recording flags should parse");

        match run_cli.command {
            Commands::Run {
                record,
                record_out,
                record_fps,
                pointer_overlay,
                devtools,
                ..
            } => {
                assert!(record);
                assert_eq!(record_out, Some(PathBuf::from("out.mp4")));
                assert_eq!(record_fps, Some(24));
                assert!(!pointer_overlay);
                assert!(!devtools);
            }
            other => panic!("expected Run subcommand, got {other:?}"),
        }

        let run_overlay = Cli::try_parse_from(["draki", "run", "--pointer-overlay"])
            .expect("`draki run --pointer-overlay` should parse");
        match run_overlay.command {
            Commands::Run {
                record,
                record_out,
                record_fps,
                pointer_overlay,
                devtools,
                ..
            } => {
                assert!(!record);
                assert_eq!(record_out, None);
                assert_eq!(record_fps, None);
                assert!(pointer_overlay);
                assert!(!devtools);
            }
            other => panic!("expected Run subcommand, got {other:?}"),
        }

        let dev_cli = Cli::try_parse_from(["draki", "dev", "--record", "--pointer-overlay"])
            .expect("`draki dev` with recording and overlay flags should parse");

        match dev_cli.command {
            Commands::Dev {
                record,
                record_out,
                record_fps,
                pointer_overlay,
                ..
            } => {
                assert!(record);
                assert_eq!(record_out, None);
                assert_eq!(record_fps, None);
                assert!(pointer_overlay);
            }
            other => panic!("expected Dev subcommand, got {other:?}"),
        }

        let dev_full = Cli::try_parse_from([
            "draki",
            "dev",
            "--record",
            "--record-out",
            "session.gif",
            "--record-fps",
            "60",
            "--pointer-overlay",
        ])
        .expect("`draki dev` with all recording and overlay flags should parse");
        match dev_full.command {
            Commands::Dev {
                record,
                record_out,
                record_fps,
                pointer_overlay,
                ..
            } => {
                assert!(record);
                assert_eq!(record_out, Some(PathBuf::from("session.gif")));
                assert_eq!(record_fps, Some(60));
                assert!(pointer_overlay);
            }
            other => panic!("expected Dev subcommand, got {other:?}"),
        }

        for bad_args in [
            vec!["draki", "run", "--record-fps", "fast"],
            vec!["draki", "dev", "--record-fps", "4294967296"],
            vec!["draki", "run", "--record-fps=-5"],
        ] {
            let err =
                Cli::try_parse_from(bad_args).expect_err("invalid --record-fps must be rejected");
            assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
        }

        for missing_val_args in [
            vec!["draki", "run", "--record-fps"],
            vec!["draki", "dev", "--record-out"],
        ] {
            let err = Cli::try_parse_from(missing_val_args)
                .expect_err("missing recording option value must be rejected");
            assert_eq!(err.kind(), clap::error::ErrorKind::InvalidValue);
        }
    }

    #[test]
    fn rejects_missing_devtools_endpoint_value() {
        let missing = Cli::try_parse_from(["draki", "dev", "--devtools-endpoint"])
            .expect_err("missing endpoint value must be rejected");
        assert_eq!(missing.kind(), clap::error::ErrorKind::InvalidValue);
    }

    fn base_run_options() -> RunOptions {
        RunOptions {
            config: PathBuf::from("draki.json"),
            engine: None,
            release: false,
            debug: false,
            devtools: false,
            devtools_endpoint: None,
            codemap: None,
            iced_debug: false,
            time_travel: false,
            record: RecordEnvConfig::default(),
        }
    }

    #[test]
    fn plan_build_launch_injects_engine_cfg_and_merges_ambient_rustflags() {
        let empty = AmbientRustflags::default();
        let iced_cfg = DrakiConfig::for_engine(Engine::Iced);
        let mut gpui_cfg = DrakiConfig::for_engine(Engine::Gpui);
        gpui_cfg.devtools = true;

        let iced_plan = plan_build_launch(Some(&iced_cfg), true, false, &empty);
        assert_eq!(iced_plan.engine, Engine::Iced);
        assert!(!iced_plan.effective_devtools);
        assert_eq!(iced_plan.cargo_args, vec!["build", "--release"]);
        assert_eq!(iced_plan.env_vars.len(), 1);
        assert_eq!(iced_plan.env_vars[0].0, "CARGO_ENCODED_RUSTFLAGS");
        assert_eq!(
            iced_plan.env_vars[0].1.split('\x1f').collect::<Vec<_>>(),
            vec![
                "--cfg",
                "engine=\"iced\"",
                "--cfg",
                "iced",
                "--check-cfg",
                "cfg(engine,values(\"iced\",\"gpui\"))",
                "--check-cfg",
                "cfg(iced)",
                "--check-cfg",
                "cfg(gpui)",
            ]
        );

        let gpui_from_rustflags = plan_build_launch(
            Some(&gpui_cfg),
            false,
            false,
            &AmbientRustflags {
                encoded: None,
                rustflags: Some("-C target-cpu=native".to_string()),
            },
        );
        assert_eq!(gpui_from_rustflags.engine, Engine::Gpui);
        assert!(gpui_from_rustflags.effective_devtools);
        assert_eq!(
            gpui_from_rustflags.cargo_args,
            vec!["build", "--features", "draki-gpui-core/inspector"]
        );
        assert_eq!(gpui_from_rustflags.env_vars.len(), 1);
        assert_eq!(gpui_from_rustflags.env_vars[0].0, "CARGO_ENCODED_RUSTFLAGS");
        assert_eq!(
            gpui_from_rustflags.env_vars[0]
                .1
                .split('\x1f')
                .collect::<Vec<_>>(),
            vec![
                "-C",
                "target-cpu=native",
                "--cfg",
                "engine=\"gpui\"",
                "--cfg",
                "gpui",
                "--check-cfg",
                "cfg(engine,values(\"iced\",\"gpui\"))",
                "--check-cfg",
                "cfg(iced)",
                "--check-cfg",
                "cfg(gpui)",
            ]
        );

        let gpui_from_encoded = plan_build_launch(
            Some(&gpui_cfg),
            false,
            false,
            &AmbientRustflags {
                encoded: Some("--cfg\x1ficed\x1f-C\x1flink-arg=/my path/a.o".to_string()),
                rustflags: Some("-D ignored-rustflags".to_string()),
            },
        );
        assert_eq!(gpui_from_encoded.env_vars.len(), 1);
        assert_eq!(gpui_from_encoded.env_vars[0].0, "CARGO_ENCODED_RUSTFLAGS");
        assert_eq!(
            gpui_from_encoded.env_vars[0]
                .1
                .split('\x1f')
                .collect::<Vec<_>>(),
            vec![
                "-C",
                "link-arg=/my path/a.o",
                "--cfg",
                "engine=\"gpui\"",
                "--cfg",
                "gpui",
                "--check-cfg",
                "cfg(engine,values(\"iced\",\"gpui\"))",
                "--check-cfg",
                "cfg(iced)",
                "--check-cfg",
                "cfg(gpui)",
            ]
        );

        let gpui_plain_cfg = DrakiConfig::for_engine(Engine::Gpui);
        let gpui_cfg_env = build_engine_cfg_env(Engine::Gpui, &empty);
        assert!(gpui_cfg_env.1.contains("engine=\"gpui\""));

        assert_eq!(
            plan_build_launch(Some(&gpui_cfg), true, false, &empty),
            BuildLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "build".to_string(),
                    "--release".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/devtools".to_string(),
                ],
                env_vars: vec![gpui_cfg_env.clone()],
            }
        );

        // Negative control: GPUI release without devtools omits `draki-gpui-core/devtools`.
        assert_eq!(
            plan_build_launch(Some(&gpui_plain_cfg), true, false, &empty),
            BuildLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: false,
                cargo_args: vec!["build".to_string(), "--release".to_string()],
                env_vars: vec![gpui_cfg_env.clone()],
            }
        );

        // CLI `--devtools` on GPUI release enables `draki-gpui-core/devtools` (not `inspector`).
        assert_eq!(
            plan_build_launch(Some(&gpui_plain_cfg), true, true, &empty),
            BuildLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "build".to_string(),
                    "--release".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/devtools".to_string(),
                ],
                env_vars: vec![gpui_cfg_env],
            }
        );

        assert_eq!(
            plan_build_launch(None, false, true, &empty),
            BuildLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: true,
                cargo_args: vec![
                    "build".to_string(),
                    "--features".to_string(),
                    "draki-iced-core/devtools".to_string(),
                ],
                env_vars: vec![build_engine_cfg_env(Engine::Iced, &empty)],
            }
        );
    }

    #[test]
    fn plan_run_launch_respects_config_devtools_and_cli_flags() {
        let empty = AmbientRustflags::default();
        let mut gpui_cfg = DrakiConfig::for_engine(Engine::Gpui);
        gpui_cfg.devtools = true;
        let gpui_cfg_env = build_engine_cfg_env(Engine::Gpui, &empty);
        let iced_cfg_env = build_engine_cfg_env(Engine::Iced, &empty);

        assert_eq!(
            plan_run_launch(&base_run_options(), Some(&gpui_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/inspector".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    gpui_cfg_env.clone(),
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );

        let gpui_plain_cfg = DrakiConfig::for_engine(Engine::Gpui);
        assert!(gpui_cfg_env.1.contains("engine=\"gpui\""));

        let gpui_release_devtools = RunOptions {
            release: true,
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&gpui_release_devtools, Some(&gpui_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--release".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/devtools".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    gpui_cfg_env.clone(),
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );

        // Negative control: GPUI release with devtools disabled must not enable inspector/devtools.
        assert_eq!(
            plan_run_launch(&gpui_release_devtools, Some(&gpui_plain_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: false,
                cargo_args: vec!["run".to_string(), "--release".to_string()],
                env_vars: vec![gpui_cfg_env.clone()],
                banner_endpoint: None,
                show_banner: false,
            }
        );

        // CLI `--devtools` on GPUI release enables `draki-gpui-core/devtools`.
        let gpui_cli_devtools_release = RunOptions {
            release: true,
            devtools: true,
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&gpui_cli_devtools_release, Some(&gpui_plain_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--release".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/devtools".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    gpui_cfg_env.clone(),
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );

        let iced_cfg = DrakiConfig::for_engine(Engine::Iced);
        assert_eq!(
            plan_run_launch(&base_run_options(), Some(&iced_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: false,
                cargo_args: vec!["run".to_string()],
                env_vars: vec![iced_cfg_env.clone()],
                banner_endpoint: None,
                show_banner: false,
            }
        );

        let legacy_devtools = RunOptions {
            devtools: true,
            devtools_endpoint: Some("ipc:///tmp/draki-legacy.sock".to_string()),
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&legacy_devtools, None, &empty),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-iced-core/devtools".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    (
                        "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                        "ipc:///tmp/draki-legacy.sock".to_string(),
                    ),
                    iced_cfg_env.clone(),
                ],
                banner_endpoint: Some("ipc:///tmp/draki-legacy.sock".to_string()),
                show_banner: true,
            }
        );

        let iced_debug_only = RunOptions {
            iced_debug: true,
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&iced_debug_only, Some(&iced_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: false,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "iced/debug".to_string(),
                ],
                env_vars: vec![iced_cfg_env.clone()],
                banner_endpoint: None,
                show_banner: true,
            }
        );

        let gpui_ignores_iced_flags = RunOptions {
            iced_debug: true,
            time_travel: true,
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&gpui_ignores_iced_flags, Some(&gpui_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/inspector".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    gpui_cfg_env.clone(),
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );
        assert_eq!(
            plan_run_launch(&gpui_ignores_iced_flags, Some(&gpui_plain_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: false,
                cargo_args: vec!["run".to_string()],
                env_vars: vec![gpui_cfg_env],
                banner_endpoint: None,
                show_banner: true,
            }
        );

        let debug_iced = RunOptions {
            debug: true,
            devtools_endpoint: Some("ipc:///tmp/draki-dbg.sock".to_string()),
            iced_debug: true,
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&debug_iced, Some(&iced_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-iced-core/devtools,iced/debug".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    (
                        "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                        "ipc:///tmp/draki-dbg.sock".to_string(),
                    ),
                    iced_cfg_env,
                ],
                banner_endpoint: Some("ipc:///tmp/draki-dbg.sock".to_string()),
                show_banner: true,
            }
        );

        let encoded_run = plan_run_launch(
            &base_run_options(),
            Some(&gpui_cfg),
            &AmbientRustflags {
                encoded: Some("--cfg\x1fengine=\"iced\"\x1f-D\x1fwarnings".to_string()),
                rustflags: Some("-C ignored".to_string()),
            },
        );
        assert_eq!(encoded_run.env_vars.len(), 2);
        assert_eq!(encoded_run.env_vars[1].0, "CARGO_ENCODED_RUSTFLAGS");
        assert_eq!(
            encoded_run.env_vars[1].1.split('\x1f').collect::<Vec<_>>(),
            vec![
                "-D",
                "warnings",
                "--cfg",
                "engine=\"gpui\"",
                "--cfg",
                "gpui",
                "--check-cfg",
                "cfg(engine,values(\"iced\",\"gpui\"))",
                "--check-cfg",
                "cfg(iced)",
                "--check-cfg",
                "cfg(gpui)",
            ]
        );
    }

    #[test]
    fn plan_run_launch_auto_enables_devtools_for_record_and_pointer_overlay() {
        let empty = AmbientRustflags::default();
        let iced_cfg = DrakiConfig::for_engine(Engine::Iced);
        let gpui_cfg = DrakiConfig::for_engine(Engine::Gpui);
        let iced_cfg_env = build_engine_cfg_env(Engine::Iced, &empty);
        let gpui_cfg_env = build_engine_cfg_env(Engine::Gpui, &empty);
        assert_eq!(iced_cfg_env.0, "CARGO_ENCODED_RUSTFLAGS");
        assert!(iced_cfg_env.1.split('\x1f').any(|f| f == "engine=\"iced\""));
        assert_eq!(gpui_cfg_env.0, "CARGO_ENCODED_RUSTFLAGS");
        assert!(gpui_cfg_env.1.split('\x1f').any(|f| f == "engine=\"gpui\""));

        let record_iced = RunOptions {
            record: RecordEnvConfig {
                record: true,
                record_out: Some(PathBuf::from("out.mp4")),
                record_fps: Some(24),
                pointer_overlay: false,
            },
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&record_iced, Some(&iced_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-iced-core/devtools".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                    (
                        "DRAKI_DEVTOOLS_RECORD_OUT".to_string(),
                        "out.mp4".to_string(),
                    ),
                    ("DRAKI_DEVTOOLS_RECORD_FPS".to_string(), "24".to_string()),
                    ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
                    iced_cfg_env.clone(),
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );

        let record_out_only_iced = RunOptions {
            record: RecordEnvConfig {
                record_out: Some(PathBuf::from("session.draki-trace.json")),
                ..Default::default()
            },
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&record_out_only_iced, Some(&iced_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-iced-core/devtools".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                    (
                        "DRAKI_DEVTOOLS_RECORD_OUT".to_string(),
                        "session.draki-trace.json".to_string(),
                    ),
                    ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
                    iced_cfg_env.clone(),
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );

        let overlay_iced = RunOptions {
            record: RecordEnvConfig {
                pointer_overlay: true,
                ..Default::default()
            },
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&overlay_iced, Some(&iced_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-iced-core/devtools".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
                    iced_cfg_env.clone(),
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );

        let record_custom_endpoint_and_iced_debug = RunOptions {
            devtools_endpoint: Some("ipc:///tmp/draki-rec.sock".to_string()),
            iced_debug: true,
            record: RecordEnvConfig {
                record: true,
                ..Default::default()
            },
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(
                &record_custom_endpoint_and_iced_debug,
                Some(&iced_cfg),
                &empty
            ),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-iced-core/devtools,iced/debug".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    (
                        "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                        "ipc:///tmp/draki-rec.sock".to_string(),
                    ),
                    ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
                    iced_cfg_env.clone(),
                ],
                banner_endpoint: Some("ipc:///tmp/draki-rec.sock".to_string()),
                show_banner: true,
            }
        );

        let fps_only_without_devtools = RunOptions {
            record: RecordEnvConfig {
                record_fps: Some(30),
                ..Default::default()
            },
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&fps_only_without_devtools, Some(&iced_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: false,
                cargo_args: vec!["run".to_string()],
                env_vars: vec![iced_cfg_env],
                banner_endpoint: None,
                show_banner: false,
            }
        );

        let record_gpui = RunOptions {
            record: RecordEnvConfig {
                record: true,
                ..Default::default()
            },
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&record_gpui, Some(&gpui_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/inspector".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
                    gpui_cfg_env.clone(),
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );

        // `--record` on GPUI release auto-enables devtools and forwards `draki-gpui-core/devtools`.
        let record_gpui_release = RunOptions {
            release: true,
            record: RecordEnvConfig {
                record: true,
                ..Default::default()
            },
            ..base_run_options()
        };
        assert_eq!(
            plan_run_launch(&record_gpui_release, Some(&gpui_cfg), &empty),
            RunLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "run".to_string(),
                    "--release".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/devtools".to_string(),
                ],
                env_vars: vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
                    gpui_cfg_env,
                ],
                banner_endpoint: Some(String::new()),
                show_banner: true,
            }
        );
    }

    #[test]
    fn parses_engine_override_and_all_engines_flags_across_subcommands() {
        let build_engine =
            Cli::try_parse_from(["draki", "build", "--engine", "gpui", "--codegen-only"])
                .expect("`draki build --engine gpui --codegen-only` should parse");
        assert!(matches!(
            build_engine.command,
            Commands::Build {
                engine: Some(Engine::Gpui),
                all_engines: false,
                codegen_only: true,
                ..
            }
        ));

        let build_all = Cli::try_parse_from(["draki", "build", "--all-engines", "--codegen-only"])
            .expect("`draki build --all-engines --codegen-only` should parse");
        assert!(matches!(
            build_all.command,
            Commands::Build {
                engine: None,
                all_engines: true,
                codegen_only: true,
                ..
            }
        ));

        let conflict = Cli::try_parse_from(["draki", "build", "--engine", "iced", "--all-engines"])
            .expect_err("`--engine` and `--all-engines` must conflict");
        assert_eq!(conflict.kind(), clap::error::ErrorKind::ArgumentConflict);

        let run_engine = Cli::try_parse_from(["draki", "run", "-e", "gpui"])
            .expect("`draki run -e gpui` should parse");
        assert!(matches!(
            run_engine.command,
            Commands::Run {
                engine: Some(Engine::Gpui),
                ..
            }
        ));

        let dev_engine =
            Cli::try_parse_from(["draki", "dev", "--engine", "iced", "--codegen-only"])
                .expect("`draki dev --engine iced` should parse");
        assert!(matches!(
            dev_engine.command,
            Commands::Dev {
                engine: Some(Engine::Iced),
                codegen_only: true,
                ..
            }
        ));

        let bundle_engine =
            Cli::try_parse_from(["draki", "bundle", "--engine", "gpui", "--dry-run"])
                .expect("`draki bundle --engine gpui` should parse");
        assert!(matches!(
            bundle_engine.command,
            Commands::Bundle {
                engine: Some(Engine::Gpui),
                dry_run: true,
                profile: None,
                ..
            }
        ));

        let bundle_wasm_profile = Cli::try_parse_from([
            "draki",
            "bundle",
            "--target",
            "wasm",
            "--profile",
            "wasm-release",
            "--dry-run",
        ])
        .expect("`draki bundle --target wasm --profile wasm-release` should parse");
        assert!(matches!(
            bundle_wasm_profile.command,
            Commands::Bundle {
                profile: Some(ref prof),
                debug: false,
                ..
            } if prof == "wasm-release"
        ));

        let profile_debug_conflict =
            Cli::try_parse_from(["draki", "bundle", "--debug", "--profile", "wasm-release"])
                .expect_err("`--debug` and `--profile` must conflict");
        assert_eq!(
            profile_debug_conflict.kind(),
            clap::error::ErrorKind::ArgumentConflict
        );

        let eval_engine = Cli::try_parse_from([
            "draki",
            "eval",
            "--entry",
            "app/page.tsx",
            "--engine",
            "iced",
            "--xml",
        ])
        .expect("`draki eval --engine iced` should parse");
        assert!(matches!(
            eval_engine.command,
            Commands::Eval {
                engine: Some(Engine::Iced),
                xml: true,
                ..
            }
        ));

        let add_engine =
            Cli::try_parse_from(["draki", "add", "@draki/ui", "--engine", "gpui", "--dry-run"])
                .expect("`draki add --engine gpui` should parse");
        assert!(matches!(
            add_engine.command,
            Commands::Add {
                engine: Some(Engine::Gpui),
                dry_run: true,
                ..
            }
        ));

        let sync_engine = Cli::try_parse_from(["draki", "update", "-e", "iced", "--dry-run"])
            .expect("`draki update -e iced` should parse");
        assert!(matches!(
            sync_engine.command,
            Commands::Sync {
                engine: Some(Engine::Iced),
                dry_run: true,
                ..
            }
        ));
    }

    #[test]
    fn build_eval_runner_args_and_multi_engine_build_launches_preserve_per_engine_isolation() {
        let eval_without_engine =
            build_eval_runner_args(Path::new("/proj/app/page.tsx"), EvalKind::Page, None, false);
        assert_eq!(
            eval_without_engine,
            vec!["eval", "--entry", "/proj/app/page.tsx", "--kind", "page"]
        );

        let eval_with_engine = build_eval_runner_args(
            Path::new("/proj/app/layout.tsx"),
            EvalKind::Layout,
            Some(Engine::Gpui),
            true,
        );
        assert_eq!(
            eval_with_engine,
            vec![
                "eval",
                "--entry",
                "/proj/app/layout.tsx",
                "--kind",
                "layout",
                "--engine",
                "gpui",
                "--xml",
            ]
        );

        let multi = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "devtools": true,
                "targets": {
                    "iced": { "outDir": "./src/generated/iced", "plugins": ["screenshot"] },
                    "gpui": { "outDir": "./src/generated/gpui", "plugins": ["global-hotkey"] }
                }
            }"#,
            Path::new("draki.json"),
        )
        .unwrap();

        let empty = AmbientRustflags::default();
        let launches = plan_multi_engine_build_launches(&multi, false, false, &empty)
            .expect("multi-engine build plan should succeed");
        assert_eq!(launches.len(), 2);

        assert_eq!(launches[0].0.engine, Engine::Iced);
        assert_eq!(launches[0].0.out_dir, "./src/generated/iced");
        assert_eq!(launches[0].0.plugins, vec!["screenshot"]);
        assert_eq!(
            launches[0].1,
            BuildLaunchPlan {
                engine: Engine::Iced,
                effective_devtools: true,
                cargo_args: vec![
                    "build".to_string(),
                    "--features".to_string(),
                    "draki-iced-core/devtools".to_string(),
                ],
                env_vars: vec![build_engine_cfg_env(Engine::Iced, &empty)],
            }
        );

        assert_eq!(launches[1].0.engine, Engine::Gpui);
        assert_eq!(launches[1].0.out_dir, "./src/generated/gpui");
        assert_eq!(launches[1].0.plugins, vec!["global-hotkey"]);
        assert_eq!(
            launches[1].1,
            BuildLaunchPlan {
                engine: Engine::Gpui,
                effective_devtools: true,
                cargo_args: vec![
                    "build".to_string(),
                    "--features".to_string(),
                    "draki-gpui-core/inspector".to_string(),
                ],
                env_vars: vec![build_engine_cfg_env(Engine::Gpui, &empty)],
            }
        );

        let release_launches = plan_multi_engine_build_launches(&multi, true, false, &empty)
            .expect("multi-engine release build plan should succeed");
        assert_eq!(
            release_launches[1].1.cargo_args,
            vec![
                "build",
                "--release",
                "--features",
                "draki-gpui-core/devtools"
            ]
        );

        let colliding = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "targets": {
                    "iced": { "outDir": "./src/generated" },
                    "gpui": { "outDir": "src/generated/" }
                }
            }"#,
            Path::new("draki.json"),
        )
        .unwrap();
        let err = plan_multi_engine_build_launches(&colliding, false, false, &empty)
            .expect_err("colliding targets must fail build planning");
        assert!(matches!(
            err.downcast_ref::<crate::config::ConfigError>(),
            Some(crate::config::ConfigError::ConflictingOutputPath {
                first: Engine::Iced,
                second: Engine::Gpui,
                ..
            })
        ));

        let ts_err = cmd_build(&BuildOptions {
            config: Path::new("draki.config.ts"),
            engine: None,
            all_engines: true,
            codegen_only: true,
            release: false,
            devtools: false,
        })
        .expect_err("--all-engines with legacy .ts config must fail");
        assert!(ts_err.to_string().contains("--all-engines requires a JSON"));

        let ts_engine_err = cmd_build(&BuildOptions {
            config: Path::new("draki.config.ts"),
            engine: Some(Engine::Gpui),
            all_engines: false,
            codegen_only: true,
            release: false,
            devtools: false,
        })
        .expect_err("--engine with legacy .ts config must fail");
        assert!(
            ts_engine_err
                .to_string()
                .contains("--engine is only supported")
        );
    }

    #[test]
    fn parses_codemap_flag_and_forwards_in_run_plan() {
        let run_cli = Cli::try_parse_from([
            "draki",
            "run",
            "--devtools",
            "--codemap",
            ".draki/iced/app.draki-codemap.json",
        ])
        .expect("`draki run --codemap` should parse");
        match run_cli.command {
            Commands::Run {
                devtools, codemap, ..
            } => {
                assert!(devtools);
                assert_eq!(
                    codemap,
                    Some(PathBuf::from(".draki/iced/app.draki-codemap.json"))
                );
            }
            other => panic!("expected Run subcommand, got {other:?}"),
        }

        let dev_cli = Cli::try_parse_from([
            "draki",
            "dev",
            "--codemap",
            ".draki/gpui/app.draki-codemap.json",
        ])
        .expect("`draki dev --codemap` should parse");
        match dev_cli.command {
            Commands::Dev { codemap, .. } => {
                assert_eq!(
                    codemap,
                    Some(PathBuf::from(".draki/gpui/app.draki-codemap.json"))
                );
            }
            other => panic!("expected Dev subcommand, got {other:?}"),
        }

        let empty = AmbientRustflags::default();
        let iced_cfg = DrakiConfig::for_engine(Engine::Iced);
        let opts = RunOptions {
            devtools: true,
            codemap: Some(PathBuf::from("/tmp/app.draki-codemap.json")),
            ..base_run_options()
        };
        let plan = plan_run_launch(&opts, Some(&iced_cfg), &empty);
        assert!(plan.env_vars.contains(&(
            "DRAKI_CODEMAP".to_string(),
            "/tmp/app.draki-codemap.json".to_string(),
        )));

        // `--codemap` alone forwards DRAKI_CODEMAP without auto-enabling `--devtools`.
        let codemap_only = RunOptions {
            devtools: false,
            codemap: Some(PathBuf::from("/tmp/app.draki-codemap.json")),
            ..base_run_options()
        };
        let codemap_only_plan = plan_run_launch(&codemap_only, Some(&iced_cfg), &empty);
        assert!(!codemap_only_plan.effective_devtools);
        assert!(codemap_only_plan.env_vars.contains(&(
            "DRAKI_CODEMAP".to_string(),
            "/tmp/app.draki-codemap.json".to_string(),
        )));

        let missing_cm = Cli::try_parse_from(["draki", "run", "--codemap"])
            .expect_err("missing --codemap value must be rejected");
        assert_eq!(missing_cm.kind(), clap::error::ErrorKind::InvalidValue);
    }
}
