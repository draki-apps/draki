//! Pure-Rust unit & boundary tests for `compute_virtual_window` across single-lane, horizontal,
//! multi-lane, sticky-header, gap/padding, fractional-offset, and degenerate configurations.

use draki_plugin_virtual::{
    DEFAULT_ESTIMATE_SIZE, DEFAULT_VIEWPORT_SIZE, VirtualWindowConfig, compute_virtual_window,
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
    assert_eq!(sparse.lanes[0].items.iter().map(|i| i.index).collect::<Vec<_>>(), vec![0]);
    assert_eq!(sparse.lanes[1].items.iter().map(|i| i.index).collect::<Vec<_>>(), vec![1]);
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
    assert_eq!(ragged.lanes[0].items.iter().map(|i| i.index).collect::<Vec<_>>(), vec![0, 3]);
    assert_eq!(ragged.lanes[1].items.iter().map(|i| i.index).collect::<Vec<_>>(), vec![1, 4]);
    assert_eq!(ragged.lanes[2].items.iter().map(|i| i.index).collect::<Vec<_>>(), vec![2]);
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
    let expected_all: Vec<usize> = [0, 50].into_iter().chain(expected_flow.iter().copied()).collect();
    assert_eq!(
        slice.sticky_items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![0, 50]
    );
    assert_eq!(
        slice.lanes[0].items.iter().map(|i| i.index).collect::<Vec<_>>(),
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
        at_mid.sticky_items.iter().map(|i| i.index).collect::<Vec<_>>(),
        vec![0]
    );
    assert_eq!(
        at_mid.lanes[0].items.iter().map(|i| i.index).collect::<Vec<_>>(),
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
        at_top.lanes[0].items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (0..=10).collect::<Vec<_>>()
    );
    assert_eq!(
        at_top.items.iter().map(|i| i.index).collect::<Vec<_>>(),
        (0..=10).collect::<Vec<_>>()
    );
}
