//! Integration tests for the `draki-web-core` virtual list, grid, and table adapters,
//! including end-to-end scroll event dispatch through `WebTestDriver`.

use draki_plugin_virtual::VirtualWindowConfig;
use draki_plugin_virtual::web::{
    virtual_grid, virtual_grid_measured, virtual_list, virtual_list_measured, virtual_table,
    virtual_table_measured,
};
use draki_web_core::{
    RenderedElement, WebApplication, WebEffect, WebNode, WebTestDriver, render_tree, text,
};

#[derive(Debug, Clone)]
enum Msg {
    Scrolled(f32),
}

fn extract_indices(elements: &[&RenderedElement]) -> Vec<usize> {
    elements
        .iter()
        .filter_map(|el| el.attrs.get("data-virtual-index")?.parse::<usize>().ok())
        .collect()
}

struct VirtualListApp {
    items: Vec<String>,
    scroll_offset: f32,
    horizontal: bool,
    sticky_indices: Vec<usize>,
}

impl WebApplication for VirtualListApp {
    type Message = Msg;

    fn title(&self) -> String {
        "Virtual List Test".to_string()
    }

    fn update(&mut self, message: Self::Message) -> WebEffect<Self::Message> {
        match message {
            Msg::Scrolled(offset) => self.scroll_offset = offset,
        }
        WebEffect::None
    }

    fn view(&self) -> WebNode<Self::Message> {
        virtual_list(
            "orders-list",
            &self.items,
            VirtualWindowConfig::new(0, 40.0) // stale count=0 must sync to items.len()
                .with_viewport_size(600.0)
                .with_overscan(2)
                .with_horizontal(self.horizontal)
                .with_sticky_indices(self.sticky_indices.clone())
                .with_scroll_offset(self.scroll_offset),
            Msg::Scrolled,
            |item, idx| {
                assert_eq!(item, &self.items[idx]);
                text(format!("{idx}: {item}"))
            },
        )
    }
}

#[test]
fn web_virtual_list_renders_exact_window_and_updates_on_scroll_events() {
    let items: Vec<String> = (0..10_000).map(|i| format!("Order #{i}")).collect();
    let mut driver = WebTestDriver::mount(VirtualListApp {
        items,
        scroll_offset: 0.0,
        horizontal: false,
        sticky_indices: Vec::new(),
    })
    .expect("mount web app");

    // At scroll_offset = 0: exact indices 0..=16 (17 items, NOT 10,000).
    let scroll_el = driver.find_by_id("orders-list").expect("scroll container");
    assert_eq!(
        scroll_el.attrs.get("data-virtual-id").map(String::as_str),
        Some("orders-list")
    );
    assert_eq!(
        scroll_el.attrs.get("data-virtual-count").map(String::as_str),
        Some("10000")
    );
    assert_eq!(
        scroll_el
            .attrs
            .get("data-virtual-rendered-count")
            .map(String::as_str),
        Some("17")
    );
    assert_eq!(
        scroll_el
            .attrs
            .get("data-virtual-total-size")
            .map(String::as_str),
        Some("400000")
    );
    assert_eq!(
        extract_indices(&driver.find_by_attr("data-virtual-item", "orders-list")),
        (0..=16).collect::<Vec<_>>()
    );

    // Leading spacer omitted at offset 0; trailing spacer == 399,320px.
    assert!(driver.find_by_attr("data-virtual-spacer", "leading").is_empty());
    let trailing_top = driver.find_by_attr("data-virtual-spacer", "trailing");
    assert_eq!(trailing_top.len(), 1);
    assert_eq!(
        trailing_top[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("399320")
    );

    // Scroll to 200,000px -> exact indices 4998..=5016 with leading 199,920 & trailing 199,320.
    assert!(driver.scroll("orders-list", 200_000.0));
    assert_eq!(driver.app().scroll_offset, 200_000.0);
    assert_eq!(
        extract_indices(&driver.find_by_attr("data-virtual-item", "orders-list")),
        (4_998..=5_016).collect::<Vec<_>>()
    );
    assert_eq!(
        driver.find_by_attr("data-virtual-spacer", "leading")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("199920")
    );
    assert_eq!(
        driver.find_by_attr("data-virtual-spacer", "trailing")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("199320")
    );

    // Negative / NaN scroll offsets clamp to 0..=16; overflow scroll clamps to 9983..=9999.
    assert!(driver.scroll("orders-list", -500.0));
    assert_eq!(
        extract_indices(&driver.find_by_attr("data-virtual-item", "orders-list")),
        (0..=16).collect::<Vec<_>>()
    );
    assert!(driver.scroll("orders-list", f32::NAN));
    assert_eq!(
        extract_indices(&driver.find_by_attr("data-virtual-item", "orders-list")),
        (0..=16).collect::<Vec<_>>()
    );
    assert!(driver.scroll("orders-list", 9_999_999.0));
    assert_eq!(
        extract_indices(&driver.find_by_attr("data-virtual-item", "orders-list")),
        (9_983..=9_999).collect::<Vec<_>>()
    );
    assert!(driver.find_by_attr("data-virtual-spacer", "trailing").is_empty());
}

#[test]
fn web_virtual_list_horizontal_and_sticky_scroll_end_to_end() {
    let items: Vec<String> = (0..5_000).map(|i| format!("Col #{i}")).collect();
    let mut driver = WebTestDriver::mount(VirtualListApp {
        items,
        scroll_offset: 0.0,
        horizontal: true,
        sticky_indices: vec![0],
    })
    .expect("mount horizontal sticky app");

    // At top: index 0 is in flow, so no separate sticky wrapper is mounted.
    assert!(driver.find_by_attr("data-virtual-sticky", "orders-list").is_empty());
    let root = driver.find_by_id("orders-list").expect("horizontal root");
    assert_eq!(
        root.attrs
            .get("data-virtual-orientation")
            .map(String::as_str),
        Some("horizontal")
    );
    assert!(driver.html().contains("overflow-x: auto"));

    // Scroll to 4,000px -> index 0 pins in sticky container before flow items 98..=116.
    assert!(driver.scroll("orders-list", 4_000.0));
    assert!(!driver.find_by_attr("data-virtual-sticky", "orders-list").is_empty());
    assert_eq!(
        extract_indices(&driver.find_by_attr("data-virtual-item", "orders-list")),
        std::iter::once(0).chain(98..=116).collect::<Vec<_>>()
    );
    assert_eq!(
        driver.find_by_attr("data-virtual-spacer", "leading")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("3920")
    );
    assert!(driver.html().contains("width: 3920px"));
}

#[test]
fn web_virtual_grid_and_table_scroll_events_sticky_headers_and_empty_states() {
    // 1. Multi-lane virtual grid with sticky item + WebTestDriver::scroll.
    struct GridApp {
        items: Vec<usize>,
        offset: f32,
    }
    impl WebApplication for GridApp {
        type Message = Msg;
        fn title(&self) -> String {
            "Grid".into()
        }
        fn update(&mut self, msg: Msg) -> WebEffect<Msg> {
            let Msg::Scrolled(y) = msg;
            self.offset = y;
            WebEffect::None
        }
        fn view(&self) -> WebNode<Msg> {
            virtual_grid(
                "gallery-grid",
                &self.items,
                VirtualWindowConfig::new(self.items.len(), 120.0)
                    .with_lanes(4)
                    .with_gap(8.0)
                    .with_viewport_size(600.0)
                    .with_overscan(1)
                    .with_sticky_indices(vec![0])
                    .with_scroll_offset(self.offset),
                Msg::Scrolled,
                |item, idx| {
                    assert_eq!(*item, idx);
                    text(format!("Card {idx}"))
                },
            )
        }
    }

    let mut grid_driver = WebTestDriver::mount(GridApp {
        items: (0..10_000).collect(),
        offset: 0.0,
    })
    .expect("mount grid");
    assert!(grid_driver.scroll("gallery-grid", 12_800.0));

    let grid_root = grid_driver
        .find_by_id("gallery-grid")
        .expect("grid scroll container");
    assert_eq!(
        grid_root.attrs.get("data-virtual-kind").map(String::as_str),
        Some("grid")
    );
    assert_eq!(
        grid_root.attrs.get("data-virtual-lanes").map(String::as_str),
        Some("4")
    );
    assert!(!grid_driver.find_by_attr("data-virtual-sticky", "gallery-grid").is_empty());
    // Sticky DOM precedes scroll lanes; rows 99..=105 rendered lane-by-lane.
    let expected_grid_dom: Vec<usize> = std::iter::once(0)
        .chain((0..4).flat_map(|lane| (99..=105).map(move |row| row * 4 + lane)))
        .collect();
    assert_eq!(
        extract_indices(&grid_driver.find_by_attr("data-virtual-item", "gallery-grid")),
        expected_grid_dom
    );

    // 2. Virtual table with sticky header + WebTestDriver::scroll + DOM order check.
    struct TableApp {
        items: Vec<usize>,
        offset: f32,
    }
    impl WebApplication for TableApp {
        type Message = Msg;
        fn title(&self) -> String {
            "Table".into()
        }
        fn update(&mut self, msg: Msg) -> WebEffect<Msg> {
            let Msg::Scrolled(y) = msg;
            self.offset = y;
            WebEffect::None
        }
        fn view(&self) -> WebNode<Msg> {
            virtual_table(
                "users-table",
                Some(text("ID | Email")),
                &self.items,
                VirtualWindowConfig::new(self.items.len(), 36.0)
                    .with_viewport_size(540.0)
                    .with_overscan(2)
                    .with_scroll_offset(self.offset),
                Msg::Scrolled,
                |item, idx| {
                    assert_eq!(*item, idx);
                    text(format!("Row {idx}"))
                },
            )
        }
    }

    let mut table_driver = WebTestDriver::mount(TableApp {
        items: (0..10_000).collect(),
        offset: 0.0,
    })
    .expect("mount table");
    assert!(table_driver.scroll("users-table", 36_000.0));
    assert_eq!(
        extract_indices(&table_driver.find_by_attr("data-virtual-item", "users-table")),
        (998..=1_016).collect::<Vec<_>>()
    );
    assert!(
        !table_driver
            .find_by_attr("data-virtual-table-header", "users-table")
            .is_empty()
    );
    assert!(table_driver.html().contains("ID | Email"));

    // Verify structured DOM ordering (header precedes body) via render_tree.
    let table_rendered = render_tree(&table_driver.app().view(), None);
    let header_pos = table_rendered
        .elements
        .iter()
        .position(|el| {
            el.attrs
                .get("data-virtual-table-header")
                .map(String::as_str)
                == Some("users-table")
        })
        .expect("sticky table header");
    let body_pos = table_rendered
        .elements
        .iter()
        .position(|el| el.id.as_deref() == Some("users-table"))
        .expect("scrollable table body");
    assert!(header_pos < body_pos);

    // 3. Table with header: None keeps data-virtual-kind="table" directly on scroll container.
    let items: Vec<usize> = (0..100).collect();
    let headless_tbl = virtual_table(
        "no-hdr",
        None,
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(200.0)
            .with_overscan(0),
        Msg::Scrolled,
        |_, idx| text(format!("Row {idx}")),
    );
    let t_rendered = render_tree(&headless_tbl, None);
    assert_eq!(
        t_rendered
            .find_by_id("no-hdr")
            .unwrap()
            .attrs
            .get("data-virtual-kind")
            .map(String::as_str),
        Some("table")
    );
    assert!(
        t_rendered
            .find_by_attr("data-virtual-table-header", "no-hdr")
            .is_empty()
    );
    assert_eq!(
        extract_indices(&t_rendered.find_by_attr("data-virtual-item", "no-hdr")),
        vec![0, 1, 2, 3, 4]
    );

    // 4. Empty slice with stale count, padding, viewport_size=0 (WebLength::Fill), and sticky_indices.
    let empty: Vec<String> = Vec::new();
    let mut empty_calls = 0usize;
    let empty_node = virtual_list(
        "empty-list",
        &empty,
        VirtualWindowConfig::new(500, 40.0)
            .with_padding(12.0, 18.0)
            .with_viewport_size(0.0)
            .with_gap(f32::NAN)
            .with_sticky_indices(vec![0]),
        Msg::Scrolled,
        |_, _| {
            empty_calls += 1;
            text("never")
        },
    );
    assert_eq!(empty_calls, 0);
    let rendered_empty = render_tree(&empty_node, None);
    let empty_root = rendered_empty.find_by_id("empty-list").expect("empty root");
    assert_eq!(
        empty_root.attrs.get("data-virtual-count").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        empty_root
            .attrs
            .get("data-virtual-rendered-count")
            .map(String::as_str),
        Some("0")
    );
    assert_eq!(
        empty_root
            .attrs
            .get("data-virtual-total-size")
            .map(String::as_str),
        Some("30")
    );
    assert!(
        rendered_empty
            .find_by_attr("data-virtual-item", "empty-list")
            .is_empty()
    );
    assert_eq!(
        rendered_empty.find_by_attr("data-virtual-spacer", "leading")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("12")
    );
    assert_eq!(
        rendered_empty.find_by_attr("data-virtual-spacer", "trailing")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("18")
    );
    assert_eq!(
        empty_root
            .attrs
            .get("data-virtual-viewport-auto")
            .map(String::as_str),
        Some("true")
    );
    assert!(!empty_root.attrs.contains_key("data-virtual-measured"));
}

#[test]
fn web_adapters_honor_variable_heights_and_emit_measured_and_auto_viewport_attrs() {
    // 1. Variable-height list via WebTestDriver: exact total size, item starts/sizes, and spacers.
    struct VariableListApp {
        items: Vec<usize>,
        offset: f32,
    }
    impl WebApplication for VariableListApp {
        type Message = Msg;
        fn title(&self) -> String {
            "Variable List".into()
        }
        fn update(&mut self, msg: Msg) -> WebEffect<Msg> {
            let Msg::Scrolled(y) = msg;
            self.offset = y;
            WebEffect::None
        }
        fn view(&self) -> WebNode<Msg> {
            virtual_list(
                "var-list",
                &self.items,
                VirtualWindowConfig::new(self.items.len(), 40.0)
                    .with_viewport_size(300.0)
                    .with_overscan(0)
                    .with_scroll_offset(self.offset)
                    .with_measured_size(0, 120.0)
                    .with_measured_size(1, 80.0)
                    .with_measured_size(2, 200.0),
                Msg::Scrolled,
                |_item, idx| text(format!("Row {idx}")),
            )
        }
    }

    let mut driver = WebTestDriver::mount(VariableListApp {
        items: (0..100).collect(),
        offset: 0.0,
    })
    .expect("mount variable list");

    let root = driver.find_by_id("var-list").expect("var-list root");
    assert_eq!(
        root.attrs.get("data-virtual-measured").map(String::as_str),
        Some("true")
    );
    assert!(!root.attrs.contains_key("data-virtual-viewport-auto"));
    assert_eq!(
        root.attrs
            .get("data-virtual-total-size")
            .map(String::as_str),
        Some("4280")
    );
    let top_items = driver.find_by_attr("data-virtual-item", "var-list");
    assert_eq!(extract_indices(&top_items), vec![0, 1, 2]);
    assert_eq!(
        top_items
            .iter()
            .map(|el| el.attrs.get("data-virtual-start").unwrap().as_str())
            .collect::<Vec<_>>(),
        vec!["0", "120", "200"]
    );
    assert_eq!(
        top_items
            .iter()
            .map(|el| el.attrs.get("data-virtual-size").unwrap().as_str())
            .collect::<Vec<_>>(),
        vec!["120", "80", "200"]
    );
    assert_eq!(
        driver.find_by_attr("data-virtual-spacer", "trailing")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("3880")
    );

    // Scroll to 200px -> renders [2, 3, 4, 5] with leading spacer 200 and trailing spacer 3760.
    assert!(driver.scroll("var-list", 200.0));
    assert_eq!(
        extract_indices(&driver.find_by_attr("data-virtual-item", "var-list")),
        vec![2, 3, 4, 5]
    );
    assert_eq!(
        driver.find_by_attr("data-virtual-spacer", "leading")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("200")
    );
    assert_eq!(
        driver.find_by_attr("data-virtual-spacer", "trailing")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("3760")
    );

    // 2. Multi-lane masonry grid with measured_sizes and auto viewport (viewport_size <= 0).
    let masonry_items: Vec<usize> = (0..6).collect();
    let grid_node = virtual_grid(
        "var-grid",
        &masonry_items,
        VirtualWindowConfig::new(masonry_items.len(), 50.0)
            .with_lanes(2)
            .with_gap(10.0)
            .with_viewport_size(0.0)
            .with_overscan(0)
            .with_measured_size(0, 140.0)
            .with_measured_size(1, 40.0),
        Msg::Scrolled,
        |_item, idx| text(format!("Tile {idx}")),
    );
    let grid_tree = render_tree(&grid_node, None);
    let grid_root = grid_tree.find_by_id("var-grid").expect("var-grid root");
    assert_eq!(
        grid_root
            .attrs
            .get("data-virtual-measured")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        grid_root
            .attrs
            .get("data-virtual-viewport-auto")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        grid_root
            .attrs
            .get("data-virtual-total-size")
            .map(String::as_str),
        Some("220")
    );
    // Lane 0 renders [0, 4], lane 1 renders [1, 2, 3, 5] with exact per-item lanes, starts, sizes.
    let grid_items = grid_tree.find_by_attr("data-virtual-item", "var-grid");
    assert_eq!(extract_indices(&grid_items), vec![0, 4, 1, 2, 3, 5]);
    assert_eq!(
        grid_items
            .iter()
            .map(|el| el.attrs.get("data-virtual-lane").unwrap().as_str())
            .collect::<Vec<_>>(),
        vec!["0", "0", "1", "1", "1", "1"]
    );
    assert_eq!(
        grid_items
            .iter()
            .map(|el| el.attrs.get("data-virtual-start").unwrap().as_str())
            .collect::<Vec<_>>(),
        vec!["0", "150", "0", "50", "110", "170"]
    );
    assert_eq!(
        grid_items
            .iter()
            .map(|el| el.attrs.get("data-virtual-size").unwrap().as_str())
            .collect::<Vec<_>>(),
        vec!["140", "50", "40", "50", "50", "50"]
    );

    // 3. Horizontal variable-width list with NaN viewport emits both attrs and horizontal spacers.
    let items: Vec<usize> = (0..100).collect();
    let h_node = virtual_list(
        "var-h-list",
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(f32::NAN)
            .with_horizontal(true)
            .with_overscan(0)
            .with_scroll_offset(200.0)
            .with_measured_size(0, 120.0)
            .with_measured_size(1, 80.0)
            .with_measured_size(2, 200.0),
        Msg::Scrolled,
        |_item, idx| text(format!("Col {idx}")),
    );
    let h_tree = render_tree(&h_node, None);
    let h_root = h_tree.find_by_id("var-h-list").expect("var-h-list root");
    assert_eq!(
        h_root.attrs.get("data-virtual-measured").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        h_root
            .attrs
            .get("data-virtual-viewport-auto")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        h_tree.find_by_attr("data-virtual-spacer", "leading")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("200")
    );

    // 4. virtual_table inherits both data-virtual-measured and data-virtual-viewport-auto
    // and renders exact variable-height rows and spacers (fallback 600px viewport -> 0..=10).
    let table_node = virtual_table(
        "var-table",
        Some(text("Header")),
        &items,
        VirtualWindowConfig::new(items.len(), 40.0)
            .with_viewport_size(-1.0)
            .with_overscan(0)
            .with_measured_size(0, 200.0),
        Msg::Scrolled,
        |_item, idx| text(format!("Row {idx}")),
    );
    let table_tree = render_tree(&table_node, None);
    let table_body = table_tree.find_by_id("var-table").expect("table body");
    assert_eq!(
        table_body
            .attrs
            .get("data-virtual-measured")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        table_body
            .attrs
            .get("data-virtual-viewport-auto")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        table_body
            .attrs
            .get("data-virtual-total-size")
            .map(String::as_str),
        Some("4160")
    );
    let table_rows = table_tree.find_by_attr("data-virtual-item", "var-table");
    assert_eq!(extract_indices(&table_rows), (0..=10).collect::<Vec<_>>());
    assert_eq!(
        table_rows[0]
            .attrs
            .get("data-virtual-size")
            .map(String::as_str),
        Some("200")
    );
    assert_eq!(
        table_rows[1]
            .attrs
            .get("data-virtual-start")
            .map(String::as_str),
        Some("200")
    );
    assert_eq!(
        table_tree.find_by_attr("data-virtual-spacer", "trailing")[0]
            .attrs
            .get("data-virtual-spacer-size")
            .map(String::as_str),
        Some("3560")
    );
}

#[test]
fn web_measured_adapters_dispatch_axis_resize_events_and_dynamically_resize_window() {
    #[derive(Debug, Clone)]
    enum MeasuredMsg {
        Scrolled(f32),
        Resized(f32),
    }

    // 1. Vertical virtual_list_measured: projects height (not width) and dynamically shrinks/expands window.
    struct MeasuredListApp {
        items: Vec<usize>,
        offset: f32,
        viewport: f32,
        horizontal: bool,
    }
    impl WebApplication for MeasuredListApp {
        type Message = MeasuredMsg;
        fn title(&self) -> String {
            "Measured List".into()
        }
        fn update(&mut self, msg: MeasuredMsg) -> WebEffect<MeasuredMsg> {
            match msg {
                MeasuredMsg::Scrolled(off) => self.offset = off,
                MeasuredMsg::Resized(vp) => self.viewport = vp,
            }
            WebEffect::None
        }
        fn view(&self) -> WebNode<MeasuredMsg> {
            virtual_list_measured(
                "measured-list",
                &self.items,
                VirtualWindowConfig::new(self.items.len(), 40.0)
                    .with_viewport_size(self.viewport)
                    .with_overscan(0)
                    .with_horizontal(self.horizontal)
                    .with_scroll_offset(self.offset),
                MeasuredMsg::Scrolled,
                MeasuredMsg::Resized,
                |_item, idx| text(format!("Item {idx}")),
            )
        }
    }

    let mut v_driver = WebTestDriver::mount(MeasuredListApp {
        items: (0..1_000).collect(),
        offset: 0.0,
        viewport: 0.0,
        horizontal: false,
    })
    .expect("mount vertical measured list");

    // Starts at viewport = 0.0 (auto fallback 600px -> 15 items: 0..=14).
    let initial_root = v_driver.find_by_id("measured-list").expect("measured root");
    assert_eq!(
        initial_root
            .attrs
            .get("data-virtual-viewport-auto")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        extract_indices(&v_driver.find_by_attr("data-virtual-item", "measured-list")),
        (0..=14).collect::<Vec<_>>()
    );

    // Shrink viewport height to 160px (width 900px must be ignored for vertical list) -> 4 items (0..=3).
    assert!(v_driver.resize("measured-list", 900.0, 160.0));
    assert_eq!(v_driver.app().viewport, 160.0);
    assert!(
        !v_driver
            .find_by_id("measured-list")
            .unwrap()
            .attrs
            .contains_key("data-virtual-viewport-auto")
    );
    assert_eq!(
        extract_indices(&v_driver.find_by_attr("data-virtual-item", "measured-list")),
        vec![0, 1, 2, 3]
    );

    // Scroll to 400px -> indices 10..=13, then expand height to 320px -> indices 10..=17.
    assert!(v_driver.scroll("measured-list", 400.0));
    assert_eq!(
        extract_indices(&v_driver.find_by_attr("data-virtual-item", "measured-list")),
        vec![10, 11, 12, 13]
    );
    assert!(v_driver.resize("measured-list", 900.0, 320.0));
    assert_eq!(v_driver.app().viewport, 320.0);
    assert_eq!(
        extract_indices(&v_driver.find_by_attr("data-virtual-item", "measured-list")),
        (10..=17).collect::<Vec<_>>()
    );

    // Invalid resize payloads are rejected without mutating viewport state.
    assert!(!v_driver.resize("measured-list", f32::NAN, 200.0));
    assert!(!v_driver.resize("measured-list", 200.0, -50.0));
    assert_eq!(v_driver.app().viewport, 320.0);

    // 2. Horizontal virtual_list_measured: projects width (not height) and dynamically resizes window.
    let mut h_driver = WebTestDriver::mount(MeasuredListApp {
        items: (0..500).collect(),
        offset: 0.0,
        viewport: 0.0,
        horizontal: true,
    })
    .expect("mount horizontal measured list");

    assert!(h_driver.resize("measured-list", 200.0, 900.0));
    assert_eq!(h_driver.app().viewport, 200.0);
    assert_eq!(
        extract_indices(&h_driver.find_by_attr("data-virtual-item", "measured-list")),
        vec![0, 1, 2, 3, 4]
    );

    assert!(h_driver.resize("measured-list", 440.0, 120.0));
    assert_eq!(h_driver.app().viewport, 440.0);
    assert_eq!(
        extract_indices(&h_driver.find_by_attr("data-virtual-item", "measured-list")),
        (0..=10).collect::<Vec<_>>()
    );

    // 3. virtual_grid_measured: multi-lane grid dynamically shrinks and expands rendered rows on resize.
    struct MeasuredGridApp {
        items: Vec<usize>,
        offset: f32,
        viewport: f32,
    }
    impl WebApplication for MeasuredGridApp {
        type Message = MeasuredMsg;
        fn title(&self) -> String {
            "Measured Grid".into()
        }
        fn update(&mut self, msg: MeasuredMsg) -> WebEffect<MeasuredMsg> {
            match msg {
                MeasuredMsg::Scrolled(off) => self.offset = off,
                MeasuredMsg::Resized(vp) => self.viewport = vp,
            }
            WebEffect::None
        }
        fn view(&self) -> WebNode<MeasuredMsg> {
            virtual_grid_measured(
                "measured-grid",
                &self.items,
                VirtualWindowConfig::new(self.items.len(), 100.0)
                    .with_lanes(3)
                    .with_viewport_size(self.viewport)
                    .with_overscan(0)
                    .with_scroll_offset(self.offset),
                MeasuredMsg::Scrolled,
                MeasuredMsg::Resized,
                |_item, idx| text(format!("Tile {idx}")),
            )
        }
    }

    let mut grid_driver = WebTestDriver::mount(MeasuredGridApp {
        items: (0..300).collect(),
        offset: 0.0,
        viewport: 0.0,
    })
    .expect("mount measured grid");

    // 200px height -> 2 rows x 3 lanes = 6 items (lane-by-lane: [0, 3, 1, 4, 2, 5]).
    assert!(grid_driver.resize("measured-grid", 1024.0, 200.0));
    assert_eq!(grid_driver.app().viewport, 200.0);
    assert_eq!(
        extract_indices(&grid_driver.find_by_attr("data-virtual-item", "measured-grid")),
        vec![0, 3, 1, 4, 2, 5]
    );

    // Expand to 400px height -> 4 rows x 3 lanes = 12 items.
    assert!(grid_driver.resize("measured-grid", 1024.0, 400.0));
    assert_eq!(grid_driver.app().viewport, 400.0);
    assert_eq!(
        extract_indices(&grid_driver.find_by_attr("data-virtual-item", "measured-grid")),
        vec![0, 3, 6, 9, 1, 4, 7, 10, 2, 5, 8, 11]
    );

    // 4. virtual_table_measured: sticky header preserved while scrollable body resizes dynamically.
    struct MeasuredTableApp {
        items: Vec<usize>,
        offset: f32,
        viewport: f32,
        with_header: bool,
    }
    impl WebApplication for MeasuredTableApp {
        type Message = MeasuredMsg;
        fn title(&self) -> String {
            "Measured Table".into()
        }
        fn update(&mut self, msg: MeasuredMsg) -> WebEffect<MeasuredMsg> {
            match msg {
                MeasuredMsg::Scrolled(off) => self.offset = off,
                MeasuredMsg::Resized(vp) => self.viewport = vp,
            }
            WebEffect::None
        }
        fn view(&self) -> WebNode<MeasuredMsg> {
            virtual_table_measured(
                "measured-table",
                self.with_header.then(|| text("Header Row")),
                &self.items,
                VirtualWindowConfig::new(self.items.len(), 50.0)
                    .with_viewport_size(self.viewport)
                    .with_overscan(0)
                    .with_scroll_offset(self.offset),
                MeasuredMsg::Scrolled,
                MeasuredMsg::Resized,
                |_item, idx| text(format!("Row {idx}")),
            )
        }
    }

    let mut tbl_driver = WebTestDriver::mount(MeasuredTableApp {
        items: (0..200).collect(),
        offset: 0.0,
        viewport: 0.0,
        with_header: true,
    })
    .expect("mount measured table");

    assert!(tbl_driver.resize("measured-table", 800.0, 150.0));
    assert_eq!(tbl_driver.app().viewport, 150.0);
    assert!(tbl_driver.html().contains("Header Row"));
    assert_eq!(
        extract_indices(&tbl_driver.find_by_attr("data-virtual-item", "measured-table")),
        vec![0, 1, 2]
    );

    assert!(tbl_driver.scroll("measured-table", 250.0));
    assert!(tbl_driver.resize("measured-table", 800.0, 350.0));
    assert_eq!(tbl_driver.app().viewport, 350.0);
    assert_eq!(
        extract_indices(&tbl_driver.find_by_attr("data-virtual-item", "measured-table")),
        (5..=11).collect::<Vec<_>>()
    );

    // Headless virtual_table_measured (header: None) also dispatches resize on the scroll container.
    let mut headless_tbl = WebTestDriver::mount(MeasuredTableApp {
        items: (0..200).collect(),
        offset: 0.0,
        viewport: 0.0,
        with_header: false,
    })
    .expect("mount headless measured table");
    assert!(headless_tbl.resize("measured-table", 640.0, 200.0));
    assert_eq!(headless_tbl.app().viewport, 200.0);
    assert_eq!(
        extract_indices(&headless_tbl.find_by_attr("data-virtual-item", "measured-table")),
        vec![0, 1, 2, 3]
    );

    // 5. Backwards-compatible unmeasured virtual_list does not attach an on_resize handler.
    let mut unmeasured_driver = WebTestDriver::mount(VirtualListApp {
        items: (0..20).map(|i| format!("Row {i}")).collect(),
        scroll_offset: 0.0,
        horizontal: false,
        sticky_indices: Vec::new(),
    })
    .expect("mount unmeasured list");
    assert!(!unmeasured_driver.resize("orders-list", 800.0, 200.0));
}
