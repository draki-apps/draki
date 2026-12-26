use draki_runtime::PluginError;
use thiserror::Error;

/// Errors produced by clipboard backends, image validation, and change watchers.
#[derive(Debug, Error)]
pub enum ClipboardError {
    #[error("clipboard is empty or does not contain the requested format")]
    Empty,

    #[error("clipboard is currently occupied by another process or thread")]
    Occupied,

    #[error("invalid clipboard image dimensions: width={width}, height={height} (must be > 0)")]
    ZeroImageDimensions { width: usize, height: usize },

    #[error(
        "invalid RGBA buffer length for {width}x{height} image: got {actual_bytes} bytes, expected {expected_bytes}"
    )]
    InvalidImageBuffer {
        width: usize,
        height: usize,
        actual_bytes: usize,
        expected_bytes: usize,
    },

    #[error("clipboard image dimensions {width}x{height} overflow RGBA byte size")]
    ImageSizeOverflow { width: usize, height: usize },

    #[error("clipboard watcher poll interval must be greater than zero")]
    InvalidPollInterval,

    #[error("clipboard backend operation failed: {0}")]
    Backend(String),

    #[error("clipboard operation is not supported on this platform: {0}")]
    Unsupported(String),

    #[error("failed to spawn clipboard watcher thread: {0}")]
    ThreadSpawn(#[source] std::io::Error),

    #[error("failed to emit clipboard plugin event: {0}")]
    EventDispatch(#[from] PluginError),
}
