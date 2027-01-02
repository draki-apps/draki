//! Thin GPUI 0.3 windowed virtual list, grid, and table adapters backed by [`crate::Virtualizer`].
//!
//! Eligible fixed-height vertical single-lane lists automatically dispatch through a 120Hz
//! O(visible) [`gpui::uniform_list`] fast path that bypasses Taffy flexbox container and spacer
//! layout while preserving borrowed `&[T]` item slices, non-`'static` render closures, `overscan`
//! pre-staging, `pending_initial_offset` Frame-1-to-Frame-2 restoration, `scroll_to_index`,
//! `on_scroll` / `on_end_reached`, `empty` states, and keyboard/wheel scrolling. Variable-height,
//! gapped, padded, horizontal, sticky-item, and custom header/footer configurations fall back
//! seamlessly to the general spacer virtualizer.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use draki_gpui_core::gpui::{ScrollHandle, UniformListScrollHandle, UniformListScrollState};
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, point, px, uniform_list,
};

#[doc(hidden)]
pub use gpui as __reexport_gpui;

use crate::options::ScrollAlignment;
use crate::window::{
    AdapterLaneSlice, ITEM_MEASURE_EPSILON, VirtualWindowConfig, compute_adapter_window,
    compute_scroll_offset_for_index_with_extra_sizes, compute_uniform_window,
    is_virtual_end_reached_with_extra_sizes, sanitize_non_negative, should_update_virtual_window,
    should_update_virtual_window_with_extra_sizes,
};
pub use crate::window::{VirtualItemMeasurement, VirtualItemSizeCache, apply_item_measurement};

const GPUI_ITEM_SIZE_CACHE_CAP: usize = 256;
const GPUI_SCROLL_SYNC_EPSILON: f32 = 0.01;

/// Optional in-flow header, in-flow footer, and empty-state elements for
/// [`virtual_list_with_extras`] and [`virtual_list_auto_measured_with_extras`].
#[derive(Default)]
pub struct GpuiVirtualListExtras {
    pub header: Option<AnyElement>,
    pub footer: Option<AnyElement>,
    pub empty: Option<AnyElement>,
}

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
struct GpuiUniformHandleStore {
    map: HashMap<ElementId, UniformListScrollHandle>,
    order: VecDeque<ElementId>,
}

impl GpuiUniformHandleStore {
    fn touch(&mut self, id: &ElementId) {
        if self.order.back() == Some(id) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == id) {
            let existing = self.order.remove(pos).expect("indexed uniform handle id");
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

    fn ensure(&mut self, id: &ElementId, scroll_handle: &ScrollHandle) -> UniformListScrollHandle {
        if let Some(existing) = self.map.get(id).cloned() {
            existing.0.borrow_mut().base_handle = scroll_handle.clone();
            self.touch(id);
            return existing;
        }
        let created = UniformListScrollHandle(Rc::new(RefCell::new(UniformListScrollState {
            base_handle: scroll_handle.clone(),
            deferred_scroll_to_item: None,
            last_item_size: None,
            y_flipped: false,
        })));
        self.map.insert(id.clone(), created.clone());
        self.touch(id);
        created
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
struct GpuiKeyedValueStore<V: Copy> {
    map: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V: Copy> GpuiKeyedValueStore<V> {
    fn touch(&mut self, vkey: &str) {
        if self.order.back().is_some_and(|existing| existing == vkey) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == vkey) {
            let existing = self
                .order
                .remove(pos)
                .expect("indexed gpui keyed store entry");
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

    fn get(&mut self, vkey: &str) -> Option<V> {
        let val = self.map.get(vkey).copied()?;
        self.touch(vkey);
        Some(val)
    }

    fn set(&mut self, vkey: &str, value: V) {
        if let Some(existing) = self.map.get_mut(vkey) {
            *existing = value;
        } else {
            self.map.insert(vkey.to_owned(), value);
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
    static GPUI_UNIFORM_HANDLES: RefCell<GpuiUniformHandleStore> =
        RefCell::new(GpuiUniformHandleStore::default());
    static GPUI_SCROLL_LAST_STATE: RefCell<GpuiKeyedValueStore<(f32, f32)>> =
        RefCell::new(GpuiKeyedValueStore::default());
    static GPUI_SCROLL_INDEX_LAST_STATE: RefCell<GpuiKeyedValueStore<Option<usize>>> =
        RefCell::new(GpuiKeyedValueStore::default());
    static GPUI_END_REACHED_STATE: RefCell<GpuiKeyedValueStore<Option<usize>>> =
        RefCell::new(GpuiKeyedValueStore::default());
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
    fn compute_adapter_slice(
        &self,
        resolved: &VirtualWindowConfig,
        item_count: usize,
    ) -> crate::window::AdapterWindowSlice {
        match self {
            Self::None => compute_adapter_window(resolved, None),
            Self::ThreadLocal(id) => GPUI_ITEM_SIZE_CACHES.with(|slot| {
                let Ok(mut store) = slot.try_borrow_mut() else {
                    return compute_adapter_window(resolved, None);
                };
                let Some(entry) = store.get_mut(id) else {
                    return compute_adapter_window(resolved, None);
                };
                if entry.cache.is_empty() {
                    return compute_adapter_window(resolved, None);
                }
                entry.retain_in_bounds(item_count);
                compute_adapter_window(resolved, Some(entry.cache.as_map()))
            }),
            Self::Shared(cache) => {
                let mut guard = draki_runtime::sync::lock_or_recover(cache);
                if guard.is_empty() {
                    drop(guard);
                    compute_adapter_window(resolved, None)
                } else {
                    guard.retain_in_bounds(item_count);
                    compute_adapter_window(resolved, Some(guard.as_map()))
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
                let mut guard = draki_runtime::sync::lock_or_recover(cache);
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

/// Returns `true` when `cfg` can be rendered via GPUI's native 120Hz O(visible)
/// [`gpui::uniform_list`] fast path without altering layout geometry or scroll semantics.
///
/// Eligibility requires:
/// - Vertical single-lane layout (`!cfg.horizontal && cfg.lanes <= 1`)
/// - Strictly positive finite fixed `estimate_size > 0.0`
/// - Zero inter-item `gap` (`cfg.gap.is_finite() && cfg.gap <= 0.0`)
/// - Zero scrollable start/end content padding (`cfg.padding_start <= 0.0 && cfg.padding_end <= 0.0`, finite)
/// - No pinned in-list sticky headers (`cfg.sticky_indices.is_empty()`)
/// - No variable-height overrides (`cfg.measured_sizes.is_empty()`)
#[inline]
pub fn is_gpui_uniform_list_eligible(cfg: &VirtualWindowConfig) -> bool {
    !cfg.horizontal
        && cfg.lanes <= 1
        && cfg.estimate_size.is_finite()
        && cfg.estimate_size > 0.0
        && cfg.gap.is_finite()
        && cfg.gap <= 0.0
        && cfg.padding_start.is_finite()
        && cfg.padding_start <= 0.0
        && cfg.padding_end.is_finite()
        && cfg.padding_end <= 0.0
        && cfg.sticky_indices.is_empty()
        && cfg.measured_sizes.is_empty()
}

fn ensure_uniform_handle(id: &ElementId, scroll_handle: &ScrollHandle) -> UniformListScrollHandle {
    GPUI_UNIFORM_HANDLES.with(|slot| match slot.try_borrow_mut() {
        Ok(mut store) => store.ensure(id, scroll_handle),
        Err(_) => UniformListScrollHandle(Rc::new(RefCell::new(UniformListScrollState {
            base_handle: scroll_handle.clone(),
            deferred_scroll_to_item: None,
            last_item_size: None,
            y_flipped: false,
        }))),
    })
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
            store.set(vkey, (offset, viewport));
        }
    });
}

/// Clears the last emitted `(scroll_offset, viewport)`, `scroll_to_index`, and `end_reached`
/// tracking entries for `vkey`.
pub fn clear_gpui_last_scroll(vkey: &str) {
    GPUI_SCROLL_LAST_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(vkey);
        }
    });
    GPUI_SCROLL_INDEX_LAST_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(vkey);
        }
    });
    GPUI_END_REACHED_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(vkey);
        }
    });
}

/// Synchronizes `scroll_handle` with `cfg_offset` (including `pending_initial_offset` restoration
/// across pre-layout `0x0` bounds → live bounds) and returns `(effective_offset, raw_measured_viewport)`.
pub fn gpui_sync_scroll_offset(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    cfg_offset: f32,
    horizontal: bool,
) -> (f32, f32) {
    let key = id.into();
    let bounds = scroll_handle.bounds().size;
    let effective = sync_gpui_scroll_offset(&key, scroll_handle, bounds, cfg_offset, horizontal);
    let measured_vp = if horizontal {
        f32::from(bounds.width)
    } else {
        f32::from(bounds.height)
    };
    (effective, measured_vp)
}

/// Programmatically scrolls `scroll_handle` to `index` (clamped to `0..cfg.count - 1`; no-op
/// returning `None` when `cfg.count == 0`), preserving `pending_initial_offset` when invoked
/// before live layout bounds exist.
pub fn gpui_scroll_to_index(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    index: usize,
    align: ScrollAlignment,
    cfg: &VirtualWindowConfig,
) -> Option<f32> {
    if cfg.count == 0 {
        return None;
    }
    let key = id.into();
    let bounds = scroll_handle.bounds().size;
    let has_live_bounds = f32::from(bounds.width) > 0.0 || f32::from(bounds.height) > 0.0;
    let measured_vp = if cfg.horizontal {
        f32::from(bounds.width)
    } else {
        f32::from(bounds.height)
    };

    let mut effective_cfg = cfg.clone();
    effective_cfg.scroll_offset = scroll_offset_from_handle(scroll_handle, cfg.horizontal);
    if has_live_bounds {
        effective_cfg.viewport_size = resolve_gpui_viewport(cfg.viewport_size, measured_vp);
    }

    let target_offset = GPUI_ITEM_SIZE_CACHES.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return compute_scroll_offset_for_index_with_extra_sizes(
                &effective_cfg,
                index,
                align,
                None,
            );
        };
        let Some(entry) = store.get_mut(&key) else {
            return compute_scroll_offset_for_index_with_extra_sizes(
                &effective_cfg,
                index,
                align,
                None,
            );
        };
        if entry.cache.is_empty() {
            return compute_scroll_offset_for_index_with_extra_sizes(
                &effective_cfg,
                index,
                align,
                None,
            );
        }
        entry.retain_in_bounds(effective_cfg.count);
        compute_scroll_offset_for_index_with_extra_sizes(
            &effective_cfg,
            index,
            align,
            Some(entry.cache.as_map()),
        )
    })?;

    set_scroll_handle_offset(scroll_handle, target_offset, cfg.horizontal);
    let post_handle = scroll_offset_from_handle(scroll_handle, cfg.horizontal);
    let pending = (!has_live_bounds && target_offset > 0.0).then_some(target_offset);
    let sanitized_cfg = sanitize_non_negative(cfg.scroll_offset);
    GPUI_SCROLL_SYNC_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.set(
                &key,
                sanitized_cfg,
                if has_live_bounds {
                    target_offset
                } else {
                    post_handle
                },
                pending,
            );
        }
    });
    Some(target_offset)
}

/// Declaratively applies `target_index` once whenever it changes for `vkey` (clamping out-of-bounds
/// positive indices to `cfg.count - 1`, and treating `None` or negative indices as inactive).
pub fn gpui_sync_scroll_to_index(
    vkey: &str,
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    target_index: Option<isize>,
    align: ScrollAlignment,
    cfg: &VirtualWindowConfig,
) -> Option<f32> {
    let normalized = target_index.and_then(|raw| (raw >= 0).then_some(raw as usize));
    let prev = GPUI_SCROLL_INDEX_LAST_STATE.with(|slot| {
        slot.try_borrow_mut()
            .ok()
            .and_then(|mut store| store.get(vkey))
            .flatten()
    });
    if normalized == prev {
        return None;
    }
    GPUI_SCROLL_INDEX_LAST_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.set(vkey, normalized);
        }
    });
    let idx = normalized?;
    gpui_scroll_to_index(id, scroll_handle, idx, align, cfg)
}

/// Edge-triggered end-of-list detector for `vkey`: returns `true` once when the visible window
/// reaches within `threshold_items` of `cfg.count`, re-arming automatically when `cfg.count`
/// grows (infinite-scroll pagination) or when the user scrolls back away from the end.
pub fn gpui_check_end_reached(
    vkey: &str,
    id: impl Into<ElementId>,
    cfg: &VirtualWindowConfig,
    threshold_items: usize,
) -> bool {
    if cfg.count == 0 {
        GPUI_END_REACHED_STATE.with(|slot| {
            if let Ok(mut store) = slot.try_borrow_mut() {
                store.set(vkey, None);
            }
        });
        return false;
    }
    let key = id.into();
    let reached = GPUI_ITEM_SIZE_CACHES.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, None);
        };
        let Some(entry) = store.get_mut(&key) else {
            return is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, None);
        };
        if entry.cache.is_empty() {
            return is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, None);
        }
        is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, Some(entry.cache.as_map()))
    });

    GPUI_END_REACHED_STATE.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return reached;
        };
        let last_fired = store.get(vkey).flatten();
        if reached {
            if last_fired == Some(cfg.count) {
                false
            } else {
                store.set(vkey, Some(cfg.count));
                true
            }
        } else {
            if last_fired == Some(cfg.count) {
                store.set(vkey, None);
            }
            false
        }
    })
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

/// Clears the thread-local GPUI [`VirtualItemSizeCache`], measurement tracking, uniform handle,
/// and scroll sync state for `id`.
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
    GPUI_UNIFORM_HANDLES.with(|slot| {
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

fn sync_gpui_scroll_offset(
    id: &ElementId,
    scroll_handle: &ScrollHandle,
    bounds: gpui::Size<gpui::Pixels>,
    raw_cfg_offset: f32,
    horizontal: bool,
) -> f32 {
    let has_live_bounds = f32::from(bounds.width) > 0.0 || f32::from(bounds.height) > 0.0;
    let handle_offset = scroll_offset_from_handle(scroll_handle, horizontal);
    let sanitized_cfg = sanitize_non_negative(raw_cfg_offset);

    let prev = GPUI_SCROLL_SYNC_STATE.with(|slot| {
        slot.try_borrow_mut()
            .ok()
            .and_then(|mut store| store.get(id))
    });

    match prev {
        Some(entry) => {
            let cfg_changed = (sanitized_cfg - entry.last_cfg).abs() >= GPUI_SCROLL_SYNC_EPSILON;
            let handle_changed =
                (handle_offset - entry.last_handle).abs() >= GPUI_SCROLL_SYNC_EPSILON;
            if cfg_changed && !handle_changed {
                set_scroll_handle_offset(scroll_handle, sanitized_cfg, horizontal);
                let post_handle = scroll_offset_from_handle(scroll_handle, horizontal);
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
                set_scroll_handle_offset(scroll_handle, sanitized_cfg, horizontal);
                let post_handle = scroll_offset_from_handle(scroll_handle, horizontal);
                GPUI_SCROLL_SYNC_STATE.with(|slot| {
                    if let Ok(mut store) = slot.try_borrow_mut() {
                        store.set(id, sanitized_cfg, post_handle, Some(sanitized_cfg));
                    }
                });
                sanitized_cfg
            } else if has_live_bounds && let Some(pending) = entry.pending_initial_offset {
                let resolved = if handle_offset == 0.0 {
                    set_scroll_handle_offset(scroll_handle, pending, horizontal);
                    pending
                } else {
                    handle_offset
                };
                let post_handle = scroll_offset_from_handle(scroll_handle, horizontal);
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
                set_scroll_handle_offset(scroll_handle, sanitized_cfg, horizontal);
                let post_handle = scroll_offset_from_handle(scroll_handle, horizontal);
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
    cfg.scroll_offset =
        sync_gpui_scroll_offset(id, scroll_handle, bounds, cfg.scroll_offset, cfg.horizontal);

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

fn attach_gpui_keyboard_scroll<E>(
    element: E,
    scroll_handle: &ScrollHandle,
    estimate_size: f32,
    horizontal: bool,
) -> E
where
    E: gpui::InteractiveElement,
{
    let step_px = if estimate_size.is_finite() && estimate_size > 0.0 {
        estimate_size
    } else {
        crate::window::DEFAULT_ESTIMATE_SIZE
    };
    let handle = scroll_handle.clone();
    element
        .tab_index(0)
        .tab_stop(false)
        .on_key_down(move |event, window, _cx| {
            if window.default_prevented() || event.keystroke.modifiers.modified() {
                return;
            }
            let max_off = if horizontal {
                f32::from(handle.max_offset().x)
            } else {
                f32::from(handle.max_offset().y)
            };
            if !max_off.is_finite() || max_off <= 0.0 {
                return;
            }
            let bounds = handle.bounds().size;
            let viewport = if horizontal {
                f32::from(bounds.width)
            } else {
                f32::from(bounds.height)
            };
            let page_step = (viewport.max(step_px) - step_px).max(step_px);
            let cur = scroll_offset_from_handle(&handle, horizontal);
            let key = event.keystroke.key.as_str();
            let target = if horizontal {
                match key {
                    "left" => (cur - step_px).max(0.0),
                    "right" => (cur + step_px).min(max_off),
                    "pageup" => (cur - page_step).max(0.0),
                    "pagedown" => (cur + page_step).min(max_off),
                    "home" => 0.0,
                    "end" => max_off,
                    _ => return,
                }
            } else {
                match key {
                    "up" => (cur - step_px).max(0.0),
                    "down" => (cur + step_px).min(max_off),
                    "pageup" => (cur - page_step).max(0.0),
                    "pagedown" => (cur + page_step).min(max_off),
                    "home" => 0.0,
                    "end" => max_off,
                    _ => return,
                }
            };
            if (target - cur).abs() > GPUI_SCROLL_SYNC_EPSILON {
                set_scroll_handle_offset(&handle, target, horizontal);
                window.refresh();
            }
        })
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
                let mut guard = draki_runtime::sync::lock_or_recover(cache);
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
        if changed {
            window.on_next_frame(|window, _cx| {
                window.refresh();
            });
        }
    })
}

fn build_lane_column<T, F>(
    lane_slice: &AdapterLaneSlice,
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

    if !lane_slice.indices.is_empty() {
        let mut items_box = div().w_full().flex().flex_col().flex_shrink_0();
        if gap > 0.0 {
            items_box = items_box.gap(px(gap));
        }
        let mut rendered_indices = if sink.is_enabled() {
            Vec::with_capacity(lane_slice.indices.len())
        } else {
            Vec::new()
        };
        lane_slice.indices.for_each(|index| {
            if let Some(item) = items.get(index) {
                if sink.is_enabled() {
                    rendered_indices.push(index);
                }
                items_box.extend(std::iter::once(render_item(item, index)));
            }
        });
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
    sticky_indices: &[usize],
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
    if sticky_indices.is_empty() {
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
        Vec::with_capacity(sticky_indices.len())
    } else {
        Vec::new()
    };
    for &index in sticky_indices {
        if let Some(item) = items.get(index) {
            if sink.is_enabled() {
                rendered_indices.push(index);
            }
            sticky_box = sticky_box.child(render_item(item, index));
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

fn build_gpui_uniform_list<T, F>(
    id: ElementId,
    scroll_handle: &ScrollHandle,
    items: &[T],
    resolved: &VirtualWindowConfig,
    mut render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    let slice = compute_uniform_window(resolved)
        .expect("is_gpui_uniform_list_eligible guarantees uniform single-lane config");
    let item_count = items.len();
    let item_height = slice.item_size;
    let window_start = slice.start_index;
    let window_end = slice.end_exclusive;

    // Guard GPUI UniformList against negative scroll offsets on short non-scrollable lists when
    // live viewport bounds exceed total content height.
    let live_height = f32::from(scroll_handle.bounds().size.height);
    if live_height > 0.0
        && slice.total_size <= live_height
        && scroll_offset_from_handle(scroll_handle, false) > 0.0
    {
        set_scroll_handle_offset(scroll_handle, 0.0, false);
    }

    let mut slots: Vec<Option<AnyElement>> =
        Vec::with_capacity(window_end.saturating_sub(window_start));
    for ix in window_start..window_end {
        let slot = items.get(ix).map(|item| {
            div()
                .w_full()
                .h(px(item_height))
                .flex_shrink_0()
                .child(render_item(item, ix))
                .into_any_element()
        });
        slots.push(slot);
    }

    let slots_cell = RefCell::new(slots);
    let probe_calls = Cell::new(0u8);
    let scheduled_miss_refresh = Cell::new(false);
    let uniform_handle = ensure_uniform_handle(&id, scroll_handle);

    let list = uniform_list(id, item_count, move |range, window, _cx| {
        let call_no = probe_calls.get();
        probe_calls.set(call_no.saturating_add(1));
        if call_no < 2 && range.len() == 1 {
            return vec![div().w_full().h(px(item_height)).into_any_element()];
        }

        let mut out = Vec::with_capacity(range.len());
        let mut missed = false;
        if let Ok(mut guard) = slots_cell.try_borrow_mut() {
            for ix in range {
                let taken = if ix >= window_start && ix < window_end {
                    guard.get_mut(ix - window_start).and_then(Option::take)
                } else {
                    None
                };
                if let Some(el) = taken {
                    out.push(el);
                } else {
                    missed = true;
                    out.push(div().w_full().h(px(item_height)).into_any_element());
                }
            }
        } else {
            for _ in range {
                out.push(div().w_full().h(px(item_height)).into_any_element());
            }
        }
        if missed && !scheduled_miss_refresh.replace(true) {
            window.on_next_frame(|window, _cx| {
                window.refresh();
            });
        }
        out
    })
    .size_full()
    .track_scroll(&uniform_handle);

    attach_gpui_keyboard_scroll(list, scroll_handle, item_height, false).into_any_element()
}

fn virtual_list_inner_with_extras<T, F>(
    id: ElementId,
    scroll_handle: &ScrollHandle,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    sink: GpuiMeasureSink,
    extras: GpuiVirtualListExtras,
    mut render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.lanes = 1;
    let resolved = resolve_gpui_config(&id, scroll_handle, cfg, items.len());
    let horizontal = resolved.horizontal;
    let gap = sanitize_non_negative(resolved.gap);

    if items.is_empty() && extras.empty.is_some() {
        let mut container = div().id(id).track_scroll(scroll_handle).size_full().flex();
        container = if horizontal {
            container.overflow_x_scroll().flex_row()
        } else {
            container.overflow_y_scroll().flex_col()
        };
        if let Some(hdr) = extras.header {
            container = container.child(hdr);
        }
        if let Some(empty_el) = extras.empty {
            container = container.child(empty_el);
        }
        if let Some(ftr) = extras.footer {
            container = container.child(ftr);
        }
        return attach_gpui_keyboard_scroll(
            container,
            scroll_handle,
            resolved.estimate_size,
            horizontal,
        )
        .into_any_element();
    }

    if !sink.is_enabled()
        && extras.header.is_none()
        && extras.footer.is_none()
        && is_gpui_uniform_list_eligible(&resolved)
    {
        return build_gpui_uniform_list(id, scroll_handle, items, &resolved, render_item);
    }

    let slice = sink.compute_adapter_slice(&resolved, items.len());
    let flow_lane = slice.lanes.first();
    let scroll_el: AnyElement = if horizontal {
        let mut track = div().h_full().flex().flex_row().flex_shrink_0();
        if let Some(hdr) = extras.header {
            track = track.child(div().h_full().flex_shrink_0().child(hdr));
        }
        if slice.leading_spacer > 0.0 {
            track = track.child(div().h_full().w(px(slice.leading_spacer)).flex_shrink_0());
        }
        if !flow_lane.indices.is_empty() {
            let mut items_box = div().h_full().flex().flex_row().flex_shrink_0();
            if gap > 0.0 {
                items_box = items_box.gap(px(gap));
            }
            let mut rendered_indices = if sink.is_enabled() {
                Vec::with_capacity(flow_lane.indices.len())
            } else {
                Vec::new()
            };
            flow_lane.indices.for_each(|index| {
                if let Some(item) = items.get(index) {
                    if sink.is_enabled() {
                        rendered_indices.push(index);
                    }
                    items_box.extend(std::iter::once(render_item(item, index)));
                }
            });
            items_box = attach_prepaint_measurement(items_box, rendered_indices, true, &sink);
            track = track.child(items_box);
        }
        if slice.trailing_spacer > 0.0 {
            track = track.child(div().h_full().w(px(slice.trailing_spacer)).flex_shrink_0());
        }
        if let Some(ftr) = extras.footer {
            track = track.child(div().h_full().flex_shrink_0().child(ftr));
        }

        let scroll = div()
            .id(id)
            .track_scroll(scroll_handle)
            .overflow_x_scroll()
            .size_full()
            .flex()
            .flex_row()
            .child(track);
        attach_gpui_keyboard_scroll(scroll, scroll_handle, resolved.estimate_size, true)
            .into_any_element()
    } else {
        let lane_content = build_lane_column(flow_lane, items, gap, false, &sink, &mut render_item);
        let mut scroll = div()
            .id(id)
            .track_scroll(scroll_handle)
            .overflow_y_scroll()
            .size_full()
            .flex()
            .flex_col();
        if let Some(hdr) = extras.header {
            scroll = scroll.child(div().w_full().flex_shrink_0().child(hdr));
        }
        scroll = scroll.child(lane_content);
        if let Some(ftr) = extras.footer {
            scroll = scroll.child(div().w_full().flex_shrink_0().child(ftr));
        }
        attach_gpui_keyboard_scroll(scroll, scroll_handle, resolved.estimate_size, false)
            .into_any_element()
    };

    wrap_with_sticky(
        &slice.sticky_indices,
        items,
        horizontal,
        gap,
        &sink,
        scroll_el,
        &mut render_item,
    )
}

/// Renders a windowed virtual list in GPUI 0.3.
///
/// Automatically dispatches to the 120Hz O(visible) [`gpui::uniform_list`] fast path whenever
/// [`is_gpui_uniform_list_eligible`] holds, falling back cleanly to the general spacer virtualizer
/// for gapped, padded, horizontal, sticky, or variable-height lists.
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
    virtual_list_inner_with_extras(
        id.into(),
        scroll_handle,
        items,
        cfg,
        GpuiMeasureSink::None,
        GpuiVirtualListExtras::default(),
        render_item,
    )
}

/// Renders a windowed virtual list in GPUI 0.3 with optional header, footer, and empty-state
/// elements. Custom in-flow `header` / `footer` elements automatically select the general spacer
/// virtualizer fallback, while `empty` renders when `items.is_empty()`.
pub fn virtual_list_with_extras<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    extras: GpuiVirtualListExtras,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    virtual_list_inner_with_extras(
        id.into(),
        scroll_handle,
        items,
        cfg,
        GpuiMeasureSink::None,
        extras,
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
    virtual_list_inner_with_extras(
        element_id,
        scroll_handle,
        items,
        cfg,
        sink,
        GpuiVirtualListExtras::default(),
        render_item,
    )
}

/// Renders an auto-measured virtual list in GPUI 0.3 with optional header, footer, and empty-state
/// elements.
pub fn virtual_list_auto_measured_with_extras<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    extras: GpuiVirtualListExtras,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    let element_id = id.into();
    let sink = GpuiMeasureSink::ThreadLocal(element_id.clone());
    virtual_list_inner_with_extras(
        element_id,
        scroll_handle,
        items,
        cfg,
        sink,
        extras,
        render_item,
    )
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
    virtual_list_inner_with_extras(
        id.into(),
        scroll_handle,
        items,
        cfg,
        GpuiMeasureSink::Shared(cache),
        GpuiVirtualListExtras::default(),
        render_item,
    )
}

fn virtual_grid_inner<T, F>(
    id: ElementId,
    scroll_handle: &ScrollHandle,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    sink: GpuiMeasureSink,
    empty: Option<AnyElement>,
    mut render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.lanes = cfg.lanes.max(1);
    cfg.horizontal = false;
    let resolved = resolve_gpui_config(&id, scroll_handle, cfg, items.len());
    let gap = sanitize_non_negative(resolved.gap);

    if items.is_empty()
        && let Some(empty_el) = empty
    {
        let scroll = div()
            .id(id)
            .track_scroll(scroll_handle)
            .overflow_y_scroll()
            .size_full()
            .flex()
            .flex_col()
            .child(empty_el);
        return attach_gpui_keyboard_scroll(scroll, scroll_handle, resolved.estimate_size, false)
            .into_any_element();
    }

    let slice = sink.compute_adapter_slice(&resolved, items.len());

    let mut lanes_row = div().w_full().flex().flex_row().flex_shrink_0();
    if gap > 0.0 {
        lanes_row = lanes_row.gap(px(gap));
    }
    for lane_slice in slice.lanes.as_slice() {
        lanes_row = lanes_row.child(build_lane_column(
            lane_slice,
            items,
            gap,
            true,
            &sink,
            &mut render_item,
        ));
    }

    let scroll = div()
        .id(id)
        .track_scroll(scroll_handle)
        .overflow_y_scroll()
        .size_full()
        .flex()
        .flex_col()
        .child(lanes_row);
    let scroll_el =
        attach_gpui_keyboard_scroll(scroll, scroll_handle, resolved.estimate_size, false)
            .into_any_element();

    wrap_with_sticky(
        &slice.sticky_indices,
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
        None,
        render_item,
    )
}

/// Renders a windowed multi-lane virtual grid in GPUI 0.3 with an optional empty-state element.
pub fn virtual_grid_with_empty<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    empty: Option<AnyElement>,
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
        empty,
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
    virtual_grid_inner(
        element_id,
        scroll_handle,
        items,
        cfg,
        sink,
        None,
        render_item,
    )
}

/// Renders an auto-measured multi-lane virtual grid in GPUI 0.3 with an optional empty-state
/// element.
pub fn virtual_grid_auto_measured_with_empty<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    items: &[T],
    cfg: VirtualWindowConfig,
    empty: Option<AnyElement>,
    render_item: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    let element_id = id.into();
    let sink = GpuiMeasureSink::ThreadLocal(element_id.clone());
    virtual_grid_inner(
        element_id,
        scroll_handle,
        items,
        cfg,
        sink,
        empty,
        render_item,
    )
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
        None,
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

/// Renders a virtualized table in GPUI 0.3 with an optional sticky header and empty-state element.
pub fn virtual_table_with_empty<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    header: Option<AnyElement>,
    empty: Option<AnyElement>,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    render_row: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.horizontal = false;
    cfg.lanes = 1;
    let body = virtual_list_with_extras(
        id,
        scroll_handle,
        items,
        cfg,
        GpuiVirtualListExtras {
            header: None,
            footer: None,
            empty,
        },
        render_row,
    );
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

/// Renders an auto-measured virtualized table in GPUI 0.3 with an optional empty-state element.
pub fn virtual_table_auto_measured_with_empty<T, F>(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollHandle,
    header: Option<AnyElement>,
    empty: Option<AnyElement>,
    items: &[T],
    mut cfg: VirtualWindowConfig,
    render_row: F,
) -> AnyElement
where
    F: FnMut(&T, usize) -> AnyElement,
{
    cfg.horizontal = false;
    cfg.lanes = 1;
    let body = virtual_list_auto_measured_with_extras(
        id,
        scroll_handle,
        items,
        cfg,
        GpuiVirtualListExtras {
            header: None,
            footer: None,
            empty,
        },
        render_row,
    );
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
    use crate::window::AdapterFlowIndices;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn gpui_item_size_cache_is_lru_capped_and_recovers_from_poison() {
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
            let mut guard = poisoned.lock().expect("lock");
            guard.record(0, 120.0);
            panic!("poison gpui cache");
        }));
        assert!(cache.is_poisoned());

        let sink = GpuiMeasureSink::Shared(Arc::clone(&cache));
        assert!(sink.record_batch(&[(1, 80.0)]));
        let cfg = VirtualWindowConfig::new(10, 40.0)
            .with_viewport_size(200.0)
            .with_overscan(0);
        let slice = sink.compute_adapter_slice(&cfg, 10);
        assert_eq!(
            match &slice.lanes.first().indices {
                AdapterFlowIndices::Range(r) => r.clone().collect::<Vec<_>>(),
                AdapterFlowIndices::Vec(v) => v.clone(),
            },
            vec![0, 1]
        );
    }

    #[test]
    fn gpui_uniform_list_eligibility_predicate_covers_all_fast_path_and_fallback_rules() {
        let base = VirtualWindowConfig::new(1_000, 40.0)
            .with_viewport_size(600.0)
            .with_overscan(2);
        assert!(is_gpui_uniform_list_eligible(&base));
        assert!(is_gpui_uniform_list_eligible(
            &VirtualWindowConfig::new(0, 32.0).with_lanes(0)
        ));

        assert!(!is_gpui_uniform_list_eligible(
            &base.clone().with_horizontal(true)
        ));
        assert!(!is_gpui_uniform_list_eligible(&base.clone().with_lanes(2)));
        assert!(!is_gpui_uniform_list_eligible(&base.clone().with_gap(4.0)));
        assert!(!is_gpui_uniform_list_eligible(
            &base.clone().with_gap(f32::NAN)
        ));
        assert!(!is_gpui_uniform_list_eligible(
            &base.clone().with_padding_start(8.0)
        ));
        assert!(!is_gpui_uniform_list_eligible(
            &base.clone().with_padding_end(8.0)
        ));
        assert!(!is_gpui_uniform_list_eligible(
            &base.clone().with_sticky_indices(vec![0])
        ));
        assert!(!is_gpui_uniform_list_eligible(
            &base.clone().with_measured_size(3, 96.0)
        ));
        assert!(!is_gpui_uniform_list_eligible(&VirtualWindowConfig::new(
            100, 0.0
        )));
        assert!(!is_gpui_uniform_list_eligible(&VirtualWindowConfig::new(
            100, -10.0
        )));
        assert!(!is_gpui_uniform_list_eligible(&VirtualWindowConfig::new(
            100,
            f32::NAN
        )));
        assert!(!is_gpui_uniform_list_eligible(&VirtualWindowConfig::new(
            100,
            f32::INFINITY
        )));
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
    fn gpui_scroll_to_index_clamping_and_end_reached_deduplication() {
        let id = ElementId::Name("scroll-to-index-list".into());
        let vkey = "scroll-to-index-vkey";
        clear_gpui_item_size_cache(id.clone());
        clear_gpui_last_scroll(vkey);

        let handle = ScrollHandle::new();
        let cfg = VirtualWindowConfig::new(100, 40.0)
            .with_viewport_size(200.0)
            .with_overscan(1);

        // Empty list returns None and leaves handle at 0.
        assert_eq!(
            gpui_scroll_to_index(
                id.clone(),
                &handle,
                10,
                ScrollAlignment::Start,
                &VirtualWindowConfig::new(0, 40.0),
            ),
            None
        );
        assert_eq!(scroll_offset_from_handle(&handle, false), 0.0);

        // Clamps out-of-bounds index 999_999 to count - 1 (99) -> max_offset = 100*40 - 200 = 3800.
        assert_eq!(
            gpui_scroll_to_index(id.clone(), &handle, 999_999, ScrollAlignment::Start, &cfg),
            Some(3_800.0)
        );
        assert_eq!(scroll_offset_from_handle(&handle, false), 3_800.0);

        // Declarative gpui_sync_scroll_to_index deduplicates repeated renders of the same target.
        assert_eq!(
            gpui_sync_scroll_to_index(
                vkey,
                id.clone(),
                &handle,
                Some(10),
                ScrollAlignment::Start,
                &cfg,
            ),
            Some(400.0)
        );
        set_scroll_handle_offset(&handle, 520.0, false);
        assert_eq!(
            gpui_sync_scroll_to_index(
                vkey,
                id.clone(),
                &handle,
                Some(10),
                ScrollAlignment::Start,
                &cfg,
            ),
            None
        );
        assert_eq!(scroll_offset_from_handle(&handle, false), 520.0);

        // Negative index resets declarative tracking so re-selecting 10 scrolls again.
        assert_eq!(
            gpui_sync_scroll_to_index(
                vkey,
                id.clone(),
                &handle,
                Some(-1),
                ScrollAlignment::Start,
                &cfg,
            ),
            None
        );
        assert_eq!(
            gpui_sync_scroll_to_index(
                vkey,
                id.clone(),
                &handle,
                Some(10),
                ScrollAlignment::Start,
                &cfg,
            ),
            Some(400.0)
        );

        // Edge-triggered end-reached fires once at bottom, resets on scroll away or count growth.
        let near_top = cfg.clone().with_scroll_offset(400.0);
        assert!(!gpui_check_end_reached(vkey, id.clone(), &near_top, 1));
        let at_end = cfg.clone().with_scroll_offset(3_800.0);
        assert!(gpui_check_end_reached(vkey, id.clone(), &at_end, 1));
        assert!(!gpui_check_end_reached(vkey, id.clone(), &at_end, 1));

        // Infinite-scroll page append (100 -> 150 items): reaching the new end fires once more.
        let grown_end = VirtualWindowConfig::new(150, 40.0)
            .with_viewport_size(200.0)
            .with_scroll_offset(5_800.0);
        assert!(gpui_check_end_reached(vkey, id.clone(), &grown_end, 1));
        assert!(!gpui_check_end_reached(vkey, id.clone(), &grown_end, 1));

        clear_gpui_item_size_cache(id);
        clear_gpui_last_scroll(vkey);
    }

    #[test]
    fn gpui_scroll_last_dirty_measurements_and_cached_window_helpers_are_bounded_and_exact() {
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
        assert!(gpui_drain_dirty_item_measurements(list_id.clone()).is_empty());
        assert!(!gpui_record_item_measurements(
            list_id.clone(),
            &[(1, 80.2)]
        ));
        assert!(gpui_drain_dirty_item_measurements(list_id.clone()).is_empty());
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
