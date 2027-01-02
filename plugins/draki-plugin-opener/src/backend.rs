use std::collections::VecDeque;
#[cfg(any(not(target_arch = "wasm32"), test))]
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::{self, MockIoHub};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, DESKTOP_ENGINES, DESKTOP_TARGETS, EngineKind, TargetPlatform,
};
use url::Url;

#[cfg(not(target_arch = "wasm32"))]
use crate::policy::is_hard_denied_scheme;
#[cfg(any(target_os = "windows", test))]
use crate::policy::is_windows_explorer_switch;
use crate::policy::{
    std_canonicalize, std_is_executable, std_is_symlink, validate_local_path_hygiene,
    validate_parsed_url_safety,
};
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

    /// Returns whether `path` exists. Defaults to the host filesystem (`Path::exists`); virtual
    /// backends such as [`MockIoOpenerBackend`] override it so [`crate::OpenerPlugin`]'s
    /// pre-checks never touch the real filesystem.
    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    /// Resolves `path` for [`crate::PathPolicy`] checks. Defaults to `std::fs::canonicalize`.
    fn canonicalize_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        std_canonicalize(path)
    }

    /// Returns whether `path` is an executable file (Unix mode bits on the host by default).
    fn is_executable_path(&self, path: &Path) -> bool {
        std_is_executable(path)
    }

    /// Returns whether `path` itself is a symbolic link (without following it).
    fn is_symlink_path(&self, path: &Path) -> bool {
        std_is_symlink(path)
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

    fn path_exists(&self, path: &Path) -> bool {
        (**self).path_exists(path)
    }

    fn canonicalize_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        (**self).canonicalize_path(path)
    }

    fn is_executable_path(&self, path: &Path) -> bool {
        (**self).is_executable_path(path)
    }

    fn is_symlink_path(&self, path: &Path) -> bool {
        (**self).is_symlink_path(path)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        (**self).supported_engines()
    }
}

/// Default OS launcher delegating to `open::that_detached` and native file manager reveal commands.
///
/// When `draki_runtime::mock_io::global_hub()` is active (e.g. `DRAKI_MOCK_IO=1`), every launch
/// and path-metadata query is routed through [`MockIoOpenerBackend`], so no browser, Finder,
/// or Explorer process is spawned and the host filesystem is never inspected.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemOpener;

impl SystemOpener {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_system_launcher_url(url: &Url) -> Result<(), OpenerError> {
    let scheme = url.scheme();
    if is_hard_denied_scheme(scheme) || scheme.eq_ignore_ascii_case("file") {
        return Err(OpenerError::BlockedScheme {
            scheme: scheme.to_string(),
            url: url.to_string(),
        });
    }
    validate_parsed_url_safety(url, url.as_str())
}

#[cfg(not(target_arch = "wasm32"))]
impl OpenerBackend for SystemOpener {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
        validate_system_launcher_url(url)?;
        if let Some(mock) = MockIoOpenerBackend::from_global() {
            return mock.open_url(url);
        }
        open::that_detached(url.as_str()).map_err(|err| OpenerError::ExecutionFailed {
            target: url.to_string(),
            message: err.to_string(),
        })
    }

    fn open_path(&self, path: &Path) -> Result<(), OpenerError> {
        validate_local_path_hygiene(path)?;
        if let Some(mock) = MockIoOpenerBackend::from_global() {
            return mock.open_path(path);
        }
        if !path.exists() {
            return Err(OpenerError::PathNotFound {
                path: path.to_path_buf(),
            });
        }
        let safe_target = sanitize_os_open_path_arg(path)?;
        open::that_detached(&safe_target).map_err(|err| OpenerError::ExecutionFailed {
            target: path.display().to_string(),
            message: err.to_string(),
        })
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError> {
        validate_local_path_hygiene(path)?;
        if let Some(mock) = MockIoOpenerBackend::from_global() {
            return mock.reveal_in_file_manager(path);
        }
        if !path.exists() {
            return Err(OpenerError::PathNotFound {
                path: path.to_path_buf(),
            });
        }

        #[cfg(target_os = "macos")]
        {
            use std::process::{Command, Stdio};

            let args = build_macos_open_args(path.as_os_str(), true)?;
            // Detach and reap asynchronously so revealing a file neither blocks UI nor leaves zombies.
            let mut child = Command::new("/usr/bin/open")
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|err| OpenerError::ExecutionFailed {
                    target: path.display().to_string(),
                    message: err.to_string(),
                })?;
            let _ = std::thread::Builder::new()
                .name("draki-opener-reap".to_string())
                .spawn(move || {
                    let _ = child.wait();
                });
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
            let safe_dir = sanitize_linux_xdg_open_arg(target_dir.as_os_str())?;
            open::that_detached(&safe_dir).map_err(|err| OpenerError::ExecutionFailed {
                target: target_dir.display().to_string(),
                message: err.to_string(),
            })
        }
    }

    fn path_exists(&self, path: &Path) -> bool {
        match MockIoOpenerBackend::from_global() {
            Some(mock) => mock.path_exists(path),
            None => path.exists(),
        }
    }

    fn canonicalize_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        match MockIoOpenerBackend::from_global() {
            Some(mock) => mock.canonicalize_path(path),
            None => std_canonicalize(path),
        }
    }

    fn is_executable_path(&self, path: &Path) -> bool {
        match MockIoOpenerBackend::from_global() {
            Some(mock) => mock.is_executable_path(path),
            None => std_is_executable(path),
        }
    }

    fn is_symlink_path(&self, path: &Path) -> bool {
        match MockIoOpenerBackend::from_global() {
            Some(mock) => mock.is_symlink_path(path),
            None => std_is_symlink(path),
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
        let guard = draki_runtime::lock_or_recover(&self.opened_urls);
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
        validate_parsed_url_safety(validated, validated.as_str())?;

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

        let mut guard = draki_runtime::lock_or_recover(&self.opened_urls);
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

#[cfg(not(target_arch = "wasm32"))]
fn sanitize_os_open_path_arg(path: &Path) -> Result<OsString, OpenerError> {
    validate_local_path_hygiene(path)?;
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        sanitize_linux_xdg_open_arg(path.as_os_str())
    }
    #[cfg(target_os = "macos")]
    {
        // Validate `/usr/bin/open -- <target>` invariants before delegating.
        let _ = build_macos_open_args(path.as_os_str(), false)?;
        Ok(path.as_os_str().to_os_string())
    }
    #[cfg(target_os = "windows")]
    {
        sanitize_windows_open_arg(path.as_os_str())
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        Ok(path.as_os_str().to_os_string())
    }
}

/// Builds `/usr/bin/open` argv on macOS, always inserting `"--"` before the target and
/// rejecting empty strings, control characters, NUL bytes, and dash-prefixed options.
#[cfg(any(target_os = "macos", test))]
fn build_macos_open_args(target: &OsStr, reveal: bool) -> Result<Vec<OsString>, OpenerError> {
    let lossy = target.to_string_lossy();
    if target.is_empty() {
        return Err(OpenerError::ExecutionFailed {
            target: String::new(),
            message: "macOS open target must not be empty".to_string(),
        });
    }
    if lossy.chars().any(char::is_control) {
        return Err(OpenerError::ExecutionFailed {
            target: lossy.into_owned(),
            message: "macOS open target must not contain control characters or NUL".to_string(),
        });
    }
    if lossy.starts_with('-') {
        return Err(OpenerError::ExecutionFailed {
            target: lossy.into_owned(),
            message: "macOS open target must not start with `-`".to_string(),
        });
    }
    let mut args = Vec::with_capacity(if reveal { 3 } else { 2 });
    if reveal {
        args.push(OsString::from("-R"));
    }
    args.push(OsString::from("--"));
    args.push(target.to_os_string());
    Ok(args)
}

/// Validates and normalizes a Linux `xdg-open` / `gio open` target argument.
///
/// Because `xdg-open` and `gio open` do not accept `--` as an end-of-options separator,
/// dash-prefixed arguments are rejected outright (or must be `./`-anchored paths), and
/// control characters / NUL bytes are blocked.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn sanitize_linux_xdg_open_arg(target: &OsStr) -> Result<OsString, OpenerError> {
    let lossy = target.to_string_lossy();
    if target.is_empty() {
        return Err(OpenerError::ExecutionFailed {
            target: String::new(),
            message: "xdg-open target must not be empty".to_string(),
        });
    }
    if lossy.chars().any(char::is_control) {
        return Err(OpenerError::ExecutionFailed {
            target: lossy.into_owned(),
            message: "xdg-open target must not contain control characters or NUL".to_string(),
        });
    }
    if lossy.starts_with('-') {
        return Err(OpenerError::ExecutionFailed {
            target: lossy.into_owned(),
            message: "xdg-open target must not start with `-`".to_string(),
        });
    }
    Ok(target.to_os_string())
}

/// Validates a Windows launcher path argument, blocking control characters, NUL bytes,
/// dash-leading flags, and `explorer.exe` option switches (`/select,`, `/root,`, `/e`, `/n`, `/separate`).
#[cfg(any(target_os = "windows", test))]
fn sanitize_windows_open_arg(target: &OsStr) -> Result<OsString, OpenerError> {
    let lossy = target.to_string_lossy();
    if target.is_empty() {
        return Err(OpenerError::ExecutionFailed {
            target: String::new(),
            message: "Windows open target must not be empty".to_string(),
        });
    }
    if lossy.chars().any(char::is_control) {
        return Err(OpenerError::ExecutionFailed {
            target: lossy.into_owned(),
            message: "Windows open target must not contain control characters or NUL".to_string(),
        });
    }
    if lossy.starts_with('-') || is_windows_explorer_switch(&lossy) {
        return Err(OpenerError::ExecutionFailed {
            target: lossy.into_owned(),
            message: "Windows open target must not be a CLI or Explorer option switch".to_string(),
        });
    }
    if lossy.contains('"') {
        return Err(OpenerError::ExecutionFailed {
            target: lossy.into_owned(),
            message: "Windows open target must not contain double quotes".to_string(),
        });
    }
    Ok(target.to_os_string())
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
    if raw.trim().is_empty() {
        return Err(OpenerError::ExecutionFailed {
            target: raw.to_string(),
            message: "Windows Explorer path must not be empty".to_string(),
        });
    }
    if raw.chars().any(char::is_control) {
        return Err(OpenerError::ExecutionFailed {
            target: raw.to_string(),
            message: "Windows Explorer path must not contain CR, LF, NUL, or control characters"
                .to_string(),
        });
    }
    if raw.trim_start().starts_with('-') || is_windows_explorer_switch(raw) {
        return Err(OpenerError::ExecutionFailed {
            target: raw.to_string(),
            message: "Windows Explorer path must not be an option switch".to_string(),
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
    use std::ffi::{OsStr, OsString};

    use super::{
        SystemOpener, build_macos_open_args, format_windows_explorer_select_arg,
        normalize_windows_explorer_path, sanitize_linux_xdg_open_arg, sanitize_windows_open_arg,
    };
    use crate::{OpenerBackend, OpenerError};
    use url::Url;

    #[test]
    fn windows_explorer_path_normalizes_separators_and_strips_verbatim_prefixes() {
        assert_eq!(
            normalize_windows_explorer_path("C:/Workspace/alice/report.txt"),
            r"C:\Workspace\alice\report.txt"
        );
        assert_eq!(
            normalize_windows_explorer_path(r"\\?\C:\Workspace\alice/report.txt"),
            r"C:\Workspace\alice\report.txt"
        );
        assert_eq!(
            normalize_windows_explorer_path(r"\\?\UNC\fileserver\share/report.txt"),
            r"\\fileserver\share\report.txt"
        );
    }

    #[test]
    fn windows_explorer_select_arg_quotes_spaces_and_commas_and_rejects_injection() {
        assert_eq!(
            format_windows_explorer_select_arg(r"C:\Workspace\alice\My Reports\Q1, Q2 summary.txt")
                .expect("spaces and commas must be formatted inside /select,\"...\""),
            r#"/select,"C:\Workspace\alice\My Reports\Q1, Q2 summary.txt""#
        );
        assert_eq!(
            format_windows_explorer_select_arg(r"\\?\C:/Workspace/alice/A, B/file name.md")
                .expect("verbatim prefix with spaces and commas must normalize cleanly"),
            r#"/select,"C:\Workspace\alice\A, B\file name.md""#
        );
        assert_eq!(
            format_windows_explorer_select_arg(r"\\?\UNC\fileserver\shared docs/a, b.txt")
                .expect("UNC path with spaces and commas must normalize cleanly"),
            r#"/select,"\\fileserver\shared docs\a, b.txt""#
        );

        let quoted = r#"C:\Workspace\alice\bad"name.txt"#;
        let err = format_windows_explorer_select_arg(quoted)
            .expect_err("path containing double quotes must be rejected");
        assert!(matches!(
            err,
            OpenerError::ExecutionFailed { ref target, ref message }
                if target == quoted && message.contains("double quotes")
        ));

        for (raw, expected) in [
            ("C:\\dir\\file\r.txt", "CR, LF, NUL"),
            ("C:\\dir\\file\n.txt", "CR, LF, NUL"),
            ("C:\\dir\\file\0.txt", "CR, LF, NUL"),
            ("C:\\dir\\file\x1b.txt", "control characters"),
            ("C:\\dir\\", "trailing separator"),
            ("C:/dir/", "trailing separator"),
            ("-option", "option switch"),
            ("/select,C:\\Windows\\System32\\calc.exe", "option switch"),
            ("/root,C:\\Windows", "option switch"),
        ] {
            let err = format_windows_explorer_select_arg(raw)
                .expect_err("unsafe explorer arguments must be rejected");
            assert!(
                matches!(err, OpenerError::ExecutionFailed { ref message, .. } if message.contains(expected)),
                "expected `{expected}` for {raw:?}, got {err:?}"
            );
        }
    }

    #[test]
    fn cross_os_open_arg_builders_block_option_and_control_char_injection() {
        // macOS `open` always separates options with `--` and blocks `-` / control chars.
        assert_eq!(
            build_macos_open_args(OsStr::new("/tmp/My Report & Notes (1).pdf"), false).unwrap(),
            vec![
                OsString::from("--"),
                OsString::from("/tmp/My Report & Notes (1).pdf"),
            ]
        );
        assert_eq!(
            build_macos_open_args(OsStr::new("/tmp/-dash-inside-dir.txt"), true).unwrap(),
            vec![
                OsString::from("-R"),
                OsString::from("--"),
                OsString::from("/tmp/-dash-inside-dir.txt"),
            ]
        );
        for bad in [
            "-aCalculator",
            "--args",
            "/tmp/bad\nfile",
            "/tmp/bad\0file",
            "",
        ] {
            assert!(
                build_macos_open_args(OsStr::new(bad), false).is_err(),
                "macOS builder must reject {bad:?}"
            );
        }

        // Linux `xdg-open` rejects dash-leading options and control chars.
        assert_eq!(
            sanitize_linux_xdg_open_arg(OsStr::new("/tmp/report; echo pwned.txt")).unwrap(),
            OsString::from("/tmp/report; echo pwned.txt")
        );
        for bad in [
            "--help",
            "-version",
            "/tmp/bad\x07file",
            "/tmp/bad\nfile",
            "",
        ] {
            assert!(
                sanitize_linux_xdg_open_arg(OsStr::new(bad)).is_err(),
                "Linux xdg-open sanitizer must reject {bad:?}"
            );
        }

        // Windows launcher sanitizer rejects quotes, Explorer switches, dash flags, and control chars.
        assert_eq!(
            sanitize_windows_open_arg(OsStr::new(r"C:\Workspace\docs\a & b %PATH%.txt")).unwrap(),
            OsString::from(r"C:\Workspace\docs\a & b %PATH%.txt")
        );
        for bad in [
            r#"C:\Workspace\bad"quote.txt"#,
            "/select,C:\\Windows\\notepad.exe",
            "/separate",
            "-flag",
            "C:\\Workspace\\bad\r\n.txt",
            "",
        ] {
            assert!(
                sanitize_windows_open_arg(OsStr::new(bad)).is_err(),
                "Windows launcher sanitizer must reject {bad:?}"
            );
        }

        // Direct SystemOpener calls also enforce scheme & option hygiene before spawning anything.
        let sys = SystemOpener::new();
        assert!(matches!(
            sys.open_url(&Url::parse("javascript:alert(1)").unwrap()),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "javascript"
        ));
        assert!(matches!(
            sys.open_url(&Url::parse("file:///etc/passwd").unwrap()),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "file"
        ));
        assert!(matches!(
            sys.open_path(std::path::Path::new("-aCalculator")),
            Err(OpenerError::ExecutionFailed { .. })
        ));
        assert!(matches!(
            sys.reveal_in_file_manager(std::path::Path::new("--help")),
            Err(OpenerError::ExecutionFailed { .. })
        ));
    }
}

/// One action captured by [`RecordingOpenerBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedOpenerAction {
    Url(String),
    Path(PathBuf),
    Reveal(PathBuf),
}

/// In-memory [`OpenerBackend`] that records launches instead of spawning OS processes.
///
/// Path metadata queries keep the host filesystem defaults, so tests can point it at temporary
/// directories. Use [`MockIoOpenerBackend`] for a fully virtual filesystem.
#[derive(Debug, Default)]
pub struct RecordingOpenerBackend {
    actions: Mutex<Vec<RecordedOpenerAction>>,
    next_error: Mutex<Option<String>>,
}

impl RecordingOpenerBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns all recorded actions in call order.
    pub fn actions(&self) -> Vec<RecordedOpenerAction> {
        draki_runtime::lock_or_recover(&self.actions).clone()
    }

    /// Drops all recorded actions.
    pub fn clear(&self) {
        draki_runtime::lock_or_recover(&self.actions).clear();
    }

    /// Arms (or clears with `None`) a persistent error returned by every subsequent launch.
    pub fn set_next_error(&self, error: Option<&str>) {
        *draki_runtime::lock_or_recover(&self.next_error) = error.map(str::to_string);
    }

    fn record(&self, target: String, action: RecordedOpenerAction) -> Result<(), OpenerError> {
        let armed = draki_runtime::lock_or_recover(&self.next_error).clone();
        if let Some(message) = armed {
            return Err(OpenerError::ExecutionFailed { target, message });
        }
        draki_runtime::lock_or_recover(&self.actions).push(action);
        Ok(())
    }
}

impl OpenerBackend for RecordingOpenerBackend {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
        self.record(url.to_string(), RecordedOpenerAction::Url(url.to_string()))
    }

    fn open_path(&self, path: &Path) -> Result<(), OpenerError> {
        self.record(
            path.display().to_string(),
            RecordedOpenerAction::Path(path.to_path_buf()),
        )
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError> {
        self.record(
            path.display().to_string(),
            RecordedOpenerAction::Reveal(path.to_path_buf()),
        )
    }
}

/// [`OpenerBackend`] backed by a shared [`MockIoHub`] with a fully virtual filesystem.
///
/// Launches are journaled by the hub instead of spawning processes, and path existence /
/// executable queries consult the hub's seeded path tables (`opener_add_existing_path`,
/// `opener_add_executable_path`) so [`crate::PathPolicy`] is still enforced without touching
/// the host filesystem.
#[derive(Debug, Clone)]
pub struct MockIoOpenerBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoOpenerBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    /// Returns a backend bound to [`mock_io::global_hub`] when Mock IO is active.
    pub fn from_global() -> Option<Self> {
        mock_io::global_hub().map(Self::new)
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }

    fn matches_virtual_table(check: impl Fn(&str) -> bool, raw: &str) -> bool {
        if check(raw) {
            return true;
        }
        raw.contains('\\') && check(&raw.replace('\\', "/"))
    }

    fn require_existing(&self, path: &Path) -> Result<String, OpenerError> {
        validate_local_path_hygiene(path)?;
        let text = path.to_string_lossy().into_owned();
        if Self::matches_virtual_table(|candidate| self.hub.opener_path_exists(candidate), &text) {
            Ok(text)
        } else {
            Err(OpenerError::PathNotFound {
                path: path.to_path_buf(),
            })
        }
    }
}

/// Purely lexical normalization (`.` and `..` resolution) used for virtual canonicalization.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(Component::ParentDir);
                }
            }
            other => out.push(other),
        }
    }
    out
}

impl OpenerBackend for MockIoOpenerBackend {
    fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
        self.hub.opener_open_url(url.as_str());
        Ok(())
    }

    fn open_path(&self, path: &Path) -> Result<(), OpenerError> {
        let text = self.require_existing(path)?;
        self.hub.opener_open_path(&text);
        Ok(())
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError> {
        let text = self.require_existing(path)?;
        self.hub.opener_reveal_path(&text);
        Ok(())
    }

    fn path_exists(&self, path: &Path) -> bool {
        let raw = path.to_string_lossy();
        Self::matches_virtual_table(|candidate| self.hub.opener_path_exists(candidate), &raw)
    }

    fn canonicalize_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        Ok(lexical_normalize(path))
    }

    fn is_executable_path(&self, path: &Path) -> bool {
        let raw = path.to_string_lossy();
        Self::matches_virtual_table(|candidate| self.hub.opener_is_executable(candidate), &raw)
    }

    fn is_symlink_path(&self, _path: &Path) -> bool {
        false
    }
}
