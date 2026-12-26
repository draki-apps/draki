use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use anyhow::{Context, Result, bail};

use crate::manifest::CargoAddAction;
use crate::pm::{PackageManager, detect_package_manager};

/// Locates `@draki/core`'s `runner.ts` starting from `project_dir` and walking up ancestors.
pub fn find_runner_script(project_dir: &Path) -> Result<PathBuf> {
    let abs = resolve_abs_dir(project_dir);
    for ancestor in abs.ancestors() {
        let installed = ancestor
            .join("node_modules")
            .join("@draki")
            .join("core")
            .join("src")
            .join("runner.ts");
        if installed.is_file() {
            return Ok(installed);
        }

        let workspace_pkg = ancestor
            .join("packages")
            .join("core")
            .join("src")
            .join("runner.ts");
        if workspace_pkg.is_file() {
            return Ok(workspace_pkg);
        }
    }

    bail!(
        "could not locate `@draki/core/src/runner.ts` from {}. Ensure `@draki/core` is installed.",
        abs.display()
    );
}

/// Locates a local `node_modules/.bin/tsx` executable walking up from `project_dir`.
pub fn find_local_tsx(project_dir: &Path) -> Option<PathBuf> {
    let abs = resolve_abs_dir(project_dir);
    for ancestor in abs.ancestors() {
        let bin_dir = ancestor.join("node_modules").join(".bin");
        #[cfg(windows)]
        {
            let cmd = bin_dir.join("tsx.cmd");
            if cmd.is_file() {
                return Some(cmd);
            }
        }
        let tsx = bin_dir.join("tsx");
        if tsx.is_file() {
            return Some(tsx);
        }
    }
    None
}

/// Invokes `packages/core/src/runner.ts` via `tsx` (or the detected package manager fallback).
pub fn invoke_ts_runner(project_dir: &Path, runner_args: &[String]) -> Result<()> {
    let abs_project = resolve_abs_dir(project_dir);
    let runner_path = find_runner_script(&abs_project)?;
    let runner_str = runner_path.to_string_lossy().into_owned();

    let (program, mut args) = if let Some(tsx_bin) = find_local_tsx(&abs_project) {
        (tsx_bin.to_string_lossy().into_owned(), vec![runner_str])
    } else {
        match detect_package_manager(&abs_project) {
            PackageManager::Pnpm => (
                "pnpm".to_string(),
                vec!["exec".to_string(), "tsx".to_string(), runner_str],
            ),
            PackageManager::Bun => ("bun".to_string(), vec![runner_str]),
            PackageManager::Yarn => ("yarn".to_string(), vec!["tsx".to_string(), runner_str]),
            PackageManager::Npm => (
                "npx".to_string(),
                vec!["--no-install".to_string(), "tsx".to_string(), runner_str],
            ),
        }
    };
    args.extend(runner_args.iter().cloned());

    let status = Command::new(&program)
        .args(&args)
        .current_dir(&abs_project)
        .status()
        .with_context(|| {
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

/// Runs TSX-to-Rust codegen via `@draki/core`'s `runner.ts`, forwarding `--devtools` when enabled.
pub fn run_codegen(project_dir: &Path, abs_config: &Path, devtools: bool) -> Result<()> {
    let runner_args = build_codegen_runner_args(abs_config, devtools);
    invoke_ts_runner(project_dir, &runner_args)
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

fn build_cargo_command(
    project_dir: &Path,
    args: &[String],
    envs: &[(String, String)],
) -> Command {
    let mut cmd = Command::new("cargo");
    cmd.args(args).current_dir(project_dir);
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
            ("DRAKI_DEVTOOLS_PORT".to_string(), "9333".to_string()),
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
        assert_eq!(actual_envs.get("DRAKI_DEVTOOLS_PORT"), Some(&Some("9333")));
        assert_eq!(actual_envs.len(), 2);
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
}
