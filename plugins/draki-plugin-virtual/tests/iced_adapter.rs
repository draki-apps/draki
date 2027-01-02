//! Integration tests for the Iced 0.14 virtual list, grid, and table adapters,
//! including real layout spacer verification and `WheelScrolled` -> `on_scroll` dispatch.

use std::cell::RefCell;

use draki_plugin_virtual::iced::{
    virtual_grid, virtual_grid_measured, virtual_list, virtual_list_measured, virtual_table,
    virtual_table_measured,
};
use draki_plugin_virtual::{VirtualScrollMetrics, VirtualWindowConfig};
use iced::advanced::layout::Limits;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{Layout, Shell, clipboard};
use iced::widget::{Space, text};
use iced::{Element, Font, Length, Pixels, Point, Rectangle, Size};

#[derive(Debug, Clone, PartialEq)]
enum Msg {
    Scrolled(f32),
    Measured(VirtualScrollMetrics),
}

fn headless_renderer() -> iced::Renderer {
    let default_font = if cfg!(target_os = "windows") {
        Font::with_name("Segoe UI")
    } else {
        Font::DEFAULT
    };
    iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
        default_font,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("headless tiny-skia renderer")
}

#[test]
fn iced_virtual_list_windows_10k_items_verifies_payloads_spacers_and_scroll_callback() {
    let renderer = headless_renderer();
    let items: Vec<String> = (0..10_000).map(|i| format!("Row #{i}")).collect();

    // Render at top with stale cfg.count=0 (must sync to items.len() = 10,000).
    let top_rendered = RefCell::new(Vec::new());
    let mut top_el: Element<'_, Msg> = virtual_list(
        Some("orders-list"),
        &items,
        VirtualWindowConfig::new(0, 40.0)
            .with_viewport_size(600.0)
            .with_overscan(2)
            .with_scroll_offset(0.0),
        Msg::Scrolled,
        |item, idx| {
            assert_eq!(item, &items[idx]);
            top_rendered.borrow_mut().push(idx);
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(40.0))
                .into()
        },
    );
    assert_eq!(top_rendered.into_inner(), (0..=16).collect::<Vec<_>>());

    // Tree structure at offset 0: SyncedScrollable -> Scrollable -> Column([items_col(17), trailing_spacer]).
    let mut top_tree = Tree::new(&top_el);
    assert_eq!(top_tree.children[0].children[0].children.len(), 2);
    assert_eq!(
        top_tree.children[0].children[0].children[0].children.len(),
        17
    );
    let size = top_el.as_widget().size();
    assert_eq!(size.width, Length::Fill);
    assert_eq!(size.height, Length::Fill);

    // Lay out in a 300x600 viewport -> scrollable content track height == 400,000px exact.
    let viewport = Rectangle::with_size(Size::new(300.0, 600.0));
    let limits = Limits::new(Size::ZERO, viewport.size());
    let top_node = top_el
        .as_widget_mut()
        .layout(&mut top_tree, &renderer, &limits);
    assert_eq!(top_node.bounds().size(), Size::new(300.0, 600.0));
    assert_eq!(top_node.children()[0].bounds().height, 400_000.0);

    // Dispatch a real mouse wheel scroll event -> fires Msg::Scrolled(offset.y).
    let mut msgs = Vec::new();
    let mut cb = clipboard::Null;
    let wheel_down = iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -120.0 },
    });
    let mut shell = Shell::new(&mut msgs);
    top_el.as_widget_mut().update(
        &mut top_tree,
        &wheel_down,
        Layout::new(&top_node),
        iced::mouse::Cursor::Available(Point::new(50.0, 50.0)),
        &renderer,
        &mut cb,
        &mut shell,
        &viewport,
    );
    assert_eq!(msgs, vec![Msg::Scrolled(120.0)]);

    // Scroll to middle (200,000px) -> exact window 4998..=5016 (19 items) with both spacers.
    let mid_rendered = RefCell::new(Vec::new());
    let mut mid_el: Element<'_, Msg> = virtual_list(
        Some("orders-list"),
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(600.0)
            .with_overscan(2)
            .with_scroll_offset(200_000.0),
        Msg::Scrolled,
        |item, idx| {
            assert_eq!(item, &items[idx]);
            mid_rendered.borrow_mut().push(idx);
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(40.0))
                .into()
        },
    );
    assert_eq!(
        mid_rendered.into_inner(),
        (4_998..=5_016).collect::<Vec<_>>()
    );
    let mut mid_tree = Tree::new(&mid_el);
    // SyncedScrollable -> Scrollable -> Column([leading_spacer, items_col(19), trailing_spacer]).
    assert_eq!(mid_tree.children[0].children[0].children.len(), 3);
    assert_eq!(
        mid_tree.children[0].children[0].children[1].children.len(),
        19
    );
    let mid_node = mid_el
        .as_widget_mut()
        .layout(&mut mid_tree, &renderer, &limits);
    assert_eq!(mid_node.children()[0].bounds().height, 400_000.0);
}

#[test]
fn iced_virtual_list_horizontal_layout_scroll_and_sticky_variants() {
    let renderer = headless_renderer();
    let items: Vec<usize> = (0..1_000).collect();

    // Horizontal layout preserves 100,000px total track width and emits offset.x on horizontal wheel.
    let h_rendered = RefCell::new(Vec::new());
    let mut h_el: Element<'_, Msg> = virtual_list(
        Some("horizontal-strip"),
        &items,
        VirtualWindowConfig::new(items.len(), 100.0)
            .with_viewport_size(300.0)
            .with_overscan(1)
            .with_horizontal(true)
            .with_scroll_offset(0.0),
        Msg::Scrolled,
        |item, idx| {
            assert_eq!(*item, idx);
            h_rendered.borrow_mut().push(idx);
            Space::new()
                .width(Length::Fixed(100.0))
                .height(Length::Fixed(40.0))
                .into()
        },
    );
    assert_eq!(h_rendered.into_inner(), vec![0, 1, 2, 3]);

    let mut h_tree = Tree::new(&h_el);
    let viewport = Rectangle::with_size(Size::new(300.0, 200.0));
    let limits = Limits::new(Size::ZERO, viewport.size());
    let h_node = h_el.as_widget_mut().layout(&mut h_tree, &renderer, &limits);
    assert_eq!(h_node.children()[0].bounds().width, 100_000.0);

    let mut msgs = Vec::new();
    let mut cb = clipboard::Null;
    let wheel_right = iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: -150.0, y: 0.0 },
    });
    let mut shell = Shell::new(&mut msgs);
    h_el.as_widget_mut().update(
        &mut h_tree,
        &wheel_right,
        Layout::new(&h_node),
        iced::mouse::Cursor::Available(Point::new(50.0, 50.0)),
        &renderer,
        &mut cb,
        &mut shell,
        &viewport,
    );
    assert_eq!(msgs, vec![Msg::Scrolled(150.0)]);

    // Horizontal + sticky header pins scrolled-past sticky index in a leading sibling container.
    let mut h_sticky_indices = Vec::new();
    let h_sticky_el: Element<'_, Msg> = virtual_list(
        None,
        &items,
        VirtualWindowConfig::new(items.len(), 100.0)
            .with_viewport_size(500.0)
            .with_overscan(1)
            .with_horizontal(true)
            .with_sticky_indices(vec![0])
            .with_scroll_offset(2_000.0),
        Msg::Scrolled,
        |_item, idx| {
            h_sticky_indices.push(idx);
            text(format!("Col {idx}")).into()
        },
    );
    assert_eq!(h_sticky_indices, vec![19, 20, 21, 22, 23, 24, 25, 0]);
    let h_sticky_tree = Tree::new(&h_sticky_el);
    assert_eq!(h_sticky_tree.children.len(), 2);
    assert_eq!(h_sticky_tree.children[0].children.len(), 1);

    // Vertical + sticky header pins scrolled-past sticky index above scrollable track.
    let mut v_sticky_indices = Vec::new();
    let v_sticky_el: Element<'_, Msg> = virtual_list(
        None,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(200.0)
            .with_overscan(1)
            .with_sticky_indices(vec![0])
            .with_scroll_offset(4_000.0),
        Msg::Scrolled,
        |_item, idx| {
            v_sticky_indices.push(idx);
            text(format!("Row {idx}")).into()
        },
    );
    assert_eq!(v_sticky_indices, vec![99, 100, 101, 102, 103, 104, 105, 0]);
    let v_sticky_tree = Tree::new(&v_sticky_el);
    assert_eq!(v_sticky_tree.children.len(), 2);
    assert_eq!(v_sticky_tree.children[0].children.len(), 1);
}

#[test]
fn iced_virtual_grid_table_and_empty_edge_cases() {
    let items: Vec<usize> = (0..10_000).collect();

    // Multi-lane grid: stride = 128px, offset = 12,800px (row 100), viewport = 600px
    // -> visible rows 100..=104, overscan 1 -> rows 99..=105 across 4 lanes (28 items, lane-grouped).
    let mut grid_indices = Vec::new();
    let grid_el: Element<'_, Msg> = virtual_grid(
        Some("photo-grid"),
        &items,
        VirtualWindowConfig::new(items.len(), 120.0)
            .with_lanes(4)
            .with_gap(8.0)
            .with_viewport_size(600.0)
            .with_overscan(1)
            .with_sticky_indices(vec![0])
            .with_scroll_offset(12_800.0),
        Msg::Scrolled,
        |item, idx| {
            assert_eq!(*item, idx);
            grid_indices.push(idx);
            text(format!("Card {idx}")).into()
        },
    );
    let expected_grid: Vec<usize> = (0..4)
        .flat_map(|lane| (99..=105).map(move |row| row * 4 + lane))
        .chain(std::iter::once(0))
        .collect();
    assert_eq!(grid_indices, expected_grid);
    let grid_tree = Tree::new(&grid_el);
    // Outer sticky wrapper Column([sticky_col(1), synced_scrollable(scrollable(row of 4 lanes))]).
    assert_eq!(grid_tree.children.len(), 2);
    assert_eq!(grid_tree.children[0].children.len(), 1);
    assert_eq!(
        grid_tree.children[1].children[0].children[0].children.len(),
        4
    );

    // Table with sticky header mounts [header, body] as 2 children in root Column.
    let mut table_indices = Vec::new();
    let table_el: Element<'_, Msg> = virtual_table(
        Some("users-table"),
        Some(text("ID | Name").into()),
        &items,
        VirtualWindowConfig::new(items.len(), 36.0)
            .with_viewport_size(540.0)
            .with_overscan(2)
            .with_scroll_offset(36_000.0),
        Msg::Scrolled,
        |item, idx| {
            assert_eq!(*item, idx);
            table_indices.push(idx);
            text(format!("User {idx}")).into()
        },
    );
    assert_eq!(table_indices, (998..=1_016).collect::<Vec<_>>());
    let table_tree = Tree::new(&table_el);
    assert_eq!(table_tree.children.len(), 2);

    // Table without header returns SyncedScrollable directly (1 child).
    let mut headless_indices = Vec::new();
    let headless_table: Element<'_, Msg> = virtual_table(
        Some("users-table-headless"),
        None,
        &items,
        VirtualWindowConfig::new(items.len(), 36.0)
            .with_viewport_size(180.0)
            .with_overscan(0)
            .with_scroll_offset(0.0),
        Msg::Scrolled,
        |_item, idx| {
            headless_indices.push(idx);
            text(format!("User {idx}")).into()
        },
    );
    assert_eq!(headless_indices, vec![0, 1, 2, 3, 4]);
    let headless_tree = Tree::new(&headless_table);
    assert_eq!(headless_tree.children.len(), 1);

    // Empty slices invoke render callback 0 times across list, grid, and table even with bad config.
    let empty: Vec<usize> = Vec::new();
    let mut calls = 0usize;
    let bad_empty_cfg = VirtualWindowConfig::new(500, -10.0)
        .with_gap(f32::NAN)
        .with_padding(10.0, 20.0)
        .with_sticky_indices(vec![0]);
    let e_list: Element<'_, Msg> = virtual_list(
        Some("e-l"),
        &empty,
        bad_empty_cfg.clone(),
        Msg::Scrolled,
        |_, _| {
            calls += 1;
            text("never").into()
        },
    );
    let e_grid: Element<'_, Msg> = virtual_grid(
        Some("e-g"),
        &empty,
        bad_empty_cfg.clone().with_lanes(3),
        Msg::Scrolled,
        |_, _| {
            calls += 1;
            text("never").into()
        },
    );
    let e_table: Element<'_, Msg> = virtual_table(
        Some("e-t"),
        None,
        &empty,
        bad_empty_cfg,
        Msg::Scrolled,
        |_, _| {
            calls += 1;
            text("never").into()
        },
    );
    assert_eq!(calls, 0);
    // Padding spacers [leading(10), trailing(20)] remain mounted on empty list track.
    assert_eq!(Tree::new(&e_list).children[0].children[0].children.len(), 2);
    assert_eq!(Tree::new(&e_grid).children[0].children[0].children.len(), 3);
    assert_eq!(
        Tree::new(&e_table).children[0].children[0].children.len(),
        2
    );
}

#[test]
fn iced_measured_adapters_dispatch_viewport_bounds_and_support_variable_heights() {
    let renderer = headless_renderer();
    let items: Vec<usize> = (0..1_000).collect();

    // 1. Vertical virtual_list_measured dispatches offset.y and real Viewport::bounds().height.
    let mut v_list: Element<'_, Msg> = virtual_list_measured(
        Some("measured-list"),
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(0.0)
            .with_overscan(1),
        Msg::Measured,
        |_item, _idx| {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(40.0))
                .into()
        },
    );
    let mut v_tree = Tree::new(&v_list);
    let v_viewport = Rectangle::with_size(Size::new(320.0, 480.0));
    let v_limits = Limits::new(Size::ZERO, v_viewport.size());
    let v_node = v_list
        .as_widget_mut()
        .layout(&mut v_tree, &renderer, &v_limits);

    let mut msgs = Vec::new();
    let mut cb = clipboard::Null;
    let wheel_down = iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -120.0 },
    });
    let mut shell = Shell::new(&mut msgs);
    v_list.as_widget_mut().update(
        &mut v_tree,
        &wheel_down,
        Layout::new(&v_node),
        iced::mouse::Cursor::Available(Point::new(40.0, 40.0)),
        &renderer,
        &mut cb,
        &mut shell,
        &v_viewport,
    );
    assert_eq!(
        msgs,
        vec![Msg::Measured(VirtualScrollMetrics {
            offset: 120.0,
            viewport: 480.0,
        })]
    );

    // 2. Horizontal virtual_list_measured dispatches offset.x and real Viewport::bounds().width.
    let mut h_list: Element<'_, Msg> = virtual_list_measured(
        Some("measured-h-list"),
        &items,
        VirtualWindowConfig::new(items.len(), 100.0)
            .with_viewport_size(300.0)
            .with_overscan(1)
            .with_horizontal(true),
        Msg::Measured,
        |_item, _idx| {
            Space::new()
                .width(Length::Fixed(100.0))
                .height(Length::Fixed(40.0))
                .into()
        },
    );
    let mut h_tree = Tree::new(&h_list);
    let h_viewport = Rectangle::with_size(Size::new(360.0, 200.0));
    let h_limits = Limits::new(Size::ZERO, h_viewport.size());
    let h_node = h_list
        .as_widget_mut()
        .layout(&mut h_tree, &renderer, &h_limits);

    msgs.clear();
    let wheel_right = iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: -150.0, y: 0.0 },
    });
    let mut shell = Shell::new(&mut msgs);
    h_list.as_widget_mut().update(
        &mut h_tree,
        &wheel_right,
        Layout::new(&h_node),
        iced::mouse::Cursor::Available(Point::new(40.0, 40.0)),
        &renderer,
        &mut cb,
        &mut shell,
        &h_viewport,
    );
    assert_eq!(
        msgs,
        vec![Msg::Measured(VirtualScrollMetrics {
            offset: 150.0,
            viewport: 360.0,
        })]
    );

    // 3. virtual_grid_measured dispatches offset.y and real viewport height (cfg.viewport_size = 0).
    let mut g_el: Element<'_, Msg> = virtual_grid_measured(
        Some("measured-grid"),
        &items,
        VirtualWindowConfig::new(items.len(), 80.0)
            .with_lanes(4)
            .with_gap(8.0)
            .with_viewport_size(0.0)
            .with_overscan(1),
        Msg::Measured,
        |_item, _idx| {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(80.0))
                .into()
        },
    );
    let mut g_tree = Tree::new(&g_el);
    let g_viewport = Rectangle::with_size(Size::new(400.0, 500.0));
    let g_limits = Limits::new(Size::ZERO, g_viewport.size());
    let g_node = g_el
        .as_widget_mut()
        .layout(&mut g_tree, &renderer, &g_limits);

    msgs.clear();
    let wheel_grid = iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -80.0 },
    });
    let mut shell = Shell::new(&mut msgs);
    g_el.as_widget_mut().update(
        &mut g_tree,
        &wheel_grid,
        Layout::new(&g_node),
        iced::mouse::Cursor::Available(Point::new(40.0, 40.0)),
        &renderer,
        &mut cb,
        &mut shell,
        &g_viewport,
    );
    assert_eq!(
        msgs,
        vec![Msg::Measured(VirtualScrollMetrics {
            offset: 80.0,
            viewport: 500.0,
        })]
    );

    // 4. virtual_table_measured with a 40px sticky header inside a 400x540 container reports
    // body viewport height == 500px (excluding header height).
    let mut t_el: Element<'_, Msg> = virtual_table_measured(
        Some("measured-table"),
        Some(
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(40.0))
                .into(),
        ),
        &items,
        VirtualWindowConfig::new(items.len(), 36.0)
            .with_viewport_size(0.0)
            .with_overscan(1),
        Msg::Measured,
        |_item, _idx| {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(36.0))
                .into()
        },
    );
    let mut t_tree = Tree::new(&t_el);
    let t_viewport = Rectangle::with_size(Size::new(400.0, 540.0));
    let t_limits = Limits::new(Size::ZERO, t_viewport.size());
    let t_node = t_el
        .as_widget_mut()
        .layout(&mut t_tree, &renderer, &t_limits);

    msgs.clear();
    let wheel_table = iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -90.0 },
    });
    let mut shell = Shell::new(&mut msgs);
    t_el.as_widget_mut().update(
        &mut t_tree,
        &wheel_table,
        Layout::new(&t_node),
        iced::mouse::Cursor::Available(Point::new(50.0, 120.0)),
        &renderer,
        &mut cb,
        &mut shell,
        &t_viewport,
    );
    assert_eq!(
        msgs,
        vec![Msg::Measured(VirtualScrollMetrics {
            offset: 90.0,
            viewport: 500.0,
        })]
    );

    // 5. Variable-height measured_sizes preserve exact laid-out track height and rendered window.
    let var_items: Vec<usize> = (0..100).collect();
    let var_cfg = VirtualWindowConfig::new(var_items.len(), 40.0)
        .with_viewport_size(300.0)
        .with_overscan(0)
        .with_scroll_offset(200.0)
        .with_measured_size(0, 120.0)
        .with_measured_size(1, 80.0)
        .with_measured_size(2, 200.0);
    // Total = 120 + 80 + 200 + 97 * 40 = 4,280px; at offset 200 viewport [200, 500) -> items [2, 3, 4, 5].
    let mut rendered_var = Vec::new();
    let mut var_el: Element<'_, Msg> = virtual_list_measured(
        Some("var-list"),
        &var_items,
        var_cfg.clone(),
        Msg::Measured,
        |_item, idx| {
            rendered_var.push(idx);
            let h = var_cfg.measured_sizes.get(&idx).copied().unwrap_or(40.0);
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(h))
                .into()
        },
    );
    assert_eq!(rendered_var, vec![2, 3, 4, 5]);
    let mut var_tree = Tree::new(&var_el);
    let var_limits = Limits::new(Size::ZERO, Size::new(300.0, 300.0));
    let var_node = var_el
        .as_widget_mut()
        .layout(&mut var_tree, &renderer, &var_limits);
    let track = &var_node.children()[0];
    assert_eq!(track.bounds().height, 4_280.0);
    assert_eq!(track.children().len(), 3);
    assert_eq!(track.children()[0].bounds().height, 200.0);
    assert_eq!(track.children()[1].bounds().height, 320.0);
    assert_eq!(track.children()[2].bounds().height, 3_760.0);
}

#[test]
fn iced_auto_measured_adapters_measure_variable_items_and_suppress_duplicate_redraws() {
    use std::collections::BTreeMap;

    use draki_plugin_virtual::iced::{
        VirtualItemMeasurement, apply_item_measurement, virtual_grid_auto_measured,
        virtual_list_auto_measured, virtual_table_auto_measured,
    };

    #[derive(Debug, Clone, PartialEq)]
    enum AutoMsg {
        Scroll(VirtualScrollMetrics),
        ItemMeasured(VirtualItemMeasurement),
    }

    let renderer = headless_renderer();
    let heights = [
        45.0_f32, 95.0, 120.0, 60.0, 40.0, 40.0, 40.0, 40.0, 40.0, 40.0,
    ];
    let viewport = Rectangle::with_size(Size::new(300.0, 240.0));
    let limits = Limits::new(Size::ZERO, viewport.size());
    let mut cb = clipboard::Null;

    // 1. Initial render with uniform estimate 40px -> items 0..=5 rendered.
    let mut measured_map: BTreeMap<usize, f32> = BTreeMap::new();
    let mut el: Element<'_, AutoMsg> = virtual_list_auto_measured(
        Some("auto-iced-list"),
        &heights,
        VirtualWindowConfig::new(heights.len(), 40.0)
            .with_viewport_size(240.0)
            .with_overscan(0)
            .with_measured_sizes(measured_map.clone()),
        AutoMsg::Scroll,
        AutoMsg::ItemMeasured,
        |&h, _idx| {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(h))
                .into()
        },
    );

    let mut tree = Tree::new(&el);
    let node = el.as_widget_mut().layout(&mut tree, &renderer, &limits);

    let redraw = iced::Event::Window(iced::window::Event::RedrawRequested(
        iced::time::Instant::now(),
    ));
    let mut msgs = Vec::new();
    let mut shell = Shell::new(&mut msgs);
    el.as_widget_mut().update(
        &mut tree,
        &redraw,
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut cb,
        &mut shell,
        &viewport,
    );

    let extract_measured = |events: &[AutoMsg]| -> Vec<VirtualItemMeasurement> {
        events
            .iter()
            .filter_map(|m| match m {
                AutoMsg::ItemMeasured(v) => Some(*v),
                AutoMsg::Scroll(_) => None,
            })
            .collect()
    };

    // Every visible item reported its true laid-out height!
    let initial_measured = extract_measured(&msgs);
    assert_eq!(
        initial_measured,
        vec![
            VirtualItemMeasurement {
                index: 0,
                size: 45.0
            },
            VirtualItemMeasurement {
                index: 1,
                size: 95.0
            },
            VirtualItemMeasurement {
                index: 2,
                size: 120.0
            },
            VirtualItemMeasurement {
                index: 3,
                size: 60.0
            },
            VirtualItemMeasurement {
                index: 4,
                size: 40.0
            },
            VirtualItemMeasurement {
                index: 5,
                size: 40.0
            },
        ]
    );

    // Second RedrawRequested without size change publishes ZERO duplicate item measurements!
    let mut second_msgs = Vec::new();
    let mut shell2 = Shell::new(&mut second_msgs);
    el.as_widget_mut().update(
        &mut tree,
        &redraw,
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut cb,
        &mut shell2,
        &viewport,
    );
    assert!(extract_measured(&second_msgs).is_empty());

    // Apply measurements to map and re-render -> track height matches exact sum (560px) and
    // redrawing with known sizes emits ZERO redundant item measurements!
    for m in initial_measured {
        assert!(apply_item_measurement(&mut measured_map, m.index, m.size));
    }
    let mut el2: Element<'_, AutoMsg> = virtual_list_auto_measured(
        Some("auto-iced-list"),
        &heights,
        VirtualWindowConfig::new(heights.len(), 40.0)
            .with_viewport_size(240.0)
            .with_overscan(0)
            .with_measured_sizes(measured_map.clone()),
        AutoMsg::Scroll,
        AutoMsg::ItemMeasured,
        |&h, _idx| {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(h))
                .into()
        },
    );
    let mut tree2 = Tree::new(&el2);
    let node2 = el2.as_widget_mut().layout(&mut tree2, &renderer, &limits);
    // Exact total height = 45 + 95 + 120 + 60 + 6*40 = 560px!
    assert_eq!(node2.children()[0].bounds().height, 560.0);

    let mut settled_msgs = Vec::new();
    let mut shell3 = Shell::new(&mut settled_msgs);
    el2.as_widget_mut().update(
        &mut tree2,
        &redraw,
        Layout::new(&node2),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut cb,
        &mut shell3,
        &viewport,
    );
    assert!(extract_measured(&settled_msgs).is_empty());

    // 2. Horizontal auto-measured list measures item widths.
    let widths = [80.0_f32, 130.0, 90.0];
    let mut h_el: Element<'_, AutoMsg> = virtual_list_auto_measured(
        Some("auto-h-list"),
        &widths,
        VirtualWindowConfig::new(widths.len(), 100.0)
            .with_viewport_size(300.0)
            .with_horizontal(true),
        AutoMsg::Scroll,
        AutoMsg::ItemMeasured,
        |&w, _idx| {
            Space::new()
                .width(Length::Fixed(w))
                .height(Length::Fixed(40.0))
                .into()
        },
    );
    let mut h_tree = Tree::new(&h_el);
    let h_node = h_el.as_widget_mut().layout(&mut h_tree, &renderer, &limits);
    let mut h_msgs = Vec::new();
    let mut h_shell = Shell::new(&mut h_msgs);
    h_el.as_widget_mut().update(
        &mut h_tree,
        &redraw,
        Layout::new(&h_node),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut cb,
        &mut h_shell,
        &viewport,
    );
    assert_eq!(
        extract_measured(&h_msgs),
        vec![
            VirtualItemMeasurement {
                index: 0,
                size: 80.0
            },
            VirtualItemMeasurement {
                index: 1,
                size: 130.0
            },
            VirtualItemMeasurement {
                index: 2,
                size: 90.0
            },
        ]
    );

    // 3. `virtual_grid_auto_measured` and `virtual_table_auto_measured` measure laid-out items cleanly.
    let grid_heights = [55.0_f32, 75.0, 65.0, 85.0];
    let mut g_el: Element<'_, AutoMsg> = virtual_grid_auto_measured(
        Some("auto-iced-grid"),
        &grid_heights,
        VirtualWindowConfig::new(grid_heights.len(), 50.0)
            .with_lanes(2)
            .with_viewport_size(240.0),
        AutoMsg::Scroll,
        AutoMsg::ItemMeasured,
        |&h, _idx| {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(h))
                .into()
        },
    );
    let mut g_tree = Tree::new(&g_el);
    let g_node = g_el.as_widget_mut().layout(&mut g_tree, &renderer, &limits);
    let mut g_msgs = Vec::new();
    let mut g_shell = Shell::new(&mut g_msgs);
    g_el.as_widget_mut().update(
        &mut g_tree,
        &redraw,
        Layout::new(&g_node),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut cb,
        &mut g_shell,
        &viewport,
    );
    let mut g_measured = extract_measured(&g_msgs);
    g_measured.sort_by_key(|m| m.index);
    assert_eq!(
        g_measured,
        vec![
            VirtualItemMeasurement {
                index: 0,
                size: 55.0
            },
            VirtualItemMeasurement {
                index: 1,
                size: 75.0
            },
            VirtualItemMeasurement {
                index: 2,
                size: 65.0
            },
            VirtualItemMeasurement {
                index: 3,
                size: 85.0
            },
        ]
    );

    let mut tbl_el: Element<'_, AutoMsg> = virtual_table_auto_measured(
        Some("auto-iced-table"),
        Some(text("Header").into()),
        &[62.0_f32, 88.0],
        VirtualWindowConfig::new(2, 40.0).with_viewport_size(200.0),
        AutoMsg::Scroll,
        AutoMsg::ItemMeasured,
        |&h, _idx| {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(h))
                .into()
        },
    );
    let mut tbl_tree = Tree::new(&tbl_el);
    let tbl_node = tbl_el
        .as_widget_mut()
        .layout(&mut tbl_tree, &renderer, &limits);
    let mut tbl_msgs = Vec::new();
    let mut tbl_shell = Shell::new(&mut tbl_msgs);
    tbl_el.as_widget_mut().update(
        &mut tbl_tree,
        &redraw,
        Layout::new(&tbl_node),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut cb,
        &mut tbl_shell,
        &viewport,
    );
    assert_eq!(
        extract_measured(&tbl_msgs),
        vec![
            VirtualItemMeasurement {
                index: 0,
                size: 62.0
            },
            VirtualItemMeasurement {
                index: 1,
                size: 88.0
            },
        ]
    );
}

#[test]
fn iced_keyed_size_cache_isolates_lists_and_min_size_enforces_floor() {
    use draki_plugin_virtual::VirtualItemMeasurement;
    use draki_plugin_virtual::iced::{
        clear_iced_item_size_cache, iced_apply_cached_sizes, iced_cached_item_sizes,
        iced_record_item_measurement, min_size,
    };

    clear_iced_item_size_cache("list-a");
    clear_iced_item_size_cache("list-b");

    assert!(iced_record_item_measurement(
        "list-a",
        VirtualItemMeasurement {
            index: 0,
            size: 96.0
        },
    ));
    assert!(!iced_record_item_measurement(
        "list-a",
        VirtualItemMeasurement {
            index: 0,
            size: 96.2
        },
    ));
    assert!(iced_record_item_measurement(
        "list-b",
        VirtualItemMeasurement {
            index: 0,
            size: 48.0
        },
    ));

    let cfg_a = iced_apply_cached_sizes("list-a", 10, VirtualWindowConfig::new(10, 40.0));
    let cfg_b = iced_apply_cached_sizes("list-b", 10, VirtualWindowConfig::new(10, 40.0));
    assert_eq!(cfg_a.measured_sizes.get(&0), Some(&96.0));
    assert_eq!(cfg_b.measured_sizes.get(&0), Some(&48.0));

    // Shrink eviction drops out-of-bounds indices without affecting the other list.
    assert!(iced_record_item_measurement(
        "list-a",
        VirtualItemMeasurement {
            index: 5,
            size: 140.0
        },
    ));
    let shrunk = iced_apply_cached_sizes("list-a", 2, VirtualWindowConfig::new(2, 40.0));
    assert_eq!(
        shrunk.measured_sizes.keys().copied().collect::<Vec<_>>(),
        vec![0]
    );
    assert_eq!(iced_cached_item_sizes("list-b").get(&0), Some(&48.0));

    clear_iced_item_size_cache("list-a");
    clear_iced_item_size_cache("list-b");

    // `min_size` enforces minimum dimensions clamped to parent max limits.
    let renderer = headless_renderer();
    let mut el: Element<'_, Msg> = min_size(
        Space::new()
            .width(Length::Fixed(40.0))
            .height(Length::Fixed(20.0)),
        180.0,
        120.0,
    );
    let mut tree = Tree::new(&el);
    let limits = Limits::new(Size::ZERO, Size::new(300.0, 200.0));
    let node = el.as_widget_mut().layout(&mut tree, &renderer, &limits);
    assert_eq!(node.bounds().size(), Size::new(180.0, 120.0));

    let tight_limits = Limits::new(Size::ZERO, Size::new(100.0, 80.0));
    let tight_node = el
        .as_widget_mut()
        .layout(&mut tree, &renderer, &tight_limits);
    assert_eq!(tight_node.bounds().size(), Size::new(100.0, 80.0));
}

#[test]
fn iced_zero_clone_cached_window_and_render_use_cache_without_cloning_cfg_map() {
    use draki_plugin_virtual::iced::{
        clear_iced_item_size_cache, iced_cached_item_sizes, iced_record_item_measurement,
        iced_should_update_cached_window, virtual_list_auto_measured,
    };
    use draki_plugin_virtual::{
        VirtualItemMeasurement, should_update_virtual_window_with_extra_sizes,
    };

    #[allow(dead_code)]
    #[derive(Debug, Clone)]
    enum ZeroCloneMsg {
        Scroll(VirtualScrollMetrics),
        Measure(VirtualItemMeasurement),
    }

    let key = "zero-clone-iced-list";
    clear_iced_item_size_cache(key);

    assert!(iced_record_item_measurement(
        key,
        VirtualItemMeasurement {
            index: 0,
            size: 120.0,
        },
    ));
    assert!(iced_record_item_measurement(
        key,
        VirtualItemMeasurement {
            index: 1,
            size: 80.0,
        },
    ));
    assert!(iced_record_item_measurement(
        key,
        VirtualItemMeasurement {
            index: 2,
            size: 200.0,
        },
    ));

    // Config has an EMPTY measured_sizes map (no iced_apply_cached_sizes BTreeMap clone).
    let base_cfg = VirtualWindowConfig::new(100, 40.0)
        .with_viewport_size(300.0)
        .with_overscan(0)
        .with_scroll_offset(200.0);
    assert!(base_cfg.measured_sizes.is_empty());

    // 1. iced_should_update_cached_window and should_update_virtual_window_with_extra_sizes
    //    consult cached variable heights directly without cloning base_cfg.
    let snapshot = iced_cached_item_sizes(key);
    assert!(!iced_should_update_cached_window(
        key, &base_cfg, 10.0, 300.0, 90.0, 300.0
    ));
    assert_eq!(
        iced_should_update_cached_window(key, &base_cfg, 10.0, 300.0, 125.0, 300.0),
        should_update_virtual_window_with_extra_sizes(
            &base_cfg,
            10.0,
            300.0,
            125.0,
            300.0,
            Some(&snapshot),
        )
    );
    assert!(iced_should_update_cached_window(
        key, &base_cfg, 10.0, 300.0, 125.0, 300.0
    ));

    // 2. virtual_list_auto_measured reads ICED_ITEM_SIZE_CACHES directly during render
    //    even when base_cfg.measured_sizes is empty:
    //    total = 120 + 80 + 200 + 97 * 40 = 4,280px; at offset 200 -> items [2, 3, 4, 5].
    let renderer = headless_renderer();
    let items: Vec<usize> = (0..100).collect();
    let mut rendered = Vec::new();
    let mut el: Element<'_, ZeroCloneMsg> = virtual_list_auto_measured(
        Some(key),
        &items,
        base_cfg,
        ZeroCloneMsg::Scroll,
        ZeroCloneMsg::Measure,
        |_item, idx| {
            rendered.push(idx);
            let h = match idx {
                0 => 120.0,
                1 => 80.0,
                2 => 200.0,
                _ => 40.0,
            };
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(h))
                .into()
        },
    );
    assert_eq!(rendered, vec![2, 3, 4, 5]);
    let mut tree = Tree::new(&el);
    let node = el.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &Limits::new(Size::ZERO, Size::new(300.0, 300.0)),
    );
    assert_eq!(node.children()[0].bounds().height, 4_280.0);

    clear_iced_item_size_cache(key);
}

#[test]
fn iced_virtual_list_preserves_initial_scroll_offset_across_zero_bounds_frame1_and_live_frame2() {
    let renderer = headless_renderer();
    let items: Vec<usize> = (0..100).collect();
    let mut cb = clipboard::Null;
    let redraw = iced::Event::Window(iced::window::Event::RedrawRequested(
        iced::time::Instant::now(),
    ));

    // Frame 1: initial scroll_offset = 400.0 while bounds are 0x0 before first real window layout.
    let cfg_f1 = VirtualWindowConfig::new(items.len(), 40.0)
        .with_viewport_size(0.0)
        .with_overscan(0)
        .with_scroll_offset(400.0);
    let mut el_f1: Element<'_, Msg> = virtual_list_measured(
        Some("iced-init-offset"),
        &items,
        cfg_f1,
        Msg::Measured,
        |_item, _idx| {
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(40.0))
                .into()
        },
    );
    let mut tree = Tree::new(&el_f1);
    let zero_vp = Rectangle::with_size(Size::ZERO);
    let node_f1 =
        el_f1
            .as_widget_mut()
            .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, Size::ZERO));
    let mut msgs_f1 = Vec::new();
    let mut shell_f1 = Shell::new(&mut msgs_f1);
    el_f1.as_widget_mut().update(
        &mut tree,
        &redraw,
        Layout::new(&node_f1),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut cb,
        &mut shell_f1,
        &zero_vp,
    );
    for msg in &msgs_f1 {
        if let Msg::Measured(metrics) = msg {
            assert_eq!(
                metrics.offset, 400.0,
                "Frame 1 must not snap initial offset to 0.0"
            );
        }
    }

    // Frame 2: live 800x600 viewport arrives -> Scrollable state syncs to 400.0 and renders items 10..25.
    let mut rendered_f2 = Vec::new();
    let cfg_f2 = VirtualWindowConfig::new(items.len(), 40.0)
        .with_viewport_size(600.0)
        .with_overscan(0)
        .with_scroll_offset(400.0);
    let mut el_f2: Element<'_, Msg> = virtual_list_measured(
        Some("iced-init-offset"),
        &items,
        cfg_f2,
        Msg::Measured,
        |_item, idx| {
            rendered_f2.push(idx);
            Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(40.0))
                .into()
        },
    );
    assert_eq!(rendered_f2, (10..25).collect::<Vec<_>>());
    tree.diff(&el_f2);
    let live_vp = Rectangle::with_size(Size::new(800.0, 600.0));
    let node_f2 = el_f2.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &Limits::new(Size::ZERO, live_vp.size()),
    );
    let mut msgs_f2 = Vec::new();
    let mut shell_f2 = Shell::new(&mut msgs_f2);
    el_f2.as_widget_mut().update(
        &mut tree,
        &redraw,
        Layout::new(&node_f2),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut cb,
        &mut shell_f2,
        &live_vp,
    );
    assert_eq!(
        msgs_f2,
        vec![Msg::Measured(VirtualScrollMetrics {
            offset: 400.0,
            viewport: 600.0,
        })]
    );
}

#[test]
fn iced_virtual_list_extras_scroll_to_index_clamping_end_reached_and_id_cache() {
    use draki_plugin_virtual::ScrollAlignment;
    use draki_plugin_virtual::iced::{
        IcedVirtualListExtras, clear_iced_item_size_cache, iced_check_end_reached,
        iced_sync_scroll_to_index, virtual_list_with_extras,
    };

    let renderer = headless_renderer();

    // 1. Empty slice with `empty` placeholder calls render_item 0 times and lays out cleanly.
    let empty_items: Vec<usize> = Vec::new();
    let mut called = 0usize;
    let mut empty_el: Element<'_, Msg> = virtual_list_with_extras(
        Some("iced-empty-slot"),
        &empty_items,
        VirtualWindowConfig::new(0, 40.0).with_viewport_size(240.0),
        IcedVirtualListExtras {
            header: Some(text("Hdr").into()),
            footer: Some(text("Ftr").into()),
            empty: Some(text("Nothing here").into()),
        },
        Msg::Scrolled,
        |_, _| {
            called += 1;
            text("never").into()
        },
    );
    assert_eq!(called, 0);
    let mut empty_tree = Tree::new(&empty_el);
    let empty_node = empty_el.as_widget_mut().layout(
        &mut empty_tree,
        &renderer,
        &Limits::new(Size::ZERO, Size::new(300.0, 240.0)),
    );
    assert_eq!(empty_node.bounds().size(), Size::new(300.0, 240.0));

    // 2. Non-empty slice with header + footer mounts [header, virtual_lane, footer] and exercises
    //    the LRU-capped widget Id store across > 256 unique ids.
    let items: Vec<usize> = (0..50).collect();
    for idx in 0..270 {
        let id = format!("iced-id-cache-{idx}");
        let _el: Element<'_, Msg> = virtual_list(
            Some(&id),
            &items,
            VirtualWindowConfig::new(items.len(), 32.0).with_viewport_size(160.0),
            Msg::Scrolled,
            |_, _| {
                Space::new()
                    .width(Length::Fill)
                    .height(Length::Fixed(32.0))
                    .into()
            },
        );
    }

    // 3. iced_sync_scroll_to_index clamps out-of-bounds indices and deduplicates steady re-renders,
    //    while iced_check_end_reached fires once per item count.
    let key = "iced-scroll-helpers";
    clear_iced_item_size_cache(key);
    let cfg = VirtualWindowConfig::new(100, 40.0).with_viewport_size(200.0);
    assert_eq!(
        iced_sync_scroll_to_index(key, Some(500), ScrollAlignment::End, &cfg),
        Some(3_800.0)
    );
    assert_eq!(
        iced_sync_scroll_to_index(key, Some(500), ScrollAlignment::End, &cfg),
        None
    );
    assert!(!iced_check_end_reached(
        key,
        &cfg.clone().with_scroll_offset(0.0),
        1
    ));
    assert!(iced_check_end_reached(
        key,
        &cfg.clone().with_scroll_offset(3_800.0),
        1
    ));
    assert!(!iced_check_end_reached(
        key,
        &cfg.with_scroll_offset(3_800.0),
        1
    ));
    clear_iced_item_size_cache(key);
    clear_iced_item_size_cache("iced-empty-slot");
}
