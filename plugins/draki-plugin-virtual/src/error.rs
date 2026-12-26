//! Typed errors for virtualizer configuration, measurements, scrolling, and plugin dispatch.

use thiserror::Error;

/// Errors produced by [`crate::Virtualizer`], [`crate::VirtualController`], and [`crate::VirtualPlugin`].
#[derive(Debug, Clone, PartialEq, Error)]
pub enum VirtualError {
    #[error("virtualizer id must not be empty")]
    EmptyId,

    #[error("duplicate virtualizer id `{id}`")]
    DuplicateId { id: String },

    #[error("unknown virtualizer id `{id}`")]
    UnknownId { id: String },

    #[error("virtualizer lanes must be at least 1")]
    InvalidLanes,

    #[error("invalid virtualizer option `{field}`: {value} (must be finite and non-negative)")]
    InvalidOption { field: &'static str, value: f32 },

    #[error("invalid item size: {size} (must be finite and non-negative)")]
    InvalidSize { size: f32 },

    #[error("invalid viewport size: {size} (must be finite and non-negative)")]
    InvalidViewportSize { size: f32 },

    #[error("invalid scroll offset: {offset} (must be finite)")]
    InvalidOffset { offset: f32 },

    #[error("virtualizer index {index} is out of bounds for count {count}")]
    IndexOutOfBounds { index: usize, count: usize },

    #[error("invalid payload for virtual command `{command}`: {message}")]
    InvalidPayload { command: String, message: String },
}
