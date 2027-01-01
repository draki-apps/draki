//! Visible range extraction strategies modeled after TanStack Virtual's `rangeExtractor`.

use std::sync::{Arc, LazyLock};

use serde::{Deserialize, Serialize};

/// Visible index bounds and overscan parameters passed to a [`RangeExtractor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualRange {
    pub start_index: usize,
    pub end_index: usize,
    pub overscan: usize,
    pub count: usize,
}

/// Strategy transforming a visible [`VirtualRange`] into the sorted list of item indices to render.
pub trait RangeExtractor: Send + Sync {
    fn extract(&self, range: VirtualRange) -> Vec<usize>;
}

/// Standard overscanned range extractor matching TanStack Virtual's `defaultRangeExtractor`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultRangeExtractor;

static DEFAULT_RANGE_EXTRACTOR: LazyLock<Arc<dyn RangeExtractor>> =
    LazyLock::new(|| Arc::new(DefaultRangeExtractor));

pub(crate) fn default_range_extractor_arc() -> Arc<dyn RangeExtractor> {
    Arc::clone(&DEFAULT_RANGE_EXTRACTOR)
}

pub(crate) fn is_default_range_extractor(extractor: &Arc<dyn RangeExtractor>) -> bool {
    Arc::ptr_eq(extractor, &DEFAULT_RANGE_EXTRACTOR)
}

impl RangeExtractor for DefaultRangeExtractor {
    fn extract(&self, range: VirtualRange) -> Vec<usize> {
        if range.count == 0 {
            return Vec::new();
        }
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
        (start..=end).collect()
    }
}

/// Range extractor that keeps pinned sticky header indices mounted alongside the overscanned window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StickyRangeExtractor {
    sticky_indices: Vec<usize>,
    active_only: bool,
}

impl StickyRangeExtractor {
    /// Always includes every valid (`< count`) sticky index in addition to the overscanned range.
    pub fn new(sticky_indices: impl IntoIterator<Item = usize>) -> Self {
        Self::build(sticky_indices, false)
    }

    /// Includes only the currently active sticky section header (largest sticky index `<= start_index`).
    pub fn active_only(sticky_indices: impl IntoIterator<Item = usize>) -> Self {
        Self::build(sticky_indices, true)
    }

    fn build(sticky_indices: impl IntoIterator<Item = usize>, active_only: bool) -> Self {
        let mut sorted: Vec<usize> = sticky_indices.into_iter().collect();
        sorted.sort_unstable();
        sorted.dedup();
        Self {
            sticky_indices: sorted,
            active_only,
        }
    }

    pub fn sticky_indices(&self) -> &[usize] {
        &self.sticky_indices
    }

    pub fn is_active_only(&self) -> bool {
        self.active_only
    }
}

impl RangeExtractor for StickyRangeExtractor {
    fn extract(&self, range: VirtualRange) -> Vec<usize> {
        if range.count == 0 {
            return Vec::new();
        }
        let mut indices = DefaultRangeExtractor.extract(range);
        if self.active_only {
            let active = self
                .sticky_indices
                .iter()
                .copied()
                .rev()
                .find(|&idx| idx <= range.start_index && idx < range.count);
            if let Some(idx) = active {
                indices.push(idx);
            }
        } else {
            for &idx in &self.sticky_indices {
                if idx < range.count {
                    indices.push(idx);
                }
            }
        }
        indices.sort_unstable();
        indices.dedup();
        indices
    }
}
