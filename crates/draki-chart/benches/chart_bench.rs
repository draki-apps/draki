//! Zero-dependency microbenchmarks for `draki-chart`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Instant;

use draki_chart::{
    ChartKind, ChartSeries, ChartSpec, ChartState, Point, Size, default_dark_palette,
    default_light_palette, render_chart_scene, scene_to_svg,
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

fn settled_state(spec: &ChartSpec) -> ChartState {
    let mut state = ChartState::default();
    state.sync_spec(spec);
    state.tick(true, 1.0);
    state
}

fn make_cartesian_spec(kind: ChartKind, points: usize) -> ChartSpec {
    let light = default_light_palette();
    let dark = default_dark_palette();
    let labels = (0..points).map(|i| format!("T{i:03}")).collect();
    let s1: Vec<f32> = (0..points)
        .map(|i| 50.0 + ((i as f32) * 0.13).sin() * 30.0 + (i % 7) as f32)
        .collect();
    let s2: Vec<f32> = (0..points)
        .map(|i| 40.0 + ((i as f32) * 0.09).cos() * 25.0)
        .collect();
    ChartSpec {
        kind,
        labels,
        series: vec![
            ChartSeries {
                label: "Requests".to_string(),
                values: s1,
                color: light[0],
                dark_color: dark[0],
                ..ChartSeries::default()
            },
            ChartSeries {
                label: "Errors".to_string(),
                values: s2,
                color: light[1],
                dark_color: dark[1],
                ..ChartSeries::default()
            },
        ],
        show_legend: true,
        ..ChartSpec::default()
    }
}

fn make_scatter_spec(points_per_series: usize) -> ChartSpec {
    let light = default_light_palette();
    let dark = default_dark_palette();
    let make_series = |label: &str, idx: usize, phase: f32| -> ChartSeries {
        let mut x_values = Vec::with_capacity(points_per_series);
        let mut values = Vec::with_capacity(points_per_series);
        let mut size_values = Vec::with_capacity(points_per_series);
        for i in 0..points_per_series {
            let t = i as f32;
            x_values.push((t * 0.37 + phase).sin() * 100.0 + t * 0.2);
            values.push((t * 0.23 + phase).cos() * 80.0 + 100.0);
            size_values.push(10.0 + (i % 15) as f32);
        }
        ChartSeries {
            label: label.to_string(),
            values,
            x_values,
            size_values,
            color: light[idx],
            dark_color: dark[idx],
            ..ChartSeries::default()
        }
    };
    ChartSpec {
        kind: ChartKind::Scatter,
        series: vec![
            make_series("Cluster A", 0, 0.0),
            make_series("Cluster B", 1, 1.2),
        ],
        show_legend: true,
        show_tooltip: true,
        ..ChartSpec::default()
    }
}

fn make_donut_spec(slices: usize) -> ChartSpec {
    let labels = (0..slices).map(|i| format!("Slice {}", i + 1)).collect();
    let values = (0..slices).map(|i| 15.0 + (i as f32) * 7.5).collect();
    ChartSpec {
        kind: ChartKind::Donut,
        labels,
        series: vec![ChartSeries {
            label: "Share".to_string(),
            values,
            ..ChartSeries::default()
        }],
        show_legend: true,
        show_tooltip: true,
        ..ChartSpec::default()
    }
}

fn main() {
    let viewport = Size::new(800.0, 420.0);

    let line_spec = make_cartesian_spec(ChartKind::Line, 500);
    let line_state = settled_state(&line_spec);
    run_bench("render_cartesian_line_settled_500", 200, 21, &mut || {
        render_chart_scene(
            black_box(&line_spec),
            black_box(&line_state),
            black_box(viewport),
            black_box(false),
        )
    });

    let bar_spec = make_cartesian_spec(ChartKind::Bar, 200);
    let bar_state = settled_state(&bar_spec);
    run_bench("render_cartesian_bar_settled_200", 200, 21, &mut || {
        render_chart_scene(
            black_box(&bar_spec),
            black_box(&bar_state),
            black_box(viewport),
            black_box(false),
        )
    });

    let scatter_spec = make_scatter_spec(500);
    let mut scatter_state = settled_state(&scatter_spec);
    scatter_state.on_pointer_move(Some(Point::new(400.0, 210.0)), viewport, &scatter_spec);
    run_bench("render_scatter_1000_hover", 100, 21, &mut || {
        render_chart_scene(
            black_box(&scatter_spec),
            black_box(&scatter_state),
            black_box(viewport),
            black_box(false),
        )
    });

    let donut_viewport = Size::new(640.0, 360.0);
    let donut_spec = make_donut_spec(8);
    let mut donut_state = settled_state(&donut_spec);
    donut_state.on_pointer_move(
        Some(Point::new(320.0, 140.0)),
        donut_viewport,
        &donut_spec,
    );
    run_bench("render_donut_8_hover", 500, 21, &mut || {
        render_chart_scene(
            black_box(&donut_spec),
            black_box(&donut_state),
            black_box(donut_viewport),
            black_box(false),
        )
    });

    let line_scene = render_chart_scene(&line_spec, &line_state, viewport, false);
    run_bench("scene_to_svg_line_500", 200, 21, &mut || {
        scene_to_svg(black_box(&line_scene))
    });

    let mut devtools_state = settled_state(&line_spec);
    devtools_state.report_devtools_if_changed("bench-chart-1", &line_spec, false);
    run_bench("report_devtools_unchanged", 1_000, 21, &mut || {
        devtools_state.report_devtools_if_changed(
            black_box("bench-chart-1"),
            black_box(&line_spec),
            black_box(false),
        );
    });

    print_report();
}
