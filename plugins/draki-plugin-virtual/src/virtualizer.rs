//! Pure-Rust headless virtualizer engine with O(log N) range calculation and multi-lane masonry.

use std::collections::HashMap;
use std::sync::Arc;

use crate::error::VirtualError;
use crate::options::{
    ScrollAdjustment, ScrollAlignment, ScrollDirection, ScrollTarget, ScrollToOptions,
    SizeEstimator, VirtualItem, VirtualizerOptions,
};
use crate::range::{RangeExtractor, VirtualRange};

#[derive(Debug, Clone, Copy)]
struct CachedMeasurement {
    start: f32,
    end: f32,
    size: f32,
    lane: usize,
    prefix_max_end: f32,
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
        let lanes = options.lanes;
        Ok(Self {
            options,
            measured_sizes: HashMap::new(),
            measurements: Vec::new(),
            lane_items: vec![Vec::new(); lanes],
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
        let layout_changed = self.options.lanes != options.lanes
            || self.options.padding_start != options.padding_start
            || self.options.scroll_margin != options.scroll_margin
            || self.options.gap != options.gap
            || !estimators_same_fixed(&self.options.estimate_size, &options.estimate_size);

        self.viewport_size = options.viewport_size;
        self.options = options;

        if self.options.count < prev_count {
            let new_count = self.options.count;
            self.measured_sizes.retain(|&idx, _| idx < new_count);
            self.measurements.truncate(new_count);
            self.dirty_from = self.dirty_from.min(new_count);
        }

        if layout_changed {
            self.dirty_from = 0;
        } else if self.options.count > prev_count {
            self.dirty_from = self.dirty_from.min(prev_count);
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
        if count < prev {
            self.measured_sizes.retain(|&idx, _| idx < count);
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
        if let Some(fixed_size) = self.fixed_fast_path_size() {
            let stride = f64::from(fixed_size) + f64::from(self.options.gap);
            let content_end = f64::from(self.options.padding_start)
                + ((count - 1) as f64) * stride
                + f64::from(fixed_size)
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

        let (start_index, end_index) = if let Some(fixed_size) = self.fixed_fast_path_size() {
            self.calculate_fixed_range(fixed_size, scroll_start, scroll_end)?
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

    /// Returns the computed position and size of a single item by index.
    pub fn measurement_at(&mut self, index: usize) -> Result<VirtualItem, VirtualError> {
        let count = self.options.count;
        if index >= count {
            return Err(VirtualError::IndexOutOfBounds { index, count });
        }
        if self.fixed_fast_path_size().is_none() {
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

        let previous = self.measurement_at(index)?;
        let size_delta = size - previous.size;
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

        let should_adjust = self
            .options
            .should_adjust_scroll_position_on_item_size_change
            && previous.start < self.scroll_offset;

        if !should_adjust {
            self.clamp_scroll_offset();
            return Ok(None);
        }

        let previous_offset = self.scroll_offset;
        let max_offset = self.max_scroll_offset();
        let new_offset = (previous_offset + size_delta).clamp(0.0, max_offset);
        self.scroll_offset = new_offset;

        Ok(Some(ScrollAdjustment {
            index,
            delta: new_offset - previous_offset,
            size_delta,
            previous_offset,
            new_offset,
        }))
    }

    /// Computes the target scroll offset for `index` under `align` without mutating scroll state.
    pub fn get_offset_for_index(
        &mut self,
        index: usize,
        align: ScrollAlignment,
    ) -> Result<(f32, ScrollAlignment), VirtualError> {
        let item = self.measurement_at(index)?;
        let viewport = self.viewport_size;
        let current = self.scroll_offset;

        let resolved = match align {
            ScrollAlignment::Auto => {
                let starts_before = item.start < current;
                let ends_after = item.end > current + viewport;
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
            ResolvedAlignment::Start => item.start - self.options.padding_start,
            ResolvedAlignment::Center => item.start + item.size * 0.5 - viewport * 0.5,
            ResolvedAlignment::End => item.end - viewport + self.options.padding_end,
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

    fn fixed_fast_path_size(&self) -> Option<f32> {
        if self.options.lanes != 1 || !self.measured_sizes.is_empty() {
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

        let mut selected: Vec<usize> = Vec::new();
        for lane_indices in &self.lane_items {
            if let Some((start_pos, end_pos)) =
                self.lane_visible_slice(lane_indices, scroll_start, scroll_end)
            {
                let lo = start_pos.saturating_sub(overscan);
                let hi = (end_pos + overscan).min(lane_indices.len() - 1);
                selected.extend_from_slice(&lane_indices[lo..=hi]);
            }
        }

        // Preserve any extra indices pinned by a custom RangeExtractor (such as sticky headers)
        // outside the contiguous default overscan span.
        let default_lo = range.start_index.saturating_sub(range.overscan);
        let default_hi = (range.end_index + range.overscan).min(range.count.saturating_sub(1));
        for idx in self.options.range_extractor.extract(range) {
            if idx < default_lo || idx > default_hi {
                selected.push(idx);
            }
        }

        selected.sort_unstable();
        selected.dedup();
        selected
    }

    fn calculate_fixed_range(
        &self,
        size: f32,
        scroll_start: f32,
        scroll_end: f32,
    ) -> Option<(usize, usize)> {
        let count = self.options.count;
        let base = f64::from(self.options.padding_start) + f64::from(self.options.scroll_margin);
        let size_f64 = f64::from(size);
        let stride = size_f64 + f64::from(self.options.gap);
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
            let approx = ((s_start - base - size_f64).max(0.0) / stride).floor() as usize;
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
            let approx = ((s_end - base) / stride).ceil() as usize;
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
            self.lane_items = vec![Vec::new(); lanes];
            self.dirty_from = 0;
            return;
        }
        if self.dirty_from >= count
            && self.measurements.len() == count
            && self.lane_items.len() == lanes
        {
            return;
        }

        let start_idx = self.dirty_from.min(self.measurements.len());
        self.measurements.truncate(start_idx);
        self.measurements.reserve(count - start_idx);

        if self.lane_items.len() != lanes || start_idx == 0 {
            self.lane_items = vec![Vec::new(); lanes];
            for (idx, m) in self.measurements.iter().enumerate() {
                self.lane_items[m.lane].push(idx);
            }
        } else if lanes > 1 {
            for lane_vec in &mut self.lane_items {
                let keep = lane_vec.partition_point(|&idx| idx < start_idx);
                lane_vec.truncate(keep);
            }
        }

        let gap = f64::from(self.options.gap);
        let base = f64::from(self.options.padding_start) + f64::from(self.options.scroll_margin);

        let mut lane_ends = vec![base; lanes];
        let mut lane_has_item = vec![false; lanes];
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
            let (lane, start) = select_shortest_lane(&lane_ends, &lane_has_item, gap);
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

    fn item_at_unchecked(&self, index: usize) -> VirtualItem {
        let key = self.options.key_extractor.key_for(index);
        if let Some(size) = self.fixed_fast_path_size() {
            let base =
                f64::from(self.options.padding_start) + f64::from(self.options.scroll_margin);
            let stride = f64::from(size) + f64::from(self.options.gap);
            let start = base + (index as f64) * stride;
            let end = start + f64::from(size);
            return VirtualItem {
                index,
                key,
                start: start as f32,
                end: end as f32,
                size,
                lane: 0,
            };
        }

        let m = self.measurements[index];
        VirtualItem {
            index,
            key,
            start: m.start,
            end: m.end,
            size: m.size,
            lane: m.lane,
        }
    }
}
