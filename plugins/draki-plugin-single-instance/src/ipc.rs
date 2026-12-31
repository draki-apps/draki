//! Platform-specific single-instance IPC listener and client forwarding.

#[cfg(any(unix, windows))]
use std::io::{Read, Write};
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
use crate::{EVENT_SECOND_INSTANCE, PLUGIN_NAME};
use crate::{SecondInstanceListener, SecondInstancePayload, SingleInstanceError};

#[cfg(any(unix, windows))]
const MAX_PAYLOAD_BYTES: u64 = 64 * 1024;
#[cfg(any(unix, windows))]
const MAX_ACK_BYTES: u64 = 16;
#[cfg(any(unix, windows))]
const ACK_MESSAGE: &[u8] = b"OK\n";
#[cfg(any(unix, windows))]
const IO_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(any(unix, windows))]
const CONNECTION_DEADLINE: Duration = Duration::from_secs(2);
#[cfg(any(unix, windows))]
const MAX_INFLIGHT_CONNECTIONS: usize = 4;
#[cfg(any(unix, windows))]
const POLL_INTERVAL: Duration = Duration::from_millis(20);
#[cfg(any(unix, windows))]
const MAX_BIND_ATTEMPTS: usize = 3;

#[cfg(windows)]
const WINDOWS_ADDR_POLL_ATTEMPTS: usize = 40;
#[cfg(windows)]
const WINDOWS_ADDR_POLL_INTERVAL: Duration = Duration::from_millis(25);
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
        use std::os::unix::fs::MetadataExt;

        // Acquire the inode-verified init lock BEFORE stopping the listener and unlinking so
        // another starting process cannot bind a replacement socket while we tear down.
        let _drop_lock = acquire_unix_init_lock(&self.init_lock_path).ok();

        let _ = self.stop_tx.try_send(());
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }

        // Only unlink `endpoint_path` if it still refers to the socket inode we bound, so an
        // old primary whose socket was externally replaced never unlinks a new primary's socket.
        match std::fs::symlink_metadata(&self.endpoint_path) {
            Ok(meta) if self.socket_id == Some((meta.dev(), meta.ino())) => {
                let _ = std::fs::remove_file(&self.endpoint_path);
                let _ = std::fs::remove_file(&self.init_lock_path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::remove_file(&self.init_lock_path);
            }
            Ok(_) | Err(_) => {}
        }
    }
}

#[cfg(windows)]
impl Drop for ActiveTransport {
    fn drop(&mut self) {
        let _ = self.stop_tx.try_send(());
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        // Remove the endpoint metadata and mark the lock file deleted while still holding
        // `_lock_file`, then close `_lock_file` so the OS completes deletion immediately.
        let _ = std::fs::remove_file(&self.addr_path);
        let _ = std::fs::remove_file(&self.endpoint_path);
        drop(self._lock_file.take());
    }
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
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: `geteuid` is a thread-safe POSIX syscall with no preconditions or memory side effects.
    unsafe { geteuid() }
}

#[cfg(unix)]
fn default_unix_socket_dir(
    xdg_runtime_dir: Option<&std::ffi::OsStr>,
    temp_dir: &Path,
    uid: u32,
) -> PathBuf {
    if let Some(runtime_dir) = xdg_runtime_dir
        && !runtime_dir.is_empty()
        && Path::new(runtime_dir).is_absolute()
    {
        return PathBuf::from(runtime_dir).join("draki-ipc");
    }
    temp_dir.join(format!("draki-uid-{uid}"))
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
    use std::io::ErrorKind;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    let create_err = match std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
    {
        Ok(()) => None,
        Err(err) if err.kind() == ErrorKind::AlreadyExists => None,
        Err(source) => Some(source),
    };

    let meta = match std::fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(source) => {
            return Err(SingleInstanceError::LockFailed {
                path: dir.to_path_buf(),
                source: create_err.unwrap_or(source),
            });
        }
    };

    if meta.file_type().is_symlink() {
        return Err(SingleInstanceError::LockFailed {
            path: dir.to_path_buf(),
            source: std::io::Error::new(
                ErrorKind::PermissionDenied,
                "single-instance socket directory must not be a symlink",
            ),
        });
    }
    if !meta.is_dir() {
        return Err(SingleInstanceError::LockFailed {
            path: dir.to_path_buf(),
            source: create_err.unwrap_or_else(|| {
                std::io::Error::new(
                    ErrorKind::NotADirectory,
                    "single-instance socket directory path is not a directory",
                )
            }),
        });
    }
    if meta.uid() != expected_uid {
        return Err(SingleInstanceError::LockFailed {
            path: dir.to_path_buf(),
            source: std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "single-instance socket directory is owned by uid {}, expected uid {expected_uid}",
                    meta.uid()
                ),
            ),
        });
    }

    let mode = meta.mode() & 0o777;
    if mode & 0o022 != 0 {
        return Err(SingleInstanceError::LockFailed {
            path: dir.to_path_buf(),
            source: std::io::Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "single-instance socket directory has group/world-writable permissions {mode:#05o}; expected owner-only access (0o700)"
                ),
            ),
        });
    }

    if mode & 0o077 != 0 {
        // Open the directory and verify its inode matches the non-symlink `symlink_metadata`
        // result before issuing `fchmod` via the file descriptor, eliminating symlink-swap TOCTOU.
        let dir_fd =
            std::fs::File::open(dir).map_err(|source| SingleInstanceError::LockFailed {
                path: dir.to_path_buf(),
                source,
            })?;
        let fd_meta = dir_fd
            .metadata()
            .map_err(|source| SingleInstanceError::LockFailed {
                path: dir.to_path_buf(),
                source,
            })?;
        if !fd_meta.is_dir()
            || fd_meta.dev() != meta.dev()
            || fd_meta.ino() != meta.ino()
            || fd_meta.uid() != expected_uid
            || (fd_meta.mode() & 0o022) != 0
        {
            return Err(SingleInstanceError::LockFailed {
                path: dir.to_path_buf(),
                source: std::io::Error::new(
                    ErrorKind::PermissionDenied,
                    "single-instance socket directory changed during security verification",
                ),
            });
        }
        dir_fd
            .set_permissions(std::fs::Permissions::from_mode(0o700))
            .map_err(|source| SingleInstanceError::LockFailed {
                path: dir.to_path_buf(),
                source,
            })?;
        let verified =
            std::fs::symlink_metadata(dir).map_err(|source| SingleInstanceError::LockFailed {
                path: dir.to_path_buf(),
                source,
            })?;
        if verified.file_type().is_symlink()
            || !verified.is_dir()
            || verified.dev() != fd_meta.dev()
            || verified.ino() != fd_meta.ino()
            || verified.uid() != expected_uid
            || (verified.mode() & 0o077) != 0
        {
            return Err(SingleInstanceError::LockFailed {
                path: dir.to_path_buf(),
                source: std::io::Error::new(
                    ErrorKind::PermissionDenied,
                    "single-instance socket directory failed post-fchmod security verification",
                ),
            });
        }
    }

    Ok(())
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

#[cfg(any(unix, windows))]
trait DeadlineStream: Read + Write {
    fn arm_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()>;
    fn arm_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()>;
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

#[cfg(any(unix, windows))]
fn remaining_until(deadline: Instant) -> Option<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        None
    } else {
        Some(remaining.min(IO_TIMEOUT))
    }
}

#[cfg(any(unix, windows))]
fn read_line_until_deadline<S: DeadlineStream>(
    stream: &mut S,
    max_bytes: u64,
    deadline: Instant,
) -> std::io::Result<String> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 512];
    loop {
        let Some(timeout) = remaining_until(deadline) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "single-instance connection deadline exceeded",
            ));
        };
        stream.arm_read_timeout(Some(timeout))?;
        if raw.len() as u64 >= max_bytes {
            break;
        }
        let read = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        let room = (max_bytes as usize).saturating_sub(raw.len());
        raw.extend_from_slice(&buf[..read.min(room)]);
        if raw.contains(&b'\n') {
            break;
        }
    }
    if let Some(pos) = raw.iter().position(|byte| *byte == b'\n') {
        raw.truncate(pos + 1);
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
    use std::os::unix::net::UnixStream;

    match UnixStream::connect(endpoint_path) {
        Ok(stream) => Ok(ExistingSocketState::Connected(stream)),
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::ConnectionRefused | ErrorKind::NotFound
            ) =>
        {
            let _ = std::fs::remove_file(endpoint_path);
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
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    // Re-open and re-lock until our locked file descriptor matches the current directory entry,
    // avoiding the classic flock-on-unlinked-inode race when another holder unlinks the lock file.
    loop {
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
        file.lock()
            .map_err(|source| SingleInstanceError::LockFailed {
                path: lock_path.to_path_buf(),
                source,
            })?;

        let fd_meta = file
            .metadata()
            .map_err(|source| SingleInstanceError::LockFailed {
                path: lock_path.to_path_buf(),
                source,
            })?;
        match std::fs::metadata(lock_path) {
            Ok(path_meta)
                if fd_meta.dev() == path_meta.dev() && fd_meta.ino() == path_meta.ino() =>
            {
                return Ok(file);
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
    _app_id: &str,
    endpoint_path: PathBuf,
    payload: &SecondInstancePayload,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    use std::io::ErrorKind;
    use std::net::Shutdown;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::os::unix::net::UnixListener;

    let encoded_line = serialize_payload_line(payload)?;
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
                    let socket_id = std::fs::symlink_metadata(&endpoint_path)
                        .ok()
                        .map(|m| (m.dev(), m.ino()));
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
            let _ = std::fs::remove_file(&init_lock_path);
            SingleInstanceError::LockFailed {
                path: endpoint_path.clone(),
                source,
            }
        })?;

    let _ = ready_rx.recv();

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
        for byte in &mut bytes {
            *byte = 0;
        }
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
    for byte in bytes.iter_mut() {
        *byte = 0;
    }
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
    for byte in &mut bytes {
        *byte = 0;
    }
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
    _app_id: &str,
    endpoint_path: PathBuf,
    payload: &SecondInstancePayload,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    use std::fs::TryLockError;
    use std::net::{Shutdown, TcpListener, TcpStream};

    let encoded_line = serialize_payload_line(payload)?;
    if let Some(parent) = endpoint_path.parent() {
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
                // Clear any stale metadata file before binding so concurrent secondaries wait for
                // the fresh `{port} {token}\n` record rather than probing an old port.
                let _ = std::fs::remove_file(&addr_path);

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
                    if let Ok(raw) = std::fs::read_to_string(&addr_path)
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

    let _ = ready_rx.recv();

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
    fn read_line_enforces_total_deadline_when_bytes_trickle() {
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
                buf[0] = self.data[self.pos];
                self.pos += 1;
                Ok(1)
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
}
