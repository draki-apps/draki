//! High-concurrency headless stress tests for `draki-runtime` (`Router` and `MockIoHub`).
//!
//! Hammers `Router` across 10,000+ rapid push/replace/back/forward/jump/query-param/guard cycles
//! and `MockIoHub` across 16 concurrent OS threads, verifying zero mutex poisoning, bounded
//! history/journal memory, thread-local scope isolation, and deterministic journal sequencing.

use std::collections::BTreeSet;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::Instant;

use draki_runtime::mock_io::{
    ClipboardMockState, MockNotificationEntry, global_hub, install_scoped,
};
use draki_runtime::router::{MAX_ROUTER_HISTORY, is_canonical_pathname};
use draki_runtime::{
    DEFAULT_MAX_REDIRECT_HOPS, GuardDecision, Location, MockIoHub, MockIoJournalEntry, MockIoSeed,
    NavigationResult, RouteGuard, Router,
};
use serde_json::json;

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "draki-runtime-stress-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp runtime stress dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, Clone, Copy)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        assert!(bound > 0, "SplitMix64 bound must be > 0");
        (self.next_u64() as usize) % bound
    }
}

#[derive(Debug, Clone, Copy)]
struct LatencyStats {
    samples: usize,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
    mean_us: f64,
    total_ms: f64,
}

impl LatencyStats {
    fn from_nanos(mut samples_ns: Vec<u64>) -> Self {
        assert!(!samples_ns.is_empty(), "latency samples must not be empty");
        samples_ns.sort_unstable();
        let len = samples_ns.len();
        let sum_ns: u128 = samples_ns.iter().map(|&n| u128::from(n)).sum();
        let pct = |q: f64| -> f64 {
            let rank = ((len as f64) * q).ceil() as usize;
            let idx = rank.saturating_sub(1).min(len - 1);
            (samples_ns[idx] as f64) / 1_000.0
        };
        Self {
            samples: len,
            p50_us: pct(0.50),
            p95_us: pct(0.95),
            p99_us: pct(0.99),
            max_us: (samples_ns[len - 1] as f64) / 1_000.0,
            mean_us: (sum_ns as f64) / (len as f64) / 1_000.0,
            total_ms: (sum_ns as f64) / 1_000_000.0,
        }
    }
}

fn is_heavy_mode() -> bool {
    std::env::var("DRAKI_STRESS_HEAVY")
        .ok()
        .is_none_or(|v| !matches!(v.trim(), "0" | "false" | "FALSE" | "no"))
}

struct StressRouteGuard;

impl RouteGuard for StressRouteGuard {
    fn can_deactivate(&self, from: &Location, to: &Location) -> GuardDecision {
        if from.pathname() == "/modern/v3" && to.pathname() == "/vault/leave-denied" {
            return GuardDecision::Block("unsaved_modern_v3".to_string());
        }
        GuardDecision::Allow
    }

    fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {
        match to.pathname() {
            "/admin/secret" => GuardDecision::Redirect(Location::parse("/login?reason=auth")),
            "/legacy/v1" => GuardDecision::Redirect(Location::parse("/legacy/v2")),
            "/legacy/v2" => GuardDecision::Redirect(Location::parse("/modern/v3?migrated=1")),
            "/vault/locked" => GuardDecision::Block("vault_locked".to_string()),
            "/loop/alpha" => GuardDecision::Redirect(Location::parse("/loop/beta")),
            "/loop/beta" => GuardDecision::Redirect(Location::parse("/loop/alpha")),
            _ => GuardDecision::Allow,
        }
    }
}

fn build_stress_url(step: usize, rng: &mut SplitMix64) -> String {
    let page = rng.next_usize(200);
    let tab = ["overview", "metrics", "logs", "security"][step & 3];
    match step % 14 {
        0 => format!("  /workspace//projects/../team-{page}/?z=9&a={step}&tab={tab}#sec-{page} "),
        1 => format!("/settings/profile%2f..%2fsecurity?page={page}&tab={tab}&flag#top"),
        2 => "/admin/secret?attempt=1".to_string(),
        3 => "/legacy/v1".to_string(),
        4 => "/vault/locked".to_string(),
        5 => "/loop/alpha".to_string(),
        _ => format!("/items/{page}/detail?tab={tab}&step={step}&sort=asc#row-{page}"),
    }
}

fn execute_router_step(router: &mut Router, step: usize, rng: &mut SplitMix64) {
    let raw_url = build_stress_url(step, rng);
    match step % 10 {
        0..=3 => {
            let prev_loc = router.current().clone();
            let prev_cursor = router.cursor();
            let prev_len = router.history().len();
            let loc = Location::parse(&raw_url);
            let res = router.navigate_checked(loc);

            match step % 14 {
                0 => {
                    assert!(router.pathname().starts_with("/workspace/team-"));
                    assert_eq!(router.query("z"), Some("9"));
                }
                1 => {
                    assert_eq!(router.pathname(), "/settings/security");
                    assert_eq!(router.query("flag"), Some(""));
                    assert_eq!(router.hash(), Some("top"));
                }
                2 => {
                    assert_eq!(router.pathname(), "/login");
                    assert_eq!(router.query("reason"), Some("auth"));
                }
                3 => {
                    assert_eq!(router.pathname(), "/modern/v3");
                    assert_eq!(router.query("migrated"), Some("1"));

                    let snap_cursor = router.cursor();
                    let snap_len = router.history().len();
                    let deact = router.navigate_checked(Location::parse("/vault/leave-denied"));
                    assert!(matches!(
                        deact,
                        NavigationResult::Blocked { ref reason, .. } if reason == "unsaved_modern_v3"
                    ));
                    assert_eq!(router.pathname(), "/modern/v3");
                    assert_eq!(router.cursor(), snap_cursor);
                    assert_eq!(router.history().len(), snap_len);
                }
                4 => {
                    assert!(matches!(
                        res,
                        NavigationResult::Blocked { ref reason, .. } if reason == "vault_locked"
                    ));
                    assert_eq!(router.current(), &prev_loc);
                    assert_eq!(router.cursor(), prev_cursor);
                    assert_eq!(router.history().len(), prev_len);
                }
                5 => {
                    assert_eq!(
                        res,
                        NavigationResult::RedirectLoop {
                            target: Location::parse("/loop/beta"),
                            max_hops: DEFAULT_MAX_REDIRECT_HOPS,
                        }
                    );
                    assert_eq!(router.current(), &prev_loc);
                    assert_eq!(router.cursor(), prev_cursor);
                    assert_eq!(router.history().len(), prev_len);
                }
                _ => {
                    assert!(router.pathname().starts_with("/items/"));
                }
            }
        }
        4 | 5 => {
            let clean_url = format!("/replaced/{}?k={step}&b=1#h", step % 64);
            let _ = router.replace_checked(Location::parse(&clean_url));
        }
        6 => {
            let _ = router.back_checked();
        }
        7 => {
            let _ = router.forward_checked();
        }
        8 => {
            // Exercise `jump_to_checked` across arbitrary entries and restore the tail cursor on
            // non-branching steps so organic history growth saturates MAX_ROUTER_HISTORY (512).
            let len = router.history().len();
            let prev_tail = len - 1;
            let target = rng.next_usize(len);
            let _ = router.jump_to_checked(target);
            if step % 400 != 8 {
                let _ = router.jump_to_checked(prev_tail.min(router.history().len() - 1));
            }
        }
        _ => {
            let direct = Location::parse(&format!("/direct/{}?q={step}", step % 128));
            let _ = router.push(direct);
        }
    }

    assert!(
        router.history().len() <= MAX_ROUTER_HISTORY,
        "Router history exceeded MAX_ROUTER_HISTORY ({MAX_ROUTER_HISTORY}): {}",
        router.history().len()
    );
    assert!(
        router.cursor() < router.history().len(),
        "Router cursor {} out of bounds for history len {}",
        router.cursor(),
        router.history().len()
    );
    assert!(
        is_canonical_pathname(router.pathname()),
        "Router current pathname is not canonical: {:?}",
        router.pathname()
    );
    let roundtrip = Location::parse(&router.current().to_url());
    assert_eq!(
        &roundtrip,
        router.current(),
        "Router current Location failed URL roundtrip"
    );
}

#[test]
#[ignore = "stress test — run on CI via -- --ignored"]
fn stress_router_10k_cycles_and_16_thread_concurrent_contention() {
    let heavy = is_heavy_mode();
    let total_cycles = if heavy { 50_000 } else { 10_000 };

    let mut router = Router::new(Location::parse("/"));
    router.add_guard(Arc::new(StressRouteGuard));

    let mut rng = SplitMix64::new(0x2027_B007_1001);
    let mut samples_ns = Vec::with_capacity(total_cycles);
    let mut peak_history_len = 0usize;

    for step in 0..total_cycles {
        let t0 = Instant::now();
        if step >= total_cycles - (MAX_ROUTER_HISTORY + 64) {
            // Final pure-push saturation phase verifies the 512-entry history ring cap directly.
            let _ = router.navigate_checked(Location::parse(&format!(
                "/saturate/{step}?tab=cap#item-{step}"
            )));
        } else {
            execute_router_step(&mut router, step, &mut rng);
        }
        peak_history_len = peak_history_len.max(router.history().len());
        let _ = black_box(router.starts_with("/items"));
        samples_ns.push(t0.elapsed().as_nanos() as u64);
    }

    let stats = LatencyStats::from_nanos(samples_ns);
    println!(
        "[STRESS][runtime-router] single_router_cycles={} total={:.2}ms | us: p50={:.2} p95={:.2} p99={:.2} max={:.2} mean={:.2} | peak_history_len={} final_history_len={}",
        stats.samples,
        stats.total_ms,
        stats.p50_us,
        stats.p95_us,
        stats.p99_us,
        stats.max_us,
        stats.mean_us,
        peak_history_len,
        router.history().len()
    );
    assert_eq!(
        peak_history_len, MAX_ROUTER_HISTORY,
        "10k+ push cycles must saturate and stay capped at MAX_ROUTER_HISTORY={MAX_ROUTER_HISTORY}"
    );
    assert_eq!(
        router.history().len(),
        MAX_ROUTER_HISTORY,
        "final saturation burst must cap Router history at MAX_ROUTER_HISTORY={MAX_ROUTER_HISTORY}"
    );
    assert!(
        stats.p99_us < 1_000.0,
        "Router per-cycle p99 latency must stay < 1ms, got {:.2}us",
        stats.p99_us
    );

    // 16 concurrent threads hammering a shared Mutex<Router> AND verifying deterministic local replay.
    let threads = 16usize;
    let ops_per_thread = if heavy { 3_000 } else { 1_000 };
    let shared_router = Arc::new(Mutex::new({
        let mut r = Router::new(Location::parse("/"));
        r.add_guard(Arc::new(StressRouteGuard));
        r
    }));
    let barrier = Arc::new(Barrier::new(threads));

    let mut handles = Vec::with_capacity(threads);
    for tid in 0..threads {
        let shared = Arc::clone(&shared_router);
        let sync = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> (Vec<String>, usize, String) {
            let mut local_router = Router::new(Location::parse("/"));
            local_router.add_guard(Arc::new(StressRouteGuard));
            let mut deterministic_rng = SplitMix64::new(0xDEAD_BEEF_CAFE_0000);
            let mut shared_rng = SplitMix64::new(0x9000_0000_0000_0000 ^ (tid as u64));

            sync.wait();

            for step in 0..ops_per_thread {
                execute_router_step(&mut local_router, step, &mut deterministic_rng);

                let raw = build_stress_url(step.wrapping_add(tid * 17), &mut shared_rng);
                let parsed = Location::parse(&raw);
                {
                    let mut guard = shared.lock().expect("shared Router mutex poisoned");
                    match (tid + step) % 5 {
                        0 | 1 => {
                            let _ = guard.navigate_checked(parsed);
                        }
                        2 => {
                            let _ = guard.replace_checked(parsed);
                        }
                        3 => {
                            let _ = guard.back_checked();
                        }
                        _ => {
                            let _ = guard.forward_checked();
                        }
                    }
                    assert!(guard.history().len() <= MAX_ROUTER_HISTORY);
                    assert!(guard.cursor() < guard.history().len());
                }
            }

            let history_urls = local_router
                .history()
                .iter()
                .map(Location::to_url)
                .collect();
            (
                history_urls,
                local_router.cursor(),
                local_router.current().to_url(),
            )
        }));
    }

    let mut reference_replay: Option<(Vec<String>, usize, String)> = None;
    for handle in handles {
        let local_outcome = handle.join().expect("Router stress worker panicked");
        if let Some(ref expected) = reference_replay {
            assert_eq!(
                &local_outcome, expected,
                "deterministic Router replay diverged across concurrent threads"
            );
        } else {
            reference_replay = Some(local_outcome);
        }
    }

    assert!(
        !shared_router.is_poisoned(),
        "shared Router mutex must not be poisoned"
    );
    {
        let final_guard = shared_router.lock().expect("shared Router mutex poisoned");
        assert!(final_guard.history().len() <= MAX_ROUTER_HISTORY);
        assert!(is_canonical_pathname(final_guard.pathname()));
    }
}

#[test]
#[ignore = "stress test — run on CI via -- --ignored"]
fn stress_mock_io_hub_16_threads_journal_ordering_and_scoped_isolation() {
    let heavy = is_heavy_mode();
    let threads = 16usize;
    let rounds_per_thread: usize = if heavy { 800 } else { 250 };

    let dir = TempDirGuard::new("mock-io-journal");
    let journal_path = dir.path().join("journal.jsonl");
    let notif_path = dir.path().join("notifications.tsv");
    let shots_dir = dir.path().join("screenshots");

    let mut seed = MockIoSeed::default();
    seed.screenshot.width = 4;
    seed.screenshot.height = 4;
    seed.updater.manifest_json = Some(r#"{"version":"0.3.1"}"#.to_string());

    let hub = Arc::new(
        MockIoHub::from_seed(seed)
            .with_journal_path(&journal_path)
            .with_notification_log_path(&notif_path)
            .with_output_dir(&shots_dir),
    );

    let barrier = Arc::new(Barrier::new(threads));
    let expected_journal_ops = Arc::new(AtomicUsize::new(0));
    let lock_wins = Arc::new(AtomicUsize::new(0));

    let started = Instant::now();
    let mut handles = Vec::with_capacity(threads);
    for tid in 0..threads {
        let shared_hub = Arc::clone(&hub);
        let sync = Arc::clone(&barrier);
        let op_counter = Arc::clone(&expected_journal_ops);
        let wins_counter = Arc::clone(&lock_wins);

        handles.push(thread::spawn(move || {
            let scoped_private = Arc::new(MockIoHub::from_seed(MockIoSeed {
                clipboard: ClipboardMockState {
                    text: format!("isolated-tls-{tid}"),
                },
                ..MockIoSeed::default()
            }));

            sync.wait();

            let mut local_ops = 0usize;
            for round in 0..rounds_per_thread {
                // Verify thread-local MockIoScopeGuard isolation under heavy 16-thread contention.
                if round % 25 == 0 {
                    let _tls_guard = install_scoped(Arc::clone(&scoped_private));
                    let active = global_hub().expect("thread-local scoped hub active");
                    assert_eq!(active.clipboard_snapshot().text, format!("isolated-tls-{tid}"));
                }

                let clip_payload = format!("clip-t{tid}-r{round}");
                shared_hub.clipboard_write(&clip_payload);
                let read_clip = shared_hub.clipboard_read();
                assert!(
                    read_clip.starts_with("clip-t"),
                    "unexpected clipboard payload: {read_clip}"
                );
                local_ops += 2;

                let secret_key = format!("token_{}", round % 16);
                let secret_val = format!("top-secret-val-{tid}-{round}");
                shared_hub.secret_set("draki.stress", &secret_key, &secret_val);
                let got_secret = shared_hub
                    .secret_get("draki.stress", &secret_key)
                    .expect("secret written and never deleted must exist");
                assert!(got_secret.starts_with("top-secret-val-"));
                local_ops += 2;

                match round % 6 {
                    0 => {
                        shared_hub
                            .dialog_push_pick_file(Some(format!("/virtual/{tid}/{round}.rs")));
                        let picked = shared_hub
                            .dialog_pick_file()
                            .expect("queued non-None dialog response");
                        assert!(
                            picked.starts_with("/virtual/"),
                            "expected queued virtual path, got fallback {picked}"
                        );
                        local_ops += 1;
                    }
                    1 => {
                        if tid == 0 && round == 1 {
                            shared_hub
                                .notification_set_fail_next(Some("simulated_notif_drop".into()));
                        }
                        let _ = shared_hub.notification_send(MockNotificationEntry {
                            title: format!("Build #{round}"),
                            body: Some(format!("Worker {tid}")),
                            ..MockNotificationEntry::default()
                        });
                        local_ops += 1;
                    }
                    2 => {
                        let shot = shared_hub.screenshot_capture("main");
                        assert_eq!(shot.rgba.len(), 4 * 4 * 4);
                        local_ops += 1;
                    }
                    3 => {
                        // Contend on a shared single-instance lock across all 16 threads.
                        let acquired = shared_hub.single_instance_acquire("dev.draki.stress.lock");
                        local_ops += 1;
                        if acquired {
                            wins_counter.fetch_add(1, Ordering::Relaxed);
                            let released =
                                shared_hub.single_instance_release("dev.draki.stress.lock");
                            assert!(
                                released,
                                "thread {tid} acquired single_instance lock so release must return true"
                            );
                            local_ops += 1;
                        }
                    }
                    4 => {
                        shared_hub.window_save_state(&format!(r#"{{"w":{tid},"r":{round}}}"#));
                        let loaded_state = shared_hub
                            .window_load_state()
                            .expect("saved window state must be readable");
                        assert!(loaded_state.starts_with(r#"{"w":"#));
                        local_ops += 2;
                    }
                    _ => {
                        shared_hub.opener_open_url(&format!("https://draki.dev/docs/{round}"));
                        shared_hub.a11y_announce("Updated", "polite");
                        local_ops += 2;
                    }
                }
            }

            op_counter.fetch_add(local_ops, Ordering::Relaxed);
        }));
    }

    for handle in handles {
        handle.join().expect("MockIoHub stress worker panicked");
    }
    let wall_ms = started.elapsed().as_secs_f64() * 1_000.0;

    let total_ops = expected_journal_ops.load(Ordering::Relaxed);
    let in_memory_journal = hub.journal();
    assert_eq!(
        in_memory_journal.len(),
        total_ops,
        "in-memory journal entry count mismatch"
    );

    // 1. In-memory journal must have strictly consecutive 1-based monotonic seq `1..=total_ops`
    // and never leak secret plaintext values.
    for (idx, entry) in in_memory_journal.iter().enumerate() {
        let expected_seq = (idx + 1) as u64;
        assert_eq!(
            entry.seq, expected_seq,
            "in-memory MockIoHub journal out-of-order or gap at index {idx}"
        );
        if entry.plugin == "secret_store" {
            let serialized = serde_json::to_string(entry).expect("serialize journal entry");
            assert!(
                !serialized.contains("top-secret-val-"),
                "secret_store journal entry leaked secret value: {serialized}"
            );
        }
    }

    // 2. Check final clipboard state vs last journaled clipboard write (diagnostic probe for lock split).
    let last_journaled_clip = in_memory_journal
        .iter()
        .rev()
        .find(|e| e.plugin == "clipboard" && e.op == "write")
        .and_then(|e| e.request.get("text"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let final_clip_state = hub.clipboard_snapshot().text;
    let state_vs_journal_mismatch =
        last_journaled_clip.as_deref() != Some(final_clip_state.as_str());

    // 3. Verify on-disk JSONL journal integrity (zero torn lines, zero lost records) and measure
    // any out-of-order disk sequence inversions caused by releasing `self.journal` before `journal_file_lock`.
    let raw_jsonl =
        fs::read_to_string(&journal_path).expect("read on-disk MockIoHub JSONL journal");
    let lines: Vec<&str> = raw_jsonl.lines().collect();
    assert_eq!(
        lines.len(),
        total_ops,
        "on-disk JSONL journal lost or duplicated lines under 16-thread contention"
    );

    let mut disk_seqs = Vec::with_capacity(lines.len());
    let mut unique_seqs = BTreeSet::new();
    let mut disk_out_of_order_inversions = 0usize;
    let mut prev_disk_seq = 0u64;
    for (line_idx, line) in lines.iter().enumerate() {
        let parsed: MockIoJournalEntry = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("corrupted JSONL line {line_idx}: {e}"));
        if parsed.seq < prev_disk_seq {
            disk_out_of_order_inversions += 1;
        }
        prev_disk_seq = parsed.seq;
        assert!(
            unique_seqs.insert(parsed.seq),
            "duplicate seq {} on disk",
            parsed.seq
        );
        disk_seqs.push(parsed.seq);
    }
    assert_eq!(unique_seqs.first().copied(), Some(1));
    assert_eq!(unique_seqs.last().copied(), Some(total_ops as u64));
    assert_eq!(unique_seqs.len(), total_ops);
    assert!(lock_wins.load(Ordering::Relaxed) > 0);
    assert!(
        hub.single_instance_snapshot().active_ids.is_empty(),
        "all single_instance locks must be cleanly released"
    );
    assert!(
        hub.dialog_snapshot().pick_file.is_empty(),
        "equal dialog pushes and pops must drain pick_file queue completely"
    );
    assert_eq!(
        hub.secret_snapshot().entries.len(),
        16,
        "all 16 secret_store keys (token_0..token_15) must be populated"
    );

    let sent_notifs = hub.notification_snapshot().sent;
    let raw_tsv = fs::read_to_string(&notif_path).expect("read on-disk notifications.tsv");
    let tsv_lines: Vec<&str> = raw_tsv.lines().collect();
    assert_eq!(
        tsv_lines.len(),
        sent_notifs.len(),
        "notifications.tsv line count must match successful in-memory notifications"
    );
    for line in &tsv_lines {
        let (title, body) = line.split_once('\t').expect("valid TSV notification row");
        assert!(title.starts_with("Build #") && body.starts_with("Worker "));
    }

    let expected_shots = threads * ((rounds_per_thread + 3) / 6);
    let shot_snap = hub.screenshot_snapshot();
    assert_eq!(shot_snap.captures.len(), expected_shots);
    let shots_prefix = shots_dir.to_string_lossy();
    assert!(
        shot_snap
            .captures
            .iter()
            .all(|p| p.starts_with(shots_prefix.as_ref()))
    );

    // Exercise explicit dialog cancellation (`None`) and unowned single-instance release (`false`).
    hub.dialog_push_pick_file(None);
    assert_eq!(hub.dialog_pick_file(), None);
    assert!(!hub.single_instance_release("dev.draki.stress.unowned"));

    let ops_per_sec = (total_ops as f64) / (wall_ms / 1_000.0).max(1e-9);
    println!(
        "[STRESS][runtime-mock-io] threads={threads} journaled_ops={total_ops} wall={wall_ms:.2}ms ({ops_per_sec:.0} ops/s) | in_mem_monotonic=true | disk_lines={} disk_seq_inversions={} clipboard_state_journal_mismatch={}",
        disk_seqs.len(),
        disk_out_of_order_inversions,
        state_vs_journal_mismatch,
    );
}

#[test]
#[ignore = "stress test — run on CI via -- --ignored"]
fn stress_mock_io_hub_16_threads_bounded_memory_with_periodic_journal_compaction() {
    let heavy = is_heavy_mode();
    let threads = 16usize;
    let ops_per_thread = if heavy { 6_000 } else { 2_000 };
    let max_expected_retained = threads * 256;

    let hub = Arc::new(MockIoHub::new());
    let barrier = Arc::new(Barrier::new(threads));
    let mut handles = Vec::with_capacity(threads);

    let started = Instant::now();
    for tid in 0..threads {
        let shared = Arc::clone(&hub);
        let sync = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> u64 {
            sync.wait();
            let mut max_seen_seq = 0u64;
            for i in 0..ops_per_thread {
                let seq = shared.record_journal(
                    "stress",
                    "ping",
                    json!({ "tid": tid, "i": i }),
                    json!({ "ok": true }),
                );
                assert!(
                    seq > max_seen_seq,
                    "per-thread journal sequence regressed: {seq} <= {max_seen_seq}"
                );
                max_seen_seq = seq;

                if i % 256 == 255 {
                    shared.clear_journal();
                }
            }
            max_seen_seq
        }));
    }

    let mut global_max_seq = 0u64;
    for handle in handles {
        let thread_max = handle.join().expect("compaction worker panicked");
        global_max_seq = global_max_seq.max(thread_max);
    }
    let wall_ms = started.elapsed().as_secs_f64() * 1_000.0;

    let total_expected = (threads * ops_per_thread) as u64;
    assert_eq!(
        global_max_seq, total_expected,
        "monotonic journal sequence counter lost increments across clear_journal() compactions"
    );
    let retained = hub.journal().len();
    assert!(
        retained <= max_expected_retained,
        "periodic clear_journal() failed to bound memory: retained {retained} > {max_expected_retained}"
    );
    let throughput = (total_expected as f64) / (wall_ms / 1_000.0).max(1e-9);
    println!(
        "[STRESS][runtime-mock-io-bounded] threads={threads} total_ops={total_expected} wall={wall_ms:.2}ms ({throughput:.0} ops/s) | final_retained_entries={retained}"
    );
}
