//! Target triple resolution, cross-compile runner selection, and Cargo build execution.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use draki_runtime::TargetPlatform;

use crate::config::BuildRunner;
use crate::error::{BundlerError, Result};

/// Pure description of a planned Cargo / cross / cargo-xwin compilation step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildCommandSpec {
    pub runner: BuildRunner,
    pub program: String,
    pub args: Vec<String>,
    pub target_triple: String,
    pub target_platform: TargetPlatform,
    pub expected_binary_path: PathBuf,
}

impl BuildCommandSpec {
    /// Renders the exact shell command line for logging and `--dry-run` output.
    pub fn display_command(&self) -> String {
        if self.args.is_empty() {
            self.program.clone()
        } else {
            format!("{} {}", self.program, self.args.join(" "))
        }
    }
}

/// Returns the compile-time Rust target triple of the current host machine.
pub const fn host_target_triple() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "aarch64-apple-darwin"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "x86_64-apple-darwin"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "musl"))]
    {
        "x86_64-unknown-linux-musl"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64", not(target_env = "musl")))]
    {
        "x86_64-unknown-linux-gnu"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64", target_env = "musl"))]
    {
        "aarch64-unknown-linux-musl"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64", not(target_env = "musl")))]
    {
        "aarch64-unknown-linux-gnu"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "gnu"))]
    {
        "x86_64-pc-windows-gnu"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64", not(target_env = "gnu")))]
    {
        "x86_64-pc-windows-msvc"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64", target_env = "gnu"))]
    {
        "aarch64-pc-windows-gnu"
    }
    #[cfg(all(
        target_os = "windows",
        target_arch = "aarch64",
        not(target_env = "gnu")
    ))]
    {
        "aarch64-pc-windows-msvc"
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
    )))]
    {
        "x86_64-unknown-linux-gnu"
    }
}

/// Resolves a CLI target string (optional triple or short platform alias) into
/// a canonical `(target_triple, TargetPlatform)` pair.
pub fn resolve_target_triple(raw: Option<&str>) -> Result<(String, TargetPlatform)> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        let host = host_target_triple().to_string();
        let platform = TargetPlatform::from_triple(&host).unwrap_or_else(TargetPlatform::current);
        return Ok((host, platform));
    };

    let platform =
        TargetPlatform::from_triple(raw).ok_or_else(|| BundlerError::UnsupportedTarget {
            triple: raw.to_string(),
        })?;

    let lower = raw.to_ascii_lowercase();
    let canonical_triple = match lower.as_str() {
        "wasm" | "macos" | "darwin" | "linux" | "windows" | "win32" => {
            platform.default_triple().to_string()
        }
        _ => raw.to_string(),
    };

    Ok((canonical_triple, platform))
}

/// Resolves [`BuildRunner::Auto`] into a concrete build runner based on the host and target triples.
///
/// Rules for `Auto`:
/// - `wasm32-*` / `Wasm` -> `Cargo`
/// - Native host target (`host_triple == target_triple`) -> `Cargo`
/// - macOS host targeting another macOS arch (universal / Rosetta via Xcode SDK) -> `Cargo`
/// - Non-Windows host targeting Windows MSVC (`*-windows-msvc`) -> `CargoXwin`
/// - All other cross-compilation targets (Linux->macOS, Linux->Linux-cross, macOS->Linux, etc.) -> `Cross`
pub fn resolve_runner(
    requested: BuildRunner,
    host_triple: &str,
    target_triple: &str,
    target_platform: TargetPlatform,
) -> BuildRunner {
    if requested != BuildRunner::Auto {
        return requested;
    }

    if target_platform == TargetPlatform::Wasm {
        return BuildRunner::Cargo;
    }

    if host_triple.eq_ignore_ascii_case(target_triple) {
        return BuildRunner::Cargo;
    }

    let host_platform = TargetPlatform::from_triple(host_triple);
    if host_platform == Some(TargetPlatform::Macos) && target_platform == TargetPlatform::Macos {
        return BuildRunner::Cargo;
    }

    let target_lower = target_triple.to_ascii_lowercase();
    if target_platform == TargetPlatform::Windows
        && host_platform != Some(TargetPlatform::Windows)
        && target_lower.contains("msvc")
    {
        return BuildRunner::CargoXwin;
    }

    BuildRunner::Cross
}

/// Extracts the normalized architecture label (`aarch64`, `x86_64`, `wasm32`, etc.) from a triple.
pub fn arch_from_triple(triple: &str) -> &str {
    triple.split('-').next().unwrap_or("unknown")
}

/// Maps a Cargo profile name (`dev`, `release`, `wasm-release`, etc.) to Cargo's output directory name.
pub fn cargo_profile_output_dir(profile: &str) -> &str {
    match profile {
        "dev" | "test" => "debug",
        "release" | "bench" => "release",
        custom => custom,
    }
}

/// Inputs required to plan a compilation command via [`plan_build_command`].
#[derive(Debug, Clone, Copy)]
pub struct BuildPlanInput<'a> {
    pub target_dir: &'a Path,
    pub binary_name: &'a str,
    pub host_triple: &'a str,
    pub target_triple: &'a str,
    pub target_platform: TargetPlatform,
    pub requested_runner: BuildRunner,
    pub release: bool,
    pub profile: Option<&'a str>,
    pub build_lib: bool,
}

/// Plans the exact compilation command and expected output binary path without executing anything.
pub fn plan_build_command(input: &BuildPlanInput<'_>) -> BuildCommandSpec {
    let runner = resolve_runner(
        input.requested_runner,
        input.host_triple,
        input.target_triple,
        input.target_platform,
    );
    let is_cross_or_wasm = !input.host_triple.eq_ignore_ascii_case(input.target_triple)
        || input.target_platform == TargetPlatform::Wasm;

    let (program, mut args) = match runner {
        BuildRunner::Auto | BuildRunner::Cargo => ("cargo".to_string(), vec!["build".to_string()]),
        BuildRunner::Cross => ("cross".to_string(), vec!["build".to_string()]),
        BuildRunner::CargoXwin => (
            "cargo".to_string(),
            vec!["xwin".to_string(), "build".to_string()],
        ),
    };

    let explicit_profile = input.profile.map(str::trim).filter(|s| !s.is_empty());
    let profile_dir = match explicit_profile {
        Some("dev") => "debug",
        Some("release") => {
            args.push("--release".to_string());
            "release"
        }
        Some(custom) => {
            args.push("--profile".to_string());
            args.push(custom.to_string());
            cargo_profile_output_dir(custom)
        }
        None => {
            if input.release {
                args.push("--release".to_string());
                "release"
            } else {
                "debug"
            }
        }
    };

    if is_cross_or_wasm {
        args.push("--target".to_string());
        args.push(input.target_triple.to_string());
    }

    if input.build_lib {
        args.push("--lib".to_string());
    } else if input.target_platform != TargetPlatform::Wasm && !input.binary_name.is_empty() {
        args.push("--bin".to_string());
        args.push(input.binary_name.to_string());
    }

    let artifact_dir = if is_cross_or_wasm {
        input.target_dir.join(input.target_triple).join(profile_dir)
    } else {
        input.target_dir.join(profile_dir)
    };

    let artifact_file = match input.target_platform {
        TargetPlatform::Windows => format!("{}.exe", input.binary_name),
        TargetPlatform::Wasm => format!("{}.wasm", input.binary_name.replace('-', "_")),
        TargetPlatform::Macos | TargetPlatform::Linux => input.binary_name.to_string(),
    };

    BuildCommandSpec {
        runner,
        program,
        args,
        target_triple: input.target_triple.to_string(),
        target_platform: input.target_platform,
        expected_binary_path: artifact_dir.join(artifact_file),
    }
}

/// Resolves the built binary path produced by [`execute_build_step`].
///
/// Checks `spec.expected_binary_path` first, and for [`TargetPlatform::Wasm`] falls back
/// to `<parent>/{binary_name}.wasm` so hyphenated Cargo binary crates resolve cleanly.
pub fn resolve_built_binary_path(spec: &BuildCommandSpec, binary_name: &str) -> PathBuf {
    if spec.expected_binary_path.is_file() {
        return spec.expected_binary_path.clone();
    }
    if spec.target_platform == TargetPlatform::Wasm
        && let Some(parent) = spec.expected_binary_path.parent()
    {
        let hyphenated = parent.join(format!("{binary_name}.wasm"));
        if hyphenated.is_file() {
            return hyphenated;
        }
    }
    spec.expected_binary_path.clone()
}

const CARGO_ENCODED_RUSTFLAGS_ENV: &str = "CARGO_ENCODED_RUSTFLAGS";
const RUSTFLAGS_ENV: &str = "RUSTFLAGS";
const CARGO_BUILD_TARGET_ENV: &str = "CARGO_BUILD_TARGET";

fn build_step_command(
    project_dir: &Path,
    spec: &BuildCommandSpec,
    envs: &[(String, String)],
) -> Command {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args).current_dir(project_dir);
    if !spec.args.iter().any(|arg| arg == "--target") {
        // Host-target plans expect outputs under `<target_dir>/<profile>/<bin>`; clear any
        // ambient `CARGO_BUILD_TARGET` that would silently redirect output into a triple subdir.
        cmd.env_remove(CARGO_BUILD_TARGET_ENV);
    }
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

/// Executes a planned [`BuildCommandSpec`] in `project_dir`.
pub fn execute_build_step(project_dir: &Path, spec: &BuildCommandSpec) -> Result<()> {
    execute_build_step_with_env(project_dir, spec, &[])
}

/// Executes a planned [`BuildCommandSpec`] in `project_dir` with extra environment variables.
pub fn execute_build_step_with_env(
    project_dir: &Path,
    spec: &BuildCommandSpec,
    envs: &[(String, String)],
) -> Result<()> {
    match spec.runner {
        BuildRunner::Cross if !tool_exists("cross") => {
            return Err(BundlerError::MissingExternalTool {
                tool: "cross".to_string(),
                purpose: format!("cross-compiling for target `{}`", spec.target_triple),
            });
        }
        BuildRunner::CargoXwin if !tool_exists("cargo-xwin") => {
            return Err(BundlerError::MissingExternalTool {
                tool: "cargo-xwin".to_string(),
                purpose: format!(
                    "cross-compiling Windows MSVC target `{}`",
                    spec.target_triple
                ),
            });
        }
        _ => {}
    }

    let output = build_step_command(project_dir, spec, envs)
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                BundlerError::MissingExternalTool {
                    tool: spec.program.clone(),
                    purpose: format!("building target `{}`", spec.target_triple),
                }
            } else {
                BundlerError::io(project_dir, err)
            }
        })?;

    if !output.status.success() {
        return Err(BundlerError::CommandFailed {
            program: spec.display_command(),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(())
}

/// Checks whether an executable named `tool` is discoverable via `PATH`.
pub fn tool_exists(tool: &str) -> bool {
    find_tool_on_path(tool).is_some()
}

/// Resolves an executable named `tool` within `search_paths` when `Some`, or on ambient `PATH`
/// when `None`. When `Some(dirs)` is passed, ambient `PATH` is never probed.
pub fn find_tool(tool: &str, search_paths: Option<&[PathBuf]>) -> Option<PathBuf> {
    match search_paths {
        Some(dirs) => find_tool_in_dirs(tool, dirs.iter().map(PathBuf::as_path)),
        None => find_tool_on_path(tool),
    }
}

/// Resolves an executable named `tool` on `PATH` (handling `.exe` on Windows).
pub fn find_tool_on_path(tool: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path_var).collect();
    find_tool_in_dirs(tool, dirs.iter().map(PathBuf::as_path))
}

fn find_tool_in_dirs<'a>(tool: &str, dirs: impl IntoIterator<Item = &'a Path>) -> Option<PathBuf> {
    for dir in dirs {
        let candidate = dir.join(tool);
        if is_executable_candidate(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = dir.join(format!("{tool}.{ext}"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable_candidate(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|meta| meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_candidate(path: &Path) -> bool {
    path.is_file()
}

/// WASM crate layout derived from `Cargo.toml` `[lib]` / `src/lib.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmCargoLayout {
    pub build_lib: bool,
    pub artifact_name: String,
}

/// Inspects `project_dir/Cargo.toml` so WASM builds use the cdylib/`[lib]` name, never an auxiliary bin.
pub fn inspect_wasm_cargo_layout(project_dir: &Path) -> Option<WasmCargoLayout> {
    let manifest = project_dir.join("Cargo.toml");
    let raw = fs::read_to_string(&manifest).ok()?;
    let doc: toml::Value = toml::from_str(&raw).ok()?;
    let package_name = doc
        .get("package")
        .and_then(|value| value.get("name"))
        .and_then(|value| value.as_str())?
        .to_string();
    let lib = doc.get("lib").and_then(|value| value.as_table());
    let crate_types = lib
        .and_then(|table| table.get("crate-type"))
        .and_then(|value| value.as_array());
    let has_cdylib = crate_types.is_some_and(|types| {
        types.iter().any(|value| {
            matches!(
                value.as_str(),
                Some("cdylib" | "lib" | "rlib" | "dylib" | "staticlib")
            )
        })
    });
    let has_lib = lib.is_some() || has_cdylib || project_dir.join("src").join("lib.rs").is_file();
    let artifact_name = lib
        .and_then(|table| table.get("name"))
        .and_then(|value| value.as_str())
        .unwrap_or(package_name.as_str())
        .to_string();
    Some(WasmCargoLayout {
        build_lib: has_lib,
        artifact_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn build_step_command_sets_encoded_rustflags_and_clears_ambient_rustflags() {
        let spec = BuildCommandSpec {
            runner: BuildRunner::Cargo,
            program: "cargo".to_string(),
            args: vec!["build".to_string(), "--release".to_string()],
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            expected_binary_path: PathBuf::from("/proj/target/release/demo"),
        };

        let empty_cmd = build_step_command(Path::new("/proj"), &spec, &[]);
        assert_eq!(empty_cmd.get_program(), "cargo");
        assert_eq!(empty_cmd.get_current_dir(), Some(Path::new("/proj")));
        assert_eq!(
            empty_cmd
                .get_args()
                .map(|a| a.to_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["build", "--release"]
        );
        let empty_envs: BTreeMap<_, _> = empty_cmd
            .get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.and_then(|s| s.to_str())))
            .collect();
        assert_eq!(empty_envs.len(), 1);
        assert_eq!(empty_envs.get("CARGO_BUILD_TARGET"), Some(&None));

        let plain_cmd = build_step_command(
            Path::new("/proj"),
            &spec,
            &[("DRAKI_TEST".to_string(), "1".to_string())],
        );
        let plain_envs: BTreeMap<_, _> = plain_cmd
            .get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.and_then(|s| s.to_str())))
            .collect();
        assert_eq!(plain_envs.len(), 2);
        assert_eq!(plain_envs.get("DRAKI_TEST"), Some(&Some("1")));
        assert_eq!(plain_envs.get("CARGO_BUILD_TARGET"), Some(&None));
        assert!(!plain_envs.contains_key("RUSTFLAGS"));

        let cfg_cmd = build_step_command(
            Path::new("/proj"),
            &spec,
            &[
                ("DRAKI_TEST".to_string(), "1".to_string()),
                (
                    "CARGO_ENCODED_RUSTFLAGS".to_string(),
                    "--cfg\x1ficed".to_string(),
                ),
            ],
        );
        let cfg_envs: BTreeMap<_, _> = cfg_cmd
            .get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.and_then(|s| s.to_str())))
            .collect();
        assert_eq!(cfg_envs.len(), 4);
        assert_eq!(cfg_envs.get("DRAKI_TEST"), Some(&Some("1")));
        assert_eq!(
            cfg_envs.get("CARGO_ENCODED_RUSTFLAGS"),
            Some(&Some("--cfg\x1ficed"))
        );
        assert_eq!(cfg_envs.get("RUSTFLAGS"), Some(&None));
        assert_eq!(cfg_envs.get("CARGO_BUILD_TARGET"), Some(&None));

        let cross_spec = BuildCommandSpec {
            args: vec![
                "build".to_string(),
                "--target".to_string(),
                "wasm32-unknown-unknown".to_string(),
            ],
            ..spec
        };
        let cross_cmd = build_step_command(Path::new("/proj"), &cross_spec, &[]);
        assert_eq!(cross_cmd.get_envs().count(), 0);
    }

    #[test]
    fn execute_build_step_with_env_reports_missing_tool_and_command_failure() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let missing_spec = BuildCommandSpec {
            runner: BuildRunner::Cargo,
            program: "draki-nonexistent-build-tool-xyz".to_string(),
            args: vec!["build".to_string()],
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            expected_binary_path: tmp.path().join("demo"),
        };
        let missing_err = execute_build_step_with_env(tmp.path(), &missing_spec, &[])
            .expect_err("missing program must return MissingExternalTool");
        assert!(matches!(
            missing_err,
            BundlerError::MissingExternalTool { ref tool, .. }
                if tool == "draki-nonexistent-build-tool-xyz"
        ));

        let failing_spec = BuildCommandSpec {
            runner: BuildRunner::Cargo,
            program: "cargo".to_string(),
            args: vec!["--definitely-invalid-draki-flag".to_string()],
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            expected_binary_path: tmp.path().join("demo"),
        };
        let fail_err = execute_build_step_with_env(tmp.path(), &failing_spec, &[])
            .expect_err("failing cargo invocation must return CommandFailed");
        assert!(matches!(
            fail_err,
            BundlerError::CommandFailed { ref stderr, .. } if !stderr.is_empty()
        ));
    }

    #[test]
    fn host_target_triple_respects_target_env() {
        let triple = host_target_triple();
        if cfg!(target_os = "linux") {
            if cfg!(target_env = "musl") {
                assert!(triple.contains("linux-musl"), "{triple}");
            } else {
                assert!(triple.contains("linux-gnu"), "{triple}");
            }
        } else if cfg!(target_os = "windows") {
            if cfg!(target_env = "gnu") {
                assert!(triple.contains("windows-gnu"), "{triple}");
            } else {
                assert!(triple.contains("windows-msvc"), "{triple}");
            }
        } else if cfg!(target_os = "macos") {
            assert!(triple.contains("apple-darwin"), "{triple}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn find_tool_in_dirs_requires_execute_permission() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("temp dir");
        let plain = tmp.path().join("wasm-opt");
        fs::write(&plain, b"#!/bin/sh\necho no\n").unwrap();
        fs::set_permissions(&plain, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(find_tool_in_dirs("wasm-opt", [tmp.path()]).is_none());
        fs::set_permissions(&plain, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            find_tool_in_dirs("wasm-opt", [tmp.path()]).as_deref(),
            Some(plain.as_path())
        );
    }

    #[test]
    fn inspect_wasm_layout_uses_lib_name_not_auxiliary_bin() {
        let tmp = tempfile::tempdir().expect("temp dir");
        fs::write(
            tmp.path().join("Cargo.toml"),
            r#"[package]
name = "gpui-wasm-studio"
version = "0.1.0"
edition = "2024"

[lib]
name = "gpui_wasm_studio"
crate-type = ["cdylib", "rlib"]

[[bin]]
name = "ssr_snapshot"
path = "src/bin/ssr_snapshot.rs"
"#,
        )
        .unwrap();
        let layout = inspect_wasm_cargo_layout(tmp.path()).expect("layout");
        assert!(layout.build_lib);
        assert_eq!(layout.artifact_name, "gpui_wasm_studio");

        for engine in [
            draki_runtime::EngineKind::Gpui,
            draki_runtime::EngineKind::Iced,
        ] {
            let plan = crate::plan_bundle(&crate::BundlePlanRequest {
                engine,
                target_dir: tmp.path().join("target"),
                binary_name: "ssr_snapshot".to_string(),
                host_triple: "aarch64-apple-darwin".to_string(),
                target: Some("wasm".to_string()),
                requested_formats: None,
                configured_formats: Vec::new(),
                runner: BuildRunner::Cargo,
                out_dir: None,
                explicit_binary: None,
                project_dir: Some(tmp.path().to_path_buf()),
                release: true,
                profile: None,
                emit_updater_manifest: false,
            })
            .expect("wasm plan");
            let cmd = plan.build_command.expect("build command");
            assert!(
                cmd.args.iter().any(|arg| arg == "--lib"),
                "{engine:?} {cmd:?}"
            );
            assert!(
                cmd.expected_binary_path.ends_with("gpui_wasm_studio.wasm"),
                "{engine:?} {}",
                cmd.expected_binary_path.display()
            );
            assert!(!cmd.expected_binary_path.ends_with("ssr_snapshot.wasm"));
        }

        // Custom `--profile wasm-release` emits `--profile wasm-release` (never `--release`)
        // and resolves `target/wasm32-unknown-unknown/wasm-release/<lib>.wasm`.
        let wasm_release_spec = plan_build_command(&BuildPlanInput {
            target_dir: &tmp.path().join("target"),
            binary_name: "gpui_wasm_studio",
            host_triple: "aarch64-apple-darwin",
            target_triple: "wasm32-unknown-unknown",
            target_platform: TargetPlatform::Wasm,
            requested_runner: BuildRunner::Cargo,
            release: true,
            profile: Some("wasm-release"),
            build_lib: true,
        });
        assert!(!wasm_release_spec.args.iter().any(|a| a == "--release"));
        assert!(
            wasm_release_spec
                .args
                .windows(2)
                .any(|w| w == ["--profile", "wasm-release"]),
            "expected `--profile wasm-release` in {:?}",
            wasm_release_spec.args
        );
        assert_eq!(
            wasm_release_spec.expected_binary_path,
            tmp.path()
                .join("target/wasm32-unknown-unknown/wasm-release/gpui_wasm_studio.wasm")
        );
    }
}
