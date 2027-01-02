//! Platform-specific single-instance IPC listener and client forwarding.

use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(any(unix, windows))]
use std::thread::{self, JoinHandle};
#[cfg(any(unix, windows))]
use std::time::{Duration, Instant};

use draki_runtime::AppHandle;
#[cfg(any(unix, windows))]
use draki_runtime::WindowCommand;

#[cfg(any(unix, windows))]
use crate::{EVENT_SECOND_INSTANCE, MAX_IPC_PAYLOAD_BYTES, PLUGIN_NAME};
use crate::{
    MAX_WINDOWS_NAMED_PIPE_CHARS, SecondInstanceListener, SecondInstancePayload,
    SingleInstanceError, WINDOWS_NAMED_PIPE_PREFIX, validate_app_id,
};

#[cfg(any(unix, windows))]
const MAX_PAYLOAD_BYTES: u64 = MAX_IPC_PAYLOAD_BYTES as u64;
#[cfg(any(unix, windows))]
const MAX_ACK_BYTES: u64 = 16;
#[cfg(any(unix, windows))]
const ACK_MESSAGE: &[u8] = b"OK\n";
#[cfg(any(unix, windows))]
const IO_TIMEOUT: Duration = Duration::from_millis(500);
#[cfg(any(unix, windows))]
const CONNECTION_DEADLINE: Duration = Duration::from_millis(500);
#[cfg(any(unix, windows))]
const MAX_INFLIGHT_CONNECTIONS: usize = 4;
#[cfg(any(unix, windows))]
const POLL_INTERVAL: Duration = Duration::from_millis(20);
#[cfg(any(unix, windows))]
const MAX_BIND_ATTEMPTS: usize = 2;
#[cfg(unix)]
const INIT_LOCK_DEADLINE: Duration = Duration::from_millis(250);
#[cfg(unix)]
const DROP_LOCK_DEADLINE: Duration = Duration::from_millis(50);
#[cfg(unix)]
const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(5);
#[cfg(any(unix, windows))]
const READY_WAIT_TIMEOUT: Duration = Duration::from_millis(150);

/// Maximum usable byte length for a Unix domain socket path (`sockaddr_un.sun_path` minus NUL).
///
/// macOS and BSD targets define `sun_path` as 104 bytes (103 usable bytes); Linux defines
/// `sun_path` as 108 bytes (107 usable bytes).
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
pub const MAX_UNIX_SOCKET_PATH_BYTES: usize = 103;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
pub const MAX_UNIX_SOCKET_PATH_BYTES: usize = 107;

/// Fixed byte length of a `draki-<16hex>.sock` filename.
#[cfg(any(unix, test))]
const UNIX_SOCKET_FILENAME_LEN: usize = "draki-0000000000000000.sock".len();

#[cfg(windows)]
const WINDOWS_ADDR_POLL_ATTEMPTS: usize = 15;
#[cfg(windows)]
const WINDOWS_ADDR_POLL_INTERVAL: Duration = Duration::from_millis(15);
#[cfg(windows)]
const WINDOWS_OPEN_RETRY_ATTEMPTS: usize = 10;
#[cfg(windows)]
const WINDOWS_OPEN_RETRY_INTERVAL: Duration = Duration::from_millis(10);
#[cfg(windows)]
const AUTH_TOKEN_BYTES: usize = 16;

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
pub(crate) struct ListenerContext {
    pub(crate) handle: AppHandle,
    pub(crate) listener: Arc<dyn SecondInstanceListener>,
    pub(crate) focus_on_second_instance: bool,
}

pub(crate) struct ActiveTransport {
    #[cfg(any(unix, windows))]
    stop_tx: flume::Sender<()>,
    endpoint_path: PathBuf,
    #[cfg(unix)]
    init_lock_path: PathBuf,
    #[cfg(unix)]
    socket_id: Option<(u64, u64)>,
    #[cfg(windows)]
    addr_path: PathBuf,
    #[cfg(windows)]
    _lock_file: Option<std::fs::File>,
    #[cfg(any(unix, windows))]
    thread: Option<JoinHandle<()>>,
    #[cfg(target_arch = "wasm32")]
    _web_guard: crate::web::WebSingleInstanceGuard,
}

impl ActiveTransport {
    pub(crate) fn endpoint_path(&self) -> &Path {
        &self.endpoint_path
    }
}

#[cfg(unix)]
impl Drop for ActiveTransport {
    fn drop(&mut self) {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};

        // Acquire the inode-verified init lock BEFORE stopping the listener and unlinking so
        // another starting process cannot bind a replacement socket while we tear down.
        let _drop_lock =
            acquire_unix_init_lock_bounded(&self.init_lock_path, DROP_LOCK_DEADLINE).ok();

        let _ = self.stop_tx.try_send(());
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }

        // Only unlink `endpoint_path` if it is still a real Unix domain socket (never a symlink)
        // matching the exact `(dev, ino)` we bound.
        match std::fs::symlink_metadata(&self.endpoint_path) {
            Ok(meta)
                if !meta.file_type().is_symlink()
                    && meta.file_type().is_socket()
                    && self.socket_id == Some((meta.dev(), meta.ino())) =>
            {
                let _ = std::fs::remove_file(&self.endpoint_path);
                remove_regular_non_symlink_file(&self.init_lock_path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                remove_regular_non_symlink_file(&self.init_lock_path);
            }
            Ok(_) | Err(_) => {}
        }
    }
}

#[cfg(unix)]
fn remove_regular_non_symlink_file(path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && !meta.file_type().is_symlink()
        && meta.file_type().is_file()
    {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(windows)]
impl Drop for ActiveTransport {
    fn drop(&mut self) {
        let _ = self.stop_tx.try_send(());
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        // Remove the endpoint metadata and mark the lock file deleted (only when non-symlink
        // regular files) while still holding `_lock_file`, then close `_lock_file`.
        if std::fs::symlink_metadata(&self.addr_path)
            .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
        {
            let _ = std::fs::remove_file(&self.addr_path);
        }
        if std::fs::symlink_metadata(&self.endpoint_path)
            .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
        {
            let _ = std::fs::remove_file(&self.endpoint_path);
        }
        drop(self._lock_file.take());
    }
}

/// Computes and validates the canonical Win32 Named Pipe path (`\\.\pipe\draki-<hash>-<app_id>`)
/// for `app_id`.
pub(crate) fn windows_named_pipe_for_app_id(app_id: &str) -> Result<String, SingleInstanceError> {
    validate_app_id(app_id)?;
    let hash = fnv1a_64(app_id.as_bytes());
    // Truncate sanitized app_id suffix if needed so total length never exceeds 256 chars.
    let prefix = format!("{WINDOWS_NAMED_PIPE_PREFIX}draki-{hash:016x}-");
    let max_suffix = MAX_WINDOWS_NAMED_PIPE_CHARS.saturating_sub(prefix.len());
    let suffix = &app_id[..app_id.len().min(max_suffix)];
    let candidate = format!("{prefix}{suffix}");
    validate_windows_named_pipe_path(&candidate)?;
    Ok(candidate)
}

/// Validates a Windows Named Pipe path (`\\.\pipe\<name>`) against Win32 kernel naming rules,
/// preventing path-traversal, remote SMB pipe redirection, wildcard/separator injection,
/// reserved DOS device names, and `CreateNamedPipeW` length overflow (> 256 chars).
pub(crate) fn validate_windows_named_pipe_path(pipe_path: &str) -> Result<(), SingleInstanceError> {
    if pipe_path.is_empty() || pipe_path.len() > MAX_WINDOWS_NAMED_PIPE_CHARS {
        return Err(SingleInstanceError::IpcFailed {
            message: format!(
                "Windows named pipe path length ({}) must be between 1 and {MAX_WINDOWS_NAMED_PIPE_CHARS} characters",
                pipe_path.len()
            ),
        });
    }
    if pipe_path.chars().any(char::is_control) {
        return Err(SingleInstanceError::IpcFailed {
            message: "Windows named pipe path must not contain control characters or NUL"
                .to_string(),
        });
    }
    let Some(leaf) = pipe_path.strip_prefix(WINDOWS_NAMED_PIPE_PREFIX) else {
        return Err(SingleInstanceError::IpcFailed {
            message: format!(
                "Windows named pipe path must start with local prefix `{WINDOWS_NAMED_PIPE_PREFIX}`"
            ),
        });
    };
    if leaf.is_empty()
        || leaf != leaf.trim()
        || leaf.ends_with('.')
        || leaf == "."
        || leaf == ".."
        || leaf
            .chars()
            .any(|ch| matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err(SingleInstanceError::IpcFailed {
            message: format!("invalid Windows named pipe leaf name `{leaf}`"),
        });
    }

    let stem = leaf.split('.').next().unwrap_or(leaf);
    if is_reserved_windows_device_name(stem) {
        return Err(SingleInstanceError::IpcFailed {
            message: format!("Windows named pipe name `{leaf}` uses a reserved DOS device name"),
        });
    }

    Ok(())
}

fn is_reserved_windows_device_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validates that a Unix domain socket path contains no NUL bytes and fits inside the platform
/// `sockaddr_un.sun_path` limit (`max_bytes`).
#[cfg(any(unix, test))]
pub(crate) fn validate_unix_socket_path_len(
    endpoint_path: &Path,
    max_bytes: usize,
) -> Result<(), SingleInstanceError> {
    let raw_len = unix_path_byte_len(endpoint_path);
    if raw_len == 0 {
        return Err(SingleInstanceError::LockFailed {
            path: endpoint_path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "unix domain socket path must not be empty",
            ),
        });
    }
    if unix_path_contains_nul(endpoint_path) {
        return Err(SingleInstanceError::LockFailed {
            path: endpoint_path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "unix domain socket path must not contain NUL bytes",
            ),
        });
    }
    if raw_len > max_bytes {
        return Err(SingleInstanceError::LockFailed {
            path: endpoint_path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "unix domain socket path length ({raw_len} bytes) exceeds platform sun_path limit ({max_bytes} bytes)"
                ),
            ),
        });
    }
    Ok(())
}

#[cfg(unix)]
fn unix_path_byte_len(path: &Path) -> usize {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().len()
}

#[cfg(all(not(unix), test))]
fn unix_path_byte_len(path: &Path) -> usize {
    path.to_string_lossy().len()
}

#[cfg(unix)]
fn unix_path_contains_nul(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().contains(&0)
}

#[cfg(all(not(unix), test))]
fn unix_path_contains_nul(path: &Path) -> bool {
    path.to_string_lossy().bytes().any(|b| b == 0)
}

pub(crate) fn resolve_endpoint_path(app_id: &str, socket_dir: Option<&Path>) -> PathBuf {
    let dir = match socket_dir {
        Some(custom) => custom.to_path_buf(),
        None => default_socket_dir(),
    };
    let hash = fnv1a_64(app_id.as_bytes());
    #[cfg(unix)]
    let filename = format!("draki-{hash:016x}.sock");
    #[cfg(not(unix))]
    let filename = format!("draki-{hash:016x}.lock");
    dir.join(filename)
}

fn default_socket_dir() -> PathBuf {
    #[cfg(target_arch = "wasm32")]
    {
        PathBuf::from("/draki-web-single-instance")
    }
    #[cfg(all(not(target_arch = "wasm32"), unix))]
    {
        default_unix_socket_dir(
            std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
            &std::env::temp_dir(),
            current_uid(),
        )
    }
    #[cfg(all(not(target_arch = "wasm32"), not(unix)))]
    {
        std::env::temp_dir()
    }
}

#[cfg(unix)]
fn current_uid() -> u32 {
    draki_runtime::unix_euid()
}

#[cfg(unix)]
fn default_unix_socket_dir(
    xdg_runtime_dir: Option<&std::ffi::OsStr>,
    temp_dir: &Path,
    uid: u32,
) -> PathBuf {
    default_unix_socket_dir_with_limit(xdg_runtime_dir, temp_dir, uid, MAX_UNIX_SOCKET_PATH_BYTES)
}

#[cfg(any(unix, test))]
fn default_unix_socket_dir_with_limit(
    xdg_runtime_dir: Option<&std::ffi::OsStr>,
    temp_dir: &Path,
    uid: u32,
    max_socket_path_bytes: usize,
) -> PathBuf {
    let fits_sun_path = |dir: &Path| {
        unix_path_byte_len(dir)
            .saturating_add(1)
            .saturating_add(UNIX_SOCKET_FILENAME_LEN)
            <= max_socket_path_bytes
    };

    if let Some(runtime_dir) = xdg_runtime_dir
        && !runtime_dir.is_empty()
        && Path::new(runtime_dir).is_absolute()
    {
        let candidate = PathBuf::from(runtime_dir).join("draki-ipc");
        if fits_sun_path(&candidate) {
            return candidate;
        }
    }

    let temp_candidate = temp_dir.join(format!("draki-uid-{uid}"));
    if fits_sun_path(&temp_candidate) {
        return temp_candidate;
    }

    PathBuf::from("/tmp").join(format!("draki-uid-{uid}"))
}

#[cfg(unix)]
fn ensure_secure_unix_dir(dir: &Path) -> Result<(), SingleInstanceError> {
    ensure_secure_unix_dir_for_uid(dir, current_uid())
}

#[cfg(unix)]
fn ensure_secure_unix_dir_for_uid(
    dir: &Path,
    expected_uid: u32,
) -> Result<(), SingleInstanceError> {
    draki_runtime::ensure_secure_unix_dir_for_uid(dir, expected_uid).map_err(|source| {
        SingleInstanceError::LockFailed {
            path: dir.to_path_buf(),
            source,
        }
    })
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(any(unix, windows))]
fn serialize_payload_line(payload: &SecondInstancePayload) -> Result<Vec<u8>, SingleInstanceError> {
    payload.validate()?;
    let mut encoded =
        serde_json::to_vec(payload).map_err(|err| SingleInstanceError::IpcFailed {
            message: format!("failed to serialize payload: {err}"),
        })?;
    encoded.push(b'\n');
    if encoded.len() as u64 > MAX_PAYLOAD_BYTES {
        return Err(SingleInstanceError::IpcFailed {
            message: format!(
                "serialized payload exceeds maximum size of {MAX_PAYLOAD_BYTES} bytes"
            ),
        });
    }
    Ok(encoded)
}

#[cfg(any(unix, windows, test))]
trait DeadlineStream: std::io::Read + std::io::Write {
    fn arm_read_timeout(&self, timeout: Option<std::time::Duration>) -> std::io::Result<()>;
    fn arm_write_timeout(&self, timeout: Option<std::time::Duration>) -> std::io::Result<()>;
}

#[cfg(unix)]
impl DeadlineStream for std::os::unix::net::UnixStream {
    fn arm_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.set_read_timeout(timeout)
    }

    fn arm_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.set_write_timeout(timeout)
    }
}

#[cfg(windows)]
impl DeadlineStream for std::net::TcpStream {
    fn arm_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.set_read_timeout(timeout)
    }

    fn arm_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.set_write_timeout(timeout)
    }
}

#[cfg(any(unix, windows))]
struct ConnectionWorkers {
    handles: Vec<JoinHandle<()>>,
}

#[cfg(any(unix, windows))]
impl ConnectionWorkers {
    fn new() -> Self {
        Self {
            handles: Vec::new(),
        }
    }

    fn try_spawn(&mut self, work: impl FnOnce() + Send + 'static) -> bool {
        self.handles.retain(|handle| !handle.is_finished());
        if self.handles.len() >= MAX_INFLIGHT_CONNECTIONS {
            return false;
        }
        match thread::Builder::new()
            .name("draki-single-instance-conn".to_string())
            .spawn(work)
        {
            Ok(handle) => {
                self.handles.push(handle);
                true
            }
            Err(_) => false,
        }
    }

    fn join_all(mut self) {
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(any(unix, windows, test))]
fn remaining_until(deadline: std::time::Instant) -> Option<std::time::Duration> {
    let io_cap = std::time::Duration::from_millis(500);
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    if remaining.is_zero() {
        None
    } else {
        Some(remaining.min(io_cap))
    }
}

/// Reads a single `\n`-terminated UTF-8 frame up to `max_bytes`, failing immediately with
/// [`std::io::ErrorKind::InvalidData`] if a peer streams more than `max_bytes` without a newline
/// (preventing both OOM buffering and silent frame truncation).
#[cfg(any(unix, windows, test))]
fn read_line_until_deadline<S: DeadlineStream>(
    stream: &mut S,
    max_bytes: u64,
    deadline: std::time::Instant,
) -> std::io::Result<String> {
    let cap = usize::try_from(max_bytes).unwrap_or(usize::MAX);
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 512];
    loop {
        let Some(timeout) = remaining_until(deadline) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "single-instance connection deadline exceeded",
            ));
        };
        stream.arm_read_timeout(Some(timeout))?;
        let read = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        let chunk = &buf[..read];
        if let Some(nl_pos) = chunk.iter().position(|&b| b == b'\n') {
            let needed = nl_pos + 1;
            if raw.len().saturating_add(needed) > cap {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "single-instance frame exceeds maximum allowed byte length",
                ));
            }
            raw.extend_from_slice(&chunk[..needed]);
            break;
        }
        if raw.len().saturating_add(read) > cap {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "single-instance frame exceeds maximum allowed byte length",
            ));
        }
        raw.extend_from_slice(chunk);
    }
    String::from_utf8(raw).map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
}

#[cfg(any(unix, windows))]
fn write_all_until_deadline<S: DeadlineStream>(
    stream: &mut S,
    bytes: &[u8],
    deadline: Instant,
) -> std::io::Result<()> {
    let mut offset = 0;
    while offset < bytes.len() {
        let Some(timeout) = remaining_until(deadline) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "single-instance connection deadline exceeded",
            ));
        };
        stream.arm_write_timeout(Some(timeout))?;
        match stream.write(&bytes[offset..]) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "single-instance write stalled before the connection deadline",
                ));
            }
            Ok(n) => offset += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    let Some(timeout) = remaining_until(deadline) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "single-instance connection deadline exceeded",
        ));
    };
    stream.arm_write_timeout(Some(timeout))?;
    stream.flush()
}

#[cfg(any(unix, windows))]
fn dispatch_and_ack<S: DeadlineStream>(
    stream: &mut S,
    payload: SecondInstancePayload,
    ctx: &ListenerContext,
    deadline: Instant,
) {
    if payload.validate().is_err() {
        return;
    }
    let Ok(canonical_json) = serde_json::to_string(&payload) else {
        return;
    };

    let _ = ctx
        .handle
        .emit_plugin_event(PLUGIN_NAME, EVENT_SECOND_INSTANCE, canonical_json);
    if ctx.focus_on_second_instance {
        let _ = ctx.handle.window(WindowCommand::Focus);
    }
    ctx.listener.on_second_instance(&payload);

    let _ = write_all_until_deadline(stream, ACK_MESSAGE, deadline);
}

#[cfg(unix)]
fn handle_incoming_stream<S: DeadlineStream>(mut stream: S, ctx: &ListenerContext) {
    let deadline = Instant::now() + CONNECTION_DEADLINE;
    let Ok(raw_line) = read_line_until_deadline(&mut stream, MAX_PAYLOAD_BYTES, deadline) else {
        return;
    };
    let trimmed = raw_line.trim();
    if trimmed.is_empty() {
        return;
    }

    let Ok(payload) = serde_json::from_str::<SecondInstancePayload>(trimmed) else {
        return;
    };
    dispatch_and_ack(&mut stream, payload, ctx, deadline);
}

#[cfg(any(unix, windows))]
fn forward_over_stream<S: DeadlineStream>(
    mut stream: S,
    encoded_line: &[u8],
    shutdown_write: impl FnOnce(&mut S),
) -> bool {
    let deadline = Instant::now() + CONNECTION_DEADLINE;
    if write_all_until_deadline(&mut stream, encoded_line, deadline).is_err() {
        return false;
    }
    shutdown_write(&mut stream);
    match read_line_until_deadline(&mut stream, MAX_ACK_BYTES, deadline) {
        Ok(ack) => !ack.is_empty() && ack.trim() == "OK",
        Err(_) => false,
    }
}

#[cfg(any(unix, windows))]
fn is_stop_signaled(stop_rx: &flume::Receiver<()>) -> bool {
    !matches!(stop_rx.try_recv(), Err(flume::TryRecvError::Empty))
}

#[cfg(unix)]
enum ExistingSocketState {
    Connected(std::os::unix::net::UnixStream),
    StaleRemoved,
}

#[cfg(unix)]
fn probe_existing_unix_socket(
    endpoint_path: &Path,
) -> Result<ExistingSocketState, SingleInstanceError> {
    use std::io::ErrorKind;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::os::unix::net::UnixStream;

    let initial_meta = match std::fs::symlink_metadata(endpoint_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Ok(ExistingSocketState::StaleRemoved);
        }
        Err(source) => {
            return Err(SingleInstanceError::LockFailed {
                path: endpoint_path.to_path_buf(),
                source,
            });
        }
    };

    if initial_meta.file_type().is_symlink() {
        return Err(SingleInstanceError::LockFailed {
            path: endpoint_path.to_path_buf(),
            source: std::io::Error::new(
                ErrorKind::AlreadyExists,
                "refusing to connect to or unlink symbolic link at single-instance socket path",
            ),
        });
    }
    if !initial_meta.file_type().is_socket() {
        return Err(SingleInstanceError::LockFailed {
            path: endpoint_path.to_path_buf(),
            source: std::io::Error::new(
                ErrorKind::AlreadyExists,
                "refusing to unlink non-socket file at single-instance socket path",
            ),
        });
    }
    let expected_uid = current_uid();
    if initial_meta.uid() != expected_uid {
        return Err(SingleInstanceError::LockFailed {
            path: endpoint_path.to_path_buf(),
            source: std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "single-instance socket is owned by uid {}, expected {expected_uid}",
                    initial_meta.uid()
                ),
            ),
        });
    }

    match UnixStream::connect(endpoint_path) {
        Ok(stream) => Ok(ExistingSocketState::Connected(stream)),
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::ConnectionRefused | ErrorKind::NotFound
            ) =>
        {
            // Re-stat with `symlink_metadata` right before unlinking so a symlink swapped in
            // between `connect()` and `remove_file()` is never unlinked.
            match std::fs::symlink_metadata(endpoint_path) {
                Ok(now_meta) => {
                    if now_meta.file_type().is_symlink() || !now_meta.file_type().is_socket() {
                        return Err(SingleInstanceError::LockFailed {
                            path: endpoint_path.to_path_buf(),
                            source: std::io::Error::new(
                                ErrorKind::AlreadyExists,
                                "single-instance socket path changed to a symlink or non-socket",
                            ),
                        });
                    }
                    if now_meta.dev() == initial_meta.dev() && now_meta.ino() == initial_meta.ino()
                    {
                        std::fs::remove_file(endpoint_path).map_err(|source| {
                            SingleInstanceError::LockFailed {
                                path: endpoint_path.to_path_buf(),
                                source,
                            }
                        })?;
                    }
                }
                Err(stat_err) if stat_err.kind() == ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(SingleInstanceError::LockFailed {
                        path: endpoint_path.to_path_buf(),
                        source,
                    });
                }
            }
            Ok(ExistingSocketState::StaleRemoved)
        }
        Err(source) => Err(SingleInstanceError::LockFailed {
            path: endpoint_path.to_path_buf(),
            source,
        }),
    }
}

#[cfg(unix)]
fn acquire_unix_init_lock(lock_path: &Path) -> Result<std::fs::File, SingleInstanceError> {
    acquire_unix_init_lock_bounded(lock_path, INIT_LOCK_DEADLINE)
}

#[cfg(unix)]
fn acquire_unix_init_lock_bounded(
    lock_path: &Path,
    timeout: Duration,
) -> Result<std::fs::File, SingleInstanceError> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let expected_uid = current_uid();
    let deadline = Instant::now() + timeout;
    // Re-open and non-blockingly try_lock within `timeout` until our locked file descriptor
    // matches the non-symlink directory entry, preventing indefinite UI-thread hangs and
    // symlink-following attacks on `.lock`.
    loop {
        if let Ok(existing_meta) = std::fs::symlink_metadata(lock_path) {
            if existing_meta.file_type().is_symlink() {
                return Err(SingleInstanceError::LockFailed {
                    path: lock_path.to_path_buf(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "single-instance init lock path must not be a symbolic link",
                    ),
                });
            }
            if !existing_meta.file_type().is_file() {
                return Err(SingleInstanceError::LockFailed {
                    path: lock_path.to_path_buf(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "single-instance init lock path is not a regular file",
                    ),
                });
            }
            if existing_meta.uid() != expected_uid {
                return Err(SingleInstanceError::LockFailed {
                    path: lock_path.to_path_buf(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "single-instance init lock is owned by another user",
                    ),
                });
            }
        }

        let file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .open(lock_path)
            .map_err(|source| SingleInstanceError::LockFailed {
                path: lock_path.to_path_buf(),
                source,
            })?;

        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(SingleInstanceError::LockFailed {
                            path: lock_path.to_path_buf(),
                            source: std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                "timed out waiting for single-instance init lock",
                            ),
                        });
                    }
                    thread::sleep(LOCK_POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
                }
                Err(std::fs::TryLockError::Error(source)) => {
                    return Err(SingleInstanceError::LockFailed {
                        path: lock_path.to_path_buf(),
                        source,
                    });
                }
            }
        }

        let fd_meta = file
            .metadata()
            .map_err(|source| SingleInstanceError::LockFailed {
                path: lock_path.to_path_buf(),
                source,
            })?;
        // Use `symlink_metadata` (lstat) so a symlink at `lock_path` can never match `fd_meta`.
        match std::fs::symlink_metadata(lock_path) {
            Ok(path_meta)
                if !path_meta.file_type().is_symlink()
                    && fd_meta.dev() == path_meta.dev()
                    && fd_meta.ino() == path_meta.ino() =>
            {
                return Ok(file);
            }
            Ok(path_meta) if path_meta.file_type().is_symlink() => {
                return Err(SingleInstanceError::LockFailed {
                    path: lock_path.to_path_buf(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "single-instance init lock path was replaced with a symbolic link",
                    ),
                });
            }
            Ok(_) | Err(_) if Instant::now() >= deadline => {
                return Err(SingleInstanceError::LockFailed {
                    path: lock_path.to_path_buf(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "timed out reconciling single-instance init lock inode",
                    ),
                });
            }
            Ok(_) => continue,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(SingleInstanceError::LockFailed {
                    path: lock_path.to_path_buf(),
                    source,
                });
            }
        }
    }
}

#[cfg(unix)]
pub(crate) fn acquire_transport(
    app_id: &str,
    endpoint_path: PathBuf,
    payload: &SecondInstancePayload,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    use std::io::ErrorKind;
    use std::net::Shutdown;
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::UnixListener;

    let _ = windows_named_pipe_for_app_id(app_id)?;
    let encoded_line = serialize_payload_line(payload)?;
    validate_unix_socket_path_len(&endpoint_path, MAX_UNIX_SOCKET_PATH_BYTES)?;
    if let Some(parent) = endpoint_path.parent() {
        ensure_secure_unix_dir(parent)?;
    }

    let init_lock_path = endpoint_path.with_extension("lock");

    // Serialize bind/probe/stale-cleanup across concurrent startups so a second instance
    // never unlinks a socket between the primary's `bind()` and `listen()` syscalls.
    let connected_peer = {
        let _init_lock = acquire_unix_init_lock(&init_lock_path)?;
        let mut peer = None;
        for attempt in 0..MAX_BIND_ATTEMPTS {
            match UnixListener::bind(&endpoint_path) {
                Ok(listener) => {
                    if let Err(source) = std::fs::set_permissions(
                        &endpoint_path,
                        std::fs::Permissions::from_mode(0o600),
                    ) {
                        let _ = std::fs::remove_file(&endpoint_path);
                        return Err(SingleInstanceError::LockFailed {
                            path: endpoint_path,
                            source,
                        });
                    }
                    let meta = std::fs::symlink_metadata(&endpoint_path).map_err(|source| {
                        let _ = std::fs::remove_file(&endpoint_path);
                        SingleInstanceError::LockFailed {
                            path: endpoint_path.clone(),
                            source,
                        }
                    })?;
                    if meta.file_type().is_symlink()
                        || !meta.file_type().is_socket()
                        || meta.uid() != current_uid()
                        || (meta.permissions().mode() & 0o777) != 0o600
                    {
                        if !meta.file_type().is_symlink() && meta.file_type().is_socket() {
                            let _ = std::fs::remove_file(&endpoint_path);
                        }
                        return Err(SingleInstanceError::LockFailed {
                            path: endpoint_path,
                            source: std::io::Error::new(
                                ErrorKind::PermissionDenied,
                                "bound unix socket failed 0600 ownership or file-type verification",
                            ),
                        });
                    }
                    let socket_id = Some((meta.dev(), meta.ino()));
                    return spawn_unix_listener(
                        listener,
                        endpoint_path,
                        init_lock_path,
                        socket_id,
                        ctx,
                    );
                }
                Err(err) if err.kind() == ErrorKind::AddrInUse => {
                    match probe_existing_unix_socket(&endpoint_path)? {
                        ExistingSocketState::Connected(stream) => {
                            peer = Some(stream);
                            break;
                        }
                        ExistingSocketState::StaleRemoved if attempt + 1 == MAX_BIND_ATTEMPTS => {
                            return Err(SingleInstanceError::LockFailed {
                                path: endpoint_path,
                                source: err,
                            });
                        }
                        ExistingSocketState::StaleRemoved => {}
                    }
                }
                Err(source) => {
                    return Err(SingleInstanceError::LockFailed {
                        path: endpoint_path,
                        source,
                    });
                }
            }
        }
        peer
    };

    if let Some(stream) = connected_peer {
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
        let forwarded = forward_over_stream(stream, &encoded_line, |s| {
            let _ = s.shutdown(Shutdown::Write);
        });
        return Err(SingleInstanceError::AlreadyRunning { forwarded });
    }

    Err(SingleInstanceError::IpcFailed {
        message: "exceeded maximum single-instance lock bind attempts".to_string(),
    })
}

#[cfg(unix)]
fn spawn_unix_listener(
    listener: std::os::unix::net::UnixListener,
    endpoint_path: PathBuf,
    init_lock_path: PathBuf,
    socket_id: Option<(u64, u64)>,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    if let Err(source) = listener.set_nonblocking(true) {
        let _ = std::fs::remove_file(&endpoint_path);
        return Err(SingleInstanceError::LockFailed {
            path: endpoint_path,
            source,
        });
    }

    let (stop_tx, stop_rx) = flume::bounded::<()>(1);
    let (ready_tx, ready_rx) = flume::bounded::<()>(1);

    let thread = thread::Builder::new()
        .name("draki-single-instance".to_string())
        .spawn(move || {
            let ctx = Arc::new(ctx);
            let mut workers = ConnectionWorkers::new();
            let _ = ready_tx.send(());
            loop {
                if is_stop_signaled(&stop_rx) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        if is_stop_signaled(&stop_rx) {
                            break;
                        }
                        // On macOS/BSD an accepted socket inherits O_NONBLOCK from the listener.
                        if stream.set_nonblocking(false).is_err() {
                            continue;
                        }
                        let ctx = Arc::clone(&ctx);
                        // When the inflight cap is full, try_spawn drops the closure and its socket.
                        let _accepted =
                            workers.try_spawn(move || handle_incoming_stream(stream, &ctx));
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        match stop_rx.recv_timeout(POLL_INTERVAL) {
                            Ok(()) | Err(flume::RecvTimeoutError::Disconnected) => break,
                            Err(flume::RecvTimeoutError::Timeout) => {}
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            // Each worker enforces CONNECTION_DEADLINE, so join cannot hang on a slow peer.
            workers.join_all();
        })
        .map_err(|source| {
            let _ = std::fs::remove_file(&endpoint_path);
            remove_regular_non_symlink_file(&init_lock_path);
            SingleInstanceError::LockFailed {
                path: endpoint_path.clone(),
                source,
            }
        })?;

    let _ = ready_rx.recv_timeout(READY_WAIT_TIMEOUT);

    Ok(ActiveTransport {
        stop_tx,
        endpoint_path,
        init_lock_path,
        socket_id,
        thread: Some(thread),
    })
}

#[cfg(any(windows, test))]
fn constant_time_eq(lhs: &[u8], rhs: &[u8]) -> bool {
    if lhs.len() != rhs.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in lhs.iter().zip(rhs.iter()) {
        diff |= a ^ b;
    }
    std::hint::black_box(diff) == 0
}

#[cfg(any(windows, test))]
fn parse_windows_endpoint(raw: &str) -> Option<(u16, String)> {
    // Require the trailing newline written by the primary so partial flushes are never parsed.
    if !raw.ends_with('\n') {
        return None;
    }
    let line = raw.trim_end_matches(['\r', '\n']);
    let (port_str, token) = line.split_once(' ')?;
    let port = port_str.parse::<u16>().ok()?;
    if port == 0 || token.is_empty() || token.bytes().any(|b| !b.is_ascii_hexdigit()) {
        return None;
    }
    Some((port, token.to_string()))
}

#[cfg(any(windows, test))]
fn parse_authenticated_payload<'a>(line: &'a str, expected_token: &str) -> Option<&'a str> {
    let (received_token, json) = line.trim().split_once(' ')?;
    if !constant_time_eq(received_token.as_bytes(), expected_token.as_bytes()) {
        return None;
    }
    let json = json.trim();
    if json.is_empty() {
        return None;
    }
    Some(json)
}

#[cfg(windows)]
struct ZeroizingString(String);

#[cfg(windows)]
impl Drop for ZeroizingString {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(bytes);
    }
}

#[cfg(windows)]
impl ZeroizingString {
    fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(windows)]
fn zeroize_bytes(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(&bytes);
}

#[cfg(windows)]
fn generate_auth_token() -> Result<ZeroizingString, SingleInstanceError> {
    use std::fmt::Write as _;

    let mut bytes = [0u8; AUTH_TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|err| SingleInstanceError::IpcFailed {
        message: format!("failed to generate single-instance auth token: {err}"),
    })?;
    let mut hex = String::with_capacity(AUTH_TOKEN_BYTES * 2);
    for byte in bytes {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    bytes.fill(0);
    std::hint::black_box(bytes);
    Ok(ZeroizingString(hex))
}

#[cfg(windows)]
fn format_authenticated_frame(token: &str, encoded_payload_line: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(token.len() + 1 + encoded_payload_line.len());
    frame.extend_from_slice(token.as_bytes());
    frame.push(b' ');
    frame.extend_from_slice(encoded_payload_line);
    frame
}

#[cfg(windows)]
fn handle_windows_incoming_stream(
    mut stream: std::net::TcpStream,
    expected_token: &str,
    ctx: &ListenerContext,
) {
    let deadline = Instant::now() + CONNECTION_DEADLINE;
    let max_frame_bytes = MAX_PAYLOAD_BYTES + expected_token.len() as u64 + 1;
    let Ok(raw_line) = read_line_until_deadline(&mut stream, max_frame_bytes, deadline) else {
        return;
    };
    if raw_line.is_empty() {
        return;
    }

    let Some(json_slice) = parse_authenticated_payload(&raw_line, expected_token) else {
        return;
    };
    let Ok(payload) = serde_json::from_str::<SecondInstancePayload>(json_slice) else {
        return;
    };
    dispatch_and_ack(&mut stream, payload, ctx, deadline);
}

#[cfg(windows)]
fn open_windows_lock_file(path: &Path) -> Result<std::fs::File, SingleInstanceError> {
    for attempt in 0..WINDOWS_OPEN_RETRY_ATTEMPTS {
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            if meta.file_type().is_symlink() {
                return Err(SingleInstanceError::LockFailed {
                    path: path.to_path_buf(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "single-instance lock path must not be a symlink",
                    ),
                });
            }
            if !meta.is_file() {
                return Err(SingleInstanceError::LockFailed {
                    path: path.to_path_buf(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "single-instance lock path is not a regular file",
                    ),
                });
            }
        }
        match std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)
        {
            Ok(file) => return Ok(file),
            Err(err)
                if err.kind() == std::io::ErrorKind::PermissionDenied
                    && attempt + 1 < WINDOWS_OPEN_RETRY_ATTEMPTS =>
            {
                // Briefly retry if a dropping primary just marked the lock file delete-pending.
                thread::sleep(WINDOWS_OPEN_RETRY_INTERVAL);
            }
            Err(source) => {
                return Err(SingleInstanceError::LockFailed {
                    path: path.to_path_buf(),
                    source,
                });
            }
        }
    }
    unreachable!("retry loop returns on final attempt")
}

#[cfg(any(windows, test))]
fn write_windows_endpoint(
    addr_path: &Path,
    port: u16,
    token: &str,
) -> Result<(), SingleInstanceError> {
    if let Ok(meta) = std::fs::symlink_metadata(addr_path)
        && meta.file_type().is_symlink()
    {
        return Err(SingleInstanceError::LockFailed {
            path: addr_path.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "single-instance addr path must not be a symlink",
            ),
        });
    }

    let tmp_name = format!(
        ".{}.tmp-{}-{}",
        addr_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("addr"),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    );
    let tmp_path = match addr_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };
    if std::fs::symlink_metadata(&tmp_path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(SingleInstanceError::LockFailed {
            path: tmp_path,
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "single-instance addr temp path must not be a symlink",
            ),
        });
    }

    let write_tmp = (|| {
        use std::io::Write as _;

        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(format!("{port} {token}\n").as_bytes())?;
        file.sync_all()
    })();
    if let Err(source) = write_tmp {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(SingleInstanceError::LockFailed {
            path: addr_path.to_path_buf(),
            source,
        });
    }

    if let Ok(meta) = std::fs::symlink_metadata(addr_path) {
        if meta.file_type().is_symlink() {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(SingleInstanceError::LockFailed {
                path: addr_path.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "single-instance addr path must not be a symlink",
                ),
            });
        }
        if meta.is_file()
            && let Err(source) = std::fs::remove_file(addr_path)
        {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(SingleInstanceError::LockFailed {
                path: addr_path.to_path_buf(),
                source,
            });
        }
    }

    if let Err(source) = std::fs::rename(&tmp_path, addr_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(SingleInstanceError::LockFailed {
            path: addr_path.to_path_buf(),
            source,
        });
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn acquire_transport(
    app_id: &str,
    endpoint_path: PathBuf,
    payload: &SecondInstancePayload,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    use std::fs::TryLockError;
    use std::net::{Shutdown, TcpListener, TcpStream};

    let _pipe_name = windows_named_pipe_for_app_id(app_id)?;
    let encoded_line = serialize_payload_line(payload)?;
    if let Some(parent) = endpoint_path.parent() {
        if std::fs::symlink_metadata(parent).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(SingleInstanceError::LockFailed {
                path: parent.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "single-instance directory must not be a symlink",
                ),
            });
        }
        std::fs::create_dir_all(parent).map_err(|source| SingleInstanceError::LockFailed {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let addr_path = endpoint_path.with_extension("addr");

    for attempt in 0..MAX_BIND_ATTEMPTS {
        let lock_file = open_windows_lock_file(&endpoint_path)?;
        match lock_file.try_lock() {
            Ok(()) => {
                // Exclusive OS lock acquired: any previous primary is guaranteed dead by the kernel.
                // Clear any stale non-symlink metadata file before binding so concurrent secondaries
                // wait for the fresh `{port} {token}\n` record rather than probing an old port.
                if std::fs::symlink_metadata(&addr_path)
                    .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
                {
                    let _ = std::fs::remove_file(&addr_path);
                }

                let listener = TcpListener::bind("127.0.0.1:0").map_err(|source| {
                    let _ = std::fs::remove_file(&endpoint_path);
                    SingleInstanceError::LockFailed {
                        path: endpoint_path.clone(),
                        source,
                    }
                })?;
                if let Err(source) = listener.set_nonblocking(true) {
                    let _ = std::fs::remove_file(&endpoint_path);
                    return Err(SingleInstanceError::LockFailed {
                        path: endpoint_path,
                        source,
                    });
                }
                let port = listener
                    .local_addr()
                    .map_err(|source| {
                        let _ = std::fs::remove_file(&endpoint_path);
                        SingleInstanceError::LockFailed {
                            path: endpoint_path.clone(),
                            source,
                        }
                    })?
                    .port();
                let token = generate_auth_token().inspect_err(|_| {
                    let _ = std::fs::remove_file(&endpoint_path);
                })?;
                write_windows_endpoint(&addr_path, port, token.as_str()).inspect_err(|_| {
                    let _ = std::fs::remove_file(&addr_path);
                    let _ = std::fs::remove_file(&endpoint_path);
                })?;

                return spawn_windows_listener(
                    listener,
                    endpoint_path,
                    addr_path,
                    lock_file,
                    token,
                    ctx,
                );
            }
            Err(TryLockError::WouldBlock) => {
                // Release our handle immediately; the primary holds a mandatory OS byte-range lock
                // on `endpoint_path` and publishes `{port} {token}\n` in `addr_path`.
                drop(lock_file);

                for _ in 0..WINDOWS_ADDR_POLL_ATTEMPTS {
                    if std::fs::symlink_metadata(&addr_path)
                        .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
                        && let Ok(raw) = std::fs::read_to_string(&addr_path)
                        && let Some((target_port, target_token)) = parse_windows_endpoint(&raw)
                    {
                        let target_token = ZeroizingString(target_token);
                        if let Ok(stream) = TcpStream::connect(("127.0.0.1", target_port)) {
                            let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                            let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                            let mut frame =
                                format_authenticated_frame(target_token.as_str(), &encoded_line);
                            let forwarded = forward_over_stream(stream, &frame, |s| {
                                let _ = s.shutdown(Shutdown::Write);
                            });
                            zeroize_bytes(&mut frame);
                            drop(target_token);
                            return Err(SingleInstanceError::AlreadyRunning { forwarded });
                        }
                        drop(target_token);
                    }
                    thread::sleep(WINDOWS_ADDR_POLL_INTERVAL);
                }

                if attempt + 1 == MAX_BIND_ATTEMPTS {
                    return Err(SingleInstanceError::AlreadyRunning { forwarded: false });
                }
            }
            Err(TryLockError::Error(source)) => {
                return Err(SingleInstanceError::LockFailed {
                    path: endpoint_path,
                    source,
                });
            }
        }
    }

    Err(SingleInstanceError::IpcFailed {
        message: "exceeded maximum single-instance lock bind attempts".to_string(),
    })
}

#[cfg(windows)]
fn spawn_windows_listener(
    listener: std::net::TcpListener,
    endpoint_path: PathBuf,
    addr_path: PathBuf,
    lock_file: std::fs::File,
    token: ZeroizingString,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    let (stop_tx, stop_rx) = flume::bounded::<()>(1);
    let (ready_tx, ready_rx) = flume::bounded::<()>(1);

    let thread = match thread::Builder::new()
        .name("draki-single-instance".to_string())
        .spawn(move || {
            let ctx = Arc::new(ctx);
            let mut workers = ConnectionWorkers::new();
            let _ = ready_tx.send(());
            loop {
                if is_stop_signaled(&stop_rx) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        if is_stop_signaled(&stop_rx) {
                            break;
                        }
                        if stream.set_nonblocking(false).is_err() {
                            continue;
                        }
                        let ctx = Arc::clone(&ctx);
                        let token = token.as_str().to_string();
                        // When the inflight cap is full, try_spawn drops the closure and its socket.
                        let _accepted = workers.try_spawn(move || {
                            let token = ZeroizingString(token);
                            handle_windows_incoming_stream(stream, token.as_str(), &ctx);
                        });
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        match stop_rx.recv_timeout(POLL_INTERVAL) {
                            Ok(()) | Err(flume::RecvTimeoutError::Disconnected) => break,
                            Err(flume::RecvTimeoutError::Timeout) => {}
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            workers.join_all();
            drop(token);
        }) {
        Ok(thread) => thread,
        Err(source) => {
            let _ = std::fs::remove_file(&addr_path);
            let _ = std::fs::remove_file(&endpoint_path);
            drop(lock_file);
            return Err(SingleInstanceError::LockFailed {
                path: endpoint_path,
                source,
            });
        }
    };

    let _ = ready_rx.recv_timeout(READY_WAIT_TIMEOUT);

    Ok(ActiveTransport {
        stop_tx,
        endpoint_path,
        addr_path,
        _lock_file: Some(lock_file),
        thread: Some(thread),
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn acquire_transport(
    app_id: &str,
    endpoint_path: PathBuf,
    payload: &SecondInstancePayload,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    let coordinator = crate::web::WebSingleInstanceCoordinator::new(app_id)?;
    let web_guard = coordinator.acquire(
        payload,
        ctx.handle,
        ctx.listener,
        ctx.focus_on_second_instance,
    )?;
    Ok(ActiveTransport {
        endpoint_path,
        _web_guard: web_guard,
    })
}

#[cfg(not(any(unix, windows, target_arch = "wasm32")))]
pub(crate) fn acquire_transport(
    _app_id: &str,
    _endpoint_path: PathBuf,
    _payload: &SecondInstancePayload,
    _ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    Err(SingleInstanceError::IpcFailed {
        message: "single-instance lock is unsupported on this target platform".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_named_pipe_validator_enforces_prefix_length_reserved_names_and_specials() {
        let valid =
            windows_named_pipe_for_app_id("dev.draki.desktop_app-1").expect("valid named pipe");
        assert!(valid.starts_with(r"\\.\pipe\draki-"));
        validate_windows_named_pipe_path(&valid).expect("generated pipe path must validate");

        for bad in [
            "",
            r"\\remote-server\pipe\draki",
            r"//./pipe/draki",
            r"\\.\pipe\",
            r"\\.\pipe\ ",
            r"\\.\pipe\draki ",
            r"\\.\pipe\draki.",
            r"\\.\pipe\.",
            r"\\.\pipe\..",
            r"\\.\pipe\nested\pipe",
            r"\\.\pipe\bad/slash",
            r"\\.\pipe\bad:colon",
            r"\\.\pipe\bad*glob",
            r"\\.\pipe\bad?glob",
            r#"\\.\pipe\bad"quote"#,
            r"\\.\pipe\bad|pipe",
            "\\\\.\\pipe\\bad\0nul",
            "\\\\.\\pipe\\bad\nnewline",
            r"\\.\pipe\CON",
            r"\\.\pipe\nul.sock",
            r"\\.\pipe\com1",
            r"\\.\pipe\LPT9",
        ] {
            assert!(
                validate_windows_named_pipe_path(bad).is_err(),
                "expected invalid Windows pipe path for {bad:?}"
            );
        }

        let too_long = format!(r"\\.\pipe\{}", "a".repeat(MAX_WINDOWS_NAMED_PIPE_CHARS));
        assert!(validate_windows_named_pipe_path(&too_long).is_err());
    }

    #[test]
    fn unix_socket_sun_path_bounds_and_long_tmpdir_fallback_are_enforced() {
        use std::ffi::OsStr;

        let short_sock = Path::new("/tmp/draki-uid-501/draki-0123456789abcdef.sock");
        validate_unix_socket_path_len(short_sock, 103).expect("short socket fits macOS sun_path");

        let oversized_sock = PathBuf::from(format!("/{}/draki.sock", "a".repeat(120)));
        let err = validate_unix_socket_path_len(&oversized_sock, 103)
            .expect_err("path exceeding sun_path must be rejected");
        assert!(matches!(
            err,
            SingleInstanceError::LockFailed { ref source, .. }
                if source.kind() == std::io::ErrorKind::InvalidInput
                    && source.to_string().contains("sun_path limit")
        ));

        let long_xdg = format!("/run/{}", "x".repeat(95));
        let long_tmp = PathBuf::from(format!("/var/folders/{}", "y".repeat(90)));
        assert_eq!(
            default_unix_socket_dir_with_limit(Some(OsStr::new(&long_xdg)), &long_tmp, 501, 103,),
            PathBuf::from("/tmp/draki-uid-501")
        );
    }

    #[test]
    fn windows_endpoint_and_authenticated_frame_parsing_reject_malformed_or_unauthenticated_input()
    {
        assert_eq!(
            parse_windows_endpoint("45123 deadbeef01234567\n"),
            Some((45123, "deadbeef01234567".to_string()))
        );
        assert_eq!(parse_windows_endpoint("45123 deadbeef01234567"), None);
        assert_eq!(parse_windows_endpoint("0 deadbeef\n"), None);
        assert_eq!(parse_windows_endpoint("45123 \n"), None);
        assert_eq!(parse_windows_endpoint("45123 not-hex!\n"), None);
        assert_eq!(parse_windows_endpoint("notaport deadbeef\n"), None);

        let token = "0123456789abcdef0123456789abcdef";
        let payload_json = r#"{"args":["draki"],"cwd":"/tmp"}"#;
        assert_eq!(
            parse_authenticated_payload(&format!("{token} {payload_json}\n"), token),
            Some(payload_json)
        );
        assert_eq!(
            parse_authenticated_payload(
                &format!("ffffffffffffffffffffffffffffffff {payload_json}\n"),
                token
            ),
            None
        );
        assert_eq!(
            parse_authenticated_payload(&format!("short {payload_json}\n"), token),
            None
        );
        assert_eq!(
            parse_authenticated_payload(&format!("{payload_json}\n"), token),
            None
        );
        assert_eq!(
            parse_authenticated_payload(&format!("{token}   \n"), token),
            None
        );

        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secrex"));
        assert!(!constant_time_eq(b"secret", b"short"));
    }

    #[cfg(unix)]
    #[test]
    fn unix_default_socket_dir_uses_private_per_user_subdir_when_xdg_runtime_dir_is_absent_or_relative()
     {
        use std::ffi::OsStr;

        let shared_tmp = Path::new("/tmp");
        assert_eq!(
            default_unix_socket_dir(Some(OsStr::new("/run/user/1000")), shared_tmp, 1000),
            PathBuf::from("/run/user/1000/draki-ipc")
        );
        assert_eq!(
            default_unix_socket_dir(Some(OsStr::new("")), shared_tmp, 1000),
            PathBuf::from("/tmp/draki-uid-1000")
        );
        assert_eq!(
            default_unix_socket_dir(Some(OsStr::new("relative/runtime")), shared_tmp, 1000),
            PathBuf::from("/tmp/draki-uid-1000")
        );
        assert_eq!(
            default_unix_socket_dir(None, shared_tmp, 501),
            PathBuf::from("/tmp/draki-uid-501")
        );
        assert_ne!(default_unix_socket_dir(None, shared_tmp, 501), shared_tmp);
    }

    #[cfg(unix)]
    #[test]
    fn probe_existing_unix_socket_never_unlinks_symlinks_or_regular_files() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim.txt");
        std::fs::write(&victim, b"keep-me").unwrap();

        // 1. Live symlink pointing to an important file must NEVER be unlinked.
        let sym_live = dir.path().join("live-link.sock");
        symlink(&victim, &sym_live).unwrap();
        let err = probe_existing_unix_socket(&sym_live)
            .err()
            .expect("symlink socket path must fail");
        assert!(matches!(err, SingleInstanceError::LockFailed { .. }));
        assert!(
            std::fs::symlink_metadata(&sym_live).is_ok(),
            "live symlink itself must not be unlinked"
        );
        assert!(victim.exists(), "symlink target must remain untouched");

        // 2. Dangling symlink must NEVER be unlinked either.
        let sym_dangling = dir.path().join("dangling.sock");
        symlink(dir.path().join("nonexistent.sock"), &sym_dangling).unwrap();
        let err = probe_existing_unix_socket(&sym_dangling)
            .err()
            .expect("dangling symlink socket path must fail");
        assert!(matches!(err, SingleInstanceError::LockFailed { .. }));
        assert!(
            std::fs::symlink_metadata(&sym_dangling).is_ok(),
            "dangling symlink must not be unlinked"
        );

        // 3. Regular file occupying `.sock` path must NEVER be unlinked.
        let reg_sock = dir.path().join("regular.sock");
        std::fs::write(&reg_sock, b"regular").unwrap();
        let err = probe_existing_unix_socket(&reg_sock)
            .err()
            .expect("regular file at socket path must fail");
        assert!(matches!(err, SingleInstanceError::LockFailed { .. }));
        assert!(reg_sock.exists(), "regular file must not be unlinked");

        // 4. Symlinked `.lock` path is rejected by `acquire_unix_init_lock_bounded`.
        let sym_lock = dir.path().join("evil.lock");
        symlink(&victim, &sym_lock).unwrap();
        let lock_err = acquire_unix_init_lock_bounded(&sym_lock, Duration::from_millis(50))
            .expect_err("symlinked init lock must be rejected");
        assert!(matches!(lock_err, SingleInstanceError::LockFailed { .. }));
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep-me");
    }

    #[cfg(unix)]
    #[test]
    fn ensure_secure_unix_dir_creates_0700_and_rejects_symlinks_files_wrong_uid_and_writable_modes()
    {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = tempfile::tempdir().expect("create test tempdir");
        let uid = current_uid();

        // Creates a fresh private directory with mode 0o700 owned by current user.
        let private_dir = root.path().join(format!("draki-uid-{uid}"));
        ensure_secure_unix_dir_for_uid(&private_dir, uid)
            .expect("creating private 0o700 dir must succeed");
        let mode = std::fs::symlink_metadata(&private_dir)
            .expect("stat private dir")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);

        // Existing valid 0o700 directory owned by current user succeeds.
        ensure_secure_unix_dir_for_uid(&private_dir, uid)
            .expect("existing 0o700 dir must pass verification");

        // Regular file occupying socket directory path is rejected.
        let file_blocker = root.path().join("regular-file");
        std::fs::write(&file_blocker, b"not-a-dir").expect("create regular file");
        let file_err = ensure_secure_unix_dir_for_uid(&file_blocker, uid)
            .expect_err("regular file must be rejected as socket directory");
        assert!(matches!(
            file_err,
            SingleInstanceError::LockFailed { ref source, .. }
                if source.kind() == std::io::ErrorKind::NotADirectory
                    && source.to_string().contains("not a directory")
        ));

        // Wrong expected UID fails with PermissionDenied.
        let wrong_uid = ensure_secure_unix_dir_for_uid(&private_dir, uid.wrapping_add(1))
            .expect_err("directory owned by another uid must be rejected");
        assert!(matches!(
            wrong_uid,
            SingleInstanceError::LockFailed { ref source, .. }
                if source.kind() == std::io::ErrorKind::PermissionDenied
                    && source.to_string().contains("owned by uid")
        ));

        // Symlinked directory (live target) and dangling symlink are both rejected.
        let link_dir = root.path().join("squatted-link");
        symlink(&private_dir, &link_dir).expect("create symlink");
        let sym_err = ensure_secure_unix_dir_for_uid(&link_dir, uid)
            .expect_err("symlink socket directory must be rejected");
        assert!(matches!(
            sym_err,
            SingleInstanceError::LockFailed { ref source, .. }
                if source.kind() == std::io::ErrorKind::PermissionDenied
                    && source.to_string().contains("symlink")
        ));

        let dangling_link = root.path().join("dangling-link");
        symlink(root.path().join("missing-target"), &dangling_link)
            .expect("create dangling symlink");
        let dangling_err = ensure_secure_unix_dir_for_uid(&dangling_link, uid)
            .expect_err("dangling symlink socket directory must be rejected");
        assert!(matches!(
            dangling_err,
            SingleInstanceError::LockFailed { ref source, .. }
                if source.kind() == std::io::ErrorKind::PermissionDenied
                    && source.to_string().contains("symlink")
        ));

        // Group-writable (0o770) and world-writable (0o777) directories are rejected outright.
        for (name, perm) in [("group-writable-dir", 0o770), ("world-writable-dir", 0o777)] {
            let writable_dir = root.path().join(name);
            std::fs::create_dir(&writable_dir).expect("create writable dir");
            std::fs::set_permissions(&writable_dir, std::fs::Permissions::from_mode(perm))
                .expect("set writable permissions");
            let perm_err = ensure_secure_unix_dir_for_uid(&writable_dir, uid)
                .expect_err("group/world-writable directory must be rejected");
            assert!(matches!(
                perm_err,
                SingleInstanceError::LockFailed { ref source, .. }
                    if source.kind() == std::io::ErrorKind::PermissionDenied
                        && source.to_string().contains("group/world-writable")
            ));
        }

        // Owner-only-writable 0o755 directory is tightened to 0o700 via fchmod before bind.
        let tighten_dir = root.path().join("tighten-0755-dir");
        std::fs::create_dir(&tighten_dir).expect("create 0o755 dir");
        std::fs::set_permissions(&tighten_dir, std::fs::Permissions::from_mode(0o755))
            .expect("set 0o755");
        ensure_secure_unix_dir_for_uid(&tighten_dir, uid)
            .expect("owned 0o755 directory must be tightened to 0o700");
        let tightened_mode = std::fs::symlink_metadata(&tighten_dir)
            .expect("stat tightened dir")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(tightened_mode, 0o700);
    }

    #[test]
    fn read_line_enforces_deadline_and_rejects_oversized_frames_without_oom_or_truncation() {
        use std::io::{Read, Write};
        use std::time::{Duration, Instant};

        struct ChunkStream {
            data: Vec<u8>,
            pos: usize,
            reads: u32,
        }

        impl Read for ChunkStream {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.reads += 1;
                if self.pos >= self.data.len() || buf.is_empty() {
                    return Ok(0);
                }
                let take = (self.data.len() - self.pos).min(buf.len());
                buf[..take].copy_from_slice(&self.data[self.pos..self.pos + take]);
                self.pos += take;
                Ok(take)
            }
        }

        impl Write for ChunkStream {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                Ok(buf.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        impl DeadlineStream for ChunkStream {
            fn arm_read_timeout(&self, _: Option<Duration>) -> std::io::Result<()> {
                Ok(())
            }

            fn arm_write_timeout(&self, _: Option<Duration>) -> std::io::Result<()> {
                Ok(())
            }
        }

        let mut expired = ChunkStream {
            data: b"hello\n".to_vec(),
            pos: 0,
            reads: 0,
        };
        let err =
            read_line_until_deadline(&mut expired, 1024, Instant::now() - Duration::from_secs(1))
                .expect_err("expired deadline must fail before reading");
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(expired.reads, 0);

        let mut live = ChunkStream {
            data: b"{\"ok\":true}\n".to_vec(),
            pos: 0,
            reads: 0,
        };
        let line =
            read_line_until_deadline(&mut live, 1024, Instant::now() + Duration::from_secs(1))
                .expect("finite payload within the deadline");
        assert_eq!(line, "{\"ok\":true}\n");

        // Malicious sender streaming > max_bytes without newline MUST fail with InvalidData
        // rather than buffering unbounded bytes or returning a silently truncated JSON string.
        let mut flood_no_nl = ChunkStream {
            data: vec![b'A'; 4096],
            pos: 0,
            reads: 0,
        };
        let flood_err = read_line_until_deadline(
            &mut flood_no_nl,
            1024,
            Instant::now() + Duration::from_secs(1),
        )
        .expect_err("unterminated oversized stream must fail");
        assert_eq!(flood_err.kind(), std::io::ErrorKind::InvalidData);
        assert!(
            flood_no_nl.pos <= 1536,
            "reader must stop immediately after exceeding cap"
        );

        // Oversized frame WITH trailing newline also fails with InvalidData.
        let mut flood_with_nl = vec![b'B'; 1024];
        flood_with_nl.push(b'\n');
        let mut flood_nl_stream = ChunkStream {
            data: flood_with_nl,
            pos: 0,
            reads: 0,
        };
        let flood_nl_err = read_line_until_deadline(
            &mut flood_nl_stream,
            1024,
            Instant::now() + Duration::from_secs(1),
        )
        .expect_err("1025-byte frame must fail against 1024-byte cap");
        assert_eq!(flood_nl_err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn windows_endpoint_write_is_atomic_and_rejects_symlinks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let addr = dir.path().join("app.addr");
        write_windows_endpoint(&addr, 45123, "deadbeef").expect("atomic write");
        assert_eq!(
            std::fs::read_to_string(&addr).expect("read addr"),
            "45123 deadbeef\n"
        );
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "temp addr file must be renamed away");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.path().join("link.addr");
            symlink(&addr, &link).expect("symlink addr");
            let err = write_windows_endpoint(&link, 9, "aa")
                .expect_err("symlink addr path must be rejected");
            assert!(matches!(err, SingleInstanceError::LockFailed { .. }));
            assert_eq!(std::fs::read_to_string(&addr).unwrap(), "45123 deadbeef\n");
        }
    }

    #[cfg(unix)]
    #[test]
    fn contended_unix_init_lock_times_out_cleanly_without_stalling_boot() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lock_path = dir.path().join("wedged.lock");
        let holder = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .expect("open lock");
        holder.try_lock().expect("exclusive flock");

        let start = Instant::now();
        let err = acquire_unix_init_lock_bounded(&lock_path, Duration::from_millis(40))
            .expect_err("wedged lock must time out without hanging");
        assert!(start.elapsed() < Duration::from_millis(500));
        match err {
            SingleInstanceError::LockFailed { source, .. } => {
                assert_eq!(source.kind(), std::io::ErrorKind::TimedOut);
            }
            other => panic!("expected LockFailed(TimedOut), got {other:?}"),
        }
    }
}
