#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::ThreadId;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use crate::config::TrayConfig;
#[cfg(not(target_arch = "wasm32"))]
use crate::config::TrayMenuItem;
use crate::{TrayError, TrayEvent};

/// Owning handle representing an active tray instance; dropping it destroys the tray icon.
pub trait TrayInstance: Send + 'static {}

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

#[cfg(not(target_arch = "wasm32"))]
const NATIVE_POLL_INTERVAL: Duration = Duration::from_millis(20);

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    // `tray_icon::TrayIcon` is !Send because AppKit/GTK/Win32 tray handles are thread-affine.
    // Storing handles on the host main thread keeps `TrayPlugin: Send + 'static` without unsafe Send.
    static MAIN_THREAD_TRAYS: RefCell<HashMap<u64, tray_icon::TrayIcon>> =
        RefCell::new(HashMap::new());
}

#[cfg(not(target_arch = "wasm32"))]
static NEXT_TRAY_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(not(target_arch = "wasm32"))]
struct NativeTrayInstance {
    handle_id: u64,
    owner_thread: ThreadId,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for NativeTrayInstance {
    fn drop(&mut self) {
        if std::thread::current().id() == self.owner_thread {
            MAIN_THREAD_TRAYS.with(|store| {
                store.borrow_mut().remove(&self.handle_id);
            });
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl TrayInstance for NativeTrayInstance {}

#[cfg(not(target_arch = "wasm32"))]
struct NativeTrayEventSource {
    tray_id: String,
    menu_item_ids: HashSet<String>,
    poll_interval: Duration,
}

#[cfg(not(target_arch = "wasm32"))]
impl NativeTrayEventSource {
    fn try_poll_once(&self) -> Option<TrayEvent> {
        let tray_rx = tray_icon::TrayIconEvent::receiver();
        while let Ok(raw) = tray_rx.try_recv() {
            if let Some(mapped) = map_native_tray_event(&self.tray_id, raw) {
                return Some(mapped);
            }
        }

        let menu_rx = muda::MenuEvent::receiver();
        while let Ok(raw) = menu_rx.try_recv() {
            let id = raw.id().as_ref().to_string();
            if self.menu_item_ids.contains(&id) {
                return Some(TrayEvent::MenuItemClicked { id });
            }
        }
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl TrayEventSource for NativeTrayEventSource {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<TrayEvent> {
        loop {
            if !matches!(stop_rx.try_recv(), Err(flume::TryRecvError::Empty)) {
                return None;
            }
            if let Some(event) = self.try_poll_once() {
                return Some(event);
            }
            match stop_rx.recv_timeout(self.poll_interval) {
                Ok(()) | Err(flume::RecvTimeoutError::Disconnected) => return None,
                Err(flume::RecvTimeoutError::Timeout) => {}
            }
        }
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

/// Native desktop tray backend wrapping `tray-icon` and `muda`.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeTrayBackend;

#[cfg(not(target_arch = "wasm32"))]
impl NativeTrayBackend {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl TrayBackend for NativeTrayBackend {
    fn create(&self, config: &TrayConfig) -> Result<CreatedTray, TrayError> {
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

        if !config.menu.is_empty() {
            let menu = build_muda_menu(&config.menu)?;
            builder = builder.with_menu(Box::new(menu));
        }

        let tray_icon = builder
            .build()
            .map_err(|err| TrayError::BackendInitFailed(err.to_string()))?;

        let handle_id = NEXT_TRAY_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        MAIN_THREAD_TRAYS.with(|store| {
            store.borrow_mut().insert(handle_id, tray_icon);
        });

        let instance = Box::new(NativeTrayInstance {
            handle_id,
            owner_thread: std::thread::current().id(),
        });
        let event_source = Box::new(NativeTrayEventSource {
            tray_id: config.id.clone(),
            menu_item_ids: config.collect_menu_item_ids(),
            poll_interval: NATIVE_POLL_INTERVAL,
        });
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
