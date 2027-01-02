//! Headless TanStack-style virtualizer engine, windowed layout helpers, and Draki runtime plugin.
//!
//! Enable the optional `iced` or `gpui` feature to access thin native rendering adapters
//! backed by the same deterministic pure-Rust [`Virtualizer`] and [`compute_virtual_window`].

mod commands;
mod error;
mod options;
mod plugin;
mod range;
mod virtualizer;
pub mod window;

#[cfg(feature = "iced")]
pub mod iced;

#[cfg(feature = "gpui")]
pub mod gpui;

pub use error::VirtualError;
pub use options::{
    KeyExtractor, ScrollAdjustment, ScrollAlignment, ScrollBehavior, ScrollDirection, ScrollTarget,
    ScrollToOptions, SizeEstimator, VirtualItem, VirtualizerOptions,
};
pub use plugin::{
    DummyVirtualEventListener, PLUGIN_NAME, VirtualController, VirtualEvent, VirtualEventListener,
    VirtualPlugin,
};
pub use range::{DefaultRangeExtractor, RangeExtractor, StickyRangeExtractor, VirtualRange};
pub use virtualizer::Virtualizer;
pub use window::{
    DEFAULT_ESTIMATE_SIZE, DEFAULT_VIEWPORT_SIZE, ITEM_MEASURE_EPSILON, UniformWindowSlice,
    VirtualItemMeasurement, VirtualItemSizeCache, VirtualLaneSlice, VirtualScrollMetrics,
    VirtualWindowConfig, VirtualWindowSlice, apply_item_measurement,
    compute_scroll_offset_for_index, compute_uniform_window, compute_virtual_window,
    is_virtual_end_reached, should_update_virtual_window,
    should_update_virtual_window_with_extra_sizes, visible_index_bounds,
};
