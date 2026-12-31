use std::path::PathBuf;

use thiserror::Error;

/// Errors produced when validating or opening URLs and filesystem paths.
#[derive(Debug, Error)]
pub enum OpenerError {
    #[error("invalid URL `{url}`: {source}")]
    InvalidUrl {
        url: String,
        #[source]
        source: url::ParseError,
    },

    #[error("URL scheme `{scheme}` is not permitted by opener policy for `{url}`")]
    BlockedScheme { scheme: String, url: String },

    #[error("target path does not exist: `{}`", path.display())]
    PathNotFound { path: PathBuf },

    #[error("opening executable or script paths is blocked by opener policy: `{}`", path.display())]
    BlockedExecutable { path: PathBuf },

    #[error("path is outside the configured opener roots: `{}`", path.display())]
    OutsideAllowedRoot { path: PathBuf },

    #[error("failed to launch system opener for `{target}`: {message}")]
    ExecutionFailed { target: String, message: String },

    #[error("opener operation is not supported on this platform: {0}")]
    Unsupported(String),
}
