//! Headless stress & lifecycle leak suite for `draki_cli::runner::WarmRunner`.
//!
//! Drives `WarmRunner` through 25+ (60+ in `DRAKI_STRESS_HEAVY=1`) rapid consecutive
//! TSX->Rust codegen rebuild, syntax-error recovery, crash-respawn, and graceful shutdown cycles
//! on an isolated temporary Draki project, measuring cold vs warm build latency (p50/p95/p99 ms)
//! and verifying zero NDJSON stdout framing corruption and zero orphan/zombie Node child processes.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use draki_cli::config::Engine;
use draki_cli::runner::{WarmBuildRequest, WarmRunner};
use draki_cli::scaffold::init_project;
use tempfile::TempDir;

#[derive(Debug, Clone, Copy)]
struct LatencyStatsMs {
    samples: usize,
    min_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
    mean_ms: f64,
}

impl LatencyStatsMs {
    fn from_micros(mut samples_us: Vec<u64>) -> Self {
        assert!(
            !samples_us.is_empty(),
            "build latency sample list must not be empty"
        );
        samples_us.sort_unstable();
        let len = samples_us.len();
        let sum_us: u128 = samples_us.iter().map(|&v| u128::from(v)).sum();
        let pct = |q: f64| -> f64 {
            let rank = ((len as f64) * q).ceil() as usize;
            let idx = rank.saturating_sub(1).min(len - 1);
            (samples_us[idx] as f64) / 1_000.0
        };
        Self {
            samples: len,
            min_ms: (samples_us[0] as f64) / 1_000.0,
            p50_ms: pct(0.50),
            p95_ms: pct(0.95),
            p99_ms: pct(0.99),
            max_ms: (samples_us[len - 1] as f64) / 1_000.0,
            mean_ms: (sum_us as f64) / (len as f64) / 1_000.0,
        }
    }
}

fn is_heavy_mode() -> bool {
    std::env::var("DRAKI_STRESS_HEAVY")
        .ok()
        .is_none_or(|v| !matches!(v.trim(), "0" | "false" | "FALSE" | "no"))
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("resolve workspace root from crates/draki-cli")
        .to_path_buf()
}

#[cfg(unix)]
fn is_pid_alive_or_zombie(pid: u32) -> bool {
    let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if raw_pid <= 1 {
        return false;
    }
    // SAFETY: `kill(pid, 0)` performs a kernel permission/existence check without sending a signal.
    unsafe { libc::kill(raw_pid, 0) == 0 }
}

#[cfg(unix)]
fn is_process_group_alive(pgid: u32) -> bool {
    let Ok(raw_pgid) = libc::pid_t::try_from(pgid) else {
        return false;
    };
    if raw_pgid <= 1 {
        return false;
    }
    // SAFETY: `raw_pgid > 1`, so `-raw_pgid <= -2` probes only the child process group.
    unsafe { libc::kill(-raw_pgid, 0) == 0 }
}

#[cfg(unix)]
fn assert_pid_and_group_reaped(pid: u32, context: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while (is_pid_alive_or_zombie(pid) || is_process_group_alive(pid)) && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !is_pid_alive_or_zombie(pid),
        "{context}: daemon/child PID {pid} leaked as orphan or zombie after WarmRunner shutdown"
    );
    assert!(
        !is_process_group_alive(pid),
        "{context}: process group -{pid} still has surviving processes after WarmRunner shutdown"
    );
}

#[cfg(windows)]
fn assert_pid_and_group_reaped(pid: u32, context: &str) {
    use std::ffi::c_void;

    type Bool = i32;
    type Dword = u32;
    type RawHandle = *mut c_void;

    const PROCESS_SYNCHRONIZE: Dword = 0x0010_0000;
    const WAIT_TIMEOUT: Dword = 0x0000_0102;

    unsafe extern "system" {
        fn OpenProcess(desired_access: Dword, inherit_handle: Bool, process_id: Dword)
        -> RawHandle;
        fn WaitForSingleObject(handle: RawHandle, milliseconds: Dword) -> Dword;
        fn CloseHandle(object: RawHandle) -> Bool;
    }

    if pid == 0 {
        return;
    }
    // SAFETY: `OpenProcess` probes kernel PID existence with read-only synchronization access.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return;
    }
    // SAFETY: `handle` is valid; waits up to 2,000ms for the process to enter signaled state.
    let wait_rc = unsafe { WaitForSingleObject(handle, 2_000) };
    // SAFETY: `handle` is owned locally and closed once.
    unsafe {
        CloseHandle(handle);
    }
    assert_ne!(
        wait_rc, WAIT_TIMEOUT,
        "{context}: Windows daemon/child PID {pid} survived WarmRunner Job Object shutdown"
    );
}

#[cfg(not(any(unix, windows)))]
fn assert_pid_and_group_reaped(_pid: u32, _context: &str) {}

fn valid_page_tsx(cycle: usize) -> String {
    let accent = [
        "bg-blue-600",
        "bg-emerald-600",
        "bg-amber-600",
        "bg-purple-600",
    ][cycle & 3];
    format!(
        r#"import {{ Button, Column, Container, Row, Text, useWindowTitle }} from "@draki/core";
import {{ actions, model }} from "./.draki/page.gen";

export default function StressPage() {{
  useWindowTitle("WarmRunner Stress Cycle #{cycle}");

  return (
    <Container class="w-full h-full p-6 bg-neutral-950">
      <Column class="gap-3 w-full">
        <Text class="text-xl font-bold text-white">Stress Marker Cycle-{cycle}</Text>
        <Text class="text-sm text-neutral-400">Counter: {{model.count}}</Text>
        <Row class="gap-2 items-center">
          <Button class="px-3 py-2 rounded-md {accent} text-white" onClick={{actions.increment}}>
            Step-{cycle}
          </Button>
          <Button class="px-3 py-2 rounded-md bg-neutral-800 text-neutral-100" onClick={{actions.reset}}>
            Reset
          </Button>
        </Row>
      </Column>
    </Container>
  );
}}
"#
    )
}

fn broken_page_tsx(cycle: usize) -> &'static str {
    match cycle % 3 {
        0 => {
            // Unclosed JSX tag / syntax error.
            r#"import { Container, Text } from "@draki/core";
export default function BrokenSyntax() {
  return (
    <Container class="p-4">
      <Text>Unclosed JSX tag
  );
}
"#
        }
        1 => {
            // Malformed TypeScript token stream.
            r#"export default function BrokenTokens( {{{ ??? @@@ ))"#
        }
        _ => {
            // Static evaluation error (throwing during component evaluation).
            r#"export default function BrokenEval() {
  throw new Error("simulated TSX evaluation explosion");
}
"#
        }
    }
}

/// Configures `project_dir` and returns a `WarmRunner` backed by the real workspace `@draki/core`
/// TSX compiler across Unix and Windows.
fn build_real_project_warm_runner(sandbox_root: &Path, project_dir: &Path) -> WarmRunner {
    let ws_root = workspace_root();
    let ws_tsx = draki_cli::runner::find_local_tsx(&ws_root).unwrap_or_else(|| {
        panic!(
            "workspace `node_modules/.bin/tsx` not found under {}; run `pnpm install` before running draki-cli stress tests",
            ws_root.display()
        )
    });
    let ws_runner_ts = ws_root
        .join("packages")
        .join("core")
        .join("src")
        .join("runner.ts");
    assert!(
        ws_runner_ts.is_file(),
        "workspace runner not found at {}",
        ws_runner_ts.display()
    );

    let cfg_path = project_dir.join("draki.json");
    let mut cfg_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cfg_path).expect("read draki.json"))
            .expect("parse draki.json");
    cfg_json["format"] = serde_json::Value::Bool(false);

    #[cfg(unix)]
    {
        let _ = ws_tsx;
        std::os::unix::fs::symlink(
            ws_root.join("node_modules"),
            sandbox_root.join("node_modules"),
        )
        .expect("symlink workspace node_modules into sandbox_root");
        std::os::unix::fs::symlink(ws_root.join("packages"), sandbox_root.join("packages"))
            .expect("symlink workspace packages into sandbox_root");
        fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&cfg_json).expect("serialize draki.json"),
        )
        .expect("update draki.json");
        WarmRunner::new(project_dir)
    }

    #[cfg(not(unix))]
    {
        let _ = sandbox_root;
        let iced_entry = ws_root
            .join("packages/iced-core/src/index.ts")
            .to_string_lossy()
            .replace('\\', "/");
        cfg_json["enginePackage"] = serde_json::Value::String(format!("file:///{iced_entry}"));
        fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&cfg_json).expect("serialize draki.json"),
        )
        .expect("update draki.json");
        WarmRunner::with_custom_command(
            project_dir,
            ws_tsx.to_string_lossy().into_owned(),
            vec![
                ws_runner_ts.to_string_lossy().into_owned(),
                "--daemon".to_string(),
            ],
            vec![("DRAKI_RUNNER_DAEMON".to_string(), "1".to_string())],
        )
    }
}

#[test]
#[ignore = "stress test — run on CI via -- --ignored"]
fn stress_warm_runner_real_project_25_plus_cycles_cold_vs_warm_and_syntax_recovery() {
    let heavy = is_heavy_mode();
    let total_cycles = if heavy { 60usize } else { 28usize };

    let sandbox = TempDir::new().expect("create sandbox tempdir");
    let project_dir = sandbox.path().join("stress-app");
    fs::create_dir_all(&project_dir).expect("create project subdir");

    init_project(&project_dir, Engine::Iced, Some("stress-app"))
        .expect("scaffold minimal Draki Iced project");
    let mut warm = build_real_project_warm_runner(sandbox.path(), &project_dir);

    let cfg_path = project_dir.join("draki.json");
    let page_tsx_path = project_dir.join("app/page.tsx");
    let generated_rs_path = project_dir.join("src/generated/mod.rs");

    fs::write(&page_tsx_path, valid_page_tsx(0)).expect("write cycle 0 page.tsx");

    assert_eq!(warm.spawn_count(), 0);
    assert!(!warm.is_warm());

    // 1. Cold build #1 (spawns persistent Node/tsx daemon + warms compiler caches).
    let cold_t0 = Instant::now();
    let cold_resp = warm
        .build(&WarmBuildRequest {
            id: Some(100),
            config: Some(cfg_path.to_string_lossy().into_owned()),
            devtools: true,
            ..WarmBuildRequest::default()
        })
        .expect("cold build #1 must succeed");
    let cold_build_1_ms = cold_t0.elapsed().as_secs_f64() * 1_000.0;

    assert!(cold_resp.ok);
    assert_eq!(cold_resp.id, Some(100));
    assert_eq!(warm.spawn_count(), 1);
    assert!(warm.is_warm());
    let first_daemon_pid = warm
        .child_pid()
        .expect("daemon PID present after cold build");
    assert!(generated_rs_path.is_file(), "generated mod.rs must exist");
    let gen_0 = fs::read_to_string(&generated_rs_path).expect("read generated mod.rs");
    assert!(
        gen_0.contains("Stress Marker Cycle-0"),
        "generated Rust output must reflect Cycle-0 TSX content"
    );

    let mut warm_build_samples_us = Vec::with_capacity(total_cycles);
    let mut syntax_errors_recovered = 0usize;
    let mut observed_pids = vec![first_daemon_pid];
    let midpoint_shutdown_cycle = total_cycles / 2;
    let mut cold_build_2_ms = 0.0_f64;

    for cycle in 1..=total_cycles {
        // Mid-run graceful shutdown & cold respawn check.
        if cycle == midpoint_shutdown_cycle {
            let pid_before_shutdown = warm.child_pid().expect("warm PID before explicit shutdown");
            warm.shutdown();
            assert!(!warm.is_warm());
            assert_pid_and_group_reaped(pid_before_shutdown, "mid-run WarmRunner::shutdown");

            fs::write(&page_tsx_path, valid_page_tsx(cycle)).expect("write post-shutdown page.tsx");
            let req_id = 1_000 + (cycle as u64);
            let respawn_t0 = Instant::now();
            let resp = warm
                .build(&WarmBuildRequest {
                    id: Some(req_id),
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    devtools: cycle.is_multiple_of(2),
                    ..WarmBuildRequest::default()
                })
                .expect("cold respawn build after explicit shutdown must succeed");
            cold_build_2_ms = respawn_t0.elapsed().as_secs_f64() * 1_000.0;

            assert_eq!(resp.id, Some(req_id));
            assert_eq!(warm.spawn_count(), 2);
            let new_pid = warm.child_pid().expect("new daemon PID after respawn");
            observed_pids.push(new_pid);
            continue;
        }

        // Every 5th cycle injects a syntax / static-eval error and verifies survival + clean recovery!
        if cycle % 5 == 0 {
            let pid_before_err = warm
                .child_pid()
                .expect("active daemon PID before syntax error");
            let spawns_before_err = warm.spawn_count();
            fs::write(&page_tsx_path, broken_page_tsx(cycle)).expect("write broken page.tsx");

            let err_req_id = 5_000 + (cycle as u64);
            let err = warm
                .build(&WarmBuildRequest {
                    id: Some(err_req_id),
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    devtools: false,
                    ..WarmBuildRequest::default()
                })
                .expect_err("broken TSX syntax must fail WarmRunner::build");
            let err_msg = format!("{err:#}");
            if cycle % 3 == 2 {
                assert!(
                    err_msg.contains("simulated TSX evaluation explosion"),
                    "expected thrown component evaluation error, got: {err_msg}"
                );
            } else {
                assert!(
                    err_msg.contains("Transform failed")
                        || err_msg.contains("StaticEvalError")
                        || err_msg.contains("page.tsx"),
                    "expected TSX syntax/compile diagnostic referencing page.tsx, got: {err_msg}"
                );
            }
            assert_eq!(
                warm.spawn_count(),
                spawns_before_err,
                "TSX syntax/eval error must NOT crash or respawn the warm daemon"
            );
            assert_eq!(
                warm.child_pid(),
                Some(pid_before_err),
                "warm daemon PID must remain unchanged across syntax errors"
            );
            syntax_errors_recovered += 1;
        }

        // Valid TSX edit -> warm incremental rebuild with strict NDJSON correlation ID check.
        fs::write(&page_tsx_path, valid_page_tsx(cycle)).expect("write valid page.tsx");
        let pid_expected = warm.child_pid().expect("warm daemon PID");
        let spawns_expected = warm.spawn_count();
        let req_id = 10_000 + (cycle as u64);

        let warm_t0 = Instant::now();
        let resp = warm
            .build(&WarmBuildRequest {
                id: Some(req_id),
                config: Some(cfg_path.to_string_lossy().into_owned()),
                devtools: cycle % 3 == 0,
                release: cycle % 7 == 0,
                ..WarmBuildRequest::default()
            })
            .unwrap_or_else(|e| panic!("warm build cycle {cycle} failed after recovery: {e:#}"));
        let elapsed_us = warm_t0.elapsed().as_micros() as u64;
        warm_build_samples_us.push(elapsed_us);

        assert!(resp.ok);
        assert_eq!(
            resp.id,
            Some(req_id),
            "NDJSON response framing desynchronized at cycle {cycle}"
        );
        assert_eq!(warm.spawn_count(), spawns_expected);
        assert_eq!(warm.child_pid(), Some(pid_expected));

        let generated_src =
            fs::read_to_string(&generated_rs_path).expect("read updated generated mod.rs");
        assert!(
            generated_src.contains(&format!("Stress Marker Cycle-{cycle}"))
                && generated_src.contains("pub struct App"),
            "generated Rust code at cycle {cycle} did not contain updated marker and App struct"
        );
    }

    let final_pid = warm.child_pid().expect("final warm daemon PID");
    observed_pids.push(final_pid);
    drop(warm);

    for pid in observed_pids {
        assert_pid_and_group_reaped(pid, "post-Drop WarmRunner cleanup");
    }

    let warm_stats = LatencyStatsMs::from_micros(warm_build_samples_us);
    let speedup = cold_build_1_ms / warm_stats.p50_ms.max(0.01);
    println!(
        "[STRESS][warm-runner-codegen] mode=real-tsx-compiler cycles={total_cycles} syntax_recoveries={syntax_errors_recovered} | cold1={cold_build_1_ms:.2}ms cold2={cold_build_2_ms:.2}ms | warm_ms(n={}): min={:.2} p50={:.2} p95={:.2} p99={:.2} max={:.2} mean={:.2} | speedup={speedup:.1}x",
        warm_stats.samples,
        warm_stats.min_ms,
        warm_stats.p50_ms,
        warm_stats.p95_ms,
        warm_stats.p99_ms,
        warm_stats.max_ms,
        warm_stats.mean_ms,
    );

    assert!(
        total_cycles >= 25 && warm_stats.samples >= 25,
        "must execute 25+ warm rebuild cycles"
    );
    assert!(
        syntax_errors_recovered >= 5,
        "must exercise 5+ syntax-error recovery cycles"
    );
    assert!(
        warm_stats.p50_ms < cold_build_1_ms,
        "warm p50 build latency ({:.2}ms) must beat cold spawn+build latency ({cold_build_1_ms:.2}ms)",
        warm_stats.p50_ms
    );
}

#[test]
#[ignore = "stress test — run on CI via -- --ignored"]
fn stress_warm_runner_ndjson_framing_stderr_storm_crash_recovery_and_zero_orphans() {
    let heavy = is_heavy_mode();
    let cycles = if heavy { 160usize } else { 50usize };

    let project = TempDir::new().expect("create NDJSON stress tempdir");
    let dist_dir = project.path().join("node_modules/@draki/core/dist");
    fs::create_dir_all(&dist_dir).expect("create mock runner dist dir");
    let cfg_path = project.path().join("draki.json");
    fs::write(&cfg_path, r#"{"engine":"gpui"}"#).expect("write draki.json");

    // Daemon script that:
    // 1. Spawns a background grandchild Node process inside its process group (to test orphan reaping!),
    // 2. Redirects `console.log`/`info` to stderr (mirroring `packages/core/src/runner.ts`),
    // 3. Emits heavy stderr diagnostic bursts, blank keepalive lines on stdout, and large 64KB+ NDJSON responses,
    // 4. Simulates both structured `StaticEvalError`s and unexpected mid-build daemon crashes (`process.exit(1)`).
    fs::write(
        dist_dir.join("runner.js"),
        r#"import { spawn } from "node:child_process";
import { appendFileSync, existsSync, writeFileSync } from "node:fs";
import * as readline from "node:readline";

const grandchild = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"], {
  stdio: "ignore",
});
grandchild.unref();
appendFileSync("pids.log", `daemon:${process.pid}\n`);
if (grandchild.pid) {
  appendFileSync("pids.log", `grandchild:${grandchild.pid}\n`);
}

console.log = (...args) => console.error(...args);
console.info = (...args) => console.error(...args);

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity, terminal: false });
let count = 0;

for await (const rawLine of rl) {
  const trimmed = rawLine.trim();
  if (!trimmed) continue;
  const req = JSON.parse(trimmed);
  count += 1;

  console.log(`[daemon-console-redirect] build #${count}`);
  process.stderr.write(`[daemon-stderr-burst:${count}] ` + "diag-".repeat(24) + "\n");

  if (
    typeof req.codemapOut === "string" &&
    req.codemapOut.startsWith("simulate-crash-once-") &&
    !existsSync(`${req.codemapOut}.flag`)
  ) {
    writeFileSync(`${req.codemapOut}.flag`, "1");
    process.exit(1);
  }

  if (req.codemapOut === "simulate-syntax-error") {
    process.stdout.write("\n");
    process.stdout.write(JSON.stringify({
      ok: false,
      id: req.id,
      error: "[StaticEvalError] unexpected token in app/page.tsx:14:9",
      kind: "StaticEvalError",
    }) + "\n");
    continue;
  }

  const files = Array.from({ length: 64 }, (_, idx) => `src/generated/chunk_${count}_${idx}.rs`);
  process.stdout.write("   \n");
  process.stdout.write(JSON.stringify({
    ok: true,
    id: req.id,
    projectDir: req.rootDir,
    targets: ["gpui"],
    files,
  }) + "\n");
}
"#,
    )
    .expect("write NDJSON storm runner.js");

    struct PidLogCleanupGuard {
        pids_log: PathBuf,
        disarmed: bool,
    }

    impl Drop for PidLogCleanupGuard {
        fn drop(&mut self) {
            if self.disarmed {
                return;
            }
            let Ok(raw) = fs::read_to_string(&self.pids_log) else {
                return;
            };
            for line in raw.lines() {
                let Some((_, pid_str)) = line.split_once(':') else {
                    continue;
                };
                let Ok(pid) = pid_str.trim().parse::<u32>() else {
                    continue;
                };
                #[cfg(unix)]
                if let Ok(raw_pid) = libc::pid_t::try_from(pid)
                    && raw_pid > 1
                {
                    if is_process_group_alive(pid) {
                        // SAFETY: `raw_pid > 1`, so `-raw_pid <= -2` targets only the leaked group.
                        unsafe {
                            libc::kill(-raw_pid, libc::SIGKILL);
                        }
                    }
                    if is_pid_alive_or_zombie(pid) {
                        // SAFETY: `raw_pid > 1` and confirmed still present.
                        unsafe {
                            libc::kill(raw_pid, libc::SIGKILL);
                        }
                    }
                }
                #[cfg(windows)]
                if pid > 0 {
                    let _ = std::process::Command::new("taskkill")
                        .args(["/F", "/T", "/PID", &pid.to_string()])
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                }
            }
        }
    }

    let mut pid_cleanup_guard = PidLogCleanupGuard {
        pids_log: project.path().join("pids.log"),
        disarmed: false,
    };

    let mut samples_us = Vec::with_capacity(cycles);
    let mut crash_recoveries = 0usize;
    let mut syntax_recoveries = 0usize;

    {
        let mut warm = WarmRunner::new(project.path());
        for i in 1..=cycles {
            let req_id = 50_000 + (i as u64);
            if i % 11 == 0 {
                let err = warm
                    .build(&WarmBuildRequest {
                        id: Some(req_id),
                        config: Some(cfg_path.to_string_lossy().into_owned()),
                        codemap_out: Some("simulate-syntax-error".to_string()),
                        ..WarmBuildRequest::default()
                    })
                    .expect_err("simulated syntax error must return Err");
                assert!(format!("{err:#}").contains("StaticEvalError"));
                syntax_recoveries += 1;
                continue;
            }

            let codemap_out = if i % 17 == 0 {
                crash_recoveries += 1;
                Some(format!("simulate-crash-once-{i}"))
            } else {
                None
            };

            let t0 = Instant::now();
            let resp = warm
                .build(&WarmBuildRequest {
                    id: Some(req_id),
                    config: Some(cfg_path.to_string_lossy().into_owned()),
                    codemap_out,
                    devtools: true,
                    ..WarmBuildRequest::default()
                })
                .unwrap_or_else(|e| panic!("NDJSON storm cycle {i} failed: {e:#}"));
            samples_us.push(t0.elapsed().as_micros() as u64);

            assert!(resp.ok);
            assert_eq!(resp.id, Some(req_id));
            assert_eq!(resp.files.len(), 64);
        }
        assert_eq!(
            warm.spawn_count(),
            1 + (crash_recoveries as u64),
            "daemon must spawn once initially plus once per simulated crash"
        );
    }

    // Verify EVERY daemon AND EVERY grandchild Node worker recorded in `pids.log` is dead & reaped!
    let pids_raw = fs::read_to_string(project.path().join("pids.log")).expect("read pids.log");
    let mut verified_pids = 0usize;
    for line in pids_raw.lines() {
        let Some((role, pid_str)) = line.split_once(':') else {
            continue;
        };
        let pid: u32 = pid_str.trim().parse().expect("parse logged PID");
        assert_pid_and_group_reaped(pid, role);
        verified_pids += 1;
    }
    assert!(
        verified_pids >= 2 * (1 + crash_recoveries),
        "expected both daemon and grandchild PIDs to be logged and verified"
    );
    pid_cleanup_guard.disarmed = true;

    let stats = LatencyStatsMs::from_micros(samples_us);
    println!(
        "[STRESS][warm-runner-ndjson] cycles={cycles} syntax_recoveries={syntax_recoveries} crash_recoveries={crash_recoveries} verified_reaped_pids={verified_pids} | ipc_ms: p50={:.2} p95={:.2} p99={:.2} max={:.2} mean={:.2}",
        stats.p50_ms, stats.p95_ms, stats.p99_ms, stats.max_ms, stats.mean_ms,
    );
}
