//! Deterministic allocation-budget anti-regression tests for `draki-chart`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::Mutex;

use draki_chart::{
    ChartKind, ChartSeries, ChartSpec, ChartState, CurveMode, Size, default_dark_palette,
    default_light_palette, render_chart_scene, scene_to_svg,
};

struct CountingAlloc;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

fn record_alloc(bytes: usize) {
    let _ = ALLOCS.try_with(|n| n.set(n.get().saturating_add(1)));
    let _ = BYTES.try_with(|b| b.set(b.get().saturating_add(bytes)));
}

// SAFETY: Every method delegates verbatim to `System`; bookkeeping only updates
// `const`-initialized thread-local `Cell`s and performs no heap allocation.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        // SAFETY: Forwarded with caller's layout contract intact.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        // SAFETY: Forwarded with caller's layout contract intact.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_alloc(new_size.saturating_sub(layout.size()));
        // SAFETY: `ptr`/`layout` originated from `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr`/`layout` originated from `System`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    let a0 = ALLOCS.with(Cell::get);
    let b0 = BYTES.with(Cell::get);
    let result = black_box(f());
    let a1 = ALLOCS.with(Cell::get);
    let b1 = BYTES.with(Cell::get);
    (result, a1 - a0, b1 - b0)
}

static DEVTOOLS_LOCK: Mutex<()> = Mutex::new(());

struct DevtoolsGuard {
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl DevtoolsGuard {
    fn lock() -> Self {
        let _guard = DEVTOOLS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        draki_runtime::chart_debug::clear_live_charts();
        Self { _guard }
    }
}

impl Drop for DevtoolsGuard {
    fn drop(&mut self) {
        draki_runtime::chart_debug::clear_live_charts();
    }
}

#[test]
fn allocation_counter_detects_heap_use() {
    let (buf, allocs, bytes) = measure_allocs(|| Vec::<u8>::with_capacity(black_box(64)));
    assert_eq!(buf.capacity(), 64);
    assert!(
        allocs >= 1 && bytes >= 64,
        "CountingAlloc must observe alloc()"
    );

    let (zbuf, zallocs, zbytes) = measure_allocs(|| vec![0u8; black_box(64)]);
    assert_eq!(zbuf.len(), 64);
    assert!(
        zallocs >= 1 && zbytes >= 64,
        "CountingAlloc must observe alloc_zeroed()"
    );

    let mut grow = Vec::<u8>::with_capacity(8);
    let (cap, reallocs, rbytes) = measure_allocs(|| {
        grow.reserve(black_box(256));
        grow.capacity()
    });
    assert!(cap >= 256);
    assert!(
        reallocs >= 1 && rbytes > 0,
        "CountingAlloc must observe realloc()"
    );
}

fn make_multi_series_line_spec(series_count: usize, points: usize) -> ChartSpec {
    let light = default_light_palette();
    let dark = default_dark_palette();
    let labels = (0..points).map(|i| format!("T{i:03}")).collect();
    let series = (0..series_count)
        .map(|si| {
            let values = (0..points)
                .map(|pi| 50.0 + ((pi + si * 7) as f32 * 0.13).sin() * 30.0)
                .collect();
            ChartSeries {
                label: format!("Series {si}"),
                values,
                color: light[si % light.len()],
                dark_color: dark[si % dark.len()],
                ..ChartSeries::default()
            }
        })
        .collect();
    ChartSpec {
        kind: ChartKind::Line,
        labels,
        series,
        curve: CurveMode::Smooth,
        show_legend: true,
        ..ChartSpec::default()
    }
}

fn settled_state(spec: &ChartSpec) -> ChartState {
    let mut state = ChartState::default();
    state.sync_spec(spec);
    state.tick(true, 1.0);
    state
}

#[test]
fn report_devtools_unchanged_zero_alloc() {
    let _guard = DevtoolsGuard::lock();
    let spec = make_multi_series_line_spec(4, 500);
    let mut state = settled_state(&spec);
    // Prime snapshot once.
    state.report_devtools_if_changed("perf-zero-alloc-chart", &spec, false);

    let ((), allocs, bytes) = measure_allocs(|| {
        for _ in 0..32 {
            state.report_devtools_if_changed(
                black_box("perf-zero-alloc-chart"),
                black_box(&spec),
                black_box(false),
            );
        }
    });
    assert_eq!(
        allocs, 0,
        "unchanged report_devtools_if_changed must perform 0 heap allocations, got {allocs} ({bytes} B)"
    );
    assert_eq!(bytes, 0);
}

#[test]
fn scene_to_svg_streaming_alloc_budget() {
    let spec = make_multi_series_line_spec(2, 500);
    let state = settled_state(&spec);
    let scene = render_chart_scene(&spec, &state, Size::new(800.0, 420.0), false);

    let (svg, allocs, bytes) = measure_allocs(|| scene_to_svg(black_box(&scene)));
    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
    assert!(
        svg.contains(r#"<path d="M"#),
        "SVG output must contain rendered series path commands"
    );
    assert!(
        svg.contains("Series 0") && svg.contains("Series 1"),
        "SVG output must contain rendered legend labels"
    );
    assert!(
        (1..=8).contains(&allocs),
        "scene_to_svg on 500-point multi-series line chart exceeded allocation budget: {allocs} allocs ({bytes} B), expected 1..=8"
    );
}

#[test]
fn render_cartesian_settled_does_not_clone_series_vectors() {
    let spec = make_multi_series_line_spec(10, 500);
    let viewport = Size::new(800.0, 420.0);

    // Settled state should borrow all 10x500 series slices without cloning Vec<f32>s.
    let settled = settled_state(&spec);
    let (settled_scene, settled_allocs, settled_bytes) = measure_allocs(|| {
        render_chart_scene(
            black_box(&spec),
            black_box(&settled),
            black_box(viewport),
            black_box(false),
        )
    });
    assert!(!settled_scene.commands.is_empty());

    // Mid-transition state MUST allocate 10 blended Vec<f32>s (10 * 500 * 4 = 20,000 bytes).
    let mut animating = settled_state(&spec);
    let mut updated = spec.clone();
    for s in &mut updated.series {
        for v in &mut s.values {
            *v += 10.0;
        }
    }
    assert!(animating.sync_spec(&updated));
    animating.tick(true, 0.1);
    let (anim_scene, anim_allocs, anim_bytes) = measure_allocs(|| {
        render_chart_scene(
            black_box(&updated),
            black_box(&animating),
            black_box(viewport),
            black_box(false),
        )
    });
    assert_eq!(anim_scene.commands.len(), settled_scene.commands.len());

    let series_clone_bytes = 10 * 500 * std::mem::size_of::<f32>();
    assert!(
        settled_allocs <= 85,
        "settled 10x500 line chart exceeded alloc budget: {settled_allocs} allocs ({settled_bytes} B)"
    );
    assert!(
        settled_allocs + 10 <= anim_allocs,
        "settled render ({settled_allocs} allocs) should save at least 10 series Vec allocations vs animating ({anim_allocs} allocs)"
    );
    assert!(
        settled_bytes + series_clone_bytes <= anim_bytes,
        "settled render ({settled_bytes} B) should save at least {series_clone_bytes} B of series vector clones vs animating ({anim_bytes} B)"
    );
}

#[test]
fn render_cartesian_bar_square_avoids_per_bar_path_alloc() {
    let mut spec = make_multi_series_line_spec(1, 200);
    spec.kind = ChartKind::Bar;
    spec.bar_radius = 0.0;
    spec.show_legend = false;
    let state = settled_state(&spec);

    let (scene, allocs, bytes) = measure_allocs(|| {
        render_chart_scene(
            black_box(&spec),
            black_box(&state),
            black_box(Size::new(800.0, 420.0)),
            black_box(false),
        )
    });
    assert!(
        scene.commands.len() >= 200,
        "expected at least 200 bar draw commands, got {}",
        scene.commands.len()
    );
    assert!(
        allocs <= 80,
        "200 square bars exceeded allocation budget: {allocs} allocs ({bytes} B), expected <= 80"
    );
}
