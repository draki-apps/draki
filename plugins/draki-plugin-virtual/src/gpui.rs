//! Thin GPUI 0.3 windowed virtual list, grid, and table adapters backed by [`crate::Virtualizer`].
//!
//! Because GPUI's `div().track_scroll(handle).overflow_*_scroll()` automatically notifies the
//! owning view whenever scroll wheel events update `handle.offset()`, these helpers accept
//! borrowed slices `&[T]` and non-`'static` item renderers without cloning the full dataset.
//! [`virtual_list_uniform`] is also provided as a thin wrapper around [`gpui::uniform_list`] for
//! `'static` render closures.

use std::ops::Range;

use draki_gpui_core::gpui::{ScrollHandle, UniformListScrollHandle};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, point, px, uniform_list,
};

use crate::options::VirtualItem;
use crate::window::{
    VirtualLaneSlice, VirtualWindowConfig, compute_virtual_window, sanitize_non_negative,
};

/// Extracts the positive scroll offset along the active axis from a GPUI [`ScrollHandle`].
///
/// GPUI stores scroll offsets as negative pixel displacements from the leading edge, so scrolling
/// down or right produces negative values that are negated back into positive virtual offsets.
pub fn scroll_offset_from_handle(scroll_handle: &ScrollHandle, horizontal: bool) -> f32 {
    let raw = if horizontal {
        f32::from(scroll_handle.offset().x)
    } else {
        f32::from(scroll_handle.offset().y)
    };
    if raw.is_finite() {
        (-raw).max(0.0)
    } else {
        0.0
    }
}

/// Applies a positive virtual scroll offset to a GPUI [`ScrollHandle`] along the active axis.
pub fn set_scroll_handle_offset(scroll_handle: &ScrollHandle, offset: f32, horizontal: bool) {
    let clamped = sanitize_non_negative(offset);
    let current = scroll_handle.offset();
    if horizontal {
        scroll_handle.set_offset(point(px(-clamped), current.y));
    } else {
        scroll_handle.set_offset(point(current.x, px(-clamped)));
    }
}

fn resolve_gpui_config(
    scroll_handle: &ScrollHandle,
    mut cfg: VirtualWindowConfig,
    item_count: usize,
) -> VirtualWindowConfig {
    cfg.count = item_count;
    let bounds = scroll_handle.bounds().size;
    let has_live_bounds = f32::from(bounds.width) > 0.0 || f32::from(bounds.height) > 0.0;
    let handle_offset = scroll_offset_from_handle(scroll_handle, cfg.horizontal);

    // Once GPUI has measured the scroll container (`has_live_bounds`) or the handle has a non-zero
    // scroll displacement, the handle is authoritative even when scrolled back to `0.0`.
    if handle_offset > 0.0 || has_live_bounds {
        cfg.scroll_offset = handle_offset;
    }

    if cfg.viewport_size <= 0.0 || !cfg.viewport_size.is_finite() {
        let measured = if cfg.horizontal {
            f32::from(bounds.width)
        } else {
            f32::from(bounds.height)
        };
        if measured.is_finite() && measured > 0.0 {
            cfg.viewport_size = measured;
        }
    }
    cfg
}

fn build_lane_column<T, F>(
    lane_slice: &VirtualLaneSlice,
    items: &[T],
    gap: f32,
    flex_grow: bool,
    render_item: &mut F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    let mut lane_col = div().flex().flex_col();
    lane_col = if flex_grow {
        lane_col.flex_1().min_w_0()
    } else {
        lane_col.w_full().flex_shrink_0()
    };

    if lane_slice.leading_spacer > 0.0 {
        lane_col = lane_col.child(
            div()
                .w_full()
                .h(px(lane_slice.leading_spacer))
                .flex_shrink_0(),
        );
    }

    if !lane_slice.items.is_empty() {
        let mut items_box = div().w_full().flex().flex_col().flex_shrink_0();
        if gap > 0.0 {
            items_box = items_box.gap(px(gap));
        }
        for vi in &lane_slice.items {
            if let Some(item) = items.get(vi.index) {
                items_box = items_box.child(render_item(item, vi.index));
            }
        }
        lane_col = lane_col.child(items_box);
    }

    if lane_slice.trailing_spacer > 0.0 {
        lane_col = lane_col.child(
            div()
                .w_full()
                .h(px(lane_slice.trailing_spacer))
                .flex_shrink_0(),
        );
    }

    lane_col.into_any_element()
}

fn wrap_with_sticky<T, F>(
    sticky_items: &[VirtualItem],
    items: &[T],
    horizontal: bool,
    gap: f32,
    scroll_el: AnyElement,
    render_item: &mut F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    if sticky_items.is_empty() {
        return scroll_el;
    }

    let mut sticky_box = if horizontal {
        div().h_full().flex().flex_row().flex_shrink_0()
    } else {
        div().w_full().flex().flex_col().flex_shrink_0()
    };
    if gap > 0.0 {
        sticky_box = sticky_box.gap(px(gap));
    }
    for vi in sticky_items {
        if let Some(item) = items.get(vi.index) {
            sticky_box = sticky_box.child(render_item(item, vi.index));
        }
    }

    if horizontal {
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(sticky_box)
            .child(div().h_full().flex_1().min_w_0().child(scroll_el))
            .into_any_element()
    } else {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(sticky_box)
            .child(div().w_full().flex_1().min_h_0().child(scroll_el))
            .into_any_element()
    }
}

/// Renders a windowed virtual list in GPUI 0.3 backed by [`compute_virtual_window`].
///
/// Reads live scroll offset (and viewport bounds when `cfg.viewport_size <= 0`) from
/// `scroll_handle`, attaches `.track_scroll(scroll_handle)`, and renders only visible + overscan
/// (+ pinned sticky) items with non-shrinking leading and trailing spacers.
pub fn virtual_list<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    mut render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.lanes = 1;
    let resolved = resolve_gpui_config(scroll_handle, cfg, items.len());
    let horizontal = resolved.horizontal;
    let gap = sanitize_non_negative(resolved.gap);
    let slice = compute_virtual_window(&resolved);

    let flow_lane = &slice.lanes[0];
    let scroll_el: AnyElement = if horizontal {
        let mut track = div().h_full().flex().flex_row().flex_shrink_0();
        if slice.leading_spacer > 0.0 {
            track = track.child(div().h_full().w(px(slice.leading_spacer)).flex_shrink_0());
        }
        if !flow_lane.items.is_empty() {
            let mut items_box = div().h_full().flex().flex_row().flex_shrink_0();
            if gap > 0.0 {
                items_box = items_box.gap(px(gap));
            }
            for vi in &flow_lane.items {
                if let Some(item) = items.get(vi.index) {
                    items_box = items_box.child(render_item(item, vi.index));
                }
            }
            track = track.child(items_box);
        }
        if slice.trailing_spacer > 0.0 {
            track = track.child(div().h_full().w(px(slice.trailing_spacer)).flex_shrink_0());
        }

        div()
            .id(id)
            .track_scroll(scroll_handle)
            .overflow_x_scroll()
            .size_full()
            .flex()
            .flex_row()
            .child(track)
            .into_any_element()
    } else {
        let lane_content = build_lane_column(flow_lane, items, gap, false, &mut render_item);
        div()
            .id(id)
            .track_scroll(scroll_handle)
            .overflow_y_scroll()
            .size_full()
            .flex()
            .flex_col()
            .child(lane_content)
            .into_any_element()
    };

    wrap_with_sticky(
        &slice.sticky_items,
        items,
        horizontal,
        gap,
        scroll_el,
        &mut render_item,
    )
}

/// Renders a windowed multi-lane virtual grid in GPUI 0.3 with per-lane leading/trailing spacers.
pub fn virtual_grid<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    mut render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.lanes = cfg.lanes.max(1);
    cfg.horizontal = false;
    let resolved = resolve_gpui_config(scroll_handle, cfg, items.len());
    let gap = sanitize_non_negative(resolved.gap);
    let slice = compute_virtual_window(&resolved);

    let mut lanes_row = div().w_full().flex().flex_row().flex_shrink_0();
    if gap > 0.0 {
        lanes_row = lanes_row.gap(px(gap));
    }
    for lane_slice in &slice.lanes {
        lanes_row = lanes_row.child(build_lane_column(
            lane_slice,
            items,
            gap,
            true,
            &mut render_item,
        ));
    }

    let scroll_el = div()
        .id(id)
        .track_scroll(scroll_handle)
        .overflow_y_scroll()
        .size_full()
        .flex()
        .flex_col()
        .child(lanes_row)
        .into_any_element();

    wrap_with_sticky(
        &slice.sticky_items,
        items,
        false,
        gap,
        scroll_el,
        &mut render_item,
    )
}

/// Renders a virtualized table in GPUI 0.3 with an optional sticky header above scrollable rows.
pub fn virtual_table<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    header: Option<AnyElement>,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    render_row: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.horizontal = false;
    cfg.lanes = 1;
    let body = virtual_list(id, scroll_handle, items, cfg, render_row);
    match header {
        Some(hdr) => div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().w_full().flex_shrink_0().child(hdr))
            .child(div().w_full().flex_1().min_h_0().child(body))
            .into_any_element(),
        None => body,
    }
}

/// Thin wrapper around GPUI's native [`gpui::uniform_list`] for `'static` uniform-height lists.
///
/// GPUI re-invokes `render_range` directly inside its layout pass on every scroll frame without
/// requiring parent view state updates.
pub fn virtual_list_uniform<R, F>(
    id: impl Into<ElementId>,
    item_count: usize,
    scroll_handle: Option<&UniformListScrollHandle>,
    render_range: F,
) -> AnyElement
where
    R: IntoElement,
    F: Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
{
    let mut list = uniform_list(id, item_count, render_range).size_full();
    if let Some(handle) = scroll_handle {
        list = list.track_scroll(handle);
    }
    list.into_any_element()
}
