//! Error types for the Draki TUI rendering engine plugin.

use draki_runtime::PluginError;
use thiserror::Error;

/// Errors returned by terminal lifecycle setup, rendering, and event dispatch.
#[derive(Debug, Error)]
pub enum TuiError {
    #[error("terminal I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("lifecycle plugin error: {0}")]
    Plugin(#[from] PluginError),

    #[error("terminal initialization failed: {message}")]
    TerminalInit { message: String },

    #[error("TUI event channel is closed")]
    ChannelClosed,

    #[error("TUI event queue capacity exceeded")]
    QueueFull,
}
