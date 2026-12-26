#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex, OnceLock};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::ThreadId;

#[cfg(not(target_arch = "wasm32"))]
use tray_icon::menu as muda;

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
const NATIVE_EVENT_CHANNEL_CAPACITY: usize = 128;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct NativeTrayRoutes {
    tray_routes: HashMap<String, Vec<(u64, flume::Sender<TrayEvent>)>>,
    menu_routes: HashMap<String, Vec<(u64, flume::Sender<TrayEvent>)>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct NativeTrayRouter {
    routes: Mutex<NativeTrayRoutes>,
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
        let mut guard = self
            .routes
            .lock()
            .expect("native tray router mutex poisoned");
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
        let mut guard = self
            .routes
            .lock()
            .expect("native tray router mutex poisoned");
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

    fn dispatch_tray_event(&self, event: tray_icon::TrayIconEvent) -> bool {
        let tray_id = event.id().as_ref().to_owned();
        let Some(mapped) = map_native_tray_event(&tray_id, event) else {
            return false;
        };
        let targets = {
            let guard = self
                .routes
                .lock()
                .expect("native tray router mutex poisoned");
            guard.tray_routes.get(&tray_id).cloned()
        };
        let Some(targets) = targets else {
            return false;
        };
        for (_, tx) in targets {
            let _ = tx.try_send(mapped.clone());
        }
        true
    }

    fn dispatch_menu_event(&self, event: &muda::MenuEvent) -> bool {
        let item_id = event.id().as_ref();
        let targets = {
            let guard = self
                .routes
                .lock()
                .expect("native tray router mutex poisoned");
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
        let previous_menu_handler = muda::MenuEvent::set_event_handler(None);
        muda::MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            if !menu_router.dispatch_menu_event(&event)
                && let Some(prev) = &previous_menu_handler
            {
                prev(event);
            }
        })));
        router
    })
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    // `tray_icon::TrayIcon` is !Send because AppKit/GTK/Win32 tray handles are thread-affine.
    // Storing handles on the host main thread keeps `TrayPlugin: Send + 'static` without unsafe Send.
    static MAIN_THREAD_TRAYS: RefCell<HashMap<u64, tray_icon::TrayIcon>> =
        RefCell::new(HashMap::new());
}

#[cfg(not(target_arch = "wasm32"))]
static NEXT_TRAY_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

/// Owning handle for a native desktop tray icon.
///
/// Because AppKit/Win32 tray handles are main-thread-affine, `NativeTrayInstance` (and thus
/// `TrayPlugin`) MUST be dropped on the same thread that created it so the native tray handle
/// stored in `MAIN_THREAD_TRAYS` is released cleanly.
#[cfg(not(target_arch = "wasm32"))]
struct NativeTrayInstance {
    handle_id: u64,
    owner_thread: ThreadId,
    tray_id: String,
    menu_item_ids: HashSet<String>,
    router: Arc<NativeTrayRouter>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for NativeTrayInstance {
    fn drop(&mut self) {
        self.router
            .unregister(self.handle_id, &self.tray_id, &self.menu_item_ids);
        debug_assert_eq!(
            std::thread::current().id(),
            self.owner_thread,
            "NativeTrayInstance must be dropped on the same main thread that created it"
        );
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

        let router = Arc::clone(native_tray_router());
        let handle_id = NEXT_TRAY_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let menu_item_ids = config.collect_menu_item_ids();
        let (tx, rx) = flume::bounded(NATIVE_EVENT_CHANNEL_CAPACITY);
        router.register(handle_id, config.id.clone(), &menu_item_ids, tx);

        MAIN_THREAD_TRAYS.with(|store| {
            store.borrow_mut().insert(handle_id, tray_icon);
        });

        let instance = Box::new(NativeTrayInstance {
            handle_id,
            owner_thread: std::thread::current().id(),
            tray_id: config.id.clone(),
            menu_item_ids,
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
    use tray_icon::dpi::PhysicalPosition;
    use tray_icon::{MouseButton, MouseButtonState, Rect, TrayIconEvent, TrayIconId};

    #[test]
    fn native_tray_router_isolates_multiple_trays_preserves_unmatched_menus_and_cleans_up() {
        let router = NativeTrayRouter::default();
        let (tx_a, rx_a) = flume::bounded(8);
        let (tx_b, rx_b) = flume::bounded(8);
        let menu_a = HashSet::from(["open".to_string(), "quit".to_string()]);
        let menu_b = HashSet::from(["sync".to_string()]);

        router.register(1, "tray-a".to_string(), &menu_a, tx_a);
        router.register(2, "tray-b".to_string(), &menu_b, tx_b);

        let click = |id: &str, button: MouseButton| TrayIconEvent::Click {
            id: TrayIconId::new(id),
            position: PhysicalPosition::default(),
            rect: Rect::default(),
            button,
            button_state: MouseButtonState::Up,
            activation_token: None,
        };

        assert!(router.dispatch_tray_event(click("tray-a", MouseButton::Left)));
        assert!(router.dispatch_tray_event(click("tray-b", MouseButton::Right)));
        assert!(!router.dispatch_tray_event(click("other-tray", MouseButton::Left)));

        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("open"),
        }));
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("sync"),
        }));
        // Unregistered native app menu ID returns false so chained handlers still receive it.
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

        // Unregister tray-a; its routes disappear while tray-b stays intact.
        router.unregister(1, "tray-a", &menu_a);
        assert!(!router.dispatch_tray_event(click("tray-a", MouseButton::Left)));
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("open"),
        }));
        assert!(router.dispatch_tray_event(click("tray-b", MouseButton::Left)));
        assert_eq!(rx_b.try_recv(), Ok(TrayEvent::LeftClick));
    }
}
