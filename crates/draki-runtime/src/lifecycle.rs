//! Application lifecycle host, bounded command handle, and engine-agnostic window config.

use std::any::Any;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use derive_more::Debug as DeriveDebug;
use thiserror::Error;

use crate::plugin::{
    AppCommand, BootContext, ClosePolicy, DrakiPlugin, PluginBundleMetadata, PluginError,
    PluginEvent, PluginMetadata, SystemEvent, SystemEventListener, WindowCommand, WindowHandleRef,
    WindowOpenOptions,
};
use crate::router::Location;
use crate::sync::lock_or_recover;
use crate::target::{EngineKind, TargetPlatform};
use crate::theme::ThemeMessage;

fn panic_payload_message(payload: &(dyn Any + Send)) -> String {
    if let Some(msg) = payload.downcast_ref::<&'static str>() {
        (*msg).to_string()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

/// Bounded command queue capacity preventing unbounded memory growth from noisy producers.
pub const DEFAULT_COMMAND_CAPACITY: usize = 256;

/// Error returned by [`CommandReceiver::try_recv`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CommandTryRecvError {
    #[error("app command queue is empty")]
    Empty,
    #[error("app command channel is disconnected")]
    Disconnected,
}

/// Error returned by [`CommandReceiver::recv_timeout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CommandRecvTimeoutError {
    #[error("timed out waiting for app command")]
    Timeout,
    #[error("app command channel is disconnected")]
    Disconnected,
}

/// Error returned by [`CommandReceiver::recv_async`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CommandRecvError {
    #[error("app command channel is disconnected")]
    Disconnected,
}

/// Encapsulated receiver for host [`AppCommand`] messages emitted via [`AppHandle`].
#[derive(Clone, Debug)]
pub struct CommandReceiver {
    inner: flume::Receiver<AppCommand>,
}

impl CommandReceiver {
    pub fn try_recv(&self) -> Result<AppCommand, CommandTryRecvError> {
        self.inner.try_recv().map_err(|err| match err {
            flume::TryRecvError::Empty => CommandTryRecvError::Empty,
            flume::TryRecvError::Disconnected => CommandTryRecvError::Disconnected,
        })
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<AppCommand, CommandRecvTimeoutError> {
        self.inner.recv_timeout(timeout).map_err(|err| match err {
            flume::RecvTimeoutError::Timeout => CommandRecvTimeoutError::Timeout,
            flume::RecvTimeoutError::Disconnected => CommandRecvTimeoutError::Disconnected,
        })
    }

    pub fn try_iter(&self) -> impl Iterator<Item = AppCommand> + '_ {
        self.inner.try_iter()
    }

    pub async fn recv_async(&self) -> Result<AppCommand, CommandRecvError> {
        self.inner
            .recv_async()
            .await
            .map_err(|_| CommandRecvError::Disconnected)
    }
}

#[derive(DeriveDebug)]
struct AppHandleInner {
    app_name: String,
    app_id: String,
    engine: EngineKind,
    target: TargetPlatform,
    close_policy: AtomicU8,
    #[debug(skip)]
    tx: flume::Sender<AppCommand>,
    next_listener_id: AtomicU64,
    has_listeners: AtomicBool,
    #[debug(skip)]
    listeners: Mutex<Vec<(ListenerId, Arc<dyn SystemEventListener>)>>,
}

/// Opaque id returned by [`AppHandle::add_listener`].
///
/// Pass it to [`AppHandle::remove_listener`] to unsubscribe. Ids are unique for the
/// lifetime of the process-local handle and are not reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ListenerId(u64);

/// Thread-safe handle allowing user hooks, plugins, and background tasks to command the running app.
#[derive(Debug, Clone)]
pub struct AppHandle {
    inner: Arc<AppHandleInner>,
}

impl AppHandle {
    fn new(
        app_name: String,
        app_id: String,
        engine: EngineKind,
        target: TargetPlatform,
        tx: flume::Sender<AppCommand>,
    ) -> Self {
        Self {
            inner: Arc::new(AppHandleInner {
                app_name,
                app_id,
                engine,
                target,
                close_policy: AtomicU8::new(ClosePolicy::QuitOnLastWindow.to_u8()),
                tx,
                next_listener_id: AtomicU64::new(1),
                has_listeners: AtomicBool::new(false),
                listeners: Mutex::new(Vec::new()),
            }),
        }
    }

    pub fn app_name(&self) -> &str {
        &self.inner.app_name
    }

    pub fn app_id(&self) -> &str {
        &self.inner.app_id
    }

    pub fn engine(&self) -> EngineKind {
        self.inner.engine
    }

    pub fn target(&self) -> TargetPlatform {
        self.inner.target
    }

    /// Returns the active [`ClosePolicy`] controlling whether closing the last window exits.
    pub fn close_policy(&self) -> ClosePolicy {
        ClosePolicy::from_u8(self.inner.close_policy.load(Ordering::Acquire))
    }

    /// Updates the active [`ClosePolicy`] for the running application.
    pub fn set_close_policy(&self, policy: ClosePolicy) {
        self.inner
            .close_policy
            .store(policy.to_u8(), Ordering::Release);
    }

    /// Registers an observer notified whenever [`AppLifecycle::dispatch_event`] fires.
    ///
    /// The returned [`ListenerId`] can be passed to [`Self::remove_listener`]. Ignoring the
    /// id preserves the historical fire-and-forget behavior. Prefer
    /// [`Self::add_listener_guarded`] when the subscription should end with a scope.
    pub fn add_listener(&self, listener: Arc<dyn SystemEventListener>) -> ListenerId {
        let id = ListenerId(self.inner.next_listener_id.fetch_add(1, Ordering::Relaxed));
        let mut guard = lock_or_recover(&self.inner.listeners);
        guard.push((id, listener));
        self.inner.has_listeners.store(true, Ordering::Release);
        id
    }

    /// Removes a previously registered listener. Returns `true` when an entry was removed.
    pub fn remove_listener(&self, id: ListenerId) -> bool {
        let mut guard = lock_or_recover(&self.inner.listeners);
        let before = guard.len();
        guard.retain(|(existing, _)| *existing != id);
        self.inner
            .has_listeners
            .store(!guard.is_empty(), Ordering::Release);
        guard.len() != before
    }

    /// Registers a listener that is removed when the returned guard is dropped.
    pub fn add_listener_guarded(&self, listener: Arc<dyn SystemEventListener>) -> ListenerGuard {
        ListenerGuard {
            handle: self.clone(),
            id: self.add_listener(listener),
            active: true,
        }
    }

    /// Enqueues a command on the bounded host channel without blocking.
    pub fn send(&self, command: AppCommand) -> Result<(), PluginError> {
        self.inner.tx.try_send(command).map_err(|err| match err {
            flume::TrySendError::Full(_) => PluginError::CommandQueueFull,
            flume::TrySendError::Disconnected(_) => PluginError::CommandChannelClosed,
        })
    }

    /// Pushes a route navigation command.
    pub fn navigate(&self, url: &str) -> Result<(), PluginError> {
        self.send(AppCommand::Navigate(Location::parse(url)))
    }

    /// Replaces the current route without adding a history entry.
    pub fn replace_route(&self, url: &str) -> Result<(), PluginError> {
        self.send(AppCommand::Replace(Location::parse(url)))
    }

    /// Dispatches a theme update command.
    pub fn set_theme(&self, message: ThemeMessage) -> Result<(), PluginError> {
        self.send(AppCommand::Theme(message))
    }

    /// Dispatches an engine-agnostic window command targeting the primary window.
    pub fn window(&self, command: WindowCommand) -> Result<(), PluginError> {
        self.send(AppCommand::Window(command))
    }

    /// Requests opening a secondary window with the specified [`WindowOpenOptions`].
    pub fn open_window(&self, options: WindowOpenOptions) -> Result<(), PluginError> {
        self.window(WindowCommand::Open(options))
    }

    /// Requests closing the window identified by `label`.
    pub fn close_window(&self, label: impl Into<String>) -> Result<(), PluginError> {
        self.window_for(label, WindowCommand::Close)
    }

    /// Focuses and activates the window identified by `label`.
    pub fn focus_window(&self, label: impl Into<String>) -> Result<(), PluginError> {
        self.window_for(label, WindowCommand::Focus)
    }

    /// Dispatches an engine-agnostic window command targeting the window named `label`.
    pub fn window_for(
        &self,
        label: impl Into<String>,
        command: WindowCommand,
    ) -> Result<(), PluginError> {
        self.window(WindowCommand::for_window(label, command))
    }

    /// Navigates the router of the window identified by `label` to `url`.
    pub fn navigate_window(&self, label: impl Into<String>, url: &str) -> Result<(), PluginError> {
        self.window(WindowCommand::NavigateWindow {
            label: label.into(),
            location: Location::parse(url),
        })
    }

    /// Asks the window identified by `window_id` to preview a local file.
    ///
    /// GPUI on macOS presents Quick Look. Other engines and platforms accept the command and no-op.
    pub fn preview_file(
        &self,
        window_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<(), PluginError> {
        self.window_for(window_id, WindowCommand::PreviewFile { path: path.into() })
    }

    /// Dismisses an active native file preview (macOS Quick Look) and restores focus to `window_id`.
    pub fn dismiss_preview_file(&self, window_id: impl Into<String>) -> Result<(), PluginError> {
        self.window_for(window_id, WindowCommand::DismissPreviewFile)
    }

    /// Removes focus from all focused input elements within `window_id`.
    pub fn blur_input(&self, window_id: impl Into<String>) -> Result<(), PluginError> {
        self.window_for(window_id, WindowCommand::BlurInput)
    }

    /// Scrolls the list or scroll container `id` inside `window_id` to `index`.
    pub fn scroll_to_item(
        &self,
        window_id: impl Into<String>,
        id: impl Into<String>,
        index: usize,
    ) -> Result<(), PluginError> {
        self.window_for(
            window_id,
            WindowCommand::ScrollToItem {
                id: id.into(),
                index,
            },
        )
    }

    /// Emits a structured plugin event into the UI loop.
    pub fn emit_plugin_event(
        &self,
        plugin: impl Into<String>,
        kind: impl Into<String>,
        payload: impl Into<String>,
    ) -> Result<(), PluginError> {
        self.send(AppCommand::Plugin(PluginEvent::new(plugin, kind, payload)))
    }

    /// Requests graceful application exit.
    pub fn exit(&self) -> Result<(), PluginError> {
        self.send(AppCommand::Exit)
    }

    fn notify_listeners(&self, event: &SystemEvent) {
        if !self.inner.has_listeners.load(Ordering::Acquire) {
            return;
        }
        let snapshot: Vec<Arc<dyn SystemEventListener>> = {
            let guard = lock_or_recover(&self.inner.listeners);
            if guard.is_empty() {
                return;
            }
            guard
                .iter()
                .map(|(_, listener)| Arc::clone(listener))
                .collect()
        };
        for listener in snapshot {
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| {
                listener.on_system_event(event);
            })) {
                eprintln!(
                    "draki_runtime::lifecycle: SystemEventListener panicked during dispatch: {}",
                    panic_payload_message(panic.as_ref())
                );
            }
        }
    }
}

/// RAII subscription that removes its listener from [`AppHandle`] on drop.
///
/// Call [`ListenerGuard::detach`] to keep the listener registered after the guard is dropped.
#[derive(Debug)]
pub struct ListenerGuard {
    handle: AppHandle,
    id: ListenerId,
    active: bool,
}

impl ListenerGuard {
    pub fn id(&self) -> ListenerId {
        self.id
    }

    /// Keeps the listener registered and returns its id without unsubscribing on drop.
    pub fn detach(mut self) -> ListenerId {
        self.active = false;
        self.id
    }
}

impl Drop for ListenerGuard {
    fn drop(&mut self) {
        if self.active {
            self.handle.remove_listener(self.id);
        }
    }
}

/// Engine-agnostic initial window configuration shared across Iced, GPUI, and WASM builders.
#[derive(Debug, Clone, PartialEq)]
pub struct HostWindowConfig {
    pub title: Option<String>,
    pub width: f32,
    pub height: f32,
    pub min_size: Option<(f32, f32)>,
    pub decorations: bool,
    pub transparent_titlebar: bool,
    pub blurred_background: bool,
    pub resizable: bool,
    pub always_on_top: bool,
}

impl Default for HostWindowConfig {
    fn default() -> Self {
        Self {
            title: None,
            width: 1280.0,
            height: 820.0,
            min_size: None,
            decorations: true,
            transparent_titlebar: false,
            blurred_background: false,
            resizable: true,
            always_on_top: false,
        }
    }
}

type BootHook = Box<dyn FnMut(&BootContext) -> Result<(), PluginError> + Send + 'static>;
type WindowReadyHook =
    Box<dyn FnMut(&BootContext, &WindowHandleRef<'_>) -> Result<(), PluginError> + Send + 'static>;
type EventHook = Box<dyn FnMut(&BootContext, &SystemEvent) + Send + 'static>;
type ShutdownHook = Box<dyn FnMut(&BootContext) + Send + 'static>;

/// Manages plugin registration, user lifecycle hooks, and RAII shutdown for a Draki application.
pub struct AppLifecycle {
    handle: AppHandle,
    rx: flume::Receiver<AppCommand>,
    plugins: Vec<Box<dyn DrakiPlugin>>,
    boot_hooks: Vec<BootHook>,
    window_ready_hooks: Vec<WindowReadyHook>,
    event_hooks: Vec<EventHook>,
    shutdown_hooks: Vec<ShutdownHook>,
    dispatching: bool,
    pending_events: VecDeque<SystemEvent>,
    booted: bool,
    shut_down: bool,
}

impl AppLifecycle {
    /// Creates a new lifecycle host targeting the compile-time [`TargetPlatform::current`].
    pub fn new(app_name: impl Into<String>, app_id: impl Into<String>, engine: EngineKind) -> Self {
        Self::with_target_and_capacity(
            app_name,
            app_id,
            engine,
            TargetPlatform::current(),
            DEFAULT_COMMAND_CAPACITY,
        )
    }

    /// Creates a lifecycle host with an explicit target platform and bounded command queue size.
    pub fn with_target_and_capacity(
        app_name: impl Into<String>,
        app_id: impl Into<String>,
        engine: EngineKind,
        target: TargetPlatform,
        capacity: usize,
    ) -> Self {
        assert!(
            capacity > 0,
            "command queue capacity must be greater than 0"
        );
        let (tx, rx) = flume::bounded(capacity);
        let handle = AppHandle::new(app_name.into(), app_id.into(), engine, target, tx);
        Self {
            handle,
            rx,
            plugins: Vec::new(),
            boot_hooks: Vec::new(),
            window_ready_hooks: Vec::new(),
            event_hooks: Vec::new(),
            shutdown_hooks: Vec::new(),
            dispatching: false,
            pending_events: VecDeque::new(),
            booted: false,
            shut_down: false,
        }
    }

    /// Builder helper configuring the initial [`ClosePolicy`] on this lifecycle host.
    pub fn with_close_policy(self, policy: ClosePolicy) -> Self {
        self.handle.set_close_policy(policy);
        self
    }

    /// Returns the active [`ClosePolicy`] configured on this lifecycle host.
    pub fn close_policy(&self) -> ClosePolicy {
        self.handle.close_policy()
    }

    /// Updates the active [`ClosePolicy`] configured on this lifecycle host.
    pub fn set_close_policy(&mut self, policy: ClosePolicy) -> &mut Self {
        self.handle.set_close_policy(policy);
        self
    }

    pub fn handle(&self) -> AppHandle {
        self.handle.clone()
    }

    pub fn command_receiver(&self) -> CommandReceiver {
        CommandReceiver {
            inner: self.rx.clone(),
        }
    }

    /// Registers a plugin after validating uniqueness, target platform, and engine compatibility.
    pub fn register_plugin<P: DrakiPlugin>(&mut self, plugin: P) -> Result<&mut Self, PluginError> {
        let name = plugin.name();
        if self.plugins.iter().any(|existing| existing.name() == name) {
            return Err(PluginError::DuplicatePlugin { name });
        }
        let target = self.handle.target();
        if !plugin.supported_targets().contains(&target) {
            return Err(PluginError::UnsupportedPlatform {
                plugin: name,
                target,
            });
        }
        let engine = self.handle.engine();
        if !plugin.supported_engines().contains(&engine) {
            return Err(PluginError::UnsupportedEngine {
                plugin: name,
                engine,
            });
        }
        if let Some(policy) = plugin.requested_close_policy() {
            self.handle.set_close_policy(policy);
        }
        self.plugins.push(Box::new(plugin));
        Ok(self)
    }

    /// Registers a plugin, ignoring it if unsupported on the current target platform or engine.
    pub fn register_plugin_if_supported<P: DrakiPlugin>(
        &mut self,
        plugin: P,
    ) -> Result<bool, PluginError> {
        if !plugin.supported_targets().contains(&self.handle.target())
            || !plugin.supported_engines().contains(&self.handle.engine())
        {
            return Ok(false);
        }
        self.register_plugin(plugin)?;
        Ok(true)
    }

    pub fn on_boot<F>(&mut self, hook: F) -> &mut Self
    where
        F: FnMut(&BootContext) -> Result<(), PluginError> + Send + 'static,
    {
        self.boot_hooks.push(Box::new(hook));
        self
    }

    pub fn on_window_ready<F>(&mut self, hook: F) -> &mut Self
    where
        F: FnMut(&BootContext, &WindowHandleRef<'_>) -> Result<(), PluginError> + Send + 'static,
    {
        self.window_ready_hooks.push(Box::new(hook));
        self
    }

    pub fn on_event<F>(&mut self, hook: F) -> &mut Self
    where
        F: FnMut(&BootContext, &SystemEvent) + Send + 'static,
    {
        self.event_hooks.push(Box::new(hook));
        self
    }

    pub fn on_shutdown<F>(&mut self, hook: F) -> &mut Self
    where
        F: FnMut(&BootContext) + Send + 'static,
    {
        self.shutdown_hooks.push(Box::new(hook));
        self
    }

    pub fn add_listener(&mut self, listener: Arc<dyn SystemEventListener>) -> &mut Self {
        self.handle.add_listener(listener);
        self
    }

    /// Returns the list of registered plugin names in registration order.
    pub fn plugin_names(&self) -> Vec<&'static str> {
        self.plugins.iter().map(|p| p.name()).collect()
    }

    /// Returns static metadata snapshots for all registered plugins in registration order.
    pub fn plugin_metadata(&self) -> Vec<PluginMetadata> {
        self.plugins.iter().map(|p| p.metadata()).collect()
    }

    /// Aggregates packaging metadata from every registered plugin.
    pub fn merged_bundle_metadata(&self) -> PluginBundleMetadata {
        let mut merged = PluginBundleMetadata::default();
        for plugin in &self.plugins {
            merged.merge_from(plugin.bundle_metadata());
        }
        merged
    }

    /// Runs main-thread boot hooks for all plugins and user callbacks (idempotent).
    /// Rolls back already-booted plugins in reverse order if any plugin fails to boot.
    pub fn boot(&mut self) -> Result<(), PluginError> {
        if self.shut_down {
            return Err(PluginError::OperationFailed {
                plugin: "lifecycle",
                message: "cannot boot AppLifecycle after shutdown".to_string(),
            });
        }
        if self.booted {
            return Ok(());
        }
        let ctx = BootContext::new(self.handle.clone());
        for idx in 0..self.plugins.len() {
            let name = self.plugins[idx].name();
            let boot_res = match catch_unwind(AssertUnwindSafe(|| self.plugins[idx].on_boot(&ctx)))
            {
                Ok(res) => res,
                Err(panic) => Err(PluginError::InitFailed {
                    plugin: name,
                    message: format!(
                        "plugin `{name}` panicked during on_boot: {}",
                        panic_payload_message(panic.as_ref())
                    ),
                }),
            };
            if let Err(err) = boot_res {
                for prev in self.plugins[..idx].iter_mut().rev() {
                    let prev_name = prev.name();
                    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| prev.on_shutdown(&ctx))) {
                        eprintln!(
                            "draki_runtime::lifecycle: plugin `{prev_name}` panicked during boot rollback: {}",
                            panic_payload_message(panic.as_ref())
                        );
                    }
                }
                return Err(err);
            }
        }
        for hook in &mut self.boot_hooks {
            let hook_res = match catch_unwind(AssertUnwindSafe(|| hook(&ctx))) {
                Ok(res) => res,
                Err(panic) => Err(PluginError::InitFailed {
                    plugin: "lifecycle",
                    message: format!(
                        "boot hook panicked: {}",
                        panic_payload_message(panic.as_ref())
                    ),
                }),
            };
            if let Err(err) = hook_res {
                for prev in self.plugins.iter_mut().rev() {
                    let prev_name = prev.name();
                    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| prev.on_shutdown(&ctx))) {
                        eprintln!(
                            "draki_runtime::lifecycle: plugin `{prev_name}` panicked during boot rollback: {}",
                            panic_payload_message(panic.as_ref())
                        );
                    }
                }
                return Err(err);
            }
        }
        self.booted = true;
        self.dispatch_event(&SystemEvent::Booted);
        Ok(())
    }

    /// Notifies plugins and user hooks that a native window handle is ready.
    ///
    /// Returns an error when called before a successful [`Self::boot`] or after
    /// [`Self::shutdown`]. Window-ready hooks are not invoked in those states.
    pub fn notify_window_ready(&mut self, window: &WindowHandleRef<'_>) -> Result<(), PluginError> {
        if self.shut_down {
            return Err(PluginError::OperationFailed {
                plugin: "lifecycle",
                message: "cannot notify window ready after shutdown".to_string(),
            });
        }
        if !self.booted {
            return Err(PluginError::OperationFailed {
                plugin: "lifecycle",
                message: "cannot notify window ready before boot".to_string(),
            });
        }
        let ctx = BootContext::new(self.handle.clone());
        for plugin in &mut self.plugins {
            let name = plugin.name();
            match catch_unwind(AssertUnwindSafe(|| plugin.on_window_ready(&ctx, window))) {
                Ok(Ok(())) => {}
                Ok(Err(err)) => return Err(err),
                Err(panic) => {
                    return Err(PluginError::OperationFailed {
                        plugin: name,
                        message: format!(
                            "plugin `{name}` panicked during on_window_ready: {}",
                            panic_payload_message(panic.as_ref())
                        ),
                    });
                }
            }
        }
        for hook in &mut self.window_ready_hooks {
            match catch_unwind(AssertUnwindSafe(|| hook(&ctx, window))) {
                Ok(Ok(())) => {}
                Ok(Err(err)) => return Err(err),
                Err(panic) => {
                    return Err(PluginError::OperationFailed {
                        plugin: "lifecycle",
                        message: format!(
                            "window_ready hook panicked: {}",
                            panic_payload_message(panic.as_ref())
                        ),
                    });
                }
            }
        }
        self.dispatch_event(&SystemEvent::WindowReady {
            window_id: window.window_id().to_string(),
        });
        Ok(())
    }

    fn dispatch_slices(
        handle: &AppHandle,
        plugins: &mut [Box<dyn DrakiPlugin>],
        event_hooks: &mut [EventHook],
        event: &SystemEvent,
    ) {
        if !plugins.is_empty() || !event_hooks.is_empty() {
            let ctx = BootContext::new(handle.clone());
            for plugin in plugins {
                let name = plugin.name();
                if let Err(panic) = catch_unwind(AssertUnwindSafe(|| {
                    plugin.on_event(&ctx, event);
                })) {
                    eprintln!(
                        "draki_runtime::lifecycle: plugin `{name}` panicked during on_event: {}",
                        panic_payload_message(panic.as_ref())
                    );
                }
            }
            for hook in event_hooks {
                if let Err(panic) = catch_unwind(AssertUnwindSafe(|| {
                    hook(&ctx, event);
                })) {
                    eprintln!(
                        "draki_runtime::lifecycle: event hook panicked during on_event: {}",
                        panic_payload_message(panic.as_ref())
                    );
                }
            }
        }
        handle.notify_listeners(event);
    }

    /// Broadcasts a [`SystemEvent`] to all plugins, user hooks, and registered listeners.
    pub fn dispatch_event(&mut self, event: &SystemEvent) {
        Self::dispatch_slices(
            &self.handle,
            &mut self.plugins,
            &mut self.event_hooks,
            event,
        );
    }

    /// Dispatches `event` on a shared `Mutex<AppLifecycle>` while releasing the mutex guard
    /// during plugin `on_event`, user event hooks, and [`SystemEventListener`] callbacks.
    ///
    /// Re-entrant `dispatch_shared` calls enqueue FIFO without self-deadlocking.
    pub fn dispatch_shared(lifecycle: &Mutex<Self>, event: &SystemEvent) {
        let (handle, mut plugins, mut event_hooks) = {
            let mut guard = lock_or_recover(lifecycle);
            if guard.dispatching {
                guard.pending_events.push_back(event.clone());
                return;
            }
            guard.dispatching = true;
            (
                guard.handle.clone(),
                std::mem::take(&mut guard.plugins),
                std::mem::take(&mut guard.event_hooks),
            )
        };

        Self::dispatch_slices(&handle, &mut plugins, &mut event_hooks, event);

        loop {
            let next_event = {
                let mut guard = lock_or_recover(lifecycle);
                if !guard.plugins.is_empty() {
                    plugins.append(&mut guard.plugins);
                }
                if !guard.event_hooks.is_empty() {
                    event_hooks.append(&mut guard.event_hooks);
                }
                match guard.pending_events.pop_front() {
                    Some(ev) => ev,
                    None => {
                        guard.plugins = plugins;
                        guard.event_hooks = event_hooks;
                        guard.dispatching = false;
                        break;
                    }
                }
            };
            Self::dispatch_slices(&handle, &mut plugins, &mut event_hooks, &next_event);
        }
    }

    /// Executes shutdown hooks in reverse order (idempotent; also triggered on [`Drop`]).
    pub fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        if !self.booted {
            return;
        }
        self.dispatch_event(&SystemEvent::ShuttingDown);
        let ctx = BootContext::new(self.handle.clone());
        for hook in self.shutdown_hooks.iter_mut().rev() {
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| {
                hook(&ctx);
            })) {
                eprintln!(
                    "draki_runtime::lifecycle: shutdown hook panicked: {}",
                    panic_payload_message(panic.as_ref())
                );
            }
        }
        for plugin in self.plugins.iter_mut().rev() {
            let name = plugin.name();
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| {
                plugin.on_shutdown(&ctx);
            })) {
                eprintln!(
                    "draki_runtime::lifecycle: plugin `{name}` panicked during on_shutdown: {}",
                    panic_payload_message(panic.as_ref())
                );
            }
        }
    }
}

impl Drop for AppLifecycle {
    fn drop(&mut self) {
        // Shutdown hooks and plugins can panic. Running them while already unwinding
        // aborts the process, so skip cleanup on the panic path.
        if std::thread::panicking() {
            return;
        }
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::ALL_TARGETS;
    use crate::theme::ThemeMode;
    use std::sync::Mutex;

    struct RecordingPlugin {
        name: &'static str,
        targets: &'static [TargetPlatform],
        fail_boot: bool,
        log: Arc<Mutex<Vec<String>>>,
        meta: PluginBundleMetadata,
    }

    impl DrakiPlugin for RecordingPlugin {
        fn name(&self) -> &'static str {
            self.name
        }

        fn supported_targets(&self) -> &'static [TargetPlatform] {
            self.targets
        }

        fn bundle_metadata(&self) -> PluginBundleMetadata {
            self.meta.clone()
        }

        fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
            lock_or_recover(&self.log).push(format!("boot:{}:{}", self.name, ctx.app_id()));
            if self.fail_boot {
                return Err(PluginError::InitFailed {
                    plugin: self.name,
                    message: "simulated failure".to_string(),
                });
            }
            Ok(())
        }

        fn on_window_ready(
            &mut self,
            _ctx: &BootContext,
            window: &WindowHandleRef<'_>,
        ) -> Result<(), PluginError> {
            lock_or_recover(&self.log).push(format!("window:{}:{}", self.name, window.window_id()));
            Ok(())
        }

        fn on_event(&mut self, _ctx: &BootContext, event: &SystemEvent) {
            if let SystemEvent::RouteChanged { pathname } = event {
                lock_or_recover(&self.log).push(format!("route:{}:{pathname}", self.name));
            }
        }

        fn on_shutdown(&mut self, _ctx: &BootContext) {
            lock_or_recover(&self.log).push(format!("shutdown:{}", self.name));
        }
    }

    struct VecListener(Arc<Mutex<Vec<SystemEvent>>>);

    impl SystemEventListener for VecListener {
        fn on_system_event(&self, event: &SystemEvent) {
            lock_or_recover(&self.0).push(event.clone());
        }
    }

    #[test]
    fn lifecycle_runs_hooks_in_order_and_shuts_down_in_reverse_on_drop() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::new(Mutex::new(Vec::new()));

        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "DrakiMark",
                "dev.draki.mark",
                EngineKind::Iced,
                TargetPlatform::Macos,
                8,
            );
            host.add_listener(Arc::new(VecListener(Arc::clone(&observed))));
            host.register_plugin(RecordingPlugin {
                name: "first",
                targets: ALL_TARGETS,
                fail_boot: false,
                log: Arc::clone(&log),
                meta: PluginBundleMetadata {
                    macos_url_schemes: vec!["draki".to_string()],
                    ..Default::default()
                },
            })
            .unwrap();
            host.register_plugin(RecordingPlugin {
                name: "second",
                targets: ALL_TARGETS,
                fail_boot: false,
                log: Arc::clone(&log),
                meta: PluginBundleMetadata {
                    macos_url_schemes: vec!["draki".to_string(), "drakimark".to_string()],
                    macos_info_plist: vec![(
                        "NSScreenCaptureUsageDescription".to_string(),
                        "Capture screen".to_string(),
                    )],
                    ..Default::default()
                },
            })
            .unwrap();

            let user_log = Arc::clone(&log);
            host.on_boot(move |_ctx| {
                lock_or_recover(&user_log).push("boot:user".to_string());
                Ok(())
            });
            let shutdown_log = Arc::clone(&log);
            host.on_shutdown(move |_ctx| {
                lock_or_recover(&shutdown_log).push("shutdown:user".to_string());
            });

            let meta = host.merged_bundle_metadata();
            assert_eq!(meta.macos_url_schemes, vec!["draki", "drakimark"]);
            assert_eq!(meta.macos_info_plist.len(), 1);

            host.boot().unwrap();
            // Second boot is an idempotent no-op.
            host.boot().unwrap();
            host.notify_window_ready(&WindowHandleRef::headless("main"))
                .unwrap();
            host.dispatch_event(&SystemEvent::RouteChanged {
                pathname: "/settings".to_string(),
            });
            host.dispatch_event(&SystemEvent::ThemeChanged(ThemeMode::Dark));
        }

        let entries = lock_or_recover(&log).clone();
        assert_eq!(
            entries,
            vec![
                "boot:first:dev.draki.mark",
                "boot:second:dev.draki.mark",
                "boot:user",
                "window:first:main",
                "window:second:main",
                "route:first:/settings",
                "route:second:/settings",
                "shutdown:user",
                "shutdown:second",
                "shutdown:first",
            ]
        );

        let events = lock_or_recover(&observed).clone();
        assert!(events.contains(&SystemEvent::Booted));
        assert!(events.contains(&SystemEvent::WindowReady {
            window_id: "main".to_string()
        }));
        assert!(events.contains(&SystemEvent::ShuttingDown));
    }

    #[test]
    fn lifecycle_rolls_back_earlier_plugins_when_later_plugin_boot_fails() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut host = AppLifecycle::with_target_and_capacity(
            "App",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            4,
        );
        host.register_plugin(RecordingPlugin {
            name: "alpha",
            targets: ALL_TARGETS,
            fail_boot: false,
            log: Arc::clone(&log),
            meta: PluginBundleMetadata::default(),
        })
        .unwrap();
        host.register_plugin(RecordingPlugin {
            name: "beta",
            targets: ALL_TARGETS,
            fail_boot: true,
            log: Arc::clone(&log),
            meta: PluginBundleMetadata::default(),
        })
        .unwrap();

        let err = host.boot().expect_err("beta boot failure must propagate");
        assert!(matches!(
            err,
            PluginError::InitFailed { plugin: "beta", .. }
        ));
        host.shutdown();
        drop(host);
        assert_eq!(
            *lock_or_recover(&log),
            vec![
                "boot:alpha:dev.draki.app",
                "boot:beta:dev.draki.app",
                "shutdown:alpha",
            ]
        );
    }

    #[test]
    fn lifecycle_rolls_back_plugins_when_user_boot_hook_fails_and_rejects_boot_after_shutdown() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut host = AppLifecycle::with_target_and_capacity(
            "App",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            4,
        );
        host.register_plugin(RecordingPlugin {
            name: "alpha",
            targets: ALL_TARGETS,
            fail_boot: false,
            log: Arc::clone(&log),
            meta: PluginBundleMetadata::default(),
        })
        .unwrap();
        host.on_boot(|_ctx| {
            Err(PluginError::InitFailed {
                plugin: "user",
                message: "config missing".to_string(),
            })
        });

        let err = host
            .boot()
            .expect_err("user boot failure must roll back plugins");
        assert!(matches!(
            err,
            PluginError::InitFailed { plugin: "user", .. }
        ));
        assert_eq!(
            *lock_or_recover(&log),
            vec!["boot:alpha:dev.draki.app", "shutdown:alpha"]
        );

        let mut stopped = AppLifecycle::with_target_and_capacity(
            "Stopped",
            "dev.draki.stopped",
            EngineKind::Iced,
            TargetPlatform::Macos,
            2,
        );
        stopped.shutdown();
        let after = stopped
            .boot()
            .expect_err("boot after shutdown must be rejected");
        assert!(matches!(
            after,
            PluginError::OperationFailed {
                plugin: "lifecycle",
                ..
            }
        ));
    }

    #[test]
    fn rejects_duplicate_and_unsupported_platform_plugins_and_enforces_queue_bound() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut host = AppLifecycle::with_target_and_capacity(
            "WebApp",
            "dev.draki.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            2,
        );

        let desktop_only = RecordingPlugin {
            name: "tray",
            targets: crate::target::DESKTOP_TARGETS,
            fail_boot: false,
            log: Arc::clone(&log),
            meta: PluginBundleMetadata::default(),
        };
        let err = host
            .register_plugin(desktop_only)
            .err()
            .expect("desktop plugin must fail on wasm");
        assert!(matches!(
            err,
            PluginError::UnsupportedPlatform {
                plugin: "tray",
                target: TargetPlatform::Wasm
            }
        ));

        let skipped = host
            .register_plugin_if_supported(RecordingPlugin {
                name: "tray",
                targets: crate::target::DESKTOP_TARGETS,
                fail_boot: false,
                log: Arc::clone(&log),
                meta: PluginBundleMetadata::default(),
            })
            .unwrap();
        assert!(!skipped);

        host.register_plugin(RecordingPlugin {
            name: "clipboard",
            targets: ALL_TARGETS,
            fail_boot: false,
            log: Arc::clone(&log),
            meta: PluginBundleMetadata::default(),
        })
        .unwrap();
        let dup = host
            .register_plugin(RecordingPlugin {
                name: "clipboard",
                targets: ALL_TARGETS,
                fail_boot: false,
                log: Arc::clone(&log),
                meta: PluginBundleMetadata::default(),
            })
            .err()
            .expect("duplicate plugin must be rejected");
        assert!(matches!(
            dup,
            PluginError::DuplicatePlugin { name: "clipboard" }
        ));

        let handle = host.handle();
        let rx = host.command_receiver();
        handle.navigate("/one").unwrap();
        handle
            .emit_plugin_event("clipboard", "changed", "hi")
            .unwrap();
        let full = handle
            .navigate("/three")
            .expect_err("bounded queue must report full at capacity 2");
        assert!(matches!(full, PluginError::CommandQueueFull));

        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Navigate(Location::parse("/one"))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Plugin(PluginEvent::new("clipboard", "changed", "hi"))
        );
        drop(rx);
        drop(host);
        let closed = handle
            .navigate("/after-close")
            .expect_err("closed command channel must report CommandChannelClosed");
        assert!(matches!(closed, PluginError::CommandChannelClosed));
    }

    #[test]
    fn multi_window_commands_options_and_events_roundtrip_cleanly() {
        use crate::plugin::{PRIMARY_WINDOW_LABEL, WindowOpenOptions};

        assert_eq!(PRIMARY_WINDOW_LABEL, "main");

        let opts = WindowOpenOptions::new("inspector")
            .route("/settings?tab=theme")
            .title("Inspector")
            .size(720.0, 480.0)
            .position(120.0, 80.0)
            .min_size(400.0, 300.0)
            .decorations(false)
            .resizable(false)
            .always_on_top(true)
            .transparent_titlebar(true)
            .blurred_background(true)
            .exclude_from_switcher(true)
            .focus_if_exists(true);

        let json = serde_json::to_string(&opts).expect("serialize WindowOpenOptions");
        assert!(json.contains("\"alwaysOnTop\":true"));
        assert!(json.contains("\"excludeFromSwitcher\":true"));
        assert!(json.contains("\"focusIfExists\":true"));
        assert!(json.contains("\"transparentTitlebar\":true"));
        assert_eq!(
            serde_json::from_str::<WindowOpenOptions>(&json).expect("deserialize full options"),
            opts
        );

        let host_cfg = opts.to_host_window_config();
        assert_eq!(host_cfg.title.as_deref(), Some("Inspector"));
        assert_eq!(host_cfg.width, 720.0);
        assert_eq!(host_cfg.height, 480.0);
        assert_eq!(host_cfg.min_size, Some((400.0, 300.0)));
        assert!(!host_cfg.decorations);
        assert!(!host_cfg.resizable);
        assert!(host_cfg.always_on_top);
        assert!(host_cfg.transparent_titlebar);
        assert!(host_cfg.blurred_background);

        let from_partial: WindowOpenOptions =
            serde_json::from_str(r#"{"label":"preview"}"#).expect("deserialize minimal JSON");
        assert_eq!(from_partial, WindowOpenOptions::new("preview"));
        assert!(!from_partial.exclude_from_switcher);

        let observed = Arc::new(Mutex::new(Vec::new()));
        let mut host = AppLifecycle::with_target_and_capacity(
            "MultiApp",
            "dev.draki.multi",
            EngineKind::Iced,
            TargetPlatform::Linux,
            16,
        );
        host.add_listener(Arc::new(VecListener(Arc::clone(&observed))));
        let handle = host.handle();
        let rx = host.command_receiver();

        handle.open_window(opts.clone()).unwrap();
        handle.focus_window("inspector").unwrap();
        handle.close_window("inspector").unwrap();
        handle
            .window_for("inspector", WindowCommand::SetTitle("Renamed".to_string()))
            .unwrap();
        handle.navigate_window("inspector", "/about").unwrap();

        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Open(opts))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Target {
                label: "inspector".to_string(),
                command: Box::new(WindowCommand::Focus),
            })
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Target {
                label: "inspector".to_string(),
                command: Box::new(WindowCommand::Close),
            })
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Target {
                label: "inspector".to_string(),
                command: Box::new(WindowCommand::SetTitle("Renamed".to_string())),
            })
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::NavigateWindow {
                label: "inspector".to_string(),
                location: Location::parse("/about"),
            })
        );
        handle
            .preview_file("inspector", "/tmp/note.png")
            .expect("preview_file enqueues");
        handle
            .dismiss_preview_file("inspector")
            .expect("dismiss_preview_file enqueues");
        handle.blur_input("inspector").expect("blur_input enqueues");
        handle
            .scroll_to_item("inspector", "results", 7)
            .expect("scroll_to_item enqueues");
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Target {
                label: "inspector".to_string(),
                command: Box::new(WindowCommand::PreviewFile {
                    path: "/tmp/note.png".to_string(),
                }),
            })
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Target {
                label: "inspector".to_string(),
                command: Box::new(WindowCommand::DismissPreviewFile),
            })
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Target {
                label: "inspector".to_string(),
                command: Box::new(WindowCommand::BlurInput),
            })
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            AppCommand::Window(WindowCommand::Target {
                label: "inspector".to_string(),
                command: Box::new(WindowCommand::ScrollToItem {
                    id: "results".to_string(),
                    index: 7,
                }),
            })
        );
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

        host.dispatch_event(&SystemEvent::WindowFocused {
            window_id: "inspector".to_string(),
        });
        host.dispatch_event(&SystemEvent::WindowBlurred {
            window_id: "inspector".to_string(),
        });
        host.dispatch_event(&SystemEvent::PreviewClosed {
            window_label: Some("inspector".to_string()),
        });
        host.dispatch_event(&SystemEvent::WindowClosed {
            window_id: "inspector".to_string(),
        });
        let events = lock_or_recover(&observed);
        assert_eq!(
            *events,
            vec![
                SystemEvent::WindowFocused {
                    window_id: "inspector".to_string(),
                },
                SystemEvent::WindowBlurred {
                    window_id: "inspector".to_string(),
                },
                SystemEvent::PreviewClosed {
                    window_label: Some("inspector".to_string()),
                },
                SystemEvent::WindowClosed {
                    window_id: "inspector".to_string(),
                },
            ]
        );
    }

    #[test]
    fn validates_plugin_supported_engines_and_exposes_plugin_metadata() {
        use crate::target::GUI_ENGINES;

        struct EngineScopedPlugin {
            name: &'static str,
            targets: &'static [TargetPlatform],
            engines: &'static [EngineKind],
        }

        impl DrakiPlugin for EngineScopedPlugin {
            fn name(&self) -> &'static str {
                self.name
            }

            fn supported_targets(&self) -> &'static [TargetPlatform] {
                self.targets
            }

            fn supported_engines(&self) -> &'static [EngineKind] {
                self.engines
            }
        }

        let mut gpui_host = AppLifecycle::with_target_and_capacity(
            "WasmApp",
            "dev.draki.wasm",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            4,
        );

        let iced_only = EngineScopedPlugin {
            name: "iced-engine-only",
            targets: ALL_TARGETS,
            engines: &[EngineKind::Iced],
        };
        let iced_meta = iced_only.metadata();
        assert!(iced_meta.supports_engine(EngineKind::Iced));
        assert!(!iced_meta.supports_engine(EngineKind::Gpui));
        let err = gpui_host
            .register_plugin(iced_only)
            .err()
            .expect("iced-only engine plugin must fail on gpui engine");
        assert!(matches!(
            err,
            PluginError::UnsupportedEngine {
                plugin: "iced-engine-only",
                engine: EngineKind::Gpui,
            }
        ));

        let skipped = gpui_host
            .register_plugin_if_supported(EngineScopedPlugin {
                name: "iced-engine-only",
                targets: ALL_TARGETS,
                engines: &[EngineKind::Iced],
            })
            .unwrap();
        assert!(!skipped);

        let accepted = gpui_host
            .register_plugin_if_supported(EngineScopedPlugin {
                name: "gui-plugin",
                targets: ALL_TARGETS,
                engines: GUI_ENGINES,
            })
            .unwrap();
        assert!(accepted);

        let metadata = gpui_host.plugin_metadata();
        assert_eq!(metadata.len(), 1);
        assert_eq!(metadata[0].name, "gui-plugin");
        assert!(metadata[0].supports_engine(EngineKind::Iced));
        assert!(metadata[0].supports_engine(EngineKind::Gpui));
        assert!(metadata[0].supports_target(TargetPlatform::Wasm));
    }

    #[test]
    fn listeners_can_be_removed_and_guards_unsubscribe_on_drop() {
        let mut host = AppLifecycle::with_target_and_capacity(
            "Listen",
            "dev.draki.listen",
            EngineKind::Iced,
            TargetPlatform::Macos,
            4,
        );
        let observed = Arc::new(Mutex::new(Vec::new()));
        let id = host
            .handle()
            .add_listener(Arc::new(VecListener(Arc::clone(&observed))));
        let guarded_events = Arc::new(Mutex::new(Vec::new()));
        let guard = host
            .handle()
            .add_listener_guarded(Arc::new(VecListener(Arc::clone(&guarded_events))));
        host.boot().unwrap();
        assert_eq!(observed.lock().expect("events").len(), 1);
        assert_eq!(guarded_events.lock().expect("events").len(), 1);

        assert!(host.handle().remove_listener(id));
        assert!(!host.handle().remove_listener(id));
        drop(guard);
        host.dispatch_event(&SystemEvent::CloseRequested);
        assert_eq!(
            observed.lock().expect("events").len(),
            1,
            "removed listener must not observe later events"
        );
        assert_eq!(
            guarded_events.lock().expect("events").len(),
            1,
            "dropped guard must unsubscribe"
        );

        let kept = Arc::new(Mutex::new(Vec::new()));
        let kept_id = host
            .handle()
            .add_listener_guarded(Arc::new(VecListener(Arc::clone(&kept))))
            .detach();
        host.dispatch_event(&SystemEvent::CloseRequested);
        assert_eq!(kept.lock().expect("events").len(), 1);
        assert!(host.handle().remove_listener(kept_id));
    }

    #[test]
    fn notify_window_ready_rejects_calls_before_boot_and_after_shutdown() {
        let mut host = AppLifecycle::with_target_and_capacity(
            "Ready",
            "dev.draki.ready",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            4,
        );
        let before = host
            .notify_window_ready(&WindowHandleRef::headless("main"))
            .expect_err("window ready before boot must fail");
        assert!(matches!(
            before,
            PluginError::OperationFailed {
                plugin: "lifecycle",
                ..
            }
        ));
        assert!(before.to_string().contains("before boot"));

        host.boot().unwrap();
        host.notify_window_ready(&WindowHandleRef::headless("main"))
            .expect("window ready after boot");
        host.shutdown();
        let after = host
            .notify_window_ready(&WindowHandleRef::headless("main"))
            .expect_err("window ready after shutdown must fail");
        assert!(matches!(
            after,
            PluginError::OperationFailed {
                plugin: "lifecycle",
                ..
            }
        ));
        assert!(after.to_string().contains("after shutdown"));
    }

    #[test]
    fn panic_isolation_catches_panicking_plugins_hooks_and_listeners_without_aborting() {
        struct PanickingPlugin {
            name: &'static str,
            panic_on_boot: bool,
            panic_on_event: bool,
            panic_on_shutdown: bool,
        }

        impl DrakiPlugin for PanickingPlugin {
            fn name(&self) -> &'static str {
                self.name
            }

            fn supported_targets(&self) -> &'static [TargetPlatform] {
                ALL_TARGETS
            }

            fn on_boot(&mut self, _ctx: &BootContext) -> Result<(), PluginError> {
                if self.panic_on_boot {
                    panic!("boom in on_boot");
                }
                Ok(())
            }

            fn on_event(&mut self, _ctx: &BootContext, event: &SystemEvent) {
                if self.panic_on_event && matches!(event, SystemEvent::CloseRequested) {
                    panic!("boom in on_event");
                }
            }

            fn on_shutdown(&mut self, _ctx: &BootContext) {
                if self.panic_on_shutdown {
                    panic!("boom in on_shutdown");
                }
            }
        }

        struct PanickingListener;
        impl SystemEventListener for PanickingListener {
            fn on_system_event(&self, event: &SystemEvent) {
                if matches!(event, SystemEvent::CloseRequested) {
                    panic!("boom in SystemEventListener");
                }
            }
        }

        // 1. Panicking on_boot converts to InitFailed and rolls back prior plugins cleanly.
        let boot_log = Arc::new(Mutex::new(Vec::new()));
        let mut boot_host = AppLifecycle::with_target_and_capacity(
            "PanicBoot",
            "dev.draki.panic.boot",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            8,
        );
        boot_host
            .register_plugin(RecordingPlugin {
                name: "survivor-before",
                targets: ALL_TARGETS,
                fail_boot: false,
                log: Arc::clone(&boot_log),
                meta: PluginBundleMetadata::default(),
            })
            .unwrap();
        boot_host
            .register_plugin(PanickingPlugin {
                name: "bad-boot",
                panic_on_boot: true,
                panic_on_event: false,
                panic_on_shutdown: false,
            })
            .unwrap();

        let boot_err = boot_host
            .boot()
            .expect_err("panicking on_boot must return InitFailed");
        assert!(matches!(
            boot_err,
            PluginError::InitFailed {
                plugin: "bad-boot",
                ref message
            } if message.contains("boom in on_boot")
        ));
        assert_eq!(
            *lock_or_recover(&boot_log),
            vec![
                "boot:survivor-before:dev.draki.panic.boot",
                "shutdown:survivor-before",
            ]
        );

        // 2. Panicking on_event, event_hook, listener, and on_shutdown never abort or skip peers.
        let survivor_log = Arc::new(Mutex::new(Vec::new()));
        let listener_events = Arc::new(Mutex::new(Vec::new()));
        let mut host = AppLifecycle::with_target_and_capacity(
            "PanicDispatch",
            "dev.draki.panic.dispatch",
            EngineKind::Iced,
            TargetPlatform::Linux,
            8,
        );
        host.register_plugin(PanickingPlugin {
            name: "flaky",
            panic_on_boot: false,
            panic_on_event: true,
            panic_on_shutdown: true,
        })
        .unwrap();
        host.register_plugin(RecordingPlugin {
            name: "healthy",
            targets: ALL_TARGETS,
            fail_boot: false,
            log: Arc::clone(&survivor_log),
            meta: PluginBundleMetadata::default(),
        })
        .unwrap();
        host.on_event(|_ctx, ev| {
            if matches!(ev, SystemEvent::CloseRequested) {
                panic!("boom in user event hook");
            }
        });
        host.add_listener(Arc::new(PanickingListener));
        host.add_listener(Arc::new(VecListener(Arc::clone(&listener_events))));

        host.boot().expect("boot succeeds");
        host.dispatch_event(&SystemEvent::CloseRequested);
        host.dispatch_event(&SystemEvent::RouteChanged {
            pathname: "/still-alive".to_string(),
        });
        host.shutdown();

        let recorded = lock_or_recover(&survivor_log).clone();
        assert!(recorded.contains(&"route:healthy:/still-alive".to_string()));
        assert!(recorded.contains(&"shutdown:healthy".to_string()));
        assert!(
            lock_or_recover(&listener_events).contains(&SystemEvent::CloseRequested),
            "subsequent listener must still receive CloseRequested after earlier listener panic"
        );
    }

    #[test]
    fn app_handle_recovers_from_poisoned_listeners_mutex_and_shared_dispatch_is_reentrant() {
        let host = Arc::new(Mutex::new(AppLifecycle::with_target_and_capacity(
            "SharedHost",
            "dev.draki.shared",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        )));

        // Poison the internal listeners mutex directly and verify add/notify/remove still succeed.
        let handle = lock_or_recover(&host).handle();
        let handle_for_poison = handle.clone();
        let join = std::thread::spawn(move || {
            let _guard = handle_for_poison.inner.listeners.lock().unwrap();
            panic!("poison listeners mutex");
        });
        assert!(join.join().is_err());
        assert!(handle.inner.listeners.is_poisoned());

        let observed = Arc::new(Mutex::new(Vec::new()));
        let listener_id = handle.add_listener(Arc::new(VecListener(Arc::clone(&observed))));

        // Register an event hook that re-enters `AppLifecycle::dispatch_shared` and inspects `host`.
        let host_in_hook = Arc::clone(&host);
        lock_or_recover(&host).on_event(move |_ctx, ev| {
            if matches!(ev, SystemEvent::CloseRequested) {
                // Locking `host` inside `dispatch_shared` must NOT self-deadlock!
                assert_eq!(
                    lock_or_recover(&host_in_hook).close_policy(),
                    ClosePolicy::QuitOnLastWindow
                );
                AppLifecycle::dispatch_shared(
                    &host_in_hook,
                    &SystemEvent::RouteChanged {
                        pathname: "/reentrant".to_string(),
                    },
                );
            }
        });

        lock_or_recover(&host).boot().expect("boot");
        AppLifecycle::dispatch_shared(&host, &SystemEvent::CloseRequested);

        let seen = lock_or_recover(&observed).clone();
        assert_eq!(
            seen,
            vec![
                SystemEvent::Booted,
                SystemEvent::CloseRequested,
                SystemEvent::RouteChanged {
                    pathname: "/reentrant".to_string(),
                },
            ]
        );
        assert!(handle.remove_listener(listener_id));
    }

    #[test]
    fn close_policy_defaults_to_quit_and_honors_plugin_or_runtime_overrides() {
        struct BackgroundHostPlugin;

        impl DrakiPlugin for BackgroundHostPlugin {
            fn name(&self) -> &'static str {
                "background-host"
            }

            fn supported_targets(&self) -> &'static [TargetPlatform] {
                ALL_TARGETS
            }

            fn requested_close_policy(&self) -> Option<ClosePolicy> {
                Some(ClosePolicy::KeepRunningOnLastWindow)
            }
        }

        let mut host = AppLifecycle::with_target_and_capacity(
            "PolicyApp",
            "dev.draki.policy",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            4,
        );
        assert_eq!(host.close_policy(), ClosePolicy::QuitOnLastWindow);
        assert!(host.close_policy().quits_on_last_window());
        assert!(!host.close_policy().keeps_running_on_last_window());

        host.register_plugin(BackgroundHostPlugin).unwrap();
        assert_eq!(host.close_policy(), ClosePolicy::KeepRunningOnLastWindow);
        assert!(host.close_policy().keeps_running_on_last_window());
        assert_eq!(
            host.handle().close_policy(),
            ClosePolicy::KeepRunningOnLastWindow
        );

        host.on_boot(|ctx| {
            assert_eq!(ctx.close_policy(), ClosePolicy::KeepRunningOnLastWindow);
            ctx.set_close_policy(ClosePolicy::QuitOnLastWindow);
            Ok(())
        });
        host.boot().unwrap();
        assert_eq!(host.close_policy(), ClosePolicy::QuitOnLastWindow);
    }
}
