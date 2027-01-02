//! Pure-Rust unit & boundary tests for `compute_virtual_window` across single-lane, horizontal,
//! multi-lane, sticky-header, gap/padding, fractional-offset, and degenerate configurations.

use std::collections::BTreeMap;

use draki_plugin_virtual::{
    DEFAULT_ESTIMATE_SIZE, DEFAULT_VIEWPORT_SIZE, VirtualScrollMetrics, VirtualWindowConfig,
    compute_virtual_window, should_update_virtual_window, visible_index_bounds,
};

#[test]
fn ten_thousand_item_list_renders_only_visible_window_with_exact_indices_and_spacers() {
    // 10,000 items * 40px = 400,000px total; 600px viewport fits 15 items + overscan 2.
    let top_cfg = VirtualWindowConfig::new(10_000, 40.0)
        .with_viewport_size(600.0)
        .with_overscan(2)
        .with_scroll_offset(0.0);
    let top = compute_virtual_window(&top_cfg);

    assert_eq!(top.total_size, 400_000.0);
    assert_eq!(
        top.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (0..=16).collect::<Vec<_>>()
    );
    assert_eq!(top.leading_spacer, 0.0);
    assert_eq!(top.trailing_spacer, 399_320.0);

    // Scroll into middle: offset 200,000px starts at index 5,000 -> visible 5000..=5014,
    // overscan 2 -> exact window 4998..=5016 (19 items).
    let mid = compute_virtual_window(&top_cfg.clone().with_scroll_offset(200_000.0));
    assert_eq!(mid.total_size, 400_000.0);
    assert_eq!(
        mid.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (4_998..=5_016).collect::<Vec<_>>()
    );
    assert_eq!(mid.leading_spacer, 199_920.0);
    assert_eq!(mid.trailing_spacer, 199_320.0);

    // Scroll past bottom clamps to max offset (399,400px) -> visible 9985..=9999,
    // overscan 2 -> exact window 9983..=9999 (17 items), trailing spacer 0.
    let end = compute_virtual_window(&top_cfg.with_scroll_offset(9_999_999.0));
    assert_eq!(
        end.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (9_983..=9_999).collect::<Vec<_>>()
    );
    assert_eq!(end.leading_spacer, 399_320.0);
    assert_eq!(end.trailing_spacer, 0.0);
}

#[test]
fn gap_and_padding_preserve_exact_indices_positions_and_spacers_at_top_mid_and_bottom() {
    let base_cfg = VirtualWindowConfig::new(500, 40.0)
        .with_viewport_size(300.0)
        .with_gap(10.0)
        .with_padding(20.0, 30.0)
        .with_overscan(1);

    // Stride = 50px; total = 20 + 499 * 50 + 40 + 30 = 25,040px.
    // Mid-list at offset 1,000px (viewport [1000, 1300)):
    // item i spans [20 + 50i, 60 + 50i] -> visible 19..=25, overscan 1 -> 18..=26.
    let mid = compute_virtual_window(&base_cfg.clone().with_scroll_offset(1_000.0));
    assert_eq!(mid.total_size, 25_040.0);
    assert_eq!(
        mid.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (18..=26).collect::<Vec<_>>()
    );
    assert_eq!(mid.items[0].start, 920.0);
    assert_eq!(mid.items.last().unwrap().end, 1_360.0);
    assert_eq!(mid.leading_spacer, 920.0);
    assert_eq!(mid.trailing_spacer, 23_680.0);

    // At scroll_offset 0: leading_spacer equals padding_start (20px).
    let top = compute_virtual_window(&base_cfg.clone().with_scroll_offset(0.0));
    assert_eq!(
        top.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (0..=6).collect::<Vec<_>>()
    );
    assert_eq!(top.leading_spacer, 20.0);
    assert_eq!(top.trailing_spacer, 24_680.0);

    // At max scroll offset: trailing_spacer equals padding_end (30px).
    let bottom = compute_virtual_window(&base_cfg.with_scroll_offset(f32::MAX));
    assert_eq!(
        bottom.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (493..=499).collect::<Vec<_>>()
    );
    assert_eq!(bottom.leading_spacer, 24_670.0);
    assert_eq!(bottom.trailing_spacer, 30.0);
}

#[test]
fn fractional_scroll_offsets_and_horizontal_and_short_lists_match_exact_boundaries() {
    let base = VirtualWindowConfig::new(100, 40.0)
        .with_viewport_size(120.0)
        .with_overscan(0);

    // 39.9px intersects item 0 [0, 40) through item 3 [120, 160) since 39.9 + 120 = 159.9 > 120.
    let before = compute_virtual_window(&base.clone().with_scroll_offset(39.9));
    assert_eq!(
        before.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(before.leading_spacer, 0.0);
    assert_eq!(before.trailing_spacer, 3_840.0);

    // Exactly 40.0px excludes item 0 [0, 40) and covers [40, 160) => 1, 2, 3.
    let exact = compute_virtual_window(&base.clone().with_scroll_offset(40.0));
    assert_eq!(
        exact.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(exact.leading_spacer, 40.0);
    assert_eq!(exact.trailing_spacer, 3_840.0);

    // 40.1px intersects [40.1, 160.1) => 1, 2, 3, 4.
    let after = compute_virtual_window(&base.with_scroll_offset(40.1));
    assert_eq!(
        after.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert_eq!(after.leading_spacer, 40.0);
    assert_eq!(after.trailing_spacer, 3_800.0);

    // Horizontal mode computes exact horizontal slice and spacers.
    let horizontal = compute_virtual_window(
        &VirtualWindowConfig::new(1_000, 100.0)
            .with_viewport_size(500.0)
            .with_overscan(1)
            .with_horizontal(true)
            .with_scroll_offset(2_000.0),
    );
    assert_eq!(horizontal.total_size, 100_000.0);
    assert_eq!(
        horizontal.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (19..=25).collect::<Vec<_>>()
    );
    assert_eq!(horizontal.leading_spacer, 1_900.0);
    assert_eq!(horizontal.trailing_spacer, 97_400.0);

    // Single-item and short list (total_size < viewport_size) mount all items with zero spacers.
    let single = compute_virtual_window(
        &VirtualWindowConfig::new(1, 40.0)
            .with_viewport_size(600.0)
            .with_scroll_offset(500.0),
    );
    assert_eq!(
        single.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![0]
    );
    assert_eq!(single.total_size, 40.0);
    assert_eq!(single.leading_spacer, 0.0);
    assert_eq!(single.trailing_spacer, 0.0);
}

#[test]
fn edge_cases_zero_count_and_non_finite_or_negative_options_sanitize_cleanly() {
    // count == 0 preserves padding on top-level and every lane, ignoring sticky_indices.
    let empty_cfg = VirtualWindowConfig::new(0, 40.0)
        .with_padding(12.0, 18.0)
        .with_lanes(3)
        .with_sticky_indices(vec![0, 5]);
    let empty = compute_virtual_window(&empty_cfg);
    assert!(empty.is_empty());
    assert!(empty.sticky_items.is_empty());
    assert_eq!(empty.total_size, 30.0);
    assert_eq!(empty.leading_spacer, 12.0);
    assert_eq!(empty.trailing_spacer, 18.0);
    assert_eq!(empty.lanes.len(), 3);
    for (lane_idx, lane) in empty.lanes.iter().enumerate() {
        assert_eq!(lane.lane, lane_idx);
        assert!(lane.items.is_empty());
        assert_eq!(lane.leading_spacer, 12.0);
        assert_eq!(lane.trailing_spacer, 18.0);
    }

    // Invalid estimate_size, viewport_size, gap, paddings, lanes, and negative scroll offset.
    let bad_cfg = VirtualWindowConfig {
        count: 10_000,
        estimate_size: -5.0,
        viewport_size: 0.0,
        scroll_offset: -250.0,
        overscan: 2,
        gap: f32::NAN,
        padding_start: -10.0,
        padding_end: f32::INFINITY,
        lanes: 0,
        horizontal: false,
        sticky_indices: Vec::new(),
        measured_sizes: BTreeMap::new(),
    };
    let slice = compute_virtual_window(&bad_cfg);
    let expected_visible = (DEFAULT_VIEWPORT_SIZE / DEFAULT_ESTIMATE_SIZE) as usize;
    assert_eq!(slice.total_size, 10_000.0 * DEFAULT_ESTIMATE_SIZE);
    assert_eq!(
        slice.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (0..=(expected_visible + 1)).collect::<Vec<_>>()
    );
    assert_eq!(slice.leading_spacer, 0.0);
    assert_eq!(
        slice.trailing_spacer,
        400_000.0 - ((expected_visible + 2) as f32) * DEFAULT_ESTIMATE_SIZE
    );
    assert_eq!(slice.lanes.len(), 1);

    // Non-finite estimate_size, viewport_size, and extreme scroll offsets.
    for bad_size in [0.0, -10.0, f32::NAN, f32::INFINITY] {
        let s = compute_virtual_window(&VirtualWindowConfig {
            estimate_size: bad_size,
            viewport_size: bad_size,
            ..VirtualWindowConfig::new(100, 40.0)
        });
        assert_eq!(s.total_size, 100.0 * DEFAULT_ESTIMATE_SIZE);
        assert_eq!(
            s.items.iter().map(|i| i.index).collect::<Vec<_>>(),
            (0..=16).collect::<Vec<_>>()
        );
    }

    for bad_start in [f32::NAN, f32::NEG_INFINITY, -1.0] {
        let s = compute_virtual_window(&VirtualWindowConfig {
            scroll_offset: bad_start,
            ..VirtualWindowConfig::new(100, 40.0)
        });
        assert_eq!(
            s.items.iter().map(|i| i.index).collect::<Vec<_>>(),
            (0..=16).collect::<Vec<_>>()
        );
        assert_eq!(s.leading_spacer, 0.0);
        assert_eq!(s.trailing_spacer, 4_000.0 - 17.0 * 40.0);
    }

    let inf_offset = compute_virtual_window(&VirtualWindowConfig {
        scroll_offset: f32::INFINITY,
        ..VirtualWindowConfig::new(100, 40.0)
    });
    assert_eq!(
        inf_offset.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (83..=99).collect::<Vec<_>>()
    );
    assert_eq!(inf_offset.leading_spacer, 83.0 * 40.0);
    assert_eq!(inf_offset.trailing_spacer, 0.0);
}

#[test]
fn multi_lane_grid_computes_exact_per_lane_indices_spacers_and_ragged_counts() {
    // 10,000 items across 4 lanes => 2,500 rows/lane, stride 108px, start pad 12px, end pad 20px.
    // Viewport [50_000, 50_600) intersects rows 462..=468; overscan 1 => rows 461..=469 (36 items).
    let cfg = VirtualWindowConfig::new(10_000, 100.0)
        .with_lanes(4)
        .with_gap(8.0)
        .with_padding(12.0, 20.0)
        .with_viewport_size(600.0)
        .with_overscan(1)
        .with_scroll_offset(50_000.0);
    let slice = compute_virtual_window(&cfg);

    assert_eq!(slice.total_size, 270_024.0);
    assert_eq!(slice.lanes.len(), 4);
    assert_eq!(
        slice.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (1_844..=1_879).collect::<Vec<_>>()
    );
    assert_eq!(slice.leading_spacer, 49_800.0);
    assert_eq!(slice.trailing_spacer, 219_260.0);

    for (lane_idx, lane) in slice.lanes.iter().enumerate() {
        assert_eq!(lane.lane, lane_idx);
        let expected_indices: Vec<usize> = (461..=469).map(|r| r * 4 + lane_idx).collect();
        assert_eq!(
            lane.items.iter().map(|i| i.index).collect::<Vec<_>>(),
            expected_indices
        );
        assert!(lane.items.iter().all(|item| item.lane == lane_idx));
        assert_eq!(lane.leading_spacer, 49_800.0);
        assert_eq!(lane.trailing_spacer, 219_260.0);
    }

    // count < lanes (2 items across 4 lanes): lanes 0 and 1 have 1 item; lanes 2 and 3 are empty.
    let sparse = compute_virtual_window(
        &VirtualWindowConfig::new(2, 80.0)
            .with_lanes(4)
            .with_padding(10.0, 15.0)
            .with_viewport_size(400.0),
    );
    assert_eq!(sparse.total_size, 105.0);
    assert_eq!(
        sparse.lanes[0]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![0]
    );
    assert_eq!(
        sparse.lanes[1]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(sparse.lanes[0].leading_spacer, 10.0);
    assert_eq!(sparse.lanes[0].trailing_spacer, 15.0);
    assert!(sparse.lanes[2].items.is_empty());
    assert!(sparse.lanes[3].items.is_empty());
    assert_eq!(sparse.lanes[2].leading_spacer, 0.0);
    assert_eq!(sparse.lanes[2].trailing_spacer, 0.0);

    // Ragged count % lanes != 0 (5 items across 3 lanes): lanes 0 & 1 have 2 items, lane 2 has 1 item.
    let ragged = compute_virtual_window(
        &VirtualWindowConfig::new(5, 50.0)
            .with_lanes(3)
            .with_gap(10.0)
            .with_viewport_size(400.0),
    );
    assert_eq!(ragged.total_size, 110.0);
    assert_eq!(
        ragged.lanes[0]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![0, 3]
    );
    assert_eq!(
        ragged.lanes[1]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![1, 4]
    );
    assert_eq!(
        ragged.lanes[2]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![2]
    );
    assert_eq!(ragged.lanes[0].trailing_spacer, 0.0);
    assert_eq!(ragged.lanes[2].trailing_spacer, 60.0);
}

#[test]
fn sticky_indices_pin_only_scrolled_past_headers_and_keep_items_consistent_with_flow() {
    // Unsorted, duplicate, and out-of-bounds sticky indices must normalize cleanly.
    let cfg = VirtualWindowConfig::new(10_000, 40.0)
        .with_viewport_size(400.0)
        .with_overscan(1)
        .with_sticky_indices(vec![50, 0, 50, 99_999])
        .with_scroll_offset(4_000.0); // visible 100..=109, flow overscan 99..=110
    let slice = compute_virtual_window(&cfg);

    let expected_flow: Vec<usize> = (99..=110).collect();
    let expected_all: Vec<usize> = [0, 50]
        .into_iter()
        .chain(expected_flow.iter().copied())
        .collect();
    assert_eq!(
        slice
            .sticky_items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![0, 50]
    );
    assert_eq!(
        slice.lanes[0]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        expected_flow
    );
    assert_eq!(
        slice.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        expected_all
    );
    assert_eq!(slice.leading_spacer, 3_960.0);
    assert_eq!(slice.trailing_spacer, 395_560.0);

    // When sticky index 50 is inside the flow window (offset 2,000px -> flow 49..=60),
    // only index 0 is pinned (index 50 stays in flow without duplication).
    let at_mid = compute_virtual_window(&cfg.clone().with_scroll_offset(2_000.0));
    assert_eq!(
        at_mid
            .sticky_items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![0]
    );
    assert_eq!(
        at_mid.lanes[0]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        (49..=60).collect::<Vec<_>>()
    );
    assert_eq!(
        at_mid.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        std::iter::once(0).chain(49..=60).collect::<Vec<_>>()
    );

    // At scroll offset 0, future sticky index 50 is NOT prematurely included in `items` or `sticky_items`.
    let at_top = compute_virtual_window(&cfg.with_scroll_offset(0.0));
    assert!(at_top.sticky_items.is_empty());
    assert_eq!(at_top.leading_spacer, 0.0);
    assert_eq!(
        at_top.lanes[0]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        (0..=10).collect::<Vec<_>>()
    );
    assert_eq!(
        at_top.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (0..=10).collect::<Vec<_>>()
    );
}

#[test]
fn measured_sizes_shift_total_size_spacers_and_visible_ranges_across_single_and_multi_lane() {
    // 1. Single-lane variable heights with gap and padding.
    // 100 items, estimate 40px, gap 10px, padding (20, 30):
    // Measured: item 0 = 120px, item 1 = 80px, item 2 = 200px (deltas +80, +40, +160 = +280px).
    // Base total = 20 + 99 * 50 + 40 + 30 = 5,040px => variable total = 5,320px.
    // Item positions:
    //   0: [20, 140] (size 120)
    //   1: [150, 230] (size 80)
    //   2: [240, 440] (size 200)
    //   3: [450, 490] (size 40)
    //   4: [500, 540] (size 40)
    let mut map = BTreeMap::new();
    map.insert(0, 120.0);
    map.insert(1, 80.0);
    map.insert(2, 200.0);

    let via_map = VirtualWindowConfig::new(100, 40.0)
        .with_viewport_size(300.0)
        .with_gap(10.0)
        .with_padding(20.0, 30.0)
        .with_overscan(0)
        .with_measured_sizes(map);

    let via_single = VirtualWindowConfig::new(100, 40.0)
        .with_viewport_size(300.0)
        .with_gap(10.0)
        .with_padding(20.0, 30.0)
        .with_overscan(0)
        .with_measured_size(0, 120.0)
        .with_measured_size(1, 60.0)
        .with_measured_size(1, 80.0) // overrides previous measurement for index 1
        .with_measured_size(2, 200.0);
    assert_eq!(via_map, via_single);

    // At offset 0, viewport [0, 300) intersects items 0 [20,140], 1 [150,230], 2 [240,440].
    let top = compute_virtual_window(&via_map);
    assert_eq!(top.total_size, 5_320.0);
    assert_eq!(
        top.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(top.items[0].start, 20.0);
    assert_eq!(top.items[0].size, 120.0);
    assert_eq!(top.items[1].start, 150.0);
    assert_eq!(top.items[1].size, 80.0);
    assert_eq!(top.items[2].start, 240.0);
    assert_eq!(top.items[2].end, 440.0);
    assert_eq!(top.leading_spacer, 20.0);
    assert_eq!(top.trailing_spacer, 5_320.0 - 440.0);

    // At offset 240, viewport [240, 540) intersects items 2 [240,440], 3 [450,490], 4 [500,540].
    let mid = compute_virtual_window(&via_map.clone().with_scroll_offset(240.0));
    assert_eq!(mid.total_size, 5_320.0);
    assert_eq!(
        mid.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![2, 3, 4]
    );
    assert_eq!(mid.leading_spacer, 240.0);
    assert_eq!(mid.trailing_spacer, 5_320.0 - 540.0);

    // Measured sizes smaller than estimate_size shrink total_size and clamp bottom scroll with overscan.
    let compact_cfg = VirtualWindowConfig::new(20, 40.0)
        .with_viewport_size(100.0)
        .with_overscan(1)
        .with_scroll_offset(9_999.0)
        .with_measured_size(17, 10.0)
        .with_measured_size(18, 10.0)
        .with_measured_size(19, 10.0);
    // Total = 17 * 40 + 3 * 10 = 710px; clamped viewport [610, 710) -> visible 15..=19, overscan 1 -> 14..=19.
    let compact = compute_virtual_window(&compact_cfg);
    assert_eq!(compact.total_size, 710.0);
    assert_eq!(
        compact.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![14, 15, 16, 17, 18, 19]
    );
    assert_eq!(compact.leading_spacer, 560.0);
    assert_eq!(compact.trailing_spacer, 0.0);

    // 2. Multi-lane masonry variable heights:
    // 6 items, 2 lanes, estimate 50px, gap 10px, measured {0: 140, 1: 40}:
    //   lane 0: item 0 [0,140], item 4 [150,200]
    //   lane 1: item 1 [0,40], item 2 [50,100], item 3 [110,160], item 5 [170,220]
    // Total size = 220px. At offset 150, viewport [150, 210), overscan 0:
    //   lane 0 -> [4] (lead 150, trail 20)
    //   lane 1 -> [3, 5] (lead 110, trail 0)
    let masonry_cfg = VirtualWindowConfig::new(6, 50.0)
        .with_lanes(2)
        .with_gap(10.0)
        .with_viewport_size(60.0)
        .with_overscan(0)
        .with_scroll_offset(150.0)
        .with_measured_size(0, 140.0)
        .with_measured_size(1, 40.0);
    let masonry = compute_virtual_window(&masonry_cfg);
    assert_eq!(masonry.total_size, 220.0);
    assert_eq!(
        masonry.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![3, 4, 5]
    );
    assert_eq!(
        masonry.lanes[0]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![4]
    );
    assert_eq!(masonry.lanes[0].leading_spacer, 150.0);
    assert_eq!(masonry.lanes[0].trailing_spacer, 20.0);
    assert_eq!(
        masonry.lanes[1]
            .items
            .iter()
            .map(|i| i.index)
            .collect::<Vec<_>>(),
        vec![3, 5]
    );
    assert_eq!(masonry.lanes[1].leading_spacer, 110.0);
    assert_eq!(masonry.lanes[1].trailing_spacer, 0.0);
    assert_eq!(masonry.leading_spacer, 110.0);
    assert_eq!(masonry.trailing_spacer, 0.0);

    // 3. Invalid measurements (<= 0, NaN, +/-inf, out-of-range) are ignored cleanly.
    let baseline = compute_virtual_window(
        &VirtualWindowConfig::new(10, 40.0)
            .with_viewport_size(120.0)
            .with_overscan(0),
    );
    let all_invalid = compute_virtual_window(
        &VirtualWindowConfig::new(10, 40.0)
            .with_viewport_size(120.0)
            .with_overscan(0)
            .with_measured_size(0, 0.0)
            .with_measured_size(1, -25.0)
            .with_measured_size(2, f32::NAN)
            .with_measured_size(3, f32::INFINITY)
            .with_measured_size(4, f32::NEG_INFINITY)
            .with_measured_size(10, 500.0)
            .with_measured_size(999, 300.0),
    );
    assert_eq!(all_invalid, baseline);

    // Mixed valid + invalid: only the valid in-range measurement applies.
    let mixed = compute_virtual_window(
        &VirtualWindowConfig::new(10, 40.0)
            .with_viewport_size(120.0)
            .with_overscan(0)
            .with_measured_size(0, 100.0)
            .with_measured_size(1, -10.0)
            .with_measured_size(2, f32::NAN)
            .with_measured_size(50, 200.0),
    );
    assert_eq!(mixed.total_size, 460.0);
    assert_eq!(
        mixed.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(mixed.items[0].size, 100.0);
    assert_eq!(mixed.items[1].start, 100.0);
    assert_eq!(mixed.items[1].size, 40.0);

    // 4. Serde round-trip and backwards-compatible deserialization without `measured_sizes`.
    let encoded = serde_json::to_string(&via_map).expect("serialize config with measured_sizes");
    let decoded: VirtualWindowConfig =
        serde_json::from_str(&encoded).expect("deserialize config with measured_sizes");
    assert_eq!(decoded, via_map);

    let legacy_json = r#"{
        "count": 10,
        "estimate_size": 40.0,
        "viewport_size": 200.0,
        "scroll_offset": 0.0,
        "overscan": 1,
        "gap": 0.0,
        "padding_start": 0.0,
        "padding_end": 0.0,
        "lanes": 1,
        "horizontal": false,
        "sticky_indices": []
    }"#;
    let legacy: VirtualWindowConfig =
        serde_json::from_str(legacy_json).expect("deserialize legacy config");
    assert!(legacy.measured_sizes.is_empty());

    let metrics = VirtualScrollMetrics {
        offset: 128.5,
        viewport: 640.0,
    };
    let metrics_json = serde_json::to_string(&metrics).expect("serialize metrics");
    let metrics_back: VirtualScrollMetrics =
        serde_json::from_str(&metrics_json).expect("deserialize metrics");
    assert_eq!(metrics_back, metrics);
}

#[test]
fn visible_index_bounds_and_should_update_virtual_window_throttling() {
    // Empty config returns None for bounds.
    let empty_cfg = VirtualWindowConfig::new(0, 40.0);
    assert_eq!(visible_index_bounds(&empty_cfg), None);
    assert!(!should_update_virtual_window(
        &empty_cfg, 0.0, 600.0, 50.0, 600.0
    ));
    // Initial viewport measurement still signals an update even when empty.
    assert!(should_update_virtual_window(
        &empty_cfg, 0.0, 0.0, 0.0, 600.0
    ));

    // Standard list: 1,000 items * 40px, viewport 120px, overscan 0.
    let cfg = VirtualWindowConfig::new(1_000, 40.0)
        .with_viewport_size(120.0)
        .with_overscan(0);
    assert_eq!(visible_index_bounds(&cfg), Some((0, 2)));
    assert_eq!(
        visible_index_bounds(&cfg.clone().with_scroll_offset(40.1)),
        Some((1, 4))
    );

    // Intra-row pixel jitter within [40.1, 79.9) keeps exact window (1, 4) -> false.
    assert!(!should_update_virtual_window(
        &cfg, 41.0, 120.0, 55.5, 120.0
    ));
    assert!(!should_update_virtual_window(
        &cfg, 41.0, 120.0, 79.5, 120.0
    ));
    // Sub-pixel viewport jitter (< 1px) keeping same window -> false,
    // while < 1px resize crossing an item boundary ([1, 2, 3] -> [1, 2, 3, 4]) -> true.
    assert!(!should_update_virtual_window(
        &cfg, 45.0, 120.0, 46.0, 120.4
    ));
    assert!(should_update_virtual_window(&cfg, 40.0, 120.0, 40.0, 120.4));

    // Crossing an item boundary -> true.
    assert!(should_update_virtual_window(&cfg, 39.9, 120.0, 40.0, 120.0));
    assert!(should_update_virtual_window(&cfg, 40.0, 120.0, 40.1, 120.0));

    // Viewport transitions: initial measurement (<= 0 -> > 0), collapse (120 -> 0), and >= 1px resize -> true.
    assert!(should_update_virtual_window(&cfg, 0.0, 0.0, 0.0, 600.0));
    assert!(should_update_virtual_window(&cfg, 0.0, -10.0, 0.0, 0.5));
    assert!(should_update_virtual_window(
        &cfg,
        0.0,
        f32::NAN,
        0.0,
        300.0
    ));
    assert!(should_update_virtual_window(&cfg, 50.0, 120.0, 50.0, 121.0));
    assert!(should_update_virtual_window(&cfg, 50.0, 120.0, 50.0, 119.0));
    assert!(should_update_virtual_window(&cfg, 50.0, 120.0, 50.0, 0.0));
    assert!(!should_update_virtual_window(&cfg, 0.0, 0.0, 0.0, -5.0));

    // Clamped negative / overflow scroll jitter -> false.
    assert!(!should_update_virtual_window(
        &cfg, -20.0, 120.0, -2.0, 120.0
    ));
    assert!(!should_update_virtual_window(
        &cfg, 999_000.0, 120.0, 999_500.0, 120.0
    ));

    // Variable-height tall item: 200px tall row allows large intra-item scroll without rebuild.
    let var_cfg = VirtualWindowConfig::new(100, 40.0)
        .with_viewport_size(100.0)
        .with_overscan(0)
        .with_measured_size(0, 200.0);
    // Viewport [10, 110) and [90, 190) are both entirely inside item 0 [0, 200).
    assert_eq!(
        visible_index_bounds(&var_cfg.clone().with_scroll_offset(10.0)),
        Some((0, 0))
    );
    assert!(!should_update_virtual_window(
        &var_cfg, 10.0, 100.0, 90.0, 100.0
    ));
    // Viewport [105, 205) crosses into item 1 [200, 240) -> true.
    assert!(should_update_virtual_window(
        &var_cfg, 90.0, 100.0, 105.0, 100.0
    ));

    // Sticky headers: flow bounds exclude pinned header 0, sticky transition triggers update,
    // and leading flow exit while sticky 0 stays pinned STILL triggers update.
    let sticky_cfg = VirtualWindowConfig::new(100, 40.0)
        .with_viewport_size(120.0)
        .with_overscan(0)
        .with_sticky_indices(vec![0]);
    assert_eq!(
        visible_index_bounds(&sticky_cfg.clone().with_scroll_offset(160.0)),
        Some((4, 6))
    );
    // At offset 10 -> 20, both have flow 0..=3 and sticky [] -> false.
    assert!(!should_update_virtual_window(
        &sticky_cfg,
        10.0,
        120.0,
        20.0,
        120.0
    ));
    // At offset 20 -> 40, item 0 becomes pinned sticky -> true.
    assert!(should_update_virtual_window(
        &sticky_cfg,
        20.0,
        120.0,
        40.0,
        120.0
    ));
    // While sticky [0] stays pinned: 125 -> 130 keeps flow 3..=6 -> false.
    assert!(!should_update_virtual_window(
        &sticky_cfg,
        125.0,
        120.0,
        130.0,
        120.0
    ));
    // While sticky [0] stays pinned: 159 (flow 3..=6) -> 160 (flow 4..=6) drops item 3 -> true!
    assert!(should_update_virtual_window(
        &sticky_cfg,
        159.0,
        120.0,
        160.0,
        120.0
    ));

    // Multi-lane masonry:
    // - 99 -> 100 drops interior item 2 in lane 1 while visible_index_bounds stays Some((0, 4)).
    // - 155 -> 160 drops item 3 in lane 1 while global max index remains 5.
    let masonry_cfg = VirtualWindowConfig::new(6, 50.0)
        .with_lanes(2)
        .with_gap(10.0)
        .with_viewport_size(60.0)
        .with_overscan(0)
        .with_measured_size(0, 140.0)
        .with_measured_size(1, 40.0);
    assert_eq!(
        visible_index_bounds(&masonry_cfg.clone().with_scroll_offset(99.0)),
        Some((0, 4))
    );
    assert_eq!(
        visible_index_bounds(&masonry_cfg.clone().with_scroll_offset(100.0)),
        Some((0, 4))
    );
    assert!(should_update_virtual_window(
        &masonry_cfg,
        99.0,
        60.0,
        100.0,
        60.0
    ));
    assert!(!should_update_virtual_window(
        &masonry_cfg,
        150.0,
        60.0,
        155.0,
        60.0
    ));
    assert!(should_update_virtual_window(
        &masonry_cfg,
        155.0,
        60.0,
        160.0,
        60.0
    ));
}

#[test]
fn virtual_item_size_cache_deduplicates_half_pixel_deltas_and_applies_to_config() {
    use std::collections::BTreeMap;

    use draki_plugin_virtual::{
        ITEM_MEASURE_EPSILON, VirtualItemMeasurement, VirtualItemSizeCache, apply_item_measurement,
    };

    assert_eq!(ITEM_MEASURE_EPSILON, 0.5);

    let mut cache = VirtualItemSizeCache::new();
    assert!(cache.is_empty());
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.get(0), None);

    // Reject invalid non-finite or non-positive sizes.
    assert!(!cache.record(0, 0.0));
    assert!(!cache.record(0, -10.0));
    assert!(!cache.record(0, f32::NAN));
    assert!(!cache.record(0, f32::INFINITY));
    assert!(cache.is_empty());

    // First valid measurement records and returns true.
    assert!(cache.record(2, 84.0));
    assert_eq!(cache.get(2), Some(84.0));
    assert_eq!(cache.len(), 1);

    // Sub-0.5px jitter does NOT trigger updates (prevents ResizeObserver / prepaint loops).
    assert!(!cache.record(2, 84.0));
    assert!(!cache.record(2, 84.49));
    assert!(!cache.record(2, 83.51));
    assert_eq!(cache.get(2), Some(84.0));

    // Delta >= 0.5px records and returns true.
    assert!(cache.record(2, 84.5));
    assert_eq!(cache.get(2), Some(84.5));
    assert!(cache.record(5, 120.0));
    assert!(cache.record(9, 60.0));

    let snap = cache.snapshot();
    assert_eq!(snap.get(&2), Some(&84.5));
    assert_eq!(snap.get(&5), Some(&120.0));
    assert_eq!(snap.get(&9), Some(&60.0));
    assert_eq!(cache.as_map(), &snap);

    // `retain_in_bounds` drops stale entries when item count shrinks.
    cache.retain_in_bounds(6);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.get(9), None);

    // `apply_to_config` overlays cached measurements onto `VirtualWindowConfig`.
    let cfg = cache.apply_to_config(
        VirtualWindowConfig::new(10, 40.0)
            .with_viewport_size(300.0)
            .with_measured_size(0, 50.0)
            .with_measured_size(2, 40.0),
    );
    assert_eq!(cfg.measured_sizes.get(&0), Some(&50.0));
    assert_eq!(cfg.measured_sizes.get(&2), Some(&84.5));
    assert_eq!(cfg.measured_sizes.get(&5), Some(&120.0));

    // Standalone `apply_item_measurement` and `VirtualItemMeasurement`.
    let mut map = BTreeMap::new();
    let m = VirtualItemMeasurement {
        index: 3,
        size: 72.0,
    };
    assert!(apply_item_measurement(&mut map, m.index, m.size));
    assert!(!apply_item_measurement(&mut map, m.index, 72.4));
    assert!(apply_item_measurement(&mut map, m.index, 72.5));
    assert_eq!(map.get(&3), Some(&72.5));

    // `from_map` filters out non-positive/non-finite entries; `remove` and `clear` work.
    let mut dirty = BTreeMap::new();
    dirty.insert(0, 44.0);
    dirty.insert(1, 0.0);
    dirty.insert(2, f32::NAN);
    let mut seeded = VirtualItemSizeCache::from_map(dirty);
    assert_eq!(seeded.len(), 1);
    assert_eq!(seeded.remove(0), Some(44.0));
    assert!(seeded.is_empty());
    seeded.record(1, 55.0);
    seeded.clear();
    assert!(seeded.is_empty());
}
