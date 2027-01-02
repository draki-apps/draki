use draki_runtime::PluginError;
use thiserror::Error;

/// Typed errors returned by multi-window validation, registry tracking, and command dispatch.
#[derive(Debug, Error)]
pub enum MultiWindowError {
    #[error(
        "invalid window label `{label}` (must be 1..=64 ASCII alphanumeric, `-`, `_`, or `.` characters)"
    )]
    InvalidLabel { label: String },

    #[error("window label `main` is reserved for the primary application window")]
    ReservedPrimaryLabel,

    #[error(
        "invalid window route `{route}` (must start with `/` and contain no control characters)"
    )]
    InvalidRoute { route: String },

    #[error("invalid window dimensions: width={width}, height={height} (must be finite and > 0)")]
    InvalidDimensions { width: f32, height: f32 },

    #[error("invalid window position: x={x}, y={y} (coordinates must be finite)")]
    InvalidPosition { x: f32, y: f32 },

    #[error("incomplete window position: both x and y must be specified together")]
    IncompletePosition,

    #[error("invalid window min_size: width={width}, height={height} (must be finite and > 0)")]
    InvalidMinSize { width: f32, height: f32 },

    #[error("invalid max_windows limit {max} (must be at least 1)")]
    InvalidMaxWindows { max: usize },

    #[error("window `{label}` is already open")]
    DuplicateWindow { label: String },

    #[error("window `{label}` was not found")]
    WindowNotFound { label: String },

    #[error("maximum open window limit ({max}) reached")]
    MaxWindowsReached { max: usize },

    #[error("invalid cross-window message topic `{topic}` (must not be empty)")]
    InvalidTopic { topic: String },

    #[error("multi-window plugin has not booted yet")]
    NotBooted,

    #[error("invalid multi-window plugin event payload: {0}")]
    InvalidPayload(String),

    #[error("failed to dispatch multi-window command: {0}")]
    CommandDispatch(#[from] PluginError),

    #[error("web multi-window bridge error: {0}")]
    WebBridge(String),
}
