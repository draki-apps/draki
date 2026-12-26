use draki_runtime::PluginError;
use thiserror::Error;

/// Errors produced by dialog option validation, native backends, and event dispatch.
#[derive(Debug, Error)]
pub enum DialogError {
    #[error("file dialog filter name must not be empty")]
    EmptyFilterName,

    #[error("invalid file dialog filter name `{name}`: must not contain NUL bytes")]
    InvalidFilterName { name: String },

    #[error("file dialog filter `{filter}` must specify at least one extension")]
    EmptyFilterExtensions { filter: String },

    #[error("invalid file extension `{extension}` in filter `{filter}`")]
    InvalidExtension { filter: String, extension: String },

    #[error("dialog operation is not supported on this platform: {0}")]
    Unsupported(String),

    #[error("native dialog backend failed: {0}")]
    Backend(String),

    #[error("failed to serialize or deserialize dialog payload: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("failed to emit dialog plugin event: {0}")]
    EventDispatch(#[from] PluginError),
}
