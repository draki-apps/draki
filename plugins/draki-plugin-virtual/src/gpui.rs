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
use crate::window::{
    ITEM_MEASURE_EPSILON, VirtualLaneSlice, VirtualWindowConfig, VirtualWindowSlice,
    compute_virtual_window, compute_virtual_window_with_extra_sizes, sanitize_non_negative,
    should_update_virtual_window, should_update_virtual_window_with_extra_sizes,
};
pub use crate::window::{VirtualItemMeasurement, VirtualItemSizeCache, apply_item_measurement};

const GPUI_ITEM_SIZE_CACHE_CAP: usize = 256;
const GPUI_SCROLL_SYNC_EPSILON: f32 = 0.01;

#[derive(Clone, Copy, Debug)]
struct GpuiScrollSyncEntry {
    last_cfg: f32,
    last_handle: f32,
    pending_initial_offset: Option<f32>,
}

#[derive(Default)]
struct GpuiScrollSyncStore {
    map: HashMap<ElementId, GpuiScrollSyncEntry>,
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

    fn get(&mut self, id: &ElementId) -> Option<GpuiScrollSyncEntry> {
        let val = self.map.get(id).copied()?;
        self.touch(id);
        Some(val)
    }

    fn set(
        &mut self,
        id: &ElementId,
        last_cfg: f32,
        last_handle: f32,
        pending_initial_offset: Option<f32>,
    ) {
        self.map.insert(
            id.clone(),
            GpuiScrollSyncEntry {
                last_cfg,
                last_handle,
                pending_initial_offset,
            },
        );
        self.touch(id);
    }

    fn remove(&mut self, id: &ElementId) {
        self.map.remove(id);
        self.order.retain(|existing| existing != id);
    }
}

#[derive(Default)]
struct GpuiSizeCacheEntry {
    cache: VirtualItemSizeCache,
    generation: u64,
}

impl GpuiSizeCacheEntry {
    fn record(&mut self, index: usize, size: f32) -> bool {
        if self.cache.record(index, size) {
            self.generation = self.generation.wrapping_add(1);
            true
        } else {
            false
        }
    }

    fn retain_in_bounds(&mut self, count: usize) {
        let before = self.cache.len();
        self.cache.retain_in_bounds(count);
        if self.cache.len() != before {
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

#[derive(Default)]
struct GpuiSizeCacheStore {
    map: HashMap<ElementId, GpuiSizeCacheEntry>,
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

    fn get_mut(&mut self, id: &ElementId) -> Option<&mut GpuiSizeCacheEntry> {
        if !self.map.contains_key(id) {
            return None;
        }
        self.touch(id);
        self.map.get_mut(id)
    }

    fn get_or_insert(&mut self, id: &ElementId) -> &mut GpuiSizeCacheEntry {
        if !self.map.contains_key(id) {
            self.map.insert(id.clone(), GpuiSizeCacheEntry::default());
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
            .map(|entry| entry.cache.snapshot())
            .unwrap_or_default()
    }
}

#[derive(Default)]
struct GpuiScrollLastStore {
    map: HashMap<String, (f32, f32)>,
    order: VecDeque<String>,
}

impl GpuiScrollLastStore {
    fn touch(&mut self, vkey: &str) {
        if self.order.back().is_some_and(|existing| existing == vkey) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == vkey) {
            let existing = self
                .order
                .remove(pos)
                .expect("indexed gpui scroll last key");
            self.order.push_back(existing);
        } else {
            self.order.push_back(vkey.to_owned());
        }
        while self.order.len() > GPUI_ITEM_SIZE_CACHE_CAP {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            if evicted == vkey {
                self.order.push_back(evicted);
                break;
            }
            self.map.remove(&evicted);
        }
    }

    fn get(&mut self, vkey: &str) -> Option<(f32, f32)> {
        let val = self.map.get(vkey).copied()?;
        self.touch(vkey);
        Some(val)
    }

    fn set(&mut self, vkey: &str, offset: f32, viewport: f32) {
        if let Some(existing) = self.map.get_mut(vkey) {
            *existing = (offset, viewport);
        } else {
            self.map.insert(vkey.to_owned(), (offset, viewport));
        }
        self.touch(vkey);
    }

    fn remove(&mut self, vkey: &str) {
        self.map.remove(vkey);
        self.order.retain(|existing| existing != vkey);
    }
}

#[derive(Default)]
struct GpuiMeasureSentEntry {
    last_generation: u64,
    sent_sizes: BTreeMap<usize, f32>,
}

#[derive(Default)]
struct GpuiMeasureSentStore {
    map: HashMap<ElementId, GpuiMeasureSentEntry>,
    order: VecDeque<ElementId>,
}

impl GpuiMeasureSentStore {
    fn touch(&mut self, id: &ElementId) {
        if self.order.back() == Some(id) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == id) {
            let existing = self
                .order
                .remove(pos)
                .expect("indexed gpui measure sent id");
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

    fn get_or_insert(&mut self, id: &ElementId) -> &mut GpuiMeasureSentEntry {
        if !self.map.contains_key(id) {
            self.map.insert(id.clone(), GpuiMeasureSentEntry::default());
        }
        self.touch(id);
        self.map
            .get_mut(id)
            .expect("gpui measure sent entry inserted")
    }

    fn is_up_to_date(&mut self, id: &ElementId, generation: u64) -> bool {
        let matches = self
            .map
            .get(id)
            .is_some_and(|entry| entry.last_generation == generation);
        if matches {
            self.touch(id);
        }
        matches
    }

    fn remove(&mut self, id: &ElementId) {
        self.map.remove(id);
        self.order.retain(|existing| existing != id);
    }
}

thread_local! {
    static GPUI_ITEM_SIZE_CACHES: RefCell<GpuiSizeCacheStore> =
        RefCell::new(GpuiSizeCacheStore::default());
    static GPUI_SCROLL_SYNC_STATE: RefCell<GpuiScrollSyncStore> =
        RefCell::new(GpuiScrollSyncStore::default());
    static GPUI_SCROLL_LAST_STATE: RefCell<GpuiScrollLastStore> =
        RefCell::new(GpuiScrollLastStore::default());
    static GPUI_MEASURE_SENT_STATE: RefCell<GpuiMeasureSentStore> =
        RefCell::new(GpuiMeasureSentStore::default());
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
                let Some(entry) = store.get_mut(id) else {
                    return compute_virtual_window(resolved);
                };
                if entry.cache.is_empty() {
                    return compute_virtual_window(resolved);
                }
                entry.retain_in_bounds(item_count);
                compute_virtual_window_with_extra_sizes(resolved, Some(entry.cache.as_map()))
            }),
            Self::Shared(cache) => {
                let mut guard = cache.lock().expect("gpui item size cache mutex poisoned");
                if guard.is_empty() {
                    drop(guard);
                    compute_virtual_window(resolved)
                } else {
                    guard.retain_in_bounds(item_count);
                    compute_virtual_window_with_extra_sizes(resolved, Some(guard.as_map()))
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
                let entry = store.get_or_insert(id);
                let mut changed = false;
                for &(idx, size) in measurements {
                    if entry.record(idx, size) {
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

/// Drains newly measured or changed GPUI item extents for `id` without cloning `BTreeMap` on
/// steady-state frames where no item measurement generation changed.
pub fn gpui_drain_dirty_item_measurements(id: impl Into<ElementId>) -> Vec<VirtualItemMeasurement> {
    let key = id.into();
    GPUI_ITEM_SIZE_CACHES.with(|cache_slot| {
        let Ok(mut cache_store) = cache_slot.try_borrow_mut() else {
            return Vec::new();
        };
        let Some(cache_entry) = cache_store.get_mut(&key) else {
            return Vec::new();
        };
        if cache_entry.cache.is_empty() {
            return Vec::new();
        }
        let current_generation = cache_entry.generation;
        GPUI_MEASURE_SENT_STATE.with(|sent_slot| {
            let Ok(mut sent_store) = sent_slot.try_borrow_mut() else {
                return Vec::new();
            };
            if sent_store.is_up_to_date(&key, current_generation) {
                return Vec::new();
            }
            let sent_entry = sent_store.get_or_insert(&key);
            sent_entry
                .sent_sizes
                .retain(|idx, _| cache_entry.cache.get(*idx).is_some());
            let mut out = Vec::new();
            let sizes = cache_entry.cache.as_map();
            for (&idx, &size) in sizes {
                let changed = sent_entry
                    .sent_sizes
                    .get(&idx)
                    .map(|prev_size| (prev_size - size).abs() >= ITEM_MEASURE_EPSILON)
                    .unwrap_or(true);
                if changed {
                    if out.is_empty() {
                        out.reserve(sizes.len());
                    }
                    sent_entry.sent_sizes.insert(idx, size);
                    out.push(VirtualItemMeasurement { index: idx, size });
                }
            }
            sent_entry.last_generation = current_generation;
            out
        })
    })
}

/// Reads the last emitted `(scroll_offset, viewport)` pair for `vkey` from an LRU-capped
/// thread-local table (`256` entries) with zero `String` allocation on steady-state lookups.
pub fn gpui_get_last_scroll(vkey: &str) -> Option<(f32, f32)> {
    GPUI_SCROLL_LAST_STATE.with(|slot| {
        slot.try_borrow_mut()
            .ok()
            .and_then(|mut store| store.get(vkey))
    })
}

/// Updates the last emitted `(scroll_offset, viewport)` pair for `vkey` in an LRU-capped
/// thread-local table (`256` entries), updating existing entries in place without allocating.
pub fn gpui_set_last_scroll(vkey: &str, offset: f32, viewport: f32) {
    GPUI_SCROLL_LAST_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.set(vkey, offset, viewport);
        }
    });
}

/// Clears the last emitted `(scroll_offset, viewport)` pair for `vkey`.
pub fn clear_gpui_last_scroll(vkey: &str) {
    GPUI_SCROLL_LAST_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(vkey);
        }
    });
}

/// Evaluates [`should_update_virtual_window_with_extra_sizes`] with cached GPUI item sizes for
/// `id` without cloning `cfg` or its `BTreeMap`.
pub fn gpui_should_update_cached_window(
    id: impl Into<ElementId>,
    cfg: &VirtualWindowConfig,
    prev_off: f32,
    prev_vp: f32,
    next_off: f32,
    next_vp: f32,
) -> bool {
    let key = id.into();
    GPUI_ITEM_SIZE_CACHES.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return should_update_virtual_window(cfg, prev_off, prev_vp, next_off, next_vp);
        };
        let Some(entry) = store.get_mut(&key) else {
            return should_update_virtual_window(cfg, prev_off, prev_vp, next_off, next_vp);
        };
        if entry.cache.is_empty() {
            return should_update_virtual_window(cfg, prev_off, prev_vp, next_off, next_vp);
        }
        should_update_virtual_window_with_extra_sizes(
            cfg,
            prev_off,
            prev_vp,
            next_off,
            next_vp,
            Some(entry.cache.as_map()),
        )
    })
}

/// Clears the thread-local GPUI [`VirtualItemSizeCache`], measurement tracking, and scroll sync
/// state for `id`.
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
    GPUI_MEASURE_SENT_STATE.with(|slot| {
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
    cfg: VirtualWindowConfig,
    item_count: usize,
) -> VirtualWindowConfig {
    resolve_gpui_config_with_bounds(
        id,
        scroll_handle,
        scroll_handle.bounds().size,
        cfg,
        item_count,
    )
}

fn resolve_gpui_config_with_bounds(
    id: &ElementId,
    scroll_handle: &ScrollHandle,
    bounds: gpui::Size<gpui::Pixels>,
    mut cfg: VirtualWindowConfig,
    item_count: usize,
) -> VirtualWindowConfig {
    cfg.count = item_count;
    let has_live_bounds = f32::from(bounds.width) > 0.0 || f32::from(bounds.height) > 0.0;
    let handle_offset = scroll_offset_from_handle(scroll_handle, cfg.horizontal);
    let sanitized_cfg = sanitize_non_negative(cfg.scroll_offset);

    let prev = GPUI_SCROLL_SYNC_STATE.with(|slot| {
        slot.try_borrow_mut()
            .ok()
            .and_then(|mut store| store.get(id))
    });

    let effective_offset = match prev {
        Some(entry) => {
            let cfg_changed = (sanitized_cfg - entry.last_cfg).abs() >= GPUI_SCROLL_SYNC_EPSILON;
            let handle_changed =
                (handle_offset - entry.last_handle).abs() >= GPUI_SCROLL_SYNC_EPSILON;
            if cfg_changed && !handle_changed {
                // Caller updated scrollOffset programmatically without user scrolling:
                // push the new offset into ScrollHandle so the rendered viewport stays in sync.
                set_scroll_handle_offset(scroll_handle, sanitized_cfg, cfg.horizontal);
                let post_handle = scroll_offset_from_handle(scroll_handle, cfg.horizontal);
                let pending = if !has_live_bounds && sanitized_cfg > 0.0 {
                    Some(sanitized_cfg)
                } else {
                    None
                };
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(
                            id,
                            sanitized_cfg,
                            if has_live_bounds {
                                sanitized_cfg
                            } else {
                                post_handle
                            },
                            pending,
                        );
                    }
                });
                sanitized_cfg
            } else if !has_live_bounds && handle_offset == 0.0 && sanitized_cfg > 0.0 {
                // Pre-layout frame: push initial offset into ScrollHandle and preserve pending
                // target so it survives the first layout pass if GPUI ignores/clamps pre-layout offset.
                set_scroll_handle_offset(scroll_handle, sanitized_cfg, cfg.horizontal);
                let post_handle = scroll_offset_from_handle(scroll_handle, cfg.horizontal);
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(id, sanitized_cfg, post_handle, Some(sanitized_cfg));
                    }
                });
                sanitized_cfg
            } else if has_live_bounds && let Some(pending) = entry.pending_initial_offset {
                // First frame after live bounds arrive: if GPUI ignored or clamped the pre-layout
                // `set_offset` back to 0.0, re-apply `pending` once instead of snapping to 0.0.
                let resolved = if handle_offset == 0.0 {
                    set_scroll_handle_offset(scroll_handle, pending, cfg.horizontal);
                    pending
                } else {
                    handle_offset
                };
                let post_handle = scroll_offset_from_handle(scroll_handle, cfg.horizontal);
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(
                            id,
                            sanitized_cfg,
                            if post_handle > 0.0 {
                                post_handle
                            } else {
                                resolved
                            },
                            None,
                        );
                    }
                });
                resolved
            } else {
                // Live ScrollHandle movement takes precedence (including scrolling back to 0.0).
                let resolved = if handle_offset > 0.0 || has_live_bounds {
                    handle_offset
                } else {
                    sanitized_cfg
                };
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(
                            id,
                            sanitized_cfg,
                            handle_offset,
                            entry.pending_initial_offset,
                        );
                    }
                });
                resolved
            }
        }
        None => {
            if handle_offset == 0.0 && sanitized_cfg > 0.0 {
                set_scroll_handle_offset(scroll_handle, sanitized_cfg, cfg.horizontal);
                let post_handle = scroll_offset_from_handle(scroll_handle, cfg.horizontal);
                let pending = (!has_live_bounds).then_some(sanitized_cfg);
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(
                            id,
                            sanitized_cfg,
                            if has_live_bounds {
                                sanitized_cfg
                            } else {
                                post_handle
                            },
                            pending,
                        );
                    }
                });
                sanitized_cfg
            } else {
                let resolved = if handle_offset > 0.0 || has_live_bounds {
                    handle_offset
                } else {
                    sanitized_cfg
                };
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(id, sanitized_cfg, handle_offset, None);
                    }
                });
                resolved
            }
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
                    let entry = store.get_or_insert(id);
                    for (&index, bounds) in item_indices.iter().zip(child_bounds.iter()) {
                        let measured = if horizontal {
                            f32::from(bounds.size.width)
                        } else {
                            f32::from(bounds.size.height)
                        };
                        if entry.record(index, measured) {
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

    #[test]
    fn gpui_initial_scroll_offset_survives_pre_layout_zero_bounds_to_live_bounds() {
        let id = ElementId::Name("initial-offset-survives".into());
        clear_gpui_item_size_cache(id.clone());

        let handle = ScrollHandle::new();
        let base_cfg = VirtualWindowConfig::new(1_000, 40.0)
            .with_viewport_size(300.0)
            .with_scroll_offset(400.0);

        // Frame 1: pre-layout bounds are 0x0, handle starts at 0.0, cfg requests 400.0.
        let frame1 = resolve_gpui_config_with_bounds(
            &id,
            &handle,
            gpui::size(px(0.0), px(0.0)),
            base_cfg.clone(),
            1_000,
        );
        assert_eq!(frame1.scroll_offset, 400.0);
        assert_eq!(frame1.viewport_size, 300.0);

        // Simulate GPUI ignoring/resetting pre-layout ScrollHandle offset back to 0.0 before layout.
        set_scroll_handle_offset(&handle, 0.0, false);
        assert_eq!(scroll_offset_from_handle(&handle, false), 0.0);

        // Frame 2: live bounds arrive (800x600). Initial offset 400.0 must be preserved and
        // re-applied to ScrollHandle instead of snapping back to 0.0!
        let frame2 = resolve_gpui_config_with_bounds(
            &id,
            &handle,
            gpui::size(px(800.0), px(600.0)),
            base_cfg.clone(),
            1_000,
        );
        assert_eq!(frame2.scroll_offset, 400.0);
        assert_eq!(frame2.viewport_size, 600.0);
        assert_eq!(scroll_offset_from_handle(&handle, false), 400.0);

        // Frame 3: once pending initial offset is consumed, user scrolling back to 0.0 is honored.
        set_scroll_handle_offset(&handle, 0.0, false);
        let frame3 = resolve_gpui_config_with_bounds(
            &id,
            &handle,
            gpui::size(px(800.0), px(600.0)),
            base_cfg,
            1_000,
        );
        assert_eq!(frame3.scroll_offset, 0.0);

        clear_gpui_item_size_cache(id);
    }

    #[test]
    fn gpui_scroll_last_dirty_measurements_and_cached_window_helpers_are_bounded_and_exact() {
        // 1. LRU cap on GPUI_SCROLL_LAST_STATE (256 entries) + in-place update without eviction loss.
        for idx in 0..=GPUI_ITEM_SIZE_CACHE_CAP {
            let key = format!("vscroll-{idx}");
            gpui_set_last_scroll(&key, idx as f32 * 10.0, 400.0);
        }
        assert_eq!(gpui_get_last_scroll("vscroll-0"), None);
        assert_eq!(gpui_get_last_scroll("vscroll-1"), Some((10.0, 400.0)));
        gpui_set_last_scroll("vscroll-extra", 99.0, 500.0);
        assert_eq!(gpui_get_last_scroll("vscroll-1"), Some((10.0, 400.0)));
        assert_eq!(gpui_get_last_scroll("vscroll-2"), None);
        clear_gpui_last_scroll("vscroll-extra");
        assert_eq!(gpui_get_last_scroll("vscroll-extra"), None);

        // 2. Generation-gated gpui_drain_dirty_item_measurements avoids steady-state clones
        //    and emits only >= 0.5px deltas, while capping GPUI_MEASURE_SENT_STATE at 256.
        let list_id = ElementId::Name("dirty-measure-list".into());
        clear_gpui_item_size_cache(list_id.clone());
        assert!(gpui_drain_dirty_item_measurements(list_id.clone()).is_empty());

        assert!(gpui_record_item_measurements(
            list_id.clone(),
            &[(0, 120.0), (1, 80.0), (2, 200.0)],
        ));
        assert_eq!(
            gpui_drain_dirty_item_measurements(list_id.clone()),
            vec![
                VirtualItemMeasurement {
                    index: 0,
                    size: 120.0
                },
                VirtualItemMeasurement {
                    index: 1,
                    size: 80.0
                },
                VirtualItemMeasurement {
                    index: 2,
                    size: 200.0
                },
            ]
        );
        // Steady-state frame with no new measurements performs zero clone and returns empty.
        assert!(gpui_drain_dirty_item_measurements(list_id.clone()).is_empty());
        // Sub-epsilon (< 0.5px) jitter does not advance generation.
        assert!(!gpui_record_item_measurements(
            list_id.clone(),
            &[(1, 80.2)]
        ));
        assert!(gpui_drain_dirty_item_measurements(list_id.clone()).is_empty());
        // Real resize on item 1 emits only item 1.
        assert!(gpui_record_item_measurements(
            list_id.clone(),
            &[(1, 140.0)]
        ));
        assert_eq!(
            gpui_drain_dirty_item_measurements(list_id.clone()),
            vec![VirtualItemMeasurement {
                index: 1,
                size: 140.0
            }]
        );

        // 3. gpui_should_update_cached_window uses cached variable sizes without cloning cfg.
        //    With item 0 = 120px [0..120), item 1 = 140px [120..260), item 2 = 200px [260..460),
        //    overscan = 0, viewport = 200px:
        //    At offset 10 [10..210) -> visible [0, 1]; at offset 55 [55..255) -> visible is STILL [0, 1]
        //    (whereas uniform 40px estimate would have crossed the 40px boundary 10 -> 55!).
        let cfg = VirtualWindowConfig::new(20, 40.0)
            .with_viewport_size(200.0)
            .with_overscan(0);
        assert!(
            !gpui_should_update_cached_window(list_id.clone(), &cfg, 10.0, 200.0, 55.0, 200.0),
            "cached 120px item 0 + 140px item 1 keep visible window [0, 1] across 10 -> 55"
        );
        assert!(
            gpui_should_update_cached_window(list_id.clone(), &cfg, 10.0, 200.0, 125.0, 200.0),
            "crossing 120px boundary of cached item 0 shifts startIndex 0 -> 1"
        );

        // Verify GPUI_MEASURE_SENT_STATE LRU cap at 256.
        for idx in 0..=GPUI_ITEM_SIZE_CACHE_CAP {
            let id = ElementId::Integer(50_000 + idx as u64);
            gpui_record_item_measurements(id.clone(), &[(0, 64.0)]);
            assert_eq!(gpui_drain_dirty_item_measurements(id).len(), 1);
        }
        GPUI_MEASURE_SENT_STATE.with(|slot| {
            assert_eq!(slot.borrow().map.len(), GPUI_ITEM_SIZE_CACHE_CAP);
        });

        clear_gpui_item_size_cache(list_id);
    }
}
