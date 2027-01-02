//! Launch-at-login / autostart management plugin for Draki desktop applications.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::{
    ALL_TARGETS, AppHandle, BootContext, DESKTOP_ENGINES, DESKTOP_TARGETS, DrakiPlugin, EngineKind,
    PluginError, SystemEvent, TargetPlatform, validate_app_id,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Canonical plugin name registered in [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "autostart";

/// Incoming [`draki_runtime::PluginEvent::kind`] values handled by [`AutostartPlugin`].
pub const CMD_ENABLE: &str = "enable";
pub const CMD_DISABLE: &str = "disable";
pub const CMD_TOGGLE: &str = "toggle";
pub const CMD_QUERY: &str = "query";

/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after status changes or queries.
pub const EVENT_STATUS: &str = "status";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after [`CMD_ENABLE`] succeeds.
pub const EVENT_ENABLE_RESULT: &str = "enable_result";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after [`CMD_DISABLE`] succeeds.
pub const EVENT_DISABLE_RESULT: &str = "disable_result";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after [`CMD_TOGGLE`] succeeds.
pub const EVENT_TOGGLE_RESULT: &str = "toggle_result";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after [`CMD_QUERY`] succeeds.
pub const EVENT_QUERY_RESULT: &str = "query_result";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted when an event-driven backend call fails.
pub const EVENT_ERROR: &str = "error";

/// Errors produced when validating autostart configuration or invoking an OS backend.
#[derive(Debug, Error)]
pub enum AutostartError {
    #[error("invalid application name: {reason}")]
    InvalidAppName { reason: String },

    #[error("invalid executable path `{path}`: {reason}")]
    InvalidExecutablePath { path: PathBuf, reason: String },

    #[error("invalid launch argument: {reason}")]
    InvalidArg { reason: String },

    #[error("autostart backend failed during `{operation}`: {message}")]
    BackendFailed {
        operation: &'static str,
        message: String,
    },
}

/// Validated configuration describing an autostart registration entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartConfig {
    app_name: String,
    app_path: PathBuf,
    args: Vec<String>,
    hidden: bool,
}

impl AutostartConfig {
    /// Creates and validates an autostart configuration.
    pub fn new(
        app_name: impl Into<String>,
        app_path: impl Into<PathBuf>,
    ) -> Result<Self, AutostartError> {
        let app_name = app_name.into();
        let app_path = app_path.into();
        validate_app_name(&app_name)?;
        validate_executable_path(&app_path)?;
        Ok(Self {
            app_name,
            app_path,
            args: Vec::new(),
            hidden: false,
        })
    }

    pub fn with_arg(mut self, arg: impl Into<String>) -> Result<Self, AutostartError> {
        let arg = arg.into();
        validate_arg(&arg)?;
        self.args.push(arg);
        Ok(self)
    }

    pub fn with_args<I, S>(mut self, args: I) -> Result<Self, AutostartError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let validated = args
            .into_iter()
            .map(|arg| {
                let arg = arg.into();
                validate_arg(&arg)?;
                Ok(arg)
            })
            .collect::<Result<Vec<String>, AutostartError>>()?;
        self.args = validated;
        Ok(self)
    }

    /// Validates all invariants on `app_name`, `app_path`, and `args`.
    pub fn validate(&self) -> Result<(), AutostartError> {
        validate_app_name(&self.app_name)?;
        validate_executable_path(&self.app_path)?;
        for arg in &self.args {
            validate_arg(arg)?;
        }
        Ok(())
    }

    pub fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    pub fn app_name(&self) -> &str {
        &self.app_name
    }

    pub fn app_path(&self) -> &Path {
        &self.app_path
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Returns launch arguments including `--hidden` when `hidden` is enabled.
    pub fn effective_args(&self) -> Vec<String> {
        let mut combined = self.args.clone();
        if self.hidden && !combined.iter().any(|arg| arg == "--hidden") {
            combined.push("--hidden".to_string());
        }
        combined
    }

    /// Optionally verifies that the configured executable exists on disk.
    pub fn verify_executable_exists(&self) -> Result<(), AutostartError> {
        if !self.app_path.exists() {
            return Err(AutostartError::InvalidExecutablePath {
                path: self.app_path.clone(),
                reason: "executable path does not exist".to_string(),
            });
        }
        Ok(())
    }
}

fn validate_app_name(app_name: &str) -> Result<(), AutostartError> {
    validate_app_id(app_name).map_err(|reason| AutostartError::InvalidAppName { reason })
}

fn validate_arg(arg: &str) -> Result<(), AutostartError> {
    if arg.chars().any(|ch| matches!(ch, '\0' | '\r' | '\n')) {
        return Err(AutostartError::InvalidArg {
            reason: "launch argument must not contain NUL, CR, or LF characters".to_string(),
        });
    }
    Ok(())
}

fn validate_executable_path(app_path: &Path) -> Result<(), AutostartError> {
    if app_path.as_os_str().is_empty() {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must not be empty".to_string(),
        });
    }
    if !app_path.is_absolute() {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must be absolute".to_string(),
        });
    }
    let Some(path_str) = app_path.to_str() else {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must be valid UTF-8".to_string(),
        });
    };
    if path_str.contains('\0') {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must not contain NUL bytes".to_string(),
        });
    }
    Ok(())
}

/// Platform backend interface for enabling, disabling, and querying autostart entries.
pub trait AutostartBackend: Send + Sync {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError>;
    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError>;
    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError>;

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }
}

impl<B: AutostartBackend + ?Sized> AutostartBackend for Arc<B> {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        (**self).enable(config)
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        (**self).disable(config)
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        (**self).is_enabled(config)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }
}

/// Native OS autostart backend powered by `auto-launch` (macOS LaunchAgents, Linux XDG, Windows Run key).
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemAutostartBackend;

#[cfg(not(target_arch = "wasm32"))]
impl SystemAutostartBackend {
    fn build_launcher(
        config: &AutostartConfig,
        operation: &'static str,
    ) -> Result<auto_launch::AutoLaunch, AutostartError> {
        config.validate()?;
        let app_path =
            config
                .app_path()
                .to_str()
                .ok_or_else(|| AutostartError::InvalidExecutablePath {
                    path: config.app_path().to_path_buf(),
                    reason: "executable path must be valid UTF-8".to_string(),
                })?;
        let effective_args = config.effective_args();

        let mut builder = auto_launch::AutoLaunchBuilder::new();
        builder
            .set_app_name(config.app_name())
            .set_app_path(app_path)
            .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
            .set_args(&effective_args);
        #[cfg(target_os = "macos")]
        builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
        builder
            .build()
            .map_err(|err| AutostartError::BackendFailed {
                operation,
                message: err.to_string(),
            })
    }
}

impl AutostartBackend for SystemAutostartBackend {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let launcher = Self::build_launcher(config, "enable")?;
            launcher
                .enable()
                .map_err(|err| AutostartError::BackendFailed {
                    operation: "enable",
                    message: err.to_string(),
                })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = config;
            Err(AutostartError::BackendFailed {
                operation: "enable",
                message: "autostart is unsupported on wasm32".to_string(),
            })
        }
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let launcher = Self::build_launcher(config, "disable")?;
            launcher
                .disable()
                .map_err(|err| AutostartError::BackendFailed {
                    operation: "disable",
                    message: err.to_string(),
                })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = config;
            Err(AutostartError::BackendFailed {
                operation: "disable",
                message: "autostart is unsupported on wasm32".to_string(),
            })
        }
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let launcher = Self::build_launcher(config, "is_enabled")?;
            launcher
                .is_enabled()
                .map_err(|err| AutostartError::BackendFailed {
                    operation: "is_enabled",
                    message: err.to_string(),
                })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = config;
            Err(AutostartError::BackendFailed {
                operation: "is_enabled",
                message: "autostart is unsupported on wasm32".to_string(),
            })
        }
    }
}

/// Hermetic in-memory [`AutostartBackend`] for unit and integration testing without touching OS state.
#[derive(Debug, Default)]
pub struct InMemoryAutostartBackend {
    entries: Mutex<BTreeMap<String, AutostartConfig>>,
}

impl InMemoryAutostartBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a snapshot of the stored configuration for `app_name`, if enabled.
    pub fn registered_config(&self, app_name: &str) -> Option<AutostartConfig> {
        let guard = draki_runtime::lock_or_recover(&self.entries);
        guard.get(app_name).cloned()
    }
}

impl AutostartBackend for InMemoryAutostartBackend {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        let key = config.app_name().to_string();
        let value = config.clone();
        {
            let mut guard = draki_runtime::lock_or_recover(&self.entries);
            guard.insert(key, value);
        }
        Ok(())
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        {
            let mut guard = draki_runtime::lock_or_recover(&self.entries);
            guard.remove(config.app_name());
        }
        Ok(())
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        let enabled = {
            let guard = draki_runtime::lock_or_recover(&self.entries);
            guard.contains_key(config.app_name())
        };
        Ok(enabled)
    }
}

/// Deterministic [`AutostartBackend`] backed by [`draki_runtime::mock_io::MockIoHub`].
#[derive(Debug, Clone)]
pub struct MockIoAutostartBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoAutostartBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl AutostartBackend for MockIoAutostartBackend {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        config.validate()?;
        self.hub.autostart_enable();
        Ok(())
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        config.validate()?;
        self.hub.autostart_disable();
        Ok(())
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        config.validate()?;
        Ok(self.hub.autostart_is_enabled())
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }
}

/// Default [`AutostartBackend`] that automatically selects [`MockIoAutostartBackend`] when
/// [`draki_runtime::mock_io::global_hub()`] is active and falls back to
/// [`SystemAutostartBackend`] otherwise.
#[derive(Debug, Clone)]
pub enum SystemOrMockAutostartBackend {
    System(SystemAutostartBackend),
    Mock(MockIoAutostartBackend),
}

impl Default for SystemOrMockAutostartBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemOrMockAutostartBackend {
    pub fn new() -> Self {
        match draki_runtime::mock_io::global_hub() {
            Some(hub) => Self::Mock(MockIoAutostartBackend::new(hub)),
            None => Self::System(SystemAutostartBackend),
        }
    }
}

impl AutostartBackend for SystemOrMockAutostartBackend {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        match self {
            Self::System(backend) => backend.enable(config),
            Self::Mock(backend) => backend.enable(config),
        }
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        match self {
            Self::System(backend) => backend.disable(config),
            Self::Mock(backend) => backend.disable(config),
        }
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        match self {
            Self::System(backend) => backend.is_enabled(config),
            Self::Mock(backend) => backend.is_enabled(config),
        }
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        match self {
            Self::System(backend) => backend.supported_targets(),
            Self::Mock(backend) => backend.supported_targets(),
        }
    }
}

/// Structured status event payload emitted by [`AutostartPlugin`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartStatus {
    pub app_name: String,
    pub enabled: bool,
}

/// Default maximum wait for [`AutostartPlugin::with_desired_on_boot`] during [`DrakiPlugin::on_boot`]
/// before letting slow OS launch-item IPC complete asynchronously on the background worker.
pub const DEFAULT_BOOT_RECONCILE_TIMEOUT: std::time::Duration =
    std::time::Duration::from_millis(150);

/// Desktop plugin managing OS launch-at-login state and reacting to runtime autostart events.
pub struct AutostartPlugin<B: AutostartBackend = SystemOrMockAutostartBackend> {
    config: AutostartConfig,
    backend: Arc<B>,
    desired_on_boot: Option<bool>,
    boot_reconcile_timeout: std::time::Duration,
    #[cfg(not(target_arch = "wasm32"))]
    worker: draki_runtime::PluginTaskWorker,
}

impl AutostartPlugin<SystemOrMockAutostartBackend> {
    pub fn new(config: AutostartConfig) -> Self {
        Self::with_backend(config, SystemOrMockAutostartBackend::new())
    }
}

impl<B: AutostartBackend> AutostartPlugin<B> {
    pub fn with_backend(config: AutostartConfig, backend: B) -> Self {
        Self {
            config,
            backend: Arc::new(backend),
            desired_on_boot: None,
            boot_reconcile_timeout: DEFAULT_BOOT_RECONCILE_TIMEOUT,
            #[cfg(not(target_arch = "wasm32"))]
            worker: draki_runtime::PluginTaskWorker::new(PLUGIN_NAME),
        }
    }

    /// Reconciles autostart to `enabled` automatically during [`DrakiPlugin::on_boot`].
    pub fn with_desired_on_boot(mut self, enabled: bool) -> Self {
        self.desired_on_boot = Some(enabled);
        self
    }

    /// Sets the maximum time [`DrakiPlugin::on_boot`] waits synchronously for OS autostart
    /// reconciliation before letting it finish asynchronously on the background worker.
    pub fn with_boot_reconcile_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.boot_reconcile_timeout = timeout;
        self
    }

    pub fn config(&self) -> &AutostartConfig {
        &self.config
    }

    pub fn enable(&self) -> Result<(), AutostartError> {
        enable_with(&*self.backend, &self.config)
    }

    pub fn disable(&self) -> Result<(), AutostartError> {
        disable_with(&*self.backend, &self.config)
    }

    pub fn is_enabled(&self) -> Result<bool, AutostartError> {
        is_enabled_with(&*self.backend, &self.config)
    }

    pub fn toggle(&self) -> Result<bool, AutostartError> {
        toggle_with(&*self.backend, &self.config)
    }
}

fn enable_with<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
) -> Result<(), AutostartError> {
    config.validate()?;
    backend.enable(config)
}

fn disable_with<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
) -> Result<(), AutostartError> {
    config.validate()?;
    backend.disable(config)
}

fn is_enabled_with<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
) -> Result<bool, AutostartError> {
    config.validate()?;
    backend.is_enabled(config)
}

fn toggle_with<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
) -> Result<bool, AutostartError> {
    let currently_enabled = is_enabled_with(backend, config)?;
    if currently_enabled {
        disable_with(backend, config)?;
        Ok(false)
    } else {
        enable_with(backend, config)?;
        Ok(true)
    }
}

fn reconcile_autostart<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
    desired: bool,
) -> Result<(), AutostartError> {
    let current = is_enabled_with(backend, config)?;
    if desired && !current {
        enable_with(backend, config)?;
    } else if !desired && current {
        disable_with(backend, config)?;
    }
    Ok(())
}

fn emit_autostart_status(config: &AutostartConfig, handle: &AppHandle, enabled: bool) {
    let payload = AutostartStatus {
        app_name: config.app_name().to_string(),
        enabled,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        let _ = handle.emit_plugin_event(PLUGIN_NAME, EVENT_STATUS, json);
    }
}

fn emit_autostart_command_result(handle: &AppHandle, result_kind: &str, enabled: bool) {
    let _ = handle.emit_plugin_event(
        PLUGIN_NAME,
        result_kind,
        if enabled { "true" } else { "false" },
    );
}

fn emit_autostart_error(handle: &AppHandle, err: &AutostartError) {
    let _ = handle.emit_plugin_event(PLUGIN_NAME, EVENT_ERROR, err.to_string());
}

fn execute_autostart_command<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
    kind: &str,
    result_kind: &'static str,
    handle: &AppHandle,
) {
    let outcome = match kind {
        CMD_ENABLE => enable_with(backend, config).map(|()| true),
        CMD_DISABLE => disable_with(backend, config).map(|()| false),
        CMD_TOGGLE => toggle_with(backend, config),
        CMD_QUERY => is_enabled_with(backend, config),
        _ => return,
    };
    match outcome {
        Ok(enabled) => {
            emit_autostart_status(config, handle, enabled);
            emit_autostart_command_result(handle, result_kind, enabled);
        }
        Err(err) => emit_autostart_error(handle, &err),
    }
}

impl<B: AutostartBackend + 'static> DrakiPlugin for AutostartPlugin<B> {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        DESKTOP_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        let Some(desired) = self.desired_on_boot else {
            return Ok(());
        };
        self.config
            .validate()
            .map_err(|err| PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            })?;

        #[cfg(not(target_arch = "wasm32"))]
        {
            let backend = Arc::clone(&self.backend);
            let config = self.config.clone();
            let handle = ctx.handle().clone();
            let timed_out_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let timed_out_worker = Arc::clone(&timed_out_flag);
            let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<Result<(), AutostartError>>(1);

            self.worker
                .submit(move || {
                    let res = reconcile_autostart(&*backend, &config, desired);
                    if timed_out_worker.load(std::sync::atomic::Ordering::Acquire) {
                        match &res {
                            Ok(()) => emit_autostart_status(&config, &handle, desired),
                            Err(err) => emit_autostart_error(&handle, err),
                        }
                    } else if let Err(std::sync::mpsc::SendError(unsent)) = done_tx.send(res) {
                        match &unsent {
                            Ok(()) => emit_autostart_status(&config, &handle, desired),
                            Err(err) => emit_autostart_error(&handle, err),
                        }
                    }
                })
                .map_err(|err| PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                })?;

            match done_rx.recv_timeout(self.boot_reconcile_timeout) {
                Ok(Ok(())) => {
                    emit_autostart_status(&self.config, ctx.handle(), desired);
                    Ok(())
                }
                Ok(Err(err)) => Err(PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                }),
                Err(_) => {
                    timed_out_flag.store(true, std::sync::atomic::Ordering::Release);
                    // Drain late arrival if worker sent right before store so status isn't dropped.
                    if let Ok(late) = done_rx.try_recv() {
                        match late {
                            Ok(()) => emit_autostart_status(&self.config, ctx.handle(), desired),
                            Err(err) => emit_autostart_error(ctx.handle(), &err),
                        }
                    }
                    Ok(())
                }
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            reconcile_autostart(&*self.backend, &self.config, desired).map_err(|err| {
                PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                }
            })?;
            emit_autostart_status(&self.config, ctx.handle(), desired);
            Ok(())
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        #[cfg(not(target_arch = "wasm32"))]
        self.worker.stop();
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME {
            return;
        }
        let result_kind = match plugin_event.kind.as_str() {
            CMD_ENABLE => EVENT_ENABLE_RESULT,
            CMD_DISABLE => EVENT_DISABLE_RESULT,
            CMD_TOGGLE => EVENT_TOGGLE_RESULT,
            CMD_QUERY => EVENT_QUERY_RESULT,
            _ => return,
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            let backend = Arc::clone(&self.backend);
            let config = self.config.clone();
            let kind = plugin_event.kind.clone();
            let handle = ctx.handle().clone();
            if let Err(err) = self.worker.submit(move || {
                execute_autostart_command(&*backend, &config, &kind, result_kind, &handle);
            }) {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, EVENT_ERROR, err.to_string());
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            execute_autostart_command(
                &*self.backend,
                &self.config,
                &plugin_event.kind,
                result_kind,
                ctx.handle(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use draki_runtime::{AppCommand, AppLifecycle, EngineKind, PluginEvent};

    use super::*;

    fn sample_abs_path() -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(r"C:\Program Files\Draki\draki.exe")
        }
        #[cfg(not(windows))]
        {
            PathBuf::from("/Applications/Draki.app/Contents/MacOS/draki")
        }
    }

    struct ConfigurableBackend {
        enabled: AtomicBool,
        fail_enable: bool,
        fail_disable: bool,
        fail_is_enabled: bool,
        enable_calls: AtomicUsize,
        disable_calls: AtomicUsize,
    }

    impl ConfigurableBackend {
        fn new(initial: bool) -> Self {
            Self {
                enabled: AtomicBool::new(initial),
                fail_enable: false,
                fail_disable: false,
                fail_is_enabled: false,
                enable_calls: AtomicUsize::new(0),
                disable_calls: AtomicUsize::new(0),
            }
        }
    }

    impl AutostartBackend for ConfigurableBackend {
        fn enable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
            self.enable_calls.fetch_add(1, Ordering::Relaxed);
            if self.fail_enable {
                return Err(AutostartError::BackendFailed {
                    operation: "enable",
                    message: "simulated enable failure".to_string(),
                });
            }
            self.enabled.store(true, Ordering::Relaxed);
            Ok(())
        }

        fn disable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
            self.disable_calls.fetch_add(1, Ordering::Relaxed);
            if self.fail_disable {
                return Err(AutostartError::BackendFailed {
                    operation: "disable",
                    message: "simulated disable failure".to_string(),
                });
            }
            self.enabled.store(false, Ordering::Relaxed);
            Ok(())
        }

        fn is_enabled(&self, _config: &AutostartConfig) -> Result<bool, AutostartError> {
            if self.fail_is_enabled {
                return Err(AutostartError::BackendFailed {
                    operation: "is_enabled",
                    message: "simulated query failure".to_string(),
                });
            }
            Ok(self.enabled.load(Ordering::Relaxed))
        }
    }

    #[test]
    fn validates_config_name_path_and_effective_args() {
        for (bad_name, expected_reason) in [
            ("", "must not be empty"),
            ("   ", "must not be empty"),
            (" Draki", "leading or trailing whitespace"),
            ("Draki ", "leading or trailing whitespace"),
            (".", "contain `..`"),
            ("..", "contain `..`"),
            ("Draki..App", "contain `..`"),
            ("..Draki", "contain `..`"),
            ("Draki/App", "control characters or path separators"),
            ("Draki\\App", "control characters or path separators"),
            ("Bad\nName", "control characters or path separators"),
        ] {
            let err = AutostartConfig::new(bad_name, sample_abs_path())
                .expect_err("invalid app name must fail");
            assert!(matches!(
                err,
                AutostartError::InvalidAppName { ref reason } if reason.contains(expected_reason)
            ));
        }

        let mut nul_path = sample_abs_path().into_os_string();
        nul_path.push("\0bad");
        for (bad_path, expected_reason) in [
            (PathBuf::new(), "must not be empty"),
            (PathBuf::from("relative/bin/draki"), "must be absolute"),
            (PathBuf::from(nul_path), "NUL bytes"),
        ] {
            let err = AutostartConfig::new("Draki", bad_path.clone())
                .expect_err("invalid path must fail");
            assert!(matches!(
                err,
                AutostartError::InvalidExecutablePath { ref path, ref reason }
                    if path == &bad_path && reason.contains(expected_reason)
            ));
        }

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let non_utf8 = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/draki-\xff"));
            let err = AutostartConfig::new("Draki", non_utf8.clone())
                .expect_err("non-UTF-8 path must fail");
            assert!(matches!(
                err,
                AutostartError::InvalidExecutablePath { ref path, ref reason }
                    if path == &non_utf8 && reason.contains("valid UTF-8")
            ));
        }

        // Default hidden == false never injects `--hidden`.
        let visible_cfg = AutostartConfig::new("Draki", sample_abs_path())
            .expect("valid config")
            .with_args(["--minimized"])
            .expect("valid args")
            .with_arg("--quiet")
            .expect("valid single arg");
        assert!(!visible_cfg.hidden());
        assert_eq!(visible_cfg.effective_args(), vec!["--minimized", "--quiet"]);

        let cfg = visible_cfg.with_hidden(true);
        assert_eq!(
            cfg.effective_args(),
            vec!["--minimized", "--quiet", "--hidden"]
        );

        // Reject NUL, CR, and LF in launch arguments via both with_arg and with_args.
        for bad_arg in ["--flag\0evil", "--flag\revil", "--flag\nevil"] {
            let single_err = AutostartConfig::new("Draki", sample_abs_path())
                .unwrap()
                .with_arg(bad_arg)
                .expect_err("invalid single arg must fail");
            assert!(matches!(single_err, AutostartError::InvalidArg { .. }));

            let multi_err = AutostartConfig::new("Draki", sample_abs_path())
                .unwrap()
                .with_args(["--ok", bad_arg])
                .expect_err("invalid args slice must fail");
            assert!(matches!(multi_err, AutostartError::InvalidArg { .. }));
        }

        // Does not duplicate `--hidden` if already supplied.
        let dedup = AutostartConfig::new("Draki", sample_abs_path())
            .expect("valid config")
            .with_args(["--hidden", "--tray"])
            .expect("valid args")
            .with_hidden(true);
        assert_eq!(dedup.effective_args(), vec!["--hidden", "--tray"]);

        // verify_executable_exists rejects nonexistent paths and accepts existing executables.
        let missing_path = std::env::temp_dir().join(format!(
            "draki-nonexistent-executable-{}-9f2a7c",
            std::process::id()
        ));
        let missing_cfg = AutostartConfig::new("Draki", missing_path.clone()).unwrap();
        assert!(matches!(
            missing_cfg.verify_executable_exists(),
            Err(AutostartError::InvalidExecutablePath { ref path, ref reason })
                if path == &missing_path && reason.contains("does not exist")
        ));
        let current_exe = std::env::current_exe().expect("resolve test executable path");
        let existing_cfg = AutostartConfig::new("Draki", current_exe).unwrap();
        existing_cfg
            .verify_executable_exists()
            .expect("current test executable must exist");
    }

    #[test]
    fn in_memory_backend_supports_enable_disable_toggle_isolation_and_idempotency() {
        let backend = Arc::new(InMemoryAutostartBackend::new());
        let cfg = AutostartConfig::new("DrakiMark", sample_abs_path())
            .unwrap()
            .with_args(["--background"])
            .unwrap()
            .with_hidden(true);
        let other_cfg = AutostartConfig::new("DrakiNotes", sample_abs_path()).unwrap();
        let plugin = AutostartPlugin::with_backend(cfg.clone(), Arc::clone(&backend));
        let other_plugin = AutostartPlugin::with_backend(other_cfg, Arc::clone(&backend));

        assert!(!plugin.is_enabled().unwrap());
        plugin.enable().unwrap();
        assert!(plugin.is_enabled().unwrap());
        assert!(!other_plugin.is_enabled().unwrap());
        assert_eq!(backend.registered_config("DrakiMark"), Some(cfg));

        other_plugin.enable().unwrap();
        assert!(other_plugin.is_enabled().unwrap());

        // Repeated enable is idempotent.
        plugin.enable().unwrap();
        assert!(plugin.is_enabled().unwrap());

        assert!(!plugin.toggle().unwrap());
        assert!(!plugin.is_enabled().unwrap());
        assert!(other_plugin.is_enabled().unwrap());

        assert!(plugin.toggle().unwrap());
        assert!(plugin.is_enabled().unwrap());

        plugin.disable().unwrap();
        assert!(!plugin.is_enabled().unwrap());
        assert!(other_plugin.is_enabled().unwrap());
        // Repeated disable is idempotent.
        plugin.disable().unwrap();
        assert!(!plugin.is_enabled().unwrap());
    }

    #[test]
    fn lifecycle_reconciles_on_boot_handles_commands_and_propagates_errors() {
        let backend = Arc::new(InMemoryAutostartBackend::new());
        let cfg = AutostartConfig::new("Draki", sample_abs_path()).unwrap();

        // Reject on WASM target.
        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebDraki",
            "dev.draki.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let wasm_err = wasm_host
            .register_plugin(AutostartPlugin::with_backend(
                cfg.clone(),
                Arc::clone(&backend),
            ))
            .err()
            .expect("autostart plugin must be rejected on wasm");
        assert!(matches!(
            wasm_err,
            PluginError::UnsupportedPlatform {
                plugin: PLUGIN_NAME,
                target: TargetPlatform::Wasm
            }
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(
            AutostartPlugin::with_backend(cfg.clone(), Arc::clone(&backend))
                .with_desired_on_boot(true),
        )
        .expect("register autostart plugin");
        host.boot()
            .expect("boot must reconcile autostart to enabled");

        assert!(backend.is_enabled(&cfg).unwrap());
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("boot status event"),
            "Draki",
            true,
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_TOGGLE,
            "",
        )));
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("toggle status event"),
            "Draki",
            false,
        );
        assert_result_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("toggle result event"),
            EVENT_TOGGLE_RESULT,
            false,
        );
        assert!(!backend.is_enabled(&cfg).unwrap());

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_ENABLE,
            "",
        )));
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("enable status event"),
            "Draki",
            true,
        );
        assert_result_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("enable result event"),
            EVENT_ENABLE_RESULT,
            true,
        );
        assert!(backend.is_enabled(&cfg).unwrap());

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_DISABLE,
            "",
        )));
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("disable status event"),
            "Draki",
            false,
        );
        assert_result_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("disable result event"),
            EVENT_DISABLE_RESULT,
            false,
        );
        assert!(!backend.is_enabled(&cfg).unwrap());

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_QUERY,
            "",
        )));
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("query status event"),
            "Draki",
            false,
        );
        assert_result_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("query result event"),
            EVENT_QUERY_RESULT,
            false,
        );

        // Emitted status/result events and unrelated plugin events are ignored without looping.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            EVENT_STATUS,
            r#"{"app_name":"Draki","enabled":false}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            EVENT_QUERY_RESULT,
            "false",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "unrelated",
            CMD_ENABLE,
            "",
        )));
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // Reconciling desired_on_boot(false) disables a previously enabled backend entry.
        backend.enable(&cfg).unwrap();
        let mut disable_on_boot_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Windows,
            8,
        );
        let disable_rx = disable_on_boot_host.command_receiver();
        disable_on_boot_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), Arc::clone(&backend))
                    .with_desired_on_boot(false),
            )
            .unwrap();
        disable_on_boot_host.boot().unwrap();
        assert!(!backend.is_enabled(&cfg).unwrap());
        assert_status_event(
            disable_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("disable-on-boot status event"),
            "Draki",
            false,
        );

        // Idempotent boot reconciliation: already-enabled backend skips `enable()` but emits status.
        let already_enabled = Arc::new(ConfigurableBackend::new(true));
        let mut noop_boot_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let noop_rx = noop_boot_host.command_receiver();
        noop_boot_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), Arc::clone(&already_enabled))
                    .with_desired_on_boot(true),
            )
            .unwrap();
        noop_boot_host.boot().unwrap();
        assert_eq!(already_enabled.enable_calls.load(Ordering::Relaxed), 0);
        assert_eq!(already_enabled.disable_calls.load(Ordering::Relaxed), 0);
        assert_status_event(
            noop_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("idempotent status event"),
            "Draki",
            true,
        );

        // Without desired_on_boot, boot leaves existing backend state untouched and emits nothing.
        backend.enable(&cfg).unwrap();
        let mut passive_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let passive_rx = passive_host.command_receiver();
        passive_host
            .register_plugin(AutostartPlugin::with_backend(
                cfg.clone(),
                Arc::clone(&backend),
            ))
            .unwrap();
        passive_host.boot().unwrap();
        assert!(backend.is_enabled(&cfg).unwrap());
        assert_eq!(
            passive_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // Boot reconciliation failures propagate exact error causes for is_enabled, enable, disable.
        let mut query_fail = ConfigurableBackend::new(false);
        query_fail.fail_is_enabled = true;
        let mut query_fail_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        query_fail_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), query_fail).with_desired_on_boot(true),
            )
            .unwrap();
        let query_err = query_fail_host
            .boot()
            .expect_err("query failure during boot reconciliation must fail boot");
        assert!(matches!(
            query_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("is_enabled") && message.contains("simulated query failure")
        ));

        let mut enable_fail = ConfigurableBackend::new(false);
        enable_fail.fail_enable = true;
        let mut enable_fail_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        enable_fail_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), enable_fail).with_desired_on_boot(true),
            )
            .unwrap();
        let enable_err = enable_fail_host
            .boot()
            .expect_err("enable failure during boot reconciliation must fail boot");
        assert!(matches!(
            enable_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("enable") && message.contains("simulated enable failure")
        ));

        let mut disable_fail = ConfigurableBackend::new(true);
        disable_fail.fail_disable = true;
        let mut disable_fail_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        disable_fail_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), disable_fail)
                    .with_desired_on_boot(false),
            )
            .unwrap();
        let disable_err = disable_fail_host
            .boot()
            .expect_err("disable failure during boot reconciliation must fail boot");
        assert!(matches!(
            disable_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("disable") && message.contains("simulated disable failure")
        ));

        // Partial toggle() failures propagate exact operation and message.
        let mut toggle_enable_fail = ConfigurableBackend::new(false);
        toggle_enable_fail.fail_enable = true;
        let toggle_enable_plugin = AutostartPlugin::with_backend(cfg.clone(), toggle_enable_fail);
        assert!(matches!(
            toggle_enable_plugin.toggle(),
            Err(AutostartError::BackendFailed {
                operation: "enable",
                ref message
            }) if message.contains("simulated enable failure")
        ));

        let mut toggle_disable_fail = ConfigurableBackend::new(true);
        toggle_disable_fail.fail_disable = true;
        let toggle_disable_plugin = AutostartPlugin::with_backend(cfg.clone(), toggle_disable_fail);
        assert!(matches!(
            toggle_disable_plugin.toggle(),
            Err(AutostartError::BackendFailed {
                operation: "disable",
                ref message
            }) if message.contains("simulated disable failure")
        ));

        // Runtime event commands emit EVENT_ERROR for enable, disable, toggle, and query failures.
        let mut all_fail = ConfigurableBackend::new(false);
        all_fail.fail_enable = true;
        all_fail.fail_disable = true;
        all_fail.fail_is_enabled = true;
        let mut failing_event_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        let fail_rx = failing_event_host.command_receiver();
        failing_event_host
            .register_plugin(AutostartPlugin::with_backend(cfg, all_fail))
            .unwrap();
        failing_event_host.boot().unwrap();
        for (cmd, expected_substr) in [
            (CMD_ENABLE, "simulated enable failure"),
            (CMD_DISABLE, "simulated disable failure"),
            (CMD_TOGGLE, "simulated query failure"),
            (CMD_QUERY, "simulated query failure"),
        ] {
            failing_event_host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                cmd,
                "",
            )));
            match fail_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("error event must be emitted")
            {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, EVENT_ERROR);
                    assert!(
                        payload.contains(expected_substr),
                        "expected `{expected_substr}` in `{payload}`"
                    );
                }
                other => panic!("expected error PluginEvent, got {other:?}"),
            }
        }
    }

    #[test]
    fn rejects_deserialized_invalid_configs_in_plugin_and_system_backend() {
        #[derive(Clone, Copy)]
        enum ExpectedValidationError {
            AppName(&'static str),
            ExecutablePath(&'static str),
            Arg(&'static str),
        }

        let assert_expected_err =
            |err: AutostartError, expected: ExpectedValidationError| match (expected, err) {
                (
                    ExpectedValidationError::AppName(substr),
                    AutostartError::InvalidAppName { reason },
                ) => assert!(
                    reason.contains(substr),
                    "expected `{substr}` in InvalidAppName reason `{reason}`"
                ),
                (
                    ExpectedValidationError::ExecutablePath(substr),
                    AutostartError::InvalidExecutablePath { reason, .. },
                ) => assert!(
                    reason.contains(substr),
                    "expected `{substr}` in InvalidExecutablePath reason `{reason}`"
                ),
                (ExpectedValidationError::Arg(substr), AutostartError::InvalidArg { reason }) => {
                    assert!(
                        reason.contains(substr),
                        "expected `{substr}` in InvalidArg reason `{reason}`"
                    )
                }
                (_, actual) => panic!("unexpected AutostartError variant: {actual:?}"),
            };

        let abs_path = sample_abs_path();
        let invalid_cases = [
            (
                serde_json::json!({
                    "app_name": "..",
                    "app_path": abs_path,
                    "args": [],
                    "hidden": false,
                }),
                ExpectedValidationError::AppName("contain `..`"),
            ),
            (
                serde_json::json!({
                    "app_name": ".",
                    "app_path": abs_path,
                    "args": [],
                    "hidden": false,
                }),
                ExpectedValidationError::AppName("contain `..`"),
            ),
            (
                serde_json::json!({
                    "app_name": "Draki",
                    "app_path": "relative/draki",
                    "args": [],
                    "hidden": false,
                }),
                ExpectedValidationError::ExecutablePath("must be absolute"),
            ),
            (
                serde_json::json!({
                    "app_name": "Draki",
                    "app_path": abs_path,
                    "args": ["--ok", "--bad\0arg"],
                    "hidden": false,
                }),
                ExpectedValidationError::Arg("NUL, CR, or LF"),
            ),
            (
                serde_json::json!({
                    "app_name": "Draki",
                    "app_path": abs_path,
                    "args": ["--bad\narg"],
                    "hidden": false,
                }),
                ExpectedValidationError::Arg("NUL, CR, or LF"),
            ),
        ];

        for (json_val, expected) in invalid_cases {
            let untrusted: AutostartConfig =
                serde_json::from_value(json_val).expect("deserialize raw AutostartConfig");
            assert_expected_err(
                untrusted
                    .validate()
                    .expect_err("deserialized invalid config must fail validate()"),
                expected,
            );

            let backend = Arc::new(ConfigurableBackend::new(false));
            let plugin = AutostartPlugin::with_backend(untrusted.clone(), Arc::clone(&backend));
            assert_expected_err(
                plugin
                    .enable()
                    .expect_err("enable must reject invalid config"),
                expected,
            );
            assert_expected_err(
                plugin
                    .disable()
                    .expect_err("disable must reject invalid config"),
                expected,
            );
            assert_expected_err(
                plugin
                    .is_enabled()
                    .expect_err("is_enabled must reject invalid config"),
                expected,
            );
            assert_expected_err(
                plugin
                    .toggle()
                    .expect_err("toggle must reject invalid config"),
                expected,
            );
            assert_eq!(backend.enable_calls.load(Ordering::Relaxed), 0);
            assert_eq!(backend.disable_calls.load(Ordering::Relaxed), 0);

            #[cfg(not(target_arch = "wasm32"))]
            assert_expected_err(
                SystemAutostartBackend::build_launcher(&untrusted, "enable").expect_err(
                    "SystemAutostartBackend::build_launcher must reject invalid config",
                ),
                expected,
            );
        }
    }

    #[test]
    fn declares_desktop_only_engines_and_rejects_web_engine() {
        let backend = Arc::new(InMemoryAutostartBackend::new());
        let cfg = AutostartConfig::new("Draki", sample_abs_path()).unwrap();
        let plugin = AutostartPlugin::with_backend(cfg, backend);

        assert_eq!(plugin.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(plugin.supported_engines(), DESKTOP_ENGINES);
        let meta = plugin.metadata();
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));
        assert!(!meta.supports_target(TargetPlatform::Wasm));
    }

    fn assert_status_event(cmd: AppCommand, expected_app: &str, expected_enabled: bool) {
        match cmd {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_STATUS);
                let status: AutostartStatus =
                    serde_json::from_str(&payload).expect("valid AutostartStatus JSON");
                assert_eq!(status.app_name, expected_app);
                assert_eq!(status.enabled, expected_enabled);
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
    }

    fn assert_result_event(cmd: AppCommand, expected_kind: &str, expected_enabled: bool) {
        match cmd {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, expected_kind);
                assert!(draki_runtime::is_plugin_result_kind(&kind));
                assert_eq!(payload, if expected_enabled { "true" } else { "false" });
            }
            other => panic!("expected PluginEvent result, got {other:?}"),
        }
    }

    #[test]
    fn mock_io_routes_default_constructor_with_all_targets_and_monotonic_journal() {
        let hub = Arc::new(MockIoHub::new());
        let _guard = draki_runtime::mock_io::install_scoped(Arc::clone(&hub));

        let cfg = AutostartConfig::new("MockDraki", sample_abs_path()).unwrap();
        let plugin = AutostartPlugin::new(cfg);
        assert_eq!(plugin.supported_targets(), ALL_TARGETS);
        assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

        let mut host = AppLifecycle::with_target_and_capacity(
            "MockAuto",
            "dev.draki.mockauto",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin)
            .expect("mock autostart must register on ALL_TARGETS");
        host.boot().expect("boot mock autostart");

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_QUERY,
            "",
        )));
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "MockDraki",
            false,
        );
        assert_result_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            EVENT_QUERY_RESULT,
            false,
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_ENABLE,
            "",
        )));
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "MockDraki",
            true,
        );
        assert_result_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            EVENT_ENABLE_RESULT,
            true,
        );
        assert!(hub.autostart_snapshot().enabled);

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_DISABLE,
            "",
        )));
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "MockDraki",
            false,
        );
        assert_result_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            EVENT_DISABLE_RESULT,
            false,
        );
        assert!(!hub.autostart_snapshot().enabled);

        let journal = hub.journal();
        assert_eq!(journal.len(), 3);
        let seqs: Vec<u64> = journal.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3]);
        assert_eq!(journal[0].plugin, "autostart");
        assert_eq!(journal[0].op, "is_enabled");
        assert_eq!(journal[1].op, "enable");
        assert_eq!(journal[2].op, "disable");
    }

    #[test]
    fn on_event_and_stalled_on_boot_do_not_stall_ui_thread() {
        struct GatedAutostartBackend {
            entered_tx: std::sync::mpsc::SyncSender<()>,
            release_rx: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
            state: AtomicBool,
        }

        impl AutostartBackend for GatedAutostartBackend {
            fn enable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
                let _ = self.entered_tx.send(());
                let _ = draki_runtime::lock_or_recover(&self.release_rx).recv();
                self.state.store(true, Ordering::SeqCst);
                Ok(())
            }

            fn disable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
                self.state.store(false, Ordering::SeqCst);
                Ok(())
            }

            fn is_enabled(&self, _config: &AutostartConfig) -> Result<bool, AutostartError> {
                Ok(self.state.load(Ordering::SeqCst))
            }
        }

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(2);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(2);
        let backend = Arc::new(GatedAutostartBackend {
            entered_tx,
            release_rx: std::sync::Mutex::new(release_rx),
            state: AtomicBool::new(false),
        });

        let config = AutostartConfig::new("DrakiOffload", sample_abs_path()).unwrap();
        let plugin = AutostartPlugin::with_backend(config, Arc::clone(&backend))
            .with_desired_on_boot(true)
            .with_boot_reconcile_timeout(std::time::Duration::from_millis(25));

        let mut host = AppLifecycle::with_target_and_capacity(
            "AutostartOffload",
            "dev.draki.autostart.offload",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();

        let boot_start = std::time::Instant::now();
        host.boot()
            .expect("stalled backend must not fail or hang UI boot");
        assert!(boot_start.elapsed() < std::time::Duration::from_millis(500));
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker entered boot enable");
        release_tx.send(()).unwrap();
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "DrakiOffload",
            true,
        );

        // Now reset state=false and test non-blocking on_event("enable").
        backend.state.store(false, Ordering::SeqCst);
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_ENABLE,
            "",
        )));
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker entered on_event enable without stalling caller");
        assert!(rx.try_recv().is_err());

        release_tx.send(()).unwrap();
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "DrakiOffload",
            true,
        );
        assert_result_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            EVENT_ENABLE_RESULT,
            true,
        );
        host.shutdown();
    }
}
