//! Security helpers for release capability gating, private IPC socket paths,
//! and confined export path resolution.

use std::ffi::OsStr;
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use web_time::{SystemTime, UNIX_EPOCH};

static EXPORT_SEQ: AtomicU64 = AtomicU64::new(1);
static STAGING_SEQ: AtomicU64 = AtomicU64::new(1);
#[cfg(not(target_arch = "wasm32"))]
static IPC_SEQ: AtomicU64 = AtomicU64::new(1);

/// Access tier exposed by a running DevTools JSON-RPC server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityMode {
    /// Mounts only `StateApi` (read-only telemetry, nodes, windows, screenshots, streams).
    ReadOnly,
    /// Mounts both `StateApi` and `ControlApi` (navigation, style overrides, input, recording).
    Control,
}

impl CapabilityMode {
    /// Resolves the default capability tier: debug builds default to [`Self::Control`],
    /// while release builds default to [`Self::ReadOnly`] unless control is explicitly enabled.
    pub fn resolve(is_debug_build: bool, allow_control: bool) -> Self {
        if is_debug_build || allow_control {
            Self::Control
        } else {
            Self::ReadOnly
        }
    }

    /// Stable wire label reported in `StateApi.health`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Control => "control",
        }
    }
}

/// Returns `true` when an environment toggle string is explicitly truthy (`1`, `true`, `yes`).
pub fn is_truthy_env(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes"
    )
}

/// Maximum Unix socket directory length that leaves headroom for socket filenames within the
/// 104-byte macOS/BSD `sockaddr_un.sun_path` limit (accounting for `/var` -> `/private/var`).
#[cfg(all(unix, not(target_arch = "wasm32")))]
const MAX_IPC_DIR_LEN: usize = 60;

/// Returns the default per-user directory used for private DevTools IPC sockets on Unix.
///
/// Inside the macOS App Sandbox (`APP_SANDBOX_CONTAINER_ID` set), Seatbelt denies `/tmp` with
/// `EPERM`, so the compact `<container tmp>/d` directory is used instead.
#[cfg(not(target_arch = "wasm32"))]
pub fn default_ipc_dir() -> PathBuf {
    #[cfg(unix)]
    {
        if is_macos_app_sandbox() {
            return sandbox_ipc_dir(&std::env::temp_dir());
        }
        let dir_name = format!("draki-ipc-{}", current_uid());
        if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
            let candidate = PathBuf::from(runtime_dir).join(&dir_name);
            if candidate.as_os_str().len() <= MAX_IPC_DIR_LEN {
                return candidate;
            }
        }
        let temp_candidate = std::env::temp_dir().join(&dir_name);
        if temp_candidate.as_os_str().len() <= MAX_IPC_DIR_LEN {
            return temp_candidate;
        }
        // macOS `TMPDIR` (`/var/folders/.../T/`) exceeds `SUN_LEN` once canonicalized under
        // `/private/var` and joined with a socket filename; use `/tmp` with a `0o700` per-uid dir.
        PathBuf::from("/tmp").join(dir_name)
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir().join("draki-devtools")
    }
}

/// Allocates a unique per-user IPC endpoint string (`ipc://...`) for `engine`, failing closed
/// if the per-user Unix socket directory fails ownership or symlink verification.
#[cfg(not(target_arch = "wasm32"))]
pub fn try_default_ipc_endpoint(engine: &str) -> Result<String, String> {
    let clean_engine: String = engine
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let engine_part = if clean_engine.is_empty() {
        "app"
    } else {
        clean_engine.as_str()
    };
    let seq = IPC_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();

    #[cfg(unix)]
    {
        if is_macos_app_sandbox() {
            let sock_path = compact_sandbox_socket_path(&std::env::temp_dir(), pid, seq)?;
            if let Some(parent) = sock_path.parent() {
                ensure_secure_export_dir(parent)?;
            }
            return Ok(format!("ipc://{}", sock_path.display()));
        }
        let dir = ensure_secure_export_dir(&default_ipc_dir())?;
        let sock_path = dir.join(format!("draki-{engine_part}-{pid}-{seq}.sock"));
        check_unix_socket_path_len(&sock_path)?;
        Ok(format!("ipc://{}", sock_path.display()))
    }
    #[cfg(windows)]
    {
        Ok(format!(r"ipc://\\.\pipe\draki-{engine_part}-{pid}-{seq}"))
    }
    #[cfg(not(any(unix, windows)))]
    {
        Ok(format!("inproc://draki-{engine_part}-{pid}-{seq}"))
    }
}

/// Allocates a unique per-user IPC endpoint string (`ipc://...`) for `engine`.
#[cfg(not(target_arch = "wasm32"))]
pub fn default_ipc_endpoint(engine: &str) -> String {
    try_default_ipc_endpoint(engine).unwrap_or_else(|_| {
        let seq = IPC_SEQ.fetch_add(1, Ordering::Relaxed);
        #[cfg(unix)]
        {
            let dir = default_ipc_dir();
            format!(
                "ipc://{}",
                dir.join(format!("draki-{}-{seq}.sock", std::process::id()))
                    .display()
            )
        }
        #[cfg(windows)]
        {
            format!(r"ipc://\\.\pipe\draki-{}-{seq}", std::process::id())
        }
        #[cfg(not(any(unix, windows)))]
        {
            format!("ipc://draki-{}-{seq}", std::process::id())
        }
    })
}

/// `sockaddr_un.sun_path` capacity in bytes (including the trailing NUL): 108 on Linux/Android,
/// 104 on macOS and the BSDs. Socket paths must be strictly shorter than this.
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub const SUN_PATH_MAX: usize = if cfg!(any(target_os = "linux", target_os = "android")) {
    108
} else {
    104
};

/// Rejects empty Unix socket paths and paths that do not fit `sockaddr_un.sun_path`.
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub fn check_unix_socket_path_len(path: &Path) -> Result<(), String> {
    let len = path.as_os_str().len();
    if len == 0 {
        return Err("unix socket path must not be empty".to_string());
    }
    if len >= SUN_PATH_MAX {
        return Err(format!(
            "unix socket path is {len} bytes, which exceeds the SUN_LEN limit (must be < {SUN_PATH_MAX} bytes): {}",
            path.display()
        ));
    }
    Ok(())
}

/// Returns `true` when running inside the macOS App Sandbox (`APP_SANDBOX_CONTAINER_ID` set).
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub(crate) fn is_macos_app_sandbox() -> bool {
    is_sandbox_container_id(std::env::var_os("APP_SANDBOX_CONTAINER_ID").as_deref())
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn is_sandbox_container_id(value: Option<&OsStr>) -> bool {
    cfg!(target_os = "macos") && value.is_some_and(|v| !v.is_empty())
}

/// Compact App Sandbox IPC directory (`<container tmp>/d`) that keeps socket paths short.
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub(crate) fn sandbox_ipc_dir(temp_dir: &Path) -> PathBuf {
    temp_dir.join("d")
}

/// Builds the compact App Sandbox socket path `<container tmp>/d/s<pid>-<seq>.sock`, failing with
/// an actionable error when even the container temp directory exceeds `SUN_LEN`.
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub(crate) fn compact_sandbox_socket_path(
    temp_dir: &Path,
    pid: u32,
    seq: u64,
) -> Result<PathBuf, String> {
    let sock_path = sandbox_ipc_dir(temp_dir).join(format!("s{pid}-{seq}.sock"));
    check_unix_socket_path_len(&sock_path).map_err(|_| {
        format!(
            "macOS App Sandbox container temp directory `{}` is too long for a Unix domain socket \
             ({} bytes, SUN_LEN requires < {SUN_PATH_MAX}); set DRAKI_DEVTOOLS_ENDPOINT to a \
             shorter ipc:// path inside an app group container",
            temp_dir.display(),
            sock_path.as_os_str().len()
        )
    })?;
    Ok(sock_path)
}

/// Returns `true` for strict loopback hosts: `127.0.0.1`, `::1`, `[::1]`, or `localhost`.
///
/// Wildcards (`0.0.0.0`, `::`), other `127.x` addresses, and remote hosts are never loopback here.
pub fn is_strict_loopback_host(host: &str) -> bool {
    let host = host.trim();
    matches!(host, "127.0.0.1" | "::1" | "[::1]") || host.eq_ignore_ascii_case("localhost")
}

/// Parses `host:port` or `[ipv6]:port`, returning the host on success.
#[cfg(not(target_arch = "wasm32"))]
fn parse_tcp_host(target: &str) -> Option<&str> {
    let (host, port) = if let Some(rest) = target.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        (host, after.strip_prefix(':')?)
    } else {
        let (host, port) = target.rsplit_once(':')?;
        if host.contains(':') {
            // Unbracketed IPv6 literals are ambiguous (`::1:9999`); require `[::1]:9999`.
            return None;
        }
        (host, port)
    };
    if host.is_empty() || port.is_empty() {
        return None;
    }
    port.parse::<u16>().ok()?;
    Some(host)
}

/// Validates a DevTools endpoint for the current build profile.
///
/// Debug builds accept any endpoint. Release builds require `ipc://`; TCP endpoints (`tcp://` or
/// scheme-less `host:port`) are only accepted when `allow_loopback_tcp` is set AND the host is a
/// strict loopback address. Wildcard or remote hosts and other schemes (`ws://`, `http://`, ...)
/// are always refused. Custom Unix `ipc://` paths must be absolute, fit `SUN_LEN`, and live in a
/// non-symlink, owner-only (`0o700`) directory owned by the current user.
#[cfg(not(target_arch = "wasm32"))]
pub fn validate_endpoint_for_release(
    endpoint: &str,
    is_debug_build: bool,
    allow_loopback_tcp: bool,
) -> Result<(), String> {
    if is_debug_build {
        return Ok(());
    }
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return Err("DevTools endpoint must not be empty".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("ipc://") {
        return validate_release_ipc_target(&trimmed["ipc://".len()..]);
    }

    let tcp_target = if lower.starts_with("tcp://") {
        &trimmed["tcp://".len()..]
    } else if let Some((scheme, _)) = trimmed.split_once("://") {
        return Err(format!(
            "release builds only accept ipc:// DevTools endpoints; refusing `{scheme}://` endpoint"
        ));
    } else {
        trimmed
    };

    let host = parse_tcp_host(tcp_target)
        .ok_or_else(|| format!("invalid DevTools endpoint `{trimmed}` (expected ipc://<path>)"))?;
    if !allow_loopback_tcp {
        return Err(format!(
            "release builds only accept ipc:// DevTools endpoints; refusing TCP endpoint \
             `{trimmed}` (set DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP=1 to allow 127.0.0.1, ::1, or localhost)"
        ));
    }
    if !is_strict_loopback_host(host) {
        return Err(format!(
            "release builds refuse non-loopback TCP host `{host}` even with \
             DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP; only 127.0.0.1, ::1, or localhost are allowed"
        ));
    }
    Ok(())
}

/// Validates `endpoint` against release rules, reading `DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP` via `get`.
#[cfg(not(target_arch = "wasm32"))]
pub fn validate_env_endpoint(
    endpoint: &str,
    is_debug_build: bool,
    get: impl Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let allow_loopback_tcp =
        get("DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP").is_some_and(|v| is_truthy_env(&v));
    validate_endpoint_for_release(endpoint, is_debug_build, allow_loopback_tcp)
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_release_ipc_target(target: &str) -> Result<(), String> {
    if target.is_empty() || target.chars().any(char::is_control) {
        return Err(
            "ipc:// endpoint must name a non-empty socket without control characters".into(),
        );
    }
    #[cfg(unix)]
    {
        if target.ends_with('/') {
            return Err(format!(
                "ipc:// socket path must include a file name: {target}"
            ));
        }
        let sock_path = Path::new(target);
        if !sock_path.is_absolute() {
            return Err(format!(
                "release ipc:// socket path must be absolute: {target}"
            ));
        }
        if sock_path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            return Err(format!(
                "release ipc:// socket path must not contain `.` or `..` components: {target}"
            ));
        }
        let file_name = sock_path
            .file_name()
            .filter(|n| !n.is_empty())
            .ok_or_else(|| format!("ipc:// socket path must include a file name: {target}"))?;
        check_unix_socket_path_len(sock_path)?;
        if let Ok(meta) = std::fs::symlink_metadata(sock_path) {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "ipc:// socket path must not be a symlink: {target}"
                ));
            }
            if meta.is_dir() {
                return Err(format!(
                    "ipc:// socket path must not be a directory: {target}"
                ));
            }
        }
        let parent = sock_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| format!("ipc:// socket path has no parent directory: {target}"))?;
        let canonical_parent = ensure_secure_export_dir(parent).map_err(|err| {
            format!(
                "insecure ipc:// socket directory `{}`: {err}",
                parent.display()
            )
        })?;
        check_unix_socket_path_len(&canonical_parent.join(file_name))?;
    }
    Ok(())
}

/// Resolves whether RPC responses must redact page state, router query/hash values, and typed
/// key labels: enabled in release [`CapabilityMode::ReadOnly`] unless `expose_state` is set.
pub fn resolve_redact_sensitive(
    is_debug_build: bool,
    mode: CapabilityMode,
    expose_state: bool,
) -> bool {
    !is_debug_build && mode == CapabilityMode::ReadOnly && !expose_state
}

#[cfg(unix)]
pub(crate) fn current_uid() -> u32 {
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
    fn capability_mode_resolve_gates_release_to_read_only_unless_opted_in() {
        assert_eq!(
            CapabilityMode::resolve(true, false),
            CapabilityMode::Control
        );
        assert_eq!(CapabilityMode::resolve(true, true), CapabilityMode::Control);
        assert_eq!(
            CapabilityMode::resolve(false, false),
            CapabilityMode::ReadOnly
        );
        assert_eq!(
            CapabilityMode::resolve(false, true),
            CapabilityMode::Control
        );
        assert_eq!(CapabilityMode::ReadOnly.as_str(), "read_only");
        assert_eq!(CapabilityMode::Control.as_str(), "control");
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

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn default_ipc_endpoint_allocates_unique_sanitized_ipc_uris() {
        let ep1 = default_ipc_endpoint("gpui");
        let ep2 = default_ipc_endpoint("gpui");
        let ep_empty = default_ipc_endpoint("");
        let ep_hostile = default_ipc_endpoint("../Evil/App Name");

        for ep in [&ep1, &ep2, &ep_empty, &ep_hostile] {
            assert!(ep.starts_with("ipc://"), "unexpected endpoint: {ep}");
        }
        assert_ne!(ep1, ep2);

        let pid_part = format!("-{}-", std::process::id());
        assert!(
            ep_empty.contains(&format!("draki-app{pid_part}")),
            "{ep_empty}"
        );
        assert!(
            ep_hostile.contains(&format!("draki----evil-app-name{pid_part}")),
            "engine name must be sanitized and lowercased: {ep_hostile}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let expected_dir =
                ensure_secure_export_dir(&default_ipc_dir()).expect("canonical secure ipc dir");
            for ep in [&ep1, &ep_empty, &ep_hostile] {
                let raw = ep.strip_prefix("ipc://").expect("ipc prefix");
                assert!(
                    raw.len() < 100,
                    "unix socket path must stay below macOS SUN_LEN (104 bytes), got {} bytes: {raw}",
                    raw.len()
                );
                let sock_path = Path::new(raw);
                assert_eq!(sock_path.parent(), Some(expected_dir.as_path()));
                let file_name = sock_path
                    .file_name()
                    .and_then(OsStr::to_str)
                    .expect("utf8 socket filename");
                assert!(
                    file_name.ends_with(".sock"),
                    "unexpected socket name: {file_name}"
                );
                assert!(
                    !file_name.contains(".."),
                    "traversal token leaked: {file_name}"
                );
            }
            let dir_mode = std::fs::symlink_metadata(&expected_dir)
                .expect("stat ipc dir")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700, "ipc dir must be owner-only 0o700");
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

    #[test]
    fn resolve_redact_sensitive_enables_only_for_release_read_only_unless_opted_out() {
        assert!(resolve_redact_sensitive(
            false,
            CapabilityMode::ReadOnly,
            false
        ));
        assert!(!resolve_redact_sensitive(
            false,
            CapabilityMode::ReadOnly,
            true
        ));
        assert!(!resolve_redact_sensitive(
            false,
            CapabilityMode::Control,
            false
        ));
        assert!(!resolve_redact_sensitive(
            true,
            CapabilityMode::ReadOnly,
            false
        ));
        assert!(!resolve_redact_sensitive(
            true,
            CapabilityMode::Control,
            false
        ));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn validate_endpoint_for_release_enforces_ipc_loopback_sun_len_and_dir_permissions() {
        // Debug builds permit any endpoint.
        for ep in [
            "tcp://0.0.0.0:9999",
            "0.0.0.0:9999",
            "ws://127.0.0.1:9999",
            "ipc:///tmp/any.sock",
        ] {
            validate_endpoint_for_release(ep, true, false)
                .unwrap_or_else(|err| panic!("debug build must accept {ep}: {err}"));
        }

        // Release builds reject TCP, scheme-less host:port, and non-ipc schemes by default.
        for rejected in [
            "",
            "   ",
            "tcp://127.0.0.1:9999",
            "tcp://[::1]:9999",
            "tcp://localhost:9999",
            "tcp://0.0.0.0:9999",
            "127.0.0.1:9999",
            "[::1]:9999",
            "0.0.0.0:9999",
            "[::]:9999",
            "ws://127.0.0.1:9999",
            "http://127.0.0.1:9999",
            "inproc://demo",
            "ipc://",
        ] {
            assert!(
                validate_endpoint_for_release(rejected, false, false).is_err(),
                "release build without loopback opt-in must reject {rejected:?}"
            );
        }

        // With DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP=1, ONLY strict loopback TCP endpoints pass.
        for allowed_loopback in [
            "tcp://127.0.0.1:9999",
            "tcp://127.0.0.1:0",
            "tcp://[::1]:9999",
            "tcp://localhost:9999",
            "tcp://LOCALHOST:9999",
            "127.0.0.1:9999",
            "[::1]:9999",
            "localhost:9999",
        ] {
            validate_env_endpoint(allowed_loopback, false, |k| {
                (k == "DRAKI_DEVTOOLS_ALLOW_LOOPBACK_TCP").then(|| "1".to_string())
            })
            .unwrap_or_else(|err| {
                panic!("release build with loopback opt-in must allow {allowed_loopback}: {err}")
            });
        }

        // Wildcard, remote, unbracketed IPv6, and non-TCP schemes remain refused even with opt-in.
        for always_rejected in [
            "tcp://0.0.0.0:9999",
            "0.0.0.0:9999",
            "tcp://[::]:9999",
            "[::]:9999",
            "tcp://192.168.1.5:9999",
            "192.168.1.5:9999",
            "tcp://127.0.0.2:9999",
            "tcp://example.com:9999",
            "tcp://::1:9999",
            "ws://127.0.0.1:9999",
            "http://localhost:9999",
            "tcp://127.0.0.1:notaport",
        ] {
            assert!(
                validate_endpoint_for_release(always_rejected, false, true).is_err(),
                "release build must ALWAYS reject {always_rejected:?}"
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};

            // Short owner-only 0o700 dir passes release ipc:// validation.
            let short_dir = PathBuf::from(format!("/tmp/dk-sec-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&short_dir);
            ensure_secure_export_dir(&short_dir).expect("create secure short dir");
            struct Cleanup(PathBuf);
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    let _ = std::fs::remove_dir_all(&self.0);
                }
            }
            let _cleanup = Cleanup(short_dir.clone());

            let ok_ep = format!("ipc://{}/app.sock", short_dir.display());
            validate_endpoint_for_release(&ok_ep, false, false)
                .expect("secure short unix ipc path passes release validation");

            // Relative path, parent traversal, trailing slash, existing dir, and over-SUN_LEN fail.
            for bad_ipc in [
                "ipc://relative.sock".to_string(),
                format!("ipc://{}/../escape.sock", short_dir.display()),
                format!("ipc://{}/", short_dir.display()),
                format!("ipc://{}", short_dir.display()),
                format!(
                    "ipc://{}/{}.sock",
                    short_dir.display(),
                    "a".repeat(SUN_PATH_MAX)
                ),
            ] {
                assert!(
                    validate_endpoint_for_release(&bad_ipc, false, false).is_err(),
                    "expected release ipc validation to reject {bad_ipc:?}"
                );
            }

            // Symlink socket target rejected.
            let sock_link = short_dir.join("link.sock");
            symlink(short_dir.join("real.sock"), &sock_link).expect("create socket symlink");
            assert!(
                validate_endpoint_for_release(
                    &format!("ipc://{}", sock_link.display()),
                    false,
                    false
                )
                .is_err()
            );

            // World-writable (0o777) parent directory rejected.
            let loose_dir = short_dir.join("loose");
            std::fs::create_dir(&loose_dir).expect("create loose dir");
            std::fs::set_permissions(&loose_dir, std::fs::Permissions::from_mode(0o777))
                .expect("chmod 777");
            let err = validate_endpoint_for_release(
                &format!("ipc://{}/app.sock", loose_dir.display()),
                false,
                false,
            )
            .expect_err("world-writable ipc parent must be rejected");
            assert!(
                err.contains("group/world-writable"),
                "unexpected error: {err}"
            );

            // Symlink parent directory rejected.
            let parent_link = short_dir.join("plink");
            symlink(&short_dir, &parent_link).expect("create parent symlink");
            let err = validate_endpoint_for_release(
                &format!("ipc://{}/app.sock", parent_link.display()),
                false,
                false,
            )
            .expect_err("symlink ipc parent must be rejected");
            assert!(err.contains("symlink"), "unexpected error: {err}");
        }
    }

    #[cfg(all(unix, not(target_arch = "wasm32")))]
    #[test]
    fn macos_sandbox_compact_socket_path_uses_temp_dir_and_checks_sun_len() {
        let short_container_tmp = Path::new("/tmp/c");
        assert_eq!(
            sandbox_ipc_dir(short_container_tmp),
            PathBuf::from("/tmp/c/d")
        );
        let sock = compact_sandbox_socket_path(short_container_tmp, 4242, 7)
            .expect("compact sandbox socket path fits SUN_LEN");
        assert_eq!(sock, PathBuf::from("/tmp/c/d/s4242-7.sock"));
        assert!(sock.as_os_str().len() < SUN_PATH_MAX);
        assert!(
            !sock.display().to_string().contains("draki-ipc-"),
            "sandbox path must not fall back to /tmp/draki-ipc-<uid>"
        );

        let too_long_tmp = PathBuf::from(format!("/{}", "x".repeat(SUN_PATH_MAX)));
        let err = compact_sandbox_socket_path(&too_long_tmp, 4242, 7)
            .expect_err("overlong container temp dir must fail cleanly");
        assert!(err.contains("SUN_LEN"), "expected SUN_LEN hint: {err}");
        assert!(
            err.contains("DRAKI_DEVTOOLS_ENDPOINT"),
            "expected actionable DRAKI_DEVTOOLS_ENDPOINT hint: {err}"
        );

        assert!(!is_sandbox_container_id(None));
        assert!(!is_sandbox_container_id(Some(OsStr::new(""))));
        assert_eq!(
            is_sandbox_container_id(Some(OsStr::new("com.example.App"))),
            cfg!(target_os = "macos")
        );
    }
}
