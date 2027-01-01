//! Interactive live-watch development workflow (`draki dev`) and debug launch helpers.

use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::config::{DrakiConfig, Engine};
use crate::runner::{
    AmbientRustflags, WarmRunner, build_cargo_command, build_engine_cfg_env, canonicalize_clean,
    resolve_abs_path, spawn_in_process_group, strip_windows_verbatim_prefix,
};

/// Minimum supported frame capture rate for DevTools session recording.
pub const MIN_RECORD_FPS: u32 = 1;
/// Maximum supported frame capture rate for DevTools session recording.
pub const MAX_RECORD_FPS: u32 = 60;
/// Default frame capture rate when `--record-fps` is not specified.
pub const DEFAULT_RECORD_FPS: u32 = 15;

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(250);
const DEBOUNCE_MAX: Duration = Duration::from_millis(1500);
const TERM_GRACE_PERIOD: Duration = Duration::from_millis(2000);
const TERM_GRACE_RECORDING: Duration = Duration::from_millis(5000);
const SHUTDOWN_POLL_INTERVAL: Duration = Duration::from_millis(50);
const WATCH_CHANNEL_CAPACITY: usize = 64;

/// Optional DevTools session recording settings forwarded via environment variables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordEnvConfig {
    pub record: bool,
    pub record_out: Option<PathBuf>,
    pub record_fps: Option<u32>,
    pub pointer_overlay: bool,
}

impl RecordEnvConfig {
    /// Returns `true` when session recording should auto-start on launch (`--record` or `--record-out`).
    pub fn recording_enabled(&self) -> bool {
        self.record || self.record_out.is_some()
    }

    /// Returns `true` when the live pointer trail and click ripple overlay should be enabled.
    pub fn overlay_enabled(&self) -> bool {
        self.pointer_overlay || self.recording_enabled()
    }

    /// Returns `true` when any recording or overlay setting requires DevTools to be active.
    pub fn implies_devtools(&self) -> bool {
        self.overlay_enabled()
    }

    /// Returns the effective capture FPS clamped to `1..=60`, defaulting to `15`.
    pub fn effective_fps(&self) -> u32 {
        self.record_fps
            .unwrap_or(DEFAULT_RECORD_FPS)
            .clamp(MIN_RECORD_FPS, MAX_RECORD_FPS)
    }
}

/// Configuration for [`run_dev_loop`].
#[derive(Debug, Clone)]
pub struct DevOptions {
    pub config: PathBuf,
    pub engine: Option<Engine>,
    pub devtools_endpoint: Option<String>,
    pub codemap: Option<PathBuf>,
    pub iced_debug: bool,
    pub time_travel: bool,
    pub codegen_only: bool,
    pub record: RecordEnvConfig,
}

/// Returns `true` for source files that should trigger a live codegen/rebuild pass,
/// ignoring generated outputs, build artifacts, dependency trees, and VCS metadata.
pub fn is_watched_source_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if !matches!(
        ext.to_ascii_lowercase().as_str(),
        "tsx" | "ts" | "mdx" | "rs" | "css" | "json"
    ) {
        return false;
    }
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(".draki-codemap.json"))
    {
        return false;
    }

    let mut prev_is_src = false;
    for component in path.components() {
        let Component::Normal(segment) = component else {
            prev_is_src = false;
            continue;
        };
        let Some(name) = segment.to_str() else {
            prev_is_src = false;
            continue;
        };
        if matches!(name, ".draki" | "node_modules" | "target" | ".git")
            || name.starts_with(".draki.")
        {
            return false;
        }
        if prev_is_src && name == "generated" {
            return false;
        }
        prev_is_src = name == "src";
    }
    true
}

/// Parameters for [`build_cargo_debug_args`].
#[derive(Debug, Clone, Copy)]
pub struct CargoDebugArgs<'a> {
    pub subcommand: &'a str,
    pub engine: Engine,
    pub release: bool,
    pub devtools: bool,
    pub iced_debug: bool,
    pub time_travel: bool,
}

/// Builds Cargo CLI arguments for building or running an app with engine-specific debug flags.
pub fn build_cargo_debug_args(spec: &CargoDebugArgs<'_>) -> Vec<String> {
    let mut args = vec![spec.subcommand.to_string()];
    if spec.release {
        args.push("--release".to_string());
    }

    let mut features = Vec::new();
    match spec.engine {
        Engine::Iced => {
            if spec.devtools {
                features.push("draki-iced-core/devtools");
            }
            if spec.time_travel {
                // `iced/time-travel` already enables `iced/debug` in iced 0.14.
                features.push("iced/time-travel");
            } else if spec.iced_debug {
                features.push("iced/debug");
            }
        }
        Engine::Gpui => {
            if spec.devtools {
                if spec.release {
                    // Release builds enable only the zero-overhead dormant IPC bridge (`devtools`),
                    // excluding the in-app GPUI Inspector UI and ScreenCaptureKit/xcap dependencies.
                    features.push("draki-gpui-core/devtools");
                } else {
                    features.push("draki-gpui-core/inspector");
                }
            }
        }
    }

    if !features.is_empty() {
        args.push("--features".to_string());
        args.push(features.join(","));
    }

    args
}

/// Builds DevTools environment variables (`DRAKI_DEVTOOLS` and optional
/// `DRAKI_DEVTOOLS_ENDPOINT`) when DevTools is enabled.
pub fn build_devtools_env(devtools: bool, endpoint: Option<&str>) -> Vec<(String, String)> {
    if !devtools {
        return Vec::new();
    }
    let mut env = vec![("DRAKI_DEVTOOLS".to_string(), "1".to_string())];
    if let Some(ep) = endpoint.map(str::trim).filter(|ep| !ep.is_empty()) {
        env.push(("DRAKI_DEVTOOLS_ENDPOINT".to_string(), ep.to_string()));
    }
    env
}

/// Builds DevTools environment variables including optional session recording and
/// pointer overlay settings (`DRAKI_DEVTOOLS_RECORD*` and `DRAKI_DEVTOOLS_OVERLAY`).
///
/// Enabling recording (`record` / `record_out`) or `pointer_overlay` automatically
/// implies DevTools is active.
pub fn build_devtools_env_with_recording(
    devtools: bool,
    endpoint: Option<&str>,
    record: &RecordEnvConfig,
) -> Vec<(String, String)> {
    let effective_devtools = devtools || record.implies_devtools();
    let mut env = build_devtools_env(effective_devtools, endpoint);
    if !effective_devtools {
        return env;
    }

    if record.recording_enabled() {
        env.push(("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()));
    }
    if let Some(out_path) = &record.record_out {
        env.push((
            "DRAKI_DEVTOOLS_RECORD_OUT".to_string(),
            out_path.to_string_lossy().into_owned(),
        ));
    }
    if record.record_fps.is_some() {
        env.push((
            "DRAKI_DEVTOOLS_RECORD_FPS".to_string(),
            record.effective_fps().to_string(),
        ));
    }
    if record.overlay_enabled() {
        env.push(("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()));
    }

    env
}

/// Formats the debug & DevTools shortcut banner for display at app launch.
///
/// Pass `devtools_endpoint = Some("")` to indicate DevTools is active with an automatic
/// per-user IPC socket, `Some("ipc://...")` for an explicit endpoint, or `None` when disabled.
pub fn format_debug_banner(
    engine: Engine,
    devtools_endpoint: Option<&str>,
    iced_debug: bool,
    time_travel: bool,
) -> String {
    let mut out = format!("[draki] Debug & DevTools ({engine})\n");
    if let Some(endpoint) = devtools_endpoint {
        if endpoint.trim().is_empty() {
            out.push_str("  • Draki DevTools:  JSON-RPC 2.0 IPC (auto per-user socket)\n");
        } else {
            out.push_str(&format!("  • Draki DevTools:  {} (JSON-RPC 2.0)\n", endpoint.trim()));
        }
    }

    match engine {
        Engine::Gpui => {
            out.push_str(
                "  • GPUI Inspector:  Cmd + Option + I (macOS) / Ctrl + Shift + I (Windows/Linux)\n",
            );
            if iced_debug || time_travel {
                out.push_str(
                    "  • Note:            --iced-debug / --time-travel only apply to Iced and were ignored\n",
                );
            }
        }
        Engine::Iced => {
            if time_travel {
                out.push_str(
                    "  • Iced DevTools:   Press F12 (Comet + Time-Travel via iced/time-travel)\n",
                );
            } else if iced_debug {
                out.push_str("  • Iced DevTools:   Press F12 (Comet DevTools via iced/debug)\n");
            } else {
                out.push_str(
                    "  • Iced DevTools:   Pass --iced-debug or --time-travel to enable F12 Comet DevTools\n",
                );
            }
        }
    }

    out
}

/// Formats the debug & DevTools shortcut banner including active recording or overlay status.
pub fn format_debug_banner_with_recording(
    engine: Engine,
    devtools_endpoint: Option<&str>,
    iced_debug: bool,
    time_travel: bool,
    record: &RecordEnvConfig,
) -> String {
    let mut out = format_debug_banner(engine, devtools_endpoint, iced_debug, time_travel);
    if record.recording_enabled() {
        let fps = record.effective_fps();
        if let Some(out_path) = &record.record_out {
            out.push_str(&format!(
                "  • Recording:       Active ({fps} fps -> {}, pointer overlay on)\n",
                out_path.display()
            ));
        } else {
            out.push_str(&format!(
                "  • Recording:       Active ({fps} fps, pointer overlay on)\n"
            ));
        }
    } else if record.pointer_overlay {
        out.push_str("  • Pointer Overlay: Active (live cursor trail & click ripples)\n");
    }
    out
}

/// Prints the debug & DevTools shortcut banner to stdout.
pub fn print_debug_banner(
    engine: Engine,
    devtools_endpoint: Option<&str>,
    iced_debug: bool,
    time_travel: bool,
) {
    print!(
        "{}",
        format_debug_banner(engine, devtools_endpoint, iced_debug, time_travel)
    );
}

/// Prints the debug & DevTools shortcut banner with active recording or overlay status to stdout.
pub fn print_debug_banner_with_recording(
    engine: Engine,
    devtools_endpoint: Option<&str>,
    iced_debug: bool,
    time_travel: bool,
    record: &RecordEnvConfig,
) {
    print!(
        "{}",
        format_debug_banner_with_recording(
            engine,
            devtools_endpoint,
            iced_debug,
            time_travel,
            record
        )
    );
}

/// Builds the complete Cargo environment for `draki dev`, combining DevTools/recording
/// settings with engine `rustc` `--cfg` / `--check-cfg` flags.
pub fn build_dev_cargo_env(
    engine: Engine,
    devtools_endpoint: Option<&str>,
    record: &RecordEnvConfig,
    ambient: &AmbientRustflags,
) -> Vec<(String, String)> {
    let mut env = build_devtools_env_with_recording(true, devtools_endpoint, record);
    env.push(build_engine_cfg_env(engine, ambient));
    env
}

fn sanitize_codemap_slug(raw: &str) -> String {
    let trimmed = raw.trim();
    let unscoped = if let Some(rest) = trimmed.strip_prefix('@') {
        rest.split_once('/').map_or(trimmed, |(_, name)| name)
    } else {
        trimmed
    };
    let mut out = String::with_capacity(unscoped.len());
    let mut prev_dash = false;
    for ch in unscoped.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let cleaned = out.trim_matches('-');
    if cleaned.is_empty() {
        "app".to_string()
    } else {
        cleaned.to_string()
    }
}

fn read_cargo_package_name(cargo_toml: &Path) -> Option<String> {
    let text = std::fs::read_to_string(cargo_toml).ok()?;
    let mut in_package = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(rest) = line.strip_prefix("name") {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix('=') {
                let val = rest.trim_start();
                if let Some(quoted) = val.strip_prefix('"')
                    && let Some(end) = quoted.find('"')
                    && !quoted[..end].is_empty()
                {
                    return Some(quoted[..end].to_string());
                }
            }
        }
    }
    None
}

fn read_package_json_name(pkg_json: &Path) -> Option<String> {
    let text = std::fs::read_to_string(pkg_json).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&text).ok()?;
    parsed
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

/// Resolves the deterministic sidecar filename `<app>.draki-codemap.json` matching `@draki/core`.
pub fn resolve_codemap_file_name(project_dir: &Path) -> String {
    let raw_name = read_cargo_package_name(&project_dir.join("Cargo.toml"))
        .or_else(|| read_package_json_name(&project_dir.join("package.json")))
        .or_else(|| {
            project_dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_default();
    format!("{}.draki-codemap.json", sanitize_codemap_slug(&raw_name))
}

/// Resolves the sidecar CodeMap output path `.draki/<engine>/<app>.draki-codemap.json`.
pub fn resolve_codemap_path(project_dir: &Path, engine: Engine) -> PathBuf {
    project_dir
        .join(".draki")
        .join(engine.as_str())
        .join(resolve_codemap_file_name(project_dir))
}

/// Returns `true` if `DRAKI_CODEMAP` is already configured to a non-empty value in the ambient env.
pub fn ambient_codemap_env_is_set() -> bool {
    std::env::var_os("DRAKI_CODEMAP")
        .is_some_and(|val| !val.to_string_lossy().trim().is_empty())
}

/// Resolves the effective `DRAKI_CODEMAP` path to pass to a launched Draki binary.
///
/// Explicit `--codemap` always wins; otherwise auto-detects `.draki/<engine>/<app>.draki-codemap.json`
/// when it exists on disk and `DRAKI_CODEMAP` is not already set in the ambient environment.
pub fn resolve_effective_codemap_path(
    project_dir: &Path,
    engine: Engine,
    explicit: Option<&Path>,
    ambient_codemap_set: bool,
) -> Option<PathBuf> {
    if let Some(explicit_path) = explicit {
        return Some(
            resolve_abs_path(explicit_path).unwrap_or_else(|_| explicit_path.to_path_buf()),
        );
    }
    if ambient_codemap_set {
        return None;
    }
    let candidate = resolve_codemap_path(project_dir, engine);
    candidate.is_file().then_some(candidate)
}

/// Sets or clears `DRAKI_CODEMAP` in an environment pair vector without duplicating entries.
pub fn set_or_clear_codemap_env(env: &mut Vec<(String, String)>, codemap: Option<&Path>) {
    env.retain(|(k, _)| k != "DRAKI_CODEMAP");
    if let Some(path) = codemap {
        env.push((
            "DRAKI_CODEMAP".to_string(),
            path.to_string_lossy().into_owned(),
        ));
    }
}

/// Runs the interactive `draki dev` loop: initial DevTools codegen, optional native app launch,
/// debounced file watching, automatic regeneration, and clean child-process restarts.
pub fn run_dev_loop(opts: &DevOptions) -> Result<()> {
    let abs_config = resolve_abs_path(&opts.config)?;
    let project_dir = abs_config
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let mut raw_config = load_optional_json_config(&abs_config)?;
    if raw_config.is_none() && opts.engine.is_some() {
        bail!("--engine is only supported with JSON draki.json configurations");
    }
    let mut resolved_config = raw_config
        .as_ref()
        .map(|raw| raw.resolve_for_engine(opts.engine))
        .transpose()?;
    let mut engine = resolved_config
        .as_ref()
        .map(|c| c.engine)
        .unwrap_or(Engine::Iced);
    let app_rel = resolved_config
        .as_ref()
        .map(|c| c.app_dir.as_str())
        .unwrap_or("./app");
    let out_rel = resolved_config
        .as_ref()
        .map(|c| c.out_dir.as_str())
        .unwrap_or("./src/generated");

    let app_dir = canonicalize_or_keep(project_dir.join(app_rel));
    let mut cargo_args = build_cargo_debug_args(&CargoDebugArgs {
        subcommand: "run",
        engine,
        release: false,
        devtools: true,
        iced_debug: opts.iced_debug,
        time_travel: opts.time_travel,
    });
    let ambient_rustflags = AmbientRustflags::from_env();
    let mut env_vars = build_dev_cargo_env(
        engine,
        opts.devtools_endpoint.as_deref(),
        &opts.record,
        &ambient_rustflags,
    );

    print_debug_banner_with_recording(
        engine,
        Some(opts.devtools_endpoint.as_deref().unwrap_or("")),
        opts.iced_debug,
        opts.time_travel,
        &opts.record,
    );

    // Install shutdown signal guard before spawning `WarmRunner` / `ManagedChild` so LIFO drop
    // terminates child process groups first while SIGINT/SIGTERM is still caught.
    let _signal_guard = shutdown_signal::Guard::install();
    let mut warm_runner = WarmRunner::new(&project_dir);

    warm_runner.run_codegen_for_config(
        &abs_config,
        raw_config.as_ref(),
        resolved_config.as_ref(),
        true,
    )?;
    if shutdown_signal::requested() {
        return Ok(());
    }

    let ambient_codemap_set = ambient_codemap_env_is_set();
    let effective_codemap = resolve_effective_codemap_path(
        &project_dir,
        engine,
        opts.codemap.as_deref(),
        ambient_codemap_set,
    );
    set_or_clear_codemap_env(&mut env_vars, effective_codemap.as_deref());

    // Resolve both uncanonicalized and canonicalized forms of all configured `out_dir`s after initial codegen.
    let mut ignored_out_dirs = resolve_ignored_out_dirs(&project_dir.join(out_rel));
    if let Some(raw) = &raw_config {
        for target_ov in raw.targets.values() {
            if let Some(target_out) = &target_ov.out_dir {
                for dir in resolve_ignored_out_dirs(&project_dir.join(target_out)) {
                    if !ignored_out_dirs.contains(&dir) {
                        ignored_out_dirs.push(dir);
                    }
                }
            }
        }
    }

    let term_grace = if opts.record.record_out.is_some() {
        TERM_GRACE_RECORDING
    } else {
        TERM_GRACE_PERIOD
    };
    let mut child = ManagedChild::empty(term_grace);
    if !opts.codegen_only {
        child.spawn(&project_dir, &cargo_args, &env_vars)?;
    }

    let (tx, rx) = mpsc::sync_channel::<PathBuf>(WATCH_CHANNEL_CAPACITY);
    let ignored_out_dirs = Arc::new(Mutex::new(ignored_out_dirs));
    let mut watcher = create_source_watcher(
        tx.clone(),
        &project_dir,
        &app_dir,
        Arc::clone(&ignored_out_dirs),
        watch_extra_paths(&project_dir, raw_config.as_ref(), resolved_config.as_ref()),
    )?;
    let display_root = canonicalize_or_keep(project_dir.clone());

    println!("[draki dev] Watching for changes... (Press Ctrl+C to stop)");

    while let Some(changed_path) =
        wait_for_debounced_change_or_shutdown(&rx, DEBOUNCE_WINDOW, || {
            child.reap();
            shutdown_signal::requested()
        })
    {
        let display_path = changed_path
            .strip_prefix(&display_root)
            .or_else(|_| changed_path.strip_prefix(&project_dir))
            .unwrap_or(&changed_path);
        println!("[draki dev] Change detected: {}", display_path.display());

        let config_changed = changed_path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("draki.json"));
        if config_changed {
            match reload_resolved_config_if_json(&abs_config, opts.engine) {
                Ok(Some((updated_raw, updated_resolved))) => {
                    let updated_app =
                        canonicalize_or_keep(project_dir.join(&updated_resolved.app_dir));
                    if let Err(err) = refresh_dev_watches(
                        &mut watcher,
                        &tx,
                        &project_dir,
                        &updated_app,
                        &ignored_out_dirs,
                        &updated_raw,
                        &updated_resolved,
                    ) {
                        eprintln!("[draki dev] Failed to refresh watchers: {err:#}");
                    }
                    if updated_resolved.engine != engine {
                        engine = updated_resolved.engine;
                        cargo_args = build_cargo_debug_args(&CargoDebugArgs {
                            subcommand: "run",
                            engine,
                            release: false,
                            devtools: true,
                            iced_debug: opts.iced_debug,
                            time_travel: opts.time_travel,
                        });
                        env_vars = build_dev_cargo_env(
                            engine,
                            opts.devtools_endpoint.as_deref(),
                            &opts.record,
                            &ambient_rustflags,
                        );
                    }
                    raw_config = Some(updated_raw);
                    resolved_config = Some(updated_resolved);
                }
                Ok(None) => {}
                Err(err) => {
                    eprintln!(
                        "[draki dev] Failed to reload {}: {err:#}",
                        abs_config.display()
                    );
                }
            }
        }

        if let Err(err) = warm_runner.run_codegen_for_config(
            &abs_config,
            raw_config.as_ref(),
            resolved_config.as_ref(),
            true,
        ) {
            if shutdown_signal::requested() {
                break;
            }
            eprintln!("[draki dev] Codegen failed (waiting for next save): {err:#}");
            drain_watcher(&rx);
            continue;
        }

        if shutdown_signal::requested() {
            break;
        }

        let effective_codemap = resolve_effective_codemap_path(
            &project_dir,
            engine,
            opts.codemap.as_deref(),
            ambient_codemap_set,
        );
        set_or_clear_codemap_env(&mut env_vars, effective_codemap.as_deref());

        if !opts.codegen_only {
            println!("[draki dev] Restarting application...");
            if let Err(err) = child.spawn(&project_dir, &cargo_args, &env_vars) {
                eprintln!("[draki dev] Failed to restart application: {err:#}");
            }
        }
        drain_watcher(&rx);
    }

    Ok(())
}

#[cfg(unix)]
mod shutdown_signal {
    use std::mem::MaybeUninit;
    use std::sync::atomic::{AtomicBool, Ordering};

    static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

    extern "C" fn handle_shutdown_signal(_sig: libc::c_int) {
        // Async-signal-safe: lock-free atomic store only.
        SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
    }

    pub(super) fn requested() -> bool {
        SHUTDOWN_REQUESTED.load(Ordering::SeqCst)
    }

    pub(super) struct Guard {
        prev_int: Option<libc::sigaction>,
        prev_term: Option<libc::sigaction>,
    }

    impl Guard {
        pub(super) fn install() -> Self {
            SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);
            let prev_int = install_handler(libc::SIGINT);
            let prev_term = install_handler(libc::SIGTERM);
            Self {
                prev_int,
                prev_term,
            }
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            if let Some(prev) = self.prev_int {
                restore_handler(libc::SIGINT, &prev);
            }
            if let Some(prev) = self.prev_term {
                restore_handler(libc::SIGTERM, &prev);
            }
        }
    }

    fn install_handler(signal: libc::c_int) -> Option<libc::sigaction> {
        // SAFETY: `libc::sigaction` is a plain C struct safe to zero-initialize before
        // setting `sa_sigaction`, `sa_flags`, and `sa_mask`.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = handle_shutdown_signal as *const () as libc::sighandler_t;
        action.sa_flags = 0;
        // SAFETY: `action.sa_mask` points to valid memory owned by `action`.
        unsafe {
            libc::sigemptyset(&mut action.sa_mask);
        }

        let mut prev = MaybeUninit::<libc::sigaction>::uninit();
        // SAFETY: `action` is valid and `prev` is a properly aligned output buffer.
        let rc = unsafe { libc::sigaction(signal, &action, prev.as_mut_ptr()) };
        if rc == 0 {
            // SAFETY: `sigaction` returned 0, so `prev` was initialized by the kernel.
            Some(unsafe { prev.assume_init() })
        } else {
            None
        }
    }

    fn restore_handler(signal: libc::c_int, prev: &libc::sigaction) {
        // SAFETY: `prev` came from a prior successful `libc::sigaction` call.
        unsafe {
            libc::sigaction(signal, prev, std::ptr::null_mut());
        }
    }
}

#[cfg(windows)]
mod shutdown_signal {
    use std::sync::atomic::{AtomicBool, Ordering};

    static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(ctrl_type: u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    unsafe extern "system" fn handle_ctrl(ctrl_type: u32) -> i32 {
        // CTRL_C_EVENT, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT.
        if matches!(ctrl_type, 0 | 1 | 2 | 5 | 6) {
            SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
            1
        } else {
            0
        }
    }

    pub(super) fn requested() -> bool {
        SHUTDOWN_REQUESTED.load(Ordering::SeqCst)
    }

    pub(super) struct Guard;

    impl Guard {
        pub(super) fn install() -> Self {
            SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);
            // SAFETY: `handle_ctrl` is a static `extern "system"` function and only stores an atomic.
            unsafe {
                SetConsoleCtrlHandler(Some(handle_ctrl), 1);
            }
            Self
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: removing the same static handler installed by `Guard::install`.
            unsafe {
                SetConsoleCtrlHandler(Some(handle_ctrl), 0);
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod shutdown_signal {
    pub(super) fn requested() -> bool {
        false
    }

    pub(super) struct Guard;

    impl Guard {
        pub(super) fn install() -> Self {
            Self
        }
    }
}

struct ManagedChild {
    child: Option<Child>,
    term_grace: Duration,
}

impl ManagedChild {
    fn empty(term_grace: Duration) -> Self {
        Self {
            child: None,
            term_grace,
        }
    }

    fn reap(&mut self) {
        if self
            .child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(Some(_))))
        {
            self.child = None;
        }
    }

    fn spawn_command(&mut self, cmd: &mut Command, description: &str) -> Result<()> {
        self.stop();
        let child = spawn_in_process_group(cmd)
            .with_context(|| format!("failed to spawn {description}"))?;
        self.child = Some(child);
        Ok(())
    }

    fn spawn(
        &mut self,
        project_dir: &Path,
        args: &[String],
        envs: &[(String, String)],
    ) -> Result<()> {
        let mut cmd = build_cargo_command(project_dir, args, envs);
        self.spawn_command(
            &mut cmd,
            &format!("`cargo {}` in {}", args.join(" "), project_dir.display()),
        )
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            terminate_child(&mut child, self.term_grace);
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(unix)]
fn positive_pgid(pid: u32) -> Option<libc::pid_t> {
    let pgid = libc::pid_t::try_from(pid).ok()?;
    // Guard against 0 (caller's process group) and 1 (-1 signals every user process).
    (pgid > 1).then_some(pgid)
}

#[cfg(unix)]
fn process_group_has_members(pgid: libc::pid_t) -> bool {
    // SAFETY: `positive_pgid` guarantees `pgid > 1`, so `-pgid <= -2` targets only
    // that process group with signal 0 (existence check).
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
fn terminate_child(child: &mut Child, grace: Duration) {
    const POLL_INTERVAL: Duration = Duration::from_millis(10);

    let Some(pgid) = positive_pgid(child.id()) else {
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
        }
        return;
    };

    // Send SIGTERM BEFORE reaping `child`: while the direct child is unreaped,
    // POSIX guarantees `pgid` stays kernel-pinned and cannot have been recycled.
    signal_process_group(pgid, libc::SIGTERM);

    let mut reaped = matches!(child.try_wait(), Ok(Some(_)));
    if reaped && !process_group_has_members(pgid) {
        return;
    }

    let deadline = Instant::now() + grace;
    loop {
        if !reaped && matches!(child.try_wait(), Ok(Some(_))) {
            reaped = true;
        }
        if reaped && !process_group_has_members(pgid) {
            return;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(POLL_INTERVAL));
    }

    signal_process_group(pgid, libc::SIGKILL);
    if !reaped {
        let _ = child.kill();
        let _ = child.wait();
    }

    let kill_deadline = Instant::now() + grace;
    while process_group_has_members(pgid) {
        let remaining = kill_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(POLL_INTERVAL));
    }
}

#[cfg(windows)]
fn terminate_child(child: &mut Child, grace: Duration) {
    let pid = child.id();
    // Kill the tree before reaping so an already-exited `cargo` cannot orphan grandchildren.
    if pid > 0 {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let deadline = Instant::now() + grace;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn terminate_child(child: &mut Child, grace: Duration) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn create_source_watcher(
    tx: mpsc::SyncSender<PathBuf>,
    project_dir: &Path,
    app_dir: &Path,
    ignored_out_dirs: Arc<Mutex<Vec<PathBuf>>>,
    extra_paths: Vec<PathBuf>,
) -> Result<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| match res {
        Ok(event) => {
            if !is_mutating_event_kind(event.kind)
                || !event.paths.iter().any(|path| is_watched_source_path(path))
            {
                return;
            }
            let relevant = {
                let ignored = ignored_out_dirs
                    .lock()
                    .expect("ignored out dirs mutex poisoned");
                extract_relevant_changed_path(&event, &ignored)
            };
            if let Some(path) = relevant {
                let _ = tx.try_send(path);
            }
        }
        Err(err) => {
            eprintln!("[draki dev] file watcher error: {err}");
        }
    })
    .context("failed to initialize filesystem watcher")?;

    let canon_app_dir = canonicalize_or_keep(app_dir.to_path_buf());
    if canon_app_dir.is_dir() {
        watcher
            .watch(&canon_app_dir, RecursiveMode::Recursive)
            .with_context(|| {
                format!("failed to watch app directory {}", canon_app_dir.display())
            })?;
    }

    let src_dir = canonicalize_or_keep(project_dir.join("src"));
    if src_dir.is_dir() && !(canon_app_dir.is_dir() && src_dir.starts_with(&canon_app_dir)) {
        watcher
            .watch(&src_dir, RecursiveMode::Recursive)
            .with_context(|| format!("failed to watch src directory {}", src_dir.display()))?;
    }

    // Watch the project root non-recursively so atomic-rename saves to `draki.json`
    // remain observable across backends (such as Linux inotify).
    let canon_project = canonicalize_or_keep(project_dir.to_path_buf());
    let project_already_watched = (canon_app_dir.is_dir()
        && canon_project.starts_with(&canon_app_dir))
        || (src_dir.is_dir() && canon_project.starts_with(&src_dir));
    if canon_project.is_dir() && !project_already_watched {
        watcher
            .watch(&canon_project, RecursiveMode::NonRecursive)
            .with_context(|| {
                format!(
                    "failed to watch project directory {}",
                    canon_project.display()
                )
            })?;
    }

    for extra in extra_paths {
        let path = canonicalize_or_keep(extra);
        if path.is_dir() {
            watcher
                .watch(&path, RecursiveMode::Recursive)
                .with_context(|| format!("failed to watch {}", path.display()))?;
        } else if path.is_file() {
            watcher
                .watch(&path, RecursiveMode::NonRecursive)
                .with_context(|| format!("failed to watch {}", path.display()))?;
        }
    }

    Ok(watcher)
}

fn watch_extra_paths(
    project_dir: &Path,
    raw: Option<&DrakiConfig>,
    resolved: Option<&DrakiConfig>,
) -> Vec<PathBuf> {
    let mut paths = vec![project_dir.join("components")];
    if let Some(cfg) = resolved
        && let Some(css) = &cfg.css
    {
        paths.push(project_dir.join(css));
    }
    if let Some(cfg) = raw {
        for target in cfg.targets.values() {
            if let Some(css) = &target.css {
                paths.push(project_dir.join(css));
            }
        }
    }
    paths
}

fn refresh_dev_watches(
    watcher: &mut RecommendedWatcher,
    tx: &mpsc::SyncSender<PathBuf>,
    project_dir: &Path,
    app_dir: &Path,
    ignored: &Arc<Mutex<Vec<PathBuf>>>,
    raw: &DrakiConfig,
    resolved: &DrakiConfig,
) -> Result<()> {
    let mut dirs = resolve_ignored_out_dirs(&project_dir.join(&resolved.out_dir));
    for target in raw.targets.values() {
        if let Some(target_out) = &target.out_dir {
            for dir in resolve_ignored_out_dirs(&project_dir.join(target_out)) {
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
    }
    *ignored.lock().expect("ignored out dirs mutex poisoned") = dirs;
    *watcher = create_source_watcher(
        tx.clone(),
        project_dir,
        app_dir,
        Arc::clone(ignored),
        watch_extra_paths(project_dir, Some(raw), Some(resolved)),
    )?;
    Ok(())
}

fn is_mutating_event_kind(kind: EventKind) -> bool {
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any => true,
        EventKind::Modify(modify_kind) => !matches!(modify_kind, ModifyKind::Metadata(_)),
        EventKind::Access(_) | EventKind::Other => false,
    }
}

fn resolve_ignored_out_dirs(raw_out_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::with_capacity(2);
    let canonical = canonicalize_best_effort(raw_out_dir);
    dirs.push(canonical);
    let lexical = normalize_lexical_path(&strip_windows_verbatim_prefix(raw_out_dir.to_path_buf()));
    if !dirs.contains(&lexical) {
        dirs.push(lexical);
    }
    dirs
}

fn path_has_prefix(path: &Path, prefix: &Path) -> bool {
    #[cfg(windows)]
    {
        path_has_prefix_case_insensitive(path, prefix)
    }
    #[cfg(not(windows))]
    {
        path.starts_with(prefix)
    }
}

#[cfg(any(windows, test))]
fn path_has_prefix_case_insensitive(path: &Path, prefix: &Path) -> bool {
    let mut path_components = path.components();
    for prefix_comp in prefix.components() {
        let Some(path_comp) = path_components.next() else {
            return false;
        };
        let matched = match (path_comp, prefix_comp) {
            (Component::Normal(a), Component::Normal(b)) => a.eq_ignore_ascii_case(b),
            (Component::Prefix(a), Component::Prefix(b)) => {
                a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
            }
            (a, b) => a == b,
        };
        if !matched {
            return false;
        }
    }
    true
}

fn is_under_ignored_dir(path: &Path, ignored_out_dirs: &[PathBuf]) -> bool {
    let clean = normalize_lexical_path(&strip_windows_verbatim_prefix(path.to_path_buf()));
    if ignored_out_dirs
        .iter()
        .any(|dir| path_has_prefix(&clean, dir))
    {
        return true;
    }
    let canonical = canonicalize_best_effort(path);
    canonical != clean
        && ignored_out_dirs
            .iter()
            .any(|dir| path_has_prefix(&canonical, dir))
}

fn extract_relevant_changed_path_with(
    event: &Event,
    mut is_ignored: impl FnMut(&Path) -> bool,
) -> Option<PathBuf> {
    if !is_mutating_event_kind(event.kind) {
        return None;
    }
    event
        .paths
        .iter()
        .find(|path| is_watched_source_path(path) && !is_ignored(path))
        .cloned()
}

fn extract_relevant_changed_path(event: &Event, ignored_out_dirs: &[PathBuf]) -> Option<PathBuf> {
    extract_relevant_changed_path_with(event, |path| is_under_ignored_dir(path, ignored_out_dirs))
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push(component.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(canon) = canonicalize_clean(path) {
        return canon;
    }
    let lexical = normalize_lexical_path(&strip_windows_verbatim_prefix(path.to_path_buf()));
    if let Ok(canon) = canonicalize_clean(&lexical) {
        return canon;
    }
    let mut suffix = Vec::new();
    let mut cursor = lexical.as_path();
    while let Some(parent) = cursor.parent() {
        if let Some(name) = cursor.file_name() {
            suffix.push(name.to_os_string());
        }
        if let Ok(mut canon_parent) = canonicalize_clean(parent) {
            for segment in suffix.into_iter().rev() {
                canon_parent.push(segment);
            }
            return canon_parent;
        }
        cursor = parent;
    }
    lexical
}

fn wait_for_debounced_change_or_shutdown(
    rx: &Receiver<PathBuf>,
    window: Duration,
    mut is_shutdown: impl FnMut() -> bool,
) -> Option<PathBuf> {
    let mut latest = loop {
        if is_shutdown() {
            return None;
        }
        match rx.recv_timeout(SHUTDOWN_POLL_INTERVAL) {
            Ok(path) => break path,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    };

    let started = Instant::now();
    let mut deadline = started + window;
    loop {
        if is_shutdown() {
            return None;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Some(latest);
        }
        match rx.recv_timeout(remaining.min(SHUTDOWN_POLL_INTERVAL)) {
            Ok(next) => {
                latest = next;
                let cap = started + DEBOUNCE_MAX;
                deadline = (Instant::now() + window).min(cap);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return if is_shutdown() { None } else { Some(latest) };
            }
        }
    }
}

fn drain_watcher(rx: &Receiver<PathBuf>) {
    while rx.try_recv().is_ok() {}
}

fn load_optional_json_config(abs_config: &Path) -> Result<Option<DrakiConfig>> {
    if abs_config
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Ok(Some(DrakiConfig::load(abs_config)?));
    }
    Ok(None)
}

fn reload_resolved_config_if_json(
    abs_config: &Path,
    engine_override: Option<Engine>,
) -> Result<Option<(DrakiConfig, DrakiConfig)>> {
    if !abs_config
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Ok(None);
    }
    let raw = DrakiConfig::load(abs_config)?;
    let resolved = raw.resolve_for_engine(engine_override)?;
    Ok(Some((raw, resolved)))
}

#[cfg(test)]
fn reload_engine_if_json(abs_config: &Path) -> Option<Engine> {
    reload_resolved_config_if_json(abs_config, None)
        .ok()
        .flatten()
        .map(|(_, cfg)| cfg.engine)
}

fn canonicalize_or_keep(path: PathBuf) -> PathBuf {
    canonicalize_clean(&path).unwrap_or_else(|_| strip_windows_verbatim_prefix(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, DataChange, MetadataKind, RemoveKind, RenameMode};
    use std::fs;

    #[test]
    fn is_watched_source_path_accepts_source_and_config_files() {
        for accepted in [
            "app/page.tsx",
            "app/docs/page.mdx",
            "app/page.rs",
            "app/layout.tsx",
            "app/components/Button.ts",
            "app/styles.css",
            "app/generated/page.tsx",
            "draki.json",
            "src/main.rs",
            "src/generated.rs",
            "src/components/generated/helper.rs",
            "/workspace/project/app/routes/settings/page.tsx",
            "/workspace/project/app/PAGE.TSX",
        ] {
            assert!(
                is_watched_source_path(Path::new(accepted)),
                "expected `{accepted}` to be watched"
            );
        }
    }

    #[test]
    fn is_watched_source_path_rejects_generated_build_vendor_and_unrelated_files() {
        for rejected in [
            "",
            ".tsx",
            "src/generated/mod.rs",
            "/workspace/project/src/generated/routes/home.rs",
            "app/.draki/page.gen.ts",
            "/workspace/project/app/settings/.draki/page.gen.ts",
            ".draki.resolved.gpui.1234.1.json",
            "/workspace/project/.draki.resolved.iced.99.2.json",
            "app.draki-codemap.json",
            "app/demo.draki-codemap.json",
            ".draki/iced/showcase-iced.draki-codemap.json",
            "/workspace/project/.draki/gpui/showcase-gpui.draki-codemap.json",
            "/workspace/project/DEMO.DRAKI-CODEMAP.JSON",
            "target/debug/build/demo/out.rs",
            "node_modules/@draki/core/src/index.ts",
            ".git/config.json",
            "README.md",
            "app/page.tsx.swp",
            "app/no_extension",
        ] {
            assert!(
                !is_watched_source_path(Path::new(rejected)),
                "expected `{rejected}` to be ignored"
            );
        }
    }

    #[test]
    fn build_cargo_debug_args_handles_iced_and_gpui_flag_combinations() {
        let base_iced = CargoDebugArgs {
            subcommand: "run",
            engine: Engine::Iced,
            release: false,
            devtools: false,
            iced_debug: false,
            time_travel: false,
        };

        assert_eq!(build_cargo_debug_args(&base_iced), vec!["run"]);
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                release: true,
                ..base_iced
            }),
            vec!["run", "--release"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                devtools: true,
                ..base_iced
            }),
            vec!["run", "--features", "draki-iced-core/devtools"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                iced_debug: true,
                ..base_iced
            }),
            vec!["run", "--features", "iced/debug"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                devtools: true,
                iced_debug: true,
                ..base_iced
            }),
            vec!["run", "--features", "draki-iced-core/devtools,iced/debug"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                time_travel: true,
                ..base_iced
            }),
            vec!["run", "--features", "iced/time-travel"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                devtools: true,
                iced_debug: true,
                time_travel: true,
                ..base_iced
            }),
            vec![
                "run",
                "--features",
                "draki-iced-core/devtools,iced/time-travel"
            ]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                subcommand: "build",
                release: true,
                iced_debug: true,
                ..base_iced
            }),
            vec!["build", "--release", "--features", "iced/debug"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                engine: Engine::Gpui,
                devtools: false,
                iced_debug: true,
                time_travel: true,
                ..base_iced
            }),
            vec!["run"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                engine: Engine::Gpui,
                release: true,
                devtools: false,
                ..base_iced
            }),
            vec!["run", "--release"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                engine: Engine::Gpui,
                devtools: true,
                iced_debug: true,
                time_travel: true,
                ..base_iced
            }),
            vec!["run", "--features", "draki-gpui-core/inspector"]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                engine: Engine::Gpui,
                release: true,
                devtools: true,
                iced_debug: true,
                ..base_iced
            }),
            vec![
                "run",
                "--release",
                "--features",
                "draki-gpui-core/devtools"
            ]
        );
        assert_eq!(
            build_cargo_debug_args(&CargoDebugArgs {
                subcommand: "build",
                engine: Engine::Gpui,
                release: true,
                devtools: true,
                ..base_iced
            }),
            vec![
                "build",
                "--release",
                "--features",
                "draki-gpui-core/devtools"
            ]
        );

    }

    #[test]
    fn build_devtools_env_sets_expected_vars_and_optional_endpoint() {
        assert!(build_devtools_env(false, None).is_empty());
        assert!(build_devtools_env(false, Some("ipc:///tmp/draki.sock")).is_empty());

        assert_eq!(
            build_devtools_env(true, None),
            vec![("DRAKI_DEVTOOLS".to_string(), "1".to_string())]
        );
        assert_eq!(
            build_devtools_env(true, Some("ipc:///tmp/draki.sock")),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                (
                    "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                    "ipc:///tmp/draki.sock".to_string(),
                ),
            ]
        );
    }

    #[test]
    fn build_devtools_env_with_recording_handles_flags_and_fps_clamping() {
        let none = RecordEnvConfig::default();
        assert!(build_devtools_env_with_recording(false, None, &none).is_empty());
        assert_eq!(
            build_devtools_env_with_recording(true, Some("ipc:///tmp/draki.sock"), &none),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                (
                    "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                    "ipc:///tmp/draki.sock".to_string(),
                ),
            ]
        );

        let record_only = RecordEnvConfig {
            record: true,
            ..Default::default()
        };
        assert_eq!(
            build_devtools_env_with_recording(false, None, &record_only),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
            ]
        );

        let record_out_with_fps = RecordEnvConfig {
            record: false,
            record_out: Some(PathBuf::from("trace.mp4")),
            record_fps: Some(30),
            pointer_overlay: false,
        };
        assert_eq!(
            build_devtools_env_with_recording(
                false,
                Some("ipc:///tmp/draki-rec.sock"),
                &record_out_with_fps
            ),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                (
                    "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                    "ipc:///tmp/draki-rec.sock".to_string(),
                ),
                ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                (
                    "DRAKI_DEVTOOLS_RECORD_OUT".to_string(),
                    "trace.mp4".to_string(),
                ),
                ("DRAKI_DEVTOOLS_RECORD_FPS".to_string(), "30".to_string()),
                ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
            ]
        );

        let overlay_only = RecordEnvConfig {
            pointer_overlay: true,
            ..Default::default()
        };
        assert_eq!(
            build_devtools_env_with_recording(false, None, &overlay_only),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
            ]
        );

        let record_and_overlay = RecordEnvConfig {
            record: true,
            pointer_overlay: true,
            ..Default::default()
        };
        assert_eq!(
            build_devtools_env_with_recording(false, None, &record_and_overlay),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
            ]
        );

        let fps_only = RecordEnvConfig {
            record_fps: Some(30),
            ..Default::default()
        };
        assert!(build_devtools_env_with_recording(false, None, &fps_only).is_empty());
        assert_eq!(
            build_devtools_env_with_recording(true, Some("ipc:///tmp/draki.sock"), &fps_only),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                (
                    "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                    "ipc:///tmp/draki.sock".to_string(),
                ),
                ("DRAKI_DEVTOOLS_RECORD_FPS".to_string(), "30".to_string()),
            ]
        );

        for (input_fps, expected_fps) in [
            (0, "1"),
            (1, "1"),
            (60, "60"),
            (120, "60"),
            (u32::MAX, "60"),
        ] {
            let cfg = RecordEnvConfig {
                record: true,
                record_fps: Some(input_fps),
                ..Default::default()
            };
            assert_eq!(
                build_devtools_env_with_recording(false, None, &cfg),
                vec![
                    ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                    ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                    (
                        "DRAKI_DEVTOOLS_RECORD_FPS".to_string(),
                        expected_fps.to_string(),
                    ),
                    ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
                ]
            );
        }
    }

    #[test]
    fn format_debug_banner_with_recording_displays_recording_and_overlay_status() {
        let iced_base = format_debug_banner(Engine::Iced, Some(""), false, false);
        let gpui_base = format_debug_banner(Engine::Gpui, Some(""), false, false);
        assert_eq!(
            format_debug_banner_with_recording(
                Engine::Iced,
                Some(""),
                false,
                false,
                &RecordEnvConfig::default(),
            ),
            iced_base
        );

        let recording = format_debug_banner_with_recording(
            Engine::Iced,
            Some(""),
            false,
            false,
            &RecordEnvConfig {
                record: true,
                ..Default::default()
            },
        );
        let rec_suffix = recording
            .strip_prefix(&iced_base)
            .expect("recording banner should preserve base banner");
        assert_eq!(rec_suffix.lines().count(), 1);
        assert!(rec_suffix.contains("Recording:"));
        assert!(rec_suffix.contains("Active (15 fps, pointer overlay on)"));
        assert!(!rec_suffix.contains("->"));
        assert!(!rec_suffix.contains("Pointer Overlay:"));

        let recording_low_fps_with_overlay = format_debug_banner_with_recording(
            Engine::Iced,
            Some(""),
            false,
            false,
            &RecordEnvConfig {
                record: true,
                record_fps: Some(0),
                pointer_overlay: true,
                ..Default::default()
            },
        );
        let low_suffix = recording_low_fps_with_overlay
            .strip_prefix(&iced_base)
            .expect("recording banner should preserve base banner");
        assert_eq!(low_suffix.lines().count(), 1);
        assert!(low_suffix.contains("Active (1 fps, pointer overlay on)"));
        assert!(!low_suffix.contains("Pointer Overlay:"));

        let recording_out = format_debug_banner_with_recording(
            Engine::Gpui,
            Some(""),
            false,
            false,
            &RecordEnvConfig {
                record_out: Some(PathBuf::from("demo.mp4")),
                record_fps: Some(120),
                ..Default::default()
            },
        );
        let out_suffix = recording_out
            .strip_prefix(&gpui_base)
            .expect("gpui recording banner should preserve base banner");
        assert_eq!(out_suffix.lines().count(), 1);
        assert!(out_suffix.contains("Recording:"));
        assert!(out_suffix.contains("Active (60 fps -> demo.mp4, pointer overlay on)"));
        assert!(!out_suffix.contains("Pointer Overlay:"));

        let overlay_only = format_debug_banner_with_recording(
            Engine::Iced,
            Some(""),
            false,
            false,
            &RecordEnvConfig {
                pointer_overlay: true,
                ..Default::default()
            },
        );
        let overlay_suffix = overlay_only
            .strip_prefix(&iced_base)
            .expect("overlay banner should preserve base banner");
        assert_eq!(overlay_suffix.lines().count(), 1);
        assert!(overlay_suffix.contains("Pointer Overlay: Active"));
        assert!(!overlay_suffix.contains("Recording:"));
    }

    #[test]
    fn format_debug_banner_includes_devtools_endpoint_and_engine_shortcuts() {
        let gpui_banner = format_debug_banner(Engine::Gpui, Some(""), false, false);
        assert!(gpui_banner.contains("(gpui)"));
        assert!(gpui_banner.contains("JSON-RPC 2.0 IPC"));
        assert!(gpui_banner.contains("Cmd + Option + I"));
        assert!(gpui_banner.contains("Ctrl + Shift + I"));
        assert!(!gpui_banner.contains("were ignored"));

        let gpui_ignored = format_debug_banner(Engine::Gpui, Some(""), true, false);
        assert!(gpui_ignored.contains("only apply to Iced and were ignored"));

        let iced_hint = format_debug_banner(Engine::Iced, Some(""), false, false);
        assert!(iced_hint.contains("(iced)"));
        assert!(iced_hint.contains("Pass --iced-debug or --time-travel"));
        assert!(!iced_hint.contains("iced/debug"));

        let iced_debug_banner =
            format_debug_banner(Engine::Iced, Some("ipc:///tmp/draki.sock"), true, false);
        assert!(iced_debug_banner.contains("ipc:///tmp/draki.sock (JSON-RPC 2.0)"));
        assert!(iced_debug_banner.contains("F12"));
        assert!(iced_debug_banner.contains("iced/debug"));

        let iced_tt_banner = format_debug_banner(Engine::Iced, None, true, true);
        assert!(!iced_tt_banner.contains("JSON-RPC 2.0"));
        assert!(iced_tt_banner.contains("F12"));
        assert!(iced_tt_banner.contains("iced/time-travel"));
        assert!(!iced_tt_banner.contains("iced/debug"));


    }

    #[test]
    fn extract_relevant_changed_path_filters_event_kinds_and_custom_out_dir() {
        let custom_out = resolve_ignored_out_dirs(Path::new("/proj/./src/ui_gen"));

        let read_event = Event {
            kind: EventKind::Access(AccessKind::Read),
            paths: vec![PathBuf::from("/proj/app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&read_event, &custom_out),
            None
        );

        let metadata_event = Event {
            kind: EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime)),
            paths: vec![PathBuf::from("/proj/app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&metadata_event, &custom_out),
            None
        );

        let other_event = Event {
            kind: EventKind::Other,
            paths: vec![PathBuf::from("/proj/app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&other_event, &custom_out),
            None
        );

        let empty_paths = Event {
            kind: EventKind::Create(CreateKind::File),
            paths: Vec::new(),
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&empty_paths, &custom_out),
            None
        );

        let generated_event = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![PathBuf::from("/proj/src/ui_gen/mod.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&generated_event, &custom_out),
            None
        );

        let relative_dot_generated = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![PathBuf::from("/proj/./src/ui_gen/mod.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&relative_dot_generated, &custom_out),
            None
        );

        let modified_source = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![PathBuf::from("/proj/app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&modified_source, &custom_out),
            Some(PathBuf::from("/proj/app/page.tsx"))
        );

        let renamed_config = Event {
            kind: EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
            paths: vec![PathBuf::from("/proj/draki.json")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&renamed_config, &custom_out),
            Some(PathBuf::from("/proj/draki.json"))
        );

        let removed_source = Event {
            kind: EventKind::Remove(RemoveKind::File),
            paths: vec![PathBuf::from("/proj/app/old.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&removed_source, &custom_out),
            Some(PathBuf::from("/proj/app/old.tsx"))
        );

        let sibling_dir_event = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![PathBuf::from("/proj/src/ui_gen_extra/mod.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&sibling_dir_event, &custom_out),
            Some(PathBuf::from("/proj/src/ui_gen_extra/mod.rs"))
        );

        let source_event = Event {
            kind: EventKind::Create(CreateKind::File),
            paths: vec![
                PathBuf::from("/proj/src/ui_gen/mod.rs"),
                PathBuf::from("/proj/app/page.tsx"),
            ],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&source_event, &custom_out),
            Some(PathBuf::from("/proj/app/page.tsx"))
        );
    }

    #[test]
    fn path_has_prefix_case_insensitive_matches_ascii_case_and_rejects_siblings() {
        assert!(path_has_prefix_case_insensitive(
            Path::new("/Proj/Src/UI_Gen/mod.rs"),
            Path::new("/proj/src/ui_gen")
        ));
        assert!(path_has_prefix_case_insensitive(
            Path::new("C:/Work/Gen/Routes.rs"),
            Path::new("c:/work/gen")
        ));
        assert!(!path_has_prefix_case_insensitive(
            Path::new("/proj/src/ui_gen_extra/mod.rs"),
            Path::new("/proj/src/ui_gen")
        ));
        assert!(!path_has_prefix_case_insensitive(
            Path::new("/proj/src"),
            Path::new("/proj/src/ui_gen")
        ));
    }

    #[cfg(unix)]
    #[test]
    fn ignored_out_dir_matches_both_canonicalized_and_uncanonicalized_symlink_paths() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let real_project = tmp.path().join("real_proj");
        let link_project = tmp.path().join("link_proj");
        fs::create_dir_all(real_project.join("gen")).unwrap();
        fs::create_dir_all(real_project.join("app")).unwrap();
        std::os::unix::fs::symlink(&real_project, &link_project).unwrap();

        let ignored = resolve_ignored_out_dirs(&link_project.join("./gen"));
        let canon_real = canonicalize_clean(&real_project).unwrap();

        let uncanon_gen_event = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![link_project.join("gen/mod.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&uncanon_gen_event, &ignored),
            None
        );

        let canon_gen_event = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![canon_real.join("gen/nested/routes.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&canon_gen_event, &ignored),
            None
        );

        // Canonicalization fallback in `is_under_ignored_dir`: ignored dir is canonicalized
        // under real_project while the event arrives via the symlink for a not-yet-written file.
        let ignored_real = resolve_ignored_out_dirs(&real_project.join("gen"));
        let symlink_nested_unwritten = Event {
            kind: EventKind::Create(CreateKind::File),
            paths: vec![link_project.join("gen/nested/not_yet_written.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&symlink_nested_unwritten, &ignored_real),
            None
        );

        // `canonicalize_best_effort` ancestor walk on a not-yet-created custom `outDir` under a symlink.
        let ignored_future = resolve_ignored_out_dirs(&link_project.join("./future/out"));
        let future_canon_event = Event {
            kind: EventKind::Create(CreateKind::File),
            paths: vec![canon_real.join("future/out/mod.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&future_canon_event, &ignored_future),
            None
        );
        let future_link_event = Event {
            kind: EventKind::Create(CreateKind::File),
            paths: vec![link_project.join("future/out/mod.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&future_link_event, &ignored_future),
            None
        );

        // `ParentDir` (`..`) normalization resolves `app/../gen` to `gen`.
        let ignored_parent_dir = resolve_ignored_out_dirs(&link_project.join("app/../gen"));
        assert_eq!(
            extract_relevant_changed_path(&canon_gen_event, &ignored_parent_dir),
            None
        );

        // Watched source events arriving via either canonical path or symlink are accepted.
        let app_canon_event = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![canon_real.join("app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&app_canon_event, &ignored),
            Some(canon_real.join("app/page.tsx"))
        );

        let app_link_event = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![link_project.join("app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&app_link_event, &ignored),
            Some(link_project.join("app/page.tsx"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn managed_child_terminates_entire_process_group_including_grandchildren() {
        use std::process::Stdio;

        assert_eq!(positive_pgid(0), None);
        assert_eq!(positive_pgid(1), None);
        assert_eq!(positive_pgid(2), Some(2));
        assert_eq!(positive_pgid(i32::MAX as u32), Some(i32::MAX));
        assert_eq!(positive_pgid((i32::MAX as u32) + 1), None);
        assert_eq!(positive_pgid(u32::MAX), None);

        struct ProcessCleanupGuard {
            pgid: Option<libc::pid_t>,
            grandchild: Option<libc::pid_t>,
            armed: bool,
        }

        impl ProcessCleanupGuard {
            fn new(pgid: libc::pid_t) -> Self {
                Self {
                    pgid: Some(pgid),
                    grandchild: None,
                    armed: true,
                }
            }

            fn set_grandchild(&mut self, pid: libc::pid_t) {
                self.grandchild = Some(pid);
            }

            fn disarm(&mut self) {
                self.armed = false;
            }
        }

        impl Drop for ProcessCleanupGuard {
            fn drop(&mut self) {
                if !self.armed {
                    return;
                }
                if let Some(pgid) = self.pgid
                    && pgid > 1
                {
                    unsafe {
                        libc::kill(-pgid, libc::SIGKILL);
                    }
                }
                if let Some(pid) = self.grandchild
                    && pid > 1
                {
                    unsafe {
                        libc::kill(pid, libc::SIGKILL);
                    }
                }
            }
        }

        let is_pid_present = |pid: libc::pid_t| -> bool {
            // SAFETY: signal 0 only checks process existence.
            unsafe { libc::kill(pid, 0) == 0 }
        };

        let is_pid_zombie = |pid: libc::pid_t| -> bool {
            #[cfg(target_os = "linux")]
            {
                let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
                    return false;
                };
                let Some(close_paren) = stat.rfind(')') else {
                    return false;
                };
                stat[close_paren + 1..].trim_start().starts_with('Z')
            }
            #[cfg(not(target_os = "linux"))]
            {
                Command::new("ps")
                    .args(["-o", "state=", "-p", &pid.to_string()])
                    .output()
                    .is_ok_and(|out| {
                        out.status.success()
                            && String::from_utf8_lossy(&out.stdout)
                                .trim_start()
                                .starts_with('Z')
                    })
            }
        };

        let wait_for_grandchild_pid = |managed: &mut ManagedChild,
                                       pid_file: &Path,
                                       fail_on_early_exit: bool,
                                       case_name: &str|
         -> libc::pid_t {
            let wait_deadline = Instant::now() + Duration::from_secs(3);
            while !pid_file.is_file() {
                if fail_on_early_exit {
                    let exited = managed
                        .child
                        .as_mut()
                        .expect("child present")
                        .try_wait()
                        .expect("try_wait child");
                    assert!(
                        exited.is_none(),
                        "{case_name}: child exited prematurely with {exited:?} before writing PID file"
                    );
                }
                assert!(
                    Instant::now() < wait_deadline,
                    "{case_name}: timed out waiting for grandchild PID file"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            fs::read_to_string(pid_file)
                .expect("read grandchild pid")
                .trim()
                .parse()
                .expect("parse grandchild pid")
        };

        let assert_process_group_reaped =
            |parent_pid: libc::pid_t,
             grandchild_pid: libc::pid_t,
             cleanup: &mut ProcessCleanupGuard,
             case_name: &str| {
                // Direct child must already be synchronously reaped before stop/drop returns.
                assert!(
                    !is_pid_present(parent_pid),
                    "{case_name}: parent {parent_pid} must be reaped synchronously before stop/drop returns"
                );

                // Allow PID 1 / subreaper a brief window to reap the reparented grandchild zombie.
                let reap_deadline = Instant::now() + Duration::from_secs(1);
                while (process_group_has_members(parent_pid) || is_pid_present(grandchild_pid))
                    && !is_pid_zombie(grandchild_pid)
                    && Instant::now() < reap_deadline
                {
                    std::thread::sleep(Duration::from_millis(10));
                }

                // Under subreapers that defer reaping unknown orphans (e.g. GitHub Actions
                // Runner.Worker with PR_SET_CHILD_SUBREAPER), a dead grandchild in state `Z`
                // has already been terminated and keeps the PGID occupied only as a zombie.
                if !is_pid_zombie(grandchild_pid) {
                    assert!(
                        !process_group_has_members(parent_pid),
                        "{case_name}: process group {parent_pid} still has live members"
                    );
                    assert!(
                        !is_pid_present(grandchild_pid),
                        "{case_name}: grandchild {grandchild_pid} must not be orphaned"
                    );
                }
                cleanup.disarm();
            };

        let tmp = tempfile::tempdir().expect("temp dir");

        // 1. Graceful SIGTERM path: shell traps TERM, records marker, and exits cleanly while grandchild dies on SIGTERM.
        {
            let pid_tmp = tmp.path().join("graceful.pid.tmp");
            let pid_file = tmp.path().join("graceful.pid");
            let marker_tmp = tmp.path().join("graceful.marker.tmp");
            let marker_file = tmp.path().join("graceful.marker");
            let mut cmd = Command::new("sh");
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .args([
                    "-c",
                    r#"trap 'printf term > "$3" && mv "$3" "$4"; exit 0' TERM; sleep 30 & gpid=$!; echo "$gpid" > "$1" && mv "$1" "$2"; wait "$gpid"; sleep 30"#,
                    "sh",
                ])
                .arg(&pid_tmp)
                .arg(&pid_file)
                .arg(&marker_tmp)
                .arg(&marker_file);

            let mut managed = ManagedChild::empty(TERM_GRACE_PERIOD);
            managed
                .spawn_command(&mut cmd, "graceful sigterm")
                .expect("spawn graceful sigterm shell");
            let parent_pid = libc::pid_t::try_from(managed.child.as_ref().expect("child").id())
                .expect("valid parent pid");
            let mut cleanup = ProcessCleanupGuard::new(parent_pid);

            let grandchild_pid =
                wait_for_grandchild_pid(&mut managed, &pid_file, true, "graceful sigterm");
            cleanup.set_grandchild(grandchild_pid);
            assert!(grandchild_pid > 1 && grandchild_pid != parent_pid);
            assert!(is_pid_present(parent_pid));
            assert!(is_pid_present(grandchild_pid));

            drop(managed);

            assert_eq!(
                fs::read_to_string(&marker_file).expect("TERM trap marker must be written"),
                "term"
            );
            assert_process_group_reaped(
                parent_pid,
                grandchild_pid,
                &mut cleanup,
                "graceful sigterm",
            );
        }

        // 2. SIGTERM-ignoring process group: waits the full grace period, escalates to SIGKILL, and reaps both.
        {
            let pid_tmp = tmp.path().join("sigkill.pid.tmp");
            let pid_file = tmp.path().join("sigkill.pid");
            let mut cmd = Command::new("sh");
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .args([
                    "-c",
                    r#"trap '' TERM; sleep 30 & echo $! > "$1" && mv "$1" "$2"; wait"#,
                    "sh",
                ])
                .arg(&pid_tmp)
                .arg(&pid_file);

            let mut managed = ManagedChild::empty(TERM_GRACE_PERIOD);
            managed
                .spawn_command(&mut cmd, "sigkill escalation")
                .expect("spawn sigkill escalation shell");
            let parent_pid = libc::pid_t::try_from(managed.child.as_ref().expect("child").id())
                .expect("valid parent pid");
            let mut cleanup = ProcessCleanupGuard::new(parent_pid);

            let grandchild_pid =
                wait_for_grandchild_pid(&mut managed, &pid_file, true, "sigkill escalation");
            cleanup.set_grandchild(grandchild_pid);
            assert!(grandchild_pid > 1 && grandchild_pid != parent_pid);
            assert!(is_pid_present(parent_pid));
            assert!(is_pid_present(grandchild_pid));

            let started = Instant::now();
            drop(managed);
            let elapsed = started.elapsed();
            assert!(
                elapsed >= TERM_GRACE_PERIOD,
                "sigkill escalation must wait the full grace period before SIGKILL, elapsed={elapsed:?}"
            );

            assert_process_group_reaped(
                parent_pid,
                grandchild_pid,
                &mut cleanup,
                "sigkill escalation",
            );
        }

        // 3. Already-exited direct child with surviving background grandchild.
        {
            let pid_tmp = tmp.path().join("exited_parent.pid.tmp");
            let pid_file = tmp.path().join("exited_parent.pid");
            let mut cmd = Command::new("sh");
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .args(["-c", r#"sleep 30 & echo $! > "$1" && mv "$1" "$2""#, "sh"])
                .arg(&pid_tmp)
                .arg(&pid_file);

            let mut managed = ManagedChild::empty(TERM_GRACE_PERIOD);
            managed
                .spawn_command(&mut cmd, "exited parent with surviving grandchild")
                .expect("spawn exited-parent shell");
            let parent_pid = libc::pid_t::try_from(managed.child.as_ref().expect("child").id())
                .expect("valid parent pid");
            let mut cleanup = ProcessCleanupGuard::new(parent_pid);

            let grandchild_pid = wait_for_grandchild_pid(
                &mut managed,
                &pid_file,
                false,
                "exited parent with surviving grandchild",
            );
            cleanup.set_grandchild(grandchild_pid);

            let exit_deadline = Instant::now() + Duration::from_secs(3);
            loop {
                if managed
                    .child
                    .as_mut()
                    .expect("child present")
                    .try_wait()
                    .expect("try_wait exited parent")
                    .is_some()
                {
                    break;
                }
                assert!(
                    Instant::now() < exit_deadline,
                    "exited parent with surviving grandchild: timed out waiting for direct child {parent_pid} to exit"
                );
                std::thread::sleep(Duration::from_millis(10));
            }

            assert!(
                !is_pid_present(parent_pid),
                "direct child {parent_pid} should be reaped after exiting"
            );
            assert!(
                process_group_has_members(parent_pid),
                "process group {parent_pid} should remain active while grandchild {grandchild_pid} is alive"
            );
            assert!(
                is_pid_present(grandchild_pid),
                "grandchild {grandchild_pid} should still be alive before ManagedChild drop"
            );

            drop(managed);

            assert_process_group_reaped(
                parent_pid,
                grandchild_pid,
                &mut cleanup,
                "exited parent with surviving grandchild",
            );
        }

        // 4. Respawn path: second `spawn_command` on active `ManagedChild` terminates first process group first.
        {
            let pid_tmp_1 = tmp.path().join("respawn1.pid.tmp");
            let pid_file_1 = tmp.path().join("respawn1.pid");
            let pid_tmp_2 = tmp.path().join("respawn2.pid.tmp");
            let pid_file_2 = tmp.path().join("respawn2.pid");

            let mut cmd1 = Command::new("sh");
            cmd1.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .args([
                    "-c",
                    r#"sleep 30 & echo $! > "$1" && mv "$1" "$2"; wait"#,
                    "sh",
                ])
                .arg(&pid_tmp_1)
                .arg(&pid_file_1);

            let mut managed = ManagedChild::empty(TERM_GRACE_PERIOD);
            managed
                .spawn_command(&mut cmd1, "respawn first")
                .expect("spawn first process group");
            let parent_pid_1 = libc::pid_t::try_from(managed.child.as_ref().expect("child 1").id())
                .expect("valid parent 1 pid");
            let mut cleanup1 = ProcessCleanupGuard::new(parent_pid_1);
            let grandchild_pid_1 =
                wait_for_grandchild_pid(&mut managed, &pid_file_1, true, "respawn first");
            cleanup1.set_grandchild(grandchild_pid_1);
            assert!(is_pid_present(parent_pid_1));
            assert!(is_pid_present(grandchild_pid_1));

            let mut cmd2 = Command::new("sh");
            cmd2.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .args([
                    "-c",
                    r#"sleep 30 & echo $! > "$1" && mv "$1" "$2"; wait"#,
                    "sh",
                ])
                .arg(&pid_tmp_2)
                .arg(&pid_file_2);

            managed
                .spawn_command(&mut cmd2, "respawn second")
                .expect("spawn replacement process group");
            let parent_pid_2 = libc::pid_t::try_from(managed.child.as_ref().expect("child 2").id())
                .expect("valid parent 2 pid");
            let mut cleanup2 = ProcessCleanupGuard::new(parent_pid_2);

            assert_process_group_reaped(
                parent_pid_1,
                grandchild_pid_1,
                &mut cleanup1,
                "respawn first",
            );

            let grandchild_pid_2 =
                wait_for_grandchild_pid(&mut managed, &pid_file_2, true, "respawn second");
            cleanup2.set_grandchild(grandchild_pid_2);
            assert!(is_pid_present(parent_pid_2));
            assert!(is_pid_present(grandchild_pid_2));

            drop(managed);
            assert_process_group_reaped(
                parent_pid_2,
                grandchild_pid_2,
                &mut cleanup2,
                "respawn second",
            );
        }
    }

    #[test]
    fn wait_for_debounced_change_coalesces_burst_and_returns_latest_path() {
        let (tx, rx) = mpsc::sync_channel(8);
        tx.send(PathBuf::from("app/a.tsx")).unwrap();
        tx.send(PathBuf::from("app/b.tsx")).unwrap();
        tx.send(PathBuf::from("app/c.tsx")).unwrap();
        drop(tx);

        let coalesced =
            wait_for_debounced_change_or_shutdown(&rx, Duration::from_secs(5), || false);
        assert_eq!(coalesced, Some(PathBuf::from("app/c.tsx")));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn wait_for_debounced_change_returns_none_when_closed_empty() {
        let (tx, rx) = mpsc::sync_channel::<PathBuf>(1);
        drop(tx);
        assert_eq!(
            wait_for_debounced_change_or_shutdown(&rx, Duration::from_secs(5), || false),
            None
        );
    }

    #[test]
    fn wait_for_debounced_change_returns_on_timeout_and_keeps_channel_open() {
        let (tx, rx) = mpsc::sync_channel(4);
        tx.send(PathBuf::from("app/a.tsx")).unwrap();

        assert_eq!(
            wait_for_debounced_change_or_shutdown(&rx, Duration::from_millis(5), || false),
            Some(PathBuf::from("app/a.tsx"))
        );
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));

        tx.send(PathBuf::from("app/b.tsx")).unwrap();
        drop(tx);
        assert_eq!(
            wait_for_debounced_change_or_shutdown(&rx, Duration::from_secs(5), || false),
            Some(PathBuf::from("app/b.tsx"))
        );
    }

    #[test]
    fn wait_for_debounced_change_zero_window_returns_first_event_without_draining() {
        let (tx, rx) = mpsc::sync_channel(4);
        tx.send(PathBuf::from("app/a.tsx")).unwrap();
        tx.send(PathBuf::from("app/b.tsx")).unwrap();

        assert_eq!(
            wait_for_debounced_change_or_shutdown(&rx, Duration::ZERO, || false),
            Some(PathBuf::from("app/a.tsx"))
        );
        assert_eq!(rx.try_recv(), Ok(PathBuf::from("app/b.tsx")));
    }

    #[test]
    fn wait_for_debounced_change_exits_promptly_on_shutdown_while_idle_or_debouncing() {
        use std::cell::Cell;

        // 1. Shutdown while idle exits after the second poll without waiting for events.
        let (_tx_idle, rx_idle) = mpsc::sync_channel::<PathBuf>(4);
        let idle_polls = Cell::new(0usize);
        let res_idle =
            wait_for_debounced_change_or_shutdown(&rx_idle, Duration::from_secs(5), || {
                idle_polls.set(idle_polls.get() + 1);
                idle_polls.get() >= 2
            });
        assert_eq!(res_idle, None);
        assert_eq!(idle_polls.get(), 2);

        // 2. Shutdown during the debounce window aborts the pending event instead of waiting out the window.
        let (tx_busy, rx_busy) = mpsc::sync_channel::<PathBuf>(4);
        tx_busy.send(PathBuf::from("app/page.tsx")).unwrap();
        let busy_polls = Cell::new(0usize);
        let res_busy =
            wait_for_debounced_change_or_shutdown(&rx_busy, Duration::from_secs(5), || {
                busy_polls.set(busy_polls.get() + 1);
                busy_polls.get() >= 3
            });
        assert_eq!(res_busy, None);
        assert_eq!(busy_polls.get(), 3);
        assert_eq!(rx_busy.try_recv(), Err(mpsc::TryRecvError::Empty));

        // 3. Shutdown coinciding with channel disconnect during debounce returns None rather than emitting stale work.
        let (tx_disc, rx_disc) = mpsc::sync_channel::<PathBuf>(4);
        tx_disc.send(PathBuf::from("app/page.tsx")).unwrap();
        drop(tx_disc);
        let disc_polls = Cell::new(0usize);
        let res_disc =
            wait_for_debounced_change_or_shutdown(&rx_disc, Duration::from_secs(5), || {
                disc_polls.set(disc_polls.get() + 1);
                disc_polls.get() >= 3
            });
        assert_eq!(res_disc, None);
        assert_eq!(disc_polls.get(), 3);
    }

    #[test]
    fn optional_json_config_helpers_handle_ts_valid_json_and_malformed_json() {
        let dir = tempfile::tempdir().unwrap();
        let ts_cfg = dir.path().join("draki.config.ts");
        assert!(load_optional_json_config(&ts_cfg).unwrap().is_none());
        assert_eq!(reload_engine_if_json(&ts_cfg), None);

        let json_cfg = dir.path().join("draki.json");
        fs::write(&json_cfg, r#"{"engine": "gpui"}"#).unwrap();
        assert_eq!(
            load_optional_json_config(&json_cfg)
                .unwrap()
                .expect("json config should load")
                .engine,
            Engine::Gpui
        );
        assert_eq!(reload_engine_if_json(&json_cfg), Some(Engine::Gpui));

        fs::write(&json_cfg, "{ broken").unwrap();
        let err = load_optional_json_config(&json_cfg).expect_err("malformed json must fail");
        assert!(matches!(
            err.downcast_ref::<crate::config::ConfigError>(),
            Some(crate::config::ConfigError::ParseFailed { path, .. }) if path == &json_cfg
        ));
        assert_eq!(reload_engine_if_json(&json_cfg), None);

        // Multi-engine config respects explicit `--engine` override on reload.
        fs::write(
            &json_cfg,
            r#"{
                "engine": "iced",
                "targets": {
                    "iced": { "outDir": "./src/gen/iced" },
                    "gpui": { "outDir": "./src/gen/gpui" }
                }
            }"#,
        )
        .unwrap();
        assert!(
            reload_resolved_config_if_json(&ts_cfg, Some(Engine::Gpui))
                .expect("ts config reload")
                .is_none()
        );

        let (raw_reloaded, gpui_reloaded) =
            reload_resolved_config_if_json(&json_cfg, Some(Engine::Gpui))
                .expect("gpui target reload")
                .expect("gpui target should reload");
        assert!(
            raw_reloaded.is_multi_engine(),
            "raw config must retain multi-engine targets so codegen materializes on reload"
        );
        assert_eq!(raw_reloaded.targets.len(), 2);
        assert_eq!(gpui_reloaded.engine, Engine::Gpui);
        assert_eq!(gpui_reloaded.out_dir, "./src/gen/gpui");
        assert!(gpui_reloaded.targets.is_empty());

        let (raw_default, default_reloaded) = reload_resolved_config_if_json(&json_cfg, None)
            .expect("default target reload")
            .expect("default target should reload");
        assert!(raw_default.is_multi_engine());
        assert_eq!(default_reloaded.engine, Engine::Iced);
        assert_eq!(default_reloaded.out_dir, "./src/gen/iced");
        assert!(default_reloaded.targets.is_empty());

        fs::write(
            &json_cfg,
            r#"{
                "targets": {
                    "iced": { "outDir": "./src/gen/iced" }
                }
            }"#,
        )
        .unwrap();
        let err = reload_resolved_config_if_json(&json_cfg, Some(Engine::Gpui))
            .expect_err("unconfigured engine must be reported");
        assert!(
            matches!(
                err.downcast_ref::<crate::config::ConfigError>(),
                Some(crate::config::ConfigError::UnconfiguredEngine {
                    requested: Engine::Gpui,
                    ..
                })
            ),
            "unexpected reload error: {err:#}"
        );
    }

    #[test]
    fn build_dev_cargo_env_includes_devtools_and_switches_engine_cfg() {
        let record = RecordEnvConfig {
            record: true,
            record_fps: Some(30),
            ..Default::default()
        };

        let iced_env = build_dev_cargo_env(
            Engine::Iced,
            Some("ipc:///tmp/draki-dev.sock"),
            &record,
            &AmbientRustflags {
                encoded: None,
                rustflags: Some("-D warnings".to_string()),
            },
        );
        assert_eq!(iced_env.len(), 6);
        assert_eq!(
            &iced_env[..5],
            &[
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                (
                    "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                    "ipc:///tmp/draki-dev.sock".to_string(),
                ),
                ("DRAKI_DEVTOOLS_RECORD".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_RECORD_FPS".to_string(), "30".to_string()),
                ("DRAKI_DEVTOOLS_OVERLAY".to_string(), "1".to_string()),
            ]
        );
        assert_eq!(iced_env[5].0, "CARGO_ENCODED_RUSTFLAGS");
        assert_eq!(
            iced_env[5].1.split('\x1f').collect::<Vec<_>>(),
            vec![
                "-D",
                "warnings",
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

        let gpui_env = build_dev_cargo_env(
            Engine::Gpui,
            Some("ipc:///tmp/draki-dev.sock"),
            &RecordEnvConfig::default(),
            &AmbientRustflags {
                encoded: Some(iced_env[5].1.clone()),
                rustflags: Some("-C ignored".to_string()),
            },
        );
        assert_eq!(gpui_env.len(), 3);
        assert_eq!(gpui_env[0], ("DRAKI_DEVTOOLS".to_string(), "1".to_string()));
        assert_eq!(
            gpui_env[1],
            (
                "DRAKI_DEVTOOLS_ENDPOINT".to_string(),
                "ipc:///tmp/draki-dev.sock".to_string(),
            )
        );
        assert_eq!(gpui_env[2].0, "CARGO_ENCODED_RUSTFLAGS");
        assert_eq!(
            gpui_env[2].1.split('\x1f').collect::<Vec<_>>(),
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
    fn resolve_codemap_path_matches_core_slug_precedence_and_env_handling() {
        let dir = tempfile::tempdir().expect("tempdir");

        // 1. Directory basename fallback sanitizes punctuation deterministically.
        let named_dir = dir.path().join("My Studio.App!");
        std::fs::create_dir_all(&named_dir).expect("mkdir named_dir");
        assert_eq!(
            resolve_codemap_file_name(&named_dir),
            "My-Studio-App.draki-codemap.json"
        );
        assert_eq!(
            resolve_codemap_path(&named_dir, Engine::Iced),
            named_dir
                .join(".draki")
                .join("iced")
                .join("My-Studio-App.draki-codemap.json")
        );

        // 2. package.json scoped name strips @scope/ and sanitizes punctuation.
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name": "@acme/my cool.app"}"#,
        )
        .expect("write package.json");
        assert_eq!(
            resolve_codemap_file_name(dir.path()),
            "my-cool-app.draki-codemap.json"
        );

        // 3. Cargo.toml [package].name wins over package.json AND ignores earlier section `name` keys.
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[workspace]\nmembers = []\n\n[[bin]]\nname = \"wrong-bin\"\n\n[dependencies]\nname = \"wrong-dep\"\n\n[package]\nname = \"showcase-iced\"\nversion = \"0.1.0\"\n",
        )
        .expect("write Cargo.toml");
        assert_eq!(
            resolve_codemap_file_name(dir.path()),
            "showcase-iced.draki-codemap.json"
        );

        let expected_codemap = dir
            .path()
            .join(".draki/iced/showcase-iced.draki-codemap.json");
        assert_eq!(
            resolve_codemap_path(dir.path(), Engine::Iced),
            expected_codemap
        );

        // Auto-detection returns None before file exists, Some(path) once generated,
        // None when ambient DRAKI_CODEMAP is set, and explicit --codemap always wins.
        assert_eq!(
            resolve_effective_codemap_path(dir.path(), Engine::Iced, None, false),
            None
        );
        std::fs::create_dir_all(expected_codemap.parent().unwrap()).expect("mkdir .draki/iced");
        std::fs::write(&expected_codemap, "{}").expect("write sidecar");
        assert_eq!(
            resolve_effective_codemap_path(dir.path(), Engine::Iced, None, false),
            Some(expected_codemap.clone())
        );
        assert_eq!(
            resolve_effective_codemap_path(dir.path(), Engine::Iced, None, true),
            None
        );
        let explicit = dir.path().join("custom.draki-codemap.json");
        assert_eq!(
            resolve_effective_codemap_path(dir.path(), Engine::Iced, Some(&explicit), true),
            Some(explicit.clone())
        );

        // set_or_clear_codemap_env replaces without duplicating DRAKI_CODEMAP.
        let mut env = vec![("DRAKI_DEVTOOLS".to_string(), "1".to_string())];
        set_or_clear_codemap_env(&mut env, Some(&expected_codemap));
        set_or_clear_codemap_env(&mut env, Some(&explicit));
        assert_eq!(
            env.iter().filter(|(k, _)| k == "DRAKI_CODEMAP").count(),
            1
        );
        assert_eq!(
            env.iter()
                .find(|(k, _)| k == "DRAKI_CODEMAP")
                .map(|(_, v)| v.as_str()),
            Some(explicit.to_string_lossy().as_ref())
        );
        set_or_clear_codemap_env(&mut env, None);
        assert!(!env.iter().any(|(k, _)| k == "DRAKI_CODEMAP"));
    }

    #[test]
    fn extract_relevant_changed_path_short_circuits_non_watched_extensions_before_ignored_dir_check()
    {
        let mut ignored_checks = 0usize;
        let non_watched_event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(PathBuf::from("/workspace/project/app/page.tsx.swp"))
            .add_path(PathBuf::from("/workspace/project/app/.DS_Store"))
            .add_path(PathBuf::from("/workspace/project/target/debug/app.d"))
            .add_path(PathBuf::from("/workspace/project/assets/logo.png"));

        let res = extract_relevant_changed_path_with(&non_watched_event, |_| {
            ignored_checks += 1;
            false
        });
        assert_eq!(res, None);
        assert_eq!(
            ignored_checks, 0,
            "non-watched extensions must short-circuit before ignored-dir canonicalization"
        );

        // Non-mutating events (Access / Metadata) must also short-circuit before checking paths.
        let access_event = Event::new(EventKind::Access(AccessKind::Any))
            .add_path(PathBuf::from("/workspace/project/app/page.tsx"));
        let res_access = extract_relevant_changed_path_with(&access_event, |_| {
            ignored_checks += 1;
            false
        });
        assert_eq!(res_access, None);
        assert_eq!(ignored_checks, 0);

        // Watched extension still invokes the ignored-dir check and returns the path when not ignored.
        let watched_event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(PathBuf::from("/workspace/project/app/scratch.tmp"))
            .add_path(PathBuf::from("/workspace/project/app/page.tsx"));
        let res_watched = extract_relevant_changed_path_with(&watched_event, |_| {
            ignored_checks += 1;
            false
        });
        assert_eq!(
            res_watched,
            Some(PathBuf::from("/workspace/project/app/page.tsx"))
        );
        assert_eq!(
            ignored_checks, 1,
            "only watched source paths should reach the ignored-dir predicate"
        );
    }
}
