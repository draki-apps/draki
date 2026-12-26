use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::ThreadId;

use draki_runtime::WindowHandleRef;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use muda::ContextMenu;

use crate::accelerator::Accelerator;
use crate::backend::{ChannelMenuEventSource, CreatedMenu, MenuBackend, MenuHandle};
use crate::config::{MenuConfig, MenuItem, PredefinedMenuItem};
use crate::{MenuError, MenuEvent};

const NATIVE_EVENT_CHANNEL_CAPACITY: usize = 128;

#[derive(Clone)]
struct RouteEntry {
    handle_id: u64,
    tx: flume::Sender<MenuEvent>,
    checked: Option<bool>,
}

#[derive(Default)]
struct NativeMenuRouter {
    routes: Mutex<HashMap<String, Vec<RouteEntry>>>,
}

impl NativeMenuRouter {
    fn register(
        &self,
        handle_id: u64,
        item_ids: &HashSet<String>,
        check_states: &HashMap<String, bool>,
        tx: flume::Sender<MenuEvent>,
    ) {
        let mut guard = self
            .routes
            .lock()
            .expect("native menu router mutex poisoned");
        for item_id in item_ids {
            guard.entry(item_id.clone()).or_default().push(RouteEntry {
                handle_id,
                tx: tx.clone(),
                checked: check_states.get(item_id).copied(),
            });
        }
    }

    fn set_check_state(&self, handle_id: u64, item_id: &str, checked: bool) {
        let mut guard = self
            .routes
            .lock()
            .expect("native menu router mutex poisoned");
        if let Some(entries) = guard.get_mut(item_id) {
            for entry in entries {
                if entry.handle_id == handle_id && entry.checked.is_some() {
                    entry.checked = Some(checked);
                }
            }
        }
    }

    fn unregister(&self, handle_id: u64, item_ids: &HashSet<String>) {
        let mut guard = self
            .routes
            .lock()
            .expect("native menu router mutex poisoned");
        for item_id in item_ids {
            if let Some(entries) = guard.get_mut(item_id) {
                entries.retain(|entry| entry.handle_id != handle_id);
                if entries.is_empty() {
                    guard.remove(item_id);
                }
            }
        }
    }

    fn dispatch_menu_event(&self, event: &muda::MenuEvent) -> bool {
        let item_id = event.id().as_ref();
        let dispatches: Vec<(flume::Sender<MenuEvent>, MenuEvent)> = {
            let mut guard = self
                .routes
                .lock()
                .expect("native menu router mutex poisoned");
            let Some(entries) = guard.get_mut(item_id) else {
                return false;
            };
            entries
                .iter_mut()
                .map(|entry| {
                    let mapped = match &mut entry.checked {
                        Some(state) => {
                            *state = !*state;
                            MenuEvent::CheckToggled {
                                id: item_id.to_owned(),
                                checked: *state,
                            }
                        }
                        None => MenuEvent::ItemClicked {
                            id: item_id.to_owned(),
                        },
                    };
                    (entry.tx.clone(), mapped)
                })
                .collect()
        };

        for (tx, mapped) in dispatches {
            let _ = tx.try_send(mapped);
        }
        true
    }
}

static NATIVE_MENU_ROUTER: OnceLock<Arc<NativeMenuRouter>> = OnceLock::new();

fn native_menu_router() -> &'static Arc<NativeMenuRouter> {
    NATIVE_MENU_ROUTER.get_or_init(|| {
        let router = Arc::new(NativeMenuRouter::default());
        let menu_router = Arc::clone(&router);
        let previous = muda::MenuEvent::set_event_handler(None);
        muda::MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            if !menu_router.dispatch_menu_event(&event)
                && let Some(prev) = &previous
            {
                prev(event);
            }
        })));
        router
    })
}

enum NativeItemRef {
    Action(muda::MenuItem),
    Check(muda::CheckMenuItem),
    Submenu(muda::Submenu),
}

struct NativeMenuStore {
    #[cfg_attr(
        not(any(target_os = "macos", target_os = "windows")),
        allow(dead_code)
    )]
    menu_bar: Option<muda::Menu>,
    context_menus: HashMap<String, muda::Menu>,
    items: HashMap<String, NativeItemRef>,
    #[cfg(target_os = "macos")]
    nsview: Option<*const std::ffi::c_void>,
    #[cfg(target_os = "macos")]
    attached_nsapp: bool,
    #[cfg(target_os = "windows")]
    hwnd: Option<isize>,
    #[cfg(target_os = "windows")]
    attached_menu_hwnd: Option<isize>,
}

thread_local! {
    // `muda` menu objects are thread-affine (!Send); keeping them in main-thread TLS allows
    // `MenuPlugin` to stay `Send + 'static` without unsafe Send wrappers.
    static MAIN_THREAD_MENUS: RefCell<HashMap<u64, NativeMenuStore>> =
        RefCell::new(HashMap::new());
}

static NEXT_MENU_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

struct NativeMenuHandle {
    handle_id: u64,
    owner_thread: ThreadId,
    item_ids: HashSet<String>,
    event_tx: flume::Sender<MenuEvent>,
    router: Arc<NativeMenuRouter>,
}

impl NativeMenuHandle {
    fn ensure_owner_thread(&self) -> Result<(), MenuError> {
        if std::thread::current().id() != self.owner_thread {
            return Err(MenuError::BackendFailed(
                "native menu operations must run on the main thread that created the menu"
                    .to_string(),
            ));
        }
        Ok(())
    }

    fn with_store<R>(
        &self,
        f: impl FnOnce(&mut NativeMenuStore) -> Result<R, MenuError>,
    ) -> Result<R, MenuError> {
        self.ensure_owner_thread()?;
        MAIN_THREAD_MENUS.with(|stores| {
            let mut borrow = stores.borrow_mut();
            let store = borrow
                .get_mut(&self.handle_id)
                .ok_or(MenuError::NotInitialized)?;
            f(store)
        })
    }
}

impl Drop for NativeMenuHandle {
    fn drop(&mut self) {
        self.router.unregister(self.handle_id, &self.item_ids);
        debug_assert_eq!(
            std::thread::current().id(),
            self.owner_thread,
            "NativeMenuHandle must be dropped on the same main thread that created it"
        );
        if std::thread::current().id() == self.owner_thread {
            let _ = MAIN_THREAD_MENUS.try_with(|stores| {
                if let Some(store) = stores.borrow_mut().remove(&self.handle_id) {
                    teardown_native_store(store);
                }
            });
        }
    }
}

fn teardown_native_store(store: NativeMenuStore) {
    #[cfg(target_os = "macos")]
    if store.attached_nsapp
        && let Some(menu_bar) = &store.menu_bar
    {
        menu_bar.remove_for_nsapp();
    }

    #[cfg(target_os = "windows")]
    if let (Some(hwnd), Some(menu_bar)) = (store.attached_menu_hwnd, &store.menu_bar) {
        // SAFETY: `hwnd` was captured from a live Win32 window where `init_for_hwnd` succeeded.
        let _ = unsafe { menu_bar.remove_for_hwnd(hwnd) };
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    drop(store);
}

impl MenuHandle for NativeMenuHandle {
    fn attach_window(&mut self, window: &WindowHandleRef<'_>) -> Result<(), MenuError> {
        self.with_store(|store| {
            let Some(raw) = window.raw_window_handle() else {
                return Ok(());
            };
            attach_platform_window(store, raw)
        })
    }

    fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), MenuError> {
        self.with_store(|store| {
            let Some(item) = store.items.get(id) else {
                return Err(MenuError::ItemNotFound { id: id.to_string() });
            };
            match item {
                NativeItemRef::Action(entry) => entry.set_enabled(enabled),
                NativeItemRef::Check(entry) => entry.set_enabled(enabled),
                NativeItemRef::Submenu(entry) => entry.set_enabled(enabled),
            }
            Ok(())
        })
    }

    fn set_checked(&mut self, id: &str, checked: bool) -> Result<(), MenuError> {
        self.with_store(|store| {
            let Some(item) = store.items.get(id) else {
                return Err(MenuError::ItemNotFound { id: id.to_string() });
            };
            match item {
                NativeItemRef::Check(entry) => {
                    entry.set_checked(checked);
                    Ok(())
                }
                NativeItemRef::Action(_) | NativeItemRef::Submenu(_) => {
                    Err(MenuError::ItemNotCheckable { id: id.to_string() })
                }
            }
        })?;
        self.router.set_check_state(self.handle_id, id, checked);
        Ok(())
    }

    fn set_label(&mut self, id: &str, label: &str) -> Result<(), MenuError> {
        if label.trim().is_empty() {
            return Err(MenuError::EmptyLabel { id: id.to_string() });
        }
        self.with_store(|store| {
            let Some(item) = store.items.get(id) else {
                return Err(MenuError::ItemNotFound { id: id.to_string() });
            };
            match item {
                NativeItemRef::Action(entry) => entry.set_text(label),
                NativeItemRef::Check(entry) => entry.set_text(label),
                NativeItemRef::Submenu(entry) => entry.set_text(label),
            }
            Ok(())
        })
    }

    fn popup_context_menu(
        &mut self,
        menu_id: &str,
        position: Option<(f32, f32)>,
    ) -> Result<(), MenuError> {
        self.with_store(|store| {
            let Some(menu) = store.context_menus.get(menu_id) else {
                return Err(MenuError::ContextMenuNotFound {
                    id: menu_id.to_string(),
                });
            };
            show_platform_context_menu(store, menu, position)
        })?;

        let (x, y) = match position {
            Some((px, py)) => (Some(px), Some(py)),
            None => (None, None),
        };
        let _ = self.event_tx.try_send(MenuEvent::ContextMenuOpened {
            id: menu_id.to_string(),
            x,
            y,
        });
        Ok(())
    }

    fn trigger_item(&mut self, id: &str) -> Result<bool, MenuError> {
        let maybe_event = self.with_store(|store| {
            let Some(item) = store.items.get(id) else {
                return Err(MenuError::ItemNotFound { id: id.to_string() });
            };
            match item {
                NativeItemRef::Action(entry) => {
                    if !entry.is_enabled() {
                        return Ok(None);
                    }
                    Ok(Some(MenuEvent::ItemClicked { id: id.to_string() }))
                }
                NativeItemRef::Check(entry) => {
                    if !entry.is_enabled() {
                        return Ok(None);
                    }
                    let next = !entry.is_checked();
                    entry.set_checked(next);
                    Ok(Some(MenuEvent::CheckToggled {
                        id: id.to_string(),
                        checked: next,
                    }))
                }
                NativeItemRef::Submenu(_) => Err(MenuError::BackendFailed(format!(
                    "submenu `{id}` cannot be triggered directly as a leaf action"
                ))),
            }
        })?;

        let Some(event) = maybe_event else {
            return Ok(false);
        };
        if let MenuEvent::CheckToggled { checked, .. } = &event {
            self.router.set_check_state(self.handle_id, id, *checked);
        }
        self.event_tx
            .try_send(event)
            .map_err(|err| MenuError::BackendFailed(err.to_string()))?;
        Ok(true)
    }
}

#[cfg(target_os = "macos")]
fn attach_platform_window(
    store: &mut NativeMenuStore,
    raw: raw_window_handle::RawWindowHandle,
) -> Result<(), MenuError> {
    if let raw_window_handle::RawWindowHandle::AppKit(handle) = raw {
        store.nsview = Some(handle.ns_view.as_ptr().cast::<std::ffi::c_void>());
        if let Some(menu_bar) = &store.menu_bar
            && !store.attached_nsapp
        {
            menu_bar.init_for_nsapp();
            store.attached_nsapp = true;
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn attach_platform_window(
    store: &mut NativeMenuStore,
    raw: raw_window_handle::RawWindowHandle,
) -> Result<(), MenuError> {
    if let raw_window_handle::RawWindowHandle::Win32(handle) = raw {
        let hwnd = handle.hwnd.get();
        if let Some(menu_bar) = &store.menu_bar
            && store.attached_menu_hwnd != Some(hwnd)
        {
            if let Some(prev) = store.attached_menu_hwnd.take() {
                // SAFETY: `prev` was previously attached by `init_for_hwnd` on this thread.
                let _ = unsafe { menu_bar.remove_for_hwnd(prev) };
            }
            // SAFETY: `hwnd` comes directly from the host's live `WindowHandleRef`.
            unsafe { menu_bar.init_for_hwnd(hwnd) }
                .map_err(|err| MenuError::BackendFailed(err.to_string()))?;
            store.attached_menu_hwnd = Some(hwnd);
        }
        store.hwnd = Some(hwnd);
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn attach_platform_window(
    _store: &mut NativeMenuStore,
    _raw: raw_window_handle::RawWindowHandle,
) -> Result<(), MenuError> {
    Ok(())
}

#[cfg(target_os = "macos")]
fn show_platform_context_menu(
    store: &NativeMenuStore,
    menu: &muda::Menu,
    position: Option<(f32, f32)>,
) -> Result<(), MenuError> {
    let Some(nsview) = store.nsview else {
        return Err(MenuError::BackendFailed(
            "no native NSView attached; call on_window_ready before popping up a context menu"
                .to_string(),
        ));
    };
    let pos =
        position.map(|(x, y)| muda::dpi::LogicalPosition::new(f64::from(x), f64::from(y)).into());
    // SAFETY: `nsview` was obtained from a live AppKit window on the main thread.
    unsafe {
        menu.show_context_menu_for_nsview(nsview, pos);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn show_platform_context_menu(
    store: &NativeMenuStore,
    menu: &muda::Menu,
    position: Option<(f32, f32)>,
) -> Result<(), MenuError> {
    let Some(hwnd) = store.hwnd else {
        return Err(MenuError::BackendFailed(
            "no native Win32 HWND attached; call on_window_ready before popping up a context menu"
                .to_string(),
        ));
    };
    let pos =
        position.map(|(x, y)| muda::dpi::LogicalPosition::new(f64::from(x), f64::from(y)).into());
    // SAFETY: `hwnd` was obtained from a live Win32 window on the UI thread.
    unsafe {
        menu.show_context_menu_for_hwnd(hwnd, pos);
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn show_platform_context_menu(
    _store: &NativeMenuStore,
    _menu: &muda::Menu,
    _position: Option<(f32, f32)>,
) -> Result<(), MenuError> {
    Err(MenuError::BackendFailed(
        "native context menu popup is not supported for raw-window-handle on Linux".to_string(),
    ))
}

/// Native desktop menu backend wrapping `muda` for menu bars and context menus.
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeMenuBackend;

impl NativeMenuBackend {
    pub fn new() -> Self {
        Self
    }
}

impl MenuBackend for NativeMenuBackend {
    fn create(&self, config: &MenuConfig) -> Result<CreatedMenu, MenuError> {
        config.validate()?;

        let mut items = HashMap::new();
        let menu_bar = match &config.menu_bar {
            Some(bar) => Some(build_muda_menu(&bar.items, &mut items)?),
            None => None,
        };

        let mut context_menus = HashMap::with_capacity(config.context_menus.len());
        for ctx_menu in &config.context_menus {
            let built = build_muda_menu(&ctx_menu.items, &mut items)?;
            context_menus.insert(ctx_menu.id.clone(), built);
        }

        let router = Arc::clone(native_menu_router());
        let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let item_ids = config.collect_clickable_item_ids();
        let check_states = config.collect_check_item_states();
        let (tx, rx) = flume::bounded(NATIVE_EVENT_CHANNEL_CAPACITY);
        router.register(handle_id, &item_ids, &check_states, tx.clone());

        let store = NativeMenuStore {
            menu_bar,
            context_menus,
            items,
            #[cfg(target_os = "macos")]
            nsview: None,
            #[cfg(target_os = "macos")]
            attached_nsapp: false,
            #[cfg(target_os = "windows")]
            hwnd: None,
            #[cfg(target_os = "windows")]
            attached_menu_hwnd: None,
        };
        MAIN_THREAD_MENUS.with(|stores| {
            stores.borrow_mut().insert(handle_id, store);
        });

        Ok(CreatedMenu {
            handle: Box::new(NativeMenuHandle {
                handle_id,
                owner_thread: std::thread::current().id(),
                item_ids,
                event_tx: tx,
                router,
            }),
            event_source: Box::new(ChannelMenuEventSource::new(rx)),
        })
    }
}

fn build_muda_menu(
    items: &[MenuItem],
    registry: &mut HashMap<String, NativeItemRef>,
) -> Result<muda::Menu, MenuError> {
    let menu = muda::Menu::new();
    for item in items {
        append_menu_item(&mut |entry| menu.append(entry), item, registry)?;
    }
    Ok(menu)
}

fn build_muda_submenu(
    id: &str,
    label: &str,
    enabled: bool,
    items: &[MenuItem],
    registry: &mut HashMap<String, NativeItemRef>,
) -> Result<muda::Submenu, MenuError> {
    let submenu = muda::Submenu::with_id(id, label, enabled);
    for item in items {
        append_menu_item(&mut |entry| submenu.append(entry), item, registry)?;
    }
    Ok(submenu)
}

fn append_menu_item(
    append: &mut impl FnMut(&dyn muda::IsMenuItem) -> muda::Result<()>,
    item: &MenuItem,
    registry: &mut HashMap<String, NativeItemRef>,
) -> Result<(), MenuError> {
    match item {
        MenuItem::Action {
            id,
            label,
            accelerator,
            enabled,
        } => {
            let accel = parse_optional_muda_accel(accelerator.as_deref())?;
            let entry = muda::MenuItem::with_id(id.clone(), label, *enabled, accel);
            append(&entry).map_err(|err| MenuError::BackendFailed(err.to_string()))?;
            registry.insert(id.clone(), NativeItemRef::Action(entry));
        }
        MenuItem::Check {
            id,
            label,
            accelerator,
            enabled,
            checked,
        } => {
            let accel = parse_optional_muda_accel(accelerator.as_deref())?;
            let entry = muda::CheckMenuItem::with_id(id.clone(), label, *enabled, *checked, accel);
            append(&entry).map_err(|err| MenuError::BackendFailed(err.to_string()))?;
            registry.insert(id.clone(), NativeItemRef::Check(entry));
        }
        MenuItem::Predefined(predefined) => {
            let entry = build_predefined_item(*predefined);
            append(&entry).map_err(|err| MenuError::BackendFailed(err.to_string()))?;
        }
        MenuItem::Separator => {
            let sep = muda::PredefinedMenuItem::separator();
            append(&sep).map_err(|err| MenuError::BackendFailed(err.to_string()))?;
        }
        MenuItem::Submenu {
            id,
            label,
            enabled,
            items,
        } => {
            let submenu = build_muda_submenu(id, label, *enabled, items, registry)?;
            append(&submenu).map_err(|err| MenuError::BackendFailed(err.to_string()))?;
            registry.insert(id.clone(), NativeItemRef::Submenu(submenu));
        }
    }
    Ok(())
}

fn parse_optional_muda_accel(
    raw: Option<&str>,
) -> Result<Option<muda::accelerator::Accelerator>, MenuError> {
    raw.map(|text| Accelerator::parse(text).map(Accelerator::to_muda_accelerator))
        .transpose()
}

fn build_predefined_item(item: PredefinedMenuItem) -> muda::PredefinedMenuItem {
    match item {
        PredefinedMenuItem::Copy => muda::PredefinedMenuItem::copy(None),
        PredefinedMenuItem::Cut => muda::PredefinedMenuItem::cut(None),
        PredefinedMenuItem::Paste => muda::PredefinedMenuItem::paste(None),
        PredefinedMenuItem::SelectAll => muda::PredefinedMenuItem::select_all(None),
        PredefinedMenuItem::Undo => muda::PredefinedMenuItem::undo(None),
        PredefinedMenuItem::Redo => muda::PredefinedMenuItem::redo(None),
        PredefinedMenuItem::Minimize => muda::PredefinedMenuItem::minimize(None),
        PredefinedMenuItem::Maximize => muda::PredefinedMenuItem::maximize(None),
        PredefinedMenuItem::CloseWindow => muda::PredefinedMenuItem::close_window(None),
        PredefinedMenuItem::Quit => muda::PredefinedMenuItem::quit(None),
        PredefinedMenuItem::About => muda::PredefinedMenuItem::about(None, None),
        PredefinedMenuItem::Hide => muda::PredefinedMenuItem::hide(None),
        PredefinedMenuItem::HideOthers => muda::PredefinedMenuItem::hide_others(None),
        PredefinedMenuItem::ShowAll => muda::PredefinedMenuItem::show_all(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_menu_router_dispatches_actions_and_toggles_check_items_and_isolates_handles() {
        let router = NativeMenuRouter::default();
        let (tx_a, rx_a) = flume::bounded(8);
        let (tx_b, rx_b) = flume::bounded(8);

        let items_a = HashSet::from(["save".to_string(), "wrap".to_string()]);
        let checks_a = HashMap::from([("wrap".to_string(), false)]);
        let items_b = HashSet::from(["export".to_string()]);
        let checks_b = HashMap::new();

        router.register(1, &items_a, &checks_a, tx_a);
        router.register(2, &items_b, &checks_b, tx_b);

        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("save"),
        }));
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("wrap"),
        }));
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("wrap"),
        }));
        router.set_check_state(1, "wrap", true);
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("wrap"),
        }));
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("export"),
        }));
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("tray-only-item"),
        }));

        assert_eq!(
            rx_a.try_recv(),
            Ok(MenuEvent::ItemClicked {
                id: "save".to_string()
            })
        );
        assert_eq!(
            rx_a.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "wrap".to_string(),
                checked: true
            })
        );
        assert_eq!(
            rx_a.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "wrap".to_string(),
                checked: false
            })
        );
        assert_eq!(
            rx_a.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "wrap".to_string(),
                checked: false
            })
        );
        assert_eq!(rx_a.try_recv(), Err(flume::TryRecvError::Empty));

        assert_eq!(
            rx_b.try_recv(),
            Ok(MenuEvent::ItemClicked {
                id: "export".to_string()
            })
        );
        assert_eq!(rx_b.try_recv(), Err(flume::TryRecvError::Empty));

        router.unregister(1, &items_a);
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("save"),
        }));
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("export"),
        }));
        assert_eq!(
            rx_b.try_recv(),
            Ok(MenuEvent::ItemClicked {
                id: "export".to_string()
            })
        );
    }

    #[test]
    fn native_menu_router_isolates_shared_ids_ignores_non_check_set_and_handles_full_channels() {
        let router = NativeMenuRouter::default();
        let (tx_a, rx_a) = flume::bounded(1);
        let (tx_b, rx_b) = flume::bounded(4);

        let shared = HashSet::from(["save".to_string(), "wrap".to_string()]);
        router.register(
            1,
            &shared,
            &HashMap::from([("wrap".to_string(), false)]),
            tx_a,
        );
        router.register(
            2,
            &shared,
            &HashMap::from([("wrap".to_string(), true)]),
            tx_b,
        );

        // Updating handle 1 check state must not affect handle 2, and updating an action is a no-op.
        router.set_check_state(1, "wrap", true);
        router.set_check_state(1, "save", true);

        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("wrap"),
        }));
        // rx_a is now full (capacity 1); handle 2 must still receive subsequent events cleanly.
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("save"),
        }));

        assert_eq!(
            rx_a.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "wrap".to_string(),
                checked: false
            })
        );
        assert_eq!(rx_a.try_recv(), Err(flume::TryRecvError::Empty));

        assert_eq!(
            rx_b.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "wrap".to_string(),
                checked: false
            })
        );
        assert_eq!(
            rx_b.try_recv(),
            Ok(MenuEvent::ItemClicked {
                id: "save".to_string()
            })
        );
        assert_eq!(rx_b.try_recv(), Err(flume::TryRecvError::Empty));

        // Unregistering handle 1 drops its senders while retaining handle 2's routes for shared IDs.
        router.unregister(1, &shared);
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("save"),
        }));
        assert_eq!(rx_a.try_recv(), Err(flume::TryRecvError::Disconnected));
        assert_eq!(
            rx_b.try_recv(),
            Ok(MenuEvent::ItemClicked {
                id: "save".to_string()
            })
        );
    }

    #[test]
    fn native_menu_handle_enforces_thread_affinity_validation_and_raii_cleanup() {
        let invalid_cfg =
            MenuConfig::new().with_context_menu(crate::ContextMenuConfig::new("   ", Vec::new()));
        assert!(matches!(
            NativeMenuBackend::new().create(&invalid_cfg),
            Err(MenuError::EmptyMenuId)
        ));

        assert!(parse_optional_muda_accel(None).unwrap().is_none());
        let parsed_acc = parse_optional_muda_accel(Some("Alt+F4"))
            .unwrap()
            .expect("Alt+F4 must convert to muda accelerator");
        assert_eq!(parsed_acc.modifiers(), muda::accelerator::Modifiers::ALT);
        assert_eq!(parsed_acc.key(), muda::accelerator::Code::F4);
        assert!(matches!(
            parse_optional_muda_accel(Some("Ctrl+UnknownKey")),
            Err(MenuError::InvalidAccelerator { ref input, ref reason })
                if input == "Ctrl+UnknownKey" && reason.contains("unrecognized modifier or key")
        ));

        // Build a headless NativeMenuStore using a local router to test handle invariants safely.
        let router = Arc::new(NativeMenuRouter::default());
        let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let item_ids = HashSet::from(["save".to_string()]);
        let (tx, _rx) = flume::bounded(4);
        router.register(handle_id, &item_ids, &HashMap::new(), tx.clone());

        let store = NativeMenuStore {
            menu_bar: None,
            context_menus: HashMap::new(),
            items: HashMap::new(),
            #[cfg(target_os = "macos")]
            nsview: None,
            #[cfg(target_os = "macos")]
            attached_nsapp: false,
            #[cfg(target_os = "windows")]
            hwnd: None,
            #[cfg(target_os = "windows")]
            attached_menu_hwnd: None,
        };
        MAIN_THREAD_MENUS.with(|stores| {
            stores.borrow_mut().insert(handle_id, store);
        });

        let mut handle = NativeMenuHandle {
            handle_id,
            owner_thread: std::thread::current().id(),
            item_ids,
            event_tx: tx,
            router: Arc::clone(&router),
        };

        handle
            .attach_window(&WindowHandleRef::headless("headless-win"))
            .expect("headless attach_window must be a clean no-op");
        assert!(matches!(
            handle.set_enabled("missing", true),
            Err(MenuError::ItemNotFound { ref id }) if id == "missing"
        ));
        assert!(matches!(
            handle.set_checked("missing", true),
            Err(MenuError::ItemNotFound { ref id }) if id == "missing"
        ));
        assert!(matches!(
            handle.set_label("save", "  "),
            Err(MenuError::EmptyLabel { ref id }) if id == "save"
        ));
        assert!(matches!(
            handle.set_label("missing", "Save"),
            Err(MenuError::ItemNotFound { ref id }) if id == "missing"
        ));
        assert!(matches!(
            handle.popup_context_menu("missing-ctx", None),
            Err(MenuError::ContextMenuNotFound { ref id }) if id == "missing-ctx"
        ));

        // Off-thread trait mutations must fail with BackendFailed rather than panicking.
        std::thread::scope(|s| {
            s.spawn(|| {
                let moved = &mut handle;
                for err in [
                    moved.set_enabled("save", false).unwrap_err(),
                    moved.set_checked("save", true).unwrap_err(),
                    moved.set_label("save", "Save").unwrap_err(),
                    moved.popup_context_menu("ctx", None).unwrap_err(),
                    moved.trigger_item("save").unwrap_err(),
                ] {
                    assert!(matches!(
                        err,
                        MenuError::BackendFailed(ref msg) if msg.contains("main thread")
                    ));
                }
            });
        });

        // Dropping handle on owner thread cleans up both TLS store and router registrations.
        drop(handle);
        let store_removed =
            MAIN_THREAD_MENUS.with(|stores| !stores.borrow().contains_key(&handle_id));
        assert!(store_removed, "Drop must remove NativeMenuStore from TLS");
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("save"),
        }));
    }
}
