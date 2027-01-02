//! Zero-dependency microbenchmarks for `draki-ops`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Instant;

use draki_ops::{filter, filter_ref, num_fmt, str_contains_ci, str_len};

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

#[derive(Clone)]
struct BenchItem {
    id: usize,
    _label: String,
}

fn main() {
    let ascii_haystack = "Draki Runtime Architecture Specification Document";
    let ascii_hit_needle = "SPECIFICATION";
    let ascii_miss_needle = "NONEXISTENT";
    let ascii_1k = "a".repeat(1024);

    let items: Vec<BenchItem> = (0..1000)
        .map(|id| BenchItem {
            id,
            _label: format!("row-item-{id:04}-payload"),
        })
        .collect();

    run_bench("str_contains_ci_ascii_hit", 50_000, 21, &mut || {
        str_contains_ci(black_box(ascii_haystack), black_box(ascii_hit_needle))
    });

    run_bench("str_contains_ci_ascii_miss", 50_000, 21, &mut || {
        str_contains_ci(black_box(ascii_haystack), black_box(ascii_miss_needle))
    });

    run_bench("str_contains_ci_unicode_hit", 25_000, 21, &mut || {
        str_contains_ci(black_box("Straße"), black_box("STRASSE"))
    });

    run_bench("str_len_ascii_1k", 10_000, 21, &mut || {
        str_len(black_box(ascii_1k.as_str()))
    });

    run_bench("num_fmt_int", 10_000, 21, &mut || {
        num_fmt(black_box(42.0_f32), black_box("px"))
    });

    run_bench("num_fmt_frac", 10_000, 21, &mut || {
        num_fmt(black_box(99.65_f32), black_box("%"))
    });

    run_bench("filter_ref_1k", 2_000, 21, &mut || {
        filter_ref(black_box(items.as_slice()), |item| {
            item.id.is_multiple_of(2)
        })
    });

    run_bench("filter_clone_1k", 500, 21, &mut || {
        filter(black_box(items.as_slice()), |item| {
            item.id.is_multiple_of(2)
        })
    });

    print_report();
}
