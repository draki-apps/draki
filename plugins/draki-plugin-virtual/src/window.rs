//! Pure-Rust stateless windowed layout helper backed by [`crate::Virtualizer`].
//!
//! Always compiled with zero GUI dependencies so Iced, GPUI, Web, and custom renderers share
//! identical window slicing, spacer geometry, multi-lane partitioning, and sticky-item rules.

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::options::{SizeEstimator, VirtualItem, VirtualizerOptions};
use crate::range::StickyRangeExtractor;
use crate::virtualizer::Virtualizer;

/// Fallback viewport dimension used when [`VirtualWindowConfig::viewport_size`] is `<= 0` or non-finite.
pub const DEFAULT_VIEWPORT_SIZE: f32 = 600.0;

/// Fallback item dimension used when [`VirtualWindowConfig::estimate_size`] is `<= 0` or non-finite.
pub const DEFAULT_ESTIMATE_SIZE: f32 = 40.0;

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

/// Computes the visible item slice, total scrollable extent, per-lane buckets, and leading/trailing
/// spacers directly via [`Virtualizer`].
pub fn compute_virtual_window(cfg: &VirtualWindowConfig) -> VirtualWindowSlice {
    let lanes = cfg.lanes.max(1);
    let padding_start = sanitize_non_negative(cfg.padding_start);
    let padding_end = sanitize_non_negative(cfg.padding_end);
    let gap = sanitize_non_negative(cfg.gap);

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

    let estimate_size = sanitize_positive_or(cfg.estimate_size, DEFAULT_ESTIMATE_SIZE);
    let viewport_size = sanitize_positive_or(cfg.viewport_size, DEFAULT_VIEWPORT_SIZE);
    let requested_offset = sanitize_scroll_offset(cfg.scroll_offset);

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
    let _ = virtualizer.set_scroll_offset(requested_offset);

    let total_size = virtualizer.get_total_size();
    let flow_items = virtualizer.get_virtual_items();

    let (items, sticky_items) = if cfg.sticky_indices.is_empty() {
        (flow_items.clone(), Vec::new())
    } else {
        virtualizer.set_range_extractor(Arc::new(StickyRangeExtractor::new(
            cfg.sticky_indices.iter().copied(),
        )));
        let with_sticky = virtualizer.get_virtual_items();
        let flow_indices: HashSet<usize> = flow_items.iter().map(|item| item.index).collect();
        let first_flow_index = flow_items.first().map_or(usize::MAX, |item| item.index);

        let pinned: Vec<VirtualItem> = with_sticky
            .iter()
            .filter(|item| !flow_indices.contains(&item.index) && item.index < first_flow_index)
            .cloned()
            .collect();

        // Keep `items` strictly equal to the sorted union of `sticky_items` and `flow_items`
        // so future sticky headers below the viewport are not prematurely mounted.
        let mut combined = Vec::with_capacity(pinned.len() + flow_items.len());
        combined.extend(pinned.iter().cloned());
        combined.extend(flow_items.iter().cloned());
        combined.sort_by_key(|item| item.index);
        (combined, pinned)
    };

    let lane_slices = build_lane_slices(lanes, &flow_items, total_size);
    let (leading_spacer, trailing_spacer) = compute_window_spacers(&flow_items, total_size);

    VirtualWindowSlice {
        items,
        total_size,
        leading_spacer,
        trailing_spacer,
        sticky_items,
        lanes: lane_slices,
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
    flow_items: &[VirtualItem],
    total_size: f32,
) -> Vec<VirtualLaneSlice> {
    let mut buckets: Vec<Vec<VirtualItem>> = vec![Vec::new(); lanes];
    for item in flow_items {
        if let Some(bucket) = buckets.get_mut(item.lane) {
            bucket.push(item.clone());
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
