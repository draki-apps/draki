//! Bounded allocation-budget and lock-budget verification for `PERF-P0-1`:
//! TLS lock-free `FrameStagingBuffer` + single-lock `commit_frame_nodes_for`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::borrow::Cow;
use std::cell::Cell;
use std::time::Instant;

use draki_devtools::{CompactLoopKey, DevToolsHub, StagedNodeBounds};

struct CountingAlloc;

thread_local! {
    static COUNTING_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `std::alloc::System`, incrementing a thread-local counter
// without allocating when `COUNTING_ACTIVE` is enabled on the calling thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNTING_ACTIVE.try_with(|active| {
            if active.get() {
                let _ = ALLOC_COUNT.try_with(|c| c.set(c.get().saturating_add(1)));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = COUNTING_ACTIVE.try_with(|active| {
            if active.get() {
                let _ = ALLOC_COUNT.try_with(|c| c.set(c.get().saturating_add(1)));
            }
        });
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_thread_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            let _ = COUNTING_ACTIVE.try_with(|a| a.set(false));
        }
    }

    ALLOC_COUNT.with(|c| c.set(0));
    COUNTING_ACTIVE.with(|a| a.set(true));
    let _guard = ResetGuard;
    let out = f();
    COUNTING_ACTIVE.with(|a| a.set(false));
    let count = ALLOC_COUNT.with(Cell::get);
    (out, count)
}

const TOTAL_FRAMES: usize = 50;
const ROWS_PER_FRAME: usize = 39;
const CELLS_PER_ROW: usize = 19;
// 1 root + 39 row containers + (39 * 19 = 741) leaf cells + 19 footer actions = 800 nodes/frame.
const FOOTER_BUTTONS: usize = 19;
const NODES_PER_FRAME: usize =
    1 + ROWS_PER_FRAME + (ROWS_PER_FRAME * CELLS_PER_ROW) + FOOTER_BUTTONS;

static FOOTER_TEST_IDS: [&str; FOOTER_BUTTONS] = [
    "footer-btn-00",
    "footer-btn-01",
    "footer-btn-02",
    "footer-btn-03",
    "footer-btn-04",
    "footer-btn-05",
    "footer-btn-06",
    "footer-btn-07",
    "footer-btn-08",
    "footer-btn-09",
    "footer-btn-10",
    "footer-btn-11",
    "footer-btn-12",
    "footer-btn-13",
    "footer-btn-14",
    "footer-btn-15",
    "footer-btn-16",
    "footer-btn-17",
    "footer-btn-18",
];

fn simulate_800_node_paint_frame(hub: &DevToolsHub, frame_idx: usize) {
    let scroll_y = (frame_idx as f32) * 0.5;
    hub.begin_frame_nodes_for("main", 1440.0, 900.0);
    {
        let _root_guard = hub.push_staged_node(StagedNodeBounds {
            uid: 1,
            loop_key: None,
            parent_idx: None,
            node_id: None,
            test_id: Some(Cow::Borrowed("workspace-root")),
            tag: Some(Cow::Borrowed("Column")),
            text: None,
            x: 0.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0,
            clip_children: true,
        });

        for row in 0..ROWS_PER_FRAME {
            let row_y = (row as f32) * 22.0 - scroll_y;
            let _row_guard = hub.push_staged_node(StagedNodeBounds {
                uid: 10,
                loop_key: Some(CompactLoopKey::from_usize(row)),
                parent_idx: None,
                node_id: None,
                test_id: Some(Cow::Borrowed("grid-row")),
                tag: Some(Cow::Borrowed("Row")),
                text: None,
                x: 12.0,
                y: row_y,
                width: 1416.0,
                height: 20.0,
                clip_children: false,
            });

            for col in 0..CELLS_PER_ROW {
                let cell_idx = row * CELLS_PER_ROW + col;
                let _cell_guard = hub.push_staged_node(StagedNodeBounds {
                    uid: 20 + (col as u32),
                    loop_key: Some(CompactLoopKey::from_usize(cell_idx)),
                    parent_idx: None,
                    node_id: None,
                    test_id: None,
                    tag: Some(Cow::Borrowed("Text")),
                    text: Some(Cow::Borrowed("Cell Value")),
                    x: 16.0 + (col as f32) * 72.0,
                    y: row_y + 2.0,
                    width: 68.0,
                    height: 16.0,
                    clip_children: false,
                });
            }
        }

        for (btn_idx, test_id) in FOOTER_TEST_IDS.iter().enumerate() {
            let _btn_guard = hub.push_staged_node(StagedNodeBounds {
                uid: 100 + (btn_idx as u32),
                loop_key: None,
                parent_idx: None,
                node_id: None,
                test_id: Some(Cow::Borrowed(test_id)),
                tag: Some(Cow::Borrowed("Button")),
                text: Some(Cow::Borrowed("Apply")),
                x: 16.0 + (btn_idx as f32) * 74.0,
                y: 860.0,
                width: 68.0,
                height: 28.0,
                clip_children: false,
            });
        }
    }
    hub.commit_frame_nodes_for("main");
}

#[test]
fn steady_state_800_node_frames_stay_within_4_allocs_and_1_lock_per_frame() {
    assert_eq!(NODES_PER_FRAME, 800);

    let hub = DevToolsHub::with_build_id("gpui", "Perf Budget App", 0x2027_0001_0002_0003);
    hub.set_inspection_active(true);

    // Frame 1: cold warmup populates TLS FrameStagingBuffer and committed buffer capacities.
    let locks_before_f1 = hub.live_nodes_lock_count();
    let ((), frame1_allocs) = measure_thread_allocs(|| {
        simulate_800_node_paint_frame(&hub, 0);
    });
    let frame1_locks = hub.live_nodes_lock_count() - locks_before_f1;
    assert_eq!(
        frame1_locks, 1,
        "even cold frame 1 must acquire Mutex<LiveNodesStore> once on commit"
    );

    // Steady-state frames 2..=50: assert <= 4 heap allocations/frame and 1 lock/frame.
    let mut max_steady_allocs = 0usize;
    let mut total_steady_allocs = 0usize;
    let steady_start = Instant::now();

    for frame_idx in 1..TOTAL_FRAMES {
        let locks_before = hub.live_nodes_lock_count();
        let ((), allocs) = measure_thread_allocs(|| {
            simulate_800_node_paint_frame(&hub, frame_idx);
        });
        let locks_delta = hub.live_nodes_lock_count() - locks_before;

        assert_eq!(
            locks_delta,
            1,
            "frame {} acquired LiveNodesStore mutex {} times (expected 1)",
            frame_idx + 1,
            locks_delta
        );
        assert!(
            allocs <= 4,
            "frame {} performed {} heap allocations (budget <= 4)",
            frame_idx + 1,
            allocs
        );

        max_steady_allocs = max_steady_allocs.max(allocs);
        total_steady_allocs += allocs;
    }

    let steady_elapsed = steady_start.elapsed();
    let avg_us = steady_elapsed.as_secs_f64() * 1_000_000.0 / ((TOTAL_FRAMES - 1) as f64);
    println!(
        "perf_frame_nodes_budget: 800 nodes x {} frames | frame1_allocs={} | steady_max_allocs={} | steady_total_allocs={} | locks_per_frame=1 | avg_frame_us={:.1}",
        TOTAL_FRAMES, frame1_allocs, max_steady_allocs, total_steady_allocs, avg_us
    );

    // Verify lazy DTO materialization attaches `window_label` and preserves hierarchy & lookups.
    let snapshot = hub.live_nodes();
    assert_eq!(snapshot.frame_seq, TOTAL_FRAMES as u64);
    assert_eq!(snapshot.nodes.len(), NODES_PER_FRAME);
    assert!(snapshot.nodes.iter().all(|n| n.window_label == "main"));
    assert_eq!(snapshot.nodes[0].parent_idx, None);
    assert_eq!(snapshot.nodes[1].parent_idx, Some(0));
    assert_eq!(snapshot.nodes[2].parent_idx, Some(1));

    let footer_hit = hub
        .find_node_bounds("footer-btn-18", Some("main"))
        .expect("find footer-btn-18 in staged nodes without cloning all 800 nodes");
    assert_eq!(footer_hit.window_label, "main");
    assert_eq!(footer_hit.tag.as_deref(), Some("Button"));
    assert_eq!(footer_hit.text.as_deref(), Some("Apply"));
}
