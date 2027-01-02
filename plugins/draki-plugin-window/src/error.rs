use std::path::PathBuf;

use draki_runtime::PluginError;
use thiserror::Error;

use crate::VibrancyEffect;

/// Errors produced by window state persistence, controller commands, and vibrancy effects.
#[derive(Debug, Error)]
pub enum WindowError {
    #[error("invalid window dimensions: width={width}, height={height} (must be finite and > 0)")]
    InvalidDimensions { width: f32, height: f32 },

    #[error("invalid window position: x={x}, y={y} (coordinates must be finite)")]
    InvalidPosition { x: f32, y: f32 },

    #[error("incomplete window position: both x and y must be specified together")]
    IncompletePosition,

    #[error("invalid application identifier `{app_id}` for window state storage")]
    InvalidAppId { app_id: String },

    #[error("could not determine user state directory from environment")]
    StateDirUnavailable,

    #[error("window state I/O error at `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to serialize or deserialize window state: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("failed to dispatch window command: {0}")]
    CommandDispatch(#[from] PluginError),

    #[error("window `{window_id}` has no native handle available")]
    MissingWindowHandle { window_id: String },

    #[error("vibrancy effect `{effect:?}` is not supported on this platform: {reason}")]
    VibrancyUnsupported {
        effect: VibrancyEffect,
        reason: String,
    },

    #[error("failed to apply vibrancy effect `{effect:?}`: {reason}")]
    VibrancyFailed {
        effect: VibrancyEffect,
        reason: String,
    },

    #[error(
        "file-backed window state store is unsupported on wasm32; use WebWindowStateStore instead"
    )]
    FileStoreUnsupportedOnWasm,

    #[error("web window operation `{operation}` failed: {reason}")]
    WebStorage {
        operation: &'static str,
        reason: String,
    },
}
