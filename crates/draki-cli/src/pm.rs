use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Result, bail};

use crate::manifest::PackageJson;

/// Supported JavaScript/TypeScript package managers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageManager {
    Pnpm,
    Bun,
    Yarn,
    Npm,
}

impl PackageManager {
    pub fn program(self) -> &'static str {
        match self {
            Self::Pnpm => "pnpm",
            Self::Bun => "bun",
            Self::Yarn => "yarn",
            Self::Npm => "npm",
        }
    }

    /// Builds the argument vector to add packages with this package manager.
    pub fn add_args(self, packages: &[String], dev: bool) -> Vec<String> {
        let mut args = Vec::with_capacity(packages.len() + 2);
        match self {
            Self::Pnpm => {
                args.push("add".to_string());
                if dev {
                    args.push("-D".to_string());
                }
            }
            Self::Bun => {
                args.push("add".to_string());
                if dev {
                    args.push("-d".to_string());
                }
            }
            Self::Yarn => {
                args.push("add".to_string());
                if dev {
                    args.push("-D".to_string());
                }
            }
            Self::Npm => {
                args.push("install".to_string());
                if dev {
                    args.push("--save-dev".to_string());
                }
            }
        }
        args.push("--".to_string());
        args.extend(packages.iter().cloned());
        args
    }

    /// Executes `<pm> add <packages...>` in `project_dir`.
    pub fn run_add(self, project_dir: &Path, packages: &[String], dev: bool) -> Result<()> {
        let args = self.add_args(packages, dev);
        let program = crate::runner::resolve_local_program(project_dir, self.program());
        let status = Command::new(&program)
            .args(&args)
            .current_dir(project_dir)
            .status()
            .map_err(|err| {
                if err.kind() == std::io::ErrorKind::NotFound {
                    let hint = crate::runner::missing_toolchain_hint(&program, project_dir);
                    anyhow::Error::new(err).context(format!(
                        "failed to invoke `{program}` in {}: package manager `{program}` was not found on PATH\n  hint: {hint}",
                        project_dir.display()
                    ))
                } else {
                    anyhow::Error::new(err).context(format!(
                        "failed to invoke `{program}` in {}",
                        project_dir.display()
                    ))
                }
            })?;

        if !status.success() {
            bail!(
                "`{program} {}` failed with status {}",
                args.join(" "),
                status
            );
        }
        Ok(())
    }
}

/// Detects the JS package manager for `project_dir` by inspecting `package.json`'s
/// `packageManager` field and lockfiles, walking up ancestor directories for monorepos.
pub fn detect_package_manager(project_dir: &Path) -> PackageManager {
    for dir in project_dir.ancestors() {
        if let Some(pm) = detect_in_dir(dir) {
            return pm;
        }
    }
    PackageManager::Npm
}

fn detect_in_dir(dir: &Path) -> Option<PackageManager> {
    if let Some(pm) = detect_from_package_json(dir) {
        return Some(pm);
    }
    if dir.join("pnpm-lock.yaml").is_file() {
        return Some(PackageManager::Pnpm);
    }
    if dir.join("bun.lock").is_file() || dir.join("bun.lockb").is_file() {
        return Some(PackageManager::Bun);
    }
    if dir.join("yarn.lock").is_file() {
        return Some(PackageManager::Yarn);
    }
    if dir.join("package-lock.json").is_file() {
        return Some(PackageManager::Npm);
    }
    None
}

fn detect_from_package_json(dir: &Path) -> Option<PackageManager> {
    let raw = fs::read_to_string(dir.join("package.json")).ok()?;
    let pkg: PackageJson = serde_json::from_str(&raw).ok()?;
    let field = pkg.package_manager?;
    let name = field.split('@').next()?.trim();
    match name {
        "pnpm" => Some(PackageManager::Pnpm),
        "bun" => Some(PackageManager::Bun),
        "yarn" => Some(PackageManager::Yarn),
        "npm" => Some(PackageManager::Npm),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("draki-cli-pm-{label}-{}-{n}", std::process::id()));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn detects_package_manager_precedence_lockfiles_and_monorepo_ancestors() {
        let precedence = TestDir::new("precedence");
        fs::write(precedence.0.join("yarn.lock"), "").unwrap();
        fs::write(
            precedence.0.join("package.json"),
            r#"{"name": "demo", "packageManager": "pnpm@12.9.0"}"#,
        )
        .unwrap();
        assert_eq!(detect_package_manager(&precedence.0), PackageManager::Pnpm);

        let fallback = TestDir::new("bad-json");
        fs::write(fallback.0.join("package.json"), "{invalid").unwrap();
        fs::write(fallback.0.join("bun.lockb"), "").unwrap();
        assert_eq!(detect_package_manager(&fallback.0), PackageManager::Bun);

        let mono = TestDir::new("monorepo");
        let nested = mono.0.join("apps/desktop");
        fs::create_dir_all(&nested).unwrap();
        fs::write(mono.0.join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(detect_package_manager(&nested), PackageManager::Pnpm);

        for (label, lockfile, expected) in [
            ("bun-text", "bun.lock", PackageManager::Bun),
            ("yarn", "yarn.lock", PackageManager::Yarn),
            ("npm", "package-lock.json", PackageManager::Npm),
        ] {
            let dir = TestDir::new(label);
            fs::write(dir.0.join(lockfile), "").unwrap();
            assert_eq!(detect_package_manager(&dir.0), expected);
        }

        let empty = TestDir::new("empty");
        assert_eq!(detect_in_dir(&empty.0), None);
    }

    #[test]
    fn formats_add_args_for_each_package_manager() {
        let pkgs = vec!["@draki/ui".to_string(), "draki-icons".to_string()];

        assert_eq!(
            PackageManager::Pnpm.add_args(&pkgs, false),
            vec!["add", "--", "@draki/ui", "draki-icons"]
        );
        assert_eq!(
            PackageManager::Pnpm.add_args(&pkgs, true),
            vec!["add", "-D", "--", "@draki/ui", "draki-icons"]
        );
        assert_eq!(
            PackageManager::Bun.add_args(&pkgs, false),
            vec!["add", "--", "@draki/ui", "draki-icons"]
        );
        assert_eq!(
            PackageManager::Bun.add_args(&pkgs, true),
            vec!["add", "-d", "--", "@draki/ui", "draki-icons"]
        );
        assert_eq!(
            PackageManager::Yarn.add_args(&pkgs, false),
            vec!["add", "--", "@draki/ui", "draki-icons"]
        );
        assert_eq!(
            PackageManager::Yarn.add_args(&pkgs, true),
            vec!["add", "-D", "--", "@draki/ui", "draki-icons"]
        );
        assert_eq!(
            PackageManager::Npm.add_args(&pkgs, false),
            vec!["install", "--", "@draki/ui", "draki-icons"]
        );
        assert_eq!(
            PackageManager::Npm.add_args(&pkgs, true),
            vec!["install", "--save-dev", "--", "@draki/ui", "draki-icons"]
        );
    }
}
