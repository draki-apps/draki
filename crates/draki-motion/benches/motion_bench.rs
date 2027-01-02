//! Zero-dependency microbenchmarks for `draki-motion`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Instant;

use draki_motion::layout::MAX_SHARED_LAYOUT_ENTRIES;
use draki_motion::{
    LINEAR_CURVE, LayoutRect, LayoutTracker, MotionConfig, MotionController, MotionPose,
    SharedLayoutRegistry, SpringParams, TransitionDriver,
};

struct CountingAlloc;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
    static RESULTS: RefCell<Vec<BenchResult>> = const { RefCell::new(Vec::new()) };
}

fn record_alloc(bytes: usize) {
    // `try_with` so allocations during thread-local teardown never panic.
    let _ = ALLOCS.try_with(|n| n.set(n.get().saturating_add(1)));
    let _ = BYTES.try_with(|b| b.set(b.get().saturating_add(bytes)));
}

// SAFETY: every method forwards verbatim to `System`, which upholds the
// `GlobalAlloc` contract; the extra bookkeeping touches only `const`-initialized
// thread-local `Cell`s and never allocates.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        // SAFETY: forwarded with the caller's layout contract unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        // SAFETY: forwarded with the caller's layout contract unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // Count net growth bytes on realloc while tracking the allocator call.
        record_alloc(new_size.saturating_sub(layout.size()));
        // SAFETY: `ptr`/`layout` came from this allocator, i.e. from `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr`/`layout` came from this allocator, i.e. from `System`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[derive(Clone, Debug)]
struct BenchCli {
    filter: Option<String>,
    json: bool,
}

static CLI: OnceLock<BenchCli> = OnceLock::new();

fn cli() -> &'static BenchCli {
    CLI.get_or_init(|| {
        let mut filter = None;
        let mut json = false;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            if arg == "--bench" {
                continue;
            } else if arg == "--json" {
                json = true;
            } else if arg == "--filter" {
                filter = args.next();
            } else if let Some(val) = arg.strip_prefix("--filter=") {
                filter = Some(val.to_string());
            }
        }
        BenchCli { filter, json }
    })
}

struct BenchResult {
    name: &'static str,
    iters: usize,
    samples: usize,
    median_ns: f64,
    p95_ns: f64,
    allocs_per_op: f64,
    bytes_per_op: f64,
}

fn alloc_snapshot() -> (usize, usize) {
    (ALLOCS.with(Cell::get), BYTES.with(Cell::get))
}

fn run_bench<R>(name: &'static str, iters: usize, samples: usize, f: &mut impl FnMut() -> R) {
    if let Some(substr) = cli().filter.as_deref()
        && !name.contains(substr)
    {
        return;
    }
    let iters = iters.max(1);
    let samples = samples.max(1);

    let warmup = (iters / 4).max(16);
    for _ in 0..warmup {
        black_box(f());
    }

    let mut per_op_ns = Vec::with_capacity(samples);
    for _ in 0..samples {
        let start = Instant::now();
        for _ in 0..iters {
            black_box(f());
        }
        let elapsed_ns = start.elapsed().as_nanos() as f64;
        per_op_ns.push(elapsed_ns / iters as f64);
    }
    per_op_ns.sort_by(f64::total_cmp);

    let mid = samples / 2;
    let median_ns = if samples % 2 == 1 {
        per_op_ns[mid]
    } else {
        (per_op_ns[mid - 1] + per_op_ns[mid]) * 0.5
    };
    let p95_idx = ((samples as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(samples - 1);
    let p95_ns = per_op_ns[p95_idx];

    let (a0, b0) = alloc_snapshot();
    for _ in 0..iters {
        black_box(f());
    }
    let (a1, b1) = alloc_snapshot();

    let allocs_per_op = (a1 - a0) as f64 / iters as f64;
    let bytes_per_op = (b1 - b0) as f64 / iters as f64;

    RESULTS.with(|r| {
        r.borrow_mut().push(BenchResult {
            name,
            iters,
            samples,
            median_ns,
            p95_ns,
            allocs_per_op,
            bytes_per_op,
        });
    });
}

fn print_report() {
    RESULTS.with(|r| {
        let results = r.borrow();
        if cli().json {
            println!("[");
            for (idx, row) in results.iter().enumerate() {
                let comma = if idx + 1 < results.len() { "," } else { "" };
                println!(
                    "  {{\"name\":\"{}\",\"iters\":{},\"samples\":{},\"median_ns\":{:.2},\"p95_ns\":{:.2},\"allocs_per_op\":{:.3},\"bytes_per_op\":{:.1}}}{comma}",
                    row.name,
                    row.iters,
                    row.samples,
                    row.median_ns,
                    row.p95_ns,
                    row.allocs_per_op,
                    row.bytes_per_op
                );
            }
            println!("]");
        } else {
            println!(
                "{:<42} {:>8} {:>7} {:>13} {:>13} {:>11} {:>11}",
                "benchmark", "iters", "samples", "median ns/op", "p95 ns/op", "allocs/op", "bytes/op"
            );
            println!("{}", "-".repeat(111));
            for row in results.iter() {
                println!(
                    "{:<42} {:>8} {:>7} {:>13.2} {:>13.2} {:>11.3} {:>11.1}",
                    row.name,
                    row.iters,
                    row.samples,
                    row.median_ns,
                    row.p95_ns,
                    row.allocs_per_op,
                    row.bytes_per_op
                );
            }
        }
    });
}

fn main() {
    let spring_cfg = MotionConfig {
        initial: MotionPose::transform(0.0, 0.0, 0.95),
        animate: MotionPose::transform(120.0, 40.0, 1.0),
        driver: TransitionDriver::Spring(SpringParams::SNAPPY),
        ..MotionConfig::default()
    };
    let spring_base = MotionController::new(spring_cfg, true);
    run_bench("motion_tick_spring", 10_000, 21, &mut || {
        let mut ctrl = spring_base.clone();
        ctrl.tick(black_box(spring_cfg), black_box(1.0 / 120.0))
    });

    let mut settled_ctrl = MotionController::new(spring_cfg, true);
    while settled_ctrl.tick(spring_cfg, 1.0 / 120.0) {}
    run_bench("motion_tick_settled_idle_120hz", 10_000, 21, &mut || {
        settled_ctrl.tick(black_box(spring_cfg), black_box(1.0 / 120.0))
    });

    let tween_cfg = MotionConfig {
        initial: MotionPose::transform(0.0, 0.0, 0.95),
        animate: MotionPose::transform(120.0, 40.0, 1.0),
        driver: TransitionDriver::Tween {
            duration: 0.35,
            curve: &LINEAR_CURVE,
        },
        ..MotionConfig::default()
    };
    let tween_base = MotionController::new(tween_cfg, true);
    run_bench("motion_tick_tween", 10_000, 21, &mut || {
        let mut ctrl = tween_base.clone();
        ctrl.tick(black_box(tween_cfg), black_box(1.0 / 60.0))
    });

    let scrub_from = MotionPose::transform(0.0, 0.0, 0.9);
    let scrub_to = MotionPose::transform(240.0, 80.0, 1.0);
    run_bench("spring_evaluate_pose_at_scrub_2s", 5_000, 21, &mut || {
        SpringParams::SNAPPY.evaluate_pose_at(
            black_box(scrub_from),
            black_box(scrub_to),
            black_box(2.0),
        )
    });

    SharedLayoutRegistry::clear();
    let mut tracker = LayoutTracker::new();
    let steady_rect = LayoutRect::new(24.0, 48.0, 320.0, 180.0);
    tracker.observe(steady_rect, Some("bench-steady-card"));
    run_bench("layout_observe_steady_shared_id", 10_000, 21, &mut || {
        tracker.observe(black_box(steady_rect), black_box(Some("bench-steady-card")))
    });

    SharedLayoutRegistry::clear();
    let keys: Vec<String> = (0..(MAX_SHARED_LAYOUT_ENTRIES * 2))
        .map(|i| format!("shared-card-{i:04}"))
        .collect();
    for key in &keys[..MAX_SHARED_LAYOUT_ENTRIES] {
        SharedLayoutRegistry::record(key, steady_rect);
    }
    let mut key_idx = MAX_SHARED_LAYOUT_ENTRIES;
    run_bench("shared_layout_record_at_capacity", 500, 21, &mut || {
        let key = &keys[key_idx];
        key_idx = (key_idx + 1) % keys.len();
        SharedLayoutRegistry::record(black_box(key.as_str()), black_box(steady_rect))
    });

    SharedLayoutRegistry::clear();
    print_report();
}
