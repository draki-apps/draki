use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use url::Url;

use crate::{OpenerBackend, OpenerError};

/// Default URL schemes permitted when opening external links.
pub const DEFAULT_ALLOWED_SCHEMES: &[&str] = &["http", "https", "mailto"];

/// Unsafe URL schemes that are unconditionally blocked across all opener backends,
/// even if a caller attempts to add them to [`AllowedSchemes`].
pub const HARD_DENIED_URL_SCHEMES: &[&str] = &["javascript", "vbscript", "data"];

/// Maximum byte length accepted for a raw URL passed to [`AllowedSchemes::validate_url`].
pub const MAX_URL_BYTES: usize = 8 * 1024;

/// Maximum byte length accepted for a local filesystem path passed to [`PathPolicy`].
pub const MAX_PATH_BYTES: usize = 4 * 1024;

/// Configurable allowlist preventing unsafe URL schemes (such as `javascript:` or `file:`)
/// from being passed to system launchers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedSchemes {
    schemes: BTreeSet<String>,
}

impl Default for AllowedSchemes {
    fn default() -> Self {
        Self::from_schemes(DEFAULT_ALLOWED_SCHEMES.iter().copied())
    }
}

impl AllowedSchemes {
    pub fn empty() -> Self {
        Self {
            schemes: BTreeSet::new(),
        }
    }

    pub fn from_schemes(schemes: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let mut set = BTreeSet::new();
        for scheme in schemes {
            if let Some(normalized) = normalize_scheme(scheme.as_ref()) {
                set.insert(normalized);
            }
        }
        Self { schemes: set }
    }

    pub fn allow(mut self, scheme: impl AsRef<str>) -> Self {
        if let Some(normalized) = normalize_scheme(scheme.as_ref()) {
            self.schemes.insert(normalized);
        }
        self
    }

    pub fn disallow(mut self, scheme: &str) -> Self {
        if let Some(normalized) = normalize_scheme(scheme) {
            self.schemes.remove(&normalized);
        }
        self
    }

    pub fn is_allowed(&self, scheme: &str) -> bool {
        normalize_scheme(scheme).is_some_and(|normalized| {
            !is_hard_denied_scheme(&normalized) && self.schemes.contains(&normalized)
        })
    }

    pub fn schemes(&self) -> impl Iterator<Item = &str> {
        self.schemes
            .iter()
            .map(String::as_str)
            .filter(|scheme| !is_hard_denied_scheme(scheme))
    }

    /// Parses `raw_url` and enforces bounds, control-character hygiene, hard unsafe-scheme
    /// blocking, and explicit allowlist membership.
    pub fn validate_url(&self, raw_url: &str) -> Result<Url, OpenerError> {
        if raw_url.len() > MAX_URL_BYTES
            || raw_url.chars().any(char::is_control)
            || raw_url.trim_start().starts_with('-')
        {
            return Err(OpenerError::InvalidUrl {
                url: raw_url.to_string(),
                source: url::ParseError::InvalidDomainCharacter,
            });
        }

        let parsed = Url::parse(raw_url).map_err(|source| OpenerError::InvalidUrl {
            url: raw_url.to_string(),
            source,
        })?;

        let scheme = parsed.scheme();
        if is_hard_denied_scheme(scheme) || !self.is_allowed(scheme) {
            return Err(OpenerError::BlockedScheme {
                scheme: scheme.to_string(),
                url: raw_url.to_string(),
            });
        }

        validate_parsed_url_safety(&parsed, raw_url)?;
        Ok(parsed)
    }
}

pub(crate) fn is_hard_denied_scheme(scheme: &str) -> bool {
    HARD_DENIED_URL_SCHEMES
        .iter()
        .any(|denied| denied.eq_ignore_ascii_case(scheme))
}

pub(crate) fn validate_parsed_url_safety(parsed: &Url, raw_url: &str) -> Result<(), OpenerError> {
    let serialized = parsed.as_str();
    if serialized.len() > MAX_URL_BYTES
        || serialized.starts_with('-')
        || serialized
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '"' | '\'' | '`'))
        || contains_percent_encoded_byte(serialized, 0x00)
    {
        return Err(OpenerError::InvalidUrl {
            url: raw_url.to_string(),
            source: url::ParseError::InvalidDomainCharacter,
        });
    }

    match parsed.scheme() {
        "http" | "https" => {
            if parsed.host_str().is_none_or(str::is_empty) {
                return Err(OpenerError::InvalidUrl {
                    url: raw_url.to_string(),
                    source: url::ParseError::EmptyHost,
                });
            }
        }
        "mailto" => {
            let recipient = parsed.path();
            if recipient.trim().is_empty()
                || recipient.starts_with('-')
                || contains_percent_encoded_byte(recipient, 0x0a)
                || contains_percent_encoded_byte(recipient, 0x0d)
            {
                return Err(OpenerError::InvalidUrl {
                    url: raw_url.to_string(),
                    source: url::ParseError::InvalidDomainCharacter,
                });
            }
        }
        _ => {}
    }

    Ok(())
}

fn contains_percent_encoded_byte(haystack: &str, target: u8) -> bool {
    let bytes = haystack.as_bytes();
    let mut idx = 0;
    while idx + 2 < bytes.len() {
        if bytes[idx] == b'%'
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[idx + 1]), hex_nibble(bytes[idx + 2]))
            && ((hi << 4) | lo) == target
        {
            return true;
        }
        idx += 1;
    }
    false
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn normalize_scheme(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(':');
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
        return None;
    }
    let lowered = trimmed.to_ascii_lowercase();
    if is_hard_denied_scheme(&lowered) {
        return None;
    }
    Some(lowered)
}

/// Validates a local path string for control characters, NUL bytes, length bounds, and
/// leading `-` CLI option injection before touching the filesystem or spawning a launcher.
///
/// Empty paths (`""`) pass this lexical pre-check so [`crate::OpenerPlugin::open_path`] reports
/// [`OpenerError::PathNotFound`] consistently across platforms.
pub(crate) fn validate_local_path_hygiene(path: &Path) -> Result<(), OpenerError> {
    let raw_os = path.as_os_str();
    if raw_os.is_empty() {
        return Ok(());
    }
    if raw_os.len() > MAX_PATH_BYTES {
        return Err(OpenerError::ExecutionFailed {
            target: path.display().to_string(),
            message: format!("path exceeds maximum allowed length of {MAX_PATH_BYTES} bytes"),
        });
    }

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = raw_os.as_bytes();
        if bytes.contains(&0) {
            return Err(OpenerError::ExecutionFailed {
                target: path.display().to_string(),
                message: "path must not contain NUL bytes".to_string(),
            });
        }
        if bytes.first() == Some(&b'-') {
            return Err(OpenerError::ExecutionFailed {
                target: path.display().to_string(),
                message: "leading `-` option-like paths are blocked to prevent argument injection"
                    .to_string(),
            });
        }
    }

    let lossy = path.to_string_lossy();
    if lossy.chars().any(char::is_control) {
        return Err(OpenerError::ExecutionFailed {
            target: path.display().to_string(),
            message: "path must not contain control characters or NUL bytes".to_string(),
        });
    }
    if lossy.starts_with('-') || (lossy.trim_start().starts_with('-') && !path.is_absolute()) {
        return Err(OpenerError::ExecutionFailed {
            target: path.display().to_string(),
            message: "leading `-` option-like paths are blocked to prevent argument injection"
                .to_string(),
        });
    }
    if is_windows_explorer_switch(&lossy) {
        return Err(OpenerError::ExecutionFailed {
            target: path.display().to_string(),
            message: "Windows Explorer command switches are not valid paths".to_string(),
        });
    }

    Ok(())
}

pub(crate) fn is_windows_explorer_switch(raw: &str) -> bool {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    matches!(lower.as_str(), "/e" | "/n" | "/separate")
        || lower.starts_with("/select,")
        || lower.starts_with("/select ")
        || lower.starts_with("/root,")
        || lower.starts_with("/root ")
}

/// File extensions blocked by [`PathPolicy`] unless executable opens are explicitly enabled.
pub const BLOCKED_EXECUTABLE_EXTENSIONS: &[&str] = &[
    "exe",
    "bat",
    "cmd",
    "ps1",
    "sh",
    "command",
    "app",
    "msi",
    "vbs",
    "scr",
    "com",
    "pif",
    "desktop",
    "dmg",
    "pkg",
    "lnk",
    "jar",
    "applescript",
    "workflow",
];

/// Local-path policy for [`crate::OpenerPlugin::open_path`] and [`crate::OpenerPlugin::reveal_path`].
///
/// By default ([`PathPolicy::default`]), executable and script extensions (as well as executable
/// permission bits after symlink resolution) are blocked across local paths, while directory-root
/// sandboxing is inactive (`is_root_restricted() == false`).
///
/// Calling [`PathPolicy::with_allowed_roots`] (or [`PathPolicy::deny_all_roots`]) enables
/// **fail-closed** root sandboxing (`is_root_restricted() == true`): the canonicalized target must
/// reside inside at least one non-empty, non-symlink canonical root. Passing an empty root list
/// (or roots that are empty, symlinks, or fail canonicalization) rejects every local path with
/// [`OpenerError::OutsideAllowedRoot`] instead of silently disabling the sandbox.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathPolicy {
    pub(crate) allow_executables: bool,
    pub(crate) roots_restricted: bool,
    pub(crate) allowed_roots: Vec<PathBuf>,
}

impl PathPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opts in to opening executable and script paths. The default is `false`.
    pub fn allow_executables(mut self, allow: bool) -> Self {
        self.allow_executables = allow;
        self
    }

    /// Enables fail-closed root sandboxing and restricts local opens/reveals to `roots`.
    ///
    /// If `roots` is empty (or none of the roots can be canonicalized as a non-symlink directory),
    /// every local path validation fails closed with [`OpenerError::OutsideAllowedRoot`]. Use
    /// [`Self::without_root_restriction`] to explicitly opt out of root sandboxing.
    pub fn with_allowed_roots(
        mut self,
        roots: impl IntoIterator<Item = impl Into<PathBuf>>,
    ) -> Self {
        self.roots_restricted = true;
        self.allowed_roots = roots.into_iter().map(Into::into).collect();
        self
    }

    /// Enables fail-closed root sandboxing with zero permitted roots, denying all local paths.
    pub fn deny_all_roots(self) -> Self {
        self.with_allowed_roots(std::iter::empty::<PathBuf>())
    }

    /// Explicitly disables directory-root sandboxing while preserving executable restrictions.
    pub fn without_root_restriction(mut self) -> Self {
        self.roots_restricted = false;
        self.allowed_roots.clear();
        self
    }

    pub fn allows_executables(&self) -> bool {
        self.allow_executables
    }

    /// Returns `true` when fail-closed directory-root sandboxing is active.
    pub fn is_root_restricted(&self) -> bool {
        self.roots_restricted
    }

    pub fn allowed_roots(&self) -> &[PathBuf] {
        &self.allowed_roots
    }

    pub fn validate(&self, path: &Path) -> Result<(), OpenerError> {
        self.validate_with(path, &StdFsProbe)
    }

    /// Runs the same checks as [`Self::validate`] but resolves paths through `backend`, so
    /// virtual backends (e.g. `MockIoOpenerBackend`) never touch the host filesystem.
    pub(crate) fn validate_with_backend<B: OpenerBackend + ?Sized>(
        &self,
        path: &Path,
        backend: &B,
    ) -> Result<(), OpenerError> {
        self.validate_with(path, &BackendProbe(backend))
    }

    fn validate_with(&self, path: &Path, fs: &dyn FsProbe) -> Result<(), OpenerError> {
        validate_local_path_hygiene(path)?;

        if !self.allow_executables && path_has_blocked_executable_extension(path) {
            return Err(OpenerError::BlockedExecutable {
                path: path.to_path_buf(),
            });
        }

        let enforce_roots = self.roots_restricted || !self.allowed_roots.is_empty();
        if enforce_roots && self.allowed_roots.is_empty() {
            return Err(OpenerError::OutsideAllowedRoot {
                path: path.to_path_buf(),
            });
        }

        // Canonicalize whenever possible so symlinks (e.g. `safe.txt -> evil.sh`)
        // cannot bypass the executable extension or Unix mode-bit checks.
        let canonical = match fs.canonicalize(path) {
            Ok(resolved) => Some(resolved),
            Err(source) => {
                if enforce_roots {
                    return Err(if source.kind() == std::io::ErrorKind::NotFound {
                        OpenerError::PathNotFound {
                            path: path.to_path_buf(),
                        }
                    } else {
                        OpenerError::ExecutionFailed {
                            target: path.display().to_string(),
                            message: source.to_string(),
                        }
                    });
                }
                None
            }
        };

        if let Some(ref candidate) = canonical {
            if !self.allow_executables
                && (path_has_blocked_executable_extension(candidate) || fs.is_executable(candidate))
            {
                return Err(OpenerError::BlockedExecutable {
                    path: path.to_path_buf(),
                });
            }

            if enforce_roots {
                let inside = self.allowed_roots.iter().any(|root| {
                    if root.as_os_str().is_empty()
                        || root.to_string_lossy().trim().is_empty()
                        || fs.is_symlink(root)
                    {
                        return false;
                    }
                    let Ok(canonical_root) = fs.canonicalize(root) else {
                        return false;
                    };
                    !canonical_root.as_os_str().is_empty() && candidate.starts_with(&canonical_root)
                });
                if !inside {
                    return Err(OpenerError::OutsideAllowedRoot {
                        path: path.to_path_buf(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Filesystem queries needed by [`PathPolicy`], abstracted so backends can virtualize them.
trait FsProbe {
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf>;
    fn is_executable(&self, path: &Path) -> bool;
    fn is_symlink(&self, path: &Path) -> bool;
}

struct StdFsProbe;

impl FsProbe for StdFsProbe {
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        std_canonicalize(path)
    }

    fn is_executable(&self, path: &Path) -> bool {
        std_is_executable(path)
    }

    fn is_symlink(&self, path: &Path) -> bool {
        std_is_symlink(path)
    }
}

struct BackendProbe<'a, B: OpenerBackend + ?Sized>(&'a B);

impl<B: OpenerBackend + ?Sized> FsProbe for BackendProbe<'_, B> {
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.0.canonicalize_path(path)
    }

    fn is_executable(&self, path: &Path) -> bool {
        self.0.is_executable_path(path)
    }

    fn is_symlink(&self, path: &Path) -> bool {
        self.0.is_symlink_path(path)
    }
}

pub(crate) fn std_canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

/// Returns `true` when `path` itself is a symlink (missing paths are not symlinks).
pub(crate) fn std_is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

#[cfg(unix)]
pub(crate) fn std_is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111) != 0
}

#[cfg(not(unix))]
pub(crate) fn std_is_executable(_path: &Path) -> bool {
    false
}

fn path_has_blocked_executable_extension(path: &Path) -> bool {
    path.components().any(|component| {
        let Some(text) = component.as_os_str().to_str() else {
            return false;
        };
        let Some((_, ext)) = text.rsplit_once('.') else {
            return false;
        };
        !ext.is_empty()
            && BLOCKED_EXECUTABLE_EXTENSIONS
                .iter()
                .any(|blocked| ext.eq_ignore_ascii_case(blocked))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_denied_schemes_and_control_char_urls_are_always_rejected() {
        let policy = AllowedSchemes::default()
            .allow("javascript")
            .allow("vbscript")
            .allow("data");
        assert!(!policy.is_allowed("javascript"));
        assert!(!policy.is_allowed("vbscript"));
        assert!(!policy.is_allowed("data"));

        for (raw, expected) in [
            ("javascript:alert(1)", "javascript"),
            ("vbscript:msgbox(1)", "vbscript"),
            ("data:text/html,<script>alert(1)</script>", "data"),
        ] {
            assert!(matches!(
                policy.validate_url(raw),
                Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == expected
            ));
        }

        let base = "https://draki.dev";
        for suffix in [
            "/\n--injected",
            "/\r--injected",
            "/\t--injected",
            "/\0evil",
            "/%00evil",
        ] {
            let candidate = format!("{base}{suffix}");
            assert!(
                matches!(
                    policy.validate_url(&candidate),
                    Err(OpenerError::InvalidUrl { .. })
                ),
                "expected InvalidUrl for {candidate:?}"
            );
        }

        for invalid in [
            "mailto:support@draki.dev%00--flag",
            "mailto:support@draki.dev%0d%0aBcc:a@b.com",
            "mailto:-option@draki.dev",
            "mailto:\" --gpu-launcher=calc@draki.dev",
        ] {
            assert!(
                matches!(
                    policy.validate_url(invalid),
                    Err(OpenerError::InvalidUrl { .. })
                ),
                "expected InvalidUrl for {invalid:?}"
            );
        }

        let dash_prefixed = format!("-{base}");
        assert!(matches!(
            policy.validate_url(&dash_prefixed),
            Err(OpenerError::InvalidUrl { .. })
        ));

        let oversized = format!("{base}/{}", "a".repeat(MAX_URL_BYTES));
        assert!(matches!(
            policy.validate_url(&oversized),
            Err(OpenerError::InvalidUrl { .. })
        ));
    }

    #[test]
    fn path_hygiene_rejects_control_chars_leading_dashes_and_explorer_switches() {
        let policy = PathPolicy::new();
        for bad in [
            "-rf",
            "--load-modules=/tmp/evil.so",
            " --help",
            "/tmp/evil\0name.txt",
            "/tmp/evil\nname.txt",
            "/tmp/evil\rname.txt",
            "/select,C:\\Windows\\System32\\calc.exe",
            "/root,C:\\Windows",
            "/separate",
        ] {
            assert!(
                matches!(
                    policy.validate(Path::new(bad)),
                    Err(OpenerError::ExecutionFailed { .. })
                ),
                "expected ExecutionFailed for unsafe path {bad:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_executable_cannot_bypass_path_policy() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("evil.sh");
        std::fs::write(&target, "#!/bin/sh\necho hi\n").unwrap();
        let link = tmp.path().join("safe.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let policy = PathPolicy::new().with_allowed_roots([tmp.path()]);
        assert!(matches!(
            policy.validate(&link),
            Err(OpenerError::BlockedExecutable { .. })
        ));

        // Even with empty allowed_roots, symlink target extension is still checked.
        let open_policy = PathPolicy::new();
        assert!(matches!(
            open_policy.validate(&link),
            Err(OpenerError::BlockedExecutable { .. })
        ));

        // Regular non-executable file with executable mode bits set is also blocked.
        let chmod_txt = tmp.path().join("script.txt");
        std::fs::write(&chmod_txt, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&chmod_txt, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(
            policy.validate(&chmod_txt),
            Err(OpenerError::BlockedExecutable { .. })
        ));
    }
}
