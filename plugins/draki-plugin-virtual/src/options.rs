//! Configuration types, scroll alignment models, and virtual item output structs.

use std::sync::Arc;

use derive_more::Debug as DeriveDebug;
use serde::{Deserialize, Serialize};

use crate::error::VirtualError;
use crate::range::{RangeExtractor, default_range_extractor_arc};

/// Estimated main-axis size provider for unmeasured virtual items.
#[derive(Clone, DeriveDebug)]
pub enum SizeEstimator {
    Fixed(f32),
    Dynamic(#[debug(skip)] Arc<dyn Fn(usize) -> f32 + Send + Sync>),
}

impl SizeEstimator {
    pub fn fixed(size: f32) -> Self {
        Self::Fixed(size)
    }

    pub fn dynamic<F>(estimator: F) -> Self
    where
        F: Fn(usize) -> f32 + Send + Sync + 'static,
    {
        Self::Dynamic(Arc::new(estimator))
    }

    pub fn validate(&self) -> Result<(), VirtualError> {
        if let Self::Fixed(size) = self
            && (!size.is_finite() || *size < 0.0)
        {
            return Err(VirtualError::InvalidSize { size: *size });
        }
        Ok(())
    }

    pub(crate) fn estimate(&self, index: usize) -> f32 {
        match self {
            Self::Fixed(size) => *size,
            Self::Dynamic(func) => {
                let raw = func(index);
                if raw.is_finite() && raw >= 0.0 {
                    raw
                } else {
                    0.0
                }
            }
        }
    }
}

/// Key generation strategy for [`VirtualItem::key`].
#[derive(Clone, Default, DeriveDebug)]
pub enum KeyExtractor {
    #[default]
    Index,
    Custom(#[debug(skip)] Arc<dyn Fn(usize) -> String + Send + Sync>),
}

impl KeyExtractor {
    pub fn custom<F>(func: F) -> Self
    where
        F: Fn(usize) -> String + Send + Sync + 'static,
    {
        Self::Custom(Arc::new(func))
    }

    pub(crate) fn key_for(&self, index: usize) -> String {
        match self {
            Self::Index => index.to_string(),
            Self::Custom(func) => func(index),
        }
    }
}

/// Alignment strategy when scrolling programmatically to an index or offset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollAlignment {
    #[default]
    Auto,
    Start,
    Center,
    End,
}

impl ScrollAlignment {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "start" => Some(Self::Start),
            "center" => Some(Self::Center),
            "end" => Some(Self::End),
            _ => None,
        }
    }
}

/// Requested animation behavior for programmatic scroll operations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollBehavior {
    #[default]
    Auto,
    Smooth,
}

impl ScrollBehavior {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "smooth" => Some(Self::Smooth),
            _ => None,
        }
    }
}

/// Last observed scroll travel direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollDirection {
    Forward,
    Backward,
}

/// Options controlling programmatic `scroll_to_index` and `scroll_to_offset` requests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrollToOptions {
    #[serde(default)]
    pub align: ScrollAlignment,
    #[serde(default)]
    pub behavior: ScrollBehavior,
}

impl ScrollToOptions {
    pub const fn new(align: ScrollAlignment, behavior: ScrollBehavior) -> Self {
        Self { align, behavior }
    }

    pub const fn auto() -> Self {
        Self::new(ScrollAlignment::Auto, ScrollBehavior::Auto)
    }

    pub const fn start() -> Self {
        Self::new(ScrollAlignment::Start, ScrollBehavior::Auto)
    }

    pub const fn center() -> Self {
        Self::new(ScrollAlignment::Center, ScrollBehavior::Auto)
    }

    pub const fn end() -> Self {
        Self::new(ScrollAlignment::End, ScrollBehavior::Auto)
    }

    pub const fn with_behavior(mut self, behavior: ScrollBehavior) -> Self {
        self.behavior = behavior;
        self
    }
}

/// Resolved target produced by `scroll_to_index` and `scroll_to_offset`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScrollTarget {
    pub offset: f32,
    pub align: ScrollAlignment,
    pub behavior: ScrollBehavior,
}

/// Scroll-position compensation emitted when an item before the viewport resizes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScrollAdjustment {
    pub index: usize,
    pub delta: f32,
    pub size_delta: f32,
    pub previous_offset: f32,
    pub new_offset: f32,
}

/// Positioned virtual item returned by [`crate::Virtualizer::get_virtual_items`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualItem {
    pub index: usize,
    pub key: String,
    pub start: f32,
    pub end: f32,
    pub size: f32,
    pub lane: usize,
}

/// Full configuration for a headless [`crate::Virtualizer`].
#[derive(Clone, DeriveDebug)]
pub struct VirtualizerOptions {
    pub count: usize,
    pub estimate_size: SizeEstimator,
    pub overscan: usize,
    pub horizontal: bool,
    pub padding_start: f32,
    pub padding_end: f32,
    pub scroll_margin: f32,
    pub gap: f32,
    pub lanes: usize,
    pub initial_offset: f32,
    pub viewport_size: f32,
    pub enabled: bool,
    pub should_adjust_scroll_position_on_item_size_change: bool,
    pub key_extractor: KeyExtractor,
    #[debug(skip)]
    pub range_extractor: Arc<dyn RangeExtractor>,
}

impl VirtualizerOptions {
    pub fn new(count: usize, estimate_size: SizeEstimator) -> Self {
        Self {
            count,
            estimate_size,
            overscan: 1,
            horizontal: false,
            padding_start: 0.0,
            padding_end: 0.0,
            scroll_margin: 0.0,
            gap: 0.0,
            lanes: 1,
            initial_offset: 0.0,
            viewport_size: 0.0,
            enabled: true,
            should_adjust_scroll_position_on_item_size_change: true,
            key_extractor: KeyExtractor::Index,
            range_extractor: default_range_extractor_arc(),
        }
    }

    pub fn with_overscan(mut self, overscan: usize) -> Self {
        self.overscan = overscan;
        self
    }

    pub fn with_horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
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

    pub fn with_scroll_margin(mut self, scroll_margin: f32) -> Self {
        self.scroll_margin = scroll_margin;
        self
    }

    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub fn with_lanes(mut self, lanes: usize) -> Self {
        self.lanes = lanes;
        self
    }

    pub fn with_initial_offset(mut self, initial_offset: f32) -> Self {
        self.initial_offset = initial_offset;
        self
    }

    pub fn with_viewport_size(mut self, viewport_size: f32) -> Self {
        self.viewport_size = viewport_size;
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn with_adjust_scroll_on_size_change(mut self, should_adjust: bool) -> Self {
        self.should_adjust_scroll_position_on_item_size_change = should_adjust;
        self
    }

    pub fn with_key_extractor(mut self, key_extractor: KeyExtractor) -> Self {
        self.key_extractor = key_extractor;
        self
    }

    pub fn with_range_extractor(mut self, range_extractor: Arc<dyn RangeExtractor>) -> Self {
        self.range_extractor = range_extractor;
        self
    }

    pub fn validate(&self) -> Result<(), VirtualError> {
        fn check_non_negative(field: &'static str, value: f32) -> Result<(), VirtualError> {
            if !value.is_finite() || value < 0.0 {
                return Err(VirtualError::InvalidOption { field, value });
            }
            Ok(())
        }

        self.estimate_size.validate()?;
        if self.lanes == 0 {
            return Err(VirtualError::InvalidLanes);
        }
        check_non_negative("padding_start", self.padding_start)?;
        check_non_negative("padding_end", self.padding_end)?;
        check_non_negative("scroll_margin", self.scroll_margin)?;
        check_non_negative("gap", self.gap)?;
        check_non_negative("initial_offset", self.initial_offset)?;
        check_non_negative("viewport_size", self.viewport_size)?;
        Ok(())
    }
}
