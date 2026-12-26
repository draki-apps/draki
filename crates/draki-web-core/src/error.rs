//! Error types returned by the Draki Web rendering engine runtime.

use draki_runtime::PluginError;
use thiserror::Error;

/// Errors produced during Web application boot, DOM mounting, or native preview serving.
#[derive(Debug, Error)]
pub enum WebError {
    #[error("web mount target `{selector}` was not found in document")]
    MountTargetNotFound { selector: String },

    #[error("browser DOM environment is unavailable: {message}")]
    DomUnavailable { message: String },

    #[error("web lifecycle error: {0}")]
    Lifecycle(#[from] PluginError),

    #[error("web render error: {message}")]
    RenderFailed { message: String },

    #[error("web host I/O error: {0}")]
    Io(#[from] std::io::Error),
}
