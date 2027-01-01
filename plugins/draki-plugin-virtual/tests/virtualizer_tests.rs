use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use draki_plugin_virtual::{
    DefaultRangeExtractor, DummyVirtualEventListener, KeyExtractor, PLUGIN_NAME, RangeExtractor,
    ScrollAdjustment, ScrollAlignment, ScrollBehavior, ScrollDirection, ScrollTarget,
    ScrollToOptions, SizeEstimator, StickyRangeExtractor, VirtualError, VirtualEvent,
    VirtualEventListener, VirtualPlugin, VirtualRange, Virtualizer, VirtualizerOptions,
};
use draki_runtime::{
    AppCommand, AppLifecycle, EngineKind, PluginEvent, SystemEvent, TargetPlatform,
};

struct RecordingListener {
    events: Arc<Mutex<Vec<VirtualEvent>>>,
}

impl VirtualEventListener for RecordingListener {
    fn on_virtual_event(&self, event: &VirtualEvent) {
        let mut guard = self.events.lock().expect("recording events mutex poisoned");
        guard.push(event.clone());
    }
}

#[test]
fn handles_100k_fixed_and_dynamic_items_with_cached_binary_search_and_incremental_dirty_rebuild() {
    let opts = VirtualizerOptions::new(100_000, SizeEstimator::fixed(40.0))
        .with_viewport_size(400.0)
        .with_overscan(2);
    let mut fixed = Virtualizer::new(opts).expect("valid 100k options");

    assert_eq!(fixed.get_total_size(), 4_000_000.0);
    fixed.set_scroll_offset(2_000_000.0).expect("valid offset");
    assert_eq!(fixed.scroll_direction(), Some(ScrollDirection::Forward));

    let range = fixed.range().expect("visible range at mid-list");
    assert_eq!(
        range,
        VirtualRange {
            start_index: 50_000,
            end_index: 50_009,
            overscan: 2,
            count: 100_000,
        }
    );

    let items = fixed.get_virtual_items();
    let indices: Vec<usize> = items.iter().map(|i| i.index).collect();
    assert_eq!(indices, (49_998..=50_011).collect::<Vec<_>>());
    assert_eq!(items[0].start, 49_998.0 * 40.0);
    assert_eq!(items[0].end, 49_999.0 * 40.0);
    assert_eq!(items[0].size, 40.0);
    assert_eq!(items[0].key, "49998");
    assert_eq!(items[0].lane, 0);

    // Dynamic 100k estimator deterministically proves O(log N) cache reuse and incremental rebuild.
    let estimator_calls = Arc::new(AtomicUsize::new(0));
    let calls_ref = Arc::clone(&estimator_calls);
    let dyn_opts = VirtualizerOptions::new(
        100_000,
        SizeEstimator::dynamic(move |idx| {
            calls_ref.fetch_add(1, Ordering::Relaxed);
            if idx % 2 == 0 { 30.0 } else { 50.0 }
        }),
    )
    .with_viewport_size(400.0)
    .with_overscan(1)
    .with_key_extractor(KeyExtractor::custom(|idx| format!("row-{idx}")));
    let mut dynamic = Virtualizer::new(dyn_opts).expect("valid dynamic 100k options");

    assert_eq!(dynamic.get_total_size(), 4_000_000.0);
    assert_eq!(estimator_calls.load(Ordering::Relaxed), 100_000);

    for step in 0..100 {
        let offset = 2_000_000.0 + (step as f32) * 80.0;
        dynamic.set_scroll_offset(offset).expect("valid offset");
        let r = dynamic.range().expect("visible range");
        assert_eq!(r.start_index, 50_000 + step * 2);
        assert_eq!(r.end_index, 50_009 + step * 2);
    }
    // Zero re-evaluations across 100 scrolled binary-search range queries.
    assert_eq!(estimator_calls.load(Ordering::Relaxed), 100_000);

    dynamic
        .set_scroll_offset(2_000_000.0)
        .expect("valid offset");
    let dyn_items = dynamic.get_virtual_items();
    let expected_dyn: Vec<(usize, String, f32)> = (49_999..=50_010)
        .map(|idx| {
            let size = if idx % 2 == 0 { 30.0 } else { 50.0 };
            (idx, format!("row-{idx}"), size)
        })
        .collect();
    let actual_dyn: Vec<(usize, String, f32)> = dyn_items
        .iter()
        .map(|i| (i.index, i.key.clone(), i.size))
        .collect();
    assert_eq!(actual_dyn, expected_dyn);
    assert_eq!(dyn_items[1].start, 2_000_000.0);

    // Measuring index 99_990 (from 30 -> 60) recomputes ONLY indices 99_991..100_000 (9 estimator calls).
    dynamic.measure_element(99_990, 60.0).expect("valid resize");
    assert_eq!(dynamic.get_total_size(), 4_000_030.0);
    assert_eq!(estimator_calls.load(Ordering::Relaxed), 100_009);
}

#[test]
fn dynamic_measurement_stabilizes_scroll_anchor_and_supports_full_reset() {
    let opts = VirtualizerOptions::new(100, SizeEstimator::fixed(50.0))
        .with_viewport_size(300.0)
        .with_overscan(0)
        .with_initial_offset(500.0);
    let mut v = Virtualizer::new(opts).expect("valid options");

    let before_visible = v.get_virtual_items();
    assert_eq!(before_visible[0].index, 10);
    let anchor_screen_y = before_visible[0].start - v.scroll_offset();
    assert_eq!(anchor_screen_y, 0.0);

    // Measuring item with identical size returns None without shifting offsets.
    assert_eq!(v.measure_element(3, 50.0).expect("same size no-op"), None);
    assert_eq!(v.scroll_offset(), 500.0);

    // Growing an item BEFORE scroll_offset shifts downstream offsets AND compensates scroll_offset.
    let adj = v
        .measure_element(3, 110.0)
        .expect("valid measurement")
        .expect("item before viewport must trigger scroll adjustment");
    assert_eq!(
        adj,
        ScrollAdjustment {
            index: 3,
            delta: 60.0,
            size_delta: 60.0,
            previous_offset: 500.0,
            new_offset: 560.0,
        }
    );
    assert_eq!(v.scroll_offset(), 560.0);
    assert_eq!(v.get_total_size(), 5_060.0);
    assert_eq!(v.measurement_at(2).unwrap().start, 100.0);
    assert_eq!(v.measurement_at(3).unwrap().end, 260.0);
    assert_eq!(v.measurement_at(4).unwrap().start, 260.0);

    let after_visible = v.get_virtual_items();
    assert_eq!(after_visible[0].index, 10);
    assert_eq!(after_visible[0].start - v.scroll_offset(), anchor_screen_y);

    // Item whose start == scroll_offset (index 10 starts at 560) does NOT adjust scroll_offset.
    assert_eq!(
        v.measure_element(10, 80.0)
            .expect("boundary start == offset"),
        None
    );
    assert_eq!(v.scroll_offset(), 560.0);
    assert_eq!(v.get_total_size(), 5_090.0);

    // Measuring an item AFTER scroll_offset updates downstream positions without adjusting scroll.
    assert_eq!(
        v.measure_element(20, 90.0).expect("valid measurement"),
        None
    );
    assert_eq!(v.scroll_offset(), 560.0);
    assert_eq!(v.get_total_size(), 5_130.0);
    assert_eq!(v.measurement_at(21).unwrap().start, 1_180.0);

    // Shrinking an item before scroll_offset clamps scroll_offset cleanly at 0.0.
    v.set_scroll_offset(20.0).expect("valid offset");
    let shrink_adj = v
        .measure_element(0, 10.0)
        .expect("valid shrink")
        .expect("item 0 starts at 0 < 20");
    assert_eq!(
        shrink_adj,
        ScrollAdjustment {
            index: 0,
            delta: -20.0,
            size_delta: -40.0,
            previous_offset: 20.0,
            new_offset: 0.0,
        }
    );
    assert_eq!(v.scroll_offset(), 0.0);

    // Full reset clears all measured overrides back to estimator defaults.
    v.measure();
    assert_eq!(v.get_total_size(), 5_000.0);
    assert_eq!(v.measurement_at(3).unwrap().size, 50.0);

    // Disabling adjustment leaves scroll_offset unchanged even when an earlier item resizes.
    let no_adjust_opts = VirtualizerOptions::new(50, SizeEstimator::fixed(40.0))
        .with_viewport_size(200.0)
        .with_initial_offset(400.0)
        .with_adjust_scroll_on_size_change(false);
    let mut no_adjust = Virtualizer::new(no_adjust_opts).expect("valid options");
    assert_eq!(no_adjust.measure_element(2, 100.0).unwrap(), None);
    assert_eq!(no_adjust.scroll_offset(), 400.0);
    assert_eq!(no_adjust.get_total_size(), 2_060.0);
}

#[test]
fn scroll_to_index_and_offset_respect_alignment_padding_gap_margin_and_clamping() {
    let opts = VirtualizerOptions::new(100, SizeEstimator::fixed(50.0))
        .with_gap(10.0)
        .with_padding(20.0, 30.0)
        .with_scroll_margin(100.0)
        .with_viewport_size(300.0);
    let mut v = Virtualizer::new(opts).expect("valid options");

    assert_eq!(v.get_total_size(), 6_040.0);

    // get_offset_for_index is pure and does not mutate scroll_offset.
    assert_eq!(
        v.get_offset_for_index(20, ScrollAlignment::Start).unwrap(),
        (1_300.0, ScrollAlignment::Start)
    );
    assert_eq!(v.scroll_offset(), 0.0);

    let to_start = v
        .scroll_to_index(
            20,
            ScrollToOptions::start().with_behavior(ScrollBehavior::Smooth),
        )
        .expect("scroll start");
    assert_eq!(
        to_start,
        ScrollTarget {
            offset: 1_300.0,
            align: ScrollAlignment::Start,
            behavior: ScrollBehavior::Smooth,
        }
    );
    assert_eq!(v.scroll_offset(), 1_300.0);

    let to_center = v
        .scroll_to_index(20, ScrollToOptions::center())
        .expect("scroll center");
    assert_eq!(
        to_center,
        ScrollTarget {
            offset: 1_195.0,
            align: ScrollAlignment::Center,
            behavior: ScrollBehavior::Auto,
        }
    );

    let to_end = v
        .scroll_to_index(20, ScrollToOptions::end())
        .expect("scroll end");
    assert_eq!(
        to_end,
        ScrollTarget {
            offset: 1_100.0,
            align: ScrollAlignment::End,
            behavior: ScrollBehavior::Auto,
        }
    );

    // Item 20 is [1320, 1370], currently visible inside [1100, 1400] -> Auto leaves offset unchanged.
    let auto_visible = v
        .scroll_to_index(20, ScrollToOptions::auto())
        .expect("auto already visible");
    assert_eq!(auto_visible.offset, 1_100.0);
    assert_eq!(auto_visible.align, ScrollAlignment::Auto);

    // Item 5 is [420, 470] (above viewport [1100, 1400]) -> Auto resolves to Start (420 - 20 = 400).
    let auto_above = v
        .scroll_to_index(5, ScrollToOptions::auto())
        .expect("auto above");
    assert_eq!(auto_above.offset, 400.0);
    assert_eq!(auto_above.align, ScrollAlignment::Start);

    // Item 99 is [6060, 6110] (below viewport) -> Auto resolves to End, clamped at max_offset = 5840.
    let auto_below = v
        .scroll_to_index(99, ScrollToOptions::auto())
        .expect("auto below");
    assert_eq!(auto_below.offset, 5_840.0);
    assert_eq!(auto_below.align, ScrollAlignment::End);

    // Item taller than viewport already spanning the viewport keeps offset unchanged under Auto.
    let mut tall = Virtualizer::new(
        VirtualizerOptions::new(
            3,
            SizeEstimator::dynamic(|i| if i == 0 { 500.0 } else { 40.0 }),
        )
        .with_viewport_size(200.0),
    )
    .unwrap();
    tall.set_scroll_offset(100.0).unwrap();
    assert_eq!(
        tall.scroll_to_index(0, ScrollToOptions::auto()).unwrap(),
        ScrollTarget {
            offset: 100.0,
            align: ScrollAlignment::Auto,
            behavior: ScrollBehavior::Auto,
        }
    );

    // scroll_to_offset clamping and alignment
    assert_eq!(
        v.scroll_to_offset(-250.0, ScrollToOptions::start()).offset,
        0.0
    );
    assert_eq!(
        v.scroll_to_offset(99_999.0, ScrollToOptions::start())
            .offset,
        5_840.0
    );
    assert_eq!(
        v.scroll_to_offset(1_000.0, ScrollToOptions::center())
            .offset,
        850.0
    );
    assert_eq!(
        v.scroll_to_offset(1_000.0, ScrollToOptions::end()).offset,
        700.0
    );
    assert_eq!(
        v.scroll_to_offset(f32::NAN, ScrollToOptions::start())
            .offset,
        0.0
    );
}

#[test]
fn multi_lane_masonry_places_items_in_shortest_lane_windows_correctly_and_reflows() {
    let heights = [220.0_f32, 60.0, 80.0, 50.0, 70.0, 90.0, 100.0, 100.0];
    let opts = VirtualizerOptions::new(
        heights.len(),
        SizeEstimator::dynamic(move |idx| heights[idx]),
    )
    .with_lanes(3)
    .with_gap(10.0)
    .with_padding(12.0, 16.0)
    .with_viewport_size(120.0)
    .with_overscan(0);
    let mut v = Virtualizer::new(opts).expect("valid masonry options");

    // Expected shortest-lane placement (base = 12, gap = 10):
    // 0: lane 0 [12, 232]
    // 1: lane 1 [12, 72]
    // 2: lane 2 [12, 92]
    // 3: lane 1 [82, 132]
    // 4: lane 2 [102, 172]
    // 5: lane 1 [142, 232]
    // 6: lane 2 [182, 282]
    // 7: lane 0 [242, 342]
    let m: Vec<_> = (0..8).map(|i| v.measurement_at(i).unwrap()).collect();
    assert_eq!((m[0].lane, m[0].start, m[0].end), (0, 12.0, 232.0));
    assert_eq!((m[1].lane, m[1].start, m[1].end), (1, 12.0, 72.0));
    assert_eq!((m[2].lane, m[2].start, m[2].end), (2, 12.0, 92.0));
    assert_eq!((m[3].lane, m[3].start, m[3].end), (1, 82.0, 132.0));
    assert_eq!((m[4].lane, m[4].start, m[4].end), (2, 102.0, 172.0));
    assert_eq!((m[5].lane, m[5].start, m[5].end), (1, 142.0, 232.0));
    assert_eq!((m[6].lane, m[6].start, m[6].end), (2, 182.0, 282.0));
    assert_eq!((m[7].lane, m[7].start, m[7].end), (0, 242.0, 342.0));
    assert_eq!(v.get_total_size(), 342.0 + 16.0);

    // Viewport [120, 240]: tall item 0 [12, 232] stays visible; offscreen items 1 [12, 72],
    // 2 [12, 92], and 7 [242, 342] are excluded by per-lane binary search.
    v.set_scroll_offset(120.0).expect("valid offset");
    let mid_indices: Vec<usize> = v.get_virtual_items().iter().map(|i| i.index).collect();
    assert_eq!(mid_indices, vec![0, 3, 4, 5, 6]);

    // Viewport [235, 355]: past item 0's end (232), items 0..=5 are excluded.
    v.set_scroll_offset(235.0).expect("valid offset");
    let tail_indices: Vec<usize> = v.get_virtual_items().iter().map(|i| i.index).collect();
    assert_eq!(tail_indices, vec![6, 7]);

    // Dynamically shrink item 0 from 220 to 40 -> item 3 moves into lane 0!
    v.set_scroll_offset(0.0).expect("reset offset");
    v.measure_element(0, 40.0).expect("shrink item 0");
    assert_eq!(v.measurement_at(3).unwrap().lane, 0);
    assert_eq!(v.measurement_at(3).unwrap().start, 62.0);
    assert_eq!(v.measurement_at(4).unwrap().lane, 1);
    assert_eq!(v.measurement_at(5).unwrap().lane, 2);
    assert_eq!(v.measurement_at(6).unwrap().lane, 0);
    assert_eq!(v.measurement_at(7).unwrap().lane, 1);
    assert_eq!(v.get_total_size(), 262.0 + 16.0);
}

#[test]
fn sticky_range_extractor_pins_headers_and_supports_active_only_mode() {
    let pinned = Arc::new(StickyRangeExtractor::new([50, 0, 50, 999]));
    let opts = VirtualizerOptions::new(200, SizeEstimator::fixed(40.0))
        .with_viewport_size(200.0)
        .with_overscan(1)
        .with_range_extractor(pinned);
    let mut v = Virtualizer::new(opts).expect("valid sticky options");

    v.set_scroll_offset(4_000.0).expect("valid offset");
    let indices: Vec<usize> = v.get_virtual_items().iter().map(|i| i.index).collect();
    assert_eq!(indices, vec![0, 50, 99, 100, 101, 102, 103, 104, 105]);

    v.set_scroll_offset(2_000.0).expect("valid offset");
    let dedup_indices: Vec<usize> = v.get_virtual_items().iter().map(|i| i.index).collect();
    assert_eq!(dedup_indices, vec![0, 49, 50, 51, 52, 53, 54, 55]);

    // Active-only mode before first sticky index (10) includes only the default range.
    v.set_range_extractor(Arc::new(StickyRangeExtractor::active_only([10, 50, 120])));
    v.set_scroll_offset(0.0)
        .expect("scroll before first sticky");
    let before_sticky: Vec<usize> = v.get_virtual_items().iter().map(|i| i.index).collect();
    assert_eq!(before_sticky, vec![0, 1, 2, 3, 4, 5]);

    v.set_scroll_offset(2_800.0).expect("scroll to index 70");
    let active_indices: Vec<usize> = v.get_virtual_items().iter().map(|i| i.index).collect();
    assert_eq!(active_indices, vec![50, 69, 70, 71, 72, 73, 74, 75]);

    v.set_scroll_offset(5_600.0).expect("scroll to index 140");
    let later_active: Vec<usize> = v.get_virtual_items().iter().map(|i| i.index).collect();
    assert_eq!(later_active, vec![120, 139, 140, 141, 142, 143, 144, 145]);

    assert!(
        DefaultRangeExtractor
            .extract(VirtualRange {
                start_index: 0,
                end_index: 0,
                overscan: 2,
                count: 0,
            })
            .is_empty()
    );
    assert!(
        StickyRangeExtractor::new([0, 5])
            .extract(VirtualRange {
                start_index: 0,
                end_index: 0,
                overscan: 1,
                count: 0,
            })
            .is_empty()
    );
}

#[test]
fn non_aligned_offsets_gaps_zero_sizes_horizontal_direction_and_set_options_rollback() {
    // Stride = 50 (size 40 + gap 10): [0,40], [50,90], [100,140], [150,190]...
    let mut gapped = Virtualizer::new(
        VirtualizerOptions::new(20, SizeEstimator::fixed(40.0))
            .with_gap(10.0)
            .with_viewport_size(100.0)
            .with_overscan(0),
    )
    .unwrap();

    // Mid-item straddling both edges: viewport [15, 115] -> items 0, 1, 2
    gapped.set_scroll_offset(15.0).unwrap();
    assert_eq!(
        gapped.range(),
        Some(VirtualRange {
            start_index: 0,
            end_index: 2,
            overscan: 0,
            count: 20,
        })
    );

    // Starting inside gap: viewport [45, 145] -> excludes item 0 (ends 40), includes 1..=2
    gapped.set_scroll_offset(45.0).unwrap();
    assert_eq!(
        gapped.range(),
        Some(VirtualRange {
            start_index: 1,
            end_index: 2,
            overscan: 0,
            count: 20,
        })
    );

    // Viewport strictly inside gap [42, 46] -> None
    gapped.set_viewport_size(4.0).unwrap();
    gapped.set_scroll_offset(42.0).unwrap();
    assert_eq!(gapped.range(), None);

    // Zero viewport size -> None
    gapped.set_viewport_size(0.0).unwrap();
    assert_eq!(gapped.range(), None);

    // Invalid set_options MUST fail without mutating prior options/measurements
    let before_total = gapped.get_total_size();
    assert_eq!(
        gapped.set_options(VirtualizerOptions::new(5, SizeEstimator::fixed(40.0)).with_lanes(0)),
        Err(VirtualError::InvalidLanes)
    );
    assert_eq!(gapped.options().count, 20);
    assert_eq!(gapped.get_total_size(), before_total);

    // Valid set_options invalidates layout cache and clamps scroll_offset on shrink
    gapped.set_viewport_size(100.0).unwrap();
    gapped.set_scroll_offset(500.0).unwrap();
    gapped
        .set_options(
            VirtualizerOptions::new(3, SizeEstimator::fixed(30.0)).with_viewport_size(100.0),
        )
        .unwrap();
    assert_eq!(gapped.get_total_size(), 90.0);
    assert_eq!(gapped.scroll_offset(), 0.0);

    // Zero-size items (stride == 0.0) and dynamic estimator sanitizing negative/NaN sizes
    let mut zero_sized = Virtualizer::new(
        VirtualizerOptions::new(5, SizeEstimator::fixed(0.0))
            .with_viewport_size(100.0)
            .with_overscan(0),
    )
    .unwrap();
    assert_eq!(
        zero_sized.range(),
        Some(VirtualRange {
            start_index: 0,
            end_index: 4,
            overscan: 0,
            count: 5,
        })
    );
    let mut sanitized_dyn = Virtualizer::new(
        VirtualizerOptions::new(
            3,
            SizeEstimator::dynamic(|i| match i {
                0 => -20.0,
                1 => f32::NAN,
                _ => 40.0,
            }),
        )
        .with_viewport_size(100.0),
    )
    .unwrap();
    assert_eq!(sanitized_dyn.get_total_size(), 40.0);
    assert_eq!(sanitized_dyn.measurement_at(0).unwrap().size, 0.0);
    assert_eq!(sanitized_dyn.measurement_at(1).unwrap().size, 0.0);

    // Horizontal virtualization, scroll direction, enable/disable, 0/1 items, and validation errors
    let opts = VirtualizerOptions::new(500, SizeEstimator::fixed(120.0))
        .with_horizontal(true)
        .with_gap(8.0)
        .with_viewport_size(600.0)
        .with_overscan(1);
    let mut h = Virtualizer::new(opts).expect("valid horizontal options");

    h.set_is_scrolling(true);
    h.set_scroll_offset(1_280.0).expect("scroll right");
    assert_eq!(h.scroll_direction(), Some(ScrollDirection::Forward));
    assert!(h.is_scrolling());
    let right_items = h.get_virtual_items();
    assert_eq!(right_items[0].index, 9);
    assert_eq!(right_items[1].index, 10);
    assert_eq!(right_items[1].start, 1_280.0);

    h.set_scroll_offset(640.0).expect("scroll left");
    assert_eq!(h.scroll_direction(), Some(ScrollDirection::Backward));

    h.set_enabled(false);
    assert_eq!(h.range(), None);
    assert!(h.get_virtual_items().is_empty());
    h.set_enabled(true);
    assert_eq!(
        h.range(),
        Some(VirtualRange {
            start_index: 5,
            end_index: 9,
            overscan: 1,
            count: 500,
        })
    );

    h.set_count(3);
    assert_eq!(h.scroll_offset(), 0.0);
    assert_eq!(h.get_virtual_items().len(), 3);

    let mut empty = Virtualizer::new(
        VirtualizerOptions::new(0, SizeEstimator::fixed(40.0))
            .with_padding(10.0, 15.0)
            .with_viewport_size(300.0),
    )
    .expect("0 items is valid");
    assert_eq!(empty.get_total_size(), 25.0);
    assert_eq!(empty.range(), None);
    assert!(empty.get_virtual_items().is_empty());
    assert_eq!(
        empty.scroll_to_index(0, ScrollToOptions::auto()),
        Err(VirtualError::IndexOutOfBounds { index: 0, count: 0 })
    );
    assert_eq!(
        empty.measure_element(0, 40.0),
        Err(VirtualError::IndexOutOfBounds { index: 0, count: 0 })
    );

    let mut single = Virtualizer::new(
        VirtualizerOptions::new(1, SizeEstimator::fixed(64.0))
            .with_viewport_size(300.0)
            .with_overscan(5),
    )
    .expect("1 item is valid");
    assert_eq!(single.get_virtual_items().len(), 1);
    assert_eq!(single.get_virtual_items()[0].index, 0);
    assert_eq!(
        single.scroll_to_index(1, ScrollToOptions::start()),
        Err(VirtualError::IndexOutOfBounds { index: 1, count: 1 })
    );

    assert_eq!(
        Virtualizer::new(VirtualizerOptions::new(10, SizeEstimator::fixed(-5.0))).err(),
        Some(VirtualError::InvalidSize { size: -5.0 })
    );
    assert!(matches!(
        Virtualizer::new(VirtualizerOptions::new(10, SizeEstimator::fixed(f32::NAN))).err(),
        Some(VirtualError::InvalidSize { size }) if size.is_nan()
    ));
    assert_eq!(
        Virtualizer::new(VirtualizerOptions::new(10, SizeEstimator::fixed(40.0)).with_lanes(0))
            .err(),
        Some(VirtualError::InvalidLanes)
    );
    assert_eq!(
        Virtualizer::new(VirtualizerOptions::new(10, SizeEstimator::fixed(40.0)).with_gap(-1.0))
            .err(),
        Some(VirtualError::InvalidOption {
            field: "gap",
            value: -1.0
        })
    );
    assert!(matches!(
        single.measure_element(0, f32::INFINITY),
        Err(VirtualError::InvalidSize { size }) if size.is_infinite()
    ));
    assert!(matches!(
        single.set_scroll_offset(f32::NAN),
        Err(VirtualError::InvalidOffset { offset }) if offset.is_nan()
    ));
    assert_eq!(
        single.set_viewport_size(-10.0),
        Err(VirtualError::InvalidViewportSize { size: -10.0 })
    );
}

#[test]
fn virtual_plugin_handles_all_commands_verifies_exact_event_streams_and_rejects_bad_payloads() {
    let observed = Arc::new(Mutex::new(Vec::new()));
    let plugin = VirtualPlugin::new()
        .with_listener(Arc::new(RecordingListener {
            events: Arc::clone(&observed),
        }))
        .with_virtualizer(
            "feed",
            VirtualizerOptions::new(1_000, SizeEstimator::fixed(50.0))
                .with_viewport_size(250.0)
                .with_overscan(1),
        )
        .expect("register feed virtualizer");

    let controller = plugin.controller();
    assert_eq!(
        controller.register(
            "feed",
            VirtualizerOptions::new(10, SizeEstimator::fixed(20.0))
        ),
        Err(VirtualError::DuplicateId {
            id: "feed".to_string()
        })
    );
    assert_eq!(
        controller.register(
            "   ",
            VirtualizerOptions::new(10, SizeEstimator::fixed(20.0))
        ),
        Err(VirtualError::EmptyId)
    );
    assert_eq!(
        controller.virtual_items("missing"),
        Err(VirtualError::UnknownId {
            id: "missing".to_string()
        })
    );

    let mut host = AppLifecycle::with_target_and_capacity(
        "VirtualApp",
        "dev.draki.virtual",
        EngineKind::Gpui,
        TargetPlatform::Wasm,
        64,
    );
    let rx = host.command_receiver();
    host.register_plugin(plugin)
        .expect("virtual plugin supports ALL_TARGETS including WASM");
    host.boot().expect("boot succeeds");

    // 1. scroll_to_index via newline-delimited format (emitted by Draki pluginEffect)
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "scroll_to_index",
        "feed\n40\nstart\nsmooth",
    )));
    assert_eq!(controller.scroll_offset("feed").unwrap(), 2_000.0);

    // 2. measure_item before viewport via JSON payload
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "measure_item",
        r#"{"id":"feed","index":5,"size":110.0}"#,
    )));
    assert_eq!(controller.scroll_offset("feed").unwrap(), 2_060.0);
    assert_eq!(controller.total_size("feed").unwrap(), 50_060.0);

    // 3. scroll_to_offset via JSON
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "scroll_to_offset",
        r#"{"id":"feed","offset":500.0,"align":"start","behavior":"auto"}"#,
    )));
    assert_eq!(controller.scroll_offset("feed").unwrap(), 500.0);

    // 4. set_offset via newline format
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_offset",
        "feed\n1000\ntrue",
    )));
    assert_eq!(controller.scroll_offset("feed").unwrap(), 1_000.0);

    // 5. set_viewport via JSON alias `viewport_size`
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_viewport",
        r#"{"id":"feed","viewport_size":500.0}"#,
    )));
    assert_eq!(controller.viewport_size("feed").unwrap(), 500.0);

    // 6. set_count via JSON
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_count",
        r#"{"id":"feed","count":100}"#,
    )));
    assert_eq!(controller.total_size("feed").unwrap(), 5_060.0);

    // 7. reset_measurements via plain ID (1-arg pluginEffect)
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "reset_measurements",
        "feed",
    )));
    assert_eq!(controller.total_size("feed").unwrap(), 5_000.0);

    let expected_events = vec![
        VirtualEvent::ScrollRequested {
            id: "feed".to_string(),
            target: ScrollTarget {
                offset: 2_000.0,
                align: ScrollAlignment::Start,
                behavior: ScrollBehavior::Smooth,
            },
            index: Some(40),
        },
        VirtualEvent::RangeChanged {
            id: "feed".to_string(),
            range: Some(VirtualRange {
                start_index: 40,
                end_index: 44,
                overscan: 1,
                count: 1_000,
            }),
            total_size: 50_000.0,
        },
        VirtualEvent::ItemMeasured {
            id: "feed".to_string(),
            index: 5,
            size: 110.0,
            adjustment: Some(ScrollAdjustment {
                index: 5,
                delta: 60.0,
                size_delta: 60.0,
                previous_offset: 2_000.0,
                new_offset: 2_060.0,
            }),
            total_size: 50_060.0,
        },
        VirtualEvent::ScrollRequested {
            id: "feed".to_string(),
            target: ScrollTarget {
                offset: 500.0,
                align: ScrollAlignment::Start,
                behavior: ScrollBehavior::Auto,
            },
            index: None,
        },
        VirtualEvent::RangeChanged {
            id: "feed".to_string(),
            range: Some(VirtualRange {
                start_index: 8,
                end_index: 13,
                overscan: 1,
                count: 1_000,
            }),
            total_size: 50_060.0,
        },
        VirtualEvent::RangeChanged {
            id: "feed".to_string(),
            range: Some(VirtualRange {
                start_index: 18,
                end_index: 23,
                overscan: 1,
                count: 1_000,
            }),
            total_size: 50_060.0,
        },
        VirtualEvent::RangeChanged {
            id: "feed".to_string(),
            range: Some(VirtualRange {
                start_index: 18,
                end_index: 28,
                overscan: 1,
                count: 1_000,
            }),
            total_size: 50_060.0,
        },
        VirtualEvent::RangeChanged {
            id: "feed".to_string(),
            range: Some(VirtualRange {
                start_index: 18,
                end_index: 28,
                overscan: 1,
                count: 100,
            }),
            total_size: 5_060.0,
        },
        VirtualEvent::RangeChanged {
            id: "feed".to_string(),
            range: Some(VirtualRange {
                start_index: 20,
                end_index: 29,
                overscan: 1,
                count: 100,
            }),
            total_size: 5_000.0,
        },
    ];

    assert_eq!(
        *observed.lock().expect("events mutex poisoned"),
        expected_events
    );
    let channel_events: Vec<VirtualEvent> = rx
        .try_iter()
        .map(|cmd| match cmd {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                let decoded: VirtualEvent =
                    serde_json::from_str(&pe.payload).expect("valid VirtualEvent JSON");
                assert_eq!(pe.kind, decoded.event_kind());
                decoded
            }
            other => panic!("unexpected non-plugin command: {other:?}"),
        })
        .collect();
    assert_eq!(channel_events, expected_events);

    // Re-dispatching emitted events or events for another plugin produces zero commands/events.
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "range_changed",
        r#"{"kind":"range_changed","id":"feed","range":null,"total_size":5000.0}"#,
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        "other-plugin",
        "scroll_to_index",
        "bad",
    )));
    assert_eq!(
        observed.lock().expect("events mutex poisoned").len(),
        expected_events.len()
    );
    assert!(rx.try_recv().is_err());

    // Malformed payloads and unknown IDs emit structured JSON diagnostic errors.
    let bad_cases = [
        (
            "scroll_to_index",
            "ghost\n5",
            "unknown virtualizer id `ghost`",
        ),
        ("scroll_to_index", "{not-json", "invalid payload"),
        ("scroll_to_index", "feed\nnotanumber", "invalid index"),
        ("scroll_to_index", "feed\n2\ninvalid_align", "invalid align"),
        (
            "scroll_to_offset",
            "feed\n10\nstart\ninvalid_behavior",
            "invalid behavior",
        ),
        ("set_offset", "feed\n10\nnot_a_bool", "invalid bool"),
        ("measure_item", "feed\n1", "expected JSON"),
        ("set_viewport", "feed", "expected JSON"),
        (
            "set_count",
            r#"{"id":"   ","count":5}"#,
            "must not be empty",
        ),
        ("reset_measurements", "   ", "must not be empty"),
    ];
    for (kind, payload, expected_substr) in bad_cases {
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            kind,
            payload,
        )));
        match rx.try_recv().expect("diagnostic error command emitted") {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, "error");
                let json: serde_json::Value =
                    serde_json::from_str(&pe.payload).expect("valid JSON error payload");
                assert_eq!(json["command"], kind);
                let msg = json["message"].as_str().expect("string message");
                assert!(
                    msg.contains(expected_substr),
                    "expected `{expected_substr}` in `{msg}` for ({kind}, {payload})"
                );
            }
            other => panic!("expected error command for ({kind}, {payload}), got {other:?}"),
        }
    }
    assert!(rx.try_recv().is_err());

    // Exercise Null Object DummyVirtualEventListener with actual event dispatch + unregister.
    let mut dummy_host = AppLifecycle::with_target_and_capacity(
        "DummyApp",
        "dev.draki.dummy",
        EngineKind::Iced,
        TargetPlatform::Macos,
        8,
    );
    let dummy_rx = dummy_host.command_receiver();
    let dummy_plugin = VirtualPlugin::new()
        .with_listener(Arc::new(DummyVirtualEventListener))
        .with_virtualizer(
            "list",
            VirtualizerOptions::new(10, SizeEstimator::fixed(30.0)).with_viewport_size(90.0),
        )
        .unwrap();
    let dummy_ctrl = dummy_plugin.controller();
    dummy_host.register_plugin(dummy_plugin).unwrap();
    dummy_host.boot().unwrap();

    dummy_host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "scroll_to_index",
        "list\n5\nstart\nauto",
    )));
    assert_eq!(dummy_ctrl.scroll_offset("list").unwrap(), 150.0);
    assert!(matches!(
        dummy_rx.try_recv().expect("scroll_requested emitted"),
        AppCommand::Plugin(pe) if pe.plugin == PLUGIN_NAME && pe.kind == "scroll_requested"
    ));

    dummy_ctrl.unregister("list").expect("unregister succeeds");
    assert!(!dummy_ctrl.contains("list"));
    assert_eq!(
        dummy_ctrl.unregister("list"),
        Err(VirtualError::UnknownId {
            id: "list".to_string()
        })
    );
}

#[test]
fn clamps_scroll_offset_syncs_viewport_and_verifies_all_newline_wire_and_controller_apis() {
    // Clamping across set_options (constant count, lanes 1 -> 4), set_viewport_size, measure(), measure_element.
    let mut v = Virtualizer::new(
        VirtualizerOptions::new(40, SizeEstimator::fixed(50.0)).with_viewport_size(200.0),
    )
    .unwrap();
    v.set_scroll_offset(1_800.0).unwrap();
    assert_eq!(v.scroll_offset(), 1_800.0);

    v.set_viewport_size(600.0).unwrap();
    assert_eq!(v.viewport_size(), 600.0);
    assert_eq!(v.scroll_offset(), 1_400.0);

    // set_options resets viewport_size cleanly even back to initial value (200.0) and clamps for lanes=4.
    v.set_options(
        VirtualizerOptions::new(40, SizeEstimator::fixed(50.0))
            .with_lanes(4)
            .with_viewport_size(200.0),
    )
    .unwrap();
    assert_eq!(v.viewport_size(), 200.0);
    assert_eq!(v.get_total_size(), 500.0);
    assert_eq!(v.scroll_offset(), 300.0);

    // Measure item larger (4-lane shortest-lane reflow expands total size to 550 -> max offset 350),
    // scroll to new bottom, then measure() resets and clamps back to 300.
    v.measure_element(0, 250.0).unwrap();
    assert_eq!(v.get_total_size(), 550.0);
    v.set_scroll_offset(350.0).unwrap();
    assert_eq!(v.scroll_offset(), 350.0);
    v.measure();
    assert_eq!(v.scroll_offset(), 300.0);

    // Direct controller APIs + all 7 newline wire commands + atomic invalid set_offset.
    let plugin = VirtualPlugin::new()
        .with_virtualizer(
            "wire-list",
            VirtualizerOptions::new(100, SizeEstimator::fixed(40.0)).with_viewport_size(200.0),
        )
        .unwrap();
    let ctrl = plugin.controller();
    assert_eq!(ctrl.ids(), vec!["wire-list".to_string()]);
    assert_eq!(ctrl.range("wire-list").unwrap().unwrap().start_index, 0);
    ctrl.set_offset("wire-list", 400.0).unwrap();
    assert_eq!(ctrl.scroll_offset("wire-list").unwrap(), 400.0);
    ctrl.set_viewport("wire-list", 240.0).unwrap();
    assert_eq!(ctrl.viewport_size("wire-list").unwrap(), 240.0);
    ctrl.set_count("wire-list", 80).unwrap();
    assert_eq!(ctrl.total_size("wire-list").unwrap(), 3_200.0);
    assert_eq!(
        ctrl.scroll_to_index("wire-list", 10, ScrollToOptions::start())
            .unwrap()
            .offset,
        400.0
    );
    assert_eq!(
        ctrl.scroll_to_offset("wire-list", 200.0, ScrollToOptions::start())
            .unwrap()
            .offset,
        200.0
    );
    ctrl.measure_item("wire-list", 2, 100.0).unwrap();
    assert_eq!(ctrl.total_size("wire-list").unwrap(), 3_260.0);
    ctrl.reset_measurements("wire-list").unwrap();
    assert_eq!(ctrl.total_size("wire-list").unwrap(), 3_200.0);

    let mut host = AppLifecycle::with_target_and_capacity(
        "WireApp",
        "dev.draki.wire",
        EngineKind::Iced,
        TargetPlatform::Linux,
        64,
    );
    let rx = host.command_receiver();
    host.register_plugin(plugin).unwrap();
    host.boot().unwrap();

    // Exercise the 4 newline formats (measure_item, scroll_to_offset, set_viewport, set_count) plus NaN/trailing rejection.
    for (kind, payload) in [
        ("scroll_to_offset", "wire-list\n600\nstart\nauto"),
        ("measure_item", "wire-list\n1\n90"),
        ("set_viewport", "wire-list\n300"),
        ("set_count", "wire-list\n50"),
    ] {
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            kind,
            payload,
        )));
    }
    assert_eq!(ctrl.scroll_offset("wire-list").unwrap(), 650.0);
    assert_eq!(ctrl.viewport_size("wire-list").unwrap(), 300.0);
    assert_eq!(ctrl.total_size("wire-list").unwrap(), 2_050.0);

    // Invalid set_offset with NaN must NOT mutate is_scrolling.
    assert!(!ctrl.is_scrolling("wire-list").unwrap());
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_offset",
        "wire-list\nNaN\ntrue",
    )));
    assert!(!ctrl.is_scrolling("wire-list").unwrap());

    // Non-finite scroll_to_offset and trailing extra newline fields must emit error.
    let _ = rx.try_iter().count();
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "scroll_to_offset",
        "wire-list\nNaN",
    )));
    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_count",
        "wire-list\n10\nextra",
    )));
    let err_count = rx
        .try_iter()
        .filter(|cmd| matches!(cmd, AppCommand::Plugin(pe) if pe.kind == "error"))
        .count();
    assert_eq!(err_count, 2);
}

#[test]
fn virtual_plugin_declares_all_engines_and_registers_on_web_engine() {
    use draki_runtime::{ALL_ENGINES, DrakiPlugin};

    let plugin = VirtualPlugin::new()
        .with_virtualizer(
            "web-feed",
            VirtualizerOptions::new(500, SizeEstimator::fixed(40.0)).with_viewport_size(200.0),
        )
        .unwrap();

    assert_eq!(plugin.supported_engines(), ALL_ENGINES);
    assert!(plugin.supported_engines().contains(&EngineKind::Gpui));
    assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
    assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

    let ctrl = plugin.controller();
    let mut host = AppLifecycle::with_target_and_capacity(
        "WasmVirtualApp",
        "dev.draki.wasmvirtual",
        EngineKind::Gpui,
        TargetPlatform::Wasm,
        16,
    );
    host.register_plugin(plugin)
        .expect("virtual plugin must support EngineKind::Gpui + TargetPlatform::Wasm");
    host.boot().unwrap();

    host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
        PLUGIN_NAME,
        "set_offset",
        "web-feed\n400\nfalse",
    )));
    assert_eq!(ctrl.scroll_offset("web-feed").unwrap(), 400.0);
}
