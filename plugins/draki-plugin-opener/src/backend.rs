use std::path::Path;
use std::sync::{Arc, Mutex};

use url::Url;

use crate::{AllowedSchemes, OpenerError};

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

            let status = Command::new("/usr/bin/open")
                .arg("-R")
                .arg("--")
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
                    message: format!("`/usr/bin/open -R` exited with {status}"),
                });
            }
            Ok(())
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            use std::process::{Command, Stdio};

            const CREATE_NO_WINDOW: u32 = 0x0800_0000;

            let abs = std::path::absolute(path).map_err(|err| OpenerError::ExecutionFailed {
                target: path.display().to_string(),
                message: err.to_string(),
            })?;
            let select_arg = format_windows_explorer_select_arg(&abs.to_string_lossy())?;

            Command::new("explorer.exe")
                .raw_arg(select_arg)
                .creation_flags(CREATE_NO_WINDOW)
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

/// Web / browser [`OpenerBackend`] enforcing [`AllowedSchemes`], delegating to
/// `window.open(url, "_blank", "noopener,noreferrer")` on `wasm32`, and recording opened URLs
/// for headless verification.
#[derive(Debug)]
pub struct WebOpener {
    allowed_schemes: AllowedSchemes,
    opened_urls: Mutex<Vec<String>>,
}

impl Default for WebOpener {
    fn default() -> Self {
        Self::new()
    }
}

impl WebOpener {
    pub fn new() -> Self {
        Self::with_allowed_schemes(AllowedSchemes::default())
    }

    pub fn with_allowed_schemes(allowed_schemes: AllowedSchemes) -> Self {
        Self {
            allowed_schemes,
            opened_urls: Mutex::new(Vec::new()),
        }
    }

    pub fn allowed_schemes(&self) -> &AllowedSchemes {
        &self.allowed_schemes
    }

    pub fn opened_urls(&self) -> Vec<String> {
        let guard = self.opened_urls.lock().expect("web opener mutex poisoned");
        guard.clone()
    }
}

impl OpenerBackend for WebOpener {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
        let validated = self.allowed_schemes.validate_url(url.as_str())?;

        #[cfg(target_arch = "wasm32")]
        {
            let window = web_sys::window().ok_or_else(|| OpenerError::ExecutionFailed {
                target: validated.to_string(),
                message: "browser window is unavailable".to_string(),
            })?;
            window
                .open_with_url_and_target_and_features(
                    validated.as_str(),
                    "_blank",
                    "noopener,noreferrer",
                )
                .map_err(|_| OpenerError::ExecutionFailed {
                    target: validated.to_string(),
                    message: "window.open failed or was blocked by the browser".to_string(),
                })?;
        }

        let mut guard = self.opened_urls.lock().expect("web opener mutex poisoned");
        guard.push(validated.to_string());
        Ok(())
    }

    fn open_path(&self, _path: &Path) -> Result<(), OpenerError> {
        Err(OpenerError::Unsupported(
            "opening local filesystem paths is unavailable in web browsers".to_string(),
        ))
    }

    fn reveal_in_file_manager(&self, _path: &Path) -> Result<(), OpenerError> {
        Err(OpenerError::Unsupported(
            "revealing local filesystem paths is unavailable in web browsers".to_string(),
        ))
    }
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_explorer_path(raw: &str) -> String {
    let backslashed = raw.replace('/', "\\");
    if let Some(unc) = backslashed.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = backslashed.strip_prefix(r"\\?\") {
        stripped.to_string()
    } else {
        backslashed
    }
}

#[cfg(any(target_os = "windows", test))]
fn format_windows_explorer_select_arg(raw: &str) -> Result<String, OpenerError> {
    let normalized = normalize_windows_explorer_path(raw);
    if normalized.contains('"') {
        return Err(OpenerError::ExecutionFailed {
            target: raw.to_string(),
            message: "Windows Explorer path must not contain double quotes".to_string(),
        });
    }
    Ok(format!("/select,\"{normalized}\""))
}

#[cfg(test)]
mod tests {
    use super::{format_windows_explorer_select_arg, normalize_windows_explorer_path};
    use crate::OpenerError;

    #[test]
    fn windows_explorer_path_normalizes_separators_and_strips_verbatim_prefixes() {
        assert_eq!(
            normalize_windows_explorer_path("C:/Users/alice/report.txt"),
            r"C:\Users\alice\report.txt"
        );
        assert_eq!(
            normalize_windows_explorer_path(r"\\?\C:\Users\alice/report.txt"),
            r"C:\Users\alice\report.txt"
        );
        assert_eq!(
            normalize_windows_explorer_path(r"\\?\UNC\fileserver\share/report.txt"),
            r"\\fileserver\share\report.txt"
        );
    }

    #[test]
    fn windows_explorer_select_arg_quotes_spaces_and_commas_and_rejects_double_quotes() {
        assert_eq!(
            format_windows_explorer_select_arg(r"C:\Users\alice\My Reports\Q1, Q2 summary.txt")
                .expect("spaces and commas must be formatted inside /select,\"...\""),
            r#"/select,"C:\Users\alice\My Reports\Q1, Q2 summary.txt""#
        );
        assert_eq!(
            format_windows_explorer_select_arg(r"\\?\C:/Users/alice/A, B/file name.md")
                .expect("verbatim prefix with spaces and commas must normalize cleanly"),
            r#"/select,"C:\Users\alice\A, B\file name.md""#
        );
        assert_eq!(
            format_windows_explorer_select_arg(r"\\?\UNC\fileserver\shared docs/a, b.txt")
                .expect("UNC path with spaces and commas must normalize cleanly"),
            r#"/select,"\\fileserver\shared docs\a, b.txt""#
        );

        let quoted = r#"C:\Users\alice\bad"name.txt"#;
        let err = format_windows_explorer_select_arg(quoted)
            .expect_err("path containing double quotes must be rejected");
        assert!(matches!(
            err,
            OpenerError::ExecutionFailed { ref target, ref message }
                if target == quoted && message.contains("double quotes")
        ));
    }
}
