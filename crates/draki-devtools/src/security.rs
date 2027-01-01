//! Security helpers for HTTP/WebSocket request validation, constant-time token auth,
//! release-build gating, and confined export path resolution.

use std::ffi::OsStr;
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use web_time::{SystemTime, UNIX_EPOCH};

static EXPORT_SEQ: AtomicU64 = AtomicU64::new(1);
static STAGING_SEQ: AtomicU64 = AtomicU64::new(1);

const HTTP_OWS: [char; 2] = [' ', '\t'];

/// Returns `true` when an environment toggle string is explicitly truthy (`1`, `true`, `yes`).
pub fn is_truthy_env(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes"
    )
}

/// Decides whether `DevToolsSession::start_from_env` is permitted in the active build profile.
///
/// Debug builds (`is_debug_build == true`) permit environment activation. Release builds deny
/// activation unless `DRAKI_DEVTOOLS_ALLOW_RELEASE` is explicitly truthy (`allow_release == true`).
pub fn should_start_from_env(is_debug_build: bool, allow_release: bool) -> bool {
    is_debug_build || allow_release
}

/// Validates a `Host` header value against loopback authorities (`127.0.0.1`, `localhost`, `[::1]`)
/// with an optional exact matching `:port` to prevent DNS rebinding attacks.
pub fn validate_host_header(host: &str, port: u16) -> Result<(), &'static str> {
    let trimmed = host.trim_matches(HTTP_OWS);
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("invalid Host header");
    }

    let (host_part, port_part) = parse_authority(trimmed)?;
    if !is_loopback_host(host_part) {
        return Err("non-loopback Host header rejected");
    }

    if let Some(port_str) = port_part
        && !is_matching_port(port_str, port)
    {
        return Err("Host header port mismatch");
    }

    Ok(())
}

/// Validates the request's `Host` header, permitting an absent `Host` header only for `HTTP/1.0`.
pub fn validate_request_host(
    host: Option<&str>,
    http_version: &str,
    port: u16,
) -> Result<(), &'static str> {
    match host {
        Some(value) => validate_host_header(value, port),
        None if http_version.eq_ignore_ascii_case("HTTP/1.0") => Ok(()),
        None => Err("missing Host header"),
    }
}

/// Validates an optional browser `Origin` header against exact same-origin loopback authorities.
///
/// An absent `Origin` header is allowed so local CLI tools, `curl`, and test drivers continue to
/// work. Any present `Origin` header must match `http://127.0.0.1:<port>`, `http://localhost:<port>`,
/// or `http://[::1]:<port>` (omitting `:80` is permitted only when `port == 80`).
pub fn validate_origin_header(origin: Option<&str>, port: u16) -> Result<(), &'static str> {
    let Some(raw) = origin else {
        return Ok(());
    };
    let trimmed = raw.trim_matches(HTTP_OWS);
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("null")
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("invalid Origin header");
    }

    let Some((scheme, authority)) = trimmed.split_once("://") else {
        return Err("malformed Origin header");
    };
    if !scheme.eq_ignore_ascii_case("http") {
        return Err("non-http Origin rejected");
    }
    if authority.is_empty()
        || authority
            .bytes()
            .any(|b| matches!(b, b'/' | b'?' | b'#' | b'@'))
    {
        return Err("malformed Origin authority");
    }

    let (host_part, port_part) = parse_authority(authority)?;
    if !is_loopback_host(host_part) {
        return Err("foreign Origin rejected");
    }

    match port_part {
        Some(port_str) if is_matching_port(port_str, port) => Ok(()),
        None if port == 80 => Ok(()),
        _ => Err("Origin port mismatch"),
    }
}

/// Compares two non-empty token strings in constant time using `aws-lc-rs`.
#[cfg(not(target_arch = "wasm32"))]
pub fn constant_time_token_eq(provided: &str, expected: &str) -> bool {
    if provided.is_empty() || expected.is_empty() {
        return false;
    }
    aws_lc_rs::constant_time::verify_slices_are_equal(provided.as_bytes(), expected.as_bytes())
        .is_ok()
}

/// Authorizes an HTTP API request using `Authorization: Bearer <token>` when a token is configured.
#[cfg(not(target_arch = "wasm32"))]
pub fn authorize_http_request(
    expected_token: Option<&str>,
    authorization_header: Option<&str>,
) -> Result<(), &'static str> {
    let Some(expected) = expected_token else {
        return Ok(());
    };
    let Some(provided) = extract_bearer_token(authorization_header) else {
        return Err("unauthorized");
    };
    if constant_time_token_eq(provided, expected) {
        Ok(())
    } else {
        Err("unauthorized")
    }
}

/// Authorizes a WebSocket upgrade request via `Authorization: Bearer <token>` or `?token=<token>`.
#[cfg(not(target_arch = "wasm32"))]
pub fn authorize_ws_request(
    expected_token: Option<&str>,
    authorization_header: Option<&str>,
    query: Option<&str>,
) -> Result<(), &'static str> {
    let Some(expected) = expected_token else {
        return Ok(());
    };

    if let Some(auth) = authorization_header {
        return match extract_bearer_token(Some(auth)) {
            Some(provided) if constant_time_token_eq(provided, expected) => Ok(()),
            _ => Err("unauthorized"),
        };
    }

    match extract_query_param(query, "token") {
        Some(provided) if constant_time_token_eq(&provided, expected) => Ok(()),
        _ => Err("unauthorized"),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn extract_bearer_token(authorization_header: Option<&str>) -> Option<&str> {
    let header = authorization_header?.trim_matches(HTTP_OWS);
    if header.chars().any(|c| c.is_control() && c != '\t') {
        return None;
    }
    let (scheme, rest) = header.split_once(HTTP_OWS)?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim_start_matches(HTTP_OWS);
    if token.is_empty() || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(token)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn extract_query_param(query: Option<&str>, target_key: &str) -> Option<String> {
    let query = query?;
    let mut found: Option<String> = None;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let Some((raw_key, raw_val)) = pair.split_once('=') else {
            continue;
        };
        if raw_key == target_key {
            // Reject duplicate token query parameters to prevent parameter pollution.
            if found.is_some() {
                return None;
            }
            let decoded = percent_decode(raw_val)?;
            if decoded.is_empty() {
                return None;
            }
            found = Some(decoded);
        }
    }
    found
}

#[cfg(not(target_arch = "wasm32"))]
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_authority(authority: &str) -> Result<(&str, Option<&str>), &'static str> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some(end_bracket) = rest.find(']') else {
            return Err("malformed IPv6 authority");
        };
        let host_part = &authority[..=end_bracket + 1];
        let after = &rest[end_bracket + 1..];
        let port_part = if after.is_empty() {
            None
        } else if let Some(p) = after.strip_prefix(':') {
            Some(p)
        } else {
            return Err("invalid authority suffix");
        };
        Ok((host_part, port_part))
    } else if let Some((h, p)) = authority.split_once(':') {
        Ok((h, Some(p)))
    } else {
        Ok((authority, None))
    }
}

fn is_loopback_host(host: &str) -> bool {
    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") || host == "[::1]"
}

fn is_matching_port(port_str: &str, expected: u16) -> bool {
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if port_str.len() > 1 && port_str.starts_with('0') {
        return false;
    }
    port_str.parse::<u16>().ok() == Some(expected)
}

#[cfg(unix)]
fn current_uid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: `geteuid` is a thread-safe POSIX syscall with no preconditions or memory side effects.
    unsafe { geteuid() }
}

/// Returns the default per-user export directory for recorded traces and videos.
pub fn default_export_dir() -> PathBuf {
    #[cfg(unix)]
    {
        std::env::temp_dir().join(format!("draki-traces-uid-{}", current_uid()))
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir().join("draki-traces")
    }
}

/// Ensures `dir` exists as a non-symlink directory owned by the current user with `0o700`
/// permissions on Unix (verified by `(dev, ino)` across permission tightening), and returns its
/// canonical path.
#[cfg(unix)]
pub fn ensure_secure_export_dir(dir: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    // Strip trailing `/` and `/.` so POSIX `lstat` inspects the symlink itself instead of following it.
    let normalized_dir: PathBuf = dir.components().collect();
    if normalized_dir.as_os_str().is_empty() {
        return Err("allowed export directory must not be empty".to_string());
    }

    let expected_uid = current_uid();
    let create_err = match std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&normalized_dir)
    {
        Ok(()) => None,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => None,
        Err(err) => Some(err),
    };

    let meta = match std::fs::symlink_metadata(&normalized_dir) {
        Ok(meta) => meta,
        Err(err) => {
            let source = create_err.unwrap_or(err);
            return Err(format!(
                "failed to prepare allowed export directory: {source}"
            ));
        }
    };
    if meta.file_type().is_symlink() {
        return Err("allowed export directory must not be a symlink".to_string());
    }
    if !meta.is_dir() {
        return Err("allowed export directory must be a directory".to_string());
    }
    if meta.uid() != expected_uid {
        return Err(format!(
            "allowed export directory is owned by uid {}, expected uid {expected_uid}",
            meta.uid()
        ));
    }

    let mode = meta.mode() & 0o777;
    if mode & 0o022 != 0 {
        return Err(format!(
            "allowed export directory has group/world-writable permissions {mode:#05o}; expected owner-only access (0o700)"
        ));
    }
    if mode & 0o077 != 0 {
        let dir_fd = std::fs::File::open(&normalized_dir)
            .map_err(|err| format!("failed to open allowed export directory: {err}"))?;
        let fd_meta = dir_fd
            .metadata()
            .map_err(|err| format!("failed to stat allowed export directory fd: {err}"))?;
        if !fd_meta.is_dir()
            || fd_meta.dev() != meta.dev()
            || fd_meta.ino() != meta.ino()
            || fd_meta.uid() != expected_uid
            || (fd_meta.mode() & 0o022) != 0
        {
            return Err(
                "allowed export directory changed during security verification".to_string(),
            );
        }
        dir_fd
            .set_permissions(std::fs::Permissions::from_mode(0o700))
            .map_err(|err| {
                format!("failed to tighten allowed export directory permissions: {err}")
            })?;
        let verified = std::fs::symlink_metadata(&normalized_dir)
            .map_err(|err| format!("failed to re-stat allowed export directory: {err}"))?;
        if verified.file_type().is_symlink()
            || !verified.is_dir()
            || verified.dev() != fd_meta.dev()
            || verified.ino() != fd_meta.ino()
            || verified.uid() != expected_uid
            || (verified.mode() & 0o077) != 0
        {
            return Err(
                "allowed export directory failed post-chmod security verification".to_string(),
            );
        }
    }

    std::fs::canonicalize(&normalized_dir)
        .map_err(|err| format!("failed to canonicalize allowed export directory: {err}"))
}

#[cfg(not(unix))]
pub fn ensure_secure_export_dir(dir: &Path) -> Result<PathBuf, String> {
    let normalized_dir: PathBuf = dir.components().collect();
    if normalized_dir.as_os_str().is_empty() {
        return Err("allowed export directory must not be empty".to_string());
    }

    // Defer creation errors until `symlink_metadata` inspects the target so existing regular
    // files or symlinks are classified deterministically instead of surfacing OS AlreadyExists.
    let create_err = std::fs::create_dir_all(&normalized_dir).err();
    let meta = match std::fs::symlink_metadata(&normalized_dir) {
        Ok(meta) => meta,
        Err(err) => {
            let source = create_err.unwrap_or(err);
            return Err(format!(
                "failed to prepare allowed export directory: {source}"
            ));
        }
    };
    if meta.file_type().is_symlink() {
        return Err("allowed export directory must not be a symlink".to_string());
    }
    if !meta.is_dir() {
        return Err("allowed export directory must be a directory".to_string());
    }
    std::fs::canonicalize(&normalized_dir)
        .map_err(|err| format!("failed to canonicalize allowed export directory: {err}"))
}

/// Resolves and validates an export target strictly inside `allowed_dir`.
///
/// Enforces lexical containment before touching the filesystem, rejecting empty/control-char paths,
/// leading `-` on any path or component, `..` traversal, Windows drive/root prefixes on relative
/// paths, symlinks (live or dangling), existing directories, and targets outside `allowed_dir`.
pub fn resolve_safe_export_path(
    allowed_dir: &Path,
    raw_path: Option<&Path>,
    ext: &str,
) -> Result<PathBuf, String> {
    let clean_ext = validate_extension(ext)?;
    let canonical_base = ensure_secure_export_dir(allowed_dir)?;
    let normalized_allowed: PathBuf = allowed_dir.components().collect();

    let Some(raw) = raw_path else {
        let seq = EXPORT_SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let filename = format!("draki-export-{}-{ts}-{seq}.{clean_ext}", std::process::id());
        return Ok(canonical_base.join(filename));
    };

    let raw_str = validate_path_syntax(raw, true)?;
    let requested = Path::new(raw_str);
    let clean_requested = strip_windows_verbatim_prefix(requested);
    let clean_canonical_base = strip_windows_verbatim_prefix(&canonical_base);

    // Perform strict lexical containment BEFORE any filesystem metadata/canonicalize call so
    // out-of-root paths (including Windows UNC shares or non-existent host paths) never issue I/O.
    let relative = if requested.is_absolute() {
        requested
            .strip_prefix(&canonical_base)
            .or_else(|_| requested.strip_prefix(&normalized_allowed))
            .or_else(|_| clean_requested.strip_prefix(&clean_canonical_base))
            .map_err(|_| "export path resolves outside allowed export directory".to_string())?
    } else {
        if requested
            .components()
            .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
        {
            return Err("export path resolves outside allowed export directory".to_string());
        }
        requested
    };

    let mut segments: Vec<&OsStr> = Vec::new();
    for comp in relative.components() {
        match comp {
            Component::Normal(seg) => {
                validate_filename_component(seg)?;
                segments.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(
                    "export path must not contain parent directory traversal ('..')".to_string(),
                );
            }
            Component::Prefix(_) | Component::RootDir => {
                return Err("export path resolves outside allowed export directory".to_string());
            }
        }
    }

    let Some((&file_name, parent_segments)) = segments.split_last() else {
        return Err("export path must include a file name".to_string());
    };

    let mut existing_parent = canonical_base.clone();
    let mut missing_segments: Vec<&OsStr> = Vec::new();
    let mut saw_missing = false;

    for &seg in parent_segments {
        if saw_missing {
            missing_segments.push(seg);
            continue;
        }
        let next = existing_parent.join(seg);
        match std::fs::symlink_metadata(&next) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err("export path must not traverse a symlink".to_string());
                }
                if !meta.is_dir() {
                    return Err("export path parent must be a directory".to_string());
                }
                existing_parent = next;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                saw_missing = true;
                missing_segments.push(seg);
            }
            Err(err) => {
                return Err(format!("failed to inspect export path parent: {err}"));
            }
        }
    }

    let canonical_parent = std::fs::canonicalize(&existing_parent)
        .map_err(|err| format!("failed to canonicalize export path parent: {err}"))?;
    if !canonical_parent.starts_with(&canonical_base) {
        return Err("export path resolves outside allowed export directory".to_string());
    }

    let mut resolved_parent = canonical_parent;
    for seg in missing_segments {
        resolved_parent.push(seg);
    }
    let resolved = resolved_parent.join(file_name);

    if !resolved.starts_with(&canonical_base) {
        return Err("export path resolves outside allowed export directory".to_string());
    }
    reject_existing_symlink_or_dir(&resolved)?;

    Ok(resolved)
}

/// Validates an output path for `ffmpeg` or local auto-export before creating directories or
/// spawning a subprocess.
pub fn validate_output_path_syntax_and_target(output_path: &Path) -> Result<(), String> {
    let _ = validate_path_syntax(output_path, false)?;
    let file_name = output_path
        .file_name()
        .ok_or_else(|| "export path must include a file name".to_string())?;
    validate_filename_component(file_name)?;
    reject_existing_symlink_or_dir(output_path)?;

    let parent = match output_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    check_missing_ancestor_symlinks(parent)?;
    Ok(())
}

/// Creates missing parent directories for a validated output path, canonicalizes the parent,
/// verifies the target is not a symlink or directory, and returns an absolute path safe to pass
/// to external tools such as `ffmpeg`.
pub fn prepare_canonical_output_path(output_path: &Path) -> Result<PathBuf, String> {
    validate_output_path_syntax_and_target(output_path)?;
    let file_name = output_path
        .file_name()
        .ok_or_else(|| "export path must include a file name".to_string())?;

    let parent = match output_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    if !parent.exists() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create export directory: {err}"))?;
    }

    let canonical_parent = std::fs::canonicalize(parent)
        .map_err(|err| format!("failed to canonicalize export directory: {err}"))?;
    let abs_output = canonical_parent.join(file_name);

    if !abs_output.is_absolute() {
        return Err("resolved export path must be absolute".to_string());
    }
    if abs_output
        .to_str()
        .is_none_or(|s| s.starts_with('-') || s.chars().any(char::is_control))
    {
        return Err("resolved export path is unsafe".to_string());
    }
    reject_existing_symlink_or_dir(&abs_output)?;
    Ok(abs_output)
}

/// Atomically reserves a unique owner-only (`0o600` on Unix) staging file inside `parent`,
/// closes the file handle immediately, and returns the staging path for external writers.
pub fn create_private_staging_file(parent: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(parent)?;
    let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
    let staging = parent.join(format!(".draki-export-tmp-{}-{seq}", std::process::id()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let _file = opts.open(&staging)?;
    Ok(staging)
}

/// Writes `bytes` to `target` via a private staging file in the same directory and atomic rename,
/// refusing to follow symlinks or overwrite directories.
pub fn write_file_atomically_no_symlink(target: &Path, bytes: &[u8]) -> io::Result<()> {
    reject_existing_symlink_or_dir(target)
        .map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?;

    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(parent)?;

    let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
    let staging = parent.join(format!(".draki-export-tmp-{}-{seq}", std::process::id()));

    let write_res = {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&staging)?;
        file.write_all(bytes).and_then(|()| file.flush())
    };
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&staging);
        return Err(err);
    }

    if let Err(msg) = reject_existing_symlink_or_dir(target) {
        let _ = std::fs::remove_file(&staging);
        return Err(io::Error::new(io::ErrorKind::InvalidInput, msg));
    }

    if let Err(err) = std::fs::rename(&staging, target) {
        let _ = std::fs::remove_file(&staging);
        return Err(err);
    }
    Ok(())
}

pub(crate) fn reject_existing_symlink_or_dir(path: &Path) -> Result<(), String> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err("export path must not be a symlink".to_string());
        }
        if meta.is_dir() {
            return Err("export path must be a file, not a directory".to_string());
        }
    }
    Ok(())
}

fn validate_extension(ext: &str) -> Result<&str, String> {
    let clean = ext.trim().trim_start_matches('.');
    if clean.is_empty()
        || clean.starts_with('-')
        || clean.contains("..")
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(format!("invalid export file extension: {ext}"));
    }
    Ok(clean)
}

fn validate_path_syntax(path: &Path, reject_parent_dir: bool) -> Result<&str, String> {
    if path.as_os_str().is_empty() {
        return Err("export path must not be empty".to_string());
    }
    let raw_str = path
        .to_str()
        .ok_or_else(|| "export path must be valid UTF-8".to_string())?;
    if raw_str.trim().is_empty() {
        return Err("export path must not be empty".to_string());
    }
    if raw_str.chars().any(char::is_control) {
        return Err("export path must not contain control characters".to_string());
    }
    if raw_str.starts_with('-') || raw_str.trim_start().starts_with('-') {
        return Err("export path must not start with '-'".to_string());
    }
    if raw_str == "."
        || raw_str.ends_with('/')
        || raw_str.ends_with('\\')
        || raw_str.ends_with("/.")
        || raw_str.ends_with("\\.")
    {
        return Err("export path must refer to a file, not a directory".to_string());
    }

    for component in path.components() {
        match component {
            Component::ParentDir if reject_parent_dir => {
                return Err(
                    "export path must not contain parent directory traversal ('..')".to_string(),
                );
            }
            Component::Normal(seg) => validate_filename_component(seg)?,
            _ => {}
        }
    }

    Ok(raw_str)
}

fn validate_filename_component(seg: &OsStr) -> Result<(), String> {
    let s = seg
        .to_str()
        .ok_or_else(|| "export path component must be valid UTF-8".to_string())?;
    if s.is_empty() || s == "." || s == ".." {
        return Err("export path contains invalid filename component".to_string());
    }
    if s.starts_with('-') || s.trim_start().starts_with('-') {
        return Err("export path component must not start with '-'".to_string());
    }
    if s.chars().any(char::is_control) {
        return Err("export path component must not contain control characters".to_string());
    }
    #[cfg(windows)]
    if s.contains(':') {
        return Err("export path component must not contain ':'".to_string());
    }
    Ok(())
}

fn check_missing_ancestor_symlinks(parent: &Path) -> Result<(), String> {
    // Accept existing directory parents (including OS aliases like macOS /tmp -> /private/tmp);
    // inspect missing chains so dangling symlink or non-directory ancestors are rejected.
    if parent.is_dir() {
        return Ok(());
    }
    let mut cur = parent;
    loop {
        match std::fs::symlink_metadata(cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err("export path must not traverse a dangling symlink".to_string());
                }
                if !meta.is_dir() {
                    return Err("export path parent must be a directory".to_string());
                }
                return Ok(());
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => match cur.parent() {
                Some(next) if !next.as_os_str().is_empty() => cur = next,
                _ => return Ok(()),
            },
            Err(err) => {
                return Err(format!("failed to inspect export path parent: {err}"));
            }
        }
    }
}

/// Strips Windows extended-length verbatim prefixes (`\\?\X:\...` or `\\?\UNC\...`) so external
/// tools such as `ffmpeg.exe` and non-verbatim lexical containment checks behave consistently.
pub(crate) fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path.to_path_buf();
    };
    if raw
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\UNC\"))
    {
        return PathBuf::from(format!(r"\\{}", &raw[8..]));
    }
    if let Some(drive_rest) = raw.strip_prefix(r"\\?\") {
        let bytes = drive_rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return PathBuf::from(drive_rest);
        }
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDirGuard;

    #[test]
    fn should_start_from_env_covers_all_four_build_and_override_combinations() {
        assert!(should_start_from_env(true, false));
        assert!(should_start_from_env(true, true));
        assert!(!should_start_from_env(false, false));
        assert!(should_start_from_env(false, true));
    }

    #[test]
    fn is_truthy_env_parses_standard_boolean_toggles() {
        for truthy in ["1", "true", "TRUE", " yes ", "Yes"] {
            assert!(is_truthy_env(truthy), "expected truthy for {truthy:?}");
        }
        for falsy in ["", "   ", "0", "false", "no", "2", "on"] {
            assert!(!is_truthy_env(falsy), "expected falsy for {falsy:?}");
        }
    }

    #[test]
    fn validate_host_header_allows_only_loopback_and_matching_port_with_exact_errors() {
        for valid in [
            "127.0.0.1",
            "127.0.0.1:9229",
            " \t127.0.0.1:9229\t ",
            "localhost",
            "LOCALHOST:9229",
            "[::1]",
            "[::1]:9229",
        ] {
            assert_eq!(
                validate_host_header(valid, 9229),
                Ok(()),
                "expected valid host {valid:?}"
            );
        }

        let invalid_cases: &[(&str, &str)] = &[
            ("", "invalid Host header"),
            ("   ", "invalid Host header"),
            ("127.0.0.1:9229\r", "invalid Host header"),
            ("127.0.0.1:9229\n", "invalid Host header"),
            ("\x0b127.0.0.1:9229", "invalid Host header"),
            ("\x0c127.0.0.1:9229", "invalid Host header"),
            ("\u{00a0}127.0.0.1:9229", "invalid Host header"),
            ("127.0.0.1:9229, evil.com", "invalid Host header"),
            ("127.0.0.1\r\nX-Injected: 1", "invalid Host header"),
            ("[::1", "malformed IPv6 authority"),
            ("[::1]extra", "invalid authority suffix"),
            ("evil.example", "non-loopback Host header rejected"),
            ("evil.example:9229", "non-loopback Host header rejected"),
            (
                "127.0.0.1.evil.example:9229",
                "non-loopback Host header rejected",
            ),
            (
                "localhost.evil.example:9229",
                "non-loopback Host header rejected",
            ),
            ("0.0.0.0:9229", "non-loopback Host header rejected"),
            ("127.0.0.1:9999", "Host header port mismatch"),
            ("127.0.0.1:", "Host header port mismatch"),
            ("127.0.0.1:09229", "Host header port mismatch"),
            ("127.0.0.1:+9229", "Host header port mismatch"),
            ("localhost:8080", "Host header port mismatch"),
            ("[::1]:8080", "Host header port mismatch"),
            ("127.0.0.1:9229/path", "Host header port mismatch"),
        ];
        for &(host, expected_err) in invalid_cases {
            let err = validate_host_header(host, 9229)
                .expect_err(&format!("expected invalid host {host:?}"));
            assert_eq!(err, expected_err, "unexpected error for host {host:?}");
        }

        // Absent Host is permitted ONLY for HTTP/1.0.
        assert_eq!(validate_request_host(None, "HTTP/1.0", 9229), Ok(()));
        assert_eq!(
            validate_request_host(None, "HTTP/1.1", 9229),
            Err("missing Host header")
        );
        assert_eq!(
            validate_request_host(Some("evil.example"), "HTTP/1.0", 9229),
            Err("non-loopback Host header rejected")
        );
    }

    #[test]
    fn validate_origin_header_blocks_foreign_null_control_and_port_mismatch_origins() {
        assert_eq!(validate_origin_header(None, 9229), Ok(()));

        for valid in [
            "http://127.0.0.1:9229",
            " \thttp://127.0.0.1:9229\t ",
            "http://localhost:9229",
            "http://LOCALHOST:9229",
            "http://[::1]:9229",
        ] {
            assert_eq!(
                validate_origin_header(Some(valid), 9229),
                Ok(()),
                "expected valid origin {valid:?}"
            );
        }

        // Port 80 allows omitted port per RFC 6454.
        assert_eq!(validate_origin_header(Some("http://127.0.0.1"), 80), Ok(()));
        assert_eq!(
            validate_origin_header(Some("http://localhost:80"), 80),
            Ok(())
        );

        let invalid_cases: &[(&str, &str)] = &[
            ("", "invalid Origin header"),
            ("null", "invalid Origin header"),
            ("NULL", "invalid Origin header"),
            ("http://127.0.0.1:9229\r", "invalid Origin header"),
            ("http://127.0.0.1:9229\n", "invalid Origin header"),
            ("\x0bhttp://127.0.0.1:9229", "invalid Origin header"),
            ("\u{00a0}http://127.0.0.1:9229", "invalid Origin header"),
            (
                "http://127.0.0.1:9229 http://evil.example",
                "invalid Origin header",
            ),
            ("not-a-url", "malformed Origin header"),
            ("https://evil.example", "non-http Origin rejected"),
            ("https://127.0.0.1:9229", "non-http Origin rejected"),
            ("file://localhost", "non-http Origin rejected"),
            ("http://127.0.0.1:9229/", "malformed Origin authority"),
            ("http://127.0.0.1:9229/path", "malformed Origin authority"),
            (
                "http://127.0.0.1:9229@evil.example",
                "malformed Origin authority",
            ),
            ("http://evil.example:9229", "foreign Origin rejected"),
            ("http://127.0.0.1:9999", "Origin port mismatch"),
            ("http://127.0.0.1", "Origin port mismatch"),
            ("http://localhost", "Origin port mismatch"),
        ];
        for &(origin, expected_err) in invalid_cases {
            let err = validate_origin_header(Some(origin), 9229)
                .expect_err(&format!("expected invalid origin {origin:?}"));
            assert_eq!(err, expected_err, "unexpected error for origin {origin:?}");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn token_auth_validates_bearer_headers_boundary_controls_and_ws_query_tokens() {
        // Direct checks on `constant_time_token_eq` including empty-slice guards.
        assert!(!constant_time_token_eq("", ""));
        assert!(!constant_time_token_eq("s3cr3t", ""));
        assert!(!constant_time_token_eq("", "s3cr3t"));
        assert!(!constant_time_token_eq("s3cr3t", "s3cr3x"));
        assert!(!constant_time_token_eq("s3cr3t", "s3cr3t-extra"));
        assert!(constant_time_token_eq("s3cr3t", "s3cr3t"));

        assert_eq!(authorize_http_request(None, None), Ok(()));
        assert_eq!(
            authorize_http_request(Some("s3cr3t"), Some("Bearer s3cr3t")),
            Ok(())
        );
        assert_eq!(
            authorize_http_request(Some("s3cr3t"), Some(" \tbearer\ts3cr3t\t ")),
            Ok(())
        );

        for (expected, header) in [
            (Some("s3cr3t"), None),
            (Some("s3cr3t"), Some("Bearer wrong")),
            (Some("s3cr3t"), Some("Basic s3cr3t")),
            (Some("s3cr3t"), Some("Bearer ")),
            (Some("s3cr3t"), Some("Bearer s3cr3t\r")),
            (Some("s3cr3t"), Some("Bearer s3cr3t\n")),
            (Some("s3cr3t"), Some("\x0bBearer s3cr3t")),
            (Some("s3cr3t"), Some("Bearer s3cr3t\u{00a0}")),
            (Some(""), Some("Bearer ")),
            (Some(""), Some("Bearer any-token")),
        ] {
            assert_eq!(
                authorize_http_request(expected, header),
                Err("unauthorized"),
                "expected unauthorized for expected={expected:?} header={header:?}"
            );
        }

        assert_eq!(authorize_ws_request(None, None, None), Ok(()));
        assert_eq!(
            authorize_ws_request(Some("tok+1/2="), None, Some("token=tok%2B1%2F2%3D")),
            Ok(())
        );
        assert_eq!(
            authorize_ws_request(Some("my-tok"), None, Some("foo=1&token=my-tok&bar=2")),
            Ok(())
        );
        assert_eq!(
            authorize_ws_request(Some("my-tok"), Some("Bearer my-tok"), None),
            Ok(())
        );

        for (expected, auth, query) in [
            // Invalid Authorization header must not fall back to query token.
            (Some("my-tok"), Some("Bearer bad"), Some("token=my-tok")),
            // Duplicate token query params rejected.
            (Some("my-tok"), None, Some("token=my-tok&token=other")),
            // Empty / wrong / missing / malformed percent escapes rejected.
            (Some("my-tok"), None, Some("token=")),
            (Some("my-tok"), None, Some("token=wrong")),
            (Some("my-tok"), None, Some("token=%ZZ")),
            (Some("my-tok"), None, Some("token=%FF")),
            (Some("my-tok"), None, Some("token=%2")),
            (Some("my-tok"), None, None),
            (Some(""), None, Some("token=")),
            (Some(""), None, Some("token=any-token")),
            (Some(""), Some("Bearer any-token"), None),
        ] {
            assert_eq!(
                authorize_ws_request(expected, auth, query),
                Err("unauthorized"),
                "expected unauthorized for ws expected={expected:?} auth={auth:?} query={query:?}"
            );
        }
    }

    #[test]
    fn resolve_safe_export_path_enforces_lexical_confinement_extensions_and_symlinks() {
        let dir = TempDirGuard::new("security-export");
        let outside = TempDirGuard::new("security-outside");

        // Auto-generated paths stay inside canonical allowed_dir, normalize leading '.',
        // produce distinct monotonically sequenced stems, and embed a real Unix timestamp.
        let parse_auto_stem = |path: &Path| -> (u32, u64, u64) {
            let stem = path
                .file_stem()
                .and_then(OsStr::to_str)
                .expect("auto export path has UTF-8 stem");
            let rest = stem
                .strip_prefix("draki-export-")
                .expect("auto export stem starts with draki-export-");
            let parts: Vec<&str> = rest.split('-').collect();
            assert_eq!(parts.len(), 3, "unexpected auto export stem format: {stem}");
            let pid: u32 = parts[0].parse().expect("valid pid in auto export stem");
            let ts: u64 = parts[1]
                .parse()
                .expect("valid timestamp in auto export stem");
            let seq: u64 = parts[2]
                .parse()
                .expect("valid sequence in auto export stem");
            (pid, ts, seq)
        };

        let auto_1 = resolve_safe_export_path(dir.path(), None, ".mp4").expect("auto path 1");
        let auto_2 = resolve_safe_export_path(dir.path(), None, ".mp4").expect("auto path 2");
        assert!(auto_1.starts_with(dir.path()));
        assert!(auto_2.starts_with(dir.path()));
        assert_eq!(auto_1.extension().and_then(OsStr::to_str), Some("mp4"));
        assert_eq!(auto_2.extension().and_then(OsStr::to_str), Some("mp4"));
        assert_ne!(auto_1, auto_2);
        let (pid_1, ts_1, seq_1) = parse_auto_stem(&auto_1);
        let (pid_2, ts_2, seq_2) = parse_auto_stem(&auto_2);
        assert_eq!(pid_1, std::process::id());
        assert_eq!(pid_2, std::process::id());
        assert!(
            ts_1 > 0,
            "expected real unix timestamp from web_time::SystemTime"
        );
        assert!(
            ts_2 >= ts_1,
            "expected monotonic unix timestamp: {ts_2} < {ts_1}"
        );
        assert!(
            seq_2 > seq_1,
            "expected monotonic export sequence: {seq_2} <= {seq_1}"
        );

        // Invalid extensions are rejected with exact causes.
        for bad_ext in ["", "...", "-mp4", "a..b", "mp4/foo", "mp4\\foo"] {
            let err = resolve_safe_export_path(dir.path(), None, bad_ext)
                .expect_err(&format!("expected invalid extension {bad_ext:?}"));
            assert!(
                err.contains("invalid export file extension"),
                "unexpected error for ext {bad_ext:?}: {err}"
            );
        }

        // Safe relative nested path succeeds.
        let nested = resolve_safe_export_path(dir.path(), Some(Path::new("sub/out.mp4")), "mp4")
            .expect("nested safe path");
        assert_eq!(nested, dir.path().join("sub").join("out.mp4"));

        // Safe absolute path inside allowed_dir succeeds.
        let abs_ok = dir.path().join("clip.gif");
        let resolved_abs =
            resolve_safe_export_path(dir.path(), Some(&abs_ok), "gif").expect("abs inside dir");
        assert_eq!(resolved_abs, abs_ok);

        // Exact rejection causes for unsafe paths.
        let bad_cases: &[(&Path, &str)] = &[
            (Path::new(""), "must not be empty"),
            (Path::new("   "), "must not be empty"),
            (Path::new("."), "not a directory"),
            (Path::new("sub/."), "not a directory"),
            (Path::new("sub/"), "not a directory"),
            (Path::new("-y.mp4"), "must not start with '-'"),
            (Path::new(" -f.mp4"), "must not start with '-'"),
            (Path::new("sub/-flag.mp4"), "must not start with '-'"),
            (Path::new("-dir/out.mp4"), "must not start with '-'"),
            (Path::new("bad\0name.mp4"), "control characters"),
            (Path::new("bad\nname.mp4"), "control characters"),
            (Path::new("../escape.mp4"), "parent directory traversal"),
            (
                Path::new("sub/../../escape.mp4"),
                "parent directory traversal",
            ),
        ];
        for &(bad, expected_substr) in bad_cases {
            let err = resolve_safe_export_path(dir.path(), Some(bad), "mp4")
                .expect_err(&format!("expected rejection for {bad:?}"));
            assert!(
                err.contains(expected_substr),
                "expected {expected_substr:?} for {bad:?}, got: {err}"
            );
        }

        let outside_file = outside.path().join("pwn.mp4");
        let err = resolve_safe_export_path(dir.path(), Some(&outside_file), "mp4")
            .expect_err("outside absolute path rejected");
        assert!(
            err.contains("outside allowed export directory"),
            "unexpected error: {err}"
        );

        // Existing directory rejected.
        let sub_dir = dir.path().join("existing_dir");
        std::fs::create_dir(&sub_dir).expect("create subdir");
        let err = resolve_safe_export_path(dir.path(), Some(&sub_dir), "mp4")
            .expect_err("existing dir rejected");
        assert!(err.contains("not a directory"), "unexpected error: {err}");

        // Regular file used as parent directory rejected.
        let blocker_file = dir.path().join("not_a_dir");
        std::fs::write(&blocker_file, b"file").expect("create regular file");
        let err = resolve_safe_export_path(dir.path(), Some(&blocker_file.join("out.mp4")), "mp4")
            .expect_err("file parent rejected");
        assert!(
            err.contains("parent must be a directory"),
            "unexpected error: {err}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            // Direct symlink target rejected.
            let target_link = dir.path().join("link.mp4");
            symlink(outside.path().join("real.mp4"), &target_link).expect("create file symlink");
            let err = resolve_safe_export_path(dir.path(), Some(&target_link), "mp4")
                .expect_err("file symlink rejected");
            assert!(err.contains("must not be a symlink"), "unexpected: {err}");

            // Live symlink directory ancestor pointing outside rejected.
            let dir_link = dir.path().join("escape_dir");
            symlink(outside.path(), &dir_link).expect("create dir symlink");
            let err = resolve_safe_export_path(dir.path(), Some(&dir_link.join("out.mp4")), "mp4")
                .expect_err("escape dir symlink rejected");
            assert!(err.contains("traverse a symlink"), "unexpected: {err}");

            // Live symlink directory ancestor pointing back inside allowed_dir rejected.
            let inner_real = dir.path().join("real_inner");
            std::fs::create_dir(&inner_real).expect("create inner_real");
            let inner_link = dir.path().join("inner_link");
            symlink(&inner_real, &inner_link).expect("create inner symlink");
            let err =
                resolve_safe_export_path(dir.path(), Some(&inner_link.join("out.mp4")), "mp4")
                    .expect_err("inner dir symlink rejected");
            assert!(err.contains("traverse a symlink"), "unexpected: {err}");

            // Dangling symlink ancestor rejected.
            let dangling = dir.path().join("dangling_link");
            symlink(outside.path().join("nonexistent"), &dangling)
                .expect("create dangling symlink");
            let err = resolve_safe_export_path(
                dir.path(),
                Some(&dangling.join("nested").join("out.mp4")),
                "mp4",
            )
            .expect_err("dangling symlink ancestor rejected");
            assert!(err.contains("traverse a symlink"), "unexpected: {err}");
        }
    }

    #[test]
    fn ensure_secure_export_dir_validates_creation_symlinks_trailing_slashes_and_permissions() {
        let base = TempDirGuard::new("security-ensure-dir");

        // Empty path rejected.
        let err = ensure_secure_export_dir(Path::new("")).expect_err("empty dir rejected");
        assert!(err.contains("must not be empty"), "unexpected: {err}");

        // Auto-creates missing directory with owner-only 0o700 permissions.
        let fresh = base.path().join("auto_created").join("nested");
        let canonical = ensure_secure_export_dir(&fresh).expect("auto-create dir");
        assert_eq!(canonical, fresh);
        assert!(canonical.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::symlink_metadata(&canonical)
                .expect("stat auto-created")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
        }

        // Regular file (bare or with trailing separator) rejected as allowed_dir, and nested path
        // under a regular file fails cleanly.
        let reg_file = base.path().join("regular_file");
        std::fs::write(&reg_file, b"hello").expect("write regular file");
        for variant in [
            reg_file.clone(),
            PathBuf::from(format!("{}/", reg_file.display())),
        ] {
            let err = ensure_secure_export_dir(&variant)
                .expect_err(&format!("regular file variant {variant:?} rejected"));
            assert!(err.contains("must be a directory"), "unexpected: {err}");
        }
        let under_file = reg_file.join("nested");
        let err = ensure_secure_export_dir(&under_file)
            .expect_err("directory nested under regular file rejected");
        assert!(
            err.contains("failed to prepare allowed export directory"),
            "unexpected: {err}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};

            // Symlink with bare path, trailing '/', and trailing '/.' are all rejected.
            let real_dir = base.path().join("real_target");
            std::fs::create_dir(&real_dir).expect("create real_dir");
            let link_dir = base.path().join("dir_symlink");
            symlink(&real_dir, &link_dir).expect("create symlink to dir");

            for variant in [
                link_dir.clone(),
                PathBuf::from(format!("{}/", link_dir.display())),
                PathBuf::from(format!("{}/.", link_dir.display())),
            ] {
                let err = ensure_secure_export_dir(&variant)
                    .expect_err(&format!("symlink variant {variant:?} rejected"));
                assert!(err.contains("must not be a symlink"), "unexpected: {err}");
            }

            // Dangling symlink is also classified as a symlink rather than a creation error.
            let dangling_link = base.path().join("dangling_symlink");
            symlink(base.path().join("nonexistent_target"), &dangling_link)
                .expect("create dangling symlink");
            let err =
                ensure_secure_export_dir(&dangling_link).expect_err("dangling symlink rejected");
            assert!(err.contains("must not be a symlink"), "unexpected: {err}");

            // Group-writable (0o720), world-writable (0o702), and 0o777 dirs are rejected.
            for bad_mode in [0o720u32, 0o702u32, 0o777u32] {
                let bad_dir = TempDirGuard::new("security-bad-mode");
                std::fs::set_permissions(bad_dir.path(), std::fs::Permissions::from_mode(bad_mode))
                    .expect("chmod bad mode");
                let err = ensure_secure_export_dir(bad_dir.path())
                    .expect_err(&format!("mode {bad_mode:#o} must be rejected"));
                assert!(
                    err.contains("group/world-writable"),
                    "unexpected error for mode {bad_mode:#o}: {err}"
                );
            }

            // 0o755 owner-only-writable dir is tightened automatically to 0o700.
            let tighten_dir = TempDirGuard::new("security-tighten");
            std::fs::set_permissions(tighten_dir.path(), std::fs::Permissions::from_mode(0o755))
                .expect("chmod 755");
            let tightened =
                ensure_secure_export_dir(tighten_dir.path()).expect("0o755 dir tightened to 0o700");
            assert_eq!(tightened, tighten_dir.path());
            let mode = std::fs::symlink_metadata(tighten_dir.path())
                .expect("stat tightened")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
        }
    }

    #[test]
    fn write_file_atomically_no_symlink_preserves_targets_enforces_mode_and_cleans_staging() {
        let dir = TempDirGuard::new("security-atomic-write");
        let target = dir.path().join("trace.json");

        write_file_atomically_no_symlink(&target, b"{\"ok\":true}").expect("atomic write");
        assert_eq!(
            std::fs::read(&target).expect("read written"),
            b"{\"ok\":true}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::symlink_metadata(&target)
                .expect("stat target")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Refuses directory target without leaving staging files behind.
        let sub_dir = dir.path().join("a_directory");
        std::fs::create_dir(&sub_dir).expect("create subdir");
        let err = write_file_atomically_no_symlink(&sub_dir, b"nope")
            .expect_err("directory target must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("not a directory"));

        // Refuses symlink target and preserves the pointed-to original file verbatim.
        #[cfg(unix)]
        {
            let victim = dir.path().join("victim.txt");
            std::fs::write(&victim, b"original-secret").expect("write victim");
            let link = dir.path().join("link.json");
            std::os::unix::fs::symlink(&victim, &link).expect("create symlink");

            let err = write_file_atomically_no_symlink(&link, b"overwritten")
                .expect_err("symlink target must fail");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
            assert!(err.to_string().contains("must not be a symlink"));
            assert_eq!(
                std::fs::read(&victim).expect("read victim"),
                b"original-secret"
            );
        }

        // Zero leftover `.draki-export-tmp-*` files in directory.
        let leftovers: Vec<String> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.starts_with(".draki-export-tmp-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "leftover staging files: {leftovers:?}"
        );
    }
}
