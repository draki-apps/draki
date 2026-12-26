//! Target triple resolution, cross-compile runner selection, and Cargo build execution.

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
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "x86_64-unknown-linux-gnu"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "aarch64-unknown-linux-gnu"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "x86_64-pc-windows-msvc"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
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

    let platform = TargetPlatform::from_triple(raw).ok_or_else(|| {
        BundlerError::UnsupportedTarget {
            triple: raw.to_string(),
        }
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

/// Plans the exact compilation command and expected output binary path without executing anything.
#[allow(clippy::too_many_arguments)]
pub fn plan_build_command(
    target_dir: &Path,
    binary_name: &str,
    host_triple: &str,
    target_triple: &str,
    target_platform: TargetPlatform,
    requested_runner: BuildRunner,
    release: bool,
) -> BuildCommandSpec {
    let runner = resolve_runner(requested_runner, host_triple, target_triple, target_platform);
    let is_cross_or_wasm = !host_triple.eq_ignore_ascii_case(target_triple)
        || target_platform == TargetPlatform::Wasm;

    let (program, mut args) = match runner {
        BuildRunner::Auto | BuildRunner::Cargo => ("cargo".to_string(), vec!["build".to_string()]),
        BuildRunner::Cross => ("cross".to_string(), vec!["build".to_string()]),
        BuildRunner::CargoXwin => (
            "cargo".to_string(),
            vec!["xwin".to_string(), "build".to_string()],
        ),
    };

    if release {
        args.push("--release".to_string());
    }

    if is_cross_or_wasm {
        args.push("--target".to_string());
        args.push(target_triple.to_string());
    }

    if target_platform != TargetPlatform::Wasm && !binary_name.is_empty() {
        args.push("--bin".to_string());
        args.push(binary_name.to_string());
    }

    let profile = if release { "release" } else { "debug" };
    let artifact_dir = if is_cross_or_wasm {
        target_dir.join(target_triple).join(profile)
    } else {
        target_dir.join(profile)
    };

    let artifact_file = match target_platform {
        TargetPlatform::Windows => format!("{binary_name}.exe"),
        TargetPlatform::Wasm => format!("{}.wasm", binary_name.replace('-', "_")),
        TargetPlatform::Macos | TargetPlatform::Linux => binary_name.to_string(),
    };

    BuildCommandSpec {
        runner,
        program,
        args,
        target_triple: target_triple.to_string(),
        target_platform,
        expected_binary_path: artifact_dir.join(artifact_file),
    }
}

/// Executes a planned [`BuildCommandSpec`] in `project_dir`.
pub fn execute_build_step(project_dir: &Path, spec: &BuildCommandSpec) -> Result<()> {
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

    let output = Command::new(&spec.program)
        .args(&spec.args)
        .current_dir(project_dir)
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

/// Resolves an executable named `tool` on `PATH` (handling `.exe` on Windows).
pub fn find_tool_on_path(tool: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(tool);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{tool}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}
