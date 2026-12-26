//! Typed error definitions for `draki-bundler`.

use std::path::PathBuf;

use draki_runtime::{BundleFormat, EngineKind, TargetPlatform};
use thiserror::Error;

/// Convenience result alias used across `draki-bundler`.
pub type Result<T> = std::result::Result<T, BundlerError>;

/// Errors produced while planning, compiling, or packaging a Draki application.
#[derive(Debug, Error)]
pub enum BundlerError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("unsupported or unrecognized target triple `{triple}`")]
    UnsupportedTarget { triple: String },

    #[error("bundle format `{format}` is incompatible with target platform `{target}`")]
    IncompatibleBundleFormat {
        format: BundleFormat,
        target: TargetPlatform,
    },

    #[error("engine `{engine}` does not support target platform `{target}`")]
    EngineUnsupportedTarget {
        engine: EngineKind,
        target: TargetPlatform,
    },

    #[error("engine `{engine}` does not support bundle format `{format}` on `{target}`")]
    EngineUnsupportedBundle {
        engine: EngineKind,
        format: BundleFormat,
        target: TargetPlatform,
    },

    #[error("compiled binary not found at {path}")]
    MissingBinary { path: PathBuf },

    #[error("invalid bundle configuration: {message}")]
    InvalidConfig { message: String },

    #[error("required external tool `{tool}` was not found on PATH ({purpose})")]
    MissingExternalTool { tool: String, purpose: String },

    #[error("command `{program}` failed ({status}): {stderr}")]
    CommandFailed {
        program: String,
        status: String,
        stderr: String,
    },

    #[error("plist serialization error: {0}")]
    Plist(#[from] plist::Error),

    #[error("image processing error: {0}")]
    Image(#[from] image::ImageError),

    #[error("HFS+ volume error: {0}")]
    Hfs(String),

    #[error("UDIF DMG error: {0}")]
    Udif(#[from] udif::DppError),

    #[error("RPM packaging error: {0}")]
    Rpm(#[from] rpm::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("blockmap error: {0}")]
    BlockMap(#[from] updater_plus::Error),
}

impl BundlerError {
    /// Wraps an `std::io::Error` with the associated filesystem path.
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
