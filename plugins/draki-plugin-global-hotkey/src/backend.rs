#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::ThreadId;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::sync::lock_or_recover;
use draki_runtime::{ALL_TARGETS, EngineKind, GUI_ENGINES, TargetPlatform};
#[cfg(not(target_arch = "wasm32"))]
use draki_runtime::{DESKTOP_TARGETS, NATIVE_GUI_ENGINES};

use crate::shortcut::{KeyCode, Shortcut, ShortcutModifiers};
use crate::{HotkeyError, HotkeyPressState};

/// Synchronous dispatcher invoked inline for backends operating without an OS pump thread
/// (e.g. `wasm32` / `TargetPlatform::Wasm`).
pub type InlineHotkeyDispatcher = Arc<dyn Fn(RawHotkeyEvent) + Send + Sync>;

/// RAII guard owning an active inline hotkey dispatch subscription (and browser `keydown`
/// listener on `wasm32`). Dropping the guard detaches all listeners immediately.
pub struct InlineHotkeyGuard {
    on_drop: Option<Box<dyn FnOnce() + Send>>,
}

impl InlineHotkeyGuard {
    pub fn new(on_drop: impl FnOnce() + Send + 'static) -> Self {
        Self {
            on_drop: Some(Box::new(on_drop)),
        }
    }
}

impl Drop for InlineHotkeyGuard {
    fn drop(&mut self) {
        if let Some(cleanup) = self.on_drop.take() {
            cleanup();
        }
    }
}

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

    /// Attaches an inline synchronous event dispatcher (used when no background OS event pump
    /// thread is spawned, such as `wasm32` / `TargetPlatform::Wasm`). Dropping the returned RAII
    /// [`InlineHotkeyGuard`] detaches both the callback and any browser DOM listeners.
    fn start_inline_dispatch(
        &self,
        _dispatcher: InlineHotkeyDispatcher,
    ) -> Result<Option<InlineHotkeyGuard>, HotkeyError> {
        Ok(None)
    }

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    /// Declares the rendering engines supported by this backend.
    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
    }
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

#[derive(Default)]
struct WebHotkeyState {
    registered: HashMap<u32, Shortcut>,
    inline_dispatchers: Vec<(u64, InlineHotkeyDispatcher)>,
    #[cfg(target_arch = "wasm32")]
    keydown_guard: Option<WebKeydownListenerGuard>,
}

fn modifiers_from_flags(ctrl: bool, alt: bool, shift: bool, meta: bool) -> ShortcutModifiers {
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
    mods
}

fn dispatch_with_web_state(
    state: &Mutex<WebHotkeyState>,
    event_tx: &flume::Sender<RawHotkeyEvent>,
    candidate: Shortcut,
    press_state: HotkeyPressState,
) -> Option<RawHotkeyEvent> {
    let (matched_id, dispatchers) = {
        let guard = lock_or_recover(state);
        let matched = guard
            .registered
            .iter()
            .find_map(|(&id, &shortcut)| (shortcut == candidate).then_some(id))?;
        let dispatchers: Vec<InlineHotkeyDispatcher> = guard
            .inline_dispatchers
            .iter()
            .map(|(_, cb)| Arc::clone(cb))
            .collect();
        (matched, dispatchers)
    };
    let raw = RawHotkeyEvent {
        native_id: matched_id,
        state: press_state,
    };
    if dispatchers.is_empty() {
        let _ = event_tx.try_send(raw);
    } else {
        for dispatcher in dispatchers {
            dispatcher(raw);
        }
    }
    Some(raw)
}

fn parse_shifted_dom_symbol(raw: &str) -> Option<KeyCode> {
    match raw {
        "!" => Some(KeyCode::Digit1),
        "@" => Some(KeyCode::Digit2),
        "#" => Some(KeyCode::Digit3),
        "$" => Some(KeyCode::Digit4),
        "%" => Some(KeyCode::Digit5),
        "^" => Some(KeyCode::Digit6),
        "&" => Some(KeyCode::Digit7),
        "*" => Some(KeyCode::Digit8),
        "(" => Some(KeyCode::Digit9),
        ")" => Some(KeyCode::Digit0),
        "_" => Some(KeyCode::Minus),
        "+" => Some(KeyCode::Equal),
        "{" => Some(KeyCode::BracketLeft),
        "}" => Some(KeyCode::BracketRight),
        "|" => Some(KeyCode::Backslash),
        ":" => Some(KeyCode::Semicolon),
        "\"" => Some(KeyCode::Quote),
        "<" => Some(KeyCode::Comma),
        ">" => Some(KeyCode::Period),
        "?" => Some(KeyCode::Slash),
        "~" => Some(KeyCode::Backquote),
        _ => None,
    }
}

/// Browser/in-memory [`HotkeyBackend`] for `wasm32` (`TargetPlatform::Wasm`) hosts.
///
/// Registers [`Shortcut`] bindings in memory without spawning OS threads and exposes
/// [`Self::dispatch_key_event`] for matching key combinations deterministically. On `wasm32`,
/// [`GlobalHotkeyPlugin::on_boot`](crate::GlobalHotkeyPlugin) automatically attaches a `window`
/// `keydown` listener (ignoring repeated key events) and dispatches matched shortcuts directly
/// inline to [`HotkeyListener`](crate::HotkeyListener) and [`draki_runtime::AppHandle`].
pub struct WebHotkeyBackend {
    next_id: AtomicU32,
    next_dispatcher_id: AtomicU64,
    state: Arc<Mutex<WebHotkeyState>>,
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
            next_dispatcher_id: AtomicU64::new(1),
            state: Arc::new(Mutex::new(WebHotkeyState::default())),
            event_tx,
            event_rx,
        }
    }

    /// Matches a key press event against registered shortcuts, invoking attached inline
    /// dispatchers (or queuing into the channel when no inline dispatcher is attached).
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
        let candidate = Shortcut::new(modifiers_from_flags(ctrl, alt, shift, meta), key);
        dispatch_with_web_state(&self.state, &self.event_tx, candidate, state)
    }

    /// Non-blocking drain of the next queued [`RawHotkeyEvent`].
    pub fn try_recv_event(&self) -> Option<RawHotkeyEvent> {
        self.event_rx.try_recv().ok()
    }

    /// Returns a deterministically ordered snapshot of registered `(native_id, shortcut)` pairs.
    pub fn registered_shortcuts(&self) -> Vec<(u32, Shortcut)> {
        let mut entries: Vec<(u32, Shortcut)> = {
            let guard = lock_or_recover(&self.state);
            guard.registered.iter().map(|(&id, &sc)| (id, sc)).collect()
        };
        entries.sort_by_key(|(id, _)| *id);
        entries
    }

    /// Maps DOM `KeyboardEvent.code` (falling back to `KeyboardEvent.key` and US shifted punctuation)
    /// into a [`KeyCode`].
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
        KeyCode::parse_token(&normalized_key).or_else(|| parse_shifted_dom_symbol(key.trim()))
    }

    /// Attaches a `keydown` event listener to the browser `window` that forwards non-repeat
    /// matching keyboard events through [`Self::dispatch_key_event`] and calls `preventDefault()`.
    ///
    /// Dropping the returned [`WebKeydownListenerGuard`] detaches the listener cleanly.
    #[cfg(target_arch = "wasm32")]
    pub fn attach_window_keydown_listener(
        self: &Arc<Self>,
    ) -> Result<WebKeydownListenerGuard, HotkeyError> {
        wasm_keydown::attach_state(Arc::clone(&self.state), self.event_tx.clone())
    }
}

impl HotkeyBackend for WebHotkeyBackend {
    fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError> {
        let mut guard = lock_or_recover(&self.state);
        if guard
            .registered
            .values()
            .any(|existing| existing == shortcut)
        {
            return Err(HotkeyError::RegistrationFailed {
                shortcut: shortcut.to_string(),
                message: "shortcut is already registered".to_string(),
            });
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        guard.registered.insert(id, *shortcut);
        Ok(id)
    }

    fn unregister(&self, native_id: u32) -> Result<(), HotkeyError> {
        let mut guard = lock_or_recover(&self.state);
        if guard.registered.remove(&native_id).is_some() {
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

    fn start_inline_dispatch(
        &self,
        dispatcher: InlineHotkeyDispatcher,
    ) -> Result<Option<InlineHotkeyGuard>, HotkeyError> {
        let token = self.next_dispatcher_id.fetch_add(1, Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        let needs_keydown_listener;
        {
            let mut guard = lock_or_recover(&self.state);
            guard.inline_dispatchers.push((token, dispatcher));
            #[cfg(target_arch = "wasm32")]
            {
                needs_keydown_listener = guard.keydown_guard.is_none();
            }
        }

        #[cfg(target_arch = "wasm32")]
        if needs_keydown_listener && web_sys::window().is_some() {
            match wasm_keydown::attach_state(Arc::clone(&self.state), self.event_tx.clone()) {
                Ok(new_guard) => {
                    let redundant = {
                        let mut guard = lock_or_recover(&self.state);
                        if guard.keydown_guard.is_none() && !guard.inline_dispatchers.is_empty() {
                            guard.keydown_guard = Some(new_guard);
                            None
                        } else {
                            Some(new_guard)
                        }
                    };
                    drop(redundant);
                }
                Err(err) => {
                    {
                        let mut guard = lock_or_recover(&self.state);
                        guard.inline_dispatchers.retain(|(id, _)| *id != token);
                    }
                    return Err(err);
                }
            }
        }

        let state = Arc::clone(&self.state);
        Ok(Some(InlineHotkeyGuard::new(move || {
            #[cfg(target_arch = "wasm32")]
            let released_keydown: Option<WebKeydownListenerGuard> = {
                let mut guard = lock_or_recover(&state);
                guard.inline_dispatchers.retain(|(id, _)| *id != token);
                if guard.inline_dispatchers.is_empty() {
                    guard.keydown_guard.take()
                } else {
                    None
                }
            };
            #[cfg(target_arch = "wasm32")]
            drop(released_keydown);

            #[cfg(not(target_arch = "wasm32"))]
            {
                let mut guard = lock_or_recover(&state);
                guard.inline_dispatchers.retain(|(id, _)| *id != token);
            }
        })))
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
    }
}

/// Deterministic [`HotkeyBackend`] wrapping [`WebHotkeyBackend`] and journaling registrations
/// into [`draki_runtime::mock_io::MockIoHub`] without grabbing OS-level hotkeys.
pub struct MockIoHotkeyBackend {
    inner: WebHotkeyBackend,
    hub: Arc<MockIoHub>,
    shortcuts: Mutex<HashMap<u32, String>>,
}

impl MockIoHotkeyBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self {
            inner: WebHotkeyBackend::new(),
            hub,
            shortcuts: Mutex::new(HashMap::new()),
        }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }

    pub fn inner(&self) -> &WebHotkeyBackend {
        &self.inner
    }
}

impl HotkeyBackend for MockIoHotkeyBackend {
    fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError> {
        let native_id = self.inner.register(shortcut)?;
        let shortcut_str = shortcut.to_string();
        if !self.hub.global_hotkey_register(&shortcut_str) {
            let _ = self.inner.unregister(native_id);
            return Err(HotkeyError::RegistrationFailed {
                shortcut: shortcut_str,
                message: "shortcut is already registered".to_string(),
            });
        }
        {
            let mut guard = lock_or_recover(&self.shortcuts);
            guard.insert(native_id, shortcut_str);
        }
        Ok(native_id)
    }

    fn unregister(&self, native_id: u32) -> Result<(), HotkeyError> {
        self.inner.unregister(native_id)?;
        let removed = {
            let mut guard = lock_or_recover(&self.shortcuts);
            guard.remove(&native_id)
        };
        if let Some(shortcut_str) = removed {
            let _ = self.hub.global_hotkey_unregister(&shortcut_str);
        }
        Ok(())
    }

    fn event_source(&self) -> Box<dyn HotkeyEventSource> {
        self.inner.event_source()
    }

    fn start_inline_dispatch(
        &self,
        dispatcher: InlineHotkeyDispatcher,
    ) -> Result<Option<InlineHotkeyGuard>, HotkeyError> {
        self.inner.start_inline_dispatch(dispatcher)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        GUI_ENGINES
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
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use draki_runtime::sync::lock_or_recover;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    use super::{
        RawHotkeyEvent, Shortcut, WebHotkeyBackend, WebHotkeyState, WebKeydownListenerGuard,
        dispatch_with_web_state, modifiers_from_flags,
    };
    use crate::{HotkeyError, HotkeyPressState};

    struct ActiveKeydownListener {
        window: web_sys::Window,
        closure: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
    }

    static NEXT_LISTENER_ID: AtomicU64 = AtomicU64::new(1);

    thread_local! {
        static ACTIVE_LISTENERS: RefCell<HashMap<u64, ActiveKeydownListener>> =
            RefCell::new(HashMap::new());
    }

    pub(super) fn attach_state(
        state: Arc<Mutex<WebHotkeyState>>,
        event_tx: flume::Sender<RawHotkeyEvent>,
    ) -> Result<WebKeydownListenerGuard, HotkeyError> {
        let window = web_sys::window().ok_or_else(|| HotkeyError::RegistrationFailed {
            shortcut: "<window>".to_string(),
            message: "browser window is unavailable".to_string(),
        })?;
        let closure = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(
            move |event: web_sys::KeyboardEvent| {
                let Some(code) = WebHotkeyBackend::parse_dom_key_code(&event.code(), &event.key())
                else {
                    return;
                };
                let candidate = Shortcut::new(
                    modifiers_from_flags(
                        event.ctrl_key(),
                        event.alt_key(),
                        event.shift_key(),
                        event.meta_key(),
                    ),
                    code,
                );
                if event.repeat() {
                    let is_registered = {
                        let guard = lock_or_recover(&state);
                        guard
                            .registered
                            .values()
                            .any(|&shortcut| shortcut == candidate)
                    };
                    if is_registered {
                        event.prevent_default();
                    }
                    return;
                }
                if dispatch_with_web_state(&state, &event_tx, candidate, HotkeyPressState::Pressed)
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
    fn try_claim_owner(&self, native_id: u32, owner: ThreadId) -> bool {
        let mut guard = lock_or_recover(&self.state);
        if guard.owners.contains_key(&native_id) {
            return false;
        }
        guard.owners.insert(native_id, owner);
        true
    }

    fn release_owner_if_matches(&self, native_id: u32, owner: ThreadId) {
        let mut guard = lock_or_recover(&self.state);
        if guard.owners.get(&native_id) == Some(&owner) {
            guard.owners.remove(&native_id);
        }
    }

    fn record_owner(&self, native_id: u32, owner: ThreadId) {
        lock_or_recover(&self.state).owners.insert(native_id, owner);
    }

    fn classify_unregister(&self, native_id: u32, caller: ThreadId) -> UnregisterRoute {
        let mut guard = lock_or_recover(&self.state);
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
        lock_or_recover(&self.state)
            .pending_unregisters
            .remove(&owner)
            .unwrap_or_default()
    }

    fn clear_owner_entries(&self, ids: &[u32], owner: ThreadId) {
        let mut guard = lock_or_recover(&self.state);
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
        let caller = std::thread::current().id();
        let native = crate::shortcut::to_native_hotkey(*shortcut);
        let native_id = native.id();
        if !hotkey_thread_registry().try_claim_owner(native_id, caller) {
            return Err(HotkeyError::RegistrationFailed {
                shortcut: shortcut.to_string(),
                message: "shortcut is already registered".to_string(),
            });
        }
        let os_result = MAIN_THREAD_HOTKEYS.with(|cell| {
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
        });
        if let Err(err) = os_result {
            hotkey_thread_registry().release_owner_if_matches(native_id, caller);
            return Err(err);
        }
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

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use draki_runtime::TargetPlatform;
    use draki_runtime::mock_io::{GlobalHotkeyMockState, MockIoSeed};
    use std::sync::Arc;

    #[test]
    fn hotkey_registry_atomically_routes_same_thread_defers_cross_thread_and_isolates_clear() {
        let registry = Arc::new(HotkeyThreadRegistry::default());
        let owner = std::thread::current().id();
        assert!(registry.try_claim_owner(10, owner));
        assert!(
            !registry.try_claim_owner(10, owner),
            "duplicate claim on active owner must be rejected"
        );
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

    #[test]
    fn hotkey_registries_and_backends_recover_from_poisoned_locks() {
        // 1. Poison HotkeyThreadRegistry.state and verify owner classification & drain recover.
        let registry = Arc::new(HotkeyThreadRegistry::default());
        let reg_poison = Arc::clone(&registry);
        let _ = std::thread::spawn(move || {
            let _guard = reg_poison.state.lock().unwrap();
            panic!("intentional poison of HotkeyThreadRegistry.state");
        })
        .join();
        assert!(registry.state.is_poisoned());
        let owner = std::thread::current().id();
        registry.record_owner(501, owner);
        assert_eq!(
            registry.classify_unregister(501, owner),
            UnregisterRoute::SameThread
        );

        // 2. Poison WebHotkeyBackend.state and verify register, inline dispatch, guard drop, & unregister recover.
        let web = Arc::new(WebHotkeyBackend::new());
        let web_poison = Arc::clone(&web.state);
        let _ = std::thread::spawn(move || {
            let _guard = web_poison.lock().unwrap();
            panic!("intentional poison of WebHotkeyBackend.state");
        })
        .join();
        assert!(web.state.is_poisoned());

        let sc = Shortcut::parse_for_platform("Ctrl+Shift+P", TargetPlatform::Linux)
            .expect("parse shortcut");
        let id = web.register(&sc).expect("register after poison");
        assert_eq!(web.registered_shortcuts(), vec![(id, sc)]);

        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits_cb = Arc::clone(&hits);
        let inline_guard = web
            .start_inline_dispatch(Arc::new(move |_| {
                hits_cb.fetch_add(1, Ordering::SeqCst);
            }))
            .expect("start_inline_dispatch after poison")
            .expect("inline guard");
        assert!(
            web.dispatch_key_event(KeyCode::KeyP, true, false, true, false)
                .is_some()
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        drop(inline_guard);
        web.unregister(id).expect("unregister after poison");
        assert!(web.registered_shortcuts().is_empty());

        // 3. Poison MockIoHotkeyBackend.shortcuts and verify register/unregister recover.
        let hub = Arc::new(MockIoHub::new());
        let mock = Arc::new(MockIoHotkeyBackend::new(Arc::clone(&hub)));
        let mock_poison = Arc::clone(&mock);
        let _ = std::thread::spawn(move || {
            let _guard = mock_poison.shortcuts.lock().unwrap();
            panic!("intentional poison of MockIoHotkeyBackend.shortcuts");
        })
        .join();
        assert!(mock.shortcuts.is_poisoned());
        let mock_id = mock.register(&sc).expect("mock register after poison");
        assert_eq!(
            hub.global_hotkey_snapshot().registered,
            vec![sc.to_string()]
        );
        mock.unregister(mock_id)
            .expect("mock unregister after poison");
        assert!(hub.global_hotkey_snapshot().registered.is_empty());
    }

    #[test]
    fn mock_io_backend_surfaces_os_conflicts_rolls_back_inner_id_and_recovers_poisoned_locks() {
        let conflict_sc =
            Shortcut::parse_for_platform("Ctrl+Shift+K", TargetPlatform::Linux).unwrap();
        let hub = Arc::new(MockIoHub::from_seed(MockIoSeed {
            global_hotkey: GlobalHotkeyMockState {
                registered: vec![conflict_sc.to_string()],
            },
            ..Default::default()
        }));
        let backend = MockIoHotkeyBackend::new(Arc::clone(&hub));

        // Seeded OS conflict in MockIoHub must NOT be swallowed and must NOT leak inner native_id!
        let err = backend
            .register(&conflict_sc)
            .expect_err("seeded OS conflict must surface RegistrationFailed");
        assert!(matches!(
            err,
            HotkeyError::RegistrationFailed { ref shortcut, .. } if shortcut == "Ctrl+Shift+K"
        ));
        assert!(
            backend.inner().registered_shortcuts().is_empty(),
            "failed MockIo registration must roll back inner WebHotkeyBackend entry"
        );

        // Once the external conflict is released, registering succeeds cleanly.
        assert!(hub.global_hotkey_unregister("Ctrl+Shift+K"));
        let id = backend
            .register(&conflict_sc)
            .expect("register after conflict cleared");
        assert_eq!(backend.inner().registered_shortcuts().len(), 1);

        // Poison WebHotkeyBackend and MockIoHotkeyBackend mutexes and verify clean recovery.
        {
            let web_state = Arc::clone(&backend.inner.state);
            let _ = std::thread::spawn(move || {
                let _g = web_state.lock().unwrap();
                panic!("poison web hotkey state");
            })
            .join();
        }
        assert!(backend.inner.state.lock().is_err());
        let guard = backend
            .start_inline_dispatch(Arc::new(|_| {}))
            .unwrap()
            .unwrap();
        drop(guard); // Must not panic even when mutex is poisoned outside unwind!
        backend.unregister(id).expect("unregister after poison");
        assert!(backend.inner().registered_shortcuts().is_empty());
        assert!(hub.global_hotkey_snapshot().registered.is_empty());
    }
}
