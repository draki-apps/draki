//! Thin GPUI 0.3 windowed virtual list, grid, and table adapters backed by [`crate::Virtualizer`].
//!
//! Because GPUI's `div().track_scroll(handle).overflow_*_scroll()` automatically notifies the
//! owning view whenever scroll wheel events update `handle.offset()`, these helpers accept
//! borrowed slices `&[T]` and non-`'static` item renderers without cloning the full dataset.
//! [`virtual_list_auto_measured`], [`virtual_grid_auto_measured`], and
//! [`virtual_table_auto_measured`] additionally hook GPUI's `on_children_prepainted` bounds
//! callback into a [`VirtualItemSizeCache`] so variable-height/width items are measured
//! automatically without user bookkeeping.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex};

use draki_gpui_core::gpui::{ScrollHandle, UniformListScrollHandle};
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, point, px, uniform_list,
};

use crate::options::VirtualItem;
pub use crate::window::{VirtualItemMeasurement, VirtualItemSizeCache, apply_item_measurement};
use crate::window::{
    VirtualLaneSlice, VirtualWindowConfig, VirtualWindowSlice, compute_virtual_window,
    compute_virtual_window_with_extra_sizes, sanitize_non_negative,
};

const GPUI_ITEM_SIZE_CACHE_CAP: usize = 256;
const GPUI_SCROLL_SYNC_EPSILON: f32 = 0.01;

#[derive(Default)]
struct GpuiScrollSyncStore {
    map: HashMap<ElementId, (f32, f32)>,
    order: VecDeque<ElementId>,
}

impl GpuiScrollSyncStore {
    fn touch(&mut self, id: &ElementId) {
        if self.order.back() == Some(id) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == id) {
            let existing = self.order.remove(pos).expect("indexed scroll sync id");
            self.order.push_back(existing);
        } else {
            self.order.push_back(id.clone());
        }
        while self.order.len() > GPUI_ITEM_SIZE_CACHE_CAP {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            if &evicted == id {
                self.order.push_back(evicted);
                break;
            }
            self.map.remove(&evicted);
        }
    }

    fn get(&mut self, id: &ElementId) -> Option<(f32, f32)> {
        let val = self.map.get(id).copied()?;
        self.touch(id);
        Some(val)
    }

    fn set(&mut self, id: &ElementId, last_cfg: f32, last_handle: f32) {
        self.map.insert(id.clone(), (last_cfg, last_handle));
        self.touch(id);
    }

    fn remove(&mut self, id: &ElementId) {
        self.map.remove(id);
        self.order.retain(|existing| existing != id);
    }
}

#[derive(Default)]
struct GpuiSizeCacheStore {
    map: HashMap<ElementId, VirtualItemSizeCache>,
    order: VecDeque<ElementId>,
}

impl GpuiSizeCacheStore {
    fn touch(&mut self, id: &ElementId) {
        if self.order.back() == Some(id) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == id) {
            let existing = self.order.remove(pos).expect("indexed cache id");
            self.order.push_back(existing);
        } else {
            self.order.push_back(id.clone());
        }
        while self.order.len() > GPUI_ITEM_SIZE_CACHE_CAP {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            if &evicted == id {
                self.order.push_back(evicted);
                break;
            }
            self.map.remove(&evicted);
        }
    }

    fn get_mut(&mut self, id: &ElementId) -> Option<&mut VirtualItemSizeCache> {
        if !self.map.contains_key(id) {
            return None;
        }
        self.touch(id);
        self.map.get_mut(id)
    }

    fn get_or_insert(&mut self, id: &ElementId) -> &mut VirtualItemSizeCache {
        if !self.map.contains_key(id) {
            self.map.insert(id.clone(), VirtualItemSizeCache::default());
        }
        self.touch(id);
        self.map.get_mut(id).expect("gpui item size cache inserted")
    }

    fn remove(&mut self, id: &ElementId) {
        self.map.remove(id);
        self.order.retain(|existing| existing != id);
    }

    fn snapshot(&mut self, id: &ElementId) -> BTreeMap<usize, f32> {
        if self.map.contains_key(id) {
            self.touch(id);
        }
        self.map
            .get(id)
            .map(VirtualItemSizeCache::snapshot)
            .unwrap_or_default()
    }
}

thread_local! {
    static GPUI_ITEM_SIZE_CACHES: RefCell<GpuiSizeCacheStore> =
        RefCell::new(GpuiSizeCacheStore::default());
    static GPUI_SCROLL_SYNC_STATE: RefCell<GpuiScrollSyncStore> =
        RefCell::new(GpuiScrollSyncStore::default());
}

#[derive(Clone)]
enum GpuiMeasureSink {
    None,
    ThreadLocal(ElementId),
    Shared(Arc<Mutex<VirtualItemSizeCache>>),
}

impl GpuiMeasureSink {
    fn compute_window(
        &self,
        resolved: &VirtualWindowConfig,
        item_count: usize,
    ) -> VirtualWindowSlice {
        match self {
            Self::None => compute_virtual_window(resolved),
            Self::ThreadLocal(id) => GPUI_ITEM_SIZE_CACHES.with(|slot| {
                let Ok(mut store) = slot.try_borrow_mut() else {
                    return compute_virtual_window(resolved);
                };
                let Some(cache) = store.get_mut(id) else {
                    return compute_virtual_window(resolved);
                };
                if cache.is_empty() {
                    return compute_virtual_window(resolved);
                }
                cache.retain_in_bounds(item_count);
                if resolved.measured_sizes.is_empty() {
                    compute_virtual_window_with_extra_sizes(resolved, Some(cache.as_map()))
                } else {
                    let merged = cache.apply_to_config(resolved.clone());
                    compute_virtual_window(&merged)
                }
            }),
            Self::Shared(cache) => {
                enum SharedPlan {
                    Default,
                    Merged(VirtualWindowConfig),
                    Computed(VirtualWindowSlice),
                }
                let plan = {
                    let mut guard = cache.lock().expect("gpui item size cache mutex poisoned");
                    if guard.is_empty() {
                        SharedPlan::Default
                    } else {
                        guard.retain_in_bounds(item_count);
                        if resolved.measured_sizes.is_empty() {
                            SharedPlan::Computed(compute_virtual_window_with_extra_sizes(
                                resolved,
                                Some(guard.as_map()),
                            ))
                        } else {
                            SharedPlan::Merged(guard.apply_to_config(resolved.clone()))
                        }
                    }
                };
                match plan {
                    SharedPlan::Default => compute_virtual_window(resolved),
                    SharedPlan::Merged(merged) => compute_virtual_window(&merged),
                    SharedPlan::Computed(slice) => slice,
                }
            }
        }
    }

    fn record_batch(&self, measurements: &[(usize, f32)]) -> bool {
        match self {
            Self::None => false,
            Self::ThreadLocal(id) => GPUI_ITEM_SIZE_CACHES.with(|slot| {
                let Ok(mut store) = slot.try_borrow_mut() else {
                    return false;
                };
                let cache = store.get_or_insert(id);
                let mut changed = false;
                for &(idx, size) in measurements {
                    if cache.record(idx, size) {
                        changed = true;
                    }
                }
                changed
            }),
            Self::Shared(cache) => {
                let mut guard = cache.lock().expect("gpui item size cache mutex poisoned");
                let mut changed = false;
                for &(idx, size) in measurements {
                    if guard.record(idx, size) {
                        changed = true;
                    }
                }
                changed
            }
        }
    }

    fn is_enabled(&self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Records item measurements into the thread-local GPUI [`VirtualItemSizeCache`] keyed by `id`.
///
/// Returns `true` if at least one item's measured size changed by `>= 0.5px`.
pub fn gpui_record_item_measurements(
    id: impl Into<ElementId>,
    measurements: &[(usize, f32)],
) -> bool {
    GpuiMeasureSink::ThreadLocal(id.into()).record_batch(measurements)
}

/// Returns a snapshot of cached GPUI item sizes recorded for `id`.
pub fn gpui_cached_item_sizes(id: impl Into<ElementId>) -> BTreeMap<usize, f32> {
    let key = id.into();
    GPUI_ITEM_SIZE_CACHES.with(|slot| {
        slot.try_borrow_mut()
            .map(|mut store| store.snapshot(&key))
            .unwrap_or_default()
    })
}

/// Clears the thread-local GPUI [`VirtualItemSizeCache`] and scroll sync state for `id`.
pub fn clear_gpui_item_size_cache(id: impl Into<ElementId>) {
    let key = id.into();
    GPUI_ITEM_SIZE_CACHES.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(&key);
        }
    });
    GPUI_SCROLL_SYNC_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(&key);
        }
    });
}

/// Resolves the effective viewport extent for a GPUI scroll container.
///
/// Whenever GPUI reports a finite, strictly positive live viewport dimension (`measured > 0.0`),
/// the live measurement always overrides `configured` so window resizes and flex layouts stay
/// accurate. Before the first layout pass (`measured <= 0.0` or non-finite), `configured` is kept.
pub fn resolve_gpui_viewport(configured: f32, measured: f32) -> f32 {
    if measured.is_finite() && measured > 0.0 {
        measured
    } else {
        configured
    }
}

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
    id: &ElementId,
    scroll_handle: &ScrollHandle,
    mut cfg: VirtualWindowConfig,
    item_count: usize,
) -> VirtualWindowConfig {
    cfg.count = item_count;
    let bounds = scroll_handle.bounds().size;
    let has_live_bounds = f32::from(bounds.width) > 0.0 || f32::from(bounds.height) > 0.0;
    let handle_offset = scroll_offset_from_handle(scroll_handle, cfg.horizontal);
    let sanitized_cfg = sanitize_non_negative(cfg.scroll_offset);

    let prev = GPUI_SCROLL_SYNC_STATE.with(|slot| {
        slot.try_borrow_mut()
            .ok()
            .and_then(|mut store| store.get(id))
    });

    let effective_offset = match prev {
        Some((last_cfg, last_handle)) => {
            let cfg_changed = (sanitized_cfg - last_cfg).abs() >= GPUI_SCROLL_SYNC_EPSILON;
            let handle_changed = (handle_offset - last_handle).abs() >= GPUI_SCROLL_SYNC_EPSILON;
            if cfg_changed && !handle_changed {
                // Caller updated scrollOffset programmatically without user scrolling:
                // push the new offset into ScrollHandle so the rendered viewport stays in sync.
                set_scroll_handle_offset(scroll_handle, sanitized_cfg, cfg.horizontal);
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(id, sanitized_cfg, sanitized_cfg);
                    }
                });
                sanitized_cfg
            } else if !has_live_bounds && handle_offset == 0.0 && sanitized_cfg > 0.0 {
                // Unmeasured fresh ScrollHandle before first layout honors initial cfg.scroll_offset.
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(id, sanitized_cfg, handle_offset);
                    }
                });
                sanitized_cfg
            } else {
                // Live ScrollHandle movement takes precedence (including scrolling back to 0.0).
                let resolved = if handle_offset > 0.0 || has_live_bounds {
                    handle_offset
                } else {
                    sanitized_cfg
                };
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(id, sanitized_cfg, handle_offset);
                    }
                });
                resolved
            }
        }
        None => {
            let resolved = if handle_offset > 0.0 || has_live_bounds {
                handle_offset
            } else {
                sanitized_cfg
            };
            GPUI_SCROLL_SYNC_STATE.with(|slot| {
                if let Ok(mut store) = slot.try_borrow_mut() {
                    store.set(id, sanitized_cfg, handle_offset);
                }
            });
            resolved
        }
    };
    cfg.scroll_offset = effective_offset;

    // Whenever live bounds are available, always update viewport_size from the real laid-out
    // scroll container instead of freezing on the initial estimate.
    if has_live_bounds {
        let measured = if cfg.horizontal {
            f32::from(bounds.width)
        } else {
            f32::from(bounds.height)
        };
        cfg.viewport_size = resolve_gpui_viewport(cfg.viewport_size, measured);
    }
    cfg
}

fn attach_prepaint_measurement(
    items_box: Div,
    item_indices: Vec<usize>,
    horizontal: bool,
    sink: &GpuiMeasureSink,
) -> Div {
    if !sink.is_enabled() || item_indices.is_empty() {
        return items_box;
    }
    let sink = sink.clone();
    items_box.on_children_prepainted(move |child_bounds, window, _cx| {
        let mut changed = false;
        match &sink {
            GpuiMeasureSink::None => {}
            GpuiMeasureSink::ThreadLocal(id) => {
                GPUI_ITEM_SIZE_CACHES.with(|slot| {
                    let Ok(mut store) = slot.try_borrow_mut() else {
                        return;
                    };
                    let cache = store.get_or_insert(id);
                    for (&index, bounds) in item_indices.iter().zip(child_bounds.iter()) {
                        let measured = if horizontal {
                            f32::from(bounds.size.width)
                        } else {
                            f32::from(bounds.size.height)
                        };
                        if cache.record(index, measured) {
                            changed = true;
                        }
                    }
                });
            }
            GpuiMeasureSink::Shared(cache) => {
                let mut guard = cache.lock().expect("gpui item size cache mutex poisoned");
                {
                    for (&index, bounds) in item_indices.iter().zip(child_bounds.iter()) {
                        let measured = if horizontal {
                            f32::from(bounds.size.width)
                        } else {
                            f32::from(bounds.size.height)
                        };
                        if guard.record(index, measured) {
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            window.on_next_frame(|window, _cx| {
                window.refresh();
            });
        }
    })
}

fn build_lane_column<T, F>(
    lane_slice: &VirtualLaneSlice,
    items: &[T],
    gap: f32,
    flex_grow: bool,
    sink: &GpuiMeasureSink,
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
        let mut rendered_indices = if sink.is_enabled() {
            Vec::with_capacity(lane_slice.items.len())
        } else {
            Vec::new()
        };
        for vi in &lane_slice.items {
            if let Some(item) = items.get(vi.index) {
                if sink.is_enabled() {
                    rendered_indices.push(vi.index);
                }
                items_box = items_box.child(render_item(item, vi.index));
            }
        }
        items_box = attach_prepaint_measurement(items_box, rendered_indices, false, sink);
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
    sink: &GpuiMeasureSink,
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
    let mut rendered_indices = if sink.is_enabled() {
        Vec::with_capacity(sticky_items.len())
    } else {
        Vec::new()
    };
    for vi in sticky_items {
        if let Some(item) = items.get(vi.index) {
            if sink.is_enabled() {
                rendered_indices.push(vi.index);
            }
            sticky_box = sticky_box.child(render_item(item, vi.index));
        }
    }
    sticky_box = attach_prepaint_measurement(sticky_box, rendered_indices, horizontal, sink);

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

fn virtual_list_inner<T, F>(
    id: ElementId,
    scroll_handle: &ScrollHandle,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    sink: GpuiMeasureSink,
    mut render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.lanes = 1;
    let resolved = resolve_gpui_config(&id, scroll_handle, cfg, items.len());
    let horizontal = resolved.horizontal;
    let gap = sanitize_non_negative(resolved.gap);
    let slice = sink.compute_window(&resolved, items.len());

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
            let mut rendered_indices = if sink.is_enabled() {
                Vec::with_capacity(flow_lane.items.len())
            } else {
                Vec::new()
            };
            for vi in &flow_lane.items {
                if let Some(item) = items.get(vi.index) {
                    if sink.is_enabled() {
                        rendered_indices.push(vi.index);
                    }
                    items_box = items_box.child(render_item(item, vi.index));
                }
            }
            items_box = attach_prepaint_measurement(items_box, rendered_indices, true, &sink);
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
        let lane_content = build_lane_column(flow_lane, items, gap, false, &sink, &mut render_item);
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
        &sink,
        scroll_el,
        &mut render_item,
    )
}

/// Renders a windowed virtual list in GPUI 0.3 backed by [`compute_virtual_window`].
///
/// Reads live scroll offset and live viewport bounds from `scroll_handle`, attaches
/// `.track_scroll(scroll_handle)`, and renders only visible + overscan (+ pinned sticky) items
/// with non-shrinking leading and trailing spacers.
pub fn virtual_list<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    virtual_list_inner(
        id.into(),
        scroll_handle,
        items,
        cfg,
        GpuiMeasureSink::None,
        render_item,
    )
}

/// Renders a windowed virtual list in GPUI 0.3 with automatic per-item size measurement via
/// `on_children_prepainted`, stored in a thread-local [`VirtualItemSizeCache`] keyed by `id`.
pub fn virtual_list_auto_measured<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    let element_id = id.into();
    let sink = GpuiMeasureSink::ThreadLocal(element_id.clone());
    virtual_list_inner(element_id, scroll_handle, items, cfg, sink, render_item)
}

/// Renders a windowed virtual list in GPUI 0.3 with automatic per-item size measurement stored in
/// a caller-owned shared [`VirtualItemSizeCache`].
pub fn virtual_list_with_cache<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    cache: Arc<Mutex<VirtualItemSizeCache>>,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    virtual_list_inner(
        id.into(),
        scroll_handle,
        items,
        cfg,
        GpuiMeasureSink::Shared(cache),
        render_item,
    )
}

fn virtual_grid_inner<T, F>(
    id: ElementId,
    scroll_handle: &ScrollHandle,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    sink: GpuiMeasureSink,
    mut render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.lanes = cfg.lanes.max(1);
    cfg.horizontal = false;
    let resolved = resolve_gpui_config(&id, scroll_handle, cfg, items.len());
    let gap = sanitize_non_negative(resolved.gap);
    let slice = sink.compute_window(&resolved, items.len());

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
            &sink,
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
        &sink,
        scroll_el,
        &mut render_item,
    )
}

/// Renders a windowed multi-lane virtual grid in GPUI 0.3 with per-lane leading/trailing spacers.
pub fn virtual_grid<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    virtual_grid_inner(
        id.into(),
        scroll_handle,
        items,
        cfg,
        GpuiMeasureSink::None,
        render_item,
    )
}

/// Renders a windowed multi-lane virtual grid in GPUI 0.3 with automatic per-item measurement
/// keyed by `id`.
pub fn virtual_grid_auto_measured<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    let element_id = id.into();
    let sink = GpuiMeasureSink::ThreadLocal(element_id.clone());
    virtual_grid_inner(element_id, scroll_handle, items, cfg, sink, render_item)
}

/// Renders a windowed multi-lane virtual grid in GPUI 0.3 with automatic per-item measurement
/// backed by a caller-owned [`VirtualItemSizeCache`].
pub fn virtual_grid_with_cache<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    cache: Arc<Mutex<VirtualItemSizeCache>>,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    virtual_grid_inner(
        id.into(),
        scroll_handle,
        items,
        cfg,
        GpuiMeasureSink::Shared(cache),
        render_item,
    )
}

fn wrap_table_header(header: Option<AnyElement>, body: AnyElement) -> AnyElement {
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
    wrap_table_header(header, body)
}

/// Renders a virtualized table in GPUI 0.3 with automatic per-row height measurement keyed by `id`.
pub fn virtual_table_auto_measured<T, F>(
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
    let body = virtual_list_auto_measured(id, scroll_handle, items, cfg, render_row);
    wrap_table_header(header, body)
}

/// Renders a virtualized table in GPUI 0.3 with automatic per-row height measurement backed by a
/// caller-owned [`VirtualItemSizeCache`].
pub fn virtual_table_with_cache<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    header: Option<AnyElement>,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    cache: Arc<Mutex<VirtualItemSizeCache>>,
    render_row: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.horizontal = false;
    cfg.lanes = 1;
    let body = virtual_list_with_cache(id, scroll_handle, items, cfg, cache, render_row);
    wrap_table_header(header, body)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn gpui_item_size_cache_is_lru_capped_and_poison_panics() {
        let mut store = GpuiSizeCacheStore::default();
        for idx in 0..=GPUI_ITEM_SIZE_CACHE_CAP {
            let id = ElementId::Integer(idx as u64);
            assert!(store.get_or_insert(&id).record(0, (idx + 1) as f32));
        }
        assert!(!store.map.contains_key(&ElementId::Integer(0)));
        assert!(store.map.contains_key(&ElementId::Integer(1)));
        assert!(
            store
                .map
                .contains_key(&ElementId::Integer(GPUI_ITEM_SIZE_CACHE_CAP as u64))
        );
        assert_eq!(store.map.len(), GPUI_ITEM_SIZE_CACHE_CAP);

        let keep = ElementId::Integer(1);
        assert!(store.get_mut(&keep).is_some());
        let extra = ElementId::Integer(10_000);
        store.get_or_insert(&extra);
        assert!(store.map.contains_key(&keep));
        assert!(!store.map.contains_key(&ElementId::Integer(2)));

        let cache = Arc::new(Mutex::new(VirtualItemSizeCache::default()));
        let poisoned = Arc::clone(&cache);
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _guard = poisoned.lock().expect("lock");
            panic!("poison gpui cache");
        }));
        let sink = GpuiMeasureSink::Shared(cache);
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            sink.record_batch(&[(0, 1.0)]);
        }));
        assert!(panicked.is_err(), "poisoned size cache must panic");
    }
}
