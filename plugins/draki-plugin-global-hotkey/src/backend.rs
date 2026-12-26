#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
#[cfg(not(target_arch = "wasm32"))]
use std::thread::ThreadId;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use crate::shortcut::{KeyCode, Shortcut, ShortcutModifiers};
use crate::{HotkeyError, HotkeyPressState};

/// Raw backend event carrying the native shortcut ID and press/release transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawHotkeyEvent {
    pub native_id: u32,
    pub state: HotkeyPressState,
}

/// Blocking event source polled by the global hotkey background pump until `stop_rx` triggers.
pub trait HotkeyEventSource: Send + 'static {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<RawHotkeyEvent>;
}

/// Platform backend registering/unregistering shortcuts and exposing their event stream.
pub trait HotkeyBackend: Send + Sync {
    fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError>;
    fn unregister(&self, native_id: u32) -> Result<(), HotkeyError>;
    fn event_source(&self) -> Box<dyn HotkeyEventSource>;
}

/// Bounded-channel hotkey event source suitable for tests and custom backends.
pub struct ChannelHotkeyEventSource {
    rx: flume::Receiver<RawHotkeyEvent>,
}

impl ChannelHotkeyEventSource {
    pub fn new(rx: flume::Receiver<RawHotkeyEvent>) -> Self {
        Self { rx }
    }
}

impl HotkeyEventSource for ChannelHotkeyEventSource {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<RawHotkeyEvent> {
        if !matches!(stop_rx.try_recv(), Err(flume::TryRecvError::Empty)) {
            return None;
        }
        flume::Selector::new()
            .recv(stop_rx, |_| None)
            .recv(&self.rx, |res| res.ok())
            .wait()
    }
}

const WEB_HOTKEY_CHANNEL_CAPACITY: usize = 128;

/// Browser/in-memory [`HotkeyBackend`] for `wasm32` and `EngineKind::Web` hosts.
///
/// Registers [`Shortcut`] bindings in memory without spawning OS threads and exposes
/// [`Self::dispatch_key_event`] for matching key combinations deterministically. On `wasm32`,
/// [`Self::attach_window_keydown_listener`] binds directly to `window` `keydown` events.
pub struct WebHotkeyBackend {
    next_id: AtomicU32,
    registered: Arc<Mutex<HashMap<u32, Shortcut>>>,
    event_tx: flume::Sender<RawHotkeyEvent>,
    event_rx: flume::Receiver<RawHotkeyEvent>,
}

impl Default for WebHotkeyBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WebHotkeyBackend {
    pub fn new() -> Self {
        let (event_tx, event_rx) = flume::bounded(WEB_HOTKEY_CHANNEL_CAPACITY);
        Self {
            next_id: AtomicU32::new(1),
            registered: Arc::new(Mutex::new(HashMap::new())),
            event_tx,
            event_rx,
        }
    }

    /// Matches a key press event against registered shortcuts, enqueuing and returning the
    /// matching [`RawHotkeyEvent`] when found.
    pub fn dispatch_key_event(
        &self,
        key: KeyCode,
        ctrl: bool,
        alt: bool,
        shift: bool,
        meta: bool,
    ) -> Option<RawHotkeyEvent> {
        self.dispatch_key_event_with_state(key, ctrl, alt, shift, meta, HotkeyPressState::Pressed)
    }

    /// Matches a key event with an explicit [`HotkeyPressState`] against registered shortcuts.
    pub fn dispatch_key_event_with_state(
        &self,
        key: KeyCode,
        ctrl: bool,
        alt: bool,
        shift: bool,
        meta: bool,
        state: HotkeyPressState,
    ) -> Option<RawHotkeyEvent> {
        let mut mods = ShortcutModifiers::NONE;
        if ctrl {
            mods.insert(ShortcutModifiers::CONTROL);
        }
        if alt {
            mods.insert(ShortcutModifiers::ALT);
        }
        if shift {
            mods.insert(ShortcutModifiers::SHIFT);
        }
        if meta {
            mods.insert(ShortcutModifiers::META);
        }
        let candidate = Shortcut::new(mods, key);
        let matched_id = {
            let guard = self
                .registered
                .lock()
                .expect("web hotkey registry mutex poisoned");
            guard
                .iter()
                .find_map(|(&id, &shortcut)| (shortcut == candidate).then_some(id))
        }?;
        let raw = RawHotkeyEvent {
            native_id: matched_id,
            state,
        };
        let _ = self.event_tx.try_send(raw);
        Some(raw)
    }

    /// Non-blocking drain of the next queued [`RawHotkeyEvent`].
    pub fn try_recv_event(&self) -> Option<RawHotkeyEvent> {
        self.event_rx.try_recv().ok()
    }

    /// Returns a deterministically ordered snapshot of registered `(native_id, shortcut)` pairs.
    pub fn registered_shortcuts(&self) -> Vec<(u32, Shortcut)> {
        let mut entries: Vec<(u32, Shortcut)> = {
            let guard = self
                .registered
                .lock()
                .expect("web hotkey registry mutex poisoned");
            guard.iter().map(|(&id, &sc)| (id, sc)).collect()
        };
        entries.sort_by_key(|(id, _)| *id);
        entries
    }

    /// Maps DOM `KeyboardEvent.code` (falling back to `KeyboardEvent.key`) into a [`KeyCode`].
    pub fn parse_dom_key_code(code: &str, key: &str) -> Option<KeyCode> {
        let normalized_code = code.trim().to_ascii_uppercase();
        if let Some(parsed) = KeyCode::parse_token(&normalized_code) {
            return Some(parsed);
        }
        let normalized_key = if key == " " {
            "SPACE".to_string()
        } else {
            key.trim().to_ascii_uppercase()
        };
        KeyCode::parse_token(&normalized_key)
    }

    /// Attaches a `keydown` event listener to the browser `window` that forwards matching
    /// keyboard events through [`Self::dispatch_key_event`] and calls `preventDefault()`.
    ///
    /// Dropping the returned [`WebKeydownListenerGuard`] detaches the listener cleanly.
    #[cfg(target_arch = "wasm32")]
    pub fn attach_window_keydown_listener(
        self: &Arc<Self>,
    ) -> Result<WebKeydownListenerGuard, HotkeyError> {
        wasm_keydown::attach(Arc::clone(self))
    }
}

impl HotkeyBackend for WebHotkeyBackend {
    fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError> {
        let mut guard = self
            .registered
            .lock()
            .expect("web hotkey registry mutex poisoned");
        if guard.values().any(|existing| existing == shortcut) {
            return Err(HotkeyError::RegistrationFailed {
                shortcut: shortcut.to_string(),
                message: "shortcut is already registered".to_string(),
            });
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        guard.insert(id, *shortcut);
        Ok(id)
    }

    fn unregister(&self, native_id: u32) -> Result<(), HotkeyError> {
        let mut guard = self
            .registered
            .lock()
            .expect("web hotkey registry mutex poisoned");
        if guard.remove(&native_id).is_some() {
            Ok(())
        } else {
            Err(HotkeyError::NotRegistered {
                id: native_id.to_string(),
            })
        }
    }

    fn event_source(&self) -> Box<dyn HotkeyEventSource> {
        Box::new(ChannelHotkeyEventSource::new(self.event_rx.clone()))
    }
}

/// RAII handle detaching a browser `window` `keydown` listener on drop.
#[cfg(target_arch = "wasm32")]
pub struct WebKeydownListenerGuard {
    handle_id: u64,
}

#[cfg(target_arch = "wasm32")]
impl Drop for WebKeydownListenerGuard {
    fn drop(&mut self) {
        wasm_keydown::detach(self.handle_id);
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_keydown {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    use super::{WebHotkeyBackend, WebKeydownListenerGuard};
    use crate::HotkeyError;

    struct ActiveKeydownListener {
        window: web_sys::Window,
        closure: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
    }

    static NEXT_LISTENER_ID: AtomicU64 = AtomicU64::new(1);

    thread_local! {
        static ACTIVE_LISTENERS: RefCell<HashMap<u64, ActiveKeydownListener>> =
            RefCell::new(HashMap::new());
    }

    pub(super) fn attach(
        backend: Arc<WebHotkeyBackend>,
    ) -> Result<WebKeydownListenerGuard, HotkeyError> {
        let window = web_sys::window().ok_or_else(|| HotkeyError::RegistrationFailed {
            shortcut: "<window>".to_string(),
            message: "browser window is unavailable".to_string(),
        })?;
        let closure = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(
            move |event: web_sys::KeyboardEvent| {
                if let Some(code) =
                    WebHotkeyBackend::parse_dom_key_code(&event.code(), &event.key())
                    && backend
                        .dispatch_key_event(
                            code,
                            event.ctrl_key(),
                            event.alt_key(),
                            event.shift_key(),
                            event.meta_key(),
                        )
                        .is_some()
                {
                    event.prevent_default();
                }
            },
        );
        window
            .add_event_listener_with_callback("keydown", closure.as_ref().unchecked_ref())
            .map_err(|err| HotkeyError::RegistrationFailed {
                shortcut: "<keydown>".to_string(),
                message: format!("failed to attach window keydown listener: {err:?}"),
            })?;

        let handle_id = NEXT_LISTENER_ID.fetch_add(1, Ordering::Relaxed);
        ACTIVE_LISTENERS.with(|store| {
            store
                .borrow_mut()
                .insert(handle_id, ActiveKeydownListener { window, closure });
        });
        Ok(WebKeydownListenerGuard { handle_id })
    }

    pub(super) fn detach(handle_id: u64) {
        ACTIVE_LISTENERS.with(|store| {
            if let Some(active) = store.borrow_mut().remove(&handle_id) {
                let _ = active.window.remove_event_listener_with_callback(
                    "keydown",
                    active.closure.as_ref().unchecked_ref(),
                );
            }
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
const NATIVE_POLL_INTERVAL: Duration = Duration::from_millis(20);

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnregisterRoute {
    SameThread,
    DeferredCrossThread,
    NotFound,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct HotkeyThreadRegistryState {
    owners: HashMap<u32, ThreadId>,
    pending_unregisters: HashMap<ThreadId, Vec<u32>>,
}

/// Tracks which OS thread registered each native hotkey so cross-thread unregisters and drops
/// queue deferred cleanup for the owning thread instead of failing with `NotRegistered` and leaking.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct HotkeyThreadRegistry {
    state: Mutex<HotkeyThreadRegistryState>,
}

#[cfg(not(target_arch = "wasm32"))]
impl HotkeyThreadRegistry {
    fn record_owner(&self, native_id: u32, owner: ThreadId) {
        let mut guard = self
            .state
            .lock()
            .expect("hotkey thread registry mutex poisoned");
        guard.owners.insert(native_id, owner);
    }

    fn classify_unregister(&self, native_id: u32, caller: ThreadId) -> UnregisterRoute {
        let mut guard = self
            .state
            .lock()
            .expect("hotkey thread registry mutex poisoned");
        let Some(owner) = guard.owners.remove(&native_id) else {
            return UnregisterRoute::NotFound;
        };
        if owner == caller {
            return UnregisterRoute::SameThread;
        }
        guard
            .pending_unregisters
            .entry(owner)
            .or_default()
            .push(native_id);
        UnregisterRoute::DeferredCrossThread
    }

    fn take_pending_for(&self, owner: ThreadId) -> Vec<u32> {
        let mut guard = self
            .state
            .lock()
            .expect("hotkey thread registry mutex poisoned");
        guard.pending_unregisters.remove(&owner).unwrap_or_default()
    }

    fn clear_owner_entries(&self, ids: &[u32], owner: ThreadId) {
        let mut guard = self
            .state
            .lock()
            .expect("hotkey thread registry mutex poisoned");
        for id in ids {
            if guard.owners.get(id) == Some(&owner) {
                guard.owners.remove(id);
            }
        }
        guard.pending_unregisters.remove(&owner);
    }
}

#[cfg(not(target_arch = "wasm32"))]
static HOTKEY_THREAD_REGISTRY: OnceLock<HotkeyThreadRegistry> = OnceLock::new();

#[cfg(not(target_arch = "wasm32"))]
fn hotkey_thread_registry() -> &'static HotkeyThreadRegistry {
    HOTKEY_THREAD_REGISTRY.get_or_init(HotkeyThreadRegistry::default)
}

#[cfg(not(target_arch = "wasm32"))]
struct MainThreadHotkeyState {
    manager: Option<global_hotkey::GlobalHotKeyManager>,
    registered: HashMap<u32, global_hotkey::hotkey::HotKey>,
}

#[cfg(not(target_arch = "wasm32"))]
impl MainThreadHotkeyState {
    fn new() -> Self {
        Self {
            manager: None,
            registered: HashMap::new(),
        }
    }

    fn ensure_manager(&mut self) -> Result<&global_hotkey::GlobalHotKeyManager, HotkeyError> {
        if self.manager.is_none() {
            let mgr = global_hotkey::GlobalHotKeyManager::new().map_err(|err| {
                HotkeyError::RegistrationFailed {
                    shortcut: "<manager>".to_string(),
                    message: err.to_string(),
                }
            })?;
            self.manager = Some(mgr);
        }
        Ok(self.manager.as_ref().expect("manager initialized above"))
    }

    fn release_ids(&mut self, ids: &[u32]) -> usize {
        let mut released = 0;
        for id in ids {
            if let Some(native) = self.registered.remove(id) {
                if let Some(manager) = &self.manager {
                    let _ = manager.unregister(native);
                }
                released += 1;
            }
        }
        if self.registered.is_empty() {
            self.manager = None;
        }
        released
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for MainThreadHotkeyState {
    fn drop(&mut self) {
        let ids: Vec<u32> = self.registered.keys().copied().collect();
        let _ = self.release_ids(&ids);
        if let Some(registry) = HOTKEY_THREAD_REGISTRY.get() {
            registry.clear_owner_entries(&ids, std::thread::current().id());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    // `GlobalHotKeyManager` is main-thread-affine on macOS/Windows (holding raw HWND on Windows).
    // Keeping it in thread-local storage ensures `NativeHotkeyBackend` stays Send + Sync cleanly.
    static MAIN_THREAD_HOTKEYS: RefCell<MainThreadHotkeyState> =
        RefCell::new(MainThreadHotkeyState::new());
}

#[cfg(not(target_arch = "wasm32"))]
fn drain_pending_on_current_thread() -> usize {
    let pending = hotkey_thread_registry().take_pending_for(std::thread::current().id());
    if pending.is_empty() {
        return 0;
    }
    MAIN_THREAD_HOTKEYS
        .try_with(|cell| cell.borrow_mut().release_ids(&pending))
        .unwrap_or(0)
}

#[cfg(not(target_arch = "wasm32"))]
struct NativeHotkeyEventSource {
    poll_interval: Duration,
}

#[cfg(not(target_arch = "wasm32"))]
impl HotkeyEventSource for NativeHotkeyEventSource {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<RawHotkeyEvent> {
        let rx = global_hotkey::GlobalHotKeyEvent::receiver();
        loop {
            if !matches!(stop_rx.try_recv(), Err(flume::TryRecvError::Empty)) {
                return None;
            }
            if let Ok(raw) = rx.try_recv() {
                let state = match raw.state() {
                    global_hotkey::HotKeyState::Pressed => HotkeyPressState::Pressed,
                    global_hotkey::HotKeyState::Released => HotkeyPressState::Released,
                };
                return Some(RawHotkeyEvent {
                    native_id: raw.id(),
                    state,
                });
            }
            match stop_rx.recv_timeout(self.poll_interval) {
                Ok(()) | Err(flume::RecvTimeoutError::Disconnected) => return None,
                Err(flume::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

/// Native desktop global hotkey backend wrapping `global-hotkey`.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeHotkeyBackend;

#[cfg(not(target_arch = "wasm32"))]
impl NativeHotkeyBackend {
    pub fn new() -> Self {
        Self
    }

    /// Unregisters any hotkeys owned by the current thread that were released from other threads.
    pub fn drain_deferred_unregisters() -> usize {
        drain_pending_on_current_thread()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl HotkeyBackend for NativeHotkeyBackend {
    fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError> {
        let _ = drain_pending_on_current_thread();
        let native = crate::shortcut::to_native_hotkey(*shortcut);
        let native_id = native.id();
        MAIN_THREAD_HOTKEYS.with(|cell| {
            let mut state = cell.borrow_mut();
            let reg_result = {
                let manager = state.ensure_manager()?;
                manager.register(native)
            };
            if let Err(err) = reg_result {
                if state.registered.is_empty() {
                    state.manager = None;
                }
                return Err(HotkeyError::RegistrationFailed {
                    shortcut: shortcut.to_string(),
                    message: err.to_string(),
                });
            }
            state.registered.insert(native_id, native);
            Ok(())
        })?;
        hotkey_thread_registry().record_owner(native_id, std::thread::current().id());
        Ok(native_id)
    }

    fn unregister(&self, native_id: u32) -> Result<(), HotkeyError> {
        let _ = drain_pending_on_current_thread();
        let caller = std::thread::current().id();
        match hotkey_thread_registry().classify_unregister(native_id, caller) {
            UnregisterRoute::DeferredCrossThread => Ok(()),
            UnregisterRoute::NotFound => Err(HotkeyError::NotRegistered {
                id: native_id.to_string(),
            }),
            UnregisterRoute::SameThread => {
                let unreg_result = MAIN_THREAD_HOTKEYS.try_with(|cell| {
                    let mut state = cell.borrow_mut();
                    let Some(&native) = state.registered.get(&native_id) else {
                        return Err(HotkeyError::NotRegistered {
                            id: native_id.to_string(),
                        });
                    };
                    if let Some(manager) = &state.manager {
                        manager.unregister(native).map_err(|err| {
                            HotkeyError::RegistrationFailed {
                                shortcut: native.to_string(),
                                message: err.to_string(),
                            }
                        })?;
                    }
                    state.registered.remove(&native_id);
                    if state.registered.is_empty() {
                        state.manager = None;
                    }
                    Ok(())
                });
                match unreg_result {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(err)) => {
                        if matches!(err, HotkeyError::RegistrationFailed { .. }) {
                            hotkey_thread_registry().record_owner(native_id, caller);
                        }
                        Err(err)
                    }
                    Err(_) => Ok(()),
                }
            }
        }
    }

    fn event_source(&self) -> Box<dyn HotkeyEventSource> {
        Box::new(NativeHotkeyEventSource {
            poll_interval: NATIVE_POLL_INTERVAL,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use draki_runtime::TargetPlatform;
    use std::sync::Arc;

    #[test]
    fn hotkey_registry_atomically_routes_same_thread_defers_cross_thread_and_isolates_clear() {
        let registry = Arc::new(HotkeyThreadRegistry::default());
        let owner = std::thread::current().id();
        registry.record_owner(10, owner);
        registry.record_owner(20, owner);
        registry.record_owner(30, owner);

        // Same-thread classify atomically removes ownership so a duplicate call sees NotFound.
        assert_eq!(
            registry.classify_unregister(10, owner),
            UnregisterRoute::SameThread
        );
        assert_eq!(
            registry.classify_unregister(10, owner),
            UnregisterRoute::NotFound
        );
        assert!(registry.take_pending_for(owner).is_empty());

        // Cross-thread unregister from a worker thread queues deferred cleanup only for `owner`,
        // and re-registering ID 30 on the worker must survive `clear_owner_entries` for `owner`.
        let reg_worker = Arc::clone(&registry);
        let (worker_id, worker_results) = std::thread::spawn(move || {
            let worker = std::thread::current().id();
            let first = reg_worker.classify_unregister(20, worker);
            let second = reg_worker.classify_unregister(20, worker);
            let unknown = reg_worker.classify_unregister(999, worker);
            reg_worker.record_owner(30, worker);
            assert!(reg_worker.take_pending_for(worker).is_empty());
            (worker, (first, second, unknown))
        })
        .join()
        .expect("worker thread must not panic");

        assert_eq!(
            worker_results,
            (
                UnregisterRoute::DeferredCrossThread,
                UnregisterRoute::NotFound,
                UnregisterRoute::NotFound,
            )
        );
        assert_eq!(registry.take_pending_for(owner), vec![20]);
        assert!(registry.take_pending_for(owner).is_empty());

        // Clearing `owner`'s entries removes live `owner`-owned IDs and pending deferred entries
        // for `owner`, while preserving ID 30 re-registered under `worker_id`.
        registry.record_owner(40, owner);
        registry.record_owner(50, owner);
        let reg_defer = Arc::clone(&registry);
        std::thread::spawn(move || {
            assert_eq!(
                reg_defer.classify_unregister(50, std::thread::current().id()),
                UnregisterRoute::DeferredCrossThread
            );
        })
        .join()
        .expect("defer helper thread must not panic");

        registry.clear_owner_entries(&[30, 40], owner);
        assert_eq!(
            registry.classify_unregister(40, owner),
            UnregisterRoute::NotFound
        );
        assert!(registry.take_pending_for(owner).is_empty());
        assert_eq!(
            registry.classify_unregister(30, worker_id),
            UnregisterRoute::SameThread
        );
    }

    #[test]
    fn main_thread_hotkey_state_release_ids_removes_matching_entries_and_ignores_unknowns() {
        let sc_a = crate::shortcut::to_native_hotkey(
            Shortcut::parse_for_platform("Ctrl+Shift+A", TargetPlatform::Linux)
                .expect("parse shortcut A"),
        );
        let sc_b = crate::shortcut::to_native_hotkey(
            Shortcut::parse_for_platform("Alt+F6", TargetPlatform::Linux)
                .expect("parse shortcut B"),
        );
        let id_a = sc_a.id();
        let id_b = sc_b.id();

        let mut state = MainThreadHotkeyState::new();
        state.registered.insert(id_a, sc_a);
        state.registered.insert(id_b, sc_b);

        assert_eq!(state.release_ids(&[u32::MAX, id_a]), 1);
        assert!(!state.registered.contains_key(&id_a));
        assert!(state.registered.contains_key(&id_b));

        assert_eq!(state.release_ids(&[id_a, id_b]), 1);
        assert!(state.registered.is_empty());
        assert!(state.manager.is_none());
    }
}
