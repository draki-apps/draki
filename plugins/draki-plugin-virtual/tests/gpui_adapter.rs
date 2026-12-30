//! Integration tests for the GPUI 0.3 virtual list, grid, table, and uniform-list adapters.

use draki_plugin_virtual::VirtualWindowConfig;
use draki_plugin_virtual::gpui::{
    scroll_offset_from_handle, set_scroll_handle_offset, virtual_grid, virtual_list,
    virtual_list_uniform, virtual_table,
};
use gpui::{
    Div, Element as _, ElementId, FlexDirection, IntoElement as _, Overflow, ParentElement as _,
    ScrollHandle, Stateful, Styled as _, UniformList, UniformListScrollHandle, div, point, px,
};

#[test]
fn gpui_virtual_list_windows_10k_items_verifies_scroll_handle_precedence_and_element_styles() {
    let items: Vec<String> = (0..10_000).map(|i| format!("Row #{i}")).collect();
    let scroll_handle = ScrollHandle::new();

    // Initial render at offset 0 with stale cfg.count=0 -> syncs count to 10,000, renders 0..=16.
    let mut top_indices = Vec::new();
    let mut top_el = virtual_list(
        "orders-list",
        &scroll_handle,
        &items,
        VirtualWindowConfig::new(0, 40.0)
            .with_viewport_size(600.0)
            .with_overscan(2),
        |item, idx| {
            assert_eq!(item, &items[idx]);
            top_indices.push(idx);
            div().child(item.clone()).into_any_element()
        },
    );
    assert_eq!(top_indices, (0..=16).collect::<Vec<_>>());

    // Downcast returned AnyElement to verify ID, vertical scroll overflow, and column flex direction.
    let top_stateful = top_el
        .downcast_mut::<Stateful<Div>>()
        .expect("non-sticky virtual_list returns Stateful<Div>");
    assert_eq!(top_stateful.id(), Some(ElementId::from("orders-list")));
    assert_eq!(top_stateful.style().overflow.y, Some(Overflow::Scroll));
    assert_eq!(top_stateful.style().overflow.x, None);
    assert_eq!(
        top_stateful.style().flex_direction,
        Some(FlexDirection::Column)
    );

    // Live ScrollHandle offset overrides cfg.scroll_offset (even when cfg.scroll_offset != 0).
    set_scroll_handle_offset(&scroll_handle, 200_000.0, false);
    assert_eq!(scroll_offset_from_handle(&scroll_handle, false), 200_000.0);

    let mut scrolled_indices = Vec::new();
    let _mid_el = virtual_list(
        "orders-list",
        &scroll_handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(600.0)
            .with_overscan(2)
            .with_scroll_offset(400.0), // live handle offset 200,000px must take precedence
        |item, idx| {
            assert_eq!(item, &items[idx]);
            scrolled_indices.push(idx);
            div().child(item.clone()).into_any_element()
        },
    );
    assert_eq!(scrolled_indices, (4_998..=5_016).collect::<Vec<_>>());

    // Unmeasured fresh ScrollHandle at 0 honors initial cfg.scroll_offset before first layout.
    let fresh_handle = ScrollHandle::new();
    let mut initial_cfg_indices = Vec::new();
    let _initial_cfg_el = virtual_list(
        "orders-list-initial",
        &fresh_handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(600.0)
            .with_overscan(2)
            .with_scroll_offset(400.0),
        |item, idx| {
            assert_eq!(item, &items[idx]);
            initial_cfg_indices.push(idx);
            div().child(item.clone()).into_any_element()
        },
    );
    assert_eq!(initial_cfg_indices, (8..=26).collect::<Vec<_>>());

    // Scroll back to 0 -> renders top slice again.
    set_scroll_handle_offset(&scroll_handle, 0.0, false);
    let mut reset_indices = Vec::new();
    let _reset_el = virtual_list(
        "orders-list",
        &scroll_handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(600.0)
            .with_overscan(2),
        |item, idx| {
            assert_eq!(item, &items[idx]);
            reset_indices.push(idx);
            div().child(item.clone()).into_any_element()
        },
    );
    assert_eq!(reset_indices, (0..=16).collect::<Vec<_>>());
}

#[test]
fn gpui_virtual_list_horizontal_sticky_grid_table_and_uniform_list_structure() {
    let items: Vec<usize> = (0..10_000).collect();

    // Horizontal mode: verifies overflow_x_scroll and FlexDirection::Row on Stateful<Div>.
    let h_handle = ScrollHandle::new();
    set_scroll_handle_offset(&h_handle, 2_000.0, true);
    assert_eq!(scroll_offset_from_handle(&h_handle, true), 2_000.0);
    let mut h_indices = Vec::new();
    let mut h_el = virtual_list(
        "h-strip",
        &h_handle,
        &items,
        VirtualWindowConfig::new(items.len(), 100.0)
            .with_viewport_size(500.0)
            .with_overscan(1)
            .with_horizontal(true),
        |item, idx| {
            assert_eq!(*item, idx);
            h_indices.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(h_indices, vec![19, 20, 21, 22, 23, 24, 25]);
    let h_stateful = h_el
        .downcast_mut::<Stateful<Div>>()
        .expect("horizontal virtual_list returns Stateful<Div>");
    assert_eq!(h_stateful.id(), Some(ElementId::from("h-strip")));
    assert_eq!(h_stateful.style().overflow.x, Some(Overflow::Scroll));
    assert_eq!(h_stateful.style().overflow.y, None);
    assert_eq!(h_stateful.style().flex_direction, Some(FlexDirection::Row));

    // Horizontal + sticky returns outer flex-row Div wrapping sticky + scroll container.
    let mut h_sticky_indices = Vec::new();
    let mut h_sticky_el = virtual_list(
        "h-strip-sticky",
        &h_handle,
        &items,
        VirtualWindowConfig::new(items.len(), 100.0)
            .with_viewport_size(500.0)
            .with_overscan(1)
            .with_horizontal(true)
            .with_sticky_indices(vec![0]),
        |_item, idx| {
            h_sticky_indices.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(h_sticky_indices, vec![19, 20, 21, 22, 23, 24, 25, 0]);
    let h_sticky_root = h_sticky_el
        .downcast_mut::<Div>()
        .expect("sticky horizontal list wraps in Div");
    assert_eq!(
        h_sticky_root.style().flex_direction,
        Some(FlexDirection::Row)
    );

    // Multi-lane virtual grid + sticky index 0: exact lane-grouped rows 99..=105 + sticky 0.
    let g_handle = ScrollHandle::new();
    set_scroll_handle_offset(&g_handle, 12_800.0, false);
    let mut g_indices = Vec::new();
    let mut g_el = virtual_grid(
        "photo-grid",
        &g_handle,
        &items,
        VirtualWindowConfig::new(items.len(), 120.0)
            .with_lanes(4)
            .with_gap(8.0)
            .with_viewport_size(600.0)
            .with_overscan(1)
            .with_sticky_indices(vec![0]),
        |item, idx| {
            assert_eq!(*item, idx);
            g_indices.push(idx);
            div().into_any_element()
        },
    );
    let expected_grid: Vec<usize> = (0..4)
        .flat_map(|lane| (99..=105).map(move |row| row * 4 + lane))
        .chain(std::iter::once(0))
        .collect();
    assert_eq!(g_indices, expected_grid);
    let g_root = g_el
        .downcast_mut::<Div>()
        .expect("sticky grid wraps in flex-col Div");
    assert_eq!(g_root.style().flex_direction, Some(FlexDirection::Column));

    // Virtual table with header: outer Div wraps header + body; exact flow rows + sticky row 0.
    let t_handle = ScrollHandle::new();
    set_scroll_handle_offset(&t_handle, 36_000.0, false);
    let mut t_indices = Vec::new();
    let mut t_el = virtual_table(
        "users-table",
        &t_handle,
        Some(div().child("Header").into_any_element()),
        &items,
        VirtualWindowConfig::new(items.len(), 36.0)
            .with_viewport_size(540.0)
            .with_overscan(2)
            .with_sticky_indices(vec![0]),
        |item, idx| {
            assert_eq!(*item, idx);
            t_indices.push(idx);
            div().into_any_element()
        },
    );
    let expected_table: Vec<usize> = (998..=1_016).chain(std::iter::once(0)).collect();
    assert_eq!(t_indices, expected_table);
    let t_root = t_el
        .downcast_mut::<Div>()
        .expect("table with header returns outer flex-col Div");
    assert_eq!(t_root.style().flex_direction, Some(FlexDirection::Column));

    // Table with header: None returns Stateful<Div> scroll container directly.
    let no_hdr_handle = ScrollHandle::new();
    let mut no_hdr_indices = Vec::new();
    let mut no_hdr_el = virtual_table(
        "headless-table",
        &no_hdr_handle,
        None,
        &items,
        VirtualWindowConfig::new(items.len(), 36.0)
            .with_viewport_size(180.0)
            .with_overscan(0),
        |_item, idx| {
            no_hdr_indices.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(no_hdr_indices, vec![0, 1, 2, 3, 4]);
    let no_hdr_stateful = no_hdr_el
        .downcast_mut::<Stateful<Div>>()
        .expect("headless table returns Stateful<Div>");
    assert_eq!(
        no_hdr_stateful.id(),
        Some(ElementId::from("headless-table"))
    );

    // Native uniform_list wrapper downcasts to gpui::UniformList with expected ID & scroll overflow.
    let uniform_handle = UniformListScrollHandle::new();
    let mut u_el = virtual_list_uniform(
        "uniform-10k",
        items.len(),
        Some(&uniform_handle),
        |range, _, _| range.map(|ix| div().child(format!("Item {ix}"))).collect(),
    );
    let u_list = u_el
        .downcast_mut::<UniformList>()
        .expect("virtual_list_uniform returns gpui::UniformList");
    assert_eq!(u_list.id(), Some(ElementId::from("uniform-10k")));
    assert_eq!(u_list.style().overflow.y, Some(Overflow::Scroll));
}

#[test]
fn gpui_scroll_handle_sanitization_and_empty_or_degenerate_inputs() {
    let handle = ScrollHandle::new();

    // Preserves perpendicular axis when setting vertical vs horizontal offsets.
    set_scroll_handle_offset(&handle, 120.0, true);
    set_scroll_handle_offset(&handle, 340.0, false);
    assert_eq!(scroll_offset_from_handle(&handle, true), 120.0);
    assert_eq!(scroll_offset_from_handle(&handle, false), 340.0);

    // Negative / NaN / infinite inputs clamp cleanly to 0 without clobbering the other axis.
    for bad in [-50.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        set_scroll_handle_offset(&handle, bad, false);
        assert_eq!(scroll_offset_from_handle(&handle, false), 0.0);
        assert_eq!(scroll_offset_from_handle(&handle, true), 120.0);
    }

    // Positive overscroll / non-finite raw ScrollHandle offsets clamp to 0.
    handle.set_offset(point(px(42.0), px(f32::NAN)));
    assert_eq!(scroll_offset_from_handle(&handle, true), 0.0);
    assert_eq!(scroll_offset_from_handle(&handle, false), 0.0);

    // Empty slices invoke render callback 0 times across list, grid, and table even with bad cfg.
    let empty: Vec<usize> = Vec::new();
    let mut called = 0usize;
    let cfg = VirtualWindowConfig::new(999, -4.0)
        .with_padding(10.0, 20.0)
        .with_gap(f32::NAN)
        .with_sticky_indices(vec![0]);
    let mut e_list = virtual_list("e-list", &handle, &empty, cfg.clone(), |_, _| {
        called += 1;
        div().into_any_element()
    });
    let mut e_grid = virtual_grid(
        "e-grid",
        &handle,
        &empty,
        cfg.clone().with_lanes(0),
        |_, _| {
            called += 1;
            div().into_any_element()
        },
    );
    let mut e_tbl = virtual_table("e-tbl", &handle, None, &empty, cfg, |_, _| {
        called += 1;
        div().into_any_element()
    });
    assert_eq!(called, 0);
    assert_eq!(
        e_list.downcast_mut::<Stateful<Div>>().unwrap().id(),
        Some(ElementId::from("e-list"))
    );
    assert_eq!(
        e_grid.downcast_mut::<Stateful<Div>>().unwrap().id(),
        Some(ElementId::from("e-grid"))
    );
    assert_eq!(
        e_tbl.downcast_mut::<Stateful<Div>>().unwrap().id(),
        Some(ElementId::from("e-tbl"))
    );
}

#[test]
fn gpui_adapters_honor_variable_height_measured_sizes_for_lists_grids_and_tables() {
    let items: Vec<usize> = (0..100).collect();

    // Single-lane virtual_list with variable heights: 0=120, 1=80, 2=200, rest=40.
    // At offset 0, viewport [0, 300) fits only [0, 1, 2] (not 0..8).
    let list_handle = ScrollHandle::new();
    let var_cfg = VirtualWindowConfig::new(items.len(), 40.0)
        .with_viewport_size(300.0)
        .with_overscan(0)
        .with_measured_size(0, 120.0)
        .with_measured_size(1, 80.0)
        .with_measured_size(2, 200.0);

    let mut top_rendered = Vec::new();
    let _top_el = virtual_list("var-list", &list_handle, &items, var_cfg.clone(), |item, idx| {
        assert_eq!(*item, idx);
        top_rendered.push(idx);
        let h = var_cfg.measured_sizes.get(&idx).copied().unwrap_or(40.0);
        div().h(px(h)).into_any_element()
    });
    assert_eq!(top_rendered, vec![0, 1, 2]);

    // Live scroll offset 200px covers [200, 500) -> items [2, 3, 4, 5].
    set_scroll_handle_offset(&list_handle, 200.0, false);
    let mut mid_rendered = Vec::new();
    let _mid_el = virtual_list("var-list", &list_handle, &items, var_cfg.clone(), |item, idx| {
        assert_eq!(*item, idx);
        mid_rendered.push(idx);
        div().into_any_element()
    });
    assert_eq!(mid_rendered, vec![2, 3, 4, 5]);

    // Horizontal variable-width virtual_list honors measured_sizes and horizontal ScrollHandle offset.
    let h_handle = ScrollHandle::new();
    set_scroll_handle_offset(&h_handle, 200.0, true);
    let mut h_rendered = Vec::new();
    let _h_el = virtual_list(
        "var-h-list",
        &h_handle,
        &items,
        var_cfg.clone().with_horizontal(true),
        |item, idx| {
            assert_eq!(*item, idx);
            h_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(h_rendered, vec![2, 3, 4, 5]);

    // Multi-lane masonry virtual_grid: 6 items, 2 lanes, gap 10, estimate 50, {0: 140, 1: 40}.
    // At offset 150, viewport [150, 210), overscan 0: lane 0 -> [4], lane 1 -> [3, 5].
    let masonry_items: Vec<usize> = (0..6).collect();
    let grid_handle = ScrollHandle::new();
    set_scroll_handle_offset(&grid_handle, 150.0, false);
    let mut grid_rendered = Vec::new();
    let _grid_el = virtual_grid(
        "var-grid",
        &grid_handle,
        &masonry_items,
        VirtualWindowConfig::new(masonry_items.len(), 50.0)
            .with_lanes(2)
            .with_gap(10.0)
            .with_viewport_size(60.0)
            .with_overscan(0)
            .with_measured_size(0, 140.0)
            .with_measured_size(1, 40.0),
        |item, idx| {
            assert_eq!(*item, idx);
            grid_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(grid_rendered, vec![4, 3, 5]);

    // virtual_table also honors measured_sizes.
    let table_handle = ScrollHandle::new();
    set_scroll_handle_offset(&table_handle, 200.0, false);
    let mut table_rendered = Vec::new();
    let _tbl_el = virtual_table(
        "var-table",
        &table_handle,
        Some(div().child("Header").into_any_element()),
        &items,
        var_cfg,
        |item, idx| {
            assert_eq!(*item, idx);
            table_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(table_rendered, vec![2, 3, 4, 5]);
}
