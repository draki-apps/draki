//! Pure-Rust stateless windowed layout helper backed by [`crate::Virtualizer`].
//!
//! Always compiled with zero GUI dependencies so Iced, GPUI, Web, and custom renderers share
//! identical window slicing, spacer geometry, multi-lane partitioning, and sticky-item rules.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::options::{SizeEstimator, VirtualItem, VirtualizerOptions};
use crate::virtualizer::Virtualizer;

/// Fallback viewport dimension used when [`VirtualWindowConfig::viewport_size`] is `<= 0` or non-finite.
pub const DEFAULT_VIEWPORT_SIZE: f32 = 600.0;

/// Fallback item dimension used when [`VirtualWindowConfig::estimate_size`] is `<= 0` or non-finite.
pub const DEFAULT_ESTIMATE_SIZE: f32 = 40.0;

/// Minimum delta (in logical pixels) required before recording an updated per-item measurement.
///
/// Deduplicating sub-`0.5px` layout jitter prevents `ResizeObserver` and paint-pass feedback loops.
pub const ITEM_MEASURE_EPSILON: f32 = 0.5;

/// Measured main-axis extent reported for a rendered virtual item at `index`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VirtualItemMeasurement {
    pub index: usize,
    pub size: f32,
}

/// Records a measured item extent into `map`, returning `true` only when `size` is finite,
/// strictly positive, and differs from any previously recorded size by at least
/// [`ITEM_MEASURE_EPSILON`] (`0.5px`).
pub fn apply_item_measurement(map: &mut BTreeMap<usize, f32>, index: usize, size: f32) -> bool {
    if !size.is_finite() || size <= 0.0 {
        return false;
    }
    if let Some(&prev) = map.get(&index)
        && (prev - size).abs() < ITEM_MEASURE_EPSILON
    {
        return false;
    }
    map.insert(index, size);
    true
}

/// Reusable per-item size measurement cache with [`ITEM_MEASURE_EPSILON`] (`0.5px`) deduplication.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VirtualItemSizeCache {
    sizes: BTreeMap<usize, f32>,
}

impl VirtualItemSizeCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a cache seeded from `sizes`, filtering out non-finite or non-positive entries.
    pub fn from_map(sizes: BTreeMap<usize, f32>) -> Self {
        let filtered = sizes
            .into_iter()
            .filter(|&(_, size)| size.is_finite() && size > 0.0)
            .collect();
        Self { sizes: filtered }
    }

    /// Records a measured extent for `index`, returning `true` only when the cache actually changed
    /// (`size` is finite and `> 0.0`, and differs from any cached value by at least `0.5px`).
    pub fn record(&mut self, index: usize, size: f32) -> bool {
        apply_item_measurement(&mut self.sizes, index, size)
    }

    /// Returns the cached size for `index`, if measured.
    pub fn get(&self, index: usize) -> Option<f32> {
        self.sizes.get(&index).copied()
    }

    /// Returns an owned snapshot of all cached per-index sizes.
    pub fn snapshot(&self) -> BTreeMap<usize, f32> {
        self.sizes.clone()
    }

    /// Borrows the underlying sorted map of measured sizes.
    pub fn as_map(&self) -> &BTreeMap<usize, f32> {
        &self.sizes
    }

    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }

    pub fn clear(&mut self) {
        self.sizes.clear();
    }

    pub fn remove(&mut self, index: usize) -> Option<f32> {
        self.sizes.remove(&index)
    }

    /// Drops cached entries for indices `>= count` when the backing item collection shrinks.
    pub fn retain_in_bounds(&mut self, count: usize) {
        self.sizes.retain(|&idx, _| idx < count);
    }

    /// Merges all cached measurements into `cfg.measured_sizes` (updating any matching keys).
    pub fn apply_to_config(&self, mut cfg: VirtualWindowConfig) -> VirtualWindowConfig {
        for (&idx, &size) in &self.sizes {
            cfg.measured_sizes.insert(idx, size);
        }
        cfg
    }
}

/// Scroll offset and live viewport extent reported along the active scroll axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VirtualScrollMetrics {
    pub offset: f32,
    pub viewport: f32,
}

/// Lightweight input configuration for [`compute_virtual_window`] and engine adapters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualWindowConfig {
    pub count: usize,
    pub estimate_size: f32,
    pub viewport_size: f32,
    pub scroll_offset: f32,
    pub overscan: usize,
    pub gap: f32,
    pub padding_start: f32,
    pub padding_end: f32,
    pub lanes: usize,
    pub horizontal: bool,
    pub sticky_indices: Vec<usize>,
    /// Optional per-index measured item sizes along the active axis.
    ///
    /// When empty (the default), single-lane windowing keeps [`Virtualizer`]'s O(1) fixed-size
    /// fast path with zero allocation overhead.
    #[serde(default)]
    pub measured_sizes: BTreeMap<usize, f32>,
}

impl Default for VirtualWindowConfig {
    fn default() -> Self {
        Self {
            count: 0,
            estimate_size: DEFAULT_ESTIMATE_SIZE,
            viewport_size: DEFAULT_VIEWPORT_SIZE,
            scroll_offset: 0.0,
            overscan: 2,
            gap: 0.0,
            padding_start: 0.0,
            padding_end: 0.0,
            lanes: 1,
            horizontal: false,
            sticky_indices: Vec::new(),
            measured_sizes: BTreeMap::new(),
        }
    }
}

impl VirtualWindowConfig {
    pub fn new(count: usize, estimate_size: f32) -> Self {
        Self {
            count,
            estimate_size,
            ..Self::default()
        }
    }

    pub fn with_viewport_size(mut self, viewport_size: f32) -> Self {
        self.viewport_size = viewport_size;
        self
    }

    pub fn with_scroll_offset(mut self, scroll_offset: f32) -> Self {
        self.scroll_offset = scroll_offset;
        self
    }

    pub fn with_overscan(mut self, overscan: usize) -> Self {
        self.overscan = overscan;
        self
    }

    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub fn with_padding(mut self, padding_start: f32, padding_end: f32) -> Self {
        self.padding_start = padding_start;
        self.padding_end = padding_end;
        self
    }

    pub fn with_padding_start(mut self, padding_start: f32) -> Self {
        self.padding_start = padding_start;
        self
    }

    pub fn with_padding_end(mut self, padding_end: f32) -> Self {
        self.padding_end = padding_end;
        self
    }

    pub fn with_lanes(mut self, lanes: usize) -> Self {
        self.lanes = lanes;
        self
    }

    pub fn with_horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
        self
    }

    pub fn with_sticky_indices(mut self, sticky_indices: Vec<usize>) -> Self {
        self.sticky_indices = sticky_indices;
        self
    }

    pub fn with_measured_sizes(mut self, measured_sizes: BTreeMap<usize, f32>) -> Self {
        self.measured_sizes = measured_sizes;
        self
    }

    pub fn with_measured_size(mut self, index: usize, size: f32) -> Self {
        self.measured_sizes.insert(index, size);
        self
    }
}

/// Per-lane visible item slice and spacer geometry for single-lane lists and multi-lane grids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualLaneSlice {
    pub lane: usize,
    pub items: Vec<VirtualItem>,
    pub leading_spacer: f32,
    pub trailing_spacer: f32,
}

/// Windowed layout slice computed by [`compute_virtual_window`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualWindowSlice {
    /// Visible + overscan + pinned sticky items (exact sorted union of `sticky_items` and `lanes`).
    pub items: Vec<VirtualItem>,
    /// Total scrollable extent along the active axis, including start and end padding.
    pub total_size: f32,
    /// Spacer extent before the first rendered in-window (non-pinned) item.
    pub leading_spacer: f32,
    /// Spacer extent after the last rendered in-window item.
    pub trailing_spacer: f32,
    /// Pinned sticky items scrolled past the leading edge of the in-window range.
    pub sticky_items: Vec<VirtualItem>,
    /// Per-lane flow items and leading/trailing spacers (always length `cfg.lanes.max(1)`).
    pub lanes: Vec<VirtualLaneSlice>,
}

impl VirtualWindowSlice {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

pub(crate) fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn sanitize_positive_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn sanitize_scroll_offset(offset: f32) -> f32 {
    if offset.is_nan() || offset <= 0.0 {
        0.0
    } else if offset.is_infinite() {
        f32::MAX
    } else {
        offset
    }
}

fn build_window_virtualizer(
    cfg: &VirtualWindowConfig,
    viewport_size: f32,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
) -> Virtualizer {
    let lanes = cfg.lanes.max(1);
    let padding_start = sanitize_non_negative(cfg.padding_start);
    let padding_end = sanitize_non_negative(cfg.padding_end);
    let gap = sanitize_non_negative(cfg.gap);
    let estimate_size = sanitize_positive_or(cfg.estimate_size, DEFAULT_ESTIMATE_SIZE);
    let viewport_size = sanitize_positive_or(viewport_size, DEFAULT_VIEWPORT_SIZE);

    let options = VirtualizerOptions::new(cfg.count, SizeEstimator::fixed(estimate_size))
        .with_viewport_size(viewport_size)
        .with_overscan(cfg.overscan)
        .with_gap(gap)
        .with_padding(padding_start, padding_end)
        .with_lanes(lanes)
        .with_horizontal(cfg.horizontal);

    // Every input field is sanitized above, so validation cannot fail.
    let mut virtualizer =
        Virtualizer::new(options).expect("sanitized VirtualWindowConfig produces valid options");
    if !cfg.measured_sizes.is_empty() {
        virtualizer.seed_measured_sizes(cfg.measured_sizes.iter().map(|(&idx, &size)| (idx, size)));
    }
    if let Some(extra) = extra_sizes
        && !extra.is_empty()
    {
        virtualizer.seed_measured_sizes(extra.iter().map(|(&idx, &size)| (idx, size)));
    }
    virtualizer
}

fn collect_pinned_sticky(
    virtualizer: &mut Virtualizer,
    first_flow_index: usize,
    count: usize,
    sticky_indices: &[usize],
) -> Vec<VirtualItem> {
    if sticky_indices.is_empty() || first_flow_index == 0 {
        return Vec::new();
    }
    let mut pinned_indices: Vec<usize> = sticky_indices
        .iter()
        .copied()
        .filter(|&idx| idx < count && idx < first_flow_index)
        .collect();
    if pinned_indices.is_empty() {
        return Vec::new();
    }
    pinned_indices.sort_unstable();
    pinned_indices.dedup();
    pinned_indices
        .into_iter()
        .filter_map(|idx| virtualizer.measurement_at(idx).ok())
        .collect()
}

/// Computes the visible item slice, total scrollable extent, per-lane buckets, and leading/trailing
/// spacers directly via [`Virtualizer`].
pub fn compute_virtual_window(cfg: &VirtualWindowConfig) -> VirtualWindowSlice {
    compute_virtual_window_with_extra_sizes(cfg, None)
}

pub(crate) fn compute_virtual_window_with_extra_sizes(
    cfg: &VirtualWindowConfig,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
) -> VirtualWindowSlice {
    let lanes = cfg.lanes.max(1);
    let padding_start = sanitize_non_negative(cfg.padding_start);
    let padding_end = sanitize_non_negative(cfg.padding_end);

    if cfg.count == 0 {
        let total_size = (padding_start + padding_end).max(0.0);
        let empty_lanes = (0..lanes)
            .map(|lane| VirtualLaneSlice {
                lane,
                items: Vec::new(),
                leading_spacer: padding_start,
                trailing_spacer: padding_end,
            })
            .collect();
        return VirtualWindowSlice {
            items: Vec::new(),
            total_size,
            leading_spacer: padding_start,
            trailing_spacer: padding_end,
            sticky_items: Vec::new(),
            lanes: empty_lanes,
        };
    }

    let requested_offset = sanitize_scroll_offset(cfg.scroll_offset);
    let mut virtualizer = build_window_virtualizer(cfg, cfg.viewport_size, extra_sizes);
    let _ = virtualizer.set_scroll_offset(requested_offset);

    let total_size = virtualizer.get_total_size();
    let flow_items = virtualizer.get_virtual_items();
    let first_flow_index = flow_items.first().map_or(usize::MAX, |item| item.index);
    let pinned = collect_pinned_sticky(
        &mut virtualizer,
        first_flow_index,
        cfg.count,
        &cfg.sticky_indices,
    );

    let (items, sticky_items) = if pinned.is_empty() {
        (flow_items.clone(), Vec::new())
    } else {
        // Keep `items` strictly equal to the sorted union of `sticky_items` and `flow_items`
        // so future sticky headers below the viewport are not prematurely mounted.
        let mut combined = Vec::with_capacity(pinned.len() + flow_items.len());
        combined.extend(pinned.iter().cloned());
        combined.extend(flow_items.iter().cloned());
        (combined, pinned)
    };

    let (leading_spacer, trailing_spacer) = compute_window_spacers(&flow_items, total_size);
    let lane_slices = build_lane_slices(lanes, flow_items, total_size);

    VirtualWindowSlice {
        items,
        total_size,
        leading_spacer,
        trailing_spacer,
        sticky_items,
        lanes: lane_slices,
    }
}

/// Returns `(first_index, last_index)` of the computed flow window slice, or `None` when empty.
pub fn visible_index_bounds(cfg: &VirtualWindowConfig) -> Option<(usize, usize)> {
    if cfg.count == 0 {
        return None;
    }
    let mut virtualizer = build_window_virtualizer(cfg, cfg.viewport_size, None);
    let _ = virtualizer.set_scroll_offset(sanitize_scroll_offset(cfg.scroll_offset));
    if cfg.lanes <= 1 {
        let r = virtualizer.range()?;
        let max_index = r.count - 1;
        let start = r.start_index.min(max_index).saturating_sub(r.overscan);
        let end = r.end_index.saturating_add(r.overscan).min(max_index);
        (start <= end).then_some((start, end))
    } else {
        let indices = virtualizer.visible_flow_indices();
        Some((*indices.first()?, *indices.last()?))
    }
}

/// Returns `true` when transitioning from `(prev_offset, prev_viewport)` to
/// `(next_offset, next_viewport)` requires re-rendering the virtual window.
///
/// Rebuilds are triggered when an initial viewport measurement arrives (`prev_viewport <= 0` and
/// `next_viewport > 0`), when the viewport changes by at least `1.0px`, or when the rendered flow
/// item window or pinned sticky header set changes. Small sub-item pixel scroll changes that keep
/// the exact same window and sticky headers return `false`.
pub fn should_update_virtual_window(
    cfg: &VirtualWindowConfig,
    prev_offset: f32,
    prev_viewport: f32,
    next_offset: f32,
    next_viewport: f32,
) -> bool {
    should_update_virtual_window_with_extra_sizes(
        cfg,
        prev_offset,
        prev_viewport,
        next_offset,
        next_viewport,
        None,
    )
}

/// Evaluates [`should_update_virtual_window`] while overlaying borrowed `extra_sizes` on top of
/// `cfg.measured_sizes` without cloning [`VirtualWindowConfig`] or allocating an intermediate
/// [`BTreeMap`].
pub fn should_update_virtual_window_with_extra_sizes(
    cfg: &VirtualWindowConfig,
    prev_offset: f32,
    prev_viewport: f32,
    next_offset: f32,
    next_viewport: f32,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
) -> bool {
    fn single_lane_flow_bounds(
        virtualizer: &mut Virtualizer,
        offset: f32,
        viewport_size: f32,
    ) -> Option<(usize, usize)> {
        let sanitized_viewport = sanitize_positive_or(viewport_size, DEFAULT_VIEWPORT_SIZE);
        let _ = virtualizer.set_viewport_size(sanitized_viewport);
        let _ = virtualizer.set_scroll_offset(sanitize_scroll_offset(offset));
        let r = virtualizer.range()?;
        let max_index = r.count - 1;
        let start = r.start_index.min(max_index).saturating_sub(r.overscan);
        let end = r.end_index.saturating_add(r.overscan).min(max_index);
        (start <= end).then_some((start, end))
    }

    fn multi_lane_flow_indices(
        virtualizer: &mut Virtualizer,
        offset: f32,
        viewport_size: f32,
    ) -> Vec<usize> {
        let sanitized_viewport = sanitize_positive_or(viewport_size, DEFAULT_VIEWPORT_SIZE);
        let _ = virtualizer.set_viewport_size(sanitized_viewport);
        let _ = virtualizer.set_scroll_offset(sanitize_scroll_offset(offset));
        virtualizer.visible_flow_indices()
    }

    let prev_has_viewport = prev_viewport.is_finite() && prev_viewport > 0.0;
    let next_has_viewport = next_viewport.is_finite() && next_viewport > 0.0;

    if !prev_has_viewport && next_has_viewport {
        return true;
    }
    if (prev_has_viewport || next_has_viewport)
        && prev_viewport.is_finite()
        && next_viewport.is_finite()
        && (next_viewport - prev_viewport).abs() >= 1.0
    {
        return true;
    }
    if cfg.count == 0 {
        return false;
    }

    let prev_sanitized_offset = sanitize_scroll_offset(prev_offset);
    let next_sanitized_offset = sanitize_scroll_offset(next_offset);
    let prev_sanitized_viewport = sanitize_positive_or(prev_viewport, DEFAULT_VIEWPORT_SIZE);
    let next_sanitized_viewport = sanitize_positive_or(next_viewport, DEFAULT_VIEWPORT_SIZE);
    if prev_sanitized_offset == next_sanitized_offset
        && prev_sanitized_viewport == next_sanitized_viewport
    {
        return false;
    }

    let mut virtualizer = build_window_virtualizer(cfg, prev_viewport, extra_sizes);
    if cfg.lanes <= 1 {
        let prev_bounds = single_lane_flow_bounds(&mut virtualizer, prev_offset, prev_viewport);
        let next_bounds = single_lane_flow_bounds(&mut virtualizer, next_offset, next_viewport);
        prev_bounds != next_bounds
    } else {
        let prev_indices = multi_lane_flow_indices(&mut virtualizer, prev_offset, prev_viewport);
        let next_indices = multi_lane_flow_indices(&mut virtualizer, next_offset, next_viewport);
        prev_indices != next_indices
    }
}

fn compute_window_spacers(flow_items: &[VirtualItem], total_size: f32) -> (f32, f32) {
    let Some(first) = flow_items.first() else {
        return (0.0, total_size.max(0.0));
    };
    let min_start = flow_items
        .iter()
        .map(|item| item.start)
        .fold(first.start, f32::min);
    let max_end = flow_items
        .iter()
        .map(|item| item.end)
        .fold(first.end, f32::max);
    (min_start.max(0.0), (total_size - max_end).max(0.0))
}

fn build_lane_slices(
    lanes: usize,
    flow_items: Vec<VirtualItem>,
    total_size: f32,
) -> Vec<VirtualLaneSlice> {
    if lanes == 1 {
        let (leading_spacer, trailing_spacer) = match (flow_items.first(), flow_items.last()) {
            (Some(first), Some(last)) => (first.start.max(0.0), (total_size - last.end).max(0.0)),
            _ => (0.0, 0.0),
        };
        return vec![VirtualLaneSlice {
            lane: 0,
            items: flow_items,
            leading_spacer,
            trailing_spacer,
        }];
    }

    let mut buckets: Vec<Vec<VirtualItem>> = vec![Vec::new(); lanes];
    for item in flow_items {
        if let Some(bucket) = buckets.get_mut(item.lane) {
            bucket.push(item);
        }
    }

    buckets
        .into_iter()
        .enumerate()
        .map(|(lane, lane_items)| {
            let (leading_spacer, trailing_spacer) = match (lane_items.first(), lane_items.last()) {
                (Some(first), Some(last)) => {
                    (first.start.max(0.0), (total_size - last.end).max(0.0))
                }
                _ => (0.0, 0.0),
            };
            VirtualLaneSlice {
                lane,
                items: lane_items,
                leading_spacer,
                trailing_spacer,
            }
        })
        .collect()
}
