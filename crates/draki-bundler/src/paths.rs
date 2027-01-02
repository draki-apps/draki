//! Path, identity, and symlink guards shared by platform packagers.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::error::{BundlerError, Result};

const HFS_MAX_VOLUME_NAME_UTF16_UNITS: usize = 255;

/// Rejects bundle identity strings that could escape a directory or inject a line.
pub fn validate_bundle_component(field: &str, value: &str) -> Result<()> {
    if value.is_empty()
        || value == "."
        || value.contains('\0')
        || value.contains('/')
        || value.contains('\\')
        || value.contains("..")
        || value.chars().any(|ch| ch.is_control())
    {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "{field} `{value}` must not be '.', empty, or contain '/', '\\', '..', NUL, or control characters"
            ),
        });
    }
    Ok(())
}

/// Validates an HFS+ / UDIF DMG volume name (`<= 255` UTF-16 code units, no `:`, `/`, `\`, `..`, or control chars).
pub fn validate_macos_volume_name(raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    validate_bundle_component("macos.volumeName", trimmed)?;
    if trimmed.contains(':') {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "macos.volumeName `{trimmed}` must not contain ':' (HFS+ path separator)"
            ),
        });
    }
    let utf16_len = trimmed.encode_utf16().count();
    if utf16_len > HFS_MAX_VOLUME_NAME_UTF16_UNITS {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "macos.volumeName `{trimmed}` exceeds {HFS_MAX_VOLUME_NAME_UTF16_UNITS} UTF-16 code units (got {utf16_len})"
            ),
        });
    }
    Ok(())
}

/// Cross-OS deterministic `OsStr` comparator ordering by UTF-8 lossy projection first,
/// breaking ties by raw `OsStr` bytes so Unix and Windows produce identical archive orderings.
pub fn cmp_os_str_deterministic(left: &OsStr, right: &OsStr) -> Ordering {
    left.to_string_lossy()
        .cmp(&right.to_string_lossy())
        .then_with(|| left.cmp(right))
}

/// Validates an RFC 3986 scheme (`[A-Za-z][A-Za-z0-9+.-]*`), allowing a trailing `://`.
pub fn validate_url_scheme(raw: &str) -> Result<()> {
    let scheme = raw.trim().trim_end_matches("://").trim();
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return Err(BundlerError::InvalidConfig {
            message: format!("url scheme `{raw}` is empty"),
        });
    };
    let valid = first.is_ascii_alphabetic()
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-'));
    if !valid || scheme.contains("..") {
        return Err(BundlerError::InvalidConfig {
            message: format!("url scheme `{raw}` must match RFC 3986 [A-Za-z][A-Za-z0-9+.-]*"),
        });
    }
    Ok(())
}

/// Ensures `child` is strictly inside `parent` before any destructive filesystem call.
pub fn ensure_strictly_inside(parent: &Path, child: &Path) -> Result<()> {
    let parent_norm = absolute_lexical(parent);
    let child_norm = absolute_lexical(child);
    if parent_norm == child_norm || !child_norm.starts_with(&parent_norm) {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "refusing to touch {} because it is not strictly inside {}",
                child.display(),
                parent.display()
            ),
        });
    }
    Ok(())
}

/// Resolves a configured asset, icon, framework, entitlements, or public directory path and
/// verifies that it stays strictly inside `project_dir` without `..` traversal or escaping symlinks.
pub fn resolve_within_project(
    project_dir: &Path,
    candidate: &Path,
    field: &str,
) -> Result<PathBuf> {
    let raw = candidate.to_string_lossy();
    if candidate.as_os_str().is_empty() || raw.trim().is_empty() || raw.contains('\0') {
        return Err(BundlerError::InvalidConfig {
            message: format!("{field} path must not be empty or contain NUL bytes"),
        });
    }
    if candidate
        .components()
        .any(|comp| matches!(comp, Component::ParentDir))
        || raw.split(['/', '\\']).any(|seg| seg == "..")
    {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "refusing {field} path `{}` containing `..` traversal outside project root",
                candidate.display()
            ),
        });
    }

    let project_norm = absolute_lexical(project_dir);
    let candidate_joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        project_dir.join(candidate)
    };
    let candidate_norm = absolute_lexical(&candidate_joined);
    if candidate_norm == project_norm || !candidate_norm.starts_with(&project_norm) {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "refusing {field} path `{}` outside project root {}",
                candidate.display(),
                project_dir.display()
            ),
        });
    }

    let rel =
        candidate_norm
            .strip_prefix(&project_norm)
            .map_err(|_| BundlerError::InvalidConfig {
                message: format!(
                    "refusing {field} path `{}` outside project root {}",
                    candidate.display(),
                    project_dir.display()
                ),
            })?;

    let canon_project = fs::canonicalize(project_dir).ok();
    let mut cursor = project_dir.to_path_buf();
    for comp in rel.components() {
        let Component::Normal(segment) = comp else {
            continue;
        };
        cursor.push(segment);
        match fs::symlink_metadata(&cursor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let mut stack = Vec::new();
                    classify_within(project_dir, &cursor, &mut stack)?;
                }
                if let (Some(canon_root), Ok(canon_cur)) =
                    (canon_project.as_deref(), fs::canonicalize(&cursor))
                    && canon_cur != canon_root
                    && !canon_cur.starts_with(canon_root)
                {
                    return Err(BundlerError::InvalidConfig {
                        message: format!(
                            "symlink target {} in {field} escapes {}",
                            cursor.display(),
                            project_dir.display()
                        ),
                    });
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => break,
            Err(err) => return Err(BundlerError::io(&cursor, err)),
        }
    }

    Ok(project_dir.join(rel))
}

/// Removes `child` only after proving it stays strictly inside `parent`.
///
/// Clears read-only mode bits on non-symlink descendants first so re-bundling over read-only
/// staged assets (`0o444` files / `0o555` directories) succeeds deterministically.
pub fn remove_dir_within(parent: &Path, child: &Path) -> Result<()> {
    ensure_strictly_inside(parent, child)?;
    let meta = match fs::symlink_metadata(child) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(BundlerError::io(child, err)),
    };
    // Never `remove_dir_all` through a symlink; unlink it so later creates stay inside `parent`.
    if meta.file_type().is_symlink() {
        fs::remove_file(child).map_err(|err| BundlerError::io(child, err))?;
        return Ok(());
    }
    if meta.is_dir() {
        if let (Ok(canon_parent), Ok(canon_child)) =
            (fs::canonicalize(parent), fs::canonicalize(child))
        {
            ensure_strictly_inside(&canon_parent, &canon_child)?;
        }
        force_remove_dir_all(child).map_err(|err| BundlerError::io(child, err))?;
        return Ok(());
    }
    clear_readonly_non_symlink(child, &meta);
    fs::remove_file(child).map_err(|err| BundlerError::io(child, err))?;
    Ok(())
}

/// Recursively makes non-symlink directories/files writable before calling `fs::remove_dir_all`.
pub(crate) fn force_remove_dir_all(dir: &Path) -> io::Result<()> {
    make_tree_writable_non_symlink(dir);
    fs::remove_dir_all(dir)
}

fn make_tree_writable_non_symlink(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    clear_readonly_non_symlink(path, &meta);
    if meta.is_dir()
        && let Ok(entries) = fs::read_dir(path)
    {
        for entry in entries.flatten() {
            make_tree_writable_non_symlink(&entry.path());
        }
    }
}

fn clear_readonly_non_symlink(path: &Path, meta: &fs::Metadata) {
    if meta.file_type().is_symlink() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let current = meta.permissions().mode() & 0o777;
        let needed = if meta.is_dir() {
            current | 0o700
        } else {
            current | 0o200
        };
        if needed != current {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(needed));
        }
    }
    #[cfg(not(unix))]
    {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

/// File mode preserved for bundled resources: executable files stay `0o755`, others `0o644`.
pub fn bundled_file_mode(meta: &fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 {
            0o755
        } else {
            0o644
        }
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        0o644
    }
}

/// Single-quote a shell word, escaping embedded quotes.
pub fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Strips CR/LF/NUL so a desktop or control field cannot break out of its line.
pub fn strip_line_breaks(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if matches!(ch, '\r' | '\n' | '\0') {
                ' '
            } else {
                ch
            }
        })
        .collect()
}

/// Returns `true` for macOS Finder `.DS_Store` or AppleDouble `._*` sidecar entries
/// that must never be copied into bundles, tarballs, staging trees, or directory hashes.
pub fn is_macos_metadata_junk(file_name: &OsStr) -> bool {
    let bytes = file_name.as_encoded_bytes();
    bytes == b".DS_Store" || bytes.starts_with(b"._")
}

#[derive(Debug)]
pub enum ClassifiedPath {
    File,
    Dir,
    /// `link_target` is the raw relative link text; `resolved` stays inside `root`.
    Symlink {
        link_target: PathBuf,
        resolved: PathBuf,
    },
}

/// Classifies `path` and rejects absolute, escaping, or cyclic symlinks.
pub fn classify_within(
    root: &Path,
    path: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<ClassifiedPath> {
    let meta = fs::symlink_metadata(path).map_err(|err| BundlerError::io(path, err))?;
    if meta.file_type().is_symlink() {
        let (link_target, resolved) = resolve_symlink_within(root, path, stack)?;
        return Ok(ClassifiedPath::Symlink {
            link_target,
            resolved,
        });
    }
    remember_visit(path, stack)?;
    if meta.is_dir() {
        Ok(ClassifiedPath::Dir)
    } else if meta.is_file() {
        Ok(ClassifiedPath::File)
    } else {
        Err(BundlerError::InvalidConfig {
            message: format!("unsupported file type at {}", path.display()),
        })
    }
}

fn resolve_symlink_within(
    root: &Path,
    link_path: &Path,
    stack: &[PathBuf],
) -> Result<(PathBuf, PathBuf)> {
    let mut seen = HashSet::new();
    let mut current = link_path.to_path_buf();
    let mut first_target = None;
    let original = normalize_lexical(link_path);
    for _ in 0..32 {
        let key = normalize_lexical(&current);
        if !seen.insert(key.clone()) || stack.iter().any(|existing| existing == &key) {
            return Err(BundlerError::InvalidConfig {
                message: format!("cyclic symlink at {}", link_path.display()),
            });
        }
        let meta = fs::symlink_metadata(&current).map_err(|err| BundlerError::io(&current, err))?;
        if !meta.file_type().is_symlink() {
            let resolved = key;
            ensure_strictly_inside_or_equal(root, &resolved)?;
            if meta.is_dir() && (resolved == original || original.starts_with(&resolved)) {
                return Err(BundlerError::InvalidConfig {
                    message: format!("cyclic symlink at {}", link_path.display()),
                });
            }
            let link_target = first_target.unwrap_or_else(|| resolved.clone());
            return Ok((link_target, resolved));
        }
        let target = fs::read_link(&current).map_err(|err| BundlerError::io(&current, err))?;
        if first_target.is_none() {
            first_target = Some(target.clone());
        }
        if target.is_absolute()
            || target
                .components()
                .any(|component| matches!(component, Component::RootDir | Component::Prefix(_)))
        {
            return Err(BundlerError::InvalidConfig {
                message: format!(
                    "refusing absolute symlink {} -> {}",
                    link_path.display(),
                    target.display()
                ),
            });
        }
        let parent = current.parent().unwrap_or(Path::new("."));
        current = join_within(root, parent, &target)?;
    }
    Err(BundlerError::InvalidConfig {
        message: format!("cyclic symlink at {}", link_path.display()),
    })
}

fn remember_visit(path: &Path, stack: &mut Vec<PathBuf>) -> Result<()> {
    let key = fs::canonicalize(path).unwrap_or_else(|_| normalize_lexical(path));
    if stack.iter().any(|existing| existing == &key) {
        return Err(BundlerError::InvalidConfig {
            message: format!("cyclic path at {}", path.display()),
        });
    }
    stack.push(key);
    Ok(())
}

fn ensure_strictly_inside_or_equal(root: &Path, path: &Path) -> Result<()> {
    let root_norm = absolute_lexical(root);
    let path_norm = absolute_lexical(path);
    if path_norm == root_norm || path_norm.starts_with(&root_norm) {
        Ok(())
    } else {
        Err(BundlerError::InvalidConfig {
            message: format!(
                "symlink target {} escapes {}",
                path.display(),
                root.display()
            ),
        })
    }
}

fn join_within(root: &Path, base: &Path, target: &Path) -> Result<PathBuf> {
    let root_norm = absolute_lexical(root);
    let base_norm = absolute_lexical(base);
    if base_norm != root_norm && !base_norm.starts_with(&root_norm) {
        return Err(BundlerError::InvalidConfig {
            message: format!("path {} is outside {}", base.display(), root.display()),
        });
    }
    let mut out = base_norm;
    for component in target.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(segment) => out.push(segment),
            Component::ParentDir => {
                if out == root_norm || !out.pop() {
                    return Err(BundlerError::InvalidConfig {
                        message: format!(
                            "symlink target {} escapes {}",
                            target.display(),
                            root.display()
                        ),
                    });
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(BundlerError::InvalidConfig {
                    message: format!("refusing absolute symlink target {}", target.display()),
                });
            }
        }
    }
    ensure_strictly_inside_or_equal(root, &out)?;
    Ok(out)
}

pub(crate) fn absolute_lexical(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    normalize_lexical(&absolute)
}

pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn shell_single_quote_escapes_embedded_quotes() {
        assert_eq!(shell_single_quote("app"), "'app'");
        assert_eq!(shell_single_quote("a'b"), "'a'\"'\"'b'");
    }

    #[test]
    fn detects_macos_ds_store_and_apple_double_junk() {
        assert!(is_macos_metadata_junk(OsStr::new(".DS_Store")));
        assert!(is_macos_metadata_junk(OsStr::new("._Info.plist")));
        assert!(is_macos_metadata_junk(OsStr::new("._")));
        assert!(!is_macos_metadata_junk(OsStr::new(".VolumeIcon.icns")));
        assert!(!is_macos_metadata_junk(OsStr::new(".DirIcon")));
        assert!(!is_macos_metadata_junk(OsStr::new("AppIcon.icns")));
    }

    #[test]
    fn rejects_identity_volume_name_and_scheme_injection() {
        assert!(validate_bundle_component("productName", "My App").is_ok());
        assert!(validate_bundle_component("productName", "星火 Spark — Café").is_ok());
        assert!(validate_bundle_component("version", "1.2.3-beta.1").is_ok());
        assert!(validate_bundle_component("productName", ".").is_err());
        assert!(validate_bundle_component("productName", "..").is_err());
        assert!(validate_bundle_component("productName", "../etc").is_err());
        assert!(validate_bundle_component("productName", "a/b").is_err());
        assert!(validate_bundle_component("productName", "a\\b").is_err());
        assert!(validate_bundle_component("productName", "a\nb").is_err());
        assert!(validate_bundle_component("productName", "a\0b").is_err());

        assert!(validate_macos_volume_name("Draki Spark").is_ok());
        assert!(validate_macos_volume_name("   ").is_ok());
        assert!(validate_macos_volume_name("Classic:Path").is_err());
        assert!(validate_macos_volume_name("../Escape").is_err());
        assert!(validate_macos_volume_name(&"A".repeat(256)).is_err());

        assert!(validate_url_scheme("draki-sample").is_ok());
        assert!(validate_url_scheme("my.app+dev").is_ok());
        assert!(validate_url_scheme("draki://").is_ok());
        assert!(validate_url_scheme("1bad").is_err());
        assert!(validate_url_scheme("../x").is_err());
        assert!(validate_url_scheme("-evil").is_err());
    }

    #[test]
    fn resolve_within_project_rejects_traversal_outside_paths_and_escaping_symlinks() {
        let tmp = TempDir::new().unwrap();
        let project = tmp.path().join("project");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(project.join("assets")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(project.join("assets/ok.txt"), b"ok").unwrap();
        fs::write(outside.join("secret.txt"), b"secret").unwrap();

        assert_eq!(
            resolve_within_project(&project, Path::new("assets/ok.txt"), "resource").unwrap(),
            project.join("assets/ok.txt")
        );
        assert_eq!(
            resolve_within_project(&project, &project.join("assets/ok.txt"), "resource").unwrap(),
            project.join("assets/ok.txt")
        );

        for bad in [
            Path::new(""),
            Path::new("."),
            Path::new("../outside/secret.txt"),
            Path::new("assets/../../outside/secret.txt"),
            Path::new(r"assets\..\..\outside\secret.txt"),
            outside.join("secret.txt").as_path(),
            project.as_path(),
        ] {
            assert!(
                resolve_within_project(&project, bad, "resource").is_err(),
                "expected `{}` to be rejected",
                bad.display()
            );
        }

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, project.join("escape_dir")).unwrap();
            assert!(
                resolve_within_project(&project, Path::new("escape_dir/secret.txt"), "resource")
                    .is_err()
            );
            std::os::unix::fs::symlink("../outside/secret.txt", project.join("assets/escape_file"))
                .unwrap();
            assert!(
                resolve_within_project(&project, Path::new("assets/escape_file"), "resource")
                    .is_err()
            );
            std::os::unix::fs::symlink("ok.txt", project.join("assets/in_project_link")).unwrap();
            assert!(
                resolve_within_project(&project, Path::new("assets/in_project_link"), "resource")
                    .is_ok()
            );
        }
    }

    #[test]
    fn remove_dir_within_rejects_escape_and_deletes_readonly_children() {
        let tmp = TempDir::new().unwrap();
        let parent = tmp.path().join("out");
        let child = parent.join("app");
        let nested = child.join("readonly_dir");
        fs::create_dir_all(&nested).unwrap();
        let ro_file = nested.join("file");
        fs::write(&ro_file, b"x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&ro_file, fs::Permissions::from_mode(0o444)).unwrap();
            fs::set_permissions(&nested, fs::Permissions::from_mode(0o555)).unwrap();
        }
        remove_dir_within(&parent, &child).unwrap();
        assert!(!child.exists());
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        assert!(remove_dir_within(&parent, &outside).is_err());
        assert!(outside.exists());
    }

    #[cfg(unix)]
    #[test]
    fn remove_dir_within_unlinks_symlink_without_following_it() {
        let tmp = TempDir::new().unwrap();
        let parent = tmp.path().join("out");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&parent).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret"), b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, parent.join("app")).unwrap();
        remove_dir_within(&parent, &parent.join("app")).unwrap();
        assert!(outside.join("secret").is_file());
        assert!(!parent.join("app").exists());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_absolute_escaping_and_cyclic_symlinks() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("resources");
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::write(root.join("nested/file.txt"), b"ok").unwrap();
        fs::create_dir_all(tmp.path().join("outside")).unwrap();
        fs::write(tmp.path().join("outside/secret.txt"), b"nope").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", root.join("abs")).unwrap();
        std::os::unix::fs::symlink("../../outside/secret.txt", root.join("nested/escape")).unwrap();
        std::os::unix::fs::symlink(".", root.join("loop")).unwrap();

        let mut stack = Vec::new();
        assert!(matches!(
            classify_within(&root, &root.join("abs"), &mut stack),
            Err(BundlerError::InvalidConfig { ref message })
                if message.contains("refusing absolute symlink")
        ));
        stack.clear();
        assert!(matches!(
            classify_within(&root, &root.join("nested/escape"), &mut stack),
            Err(BundlerError::InvalidConfig { ref message }) if message.contains("escapes")
        ));
        stack.clear();
        assert!(matches!(
            classify_within(&root, &root.join("loop"), &mut stack),
            Err(BundlerError::InvalidConfig { ref message })
                if message.contains("cyclic symlink")
        ));
        stack.clear();
        std::os::unix::fs::symlink("file.txt", root.join("nested/ok")).unwrap();
        let classified = classify_within(&root, &root.join("nested/ok"), &mut stack).unwrap();
        assert!(matches!(classified, ClassifiedPath::Symlink { .. }));
    }
}
