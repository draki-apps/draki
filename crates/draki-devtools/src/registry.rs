//! Cross-platform live DevTools instance discovery registry with stale PID / socket GC.
//!
//! Every `ipc://` [`crate::DevToolsServer`] publishes an [`InstanceDescriptor`] as
//! `<registry_dir>/draki-<pid>-<seq>.instance.json` (owner-only `0o600` on Unix) for the lifetime
//! of its [`InstanceLease`]. Clients such as `draki-cli` call [`list_live_instances`] to discover
//! running apps without scanning sockets. Entries and Unix sockets left behind by crashed
//! processes are removed only after their owning PID is confirmed dead.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use web_time::{SystemTime, UNIX_EPOCH};

/// Protocol version advertised in `StateApi.health` and every [`InstanceDescriptor`].
pub const DEVTOOLS_PROTOCOL_VERSION: &str = "1.0.0";
/// Backwards-compatible alias for [`DEVTOOLS_PROTOCOL_VERSION`].
pub const REGISTRY_PROTOCOL_VERSION: &str = DEVTOOLS_PROTOCOL_VERSION;
const INSTANCE_FILE_PREFIX: &str = "draki-";
const INSTANCE_FILE_SUFFIX: &str = ".instance.json";
/// Registry descriptors larger than this are ignored (corrupt or hostile files).
const MAX_DESCRIPTOR_BYTES: u64 = 64 * 1024;

static LEASE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Discovery metadata describing a live DevTools JSON-RPC server.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct InstanceDescriptor {
    pub pid: u32,
    pub engine: String,
    pub app_title: String,
    pub endpoint: String,
    pub mode: String,
    pub build_id: u64,
    pub build_id_hex: String,
    pub protocol_version: String,
    pub started_at_ms: u64,
}

impl InstanceDescriptor {
    /// Builds a descriptor for the current process with `protocol_version` and `started_at_ms` set.
    pub fn for_current_process(
        engine: impl Into<String>,
        app_title: impl Into<String>,
        endpoint: impl Into<String>,
        mode: impl Into<String>,
        build_id: u64,
    ) -> Self {
        Self {
            pid: std::process::id(),
            engine: engine.into(),
            app_title: app_title.into(),
            endpoint: endpoint.into(),
            mode: mode.into(),
            build_id,
            build_id_hex: crate::codemap::format_build_id_hex(build_id),
            protocol_version: DEVTOOLS_PROTOCOL_VERSION.to_string(),
            started_at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
                .unwrap_or_default(),
        }
    }
}

/// Returns the per-user registry directory.
///
/// Unix: `<default_ipc_dir()>/instances`. Windows: `%LOCALAPPDATA%\draki\devtools\instances`,
/// falling back to `<temp>/draki-devtools/instances`.
pub fn default_registry_dir() -> PathBuf {
    #[cfg(unix)]
    {
        crate::security::default_ipc_dir().join("instances")
    }
    #[cfg(windows)]
    {
        match std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            Some(local) => PathBuf::from(local)
                .join("draki")
                .join("devtools")
                .join("instances"),
            None => std::env::temp_dir()
                .join("draki-devtools")
                .join("instances"),
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        std::env::temp_dir()
            .join("draki-devtools")
            .join("instances")
    }
}

/// RAII registry entry: writes the descriptor on [`InstanceLease::acquire`] and removes it on drop.
#[derive(Debug)]
pub struct InstanceLease {
    path: PathBuf,
    descriptor: InstanceDescriptor,
}

impl InstanceLease {
    /// Atomically publishes `descriptor` into `registry_dir` (created owner-only if missing).
    pub fn acquire(registry_dir: &Path, descriptor: InstanceDescriptor) -> io::Result<Self> {
        let dir = crate::security::ensure_secure_export_dir(registry_dir)
            .map_err(|msg| io::Error::new(io::ErrorKind::PermissionDenied, msg))?;
        let seq = LEASE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(
            "{INSTANCE_FILE_PREFIX}{}-{seq}{INSTANCE_FILE_SUFFIX}",
            descriptor.pid
        ));
        let bytes = serde_json::to_vec_pretty(&descriptor)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        crate::security::write_file_atomically_no_symlink(&path, &bytes)?;
        Ok(Self { path, descriptor })
    }

    /// Path of the published registry file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Descriptor published by this lease.
    pub fn descriptor(&self) -> &InstanceDescriptor {
        &self.descriptor
    }

    /// Explicitly unpublishes and removes the registry descriptor file, propagating any filesystem
    /// error (other than [`io::ErrorKind::NotFound`]).
    pub fn release(mut self) -> io::Result<()> {
        let path = std::mem::take(&mut self.path);
        remove_lease_file(&path)
    }
}

fn remove_lease_file(path: &Path) -> io::Result<()> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "refusing to unlink non-regular instance lease path {}",
                path.display()
            ),
        ));
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

impl Drop for InstanceLease {
    fn drop(&mut self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        if let Err(err) = remove_lease_file(&self.path) {
            eprintln!(
                "[draki-devtools] warning: failed to remove instance lease {}: {err}",
                self.path.display()
            );
        }
    }
}

/// Returns `true` when `pid` refers to a running process (conservatively `true` when unknown).
///
/// Unix uses `kill(pid, 0)` (`EPERM` means alive but owned by another user, `ESRCH` means dead).
/// Windows uses `OpenProcess` + `GetExitCodeProcess`. `pid == 0` is never considered alive.
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    platform::is_pid_alive(pid)
}

#[cfg(unix)]
mod platform {
    // POSIX errno values shared by Linux, macOS, and the BSDs.
    const EPERM: i32 = 1;
    const ESRCH: i32 = 3;

    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }

    pub(super) fn is_pid_alive(pid: u32) -> bool {
        // Values above i32::MAX would be negative (process-group broadcast); never signal those.
        let Ok(raw) = i32::try_from(pid) else {
            return false;
        };
        if raw <= 0 {
            return false;
        }
        // SAFETY: signal 0 performs only existence and permission checks; no signal is delivered.
        let ret = unsafe { kill(raw, 0) };
        if ret == 0 {
            return true;
        }
        // ESRCH (no such process) -> dead; EPERM -> alive under another uid; other errors are
        // treated conservatively as alive so live files are never removed.
        match std::io::Error::last_os_error().raw_os_error() {
            Some(EPERM) => true,
            Some(ESRCH) => false,
            _ => true,
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const ERROR_INVALID_PARAMETER: i32 = 87;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
        fn GetExitCodeProcess(process: *mut c_void, exit_code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    pub(super) fn is_pid_alive(pid: u32) -> bool {
        // SAFETY: OpenProcess has no memory preconditions; a null return signals failure.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            // ERROR_INVALID_PARAMETER means no such process; access denied means it exists.
            return std::io::Error::last_os_error().raw_os_error() != Some(ERROR_INVALID_PARAMETER);
        }
        let mut code: u32 = 0;
        // SAFETY: `handle` is a valid process handle and `code` is a valid out pointer.
        let ok = unsafe { GetExitCodeProcess(handle, &mut code) };
        // SAFETY: `handle` was returned by OpenProcess and is closed exactly once.
        unsafe {
            CloseHandle(handle);
        }
        ok == 0 || code == STILL_ACTIVE
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    pub(super) fn is_pid_alive(_pid: u32) -> bool {
        true
    }
}

/// Parses `draki-<pid>-<seq>.instance.json`, returning the owning PID.
fn parse_instance_file_pid(name: &str) -> Option<u32> {
    let core = name
        .strip_prefix(INSTANCE_FILE_PREFIX)?
        .strip_suffix(INSTANCE_FILE_SUFFIX)?;
    let (pid, seq) = core.split_once('-')?;
    seq.parse::<u64>().ok()?;
    pid.parse::<u32>().ok()
}

/// Parses DevTools socket names `draki-<engine>-<pid>-<seq>.sock`, `draki-<pid>-<seq>.sock`, or
/// the compact App Sandbox form `s<pid>-<seq>.sock`, returning the owning PID.
#[cfg_attr(not(unix), allow(dead_code))]
fn parse_socket_file_pid(name: &str) -> Option<u32> {
    let core = name.strip_suffix(".sock")?;
    if let Some(rest) = core.strip_prefix(INSTANCE_FILE_PREFIX) {
        let mut parts = rest.rsplitn(3, '-');
        let seq = parts.next()?;
        let pid = parts.next()?;
        if let Some(engine) = parts.next()
            && engine.is_empty()
        {
            return None;
        }
        seq.parse::<u64>().ok()?;
        return pid.parse::<u32>().ok();
    }
    let rest = core.strip_prefix('s')?;
    let (pid, seq) = rest.split_once('-')?;
    seq.parse::<u64>().ok()?;
    pid.parse::<u32>().ok()
}

/// Regular (non-symlink) files in `dir` whose name yields a PID via `parse`.
fn owned_entries(
    dir: &Path,
    parse: fn(&str) -> Option<u32>,
) -> impl Iterator<Item = (PathBuf, std::fs::Metadata, u32)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(move |entry| {
            let name = entry.file_name();
            let pid = parse(name.to_str()?)?;
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).ok()?;
            if meta.file_type().is_symlink() {
                return None;
            }
            Some((path, meta, pid))
        })
}

/// Removes `*.instance.json` registry files whose owning PID is confirmed dead.
///
/// Never touches symlinks, directories, unrelated files, or entries owned by live processes.
/// Returns the number of removed entries.
pub fn sweep_stale_instances(registry_dir: &Path) -> usize {
    owned_entries(registry_dir, parse_instance_file_pid)
        .filter(|(_, meta, pid)| meta.is_file() && !is_pid_alive(*pid))
        .filter(|(path, _, _)| match std::fs::remove_file(path) {
            Ok(()) => true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => {
                eprintln!(
                    "[draki-devtools] warning: failed to sweep stale instance {}: {err}",
                    path.display()
                );
                false
            }
        })
        .count()
}

/// Removes DevTools Unix socket files (`draki-*-<pid>-<seq>.sock` / `s<pid>-<seq>.sock`) whose
/// owning PID is confirmed dead. Only actual sockets are removed; symlinks, regular files, and
/// live-PID sockets are left untouched. Always returns `0` on non-Unix platforms.
pub fn sweep_stale_unix_sockets(ipc_dir: &Path) -> usize {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        owned_entries(ipc_dir, parse_socket_file_pid)
            .filter(|(_, meta, pid)| meta.file_type().is_socket() && !is_pid_alive(*pid))
            .filter(|(path, _, _)| match std::fs::remove_file(path) {
                Ok(()) => true,
                Err(err) if err.kind() == io::ErrorKind::NotFound => false,
                Err(err) => {
                    eprintln!(
                        "[draki-devtools] warning: failed to sweep stale socket {}: {err}",
                        path.display()
                    );
                    false
                }
            })
            .count()
    }
    #[cfg(not(unix))]
    {
        let _ = ipc_dir;
        0
    }
}

/// Lists live DevTools instances from [`default_registry_dir`], sweeping dead entries first.
pub fn list_live_instances() -> Vec<InstanceDescriptor> {
    list_live_instances_in(&default_registry_dir())
}

/// Lists live DevTools instances from `registry_dir`, sweeping dead entries first.
///
/// Descriptors are sorted by `(started_at_ms, pid, endpoint)`. Unparseable, oversized, or
/// mismatched-PID files are skipped.
pub fn list_live_instances_in(registry_dir: &Path) -> Vec<InstanceDescriptor> {
    sweep_stale_instances(registry_dir);
    let mut live: Vec<InstanceDescriptor> = owned_entries(registry_dir, parse_instance_file_pid)
        .filter(|(_, meta, _)| meta.is_file() && meta.len() <= MAX_DESCRIPTOR_BYTES)
        .filter_map(|(path, _, file_pid)| {
            let bytes = std::fs::read(&path).ok()?;
            let desc: InstanceDescriptor = serde_json::from_slice(&bytes).ok()?;
            (desc.pid == file_pid && is_pid_alive(desc.pid)).then_some(desc)
        })
        .collect();
    live.sort_by(|a, b| {
        a.started_at_ms
            .cmp(&b.started_at_ms)
            .then_with(|| a.pid.cmp(&b.pid))
            .then_with(|| a.endpoint.cmp(&b.endpoint))
    });
    live
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDirGuard;

    /// Returns a PID that is guaranteed dead: spawn a short-lived child and reap it.
    fn dead_pid() -> u32 {
        #[cfg(unix)]
        let mut child = std::process::Command::new("true")
            .spawn()
            .expect("spawn `true`");
        #[cfg(windows)]
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
            .expect("spawn cmd");
        let pid = child.id();
        child.wait().expect("reap child");
        pid
    }

    fn descriptor(pid: u32, started_at_ms: u64, endpoint: &str) -> InstanceDescriptor {
        InstanceDescriptor {
            pid,
            engine: "gpui".into(),
            app_title: format!("App {pid}"),
            endpoint: endpoint.into(),
            mode: "read_only".into(),
            build_id: 0x0011_2233_4455_6677,
            build_id_hex: "0011223344556677".into(),
            protocol_version: REGISTRY_PROTOCOL_VERSION.into(),
            started_at_ms,
        }
    }

    #[test]
    fn pid_liveness_detects_self_dead_and_invalid_pids() {
        assert!(is_pid_alive(std::process::id()));
        assert!(!is_pid_alive(0));
        assert!(!is_pid_alive(dead_pid()));
        #[cfg(unix)]
        {
            // Negative-when-cast PIDs must never be signalled (process-group broadcast).
            assert!(!is_pid_alive(u32::MAX));
            // PID 1 (init/launchd) exists but is owned by root: EPERM still means alive.
            assert!(is_pid_alive(1));
        }
    }

    #[test]
    fn filename_parsers_accept_only_devtools_patterns() {
        assert_eq!(
            parse_instance_file_pid("draki-42-7.instance.json"),
            Some(42)
        );
        for bad in [
            "draki-42.instance.json",
            "draki-x-1.instance.json",
            "other-42-1.instance.json",
            "draki-42-1.instance.json.bak",
            "draki-42-1.json",
        ] {
            assert_eq!(parse_instance_file_pid(bad), None, "{bad}");
        }

        assert_eq!(parse_socket_file_pid("draki-gpui-123-4.sock"), Some(123));
        assert_eq!(
            parse_socket_file_pid("draki-test-my-app-55-9.sock"),
            Some(55)
        );
        assert_eq!(parse_socket_file_pid("draki-77-2.sock"), Some(77));
        assert_eq!(parse_socket_file_pid("s88-1.sock"), Some(88));
        for bad in [
            "draki-gpui-abc-1.sock",
            "draki-gpui-1-x.sock",
            "draki--1-2.sock",
            "random.sock",
            "s88.sock",
            "draki-gpui-1-2.socket",
        ] {
            assert_eq!(parse_socket_file_pid(bad), None, "{bad}");
        }
    }

    #[test]
    fn instance_lease_publishes_owner_only_descriptor_and_removes_it_on_drop() {
        let dir = TempDirGuard::new("registry-lease");
        let registry = dir.path().join("instances");
        let desc = InstanceDescriptor::for_current_process(
            "iced",
            "Lease App",
            "ipc:///tmp/x.sock",
            "control",
            0xabcd,
        );
        assert_eq!(desc.protocol_version, "1.0.0");
        assert_eq!(desc.build_id_hex, "000000000000abcd");
        assert!(desc.started_at_ms > 0);

        let lease = InstanceLease::acquire(&registry, desc.clone()).expect("acquire lease");
        let path = lease.path().to_path_buf();
        assert!(path.exists());
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .expect("utf8 name");
        assert_eq!(parse_instance_file_pid(name), Some(std::process::id()));
        assert_eq!(lease.descriptor(), &desc);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = std::fs::metadata(&path).expect("stat").permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600);
            let dir_mode = std::fs::metadata(&registry)
                .expect("stat dir")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700);
        }

        let listed = list_live_instances_in(&registry);
        assert_eq!(listed, vec![desc.clone()]);

        drop(lease);
        assert!(!path.exists());
        assert!(list_live_instances_in(&registry).is_empty());

        // Explicit release() unlinks regular lease files, succeeds idempotently on NotFound, and
        // propagates InvalidInput if replaced by a directory or symlink without unlinking victims.
        let explicit_lease =
            InstanceLease::acquire(&registry, desc.clone()).expect("acquire explicit lease");
        let explicit_path = explicit_lease.path().to_path_buf();
        assert!(explicit_path.exists());
        explicit_lease.release().expect("explicit release succeeds");
        assert!(!explicit_path.exists());

        let missing_lease =
            InstanceLease::acquire(&registry, desc.clone()).expect("acquire missing lease");
        std::fs::remove_file(missing_lease.path()).expect("pre-remove lease file");
        missing_lease
            .release()
            .expect("release ignores already-removed lease file");

        let tampered_lease =
            InstanceLease::acquire(&registry, desc.clone()).expect("acquire tampered lease");
        let tampered_path = tampered_lease.path().to_path_buf();
        std::fs::remove_file(&tampered_path).expect("remove lease file before directory swap");
        std::fs::create_dir(&tampered_path).expect("replace lease path with directory");
        let release_err = tampered_lease
            .release()
            .expect_err("release must refuse to unlink a directory");
        assert_eq!(release_err.kind(), io::ErrorKind::InvalidInput);
        assert!(tampered_path.is_dir());
        std::fs::remove_dir(&tampered_path).expect("cleanup tampered directory");

        #[cfg(unix)]
        {
            let victim = dir.path().join("symlink-victim.txt");
            std::fs::write(&victim, b"keep").expect("write victim");
            let symlink_lease =
                InstanceLease::acquire(&registry, desc).expect("acquire symlink-tampered lease");
            let symlink_path = symlink_lease.path().to_path_buf();
            std::fs::remove_file(&symlink_path).expect("remove lease file before symlink swap");
            std::os::unix::fs::symlink(&victim, &symlink_path).expect("replace lease with symlink");
            let sym_err = symlink_lease
                .release()
                .expect_err("release must refuse to unlink a symlink");
            assert_eq!(sym_err.kind(), io::ErrorKind::InvalidInput);
            assert!(std::fs::symlink_metadata(&symlink_path).is_ok());
            assert_eq!(std::fs::read(&victim).expect("victim intact"), b"keep");
            std::fs::remove_file(&symlink_path).expect("cleanup tampered symlink");
        }

        // A registry path that is a regular file fails cleanly instead of panicking.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"x").expect("write blocker");
        assert!(InstanceLease::acquire(&blocker, descriptor(1, 1, "ipc://x")).is_err());
    }

    #[test]
    fn sweep_and_list_remove_only_dead_pid_entries_and_sort_live_descriptors() {
        let dir = TempDirGuard::new("registry-sweep");
        let registry = dir.path();
        let dead = dead_pid();
        let me = std::process::id();

        let write = |name: &str, desc: &InstanceDescriptor| {
            std::fs::write(
                registry.join(name),
                serde_json::to_vec(desc).expect("serialize"),
            )
            .expect("write descriptor");
        };
        write(
            &format!("draki-{dead}-1.instance.json"),
            &descriptor(dead, 5, "ipc://dead"),
        );
        write(
            &format!("draki-{me}-900.instance.json"),
            &descriptor(me, 20, "ipc://late"),
        );
        write(
            &format!("draki-{me}-901.instance.json"),
            &descriptor(me, 10, "ipc://early"),
        );
        // Descriptor whose embedded pid disagrees with its filename is ignored (not removed).
        write(
            &format!("draki-{me}-902.instance.json"),
            &descriptor(dead, 1, "ipc://spoofed"),
        );
        // Corrupt live entry is skipped but kept; unrelated files are never touched.
        std::fs::write(
            registry.join(format!("draki-{me}-903.instance.json")),
            b"{not json",
        )
        .expect("write corrupt");
        std::fs::write(registry.join("notes.txt"), b"keep").expect("write unrelated");
        std::fs::write(
            registry.join(format!("draki-{dead}-2.instance.json.bak")),
            b"keep",
        )
        .expect("write bak");
        #[cfg(unix)]
        {
            // Symlink named like a dead-PID entry is never followed or removed.
            let target = registry.join("symlink-target");
            std::fs::write(&target, b"victim").expect("write target");
            std::os::unix::fs::symlink(
                &target,
                registry.join(format!("draki-{dead}-3.instance.json")),
            )
            .expect("symlink");
        }

        let listed = list_live_instances_in(registry);
        let endpoints: Vec<&str> = listed.iter().map(|d| d.endpoint.as_str()).collect();
        assert_eq!(endpoints, vec!["ipc://early", "ipc://late"]);

        assert!(
            !registry
                .join(format!("draki-{dead}-1.instance.json"))
                .exists()
        );
        assert!(
            registry
                .join(format!("draki-{me}-902.instance.json"))
                .exists()
        );
        assert!(
            registry
                .join(format!("draki-{me}-903.instance.json"))
                .exists()
        );
        assert!(registry.join("notes.txt").exists());
        assert!(
            registry
                .join(format!("draki-{dead}-2.instance.json.bak"))
                .exists()
        );
        #[cfg(unix)]
        {
            let link = registry.join(format!("draki-{dead}-3.instance.json"));
            assert!(std::fs::symlink_metadata(&link).is_ok());
            assert_eq!(
                std::fs::read(registry.join("symlink-target")).expect("read target"),
                b"victim"
            );
        }
        // Idempotent: nothing left to sweep.
        assert_eq!(sweep_stale_instances(registry), 0);
        // Missing directories sweep to zero without error.
        assert_eq!(sweep_stale_instances(&registry.join("missing")), 0);
    }

    #[cfg(unix)]
    #[test]
    fn sweep_stale_unix_sockets_removes_only_dead_pid_sockets() {
        use std::os::unix::net::UnixListener;

        // Short dedicated directory so socket paths stay below SUN_LEN.
        let dir = std::env::temp_dir().join(format!("dks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create sock dir");
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());

        let dead = dead_pid();
        let me = std::process::id();
        let bind = |name: &str| {
            let path = dir.join(name);
            drop(UnixListener::bind(&path).expect("bind socket"));
            path
        };
        let dead_sock = bind(&format!("draki-gpui-{dead}-1.sock"));
        let dead_compact = bind(&format!("s{dead}-2.sock"));
        let live_sock = bind(&format!("draki-gpui-{me}-3.sock"));
        let unrelated_sock = bind("other.sock");
        let dead_regular = dir.join(format!("draki-gpui-{dead}-4.sock"));
        std::fs::write(&dead_regular, b"not a socket").expect("write regular");
        let dead_link = dir.join(format!("draki-gpui-{dead}-5.sock"));
        std::os::unix::fs::symlink(&live_sock, &dead_link).expect("symlink");

        assert_eq!(sweep_stale_unix_sockets(&dir), 2);
        assert!(!dead_sock.exists());
        assert!(!dead_compact.exists());
        assert!(live_sock.exists());
        assert!(unrelated_sock.exists());
        assert!(dead_regular.exists());
        assert!(std::fs::symlink_metadata(&dead_link).is_ok());
        assert_eq!(sweep_stale_unix_sockets(&dir), 0);
    }
}
