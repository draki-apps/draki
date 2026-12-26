//! Platform-specific single-instance IPC listener and client forwarding.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use draki_runtime::{AppHandle, WindowCommand};

use crate::{
    EVENT_SECOND_INSTANCE, PLUGIN_NAME, SecondInstanceListener, SecondInstancePayload,
    SingleInstanceError,
};

const MAX_PAYLOAD_BYTES: u64 = 64 * 1024;
const MAX_ACK_BYTES: u64 = 16;
const ACK_MESSAGE: &[u8] = b"OK\n";
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_BIND_ATTEMPTS: usize = 3;

pub(crate) struct ListenerContext {
    pub(crate) handle: AppHandle,
    pub(crate) listener: Arc<dyn SecondInstanceListener>,
    pub(crate) focus_on_second_instance: bool,
}

pub(crate) struct ActiveTransport {
    stop: Arc<AtomicBool>,
    endpoint_path: PathBuf,
    #[cfg(unix)]
    init_lock_path: PathBuf,
    #[cfg(windows)]
    port: u16,
    thread: Option<JoinHandle<()>>,
}

impl ActiveTransport {
    pub(crate) fn endpoint_path(&self) -> &Path {
        &self.endpoint_path
    }
}

impl Drop for ActiveTransport {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        #[cfg(unix)]
        wake_unix_listener(&self.endpoint_path);
        #[cfg(windows)]
        wake_windows_listener(self.port);

        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.endpoint_path);
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.init_lock_path);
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
    #[cfg(target_os = "linux")]
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
        && !runtime_dir.is_empty()
    {
        return PathBuf::from(runtime_dir);
    }
    std::env::temp_dir()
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

fn handle_incoming_stream<S: Read + Write>(mut stream: S, ctx: &ListenerContext) {
    let mut raw_line = String::new();
    let read_result = {
        let limited = (&mut stream).take(MAX_PAYLOAD_BYTES);
        let mut reader = BufReader::new(limited);
        reader.read_line(&mut raw_line)
    };
    let Ok(bytes_read) = read_result else {
        return;
    };
    let trimmed = raw_line.trim();
    if bytes_read == 0 || trimmed.is_empty() {
        return;
    }

    let Ok(payload) = serde_json::from_str::<SecondInstancePayload>(trimmed) else {
        return;
    };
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

    let _ = stream.write_all(ACK_MESSAGE);
    let _ = stream.flush();
}

fn forward_over_stream<S: Read + Write>(
    mut stream: S,
    encoded_line: &[u8],
    shutdown_write: impl FnOnce(&mut S),
) -> bool {
    if stream.write_all(encoded_line).is_err() || stream.flush().is_err() {
        return false;
    }
    shutdown_write(&mut stream);

    let mut ack = String::new();
    let limited = (&mut stream).take(MAX_ACK_BYTES);
    let mut reader = BufReader::new(limited);
    matches!(reader.read_line(&mut ack), Ok(n) if n > 0 && ack.trim() == "OK")
}

#[cfg(unix)]
fn wake_unix_listener(path: &Path) {
    let _ = std::os::unix::net::UnixStream::connect(path);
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
        Err(err) if matches!(err.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) => {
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
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|source| SingleInstanceError::LockFailed {
            path: lock_path.to_path_buf(),
            source,
        })?;
    file.lock().map_err(|source| SingleInstanceError::LockFailed {
        path: lock_path.to_path_buf(),
        source,
    })?;
    Ok(file)
}

#[cfg(unix)]
pub(crate) fn acquire_transport(
    endpoint_path: PathBuf,
    payload: &SecondInstancePayload,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    use std::io::ErrorKind;
    use std::net::Shutdown;
    use std::os::unix::net::UnixListener;

    if let Some(parent) = endpoint_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| SingleInstanceError::LockFailed {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let encoded_line = serialize_payload_line(payload)?;
    let init_lock_path = endpoint_path.with_extension("lock");

    // Serialize bind/probe/stale-cleanup across concurrent startups so a second instance
    // never unlinks a socket between the primary's `bind()` and `listen()` syscalls.
    let connected_peer = {
        let _init_lock = acquire_unix_init_lock(&init_lock_path)?;
        let mut peer = None;
        for attempt in 0..MAX_BIND_ATTEMPTS {
            match UnixListener::bind(&endpoint_path) {
                Ok(listener) => {
                    return spawn_unix_listener(listener, endpoint_path, init_lock_path, ctx);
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
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let (ready_tx, ready_rx) = flume::bounded::<()>(1);

    let thread = thread::Builder::new()
        .name("draki-single-instance".to_string())
        .spawn(move || {
            let _ = ready_tx.send(());
            while !thread_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        if thread_stop.load(Ordering::Acquire) {
                            break;
                        }
                        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                        handle_incoming_stream(stream, &ctx);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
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
        stop,
        endpoint_path,
        init_lock_path,
        thread: Some(thread),
    })
}

#[cfg(windows)]
fn wake_windows_listener(port: u16) {
    let _ = std::net::TcpStream::connect(("127.0.0.1", port));
}

#[cfg(windows)]
pub(crate) fn acquire_transport(
    endpoint_path: PathBuf,
    payload: &SecondInstancePayload,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    use std::io::ErrorKind;
    use std::net::{Shutdown, TcpListener, TcpStream};

    if let Some(parent) = endpoint_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| SingleInstanceError::LockFailed {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let encoded_line = serialize_payload_line(payload)?;

    for attempt in 0..MAX_BIND_ATTEMPTS {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|source| {
            SingleInstanceError::LockFailed {
                path: endpoint_path.clone(),
                source,
            }
        })?;
        let port = listener
            .local_addr()
            .map_err(|source| SingleInstanceError::LockFailed {
                path: endpoint_path.clone(),
                source,
            })?
            .port();

        let staging_path = endpoint_path.with_extension(format!("tmp.{}.{}", std::process::id(), port));
        std::fs::write(&staging_path, port.to_string()).map_err(|source| {
            SingleInstanceError::LockFailed {
                path: staging_path.clone(),
                source,
            }
        })?;

        let link_result = std::fs::hard_link(&staging_path, &endpoint_path);
        let _ = std::fs::remove_file(&staging_path);

        match link_result {
            Ok(()) => return spawn_windows_listener(listener, endpoint_path, port, ctx),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                drop(listener);
                let existing_port = std::fs::read_to_string(&endpoint_path)
                    .ok()
                    .and_then(|raw| raw.trim().parse::<u16>().ok());

                if let Some(target_port) = existing_port
                    && let Ok(stream) = TcpStream::connect(("127.0.0.1", target_port))
                {
                    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                    let forwarded = forward_over_stream(stream, &encoded_line, |s| {
                        let _ = s.shutdown(Shutdown::Write);
                    });
                    return Err(SingleInstanceError::AlreadyRunning { forwarded });
                }

                let _ = std::fs::remove_file(&endpoint_path);
                if attempt + 1 == MAX_BIND_ATTEMPTS {
                    return Err(SingleInstanceError::LockFailed {
                        path: endpoint_path,
                        source: err,
                    });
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

    Err(SingleInstanceError::IpcFailed {
        message: "exceeded maximum single-instance lock bind attempts".to_string(),
    })
}

#[cfg(windows)]
fn spawn_windows_listener(
    listener: std::net::TcpListener,
    endpoint_path: PathBuf,
    port: u16,
    ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let (ready_tx, ready_rx) = flume::bounded::<()>(1);

    let thread = thread::Builder::new()
        .name("draki-single-instance".to_string())
        .spawn(move || {
            let _ = ready_tx.send(());
            while !thread_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        if thread_stop.load(Ordering::Acquire) {
                            break;
                        }
                        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                        handle_incoming_stream(stream, &ctx);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        })
        .map_err(|source| {
            let _ = std::fs::remove_file(&endpoint_path);
            SingleInstanceError::LockFailed {
                path: endpoint_path.clone(),
                source,
            }
        })?;

    let _ = ready_rx.recv();

    Ok(ActiveTransport {
        stop,
        endpoint_path,
        port,
        thread: Some(thread),
    })
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn acquire_transport(
    _endpoint_path: PathBuf,
    _payload: &SecondInstancePayload,
    _ctx: ListenerContext,
) -> Result<ActiveTransport, SingleInstanceError> {
    Err(SingleInstanceError::IpcFailed {
        message: "single-instance lock is only supported on desktop platforms".to_string(),
    })
}
