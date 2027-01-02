//! Deterministic project & toolchain diagnostics (`draki doctor`) and route/entry preflight checks.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, bail};
use clap::Args;
use draki_bundler::host_target_triple;
use draki_runtime::{BundleFormat, TargetPlatform};
use serde::{Deserialize, Serialize};

use crate::bundle::CliBuildRunner;
use crate::config::{DrakiConfig, Engine, normalize_rel_config_path};
use crate::manifest::plan_project_sync_with;
use crate::pm::detect_package_manager;
use crate::runner::{find_local_tool, find_local_tsx, find_runner_script, resolve_abs_path};
use crate::scaffold::UPDATER_PLUS_VERSION;

/// Minimum Rust toolchain version required by Draki v0.3 (`edition = "2024"`).
pub const MIN_RUSTC_VERSION: (u32, u32, u32) = (1, 85, 0);
/// Minimum Node.js version supported for executing `@draki/core`'s TSX runner.
pub const MIN_NODE_VERSION: (u32, u32, u32) = (18, 0, 0);
/// Recommended Node.js LTS version for Draki v0.3 workspaces.
pub const RECOMMENDED_NODE_VERSION: (u32, u32, u32) = (20, 0, 0);

/// CLI arguments for `draki doctor`.
#[derive(Debug, Clone, Args)]
pub struct DoctorCli {
    /// Path to `draki.json`.
    #[arg(short, long, default_value = "draki.json")]
    pub config: PathBuf,
    /// Override or select the target engine configured in `draki.json`.
    #[arg(short, long, value_enum)]
    pub engine: Option<Engine>,
    /// Optional target Rust triple or platform (`wasm`, `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`).
    #[arg(short, long)]
    pub target: Option<String>,
    /// Optional cross-compilation runner (`auto`, `cargo`, `cross`, `cargo-xwin`).
    #[arg(long, value_enum, default_value_t = CliBuildRunner::Auto)]
    pub runner: CliBuildRunner,
    /// Validate DevTools compatibility against the active target.
    #[arg(long)]
    pub devtools: bool,
    /// Exit with a non-zero status code when warnings are reported in addition to failures.
    #[arg(long)]
    pub strict: bool,
    /// Emit structured JSON output.
    #[arg(long)]
    pub json: bool,
}

impl Default for DoctorCli {
    fn default() -> Self {
        Self {
            config: PathBuf::from("draki.json"),
            engine: None,
            target: None,
            runner: CliBuildRunner::Auto,
            devtools: false,
            strict: false,
            json: false,
        }
    }
}

/// Severity outcome of an individual `draki doctor` diagnostic check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

impl CheckStatus {
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Pass => "[PASS]",
            Self::Warn => "[WARN]",
            Self::Fail => "[FAIL]",
        }
    }
}

/// Single diagnostic check item emitted by `draki doctor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheck {
    pub id: String,
    pub title: String,
    pub status: CheckStatus,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl DoctorCheck {
    pub fn pass(
        id: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            status: CheckStatus::Pass,
            summary: summary.into(),
            hint: None,
        }
    }

    pub fn warn(
        id: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            status: CheckStatus::Warn,
            summary: summary.into(),
            hint: Some(hint.into()),
        }
    }

    pub fn fail(
        id: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            status: CheckStatus::Fail,
            summary: summary.into(),
            hint: Some(hint.into()),
        }
    }
}

/// Complete `draki doctor` diagnostic report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub ok: bool,
    pub strict: bool,
    pub project_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<Engine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub pass_count: usize,
    pub warn_count: usize,
    pub fail_count: usize,
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    fn from_checks(
        project_dir: &Path,
        engine: Option<Engine>,
        target: Option<String>,
        strict: bool,
        checks: Vec<DoctorCheck>,
    ) -> Self {
        let pass_count = checks
            .iter()
            .filter(|c| c.status == CheckStatus::Pass)
            .count();
        let warn_count = checks
            .iter()
            .filter(|c| c.status == CheckStatus::Warn)
            .count();
        let fail_count = checks
            .iter()
            .filter(|c| c.status == CheckStatus::Fail)
            .count();
        let ok = fail_count == 0 && (!strict || warn_count == 0);
        Self {
            ok,
            strict,
            project_dir: project_dir.display().to_string(),
            engine,
            target,
            pass_count,
            warn_count,
            fail_count,
            checks,
        }
    }
}

/// Outcome of probing a CLI binary on the host or inside `node_modules/.bin`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolProbeOutcome {
    Available { version_line: String },
    Missing,
    Failed { reason: String },
}

/// Pluggable environment adapter so `draki doctor` diagnostics can be unit- and integration-tested
/// deterministically across simulated toolchains and OS targets without mutating process `PATH`.
pub trait ToolchainProbe {
    fn host_triple(&self) -> &str;
    fn probe_tool(&self, project_dir: &Path, program: &str, args: &[&str]) -> ToolProbeOutcome;
    fn installed_rustup_targets(&self) -> Result<Vec<String>, String>;
}

/// Production [`ToolchainProbe`] querying the active host environment.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemToolchainProbe;

impl ToolchainProbe for SystemToolchainProbe {
    fn host_triple(&self) -> &str {
        host_target_triple()
    }

    fn probe_tool(&self, project_dir: &Path, program: &str, args: &[&str]) -> ToolProbeOutcome {
        let resolved = find_local_tool(project_dir, program)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| crate::runner::resolve_local_program(project_dir, program));

        match Command::new(&resolved)
            .args(args)
            .current_dir(project_dir)
            .output()
        {
            Ok(out) if out.status.success() => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                let first_line = stdout
                    .lines()
                    .chain(stderr.lines())
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or(program)
                    .to_string();
                ToolProbeOutcome::Available {
                    version_line: first_line,
                }
            }
            Ok(out) => ToolProbeOutcome::Failed {
                reason: format!("exited with {}", out.status),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => ToolProbeOutcome::Missing,
            Err(err) => ToolProbeOutcome::Failed {
                reason: err.to_string(),
            },
        }
    }

    fn installed_rustup_targets(&self) -> Result<Vec<String>, String> {
        let out = Command::new("rustup")
            .args(["target", "list", "--installed"])
            .output()
            .map_err(|err| err.to_string())?;
        if !out.status.success() {
            return Err(format!(
                "`rustup target list --installed` exited with {}",
                out.status
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect())
    }
}

/// Deterministic in-memory [`ToolchainProbe`] for unit and integration testing.
#[derive(Debug, Clone)]
pub struct MockToolchainProbe {
    pub host_triple: String,
    pub tools: BTreeMap<String, ToolProbeOutcome>,
    pub rustup_targets: Result<Vec<String>, String>,
}

impl Default for MockToolchainProbe {
    fn default() -> Self {
        Self::healthy_desktop()
    }
}

impl MockToolchainProbe {
    /// Constructs a healthy baseline desktop toolchain (`cargo`, `rustc`, `node`, `npm`, `pnpm`, `tsx`).
    pub fn healthy_desktop() -> Self {
        let mut tools = BTreeMap::new();
        tools.insert(
            "cargo".to_string(),
            ToolProbeOutcome::Available {
                version_line: "cargo 1.88.0".to_string(),
            },
        );
        tools.insert(
            "rustc".to_string(),
            ToolProbeOutcome::Available {
                version_line: "rustc 1.88.0".to_string(),
            },
        );
        tools.insert(
            "node".to_string(),
            ToolProbeOutcome::Available {
                version_line: "v22.14.0".to_string(),
            },
        );
        for (tool, ver) in [
            ("npm", "10.9.2"),
            ("pnpm", "10.6.0"),
            ("bun", "1.2.4"),
            ("yarn", "4.6.0"),
            ("tsx", "tsx v4.19.3"),
        ] {
            tools.insert(
                tool.to_string(),
                ToolProbeOutcome::Available {
                    version_line: ver.to_string(),
                },
            );
        }
        Self {
            host_triple: "aarch64-apple-darwin".to_string(),
            tools,
            rustup_targets: Ok(vec!["aarch64-apple-darwin".to_string()]),
        }
    }

    pub fn with_tool_available(
        mut self,
        program: impl Into<String>,
        version_line: impl Into<String>,
    ) -> Self {
        self.tools.insert(
            program.into(),
            ToolProbeOutcome::Available {
                version_line: version_line.into(),
            },
        );
        self
    }

    pub fn with_tool_missing(mut self, program: impl Into<String>) -> Self {
        self.tools.insert(program.into(), ToolProbeOutcome::Missing);
        self
    }

    pub fn with_rustup_targets(mut self, targets: Vec<&str>) -> Self {
        self.rustup_targets = Ok(targets.into_iter().map(ToOwned::to_owned).collect());
        self
    }
}

impl ToolchainProbe for MockToolchainProbe {
    fn host_triple(&self) -> &str {
        &self.host_triple
    }

    fn probe_tool(&self, project_dir: &Path, program: &str, _args: &[&str]) -> ToolProbeOutcome {
        if let Some(outcome) = self.tools.get(program) {
            return outcome.clone();
        }
        if find_local_tool(project_dir, program).is_some() {
            return ToolProbeOutcome::Available {
                version_line: format!("{program} (node_modules/.bin)"),
            };
        }
        ToolProbeOutcome::Missing
    }

    fn installed_rustup_targets(&self) -> Result<Vec<String>, String> {
        self.rustup_targets.clone()
    }
}

/// Runs `draki doctor` against the real system environment and writes the report to stdout.
pub fn cmd_doctor(cli: &DoctorCli) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    let report = run_doctor_with_probe(cli, &SystemToolchainProbe)?;
    render_doctor_report(&report, cli.json, &mut stdout)?;
    if !report.ok {
        if report.fail_count > 0 {
            bail!(
                "`draki doctor` found {} failing check(s) — follow the hints above to resolve them",
                report.fail_count
            );
        }
        bail!(
            "`draki doctor --strict` found {} warning(s) — resolve warnings or omit `--strict`",
            report.warn_count
        );
    }
    Ok(())
}

/// Renders a [`DoctorReport`] in human-readable text or pretty JSON format.
pub fn render_doctor_report(
    report: &DoctorReport,
    as_json: bool,
    out: &mut impl Write,
) -> Result<()> {
    if as_json {
        let json = serde_json::to_string_pretty(report)?;
        writeln!(out, "{json}")?;
        return Ok(());
    }

    let engine_label = report
        .engine
        .map(|e| e.to_string())
        .unwrap_or_else(|| "unconfigured".to_string());
    let target_label = report.target.as_deref().unwrap_or("host");
    writeln!(
        out,
        "Draki Doctor — project={} (engine={engine_label}, target={target_label})",
        report.project_dir
    )?;
    for check in &report.checks {
        writeln!(
            out,
            "  {} {}: {}",
            check.status.badge(),
            check.title,
            check.summary
        )?;
        if let Some(hint) = &check.hint {
            writeln!(out, "         hint: {hint}")?;
        }
    }
    writeln!(
        out,
        "Summary: {} passed, {} warning(s), {} failed",
        report.pass_count, report.warn_count, report.fail_count
    )?;
    Ok(())
}

/// Executes all `draki doctor` checks using the provided [`ToolchainProbe`].
pub fn run_doctor_with_probe(cli: &DoctorCli, probe: &dyn ToolchainProbe) -> Result<DoctorReport> {
    let abs_config = resolve_abs_path(&cli.config)?;
    let project_dir = abs_config
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let mut checks = vec![
        // 1. Legacy v0.1/v0.2 migration & stale config/package check.
        check_legacy_artifacts(&project_dir),
        // 2. Rust toolchain (`cargo` + `rustc` >= 1.85 for edition 2024).
        check_rust_toolchain(&project_dir, probe),
        // 3. Node.js toolchain (`node` >= 18, recommended >= 20).
        check_node_toolchain(&project_dir, probe),
        // 4. Detected JS package manager (`pnpm` / `bun` / `yarn` / `npm`).
        check_package_manager(&project_dir, probe),
    ];

    // 5. `draki.json` parsing & schema validation.
    let mut active_engine = cli.engine;
    let mut resolved_cfg: Option<DrakiConfig> = None;
    let mut raw_cfg: Option<DrakiConfig> = None;

    match DrakiConfig::load(&abs_config) {
        Ok(loaded_raw) => match loaded_raw.resolve_all_engines() {
            Ok(_) => match loaded_raw.resolve_for_engine(cli.engine) {
                Ok(res) => {
                    active_engine = Some(res.engine);
                    let engines_str = loaded_raw
                        .configured_engines()
                        .iter()
                        .map(|e| e.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    checks.push(DoctorCheck::pass(
                        "draki-config",
                        "draki.json schema",
                        format!(
                            "valid v0.3 config (active engine `{}`, configured: [{}])",
                            res.engine, engines_str
                        ),
                    ));
                    raw_cfg = Some(loaded_raw);
                    resolved_cfg = Some(res);
                }
                Err(err) => {
                    checks.push(DoctorCheck::fail(
                        "draki-config",
                        "draki.json schema",
                        err.to_string(),
                        "pass a configured `--engine` or declare the engine under `targets` in `draki.json`",
                    ));
                }
            },
            Err(err) => {
                checks.push(DoctorCheck::fail(
                    "draki-config",
                    "draki.json schema",
                    err.to_string(),
                    "fix the invalid field or conflicting target `outDir`/`fileName` in `draki.json`",
                ));
            }
        },
        Err(err) => {
            checks.push(DoctorCheck::fail(
                "draki-config",
                "draki.json schema",
                err.to_string(),
                "run `draki init .` in a new folder or fix `draki.json` syntax/fields",
            ));
        }
    }

    // 6. Route directory (`appDir`) & external `locales/` catalog validation.
    if let Some(cfg) = &resolved_cfg {
        checks.push(check_routes_and_locales(&project_dir, cfg));
    }

    // 7. `@draki/core` TypeScript/JS codegen runner & `tsx`.
    checks.push(check_ts_runner(&project_dir, probe));

    // 8. `Cargo.toml` companion engine crate & npm->Cargo dependency sync check.
    if let (Some(raw), Some(cfg)) = (&raw_cfg, &resolved_cfg) {
        checks.push(check_cargo_manifest(&project_dir, raw, cfg));
    }

    // 9. Target-specific WASM & cross-compilation runner checks.
    let target_triple_or_platform = resolve_target_context(cli, resolved_cfg.as_ref());
    if let Some((target_label, target_platform, target_triple)) = &target_triple_or_platform {
        append_target_checks(
            &mut checks,
            &project_dir,
            cli,
            resolved_cfg.as_ref(),
            *target_platform,
            target_triple,
            probe,
        );
        return Ok(DoctorReport::from_checks(
            &project_dir,
            active_engine,
            Some(target_label.clone()),
            cli.strict,
            checks,
        ));
    }

    Ok(DoctorReport::from_checks(
        &project_dir,
        active_engine,
        None,
        cli.strict,
        checks,
    ))
}

fn check_legacy_artifacts(project_dir: &Path) -> DoctorCheck {
    let mut issues = Vec::new();
    let mut hints = Vec::new();

    for legacy_cfg in ["uni.config.ts", "uni.config.js", "uni.json"] {
        if project_dir.join(legacy_cfg).exists() {
            issues.push(format!("legacy `{legacy_cfg}` file present"));
            hints.push(format!(
                "migrate `{legacy_cfg}` to `draki.json` and delete `{legacy_cfg}`"
            ));
        }
    }

    if project_dir.join("build.rs").is_file()
        && let Ok(content) = fs::read_to_string(project_dir.join("build.rs"))
        && (content.contains("draki") || content.contains("uni"))
    {
        issues.push("legacy codegen `build.rs` detected".to_string());
        hints.push(
            "Draki v0.3 runs TSX-to-Rust codegen directly via `draki build`/`draki dev` without `build.rs` — remove legacy codegen `build.rs`".to_string(),
        );
    }

    if let Ok(pkg_raw) = fs::read_to_string(project_dir.join("package.json"))
        && let Ok(pkg_json) = serde_json::from_str::<serde_json::Value>(&pkg_raw)
    {
        let mut stale_pkgs = Vec::new();
        for section in ["dependencies", "devDependencies", "peerDependencies"] {
            if let Some(obj) = pkg_json.get(section).and_then(serde_json::Value::as_object) {
                for key in obj.keys() {
                    if key.starts_with("@uni-ui/")
                        || key.starts_with("uni-plugin-")
                        || key == "uni-ui"
                    {
                        stale_pkgs.push(key.clone());
                    }
                }
            }
        }
        if !stale_pkgs.is_empty() {
            stale_pkgs.sort();
            stale_pkgs.dedup();
            issues.push(format!(
                "stale legacy npm package(s) in package.json: {}",
                stale_pkgs.join(", ")
            ));
            hints.push(
                "replace `@uni-ui/*` packages with `@draki/*` (`@draki/core`, `@draki/tailwind`, `@draki/iced-core`, `@draki/gpui-core`) and run `draki sync`".to_string(),
            );
        }
    }

    let mut outdated_updater: Option<String> = None;
    if let Ok(cargo_raw) = fs::read_to_string(project_dir.join("Cargo.toml"))
        && let Ok(cargo_doc) = toml::from_str::<toml::Value>(&cargo_raw)
    {
        for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
            if let Some(dep) = cargo_doc.get(section).and_then(|t| t.get("updater-plus")) {
                let ver_opt = dep
                    .as_str()
                    .or_else(|| dep.get("version").and_then(toml::Value::as_str));
                if let Some(ver_req) = ver_opt
                    && is_updater_plus_outdated(ver_req)
                {
                    outdated_updater = Some(ver_req.to_string());
                    break;
                }
            }
        }
    }

    if !issues.is_empty() {
        if let Some(ver_req) = outdated_updater {
            issues.push(format!(
                "`Cargo.toml` pins `updater-plus` to `{ver_req}` (recommended `{UPDATER_PLUS_VERSION}`)"
            ));
            hints.push(format!(
                "upgrade `updater-plus` in `Cargo.toml` to `\"{UPDATER_PLUS_VERSION}\"` (`default-features = false`)"
            ));
        }
        return DoctorCheck::fail(
            "legacy-migration",
            "v0.3 alignment",
            issues.join("; "),
            hints.join("; "),
        );
    }

    if let Some(ver_req) = outdated_updater {
        return DoctorCheck::warn(
            "legacy-migration",
            "v0.3 alignment",
            format!(
                "`Cargo.toml` pins `updater-plus` to `{ver_req}` (recommended v0.3 baseline is `{UPDATER_PLUS_VERSION}`)"
            ),
            format!(
                "upgrade `updater-plus` in `Cargo.toml` to `\"{UPDATER_PLUS_VERSION}\"` (`default-features = false`)"
            ),
        );
    }

    DoctorCheck::pass(
        "legacy-migration",
        "v0.3 alignment",
        "no stale `@uni-ui/*`, `uni.config.ts`, or legacy `build.rs` artifacts detected",
    )
}

fn is_updater_plus_outdated(version_req: &str) -> bool {
    let cleaned = version_req
        .trim()
        .trim_start_matches(['^', '~', '=', '>', '<', ' ']);
    let Some((maj, min, pat)) = parse_semver_triplet(cleaned) else {
        return false;
    };
    (maj, min, pat) < (0, 8, 1)
}

fn parse_semver_triplet(raw: &str) -> Option<(u32, u32, u32)> {
    let token = raw.split_whitespace().find(|part| {
        part.chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == 'v')
    })?;
    let stripped = token.trim_start_matches('v');
    let core = stripped.split(['-', '+']).next()?;
    let mut iter = core.split('.');
    let major: u32 = iter.next()?.parse().ok()?;
    let minor: u32 = iter.next().unwrap_or("0").parse().ok()?;
    let patch: u32 = iter.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

fn check_rust_toolchain(project_dir: &Path, probe: &dyn ToolchainProbe) -> DoctorCheck {
    let cargo_ver = match probe.probe_tool(project_dir, "cargo", &["--version"]) {
        ToolProbeOutcome::Available { version_line } => version_line,
        ToolProbeOutcome::Missing => {
            return DoctorCheck::fail(
                "rust-toolchain",
                "Rust toolchain",
                "`cargo` was not found on PATH",
                "install Rust (>= 1.85 for edition 2024) via rustup (`rustup toolchain install stable`) and ensure `~/.cargo/bin` is on PATH",
            );
        }
        ToolProbeOutcome::Failed { reason } => {
            return DoctorCheck::fail(
                "rust-toolchain",
                "Rust toolchain",
                format!("`cargo --version` failed ({reason})"),
                "reinstall or repair your active Rust toolchain with `rustup update stable`",
            );
        }
    };

    match probe.probe_tool(project_dir, "rustc", &["--version"]) {
        ToolProbeOutcome::Available { version_line } => {
            if let Some(ver) = parse_semver_triplet(&version_line)
                && ver < MIN_RUSTC_VERSION
            {
                return DoctorCheck::fail(
                    "rust-toolchain",
                    "Rust toolchain",
                    format!(
                        "detected `{version_line}`, which is older than Draki v0.3's minimum Rust {}.{}.{} (edition 2024)",
                        MIN_RUSTC_VERSION.0, MIN_RUSTC_VERSION.1, MIN_RUSTC_VERSION.2
                    ),
                    "upgrade Rust with `rustup update stable`",
                );
            }
            DoctorCheck::pass(
                "rust-toolchain",
                "Rust toolchain",
                format!("{cargo_ver}; {version_line}"),
            )
        }
        ToolProbeOutcome::Missing => DoctorCheck::fail(
            "rust-toolchain",
            "Rust toolchain",
            "`rustc` was not found on PATH",
            "install a complete Rust toolchain via `rustup toolchain install stable`",
        ),
        ToolProbeOutcome::Failed { reason } => DoctorCheck::fail(
            "rust-toolchain",
            "Rust toolchain",
            format!("`rustc --version` failed ({reason})"),
            "check `rustup show` and run `rustup update stable`",
        ),
    }
}

fn check_node_toolchain(project_dir: &Path, probe: &dyn ToolchainProbe) -> DoctorCheck {
    match probe.probe_tool(project_dir, "node", &["--version"]) {
        ToolProbeOutcome::Available { version_line } => {
            if let Some(ver) = parse_semver_triplet(&version_line) {
                if ver < MIN_NODE_VERSION {
                    return DoctorCheck::fail(
                        "node-toolchain",
                        "Node.js runtime",
                        format!(
                            "detected Node.js `{version_line}`, which is older than minimum v{}.{}.{}",
                            MIN_NODE_VERSION.0, MIN_NODE_VERSION.1, MIN_NODE_VERSION.2
                        ),
                        "install Node.js 20 LTS or newer (`mise use node@lts` or `fnm use --lts`)",
                    );
                }
                if ver < RECOMMENDED_NODE_VERSION {
                    return DoctorCheck::warn(
                        "node-toolchain",
                        "Node.js runtime",
                        format!(
                            "detected Node.js `{version_line}` (Node.js >= 20 LTS is recommended for Draki v0.3)"
                        ),
                        "upgrade to Node.js 20 LTS or 22 LTS (`mise use node@lts`)",
                    );
                }
            }
            DoctorCheck::pass(
                "node-toolchain",
                "Node.js runtime",
                format!("node {version_line}"),
            )
        }
        ToolProbeOutcome::Missing => DoctorCheck::fail(
            "node-toolchain",
            "Node.js runtime",
            "`node` was not found on PATH (required for compile-time TSX-to-Rust codegen)",
            "install Node.js 20 LTS or newer (`mise use node@lts`, `fnm install --lts`, or system package manager) and ensure `node` is on PATH",
        ),
        ToolProbeOutcome::Failed { reason } => DoctorCheck::fail(
            "node-toolchain",
            "Node.js runtime",
            format!("`node --version` failed ({reason})"),
            "verify your Node.js installation and PATH configuration",
        ),
    }
}

fn check_package_manager(project_dir: &Path, probe: &dyn ToolchainProbe) -> DoctorCheck {
    let pm = detect_package_manager(project_dir);
    let prog = pm.program();
    match probe.probe_tool(project_dir, prog, &["--version"]) {
        ToolProbeOutcome::Available { version_line } => DoctorCheck::pass(
            "package-manager",
            "JS package manager",
            format!("{prog} ({version_line})"),
        ),
        ToolProbeOutcome::Missing => {
            let hint = match prog {
                "pnpm" => "enable pnpm via `corepack enable pnpm` (or `npm install -g pnpm`)",
                "yarn" => "enable yarn via `corepack enable yarn`",
                "bun" => "install Bun or switch lockfile to `pnpm`/`npm`",
                _ => "install Node.js with `npm` on PATH",
            };
            DoctorCheck::warn(
                "package-manager",
                "JS package manager",
                format!("detected `{prog}` for this workspace, but `{prog}` was not found on PATH"),
                hint,
            )
        }
        ToolProbeOutcome::Failed { reason } => DoctorCheck::warn(
            "package-manager",
            "JS package manager",
            format!("`{prog} --version` failed ({reason})"),
            format!("repair `{prog}` on PATH"),
        ),
    }
}

fn check_routes_and_locales(project_dir: &Path, cfg: &DrakiConfig) -> DoctorCheck {
    let route_count = match validate_app_routes(project_dir, cfg) {
        Ok(count) => count,
        Err(err) => {
            return DoctorCheck::fail(
                "app-routes",
                "App routes & locales",
                err.to_string(),
                format!(
                    "create `{}/page.tsx` (or fix `\"appDir\"` in `draki.json`)",
                    cfg.app_dir
                ),
            );
        }
    };

    if let Some(i18n) = &cfg.i18n {
        let locales_rel = i18n.locales_dir.as_deref().unwrap_or("./locales");
        let locales_dir = project_dir.join(normalize_rel_config_path(locales_rel));
        if !locales_dir.is_dir() {
            return DoctorCheck::fail(
                "app-routes",
                "App routes & locales",
                format!(
                    "`i18n` is configured in `draki.json`, but locales directory `{}` does not exist",
                    locales_dir.display()
                ),
                format!(
                    "create `{locales_rel}/en.json` (or run `draki init <dir> --template i18n` as a reference)"
                ),
            );
        }
        let catalogs = collect_locale_catalogs(&locales_dir);
        if catalogs.is_empty() {
            return DoctorCheck::fail(
                "app-routes",
                "App routes & locales",
                format!(
                    "locales directory `{}` contains no `.json`, `.yml`, `.yaml`, or `.toml` catalog files",
                    locales_dir.display()
                ),
                format!("add at least one locale catalog such as `{locales_rel}/en.json`"),
            );
        }
        if let Some(default_locale) = &i18n.default_locale
            && !catalogs
                .iter()
                .any(|stem| stem.eq_ignore_ascii_case(default_locale))
        {
            return DoctorCheck::fail(
                "app-routes",
                "App routes & locales",
                format!(
                    "`i18n.defaultLocale` is `{default_locale}`, but no matching `{default_locale}.{{json,yml,yaml,toml}}` catalog exists in `{}` (found: {})",
                    locales_dir.display(),
                    catalogs.join(", ")
                ),
                format!(
                    "create `{locales_rel}/{default_locale}.json` or update `\"i18n.defaultLocale\"` in `draki.json`"
                ),
            );
        }
        return DoctorCheck::pass(
            "app-routes",
            "App routes & locales",
            format!(
                "discovered {route_count} route page(s) in `{}` and {} locale catalog(s) in `{locales_rel}`",
                cfg.app_dir,
                catalogs.len()
            ),
        );
    }

    DoctorCheck::pass(
        "app-routes",
        "App routes & locales",
        format!(
            "discovered {route_count} route page(s) in `{}`",
            cfg.app_dir
        ),
    )
}

fn collect_locale_catalogs(locales_dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(locales_dir) else {
        return Vec::new();
    };
    let mut stems = Vec::new();
    for entry in entries.filter_map(std::result::Result::ok) {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !matches!(
            ext.to_ascii_lowercase().as_str(),
            "json" | "yml" | "yaml" | "toml"
        ) {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            stems.push(stem.to_string());
        }
    }
    stems.sort();
    stems.dedup();
    stems
}

fn check_ts_runner(project_dir: &Path, probe: &dyn ToolchainProbe) -> DoctorCheck {
    let pm = detect_package_manager(project_dir).program();
    let Ok(runner_path) = find_runner_script(project_dir) else {
        return DoctorCheck::fail(
            "ts-runner",
            "@draki/core codegen runner",
            format!(
                "`@draki/core` runner was not found in `node_modules` from {}",
                project_dir.display()
            ),
            format!("install JS dependencies with `{pm} install`"),
        );
    };

    let is_ts = runner_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ts"));
    if is_ts
        && find_local_tsx(project_dir).is_none()
        && !matches!(
            probe.probe_tool(project_dir, "tsx", &["--version"]),
            ToolProbeOutcome::Available { .. }
        )
    {
        return DoctorCheck::fail(
            "ts-runner",
            "@draki/core codegen runner",
            format!(
                "found TypeScript runner `{}`, but `tsx` is not installed in `node_modules/.bin` or on PATH",
                runner_path.display()
            ),
            format!("install `tsx` with `{pm} add -D tsx` or run `{pm} install`"),
        );
    }

    DoctorCheck::pass(
        "ts-runner",
        "@draki/core codegen runner",
        format!("located runner at {}", runner_path.display()),
    )
}

fn check_cargo_manifest(
    project_dir: &Path,
    raw_cfg: &DrakiConfig,
    resolved_cfg: &DrakiConfig,
) -> DoctorCheck {
    let cargo_path = project_dir.join("Cargo.toml");
    let Ok(cargo_raw) = fs::read_to_string(&cargo_path) else {
        return DoctorCheck::fail(
            "cargo-manifest",
            "Cargo.toml & crate sync",
            format!("`Cargo.toml` not found at {}", cargo_path.display()),
            "run `draki init .` or restore `Cargo.toml` in the project root",
        );
    };
    let Ok(cargo_doc) = toml::from_str::<toml::Value>(&cargo_raw) else {
        return DoctorCheck::fail(
            "cargo-manifest",
            "Cargo.toml & crate sync",
            format!("failed to parse TOML in {}", cargo_path.display()),
            "fix TOML syntax errors in `Cargo.toml`",
        );
    };

    let companion = resolved_cfg.engine.companion_crate();
    let has_companion = cargo_doc
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .is_some_and(|deps| deps.contains_key(companion));

    if !has_companion {
        return DoctorCheck::fail(
            "cargo-manifest",
            "Cargo.toml & crate sync",
            format!(
                "missing companion crate `{companion}` in `[dependencies]` for engine `{}`",
                resolved_cfg.engine
            ),
            format!("run `draki sync` or `cargo add {companion}`"),
        );
    }

    if project_dir.join("package.json").is_file() {
        match plan_project_sync_with(project_dir, resolved_cfg.engine, raw_cfg.is_multi_engine()) {
            Ok(plan) if !plan.actions.is_empty() => {
                let pending: Vec<&str> =
                    plan.actions.iter().map(|a| a.crate_name.as_str()).collect();
                return DoctorCheck::warn(
                    "cargo-manifest",
                    "Cargo.toml & crate sync",
                    format!(
                        "`Cargo.toml` has {} unsynced Draki crate action(s): {}",
                        plan.actions.len(),
                        pending.join(", ")
                    ),
                    "run `draki sync` to synchronize `Cargo.toml` with installed Draki npm packages",
                );
            }
            Ok(plan) if !plan.missing_packages.is_empty() => {
                return DoctorCheck::warn(
                    "cargo-manifest",
                    "Cargo.toml & crate sync",
                    format!(
                        "Draki npm package(s) listed in `package.json` are missing from `node_modules`: {}",
                        plan.missing_packages.join(", ")
                    ),
                    format!(
                        "run `{} install` and then `draki sync`",
                        detect_package_manager(project_dir).program()
                    ),
                );
            }
            Ok(_) => {}
            Err(err) => {
                return DoctorCheck::fail(
                    "cargo-manifest",
                    "Cargo.toml & crate sync",
                    err.to_string(),
                    "ensure installed Draki packages are compatible with the active engine in `draki.json`",
                );
            }
        }
    }

    DoctorCheck::pass(
        "cargo-manifest",
        "Cargo.toml & crate sync",
        format!("`{companion}` present and Cargo dependencies are in sync"),
    )
}

fn resolve_target_context(
    cli: &DoctorCli,
    resolved_cfg: Option<&DrakiConfig>,
) -> Option<(String, TargetPlatform, String)> {
    if let Some(raw_target) = cli
        .target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let lower = raw_target.to_ascii_lowercase();
        if lower == "wasm" || lower.starts_with("wasm32") {
            let triple = if lower == "wasm" {
                TargetPlatform::Wasm.default_triple().to_string()
            } else {
                raw_target.to_string()
            };
            return Some((raw_target.to_string(), TargetPlatform::Wasm, triple));
        }
        if lower == "macos" || lower.contains("apple-darwin") {
            let triple = if lower == "macos" {
                TargetPlatform::Macos.default_triple().to_string()
            } else {
                raw_target.to_string()
            };
            return Some((raw_target.to_string(), TargetPlatform::Macos, triple));
        }
        if lower == "linux" || lower.contains("unknown-linux") {
            let triple = if lower == "linux" {
                TargetPlatform::Linux.default_triple().to_string()
            } else {
                raw_target.to_string()
            };
            return Some((raw_target.to_string(), TargetPlatform::Linux, triple));
        }
        if lower == "windows" || lower.contains("pc-windows") {
            let triple = if lower == "windows" {
                TargetPlatform::Windows.default_triple().to_string()
            } else {
                raw_target.to_string()
            };
            return Some((raw_target.to_string(), TargetPlatform::Windows, triple));
        }
    }

    if let Some(cfg) = resolved_cfg
        && cfg.bundle.as_ref().is_some_and(|b| {
            !b.targets.is_empty() && b.targets.iter().all(|fmt| *fmt == BundleFormat::Wasm)
        })
    {
        return Some((
            "wasm".to_string(),
            TargetPlatform::Wasm,
            TargetPlatform::Wasm.default_triple().to_string(),
        ));
    }

    if cli.runner != CliBuildRunner::Auto && cli.runner != CliBuildRunner::Cargo {
        let host = host_target_triple();
        let platform = infer_platform_from_triple(host).unwrap_or(TargetPlatform::Linux);
        return Some((host.to_string(), platform, host.to_string()));
    }

    None
}

fn infer_platform_from_triple(triple: &str) -> Option<TargetPlatform> {
    let lower = triple.to_ascii_lowercase();
    if lower.starts_with("wasm32") {
        Some(TargetPlatform::Wasm)
    } else if lower.contains("apple-darwin") {
        Some(TargetPlatform::Macos)
    } else if lower.contains("linux") {
        Some(TargetPlatform::Linux)
    } else if lower.contains("windows") {
        Some(TargetPlatform::Windows)
    } else {
        None
    }
}

fn append_target_checks(
    checks: &mut Vec<DoctorCheck>,
    project_dir: &Path,
    cli: &DoctorCli,
    resolved_cfg: Option<&DrakiConfig>,
    target_platform: TargetPlatform,
    target_triple: &str,
    probe: &dyn ToolchainProbe,
) {
    let effective_devtools = cli.devtools || resolved_cfg.is_some_and(|c| c.devtools);

    if target_platform == TargetPlatform::Wasm {
        if effective_devtools {
            checks.push(DoctorCheck::fail(
                "wasm-devtools",
                "WASM DevTools compatibility",
                "DevTools IPC is desktop-only and cannot be enabled when targeting WebAssembly",
                "omit `--devtools` and set `\"devtools\": false` (or override `targets.<engine>.devtools = false`) when bundling for WASM",
            ));
        }

        match probe.installed_rustup_targets() {
            Ok(targets) if targets.iter().any(|t| t == target_triple) => {
                checks.push(DoctorCheck::pass(
                    "wasm-rustup-target",
                    "Rust WASM target",
                    format!("rustup target `{target_triple}` is installed"),
                ));
            }
            Ok(_) => {
                checks.push(DoctorCheck::fail(
                    "wasm-rustup-target",
                    "Rust WASM target",
                    format!("rustup target `{target_triple}` is not installed"),
                    format!("run `rustup target add {target_triple}`"),
                ));
            }
            Err(reason) => {
                checks.push(DoctorCheck::warn(
                    "wasm-rustup-target",
                    "Rust WASM target",
                    format!("could not verify installed rustup targets ({reason})"),
                    format!("ensure `{target_triple}` is installed via `rustup target add {target_triple}`"),
                ));
            }
        }

        match probe.probe_tool(project_dir, "wasm-bindgen", &["--version"]) {
            ToolProbeOutcome::Available { version_line } => {
                checks.push(DoctorCheck::pass(
                    "wasm-bindgen",
                    "wasm-bindgen CLI",
                    version_line,
                ));
            }
            ToolProbeOutcome::Missing => {
                checks.push(DoctorCheck::fail(
                    "wasm-bindgen",
                    "wasm-bindgen CLI",
                    "`wasm-bindgen` was not found on PATH (required for `draki bundle --target wasm`)",
                    "install `wasm-bindgen-cli` via `cargo install -f wasm-bindgen-cli`",
                ));
            }
            ToolProbeOutcome::Failed { reason } => {
                checks.push(DoctorCheck::fail(
                    "wasm-bindgen",
                    "wasm-bindgen CLI",
                    format!("`wasm-bindgen --version` failed ({reason})"),
                    "reinstall `wasm-bindgen-cli` via `cargo install -f wasm-bindgen-cli`",
                ));
            }
        }

        let optimize_enabled = resolved_cfg
            .and_then(|c| c.bundle.as_ref())
            .and_then(|b| b.wasm.optimize)
            .unwrap_or(true);
        if optimize_enabled {
            match probe.probe_tool(project_dir, "wasm-opt", &["--version"]) {
                ToolProbeOutcome::Available { version_line } => {
                    checks.push(DoctorCheck::pass(
                        "wasm-opt",
                        "wasm-opt optimizer",
                        version_line,
                    ));
                }
                ToolProbeOutcome::Missing | ToolProbeOutcome::Failed { .. } => {
                    checks.push(DoctorCheck::warn(
                        "wasm-opt",
                        "wasm-opt optimizer",
                        "`wasm-opt` was not found on PATH (WASM bundles will skip `-Oz` binary size optimization)",
                        "install `binaryen` (`wasm-opt`) or set `\"bundle\": { \"wasm\": { \"optimize\": false } }` in `draki.json`",
                    ));
                }
            }
        }
        return;
    }

    let host_platform = infer_platform_from_triple(probe.host_triple());
    let needs_cross = cli.runner == CliBuildRunner::Cross
        || (cli.runner == CliBuildRunner::Auto
            && target_platform == TargetPlatform::Linux
            && host_platform != Some(TargetPlatform::Linux));
    let needs_xwin = cli.runner == CliBuildRunner::CargoXwin
        || (cli.runner == CliBuildRunner::Auto
            && target_platform == TargetPlatform::Windows
            && host_platform != Some(TargetPlatform::Windows));

    if needs_cross {
        match probe.probe_tool(project_dir, "cross", &["--version"]) {
            ToolProbeOutcome::Available { version_line } => {
                checks.push(DoctorCheck::pass(
                    "cross-runner",
                    "cross build runner",
                    version_line,
                ));
            }
            ToolProbeOutcome::Missing | ToolProbeOutcome::Failed { .. } => {
                checks.push(DoctorCheck::fail(
                    "cross-runner",
                    "cross build runner",
                    format!("`cross` is required to cross-compile for `{target_triple}` from `{}`", probe.host_triple()),
                    "install `cross` via `cargo install cross --locked` (with Docker/Podman running) or build natively on Linux",
                ));
            }
        }
    } else if needs_xwin {
        match probe.probe_tool(project_dir, "cargo-xwin", &["--version"]) {
            ToolProbeOutcome::Available { version_line } => {
                checks.push(DoctorCheck::pass(
                    "cargo-xwin-runner",
                    "cargo-xwin build runner",
                    version_line,
                ));
            }
            ToolProbeOutcome::Missing | ToolProbeOutcome::Failed { .. } => {
                checks.push(DoctorCheck::fail(
                    "cargo-xwin-runner",
                    "cargo-xwin build runner",
                    format!(
                        "`cargo-xwin` is required to cross-compile for `{target_triple}` from `{}`",
                        probe.host_triple()
                    ),
                    "install `cargo-xwin` via `cargo install cargo-xwin --locked`",
                ));
            }
        }
    }
}

/// Validates that `cfg.app_dir` exists, is a directory, has valid dynamic route bracket segments,
/// has no orphaned `page.rs` files without a companion `page.tsx`/`page.mdx`, and contains at least
/// one `page.tsx` or `page.mdx` route file.
pub fn validate_app_routes(project_dir: &Path, cfg: &DrakiConfig) -> Result<usize> {
    let app_rel = normalize_rel_config_path(&cfg.app_dir);
    let app_dir = project_dir.join(&app_rel);
    if !app_dir.exists() {
        bail!(
            "app routes directory `{}` (configured via `\"appDir\": \"{}\"` in draki.json) does not exist\n  hint: create `{}/page.tsx` or update `\"appDir\"` in `draki.json`",
            app_dir.display(),
            cfg.app_dir,
            cfg.app_dir.trim_end_matches(['/', '\\'])
        );
    }
    if !app_dir.is_dir() {
        bail!(
            "configured `appDir` path `{}` is not a directory — set `\"appDir\"` in `draki.json` to your routes folder (for example `\"./app\"`)",
            app_dir.display()
        );
    }

    let mut page_count = 0usize;
    scan_route_dir(&app_dir, &app_dir, &mut page_count)?;

    if page_count == 0 {
        bail!(
            "no `page.tsx` or `page.mdx` route files found under `{}` (`\"appDir\": \"{}\"`)\n  hint: add an entrypoint route at `{}/page.tsx` (or run `draki init` in a new folder)",
            app_dir.display(),
            cfg.app_dir,
            cfg.app_dir.trim_end_matches(['/', '\\'])
        );
    }
    Ok(page_count)
}

fn scan_route_dir(root_app_dir: &Path, dir: &Path, page_count: &mut usize) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|err| {
        anyhow::anyhow!("failed to read route directory {}: {err}", dir.display())
    })?;

    let mut has_view_page = false;
    let mut has_rust_page = false;
    let mut subdirs = Vec::new();

    for entry in entries {
        let entry = entry?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if name == ".draki" || name == "node_modules" || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            validate_route_segment_name(root_app_dir, &path, name)?;
            subdirs.push(path);
        } else if file_type.is_file() {
            if name == "page.tsx" || name == "page.mdx" {
                has_view_page = true;
                *page_count += 1;
            } else if name == "page.jsx" || name == "page.js" {
                bail!(
                    "unsupported route filename `{}` — Draki compiles typed `.tsx` or `.mdx` routes; rename it to `page.tsx`",
                    path.display()
                );
            } else if name == "page.rs" {
                has_rust_page = true;
            }
        }
    }

    if has_rust_page && !has_view_page {
        let rel = dir.strip_prefix(root_app_dir).unwrap_or(dir);
        let rel_display = if rel.as_os_str().is_empty() {
            "page.tsx".to_string()
        } else {
            format!("{}/page.tsx", rel.display())
        };
        bail!(
            "found `{}` without a companion `page.tsx` or `page.mdx` view in `{}`\n  hint: create `{rel_display}` alongside `page.rs` so Draki can bind its `#[draki_model]` state and `#[draki_actions]` handlers",
            dir.join("page.rs").display(),
            dir.display()
        );
    }

    subdirs.sort();
    for subdir in subdirs {
        scan_route_dir(root_app_dir, &subdir, page_count)?;
    }
    Ok(())
}

fn validate_route_segment_name(root_app_dir: &Path, dir: &Path, segment: &str) -> Result<()> {
    let rel = dir.strip_prefix(root_app_dir).unwrap_or(dir);
    let open_brackets = segment.chars().filter(|&c| c == '[').count();
    let close_brackets = segment.chars().filter(|&c| c == ']').count();
    if open_brackets != close_brackets {
        bail!(
            "malformed dynamic route segment `{}` in `{}`: unbalanced `[` / `]` brackets\n  hint: name dynamic route folders `[id]` or `[...slug]`",
            segment,
            rel.display()
        );
    }
    if segment.starts_with('[') && segment.ends_with(']') {
        let inner = &segment[1..segment.len() - 1];
        let param = inner.strip_prefix("...").unwrap_or(inner);
        let valid_ident = !param.is_empty()
            && param
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && param.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid_ident {
            bail!(
                "invalid dynamic route parameter `{segment}` in `{}`: parameter name must be a valid Rust/TS identifier (for example `[id]` or `[...slug]`)",
                rel.display()
            );
        }
    }
    Ok(())
}

/// Validates the `--entry <PATH>` passed to `draki eval` upfront with actionable guidance.
pub fn validate_eval_entry_path(entry: &Path) -> Result<PathBuf> {
    if entry.as_os_str().is_empty() || entry.to_string_lossy().trim().is_empty() {
        bail!(
            "`--entry` path must not be empty — pass a `.tsx` or `.mdx` file such as `draki eval --entry app/page.tsx`"
        );
    }
    let abs_entry = resolve_abs_path(entry)?;
    if !abs_entry.exists() {
        bail!(
            "eval entry file not found at `{}`\n  hint: pass an existing `.tsx` or `.mdx` route/component file (for example `draki eval --entry app/page.tsx`)",
            abs_entry.display()
        );
    }
    if abs_entry.is_dir() {
        let suggested_page = abs_entry.join("page.tsx");
        let hint = if suggested_page.is_file() {
            format!("did you mean `--entry {}`?", suggested_page.display())
        } else {
            "pass a `.tsx` or `.mdx` file rather than a directory".to_string()
        };
        bail!(
            "eval `--entry` path `{}` is a directory, not a file\n  hint: {hint}",
            abs_entry.display()
        );
    }
    let valid_ext = abs_entry
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "tsx" | "mdx" | "ts" | "jsx"
            )
        });
    if !valid_ext {
        bail!(
            "unsupported eval `--entry` extension on `{}` — expected a `.tsx` or `.mdx` view file (for example `app/page.tsx` or `app/layout.tsx`)",
            abs_entry.display()
        );
    }
    Ok(abs_entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scaffold::{InitOptions, InitTemplate, init_project_with_options};

    #[test]
    fn parse_semver_triplet_handles_cargo_rustc_and_node_banners() {
        assert_eq!(
            parse_semver_triplet("rustc 1.88.0 (abc 2026-06-01)"),
            Some((1, 88, 0))
        );
        assert_eq!(parse_semver_triplet("v22.14.0"), Some((22, 14, 0)));
        assert_eq!(parse_semver_triplet("1.85.0-nightly"), Some((1, 85, 0)));
        assert_eq!(parse_semver_triplet("10.9"), Some((10, 9, 0)));
        assert!(is_updater_plus_outdated("0.7.4"));
        assert!(is_updater_plus_outdated("^0.8.0"));
        assert!(!is_updater_plus_outdated("0.8.1"));
        assert!(!is_updater_plus_outdated("0.9.0"));
    }

    #[test]
    fn doctor_passes_cleanly_on_fresh_v03_desktop_scaffold_with_mock_runner() {
        let tmp = tempfile::tempdir().expect("tempdir");
        init_project_with_options(
            tmp.path(),
            Engine::Gpui,
            &InitOptions {
                explicit_name: Some("studio-pro"),
                template: InitTemplate::Desktop,
                i18n: false,
                updater: false,
            },
        )
        .expect("scaffold desktop project");

        // Install mock `@draki/core` + companion packages so runner & sync checks pass offline.
        for pkg in [
            "@draki/core",
            "@draki/tailwind",
            "@draki/gpui-core",
            "@draki/i18n",
            "@draki/plugin-updater",
        ] {
            let pkg_dir = tmp.path().join("node_modules").join(pkg);
            fs::create_dir_all(&pkg_dir).unwrap();
            fs::write(
                pkg_dir.join("package.json"),
                format!(r#"{{"name": "{pkg}", "version": "0.3.0"}}"#),
            )
            .unwrap();
        }
        let dist_dir = tmp.path().join("node_modules/@draki/core/dist");
        fs::create_dir_all(&dist_dir).unwrap();
        fs::write(dist_dir.join("runner.js"), "export {};\n").unwrap();

        let cli = DoctorCli {
            config: tmp.path().join("draki.json"),
            strict: true,
            ..DoctorCli::default()
        };
        let probe = MockToolchainProbe::healthy_desktop();
        let report = run_doctor_with_probe(&cli, &probe).expect("run doctor");
        assert!(report.ok, "expected healthy report, got: {report:#?}");
        assert_eq!(report.fail_count, 0);
        assert_eq!(report.warn_count, 0);
        assert_eq!(report.engine, Some(Engine::Gpui));
    }
}
