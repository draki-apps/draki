//! Pure-Rust stateless windowed layout helper backed by [`crate::Virtualizer`].
//!
//! Always compiled with zero GUI dependencies so Iced, GPUI, and custom renderers share
//! identical window slicing, spacer geometry, multi-lane partitioning, and sticky-item rules.

use std::collections::BTreeMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::options::{ScrollAlignment, SizeEstimator, VirtualItem, VirtualizerOptions};
#[cfg(any(feature = "iced", feature = "gpui"))]
use crate::range::is_default_range_extractor;
use crate::virtualizer::{Virtualizer, calculate_fixed_range};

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

    /// Drops cached entries for indices `>= count` in O(1) when all keys remain in bounds,
    /// or O(log K) via [`BTreeMap::split_off`] when the backing collection shrinks.
    pub fn retain_in_bounds(&mut self, count: usize) {
        if count == 0 {
            self.sizes.clear();
            return;
        }
        if self
            .sizes
            .last_key_value()
            .is_some_and(|(&max_idx, _)| max_idx >= count)
        {
            let _ = self.sizes.split_off(&count);
        }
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
    /// When empty (the default), single-lane windowing keeps [`compute_uniform_window`]'s O(1)
    /// fixed-size fast path with zero heap allocation overhead.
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

/// Zero-allocation O(1) window geometry for single-lane uniform-size virtual lists.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UniformWindowSlice {
    /// First rendered index (including overscan).
    pub start_index: usize,
    /// Exclusive end of the rendered index range (`start_index..end_exclusive`).
    pub end_exclusive: usize,
    /// First visible index intersecting the viewport (before overscan).
    pub visible_start_index: usize,
    /// Exclusive end of the visible index range intersecting the viewport.
    pub visible_end_exclusive: usize,
    /// Sanitized uniform item extent along the active scroll axis.
    pub item_size: f32,
    /// Sanitized gap between consecutive items.
    pub gap: f32,
    /// Total scrollable extent along the active scroll axis, including start and end padding.
    pub total_size: f32,
    /// Clamped effective scroll offset in `[0.0, max_scroll_offset]`.
    pub clamped_scroll_offset: f32,
    /// Leading spacer extent before `start_index`.
    pub leading_spacer: f32,
    /// Trailing spacer extent after `end_exclusive - 1`.
    pub trailing_spacer: f32,
}

impl UniformWindowSlice {
    #[inline]
    pub const fn range(&self) -> Range<usize> {
        self.start_index..self.end_exclusive
    }

    #[inline]
    pub const fn visible_range(&self) -> Range<usize> {
        self.visible_start_index..self.visible_end_exclusive
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.start_index >= self.end_exclusive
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

#[cfg(any(feature = "iced", feature = "gpui"))]
#[derive(Debug, Clone)]
pub(crate) enum AdapterFlowIndices {
    Range(Range<usize>),
    Vec(Vec<usize>),
}

#[cfg(any(feature = "iced", feature = "gpui"))]
impl AdapterFlowIndices {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Range(r) => r.is_empty(),
            Self::Vec(v) => v.is_empty(),
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Range(r) => r.len(),
            Self::Vec(v) => v.len(),
        }
    }

    #[inline]
    pub(crate) fn for_each(&self, mut f: impl FnMut(usize)) {
        match self {
            Self::Range(r) => {
                for idx in r.clone() {
                    f(idx);
                }
            }
            Self::Vec(v) => {
                for &idx in v {
                    f(idx);
                }
            }
        }
    }
}

#[cfg(any(feature = "iced", feature = "gpui"))]
#[derive(Debug, Clone)]
pub(crate) struct AdapterLaneSlice {
    pub(crate) indices: AdapterFlowIndices,
    pub(crate) leading_spacer: f32,
    pub(crate) trailing_spacer: f32,
}

#[cfg(any(feature = "iced", feature = "gpui"))]
#[derive(Debug, Clone)]
pub(crate) enum AdapterLanes {
    Single(AdapterLaneSlice),
    Multi(Vec<AdapterLaneSlice>),
}

#[cfg(any(feature = "iced", feature = "gpui"))]
impl AdapterLanes {
    #[inline]
    pub(crate) fn first(&self) -> &AdapterLaneSlice {
        match self {
            Self::Single(lane) => lane,
            Self::Multi(lanes) => &lanes[0],
        }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[AdapterLaneSlice] {
        match self {
            Self::Single(lane) => std::slice::from_ref(lane),
            Self::Multi(lanes) => lanes.as_slice(),
        }
    }
}

#[cfg(any(feature = "iced", feature = "gpui"))]
#[derive(Debug, Clone)]
pub(crate) struct AdapterWindowSlice {
    pub(crate) leading_spacer: f32,
    pub(crate) trailing_spacer: f32,
    pub(crate) sticky_indices: Vec<usize>,
    pub(crate) lanes: AdapterLanes,
}

#[inline]
pub(crate) fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[inline]
fn sanitize_positive_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[inline]
fn sanitize_scroll_offset(offset: f32) -> f32 {
    if offset.is_nan() || offset <= 0.0 {
        0.0
    } else if offset.is_infinite() {
        f32::MAX
    } else {
        offset
    }
}

#[inline]
fn is_uniform_single_lane(
    cfg: &VirtualWindowConfig,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
) -> bool {
    cfg.lanes <= 1 && cfg.measured_sizes.is_empty() && extra_sizes.is_none_or(BTreeMap::is_empty)
}

/// Computes O(1) zero-allocation window bounds and spacer extents when `cfg` describes a
/// single-lane (`lanes <= 1`) list with no variable `measured_sizes`.
///
/// Returns `None` when `cfg.lanes > 1` or `!cfg.measured_sizes.is_empty()`.
pub fn compute_uniform_window(cfg: &VirtualWindowConfig) -> Option<UniformWindowSlice> {
    if !is_uniform_single_lane(cfg, None) {
        return None;
    }

    let padding_start = sanitize_non_negative(cfg.padding_start);
    let padding_end = sanitize_non_negative(cfg.padding_end);
    let gap = sanitize_non_negative(cfg.gap);
    let item_size = sanitize_positive_or(cfg.estimate_size, DEFAULT_ESTIMATE_SIZE);

    if cfg.count == 0 {
        let total_size = (padding_start + padding_end).max(0.0);
        return Some(UniformWindowSlice {
            start_index: 0,
            end_exclusive: 0,
            visible_start_index: 0,
            visible_end_exclusive: 0,
            item_size,
            gap,
            total_size,
            clamped_scroll_offset: 0.0,
            leading_spacer: padding_start,
            trailing_spacer: padding_end,
        });
    }

    let viewport_size = sanitize_positive_or(cfg.viewport_size, DEFAULT_VIEWPORT_SIZE);
    let base = f64::from(padding_start);
    let stride = f64::from(item_size) + f64::from(gap);
    let content_end =
        base + ((cfg.count - 1) as f64) * stride + f64::from(item_size) + f64::from(padding_end);
    let total_size = (content_end as f32).max(0.0);
    let max_offset = (total_size - viewport_size).max(0.0);
    let clamped_scroll_offset = sanitize_scroll_offset(cfg.scroll_offset).clamp(0.0, max_offset);
    let scroll_end = clamped_scroll_offset + viewport_size;

    let Some((vis_start, vis_end)) = calculate_fixed_range(
        cfg.count,
        base,
        stride,
        item_size,
        clamped_scroll_offset,
        scroll_end,
    ) else {
        return Some(UniformWindowSlice {
            start_index: 0,
            end_exclusive: 0,
            visible_start_index: 0,
            visible_end_exclusive: 0,
            item_size,
            gap,
            total_size,
            clamped_scroll_offset,
            leading_spacer: 0.0,
            trailing_spacer: total_size,
        });
    };

    let max_index = cfg.count - 1;
    let start_index = vis_start.min(max_index).saturating_sub(cfg.overscan);
    let end_index = vis_end.saturating_add(cfg.overscan).min(max_index);
    if start_index > end_index {
        return Some(UniformWindowSlice {
            start_index: 0,
            end_exclusive: 0,
            visible_start_index: vis_start,
            visible_end_exclusive: vis_end + 1,
            item_size,
            gap,
            total_size,
            clamped_scroll_offset,
            leading_spacer: 0.0,
            trailing_spacer: total_size,
        });
    }

    let first_start = (base + (start_index as f64) * stride) as f32;
    let last_end = (base + (end_index as f64) * stride + f64::from(item_size)) as f32;
    let leading_spacer = first_start.max(0.0);
    let trailing_spacer = (total_size - last_end).max(0.0);

    Some(UniformWindowSlice {
        start_index,
        end_exclusive: end_index + 1,
        visible_start_index: vis_start,
        visible_end_exclusive: vis_end + 1,
        item_size,
        gap,
        total_size,
        clamped_scroll_offset,
        leading_spacer,
        trailing_spacer,
    })
}

fn uniform_flow_bounds_at(
    cfg: &VirtualWindowConfig,
    offset: f32,
    viewport_size: f32,
) -> Option<(usize, usize)> {
    if cfg.count == 0 {
        return None;
    }
    let padding_start = sanitize_non_negative(cfg.padding_start);
    let padding_end = sanitize_non_negative(cfg.padding_end);
    let gap = sanitize_non_negative(cfg.gap);
    let item_size = sanitize_positive_or(cfg.estimate_size, DEFAULT_ESTIMATE_SIZE);
    let sanitized_viewport = sanitize_positive_or(viewport_size, DEFAULT_VIEWPORT_SIZE);

    let base = f64::from(padding_start);
    let stride = f64::from(item_size) + f64::from(gap);
    let content_end =
        base + ((cfg.count - 1) as f64) * stride + f64::from(item_size) + f64::from(padding_end);
    let total_size = (content_end as f32).max(0.0);
    let max_offset = (total_size - sanitized_viewport).max(0.0);
    let scroll_start = sanitize_scroll_offset(offset).clamp(0.0, max_offset);
    let scroll_end = scroll_start + sanitized_viewport;

    let (vis_start, vis_end) =
        calculate_fixed_range(cfg.count, base, stride, item_size, scroll_start, scroll_end)?;
    let max_index = cfg.count - 1;
    let start = vis_start.min(max_index).saturating_sub(cfg.overscan);
    let end = vis_end.saturating_add(cfg.overscan).min(max_index);
    (start <= end).then_some((start, end))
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

fn collect_pinned_sticky_indices(
    first_flow_index: usize,
    count: usize,
    sticky_indices: &[usize],
) -> Vec<usize> {
    if sticky_indices.is_empty() || first_flow_index == 0 {
        return Vec::new();
    }
    let mut pinned: Vec<usize> = sticky_indices
        .iter()
        .copied()
        .filter(|&idx| idx < count && idx < first_flow_index)
        .collect();
    if pinned.is_empty() {
        return Vec::new();
    }
    pinned.sort_unstable();
    pinned.dedup();
    pinned
}

fn collect_pinned_sticky(
    virtualizer: &mut Virtualizer,
    first_flow_index: usize,
    count: usize,
    sticky_indices: &[usize],
) -> Vec<VirtualItem> {
    let pinned_indices = collect_pinned_sticky_indices(first_flow_index, count, sticky_indices);
    if pinned_indices.is_empty() {
        return Vec::new();
    }
    pinned_indices
        .into_iter()
        .filter_map(|idx| virtualizer.measurement_at(idx).ok())
        .collect()
}

/// Computes the visible item slice, total scrollable extent, per-lane buckets, and leading/trailing
/// spacers directly via [`Virtualizer`] (or the O(1) uniform fast path when applicable).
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

    if extra_sizes.is_none_or(BTreeMap::is_empty)
        && let Some(u) = compute_uniform_window(cfg)
    {
        let base = f64::from(padding_start);
        let stride = f64::from(u.item_size) + f64::from(u.gap);
        let make_item = |index: usize| -> VirtualItem {
            let start = base + (index as f64) * stride;
            let end = start + f64::from(u.item_size);
            VirtualItem {
                index,
                key: index.to_string(),
                start: start as f32,
                end: end as f32,
                size: u.item_size,
                lane: 0,
            }
        };

        let flow_len = u.end_exclusive.saturating_sub(u.start_index);
        let mut flow_items = Vec::with_capacity(flow_len);
        for index in u.start_index..u.end_exclusive {
            flow_items.push(make_item(index));
        }

        let first_flow_index = if flow_len > 0 {
            u.start_index
        } else {
            usize::MAX
        };
        let pinned_indices =
            collect_pinned_sticky_indices(first_flow_index, cfg.count, &cfg.sticky_indices);

        let (items, sticky_items) = if pinned_indices.is_empty() {
            (flow_items.clone(), Vec::new())
        } else {
            let sticky: Vec<VirtualItem> = pinned_indices.into_iter().map(make_item).collect();
            let mut combined = Vec::with_capacity(sticky.len() + flow_items.len());
            combined.extend(sticky.iter().cloned());
            combined.extend(flow_items.iter().cloned());
            (combined, sticky)
        };

        let (lane_lead, lane_trail) = if flow_items.is_empty() {
            (0.0, 0.0)
        } else {
            (u.leading_spacer, u.trailing_spacer)
        };

        return VirtualWindowSlice {
            items,
            total_size: u.total_size,
            leading_spacer: u.leading_spacer,
            trailing_spacer: u.trailing_spacer,
            sticky_items,
            lanes: vec![VirtualLaneSlice {
                lane: 0,
                items: flow_items,
                leading_spacer: lane_lead,
                trailing_spacer: lane_trail,
            }],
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

/// Internal zero-`String`-allocation window slice used by the Iced and GPUI adapters.
///
/// For uniform single-lane configurations with no pinned sticky headers, this performs zero heap
/// allocations (`0` `String`s and `0` `Vec`s).
#[cfg(any(feature = "iced", feature = "gpui"))]
pub(crate) fn compute_adapter_window(
    cfg: &VirtualWindowConfig,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
) -> AdapterWindowSlice {
    let lanes = cfg.lanes.max(1);
    let padding_start = sanitize_non_negative(cfg.padding_start);
    let padding_end = sanitize_non_negative(cfg.padding_end);

    if cfg.count == 0 {
        if lanes == 1 {
            return AdapterWindowSlice {
                leading_spacer: padding_start,
                trailing_spacer: padding_end,
                sticky_indices: Vec::new(),
                lanes: AdapterLanes::Single(AdapterLaneSlice {
                    indices: AdapterFlowIndices::Range(0..0),
                    leading_spacer: padding_start,
                    trailing_spacer: padding_end,
                }),
            };
        }
        let empty_lanes = (0..lanes)
            .map(|_| AdapterLaneSlice {
                indices: AdapterFlowIndices::Range(0..0),
                leading_spacer: padding_start,
                trailing_spacer: padding_end,
            })
            .collect();
        return AdapterWindowSlice {
            leading_spacer: padding_start,
            trailing_spacer: padding_end,
            sticky_indices: Vec::new(),
            lanes: AdapterLanes::Multi(empty_lanes),
        };
    }

    if extra_sizes.is_none_or(BTreeMap::is_empty)
        && let Some(u) = compute_uniform_window(cfg)
    {
        let first_flow_index = if u.start_index < u.end_exclusive {
            u.start_index
        } else {
            usize::MAX
        };
        let sticky_indices =
            collect_pinned_sticky_indices(first_flow_index, cfg.count, &cfg.sticky_indices);
        let (lane_lead, lane_trail) = if u.start_index < u.end_exclusive {
            (u.leading_spacer, u.trailing_spacer)
        } else {
            (0.0, 0.0)
        };
        return AdapterWindowSlice {
            leading_spacer: u.leading_spacer,
            trailing_spacer: u.trailing_spacer,
            sticky_indices,
            lanes: AdapterLanes::Single(AdapterLaneSlice {
                indices: AdapterFlowIndices::Range(u.start_index..u.end_exclusive),
                leading_spacer: lane_lead,
                trailing_spacer: lane_trail,
            }),
        };
    }

    let requested_offset = sanitize_scroll_offset(cfg.scroll_offset);
    let mut virtualizer = build_window_virtualizer(cfg, cfg.viewport_size, extra_sizes);
    let _ = virtualizer.set_scroll_offset(requested_offset);
    let total_size = virtualizer.get_total_size();

    if lanes == 1 && is_default_range_extractor(&virtualizer.options().range_extractor) {
        let Some(range) = virtualizer.range() else {
            return AdapterWindowSlice {
                leading_spacer: 0.0,
                trailing_spacer: total_size.max(0.0),
                sticky_indices: Vec::new(),
                lanes: AdapterLanes::Single(AdapterLaneSlice {
                    indices: AdapterFlowIndices::Range(0..0),
                    leading_spacer: 0.0,
                    trailing_spacer: 0.0,
                }),
            };
        };
        let max_index = range.count - 1;
        let start = range
            .start_index
            .min(max_index)
            .saturating_sub(range.overscan);
        let end = range
            .end_index
            .saturating_add(range.overscan)
            .min(max_index);
        if start > end {
            return AdapterWindowSlice {
                leading_spacer: 0.0,
                trailing_spacer: total_size.max(0.0),
                sticky_indices: Vec::new(),
                lanes: AdapterLanes::Single(AdapterLaneSlice {
                    indices: AdapterFlowIndices::Range(0..0),
                    leading_spacer: 0.0,
                    trailing_spacer: 0.0,
                }),
            };
        }
        let (first_start, _, _, _) = virtualizer.item_geometry_at(start);
        let (_, last_end, _, _) = virtualizer.item_geometry_at(end);
        let leading_spacer = first_start.max(0.0);
        let trailing_spacer = (total_size - last_end).max(0.0);
        let sticky_indices = collect_pinned_sticky_indices(start, cfg.count, &cfg.sticky_indices);

        return AdapterWindowSlice {
            leading_spacer,
            trailing_spacer,
            sticky_indices,
            lanes: AdapterLanes::Single(AdapterLaneSlice {
                indices: AdapterFlowIndices::Range(start..end + 1),
                leading_spacer,
                trailing_spacer,
            }),
        };
    }

    let flow_indices = virtualizer.visible_flow_indices();
    let first_flow_index = flow_indices.first().copied().unwrap_or(usize::MAX);
    let sticky_indices =
        collect_pinned_sticky_indices(first_flow_index, cfg.count, &cfg.sticky_indices);

    let mut min_start = f32::INFINITY;
    let mut max_end = 0.0_f32;
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); lanes];
    let mut lane_bounds: Vec<Option<(f32, f32)>> = vec![None; lanes];

    for idx in flow_indices {
        if idx >= cfg.count {
            continue;
        }
        let (start, end, _, lane) = virtualizer.item_geometry_at(idx);
        min_start = min_start.min(start);
        max_end = max_end.max(end);
        if let Some(bucket) = buckets.get_mut(lane) {
            bucket.push(idx);
            match &mut lane_bounds[lane] {
                Some((_, last_end)) => *last_end = end,
                slot @ None => *slot = Some((start, end)),
            }
        }
    }

    let (leading_spacer, trailing_spacer) = if min_start.is_finite() {
        (min_start.max(0.0), (total_size - max_end).max(0.0))
    } else {
        (0.0, total_size.max(0.0))
    };

    let lane_slices: Vec<AdapterLaneSlice> = buckets
        .into_iter()
        .zip(lane_bounds)
        .map(|(indices, bounds)| {
            let (lane_lead, lane_trail) = match bounds {
                Some((first_s, last_e)) => (first_s.max(0.0), (total_size - last_e).max(0.0)),
                None => (0.0, 0.0),
            };
            AdapterLaneSlice {
                indices: AdapterFlowIndices::Vec(indices),
                leading_spacer: lane_lead,
                trailing_spacer: lane_trail,
            }
        })
        .collect();

    let adapter_lanes = if lanes == 1 {
        AdapterLanes::Single(
            lane_slices
                .into_iter()
                .next()
                .expect("single-lane slice present"),
        )
    } else {
        AdapterLanes::Multi(lane_slices)
    };

    AdapterWindowSlice {
        leading_spacer,
        trailing_spacer,
        sticky_indices,
        lanes: adapter_lanes,
    }
}

/// Returns `(first_index, last_index)` of the computed flow window slice, or `None` when empty.
pub fn visible_index_bounds(cfg: &VirtualWindowConfig) -> Option<(usize, usize)> {
    if cfg.count == 0 {
        return None;
    }
    if let Some(u) = compute_uniform_window(cfg) {
        return (u.start_index < u.end_exclusive).then_some((u.start_index, u.end_exclusive - 1));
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

/// Clamps `index` to `0..cfg.count - 1` (returning `None` when `cfg.count == 0`) and computes the
/// target scroll offset for `align` under `cfg`.
pub fn compute_scroll_offset_for_index(
    cfg: &VirtualWindowConfig,
    index: usize,
    align: ScrollAlignment,
) -> Option<f32> {
    compute_scroll_offset_for_index_with_extra_sizes(cfg, index, align, None)
}

pub(crate) fn compute_scroll_offset_for_index_with_extra_sizes(
    cfg: &VirtualWindowConfig,
    index: usize,
    align: ScrollAlignment,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
) -> Option<f32> {
    if cfg.count == 0 {
        return None;
    }
    let clamped_index = index.min(cfg.count - 1);

    if is_uniform_single_lane(cfg, extra_sizes) {
        let padding_start = sanitize_non_negative(cfg.padding_start);
        let padding_end = sanitize_non_negative(cfg.padding_end);
        let gap = sanitize_non_negative(cfg.gap);
        let item_size = sanitize_positive_or(cfg.estimate_size, DEFAULT_ESTIMATE_SIZE);
        let viewport = sanitize_positive_or(cfg.viewport_size, DEFAULT_VIEWPORT_SIZE);
        let base = f64::from(padding_start);
        let stride = f64::from(item_size) + f64::from(gap);
        let total_size = ((base
            + ((cfg.count - 1) as f64) * stride
            + f64::from(item_size)
            + f64::from(padding_end)) as f32)
            .max(0.0);
        let max_offset = (total_size - viewport).max(0.0);
        let current = sanitize_scroll_offset(cfg.scroll_offset).clamp(0.0, max_offset);

        let item_start = (base + (clamped_index as f64) * stride) as f32;
        let item_end = (base + (clamped_index as f64) * stride + f64::from(item_size)) as f32;

        let resolved = match align {
            ScrollAlignment::Auto => {
                let starts_before = item_start < current;
                let ends_after = item_end > current + viewport;
                if (starts_before && ends_after) || (!starts_before && !ends_after) {
                    return Some(current);
                }
                if starts_before {
                    ScrollAlignment::Start
                } else {
                    ScrollAlignment::End
                }
            }
            other => other,
        };

        let raw_offset = match resolved {
            ScrollAlignment::Start | ScrollAlignment::Auto => item_start - padding_start,
            ScrollAlignment::Center => item_start + item_size * 0.5 - viewport * 0.5,
            ScrollAlignment::End => item_end - viewport + padding_end,
        };
        return Some(raw_offset.clamp(0.0, max_offset));
    }

    let mut virtualizer = build_window_virtualizer(cfg, cfg.viewport_size, extra_sizes);
    let _ = virtualizer.set_scroll_offset(sanitize_scroll_offset(cfg.scroll_offset));
    virtualizer
        .get_offset_for_index(clamped_index, align)
        .ok()
        .map(|(offset, _)| offset)
}

/// Returns `true` when `cfg` is non-empty and the trailing edge of the visible viewport reaches
/// within `threshold_items` items of `cfg.count`.
pub fn is_virtual_end_reached(cfg: &VirtualWindowConfig, threshold_items: usize) -> bool {
    is_virtual_end_reached_with_extra_sizes(cfg, threshold_items, None)
}

pub(crate) fn is_virtual_end_reached_with_extra_sizes(
    cfg: &VirtualWindowConfig,
    threshold_items: usize,
    extra_sizes: Option<&BTreeMap<usize, f32>>,
) -> bool {
    if cfg.count == 0 {
        return false;
    }
    if extra_sizes.is_none_or(BTreeMap::is_empty)
        && let Some(u) = compute_uniform_window(cfg)
    {
        return u.visible_end_exclusive > 0
            && u.visible_end_exclusive.saturating_add(threshold_items) >= cfg.count;
    }
    let mut virtualizer = build_window_virtualizer(cfg, cfg.viewport_size, extra_sizes);
    let _ = virtualizer.set_scroll_offset(sanitize_scroll_offset(cfg.scroll_offset));
    let Some(r) = virtualizer.range() else {
        return false;
    };
    r.end_index
        .saturating_add(1)
        .saturating_add(threshold_items)
        >= cfg.count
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

    if is_uniform_single_lane(cfg, extra_sizes) {
        let prev_bounds = uniform_flow_bounds_at(cfg, prev_offset, prev_viewport);
        let next_bounds = uniform_flow_bounds_at(cfg, next_offset, next_viewport);
        return prev_bounds != next_bounds;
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
