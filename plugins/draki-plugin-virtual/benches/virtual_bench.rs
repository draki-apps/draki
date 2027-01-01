//! Zero-dependency microbenchmarks for `draki-plugin-virtual`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Instant;

use draki_plugin_virtual::{
    SizeEstimator, VirtualWindowConfig, Virtualizer, VirtualizerOptions, compute_virtual_window,
    should_update_virtual_window,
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
    let fixed_opts_100k = VirtualizerOptions::new(100_000, SizeEstimator::fixed(44.0))
        .with_viewport_size(720.0)
        .with_overscan(4);
    let mut fixed_100k = Virtualizer::new(fixed_opts_100k).expect("valid options");
    fixed_100k
        .set_scroll_offset(220_000.0)
        .expect("valid offset");
    run_bench("virtualizer_range_fixed_100k", 20_000, 21, &mut || {
        fixed_100k.range()
    });

    let var_opts_10k = VirtualizerOptions::new(10_000, SizeEstimator::fixed(44.0))
        .with_viewport_size(720.0)
        .with_overscan(4);
    let mut var_10k = Virtualizer::new(var_opts_10k).expect("valid options");
    for idx in 0..50 {
        let _ = var_10k.measure_element(idx, 36.0 + ((idx % 7) as f32) * 6.0);
    }
    var_10k.set_scroll_offset(120_000.0).expect("valid offset");
    let _ = var_10k.range();
    run_bench("virtualizer_range_variable_10k", 20_000, 21, &mut || {
        var_10k.range()
    });

    run_bench("virtualizer_get_items_fixed_100k", 2_000, 21, &mut || {
        fixed_100k.get_virtual_items()
    });

    let mut measure_10k = Virtualizer::new(
        VirtualizerOptions::new(10_000, SizeEstimator::fixed(44.0))
            .with_viewport_size(720.0)
            .with_overscan(4),
    )
    .expect("valid options");
    measure_10k
        .set_scroll_offset(2_000.0)
        .expect("valid offset");
    let _ = measure_10k.range();
    let mut toggle_10k = false;
    run_bench(
        "virtualizer_measure_element_0_at_10k",
        200,
        21,
        &mut || {
            toggle_10k = !toggle_10k;
            let size = if toggle_10k { 48.0 } else { 56.0 };
            measure_10k.measure_element(0, black_box(size))
        },
    );

    let mut measure_100k = Virtualizer::new(
        VirtualizerOptions::new(100_000, SizeEstimator::fixed(44.0))
            .with_viewport_size(720.0)
            .with_overscan(4),
    )
    .expect("valid options");
    measure_100k
        .set_scroll_offset(2_000.0)
        .expect("valid offset");
    let _ = measure_100k.range();
    let mut toggle_100k = false;
    run_bench(
        "virtualizer_measure_element_0_at_100k",
        30,
        21,
        &mut || {
            toggle_100k = !toggle_100k;
            let size = if toggle_100k { 48.0 } else { 56.0 };
            measure_100k.measure_element(0, black_box(size))
        },
    );

    let mut measured_sizes = BTreeMap::new();
    for idx in 0..50 {
        measured_sizes.insert(idx, 36.0 + ((idx % 7) as f32) * 6.0);
    }
    let window_cfg = VirtualWindowConfig::new(10_000, 44.0)
        .with_viewport_size(720.0)
        .with_scroll_offset(120_000.0)
        .with_overscan(4)
        .with_measured_sizes(measured_sizes);

    run_bench("compute_virtual_window_variable_10k", 200, 21, &mut || {
        compute_virtual_window(black_box(&window_cfg))
    });

    run_bench(
        "should_update_virtual_window_variable_10k",
        200,
        21,
        &mut || {
            should_update_virtual_window(
                black_box(&window_cfg),
                black_box(120_000.0),
                black_box(720.0),
                black_box(120_004.0),
                black_box(720.0),
            )
        },
    );

    print_report();
}
