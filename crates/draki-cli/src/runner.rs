use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::config::{DrakiConfig, Engine, MdxConfig, ThemeMode, WindowConfig};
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
            ancestor.join("node_modules").join("@draki").join("core").join("src").join("runner.ts"),
            ancestor.join("node_modules").join("@draki").join("core").join("dist").join("runner.js"),
            ancestor.join("node_modules").join("draki").join("src").join("runner.ts"),
            ancestor.join("node_modules").join("draki").join("dist").join("runner.js"),
            ancestor.join("packages").join("core").join("src").join("runner.ts"),
            ancestor.join("packages").join("core").join("dist").join("runner.js"),
            ancestor.join("packages").join("draki").join("src").join("runner.ts"),
            ancestor.join("packages").join("draki").join("dist").join("runner.js"),
        ];
        for candidate in candidates {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    bail!(
        "could not locate `@draki/core` runner (`dist/runner.js` or `src/runner.ts`) from {}. Ensure `@draki/core` (or `draki`) is installed.",
        abs.display()
    );
}

/// Locates a local `node_modules/.bin/tsx` executable walking up from `project_dir`.
pub fn find_local_tsx(project_dir: &Path) -> Option<PathBuf> {
    find_local_tool(project_dir, "tsx")
}

/// Resolves `node_modules/.bin/<tool>` including Windows `.cmd`/`.exe` shims.
pub fn find_local_tool(project_dir: &Path, tool: &str) -> Option<PathBuf> {
    let abs = resolve_abs_dir(project_dir);
    for ancestor in abs.ancestors() {
        let bin_dir = ancestor.join("node_modules").join(".bin");
        #[cfg(windows)]
        {
            for ext in ["cmd", "exe", "bat"] {
                let candidate = bin_dir.join(format!("{tool}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        let direct = bin_dir.join(tool);
        if direct.is_file() {
            return Some(direct);
        }
    }
    None
}

/// Prefers a local package-manager shim and falls back to the bare program name.
pub fn resolve_local_program(project_dir: &Path, program: &str) -> String {
    find_local_tool(project_dir, program)
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| program.to_string())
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
    let abs_project = resolve_abs_dir(project_dir);
    let runner_path = find_runner_script(&abs_project)?;
    let runner_str = runner_path.to_string_lossy().into_owned();
    let is_compiled_js = runner_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("js") || ext.eq_ignore_ascii_case("mjs"));

    let (program, mut args) = if is_compiled_js {
        (resolve_local_program(&abs_project, "node"), vec![runner_str])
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
    args.extend(runner_args.iter().cloned());

    let mut cmd = Command::new(&program);
    cmd.args(&args).current_dir(&abs_project);
    for &(key, value) in extra_envs {
        cmd.env(key, value);
    }

    let status = cmd.status().with_context(|| {
        format!(
            "failed to execute `{program} {}` in {}",
            args.join(" "),
            abs_project.display()
        )
    })?;

    if !status.success() {
        bail!("Draki TSX runner failed with status {status}");
    }
    Ok(())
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

/// Minimal single-engine JSON payload matching `@draki/core/src/runner.ts`'s `parseDrakiJson`.
/// Omits `targets` and bundler-only fields.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CodegenRunnerJson<'a> {
    engine: Engine,
    #[serde(skip_serializing_if = "Option::is_none")]
    engine_package: Option<&'a str>,
    app_dir: &'a str,
    out_dir: &'a str,
    default_theme: ThemeMode,
    file_name: &'a str,
    format: bool,
    devtools: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<&'a WindowConfig>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    plugins: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    mdx: Option<&'a MdxConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    css: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    style_plugin: Option<&'a str>,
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
    let Some(resolved) = resolved_config else {
        return Ok(ResolvedCodegenConfig {
            path: abs_config.to_path_buf(),
            cleanup_on_drop: false,
        });
    };

    let reuse_original = raw_config.is_some_and(|raw| raw.targets.is_empty() && raw == resolved);
    if reuse_original {
        return Ok(ResolvedCodegenConfig {
            path: abs_config.to_path_buf(),
            cleanup_on_drop: false,
        });
    }

    let payload = CodegenRunnerJson {
        engine: resolved.engine,
        engine_package: resolved.engine_package.as_deref(),
        app_dir: &resolved.app_dir,
        out_dir: &resolved.out_dir,
        default_theme: resolved.default_theme,
        file_name: &resolved.file_name,
        format: resolved.format,
        devtools: resolved.devtools,
        window: resolved.window.as_ref(),
        plugins: &resolved.plugins,
        mdx: resolved.mdx.as_ref(),
        css: resolved.css.as_deref(),
        style_plugin: resolved.style_plugin.as_deref(),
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
    let prepared =
        prepare_resolved_codegen_config(project_dir, abs_config, raw_config, resolved_config)?;
    run_codegen_with_mode(project_dir, prepared.path(), devtools, release)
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
        .with_context(|| {
            format!(
                "failed to execute `cargo {}` in {}",
                args.join(" "),
                project_dir.display()
            )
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
        .with_context(|| {
            format!(
                "failed to spawn `cargo {}` in {}",
                args.join(" "),
                project_dir.display()
            )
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
    spawn_in_process_group(&mut cmd).with_context(|| {
        format!(
            "failed to spawn `cargo {}` in {}",
            args.join(" "),
            project_dir.display()
        )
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
}
