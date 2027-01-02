//! Thin Iced 0.14 windowed virtual list, grid, and table adapters backed by [`crate::Virtualizer`].

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::{Column, Id, Row, Space, scrollable};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector, window};

#[doc(hidden)]
pub use iced as __reexport_iced;

use crate::options::ScrollAlignment;
use crate::window::{
    AdapterLaneSlice, AdapterWindowSlice, VirtualScrollMetrics, VirtualWindowConfig,
    compute_adapter_window, compute_scroll_offset_for_index_with_extra_sizes,
    is_virtual_end_reached_with_extra_sizes, sanitize_non_negative,
};
pub use crate::window::{
    ITEM_MEASURE_EPSILON, VirtualItemMeasurement, VirtualItemSizeCache, apply_item_measurement,
};

const ICED_ITEM_SIZE_CACHE_CAP: usize = 256;

/// Optional in-flow header, in-flow footer, and empty-state elements for
/// [`virtual_list_with_extras`] and [`virtual_list_measured_with_extras`].
pub struct IcedVirtualListExtras<'a, M> {
    pub header: Option<Element<'a, M>>,
    pub footer: Option<Element<'a, M>>,
    pub empty: Option<Element<'a, M>>,
}

impl<M> Default for IcedVirtualListExtras<'_, M> {
    fn default() -> Self {
        Self {
            header: None,
            footer: None,
            empty: None,
        }
    }
}

#[derive(Default)]
struct IcedSizeCacheStore {
    map: HashMap<String, VirtualItemSizeCache>,
    order: VecDeque<String>,
}

impl IcedSizeCacheStore {
    fn touch(&mut self, id: &str) {
        if self.order.back().is_some_and(|existing| existing == id) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == id) {
            let existing = self.order.remove(pos).expect("indexed cache id");
            self.order.push_back(existing);
        } else {
            self.order.push_back(id.to_owned());
        }
        while self.order.len() > ICED_ITEM_SIZE_CACHE_CAP {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            if evicted == id {
                self.order.push_back(evicted);
                break;
            }
            self.map.remove(&evicted);
        }
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut VirtualItemSizeCache> {
        if !self.map.contains_key(id) {
            return None;
        }
        self.touch(id);
        self.map.get_mut(id)
    }

    fn get_or_insert(&mut self, id: &str) -> &mut VirtualItemSizeCache {
        if !self.map.contains_key(id) {
            self.map
                .insert(id.to_owned(), VirtualItemSizeCache::default());
        }
        self.touch(id);
        self.map.get_mut(id).expect("iced item size cache inserted")
    }

    fn remove(&mut self, id: &str) {
        self.map.remove(id);
        self.order.retain(|existing| existing != id);
    }

    fn snapshot(&mut self, id: &str) -> BTreeMap<usize, f32> {
        if self.map.contains_key(id) {
            self.touch(id);
        }
        self.map
            .get(id)
            .map(VirtualItemSizeCache::snapshot)
            .unwrap_or_default()
    }
}

#[derive(Default)]
struct IcedWidgetIdStore {
    map: HashMap<String, Id>,
    order: VecDeque<String>,
}

impl IcedWidgetIdStore {
    fn touch(&mut self, raw_id: &str) {
        if self.order.back().is_some_and(|existing| existing == raw_id) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == raw_id) {
            let existing = self.order.remove(pos).expect("indexed iced widget id");
            self.order.push_back(existing);
        } else {
            self.order.push_back(raw_id.to_owned());
        }
        while self.order.len() > ICED_ITEM_SIZE_CACHE_CAP {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            if evicted == raw_id {
                self.order.push_back(evicted);
                break;
            }
            self.map.remove(&evicted);
        }
    }

    fn get_or_insert(&mut self, raw_id: &str) -> Id {
        if let Some(existing) = self.map.get(raw_id).cloned() {
            self.touch(raw_id);
            return existing;
        }
        let created = Id::from(raw_id.to_owned());
        self.map.insert(raw_id.to_owned(), created.clone());
        self.touch(raw_id);
        created
    }

    fn remove(&mut self, raw_id: &str) {
        self.map.remove(raw_id);
        self.order.retain(|existing| existing != raw_id);
    }
}

#[derive(Default)]
struct IcedKeyedValueStore<V: Copy> {
    map: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V: Copy> IcedKeyedValueStore<V> {
    fn touch(&mut self, id: &str) {
        if self.order.back().is_some_and(|existing| existing == id) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == id) {
            let existing = self.order.remove(pos).expect("indexed iced keyed entry");
            self.order.push_back(existing);
        } else {
            self.order.push_back(id.to_owned());
        }
        while self.order.len() > ICED_ITEM_SIZE_CACHE_CAP {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            if evicted == id {
                self.order.push_back(evicted);
                break;
            }
            self.map.remove(&evicted);
        }
    }

    fn get(&mut self, id: &str) -> Option<V> {
        let val = self.map.get(id).copied()?;
        self.touch(id);
        Some(val)
    }

    fn set(&mut self, id: &str, value: V) {
        if let Some(existing) = self.map.get_mut(id) {
            *existing = value;
        } else {
            self.map.insert(id.to_owned(), value);
        }
        self.touch(id);
    }

    fn remove(&mut self, id: &str) {
        self.map.remove(id);
        self.order.retain(|existing| existing != id);
    }
}

thread_local! {
    static ICED_ITEM_SIZE_CACHES: RefCell<IcedSizeCacheStore> =
        RefCell::new(IcedSizeCacheStore::default());
    static ICED_WIDGET_IDS: RefCell<IcedWidgetIdStore> =
        RefCell::new(IcedWidgetIdStore::default());
    static ICED_SCROLL_INDEX_LAST_STATE: RefCell<IcedKeyedValueStore<Option<usize>>> =
        RefCell::new(IcedKeyedValueStore::default());
    static ICED_END_REACHED_STATE: RefCell<IcedKeyedValueStore<Option<usize>>> =
        RefCell::new(IcedKeyedValueStore::default());
}

fn iced_cached_widget_id(raw_id: &str) -> Id {
    ICED_WIDGET_IDS.with(|slot| match slot.try_borrow_mut() {
        Ok(mut store) => store.get_or_insert(raw_id),
        Err(_) => Id::from(raw_id.to_owned()),
    })
}

/// Records an item measurement into the thread-local Iced [`VirtualItemSizeCache`] keyed by `id`.
///
/// Returns `true` if the item's measured size changed by at least [`ITEM_MEASURE_EPSILON`] (`0.5px`).
pub fn iced_record_item_measurement(id: &str, measurement: VirtualItemMeasurement) -> bool {
    ICED_ITEM_SIZE_CACHES.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return false;
        };
        store
            .get_or_insert(id)
            .record(measurement.index, measurement.size)
    })
}

/// Returns `true` if the thread-local Iced [`VirtualItemSizeCache`] for `id` has at least one entry.
pub fn iced_has_cached_sizes(id: &str) -> bool {
    ICED_ITEM_SIZE_CACHES.with(|slot| {
        slot.try_borrow()
            .ok()
            .and_then(|store| store.map.get(id).map(|cache| !cache.is_empty()))
            .unwrap_or(false)
    })
}

/// Evaluates [`crate::window::should_update_virtual_window_with_extra_sizes`] with cached Iced
/// item sizes for `id` without cloning `cfg` or its `BTreeMap`.
pub fn iced_should_update_cached_window(
    id: &str,
    cfg: &VirtualWindowConfig,
    prev_off: f32,
    prev_vp: f32,
    next_off: f32,
    next_vp: f32,
) -> bool {
    ICED_ITEM_SIZE_CACHES.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return crate::window::should_update_virtual_window(
                cfg, prev_off, prev_vp, next_off, next_vp,
            );
        };
        let Some(cache) = store.get_mut(id) else {
            return crate::window::should_update_virtual_window(
                cfg, prev_off, prev_vp, next_off, next_vp,
            );
        };
        if cache.is_empty() {
            return crate::window::should_update_virtual_window(
                cfg, prev_off, prev_vp, next_off, next_vp,
            );
        }
        crate::window::should_update_virtual_window_with_extra_sizes(
            cfg,
            prev_off,
            prev_vp,
            next_off,
            next_vp,
            Some(cache.as_map()),
        )
    })
}

/// Applies cached Iced item sizes keyed by `id` onto `cfg`, evicting entries `>= item_count`.
pub fn iced_apply_cached_sizes(
    id: &str,
    item_count: usize,
    mut cfg: VirtualWindowConfig,
) -> VirtualWindowConfig {
    ICED_ITEM_SIZE_CACHES.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return cfg;
        };
        let Some(cache) = store.get_mut(id) else {
            return cfg;
        };
        cache.retain_in_bounds(item_count);
        if cache.is_empty() {
            return cfg;
        }
        if cfg.measured_sizes.is_empty() {
            cfg.measured_sizes = cache.snapshot();
            cfg
        } else {
            cache.apply_to_config(cfg)
        }
    })
}

/// Returns a snapshot of cached Iced item sizes recorded for `id`.
pub fn iced_cached_item_sizes(id: &str) -> BTreeMap<usize, f32> {
    ICED_ITEM_SIZE_CACHES.with(|slot| {
        slot.try_borrow_mut()
            .map(|mut store| store.snapshot(id))
            .unwrap_or_default()
    })
}

/// Declaratively resolves a `scroll_to_index` offset for `id` whenever `target_index` changes,
/// clamping out-of-bounds indices to `cfg.count - 1`.
pub fn iced_sync_scroll_to_index(
    id: &str,
    target_index: Option<isize>,
    align: ScrollAlignment,
    cfg: &VirtualWindowConfig,
) -> Option<f32> {
    let normalized = target_index.and_then(|raw| (raw >= 0).then_some(raw as usize));
    let prev = ICED_SCROLL_INDEX_LAST_STATE.with(|slot| {
        slot.try_borrow_mut()
            .ok()
            .and_then(|mut store| store.get(id))
            .flatten()
    });
    if normalized == prev {
        return None;
    }
    ICED_SCROLL_INDEX_LAST_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.set(id, normalized);
        }
    });
    let idx = normalized?;
    ICED_ITEM_SIZE_CACHES.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return compute_scroll_offset_for_index_with_extra_sizes(cfg, idx, align, None);
        };
        let Some(cache) = store.get_mut(id) else {
            return compute_scroll_offset_for_index_with_extra_sizes(cfg, idx, align, None);
        };
        if cache.is_empty() {
            return compute_scroll_offset_for_index_with_extra_sizes(cfg, idx, align, None);
        }
        compute_scroll_offset_for_index_with_extra_sizes(cfg, idx, align, Some(cache.as_map()))
    })
}

/// Edge-triggered end-of-list detector for Iced virtual scroll containers keyed by `id`.
pub fn iced_check_end_reached(id: &str, cfg: &VirtualWindowConfig, threshold_items: usize) -> bool {
    if cfg.count == 0 {
        ICED_END_REACHED_STATE.with(|slot| {
            if let Ok(mut store) = slot.try_borrow_mut() {
                store.set(id, None);
            }
        });
        return false;
    }
    let reached = ICED_ITEM_SIZE_CACHES.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, None);
        };
        let Some(cache) = store.get_mut(id) else {
            return is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, None);
        };
        if cache.is_empty() {
            return is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, None);
        }
        is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, Some(cache.as_map()))
    });

    ICED_END_REACHED_STATE.with(|slot| {
        let Ok(mut store) = slot.try_borrow_mut() else {
            return reached;
        };
        let last_fired = store.get(id).flatten();
        if reached {
            if last_fired == Some(cfg.count) {
                false
            } else {
                store.set(id, Some(cfg.count));
                true
            }
        } else {
            if last_fired == Some(cfg.count) {
                store.set(id, None);
            }
            false
        }
    })
}

/// Clears the thread-local Iced [`VirtualItemSizeCache`], cached widget [`Id`], and scroll
/// tracking state for `id`.
pub fn clear_iced_item_size_cache(id: &str) {
    ICED_ITEM_SIZE_CACHES.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(id);
        }
    });
    ICED_WIDGET_IDS.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(id);
        }
    });
    ICED_SCROLL_INDEX_LAST_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(id);
        }
    });
    ICED_END_REACHED_STATE.with(|slot| {
        if let Ok(mut store) = slot.try_borrow_mut() {
            store.remove(id);
        }
    });
}

/// Wraps `content` with minimum width and height constraints clamped to the parent's max limits.
pub fn min_size<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    min_width: f32,
    min_height: f32,
) -> Element<'a, M> {
    Element::new(MinSize {
        min_width: sanitize_non_negative(min_width),
        min_height: sanitize_non_negative(min_height),
        content: content.into(),
    })
}

struct MinSize<'a, M> {
    min_width: f32,
    min_height: f32,
    content: Element<'a, M>,
}

impl<M> Widget<M, Theme, iced::Renderer> for MinSize<'_, M> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let cur_min = limits.min();
        let max = limits.max();
        let min = Size::new(
            cur_min.width.max(self.min_width).min(max.width),
            cur_min.height.max(self.min_height).min(max.height),
        );
        let eff_limits = layout::Limits::new(min, max);
        let child_node =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &eff_limits);
        let child_size = child_node.size();
        let resolved = Size::new(
            child_size.width.max(min.width),
            child_size.height.max(min.height),
        );
        layout::Node::with_children(resolved, vec![child_node])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            child_layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            child_layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            child_layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        let child_layout = layout.children().next().unwrap_or(layout);
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            child_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

type ItemMeasureCallback<'a, M> = Rc<dyn Fn(VirtualItemMeasurement) -> M + 'a>;

#[derive(Debug, Default, Clone, Copy)]
struct MeasureItemState {
    last_index: Option<usize>,
    last_size: Option<f32>,
}

/// Zero-overhead Iced 0.14 widget wrapper that observes a rendered virtual item's laid-out
/// main-axis dimension on `RedrawRequested` and publishes [`VirtualItemMeasurement`] only when
/// the measured extent differs from the last known size by at least [`ITEM_MEASURE_EPSILON`] (`0.5px`).
struct MeasureItem<'a, M> {
    index: usize,
    horizontal: bool,
    known_size: Option<f32>,
    content: Element<'a, M>,
    on_measure: ItemMeasureCallback<'a, M>,
}

impl<'a, M: 'a> MeasureItem<'a, M> {
    fn wrap(
        index: usize,
        horizontal: bool,
        known_size: Option<f32>,
        content: Element<'a, M>,
        on_measure: ItemMeasureCallback<'a, M>,
    ) -> Element<'a, M> {
        Element::new(Self {
            index,
            horizontal,
            known_size,
            content,
            on_measure,
        })
    }
}

impl<M> Widget<M, Theme, iced::Renderer> for MeasureItem<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<MeasureItemState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(MeasureItemState {
            last_index: Some(self.index),
            last_size: self.known_size,
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let state = tree.state.downcast_mut::<MeasureItemState>();
            if state.last_index != Some(self.index) {
                state.last_index = Some(self.index);
                state.last_size = self.known_size;
            }
            let bounds = layout.bounds();
            let measured = if self.horizontal {
                bounds.width
            } else {
                bounds.height
            };
            if measured.is_finite() && measured > 0.0 {
                let baseline = state.last_size.or(self.known_size);
                let changed = match baseline {
                    None => true,
                    Some(prev) => (prev - measured).abs() >= ITEM_MEASURE_EPSILON,
                };
                if changed {
                    state.last_size = Some(measured);
                    shell.publish((self.on_measure)(VirtualItemMeasurement {
                        index: self.index,
                        size: measured,
                    }));
                    shell.request_redraw();
                }
            }
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

fn lookup_measured_size(
    index: usize,
    cfg_sizes: &BTreeMap<usize, f32>,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
) -> Option<f32> {
    extra_sizes
        .and_then(|extra| extra.get(&index).copied())
        .or_else(|| cfg_sizes.get(&index).copied())
}

fn wrap_maybe_measured<'a, M: 'a>(
    index: usize,
    horizontal: bool,
    cfg_sizes: &BTreeMap<usize, f32>,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
    on_measure: Option<&ItemMeasureCallback<'a, M>>,
    element: Element<'a, M>,
) -> Element<'a, M> {
    match on_measure {
        Some(cb) => MeasureItem::wrap(
            index,
            horizontal,
            lookup_measured_size(index, cfg_sizes, extra_sizes),
            element,
            Rc::clone(cb),
        ),
        None => element,
    }
}

fn with_iced_cached_window<R>(
    id: Option<&str>,
    auto_measured: bool,
    cfg: &VirtualWindowConfig,
    f: impl FnOnce(AdapterWindowSlice, Option<&BTreeMap<usize, f32>>) -> R,
) -> R {
    if auto_measured
        && let Some(raw_id) = id
        && !raw_id.is_empty()
    {
        return ICED_ITEM_SIZE_CACHES.with(|slot| {
            let Ok(mut store) = slot.try_borrow_mut() else {
                let slice = compute_adapter_window(cfg, None);
                return f(slice, None);
            };
            let Some(cache) = store.get_mut(raw_id) else {
                drop(store);
                let slice = compute_adapter_window(cfg, None);
                return f(slice, None);
            };
            cache.retain_in_bounds(cfg.count);
            if cache.is_empty() {
                drop(store);
                let slice = compute_adapter_window(cfg, None);
                return f(slice, None);
            }
            let slice = compute_adapter_window(cfg, Some(cache.as_map()));
            let extra = store.map.get(raw_id).map(VirtualItemSizeCache::as_map);
            f(slice, extra)
        });
    }
    let slice = compute_adapter_window(cfg, None);
    f(slice, None)
}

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

#[derive(Debug, Default, Clone, Copy)]
struct IcedScrollSyncState {
    pending_initial: Option<f32>,
    last_cfg: Option<f32>,
    last_reported: f32,
}

struct SetAbsoluteScrollOp {
    target: f32,
    horizontal: bool,
}

impl iced::advanced::widget::Operation for SetAbsoluteScrollOp {
    fn traverse(&mut self, _operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {}

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        let offset = if self.horizontal {
            iced::advanced::widget::operation::scrollable::AbsoluteOffset {
                x: Some(self.target),
                y: None,
            }
        } else {
            iced::advanced::widget::operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(self.target),
            }
        };
        state.scroll_to(offset);
    }
}

struct SyncedScrollable<'a, M> {
    cfg_offset: f32,
    horizontal: bool,
    reported: Rc<Cell<Option<f32>>>,
    inner: Element<'a, M>,
}

impl<M> Widget<M, Theme, iced::Renderer> for SyncedScrollable<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<IcedScrollSyncState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(IcedScrollSyncState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.inner)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.inner]);
    }

    fn size(&self) -> Size<Length> {
        self.inner.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.inner.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .inner
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let sync = tree.state.downcast_mut::<IcedScrollSyncState>();
        let target = sanitize_non_negative(self.cfg_offset);
        let main_bounds = if self.horizontal {
            node.size().width
        } else {
            node.size().height
        };
        let content_main = node
            .children()
            .first()
            .map(|c| {
                if self.horizontal {
                    c.size().width
                } else {
                    c.size().height
                }
            })
            .unwrap_or(0.0);
        let can_scroll = main_bounds > 0.0 && content_main > main_bounds;

        if sync.last_cfg.is_none() {
            sync.last_cfg = Some(target);
            sync.last_reported = target;
            if target > 0.0 {
                let mut op = SetAbsoluteScrollOp {
                    target,
                    horizontal: self.horizontal,
                };
                self.inner.as_widget_mut().operate(
                    &mut tree.children[0],
                    Layout::new(&node),
                    renderer,
                    &mut op,
                );
                if !can_scroll {
                    sync.pending_initial = Some(target);
                }
            }
        } else if let Some(pending) = sync.pending_initial {
            if can_scroll {
                sync.pending_initial = None;
                sync.last_cfg = Some(pending);
                sync.last_reported = pending;
                let mut op = SetAbsoluteScrollOp {
                    target: pending,
                    horizontal: self.horizontal,
                };
                self.inner.as_widget_mut().operate(
                    &mut tree.children[0],
                    Layout::new(&node),
                    renderer,
                    &mut op,
                );
            }
        } else if let Some(prev_cfg) = sync.last_cfg {
            if (target - prev_cfg).abs() >= 0.5 && (target - sync.last_reported).abs() >= 1.0 {
                sync.last_cfg = Some(target);
                sync.last_reported = target;
                let mut op = SetAbsoluteScrollOp {
                    target,
                    horizontal: self.horizontal,
                };
                self.inner.as_widget_mut().operate(
                    &mut tree.children[0],
                    Layout::new(&node),
                    renderer,
                    &mut op,
                );
            } else {
                sync.last_cfg = Some(target);
            }
        }
        node
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.inner.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.inner
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.reported.set(None);
        self.inner.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if let Some(rep) = self.reported.take() {
            let sync = tree.state.downcast_mut::<IcedScrollSyncState>();
            if sync.pending_initial.is_none() {
                sync.last_reported = rep;
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.inner.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.inner.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

fn wrap_scrollable<'a, M: 'a>(
    id: Option<&str>,
    horizontal: bool,
    cfg_offset: f32,
    content: Element<'a, M>,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
) -> Element<'a, M> {
    let direction = if horizontal {
        Direction::Horizontal(Scrollbar::default())
    } else {
        Direction::Vertical(Scrollbar::default())
    };
    let initial_target = sanitize_non_negative(cfg_offset);
    let reported = Rc::new(Cell::new(None));
    let reported_cb = Rc::clone(&reported);
    let mut scroll = scrollable::Scrollable::with_direction(content, direction)
        .width(Length::Fill)
        .height(Length::Fill)
        .on_scroll(move |vp| {
            let raw_offset = if horizontal {
                vp.absolute_offset().x
            } else {
                vp.absolute_offset().y
            };
            let viewport = if horizontal {
                vp.bounds().width
            } else {
                vp.bounds().height
            };
            let offset = if viewport <= 0.0 && raw_offset == 0.0 && initial_target > 0.0 {
                initial_target
            } else {
                reported_cb.set(Some(raw_offset));
                raw_offset
            };
            on_scroll(VirtualScrollMetrics { offset, viewport })
        });
    if let Some(raw_id) = id
        && !raw_id.is_empty()
    {
        scroll = scroll.id(iced_cached_widget_id(raw_id));
    }
    Element::new(SyncedScrollable {
        cfg_offset: initial_target,
        horizontal,
        reported,
        inner: scroll.into(),
    })
}

#[allow(clippy::too_many_arguments)]
fn build_lane_column<'a, T, M: 'a, F>(
    lane_slice: &AdapterLaneSlice,
    items: &'a [T],
    gap: f32,
    width: Length,
    measured_sizes: &BTreeMap<usize, f32>,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
    on_measure: Option<&ItemMeasureCallback<'a, M>>,
    render_item: &mut F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    let mut track = Column::new().width(width);
    if lane_slice.leading_spacer > 0.0 {
        track = track.push(build_vertical_spacer(lane_slice.leading_spacer));
    }
    if !lane_slice.indices.is_empty() {
        let mut rendered = Vec::with_capacity(lane_slice.indices.len());
        lane_slice.indices.for_each(|index| {
            if let Some(item) = items.get(index) {
                rendered.push(wrap_maybe_measured(
                    index,
                    false,
                    measured_sizes,
                    extra_sizes,
                    on_measure,
                    render_item(item, index),
                ));
            }
        });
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

#[allow(clippy::too_many_arguments)]
fn wrap_with_sticky<'a, T, M: 'a, F>(
    sticky_indices: &[usize],
    items: &'a [T],
    horizontal: bool,
    gap: f32,
    measured_sizes: &BTreeMap<usize, f32>,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
    on_measure: Option<&ItemMeasureCallback<'a, M>>,
    scroll: Element<'a, M>,
    render_item: &mut F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    if sticky_indices.is_empty() {
        return scroll;
    }

    let mut sticky_elements = Vec::with_capacity(sticky_indices.len());
    for &index in sticky_indices {
        if let Some(item) = items.get(index) {
            sticky_elements.push(wrap_maybe_measured(
                index,
                horizontal,
                measured_sizes,
                extra_sizes,
                on_measure,
                render_item(item, index),
            ));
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

fn virtual_list_inner_with_extras<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    mut cfg: VirtualWindowConfig,
    extras: IcedVirtualListExtras<'a, M>,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    on_measure: Option<ItemMeasureCallback<'a, M>>,
    mut render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    cfg.count = items.len();
    cfg.lanes = 1;
    let horizontal = cfg.horizontal;
    let gap = sanitize_non_negative(cfg.gap);
    let has_measure = on_measure.is_some();

    if items.is_empty() && extras.empty.is_some() {
        let content: Element<'a, M> = if horizontal {
            let mut row = Row::new().height(Length::Fill);
            if let Some(hdr) = extras.header {
                row = row.push(hdr);
            }
            if let Some(empty_el) = extras.empty {
                row = row.push(empty_el);
            }
            if let Some(ftr) = extras.footer {
                row = row.push(ftr);
            }
            row.into()
        } else {
            let mut col = Column::new().width(Length::Fill);
            if let Some(hdr) = extras.header {
                col = col.push(hdr);
            }
            if let Some(empty_el) = extras.empty {
                col = col.push(empty_el);
            }
            if let Some(ftr) = extras.footer {
                col = col.push(ftr);
            }
            col.into()
        };
        return wrap_scrollable(id, horizontal, cfg.scroll_offset, content, on_scroll);
    }

    with_iced_cached_window(id, has_measure, &cfg, |slice, extra_sizes| {
        let flow_lane = slice.lanes.first();
        let content: Element<'a, M> = if horizontal {
            let mut track = Row::new().height(Length::Fill);
            if let Some(hdr) = extras.header {
                track = track.push(hdr);
            }
            if slice.leading_spacer > 0.0 {
                track = track.push(build_horizontal_spacer(slice.leading_spacer));
            }
            if !flow_lane.indices.is_empty() {
                let mut rendered = Vec::with_capacity(flow_lane.indices.len());
                flow_lane.indices.for_each(|index| {
                    if let Some(item) = items.get(index) {
                        rendered.push(wrap_maybe_measured(
                            index,
                            true,
                            &cfg.measured_sizes,
                            extra_sizes,
                            on_measure.as_ref(),
                            render_item(item, index),
                        ));
                    }
                });
                track = track.push(Row::with_children(rendered).spacing(gap));
            }
            if slice.trailing_spacer > 0.0 {
                track = track.push(build_horizontal_spacer(slice.trailing_spacer));
            }
            if let Some(ftr) = extras.footer {
                track = track.push(ftr);
            }
            track.into()
        } else {
            let lane_el = build_lane_column(
                flow_lane,
                items,
                gap,
                Length::Fill,
                &cfg.measured_sizes,
                extra_sizes,
                on_measure.as_ref(),
                &mut render_item,
            );
            if extras.header.is_some() || extras.footer.is_some() {
                let mut outer = Column::new().width(Length::Fill);
                if let Some(hdr) = extras.header {
                    outer = outer.push(hdr);
                }
                outer = outer.push(lane_el);
                if let Some(ftr) = extras.footer {
                    outer = outer.push(ftr);
                }
                outer.into()
            } else {
                lane_el
            }
        };

        let scroll = wrap_scrollable(id, horizontal, cfg.scroll_offset, content, on_scroll);
        wrap_with_sticky(
            &slice.sticky_indices,
            items,
            horizontal,
            gap,
            &cfg.measured_sizes,
            extra_sizes,
            on_measure.as_ref(),
            scroll,
            &mut render_item,
        )
    })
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

/// Renders a windowed virtual list in Iced 0.14 with optional header, footer, and empty-state
/// elements.
pub fn virtual_list_with_extras<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    extras: IcedVirtualListExtras<'a, M>,
    on_scroll: impl Fn(f32) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_list_inner_with_extras(
        id,
        items,
        cfg,
        extras,
        move |metrics| on_scroll(metrics.offset),
        None,
        render_item,
    )
}

/// Renders a windowed virtual list in Iced 0.14 while reporting both live scroll offset and
/// measured viewport extent via [`VirtualScrollMetrics`].
pub fn virtual_list_measured<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_list_inner_with_extras(
        id,
        items,
        cfg,
        IcedVirtualListExtras::default(),
        on_scroll,
        None,
        render_item,
    )
}

/// Renders a windowed virtual list in Iced 0.14 with live [`VirtualScrollMetrics`] and optional
/// header, footer, and empty-state elements.
pub fn virtual_list_measured_with_extras<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    extras: IcedVirtualListExtras<'a, M>,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_list_inner_with_extras(id, items, cfg, extras, on_scroll, None, render_item)
}

/// Renders a windowed virtual list in Iced 0.14 with live viewport/scroll metrics AND automatic
/// per-item layout size reporting via [`VirtualItemMeasurement`].
pub fn virtual_list_auto_measured<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    on_item_measure: impl Fn(VirtualItemMeasurement) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_list_inner_with_extras(
        id,
        items,
        cfg,
        IcedVirtualListExtras::default(),
        on_scroll,
        Some(Rc::new(on_item_measure)),
        render_item,
    )
}

/// Renders an auto-measured virtual list in Iced 0.14 with optional header, footer, and empty-state
/// elements.
pub fn virtual_list_auto_measured_with_extras<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    extras: IcedVirtualListExtras<'a, M>,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    on_item_measure: impl Fn(VirtualItemMeasurement) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_list_inner_with_extras(
        id,
        items,
        cfg,
        extras,
        on_scroll,
        Some(Rc::new(on_item_measure)),
        render_item,
    )
}

fn virtual_grid_inner<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    mut cfg: VirtualWindowConfig,
    empty: Option<Element<'a, M>>,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    on_measure: Option<ItemMeasureCallback<'a, M>>,
    mut render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    cfg.count = items.len();
    cfg.lanes = cfg.lanes.max(1);
    cfg.horizontal = false;
    let gap = sanitize_non_negative(cfg.gap);
    let has_measure = on_measure.is_some();

    if items.is_empty()
        && let Some(empty_el) = empty
    {
        return wrap_scrollable(id, false, cfg.scroll_offset, empty_el, on_scroll);
    }

    with_iced_cached_window(id, has_measure, &cfg, |slice, extra_sizes| {
        let lanes = slice.lanes.as_slice();
        let mut lane_columns = Vec::with_capacity(lanes.len());
        for lane_slice in lanes {
            lane_columns.push(build_lane_column(
                lane_slice,
                items,
                gap,
                Length::FillPortion(1),
                &cfg.measured_sizes,
                extra_sizes,
                on_measure.as_ref(),
                &mut render_item,
            ));
        }

        let content: Element<'a, M> = Row::with_children(lane_columns)
            .spacing(gap)
            .width(Length::Fill)
            .into();

        let scroll = wrap_scrollable(id, false, cfg.scroll_offset, content, on_scroll);
        wrap_with_sticky(
            &slice.sticky_indices,
            items,
            false,
            gap,
            &cfg.measured_sizes,
            extra_sizes,
            on_measure.as_ref(),
            scroll,
            &mut render_item,
        )
    })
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

/// Renders a windowed multi-lane virtual grid in Iced 0.14 with an optional empty-state element.
pub fn virtual_grid_with_empty<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    empty: Option<Element<'a, M>>,
    on_scroll: impl Fn(f32) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_grid_inner(
        id,
        items,
        cfg,
        empty,
        move |metrics| on_scroll(metrics.offset),
        None,
        render_item,
    )
}

/// Renders a windowed multi-lane virtual grid in Iced 0.14 while reporting both live scroll offset
/// and measured viewport height via [`VirtualScrollMetrics`].
pub fn virtual_grid_measured<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_grid_inner(id, items, cfg, None, on_scroll, None, render_item)
}

/// Renders a windowed multi-lane virtual grid in Iced 0.14 with live [`VirtualScrollMetrics`] and
/// an optional empty-state element.
pub fn virtual_grid_measured_with_empty<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    empty: Option<Element<'a, M>>,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_grid_inner(id, items, cfg, empty, on_scroll, None, render_item)
}

/// Renders a windowed multi-lane virtual grid in Iced 0.14 with automatic per-item layout size
/// reporting via [`VirtualItemMeasurement`].
pub fn virtual_grid_auto_measured<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    on_item_measure: impl Fn(VirtualItemMeasurement) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_grid_inner(
        id,
        items,
        cfg,
        None,
        on_scroll,
        Some(Rc::new(on_item_measure)),
        render_item,
    )
}

/// Renders an auto-measured multi-lane virtual grid in Iced 0.14 with an optional empty-state
/// element.
pub fn virtual_grid_auto_measured_with_empty<'a, T, M: 'a, F>(
    id: Option<&str>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    empty: Option<Element<'a, M>>,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    on_item_measure: impl Fn(VirtualItemMeasurement) -> M + 'a,
    render_item: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_grid_inner(
        id,
        items,
        cfg,
        empty,
        on_scroll,
        Some(Rc::new(on_item_measure)),
        render_item,
    )
}

fn wrap_table_header<'a, M: 'a>(
    header: Option<Element<'a, M>>,
    body: Element<'a, M>,
) -> Element<'a, M> {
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

/// Renders a virtualized table in Iced 0.14 with an optional sticky header and empty-state element.
pub fn virtual_table_with_empty<'a, T, M: 'a, F>(
    id: Option<&str>,
    header: Option<Element<'a, M>>,
    empty: Option<Element<'a, M>>,
    items: &'a [T],
    cfg: VirtualWindowConfig,
    on_scroll: impl Fn(f32) -> M + 'a,
    render_row: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    virtual_table_measured_with_empty(
        id,
        header,
        empty,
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
    wrap_table_header(header, body)
}

/// Renders a virtualized table in Iced 0.14 with live [`VirtualScrollMetrics`] and an optional
/// empty-state element.
pub fn virtual_table_measured_with_empty<'a, T, M: 'a, F>(
    id: Option<&str>,
    header: Option<Element<'a, M>>,
    empty: Option<Element<'a, M>>,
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
    let body = virtual_list_measured_with_extras(
        id,
        items,
        cfg,
        IcedVirtualListExtras {
            header: None,
            footer: None,
            empty,
        },
        on_scroll,
        render_row,
    );
    wrap_table_header(header, body)
}

/// Renders a virtualized table in Iced 0.14 with an optional sticky header, live scroll/viewport
/// metrics, AND automatic per-row layout height measurement via [`VirtualItemMeasurement`].
pub fn virtual_table_auto_measured<'a, T, M: 'a, F>(
    id: Option<&str>,
    header: Option<Element<'a, M>>,
    items: &'a [T],
    mut cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    on_item_measure: impl Fn(VirtualItemMeasurement) -> M + 'a,
    render_row: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    cfg.horizontal = false;
    cfg.lanes = 1;
    let body = virtual_list_auto_measured(id, items, cfg, on_scroll, on_item_measure, render_row);
    wrap_table_header(header, body)
}

/// Renders an auto-measured virtualized table in Iced 0.14 with an optional empty-state element.
#[allow(clippy::too_many_arguments)]
pub fn virtual_table_auto_measured_with_empty<'a, T, M: 'a, F>(
    id: Option<&str>,
    header: Option<Element<'a, M>>,
    empty: Option<Element<'a, M>>,
    items: &'a [T],
    mut cfg: VirtualWindowConfig,
    on_scroll: impl Fn(VirtualScrollMetrics) -> M + 'a,
    on_item_measure: impl Fn(VirtualItemMeasurement) -> M + 'a,
    render_row: F,
) -> Element<'a, M>
where
    F: FnMut(&'a T, usize) -> Element<'a, M>,
{
    cfg.horizontal = false;
    cfg.lanes = 1;
    let body = virtual_list_auto_measured_with_extras(
        id,
        items,
        cfg,
        IcedVirtualListExtras {
            header: None,
            footer: None,
            empty,
        },
        on_scroll,
        on_item_measure,
        render_row,
    );
    wrap_table_header(header, body)
}
