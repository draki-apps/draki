//! Deterministic `#[global_allocator]` anti-regression tests for `draki-gpui-core` hot paths.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

use draki_gpui_core::boot::dispatch_plugin_event_hooks;
use draki_gpui_core::lottie::{DrakiLottieShape, DrakiLottieSpec, LottieFramePathCache, rgba8};
use draki_gpui_core::markdown::{MarkdownBlock, parse_markdown_blocks};
use draki_gpui_core::qrcode::{cached_qr_runs, clear_qr_cache, qr_cache_len};
use draki_gpui_core::shortcut::keystroke_to_shortcut_event;
use draki_gpui_core::static_svg;
use draki_gpui_core::widgets::InputHost;
use draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutModifiers};
use gpui::{Bounds, Keystroke, Modifiers, SharedString, Styled as _, point, px, size};

struct CountingAllocator;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[inline]
fn record_alloc() {
    let _ = ALLOCS.try_with(|n| n.set(n.get().saturating_add(1)));
}

// SAFETY: Delegates all allocation operations directly to `std::alloc::System` and only updates
// a `const`-initialized thread-local `Cell`, never allocating or taking locks.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_alloc();
        // SAFETY: Forwarded with caller's layout contract intact.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_alloc();
        // SAFETY: Forwarded with caller's layout contract intact.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr`/`layout` originated from `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_alloc();
        // SAFETY: `ptr`/`layout` originated from `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCS.with(Cell::get);
    let result = black_box(f());
    let after = ALLOCS.with(Cell::get);
    (result, after - before)
}

struct QrCacheGuard;

impl QrCacheGuard {
    fn new() -> Self {
        clear_qr_cache();
        Self
    }
}

impl Drop for QrCacheGuard {
    fn drop(&mut self) {
        clear_qr_cache();
    }
}

#[test]
fn allocation_counter_detects_alloc_zeroed_and_realloc() {
    let (v, allocs) = measure_allocs(|| Vec::<u8>::with_capacity(black_box(32)));
    assert_eq!(v.capacity(), 32);
    assert!(allocs >= 1, "CountingAllocator must observe alloc()");

    let (z, zero_allocs) = measure_allocs(|| vec![0u8; black_box(64)]);
    assert_eq!(z.len(), 64);
    assert!(
        zero_allocs >= 1,
        "CountingAllocator must observe alloc_zeroed()"
    );

    let mut grow = Vec::<u8>::with_capacity(8);
    let (cap, reallocs) = measure_allocs(|| {
        grow.reserve(black_box(256));
        grow.capacity()
    });
    assert!(cap >= 256);
    assert!(reallocs >= 1, "CountingAllocator must observe realloc()");
}

#[test]
fn qrcode_cache_hit_zero_alloc_and_bounded_eviction() {
    let _qr_guard = QrCacheGuard::new();

    // Fill to exact LRU capacity (128).
    for i in 0..128 {
        let payload = format!("https://draki.dev/qr/{i}");
        assert!(cached_qr_runs(&payload).is_some());
    }
    assert_eq!(qr_cache_len(), 128);

    // Repeated hits perform 0 heap allocations and refresh recency of entry 0.
    let (hit, allocs) = measure_allocs(|| {
        let mut last = None;
        for _ in 0..100 {
            last = cached_qr_runs(black_box("https://draki.dev/qr/0"));
        }
        last
    });
    assert!(hit.is_some());
    assert_eq!(
        allocs, 0,
        "repeated QR cache lookup must perform 0 heap allocations, got {allocs}"
    );

    // Inserting entry 128 must keep capacity at 128, retain refreshed entry 0, and evict entry 1.
    assert!(cached_qr_runs("https://draki.dev/qr/128").is_some());
    assert_eq!(qr_cache_len(), 128);

    let (hit0, allocs0) = measure_allocs(|| cached_qr_runs(black_box("https://draki.dev/qr/0")));
    assert!(hit0.is_some());
    assert_eq!(
        allocs0, 0,
        "recently-touched entry 0 must survive LRU eviction"
    );

    let (hit1, allocs1) = measure_allocs(|| cached_qr_runs(black_box("https://draki.dev/qr/1")));
    assert!(hit1.is_some());
    assert!(
        allocs1 >= 1,
        "oldest untouched entry 1 must have been evicted and re-encoded"
    );
}

#[test]
fn markdown_horizontal_rules_do_not_allocate_per_line() {
    let doc = "---\n".repeat(100);
    let (blocks, allocs) = measure_allocs(|| parse_markdown_blocks(black_box(&doc)));
    assert_eq!(blocks.len(), 100);
    assert!(blocks.iter().all(|b| *b == MarkdownBlock::Divider));
    // Previously `is_horizontal_rule` allocated a String on every line (100+ extra allocs).
    assert!(
        (1..=12).contains(&allocs),
        "expected only Vec growth allocations for 100 HR lines, got {allocs}"
    );

    let spaced = "- - -\n* * *\n_ _ _\n---   ---\n";
    let parsed = parse_markdown_blocks(spaced);
    assert_eq!(parsed.len(), 4);
    assert!(parsed.iter().all(|b| *b == MarkdownBlock::Divider));
}

#[test]
fn lottie_cached_frame_skips_re_tessellation() {
    static SHAPE: DrakiLottieShape = DrakiLottieShape {
        op_start: 0,
        op_len: 4,
        pt_start: 0,
        fill: Some(rgba8(59, 130, 246, 1.0)),
        stroke: Some(rgba8(15, 23, 42, 1.0)),
        stroke_width: 2.0,
        line_cap: 1,
        line_join: 1,
    };
    static SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        ops: &[0, 1, 2, 3],
        pts: &[0.0, 0.0, 40.0, 0.0, 50.0, 10.0, 60.0, 30.0, 40.0, 50.0],
        shapes: &[SHAPE],
        frames: &[(0, 1)],
        timeline: &[0],
    };

    let mut cache = LottieFramePathCache::new();
    let bounds = Bounds {
        origin: point(px(0.0), px(0.0)),
        size: size(px(100.0), px(100.0)),
    };

    let (count_first, hit_first) = cache.get_or_build_stats(&SPEC, 0, bounds);
    assert_eq!(count_first, 2);
    assert!(!hit_first);

    let ((count_second, hit_second), allocs) =
        measure_allocs(|| cache.get_or_build_stats(black_box(&SPEC), black_box(0), black_box(bounds)));
    assert_eq!(count_second, 2);
    assert!(hit_second);
    assert_eq!(
        allocs, 0,
        "cached Lottie frame lookup must perform 0 heap allocations, got {allocs}"
    );

    let shifted = Bounds {
        origin: point(px(10.0), px(0.0)),
        size: size(px(100.0), px(100.0)),
    };
    let (count_shifted, hit_shifted) = cache.get_or_build_stats(&SPEC, 0, shifted);
    assert_eq!(count_shifted, 2);
    assert!(!hit_shifted);
}

#[test]
fn widgets_frame_sweep_and_scroll_helpers_zero_alloc_steady_state() {
    let mut host = InputHost::new();
    host.begin_frame();
    let _ = host.ensure_scroll_handle("page_home_results", Some("results"));
    let _ = host.sync_scroll_to_index("results", 0);
    assert_eq!(host.end_frame(), 0);

    let ((changed, pruned), allocs) = measure_allocs(|| {
        host.begin_frame();
        let _ = host.ensure_scroll_handle(
            black_box("page_home_results"),
            black_box(Some("results")),
        );
        let changed = host.sync_scroll_to_index(black_box("results"), black_box(0));
        let pruned = host.end_frame();
        (changed, pruned)
    });
    assert!(!changed);
    assert_eq!(pruned, 0);
    assert_eq!(
        allocs, 0,
        "steady-state InputHost frame sweep + scroll alias/sync must allocate 0 times, got {allocs}"
    );
}

#[test]
fn boot_empty_hooks_and_static_svg_construction_zero_alloc() {
    const ICON: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="8" height="16"/></svg>"#;

    // Warm up any one-time `std::sync::Mutex` / thread panic-count initialization on this thread.
    let _ = dispatch_plugin_event_hooks("demo", "ping", "{}");

    let (refreshed, hook_allocs) = measure_allocs(|| {
        dispatch_plugin_event_hooks(black_box("demo"), black_box("ping"), black_box("{}"))
    });
    assert!(!refreshed);
    assert_eq!(
        hook_allocs, 0,
        "dispatch_plugin_event_hooks with empty hooks must allocate 0 times, got {hook_allocs}"
    );

    let (_, svg_allocs) = measure_allocs(|| {
        let el = static_svg(SharedString::new_static("__draki_svg_0"), black_box(ICON))
            .size(px(16.0))
            .flex_shrink_0();
        black_box(el)
    });
    let (_, gpui_svg_allocs) = measure_allocs(|| {
        let el = gpui::svg()
            .data(black_box(ICON))
            .size(px(16.0))
            .flex_shrink_0();
        black_box(el)
    });
    // `static_svg` only incurs GPUI's `Interactivity.base_style: Box<StyleRefinement>` (1 alloc),
    // eliminating `gpui::svg().data()`'s `Arc<[u8]>` copy and formatted hash key String.
    assert!(
        svg_allocs <= 1,
        "static_svg construction should allocate at most once (Interactivity::base_style), got {svg_allocs}"
    );
    assert!(
        svg_allocs < gpui_svg_allocs,
        "static_svg ({svg_allocs}) must allocate fewer times than gpui::svg().data() ({gpui_svg_allocs})"
    );
}

#[test]
fn gpui_keystroke_to_shortcut_event_zero_alloc() {
    let cases = [
        (
            Keystroke {
                modifiers: Modifiers {
                    control: true,
                    shift: true,
                    ..Modifiers::none()
                },
                key: "k".to_string(),
                key_char: None,
            },
            Some(Shortcut::new(
                ShortcutModifiers::CONTROL.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyK,
            )),
        ),
        (
            Keystroke {
                modifiers: Modifiers::control(),
                key: "BracketRight".to_string(),
                key_char: None,
            },
            Some(Shortcut::new(
                ShortcutModifiers::CONTROL,
                KeyCode::BracketRight,
            )),
        ),
        (
            Keystroke {
                modifiers: Modifiers::none(),
                key: "escape".to_string(),
                key_char: None,
            },
            Some(Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape)),
        ),
        (
            Keystroke {
                modifiers: Modifiers::none(),
                key: "?".to_string(),
                key_char: Some("?".to_string()),
            },
            Some(Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Slash)),
        ),
        (
            Keystroke {
                modifiers: Modifiers::none(),
                key: "unidentified".to_string(),
                key_char: Some("/".to_string()),
            },
            Some(Shortcut::new(ShortcutModifiers::NONE, KeyCode::Slash)),
        ),
        (
            Keystroke {
                modifiers: Modifiers::none(),
                key: "dead_acute".to_string(),
                key_char: None,
            },
            None,
        ),
    ];

    for (ks, expected) in &cases {
        let (event, allocs) = measure_allocs(|| {
            keystroke_to_shortcut_event(black_box(ks), black_box(false))
        });
        assert_eq!(event.map(|e| e.shortcut), *expected);
        assert_eq!(
            allocs, 0,
            "keystroke_to_shortcut_event({:?}) must allocate 0 times, got {allocs}",
            ks.key
        );
    }
}
