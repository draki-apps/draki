use std::path::Path;
use std::sync::Arc;

use url::Url;

use crate::OpenerError;

/// Platform backend responsible for launching URLs, local files, and file manager reveals.
pub trait OpenerBackend: Send + Sync {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError>;
    fn open_path(&self, path: &Path) -> Result<(), OpenerError>;
    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError>;
}

impl<B: OpenerBackend + ?Sized> OpenerBackend for Arc<B> {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
        (**self).open_url(url)
    }

    fn open_path(&self, path: &Path) -> Result<(), OpenerError> {
        (**self).open_path(path)
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError> {
        (**self).reveal_in_file_manager(path)
    }
}

/// Default OS launcher delegating to `open::that_detached` and native file manager reveal commands.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemOpener;

impl SystemOpener {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl OpenerBackend for SystemOpener {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
        open::that_detached(url.as_str()).map_err(|err| OpenerError::ExecutionFailed {
            target: url.to_string(),
            message: err.to_string(),
        })
    }

    fn open_path(&self, path: &Path) -> Result<(), OpenerError> {
        if !path.exists() {
            return Err(OpenerError::PathNotFound {
                path: path.to_path_buf(),
            });
        }
        open::that_detached(path).map_err(|err| OpenerError::ExecutionFailed {
            target: path.display().to_string(),
            message: err.to_string(),
        })
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError> {
        if !path.exists() {
            return Err(OpenerError::PathNotFound {
                path: path.to_path_buf(),
            });
        }

        #[cfg(target_os = "macos")]
        {
            use std::process::{Command, Stdio};

            let status = Command::new("open")
                .arg("-R")
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|err| OpenerError::ExecutionFailed {
                    target: path.display().to_string(),
                    message: err.to_string(),
                })?;
            if !status.success() {
                return Err(OpenerError::ExecutionFailed {
                    target: path.display().to_string(),
                    message: format!("`open -R` exited with {status}"),
                });
            }
            Ok(())
        }

        #[cfg(target_os = "windows")]
        {
            use std::process::{Command, Stdio};

            Command::new("explorer")
                .arg("/select,")
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(|_| ())
                .map_err(|err| OpenerError::ExecutionFailed {
                    target: path.display().to_string(),
                    message: err.to_string(),
                })
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let target_dir = if path.is_dir() {
                path
            } else {
                match path.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => parent,
                    _ => Path::new("."),
                }
            };
            open::that_detached(target_dir).map_err(|err| OpenerError::ExecutionFailed {
                target: target_dir.display().to_string(),
                message: err.to_string(),
            })
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl OpenerBackend for SystemOpener {
    fn open_url(&self, _url: &Url) -> Result<(), OpenerError> {
        Err(OpenerError::Unsupported(
            "opening URLs in wasm32 requires a browser host adapter".to_string(),
        ))
    }

    fn open_path(&self, _path: &Path) -> Result<(), OpenerError> {
        Err(OpenerError::Unsupported(
            "opening local filesystem paths is unavailable on wasm32".to_string(),
        ))
    }

    fn reveal_in_file_manager(&self, _path: &Path) -> Result<(), OpenerError> {
        Err(OpenerError::Unsupported(
            "revealing local filesystem paths is unavailable on wasm32".to_string(),
        ))
    }
}
