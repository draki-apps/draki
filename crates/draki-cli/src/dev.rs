//! Interactive live-watch development workflow (`draki dev`) and debug launch helpers.

use std::path::{Component, Path, PathBuf};
use std::process::Child;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::config::{DrakiConfig, Engine};
use crate::runner::{
    AmbientRustflags, build_engine_cfg_env, canonicalize_clean, resolve_abs_path, run_codegen,
    spawn_cargo_with_env, strip_windows_verbatim_prefix,
};

/// Default port for the Draki Chrome-like DevTools server.
pub const DEFAULT_DEVTOOLS_PORT: u16 = 9229;
/// Minimum supported frame capture rate for DevTools session recording.
pub const MIN_RECORD_FPS: u32 = 1;
/// Maximum supported frame capture rate for DevTools session recording.
pub const MAX_RECORD_FPS: u32 = 60;
/// Default frame capture rate when `--record-fps` is not specified.
pub const DEFAULT_RECORD_FPS: u32 = 15;

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(250);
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
    pub devtools_port: u16,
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
        if matches!(name, ".draki" | "node_modules" | "target" | ".git") {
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

    if spec.engine == Engine::Iced {
        let mut features = Vec::new();
        if spec.devtools {
            features.push("draki-iced-core/devtools");
        }
        if spec.time_travel {
            // `iced/time-travel` already enables `iced/debug` in iced 0.14.
            features.push("iced/time-travel");
        } else if spec.iced_debug {
            features.push("iced/debug");
        }
        if !features.is_empty() {
            args.push("--features".to_string());
            args.push(features.join(","));
        }
    }

    args
}

/// Builds DevTools environment variables (`DRAKI_DEVTOOLS` and `DRAKI_DEVTOOLS_PORT`)
/// when DevTools is enabled.
pub fn build_devtools_env(devtools: bool, port: Option<u16>) -> Vec<(String, String)> {
    if !devtools {
        return Vec::new();
    }
    let resolved_port = port.unwrap_or(DEFAULT_DEVTOOLS_PORT);
    vec![
        ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
        ("DRAKI_DEVTOOLS_PORT".to_string(), resolved_port.to_string()),
    ]
}

/// Builds DevTools environment variables including optional session recording and
/// pointer overlay settings (`DRAKI_DEVTOOLS_RECORD*` and `DRAKI_DEVTOOLS_OVERLAY`).
///
/// Enabling recording (`record` / `record_out`) or `pointer_overlay` automatically
/// implies DevTools is active.
pub fn build_devtools_env_with_recording(
    devtools: bool,
    port: Option<u16>,
    record: &RecordEnvConfig,
) -> Vec<(String, String)> {
    let effective_devtools = devtools || record.implies_devtools();
    let mut env = build_devtools_env(effective_devtools, port);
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
pub fn format_debug_banner(
    engine: Engine,
    devtools_port: Option<u16>,
    iced_debug: bool,
    time_travel: bool,
) -> String {
    let mut out = format!("[draki] Debug & DevTools ({engine})\n");
    if let Some(port) = devtools_port {
        out.push_str(&format!("  • Draki DevTools:  http://127.0.0.1:{port}\n"));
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
        Engine::Tui => {
            out.push_str("  • TUI Runtime:     Ratatui + Crossterm (Tab/Shift+Tab focus, Ctrl+C quit)\n");
            if iced_debug || time_travel {
                out.push_str(
                    "  • Note:            --iced-debug / --time-travel only apply to Iced and were ignored\n",
                );
            }
        }
        Engine::Web => {
            out.push_str(
                "  • Web Runtime:     DOM / WASM (`draki bundle --target wasm` for static web bundle)\n",
            );
            if iced_debug || time_travel {
                out.push_str(
                    "  • Note:            --iced-debug / --time-travel only apply to Iced and were ignored\n",
                );
            }
        }
    }

    out
}

/// Formats the debug & DevTools shortcut banner including active recording or overlay status.
pub fn format_debug_banner_with_recording(
    engine: Engine,
    devtools_port: Option<u16>,
    iced_debug: bool,
    time_travel: bool,
    record: &RecordEnvConfig,
) -> String {
    let mut out = format_debug_banner(engine, devtools_port, iced_debug, time_travel);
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
    devtools_port: Option<u16>,
    iced_debug: bool,
    time_travel: bool,
) {
    print!(
        "{}",
        format_debug_banner(engine, devtools_port, iced_debug, time_travel)
    );
}

/// Prints the debug & DevTools shortcut banner with active recording or overlay status to stdout.
pub fn print_debug_banner_with_recording(
    engine: Engine,
    devtools_port: Option<u16>,
    iced_debug: bool,
    time_travel: bool,
    record: &RecordEnvConfig,
) {
    print!(
        "{}",
        format_debug_banner_with_recording(engine, devtools_port, iced_debug, time_travel, record)
    );
}

/// Builds the complete Cargo environment for `draki dev`, combining DevTools/recording
/// settings with engine `rustc` `--cfg` / `--check-cfg` flags.
pub fn build_dev_cargo_env(
    engine: Engine,
    devtools_port: u16,
    record: &RecordEnvConfig,
    ambient: &AmbientRustflags,
) -> Vec<(String, String)> {
    let mut env = build_devtools_env_with_recording(true, Some(devtools_port), record);
    env.push(build_engine_cfg_env(engine, ambient));
    env
}

/// Runs the interactive `draki dev` loop: initial DevTools codegen, optional native app launch,
/// debounced file watching, automatic regeneration, and clean child-process restarts.
pub fn run_dev_loop(opts: &DevOptions) -> Result<()> {
    let abs_config = resolve_abs_path(&opts.config)?;
    let project_dir = abs_config
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let config = load_optional_json_config(&abs_config)?;
    let mut engine = config.as_ref().map(|c| c.engine).unwrap_or(Engine::Iced);
    let app_rel = config
        .as_ref()
        .map(|c| c.app_dir.as_str())
        .unwrap_or("./app");
    let out_rel = config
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
        opts.devtools_port,
        &opts.record,
        &ambient_rustflags,
    );

    print_debug_banner_with_recording(
        engine,
        Some(opts.devtools_port),
        opts.iced_debug,
        opts.time_travel,
        &opts.record,
    );

    run_codegen(&project_dir, &abs_config, true)?;

    // Canonicalize `out_dir` after initial codegen so the directory exists on disk.
    let resolved_out_dir = canonicalize_or_keep(project_dir.join(out_rel));

    let mut child = ManagedChild::empty();
    if !opts.codegen_only {
        child.spawn(&project_dir, &cargo_args, &env_vars)?;
    }

    let (tx, rx) = mpsc::sync_channel::<PathBuf>(WATCH_CHANNEL_CAPACITY);
    let _watcher = create_source_watcher(tx, &project_dir, &app_dir, resolved_out_dir)?;
    let display_root = canonicalize_or_keep(project_dir.clone());

    println!("[draki dev] Watching for changes... (Press Ctrl+C to stop)");

    while let Some(changed_path) = wait_for_debounced_change(&rx, DEBOUNCE_WINDOW) {
        let display_path = changed_path
            .strip_prefix(&display_root)
            .or_else(|_| changed_path.strip_prefix(&project_dir))
            .unwrap_or(&changed_path);
        println!("[draki dev] Change detected: {}", display_path.display());

        if let Some(updated_engine) = reload_engine_if_json(&abs_config)
            && updated_engine != engine
        {
            engine = updated_engine;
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
                opts.devtools_port,
                &opts.record,
                &ambient_rustflags,
            );
        }

        if let Err(err) = run_codegen(&project_dir, &abs_config, true) {
            eprintln!("[draki dev] Codegen failed (waiting for next save): {err:#}");
            continue;
        }

        if !opts.codegen_only {
            println!("[draki dev] Restarting application...");
            if let Err(err) = child.spawn(&project_dir, &cargo_args, &env_vars) {
                eprintln!("[draki dev] Failed to restart application: {err:#}");
            }
        }
    }

    Ok(())
}

struct ManagedChild {
    child: Option<Child>,
}

impl ManagedChild {
    fn empty() -> Self {
        Self { child: None }
    }

    fn spawn(
        &mut self,
        project_dir: &Path,
        args: &[String],
        envs: &[(String, String)],
    ) -> Result<()> {
        self.stop();
        let child = spawn_cargo_with_env(project_dir, args, envs)?;
        self.child = Some(child);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            terminate_child(&mut child);
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.stop();
    }
}

fn terminate_child(child: &mut Child) {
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
    ignored_out_dir: PathBuf,
) -> Result<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| match res {
        Ok(event) => {
            if let Some(path) = extract_relevant_changed_path(&event, &ignored_out_dir) {
                let _ = tx.try_send(path);
            }
        }
        Err(err) => {
            eprintln!("[draki dev] file watcher error: {err}");
        }
    })
    .context("failed to initialize filesystem watcher")?;

    if app_dir.exists() {
        watcher
            .watch(app_dir, RecursiveMode::Recursive)
            .with_context(|| format!("failed to watch app directory {}", app_dir.display()))?;
    }

    let src_dir = canonicalize_or_keep(project_dir.join("src"));
    if src_dir.is_dir() && !src_dir.starts_with(app_dir) {
        watcher
            .watch(&src_dir, RecursiveMode::Recursive)
            .with_context(|| format!("failed to watch src directory {}", src_dir.display()))?;
    }

    // Watch the project root non-recursively so atomic-rename saves to `draki.json`
    // remain observable across backends (such as Linux inotify).
    let canon_project = canonicalize_or_keep(project_dir.to_path_buf());
    if canon_project.is_dir() && !canon_project.starts_with(app_dir) {
        watcher
            .watch(&canon_project, RecursiveMode::NonRecursive)
            .with_context(|| {
                format!(
                    "failed to watch project directory {}",
                    canon_project.display()
                )
            })?;
    }

    Ok(watcher)
}

fn is_mutating_event_kind(kind: EventKind) -> bool {
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any => true,
        EventKind::Modify(modify_kind) => !matches!(modify_kind, ModifyKind::Metadata(_)),
        EventKind::Access(_) | EventKind::Other => false,
    }
}

fn extract_relevant_changed_path(event: &Event, ignored_out_dir: &Path) -> Option<PathBuf> {
    if !is_mutating_event_kind(event.kind) {
        return None;
    }
    event
        .paths
        .iter()
        .find(|path| !path.starts_with(ignored_out_dir) && is_watched_source_path(path))
        .cloned()
}

fn wait_for_debounced_change(rx: &Receiver<PathBuf>, window: Duration) -> Option<PathBuf> {
    let mut latest = rx.recv().ok()?;
    let deadline = Instant::now() + window;

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Some(latest);
        }
        match rx.recv_timeout(remaining) {
            Ok(next) => latest = next,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return Some(latest),
        }
    }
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

fn reload_engine_if_json(abs_config: &Path) -> Option<Engine> {
    if !abs_config
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return None;
    }
    DrakiConfig::load(abs_config).ok().map(|cfg| cfg.engine)
}

fn canonicalize_or_keep(path: PathBuf) -> PathBuf {
    canonicalize_clean(&path).unwrap_or_else(|_| strip_windows_verbatim_prefix(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use notify::event::{AccessKind, CreateKind, DataChange, MetadataKind, RemoveKind, RenameMode};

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
            "/Users/dev/project/app/routes/settings/page.tsx",
            "/Users/dev/project/app/PAGE.TSX",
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
            "/Users/dev/project/src/generated/routes/home.rs",
            "app/.draki/page.gen.ts",
            "/Users/dev/project/app/settings/.draki/page.gen.ts",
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
                devtools: true,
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
                devtools: true,
                iced_debug: true,
                ..base_iced
            }),
            vec!["run", "--release"]
        );
    }

    #[test]
    fn build_devtools_env_sets_expected_vars_and_default_port() {
        assert!(build_devtools_env(false, None).is_empty());
        assert!(build_devtools_env(false, Some(9333)).is_empty());

        assert_eq!(
            build_devtools_env(true, None),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9229".to_string()),
            ]
        );
        assert_eq!(
            build_devtools_env(true, Some(9444)),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9444".to_string()),
            ]
        );
    }

    #[test]
    fn build_devtools_env_with_recording_handles_flags_and_fps_clamping() {
        let none = RecordEnvConfig::default();
        assert!(build_devtools_env_with_recording(false, None, &none).is_empty());
        assert_eq!(
            build_devtools_env_with_recording(true, Some(9333), &none),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9333".to_string()),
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
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9229".to_string()),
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
            build_devtools_env_with_recording(false, Some(9555), &record_out_with_fps),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9555".to_string()),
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
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9229".to_string()),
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
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9229".to_string()),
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
            build_devtools_env_with_recording(true, Some(9333), &fps_only),
            vec![
                ("DRAKI_DEVTOOLS".to_string(), "1".to_string()),
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9333".to_string()),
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
                    (
                        "DRAKI_DEVTOOLS_PORT".to_string(),
                        DEFAULT_DEVTOOLS_PORT.to_string(),
                    ),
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
        let iced_base = format_debug_banner(Engine::Iced, Some(9229), false, false);
        let gpui_base = format_debug_banner(Engine::Gpui, Some(9229), false, false);
        assert_eq!(
            format_debug_banner_with_recording(
                Engine::Iced,
                Some(9229),
                false,
                false,
                &RecordEnvConfig::default(),
            ),
            iced_base
        );

        let recording = format_debug_banner_with_recording(
            Engine::Iced,
            Some(9229),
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
            Some(9229),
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
            Some(9229),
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
            Some(9229),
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
    fn format_debug_banner_includes_devtools_url_and_engine_shortcuts() {
        let gpui_banner = format_debug_banner(Engine::Gpui, Some(9229), false, false);
        assert!(gpui_banner.contains("(gpui)"));
        assert!(gpui_banner.contains("http://127.0.0.1:9229"));
        assert!(gpui_banner.contains("Cmd + Option + I"));
        assert!(gpui_banner.contains("Ctrl + Shift + I"));
        assert!(!gpui_banner.contains("were ignored"));

        let gpui_ignored = format_debug_banner(Engine::Gpui, Some(9229), true, false);
        assert!(gpui_ignored.contains("only apply to Iced and were ignored"));

        let iced_hint = format_debug_banner(Engine::Iced, Some(9229), false, false);
        assert!(iced_hint.contains("(iced)"));
        assert!(iced_hint.contains("Pass --iced-debug or --time-travel"));
        assert!(!iced_hint.contains("iced/debug"));

        let iced_debug_banner = format_debug_banner(Engine::Iced, Some(9333), true, false);
        assert!(iced_debug_banner.contains("http://127.0.0.1:9333"));
        assert!(iced_debug_banner.contains("F12"));
        assert!(iced_debug_banner.contains("iced/debug"));

        let iced_tt_banner = format_debug_banner(Engine::Iced, None, true, true);
        assert!(!iced_tt_banner.contains("http://127.0.0.1"));
        assert!(iced_tt_banner.contains("F12"));
        assert!(iced_tt_banner.contains("iced/time-travel"));
        assert!(!iced_tt_banner.contains("iced/debug"));
    }

    #[test]
    fn extract_relevant_changed_path_filters_event_kinds_and_custom_out_dir() {
        let custom_out = Path::new("/proj/src/ui_gen");

        let read_event = Event {
            kind: EventKind::Access(AccessKind::Read),
            paths: vec![PathBuf::from("/proj/app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(extract_relevant_changed_path(&read_event, custom_out), None);

        let metadata_event = Event {
            kind: EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime)),
            paths: vec![PathBuf::from("/proj/app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&metadata_event, custom_out),
            None
        );

        let other_event = Event {
            kind: EventKind::Other,
            paths: vec![PathBuf::from("/proj/app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&other_event, custom_out),
            None
        );

        let empty_paths = Event {
            kind: EventKind::Create(CreateKind::File),
            paths: Vec::new(),
            attrs: Default::default(),
        };
        assert_eq!(extract_relevant_changed_path(&empty_paths, custom_out), None);

        let generated_event = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![PathBuf::from("/proj/src/ui_gen/mod.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&generated_event, custom_out),
            None
        );

        let modified_source = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![PathBuf::from("/proj/app/page.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&modified_source, custom_out),
            Some(PathBuf::from("/proj/app/page.tsx"))
        );

        let renamed_config = Event {
            kind: EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
            paths: vec![PathBuf::from("/proj/draki.json")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&renamed_config, custom_out),
            Some(PathBuf::from("/proj/draki.json"))
        );

        let removed_source = Event {
            kind: EventKind::Remove(RemoveKind::File),
            paths: vec![PathBuf::from("/proj/app/old.tsx")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&removed_source, custom_out),
            Some(PathBuf::from("/proj/app/old.tsx"))
        );

        let sibling_dir_event = Event {
            kind: EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            paths: vec![PathBuf::from("/proj/src/ui_gen_extra/mod.rs")],
            attrs: Default::default(),
        };
        assert_eq!(
            extract_relevant_changed_path(&sibling_dir_event, custom_out),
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
            extract_relevant_changed_path(&source_event, custom_out),
            Some(PathBuf::from("/proj/app/page.tsx"))
        );
    }

    #[test]
    fn wait_for_debounced_change_coalesces_burst_and_returns_latest_path() {
        let (tx, rx) = mpsc::sync_channel(8);
        tx.send(PathBuf::from("app/a.tsx")).unwrap();
        tx.send(PathBuf::from("app/b.tsx")).unwrap();
        tx.send(PathBuf::from("app/c.tsx")).unwrap();
        drop(tx);

        let coalesced = wait_for_debounced_change(&rx, Duration::from_secs(5));
        assert_eq!(coalesced, Some(PathBuf::from("app/c.tsx")));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn wait_for_debounced_change_returns_none_when_closed_empty() {
        let (tx, rx) = mpsc::sync_channel::<PathBuf>(1);
        drop(tx);
        assert_eq!(wait_for_debounced_change(&rx, Duration::from_secs(5)), None);
    }

    #[test]
    fn wait_for_debounced_change_returns_on_timeout_and_keeps_channel_open() {
        let (tx, rx) = mpsc::sync_channel(4);
        tx.send(PathBuf::from("app/a.tsx")).unwrap();

        assert_eq!(
            wait_for_debounced_change(&rx, Duration::from_millis(5)),
            Some(PathBuf::from("app/a.tsx"))
        );
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));

        tx.send(PathBuf::from("app/b.tsx")).unwrap();
        drop(tx);
        assert_eq!(
            wait_for_debounced_change(&rx, Duration::from_secs(5)),
            Some(PathBuf::from("app/b.tsx"))
        );
    }

    #[test]
    fn wait_for_debounced_change_zero_window_returns_first_event_without_draining() {
        let (tx, rx) = mpsc::sync_channel(4);
        tx.send(PathBuf::from("app/a.tsx")).unwrap();
        tx.send(PathBuf::from("app/b.tsx")).unwrap();

        assert_eq!(
            wait_for_debounced_change(&rx, Duration::ZERO),
            Some(PathBuf::from("app/a.tsx"))
        );
        assert_eq!(rx.try_recv(), Ok(PathBuf::from("app/b.tsx")));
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
        assert!(load_optional_json_config(&json_cfg).is_err());
        assert_eq!(reload_engine_if_json(&json_cfg), None);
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
            9333,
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
                ("DRAKI_DEVTOOLS_PORT".to_string(), "9333".to_string()),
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
                "cfg(engine,values(\"iced\",\"gpui\",\"tui\",\"web\"))",
                "--check-cfg",
                "cfg(iced)",
                "--check-cfg",
                "cfg(gpui)",
                "--check-cfg",
                "cfg(tui)",
                "--check-cfg",
                "cfg(web)",
            ]
        );

        let gpui_env = build_dev_cargo_env(
            Engine::Gpui,
            9333,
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
            ("DRAKI_DEVTOOLS_PORT".to_string(), "9333".to_string())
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
                "cfg(engine,values(\"iced\",\"gpui\",\"tui\",\"web\"))",
                "--check-cfg",
                "cfg(iced)",
                "--check-cfg",
                "cfg(gpui)",
                "--check-cfg",
                "cfg(tui)",
                "--check-cfg",
                "cfg(web)",
            ]
        );

        let web_env = build_dev_cargo_env(
            Engine::Web,
            9333,
            &RecordEnvConfig::default(),
            &AmbientRustflags {
                encoded: Some(gpui_env[2].1.clone()),
                rustflags: None,
            },
        );
        assert_eq!(
            web_env[2].1.split('\x1f').collect::<Vec<_>>(),
            vec![
                "-D",
                "warnings",
                "--cfg",
                "engine=\"web\"",
                "--cfg",
                "web",
                "--check-cfg",
                "cfg(engine,values(\"iced\",\"gpui\",\"tui\",\"web\"))",
                "--check-cfg",
                "cfg(iced)",
                "--check-cfg",
                "cfg(gpui)",
                "--check-cfg",
                "cfg(tui)",
                "--check-cfg",
                "cfg(web)",
            ]
        );
    }
}
