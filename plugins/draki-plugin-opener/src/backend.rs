use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, DESKTOP_ENGINES, DESKTOP_TARGETS, EngineKind, TargetPlatform,
};
use url::Url;

use crate::{AllowedSchemes, OpenerError};

/// Default maximum number of opened URLs retained in [`WebOpener`]'s ring buffer.
pub const DEFAULT_WEB_OPENED_URLS_CAPACITY: usize = 256;

const WEB_DENIED_UNSAFE_SCHEMES: &[&str] = &["javascript", "vbscript", "data", "file"];

/// Platform backend responsible for launching URLs, local files, and file manager reveals.
pub trait OpenerBackend: Send + Sync {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError>;
    fn open_path(&self, path: &Path) -> Result<(), OpenerError>;
    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError>;

    /// Launches a URL that has already been validated by [`crate::OpenerPlugin`]'s active
    /// [`AllowedSchemes`] policy. Backends may still enforce platform-specific hard denylists.
    fn open_url_validated(&self, url: &Url) -> Result<(), OpenerError> {
        self.open_url(url)
    }

    /// Synchronizes [`crate::OpenerPlugin`]'s active [`AllowedSchemes`] policy into backends
    /// that also enforce standalone validation.
    fn sync_allowed_schemes(&mut self, _allowed_schemes: &AllowedSchemes) {}

    /// Optional initial [`AllowedSchemes`] inherited by [`crate::OpenerPlugin::new`] when a
    /// pre-configured backend is wrapped directly.
    fn initial_allowed_schemes(&self) -> Option<AllowedSchemes> {
        None
    }

    /// Returns `true` if the backend supports opening local filesystem paths (allowing
    /// [`crate::OpenerPlugin`] to pre-check `Path::exists()`).
    fn supports_local_paths(&self) -> bool {
        !cfg!(target_arch = "wasm32")
    }

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    /// Declares the rendering engines supported by this backend.
    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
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

    fn open_url_validated(&self, url: &Url) -> Result<(), OpenerError> {
        (**self).open_url_validated(url)
    }

    fn initial_allowed_schemes(&self) -> Option<AllowedSchemes> {
        (**self).initial_allowed_schemes()
    }

    fn supports_local_paths(&self) -> bool {
        (**self).supports_local_paths()
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        (**self).supported_engines()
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

            // Detach with `spawn` so revealing a file never blocks the UI thread on `open`.
            Command::new("/usr/bin/open")
                .arg("-R")
                .arg("--")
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

            Command::new(windows_explorer_program())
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

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        DESKTOP_ENGINES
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

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        DESKTOP_ENGINES
    }
}

/// Web / browser [`OpenerBackend`] enforcing [`AllowedSchemes`] (plus a hard unsafe-scheme
/// denylist for `javascript:`, `vbscript:`, `data:`, and `file:`), delegating to
/// `window.open(url, "_blank", "noopener,noreferrer")` on `wasm32`, and retaining opened URLs in
/// a bounded ring buffer for headless verification.
#[derive(Debug)]
pub struct WebOpener {
    allowed_schemes: AllowedSchemes,
    opened_urls: Mutex<VecDeque<String>>,
    max_opened_urls: usize,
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
            opened_urls: Mutex::new(VecDeque::with_capacity(DEFAULT_WEB_OPENED_URLS_CAPACITY)),
            max_opened_urls: DEFAULT_WEB_OPENED_URLS_CAPACITY,
        }
    }

    /// Limits the number of recorded opened URLs retained in memory (minimum 1, FIFO eviction).
    pub fn with_max_opened_urls(mut self, max_opened_urls: usize) -> Self {
        let cap = max_opened_urls.max(1);
        self.max_opened_urls = cap;
        self.opened_urls = Mutex::new(VecDeque::with_capacity(
            cap.min(DEFAULT_WEB_OPENED_URLS_CAPACITY),
        ));
        self
    }

    pub fn allowed_schemes(&self) -> &AllowedSchemes {
        &self.allowed_schemes
    }

    pub fn opened_urls(&self) -> Vec<String> {
        let guard = self.opened_urls.lock().expect("web opener mutex poisoned");
        guard.iter().cloned().collect()
    }

    fn open_checked_url(&self, validated: &Url) -> Result<(), OpenerError> {
        if WEB_DENIED_UNSAFE_SCHEMES
            .iter()
            .any(|denied| denied.eq_ignore_ascii_case(validated.scheme()))
        {
            return Err(OpenerError::BlockedScheme {
                scheme: validated.scheme().to_string(),
                url: validated.to_string(),
            });
        }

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
        while guard.len() >= self.max_opened_urls {
            guard.pop_front();
        }
        guard.push_back(validated.to_string());
        Ok(())
    }
}

impl OpenerBackend for WebOpener {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
        let validated = self.allowed_schemes.validate_url(url.as_str())?;
        self.open_checked_url(&validated)
    }

    fn open_url_validated(&self, url: &Url) -> Result<(), OpenerError> {
        self.open_checked_url(url)
    }

    fn sync_allowed_schemes(&mut self, allowed_schemes: &AllowedSchemes) {
        self.allowed_schemes = allowed_schemes.clone();
    }

    fn initial_allowed_schemes(&self) -> Option<AllowedSchemes> {
        Some(self.allowed_schemes.clone())
    }

    fn supports_local_paths(&self) -> bool {
        false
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

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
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

#[cfg(target_os = "windows")]
fn windows_explorer_program() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    root.join("explorer.exe")
}

#[cfg(any(target_os = "windows", test))]
fn format_windows_explorer_select_arg(raw: &str) -> Result<String, OpenerError> {
    if raw.chars().any(|ch| matches!(ch, '\0' | '\r' | '\n')) {
        return Err(OpenerError::ExecutionFailed {
            target: raw.to_string(),
            message: "Windows Explorer path must not contain CR, LF, or NUL".to_string(),
        });
    }
    let normalized = normalize_windows_explorer_path(raw);
    if normalized.ends_with('\\') {
        return Err(OpenerError::ExecutionFailed {
            target: raw.to_string(),
            message: "Windows Explorer path must not have a trailing separator".to_string(),
        });
    }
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

        for (raw, expected) in [
            ("C:\\dir\\file\r.txt", "CR, LF, or NUL"),
            ("C:\\dir\\file\n.txt", "CR, LF, or NUL"),
            ("C:\\dir\\file\0.txt", "CR, LF, or NUL"),
            ("C:\\dir\\", "trailing separator"),
            ("C:/dir/", "trailing separator"),
        ] {
            let err = format_windows_explorer_select_arg(raw)
                .expect_err("unsafe explorer arguments must be rejected");
            assert!(
                matches!(err, OpenerError::ExecutionFailed { ref message, .. } if message.contains(expected)),
                "expected `{expected}` for {raw:?}, got {err:?}"
            );
        }
    }
}
