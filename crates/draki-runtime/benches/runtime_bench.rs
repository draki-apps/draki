//! Zero-dependency microbenchmarks for `draki-runtime`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Instant;

use draki_runtime::router::normalize_pathname;
use draki_runtime::{
    KeyCode, Location, Router, Shortcut, TargetPlatform, extract_plugin_correlation_id,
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
    run_bench("normalize_pathname_canonical", 10_000, 21, &mut || {
        normalize_pathname(black_box("/settings/profile/security"))
    });

    run_bench("normalize_pathname_dirty", 5_000, 21, &mut || {
        normalize_pathname(black_box("/a/b/../c//d/%2e%2e/e/"))
    });

    let loc = Location::parse("/settings/profile/security");
    run_bench("location_starts_with_canonical", 10_000, 21, &mut || {
        loc.starts_with(black_box("/settings/profile"))
    });

    run_bench("location_parse_query_hash", 5_000, 21, &mut || {
        Location::parse(black_box(
            "/search/results?q=draki+rust&tab=docs&page=2#section-3",
        ))
    });

    let mut router = Router::new(Location::parse("/home"));
    let loc_a = Location::parse("/settings/profile");
    let loc_b = Location::parse("/dashboard/metrics");
    let mut toggle = false;
    run_bench("router_push_canonical", 2_000, 21, &mut || {
        toggle = !toggle;
        let next = if toggle { loc_a.clone() } else { loc_b.clone() };
        router.push(black_box(next))
    });

    const TOKENS: [&str; 3] = ["BracketRight", "k", "Enter"];
    let mut tok_idx = 0usize;
    run_bench("keycode_parse_token_ascii", 10_000, 21, &mut || {
        let token = TOKENS[tok_idx];
        tok_idx = (tok_idx + 1) % TOKENS.len();
        KeyCode::parse_token(black_box(token))
    });

    run_bench("shortcut_parse_platform", 5_000, 21, &mut || {
        Shortcut::parse_for_platform(
            black_box("CmdOrCtrl+Shift+K"),
            black_box(TargetPlatform::Macos),
        )
    });

    let shortcut = Shortcut::parse_for_platform("CmdOrCtrl+Shift+K", TargetPlatform::Macos)
        .expect("valid shortcut");
    let mut display_buf = String::with_capacity(64);
    run_bench("shortcut_display", 10_000, 21, &mut || {
        display_buf.clear();
        let _ = write!(display_buf, "{}", black_box(&shortcut));
        display_buf.len()
    });

    let payload = r#"{"method":"clipboard.read","correlationId":"req-42-abc-999","payload":{"text":"hello"}}"#;
    run_bench("extract_plugin_correlation_id", 10_000, 21, &mut || {
        extract_plugin_correlation_id(black_box(payload))
    });

    print_report();
}
