#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::ThreadId;

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::sync::lock_or_recover;
use draki_runtime::{ALL_TARGETS, DESKTOP_TARGETS, EngineKind, NATIVE_GUI_ENGINES, TargetPlatform};
#[cfg(not(target_arch = "wasm32"))]
use tray_icon::menu as muda;

use crate::config::{TrayConfig, TrayMenuItem};
use crate::{TrayError, TrayEvent};

/// Owning handle representing an active tray instance; dropping it destroys the tray icon.
pub trait TrayInstance: Send + 'static {
    /// Replaces the active system tray menu at runtime without recreating the tray icon.
    fn set_menu(&mut self, items: &[TrayMenuItem]) -> Result<(), TrayError> {
        let _ = items;
        Ok(())
    }

    /// Replaces or clears the active system tray tooltip at runtime without recreating the icon.
    fn set_tooltip(&mut self, tooltip: Option<&str>) -> Result<(), TrayError> {
        let _ = tooltip;
        Ok(())
    }
}

/// Event stream polled by the background tray pump until `stop_rx` is signaled.
pub trait TrayEventSource: Send + 'static {
    /// Blocks until either a [`TrayEvent`] arrives or `stop_rx` signals shutdown.
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<TrayEvent>;
}

/// Active tray icon handle paired with its event stream.
pub struct CreatedTray {
    pub instance: Box<dyn TrayInstance>,
    pub event_source: Box<dyn TrayEventSource>,
}

/// Platform backend abstraction creating a tray icon and its event stream.
pub trait TrayBackend: Send + Sync {
    fn create(&self, config: &TrayConfig) -> Result<CreatedTray, TrayError>;

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    /// Declares the rendering engines supported by this backend.
    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }
}

/// Bounded-channel event source suitable for tests and custom tray backends.
pub struct ChannelTrayEventSource {
    rx: flume::Receiver<TrayEvent>,
}

impl ChannelTrayEventSource {
    pub fn new(rx: flume::Receiver<TrayEvent>) -> Self {
        Self { rx }
    }
}

impl TrayEventSource for ChannelTrayEventSource {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<TrayEvent> {
        if !matches!(stop_rx.try_recv(), Err(flume::TryRecvError::Empty)) {
            return None;
        }
        flume::Selector::new()
            .recv(stop_rx, |_| None)
            .recv(&self.rx, |res| res.ok())
            .wait()
    }
}

const IN_MEMORY_TRAY_CHANNEL_CAPACITY: usize = 128;

#[derive(Default)]
struct InMemoryTrayState {
    active: bool,
    create_count: usize,
    tooltip: Option<String>,
    menu: Vec<TrayMenuItem>,
    event_tx: Option<flume::Sender<TrayEvent>>,
}

/// Headless in-memory [`TrayBackend`] usable in automated verification and non-GUI environments.
#[derive(Clone, Default)]
pub struct InMemoryTrayBackend {
    state: Arc<Mutex<InMemoryTrayState>>,
}

impl InMemoryTrayBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        lock_or_recover(&self.state).active
    }

    pub fn create_count(&self) -> usize {
        lock_or_recover(&self.state).create_count
    }

    pub fn tooltip(&self) -> Option<String> {
        lock_or_recover(&self.state).tooltip.clone()
    }

    pub fn menu(&self) -> Vec<TrayMenuItem> {
        lock_or_recover(&self.state).menu.clone()
    }

    /// Sends a synthetic [`TrayEvent`] through the active tray event channel.
    pub fn send_event(&self, event: TrayEvent) -> bool {
        let tx = {
            let guard = lock_or_recover(&self.state);
            if !guard.active {
                return false;
            }
            guard.event_tx.clone()
        };
        tx.is_some_and(|sender| sender.try_send(event).is_ok())
    }
}

struct InMemoryTrayInstance {
    state: Arc<Mutex<InMemoryTrayState>>,
}

impl Drop for InMemoryTrayInstance {
    fn drop(&mut self) {
        let mut guard = lock_or_recover(&self.state);
        guard.active = false;
        guard.event_tx = None;
    }
}

impl TrayInstance for InMemoryTrayInstance {
    fn set_menu(&mut self, items: &[TrayMenuItem]) -> Result<(), TrayError> {
        crate::config::validate_menu(items)?;
        let mut guard = lock_or_recover(&self.state);
        guard.menu = items.to_vec();
        Ok(())
    }

    fn set_tooltip(&mut self, tooltip: Option<&str>) -> Result<(), TrayError> {
        let mut guard = lock_or_recover(&self.state);
        guard.tooltip = tooltip.map(ToOwned::to_owned);
        Ok(())
    }
}

impl TrayBackend for InMemoryTrayBackend {
    fn create(&self, config: &TrayConfig) -> Result<CreatedTray, TrayError> {
        config.validate()?;
        let (tx, rx) = flume::bounded(IN_MEMORY_TRAY_CHANNEL_CAPACITY);
        {
            let mut guard = lock_or_recover(&self.state);
            guard.active = true;
            guard.create_count += 1;
            guard.tooltip = config.tooltip.clone();
            guard.menu = config.menu.clone();
            guard.event_tx = Some(tx);
        }
        Ok(CreatedTray {
            instance: Box::new(InMemoryTrayInstance {
                state: Arc::clone(&self.state),
            }),
            event_source: Box::new(ChannelTrayEventSource::new(rx)),
        })
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }
}

/// Deterministic [`TrayBackend`] wrapping [`InMemoryTrayBackend`] and journaling tooltip and
/// menu updates into [`draki_runtime::mock_io::MockIoHub`] without touching OS status bars.
#[derive(Clone)]
pub struct MockIoTrayBackend {
    inner: InMemoryTrayBackend,
    hub: Arc<MockIoHub>,
}

impl MockIoTrayBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self {
            inner: InMemoryTrayBackend::new(),
            hub,
        }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }

    pub fn inner(&self) -> &InMemoryTrayBackend {
        &self.inner
    }
}

struct MockIoTrayInstance {
    inner: Box<dyn TrayInstance>,
    hub: Arc<MockIoHub>,
}

impl TrayInstance for MockIoTrayInstance {
    fn set_menu(&mut self, items: &[TrayMenuItem]) -> Result<(), TrayError> {
        self.inner.set_menu(items)?;
        let spec = serde_json::to_string(items).unwrap_or_else(|_| "[]".to_string());
        self.hub.tray_update_menu(&spec);
        Ok(())
    }

    fn set_tooltip(&mut self, tooltip: Option<&str>) -> Result<(), TrayError> {
        self.inner.set_tooltip(tooltip)?;
        self.hub.tray_set_tooltip(tooltip);
        Ok(())
    }
}

impl TrayBackend for MockIoTrayBackend {
    fn create(&self, config: &TrayConfig) -> Result<CreatedTray, TrayError> {
        let created = self.inner.create(config)?;
        if let Some(tooltip) = config.tooltip.as_deref() {
            self.hub.tray_set_tooltip(Some(tooltip));
        }
        if !config.menu.is_empty() {
            let spec = serde_json::to_string(&config.menu).unwrap_or_else(|_| "[]".to_string());
            self.hub.tray_update_menu(&spec);
        }
        Ok(CreatedTray {
            instance: Box::new(MockIoTrayInstance {
                inner: created.instance,
                hub: Arc::clone(&self.hub),
            }),
            event_source: created.event_source,
        })
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }
}

#[cfg(not(target_arch = "wasm32"))]
const NATIVE_EVENT_CHANNEL_CAPACITY: usize = 128;

#[cfg(not(target_arch = "wasm32"))]
type TrayEventHandlerFn = Arc<dyn Fn(tray_icon::TrayIconEvent) + Send + Sync + 'static>;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct NativeTrayRoutes {
    tray_routes: HashMap<String, Vec<(u64, flume::Sender<TrayEvent>)>>,
    menu_routes: HashMap<String, Vec<(u64, flume::Sender<TrayEvent>)>>,
    tray_handlers: Vec<(u64, TrayEventHandlerFn)>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct NativeTrayRouter {
    routes: Mutex<NativeTrayRoutes>,
    next_handler_id: AtomicU64,
}

#[cfg(not(target_arch = "wasm32"))]
impl NativeTrayRouter {
    fn register(
        &self,
        handle_id: u64,
        tray_id: String,
        menu_item_ids: &HashSet<String>,
        tx: flume::Sender<TrayEvent>,
    ) {
        let mut guard = lock_or_recover(&self.routes);
        guard
            .tray_routes
            .entry(tray_id)
            .or_default()
            .push((handle_id, tx.clone()));
        for item_id in menu_item_ids {
            guard
                .menu_routes
                .entry(item_id.clone())
                .or_default()
                .push((handle_id, tx.clone()));
        }
    }

    fn unregister(&self, handle_id: u64, tray_id: &str, menu_item_ids: &HashSet<String>) {
        let mut guard = lock_or_recover(&self.routes);
        if let Some(entries) = guard.tray_routes.get_mut(tray_id) {
            entries.retain(|(id, _)| *id != handle_id);
            if entries.is_empty() {
                guard.tray_routes.remove(tray_id);
            }
        }
        for item_id in menu_item_ids {
            if let Some(entries) = guard.menu_routes.get_mut(item_id) {
                entries.retain(|(id, _)| *id != handle_id);
                if entries.is_empty() {
                    guard.menu_routes.remove(item_id);
                }
            }
        }
    }

    fn replace_menu_items(
        &self,
        handle_id: u64,
        old_item_ids: &HashSet<String>,
        new_item_ids: &HashSet<String>,
        tx: &flume::Sender<TrayEvent>,
    ) {
        let mut guard = lock_or_recover(&self.routes);
        for item_id in old_item_ids {
            if let Some(entries) = guard.menu_routes.get_mut(item_id) {
                entries.retain(|(id, _)| *id != handle_id);
                if entries.is_empty() {
                    guard.menu_routes.remove(item_id);
                }
            }
        }
        for item_id in new_item_ids {
            guard
                .menu_routes
                .entry(item_id.clone())
                .or_default()
                .push((handle_id, tx.clone()));
        }
    }

    fn add_tray_event_handler(&self, handler: TrayEventHandlerFn) -> u64 {
        let id = self.next_handler_id.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let mut guard = lock_or_recover(&self.routes);
            guard.tray_handlers.push((id, handler));
        }
        id
    }

    fn remove_tray_event_handler(&self, handler_id: u64) {
        let _removed: Vec<TrayEventHandlerFn> = {
            let mut guard = lock_or_recover(&self.routes);
            let mut removed = Vec::new();
            let mut idx = 0;
            while idx < guard.tray_handlers.len() {
                if guard.tray_handlers[idx].0 == handler_id {
                    removed.push(guard.tray_handlers.swap_remove(idx).1);
                } else {
                    idx += 1;
                }
            }
            removed
        };
    }

    fn register_guard(self: &Arc<Self>, handler: TrayEventHandlerFn) -> TrayEventHandlerGuard {
        let handler_id = self.add_tray_event_handler(handler);
        TrayEventHandlerGuard {
            handler_id,
            router: Arc::clone(self),
        }
    }

    fn dispatch_tray_event(&self, event: tray_icon::TrayIconEvent) -> bool {
        let tray_id = event.id().as_ref().to_owned();
        let (targets, handlers) = {
            let guard = lock_or_recover(&self.routes);
            let targets = guard.tray_routes.get(&tray_id).cloned().unwrap_or_default();
            let handlers: Vec<TrayEventHandlerFn> = guard
                .tray_handlers
                .iter()
                .map(|(_, handler)| Arc::clone(handler))
                .collect();
            (targets, handlers)
        };

        let mut handled = false;
        if !targets.is_empty()
            && let Some(mapped) = map_native_tray_event(&tray_id, event.clone())
        {
            for (_, tx) in targets {
                let _ = tx.try_send(mapped.clone());
            }
            handled = true;
        }
        for handler in handlers {
            handler(event.clone());
            handled = true;
        }
        handled
    }

    fn dispatch_menu_event(&self, event: &muda::MenuEvent) -> bool {
        let item_id = event.id().as_ref();
        let targets = {
            let guard = lock_or_recover(&self.routes);
            guard.menu_routes.get(item_id).cloned()
        };
        let Some(targets) = targets else {
            return false;
        };
        let mapped = TrayEvent::MenuItemClicked {
            id: item_id.to_owned(),
        };
        for (_, tx) in targets {
            let _ = tx.try_send(mapped.clone());
        }
        true
    }
}

/// RAII handle that unregisters a fan-out `TrayIconEvent` listener when dropped.
#[cfg(not(target_arch = "wasm32"))]
#[must_use = "dropping the returned guard immediately unregisters the tray event handler"]
pub struct TrayEventHandlerGuard {
    handler_id: u64,
    router: Arc<NativeTrayRouter>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for TrayEventHandlerGuard {
    fn drop(&mut self) {
        self.router.remove_tray_event_handler(self.handler_id);
    }
}

#[cfg(not(target_arch = "wasm32"))]
static NATIVE_TRAY_ROUTER: OnceLock<Arc<NativeTrayRouter>> = OnceLock::new();

#[cfg(not(target_arch = "wasm32"))]
fn native_tray_router() -> &'static Arc<NativeTrayRouter> {
    NATIVE_TRAY_ROUTER.get_or_init(|| {
        let router = Arc::new(NativeTrayRouter::default());
        let tray_router = Arc::clone(&router);
        tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
            tray_router.dispatch_tray_event(event);
        }));

        let menu_router = Arc::clone(&router);
        // Same process-wide lock as the menu plugin. Chain the previous handler so installing
        // the tray router cannot drop menu events (muda keeps only one handler).
        draki_runtime::with_menu_event_handler_lock(|| {
            let previous_menu_handler = muda::MenuEvent::set_event_handler(None);
            muda::MenuEvent::set_event_handler(Some(Arc::new(move |event| {
                if !menu_router.dispatch_menu_event(&event)
                    && let Some(prev) = &previous_menu_handler
                {
                    prev(event);
                }
            })));
        });
        router
    })
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct DeferredDropState {
    owners: HashMap<u64, ThreadId>,
    pending: HashMap<ThreadId, Vec<u64>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct DeferredDropQueue {
    state: Mutex<DeferredDropState>,
}

#[cfg(not(target_arch = "wasm32"))]
impl DeferredDropQueue {
    fn record_owner(&self, handle_id: u64, owner_thread: ThreadId) {
        lock_or_recover(&self.state)
            .owners
            .insert(handle_id, owner_thread);
    }

    fn remove_owner(&self, handle_id: u64) {
        lock_or_recover(&self.state).owners.remove(&handle_id);
    }

    fn enqueue_if_live(&self, owner_thread: ThreadId, handle_id: u64) -> bool {
        let mut guard = lock_or_recover(&self.state);
        if guard.owners.get(&handle_id) != Some(&owner_thread) {
            return false;
        }
        guard.owners.remove(&handle_id);
        guard
            .pending
            .entry(owner_thread)
            .or_default()
            .push(handle_id);
        true
    }

    fn take_for_thread(&self, thread_id: ThreadId) -> Vec<u64> {
        lock_or_recover(&self.state)
            .pending
            .remove(&thread_id)
            .unwrap_or_default()
    }

    fn clear_thread(&self, thread_id: ThreadId) {
        let mut guard = lock_or_recover(&self.state);
        guard.owners.retain(|_, owner| *owner != thread_id);
        guard.pending.remove(&thread_id);
    }
}

#[cfg(not(target_arch = "wasm32"))]
static DEFERRED_TRAY_DROPS: OnceLock<DeferredDropQueue> = OnceLock::new();

#[cfg(not(target_arch = "wasm32"))]
fn deferred_tray_drops() -> &'static DeferredDropQueue {
    DEFERRED_TRAY_DROPS.get_or_init(DeferredDropQueue::default)
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct MainThreadTrayStore {
    trays: HashMap<u64, tray_icon::TrayIcon>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for MainThreadTrayStore {
    fn drop(&mut self) {
        self.trays.clear();
        if let Some(queue) = DEFERRED_TRAY_DROPS.get() {
            queue.clear_thread(std::thread::current().id());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    // `tray_icon::TrayIcon` is !Send because AppKit/GTK/Win32 tray handles are thread-affine.
    // Storing handles on the host main thread keeps `TrayPlugin: Send + 'static` without unsafe Send.
    static MAIN_THREAD_TRAYS: RefCell<MainThreadTrayStore> =
        RefCell::new(MainThreadTrayStore::default());
}

#[cfg(not(target_arch = "wasm32"))]
static NEXT_TRAY_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(not(target_arch = "wasm32"))]
fn drain_deferred_drops_on_current_thread() -> usize {
    let thread_id = std::thread::current().id();
    // Borrow TLS before taking pending ids so a re-entrant drop cannot discard them.
    let removed_trays: Vec<tray_icon::TrayIcon> = MAIN_THREAD_TRAYS
        .try_with(|store| {
            let Ok(mut map) = store.try_borrow_mut() else {
                return Vec::new();
            };
            let pending = deferred_tray_drops().take_for_thread(thread_id);
            pending
                .into_iter()
                .filter_map(|handle_id| map.trays.remove(&handle_id))
                .collect()
        })
        .unwrap_or_default();
    removed_trays.len()
}

/// Owning handle for a native desktop tray icon.
///
/// If dropped on its owning thread, the thread-affine OS tray handle is released immediately;
/// if dropped on a different thread, cleanup is queued safely for the owner thread instead of
/// panicking or leaking silently.
#[cfg(not(target_arch = "wasm32"))]
struct NativeTrayInstance {
    handle_id: u64,
    owner_thread: ThreadId,
    tray_id: String,
    menu_item_ids: HashSet<String>,
    tx: flume::Sender<TrayEvent>,
    router: Arc<NativeTrayRouter>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for NativeTrayInstance {
    fn drop(&mut self) {
        self.router
            .unregister(self.handle_id, &self.tray_id, &self.menu_item_ids);
        if std::thread::current().id() == self.owner_thread {
            deferred_tray_drops().remove_owner(self.handle_id);
            // Move the native tray handle out of TLS before dropping to prevent RefCell re-entrancy.
            let _removed = MAIN_THREAD_TRAYS
                .try_with(|store| {
                    let Ok(mut map) = store.try_borrow_mut() else {
                        return None;
                    };
                    map.trays.remove(&self.handle_id)
                })
                .ok()
                .flatten();
            let _ = drain_deferred_drops_on_current_thread();
        } else {
            let _ = deferred_tray_drops().enqueue_if_live(self.owner_thread, self.handle_id);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl TrayInstance for NativeTrayInstance {
    fn set_menu(&mut self, items: &[TrayMenuItem]) -> Result<(), TrayError> {
        crate::config::validate_menu(items)?;
        if std::thread::current().id() != self.owner_thread {
            return Err(TrayError::BackendInitFailed(
                "tray menu must be updated on the owning main thread".to_string(),
            ));
        }
        let next_menu = (!items.is_empty())
            .then(|| build_muda_menu(items))
            .transpose()?;
        MAIN_THREAD_TRAYS.with(|store| {
            let map = store.try_borrow().map_err(|_| {
                TrayError::BackendInitFailed("native tray store is already borrowed".to_string())
            })?;
            let tray_icon = map.trays.get(&self.handle_id).ok_or_else(|| {
                TrayError::BackendInitFailed(format!(
                    "native tray handle `{}` is no longer active",
                    self.tray_id
                ))
            })?;
            match next_menu {
                Some(menu) => tray_icon.set_menu(Some(Box::new(menu))),
                None => {
                    #[cfg(any(
                        target_os = "linux",
                        target_os = "dragonfly",
                        target_os = "freebsd",
                        target_os = "netbsd",
                        target_os = "openbsd",
                    ))]
                    {
                        tray_icon.set_menu(Some(Box::new(muda::Menu::new())));
                    }
                    #[cfg(not(any(
                        target_os = "linux",
                        target_os = "dragonfly",
                        target_os = "freebsd",
                        target_os = "netbsd",
                        target_os = "openbsd",
                    )))]
                    {
                        tray_icon.set_menu(None);
                    }
                }
            }
            Ok(())
        })?;
        let next_ids = crate::config::collect_menu_item_ids(items);
        self.router
            .replace_menu_items(self.handle_id, &self.menu_item_ids, &next_ids, &self.tx);
        self.menu_item_ids = next_ids;
        Ok(())
    }

    fn set_tooltip(&mut self, tooltip: Option<&str>) -> Result<(), TrayError> {
        if std::thread::current().id() != self.owner_thread {
            return Err(TrayError::BackendInitFailed(
                "tray tooltip must be updated on the owning main thread".to_string(),
            ));
        }
        MAIN_THREAD_TRAYS.with(|store| {
            let map = store.try_borrow().map_err(|_| {
                TrayError::BackendInitFailed("native tray store is already borrowed".to_string())
            })?;
            let tray_icon = map.trays.get(&self.handle_id).ok_or_else(|| {
                TrayError::BackendInitFailed(format!(
                    "native tray handle `{}` is no longer active",
                    self.tray_id
                ))
            })?;
            tray_icon
                .set_tooltip(tooltip)
                .map_err(|err| TrayError::BackendInitFailed(err.to_string()))
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn map_native_tray_event(
    target_id: &str,
    event: tray_icon::TrayIconEvent,
) -> Option<TrayEvent> {
    if event.id().as_ref() != target_id {
        return None;
    }
    match event {
        tray_icon::TrayIconEvent::Click {
            button,
            button_state: tray_icon::MouseButtonState::Up,
            ..
        } => match button {
            tray_icon::MouseButton::Left => Some(TrayEvent::LeftClick),
            tray_icon::MouseButton::Right => Some(TrayEvent::RightClick),
            tray_icon::MouseButton::Middle => None,
        },
        tray_icon::TrayIconEvent::DoubleClick {
            button: tray_icon::MouseButton::Left,
            ..
        } => Some(TrayEvent::DoubleClick),
        _ => None,
    }
}

/// Native desktop tray backend wrapping `tray-icon` (with KSNI on Linux) and `tray_icon::menu`.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeTrayBackend;

#[cfg(not(target_arch = "wasm32"))]
impl NativeTrayBackend {
    pub fn new() -> Self {
        Self
    }

    /// Registers an additional `TrayIconEvent` fan-out handler on the shared native tray router
    /// without overwriting existing handlers. Dropping the returned RAII guard unregisters it.
    pub fn register_event_handler<F>(handler: F) -> TrayEventHandlerGuard
    where
        F: Fn(tray_icon::TrayIconEvent) + Send + Sync + 'static,
    {
        native_tray_router().register_guard(Arc::new(handler))
    }

    /// Releases any tray handles owned by the current thread that were dropped from other threads.
    pub fn drain_deferred_drops() -> usize {
        drain_deferred_drops_on_current_thread()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl TrayBackend for NativeTrayBackend {
    fn create(&self, config: &TrayConfig) -> Result<CreatedTray, TrayError> {
        let _ = drain_deferred_drops_on_current_thread();
        config.validate()?;

        let mut builder = tray_icon::TrayIconBuilder::new()
            .with_id(config.id.clone())
            .with_menu_on_left_click(config.show_menu_on_left_click);

        if let Some(tooltip) = &config.tooltip {
            builder = builder.with_tooltip(tooltip);
        }

        if let Some(icon_data) = &config.icon {
            let icon = tray_icon::Icon::from_rgba(
                icon_data.rgba().to_vec(),
                icon_data.width(),
                icon_data.height(),
            )
            .map_err(|err| TrayError::BackendInitFailed(err.to_string()))?;
            builder = builder.with_icon(icon);
        }

        #[cfg(target_os = "macos")]
        {
            #[allow(deprecated)]
            {
                builder = builder.with_icon_as_template(config.icon_as_template);
            }
        }

        if !config.menu.is_empty() {
            let menu = build_muda_menu(&config.menu)?;
            builder = builder.with_menu(Box::new(menu));
        }

        let tray_icon = builder
            .build()
            .map_err(|err| TrayError::BackendInitFailed(err.to_string()))?;

        let router = Arc::clone(native_tray_router());
        let handle_id = NEXT_TRAY_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let owner_thread = std::thread::current().id();
        let menu_item_ids = config.collect_menu_item_ids();
        let (tx, rx) = flume::bounded(NATIVE_EVENT_CHANNEL_CAPACITY);
        router.register(handle_id, config.id.clone(), &menu_item_ids, tx.clone());
        deferred_tray_drops().record_owner(handle_id, owner_thread);

        MAIN_THREAD_TRAYS.with(|store| {
            store.borrow_mut().trays.insert(handle_id, tray_icon);
        });

        let instance = Box::new(NativeTrayInstance {
            handle_id,
            owner_thread,
            tray_id: config.id.clone(),
            menu_item_ids,
            tx,
            router,
        });
        let event_source = Box::new(ChannelTrayEventSource::new(rx));
        Ok(CreatedTray {
            instance,
            event_source,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn build_muda_menu(items: &[TrayMenuItem]) -> Result<muda::Menu, TrayError> {
    let menu = muda::Menu::new();
    for item in items {
        append_to_menu(&menu, item)?;
    }
    Ok(menu)
}

#[cfg(not(target_arch = "wasm32"))]
fn append_to_menu(menu: &muda::Menu, item: &TrayMenuItem) -> Result<(), TrayError> {
    match item {
        TrayMenuItem::Action { id, label, enabled } => {
            let entry = muda::MenuItem::with_id(id.clone(), label, *enabled, None);
            menu.append(&entry)
                .map_err(|err| TrayError::BackendInitFailed(err.to_string()))
        }
        TrayMenuItem::Separator => {
            let sep = muda::PredefinedMenuItem::separator();
            menu.append(&sep)
                .map_err(|err| TrayError::BackendInitFailed(err.to_string()))
        }
        TrayMenuItem::Submenu { label, items } => {
            let submenu = build_muda_submenu(label, items)?;
            menu.append(&submenu)
                .map_err(|err| TrayError::BackendInitFailed(err.to_string()))
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn build_muda_submenu(label: &str, items: &[TrayMenuItem]) -> Result<muda::Submenu, TrayError> {
    let submenu = muda::Submenu::new(label, true);
    for item in items {
        match item {
            TrayMenuItem::Action { id, label, enabled } => {
                let entry = muda::MenuItem::with_id(id.clone(), label, *enabled, None);
                submenu
                    .append(&entry)
                    .map_err(|err| TrayError::BackendInitFailed(err.to_string()))?;
            }
            TrayMenuItem::Separator => {
                let sep = muda::PredefinedMenuItem::separator();
                submenu
                    .append(&sep)
                    .map_err(|err| TrayError::BackendInitFailed(err.to_string()))?;
            }
            TrayMenuItem::Submenu { label, items } => {
                let nested = build_muda_submenu(label, items)?;
                submenu
                    .append(&nested)
                    .map_err(|err| TrayError::BackendInitFailed(err.to_string()))?;
            }
        }
    }
    Ok(submenu)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tray_icon::dpi::PhysicalPosition;
    use tray_icon::{MouseButton, MouseButtonState, Rect, TrayIconEvent, TrayIconId};

    fn make_click(id: &str, button: MouseButton) -> TrayIconEvent {
        TrayIconEvent::Click {
            id: TrayIconId::new(id),
            position: PhysicalPosition::default(),
            rect: Rect::default(),
            button,
            button_state: MouseButtonState::Up,
            activation_token: None,
        }
    }

    #[test]
    fn native_tray_router_isolates_multiple_trays_preserves_unmatched_menus_and_cleans_up() {
        let router = NativeTrayRouter::default();
        let (tx_a, rx_a) = flume::bounded(8);
        let (tx_b, rx_b) = flume::bounded(8);
        let menu_a = HashSet::from(["open".to_string(), "quit".to_string()]);
        let menu_b = HashSet::from(["sync".to_string()]);

        router.register(1, "tray-a".to_string(), &menu_a, tx_a);
        router.register(2, "tray-b".to_string(), &menu_b, tx_b);

        assert!(router.dispatch_tray_event(make_click("tray-a", MouseButton::Left)));
        assert!(router.dispatch_tray_event(make_click("tray-b", MouseButton::Right)));
        assert!(!router.dispatch_tray_event(make_click("other-tray", MouseButton::Left)));

        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("open"),
        }));
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("sync"),
        }));
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("app-about"),
        }));

        assert_eq!(rx_a.try_recv(), Ok(TrayEvent::LeftClick));
        assert_eq!(
            rx_a.try_recv(),
            Ok(TrayEvent::MenuItemClicked {
                id: "open".to_string()
            })
        );
        assert_eq!(rx_a.try_recv(), Err(flume::TryRecvError::Empty));

        assert_eq!(rx_b.try_recv(), Ok(TrayEvent::RightClick));
        assert_eq!(
            rx_b.try_recv(),
            Ok(TrayEvent::MenuItemClicked {
                id: "sync".to_string()
            })
        );
        assert_eq!(rx_b.try_recv(), Err(flume::TryRecvError::Empty));

        router.unregister(1, "tray-a", &menu_a);
        assert!(!router.dispatch_tray_event(make_click("tray-a", MouseButton::Left)));
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("open"),
        }));
        assert!(router.dispatch_tray_event(make_click("tray-b", MouseButton::Left)));
        assert_eq!(rx_b.try_recv(), Ok(TrayEvent::LeftClick));
    }

    #[test]
    fn tray_event_handler_guards_fan_out_unregister_on_drop_and_drop_outside_router_lock() {
        struct ReentrantDropProbe {
            router: Arc<NativeTrayRouter>,
            drops: Arc<AtomicUsize>,
        }
        impl Drop for ReentrantDropProbe {
            fn drop(&mut self) {
                self.drops.fetch_add(1, Ordering::SeqCst);
                // Re-acquiring the router mutex during handler drop proves removal drops
                // the closure after releasing the lock.
                let _ = self.router.dispatch_menu_event(&muda::MenuEvent {
                    id: muda::MenuId::new("probe"),
                });
            }
        }

        let router = Arc::new(NativeTrayRouter::default());
        let first_hits = Arc::new(AtomicUsize::new(0));
        let second_hits = Arc::new(AtomicUsize::new(0));
        let probe_drops = Arc::new(AtomicUsize::new(0));

        let hits1 = Arc::clone(&first_hits);
        let router_reentrant = Arc::clone(&router);
        let probe = ReentrantDropProbe {
            router: Arc::clone(&router),
            drops: Arc::clone(&probe_drops),
        };
        let guard1 = router.register_guard(Arc::new(move |ev| {
            let _ = &probe;
            hits1.fetch_add(1, Ordering::SeqCst);
            let _ = router_reentrant.dispatch_menu_event(&muda::MenuEvent {
                id: muda::MenuId::new(ev.id().as_ref()),
            });
        }));

        let hits2 = Arc::clone(&second_hits);
        let guard2 = router.register_guard(Arc::new(move |_| {
            hits2.fetch_add(1, Ordering::SeqCst);
        }));

        assert!(router.dispatch_tray_event(make_click("external-tray", MouseButton::Left)));
        assert_eq!(first_hits.load(Ordering::SeqCst), 1);
        assert_eq!(second_hits.load(Ordering::SeqCst), 1);
        assert_eq!(probe_drops.load(Ordering::SeqCst), 0);

        drop(guard1);
        assert_eq!(probe_drops.load(Ordering::SeqCst), 1);
        assert!(router.dispatch_tray_event(make_click("external-tray", MouseButton::Right)));
        assert_eq!(first_hits.load(Ordering::SeqCst), 1);
        assert_eq!(second_hits.load(Ordering::SeqCst), 2);

        drop(guard2);
        assert!(!router.dispatch_tray_event(make_click("external-tray", MouseButton::Left)));
    }

    #[test]
    fn deferred_drop_queue_tracks_live_owners_prevents_dead_thread_leaks_and_drains_once() {
        let queue = DeferredDropQueue::default();
        let owner = std::thread::current().id();
        let other = std::thread::spawn(|| std::thread::current().id())
            .join()
            .expect("spawn helper thread");

        queue.record_owner(1, owner);
        queue.record_owner(2, owner);
        queue.record_owner(3, other);

        // Same-thread removal clears ownership so later cross-thread enqueue is ignored.
        queue.remove_owner(1);
        assert!(!queue.enqueue_if_live(owner, 1));

        // Live cross-thread enqueue succeeds once and is rejected on duplicate enqueue.
        assert!(queue.enqueue_if_live(owner, 2));
        assert!(!queue.enqueue_if_live(owner, 2));
        assert_eq!(queue.take_for_thread(owner), vec![2]);
        assert!(queue.take_for_thread(owner).is_empty());

        // Clearing a dead thread removes its owners so late drops do not leak into pending.
        queue.clear_thread(other);
        assert!(!queue.enqueue_if_live(other, 3));
        assert!(queue.take_for_thread(other).is_empty());
    }

    #[test]
    fn native_tray_instance_handles_same_thread_and_cross_thread_drops_cleanly() {
        // Run on a dedicated owner thread so DEFERRED_TRAY_DROPS entries are isolated from parallel tests.
        std::thread::spawn(|| {
            struct ThreadQueueCleanup(ThreadId);
            impl Drop for ThreadQueueCleanup {
                fn drop(&mut self) {
                    deferred_tray_drops().clear_thread(self.0);
                }
            }

            let owner_thread = std::thread::current().id();
            let _cleanup = ThreadQueueCleanup(owner_thread);
            let router = Arc::new(NativeTrayRouter::default());
            let menu_ids = HashSet::from(["quit".to_string()]);

            // 1. Same-thread drop removes owner immediately without enqueueing deferred work.
            let same_id = NEXT_TRAY_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
            let (tx_same, _rx_same) = flume::bounded(2);
            router.register(
                same_id,
                "same-thread-tray".to_string(),
                &menu_ids,
                tx_same.clone(),
            );
            deferred_tray_drops().record_owner(same_id, owner_thread);
            let same_instance = NativeTrayInstance {
                handle_id: same_id,
                owner_thread,
                tray_id: "same-thread-tray".to_string(),
                menu_item_ids: menu_ids.clone(),
                tx: tx_same,
                router: Arc::clone(&router),
            };
            drop(same_instance);
            assert!(!router.dispatch_tray_event(make_click("same-thread-tray", MouseButton::Left)));
            assert!(
                deferred_tray_drops()
                    .take_for_thread(owner_thread)
                    .is_empty()
            );

            // 2. Cross-thread drop unregisters routes immediately and queues exact handle_id for owner.
            let cross_id = NEXT_TRAY_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
            let (tx_cross, _rx_cross) = flume::bounded(2);
            router.register(
                cross_id,
                "cross-thread-tray".to_string(),
                &menu_ids,
                tx_cross.clone(),
            );
            deferred_tray_drops().record_owner(cross_id, owner_thread);
            let cross_instance = NativeTrayInstance {
                handle_id: cross_id,
                owner_thread,
                tray_id: "cross-thread-tray".to_string(),
                menu_item_ids: menu_ids,
                tx: tx_cross,
                router: Arc::clone(&router),
            };
            std::thread::spawn(move || drop(cross_instance))
                .join()
                .expect("cross-thread drop must not panic");

            assert!(
                !router.dispatch_tray_event(make_click("cross-thread-tray", MouseButton::Left))
            );
            assert_eq!(
                deferred_tray_drops().take_for_thread(owner_thread),
                vec![cross_id]
            );
            assert!(
                deferred_tray_drops()
                    .take_for_thread(owner_thread)
                    .is_empty()
            );
        })
        .join()
        .expect("owner thread test must not panic");
    }

    #[test]
    fn native_tray_router_replace_menu_items_updates_routes_and_preserves_siblings() {
        let router = NativeTrayRouter::default();
        let (tx_a, rx_a) = flume::bounded(8);
        let (tx_b, rx_b) = flume::bounded(8);
        let old_a = HashSet::from(["open".to_string(), "quit".to_string()]);
        let sibling_b = HashSet::from(["open".to_string(), "sync".to_string()]);

        router.register(10, "tray-a".to_string(), &old_a, tx_a.clone());
        router.register(20, "tray-b".to_string(), &sibling_b, tx_b);

        let next_a = HashSet::from(["show_launcher".to_string(), "quit".to_string()]);
        router.replace_menu_items(10, &old_a, &next_a, &tx_a);

        // Removed ID `open` is unrouted from tray-a while preserved on sibling tray-b.
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("open"),
        }));
        assert_eq!(rx_a.try_recv(), Err(flume::TryRecvError::Empty));
        assert_eq!(
            rx_b.try_recv(),
            Ok(TrayEvent::MenuItemClicked {
                id: "open".to_string()
            })
        );

        // Newly added ID `show_launcher` and retained ID `quit` dispatch cleanly to tray-a.
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("show_launcher"),
        }));
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("quit"),
        }));
        assert_eq!(
            rx_a.try_recv(),
            Ok(TrayEvent::MenuItemClicked {
                id: "show_launcher".to_string()
            })
        );
        assert_eq!(
            rx_a.try_recv(),
            Ok(TrayEvent::MenuItemClicked {
                id: "quit".to_string()
            })
        );

        // Replacing with an empty menu clears all menu routes for tray-a.
        router.replace_menu_items(10, &next_a, &HashSet::new(), &tx_a);
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("show_launcher"),
        }));
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("quit"),
        }));
    }

    #[test]
    fn tray_router_deferred_queue_and_in_memory_backend_recover_from_poisoned_locks() {
        // 1. Poison NativeTrayRouter.routes and verify register/dispatch/replace/guard/unregister recover.
        let router = Arc::new(NativeTrayRouter::default());
        let router_poison = Arc::clone(&router);
        let _ = std::thread::spawn(move || {
            let _guard = router_poison.routes.lock().unwrap();
            panic!("intentional poison of NativeTrayRouter.routes");
        })
        .join();
        assert!(router.routes.is_poisoned());

        let (tx, rx) = flume::bounded(8);
        let initial_menu = HashSet::from(["open".to_string()]);
        router.register(77, "poisoned-tray".to_string(), &initial_menu, tx.clone());
        let handler_hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&handler_hits);
        let handler_guard = router.register_guard(Arc::new(move |_| {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        }));

        assert!(router.dispatch_tray_event(make_click("poisoned-tray", MouseButton::Left)));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::LeftClick));
        assert_eq!(handler_hits.load(Ordering::SeqCst), 1);

        let updated_menu = HashSet::from(["quit".to_string()]);
        router.replace_menu_items(77, &initial_menu, &updated_menu, &tx);
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("quit"),
        }));
        assert_eq!(
            rx.try_recv(),
            Ok(TrayEvent::MenuItemClicked {
                id: "quit".to_string()
            })
        );
        drop(handler_guard);
        router.unregister(77, "poisoned-tray", &updated_menu);
        assert!(!router.dispatch_tray_event(make_click("poisoned-tray", MouseButton::Left)));

        // 2. Poison DeferredDropQueue.state and verify owner tracking & drain recover.
        let queue = Arc::new(DeferredDropQueue::default());
        let queue_poison = Arc::clone(&queue);
        let _ = std::thread::spawn(move || {
            let _guard = queue_poison.state.lock().unwrap();
            panic!("intentional poison of DeferredDropQueue.state");
        })
        .join();
        assert!(queue.state.is_poisoned());
        let owner = std::thread::current().id();
        queue.record_owner(99, owner);
        assert!(queue.enqueue_if_live(owner, 99));
        assert_eq!(queue.take_for_thread(owner), vec![99]);
        queue.clear_thread(owner);

        // 3. Poison InMemoryTrayBackend.state and verify create, updates, events, and Drop recover.
        let backend = InMemoryTrayBackend::new();
        let state_poison = Arc::clone(&backend.state);
        let _ = std::thread::spawn(move || {
            let _guard = state_poison.lock().unwrap();
            panic!("intentional poison of InMemoryTrayBackend.state");
        })
        .join();
        assert!(backend.state.is_poisoned());

        let cfg = TrayConfig::new("poison-test").with_tooltip("Initial");
        let mut created = backend.create(&cfg).expect("create after poison");
        assert!(backend.is_active());
        assert_eq!(backend.create_count(), 1);
        created
            .instance
            .set_tooltip(Some("Recovered"))
            .expect("set_tooltip after poison");
        assert_eq!(backend.tooltip().as_deref(), Some("Recovered"));
        created
            .instance
            .set_menu(&[TrayMenuItem::Action {
                id: "quit".to_string(),
                label: "Quit".to_string(),
                enabled: true,
            }])
            .expect("set_menu after poison");
        assert_eq!(backend.menu().len(), 1);
        assert!(backend.send_event(TrayEvent::LeftClick));
        drop(created.instance);
        assert!(!backend.is_active());
    }
}
