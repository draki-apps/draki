//! Pure-Rust headless virtualizer engine with O(log N) range calculation and multi-lane masonry.

use std::collections::HashMap;
use std::sync::Arc;

use crate::error::VirtualError;
use crate::options::{
    ScrollAdjustment, ScrollAlignment, ScrollDirection, ScrollTarget, ScrollToOptions,
    SizeEstimator, VirtualItem, VirtualizerOptions,
};
use crate::range::{RangeExtractor, VirtualRange, is_default_range_extractor};

const SPARSE_DELTA_THRESHOLD: usize = 512;
const STACK_LANE_CAP: usize = 8;

#[derive(Debug, Clone, Copy)]
struct CachedMeasurement {
    start: f32,
    end: f32,
    size: f32,
    lane: usize,
    prefix_max_end: f32,
}

#[derive(Debug, Clone, Copy)]
struct SparseEntry {
    index: usize,
    size: f32,
    delta: f64,
    prefix_before: f64,
}

/// Incremental prefix-sum index for single-lane `SizeEstimator::Fixed` layouts with measured overrides.
#[derive(Debug, Clone, Default)]
enum FixedDeltaStorage {
    #[default]
    Empty,
    Sparse {
        entries: Vec<SparseEntry>,
        total_delta: f64,
    },
    Fenwick {
        bit: Vec<f64>,
        total_delta: f64,
    },
}

#[inline]
fn bit_prefix_sum(bit: &[f64], mut idx: usize) -> f64 {
    let mut sum = 0.0;
    while idx > 0 {
        sum += bit[idx];
        idx -= idx.isolate_lowest_one();
    }
    sum
}

#[inline]
fn bit_add(bit: &mut [f64], index: usize, delta: f64) {
    let mut idx = index + 1;
    let len = bit.len();
    while idx < len {
        bit[idx] += delta;
        idx += idx.isolate_lowest_one();
    }
}

#[inline]
fn is_item_before(start: f32, end: f32, scroll_start: f32) -> bool {
    end < scroll_start || (end == scroll_start && start < scroll_start)
}

impl FixedDeltaStorage {
    fn total_delta(&self) -> f64 {
        match self {
            Self::Empty => 0.0,
            Self::Sparse { total_delta, .. } | Self::Fenwick { total_delta, .. } => *total_delta,
        }
    }

    fn item_geometry(
        &self,
        index: usize,
        base: f64,
        stride: f64,
        est: f32,
        measured_sizes: &HashMap<usize, f32>,
    ) -> (f32, f32, f32) {
        match self {
            Self::Empty => {
                let start = base + (index as f64) * stride;
                let end = start + f64::from(est);
                (start as f32, end as f32, est)
            }
            Self::Sparse {
                entries,
                total_delta,
            } => {
                let k = entries.partition_point(|e| e.index < index);
                let (prefix, size) = if k < entries.len() && entries[k].index == index {
                    (entries[k].prefix_before, entries[k].size)
                } else if k == 0 {
                    (0.0, est)
                } else if k < entries.len() {
                    (entries[k].prefix_before, est)
                } else {
                    (*total_delta, est)
                };
                let start = base + (index as f64) * stride + prefix;
                let end = start + f64::from(size);
                (start as f32, end as f32, size)
            }
            Self::Fenwick { bit, .. } => {
                let prefix = bit_prefix_sum(bit, index);
                let size = measured_sizes.get(&index).copied().unwrap_or(est);
                let start = base + (index as f64) * stride + prefix;
                let end = start + f64::from(size);
                (start as f32, end as f32, size)
            }
        }
    }

    fn range(
        &self,
        count: usize,
        base: f64,
        stride: f64,
        est: f32,
        scroll_start: f32,
        scroll_end: f32,
    ) -> Option<(usize, usize)> {
        match self {
            Self::Empty => {
                calculate_fixed_range(count, base, stride, est, scroll_start, scroll_end)
            }
            Self::Sparse {
                entries,
                total_delta,
            } => sparse_range(
                entries,
                *total_delta,
                count,
                base,
                stride,
                est,
                scroll_start,
                scroll_end,
            ),
            Self::Fenwick { bit, .. } => {
                fenwick_range(bit, count, base, stride, est, scroll_start, scroll_end)
            }
        }
    }

    fn flush_into(&mut self, measured_sizes: &mut HashMap<usize, f32>) {
        if let Self::Sparse { entries, .. } = self {
            measured_sizes.reserve(entries.len());
            for entry in entries.drain(..) {
                measured_sizes.insert(entry.index, entry.size);
            }
        }
        *self = Self::Empty;
    }

    fn rebuild_from_map(
        &mut self,
        count: usize,
        est: f32,
        measured_sizes: &mut HashMap<usize, f32>,
    ) {
        if count == 0 {
            measured_sizes.clear();
            *self = Self::Empty;
            return;
        }
        if !measured_sizes.is_empty() {
            measured_sizes.retain(|&idx, _| idx < count);
        }
        if measured_sizes.is_empty() {
            *self = Self::Empty;
            return;
        }
        let est_f64 = f64::from(est);
        if measured_sizes.len() <= SPARSE_DELTA_THRESHOLD {
            let mut sorted: Vec<(usize, f32)> = measured_sizes.drain().collect();
            sorted.sort_unstable_by_key(|&(i, _)| i);
            let mut entries = Vec::with_capacity(sorted.len());
            let mut total_delta = 0.0;
            for (index, size) in sorted {
                let delta = f64::from(size) - est_f64;
                entries.push(SparseEntry {
                    index,
                    size,
                    delta,
                    prefix_before: total_delta,
                });
                total_delta += delta;
            }
            *self = Self::Sparse {
                entries,
                total_delta,
            };
        } else {
            let mut bit = vec![0.0; count + 1];
            let mut total_delta = 0.0;
            for (&index, &size) in measured_sizes.iter() {
                let delta = f64::from(size) - est_f64;
                if delta != 0.0 {
                    bit_add(&mut bit, index, delta);
                    total_delta += delta;
                }
            }
            *self = Self::Fenwick { bit, total_delta };
        }
    }

    fn record_measurement(
        &mut self,
        count: usize,
        est: f32,
        index: usize,
        size: f32,
        measured_sizes: &mut HashMap<usize, f32>,
    ) {
        let est_f64 = f64::from(est);
        let new_delta = f64::from(size) - est_f64;

        match self {
            Self::Empty => {
                let mut entries = Vec::with_capacity(8);
                entries.push(SparseEntry {
                    index,
                    size,
                    delta: new_delta,
                    prefix_before: 0.0,
                });
                *self = Self::Sparse {
                    entries,
                    total_delta: new_delta,
                };
            }
            Self::Sparse {
                entries,
                total_delta,
            } => match entries.binary_search_by_key(&index, |e| e.index) {
                Ok(pos) => {
                    let old_delta = entries[pos].delta;
                    entries[pos].size = size;
                    entries[pos].delta = new_delta;
                    let diff = new_delta - old_delta;
                    if diff != 0.0 {
                        for entry in &mut entries[pos + 1..] {
                            entry.prefix_before += diff;
                        }
                        *total_delta += diff;
                    }
                }
                Err(pos) => {
                    if entries.len() < SPARSE_DELTA_THRESHOLD {
                        let prefix_before = if pos < entries.len() {
                            entries[pos].prefix_before
                        } else {
                            *total_delta
                        };
                        entries.insert(
                            pos,
                            SparseEntry {
                                index,
                                size,
                                delta: new_delta,
                                prefix_before,
                            },
                        );
                        if new_delta != 0.0 {
                            for entry in &mut entries[pos + 1..] {
                                entry.prefix_before += new_delta;
                            }
                            *total_delta += new_delta;
                        }
                    } else {
                        let mut bit = vec![0.0; count + 1];
                        let mut fenwick_total = *total_delta + new_delta;
                        measured_sizes.reserve(entries.len() + 1);
                        for entry in entries.drain(..) {
                            measured_sizes.insert(entry.index, entry.size);
                            if entry.delta != 0.0 {
                                bit_add(&mut bit, entry.index, entry.delta);
                            }
                        }
                        measured_sizes.insert(index, size);
                        if new_delta != 0.0 {
                            bit_add(&mut bit, index, new_delta);
                        } else {
                            fenwick_total = *total_delta;
                        }
                        *self = Self::Fenwick {
                            bit,
                            total_delta: fenwick_total,
                        };
                    }
                }
            },
            Self::Fenwick { bit, total_delta } => {
                let old_delta = measured_sizes
                    .get(&index)
                    .map_or(0.0, |&s| f64::from(s) - est_f64);
                let diff = new_delta - old_delta;
                measured_sizes.insert(index, size);
                if diff != 0.0 {
                    bit_add(bit, index, diff);
                    *total_delta += diff;
                }
            }
        }
    }

    fn handle_resize_count(
        &mut self,
        prev_count: usize,
        new_count: usize,
        est: f32,
        measured_sizes: &mut HashMap<usize, f32>,
    ) {
        if new_count == 0 {
            measured_sizes.clear();
            *self = Self::Empty;
            return;
        }
        if new_count < prev_count {
            match self {
                Self::Empty => {}
                Self::Sparse {
                    entries,
                    total_delta,
                } => {
                    let keep = entries.partition_point(|e| e.index < new_count);
                    if keep == 0 {
                        *self = Self::Empty;
                    } else if keep < entries.len() {
                        *total_delta = entries[keep].prefix_before;
                        entries.truncate(keep);
                    }
                }
                Self::Fenwick { bit, total_delta } => {
                    if !measured_sizes.is_empty() {
                        measured_sizes.retain(|&idx, _| idx < new_count);
                    }
                    if measured_sizes.len() <= SPARSE_DELTA_THRESHOLD {
                        self.rebuild_from_map(new_count, est, measured_sizes);
                    } else {
                        bit.truncate(new_count + 1);
                        *total_delta = bit_prefix_sum(bit, new_count);
                    }
                }
            }
        } else if new_count > prev_count && matches!(self, Self::Fenwick { .. }) {
            self.rebuild_from_map(new_count, est, measured_sizes);
        }
    }
}

pub(crate) fn calculate_fixed_range(
    count: usize,
    base: f64,
    stride: f64,
    size: f32,
    scroll_start: f32,
    scroll_end: f32,
) -> Option<(usize, usize)> {
    let size_f64 = f64::from(size);
    let s_start = f64::from(scroll_start);
    let s_end = f64::from(scroll_end);

    if stride == 0.0 {
        return (base >= s_start && base < s_end).then_some((0, count - 1));
    }

    let item_start = |idx: usize| -> f64 { base + (idx as f64) * stride };
    let item_end = |idx: usize| -> f64 { item_start(idx) + size_f64 };
    let is_before = |idx: usize| -> bool {
        let end = item_end(idx);
        end < s_start || (end == s_start && item_start(idx) < s_start)
    };

    let mut start_index = if s_start <= base {
        0
    } else {
        let approx = ((s_start - base - size_f64).max(0.0) / stride)
            .floor()
            .min(count as f64) as usize;
        approx.min(count)
    };
    while start_index > 0 && !is_before(start_index - 1) {
        start_index -= 1;
    }
    while start_index < count && is_before(start_index) {
        start_index += 1;
    }

    let mut end_exclusive = if s_end <= base {
        0
    } else {
        let approx = ((s_end - base) / stride).ceil().min(count as f64) as usize;
        approx.min(count)
    };
    while end_exclusive > 0 && item_start(end_exclusive - 1) >= s_end {
        end_exclusive -= 1;
    }
    while end_exclusive < count && item_start(end_exclusive) < s_end {
        end_exclusive += 1;
    }

    if end_exclusive == 0 || start_index >= end_exclusive {
        return None;
    }
    Some((start_index, end_exclusive - 1))
}

#[allow(clippy::too_many_arguments)]
fn sparse_range(
    entries: &[SparseEntry],
    total_delta: f64,
    count: usize,
    base: f64,
    stride: f64,
    est: f32,
    scroll_start: f32,
    scroll_end: f32,
) -> Option<(usize, usize)> {
    let est_f64 = f64::from(est);
    let entry_start = |e: &SparseEntry| base + (e.index as f64) * stride + e.prefix_before;

    let k_start = entries.partition_point(|e| {
        let s = entry_start(e);
        is_item_before(s as f32, (s + f64::from(e.size)) as f32, scroll_start)
    });
    let lo_start = if k_start == 0 {
        0
    } else {
        entries[k_start - 1].index + 1
    };
    let hi_start = if k_start < entries.len() {
        entries[k_start].index
    } else {
        count
    };
    let start_index = if lo_start >= hi_start {
        hi_start
    } else {
        let prefix = if k_start < entries.len() {
            entries[k_start].prefix_before
        } else {
            total_delta
        };
        let eff_base = base + prefix;
        if stride == 0.0 {
            if is_item_before(eff_base as f32, (eff_base + est_f64) as f32, scroll_start) {
                hi_start
            } else {
                lo_start
            }
        } else {
            let is_before_unmeasured = |idx: usize| -> bool {
                let s = eff_base + (idx as f64) * stride;
                is_item_before(s as f32, (s + est_f64) as f32, scroll_start)
            };
            let approx = ((f64::from(scroll_start) - eff_base - est_f64).max(0.0) / stride)
                .floor()
                .min(hi_start as f64) as usize;
            let mut idx = approx.clamp(lo_start, hi_start);
            while idx > lo_start && !is_before_unmeasured(idx - 1) {
                idx -= 1;
            }
            while idx < hi_start && is_before_unmeasured(idx) {
                idx += 1;
            }
            idx
        }
    };

    let k_end = entries.partition_point(|e| (entry_start(e) as f32) < scroll_end);
    let lo_end = if k_end == 0 {
        0
    } else {
        entries[k_end - 1].index + 1
    };
    let hi_end = if k_end < entries.len() {
        entries[k_end].index
    } else {
        count
    };
    let end_exclusive = if lo_end >= hi_end {
        hi_end
    } else {
        let prefix = if k_end < entries.len() {
            entries[k_end].prefix_before
        } else {
            total_delta
        };
        let eff_base = base + prefix;
        if stride == 0.0 {
            if (eff_base as f32) < scroll_end {
                hi_end
            } else {
                lo_end
            }
        } else {
            let approx = ((f64::from(scroll_end) - eff_base).max(0.0) / stride)
                .ceil()
                .min(hi_end as f64) as usize;
            let mut idx = approx.clamp(lo_end, hi_end);
            while idx > lo_end && ((eff_base + ((idx - 1) as f64) * stride) as f32) >= scroll_end {
                idx -= 1;
            }
            while idx < hi_end && ((eff_base + (idx as f64) * stride) as f32) < scroll_end {
                idx += 1;
            }
            idx
        }
    };

    if end_exclusive == 0 || start_index >= end_exclusive {
        return None;
    }
    Some((start_index, end_exclusive - 1))
}

fn fenwick_range(
    bit: &[f64],
    count: usize,
    base: f64,
    stride: f64,
    est: f32,
    scroll_start: f32,
    scroll_end: f32,
) -> Option<(usize, usize)> {
    let est_f64 = f64::from(est);

    let mut lo = 0usize;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let s = base + (mid as f64) * stride + bit_prefix_sum(bit, mid);
        let e = base + (mid as f64) * stride + est_f64 + bit_prefix_sum(bit, mid + 1);
        if is_item_before(s as f32, e as f32, scroll_start) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let start_index = lo;

    let mut lo_end = start_index;
    let mut hi_end = count;
    while lo_end < hi_end {
        let mid = lo_end + (hi_end - lo_end) / 2;
        let s = base + (mid as f64) * stride + bit_prefix_sum(bit, mid);
        if (s as f32) < scroll_end {
            lo_end = mid + 1;
        } else {
            hi_end = mid;
        }
    }
    let end_exclusive = lo_end;

    if end_exclusive == 0 || start_index >= end_exclusive {
        return None;
    }
    Some((start_index, end_exclusive - 1))
}

#[derive(Debug, Clone, Copy)]
enum ResolvedAlignment {
    Start,
    Center,
    End,
}

impl From<ResolvedAlignment> for ScrollAlignment {
    fn from(value: ResolvedAlignment) -> Self {
        match value {
            ResolvedAlignment::Start => Self::Start,
            ResolvedAlignment::Center => Self::Center,
            ResolvedAlignment::End => Self::End,
        }
    }
}

/// Headless virtual scrolling engine modeled after TanStack Virtual (`@tanstack/virtual-core`).
pub struct Virtualizer {
    options: VirtualizerOptions,
    measured_sizes: HashMap<usize, f32>,
    fixed_deltas: FixedDeltaStorage,
    measurements: Vec<CachedMeasurement>,
    lane_items: Vec<Vec<usize>>,
    dirty_from: usize,
    scroll_offset: f32,
    viewport_size: f32,
    is_scrolling: bool,
    scroll_direction: Option<ScrollDirection>,
}

impl Virtualizer {
    pub fn new(options: VirtualizerOptions) -> Result<Self, VirtualError> {
        options.validate()?;
        let scroll_offset = options.initial_offset;
        let viewport_size = options.viewport_size;
        let lane_items = if options.lanes > 1 {
            vec![Vec::new(); options.lanes]
        } else {
            Vec::new()
        };
        Ok(Self {
            options,
            measured_sizes: HashMap::new(),
            fixed_deltas: FixedDeltaStorage::Empty,
            measurements: Vec::new(),
            lane_items,
            dirty_from: 0,
            scroll_offset,
            viewport_size,
            is_scrolling: false,
            scroll_direction: None,
        })
    }

    pub fn options(&self) -> &VirtualizerOptions {
        &self.options
    }

    pub fn scroll_offset(&self) -> f32 {
        self.scroll_offset
    }

    pub fn viewport_size(&self) -> f32 {
        self.viewport_size
    }

    pub fn is_scrolling(&self) -> bool {
        self.is_scrolling
    }

    pub fn scroll_direction(&self) -> Option<ScrollDirection> {
        self.scroll_direction
    }

    pub fn set_is_scrolling(&mut self, is_scrolling: bool) {
        self.is_scrolling = is_scrolling;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.options.enabled = enabled;
    }

    pub fn set_range_extractor(&mut self, range_extractor: Arc<dyn RangeExtractor>) {
        self.options.range_extractor = range_extractor;
    }

    /// Replaces options after validation, invalidating cached offsets if layout parameters changed.
    pub fn set_options(&mut self, options: VirtualizerOptions) -> Result<(), VirtualError> {
        fn estimators_same_fixed(a: &SizeEstimator, b: &SizeEstimator) -> bool {
            matches!((a, b), (SizeEstimator::Fixed(x), SizeEstimator::Fixed(y)) if x == y)
        }

        options.validate()?;
        let prev_count = self.options.count;
        let was_fixed_single = self.fixed_estimator().is_some();
        let prev_fixed_est = self.fixed_estimator();
        let layout_changed = self.options.lanes != options.lanes
            || self.options.padding_start != options.padding_start
            || self.options.scroll_margin != options.scroll_margin
            || self.options.gap != options.gap
            || !estimators_same_fixed(&self.options.estimate_size, &options.estimate_size);

        self.viewport_size = options.viewport_size;
        self.options = options;

        let new_count = self.options.count;
        let now_fixed_est = self.fixed_estimator();

        if let Some(new_est) = now_fixed_est {
            self.measurements.clear();
            self.lane_items.clear();
            self.dirty_from = 0;
            if was_fixed_single {
                let prev_est = prev_fixed_est.expect("was fixed single");
                self.fixed_deltas.handle_resize_count(
                    prev_count,
                    new_count,
                    prev_est,
                    &mut self.measured_sizes,
                );
                if new_est != prev_est {
                    self.fixed_deltas.flush_into(&mut self.measured_sizes);
                    self.fixed_deltas.rebuild_from_map(
                        new_count,
                        new_est,
                        &mut self.measured_sizes,
                    );
                }
            } else {
                self.fixed_deltas
                    .rebuild_from_map(new_count, new_est, &mut self.measured_sizes);
            }
        } else {
            if was_fixed_single {
                self.fixed_deltas.flush_into(&mut self.measured_sizes);
            }
            if new_count < prev_count {
                if !self.measured_sizes.is_empty() {
                    self.measured_sizes.retain(|&idx, _| idx < new_count);
                }
                self.measurements.truncate(new_count);
                self.dirty_from = self.dirty_from.min(new_count);
            }
            if layout_changed {
                self.dirty_from = 0;
            } else if new_count > prev_count {
                self.dirty_from = self.dirty_from.min(prev_count);
            }
        }

        self.clamp_scroll_offset();
        Ok(())
    }

    /// Updates total item count, preserving cached measurements for the unaffected prefix.
    pub fn set_count(&mut self, count: usize) {
        let prev = self.options.count;
        if count == prev {
            return;
        }
        self.options.count = count;
        if let Some(est) = self.fixed_estimator() {
            self.fixed_deltas
                .handle_resize_count(prev, count, est, &mut self.measured_sizes);
            if count < prev {
                self.clamp_scroll_offset();
            }
            return;
        }
        if count < prev {
            if !self.measured_sizes.is_empty() {
                self.measured_sizes.retain(|&idx, _| idx < count);
            }
            self.measurements.truncate(count);
            self.dirty_from = self.dirty_from.min(count);
            self.clamp_scroll_offset();
        } else {
            self.dirty_from = self.dirty_from.min(prev);
        }
    }

    /// Updates the visible scroll-container dimension along the active axis.
    pub fn set_viewport_size(&mut self, size: f32) -> Result<(), VirtualError> {
        if !size.is_finite() || size < 0.0 {
            return Err(VirtualError::InvalidViewportSize { size });
        }
        self.viewport_size = size;
        self.options.viewport_size = size;
        self.clamp_scroll_offset();
        Ok(())
    }

    /// Updates the current scroll offset, clamping to `[0, max_offset]` and tracking travel direction.
    pub fn set_scroll_offset(&mut self, offset: f32) -> Result<(), VirtualError> {
        if !offset.is_finite() {
            return Err(VirtualError::InvalidOffset { offset });
        }
        let max_offset = self.max_scroll_offset();
        let clamped = offset.clamp(0.0, max_offset);
        self.apply_clamped_scroll_offset(clamped);
        Ok(())
    }

    /// Clears all measured overrides and resets the incremental measurement cache.
    pub fn measure(&mut self) {
        self.measured_sizes.clear();
        self.fixed_deltas = FixedDeltaStorage::Empty;
        self.measurements.clear();
        for lane in &mut self.lane_items {
            lane.clear();
        }
        self.dirty_from = 0;
        self.clamp_scroll_offset();
    }

    /// Seeds a batch of initial measured item sizes without triggering intermediate O(N) layout
    /// recomputations or scroll-offset adjustments.
    pub(crate) fn seed_measured_sizes(&mut self, sizes: impl IntoIterator<Item = (usize, f32)>) {
        let count = self.options.count;
        if let Some(est) = self.fixed_estimator() {
            let mut iter = sizes.into_iter();
            if matches!(self.fixed_deltas, FixedDeltaStorage::Empty) {
                let (_, upper) = iter.size_hint();
                let mut entries: Vec<SparseEntry> =
                    Vec::with_capacity(upper.map_or(0, |u| u.min(SPARSE_DELTA_THRESHOLD)));
                let mut total_delta = 0.0;
                let est_f64 = f64::from(est);
                let mut overflow: Option<(usize, f32)> = None;

                for (index, size) in &mut iter {
                    if index >= count || !size.is_finite() || size <= 0.0 {
                        continue;
                    }
                    if entries.last().is_none_or(|last| last.index < index)
                        && entries.len() < SPARSE_DELTA_THRESHOLD
                    {
                        let delta = f64::from(size) - est_f64;
                        entries.push(SparseEntry {
                            index,
                            size,
                            delta,
                            prefix_before: total_delta,
                        });
                        total_delta += delta;
                    } else {
                        overflow = Some((index, size));
                        break;
                    }
                }

                if !entries.is_empty() {
                    self.fixed_deltas = FixedDeltaStorage::Sparse {
                        entries,
                        total_delta,
                    };
                }
                if let Some((index, size)) = overflow {
                    self.fixed_deltas.record_measurement(
                        count,
                        est,
                        index,
                        size,
                        &mut self.measured_sizes,
                    );
                    for (index, size) in iter {
                        if index < count && size.is_finite() && size > 0.0 {
                            self.fixed_deltas.record_measurement(
                                count,
                                est,
                                index,
                                size,
                                &mut self.measured_sizes,
                            );
                        }
                    }
                }
                return;
            }
            for (index, size) in iter {
                if index < count && size.is_finite() && size > 0.0 {
                    self.fixed_deltas.record_measurement(
                        count,
                        est,
                        index,
                        size,
                        &mut self.measured_sizes,
                    );
                }
            }
            return;
        }

        let mut min_dirty: Option<usize> = None;
        for (index, size) in sizes {
            if index < count && size.is_finite() && size > 0.0 {
                self.measured_sizes.insert(index, size);
                min_dirty = Some(min_dirty.map_or(index, |cur| cur.min(index)));
            }
        }
        if let Some(idx) = min_dirty {
            self.dirty_from = self.dirty_from.min(idx);
        }
    }

    /// Returns the total scrollable size of all virtual items plus start/end padding.
    pub fn get_total_size(&mut self) -> f32 {
        let count = self.options.count;
        if count == 0 {
            return (self.options.padding_start + self.options.padding_end).max(0.0);
        }
        if let Some(est) = self.fixed_estimator() {
            let stride = f64::from(est) + f64::from(self.options.gap);
            let content_end = f64::from(self.options.padding_start)
                + ((count - 1) as f64) * stride
                + f64::from(est)
                + self.fixed_deltas.total_delta()
                + f64::from(self.options.padding_end);
            return (content_end as f32).max(0.0);
        }

        self.ensure_measurements();
        let end = self.measurements[count - 1].prefix_max_end;
        (end - self.options.scroll_margin + self.options.padding_end).max(0.0)
    }

    /// Computes the currently visible index range in O(log N) (or O(1) for uniform single-lane lists).
    pub fn range(&mut self) -> Option<VirtualRange> {
        let count = self.options.count;
        if !self.options.enabled || count == 0 || self.viewport_size <= 0.0 {
            return None;
        }

        let scroll_start = self.scroll_offset;
        let scroll_end = self.scroll_offset + self.viewport_size;

        let (start_index, end_index) = if let Some(est) = self.fixed_estimator() {
            let base =
                f64::from(self.options.padding_start) + f64::from(self.options.scroll_margin);
            let stride = f64::from(est) + f64::from(self.options.gap);
            self.fixed_deltas
                .range(count, base, stride, est, scroll_start, scroll_end)?
        } else if self.options.lanes > 1 {
            self.ensure_measurements();
            self.calculate_multi_lane_bounds(scroll_start, scroll_end)?
        } else {
            self.ensure_measurements();
            let start_index = self.measurements.partition_point(|m| {
                m.prefix_max_end < scroll_start
                    || (m.prefix_max_end == scroll_start && m.start < scroll_start)
            });
            let end_exclusive = self.measurements.partition_point(|m| m.start < scroll_end);
            if end_exclusive == 0 || start_index >= end_exclusive {
                return None;
            }
            (start_index, end_exclusive - 1)
        };

        Some(VirtualRange {
            start_index,
            end_index,
            overscan: self.options.overscan,
            count,
        })
    }

    /// Returns the positioned [`VirtualItem`] list for all visible + overscan items.
    ///
    /// For multi-lane masonry layouts (`lanes > 1`), each lane is windowed independently in
    /// O(lanes * log(N / lanes)) so tall items in one lane never drag dead offscreen items
    /// from shorter lanes into the active window.
    pub fn get_virtual_items(&mut self) -> Vec<VirtualItem> {
        let Some(range) = self.range() else {
            return Vec::new();
        };

        if self.options.lanes == 1 && is_default_range_extractor(&self.options.range_extractor) {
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
                return Vec::new();
            }

            let mut items = Vec::with_capacity(end - start + 1);
            if let Some(est) = self.fixed_estimator()
                && let FixedDeltaStorage::Sparse {
                    entries,
                    total_delta,
                } = &self.fixed_deltas
            {
                let base =
                    f64::from(self.options.padding_start) + f64::from(self.options.scroll_margin);
                let stride = f64::from(est) + f64::from(self.options.gap);
                let mut cursor = entries.partition_point(|e| e.index < start);
                for index in start..=end {
                    while cursor < entries.len() && entries[cursor].index < index {
                        cursor += 1;
                    }
                    let (prefix, size) = if cursor < entries.len() && entries[cursor].index == index
                    {
                        (entries[cursor].prefix_before, entries[cursor].size)
                    } else if cursor < entries.len() {
                        (entries[cursor].prefix_before, est)
                    } else {
                        (*total_delta, est)
                    };
                    let item_start = base + (index as f64) * stride + prefix;
                    let item_end = item_start + f64::from(size);
                    items.push(VirtualItem {
                        index,
                        key: self.options.key_extractor.key_for(index),
                        start: item_start as f32,
                        end: item_end as f32,
                        size,
                        lane: 0,
                    });
                }
                return items;
            }

            for index in start..=end {
                items.push(self.item_at_unchecked(index));
            }
            return items;
        }

        let indices = if self.options.lanes > 1 {
            self.collect_multi_lane_indices(range)
        } else {
            self.options.range_extractor.extract(range)
        };

        if indices.is_empty() {
            return Vec::new();
        }
        let count = self.options.count;
        let mut items = Vec::with_capacity(indices.len());
        for index in indices {
            if index < count {
                items.push(self.item_at_unchecked(index));
            }
        }
        items
    }

    pub(crate) fn visible_flow_indices(&mut self) -> Vec<usize> {
        let Some(range) = self.range() else {
            return Vec::new();
        };
        if self.options.lanes > 1 {
            self.collect_multi_lane_indices(range)
        } else if is_default_range_extractor(&self.options.range_extractor) {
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
                Vec::new()
            } else {
                (start..=end).collect()
            }
        } else {
            self.options.range_extractor.extract(range)
        }
    }

    /// Returns the computed position and size of a single item by index.
    pub fn measurement_at(&mut self, index: usize) -> Result<VirtualItem, VirtualError> {
        let count = self.options.count;
        if index >= count {
            return Err(VirtualError::IndexOutOfBounds { index, count });
        }
        if self.fixed_estimator().is_none() {
            self.ensure_measurements();
        }
        Ok(self.item_at_unchecked(index))
    }

    /// Records a dynamically measured item size, invalidates downstream offsets incrementally from
    /// `index`, and adjusts `scroll_offset` when an item before the viewport resizes.
    pub fn measure_element(
        &mut self,
        index: usize,
        size: f32,
    ) -> Result<Option<ScrollAdjustment>, VirtualError> {
        let count = self.options.count;
        if index >= count {
            return Err(VirtualError::IndexOutOfBounds { index, count });
        }
        if !size.is_finite() || size < 0.0 {
            return Err(VirtualError::InvalidSize { size });
        }

        if let Some(est) = self.fixed_estimator() {
            let (previous_start, _, previous_size, _) = self.item_geometry_at(index);
            let size_delta = size - previous_size;
            self.fixed_deltas
                .record_measurement(count, est, index, size, &mut self.measured_sizes);
            if size_delta == 0.0 {
                return Ok(None);
            }
            return Ok(self.apply_measure_scroll_adjustment(index, previous_start, size_delta));
        }

        self.ensure_measurements();
        let (previous_start, _, previous_size, _) = self.item_geometry_at(index);
        let size_delta = size - previous_size;
        if size_delta == 0.0 {
            self.measured_sizes.insert(index, size);
            return Ok(None);
        }

        self.measured_sizes.insert(index, size);
        if self.measurements.len() >= index {
            self.dirty_from = self.dirty_from.min(index);
        } else {
            self.dirty_from = 0;
        }

        Ok(self.apply_measure_scroll_adjustment(index, previous_start, size_delta))
    }

    fn apply_measure_scroll_adjustment(
        &mut self,
        index: usize,
        previous_start: f32,
        size_delta: f32,
    ) -> Option<ScrollAdjustment> {
        let should_adjust = self
            .options
            .should_adjust_scroll_position_on_item_size_change
            && previous_start < self.scroll_offset;

        if !should_adjust {
            self.clamp_scroll_offset();
            return None;
        }

        let previous_offset = self.scroll_offset;
        let max_offset = self.max_scroll_offset();
        let new_offset = (previous_offset + size_delta).clamp(0.0, max_offset);
        self.scroll_offset = new_offset;

        Some(ScrollAdjustment {
            index,
            delta: new_offset - previous_offset,
            size_delta,
            previous_offset,
            new_offset,
        })
    }

    /// Computes the target scroll offset for `index` under `align` without mutating scroll state.
    pub fn get_offset_for_index(
        &mut self,
        index: usize,
        align: ScrollAlignment,
    ) -> Result<(f32, ScrollAlignment), VirtualError> {
        let count = self.options.count;
        if index >= count {
            return Err(VirtualError::IndexOutOfBounds { index, count });
        }
        if self.fixed_estimator().is_none() {
            self.ensure_measurements();
        }
        let (item_start, item_end, item_size, _) = self.item_geometry_at(index);
        let viewport = self.viewport_size;
        let current = self.scroll_offset;

        let resolved = match align {
            ScrollAlignment::Auto => {
                let starts_before = item_start < current;
                let ends_after = item_end > current + viewport;
                if (starts_before && ends_after) || (!starts_before && !ends_after) {
                    return Ok((current, ScrollAlignment::Auto));
                }
                if starts_before {
                    ResolvedAlignment::Start
                } else {
                    ResolvedAlignment::End
                }
            }
            ScrollAlignment::Start => ResolvedAlignment::Start,
            ScrollAlignment::Center => ResolvedAlignment::Center,
            ScrollAlignment::End => ResolvedAlignment::End,
        };

        let raw_offset = match resolved {
            ResolvedAlignment::Start => item_start - self.options.padding_start,
            ResolvedAlignment::Center => item_start + item_size * 0.5 - viewport * 0.5,
            ResolvedAlignment::End => item_end - viewport + self.options.padding_end,
        };

        let max_offset = self.max_scroll_offset();
        Ok((raw_offset.clamp(0.0, max_offset), resolved.into()))
    }

    /// Scrolls programmatically to `index`, updating `scroll_offset` and returning the resolved target.
    pub fn scroll_to_index(
        &mut self,
        index: usize,
        opts: ScrollToOptions,
    ) -> Result<ScrollTarget, VirtualError> {
        let (offset, align) = self.get_offset_for_index(index, opts.align)?;
        self.apply_clamped_scroll_offset(offset);
        Ok(ScrollTarget {
            offset,
            align,
            behavior: opts.behavior,
        })
    }

    /// Scrolls programmatically to `offset`, clamping to `[0, max_offset]` and applying `opts.align`.
    pub fn scroll_to_offset(&mut self, offset: f32, opts: ScrollToOptions) -> ScrollTarget {
        let max_offset = self.max_scroll_offset();
        let viewport = self.viewport_size;
        let aligned = if offset.is_nan() {
            0.0
        } else {
            match opts.align {
                ScrollAlignment::Auto | ScrollAlignment::Start => offset,
                ScrollAlignment::Center => offset - viewport * 0.5,
                ScrollAlignment::End => offset - viewport,
            }
        };
        let clamped = aligned.clamp(0.0, max_offset);
        self.apply_clamped_scroll_offset(clamped);
        ScrollTarget {
            offset: clamped,
            align: opts.align,
            behavior: opts.behavior,
        }
    }

    fn max_scroll_offset(&mut self) -> f32 {
        let total = self.get_total_size();
        (total + self.options.scroll_margin - self.viewport_size).max(0.0)
    }

    fn clamp_scroll_offset(&mut self) {
        let max_offset = self.max_scroll_offset();
        if self.scroll_offset > max_offset {
            self.scroll_offset = max_offset;
        }
    }

    fn apply_clamped_scroll_offset(&mut self, clamped: f32) {
        if clamped > self.scroll_offset {
            self.scroll_direction = Some(ScrollDirection::Forward);
        } else if clamped < self.scroll_offset {
            self.scroll_direction = Some(ScrollDirection::Backward);
        }
        self.scroll_offset = clamped;
    }

    #[inline]
    fn fixed_estimator(&self) -> Option<f32> {
        if self.options.lanes != 1 {
            return None;
        }
        match self.options.estimate_size {
            SizeEstimator::Fixed(size) => Some(size),
            SizeEstimator::Dynamic(_) => None,
        }
    }

    fn lane_visible_slice(
        &self,
        lane_indices: &[usize],
        scroll_start: f32,
        scroll_end: f32,
    ) -> Option<(usize, usize)> {
        if lane_indices.is_empty() {
            return None;
        }
        let start_pos = lane_indices.partition_point(|&idx| {
            let m = self.measurements[idx];
            m.end < scroll_start || (m.end == scroll_start && m.start < scroll_start)
        });
        let end_exclusive =
            lane_indices.partition_point(|&idx| self.measurements[idx].start < scroll_end);
        if end_exclusive == 0 || start_pos >= end_exclusive {
            return None;
        }
        Some((start_pos, end_exclusive - 1))
    }

    fn calculate_multi_lane_bounds(
        &self,
        scroll_start: f32,
        scroll_end: f32,
    ) -> Option<(usize, usize)> {
        let mut min_idx = usize::MAX;
        let mut max_idx = 0usize;
        let mut found = false;

        for lane_indices in &self.lane_items {
            if let Some((start_pos, end_pos)) =
                self.lane_visible_slice(lane_indices, scroll_start, scroll_end)
            {
                min_idx = min_idx.min(lane_indices[start_pos]);
                max_idx = max_idx.max(lane_indices[end_pos]);
                found = true;
            }
        }

        found.then_some((min_idx, max_idx))
    }

    fn collect_multi_lane_indices(&self, range: VirtualRange) -> Vec<usize> {
        let scroll_start = self.scroll_offset;
        let scroll_end = self.scroll_offset + self.viewport_size;
        let overscan = self.options.overscan;

        let mut total_selected = 0usize;
        let mut stack_slices = [(0usize, 0usize); STACK_LANE_CAP];
        let mut heap_slices = Vec::new();
        let lane_slices: &mut [(usize, usize)] = if self.lane_items.len() <= STACK_LANE_CAP {
            &mut stack_slices[..self.lane_items.len()]
        } else {
            heap_slices.resize(self.lane_items.len(), (0, 0));
            &mut heap_slices
        };

        for (i, lane_indices) in self.lane_items.iter().enumerate() {
            if let Some((start_pos, end_pos)) =
                self.lane_visible_slice(lane_indices, scroll_start, scroll_end)
            {
                let lo = start_pos.saturating_sub(overscan);
                let hi = (end_pos + overscan).min(lane_indices.len() - 1);
                let slice_end = hi + 1;
                lane_slices[i] = (lo, slice_end);
                total_selected += slice_end - lo;
            }
        }

        let mut selected: Vec<usize> = Vec::with_capacity(total_selected);
        for (lane_indices, &(lo, slice_end)) in self.lane_items.iter().zip(lane_slices.iter()) {
            if lo < slice_end {
                selected.extend_from_slice(&lane_indices[lo..slice_end]);
            }
        }

        if !is_default_range_extractor(&self.options.range_extractor) {
            // Preserve any extra indices pinned by a custom RangeExtractor (such as sticky headers)
            // outside the contiguous default overscan span.
            let default_lo = range.start_index.saturating_sub(range.overscan);
            let default_hi = (range.end_index + range.overscan).min(range.count.saturating_sub(1));
            for idx in self.options.range_extractor.extract(range) {
                if idx < default_lo || idx > default_hi {
                    selected.push(idx);
                }
            }
        }

        selected.sort_unstable();
        selected.dedup();
        selected
    }

    fn ensure_measurements(&mut self) {
        fn select_shortest_lane(
            lane_ends: &[f64],
            lane_has_item: &[bool],
            gap: f64,
        ) -> (usize, f64) {
            let mut best_lane = 0;
            let mut best_start = if lane_has_item[0] {
                lane_ends[0] + gap
            } else {
                lane_ends[0]
            };

            for lane in 1..lane_ends.len() {
                let candidate = if lane_has_item[lane] {
                    lane_ends[lane] + gap
                } else {
                    lane_ends[lane]
                };
                if candidate < best_start {
                    best_start = candidate;
                    best_lane = lane;
                }
            }

            (best_lane, best_start)
        }

        let count = self.options.count;
        let lanes = self.options.lanes;
        if count == 0 {
            self.measurements.clear();
            if lanes > 1 {
                if self.lane_items.len() == lanes {
                    for lane in &mut self.lane_items {
                        lane.clear();
                    }
                } else {
                    self.lane_items = vec![Vec::new(); lanes];
                }
            } else {
                self.lane_items.clear();
            }
            self.dirty_from = 0;
            return;
        }
        if self.dirty_from >= count
            && self.measurements.len() == count
            && (lanes == 1 || self.lane_items.len() == lanes)
        {
            return;
        }

        let start_idx = self.dirty_from.min(self.measurements.len());
        self.measurements.truncate(start_idx);
        self.measurements.reserve(count - start_idx);

        if lanes == 1 {
            self.lane_items.clear();
        } else if self.lane_items.len() != lanes || start_idx == 0 {
            if self.lane_items.len() == lanes {
                for lane in &mut self.lane_items {
                    lane.clear();
                }
            } else {
                self.lane_items = vec![Vec::new(); lanes];
            }
            for (idx, m) in self.measurements.iter().enumerate() {
                self.lane_items[m.lane].push(idx);
            }
        } else {
            for lane_vec in &mut self.lane_items {
                let keep = lane_vec.partition_point(|&idx| idx < start_idx);
                lane_vec.truncate(keep);
            }
        }

        let gap = f64::from(self.options.gap);
        let base = f64::from(self.options.padding_start) + f64::from(self.options.scroll_margin);

        let mut stack_ends = [base; STACK_LANE_CAP];
        let mut stack_has = [false; STACK_LANE_CAP];
        let mut heap_ends = Vec::new();
        let mut heap_has = Vec::new();
        let (lane_ends, lane_has_item): (&mut [f64], &mut [bool]) = if lanes <= STACK_LANE_CAP {
            (&mut stack_ends[..lanes], &mut stack_has[..lanes])
        } else {
            heap_ends.resize(lanes, base);
            heap_has.resize(lanes, false);
            (&mut heap_ends, &mut heap_has)
        };

        if start_idx > 0 {
            let mut remaining = lanes;
            for m in self.measurements[..start_idx].iter().rev() {
                if !lane_has_item[m.lane] {
                    lane_has_item[m.lane] = true;
                    lane_ends[m.lane] = f64::from(m.end);
                    remaining -= 1;
                    if remaining == 0 {
                        break;
                    }
                }
            }
        }

        let mut running_max_end = if start_idx > 0 {
            f64::from(self.measurements[start_idx - 1].prefix_max_end)
        } else {
            base
        };

        for idx in start_idx..count {
            let (lane, start) = select_shortest_lane(lane_ends, lane_has_item, gap);
            let size = self
                .measured_sizes
                .get(&idx)
                .copied()
                .unwrap_or_else(|| self.options.estimate_size.estimate(idx));
            let end = start + f64::from(size);
            lane_ends[lane] = end;
            lane_has_item[lane] = true;
            if end > running_max_end {
                running_max_end = end;
            }
            self.measurements.push(CachedMeasurement {
                start: start as f32,
                end: end as f32,
                size,
                lane,
                prefix_max_end: running_max_end as f32,
            });
            if lanes > 1 {
                self.lane_items[lane].push(idx);
            }
        }

        self.dirty_from = count;
    }

    pub(crate) fn item_geometry_at(&mut self, index: usize) -> (f32, f32, f32, usize) {
        if self.fixed_estimator().is_none() {
            self.ensure_measurements();
        }
        self.item_geometry_ready(index)
    }

    fn item_geometry_ready(&self, index: usize) -> (f32, f32, f32, usize) {
        if let Some(est) = self.fixed_estimator() {
            let base =
                f64::from(self.options.padding_start) + f64::from(self.options.scroll_margin);
            let stride = f64::from(est) + f64::from(self.options.gap);
            let (start, end, size) =
                self.fixed_deltas
                    .item_geometry(index, base, stride, est, &self.measured_sizes);
            return (start, end, size, 0);
        }

        let m = self.measurements[index];
        (m.start, m.end, m.size, m.lane)
    }

    fn item_at_unchecked(&self, index: usize) -> VirtualItem {
        let key = self.options.key_extractor.key_for(index);
        let (start, end, size, lane) = self.item_geometry_ready(index);
        VirtualItem {
            index,
            key,
            start,
            end,
            size,
            lane,
        }
    }
}
