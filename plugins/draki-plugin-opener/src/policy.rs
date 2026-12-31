use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use url::Url;

use crate::OpenerError;

/// Default URL schemes permitted when opening external links.
pub const DEFAULT_ALLOWED_SCHEMES: &[&str] = &["http", "https", "mailto"];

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
        normalize_scheme(scheme).is_some_and(|normalized| self.schemes.contains(&normalized))
    }

    pub fn schemes(&self) -> impl Iterator<Item = &str> {
        self.schemes.iter().map(String::as_str)
    }

    /// Parses `raw_url` and enforces that its scheme is explicitly present in this allowlist.
    pub fn validate_url(&self, raw_url: &str) -> Result<Url, OpenerError> {
        let parsed = Url::parse(raw_url).map_err(|source| OpenerError::InvalidUrl {
            url: raw_url.to_string(),
            source,
        })?;
        let scheme = parsed.scheme();
        if !self.is_allowed(scheme) {
            return Err(OpenerError::BlockedScheme {
                scheme: scheme.to_string(),
                url: raw_url.to_string(),
            });
        }
        Ok(parsed)
    }
}

fn normalize_scheme(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(':');
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_ascii_lowercase())
}

/// File extensions blocked by [`PathPolicy`] unless executable opens are explicitly enabled.
pub const BLOCKED_EXECUTABLE_EXTENSIONS: &[&str] = &[
    "exe", "bat", "cmd", "ps1", "sh", "command", "app", "msi", "vbs", "scr", "com", "pif",
];

/// Local-path policy for [`crate::OpenerPlugin::open_path`] and [`crate::OpenerPlugin::reveal_path`].
///
/// Executable and script extensions are blocked by default. When `allowed_roots` is non-empty,
/// the canonical path must stay inside one of those roots (symlink escapes are rejected).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathPolicy {
    pub(crate) allow_executables: bool,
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

    /// Restricts local opens to `roots`. An empty list disables the root check.
    pub fn with_allowed_roots(
        mut self,
        roots: impl IntoIterator<Item = impl Into<PathBuf>>,
    ) -> Self {
        self.allowed_roots = roots.into_iter().map(Into::into).collect();
        self
    }

    pub fn allows_executables(&self) -> bool {
        self.allow_executables
    }

    pub fn allowed_roots(&self) -> &[PathBuf] {
        &self.allowed_roots
    }

    pub fn validate(&self, path: &Path) -> Result<(), OpenerError> {
        if !self.allow_executables && path_has_blocked_executable_extension(path) {
            return Err(OpenerError::BlockedExecutable {
                path: path.to_path_buf(),
            });
        }
        if self.allowed_roots.is_empty() {
            return Ok(());
        }

        let candidate = std::fs::canonicalize(path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                OpenerError::PathNotFound {
                    path: path.to_path_buf(),
                }
            } else {
                OpenerError::ExecutionFailed {
                    target: path.display().to_string(),
                    message: source.to_string(),
                }
            }
        })?;

        let inside = self.allowed_roots.iter().any(|root| {
            let Ok(root_meta) = std::fs::symlink_metadata(root) else {
                return false;
            };
            if root_meta.file_type().is_symlink() {
                return false;
            }
            let Ok(canonical_root) = std::fs::canonicalize(root) else {
                return false;
            };
            candidate.starts_with(&canonical_root)
        });
        if !inside {
            return Err(OpenerError::OutsideAllowedRoot {
                path: path.to_path_buf(),
            });
        }
        Ok(())
    }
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
