//! Thin Iced 0.14 windowed virtual list, grid, and table adapters backed by [`crate::Virtualizer`].

use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::{Column, Id, Row, Space, scrollable};
use iced::{Element, Length};

use crate::options::VirtualItem;
use crate::window::{
    VirtualLaneSlice, VirtualScrollMetrics, VirtualWindowConfig, compute_virtual_window,
    sanitize_non_negative,
};

fn build_vertical_spacer<'a, M: 'a>(height: f32) -> Element<'a, M> {
    Space::new()
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .into()
}

fn build_horizontal_spacer<'a, M: 'a>(width: f32) -> Element<'a, M> {
    Space::new()
        .width(Length::Fixed(width))
        .height(Length::Shrink)
        .into()
}

fn wrap_scrollable<'a, M: 'a>(
    id: Option<&str>,
    horizontal: bool,
    content: Element<'a, M>,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
) -> Element<'a, M> {
    let direction = if horizontal {
        Direction::Horizontal(Scrollbar::default())
    } else {
        Direction::Vertical(Scrollbar::default())
    };
    let mut scroll = scrollable::Scrollable::with_direction(content, direction)
        .width(Length::Fill)
        .height(Length::Fill)
        .on_scroll(move |vp| {
            let offset = if horizontal {
                vp.absolute_offset().x
            } else {
                vp.absolute_offset().y
            };
            let viewport = if horizontal {
                vp.bounds().width
            } else {
                vp.bounds().height
            };
            on_scroll(VirtualScrollMetrics { offset, viewport })
        });
    if let Some(raw_id) = id
        && !raw_id.is_empty()
    {
        scroll = scroll.id(Id::from(raw_id.to_owned()));
    }
    scroll.into()
}

fn build_lane_column<'a, T, M: 'a, F>(
    lane_slice: &VirtualLaneSlice,
    items: &'a [T],
    gap: f32,
    width: Length,
    render_item: &mut F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    let mut track = Column::new().width(width);
    if lane_slice.leading_spacer > 0.0 {
        track = track.push(build_vertical_spacer(lane_slice.leading_spacer));
    }
    if !lane_slice.items.is_empty() {
        let mut rendered = Vec::with_capacity(lane_slice.items.len());
        for vi in &lane_slice.items {
            if let Some(item) = items.get(vi.index) {
                rendered.push(render_item(item, vi.index));
            }
        }
        track = track.push(
            Column::with_children(rendered)
                .spacing(gap)
                .width(Length::Fill),
        );
    }
    if lane_slice.trailing_spacer > 0.0 {
        track = track.push(build_vertical_spacer(lane_slice.trailing_spacer));
    }
    track.into()
}

fn wrap_with_sticky<'a, T, M: 'a, F>(
    sticky_items: &[VirtualItem],
    items: &'a [T],
    horizontal: bool,
    gap: f32,
    scroll: Element<'a, M>,
    render_item: &mut F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    if sticky_items.is_empty() {
        return scroll;
    }

    let mut sticky_elements = Vec::with_capacity(sticky_items.len());
    for vi in sticky_items {
        if let Some(item) = items.get(vi.index) {
            sticky_elements.push(render_item(item, vi.index));
        }
    }

    if horizontal {
        Row::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(Row::with_children(sticky_elements).spacing(gap))
            .push(scroll)
            .into()
    } else {
        Column::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(
                Column::with_children(sticky_elements)
                    .spacing(gap)
                    .width(Length::Fill),
            )
            .push(scroll)
            .into()
    }
}

/// Renders a windowed virtual list in Iced 0.14.
///
/// Only visible + overscan (+ pinned sticky) items are passed to `render_item`; leading and
/// trailing `Space` widgets preserve total scrollable extent. `cfg.count` is always synchronized
/// to `items.len()`.
pub fn virtual_list<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_list_measured(
        id,
        items,
        cfg,
        move |metrics| on_scroll(metrics.offset),
        render_item,
    )
}

/// Renders a windowed virtual list in Iced 0.14 while reporting both live scroll offset and
/// measured viewport extent via [`VirtualScrollMetrics`].
pub fn virtual_list_measured<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    mut cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    mut render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    cfg.count = items.len();
    cfg.lanes = 1;
    let horizontal = cfg.horizontal;
    let gap = sanitize_non_negative(cfg.gap);
    let slice = compute_virtual_window(&cfg);

    let flow_lane = &slice.lanes[0];
    let content: Element<'a, M> = if horizontal {
        let mut track = Row::new().height(Length::Fill);
        if slice.leading_spacer > 0.0 {
            track = track.push(build_horizontal_spacer(slice.leading_spacer));
        }
        if !flow_lane.items.is_empty() {
            let mut rendered = Vec::with_capacity(flow_lane.items.len());
            for vi in &flow_lane.items {
                if let Some(item) = items.get(vi.index) {
                    rendered.push(render_item(item, vi.index));
                }
            }
            track = track.push(Row::with_children(rendered).spacing(gap));
        }
        if slice.trailing_spacer > 0.0 {
            track = track.push(build_horizontal_spacer(slice.trailing_spacer));
        }
        track.into()
    } else {
        build_lane_column(flow_lane, items, gap, Length::Fill, &mut render_item)
    };

    let scroll = wrap_scrollable(id, horizontal, content, on_scroll);
    wrap_with_sticky(
        &slice.sticky_items,
        items,
        horizontal,
        gap,
        scroll,
        &mut render_item,
    )
}

/// Renders a windowed multi-lane virtual grid in Iced 0.14.
///
/// Each lane column maintains its own leading and trailing `Space` widgets so only visible items
/// in each lane are materialized. `cfg.count` is synchronized to `items.len()`.
pub fn virtual_grid<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_grid_measured(
        id,
        items,
        cfg,
        move |metrics| on_scroll(metrics.offset),
        render_item,
    )
}

/// Renders a windowed multi-lane virtual grid in Iced 0.14 while reporting both live scroll offset
/// and measured viewport height via [`VirtualScrollMetrics`].
pub fn virtual_grid_measured<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    mut cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    mut render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    cfg.count = items.len();
    cfg.lanes = cfg.lanes.max(1);
    cfg.horizontal = false;
    let gap = sanitize_non_negative(cfg.gap);
    let slice = compute_virtual_window(&cfg);

    let mut lane_columns = Vec::with_capacity(slice.lanes.len());
    for lane_slice in &slice.lanes {
        lane_columns.push(build_lane_column(
            lane_slice,
            items,
            gap,
            Length::FillPortion(1),
            &mut render_item,
        ));
    }

    let content: Element<'a, M> = Row::with_children(lane_columns)
        .spacing(gap)
        .width(Length::Fill)
        .into();

    let scroll = wrap_scrollable(id, false, content, on_scroll);
    wrap_with_sticky(
        &slice.sticky_items,
        items,
        false,
        gap,
        scroll,
        &mut render_item,
    )
}

/// Renders a virtualized table in Iced 0.14 with an optional sticky header above scrollable rows.
pub fn virtual_table<'a, T, M: 'a, F>(
    id: Option<&str>,
    header: Option<Element<'a, M>>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'a,
    render_row: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_table_measured(
        id,
        header,
        items,
        cfg,
        move |metrics| on_scroll(metrics.offset),
        render_row,
    )
}

/// Renders a virtualized table in Iced 0.14 with an optional sticky header while reporting both
/// live scroll offset and measured body viewport height via [`VirtualScrollMetrics`].
pub fn virtual_table_measured<'a, T, M: 'a, F>(
    id: Option<&str>,
    header: Option<Element<'a, M>>,
    items: &'a [T],
    mut cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    render_row: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    cfg.horizontal = false;
    cfg.lanes = 1;
    let body = virtual_list_measured(id, items, cfg, on_scroll, render_row);
    match header {
        Some(hdr) => Column::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(hdr)
            .push(body)
            .into(),
        None => body,
    }
}
