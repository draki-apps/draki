//! Declarative `draki-web-core` windowed virtual list, grid, and table adapters backed by
//! [`crate::Virtualizer`].

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use draki_web_core::{
    WebLength, WebNode, WebNodeKind, WebOverflow, WebStyle, column, container, row, scroll_area,
};

use crate::options::VirtualItem;
pub use crate::window::{
    ITEM_MEASURE_EPSILON, VirtualItemMeasurement, VirtualItemSizeCache, apply_item_measurement,
};
use crate::window::{
    VirtualLaneSlice, VirtualWindowConfig, compute_virtual_window, sanitize_non_negative,
};

type ItemMeasureCallback<M> = Rc<dyn Fn(usize, f32) -> M>;

enum WebItemMeasureSink<M> {
    None,
    Callback(ItemMeasureCallback<M>),
    Cache {
        cache: Rc<RefCell<VirtualItemSizeCache>>,
        on_updated: Rc<dyn Fn() -> M>,
    },
}

impl<M> WebItemMeasureSink<M> {
    fn is_enabled(&self) -> bool {
        !matches!(self, Self::None)
    }
}

fn format_metric(value: f32) -> String {
    if !value.is_finite() || value.abs() < 0.0001 {
        "0".to_string()
    } else if (value - value.round()).abs() < 0.0001 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.2}")
    }
}

fn non_shrinking_style() -> WebStyle {
    let mut style = WebStyle::new();
    style.flex_shrink = Some(0.0);
    style
}

fn build_spacer_node<M>(size: f32, horizontal: bool, kind: &'static str) -> WebNode<M> {
    let mut style = non_shrinking_style();
    if horizontal {
        style = style.width(WebLength::Px(size)).height(WebLength::Fill);
    } else {
        style = style.width(WebLength::Fill).height(WebLength::Px(size));
    }
    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children: Vec::new(),
    })
    .data("virtual-spacer", kind)
    .data("virtual-spacer-size", format_metric(size))
    .aria("hidden", "true")
    .style(style)
}

fn wrap_virtual_item<M: 'static>(
    id: &str,
    vi: &VirtualItem,
    horizontal: bool,
    measured_sizes: &BTreeMap<usize, f32>,
    measure_sink: &WebItemMeasureSink<M>,
    child: WebNode<M>,
) -> WebNode<M> {
    let mut style = non_shrinking_style();
    if horizontal {
        style = style.height(WebLength::Fill);
    } else {
        style = style.width(WebLength::Fill);
    }
    let idx = vi.index;
    let mut node = container(child)
        .data("virtual-item", id)
        .data("virtual-index", idx.to_string())
        .data("virtual-item-index", idx.to_string())
        .data("virtual-start", format_metric(vi.start))
        .data("virtual-size", format_metric(vi.size))
        .data("virtual-lane", vi.lane.to_string())
        .style(style);

    match measure_sink {
        WebItemMeasureSink::None => node,
        WebItemMeasureSink::Callback(cb) => {
            let cb = Rc::clone(cb);
            let prev_size = measured_sizes.get(&idx).copied();
            node = node.data("resize-box", "border-box").on_resize_opt(move |w, h| {
                let measured = if horizontal { w } else { h };
                if !measured.is_finite() || measured <= 0.0 {
                    return None;
                }
                if let Some(prev) = prev_size
                    && (prev - measured).abs() < ITEM_MEASURE_EPSILON
                {
                    return None;
                }
                Some(cb(idx, measured))
            });
            node
        }
        WebItemMeasureSink::Cache { cache, on_updated } => {
            let cache = Rc::clone(cache);
            let on_updated = Rc::clone(on_updated);
            node = node.data("resize-box", "border-box").on_resize_opt(move |w, h| {
                let measured = if horizontal { w } else { h };
                if cache.borrow_mut().record(idx, measured) {
                    Some(on_updated())
                } else {
                    None
                }
            });
            node
        }
    }
}

fn apply_virtual_mode_attrs<M>(
    mut node: WebNode<M>,
    cfg: &VirtualWindowConfig,
    auto_measure: bool,
) -> WebNode<M> {
    if !cfg.measured_sizes.is_empty() {
        node = node.data("virtual-measured", "true");
    }
    if auto_measure {
        node = node.data("virtual-auto-measure", "true");
    }
    if !cfg.viewport_size.is_finite() || cfg.viewport_size <= 0.0 {
        node = node.data("virtual-viewport-auto", "true");
    }
    node
}

fn build_scroll_style(cfg: &VirtualWindowConfig) -> WebStyle {
    if cfg.horizontal {
        let mut style = WebStyle::new()
            .overflow_x(WebOverflow::Auto)
            .overflow_y(WebOverflow::Hidden)
            .height(WebLength::Fill);
        if cfg.viewport_size.is_finite() && cfg.viewport_size > 0.0 {
            style = style.width(WebLength::Px(cfg.viewport_size));
        } else {
            style = style.width(WebLength::Fill);
        }
        style
    } else {
        let mut style = WebStyle::new()
            .overflow_y(WebOverflow::Auto)
            .overflow_x(WebOverflow::Hidden)
            .width(WebLength::Fill);
        if cfg.viewport_size.is_finite() && cfg.viewport_size > 0.0 {
            style = style.height(WebLength::Px(cfg.viewport_size));
        } else {
            style = style.height(WebLength::Fill);
        }
        style
    }
}

#[allow(clippy::too_many_arguments)]
fn build_lane_column<T, M: 'static, F>(
    id: &str,
    lane_slice: &VirtualLaneSlice,
    items: &[T],
    gap: f32,
    flex_grow: bool,
    measured_sizes: &BTreeMap<usize, f32>,
    measure_sink: &WebItemMeasureSink<M>,
    render_item: &mut F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    let mut children = Vec::new();
    if lane_slice.leading_spacer > 0.0 {
        children.push(build_spacer_node(
            lane_slice.leading_spacer,
            false,
            "leading",
        ));
    }

    if !lane_slice.items.is_empty() {
        let mut rendered = Vec::with_capacity(lane_slice.items.len());
        for vi in &lane_slice.items {
            if let Some(item) = items.get(vi.index) {
                rendered.push(wrap_virtual_item(
                    id,
                    vi,
                    false,
                    measured_sizes,
                    measure_sink,
                    render_item(item, vi.index),
                ));
            }
        }
        let mut items_style = non_shrinking_style().width(WebLength::Fill);
        if gap > 0.0 {
            items_style = items_style.gap(gap);
        }
        children.push(
            column(rendered)
                .data("virtual-track", id)
                .data("virtual-lane", lane_slice.lane.to_string())
                .style(items_style),
        );
    }

    if lane_slice.trailing_spacer > 0.0 {
        children.push(build_spacer_node(
            lane_slice.trailing_spacer,
            false,
            "trailing",
        ));
    }

    let mut lane_style = WebStyle::new();
    if flex_grow {
        lane_style = lane_style.flex_grow(1.0).min_width(WebLength::Px(0.0));
    } else {
        lane_style = lane_style.width(WebLength::Fill);
        lane_style.flex_shrink = Some(0.0);
    }

    column(children)
        .data("virtual-lane-column", lane_slice.lane.to_string())
        .style(lane_style)
}

#[allow(clippy::too_many_arguments)]
fn wrap_with_sticky<T, M: 'static, F>(
    id: &str,
    sticky_items: &[VirtualItem],
    items: &[T],
    horizontal: bool,
    gap: f32,
    measured_sizes: &BTreeMap<usize, f32>,
    measure_sink: &WebItemMeasureSink<M>,
    scroll_node: WebNode<M>,
    render_item: &mut F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    if sticky_items.is_empty() {
        return scroll_node;
    }

    let mut sticky_nodes = Vec::with_capacity(sticky_items.len());
    for vi in sticky_items {
        if let Some(item) = items.get(vi.index) {
            sticky_nodes.push(wrap_virtual_item(
                id,
                vi,
                horizontal,
                measured_sizes,
                measure_sink,
                render_item(item, vi.index),
            ));
        }
    }

    let mut sticky_style = non_shrinking_style();
    if gap > 0.0 {
        sticky_style = sticky_style.gap(gap);
    }

    if horizontal {
        row(vec![
            row(sticky_nodes)
                .data("virtual-sticky", id)
                .style(sticky_style.height(WebLength::Fill)),
            scroll_node.style(WebStyle::new().flex_grow(1.0).min_width(WebLength::Px(0.0))),
        ])
        .data("virtual-wrapper", id)
        .style(WebStyle::new().width(WebLength::Fill).height(WebLength::Fill))
    } else {
        column(vec![
            column(sticky_nodes)
                .data("virtual-sticky", id)
                .style(sticky_style.width(WebLength::Fill)),
            scroll_node.style(
                WebStyle::new()
                    .flex_grow(1.0)
                    .min_height(WebLength::Px(0.0)),
            ),
        ])
        .data("virtual-wrapper", id)
        .style(WebStyle::new().width(WebLength::Fill).height(WebLength::Fill))
    }
}

fn attach_resize<M: 'static>(
    scroll_node: WebNode<M>,
    horizontal: bool,
    on_resize: Option<impl Fn(f32) -> M + 'static>,
) -> WebNode<M> {
    if let Some(on_resize) = on_resize {
        scroll_node.on_resize(move |w, h| on_resize(if horizontal { w } else { h }))
    } else {
        scroll_node
    }
}

fn apply_cache_to_config<M>(
    cfg: VirtualWindowConfig,
    item_count: usize,
    measure_sink: &WebItemMeasureSink<M>,
) -> VirtualWindowConfig {
    if let WebItemMeasureSink::Cache { cache, .. } = measure_sink {
        let mut guard = cache.borrow_mut();
        guard.retain_in_bounds(item_count);
        guard.apply_to_config(cfg)
    } else {
        cfg
    }
}

fn virtual_list_inner<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: Option<impl Fn(f32) -> M + 'static>,
    measure_sink: WebItemMeasureSink<M>,
    mut render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    let mut cfg = apply_cache_to_config(cfg, items.len(), &measure_sink);
    cfg.count = items.len();
    cfg.lanes = 1;
    let horizontal = cfg.horizontal;
    let gap = sanitize_non_negative(cfg.gap);
    let slice = compute_virtual_window(&cfg);

    let flow_lane = &slice.lanes[0];
    let rendered_count = slice.items.len();

    let track_node = if horizontal {
        let mut children = Vec::new();
        if slice.leading_spacer > 0.0 {
            children.push(build_spacer_node(slice.leading_spacer, true, "leading"));
        }
        if !flow_lane.items.is_empty() {
            let mut rendered = Vec::with_capacity(flow_lane.items.len());
            for vi in &flow_lane.items {
                if let Some(item) = items.get(vi.index) {
                    rendered.push(wrap_virtual_item(
                        id,
                        vi,
                        true,
                        &cfg.measured_sizes,
                        &measure_sink,
                        render_item(item, vi.index),
                    ));
                }
            }
            let mut items_style = non_shrinking_style().height(WebLength::Fill);
            if gap > 0.0 {
                items_style = items_style.gap(gap);
            }
            children.push(row(rendered).data("virtual-track", id).style(items_style));
        }
        if slice.trailing_spacer > 0.0 {
            children.push(build_spacer_node(slice.trailing_spacer, true, "trailing"));
        }
        row(children)
            .data("virtual-viewport", id)
            .style(non_shrinking_style().height(WebLength::Fill))
    } else {
        build_lane_column(
            id,
            flow_lane,
            items,
            gap,
            false,
            &cfg.measured_sizes,
            &measure_sink,
            &mut render_item,
        )
        .data("virtual-viewport", id)
    };

    let scroll_node = attach_resize(
        apply_virtual_mode_attrs(
            scroll_area(track_node)
                .id(id)
                .on_scroll(on_scroll)
                .data("virtual-id", id)
                .data("virtual-kind", "list")
                .data(
                    "virtual-orientation",
                    if horizontal { "horizontal" } else { "vertical" },
                )
                .data("virtual-count", items.len().to_string())
                .data("virtual-rendered-count", rendered_count.to_string())
                .data("virtual-total-size", format_metric(slice.total_size))
                .style(build_scroll_style(&cfg)),
            &cfg,
            measure_sink.is_enabled(),
        ),
        horizontal,
        on_resize,
    );

    wrap_with_sticky(
        id,
        &slice.sticky_items,
        items,
        horizontal,
        gap,
        &cfg.measured_sizes,
        &measure_sink,
        scroll_node,
        &mut render_item,
    )
}

/// Renders a windowed virtual list as a [`draki_web_core::WebNode`].
///
/// Renders ONLY the visible + overscan (+ pinned sticky) items with leading/trailing spacer `<div>`
/// elements inside `draki_web_core::scroll_area`, wired with `.id(id)`, `.on_scroll(on_scroll)`,
/// and `data-virtual-*` metadata attributes.
pub fn virtual_list<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_list_inner(
        id,
        items,
        cfg,
        on_scroll,
        None::<fn(f32) -> M>,
        WebItemMeasureSink::None,
        render_item,
    )
}

/// Renders a windowed virtual list as a [`draki_web_core::WebNode`] while reporting live scroll
/// container extent changes along the active axis via `on_resize` (`width` for horizontal lists,
/// `height` for vertical lists).
pub fn virtual_list_measured<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_list_inner(
        id,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::None,
        render_item,
    )
}

/// Renders a windowed virtual list with automatic viewport measurement (`on_resize`) AND automatic
/// per-item `ResizeObserver` measurement (`on_item_measure(index, size)`).
///
/// Item measurements within `< 0.5px` of the previously recorded size in `cfg.measured_sizes` are
/// deduplicated without emitting messages or re-rendering.
pub fn virtual_list_auto_measured<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    on_item_measure: impl Fn(usize, f32) -> M + 'static,
    render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_list_inner(
        id,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::Callback(Rc::new(on_item_measure)),
        render_item,
    )
}

/// Renders a windowed virtual list whose per-item `ResizeObserver` measurements are tracked
/// automatically inside `cache`, emitting `on_cache_updated()` only when at least one item's
/// extent changes by `>= 0.5px`.
#[allow(clippy::too_many_arguments)]
pub fn virtual_list_with_cache<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    cache: Rc<RefCell<VirtualItemSizeCache>>,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    on_cache_updated: impl Fn() -> M + 'static,
    render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_list_inner(
        id,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::Cache {
            cache,
            on_updated: Rc::new(on_cache_updated),
        },
        render_item,
    )
}

fn virtual_grid_inner<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: Option<impl Fn(f32) -> M + 'static>,
    measure_sink: WebItemMeasureSink<M>,
    mut render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    let mut cfg = apply_cache_to_config(cfg, items.len(), &measure_sink);
    cfg.count = items.len();
    cfg.lanes = cfg.lanes.max(1);
    cfg.horizontal = false;
    let gap = sanitize_non_negative(cfg.gap);
    let slice = compute_virtual_window(&cfg);

    let mut lane_columns = Vec::with_capacity(slice.lanes.len());
    for lane_slice in &slice.lanes {
        lane_columns.push(build_lane_column(
            id,
            lane_slice,
            items,
            gap,
            true,
            &cfg.measured_sizes,
            &measure_sink,
            &mut render_item,
        ));
    }

    let mut lanes_style = non_shrinking_style().width(WebLength::Fill);
    if gap > 0.0 {
        lanes_style = lanes_style.gap(gap);
    }

    let grid_track = row(lane_columns)
        .data("virtual-viewport", id)
        .data("virtual-lanes", slice.lanes.len().to_string())
        .style(lanes_style);

    let scroll_node = attach_resize(
        apply_virtual_mode_attrs(
            scroll_area(grid_track)
                .id(id)
                .on_scroll(on_scroll)
                .data("virtual-id", id)
                .data("virtual-kind", "grid")
                .data("virtual-lanes", slice.lanes.len().to_string())
                .data("virtual-count", items.len().to_string())
                .data("virtual-rendered-count", slice.items.len().to_string())
                .data("virtual-total-size", format_metric(slice.total_size))
                .style(build_scroll_style(&cfg)),
            &cfg,
            measure_sink.is_enabled(),
        ),
        false,
        on_resize,
    );

    wrap_with_sticky(
        id,
        &slice.sticky_items,
        items,
        false,
        gap,
        &cfg.measured_sizes,
        &measure_sink,
        scroll_node,
        &mut render_item,
    )
}

/// Renders a windowed multi-lane virtual grid as a [`draki_web_core::WebNode`].
pub fn virtual_grid<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_grid_inner(
        id,
        items,
        cfg,
        on_scroll,
        None::<fn(f32) -> M>,
        WebItemMeasureSink::None,
        render_item,
    )
}

/// Renders a windowed multi-lane virtual grid as a [`draki_web_core::WebNode`] while reporting
/// live scroll container viewport height changes via `on_resize`.
pub fn virtual_grid_measured<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_grid_inner(
        id,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::None,
        render_item,
    )
}

/// Renders a windowed multi-lane virtual grid with automatic viewport measurement (`on_resize`)
/// and per-item `ResizeObserver` measurement (`on_item_measure(index, height)`).
pub fn virtual_grid_auto_measured<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    on_item_measure: impl Fn(usize, f32) -> M + 'static,
    render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_grid_inner(
        id,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::Callback(Rc::new(on_item_measure)),
        render_item,
    )
}

/// Renders a windowed multi-lane virtual grid backed by a [`VirtualItemSizeCache`].
#[allow(clippy::too_many_arguments)]
pub fn virtual_grid_with_cache<T, M: 'static, F>(
    id: &str,
    items: &[T],
    cfg: VirtualWindowConfig,
    cache: Rc<RefCell<VirtualItemSizeCache>>,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    on_cache_updated: impl Fn() -> M + 'static,
    render_item: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_grid_inner(
        id,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::Cache {
            cache,
            on_updated: Rc::new(on_cache_updated),
        },
        render_item,
    )
}

#[allow(clippy::too_many_arguments)]
fn virtual_table_inner<T, M: 'static, F>(
    id: &str,
    header: Option<WebNode<M>>,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: Option<impl Fn(f32) -> M + 'static>,
    measure_sink: WebItemMeasureSink<M>,
    render_row: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    cfg.horizontal = false;
    cfg.lanes = 1;
    let body = virtual_list_inner(id, items, cfg, on_scroll, on_resize, measure_sink, render_row)
        .data("virtual-kind", "table-body");

    match header {
        Some(hdr) => {
            let header_node = container(hdr)
                .data("virtual-table-header", id)
                .data("virtual-sticky", "true")
                .style(non_shrinking_style().width(WebLength::Fill));

            column(vec![
                header_node,
                body.style(
                    WebStyle::new()
                        .flex_grow(1.0)
                        .min_height(WebLength::Px(0.0)),
                ),
            ])
            .data("virtual-id", id)
            .data("virtual-kind", "table")
            .data("virtual-sticky-header", "true")
            .style(WebStyle::new().width(WebLength::Fill).height(WebLength::Fill))
        }
        None => body.data("virtual-kind", "table"),
    }
}

/// Renders a virtualized table as a [`draki_web_core::WebNode`] with an optional sticky header
/// above the scrollable virtualized rows.
pub fn virtual_table<T, M: 'static, F>(
    id: &str,
    header: Option<WebNode<M>>,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    render_row: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_table_inner(
        id,
        header,
        items,
        cfg,
        on_scroll,
        None::<fn(f32) -> M>,
        WebItemMeasureSink::None,
        render_row,
    )
}

/// Renders a virtualized table as a [`draki_web_core::WebNode`] with an optional sticky header
/// while reporting live scrollable body viewport height changes via `on_resize`.
pub fn virtual_table_measured<T, M: 'static, F>(
    id: &str,
    header: Option<WebNode<M>>,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    render_row: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_table_inner(
        id,
        header,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::None,
        render_row,
    )
}

/// Renders a virtualized table with an optional sticky header, automatic viewport measurement
/// (`on_resize`), and per-row `ResizeObserver` height measurement (`on_item_measure(index, height)`).
#[allow(clippy::too_many_arguments)]
pub fn virtual_table_auto_measured<T, M: 'static, F>(
    id: &str,
    header: Option<WebNode<M>>,
    items: &[T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    on_item_measure: impl Fn(usize, f32) -> M + 'static,
    render_row: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_table_inner(
        id,
        header,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::Callback(Rc::new(on_item_measure)),
        render_row,
    )
}

/// Renders a virtualized table with an optional sticky header backed by a [`VirtualItemSizeCache`].
#[allow(clippy::too_many_arguments)]
pub fn virtual_table_with_cache<T, M: 'static, F>(
    id: &str,
    header: Option<WebNode<M>>,
    items: &[T],
    cfg: VirtualWindowConfig,
    cache: Rc<RefCell<VirtualItemSizeCache>>,
    on_scroll: impl Fn(f32) -> M + 'static,
    on_resize: impl Fn(f32) -> M + 'static,
    on_cache_updated: impl Fn() -> M + 'static,
    render_row: F,
) -> WebNode<M>
where
    F: FnMut(&T, usize) -> WebNode<M>,
{
    virtual_table_inner(
        id,
        header,
        items,
        cfg,
        on_scroll,
        Some(on_resize),
        WebItemMeasureSink::Cache {
            cache,
            on_updated: Rc::new(on_cache_updated),
        },
        render_row,
    )
}
