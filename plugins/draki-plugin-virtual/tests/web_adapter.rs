//! Integration tests for the `draki-web-core` virtual list, grid, and table adapters,
//! including end-to-end scroll event dispatch through `WebTestDriver`.

use draki_plugin_virtual::VirtualWindowConfig;
use draki_plugin_virtual::web::{virtual_grid, virtual_list, virtual_table};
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
}
