//! Headless TanStack-style virtualizer engine and Draki runtime plugin.

mod commands;
mod error;
mod options;
mod plugin;
mod range;
mod virtualizer;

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
