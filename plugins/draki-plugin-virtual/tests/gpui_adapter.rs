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

    // Fixed-height vertical list without gap/padding/sticky takes the 120Hz gpui::uniform_list fast path.
    let top_uniform = top_el
        .downcast_mut::<UniformList>()
        .expect("eligible fixed-height virtual_list returns gpui::UniformList");
    assert_eq!(top_uniform.id(), Some(ElementId::from("orders-list")));
    assert_eq!(top_uniform.style().overflow.y, Some(Overflow::Scroll));
    assert_eq!(top_uniform.style().overflow.x, None);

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
    let no_hdr_uniform = no_hdr_el
        .downcast_mut::<UniformList>()
        .expect("eligible fixed-height headless table returns gpui::UniformList");
    assert_eq!(no_hdr_uniform.id(), Some(ElementId::from("headless-table")));
    assert_eq!(no_hdr_uniform.style().overflow.y, Some(Overflow::Scroll));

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
    let _top_el = virtual_list(
        "var-list",
        &list_handle,
        &items,
        var_cfg.clone(),
        |item, idx| {
            assert_eq!(*item, idx);
            top_rendered.push(idx);
            let h = var_cfg.measured_sizes.get(&idx).copied().unwrap_or(40.0);
            div().h(px(h)).into_any_element()
        },
    );
    assert_eq!(top_rendered, vec![0, 1, 2]);

    // Live scroll offset 200px covers [200, 500) -> items [2, 3, 4, 5].
    set_scroll_handle_offset(&list_handle, 200.0, false);
    let mut mid_rendered = Vec::new();
    let _mid_el = virtual_list(
        "var-list",
        &list_handle,
        &items,
        var_cfg.clone(),
        |item, idx| {
            assert_eq!(*item, idx);
            mid_rendered.push(idx);
            div().into_any_element()
        },
    );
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

struct CacheCleanup(&'static str);

impl Drop for CacheCleanup {
    fn drop(&mut self) {
        draki_plugin_virtual::gpui::clear_gpui_item_size_cache(self.0);
    }
}

#[test]
fn gpui_live_viewport_overrides_configured_estimate_and_auto_measure_cache_works() {
    use std::sync::{Arc, Mutex};

    use draki_plugin_virtual::VirtualItemSizeCache;
    use draki_plugin_virtual::gpui::{
        clear_gpui_item_size_cache, gpui_cached_item_sizes, gpui_record_item_measurements,
        resolve_gpui_viewport, virtual_grid_auto_measured, virtual_list_auto_measured,
        virtual_list_with_cache, virtual_table_auto_measured,
    };

    // 1. Live measured viewport ALWAYS overrides initial configured estimate (e.g. 600.0).
    assert_eq!(resolve_gpui_viewport(600.0, 320.0), 320.0);
    assert_eq!(resolve_gpui_viewport(600.0, 960.0), 960.0);
    assert_eq!(resolve_gpui_viewport(600.0, 425.5), 425.5);
    assert_eq!(resolve_gpui_viewport(0.0, 480.0), 480.0);
    // Before first layout pass (`0.0` or non-finite), configured fallback is preserved.
    assert_eq!(resolve_gpui_viewport(600.0, 0.0), 600.0);
    assert_eq!(resolve_gpui_viewport(600.0, -50.0), 600.0);
    assert_eq!(resolve_gpui_viewport(600.0, f32::NAN), 600.0);
    assert_eq!(resolve_gpui_viewport(600.0, f32::INFINITY), 600.0);

    // 2. Thread-local `virtual_list_auto_measured` incorporates recorded variable heights automatically.
    let list_id = "auto-measured-gpui-list";
    clear_gpui_item_size_cache(list_id);
    let _list_cleanup = CacheCleanup(list_id);
    assert!(gpui_cached_item_sizes(list_id).is_empty());

    let items: Vec<usize> = (0..100).collect();
    let handle = ScrollHandle::new();
    set_scroll_handle_offset(&handle, 200.0, false);

    // Before measurements: uniform 40px -> at offset 200 viewport [200, 500) -> items 5..=12.
    let mut initial_rendered = Vec::new();
    let mut initial_el = virtual_list_auto_measured(
        list_id,
        &handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0),
        |_item, idx| {
            initial_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(initial_rendered, (5..=12).collect::<Vec<_>>());
    assert!(initial_el.downcast_mut::<Stateful<Div>>().is_some());

    // Record real laid-out heights for items 0, 1, 2 -> sub-0.5px repeat returns false!
    assert!(gpui_record_item_measurements(
        list_id,
        &[(0, 120.0), (1, 80.0), (2, 200.0)],
    ));
    assert!(!gpui_record_item_measurements(
        list_id,
        &[(0, 120.2), (1, 79.8), (2, 200.4)],
    ));
    assert_eq!(gpui_cached_item_sizes(list_id).get(&2), Some(&200.0));

    // Next render automatically uses cached heights without manually populating `cfg.measured_sizes`!
    // Offsets: 0:[0,120), 1:[120,200), 2:[200,400), 3:[400,440), 4:[440,480), 5:[480,520) -> [2,3,4,5].
    let mut updated_rendered = Vec::new();
    let _updated_el = virtual_list_auto_measured(
        list_id,
        &handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0),
        |_item, idx| {
            updated_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(updated_rendered, vec![2, 3, 4, 5]);

    // 3. Explicit shared `Arc<Mutex<VirtualItemSizeCache>>` variant works cleanly in isolation.
    let shared_cache = Arc::new(Mutex::new(VirtualItemSizeCache::new()));
    shared_cache.lock().unwrap().record(0, 120.0);
    shared_cache.lock().unwrap().record(1, 80.0);
    shared_cache.lock().unwrap().record(2, 200.0);
    let mut cached_rendered = Vec::new();
    let _cached_el = virtual_list_with_cache(
        "shared-cache-list",
        &handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0),
        Arc::clone(&shared_cache),
        |_item, idx| {
            cached_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(cached_rendered, vec![2, 3, 4, 5]);

    // 4. `virtual_grid_auto_measured` and `virtual_table_auto_measured` compile and render exact slices.
    let grid_id = "auto-gpui-grid";
    clear_gpui_item_size_cache(grid_id);
    let _grid_cleanup = CacheCleanup(grid_id);
    gpui_record_item_measurements(grid_id, &[(0, 140.0), (1, 40.0)]);
    let masonry_items: Vec<usize> = (0..6).collect();
    let grid_handle = ScrollHandle::new();
    set_scroll_handle_offset(&grid_handle, 150.0, false);
    let mut grid_rendered = Vec::new();
    let _grid_el = virtual_grid_auto_measured(
        grid_id,
        &grid_handle,
        &masonry_items,
        VirtualWindowConfig::new(masonry_items.len(), 50.0)
            .with_lanes(2)
            .with_gap(10.0)
            .with_viewport_size(60.0)
            .with_overscan(0),
        |_item, idx| {
            grid_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(grid_rendered, vec![4, 3, 5]);

    let table_id = "auto-gpui-table";
    clear_gpui_item_size_cache(table_id);
    let _table_cleanup = CacheCleanup(table_id);
    gpui_record_item_measurements(table_id, &[(0, 120.0), (1, 80.0), (2, 200.0)]);
    let mut table_rendered = Vec::new();
    let _tbl_el = virtual_table_auto_measured(
        table_id,
        &handle,
        Some(div().child("Header").into_any_element()),
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0),
        |_item, idx| {
            table_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(table_rendered, vec![2, 3, 4, 5]);
}

#[test]
fn gpui_cache_grid_table_horizontal_auto_measure_and_stale_entry_eviction() {
    use std::sync::{Arc, Mutex};

    use draki_plugin_virtual::VirtualItemSizeCache;
    use draki_plugin_virtual::gpui::{
        clear_gpui_item_size_cache, gpui_cached_item_sizes, gpui_record_item_measurements,
        virtual_grid_with_cache, virtual_list_auto_measured, virtual_table_with_cache,
    };

    // 1. `virtual_grid_with_cache`: uses caller-owned shared cache for masonry layout.
    let masonry_items: Vec<usize> = (0..6).collect();
    let grid_handle = ScrollHandle::new();
    set_scroll_handle_offset(&grid_handle, 150.0, false);
    let grid_cache = Arc::new(Mutex::new(VirtualItemSizeCache::new()));

    let mut unmeasured_grid = Vec::new();
    let _empty_grid_el = virtual_grid_with_cache(
        "shared-cache-grid",
        &grid_handle,
        &masonry_items,
        VirtualWindowConfig::new(masonry_items.len(), 50.0)
            .with_lanes(2)
            .with_gap(10.0)
            .with_viewport_size(60.0)
            .with_overscan(0),
        Arc::clone(&grid_cache),
        |item, idx| {
            assert_eq!(*item, idx);
            unmeasured_grid.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(unmeasured_grid, vec![4, 5]);

    assert!(grid_cache.lock().unwrap().record(0, 140.0));
    assert!(grid_cache.lock().unwrap().record(1, 40.0));
    let mut cached_grid = Vec::new();
    let mut cached_grid_el = virtual_grid_with_cache(
        "shared-cache-grid",
        &grid_handle,
        &masonry_items,
        VirtualWindowConfig::new(masonry_items.len(), 50.0)
            .with_lanes(2)
            .with_gap(10.0)
            .with_viewport_size(60.0)
            .with_overscan(0),
        Arc::clone(&grid_cache),
        |item, idx| {
            assert_eq!(*item, idx);
            cached_grid.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(cached_grid, vec![4, 3, 5]);
    let grid_stateful = cached_grid_el
        .downcast_mut::<Stateful<Div>>()
        .expect("virtual_grid_with_cache returns Stateful<Div>");
    assert_eq!(
        grid_stateful.id(),
        Some(ElementId::from("shared-cache-grid"))
    );

    // 2. `virtual_table_with_cache`: renders sticky header + cached row heights, and headless mode.
    let items: Vec<usize> = (0..100).collect();
    let table_handle = ScrollHandle::new();
    set_scroll_handle_offset(&table_handle, 200.0, false);
    let table_cache = Arc::new(Mutex::new(VirtualItemSizeCache::new()));

    let mut unmeasured_table = Vec::new();
    let _empty_tbl_el = virtual_table_with_cache(
        "shared-cache-table",
        &table_handle,
        Some(div().child("Header").into_any_element()),
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0),
        Arc::clone(&table_cache),
        |item, idx| {
            assert_eq!(*item, idx);
            unmeasured_table.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(unmeasured_table, (5..=12).collect::<Vec<_>>());

    {
        let mut guard = table_cache.lock().unwrap();
        assert!(guard.record(0, 120.0));
        assert!(guard.record(1, 80.0));
        assert!(guard.record(2, 200.0));
    }
    let mut cached_table = Vec::new();
    let mut cached_tbl_el = virtual_table_with_cache(
        "shared-cache-table",
        &table_handle,
        Some(div().child("Header").into_any_element()),
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0),
        Arc::clone(&table_cache),
        |item, idx| {
            assert_eq!(*item, idx);
            cached_table.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(cached_table, vec![2, 3, 4, 5]);
    let tbl_root = cached_tbl_el
        .downcast_mut::<Div>()
        .expect("table with header returns outer flex-col Div");
    assert_eq!(tbl_root.style().flex_direction, Some(FlexDirection::Column));

    let mut headless_table = Vec::new();
    let mut headless_tbl_el = virtual_table_with_cache(
        "shared-cache-table-headless",
        &table_handle,
        None,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0),
        Arc::clone(&table_cache),
        |_item, idx| {
            headless_table.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(headless_table, vec![2, 3, 4, 5]);
    assert_eq!(
        headless_tbl_el
            .downcast_mut::<Stateful<Div>>()
            .expect("headless cached table returns Stateful<Div>")
            .id(),
        Some(ElementId::from("shared-cache-table-headless"))
    );

    // 3. Horizontal `virtual_list_auto_measured`: applies cached widths + horizontal scroll styles.
    let h_id = "auto-gpui-horizontal-list";
    clear_gpui_item_size_cache(h_id);
    let _h_cleanup = CacheCleanup(h_id);
    let h_handle = ScrollHandle::new();
    set_scroll_handle_offset(&h_handle, 200.0, true);

    let mut h_initial = Vec::new();
    let _h_initial_el = virtual_list_auto_measured(
        h_id,
        &h_handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0)
            .with_horizontal(true),
        |_item, idx| {
            h_initial.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(h_initial, (5..=12).collect::<Vec<_>>());

    assert!(gpui_record_item_measurements(
        h_id,
        &[(0, 120.0), (1, 80.0), (2, 200.0)],
    ));
    let mut h_measured = Vec::new();
    let mut h_el = virtual_list_auto_measured(
        h_id,
        &h_handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0)
            .with_horizontal(true),
        |_item, idx| {
            h_measured.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(h_measured, vec![2, 3, 4, 5]);
    let h_stateful = h_el
        .downcast_mut::<Stateful<Div>>()
        .expect("horizontal virtual_list_auto_measured returns Stateful<Div>");
    assert_eq!(h_stateful.id(), Some(ElementId::from(h_id)));
    assert_eq!(h_stateful.style().overflow.x, Some(Overflow::Scroll));
    assert_eq!(h_stateful.style().overflow.y, None);
    assert_eq!(h_stateful.style().flex_direction, Some(FlexDirection::Row));

    // 4. Stale-entry eviction (`retain_in_bounds`) when `items.len()` shrinks.
    let shrink_id = "auto-gpui-shrink-evict";
    clear_gpui_item_size_cache(shrink_id);
    let _shrink_cleanup = CacheCleanup(shrink_id);
    assert!(gpui_record_item_measurements(
        shrink_id,
        &[(0, 120.0), (1, 80.0), (2, 200.0), (5, 150.0), (9, 180.0)],
    ));
    assert_eq!(
        gpui_cached_item_sizes(shrink_id)
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 5, 9]
    );

    let shrink_handle = ScrollHandle::new();
    let shrunk_items: Vec<usize> = (0..3).collect();
    let mut shrunk_rendered = Vec::new();
    let _shrunk_el = virtual_list_auto_measured(
        shrink_id,
        &shrink_handle,
        &shrunk_items,
        VirtualWindowConfig::new(shrunk_items.len(), 40.0)
            .with_viewport_size(300.0)
            .with_overscan(0),
        |_item, idx| {
            shrunk_rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(shrunk_rendered, vec![0, 1, 2]);
    assert_eq!(
        gpui_cached_item_sizes(shrink_id)
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![0, 1, 2]
    );

    // Growing back does not resurrect evicted entries at indices 5 and 9.
    set_scroll_handle_offset(&shrink_handle, 400.0, false);
    let regrown_items: Vec<usize> = (0..10).collect();
    let mut regrown_rendered = Vec::new();
    let _regrown_el = virtual_list_auto_measured(
        shrink_id,
        &shrink_handle,
        &regrown_items,
        VirtualWindowConfig::new(regrown_items.len(), 40.0)
            .with_viewport_size(120.0)
            .with_overscan(0),
        |_item, idx| {
            regrown_rendered.push(idx);
            div().into_any_element()
        },
    );
    // 0:[0,120), 1:[120,200), 2:[200,400), 3:[400,440), 4:[440,480), 5:[480,520) -> [3, 4, 5].
    assert_eq!(regrown_rendered, vec![3, 4, 5]);
    assert!(!gpui_cached_item_sizes(shrink_id).contains_key(&5));
    assert!(!gpui_cached_item_sizes(shrink_id).contains_key(&9));

    // Shared cache also evicts out-of-bounds indices when `items.len()` shrinks.
    {
        let mut guard = grid_cache.lock().unwrap();
        assert!(guard.record(4, 90.0));
        assert!(guard.record(8, 110.0));
    }
    let shrunk_grid_items: Vec<usize> = (0..2).collect();
    set_scroll_handle_offset(&grid_handle, 0.0, false);
    let _shrunk_grid = virtual_grid_with_cache(
        "shared-cache-grid",
        &grid_handle,
        &shrunk_grid_items,
        VirtualWindowConfig::new(shrunk_grid_items.len(), 50.0)
            .with_lanes(2)
            .with_viewport_size(200.0)
            .with_overscan(0),
        Arc::clone(&grid_cache),
        |_item, _idx| div().into_any_element(),
    );
    assert_eq!(
        grid_cache
            .lock()
            .unwrap()
            .as_map()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
}

#[test]
fn gpui_programmatic_scroll_offset_updates_scroll_handle_while_user_scroll_wins() {
    use draki_plugin_virtual::gpui::clear_gpui_item_size_cache;

    let id = "prog-scroll-sync-list";
    clear_gpui_item_size_cache(id);
    let _cleanup = CacheCleanup(id);

    let items: Vec<usize> = (0..100).collect();
    let handle = ScrollHandle::new();

    // Frame 1: initial render at 0.
    let mut rendered = Vec::new();
    let _ = virtual_list(
        id,
        &handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(200.0)
            .with_overscan(0)
            .with_scroll_offset(0.0),
        |_item, idx| {
            rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(rendered, vec![0, 1, 2, 3, 4]);
    assert_eq!(scroll_offset_from_handle(&handle, false), 0.0);

    // Frame 2: caller changes programmatic scrollOffset to 400.0 while handle stayed at 0.0.
    // ScrollHandle must be updated to 400.0 instead of silently overwriting cfg.scroll_offset.
    rendered.clear();
    let _ = virtual_list(
        id,
        &handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(200.0)
            .with_overscan(0)
            .with_scroll_offset(400.0),
        |_item, idx| {
            rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(scroll_offset_from_handle(&handle, false), 400.0);
    assert_eq!(rendered, vec![10, 11, 12, 13, 14]);

    // Frame 3: user scrolls handle directly to 800.0 while cfg.scroll_offset stays 400.0.
    // User scroll must win and leave handle at 800.0.
    set_scroll_handle_offset(&handle, 800.0, false);
    rendered.clear();
    let _ = virtual_list(
        id,
        &handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(200.0)
            .with_overscan(0)
            .with_scroll_offset(400.0),
        |_item, idx| {
            rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(scroll_offset_from_handle(&handle, false), 800.0);
    assert_eq!(rendered, vec![20, 21, 22, 23, 24]);

    // Frame 4: programmatic jump back to 0.0 while handle stayed at 800.0 updates handle to 0.0.
    rendered.clear();
    let _ = virtual_list(
        id,
        &handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(200.0)
            .with_overscan(0)
            .with_scroll_offset(0.0),
        |_item, idx| {
            rendered.push(idx);
            div().into_any_element()
        },
    );
    assert_eq!(scroll_offset_from_handle(&handle, false), 0.0);
    assert_eq!(rendered, vec![0, 1, 2, 3, 4]);
}

#[test]
fn gpui_sticky_items_include_measurement_sink_in_auto_measured_list() {
    use draki_plugin_virtual::gpui::{
        clear_gpui_item_size_cache, gpui_record_item_measurements, virtual_list_auto_measured,
    };

    let id = "sticky-auto-measure-list";
    clear_gpui_item_size_cache(id);
    let _cleanup = CacheCleanup(id);

    let items: Vec<usize> = (0..50).collect();
    let handle = ScrollHandle::new();
    set_scroll_handle_offset(&handle, 400.0, false);

    // Record measured height for sticky index 0 (120px) and verify the sticky wrapper renders
    // cleanly as a flex-column Div with sticky + scroll children and uses cached sizes.
    assert!(gpui_record_item_measurements(id, &[(0, 120.0)]));
    let mut rendered = Vec::new();
    let mut el = virtual_list_auto_measured(
        id,
        &handle,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(120.0)
            .with_overscan(0)
            .with_sticky_indices(vec![0]),
        |_item, idx| {
            rendered.push(idx);
            div().into_any_element()
        },
    );
    // 0:[0,120), 1:[120,160), ... 8:[400,440), 9:[440,480), 10:[480,520) + sticky 0.
    assert_eq!(rendered, vec![8, 9, 10, 0]);
    let root = el
        .downcast_mut::<Div>()
        .expect("sticky auto-measured list returns outer flex-col Div");
    assert_eq!(root.style().flex_direction, Some(FlexDirection::Column));
}

#[test]
fn gpui_uniform_list_fast_path_vs_fallback_extras_overscan_and_scroll_sync() {
    use draki_plugin_virtual::ScrollAlignment;
    use draki_plugin_virtual::gpui::{
        GpuiVirtualListExtras, clear_gpui_item_size_cache, clear_gpui_last_scroll,
        gpui_check_end_reached, gpui_scroll_to_index, gpui_sync_scroll_offset,
        is_gpui_uniform_list_eligible, virtual_grid_with_empty, virtual_list_auto_measured,
        virtual_list_with_extras, virtual_table_with_empty,
    };

    let items: Vec<usize> = (0..500).collect();

    // 1. Eligible fixed-height vertical list (even with overscan 3) returns gpui::UniformList
    //    and pre-stages exact [visible - overscan ..= visible + overscan] indices.
    let fast_id = "fast-uniform-120hz";
    clear_gpui_item_size_cache(fast_id);
    let _fast_cleanup = CacheCleanup(fast_id);
    let fast_handle = ScrollHandle::new();
    let fast_cfg = VirtualWindowConfig::new(items.len(), 40.0)
        .with_viewport_size(200.0)
        .with_overscan(3);
    assert!(is_gpui_uniform_list_eligible(&fast_cfg));

    let mut staged = Vec::new();
    let mut fast_el = virtual_list(fast_id, &fast_handle, &items, fast_cfg.clone(), |_, idx| {
        staged.push(idx);
        div().into_any_element()
    });
    assert_eq!(staged, (0..=7).collect::<Vec<_>>());
    assert!(fast_el.downcast_mut::<UniformList>().is_some());

    // 2. Fallback matrix: gap > 0, padding > 0, horizontal, variable heights, auto-measured,
    //    and custom in-flow header/footer all cleanly fall back to Stateful<Div> (or sticky Div).
    let fallback_configs = [
        ("fb-gap", fast_cfg.clone().with_gap(6.0)),
        ("fb-pad-s", fast_cfg.clone().with_padding_start(12.0)),
        ("fb-pad-e", fast_cfg.clone().with_padding_end(12.0)),
        ("fb-horiz", fast_cfg.clone().with_horizontal(true)),
        ("fb-var", fast_cfg.clone().with_measured_size(2, 96.0)),
    ];
    for (fb_id, fb_cfg) in fallback_configs {
        assert!(!is_gpui_uniform_list_eligible(&fb_cfg), "{fb_id}");
        let h = ScrollHandle::new();
        let mut el = virtual_list(fb_id, &h, &items, fb_cfg, |_, _| div().into_any_element());
        assert!(
            el.downcast_mut::<Stateful<Div>>().is_some(),
            "expected Stateful<Div> fallback for {fb_id}"
        );
        clear_gpui_item_size_cache(fb_id);
    }

    let auto_h = ScrollHandle::new();
    let mut auto_el =
        virtual_list_auto_measured("fb-auto", &auto_h, &items, fast_cfg.clone(), |_, _| {
            div().into_any_element()
        });
    assert!(auto_el.downcast_mut::<Stateful<Div>>().is_some());
    clear_gpui_item_size_cache("fb-auto");

    // Custom in-flow header or footer cleanly falls back to Stateful<Div>, while empty-only on
    // non-empty items stays on the gpui::UniformList fast path!
    let hdr_h = ScrollHandle::new();
    let mut hdr_el = virtual_list_with_extras(
        "fb-header",
        &hdr_h,
        &items,
        fast_cfg.clone(),
        GpuiVirtualListExtras {
            header: Some(div().child("Header").into_any_element()),
            footer: None,
            empty: None,
        },
        |_, _| div().into_any_element(),
    );
    assert!(hdr_el.downcast_mut::<Stateful<Div>>().is_some());
    clear_gpui_item_size_cache("fb-header");

    let empty_ready_h = ScrollHandle::new();
    let mut non_empty_with_placeholder = virtual_list_with_extras(
        "fast-with-empty-slot",
        &empty_ready_h,
        &items,
        fast_cfg.clone(),
        GpuiVirtualListExtras {
            header: None,
            footer: None,
            empty: Some(div().child("No rows").into_any_element()),
        },
        |_, _| div().into_any_element(),
    );
    assert!(
        non_empty_with_placeholder
            .downcast_mut::<UniformList>()
            .is_some()
    );
    clear_gpui_item_size_cache("fast-with-empty-slot");

    // 3. Empty collection with `empty` slot mounts placeholder and calls render_item 0 times.
    let empty_items: Vec<usize> = Vec::new();
    let mut empty_calls = 0usize;
    let empty_h = ScrollHandle::new();
    let mut empty_list_el = virtual_list_with_extras(
        "empty-slot-list",
        &empty_h,
        &empty_items,
        fast_cfg.clone(),
        GpuiVirtualListExtras {
            header: None,
            footer: None,
            empty: Some(div().child("Empty List").into_any_element()),
        },
        |_, _| {
            empty_calls += 1;
            div().into_any_element()
        },
    );
    let mut empty_grid_el = virtual_grid_with_empty(
        "empty-slot-grid",
        &empty_h,
        &empty_items,
        fast_cfg.clone().with_lanes(3),
        Some(div().child("Empty Grid").into_any_element()),
        |_, _| {
            empty_calls += 1;
            div().into_any_element()
        },
    );
    let mut empty_table_el = virtual_table_with_empty(
        "empty-slot-table",
        &empty_h,
        Some(div().child("Cols").into_any_element()),
        Some(div().child("Empty Table").into_any_element()),
        &empty_items,
        fast_cfg.clone(),
        |_, _| {
            empty_calls += 1;
            div().into_any_element()
        },
    );
    assert_eq!(empty_calls, 0);
    assert!(empty_list_el.downcast_mut::<Stateful<Div>>().is_some());
    assert!(empty_grid_el.downcast_mut::<Stateful<Div>>().is_some());
    assert!(empty_table_el.downcast_mut::<Div>().is_some());
    clear_gpui_item_size_cache("empty-slot-list");
    clear_gpui_item_size_cache("empty-slot-grid");
    clear_gpui_item_size_cache("empty-slot-table");

    // 4. gpui_sync_scroll_offset + gpui_scroll_to_index + gpui_check_end_reached parity.
    let sync_id = "sync-fast-list";
    let sync_vkey = "sync-fast-vkey";
    clear_gpui_item_size_cache(sync_id);
    clear_gpui_last_scroll(sync_vkey);
    let sync_h = ScrollHandle::new();
    let (off_f1, vp_f1) = gpui_sync_scroll_offset(sync_id, &sync_h, 320.0, false);
    assert_eq!((off_f1, vp_f1), (320.0, 0.0));
    assert_eq!(scroll_offset_from_handle(&sync_h, false), 320.0);

    let clamped = gpui_scroll_to_index(
        sync_id,
        &sync_h,
        usize::MAX,
        ScrollAlignment::End,
        &fast_cfg,
    );
    assert_eq!(clamped, Some(500.0 * 40.0 - 200.0));
    assert!(gpui_check_end_reached(
        sync_vkey,
        sync_id,
        &fast_cfg.with_scroll_offset(19_800.0),
        1
    ));
    clear_gpui_item_size_cache(sync_id);
    clear_gpui_last_scroll(sync_vkey);
}
