use std::fs::{self, OpenOptions};
use std::io::{BufRead as _, BufReader, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use draki_runtime::{BundleFormat, TargetPlatform};

use crate::config::{
    DevToolsConfigInput, DrakiConfig, Engine, I18nConfig, MdxConfig, ThemeMode, WindowConfig,
};
use crate::manifest::CargoAddAction;
use crate::pm::{PackageManager, detect_package_manager};

static RESOLVED_CONFIG_SEQ: AtomicU64 = AtomicU64::new(1);

/// Environment variable read by Cargo with highest precedence for `rustc` flags.
pub const CARGO_ENCODED_RUSTFLAGS_ENV: &str = "CARGO_ENCODED_RUSTFLAGS";
/// Standard whitespace-delimited `rustc` flags environment variable.
pub const RUSTFLAGS_ENV: &str = "RUSTFLAGS";

/// Ambient Cargo rustflags captured from the process environment or supplied explicitly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AmbientRustflags {
    pub encoded: Option<String>,
    pub rustflags: Option<String>,
}

impl AmbientRustflags {
    /// Captures `CARGO_ENCODED_RUSTFLAGS` and `RUSTFLAGS` from the current process environment.
    pub fn from_env() -> Self {
        Self {
            encoded: std::env::var(CARGO_ENCODED_RUSTFLAGS_ENV).ok(),
            rustflags: std::env::var(RUSTFLAGS_ENV).ok(),
        }
    }
}

/// Builds the `CARGO_ENCODED_RUSTFLAGS` environment entry for `engine`, merging
/// any `ambient` rustflags according to Cargo precedence rules.
pub fn build_engine_cfg_env(engine: Engine, ambient: &AmbientRustflags) -> (String, String) {
    (
        CARGO_ENCODED_RUSTFLAGS_ENV.to_string(),
        engine.merge_cargo_encoded_rustflags(
            ambient.encoded.as_deref(),
            ambient.rustflags.as_deref(),
        ),
    )
}

/// Locates `@draki/core`'s runner (`src/runner.ts` in monorepo dev or `dist/runner.js` in
/// published npm packages) starting from `project_dir` and walking up ancestors.
pub fn find_runner_script(project_dir: &Path) -> Result<PathBuf> {
    let abs = resolve_abs_dir(project_dir);
    for ancestor in abs.ancestors() {
        let candidates = [
            ancestor
                .join("node_modules")
                .join("@draki")
                .join("core")
                .join("src")
                .join("runner.ts"),
            ancestor
                .join("node_modules")
                .join("@draki")
                .join("core")
                .join("dist")
                .join("runner.js"),
            ancestor
                .join("node_modules")
                .join("draki")
                .join("src")
                .join("runner.ts"),
            ancestor
                .join("node_modules")
                .join("draki")
                .join("dist")
                .join("runner.js"),
            ancestor
                .join("packages")
                .join("core")
                .join("src")
                .join("runner.ts"),
            ancestor
                .join("packages")
                .join("core")
                .join("dist")
                .join("runner.js"),
            ancestor
                .join("packages")
                .join("draki")
                .join("src")
                .join("runner.ts"),
            ancestor
                .join("packages")
                .join("draki")
                .join("dist")
                .join("runner.js"),
        ];
        for candidate in candidates {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    let pm = detect_package_manager(&abs).program();
    bail!(
        "could not locate `@draki/core` runner (`dist/runner.js` or `src/runner.ts`) from {}. Ensure `@draki/core` (or `draki`) is installed.\n  hint: run `{pm} install` (or `draki doctor` to inspect your setup)",
        abs.display()
    );
}

/// Locates a local `node_modules/.bin/tsx` executable walking up from `project_dir`.
pub fn find_local_tsx(project_dir: &Path) -> Option<PathBuf> {
    find_local_tool(project_dir, "tsx")
}

/// Resolves `node_modules/.bin/<tool>` including Windows `.exe`/`.cmd`/`.bat` shims.
pub fn find_local_tool(project_dir: &Path, tool: &str) -> Option<PathBuf> {
    find_local_tool_for_os(project_dir, tool, cfg!(windows))
}

pub(crate) fn find_local_tool_for_os(
    project_dir: &Path,
    tool: &str,
    is_windows: bool,
) -> Option<PathBuf> {
    let abs = resolve_abs_dir(project_dir);
    for ancestor in abs.ancestors() {
        let bin_dir = ancestor.join("node_modules").join(".bin");
        if is_windows {
            for ext in ["exe", "cmd", "bat"] {
                let candidate = bin_dir.join(format!("{tool}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        } else {
            let direct = bin_dir.join(tool);
            if direct.is_file() {
                return Some(direct);
            }
        }
    }
    None
}

/// Prefers a local `node_modules/.bin` shim, resolves Windows `.exe`/`.cmd`/`.bat` shims on `PATH`,
/// and falls back to the bare program name.
pub fn resolve_local_program(project_dir: &Path, program: &str) -> String {
    if let Some(local) = find_local_tool(project_dir, program) {
        return local.to_string_lossy().into_owned();
    }
    #[cfg(windows)]
    if let Some(on_path) = find_windows_path_program(program) {
        return on_path.to_string_lossy().into_owned();
    }
    program.to_string()
}

#[cfg(any(windows, test))]
fn find_windows_path_program_in_dirs<'a>(
    program: &str,
    dirs: impl IntoIterator<Item = &'a Path>,
) -> Option<PathBuf> {
    if Path::new(program).extension().is_some() {
        for dir in dirs {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        return None;
    }
    for dir in dirs {
        for ext in ["exe", "cmd", "bat"] {
            let candidate = dir.join(format!("{program}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(windows)]
fn find_windows_path_program(program: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path_var).collect();
    find_windows_path_program_in_dirs(program, dirs.iter().map(PathBuf::as_path))
}

/// Resolves `(abs_project_dir, program, base_args)` used to invoke `@draki/core`'s runner
/// directly via `node` for compiled `dist/runner.js` or via `tsx` (or detected package manager
/// fallback) for monorepo `src/runner.ts`.
pub(crate) fn resolve_ts_runner_command(
    project_dir: &Path,
) -> Result<(PathBuf, String, Vec<String>)> {
    let abs_project = resolve_abs_dir(project_dir);
    let runner_path = find_runner_script(&abs_project)?;
    let runner_str = runner_path.to_string_lossy().into_owned();
    let is_compiled_js = runner_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("js") || ext.eq_ignore_ascii_case("mjs"));

    let (program, args) = if is_compiled_js {
        (
            resolve_local_program(&abs_project, "node"),
            vec![runner_str],
        )
    } else if let Some(tsx_bin) = find_local_tsx(&abs_project) {
        (tsx_bin.to_string_lossy().into_owned(), vec![runner_str])
    } else {
        match detect_package_manager(&abs_project) {
            PackageManager::Pnpm => (
                resolve_local_program(&abs_project, "pnpm"),
                vec!["exec".to_string(), "tsx".to_string(), runner_str],
            ),
            PackageManager::Bun => (resolve_local_program(&abs_project, "bun"), vec![runner_str]),
            PackageManager::Yarn => (
                resolve_local_program(&abs_project, "yarn"),
                vec!["tsx".to_string(), runner_str],
            ),
            PackageManager::Npm => (
                resolve_local_program(&abs_project, "npx"),
                vec!["--no-install".to_string(), "tsx".to_string(), runner_str],
            ),
        }
    };

    Ok((abs_project, program, args))
}

/// Invokes `@draki/core`'s runner directly via `node` for compiled `dist/runner.js`
/// or via `tsx` (or detected package manager fallback) for monorepo `src/runner.ts`.
pub fn invoke_ts_runner(project_dir: &Path, runner_args: &[String]) -> Result<()> {
    invoke_ts_runner_with_env(project_dir, runner_args, &[])
}

/// Invokes `@draki/core`'s runner with extra environment variables (e.g. `DRAKI_RELEASE=1`).
pub fn invoke_ts_runner_with_env(
    project_dir: &Path,
    runner_args: &[String],
    extra_envs: &[(&str, &str)],
) -> Result<()> {
    let (abs_project, program, mut args) = resolve_ts_runner_command(project_dir)?;
    args.extend(runner_args.iter().cloned());

    let mut cmd = Command::new(&program);
    cmd.args(&args).current_dir(&abs_project);
    for &(key, value) in extra_envs {
        cmd.env(key, value);
    }

    let status = cmd.status().map_err(|err| {
        format_program_spawn_error(&program, &args, &abs_project, err, "failed to execute")
    })?;

    if !status.success() {
        bail!("Draki TSX runner failed with status {status}");
    }
    Ok(())
}

pub(crate) fn missing_toolchain_hint(program: &str, project_dir: &Path) -> &'static str {
    let file_name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let stem = file_name
        .split('.')
        .next()
        .unwrap_or(file_name)
        .to_ascii_lowercase();
    match stem.as_str() {
        "cargo" | "rustc" => {
            "install Rust (>= 1.85 for edition 2024) via `rustup toolchain install stable` and ensure `~/.cargo/bin` is on PATH"
        }
        "node" => {
            "install Node.js 20 LTS or newer (`mise use node@lts` or `fnm use --lts`) and ensure `node` is on PATH"
        }
        "tsx" => {
            let _ = project_dir;
            "install `tsx` in devDependencies (`pnpm add -D tsx` / `npm install -D tsx`) so Draki can evaluate TypeScript sources"
        }
        "pnpm" => "enable pnpm via `corepack enable pnpm` (or `npm install -g pnpm`)",
        "yarn" => "enable yarn via `corepack enable yarn`",
        "bun" => "install Bun or use `pnpm` / `npm`",
        "npm" | "npx" => "install Node.js (which bundles `npm` and `npx`) and ensure it is on PATH",
        "wasm-bindgen" => "install `wasm-bindgen-cli` via `cargo install -f wasm-bindgen-cli`",
        "cross" => "install `cross` via `cargo install cross --locked`",
        "cargo-xwin" => "install `cargo-xwin` via `cargo install cargo-xwin --locked`",
        _ => "run `draki doctor` to verify required toolchains on PATH",
    }
}

fn format_program_spawn_error(
    program: &str,
    args: &[String],
    cwd: &Path,
    err: std::io::Error,
    action: &str,
) -> anyhow::Error {
    if err.kind() == ErrorKind::NotFound {
        let hint = missing_toolchain_hint(program, cwd);
        anyhow::Error::new(err).context(format!(
            "{action} `{program} {}` in {}: required tool `{program}` was not found on PATH\n  hint: {hint}",
            args.join(" "),
            cwd.display()
        ))
    } else {
        anyhow::Error::new(err).context(format!(
            "{action} `{program} {}` in {}",
            args.join(" "),
            cwd.display()
        ))
    }
}

/// Builds environment variables passed to the TypeScript codegen runner (`DRAKI_RELEASE=1` in release mode).
pub fn build_codegen_runner_env(release: bool) -> Vec<(&'static str, &'static str)> {
    if release {
        vec![("DRAKI_RELEASE", "1")]
    } else {
        Vec::new()
    }
}

/// Builds the argument list for `@draki/core`'s `runner.ts build` invocation.
pub fn build_codegen_runner_args(abs_config: &Path, devtools: bool) -> Vec<String> {
    let mut args = vec![
        "build".to_string(),
        "--config".to_string(),
        abs_config.to_string_lossy().into_owned(),
    ];
    if devtools {
        args.push("--devtools".to_string());
    }
    args
}

/// RAII guard for the config file path passed to `@draki/core`'s `runner.ts`.
///
/// When multi-engine `targets` or a CLI `--engine` override require a resolved single-engine
/// JSON config, this guard materializes a unique `.draki.resolved.<engine>.<pid>.<seq>.json`
/// inside `project_dir` (so `dirname(absConfig)` remains `project_dir`) and removes it on drop.
#[derive(Debug)]
pub struct ResolvedCodegenConfig {
    path: PathBuf,
    cleanup_on_drop: bool,
}

impl ResolvedCodegenConfig {
    /// Returns the filesystem path to pass to `runner.ts --config`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns `true` when this guard materialized a temporary resolved config file.
    pub fn is_materialized(&self) -> bool {
        self.cleanup_on_drop
    }
}

impl Drop for ResolvedCodegenConfig {
    fn drop(&mut self) {
        if self.cleanup_on_drop {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CodegenRunnerBundleJson {
    inline_asset_max_bytes: u64,
}

/// Single-engine JSON payload matching `@draki/core/src/runner.ts`'s `parseDrakiJson`.
/// Preserves structured `devtools` options (`codemap`, `stripAbsPaths`), `bundle.inlineAssetMaxBytes`,
/// and explicit `targetPlatform`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CodegenRunnerJson<'a> {
    engine: Engine,
    #[serde(skip_serializing_if = "Option::is_none")]
    engine_package: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_platform: Option<TargetPlatform>,
    app_dir: &'a str,
    out_dir: &'a str,
    default_theme: ThemeMode,
    file_name: &'a str,
    format: bool,
    devtools: DevToolsConfigInput,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<&'a WindowConfig>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    plugins: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    mdx: Option<&'a MdxConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    i18n: Option<&'a I18nConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    css: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    style_plugin: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bundle: Option<CodegenRunnerBundleJson>,
}

/// Prepares the config path to pass to `@draki/core`'s `runner.ts`, reusing `abs_config` directly
/// when it is already an unmodified single-engine config or materializing a temporary resolved
/// single-engine JSON config inside `project_dir` when multi-engine `targets` or `--engine` apply.
pub fn prepare_resolved_codegen_config(
    project_dir: &Path,
    abs_config: &Path,
    raw_config: Option<&DrakiConfig>,
    resolved_config: Option<&DrakiConfig>,
) -> Result<ResolvedCodegenConfig> {
    prepare_resolved_codegen_config_for_target(
        project_dir,
        abs_config,
        raw_config,
        resolved_config,
        None,
    )
}

/// Prepares the config path to pass to `@draki/core`'s `runner.ts` with an optional explicit
/// [`TargetPlatform`] (such as `draki bundle --target wasm` vs desktop targets).
pub fn prepare_resolved_codegen_config_for_target(
    project_dir: &Path,
    abs_config: &Path,
    raw_config: Option<&DrakiConfig>,
    resolved_config: Option<&DrakiConfig>,
    target_platform: Option<TargetPlatform>,
) -> Result<ResolvedCodegenConfig> {
    let Some(resolved) = resolved_config else {
        return Ok(ResolvedCodegenConfig {
            path: abs_config.to_path_buf(),
            cleanup_on_drop: false,
        });
    };

    let reuse_original = target_platform.is_none()
        && raw_config.is_some_and(|raw| raw.targets.is_empty() && raw == resolved);
    if reuse_original {
        return Ok(ResolvedCodegenConfig {
            path: abs_config.to_path_buf(),
            cleanup_on_drop: false,
        });
    }

    let is_wasm_target = match target_platform {
        Some(tp) => tp == TargetPlatform::Wasm,
        None => resolved.bundle.as_ref().is_some_and(|b| {
            !b.targets.is_empty() && b.targets.iter().all(|fmt| *fmt == BundleFormat::Wasm)
        }),
    };

    let codegen_bundle = resolved.bundle.as_ref().and_then(|b| {
        if is_wasm_target {
            None
        } else {
            b.inline_asset_max_bytes
                .map(|inline_asset_max_bytes| CodegenRunnerBundleJson {
                    inline_asset_max_bytes,
                })
        }
    });

    let payload = CodegenRunnerJson {
        engine: resolved.engine,
        engine_package: resolved.engine_package.as_deref(),
        target_platform,
        app_dir: &resolved.app_dir,
        out_dir: &resolved.out_dir,
        default_theme: resolved.default_theme,
        file_name: &resolved.file_name,
        format: resolved.format,
        devtools: resolved.devtools_config_input(),
        window: resolved.window.as_ref(),
        plugins: &resolved.plugins,
        mdx: resolved.mdx.as_ref(),
        i18n: resolved.i18n.as_ref(),
        css: resolved.css.as_deref(),
        style_plugin: resolved.style_plugin.as_deref(),
        bundle: codegen_bundle,
    };
    let bytes = serde_json::to_vec_pretty(&payload)
        .context("failed to serialize resolved codegen draki.json")?;

    let abs_project = resolve_abs_dir(project_dir);
    let pid = std::process::id();
    for _ in 0..16 {
        let seq = RESOLVED_CONFIG_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = abs_project.join(format!(
            ".draki.resolved.{}.{pid}.{seq}.json",
            resolved.engine.as_str()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(&bytes).and_then(|()| file.flush()) {
                    let _ = fs::remove_file(&candidate);
                    return Err(err).with_context(|| {
                        format!(
                            "failed to write resolved codegen config {}",
                            candidate.display()
                        )
                    });
                }
                return Ok(ResolvedCodegenConfig {
                    path: candidate,
                    cleanup_on_drop: true,
                });
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err).with_context(|| {
                    format!(
                        "failed to create resolved codegen config {}",
                        candidate.display()
                    )
                });
            }
        }
    }

    bail!(
        "failed to allocate unique resolved codegen config file in {}",
        abs_project.display()
    )
}

/// Runs TSX-to-Rust codegen via `@draki/core`'s `runner.ts`, forwarding `--devtools` when enabled.
pub fn run_codegen(project_dir: &Path, abs_config: &Path, devtools: bool) -> Result<()> {
    run_codegen_with_mode(project_dir, abs_config, devtools, false)
}

/// Runs TSX-to-Rust codegen, passing `DRAKI_RELEASE=1` when `release` is `true`.
pub fn run_codegen_with_mode(
    project_dir: &Path,
    abs_config: &Path,
    devtools: bool,
    release: bool,
) -> Result<()> {
    let runner_args = build_codegen_runner_args(abs_config, devtools);
    let extra_envs = build_codegen_runner_env(release);
    invoke_ts_runner_with_env(project_dir, &runner_args, &extra_envs)
}

/// Runs TSX-to-Rust codegen for a resolved engine configuration, materializing a temporary
/// single-engine JSON config when multi-engine `targets` or a CLI `--engine` override apply.
pub fn run_codegen_for_config(
    project_dir: &Path,
    abs_config: &Path,
    raw_config: Option<&DrakiConfig>,
    resolved_config: Option<&DrakiConfig>,
    devtools: bool,
) -> Result<()> {
    run_codegen_for_config_with_mode(
        project_dir,
        abs_config,
        raw_config,
        resolved_config,
        devtools,
        false,
    )
}

/// Same as [`run_codegen_for_config`], forwarding `DRAKI_RELEASE=1` to TS codegen when `release` is `true`.
pub fn run_codegen_for_config_with_mode(
    project_dir: &Path,
    abs_config: &Path,
    raw_config: Option<&DrakiConfig>,
    resolved_config: Option<&DrakiConfig>,
    devtools: bool,
    release: bool,
) -> Result<()> {
    run_codegen_for_config_with_target(
        project_dir,
        abs_config,
        raw_config,
        resolved_config,
        None,
        devtools,
        release,
    )
}

/// Runs TSX-to-Rust codegen for a resolved engine configuration and explicit [`TargetPlatform`].
pub fn run_codegen_for_config_with_target(
    project_dir: &Path,
    abs_config: &Path,
    raw_config: Option<&DrakiConfig>,
    resolved_config: Option<&DrakiConfig>,
    target_platform: Option<TargetPlatform>,
    devtools: bool,
    release: bool,
) -> Result<()> {
    let prepared = prepare_resolved_codegen_config_for_target(
        project_dir,
        abs_config,
        raw_config,
        resolved_config,
        target_platform,
    )?;
    run_codegen_with_mode(project_dir, prepared.path(), devtools, release)
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

/// Single NDJSON build request line sent to `@draki/core`'s `--daemon` runner on `stdin`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarmBuildRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub devtools: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codemap_out: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub release: bool,
}

/// Single NDJSON build response line emitted by `@draki/core`'s `--daemon` runner on `stdout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarmBuildResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// Encodes a [`WarmBuildRequest`] as a single newline-terminated NDJSON line.
pub fn encode_warm_build_request(req: &WarmBuildRequest) -> Result<String> {
    let mut line = serde_json::to_string(req)
        .context("failed to serialize NDJSON build request for warm TS runner")?;
    line.push('\n');
    Ok(line)
}

/// Parses a single NDJSON response line received from the warm TS runner daemon's `stdout`.
pub fn parse_warm_build_response(raw_line: &str) -> Result<WarmBuildResponse> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() {
        bail!("warm TS runner returned an empty NDJSON response line");
    }
    serde_json::from_str(trimmed)
        .with_context(|| format!("invalid NDJSON response from warm TS runner: {trimmed}"))
}

const WARM_RUNNER_EOF_GRACE: Duration = Duration::from_millis(1500);

struct WarmChildTree {
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<windows_job::WindowsJobObject>,
}

impl WarmChildTree {
    fn spawn(cmd: &mut Command) -> std::io::Result<Self> {
        let child = spawn_in_process_group(cmd)?;
        #[cfg(windows)]
        let job = windows_job::WindowsJobObject::attach(&child);
        Ok(Self {
            child: Some(child),
            #[cfg(windows)]
            job,
        })
    }

    fn take_stdio(&mut self) -> Result<(ChildStdin, ChildStdout)> {
        let child = self
            .child
            .as_mut()
            .context("warm TS runner child missing immediately after spawn")?;
        let stdin = child
            .stdin
            .take()
            .context("warm TS runner child was spawned without piped stdin")?;
        let stdout = child
            .stdout
            .take()
            .context("warm TS runner child was spawned without piped stdout")?;
        Ok((stdin, stdout))
    }

    fn child_pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    fn has_exited(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return true;
        };
        #[cfg(unix)]
        {
            !matches!(poll_unix_child_unreaped(child), UnixChildPoll::Running)
        }
        #[cfg(not(unix))]
        {
            !matches!(child.try_wait(), Ok(None))
        }
    }

    fn peek_exit_detail(&mut self) -> String {
        let Some(child) = self.child.as_mut() else {
            return String::new();
        };
        #[cfg(unix)]
        {
            match poll_unix_child_unreaped(child) {
                UnixChildPoll::ExitedUnreaped { code, status } => {
                    if code == libc::CLD_EXITED {
                        format!(" (exited with exit status: {status})")
                    } else {
                        format!(" (terminated by signal: {status})")
                    }
                }
                UnixChildPoll::Running | UnixChildPoll::ExitedAndReaped => String::new(),
            }
        }
        #[cfg(not(unix))]
        {
            match child.try_wait() {
                Ok(Some(status)) => format!(" (exited with {status})"),
                _ => String::new(),
            }
        }
    }

    fn shutdown(&mut self, eof_grace: Duration) {
        let Some(mut child) = self.child.take() else {
            #[cfg(windows)]
            if let Some(job) = self.job.take() {
                job.terminate_and_wait(Duration::from_millis(500));
            }
            return;
        };

        #[cfg(unix)]
        shutdown_warm_runner_unix(&mut child, eof_grace);

        #[cfg(windows)]
        shutdown_warm_runner_windows(&mut child, self.job.take(), eof_grace);

        #[cfg(not(any(unix, windows)))]
        shutdown_warm_runner_fallback(&mut child, eof_grace);
    }
}

impl Drop for WarmChildTree {
    fn drop(&mut self) {
        self.shutdown(Duration::ZERO);
    }
}

struct WarmRunnerProcess {
    tree: WarmChildTree,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    line_buf: String,
}

impl WarmRunnerProcess {
    fn child_pid(&self) -> Option<u32> {
        self.tree.child_pid()
    }

    fn has_exited(&mut self) -> bool {
        self.tree.has_exited()
    }

    fn peek_exit_detail(&mut self) -> String {
        self.tree.peek_exit_detail()
    }

    fn shutdown(&mut self, eof_grace: Duration) {
        // Close stdin first so `runner.ts --daemon` observes EOF and exits cleanly with code 0.
        drop(self.stdin.take());
        self.tree.shutdown(eof_grace);
    }
}

impl Drop for WarmRunnerProcess {
    fn drop(&mut self) {
        self.shutdown(WARM_RUNNER_EOF_GRACE);
    }
}

#[derive(Debug, Clone)]
enum WarmRunnerLauncher {
    TsRunner,
    Custom {
        program: String,
        args: Vec<String>,
        envs: Vec<(String, String)>,
    },
}

enum WarmAttemptError {
    Transport(anyhow::Error),
    BuildFailed(anyhow::Error),
}

/// Persistent warm TypeScript codegen daemon (`runner.ts --daemon`) for `draki dev`.
///
/// Lazily spawns the Node/`tsx` runner child process with piped `stdin`/`stdout` (keeping
/// Tailwind v4, MDX/Shiki, `esbuild`, and `rustfmt` caches warm across file saves),
/// automatically respawns once if the child crashes or closes unexpectedly, and shuts down
/// the child process cleanly in [`Drop`].
pub struct WarmRunner {
    project_dir: PathBuf,
    launcher: WarmRunnerLauncher,
    active: Option<WarmRunnerProcess>,
    next_request_id: u64,
    spawn_count: u64,
}

impl WarmRunner {
    /// Creates a new unspawned [`WarmRunner`] rooted at `project_dir`.
    pub fn new(project_dir: &Path) -> Self {
        Self {
            project_dir: resolve_abs_dir(project_dir),
            launcher: WarmRunnerLauncher::TsRunner,
            active: None,
            next_request_id: 1,
            spawn_count: 0,
        }
    }

    /// Creates a [`WarmRunner`] backed by an explicit custom daemon command.
    pub fn with_custom_command(
        project_dir: &Path,
        program: impl Into<String>,
        args: Vec<String>,
        envs: Vec<(String, String)>,
    ) -> Self {
        Self {
            project_dir: resolve_abs_dir(project_dir),
            launcher: WarmRunnerLauncher::Custom {
                program: program.into(),
                args,
                envs,
            },
            active: None,
            next_request_id: 1,
            spawn_count: 0,
        }
    }

    /// Returns the number of daemon child spawns performed by this [`WarmRunner`].
    pub fn spawn_count(&self) -> u64 {
        self.spawn_count
    }

    /// Returns the OS PID of the currently tracked daemon child process, if any.
    pub fn child_pid(&self) -> Option<u32> {
        self.active.as_ref().and_then(WarmRunnerProcess::child_pid)
    }

    /// Returns `true` when a live daemon child process is currently active.
    pub fn is_warm(&mut self) -> bool {
        let exited = self
            .active
            .as_mut()
            .is_some_and(WarmRunnerProcess::has_exited);
        if exited {
            self.shutdown();
        }
        self.active.is_some()
    }

    /// Sends a single NDJSON build request to the persistent TS runner daemon, lazily spawning
    /// it on first use and automatically respawning once if the child crashes or closes `stdout`.
    pub fn build(&mut self, base_req: &WarmBuildRequest) -> Result<WarmBuildResponse> {
        let mut req = base_req.clone();
        if req.id.is_none() {
            let id = self.next_request_id;
            self.next_request_id = self.next_request_id.saturating_add(1);
            req.id = Some(id);
        }
        if req.root_dir.is_none() {
            req.root_dir = Some(self.project_dir.to_string_lossy().into_owned());
        }

        match self.attempt_once(&req) {
            Ok(resp) => Ok(resp),
            Err(WarmAttemptError::BuildFailed(err)) => Err(err),
            Err(WarmAttemptError::Transport(first_err)) => {
                self.shutdown();
                if base_req.id.is_none() {
                    let retry_id = self.next_request_id;
                    self.next_request_id = self.next_request_id.saturating_add(1);
                    req.id = Some(retry_id);
                }
                match self.attempt_once(&req) {
                    Ok(resp) => Ok(resp),
                    Err(WarmAttemptError::BuildFailed(err)) => Err(err),
                    Err(WarmAttemptError::Transport(retry_err)) => {
                        self.shutdown();
                        Err(retry_err.context(format!(
                            "warm TS runner failed after crash-restart retry (initial failure: {first_err})"
                        )))
                    }
                }
            }
        }
    }

    /// Runs TSX-to-Rust codegen over the persistent warm daemon.
    pub fn run_codegen(&mut self, abs_config: &Path, devtools: bool) -> Result<()> {
        self.run_codegen_with_mode(abs_config, devtools, false)
    }

    /// Runs TSX-to-Rust codegen over the persistent warm daemon with optional `release` mode.
    pub fn run_codegen_with_mode(
        &mut self,
        abs_config: &Path,
        devtools: bool,
        release: bool,
    ) -> Result<()> {
        self.build(&WarmBuildRequest {
            id: None,
            root_dir: Some(self.project_dir.to_string_lossy().into_owned()),
            config: Some(abs_config.to_string_lossy().into_owned()),
            devtools,
            codemap_out: None,
            release,
        })
        .map(|_| ())
    }

    /// Runs TSX-to-Rust codegen for a resolved engine configuration over the persistent warm daemon.
    pub fn run_codegen_for_config(
        &mut self,
        abs_config: &Path,
        raw_config: Option<&DrakiConfig>,
        resolved_config: Option<&DrakiConfig>,
        devtools: bool,
    ) -> Result<()> {
        self.run_codegen_for_config_with_mode(
            abs_config,
            raw_config,
            resolved_config,
            devtools,
            false,
        )
    }

    /// Same as [`WarmRunner::run_codegen_for_config`], forwarding `release` mode per request.
    pub fn run_codegen_for_config_with_mode(
        &mut self,
        abs_config: &Path,
        raw_config: Option<&DrakiConfig>,
        resolved_config: Option<&DrakiConfig>,
        devtools: bool,
        release: bool,
    ) -> Result<()> {
        let prepared = prepare_resolved_codegen_config(
            &self.project_dir,
            abs_config,
            raw_config,
            resolved_config,
        )?;
        self.run_codegen_with_mode(prepared.path(), devtools, release)
    }

    /// Gracefully closes `stdin` (allowing clean daemon EOF exit) and terminates/reaps the child
    /// process tree (including any surviving grandchildren in its process group or Windows Job
    /// Object) if any members outlive the leader or exceed the shutdown grace window.
    pub fn shutdown(&mut self) {
        let Some(mut proc) = self.active.take() else {
            return;
        };
        proc.shutdown(WARM_RUNNER_EOF_GRACE);
    }

    fn spawn_daemon(&mut self) -> Result<()> {
        self.shutdown();
        let (program, mut args, extra_envs) = match &self.launcher {
            WarmRunnerLauncher::TsRunner => {
                let (_, program, mut base_args) = resolve_ts_runner_command(&self.project_dir)?;
                base_args.push("--daemon".to_string());
                (
                    program,
                    base_args,
                    vec![("DRAKI_RUNNER_DAEMON".to_string(), "1".to_string())],
                )
            }
            WarmRunnerLauncher::Custom {
                program,
                args,
                envs,
            } => (program.clone(), args.clone(), envs.clone()),
        };

        let mut cmd = Command::new(&program);
        cmd.args(&args)
            .current_dir(&self.project_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        for (key, value) in &extra_envs {
            cmd.env(key, value);
        }

        let mut tree = WarmChildTree::spawn(&mut cmd).map_err(|err| {
            let joined_args = std::mem::take(&mut args);
            format_program_spawn_error(
                &program,
                &joined_args,
                &self.project_dir,
                err,
                "failed to spawn warm TS runner",
            )
        })?;

        let (stdin, stdout) = tree.take_stdio()?;

        self.spawn_count = self.spawn_count.saturating_add(1);
        self.active = Some(WarmRunnerProcess {
            tree,
            stdin: Some(stdin),
            stdout: BufReader::new(stdout),
            line_buf: String::new(),
        });
        Ok(())
    }

    fn attempt_once(
        &mut self,
        req: &WarmBuildRequest,
    ) -> std::result::Result<WarmBuildResponse, WarmAttemptError> {
        if !self.is_warm() {
            self.spawn_daemon().map_err(WarmAttemptError::Transport)?;
        }

        let payload = encode_warm_build_request(req).map_err(WarmAttemptError::BuildFailed)?;
        let proc = self.active.as_mut().ok_or_else(|| {
            WarmAttemptError::Transport(anyhow::anyhow!(
                "warm TS runner process unavailable after daemon spawn"
            ))
        })?;

        let stdin = proc.stdin.as_mut().ok_or_else(|| {
            WarmAttemptError::Transport(anyhow::anyhow!("warm TS runner stdin is closed"))
        })?;
        stdin
            .write_all(payload.as_bytes())
            .and_then(|()| stdin.flush())
            .context("failed to write NDJSON build request to warm TS runner")
            .map_err(WarmAttemptError::Transport)?;

        loop {
            proc.line_buf.clear();
            let bytes_read = proc
                .stdout
                .read_line(&mut proc.line_buf)
                .context("failed to read NDJSON response from warm TS runner")
                .map_err(WarmAttemptError::Transport)?;
            if bytes_read == 0 {
                let exit_detail = proc.peek_exit_detail();
                return Err(WarmAttemptError::Transport(anyhow::anyhow!(
                    "warm TS runner closed stdout unexpectedly{exit_detail}"
                )));
            }
            if !proc.line_buf.trim().is_empty() {
                break;
            }
        }

        let resp =
            parse_warm_build_response(&proc.line_buf).map_err(WarmAttemptError::Transport)?;
        if req.id.is_some() && resp.id != req.id {
            return Err(WarmAttemptError::Transport(anyhow::anyhow!(
                "warm TS runner response id mismatch: expected {:?}, got {:?}",
                req.id,
                resp.id
            )));
        }

        if !resp.ok {
            let err_msg = resp
                .error
                .unwrap_or_else(|| "Draki TSX runner build failed".to_string());
            return Err(WarmAttemptError::BuildFailed(anyhow::anyhow!("{err_msg}")));
        }

        Ok(resp)
    }
}

impl Drop for WarmRunner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnixChildPoll {
    Running,
    ExitedUnreaped {
        code: libc::c_int,
        status: libc::c_int,
    },
    ExitedAndReaped,
}

#[cfg(unix)]
fn positive_pgid(pid: u32) -> Option<libc::pid_t> {
    let pgid = libc::pid_t::try_from(pid).ok()?;
    // Guard against 0 (caller's process group) and 1 (-1 signals every user process).
    (pgid > 1).then_some(pgid)
}

#[cfg(unix)]
fn process_group_has_members(pgid: libc::pid_t) -> bool {
    // SAFETY: `positive_pgid` guarantees `pgid > 1`, so `-pgid <= -2` probes only the
    // dedicated child process group with signal 0 (existence check).
    unsafe { libc::kill(-pgid, 0) == 0 }
}

#[cfg(unix)]
fn signal_process_group(pgid: libc::pid_t, signal: libc::c_int) {
    // SAFETY: `positive_pgid` guarantees `pgid > 1`, so `-pgid <= -2` never equals
    // 0 (caller's process group) or -1 (all user processes).
    unsafe {
        libc::kill(-pgid, signal);
    }
}

#[cfg(unix)]
fn poll_unix_child_unreaped(child: &mut Child) -> UnixChildPoll {
    let child_id = child.id();
    let Some(raw_pid) = positive_pgid(child_id) else {
        return if matches!(child.try_wait(), Ok(None)) {
            UnixChildPoll::Running
        } else {
            UnixChildPoll::ExitedAndReaped
        };
    };

    loop {
        // SAFETY: `siginfo_t` is plain C POD where all-zero bits indicate no reported child event.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: `waitid(P_PID, ..., WEXITED | WNOHANG | WNOWAIT)` checks whether `raw_pid` has
        // terminated without reaping it, keeping `pgid == raw_pid` pinned in the kernel table.
        let rc = unsafe {
            libc::waitid(
                libc::P_PID,
                child_id as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if rc == 0 {
            // SAFETY: `waitid` returned 0 on zero-initialized `siginfo_t`; `si_pid`/`si_status`
            // access the initialized `SIGCHLD` union fields when `si_signo == SIGCHLD`.
            let exited_pid = unsafe { info.si_pid() };
            if info.si_signo == libc::SIGCHLD && exited_pid == raw_pid {
                let status = unsafe { info.si_status() };
                return UnixChildPoll::ExitedUnreaped {
                    code: info.si_code,
                    status,
                };
            }
            return UnixChildPoll::Running;
        }
        if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return if matches!(child.try_wait(), Ok(None)) {
            UnixChildPoll::Running
        } else {
            UnixChildPoll::ExitedAndReaped
        };
    }
}

#[cfg(unix)]
fn shutdown_warm_runner_unix(child: &mut Child, eof_grace: Duration) {
    const POLL_STEP: Duration = Duration::from_millis(5);
    const TERM_GRACE: Duration = Duration::from_millis(50);
    const KILL_REAP_WAIT: Duration = Duration::from_millis(500);

    let deadline = Instant::now() + eof_grace;
    let mut reaped = false;
    loop {
        match poll_unix_child_unreaped(child) {
            UnixChildPoll::ExitedUnreaped { .. } => break,
            UnixChildPoll::ExitedAndReaped => {
                reaped = true;
                break;
            }
            UnixChildPoll::Running => {}
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(POLL_STEP));
    }

    let Some(pgid) = positive_pgid(child.id()) else {
        if !reaped && !matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
            let _ = child.kill();
            let _ = child.wait();
        }
        return;
    };

    // Signal `-pgid` BEFORE reaping `child`: while `reaped == false` (both `Running` after
    // `eof_grace` and `ExitedUnreaped` zombie after clean EOF or crash), POSIX pins `pgid` in the
    // kernel process table so surviving grandchild workers receive SIGTERM without PID-reuse risk.
    if !reaped || process_group_has_members(pgid) {
        signal_process_group(pgid, libc::SIGTERM);
    }

    if !reaped && matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
        reaped = true;
    }
    if reaped && !process_group_has_members(pgid) {
        return;
    }

    let term_deadline = Instant::now() + TERM_GRACE;
    loop {
        if !reaped && matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
            reaped = true;
        }
        if reaped && !process_group_has_members(pgid) {
            return;
        }
        let remaining = term_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(POLL_STEP));
    }

    if !reaped || process_group_has_members(pgid) {
        signal_process_group(pgid, libc::SIGKILL);
    }
    if !reaped {
        let _ = child.kill();
        let _ = child.wait();
    }

    let kill_deadline = Instant::now() + KILL_REAP_WAIT;
    while process_group_has_members(pgid) {
        let remaining = kill_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(POLL_STEP));
    }
}

#[cfg(windows)]
mod windows_job {
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle as _, RawHandle};
    use std::process::Child;
    use std::ptr;
    use std::time::{Duration, Instant};

    type Bool = i32;
    type Dword = u32;
    type Uint = u32;

    const JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION_CLASS: i32 = 1;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: Dword = 0x0000_2000;

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicAccountingInformation {
        total_user_time: i64,
        total_kernel_time: i64,
        this_period_total_user_time: i64,
        this_period_total_kernel_time: i64,
        total_page_fault_count: Dword,
        total_processes: Dword,
        active_processes: Dword,
        total_terminated_processes: Dword,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: Dword,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: Dword,
        affinity: usize,
        priority_class: Dword,
        scheduling_class: Dword,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    unsafe extern "system" {
        fn CreateJobObjectW(job_attributes: *mut c_void, name: *const u16) -> RawHandle;
        fn SetInformationJobObject(
            job: RawHandle,
            info_class: i32,
            info: *const c_void,
            info_len: Dword,
        ) -> Bool;
        fn QueryInformationJobObject(
            job: RawHandle,
            info_class: i32,
            info: *mut c_void,
            info_len: Dword,
            return_len: *mut Dword,
        ) -> Bool;
        fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> Bool;
        fn TerminateJobObject(job: RawHandle, exit_code: Uint) -> Bool;
        fn CloseHandle(object: RawHandle) -> Bool;
    }

    pub(super) struct WindowsJobObject {
        handle: RawHandle,
    }

    // SAFETY: Win32 job object kernel handles are process-wide handles safe to transfer across threads.
    unsafe impl Send for WindowsJobObject {}
    // SAFETY: Win32 job object kernel operations are synchronized by the NT kernel.
    unsafe impl Sync for WindowsJobObject {}

    impl WindowsJobObject {
        pub(super) fn attach(child: &Child) -> Option<Self> {
            // SAFETY: Anonymous uninheritable job object creation has no pointer preconditions.
            let handle = unsafe { CreateJobObjectW(ptr::null_mut(), ptr::null()) };
            if handle.is_null() {
                return None;
            }
            let job = Self { handle };

            let mut limits = JobObjectExtendedLimitInformation::default();
            limits.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let info_len =
                Dword::try_from(std::mem::size_of::<JobObjectExtendedLimitInformation>()).ok()?;

            // SAFETY: `job.handle` is a valid job handle and `limits` points to `info_len` bytes.
            let configured = unsafe {
                SetInformationJobObject(
                    job.handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&raw const limits).cast::<c_void>(),
                    info_len,
                )
            };
            if configured == 0 {
                return None;
            }

            // SAFETY: `job.handle` and `child.as_raw_handle()` are valid Win32 kernel handles.
            let assigned = unsafe { AssignProcessToJobObject(job.handle, child.as_raw_handle()) };
            if assigned == 0 {
                return None;
            }

            Some(job)
        }

        fn active_processes(&self) -> Option<Dword> {
            let mut info = JobObjectBasicAccountingInformation::default();
            let info_len =
                Dword::try_from(std::mem::size_of::<JobObjectBasicAccountingInformation>()).ok()?;
            // SAFETY: `self.handle` is valid and `info` has exact byte length `info_len`.
            let ok = unsafe {
                QueryInformationJobObject(
                    self.handle,
                    JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION_CLASS,
                    (&raw mut info).cast::<c_void>(),
                    info_len,
                    ptr::null_mut(),
                )
            };
            (ok != 0).then_some(info.active_processes)
        }

        pub(super) fn terminate_and_wait(self, drain_timeout: Duration) {
            const POLL_STEP: Duration = Duration::from_millis(5);
            if self.active_processes() == Some(0) {
                return;
            }
            // SAFETY: `self.handle` is a valid job handle owned by `self`.
            unsafe {
                TerminateJobObject(self.handle, 1);
            }
            let deadline = Instant::now() + drain_timeout;
            while self.active_processes().is_some_and(|count| count > 0) {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                std::thread::sleep(remaining.min(POLL_STEP));
            }
        }
    }

    impl Drop for WindowsJobObject {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: `self.handle` is owned exclusively by `WindowsJobObject` and closed once.
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = ptr::null_mut();
            }
        }
    }
}

#[cfg(windows)]
fn shutdown_warm_runner_windows(
    child: &mut Child,
    job: Option<windows_job::WindowsJobObject>,
    eof_grace: Duration,
) {
    const POLL_STEP: Duration = Duration::from_millis(5);
    const KILL_REAP_WAIT: Duration = Duration::from_millis(500);

    let deadline = Instant::now() + eof_grace;
    let mut reaped = false;
    loop {
        if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
            reaped = true;
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(POLL_STEP));
    }

    // Always terminate the Windows Job Object (or fallback `taskkill /F /T`) even when the
    // direct leader exited cleanly on stdin EOF or crashed, so surviving grandchildren are reaped.
    if let Some(job) = job {
        job.terminate_and_wait(KILL_REAP_WAIT);
    } else {
        let pid = child.id();
        if pid > 0 {
            let _ = Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    if !reaped && !matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(not(any(unix, windows)))]
fn shutdown_warm_runner_fallback(child: &mut Child, eof_grace: Duration) {
    const POLL_STEP: Duration = Duration::from_millis(5);

    let deadline = Instant::now() + eof_grace;
    loop {
        if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
            return;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(POLL_STEP));
    }

    let _ = child.kill();
    let _ = child.wait();
}

/// Executes a `cargo` subcommand (`build`, `run`, `add`, etc.) inside `project_dir`.
pub fn run_cargo(project_dir: &Path, args: &[String]) -> Result<()> {
    run_cargo_with_env(project_dir, args, &[])
}

/// Executes a `cargo` subcommand inside `project_dir` with extra environment variables.
pub fn run_cargo_with_env(
    project_dir: &Path,
    args: &[String],
    envs: &[(String, String)],
) -> Result<()> {
    let status = build_cargo_command(project_dir, args, envs)
        .status()
        .map_err(|err| {
            format_program_spawn_error("cargo", args, project_dir, err, "failed to execute")
        })?;

    if !status.success() {
        bail!("`cargo {}` failed with status {status}", args.join(" "));
    }
    Ok(())
}

/// Spawns `cmd` in its own process group (on Unix) so the full process tree can be
/// terminated cleanly without leaving orphaned grandchildren behind.
pub fn spawn_in_process_group(cmd: &mut Command) -> std::io::Result<Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        cmd.process_group(0);
    }
    cmd.spawn()
}

/// Spawns a `cargo` child process inside `project_dir` with extra environment variables.
pub fn spawn_cargo_with_env(
    project_dir: &Path,
    args: &[String],
    envs: &[(String, String)],
) -> Result<Child> {
    build_cargo_command(project_dir, args, envs)
        .spawn()
        .map_err(|err| {
            format_program_spawn_error("cargo", args, project_dir, err, "failed to spawn")
        })
}

/// Spawns a `cargo` child process inside `project_dir` in its own process group
/// with extra environment variables.
pub fn spawn_cargo_in_process_group_with_env(
    project_dir: &Path,
    args: &[String],
    envs: &[(String, String)],
) -> Result<Child> {
    let mut cmd = build_cargo_command(project_dir, args, envs);
    spawn_in_process_group(&mut cmd).map_err(|err| {
        format_program_spawn_error("cargo", args, project_dir, err, "failed to spawn")
    })
}

pub(crate) fn build_cargo_command(
    project_dir: &Path,
    args: &[String],
    envs: &[(String, String)],
) -> Command {
    let mut cmd = Command::new("cargo");
    cmd.args(args).current_dir(project_dir);
    if envs
        .iter()
        .any(|(key, _)| key == CARGO_ENCODED_RUSTFLAGS_ENV)
    {
        cmd.env_remove(RUSTFLAGS_ENV);
    }
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd
}

/// Executes a sequence of planned `cargo add` actions (or prints them when `dry_run` is true).
pub fn apply_cargo_actions(
    project_dir: &Path,
    actions: &[CargoAddAction],
    dry_run: bool,
) -> Result<()> {
    for action in actions {
        let args = action.to_cargo_args();
        if dry_run {
            println!("[dry-run] cargo {}", args.join(" "));
        } else {
            println!("Running: cargo {}", args.join(" "));
            run_cargo(project_dir, &args)?;
        }
    }
    Ok(())
}

/// Strips the Windows extended-length verbatim prefix (`\\?\` or `\\?\UNC\`) returned by
/// `std::fs::canonicalize`, because external tools such as Node.js (`fs.realpathSync`),
/// `cmd.exe` batch wrappers (`tsx.cmd`), and `makensis` reject `\\?\D:\...` paths.
pub(crate) fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path;
    };
    if raw
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\UNC\"))
    {
        return PathBuf::from(format!(r"\\{}", &raw[8..]));
    }
    if let Some(drive_rest) = raw.strip_prefix(r"\\?\") {
        let bytes = drive_rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return PathBuf::from(drive_rest);
        }
    }
    path
}

/// Canonicalizes `path` and strips any Windows verbatim path prefix.
pub(crate) fn canonicalize_clean(path: &Path) -> std::io::Result<PathBuf> {
    fs::canonicalize(path).map(strip_windows_verbatim_prefix)
}

/// Resolves `path` to an absolute path, canonicalizing it if it already exists on disk.
pub(crate) fn resolve_abs_path(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        return Ok(strip_windows_verbatim_prefix(path.to_path_buf()));
    }
    if let Ok(canon) = canonicalize_clean(path) {
        return Ok(canon);
    }
    let cwd = std::env::current_dir().context("failed to read current working directory")?;
    Ok(strip_windows_verbatim_prefix(cwd.join(path)))
}

pub(crate) fn resolve_abs_dir(dir: &Path) -> PathBuf {
    canonicalize_clean(dir).unwrap_or_else(|_| {
        let raw = if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(dir))
                .unwrap_or_else(|_| dir.to_path_buf())
        };
        strip_windows_verbatim_prefix(raw)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn build_codegen_runner_args_omits_devtools_when_disabled() {
        let args = build_codegen_runner_args(Path::new("/proj/draki.json"), false);
        assert_eq!(args, vec!["build", "--config", "/proj/draki.json"]);
    }

    #[test]
    fn build_codegen_runner_args_appends_devtools_when_enabled() {
        let args = build_codegen_runner_args(Path::new("/my proj/app dir/draki.json"), true);
        assert_eq!(
            args,
            vec![
                "build",
                "--config",
                "/my proj/app dir/draki.json",
                "--devtools"
            ]
        );
    }

    #[test]
    fn build_cargo_command_sets_dir_args_and_envs() {
        let args = vec![
            "run".to_string(),
            "--features".to_string(),
            "iced/debug".to_string(),
        ];
        let envs = vec![
            ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
            (
                "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                "ipc:///tmp/draki.sock".to_string(),
            ),
        ];
        let cmd = build_cargo_command(Path::new("/proj"), &args, &envs);

        assert_eq!(cmd.get_program(), "cargo");
        assert_eq!(cmd.get_current_dir(), Some(Path::new("/proj")));
        let actual_args: Vec<&str> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(actual_args, vec!["run", "--features", "iced/debug"]);

        let actual_envs: BTreeMap<_, _> = cmd
            .get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.and_then(|s| s.to_str())))
            .collect();
        assert_eq!(actual_envs.get("DRAKI_DEVTOOLS"), Some(&Some("1")));
        assert_eq!(
            actual_envs.get("DRAKI_DEVTOOLS_ENDPOINT"),
            Some(&Some("ipc:///tmp/draki.sock"))
        );
        assert_eq!(actual_envs.len(), 2);

        let engine_env = vec![build_engine_cfg_env(
            Engine::Iced,
            &AmbientRustflags {
                encoded: None,
                rustflags: Some("-D warnings".to_string()),
            },
        )];
        let cfg_cmd = build_cargo_command(Path::new("/proj"), &args, &engine_env);
        let cfg_envs: BTreeMap<_, _> = cfg_cmd
            .get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.and_then(|s| s.to_str())))
            .collect();
        assert_eq!(cfg_envs.len(), 2);
        assert_eq!(
            cfg_envs.get("CARGO_ENCODED_RUSTFLAGS"),
            Some(&Some(engine_env[0].1.as_str()))
        );
        assert_eq!(cfg_envs.get("RUSTFLAGS"), Some(&None));
    }

    #[test]
    fn cargo_compiles_engine_kv_and_bare_cfg_with_check_cfg_and_user_rustflags() {
        let tmp = tempfile::tempdir().expect("create temp crate dir");
        let target_dir = tmp.path().join("target");
        fs::write(
            tmp.path().join("Cargo.toml"),
            r#"[workspace]

[package]
name = "engine-cfg-e2e"
version = "0.1.0"
edition = "2024"
"#,
        )
        .unwrap();
        fs::create_dir_all(tmp.path().join("src")).unwrap();
        fs::write(
            tmp.path().join("src/main.rs"),
            r#"#![deny(unexpected_cfgs)]

fn main() {
    #[cfg(engine = "iced")]
    let kv = "iced";
    #[cfg(engine = "gpui")]
    let kv = "gpui";

    #[cfg(iced)]
    let bare = "iced";
    #[cfg(gpui)]
    let bare = "gpui";

    #[cfg(user_extra)]
    let extra = "yes";
    #[cfg(not(user_extra))]
    let extra = "no";

    assert_eq!(kv == "iced", cfg!(engine = "iced"));
    assert_eq!(bare == "iced", cfg!(iced));
    assert_eq!(kv == "gpui", cfg!(engine = "gpui"));
    assert_eq!(bare == "gpui", cfg!(gpui));

    println!("{kv}:{bare}:{extra}");
}
"#,
        )
        .unwrap();

        let run_isolated = |args: &[String], envs: &[(String, String)]| {
            let mut cmd = build_cargo_command(tmp.path(), args, envs);
            cmd.env("CARGO_TARGET_DIR", &target_dir)
                .env("CARGO_INCREMENTAL", "0")
                .env_remove("CARGO_BUILD_TARGET");
            cmd.output().expect("run isolated cargo")
        };

        let run_args = vec!["run".to_string(), "--quiet".to_string()];

        // 1. Iced + merged ambient RUSTFLAGS
        let iced_env = vec![build_engine_cfg_env(
            Engine::Iced,
            &AmbientRustflags {
                encoded: None,
                rustflags: Some("--cfg user_extra --check-cfg cfg(user_extra)".to_string()),
            },
        )];
        let iced_out = run_isolated(&run_args, &iced_env);
        assert!(
            iced_out.status.success(),
            "iced build failed: {}",
            String::from_utf8_lossy(&iced_out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&iced_out.stdout).trim(),
            "iced:iced:yes"
        );

        // 2. Switching to GPUI via ambient CARGO_ENCODED_RUSTFLAGS from previous Iced run.
        // Passing an invalid rustc flag in `rustflags` proves CARGO_ENCODED_RUSTFLAGS takes
        // precedence (leaking `rustflags` would fail rustc immediately).
        let gpui_env = vec![build_engine_cfg_env(
            Engine::Gpui,
            &AmbientRustflags {
                encoded: Some(iced_env[0].1.clone()),
                rustflags: Some("--not-a-valid-rustc-flag-must-be-ignored".to_string()),
            },
        )];
        let gpui_out = run_isolated(&run_args, &gpui_env);
        assert!(
            gpui_out.status.success(),
            "gpui build failed: {}",
            String::from_utf8_lossy(&gpui_out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&gpui_out.stdout).trim(),
            "gpui:gpui:yes"
        );

        // 2b. Switching back from GPUI to Iced via ambient CARGO_ENCODED_RUSTFLAGS.
        let iced_back_env = vec![build_engine_cfg_env(
            Engine::Iced,
            &AmbientRustflags {
                encoded: Some(gpui_env[0].1.clone()),
                rustflags: Some("--not-a-valid-rustc-flag-must-be-ignored".to_string()),
            },
        )];
        let iced_back_out = run_isolated(&run_args, &iced_back_env);
        assert!(
            iced_back_out.status.success(),
            "iced switch-back build failed: {}",
            String::from_utf8_lossy(&iced_back_out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&iced_back_out.stdout).trim(),
            "iced:iced:yes"
        );

        // 3. Unknown engine value still caught by `--check-cfg` under `#![deny(unexpected_cfgs)]`.
        fs::write(
            tmp.path().join("src/main.rs"),
            r#"#![deny(unexpected_cfgs)]
fn main() {
    #[cfg(engine = "gtk")]
    println!("bogus");
}
"#,
        )
        .unwrap();
        let check_args = vec!["check".to_string()];
        let bad_env = vec![build_engine_cfg_env(
            Engine::Iced,
            &AmbientRustflags::default(),
        )];
        let bad_out = run_isolated(&check_args, &bad_env);
        assert!(
            !bad_out.status.success(),
            "unknown engine cfg value must be rejected by unexpected_cfgs"
        );
        let bad_stderr = String::from_utf8_lossy(&bad_out.stderr);
        assert!(
            bad_stderr.contains("unexpected_cfgs")
                && bad_stderr.contains("gtk")
                && bad_stderr.contains("engine"),
            "expected unexpected_cfgs diagnostic for engine=\"gtk\", got: {bad_stderr}"
        );

        // Removed legacy `tui` cfg must also be rejected under `#![deny(unexpected_cfgs)]`.
        fs::write(
            tmp.path().join("src/main.rs"),
            r#"#![deny(unexpected_cfgs)]
fn main() {
    #[cfg(engine = "tui")]
    println!("removed-kv");
    #[cfg(tui)]
    println!("removed-bare");
}
"#,
        )
        .unwrap();
        let tui_out = run_isolated(&check_args, &bad_env);
        assert!(
            !tui_out.status.success(),
            "removed `tui` cfg must be rejected by unexpected_cfgs"
        );
        let tui_stderr = String::from_utf8_lossy(&tui_out.stderr);
        assert!(
            tui_stderr.contains("unexpected_cfgs") && tui_stderr.contains("tui"),
            "expected unexpected_cfgs diagnostic for removed tui cfg, got: {tui_stderr}"
        );
    }

    #[test]
    fn strip_windows_verbatim_prefix_normalizes_drive_and_unc_paths() {
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(
                r"\\?\D:\a\draki\draki\examples\profile-demo\draki.json"
            )),
            PathBuf::from(r"D:\a\draki\draki\examples\profile-demo\draki.json")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"\\?\UNC\fileserver\share\draki.json")),
            PathBuf::from(r"\\fileserver\share\draki.json")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"\\?\unc\fileserver\share\draki.json")),
            PathBuf::from(r"\\fileserver\share\draki.json")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"\\?\Volume{1234}\draki.json")),
            PathBuf::from(r"\\?\Volume{1234}\draki.json")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from(r"C:\dev\draki\draki.json")),
            PathBuf::from(r"C:\dev\draki\draki.json")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(PathBuf::from("/workspace/draki/draki.json")),
            PathBuf::from("/workspace/draki/draki.json")
        );
    }

    #[test]
    fn prepare_resolved_codegen_config_reuses_single_engine_and_materializes_multi_engine_with_raii_cleanup()
     {
        let tmp = tempfile::tempdir().expect("create temp project dir");
        let config_path = tmp.path().join("draki.json");
        fs::write(&config_path, r#"{"engine": "iced"}"#).unwrap();

        let single_raw = DrakiConfig::load(&config_path).unwrap();
        let single_resolved = single_raw.resolve_for_engine(None).unwrap();
        {
            let reused = prepare_resolved_codegen_config(
                tmp.path(),
                &config_path,
                Some(&single_raw),
                Some(&single_resolved),
            )
            .expect("single-engine config without override reuses original file");
            assert!(!reused.is_materialized());
            assert_eq!(reused.path(), config_path.as_path());
        }
        assert!(
            config_path.is_file(),
            "Drop of non-materialized guard must never delete user draki.json"
        );

        let ts_path = tmp.path().join("draki.config.ts");
        fs::write(&ts_path, "export default {};").unwrap();
        {
            let ts_reused = prepare_resolved_codegen_config(tmp.path(), &ts_path, None, None)
                .expect("legacy config path reuses original file");
            assert!(!ts_reused.is_materialized());
            assert_eq!(ts_reused.path(), ts_path.as_path());
        }
        assert!(
            ts_path.is_file(),
            "Drop must preserve legacy draki.config.ts"
        );

        // CLI `--engine gpui` override on single-engine config materializes a watcher-ignored JSON config.
        let cli_overridden = single_raw.resolve_for_engine(Some(Engine::Gpui)).unwrap();
        let materialized_path = {
            let guard = prepare_resolved_codegen_config(
                tmp.path(),
                &config_path,
                Some(&single_raw),
                Some(&cli_overridden),
            )
            .expect("CLI engine override materializes resolved config");
            assert!(guard.is_materialized());
            assert_eq!(
                guard.path().parent(),
                Some(resolve_abs_dir(tmp.path()).as_path())
            );
            let file_name = guard
                .path()
                .file_name()
                .and_then(|s| s.to_str())
                .expect("UTF-8 materialized filename");
            assert!(
                file_name.starts_with(".draki.resolved.gpui.") && file_name.ends_with(".json"),
                "unexpected materialized filename: {file_name}"
            );
            assert!(
                !crate::dev::is_watched_source_path(guard.path()),
                "materialized config must be ignored by `draki dev` watcher to prevent rebuild loops"
            );
            let parsed_json: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(guard.path()).unwrap()).unwrap();
            assert_eq!(parsed_json["engine"], "gpui");
            assert!(parsed_json.get("targets").is_none());
            assert!(parsed_json.get("bundle").is_none());
            guard.path().to_path_buf()
        };
        assert!(
            !materialized_path.exists(),
            "Drop must clean up materialized config {}",
            materialized_path.display()
        );

        // Multi-engine config materializes isolated single-engine configs omitting targets and bundle.
        let multi_raw = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "plugins": ["screenshot", "mdx"],
                "bundle": {
                    "identifier": "dev.acme.multi",
                    "productName": "Multi"
                },
                "targets": {
                    "iced": { "outDir": "./src/gen/iced" },
                    "gpui": {
                        "outDir": "./src/gen/gpui",
                        "plugins": ["mdx"]
                    }
                }
            }"#,
            &config_path,
        )
        .unwrap();

        let iced_resolved = multi_raw.resolve_for_engine(Some(Engine::Iced)).unwrap();
        let iced_path = {
            let iced_guard = prepare_resolved_codegen_config(
                tmp.path(),
                &config_path,
                Some(&multi_raw),
                Some(&iced_resolved),
            )
            .unwrap();
            assert!(iced_guard.is_materialized());
            let iced_json: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(iced_guard.path()).unwrap()).unwrap();
            assert_eq!(iced_json["engine"], "iced");
            assert_eq!(iced_json["outDir"], "./src/gen/iced");
            assert!(iced_json.get("targets").is_none());
            assert!(iced_json.get("bundle").is_none());
            iced_guard.path().to_path_buf()
        };
        assert!(
            !iced_path.exists(),
            "Drop must clean up iced materialized config"
        );

        let gpui_resolved = multi_raw.resolve_for_engine(Some(Engine::Gpui)).unwrap();
        let gpui_path = {
            let gpui_guard = prepare_resolved_codegen_config(
                tmp.path(),
                &config_path,
                Some(&multi_raw),
                Some(&gpui_resolved),
            )
            .unwrap();
            assert!(gpui_guard.is_materialized());
            let gpui_json: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(gpui_guard.path()).unwrap()).unwrap();
            assert_eq!(gpui_json["engine"], "gpui");
            assert_eq!(gpui_json["outDir"], "./src/gen/gpui");
            assert_eq!(gpui_json["plugins"], serde_json::json!(["mdx"]));
            gpui_guard.path().to_path_buf()
        };
        assert!(!gpui_path.exists());

        // Missing project_dir fails cleanly instead of panicking.
        let missing_dir = tmp.path().join("does-not-exist");
        let err = prepare_resolved_codegen_config(
            &missing_dir,
            &missing_dir.join("draki.json"),
            Some(&multi_raw),
            Some(&gpui_resolved),
        )
        .expect_err("materializing into non-existent project_dir must fail");
        assert!(
            err.to_string()
                .contains("failed to create resolved codegen config"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn find_runner_script_accepts_umbrella_package_and_workspace_copy() {
        let installed = tempfile::tempdir().expect("temp");
        let umbrella = installed.path().join("node_modules/draki/src");
        fs::create_dir_all(&umbrella).unwrap();
        let runner = umbrella.join("runner.ts");
        fs::write(&runner, "export {}\n").unwrap();
        assert_eq!(
            fs::canonicalize(find_runner_script(installed.path()).unwrap()).unwrap(),
            fs::canonicalize(&runner).unwrap()
        );

        let workspace = tempfile::tempdir().expect("temp");
        let workspace_runner_dir = workspace.path().join("packages/draki/src");
        fs::create_dir_all(&workspace_runner_dir).unwrap();
        let workspace_runner = workspace_runner_dir.join("runner.ts");
        fs::write(&workspace_runner, "export {}\n").unwrap();
        assert_eq!(
            fs::canonicalize(find_runner_script(workspace.path()).unwrap()).unwrap(),
            fs::canonicalize(&workspace_runner).unwrap()
        );

        let published = tempfile::tempdir().expect("temp");
        let dist_dir = published.path().join("node_modules/@draki/core/dist");
        fs::create_dir_all(&dist_dir).unwrap();
        let dist_runner = dist_dir.join("runner.js");
        fs::write(&dist_runner, "export {}\n").unwrap();
        assert_eq!(
            fs::canonicalize(find_runner_script(published.path()).unwrap()).unwrap(),
            fs::canonicalize(&dist_runner).unwrap()
        );

        assert!(build_codegen_runner_env(false).is_empty());
        assert_eq!(build_codegen_runner_env(true), vec![("DRAKI_RELEASE", "1")]);

        // Verify `run_codegen_with_mode(..., true)` actually forwards `DRAKI_RELEASE=1` to the JS runner.
        let env_probe_out = published.path().join("release_env.txt");
        fs::write(
            &dist_runner,
            "import { writeFileSync } from 'node:fs';\nwriteFileSync('release_env.txt', process.env.DRAKI_RELEASE ?? 'unset');\n",
        )
        .unwrap();
        let dummy_cfg = published.path().join("draki.json");
        fs::write(&dummy_cfg, "{}").unwrap();
        run_codegen_with_mode(published.path(), &dummy_cfg, true, true)
            .expect("release codegen invocation should succeed");
        assert_eq!(fs::read_to_string(&env_probe_out).unwrap(), "1");
    }

    #[test]
    fn warm_runner_ndjson_protocol_roundtrips_and_rejects_malformed_lines() {
        let minimal = WarmBuildRequest::default();
        let encoded_min = encode_warm_build_request(&minimal).expect("encode minimal request");
        assert_eq!(encoded_min, "{}\n");

        let full = WarmBuildRequest {
            id: Some(42),
            root_dir: Some("/workspace/demo".to_string()),
            config: Some("/workspace/demo/draki.json".to_string()),
            devtools: true,
            codemap_out: Some(".draki/gpui/demo.draki-codemap.json".to_string()),
            release: true,
        };
        let encoded_full = encode_warm_build_request(&full).expect("encode full request");
        assert!(encoded_full.ends_with('\n'));
        assert_eq!(encoded_full.matches('\n').count(), 1);
        let decoded_req: WarmBuildRequest =
            serde_json::from_str(encoded_full.trim()).expect("decode serialized request");
        assert_eq!(decoded_req, full);
        let raw_json: serde_json::Value = serde_json::from_str(encoded_full.trim()).unwrap();
        assert_eq!(raw_json["id"], 42);
        assert_eq!(raw_json["rootDir"], "/workspace/demo");
        assert_eq!(raw_json["config"], "/workspace/demo/draki.json");
        assert_eq!(raw_json["devtools"], true);
        assert_eq!(
            raw_json["codemapOut"],
            ".draki/gpui/demo.draki-codemap.json"
        );
        assert_eq!(raw_json["release"], true);

        let ok_resp = parse_warm_build_response(
            r#"{"ok":true,"id":42,"projectDir":"/workspace/demo","targets":["gpui"],"files":["src/generated/mod.rs"]}"#,
        )
        .expect("parse ok NDJSON response");
        assert!(ok_resp.ok);
        assert_eq!(ok_resp.id, Some(42));
        assert_eq!(ok_resp.project_dir.as_deref(), Some("/workspace/demo"));
        assert_eq!(ok_resp.targets, vec!["gpui"]);
        assert_eq!(ok_resp.files, vec!["src/generated/mod.rs"]);
        assert_eq!(ok_resp.error, None);

        let err_resp = parse_warm_build_response(
            r#"{"ok":false,"id":43,"error":"[StaticEvalError] broken JSX","kind":"StaticEvalError"}"#,
        )
        .expect("parse error NDJSON response");
        assert!(!err_resp.ok);
        assert_eq!(err_resp.id, Some(43));
        assert_eq!(
            err_resp.error.as_deref(),
            Some("[StaticEvalError] broken JSX")
        );
        assert_eq!(err_resp.kind.as_deref(), Some("StaticEvalError"));

        assert!(parse_warm_build_response("   \n").is_err());
        assert!(parse_warm_build_response("not valid json").is_err());
    }

    #[test]
    fn warm_runner_reuses_persistent_daemon_survives_eval_errors_and_cleans_up_on_drop() {
        let project = tempfile::tempdir().expect("temp project");
        let dist_dir = project.path().join("node_modules/@draki/core/dist");
        fs::create_dir_all(&dist_dir).unwrap();
        let dist_runner = dist_dir.join("runner.js");
        let cfg_path = project.path().join("draki.json");
        fs::write(&cfg_path, r#"{"engine":"iced"}"#).unwrap();

        fs::write(
            &dist_runner,
            r#"import { appendFileSync, writeFileSync } from "node:fs";
import * as readline from "node:readline";

if (!process.argv.includes("--daemon") && process.env.DRAKI_RUNNER_DAEMON !== "1") {
  process.stderr.write("expected daemon mode\n");
  process.exit(2);
}

appendFileSync("spawns.log", `${process.pid}\n`);
let inMemoryBuildCount = 0;

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  const trimmed = line.trim();
  if (!trimmed) continue;
  const req = JSON.parse(trimmed);
  inMemoryBuildCount += 1;
  process.stderr.write(`[mock-daemon] build #${inMemoryBuildCount}\n`);
  if (req.config && String(req.config).endsWith("fail-eval.json")) {
    process.stdout.write(JSON.stringify({
      ok: false,
      id: req.id,
      error: "[StaticEvalError] simulated TSX error",
      kind: "StaticEvalError",
    }) + "\n");
    continue;
  }
  writeFileSync("last_request.json", JSON.stringify({ req, inMemoryBuildCount }));
  process.stdout.write(JSON.stringify({
    ok: true,
    id: req.id,
    projectDir: req.rootDir,
    targets: ["iced"],
    files: [`build-${inMemoryBuildCount}.rs`],
  }) + "\n");
}
writeFileSync("clean_eof.txt", `eof:${inMemoryBuildCount}`);
"#,
        )
        .unwrap();

        let daemon_pid = {
            let mut warm = WarmRunner::new(project.path());
            assert_eq!(warm.spawn_count(), 0, "WarmRunner must spawn lazily");
            assert!(!warm.is_warm());

            // 1. First build spawns the daemon once.
            let resp1 = warm
                .build(&WarmBuildRequest {
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    devtools: true,
                    ..WarmBuildRequest::default()
                })
                .expect("first warm build succeeds");
            assert!(resp1.ok);
            assert_eq!(resp1.files, vec!["build-1.rs"]);
            assert_eq!(warm.spawn_count(), 1);
            assert!(warm.is_warm());
            let pid1 = warm.child_pid().expect("active daemon PID");

            // 2. Second build reuses the exact same daemon PID and preserves in-memory state.
            let resp2 = warm
                .build(&WarmBuildRequest {
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    devtools: true,
                    ..WarmBuildRequest::default()
                })
                .expect("second warm build reuses daemon");
            assert_eq!(resp2.files, vec!["build-2.rs"]);
            assert_eq!(warm.spawn_count(), 1);
            assert_eq!(warm.child_pid(), Some(pid1));

            // 3. Structured compile/eval failure returns Err WITHOUT restarting the warm daemon.
            let bad_cfg = project.path().join("fail-eval.json");
            let eval_err = warm
                .run_codegen(&bad_cfg, true)
                .expect_err("StaticEvalError must surface to caller");
            assert!(
                eval_err.to_string().contains("StaticEvalError"),
                "unexpected error: {eval_err}"
            );
            assert_eq!(
                warm.spawn_count(),
                1,
                "eval error must not kill or respawn warm daemon"
            );
            assert_eq!(warm.child_pid(), Some(pid1));

            // 4. Subsequent build succeeds immediately with in-memory counter = 4!
            let resp4 = warm
                .build(&WarmBuildRequest {
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    release: true,
                    ..WarmBuildRequest::default()
                })
                .expect("fourth warm build succeeds on still-warm daemon");
            assert_eq!(resp4.files, vec!["build-4.rs"]);
            assert_eq!(warm.spawn_count(), 1);

            pid1
        };

        let spawns = fs::read_to_string(project.path().join("spawns.log")).unwrap();
        assert_eq!(spawns.lines().count(), 1);
        assert!(daemon_pid > 0);
        assert_eq!(
            fs::read_to_string(project.path().join("clean_eof.txt")).unwrap(),
            "eof:4",
            "Drop must close stdin first so the warm daemon exits cleanly on EOF"
        );
    }

    #[test]
    fn warm_runner_recovers_from_id_mismatch_terminates_wedged_process_group_and_forwards_inline_asset_limit()
     {
        // 1. Windows PATH shim lookup prefers `.exe` > `.cmd` > `.bat` and ignores bare POSIX shims.
        let win_bins = tempfile::tempdir().expect("temp win bins");
        fs::write(win_bins.path().join("pnpm"), b"#!/bin/sh\n").unwrap();
        assert_eq!(
            find_windows_path_program_in_dirs("pnpm", [win_bins.path()]),
            None
        );
        let pnpm_cmd = win_bins.path().join("pnpm.cmd");
        fs::write(&pnpm_cmd, b"@echo off\r\n").unwrap();
        assert_eq!(
            find_windows_path_program_in_dirs("pnpm", [win_bins.path()]),
            Some(pnpm_cmd)
        );
        let node_exe = win_bins.path().join("node.exe");
        fs::write(&node_exe, b"MZ").unwrap();
        fs::write(win_bins.path().join("node.cmd"), b"@echo off\r\n").unwrap();
        assert_eq!(
            find_windows_path_program_in_dirs("node", [win_bins.path()]),
            Some(node_exe)
        );

        // 2. Materialized multi-engine codegen config forwards `bundle.inlineAssetMaxBytes` while
        //    omitting it for WASM-only targets.
        let cfg_dir = tempfile::tempdir().expect("temp cfg dir");
        let cfg_file = cfg_dir.path().join("draki.json");
        let multi_with_limit = DrakiConfig::parse_str(
            r#"{
                "engine": "iced",
                "bundle": { "inlineAssetMaxBytes": 16384 },
                "targets": {
                    "iced": { "outDir": "./src/gen/iced", "bundle": { "targets": ["wasm"] } },
                    "gpui": { "outDir": "./src/gen/gpui", "bundle": { "inlineAssetMaxBytes": 4096 } }
                }
            }"#,
            &cfg_file,
        )
        .unwrap();
        let gpui_res = multi_with_limit
            .resolve_for_engine(Some(Engine::Gpui))
            .unwrap();
        {
            let guard = prepare_resolved_codegen_config(
                cfg_dir.path(),
                &cfg_file,
                Some(&multi_with_limit),
                Some(&gpui_res),
            )
            .unwrap();
            let val: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(guard.path()).unwrap()).unwrap();
            assert_eq!(val["bundle"]["inlineAssetMaxBytes"], 4096);
        }
        let iced_wasm_res = multi_with_limit
            .resolve_for_engine(Some(Engine::Iced))
            .unwrap();
        {
            let guard = prepare_resolved_codegen_config(
                cfg_dir.path(),
                &cfg_file,
                Some(&multi_with_limit),
                Some(&iced_wasm_res),
            )
            .unwrap();
            let val: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(guard.path()).unwrap()).unwrap();
            assert!(
                val.get("bundle").is_none(),
                "WASM-only target must omit inlineAssetMaxBytes in materialized codegen JSON"
            );
        }

        // 2b. Structured & partial `devtools` options (`codemap`, `stripAbsPaths`),
        //     `bundle.inlineAssetMaxBytes` precedence over `bundle.targets = ["wasm"]`,
        //     explicit `targetPlatform`, and RAII cleanup on drop.
        let devtools_and_bundle = DrakiConfig::parse_str(
            r#"{
                "engine": "gpui",
                "devtools": {
                    "enabled": true,
                    "codemap": false,
                    "stripAbsPaths": false
                },
                "bundle": {
                    "targets": ["wasm"],
                    "inlineAssetMaxBytes": 8192
                }
            }"#,
            &cfg_file,
        )
        .unwrap();
        let single_gpui = devtools_and_bundle.resolve_for_engine(None).unwrap();
        let desktop_path = {
            let desktop_guard = prepare_resolved_codegen_config_for_target(
                cfg_dir.path(),
                &cfg_file,
                Some(&devtools_and_bundle),
                Some(&single_gpui),
                Some(TargetPlatform::Macos),
            )
            .unwrap();
            assert!(desktop_guard.is_materialized());
            let val: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(desktop_guard.path()).unwrap()).unwrap();
            assert_eq!(val["targetPlatform"], "macos");
            assert_eq!(
                val["devtools"],
                serde_json::json!({
                    "enabled": true,
                    "codemap": false,
                    "stripAbsPaths": false
                }),
                "structured devtools options must not be flattened to boolean"
            );
            assert_eq!(
                val["bundle"]["inlineAssetMaxBytes"], 8192,
                "explicit desktop targetPlatform must preserve inlineAssetMaxBytes even when bundle.targets lists wasm"
            );
            desktop_guard.path().to_path_buf()
        };
        assert!(
            !desktop_path.exists(),
            "Drop must delete materialized desktop config"
        );

        let wasm_path = {
            let wasm_guard = prepare_resolved_codegen_config_for_target(
                cfg_dir.path(),
                &cfg_file,
                Some(&devtools_and_bundle),
                Some(&single_gpui),
                Some(TargetPlatform::Wasm),
            )
            .unwrap();
            assert!(wasm_guard.is_materialized());
            let val: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(wasm_guard.path()).unwrap()).unwrap();
            assert_eq!(val["targetPlatform"], "wasm");
            assert!(
                val.get("bundle").is_none(),
                "explicit WASM targetPlatform must suppress desktop inlineAssetMaxBytes"
            );
            wasm_guard.path().to_path_buf()
        };
        assert!(
            !wasm_path.exists(),
            "Drop must delete materialized wasm config"
        );

        // Partial object omits unset optional keys (no `null` values), and boolean stays boolean.
        let partial_devtools = DrakiConfig::parse_str(
            r#"{"engine": "gpui", "devtools": {"codemap": false}}"#,
            &cfg_file,
        )
        .unwrap()
        .resolve_for_engine(None)
        .unwrap();
        {
            let guard = prepare_resolved_codegen_config_for_target(
                cfg_dir.path(),
                &cfg_file,
                None,
                Some(&partial_devtools),
                Some(TargetPlatform::Linux),
            )
            .unwrap();
            let val: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(guard.path()).unwrap()).unwrap();
            assert_eq!(
                val["devtools"],
                serde_json::json!({ "enabled": true, "codemap": false })
            );
        }
        let bool_devtools =
            DrakiConfig::parse_str(r#"{"engine": "gpui", "devtools": false}"#, &cfg_file)
                .unwrap()
                .resolve_for_engine(None)
                .unwrap();
        {
            let guard = prepare_resolved_codegen_config_for_target(
                cfg_dir.path(),
                &cfg_file,
                None,
                Some(&bool_devtools),
                Some(TargetPlatform::Linux),
            )
            .unwrap();
            let val: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(guard.path()).unwrap()).unwrap();
            assert_eq!(val["devtools"], serde_json::json!(false));
        }

        // 3. Response ID mismatch triggers transport shutdown + single respawn recovery.
        let dir = tempfile::tempdir().expect("temp dir");
        let dist_dir = dir.path().join("node_modules/@draki/core/dist");
        fs::create_dir_all(&dist_dir).unwrap();
        let cfg = dir.path().join("draki.json");
        fs::write(&cfg, r#"{"engine":"iced"}"#).unwrap();
        fs::write(
            dist_dir.join("runner.js"),
            r#"import { existsSync, writeFileSync } from "node:fs";
import * as readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  if (!line.trim()) continue;
  const req = JSON.parse(line);
  if (!existsSync("bad_id_once.flag")) {
    writeFileSync("bad_id_once.flag", "1");
    process.stdout.write(JSON.stringify({ ok: true, id: 999999, targets: ["iced"], files: [] }) + "\n");
    continue;
  }
  process.stdout.write(JSON.stringify({ ok: true, id: req.id, targets: ["iced"], files: ["ok.rs"] }) + "\n");
}
"#,
        )
        .unwrap();

        let mut warm = WarmRunner::new(dir.path());
        let resp = warm
            .build(&WarmBuildRequest {
                config: Some(cfg.to_string_lossy().into_owned()),
                ..WarmBuildRequest::default()
            })
            .expect("WarmRunner must discard desynchronized daemon and retry on fresh spawn");
        assert_eq!(resp.files, vec!["ok.rs"]);
        assert_eq!(warm.spawn_count(), 2);
        drop(warm);

        // 4. Unix: wedged daemon ignoring stdin EOF & SIGTERM + background grandchild is reaped via -pgid.
        #[cfg(unix)]
        {
            let hang_dir = tempfile::tempdir().expect("temp hang dir");
            let mut hung = WarmRunner::with_custom_command(
                hang_dir.path(),
                "sh",
                vec![
                    "-c".to_string(),
                    r#"trap '' TERM; sleep 30 & read -r _line; printf '{"ok":true,"id":1,"targets":["iced"],"files":[]}\n'; sleep 30"#.to_string(),
                ],
                Vec::new(),
            );
            hung.build(&WarmBuildRequest::default())
                .expect("initial reply before hang");
            let pgid = libc::pid_t::try_from(hung.child_pid().unwrap()).unwrap();
            hung.shutdown();
            assert!(!hung.is_warm());
            let wait_deadline = Instant::now() + Duration::from_secs(1);
            while unsafe { libc::kill(-pgid, 0) } == 0 && Instant::now() < wait_deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(
                unsafe { libc::kill(-pgid, 0) },
                -1,
                "entire warm-runner process group (including grandchild) must be terminated"
            );
        }
    }

    #[test]
    fn warm_runner_respawns_once_on_crash_and_bounds_persistent_crash_retries() {
        // Case A: First daemon crashes mid-request (and later exits unexpectedly between saves);
        // WarmRunner automatically respawns once and recovers seamlessly.
        let transient = tempfile::tempdir().expect("temp transient project");
        let dist_dir = transient.path().join("node_modules/@draki/core/dist");
        fs::create_dir_all(&dist_dir).unwrap();
        let cfg_path = transient.path().join("draki.json");
        fs::write(&cfg_path, r#"{"engine":"gpui"}"#).unwrap();

        fs::write(
            dist_dir.join("runner.js"),
            r#"import { appendFileSync, existsSync, writeFileSync } from "node:fs";
import * as readline from "node:readline";

appendFileSync("spawns.log", `${process.pid}\n`);
if (!existsSync("crashed_once.flag")) {
  writeFileSync("crashed_once.flag", "1");
  // Simulate unexpected crash before emitting NDJSON response.
  process.exit(1);
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  const trimmed = line.trim();
  if (!trimmed) continue;
  const req = JSON.parse(trimmed);
  process.stdout.write(JSON.stringify({
    ok: true,
    id: req.id,
    projectDir: req.rootDir,
    targets: ["gpui"],
    files: ["src/generated/mod.rs"],
  }) + "\n");
  if (req.codemapOut === "exit-after-reply") {
    // Simulate unexpected background daemon exit between file saves.
    process.exit(0);
  }
}
"#,
        )
        .unwrap();

        {
            let mut warm = WarmRunner::new(transient.path());
            // Attempt 1 crashes -> automatically respawns child #2 and succeeds!
            let recovered = warm
                .build(&WarmBuildRequest {
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    codemap_out: Some("exit-after-reply".to_string()),
                    ..WarmBuildRequest::default()
                })
                .expect("WarmRunner must respawn once and recover from initial daemon crash");
            assert!(recovered.ok);
            assert_eq!(warm.spawn_count(), 2);

            // Wait briefly for `exit-after-reply` child #2 to terminate between saves.
            let wait_deadline = Instant::now() + Duration::from_secs(2);
            while warm.is_warm() && Instant::now() < wait_deadline {
                std::thread::sleep(Duration::from_millis(10));
            }

            // Next file save detects child #2 exited, spawns child #3, and stays warm!
            warm.run_codegen(&cfg_path, true)
                .expect("WarmRunner must respawn cleanly after daemon exits between saves");
            assert_eq!(warm.spawn_count(), 3);
            let pid3 = warm.child_pid();

            warm.run_codegen(&cfg_path, true)
                .expect("subsequent save reuses warm child #3");
            assert_eq!(warm.spawn_count(), 3);
            assert_eq!(warm.child_pid(), pid3);
        }

        // Case B: Persistent crash on every spawn retries once (total 2 spawns) and returns an error.
        let persistent = tempfile::tempdir().expect("temp persistent crash project");
        let bad_dist_dir = persistent.path().join("node_modules/@draki/core/dist");
        fs::create_dir_all(&bad_dist_dir).unwrap();
        let bad_cfg = persistent.path().join("draki.json");
        fs::write(&bad_cfg, r#"{"engine":"iced"}"#).unwrap();
        fs::write(
            bad_dist_dir.join("runner.js"),
            r#"import { appendFileSync } from "node:fs";
appendFileSync("spawns.log", `${process.pid}\n`);
process.exit(99);
"#,
        )
        .unwrap();

        let mut failing_warm = WarmRunner::new(persistent.path());
        let err = failing_warm
            .run_codegen(&bad_cfg, true)
            .expect_err("persistent daemon crash must fail after single respawn");
        assert!(
            format!("{err:#}").contains("after crash-restart retry"),
            "expected crash-restart context in error, got: {err:#}"
        );
        assert_eq!(
            failing_warm.spawn_count(),
            2,
            "persistent crash must attempt initial spawn + exactly 1 respawn"
        );
        let crash_spawns = fs::read_to_string(persistent.path().join("spawns.log")).unwrap();
        assert_eq!(crash_spawns.lines().count(), 2);
    }

    #[test]
    fn find_local_tool_for_os_and_missing_toolchain_hints_cover_windows_and_posix() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bin_dir = tmp.path().join("node_modules/.bin");
        let nested = tmp.path().join("apps/desktop");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&nested).unwrap();

        fs::write(bin_dir.join("tsx"), b"#!/bin/sh\n").unwrap();
        fs::write(bin_dir.join("tsx.cmd"), b"@echo off\r\n").unwrap();

        let posix_found = find_local_tool_for_os(&nested, "tsx", false).expect("posix tsx");
        assert_eq!(
            posix_found.file_name().and_then(|s| s.to_str()),
            Some("tsx")
        );

        let win_cmd_found = find_local_tool_for_os(&nested, "tsx", true).expect("windows tsx.cmd");
        assert_eq!(
            win_cmd_found.file_name().and_then(|s| s.to_str()),
            Some("tsx.cmd")
        );

        // When `.exe` is also present, Windows lookup prefers `.exe` over `.cmd`.
        fs::write(bin_dir.join("tsx.exe"), b"MZ").unwrap();
        let win_exe_found = find_local_tool_for_os(&nested, "tsx", true).expect("windows tsx.exe");
        assert_eq!(
            win_exe_found.file_name().and_then(|s| s.to_str()),
            Some("tsx.exe")
        );

        assert!(missing_toolchain_hint("cargo", &nested).contains("rustup"));
        assert!(
            missing_toolchain_hint(r"C:\Program Files\nodejs\node.exe", &nested)
                .contains("Node.js")
        );
        assert!(missing_toolchain_hint("wasm-bindgen", &nested).contains("wasm-bindgen-cli"));
        assert!(missing_toolchain_hint("pnpm.cmd", &nested).contains("corepack"));
    }

    #[test]
    fn warm_runner_reaps_surviving_grandchildren_on_clean_eof_crash_and_between_builds_exit() {
        use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};

        #[derive(Debug, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct SpawnedTreeRecord {
            daemon_pid: u32,
            grandchild_pid: u32,
            port: u16,
        }

        struct TreeCleanupGuard {
            records_file: PathBuf,
            verified_upto: usize,
        }

        impl TreeCleanupGuard {
            fn mark_verified_upto(&mut self, count: usize) {
                self.verified_upto = self.verified_upto.max(count);
            }
        }

        impl Drop for TreeCleanupGuard {
            fn drop(&mut self) {
                let Ok(raw) = fs::read_to_string(&self.records_file) else {
                    return;
                };
                for line in raw
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .skip(self.verified_upto)
                {
                    let Ok(rec) = serde_json::from_str::<SpawnedTreeRecord>(line) else {
                        continue;
                    };
                    #[cfg(unix)]
                    {
                        if let Some(pgid) = positive_pgid(rec.daemon_pid)
                            && process_group_has_members(pgid)
                        {
                            signal_process_group(pgid, libc::SIGKILL);
                        }
                        if let Some(grandchild_pid) = positive_pgid(rec.grandchild_pid)
                            && is_unix_pid_alive(grandchild_pid)
                        {
                            // SAFETY: `grandchild_pid > 1` and verified still present in kernel table.
                            unsafe {
                                libc::kill(grandchild_pid, libc::SIGKILL);
                            }
                        }
                    }
                    #[cfg(windows)]
                    {
                        for pid in [rec.daemon_pid, rec.grandchild_pid] {
                            if is_windows_pid_alive(pid) {
                                let _ = Command::new("taskkill")
                                    .args(["/F", "/T", "/PID", &pid.to_string()])
                                    .stdout(Stdio::null())
                                    .stderr(Stdio::null())
                                    .status();
                            }
                        }
                    }
                }
            }
        }

        #[cfg(unix)]
        fn is_unix_pid_alive(pid: libc::pid_t) -> bool {
            // SAFETY: `pid > 1` is validated by `positive_pgid`; signal 0 probes kernel existence.
            unsafe { libc::kill(pid, 0) == 0 }
        }

        #[cfg(windows)]
        fn is_windows_pid_alive(pid: u32) -> bool {
            use std::ffi::c_void;
            type Bool = i32;
            type Dword = u32;
            type RawHandle = *mut c_void;

            const PROCESS_SYNCHRONIZE: Dword = 0x0010_0000;
            const WAIT_TIMEOUT: Dword = 0x0000_0102;

            unsafe extern "system" {
                fn OpenProcess(
                    desired_access: Dword,
                    inherit_handle: Bool,
                    process_id: Dword,
                ) -> RawHandle;
                fn WaitForSingleObject(handle: RawHandle, milliseconds: Dword) -> Dword;
                fn CloseHandle(object: RawHandle) -> Bool;
            }

            if pid == 0 {
                return false;
            }
            // SAFETY: `OpenProcess` probes kernel PID state with read-only synchronization access.
            let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            if handle.is_null() {
                return false;
            }
            // SAFETY: `handle` is valid; `0` ms performs a non-blocking signaled-state probe.
            let wait_rc = unsafe { WaitForSingleObject(handle, 0) };
            // SAFETY: `handle` is owned locally and closed once.
            unsafe {
                CloseHandle(handle);
            }
            wait_rc == WAIT_TIMEOUT
        }

        fn is_port_accepting(port: u16) -> bool {
            let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
            TcpStream::connect_timeout(&addr.into(), Duration::from_millis(500)).is_ok()
        }

        fn is_port_unbound(port: u16) -> bool {
            TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
        }

        fn assert_tree_terminated(rec: &SpawnedTreeRecord, context: &str) {
            let deadline = Instant::now() + Duration::from_secs(2);

            #[cfg(unix)]
            {
                let daemon_pid = positive_pgid(rec.daemon_pid).expect("valid daemon pgid");
                let grandchild_pid =
                    positive_pgid(rec.grandchild_pid).expect("valid grandchild pid");
                while (!is_port_unbound(rec.port)
                    || process_group_has_members(daemon_pid)
                    || is_unix_pid_alive(daemon_pid)
                    || is_unix_pid_alive(grandchild_pid))
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert!(
                    !is_unix_pid_alive(daemon_pid),
                    "{context}: daemon leader PID {} survived WarmRunner teardown",
                    rec.daemon_pid
                );
                assert!(
                    !process_group_has_members(daemon_pid),
                    "{context}: process group -{daemon_pid} still has surviving members"
                );
                assert!(
                    !is_unix_pid_alive(grandchild_pid),
                    "{context}: grandchild PID {grandchild_pid} survived WarmRunner teardown"
                );
            }

            #[cfg(windows)]
            {
                while (!is_port_unbound(rec.port)
                    || is_windows_pid_alive(rec.daemon_pid)
                    || is_windows_pid_alive(rec.grandchild_pid))
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert!(
                    !is_windows_pid_alive(rec.daemon_pid),
                    "{context}: daemon leader PID {} survived WarmRunner teardown",
                    rec.daemon_pid
                );
                assert!(
                    !is_windows_pid_alive(rec.grandchild_pid),
                    "{context}: grandchild PID {} survived WarmRunner teardown",
                    rec.grandchild_pid
                );
            }

            #[cfg(not(any(unix, windows)))]
            while !is_port_unbound(rec.port) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }

            assert!(
                is_port_unbound(rec.port),
                "{context}: grandchild worker PID {} kept TCP port {} bound after WarmRunner teardown",
                rec.grandchild_pid,
                rec.port
            );
        }

        fn read_records(path: &Path) -> Vec<SpawnedTreeRecord> {
            fs::read_to_string(path)
                .expect("read spawned tree records")
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| serde_json::from_str(line).expect("parse SpawnedTreeRecord"))
                .collect()
        }

        #[cfg(unix)]
        {
            assert_eq!(positive_pgid(0), None);
            assert_eq!(positive_pgid(1), None);
            assert_eq!(positive_pgid(2), Some(2));
            assert_eq!(positive_pgid(i32::MAX as u32), Some(i32::MAX));
            assert_eq!(positive_pgid((i32::MAX as u32) + 1), None);
            assert_eq!(positive_pgid(u32::MAX), None);
        }

        let project = tempfile::tempdir().expect("temp project");
        let dist_dir = project.path().join("node_modules/@draki/core/dist");
        fs::create_dir_all(&dist_dir).expect("create mock dist dir");
        let cfg_path = project.path().join("draki.json");
        fs::write(&cfg_path, r#"{"engine":"gpui"}"#).expect("write draki.json");

        let records_file = project.path().join("trees.ndjson");
        let mut cleanup_guard = TreeCleanupGuard {
            records_file: records_file.clone(),
            verified_upto: 0,
        };

        fs::write(
            dist_dir.join("runner.js"),
            r#"import { spawn } from "node:child_process";
import { appendFileSync, existsSync, writeFileSync } from "node:fs";
import * as readline from "node:readline";

const ignoreGrandchildSigterm =
  !existsSync("crashed_once.flag") || existsSync("second_exited.flag");
const grandchild = spawn(
  process.execPath,
  [
    "-e",
    [
      'const net = require("node:net");',
      ignoreGrandchildSigterm ? 'process.on("SIGTERM", () => {});' : "",
      "const srv = net.createServer();",
      'srv.listen(0, "127.0.0.1", () => {',
      "  process.send({ grandchildPid: process.pid, port: srv.address().port });",
      "});",
      "setInterval(() => {}, 1000);",
    ].join(" "),
  ],
  { stdio: ["ignore", "ignore", "ignore", "ipc"] },
);

const info = await new Promise((resolve, reject) => {
  grandchild.once("message", resolve);
  grandchild.once("error", reject);
  grandchild.once("exit", (code, signal) => {
    reject(new Error(`grandchild exited before ready (code=${code}, signal=${signal})`));
  });
});
grandchild.disconnect();
grandchild.unref();
appendFileSync(
  "trees.ndjson",
  JSON.stringify({ daemonPid: process.pid, ...info }) + "\n",
);

if (!existsSync("crashed_once.flag")) {
  writeFileSync("crashed_once.flag", "1");
  process.exit(1);
}

let handled = 0;
let eofReached = false;
process.on("SIGTERM", () => {
  writeFileSync("unexpected_daemon_sigterm.txt", `sigterm:${handled}`);
  process.exit(143);
});
process.on("exit", (code) => {
  if (eofReached) {
    writeFileSync("clean_eof.txt", `eof:${handled}:code:${code}`);
  }
});

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  const trimmed = line.trim();
  if (!trimmed) continue;
  const req = JSON.parse(trimmed);
  handled += 1;
  process.stdout.write(
    JSON.stringify({
      ok: true,
      id: req.id,
      projectDir: req.rootDir,
      targets: ["gpui"],
      files: [`out-${handled}.rs`],
    }) + "\n",
  );
  if (req.codemapOut === "exit-between-builds") {
    writeFileSync("second_exited.flag", "1");
    process.exit(0);
  }
}
eofReached = true;
"#,
        )
        .expect("write mock runner.js");

        {
            let mut warm = WarmRunner::new(project.path());

            // 1. Spawn #1 spawns SIGTERM-ignoring Grandchild #1 and crashes (`process.exit(1)`).
            //    `WarmRunner::build` must escalate to SIGKILL / TerminateJobObject on Spawn #1's
            //    orphaned group and recover cleanly on Spawn #2 with fresh request ID 2.
            let resp1 = warm
                .build(&WarmBuildRequest {
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    ..WarmBuildRequest::default()
                })
                .expect("crash-restart must recover on second spawn");
            assert_eq!(
                resp1.id,
                Some(2),
                "crash retry must allocate fresh request id 2"
            );
            assert_eq!(resp1.files, vec!["out-1.rs"]);
            assert_eq!(warm.spawn_count(), 2);

            let records_after_crash = read_records(&records_file);
            assert_eq!(records_after_crash.len(), 2);
            assert_tree_terminated(&records_after_crash[0], "mid-request crash recovery");
            cleanup_guard.mark_verified_upto(1);
            assert!(
                is_port_accepting(records_after_crash[1].port),
                "respawned warm daemon's grandchild must remain untouched while Spawn #2 is active"
            );

            // 2. Spawn #2 serves build #2 warm in-memory and exits between builds while leaving
            //    Grandchild #2 running. `WarmRunner::is_warm()` must detect leader exit and reap it.
            let resp2 = warm
                .build(&WarmBuildRequest {
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    codemap_out: Some("exit-between-builds".to_string()),
                    ..WarmBuildRequest::default()
                })
                .expect("build before between-builds exit succeeds");
            assert_eq!(resp2.id, Some(3));
            assert_eq!(resp2.files, vec!["out-2.rs"]);

            let between_deadline = Instant::now() + Duration::from_secs(2);
            while warm.is_warm() && Instant::now() < between_deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(!warm.is_warm(), "WarmRunner must observe Spawn #2 exit");
            assert_tree_terminated(&records_after_crash[1], "between-builds daemon exit");
            cleanup_guard.mark_verified_upto(2);

            // 3. Spawn #3 starts fresh with a SIGTERM-ignoring Grandchild #3, serves build #1,
            //    and exits cleanly with code 0 on stdin EOF when `warm` drops — without receiving
            //    SIGTERM before EOF drain — while still reaping Grandchild #3 via SIGKILL / Job Object.
            let resp3 = warm
                .build(&WarmBuildRequest {
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    ..WarmBuildRequest::default()
                })
                .expect("respawn after between-builds exit succeeds");
            assert_eq!(resp3.id, Some(4));
            assert_eq!(resp3.files, vec!["out-1.rs"]);
            assert_eq!(warm.spawn_count(), 3);

            let records_before_drop = read_records(&records_file);
            assert_eq!(records_before_drop.len(), 3);
            assert!(is_port_accepting(records_before_drop[2].port));
        }

        let final_records = read_records(&records_file);
        assert_eq!(final_records.len(), 3);
        assert!(
            !project
                .path()
                .join("unexpected_daemon_sigterm.txt")
                .exists(),
            "daemon leader must exit cleanly on stdin EOF rather than timing out into SIGTERM"
        );
        assert_eq!(
            fs::read_to_string(project.path().join("clean_eof.txt"))
                .expect("clean_eof.txt written on actual process exit after stdin EOF"),
            "eof:1:code:0",
            "graceful Drop must let leader complete clean code-0 exit before group teardown"
        );
        assert_tree_terminated(&final_records[2], "clean stdin-EOF Drop shutdown");
        cleanup_guard.mark_verified_upto(3);

        // 4. Persistent crash on both initial spawn and crash-restart retry must reap BOTH
        //    orphaned grandchild trees immediately before returning Err (while `failing_warm` stays alive).
        let persistent = tempfile::tempdir().expect("temp persistent crash tree project");
        let persistent_dist = persistent.path().join("node_modules/@draki/core/dist");
        fs::create_dir_all(&persistent_dist).expect("create persistent mock dist dir");
        let persistent_cfg = persistent.path().join("draki.json");
        fs::write(&persistent_cfg, r#"{"engine":"gpui"}"#).expect("write persistent draki.json");
        let persistent_records_file = persistent.path().join("trees.ndjson");
        let mut persistent_guard = TreeCleanupGuard {
            records_file: persistent_records_file.clone(),
            verified_upto: 0,
        };
        fs::write(
            persistent_dist.join("runner.js"),
            r#"import { spawn } from "node:child_process";
import { appendFileSync } from "node:fs";

const grandchild = spawn(
  process.execPath,
  [
    "-e",
    [
      'const net = require("node:net");',
      'process.on("SIGTERM", () => {});',
      "const srv = net.createServer();",
      'srv.listen(0, "127.0.0.1", () => {',
      "  process.send({ grandchildPid: process.pid, port: srv.address().port });",
      "});",
      "setInterval(() => {}, 1000);",
    ].join(" "),
  ],
  { stdio: ["ignore", "ignore", "ignore", "ipc"] },
);
const info = await new Promise((resolve, reject) => {
  grandchild.once("message", resolve);
  grandchild.once("error", reject);
  grandchild.once("exit", (code, signal) => {
    reject(new Error(`grandchild exited early (code=${code}, signal=${signal})`));
  });
});
grandchild.disconnect();
grandchild.unref();
appendFileSync(
  "trees.ndjson",
  JSON.stringify({ daemonPid: process.pid, ...info }) + "\n",
);
process.exit(99);
"#,
        )
        .expect("write persistent crash runner.js");

        let mut failing_warm = WarmRunner::new(persistent.path());
        let err = failing_warm
            .build(&WarmBuildRequest {
                config: Some(persistent_cfg.to_string_lossy().into_owned()),
                ..WarmBuildRequest::default()
            })
            .expect_err("persistent daemon crash must return Err after single retry");
        assert!(format!("{err:#}").contains("after crash-restart retry"));
        assert_eq!(failing_warm.spawn_count(), 2);
        assert!(!failing_warm.is_warm());

        let persistent_records = read_records(&persistent_records_file);
        assert_eq!(persistent_records.len(), 2);
        assert_tree_terminated(&persistent_records[0], "persistent crash initial attempt");
        persistent_guard.mark_verified_upto(1);
        assert_tree_terminated(&persistent_records[1], "persistent crash retry attempt");
        persistent_guard.mark_verified_upto(2);
    }
}
