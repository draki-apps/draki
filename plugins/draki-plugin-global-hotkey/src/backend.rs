#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use crate::shortcut::Shortcut;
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

#[cfg(not(target_arch = "wasm32"))]
const NATIVE_POLL_INTERVAL: Duration = Duration::from_millis(20);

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
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    // `GlobalHotKeyManager` is main-thread-affine on macOS/Windows (holding raw HWND on Windows).
    // Keeping it in thread-local storage ensures `NativeHotkeyBackend` stays Send + Sync cleanly.
    static MAIN_THREAD_HOTKEYS: RefCell<MainThreadHotkeyState> =
        RefCell::new(MainThreadHotkeyState::new());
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
}

#[cfg(not(target_arch = "wasm32"))]
impl HotkeyBackend for NativeHotkeyBackend {
    fn register(&self, shortcut: &Shortcut) -> Result<u32, HotkeyError> {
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
            Ok(native_id)
        })
    }

    fn unregister(&self, native_id: u32) -> Result<(), HotkeyError> {
        MAIN_THREAD_HOTKEYS.with(|cell| {
            let mut state = cell.borrow_mut();
            let Some(&native) = state.registered.get(&native_id) else {
                return Err(HotkeyError::NotRegistered {
                    id: native_id.to_string(),
                });
            };
            if let Some(manager) = &state.manager {
                manager
                    .unregister(native)
                    .map_err(|err| HotkeyError::RegistrationFailed {
                        shortcut: native.to_string(),
                        message: err.to_string(),
                    })?;
            }
            state.registered.remove(&native_id);
            if state.registered.is_empty() {
                state.manager = None;
            }
            Ok(())
        })
    }

    fn event_source(&self) -> Box<dyn HotkeyEventSource> {
        Box::new(NativeHotkeyEventSource {
            poll_interval: NATIVE_POLL_INTERVAL,
        })
    }
}
