//! Single-instance lock and IPC argument forwarding plugin for Draki desktop and web applications.

mod ipc;
mod web;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AppHandle, BootContext, DrakiPlugin, EngineKind, PluginError,
    SystemEvent, TargetPlatform, WindowCommand, validate_app_id as validate_shared_app_id,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use ipc::MAX_UNIX_SOCKET_PATH_BYTES;
pub use web::{
    DEFAULT_WEB_FORWARDED_CAPACITY, DEFAULT_WEB_LEASE_TTL_MS, WEB_CHANNEL_PREFIX, WebInstanceLease,
    WebSingleInstanceCoordinator, WebSingleInstanceGuard, web_lease_renewal_interval_ms,
};

/// Canonical plugin name registered in [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "single-instance";

/// [`draki_runtime::PluginEvent::kind`] emitted when a secondary instance forwards its launch info.
pub const EVENT_SECOND_INSTANCE: &str = "second-instance";

/// Maximum serialized byte size of an IPC second-instance payload frame (64 KiB).
pub const MAX_IPC_PAYLOAD_BYTES: usize = 64 * 1024;

/// Maximum number of `argv` entries permitted in a forwarded [`SecondInstancePayload`].
pub const MAX_PAYLOAD_ARGS: usize = 256;

/// Maximum UTF-8 byte length permitted for a single forwarded `argv` entry.
pub const MAX_PAYLOAD_ARG_BYTES: usize = 16 * 1024;

/// Maximum UTF-8 byte length permitted for a forwarded `cwd` string.
pub const MAX_PAYLOAD_CWD_BYTES: usize = 8 * 1024;

/// Required local Win32 Named Pipe namespace prefix (`\\.\pipe\`).
pub const WINDOWS_NAMED_PIPE_PREFIX: &str = r"\\.\pipe\";

/// Maximum character length allowed by Win32 `CreateNamedPipeW` (`256`).
pub const MAX_WINDOWS_NAMED_PIPE_CHARS: usize = 256;

const SIMULATE_SECOND_INSTANCE_KIND: &str = "simulate_second_instance";

/// Pluggable backend for acquiring and releasing an exclusive single-instance lock.
pub trait SingleInstanceBackend: Send + Sync {
    /// Attempts to acquire the lock for `app_id`.
    /// Returns `true` if this caller became the primary instance, `false` if already held.
    fn acquire(&self, app_id: &str) -> bool;

    /// Releases the lock for `app_id`, returning `true` if it was held and released.
    fn release(&self, app_id: &str) -> bool;
}

/// Deterministic [`SingleInstanceBackend`] delegating lock state to [`MockIoHub`].
#[derive(Debug, Clone)]
pub struct MockIoSingleInstanceBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoSingleInstanceBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl SingleInstanceBackend for MockIoSingleInstanceBackend {
    fn acquire(&self, app_id: &str) -> bool {
        self.hub.single_instance_acquire(app_id)
    }

    fn release(&self, app_id: &str) -> bool {
        self.hub.single_instance_release(app_id)
    }
}

struct MockBackendGuard {
    backend: Arc<dyn SingleInstanceBackend>,
    app_id: String,
}

impl Drop for MockBackendGuard {
    fn drop(&mut self) {
        self.backend.release(&self.app_id);
    }
}

/// Errors produced while validating identifiers, acquiring locks, or forwarding payloads.
#[derive(Debug, Error)]
pub enum SingleInstanceError {
    #[error("invalid application identifier `{app_id}`: {reason}")]
    InvalidAppId { app_id: String, reason: String },

    #[error("another instance is already running (payload forwarded: {forwarded})")]
    AlreadyRunning { forwarded: bool },

    #[error("failed to acquire single-instance lock at {path}: {source}")]
    LockFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("single-instance IPC failed: {message}")]
    IpcFailed { message: String },
}

/// Launch arguments and working directory forwarded from a secondary instance to the primary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondInstancePayload {
    pub args: Vec<String>,
    pub cwd: String,
}

impl SecondInstancePayload {
    pub fn new(args: Vec<String>, cwd: impl Into<String>) -> Self {
        Self {
            args,
            cwd: cwd.into(),
        }
    }

    pub fn from_current_env() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                args: Vec::new(),
                cwd: "/".to_string(),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let args = std::env::args()
                .take(MAX_PAYLOAD_ARGS)
                .map(|arg| truncate_utf8_without_nul(arg, MAX_PAYLOAD_ARG_BYTES))
                .collect();
            let cwd = std::env::current_dir()
                .map(|p| {
                    truncate_utf8_without_nul(
                        p.to_string_lossy().into_owned(),
                        MAX_PAYLOAD_CWD_BYTES,
                    )
                })
                .unwrap_or_default();
            Self { args, cwd }
        }
    }

    /// Validates `argv` count, per-argument byte length, `cwd` byte length, and NUL-byte absence.
    pub fn validate(&self) -> Result<(), SingleInstanceError> {
        if self.args.len() > MAX_PAYLOAD_ARGS {
            return Err(SingleInstanceError::IpcFailed {
                message: format!(
                    "second-instance argv count ({}) exceeds maximum size of {MAX_PAYLOAD_ARGS}",
                    self.args.len()
                ),
            });
        }
        for arg in &self.args {
            if arg.len() > MAX_PAYLOAD_ARG_BYTES {
                return Err(SingleInstanceError::IpcFailed {
                    message: format!(
                        "second-instance argument exceeds maximum size of {MAX_PAYLOAD_ARG_BYTES} bytes"
                    ),
                });
            }
            if arg.contains('\0') {
                return Err(SingleInstanceError::IpcFailed {
                    message: "second-instance argument must not contain NUL bytes".to_string(),
                });
            }
        }
        if self.cwd.len() > MAX_PAYLOAD_CWD_BYTES {
            return Err(SingleInstanceError::IpcFailed {
                message: format!(
                    "second-instance cwd exceeds maximum size of {MAX_PAYLOAD_CWD_BYTES} bytes"
                ),
            });
        }
        if self.cwd.contains('\0') {
            return Err(SingleInstanceError::IpcFailed {
                message: "second-instance cwd must not contain NUL bytes".to_string(),
            });
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn truncate_utf8_without_nul(raw: String, max_bytes: usize) -> String {
    let cleaned = if raw.contains('\0') {
        raw.replace('\0', "")
    } else {
        raw
    };
    if cleaned.len() <= max_bytes {
        return cleaned;
    }
    let mut end = max_bytes;
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_string()
}

/// Outcome status of a single-instance acquisition attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SingleInstanceStatus {
    Primary,
    SecondaryForwarded,
}

/// Result of [`SingleInstanceGuard::acquire_or_forward`], either holding the primary lock or
/// confirming that the launch payload was forwarded to the existing primary instance.
pub enum SingleInstanceOutcome {
    Primary(SingleInstanceGuard),
    SecondaryForwarded,
}

impl SingleInstanceOutcome {
    pub const fn status(&self) -> SingleInstanceStatus {
        match self {
            Self::Primary(_) => SingleInstanceStatus::Primary,
            Self::SecondaryForwarded => SingleInstanceStatus::SecondaryForwarded,
        }
    }
}

/// Observer notified on the listener thread whenever a secondary instance forwards its payload.
pub trait SecondInstanceListener: Send + Sync {
    fn on_second_instance(&self, payload: &SecondInstancePayload);
}

/// Null Object implementation of [`SecondInstanceListener`] that ignores all notifications.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummySecondInstanceListener;

impl SecondInstanceListener for DummySecondInstanceListener {
    fn on_second_instance(&self, _payload: &SecondInstancePayload) {}
}

/// Configuration for acquiring a single-instance lock.
#[derive(Debug, Clone)]
pub struct SingleInstanceConfig {
    app_id: String,
    socket_dir: Option<PathBuf>,
    payload: SecondInstancePayload,
    focus_on_second_instance: bool,
}

impl SingleInstanceConfig {
    pub fn new(app_id: impl Into<String>) -> Result<Self, SingleInstanceError> {
        let app_id = app_id.into();
        validate_app_id(&app_id)?;
        let _ = windows_named_pipe_path(&app_id)?;
        Ok(Self {
            app_id,
            socket_dir: None,
            payload: SecondInstancePayload::from_current_env(),
            focus_on_second_instance: true,
        })
    }

    pub fn with_socket_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.socket_dir = Some(dir.into());
        self
    }

    pub fn with_payload(mut self, payload: SecondInstancePayload) -> Self {
        self.payload = payload;
        self
    }

    pub fn with_focus_on_second_instance(mut self, focus: bool) -> Self {
        self.focus_on_second_instance = focus;
        self
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    pub fn socket_dir(&self) -> Option<&Path> {
        self.socket_dir.as_deref()
    }

    pub fn payload(&self) -> &SecondInstancePayload {
        &self.payload
    }

    pub fn focus_on_second_instance(&self) -> bool {
        self.focus_on_second_instance
    }

    /// Computes the deterministic IPC endpoint path for this configuration.
    pub fn endpoint_path(&self) -> PathBuf {
        ipc::resolve_endpoint_path(&self.app_id, self.socket_dir.as_deref())
    }
}

/// Validates that `app_id` is a safe, non-empty identifier without path traversal characters.
pub fn validate_app_id(app_id: &str) -> Result<(), SingleInstanceError> {
    validate_shared_app_id(app_id).map_err(|reason| SingleInstanceError::InvalidAppId {
        app_id: app_id.to_string(),
        reason,
    })
}

/// Computes and validates the canonical Windows Named Pipe path (`\\.\pipe\draki-<hash>-<app_id>`)
/// for `app_id`.
pub fn windows_named_pipe_path(app_id: &str) -> Result<String, SingleInstanceError> {
    ipc::windows_named_pipe_for_app_id(app_id)
}

/// Validates an explicit Windows Named Pipe path (`\\.\pipe\<name>`) against Win32 kernel
/// naming rules, length bounds (`<= 256` chars), separator restrictions, and reserved DOS names.
pub fn validate_windows_named_pipe(pipe_path: &str) -> Result<(), SingleInstanceError> {
    ipc::validate_windows_named_pipe_path(pipe_path)
}

/// RAII owner of the single-instance IPC socket/lock and background listener thread.
///
/// Dropping this guard immediately signals the non-blocking listener thread via a bounded stop
/// channel, joins it, and removes the IPC socket/lock files from disk.
pub struct SingleInstanceGuard {
    transport: ipc::ActiveTransport,
}

impl SingleInstanceGuard {
    /// Attempts to become the primary instance for `config`.
    ///
    /// If another instance is already listening, forwards `config.payload()` over IPC and
    /// returns [`SingleInstanceError::AlreadyRunning`].
    pub fn acquire(
        config: &SingleInstanceConfig,
        handle: AppHandle,
        listener: Arc<dyn SecondInstanceListener>,
    ) -> Result<Self, SingleInstanceError> {
        validate_app_id(&config.app_id)?;
        let endpoint_path = config.endpoint_path();
        let transport = ipc::acquire_transport(
            &config.app_id,
            endpoint_path,
            &config.payload,
            ipc::ListenerContext {
                handle,
                listener,
                focus_on_second_instance: config.focus_on_second_instance,
            },
        )?;
        Ok(Self { transport })
    }

    /// Attempts to become the primary instance, returning [`SingleInstanceOutcome::SecondaryForwarded`]
    /// instead of an error when an active primary successfully accepted the forwarded payload.
    pub fn acquire_or_forward(
        config: &SingleInstanceConfig,
        handle: AppHandle,
        listener: Arc<dyn SecondInstanceListener>,
    ) -> Result<SingleInstanceOutcome, SingleInstanceError> {
        match Self::acquire(config, handle, listener) {
            Ok(guard) => Ok(SingleInstanceOutcome::Primary(guard)),
            Err(SingleInstanceError::AlreadyRunning { forwarded: true }) => {
                Ok(SingleInstanceOutcome::SecondaryForwarded)
            }
            Err(err) => Err(err),
        }
    }

    /// Returns the filesystem path of the bound socket or lock file.
    pub fn endpoint_path(&self) -> &Path {
        self.transport.endpoint_path()
    }
}

/// Cross-platform plugin enforcing a single running instance per application identifier.
///
/// Uses OS IPC sockets/locks on desktop targets and [`WebSingleInstanceCoordinator`]
/// (`localStorage` tab leases + `BroadcastChannel`) on `TargetPlatform::Wasm`.
pub struct SingleInstancePlugin {
    app_id_override: Option<String>,
    socket_dir: Option<PathBuf>,
    payload: Option<SecondInstancePayload>,
    focus_on_second_instance: bool,
    listener: Arc<dyn SecondInstanceListener>,
    web_coordinator: Option<WebSingleInstanceCoordinator>,
    backend: Option<Arc<dyn SingleInstanceBackend>>,
    mock_guard: Option<MockBackendGuard>,
    guard: Option<SingleInstanceGuard>,
    web_guard: Option<WebSingleInstanceGuard>,
}

impl Default for SingleInstancePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl SingleInstancePlugin {
    pub fn new() -> Self {
        Self {
            app_id_override: None,
            socket_dir: None,
            payload: None,
            focus_on_second_instance: true,
            listener: Arc::new(DummySecondInstanceListener),
            web_coordinator: None,
            backend: None,
            mock_guard: None,
            guard: None,
            web_guard: None,
        }
    }

    pub fn with_backend(mut self, backend: Arc<dyn SingleInstanceBackend>) -> Self {
        self.backend = Some(backend);
        self
    }

    pub fn with_app_id(mut self, app_id: impl Into<String>) -> Self {
        self.app_id_override = Some(app_id.into());
        self
    }

    pub fn with_socket_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.socket_dir = Some(dir.into());
        self
    }

    pub fn with_payload(mut self, payload: SecondInstancePayload) -> Self {
        self.payload = Some(payload);
        self
    }

    pub fn with_focus_on_second_instance(mut self, focus: bool) -> Self {
        self.focus_on_second_instance = focus;
        self
    }

    pub fn with_listener(mut self, listener: Arc<dyn SecondInstanceListener>) -> Self {
        self.listener = listener;
        self
    }

    /// Attaches a custom [`WebSingleInstanceCoordinator`] used when running on `TargetPlatform::Wasm`.
    pub fn with_web_coordinator(mut self, coordinator: WebSingleInstanceCoordinator) -> Self {
        self.web_coordinator = Some(coordinator);
        self
    }
}

impl DrakiPlugin for SingleInstancePlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        if self.mock_guard.is_some() || self.guard.is_some() || self.web_guard.is_some() {
            return Ok(());
        }
        let app_id = self
            .app_id_override
            .as_deref()
            .unwrap_or_else(|| ctx.app_id());
        let mut config =
            SingleInstanceConfig::new(app_id).map_err(|err| PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            })?;
        if let Some(dir) = &self.socket_dir {
            config = config.with_socket_dir(dir);
        }
        if let Some(payload) = &self.payload {
            config = config.with_payload(payload.clone());
        }
        config = config.with_focus_on_second_instance(self.focus_on_second_instance);

        let backend = self.backend.clone().or_else(|| {
            draki_runtime::mock_io::global_hub().map(|hub| {
                Arc::new(MockIoSingleInstanceBackend::new(hub)) as Arc<dyn SingleInstanceBackend>
            })
        });
        if let Some(backend) = backend {
            config
                .payload()
                .validate()
                .map_err(|err| PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                })?;
            let acquired = backend.acquire(config.app_id());
            if acquired {
                self.mock_guard = Some(MockBackendGuard {
                    backend,
                    app_id: config.app_id().to_string(),
                });
                return Ok(());
            }
            return Err(PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: SingleInstanceError::AlreadyRunning { forwarded: false }.to_string(),
            });
        }

        let use_web = cfg!(target_arch = "wasm32") || !ctx.target().is_desktop();
        if use_web {
            let coordinator = match &self.web_coordinator {
                Some(existing) => existing.clone(),
                None => WebSingleInstanceCoordinator::new(config.app_id()).map_err(|err| {
                    PluginError::InitFailed {
                        plugin: PLUGIN_NAME,
                        message: err.to_string(),
                    }
                })?,
            };
            match coordinator.acquire(
                config.payload(),
                ctx.handle().clone(),
                Arc::clone(&self.listener),
                config.focus_on_second_instance(),
            ) {
                Ok(web_guard) => {
                    self.web_guard = Some(web_guard);
                    return Ok(());
                }
                Err(err) => {
                    return Err(PluginError::InitFailed {
                        plugin: PLUGIN_NAME,
                        message: err.to_string(),
                    });
                }
            }
        }

        match SingleInstanceGuard::acquire(
            &config,
            ctx.handle().clone(),
            Arc::clone(&self.listener),
        ) {
            Ok(guard) => {
                self.guard = Some(guard);
                Ok(())
            }
            Err(err) => Err(PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            }),
        }
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME || plugin_event.kind != SIMULATE_SECOND_INSTANCE_KIND
        {
            return;
        }
        let Some(hub) = draki_runtime::mock_io::global_hub() else {
            return;
        };
        if plugin_event.payload.len() > MAX_IPC_PAYLOAD_BYTES {
            return;
        }
        let payload = parse_simulated_second_instance(&plugin_event.payload);
        if payload.validate().is_err() {
            return;
        }
        let Ok(canonical_json) = serde_json::to_string(&payload) else {
            return;
        };
        hub.record_journal(
            "single_instance",
            SIMULATE_SECOND_INSTANCE_KIND,
            serde_json::json!({ "args": payload.args, "cwd": payload.cwd }),
            serde_json::json!({ "ok": true, "focus": self.focus_on_second_instance }),
        );
        let _ = ctx
            .handle()
            .emit_plugin_event(PLUGIN_NAME, EVENT_SECOND_INSTANCE, canonical_json);
        if self.focus_on_second_instance {
            let _ = ctx.handle().window(WindowCommand::Focus);
        }
        self.listener.on_second_instance(&payload);
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.mock_guard = None;
        self.guard = None;
        self.web_guard = None;
    }
}

fn parse_simulated_second_instance(raw: &str) -> SecondInstancePayload {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return SecondInstancePayload::new(Vec::new(), "/mock");
    }
    if let Ok(payload) = serde_json::from_str::<SecondInstancePayload>(trimmed) {
        return payload;
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(arr) = value.as_array() {
            let args = arr
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(ToString::to_string)
                .collect();
            return SecondInstancePayload::new(args, "/mock");
        }
        if let Some(obj) = value.as_object() {
            let args = obj
                .get("args")
                .and_then(serde_json::Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let cwd = obj
                .get("cwd")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("/mock");
            return SecondInstancePayload::new(args, cwd);
        }
    }
    let args = trimmed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToString::to_string)
        .collect();
    SecondInstancePayload::new(args, "/mock")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use draki_runtime::{AppCommand, AppLifecycle, EngineKind, PluginEvent, WindowCommand};

    use super::*;

    struct ChannelListener {
        tx: flume::Sender<SecondInstancePayload>,
    }

    impl SecondInstanceListener for ChannelListener {
        fn on_second_instance(&self, payload: &SecondInstancePayload) {
            let _ = self.tx.send(payload.clone());
        }
    }

    fn test_lifecycle(app_id: &str) -> AppLifecycle {
        AppLifecycle::with_target_and_capacity(
            "TestApp",
            app_id,
            EngineKind::Iced,
            TargetPlatform::current(),
            16,
        )
    }

    #[test]
    fn rejects_invalid_app_ids() {
        for (bad, expected_reason) in [
            ("", "must not be empty"),
            ("   ", "must not be empty"),
            (" dev.draki.app", "leading or trailing whitespace"),
            ("dev.draki.app ", "leading or trailing whitespace"),
            (".", "relative path segment"),
            ("..", "relative path segment"),
            ("dev/draki", "ASCII alphanumerics"),
            ("dev\\draki", "ASCII alphanumerics"),
            ("dev draki", "ASCII alphanumerics"),
            ("dev:draki", "ASCII alphanumerics"),
        ] {
            let err = SingleInstanceConfig::new(bad).expect_err("invalid app_id must fail");
            assert!(
                matches!(
                    err,
                    SingleInstanceError::InvalidAppId { ref app_id, ref reason }
                        if app_id == bad && reason.contains(expected_reason)
                ),
                "unexpected error for `{bad}`: {err:?}"
            );
        }

        let valid =
            SingleInstanceConfig::new("dev.draki.mark-1_test").expect("valid app_id must succeed");
        assert_eq!(valid.app_id(), "dev.draki.mark-1_test");
    }

    #[test]
    fn payload_validation_enforces_argv_count_arg_bytes_cwd_bytes_and_nul_rejection() {
        let too_many_args = SecondInstancePayload::new(
            (0..=MAX_PAYLOAD_ARGS).map(|i| format!("arg-{i}")).collect(),
            "/tmp",
        );
        assert!(matches!(
            too_many_args.validate(),
            Err(SingleInstanceError::IpcFailed { ref message }) if message.contains("argv count")
        ));

        let arg_too_big =
            SecondInstancePayload::new(vec!["a".repeat(MAX_PAYLOAD_ARG_BYTES + 1)], "/tmp");
        assert!(matches!(
            arg_too_big.validate(),
            Err(SingleInstanceError::IpcFailed { ref message }) if message.contains("exceeds maximum size")
        ));

        let cwd_too_big = SecondInstancePayload::new(
            vec!["draki".to_string()],
            "c".repeat(MAX_PAYLOAD_CWD_BYTES + 1),
        );
        assert!(matches!(
            cwd_too_big.validate(),
            Err(SingleInstanceError::IpcFailed { ref message }) if message.contains("cwd exceeds maximum size")
        ));

        let nul_arg = SecondInstancePayload::new(vec!["bad\0arg".to_string()], "/tmp");
        assert!(matches!(
            nul_arg.validate(),
            Err(SingleInstanceError::IpcFailed { ref message }) if message.contains("NUL")
        ));

        let nul_cwd = SecondInstancePayload::new(vec!["ok".to_string()], "/tmp\0evil");
        assert!(matches!(
            nul_cwd.validate(),
            Err(SingleInstanceError::IpcFailed { ref message }) if message.contains("NUL")
        ));
    }

    #[test]
    fn primary_receives_forwarded_payload_and_cleans_up_on_drop() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let primary_host = test_lifecycle("dev.draki.e2e");
        let cmd_rx = primary_host.command_receiver();
        let (tx, rx) = flume::bounded(4);

        let primary_cfg = SingleInstanceConfig::new("dev.draki.e2e")
            .expect("valid config")
            .with_socket_dir(dir.path());
        let primary_guard = SingleInstanceGuard::acquire(
            &primary_cfg,
            primary_host.handle(),
            Arc::new(ChannelListener { tx }),
        )
        .expect("primary must acquire lock");
        let endpoint = primary_guard.endpoint_path().to_path_buf();
        assert!(
            endpoint.exists(),
            "IPC endpoint file must exist while primary is active"
        );

        let forwarded_payload = SecondInstancePayload::new(
            vec![
                "/usr/bin/draki".to_string(),
                "draki://notes/42?tab=edit".to_string(),
            ],
            "/workspace/project",
        );
        let secondary_host = test_lifecycle("dev.draki.e2e");
        let secondary_cfg = SingleInstanceConfig::new("dev.draki.e2e")
            .expect("valid config")
            .with_socket_dir(dir.path())
            .with_payload(forwarded_payload.clone());

        let err = SingleInstanceGuard::acquire(
            &secondary_cfg,
            secondary_host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .err()
        .expect("secondary must observe primary");
        assert!(matches!(
            err,
            SingleInstanceError::AlreadyRunning { forwarded: true }
        ));

        let received = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("primary listener must receive forwarded payload");
        assert_eq!(received, forwarded_payload);

        let first_cmd = cmd_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("AppHandle must receive PluginEvent");
        match first_cmd {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_SECOND_INSTANCE);
                let decoded: SecondInstancePayload =
                    serde_json::from_str(&payload).expect("payload must be valid JSON");
                assert_eq!(decoded, forwarded_payload);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }

        let second_cmd = cmd_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("AppHandle must receive WindowCommand::Focus");
        assert_eq!(second_cmd, AppCommand::Window(WindowCommand::Focus));

        // Second consecutive secondary also succeeds through acquire_or_forward.
        let second_payload =
            SecondInstancePayload::new(vec!["draki".to_string(), "--open".to_string()], "/tmp");
        let outcome = SingleInstanceGuard::acquire_or_forward(
            &SingleInstanceConfig::new("dev.draki.e2e")
                .expect("valid config")
                .with_socket_dir(dir.path())
                .with_payload(second_payload.clone()),
            secondary_host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .expect("acquire_or_forward must report SecondaryForwarded");
        assert_eq!(outcome.status(), SingleInstanceStatus::SecondaryForwarded);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("primary must receive second payload"),
            second_payload
        );

        drop(primary_guard);
        assert!(
            !endpoint.exists(),
            "endpoint file must be removed immediately when guard drops"
        );

        // A new primary can now acquire cleanly on the same app_id and directory.
        let replacement = SingleInstanceGuard::acquire(
            &primary_cfg,
            primary_host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .expect("new primary must acquire after previous primary dropped");
        assert!(replacement.endpoint_path().exists());
        drop(replacement);
        assert!(!endpoint.exists());
    }

    #[cfg(unix)]
    #[test]
    fn recovers_from_stale_unix_socket_and_ignores_corrupt_or_flooding_peer_messages() {
        use std::io::{Read, Write};
        use std::net::Shutdown;
        use std::os::unix::net::{UnixListener, UnixStream};

        let dir = tempfile::tempdir().expect("create temp dir");
        let cfg = SingleInstanceConfig::new("dev.draki.stale-test")
            .expect("valid config")
            .with_socket_dir(dir.path());
        let endpoint = cfg.endpoint_path();

        // Create a real stale Unix socket (bound then dropped without unlinking).
        {
            let _stale = UnixListener::bind(&endpoint).expect("bind stale socket");
        }
        assert!(
            endpoint.exists(),
            "stale socket file must exist before recovery"
        );

        let host = test_lifecycle("dev.draki.stale-test");
        let cmd_rx = host.command_receiver();
        let (tx, rx) = flume::bounded(2);
        let guard =
            SingleInstanceGuard::acquire(&cfg, host.handle(), Arc::new(ChannelListener { tx }))
                .expect("primary must remove stale socket and bind cleanly");

        // Send corrupt JSON from a rogue peer; listener must reject it without ACK or events.
        {
            let mut rogue = UnixStream::connect(guard.endpoint_path()).expect("connect rogue");
            rogue
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("set read timeout");
            rogue
                .write_all(b"{not-valid-json\n")
                .expect("write corrupt payload");
            rogue.shutdown(Shutdown::Write).expect("shutdown write");
            let mut ack = String::new();
            let bytes = rogue.read_to_string(&mut ack).expect("read rogue response");
            assert_eq!(
                bytes, 0,
                "corrupt peer must not receive an ACK, got `{ack}`"
            );
        }

        // Send an oversized > 64 KiB JSON payload from a malicious local peer; listener must drop it cleanly.
        {
            let mut flooder = UnixStream::connect(guard.endpoint_path()).expect("connect flooder");
            flooder
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("set read timeout");
            let flood_json = format!(
                "{{\"args\":[\"{}\"],\"cwd\":\"/\"}}\n",
                "x".repeat(MAX_IPC_PAYLOAD_BYTES + 1024)
            );
            let _ = flooder.write_all(flood_json.as_bytes());
            let _ = flooder.shutdown(Shutdown::Write);
            let mut ack = String::new();
            let bytes = flooder.read_to_string(&mut ack).unwrap_or(0);
            assert_eq!(bytes, 0, "oversized peer frame must never receive ACK");
        }

        let valid_payload = SecondInstancePayload::new(
            vec!["draki".to_string(), "draki://ok".to_string()],
            "/valid",
        );
        let outcome = SingleInstanceGuard::acquire_or_forward(
            &SingleInstanceConfig::new("dev.draki.stale-test")
                .expect("valid config")
                .with_socket_dir(dir.path())
                .with_payload(valid_payload.clone()),
            host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .expect("valid secondary must still forward after corrupt/flooding messages");
        assert_eq!(outcome.status(), SingleInstanceStatus::SecondaryForwarded);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("listener must receive valid payload"),
            valid_payload
        );
        assert_eq!(
            rx.try_recv(),
            Err(flume::TryRecvError::Empty),
            "corrupt message must not notify listener"
        );

        match cmd_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("valid secondary plugin event")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_SECOND_INSTANCE);
                let decoded: SecondInstancePayload = serde_json::from_str(&payload).unwrap();
                assert_eq!(decoded, valid_payload);
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("valid secondary focus command"),
            AppCommand::Window(WindowCommand::Focus)
        );
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "corrupt message must not emit any commands"
        );
    }

    #[test]
    fn plugin_integrates_with_app_lifecycle_on_desktop_and_web_wasm() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let (tx, rx) = flume::bounded(2);

        let web_plugin = SingleInstancePlugin::new();
        assert_eq!(web_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(web_plugin.supported_engines(), ALL_ENGINES);
        let meta = web_plugin.metadata();
        assert!(meta.supports_target(TargetPlatform::Wasm));
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));

        // Web + Wasm single-instance coordination works cleanly without OS threads or sockets.
        let shared_web_coord = WebSingleInstanceCoordinator::new("dev.draki.web")
            .expect("valid web app_id")
            .with_lease_ttl_ms(5_000);
        assert_eq!(
            shared_web_coord.channel_name(),
            "draki:single-instance:dev.draki.web"
        );
        assert_eq!(
            shared_web_coord.storage_key(),
            "draki:single-instance:dev.draki.web:lease"
        );

        let (web_tx, web_rx) = flume::bounded(4);
        let mut wasm_primary = AppLifecycle::with_target_and_capacity(
            "WebApp",
            "dev.draki.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let web_cmd_rx = wasm_primary.command_receiver();
        wasm_primary
            .register_plugin(
                SingleInstancePlugin::new()
                    .with_web_coordinator(shared_web_coord.clone())
                    .with_listener(Arc::new(ChannelListener { tx: web_tx })),
            )
            .expect("single-instance supports web engine on wasm");
        wasm_primary.boot().expect("primary web tab acquires lease");
        assert!(shared_web_coord.current_lease().unwrap().is_some());

        let web_second_payload = SecondInstancePayload::new(vec!["/open?doc=1".to_string()], "/");
        let mut wasm_secondary = AppLifecycle::with_target_and_capacity(
            "WebApp",
            "dev.draki.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        wasm_secondary
            .register_plugin(
                SingleInstancePlugin::new()
                    .with_web_coordinator(shared_web_coord.clone())
                    .with_payload(web_second_payload.clone()),
            )
            .expect("register secondary web plugin");
        let web_boot_err = wasm_secondary
            .boot()
            .expect_err("secondary web tab must detect active lease and forward payload");
        assert!(matches!(
            web_boot_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("forwarded: true")
        ));
        assert_eq!(web_rx.try_recv().unwrap(), web_second_payload);
        assert_eq!(
            shared_web_coord.forwarded_payloads(),
            vec![web_second_payload.clone()]
        );

        match web_cmd_rx.try_recv().unwrap() {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_SECOND_INSTANCE);
                let decoded: SecondInstancePayload = serde_json::from_str(&payload).unwrap();
                assert_eq!(decoded, web_second_payload);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
        assert_eq!(
            web_cmd_rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Focus)
        );

        wasm_primary.shutdown();
        assert_eq!(shared_web_coord.current_lease().unwrap(), None);

        // Lease expiration & takeover determinism via WebSingleInstanceCoordinator::acquire_at.
        let lease_host_a = AppLifecycle::with_target_and_capacity(
            "TabA",
            "dev.draki.lease",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let lease_host_b = AppLifecycle::with_target_and_capacity(
            "TabB",
            "dev.draki.lease",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let lease_coord = WebSingleInstanceCoordinator::new("dev.draki.lease")
            .unwrap()
            .with_lease_ttl_ms(1_000);
        let guard_a = lease_coord
            .acquire_at(
                "tab-a",
                10_000,
                &SecondInstancePayload::new(vec![], "/"),
                lease_host_a.handle(),
                Arc::new(DummySecondInstanceListener),
                true,
            )
            .expect("tab-a acquires initial lease");
        assert!(guard_a.renew(10_500).unwrap());
        assert_eq!(
            lease_coord.current_lease().unwrap(),
            Some(WebInstanceLease {
                instance_id: "tab-a".to_string(),
                expires_at_ms: 11_500,
            })
        );
        // After expiration (t = 12_000 > 11_500), tab-b cleanly takes over.
        let guard_b = lease_coord
            .acquire_at(
                "tab-b",
                12_000,
                &SecondInstancePayload::new(vec![], "/"),
                lease_host_b.handle(),
                Arc::new(DummySecondInstanceListener),
                true,
            )
            .expect("tab-b takes over expired lease");
        // Dropping stale guard_a must NOT release tab-b's active lease.
        drop(guard_a);
        assert_eq!(
            lease_coord.current_lease().unwrap().map(|l| l.instance_id),
            Some("tab-b".to_string())
        );
        drop(guard_b);
        assert_eq!(lease_coord.current_lease().unwrap(), None);

        let mut primary = test_lifecycle("dev.draki.lifecycle");
        primary
            .register_plugin(
                SingleInstancePlugin::new()
                    .with_app_id("dev.draki.custom-override")
                    .with_socket_dir(dir.path())
                    .with_focus_on_second_instance(false)
                    .with_listener(Arc::new(ChannelListener { tx })),
            )
            .expect("register primary plugin");
        primary.boot().expect("primary boot must succeed");

        let expected_payload =
            SecondInstancePayload::new(vec!["draki".to_string(), "file.md".to_string()], "/docs");
        let mut secondary = test_lifecycle("dev.draki.other-host-id");
        secondary
            .register_plugin(
                SingleInstancePlugin::new()
                    .with_app_id("dev.draki.custom-override")
                    .with_socket_dir(dir.path())
                    .with_payload(expected_payload.clone()),
            )
            .expect("register secondary plugin");
        let boot_err = secondary
            .boot()
            .expect_err("secondary boot must fail after forwarding");
        assert!(matches!(
            boot_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("forwarded: true")
        ));

        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("primary must receive payload"),
            expected_payload
        );
        // Focus command was disabled on primary plugin config.
        let cmd_rx = primary.command_receiver();
        match cmd_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("primary must receive plugin event")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_SECOND_INSTANCE);
                let decoded: SecondInstancePayload =
                    serde_json::from_str(&payload).expect("payload must be valid JSON");
                assert_eq!(decoded, expected_payload);
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "WindowCommand::Focus must not be emitted when disabled"
        );

        primary.shutdown();

        // After shutdown, a fresh lifecycle boots as primary cleanly.
        let mut third = test_lifecycle("dev.draki.other-host-id");
        third
            .register_plugin(
                SingleInstancePlugin::new()
                    .with_app_id("dev.draki.custom-override")
                    .with_socket_dir(dir.path()),
            )
            .expect("register third plugin");
        third
            .boot()
            .expect("third instance must acquire lock after primary shutdown");
    }

    #[test]
    fn rejects_oversized_payload_lock_failure_and_invalid_plugin_app_id_override() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let host = test_lifecycle("dev.draki.limits");

        // Oversized payload (> 64 KiB across args) fails before binding or connecting.
        let huge_payload =
            SecondInstancePayload::new((0..6).map(|_| "a".repeat(12 * 1024)).collect(), "/tmp");
        let huge_cfg = SingleInstanceConfig::new("dev.draki.limits")
            .unwrap()
            .with_socket_dir(dir.path())
            .with_payload(huge_payload);
        let ipc_err = SingleInstanceGuard::acquire(
            &huge_cfg,
            host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .err()
        .expect("oversized payload must fail");
        assert!(matches!(
            ipc_err,
            SingleInstanceError::IpcFailed { ref message }
                if message.contains("exceeds maximum size")
        ));

        // LockFailed when socket_dir is an existing regular file.
        let blocker = dir.path().join("not-a-directory");
        std::fs::write(&blocker, b"file").expect("create blocker file");
        let lock_cfg = SingleInstanceConfig::new("dev.draki.limits")
            .unwrap()
            .with_socket_dir(&blocker);
        let lock_err = SingleInstanceGuard::acquire(
            &lock_cfg,
            host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .err()
        .expect("file-as-socket-dir must fail with LockFailed");
        assert!(matches!(lock_err, SingleInstanceError::LockFailed { .. }));

        // Invalid app_id override fails plugin boot with PluginError::InitFailed.
        let mut bad_host = test_lifecycle("dev.draki.valid");
        bad_host
            .register_plugin(
                SingleInstancePlugin::new()
                    .with_app_id("bad/override")
                    .with_socket_dir(dir.path()),
            )
            .unwrap();
        let boot_err = bad_host
            .boot()
            .expect_err("invalid override must fail boot");
        assert!(matches!(
            boot_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("bad/override")
        ));
    }

    #[cfg(unix)]
    #[test]
    fn reports_unforwarded_when_existing_listener_closes_without_ack() {
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("create temp dir");
        let cfg = SingleInstanceConfig::new("dev.draki.no-ack")
            .unwrap()
            .with_socket_dir(dir.path())
            .with_payload(SecondInstancePayload::new(
                vec!["draki".to_string()],
                "/tmp",
            ));
        let endpoint = cfg.endpoint_path();
        let listener = UnixListener::bind(&endpoint).expect("bind silent listener");
        let (ready_tx, ready_rx) = flume::bounded::<()>(1);
        let server = std::thread::spawn(move || {
            let _ = ready_tx.send(());
            let _ = listener.accept();
        });
        ready_rx.recv().expect("server thread started");

        let host = test_lifecycle("dev.draki.no-ack");
        let err = SingleInstanceGuard::acquire_or_forward(
            &cfg,
            host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .err()
        .expect("missing ACK must surface AlreadyRunning { forwarded: false }");
        assert!(matches!(
            err,
            SingleInstanceError::AlreadyRunning { forwarded: false }
        ));
        server.join().expect("join server thread");
    }

    #[test]
    fn concurrent_acquire_or_forward_elects_exactly_one_primary_and_forwards_all_others() {
        use std::sync::Barrier;

        let dir = tempfile::tempdir().expect("create temp dir");
        let workers = 4usize;
        let barrier = Arc::new(Barrier::new(workers));
        let (tx, rx) = flume::bounded(workers);
        let (done_tx, done_rx) = flume::bounded::<()>(1);
        let (primary_ready_tx, primary_ready_rx) = flume::bounded::<()>(1);

        let mut handles = Vec::with_capacity(workers);
        for idx in 0..workers {
            let socket_dir = dir.path().to_path_buf();
            let barrier = Arc::clone(&barrier);
            let tx = tx.clone();
            let done_rx = done_rx.clone();
            let primary_ready_tx = primary_ready_tx.clone();
            handles.push(std::thread::spawn(move || {
                let host = test_lifecycle("dev.draki.race");
                let cfg = SingleInstanceConfig::new("dev.draki.race")
                    .unwrap()
                    .with_socket_dir(socket_dir)
                    .with_payload(SecondInstancePayload::new(
                        vec![format!("worker-{idx}")],
                        "/race",
                    ));
                barrier.wait();
                let outcome = SingleInstanceGuard::acquire_or_forward(
                    &cfg,
                    host.handle(),
                    Arc::new(ChannelListener { tx }),
                )
                .expect("acquire_or_forward must elect Primary or SecondaryForwarded");
                let status = outcome.status();
                if let SingleInstanceOutcome::Primary(_guard) = outcome {
                    let _ = primary_ready_tx.send(());
                    let _ = done_rx.recv();
                }
                (idx, status)
            }));
        }

        primary_ready_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("one worker must become primary");

        let mut received = Vec::with_capacity(workers - 1);
        for _ in 0..(workers - 1) {
            received.push(
                rx.recv_timeout(Duration::from_secs(2))
                    .expect("primary must receive every secondary payload"),
            );
        }
        let _ = done_tx.send(());

        let results: Vec<(usize, SingleInstanceStatus)> = handles
            .into_iter()
            .map(|h| h.join().expect("worker panicked"))
            .collect();
        let primary_indices: Vec<usize> = results
            .iter()
            .filter_map(|&(idx, status)| (status == SingleInstanceStatus::Primary).then_some(idx))
            .collect();
        let secondary_indices: std::collections::BTreeSet<usize> = results
            .iter()
            .filter_map(|&(idx, status)| {
                (status == SingleInstanceStatus::SecondaryForwarded).then_some(idx)
            })
            .collect();
        assert_eq!(primary_indices.len(), 1);
        assert_eq!(secondary_indices.len(), workers - 1);
        assert_eq!(received.len(), workers - 1);

        let expected_payloads: std::collections::BTreeSet<(Vec<String>, String)> =
            secondary_indices
                .into_iter()
                .map(|idx| (vec![format!("worker-{idx}")], "/race".to_string()))
                .collect();
        let actual_payloads: std::collections::BTreeSet<(Vec<String>, String)> = received
            .into_iter()
            .map(|payload| (payload.args, payload.cwd))
            .collect();
        assert_eq!(actual_payloads, expected_payloads);
        assert_eq!(rx.try_recv(), Err(flume::TryRecvError::Empty));

        // No leftover socket or lock files remain after primary exits.
        let leftover: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read temp dir")
            .collect();
        assert!(
            leftover.is_empty(),
            "expected clean socket_dir, found {leftover:?}"
        );
    }

    #[test]
    fn plugin_on_boot_is_idempotent_without_failing_or_self_forwarding() {
        struct DoubleBootPlugin {
            inner: SingleInstancePlugin,
        }

        impl DrakiPlugin for DoubleBootPlugin {
            fn name(&self) -> &'static str {
                self.inner.name()
            }

            fn supported_targets(&self) -> &'static [TargetPlatform] {
                self.inner.supported_targets()
            }

            fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
                self.inner.on_boot(ctx)?;
                // Second boot call must be a no-op and must not self-forward or fail.
                self.inner.on_boot(ctx)
            }

            fn on_shutdown(&mut self, ctx: &BootContext) {
                self.inner.on_shutdown(ctx);
            }
        }

        let dir = tempfile::tempdir().expect("create temp dir");
        let (tx, rx) = flume::bounded(4);
        let mut host = test_lifecycle("dev.draki.idempotent");
        let cmd_rx = host.command_receiver();

        host.register_plugin(DoubleBootPlugin {
            inner: SingleInstancePlugin::new()
                .with_socket_dir(dir.path())
                .with_payload(SecondInstancePayload::new(
                    vec!["draki".to_string(), "--self".to_string()],
                    "/self",
                ))
                .with_listener(Arc::new(ChannelListener { tx })),
        })
        .expect("register double-boot plugin");

        host.boot()
            .expect("calling SingleInstancePlugin::on_boot twice must succeed");
        assert_eq!(
            rx.try_recv(),
            Err(flume::TryRecvError::Empty),
            "idempotent on_boot must not self-forward to listener"
        );
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "idempotent on_boot must not emit self-forwarded commands"
        );

        // Verify the held guard is still active and accepts external secondaries.
        let secondary_payload =
            SecondInstancePayload::new(vec!["draki".to_string(), "doc.md".to_string()], "/work");
        let secondary_host = test_lifecycle("dev.draki.idempotent");
        let outcome = SingleInstanceGuard::acquire_or_forward(
            &SingleInstanceConfig::new("dev.draki.idempotent")
                .unwrap()
                .with_socket_dir(dir.path())
                .with_payload(secondary_payload.clone()),
            secondary_host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .expect("secondary must still forward to primary after double on_boot");
        assert_eq!(outcome.status(), SingleInstanceStatus::SecondaryForwarded);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("primary must receive secondary payload"),
            secondary_payload
        );

        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn unix_drop_completes_without_deadlock_after_external_socket_deletion_and_sets_0600_mode() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("create temp dir");
        let cfg = SingleInstanceConfig::new("dev.draki.ext-del")
            .unwrap()
            .with_socket_dir(dir.path());
        let host = test_lifecycle("dev.draki.ext-del");
        let guard = SingleInstanceGuard::acquire(
            &cfg,
            host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .expect("acquire primary");

        let endpoint = guard.endpoint_path().to_path_buf();
        let mode = std::fs::metadata(&endpoint)
            .expect("stat bound unix socket")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "unix socket permissions must be 0o600");

        // Externally delete the socket file while the primary is still running.
        std::fs::remove_file(&endpoint).expect("externally delete socket file");
        assert!(!endpoint.exists());

        // Start a replacement primary on the same path before the old primary drops.
        let (tx, rx) = flume::bounded(2);
        let replacement_host = test_lifecycle("dev.draki.ext-del");
        let replacement = SingleInstanceGuard::acquire(
            &cfg,
            replacement_host.handle(),
            Arc::new(ChannelListener { tx }),
        )
        .expect("replacement primary must bind cleanly after external socket deletion");
        assert!(endpoint.exists());

        // Dropping the old primary must finish immediately (no self-connect deadlock) and must NOT
        // unlink the replacement primary's live socket.
        let (dropped_tx, dropped_rx) = flume::bounded::<()>(1);
        let dropper = std::thread::spawn(move || {
            drop(guard);
            let _ = dropped_tx.send(());
        });
        dropped_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("old primary Drop must not deadlock when socket was externally deleted");
        dropper.join().expect("join dropper thread");

        assert!(
            endpoint.exists(),
            "dropping old primary must not unlink newly elected primary's live socket"
        );

        let payload = SecondInstancePayload::new(vec!["draki".to_string()], "/alive");
        let outcome = SingleInstanceGuard::acquire_or_forward(
            &SingleInstanceConfig::new("dev.draki.ext-del")
                .unwrap()
                .with_socket_dir(dir.path())
                .with_payload(payload.clone()),
            replacement_host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .expect("replacement primary must remain reachable after old primary dropped");
        assert_eq!(outcome.status(), SingleInstanceStatus::SecondaryForwarded);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("replacement primary must receive payload"),
            payload
        );

        drop(replacement);
        assert!(!endpoint.exists());
    }

    #[test]
    fn web_instance_id_formatters_and_lease_renewal_interval_prevent_collisions() {
        // Renewal interval is (lease_ttl_ms / 3).max(1000).
        assert_eq!(web_lease_renewal_interval_ms(0), 1_000);
        assert_eq!(web_lease_renewal_interval_ms(1_500), 1_000);
        assert_eq!(web_lease_renewal_interval_ms(3_000), 1_000);
        assert_eq!(web_lease_renewal_interval_ms(15_000), 5_000);
        assert_eq!(web_lease_renewal_interval_ms(u64::MAX), u64::MAX / 3);

        // Random-bytes formatter covers all hex nibbles 0..=f with exact zero-padded lowercase output.
        let sample_bytes = [
            0x00, 0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f, 0x60, 0x71, 0x82, 0x93, 0xa4, 0xb5, 0xc6,
            0xd7, 0xfe,
        ];
        assert_eq!(
            web::format_random_bytes_instance_id(&sample_bytes),
            "tab-000a1b2c3d4e5f60718293a4b5c6d7fe"
        );
        assert_eq!(
            web::format_fallback_instance_id(0x0000_018b_cf56_4a00, 0x3fe0_0000_0000_0001, 42),
            "tab-0000018bcf564a00-3fe0000000000001-42"
        );

        // Deterministic FIFO eviction and shrink-on-reconfigure using explicit timestamps (no wall clock).
        let coord = WebSingleInstanceCoordinator::new("dev.draki.fifo-tabs")
            .unwrap()
            .with_lease_ttl_ms(10_000)
            .with_forwarded_capacity(2);
        let host = AppLifecycle::with_target_and_capacity(
            "Tabs",
            "dev.draki.fifo-tabs",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let primary = coord
            .acquire_at(
                "tab-primary",
                1_000,
                &SecondInstancePayload::new(vec!["/primary".to_string()], "/"),
                host.handle(),
                Arc::new(DummySecondInstanceListener),
                true,
            )
            .expect("first tab acquires primary lease");
        let p1 = SecondInstancePayload::new(vec!["/second-1".to_string()], "/");
        let p2 = SecondInstancePayload::new(vec!["/second-2".to_string()], "/");
        let p3 = SecondInstancePayload::new(vec!["/second-3".to_string()], "/");
        for (idx, payload) in [&p1, &p2, &p3].into_iter().enumerate() {
            let err = coord
                .acquire_at(
                    format!("tab-sec-{idx}"),
                    1_500,
                    payload,
                    host.handle(),
                    Arc::new(DummySecondInstanceListener),
                    true,
                )
                .err()
                .expect("secondary tab must observe AlreadyRunning");
            assert!(matches!(
                err,
                SingleInstanceError::AlreadyRunning { forwarded: true }
            ));
        }
        assert_eq!(coord.forwarded_payloads(), vec![p2.clone(), p3.clone()]);

        // Shrinking an already-populated coordinator and clamping capacity 0 -> 1 retains newest.
        let clamped = coord.with_forwarded_capacity(0);
        assert_eq!(clamped.forwarded_payloads(), vec![p3]);
        drop(primary);

        // Auto-generated instance IDs in `acquire()` never collide between two sequential calls.
        let auto_coord = WebSingleInstanceCoordinator::new("dev.draki.unique-auto")
            .unwrap()
            .with_lease_ttl_ms(u64::MAX / 2);
        let auto_primary = auto_coord
            .acquire(
                &SecondInstancePayload::new(vec!["/first".to_string()], "/"),
                host.handle(),
                Arc::new(DummySecondInstanceListener),
                true,
            )
            .expect("first auto acquire becomes primary");
        let auto_second_payload = SecondInstancePayload::new(vec!["/second".to_string()], "/");
        let auto_err = auto_coord
            .acquire(
                &auto_second_payload,
                host.handle(),
                Arc::new(DummySecondInstanceListener),
                true,
            )
            .err()
            .expect("second auto acquire must generate a distinct instance_id and forward");
        assert!(matches!(
            auto_err,
            SingleInstanceError::AlreadyRunning { forwarded: true }
        ));
        assert_eq!(auto_coord.forwarded_payloads(), vec![auto_second_payload]);
        drop(auto_primary);
    }

    #[cfg(windows)]
    #[test]
    fn recovers_from_stale_windows_lock_and_rejects_unauthenticated_or_corrupt_peers() {
        use std::io::{Read, Write};
        use std::net::{Shutdown, TcpStream};

        let dir = tempfile::tempdir().expect("create temp dir");
        let cfg = SingleInstanceConfig::new("dev.draki.win-stale-test")
            .expect("valid config")
            .with_socket_dir(dir.path());
        let endpoint = cfg.endpoint_path();
        let addr_path = endpoint.with_extension("addr");

        // Simulate stale lock + stale addr metadata left behind by a crashed process.
        std::fs::write(&endpoint, b"stale-lock").expect("write stale lock file");
        std::fs::write(&addr_path, b"65535 deadbeefdeadbeefdeadbeefdeadbeef\n")
            .expect("write stale addr file");

        let host = test_lifecycle("dev.draki.win-stale-test");
        let cmd_rx = host.command_receiver();
        let (tx, rx) = flume::bounded(2);
        let guard =
            SingleInstanceGuard::acquire(&cfg, host.handle(), Arc::new(ChannelListener { tx }))
                .expect("primary must recover from stale unlocked Windows lock file");

        let raw_addr = std::fs::read_to_string(&addr_path).expect("read active addr file");
        let (port_str, token) = raw_addr
            .trim()
            .split_once(' ')
            .expect("addr file must contain `<port> <token>`");
        let port: u16 = port_str.parse().expect("valid listening port");

        // Send unauthenticated, wrong-token, and valid-token corrupt-JSON frames; none may ACK.
        let rogue_frames = [
            "{\"args\":[\"rogue\"],\"cwd\":\"/\"}\n".to_string(),
            "00000000000000000000000000000000 {\"args\":[\"rogue\"],\"cwd\":\"/\"}\n".to_string(),
            format!("{token} {{not-valid-json\n"),
        ];
        for frame in &rogue_frames {
            let mut rogue = TcpStream::connect(("127.0.0.1", port)).expect("connect rogue");
            rogue
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("set read timeout");
            rogue
                .write_all(frame.as_bytes())
                .expect("write rogue payload");
            rogue.shutdown(Shutdown::Write).expect("shutdown write");
            let mut ack = String::new();
            let bytes = rogue.read_to_string(&mut ack).expect("read rogue response");
            assert_eq!(
                bytes, 0,
                "rogue frame `{frame}` must not receive an ACK, got `{ack}`"
            );
        }

        let valid_payload = SecondInstancePayload::new(
            vec!["draki".to_string(), "draki://ok".to_string()],
            "C:\\valid",
        );
        let outcome = SingleInstanceGuard::acquire_or_forward(
            &SingleInstanceConfig::new("dev.draki.win-stale-test")
                .expect("valid config")
                .with_socket_dir(dir.path())
                .with_payload(valid_payload.clone()),
            host.handle(),
            Arc::new(DummySecondInstanceListener),
        )
        .expect("valid secondary must still forward after rogue peers");
        assert_eq!(outcome.status(), SingleInstanceStatus::SecondaryForwarded);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("listener must receive valid payload"),
            valid_payload
        );
        assert_eq!(
            rx.try_recv(),
            Err(flume::TryRecvError::Empty),
            "rogue frames must not notify listener"
        );

        match cmd_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("valid secondary plugin event")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_SECOND_INSTANCE);
                let decoded: SecondInstancePayload = serde_json::from_str(&payload).unwrap();
                assert_eq!(decoded, valid_payload);
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("valid secondary focus command"),
            AppCommand::Window(WindowCommand::Focus)
        );
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "rogue frames must not emit any commands"
        );

        drop(guard);
        assert!(!endpoint.exists(), "lock file must be removed on drop");
        assert!(!addr_path.exists(), "addr file must be removed on drop");
    }

    #[test]
    fn mock_io_acquires_releases_without_sockets_and_gates_simulate_second_instance() {
        use draki_runtime::mock_io::{MockIoHub, install_scoped};

        let hub = Arc::new(MockIoHub::new());
        let _guard = install_scoped(Arc::clone(&hub));

        let (tx, rx) = flume::bounded(4);
        let mut primary = test_lifecycle("dev.draki.mock-si");
        let cmd_rx = primary.command_receiver();
        primary
            .register_plugin(
                SingleInstancePlugin::new().with_listener(Arc::new(ChannelListener { tx })),
            )
            .unwrap();
        primary.boot().expect("primary acquires lock in MockIoHub");
        assert!(
            hub.single_instance_snapshot()
                .active_ids
                .contains("dev.draki.mock-si")
        );

        let mut duplicate = test_lifecycle("dev.draki.mock-si");
        duplicate
            .register_plugin(SingleInstancePlugin::new())
            .unwrap();
        let err = duplicate
            .boot()
            .expect_err("duplicate must fail against MockIoHub active_ids");
        assert!(matches!(
            err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ..
            }
        ));

        // simulate_second_instance emits PluginEvent + WindowCommand::Focus + listener callback.
        primary.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SIMULATE_SECOND_INSTANCE_KIND,
            r#"{"args":["draki://notes/55"],"cwd":"/mock/dir"}"#,
        )));
        let forwarded = rx.try_recv().expect("listener notified");
        assert_eq!(forwarded.args, vec!["draki://notes/55"]);
        assert_eq!(forwarded.cwd, "/mock/dir");
        match cmd_rx.try_recv().expect("second-instance event") {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, EVENT_SECOND_INSTANCE);
                let decoded: SecondInstancePayload = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(decoded, forwarded);
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx.try_recv().expect("focus command"),
            AppCommand::Window(WindowCommand::Focus)
        );

        primary.shutdown();
        assert!(
            !hub.single_instance_snapshot()
                .active_ids
                .contains("dev.draki.mock-si")
        );

        let journal = hub.journal();
        assert_eq!(
            journal
                .iter()
                .filter(|e| e.plugin == "single_instance" && e.op == "acquire")
                .count(),
            2
        );
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == "single_instance" && e.op == "release")
        );
        for pair in journal.windows(2) {
            assert!(pair[0].seq < pair[1].seq);
        }

        // Outside Mock IO scope, simulate_second_instance is a no-op.
        drop(_guard);
        primary.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SIMULATE_SECOND_INSTANCE_KIND,
            r#"{"args":["draki://ignored"]}"#,
        )));
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );
    }
}
