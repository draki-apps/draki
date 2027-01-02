use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::ThreadId;

use draki_runtime::sync::lock_or_recover;
use draki_runtime::{
    EngineKind, NATIVE_GUI_ENGINES, TargetPlatform, WindowHandleRef, with_menu_event_handler_lock,
};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use muda::ContextMenu;

use crate::accelerator::Accelerator;
use crate::backend::{
    ChannelMenuEventSource, CreatedMenu, MenuBackend, MenuHandle, index_parent_submenus,
};
use crate::config::{
    MAX_SUBMENU_DEPTH, MenuConfig, MenuItem, PredefinedMenuItem, validate_menu_label,
};
use crate::payload::validate_finite_position;
use crate::{MenuError, MenuEvent};

const NATIVE_EVENT_CHANNEL_CAPACITY: usize = 128;

#[derive(Clone)]
struct RouteEntry {
    handle_id: u64,
    tx: flume::Sender<MenuEvent>,
    is_check: bool,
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
        check_ids: &HashSet<String>,
        tx: flume::Sender<MenuEvent>,
    ) {
        let mut guard = lock_or_recover(&self.routes);
        for item_id in item_ids {
            guard.entry(item_id.clone()).or_default().push(RouteEntry {
                handle_id,
                tx: tx.clone(),
                is_check: check_ids.contains(item_id),
            });
        }
    }

    fn unregister(&self, handle_id: u64, item_ids: &HashSet<String>) {
        let mut guard = lock_or_recover(&self.routes);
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
        let routes: Vec<RouteEntry> = {
            let guard = lock_or_recover(&self.routes);
            let Some(entries) = guard.get(item_id) else {
                return false;
            };
            entries.clone()
        };

        // Read `CheckMenuItem::is_checked()` after releasing the router lock. muda already
        // toggles the item before emitting the event, so flipping a cached bool reports a stale
        // opposite state whenever `set_checked` and the platform disagree.
        for entry in routes {
            let mapped = if entry.is_check {
                MenuEvent::CheckToggled {
                    id: item_id.to_owned(),
                    checked: check_item_is_checked(entry.handle_id, item_id).unwrap_or(false),
                }
            } else {
                MenuEvent::ItemClicked {
                    id: item_id.to_owned(),
                }
            };
            let _ = entry.tx.try_send(mapped);
        }
        true
    }
}

fn check_item_is_checked(handle_id: u64, item_id: &str) -> Option<bool> {
    MAIN_THREAD_MENUS
        .try_with(|tls| {
            let borrow = tls.try_borrow().ok()?;
            let store = borrow.stores.get(&handle_id)?;
            match store.items.get(item_id)? {
                NativeItemRef::Check(item) => Some(item.is_checked()),
                NativeItemRef::Action(_) | NativeItemRef::Submenu(_) => None,
            }
        })
        .ok()
        .flatten()
}

static NATIVE_MENU_ROUTER: OnceLock<Arc<NativeMenuRouter>> = OnceLock::new();

fn native_menu_router() -> &'static Arc<NativeMenuRouter> {
    NATIVE_MENU_ROUTER.get_or_init(|| {
        let router = Arc::new(NativeMenuRouter::default());
        let menu_router = Arc::clone(&router);
        // Hold the process-wide lock for the whole swap. `set_event_handler` replaces the only
        // handler muda keeps, so we chain `previous` instead of dropping tray (or another plugin).
        with_menu_event_handler_lock(|| {
            let previous = muda::MenuEvent::set_event_handler(None);
            muda::MenuEvent::set_event_handler(Some(Arc::new(move |event| {
                if !menu_router.dispatch_menu_event(&event)
                    && let Some(prev) = &previous
                {
                    prev(event);
                }
            })));
        });
        router
    })
}

#[derive(Debug)]
struct AttachedWindows<T: Copy> {
    handles: BTreeMap<String, T>,
    order: Vec<String>,
}

impl<T: Copy> Default for AttachedWindows<T> {
    fn default() -> Self {
        Self {
            handles: BTreeMap::new(),
            order: Vec::new(),
        }
    }
}

impl<T: Copy> AttachedWindows<T> {
    fn attach(&mut self, window_id: &str, handle: T) {
        self.handles.insert(window_id.to_string(), handle);
        self.order.retain(|existing| existing != window_id);
        self.order.push(window_id.to_string());
    }

    fn detach(&mut self, window_id: &str) -> Option<T> {
        self.order.retain(|existing| existing != window_id);
        self.handles.remove(window_id)
    }

    fn active(&self) -> Option<(&str, T)> {
        let id = self.order.last()?;
        let handle = *self.handles.get(id)?;
        Some((id.as_str(), handle))
    }

    fn clear(&mut self) {
        self.handles.clear();
        self.order.clear();
    }
}

#[derive(Default)]
struct PendingReapState {
    owners: HashMap<u64, ThreadId>,
    pending: HashMap<ThreadId, Vec<u64>>,
}

#[derive(Default)]
struct PendingMenuReaps {
    state: Mutex<PendingReapState>,
}

impl PendingMenuReaps {
    fn record_owner(&self, handle_id: u64, owner_thread: ThreadId) {
        let mut guard = lock_or_recover(&self.state);
        guard.owners.insert(handle_id, owner_thread);
    }

    fn remove_owner_for_drop(&self, handle_id: u64) {
        let mut guard = lock_or_recover(&self.state);
        guard.owners.remove(&handle_id);
    }

    fn enqueue_if_live_for_drop(&self, owner_thread: ThreadId, handle_id: u64) -> bool {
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
        let mut guard = lock_or_recover(&self.state);
        guard.pending.remove(&thread_id).unwrap_or_default()
    }

    fn clear_thread_for_drop(&self, thread_id: ThreadId) {
        let mut guard = lock_or_recover(&self.state);
        guard.owners.retain(|_, owner| *owner != thread_id);
        guard.pending.remove(&thread_id);
    }
}

static PENDING_MENU_REAPS: OnceLock<PendingMenuReaps> = OnceLock::new();

fn pending_menu_reaps() -> &'static PendingMenuReaps {
    PENDING_MENU_REAPS.get_or_init(PendingMenuReaps::default)
}

enum NativeItemRef {
    Action(muda::MenuItem),
    Check(muda::CheckMenuItem),
    Submenu(muda::Submenu),
}

impl NativeItemRef {
    fn is_enabled(&self) -> bool {
        match self {
            Self::Action(entry) => entry.is_enabled(),
            Self::Check(entry) => entry.is_enabled(),
            Self::Submenu(entry) => entry.is_enabled(),
        }
    }
}

struct NativeMenuStore {
    menu_bar: Option<muda::Menu>,
    context_menus: HashMap<String, muda::Menu>,
    items: HashMap<String, NativeItemRef>,
    parent_submenus: HashMap<String, String>,
    #[cfg(target_os = "macos")]
    nsviews: AttachedWindows<*const std::ffi::c_void>,
    #[cfg(target_os = "macos")]
    attached_nsapp: bool,
    #[cfg(target_os = "windows")]
    hwnds: AttachedWindows<isize>,
    #[cfg(target_os = "windows")]
    attached_menu_window: Option<(String, isize)>,
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    windows: AttachedWindows<()>,
}

impl NativeMenuStore {
    fn is_effectively_enabled(&self, id: &str) -> bool {
        let mut current = Some(id);
        let mut steps = 0usize;
        while let Some(node_id) = current {
            if steps > MAX_SUBMENU_DEPTH.saturating_add(1) {
                return false;
            }
            let Some(item) = self.items.get(node_id) else {
                return false;
            };
            if !item.is_enabled() {
                return false;
            }
            current = self.parent_submenus.get(node_id).map(String::as_str);
            steps += 1;
        }
        true
    }
}

#[derive(Default)]
struct MainThreadMenuStore {
    stores: HashMap<u64, NativeMenuStore>,
}

impl Drop for MainThreadMenuStore {
    fn drop(&mut self) {
        let stores: Vec<(u64, NativeMenuStore)> = self.stores.drain().collect();
        for (handle_id, store) in stores {
            teardown_native_store(handle_id, store);
        }
        if let Some(queue) = PENDING_MENU_REAPS.get() {
            queue.clear_thread_for_drop(std::thread::current().id());
        }
    }
}

thread_local! {
    // `muda` menu objects are thread-affine (!Send); keeping them in main-thread TLS allows
    // `MenuPlugin` to stay `Send + 'static` without unsafe Send wrappers.
    static MAIN_THREAD_MENUS: RefCell<MainThreadMenuStore> =
        RefCell::new(MainThreadMenuStore::default());

    // Guards against re-entrant modal OS context menu invocations on the same main thread
    // while `show_context_menu_for_nsview` / `show_context_menu_for_hwnd` runs a nested loop.
    static NATIVE_POPUP_IN_PROGRESS: Cell<bool> = const { Cell::new(false) };
}

struct NativePopupGuard;

impl NativePopupGuard {
    fn try_enter() -> Result<Self, MenuError> {
        let already_open = NATIVE_POPUP_IN_PROGRESS.with(|flag| flag.replace(true));
        if already_open {
            return Err(MenuError::BackendFailed(
                "a native context menu popup is already in progress on this thread".to_string(),
            ));
        }
        Ok(Self)
    }
}

impl Drop for NativePopupGuard {
    fn drop(&mut self) {
        let _ = NATIVE_POPUP_IN_PROGRESS.try_with(|flag| flag.set(false));
    }
}

static NEXT_MENU_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

fn drain_pending_reaps_on_current_thread() -> usize {
    let thread_id = std::thread::current().id();
    // Acquire TLS mutable borrow before dequeuing pending IDs so a concurrent borrow never
    // discards handle IDs, and move removed stores out before teardown to avoid RefCell re-entrancy.
    let removed_stores: Vec<(u64, NativeMenuStore)> = MAIN_THREAD_MENUS
        .try_with(|tls| {
            let Ok(mut borrow) = tls.try_borrow_mut() else {
                return Vec::new();
            };
            let pending = pending_menu_reaps().take_for_thread(thread_id);
            pending
                .into_iter()
                .filter_map(|handle_id| borrow.stores.remove(&handle_id).map(|st| (handle_id, st)))
                .collect()
        })
        .unwrap_or_default();
    let count = removed_stores.len();
    for (handle_id, store) in removed_stores {
        teardown_native_store(handle_id, store);
    }
    count
}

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
        let _ = drain_pending_reaps_on_current_thread();
        MAIN_THREAD_MENUS
            .try_with(|tls| {
                let Ok(mut borrow) = tls.try_borrow_mut() else {
                    return Err(MenuError::BackendFailed(
                        "main-thread menu store is already mutably borrowed".to_string(),
                    ));
                };
                let store = borrow
                    .stores
                    .get_mut(&self.handle_id)
                    .ok_or(MenuError::NotInitialized)?;
                f(store)
            })
            .unwrap_or(Err(MenuError::NotInitialized))
    }
}

impl Drop for NativeMenuHandle {
    fn drop(&mut self) {
        self.router.unregister(self.handle_id, &self.item_ids);
        if std::thread::current().id() == self.owner_thread {
            let removed = MAIN_THREAD_MENUS.try_with(|tls| {
                tls.try_borrow_mut()
                    .ok()
                    .map(|mut borrow| borrow.stores.remove(&self.handle_id))
            });
            match removed {
                Ok(Some(maybe_store)) => {
                    pending_menu_reaps().remove_owner_for_drop(self.handle_id);
                    if let Some(store) = maybe_store {
                        teardown_native_store(self.handle_id, store);
                    }
                    let _ = drain_pending_reaps_on_current_thread();
                }
                Ok(None) | Err(_) => {
                    let _ = pending_menu_reaps()
                        .enqueue_if_live_for_drop(self.owner_thread, self.handle_id);
                }
            }
        } else {
            let _ =
                pending_menu_reaps().enqueue_if_live_for_drop(self.owner_thread, self.handle_id);
        }
    }
}

fn teardown_native_store(handle_id: u64, mut store: NativeMenuStore) {
    #[cfg(not(target_os = "windows"))]
    let _ = handle_id;

    #[cfg(target_os = "macos")]
    {
        store.nsviews.clear();
        if store.attached_nsapp
            && let Some(menu_bar) = &store.menu_bar
        {
            menu_bar.remove_for_nsapp();
        }
    }

    #[cfg(target_os = "windows")]
    {
        cancel_deferred_win_popups_for_handle(handle_id);
        if let (Some((win_id, hwnd)), Some(menu_bar)) =
            (store.attached_menu_window.take(), &store.menu_bar)
            && store.hwnds.handles.get(&win_id).copied() == Some(hwnd)
        {
            // SAFETY: `hwnd` belongs to a window still open in `store.hwnds` where
            // `init_for_hwnd` succeeded and no `WindowClosed` detachment occurred.
            let _ = unsafe { menu_bar.remove_for_hwnd(hwnd) };
        }
        store.hwnds.clear();
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        store.windows.clear();
    }

    let _ = store.menu_bar.take();
    store.context_menus.clear();
    store.items.clear();
    store.parent_submenus.clear();
}

impl MenuHandle for NativeMenuHandle {
    fn attach_window(&mut self, window: &WindowHandleRef<'_>) -> Result<(), MenuError> {
        let window_id = window.window_id();
        self.with_store(|store| {
            let Some(raw) = window.raw_window_handle() else {
                return Ok(());
            };
            attach_platform_window(store, window_id, raw)
        })
    }

    fn detach_window(&mut self, window_id: &str) {
        if std::thread::current().id() != self.owner_thread {
            return;
        }
        let _ = drain_pending_reaps_on_current_thread();
        let _ = MAIN_THREAD_MENUS.try_with(|tls| {
            if let Ok(mut borrow) = tls.try_borrow_mut()
                && let Some(store) = borrow.stores.get_mut(&self.handle_id)
            {
                detach_platform_window(store, window_id);
            }
        });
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
        Ok(())
    }

    fn set_label(&mut self, id: &str, label: &str) -> Result<(), MenuError> {
        validate_menu_label(id, label)?;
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
        validate_finite_position("popup", position)?;
        let popup_guard = NativePopupGuard::try_enter()?;
        // Validate `menu_id` and active attached window handle synchronously under TLS, then
        // defer the modal OS context-menu tracking loop onto the next main/UI runloop turn so
        // `MenuPlugin::on_event` returns immediately without holding `Mutex<AppLifecycle>`.
        let (menu, target) = self.with_store(|store| {
            let Some(menu) = store.context_menus.get(menu_id) else {
                return Err(MenuError::ContextMenuNotFound {
                    id: menu_id.to_string(),
                });
            };
            let target = resolve_popup_target(store)?;
            Ok((menu.clone(), target))
        })?;

        schedule_deferred_platform_context_menu(
            self.handle_id,
            menu_id.to_string(),
            menu,
            target,
            position,
            self.event_tx.clone(),
            popup_guard,
        )
    }

    fn trigger_item(&mut self, id: &str) -> Result<bool, MenuError> {
        let maybe_event = self.with_store(|store| {
            let Some(item) = store.items.get(id) else {
                return Err(MenuError::ItemNotFound { id: id.to_string() });
            };
            if matches!(item, NativeItemRef::Submenu(_)) {
                return Err(MenuError::BackendFailed(format!(
                    "submenu `{id}` cannot be triggered directly as a leaf action"
                )));
            }
            if !store.is_effectively_enabled(id) {
                return Ok(None);
            }
            let Some(item) = store.items.get(id) else {
                return Err(MenuError::ItemNotFound { id: id.to_string() });
            };
            match item {
                NativeItemRef::Action(_) => Ok(Some(MenuEvent::ItemClicked { id: id.to_string() })),
                NativeItemRef::Check(entry) => {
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
        self.event_tx
            .try_send(event)
            .map_err(|err| MenuError::BackendFailed(err.to_string()))?;
        Ok(true)
    }
}

#[cfg(target_os = "macos")]
fn attach_platform_window(
    store: &mut NativeMenuStore,
    window_id: &str,
    raw: raw_window_handle::RawWindowHandle,
) -> Result<(), MenuError> {
    if let raw_window_handle::RawWindowHandle::AppKit(handle) = raw {
        store.nsviews.attach(
            window_id,
            handle.ns_view.as_ptr().cast::<std::ffi::c_void>(),
        );
        if let Some(menu_bar) = &store.menu_bar
            && !store.attached_nsapp
        {
            menu_bar.init_for_nsapp();
            store.attached_nsapp = true;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn detach_platform_window(store: &mut NativeMenuStore, window_id: &str) {
    store.nsviews.detach(window_id);
}

#[cfg(target_os = "windows")]
fn attach_platform_window(
    store: &mut NativeMenuStore,
    window_id: &str,
    raw: raw_window_handle::RawWindowHandle,
) -> Result<(), MenuError> {
    if let raw_window_handle::RawWindowHandle::Win32(handle) = raw {
        let hwnd = handle.hwnd.get();
        if store.hwnds.handles.get(window_id).copied() != Some(hwnd) {
            // Evict any superseded HWND before `init_for_hwnd` so a failed re-attach never
            // leaves a destroyed/stale HWND registered for `window_id`.
            store.hwnds.detach(window_id);
            if store
                .attached_menu_window
                .as_ref()
                .is_some_and(|(id, prev_hwnd)| id == window_id && *prev_hwnd != hwnd)
            {
                store.attached_menu_window = None;
            }
        }
        if let Some(menu_bar) = &store.menu_bar {
            let already_attached = store
                .attached_menu_window
                .as_ref()
                .is_some_and(|(id, prev_hwnd)| id == window_id && *prev_hwnd == hwnd);
            if !already_attached {
                if let Some((prev_id, prev_hwnd)) = store.attached_menu_window.take()
                    && prev_id != window_id
                    && store.hwnds.handles.get(&prev_id).copied() == Some(prev_hwnd)
                {
                    // SAFETY: `prev_hwnd` belongs to a different window that is still open
                    // in `store.hwnds` and was previously attached by `init_for_hwnd`.
                    let _ = unsafe { menu_bar.remove_for_hwnd(prev_hwnd) };
                }
                // SAFETY: `hwnd` comes directly from the host's live `WindowHandleRef`.
                unsafe { menu_bar.init_for_hwnd(hwnd) }
                    .map_err(|err| MenuError::BackendFailed(err.to_string()))?;
                store.attached_menu_window = Some((window_id.to_string(), hwnd));
            }
        }
        store.hwnds.attach(window_id, hwnd);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn detach_platform_window(store: &mut NativeMenuStore, window_id: &str) {
    store.hwnds.detach(window_id);
    if store
        .attached_menu_window
        .as_ref()
        .is_some_and(|(attached_id, _)| attached_id == window_id)
    {
        // Never call `remove_for_hwnd` on a window that has already closed/destroyed its HWND.
        store.attached_menu_window = None;
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn attach_platform_window(
    store: &mut NativeMenuStore,
    window_id: &str,
    _raw: raw_window_handle::RawWindowHandle,
) -> Result<(), MenuError> {
    store.windows.attach(window_id, ());
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn detach_platform_window(store: &mut NativeMenuStore, window_id: &str) {
    store.windows.detach(window_id);
}

#[cfg(target_os = "macos")]
struct PopupTarget {
    window_id: String,
    nsview: *const std::ffi::c_void,
}

#[cfg(all(target_os = "macos", test))]
fn resolve_live_nsview(store: &NativeMenuStore) -> Result<*const std::ffi::c_void, MenuError> {
    store.nsviews.active().map(|(_, ptr)| ptr).ok_or_else(|| {
        MenuError::BackendFailed(
            "no live native NSView attached; call on_window_ready before popping up a context menu"
                .to_string(),
        )
    })
}

#[cfg(target_os = "macos")]
fn resolve_popup_target(store: &NativeMenuStore) -> Result<PopupTarget, MenuError> {
    let (win_id, nsview) = store.nsviews.active().ok_or_else(|| {
        MenuError::BackendFailed(
            "no live native NSView attached; call on_window_ready before popping up a context menu"
                .to_string(),
        )
    })?;
    Ok(PopupTarget {
        window_id: win_id.to_string(),
        nsview,
    })
}

#[cfg(target_os = "macos")]
fn schedule_deferred_platform_context_menu(
    handle_id: u64,
    menu_id: String,
    menu: muda::Menu,
    target: PopupTarget,
    position: Option<(f32, f32)>,
    event_tx: flume::Sender<MenuEvent>,
    popup_guard: NativePopupGuard,
) -> Result<(), MenuError> {
    use std::ffi::c_void;

    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: unsafe extern "C" fn(*mut c_void),
        );
    }

    struct DeferredMacPopup {
        handle_id: u64,
        menu_id: String,
        menu: muda::Menu,
        window_id: String,
        nsview_addr: usize,
        position: Option<(f32, f32)>,
        event_tx: flume::Sender<MenuEvent>,
        _popup_guard: NativePopupGuard,
    }

    unsafe extern "C" fn run_deferred_mac_popup(raw_ctx: *mut c_void) {
        // SAFETY: `raw_ctx` was allocated via `Box::into_raw` in `schedule_deferred_platform_context_menu`
        // and runs on the AppKit main queue where `muda::Menu` and `NativePopupGuard` are thread-affine.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let payload = unsafe { Box::from_raw(raw_ctx.cast::<DeferredMacPopup>()) };
            let nsview = payload.nsview_addr as *const c_void;
            let still_attached = MAIN_THREAD_MENUS
                .try_with(|tls| {
                    let Ok(borrow) = tls.try_borrow() else {
                        return false;
                    };
                    borrow
                        .stores
                        .get(&payload.handle_id)
                        .and_then(|st| st.nsviews.handles.get(&payload.window_id).copied())
                        == Some(nsview)
                })
                .unwrap_or(false);
            if !still_attached {
                return;
            }
            let pos = payload
                .position
                .map(|(x, y)| muda::dpi::LogicalPosition::new(f64::from(x), f64::from(y)).into());
            // SAFETY: `nsview` was verified still attached in `MAIN_THREAD_MENUS` on the main queue,
            // and `Mutex<AppLifecycle>` has already been released by the preceding `on_event` turn.
            unsafe {
                payload.menu.show_context_menu_for_nsview(nsview, pos);
            }
            let (x, y) = match payload.position {
                Some((px, py)) => (Some(px), Some(py)),
                None => (None, None),
            };
            let _ = payload.event_tx.try_send(MenuEvent::ContextMenuOpened {
                id: payload.menu_id.clone(),
                x,
                y,
            });
        }));
    }

    let boxed = Box::new(DeferredMacPopup {
        handle_id,
        menu_id,
        menu,
        window_id: target.window_id,
        nsview_addr: target.nsview as usize,
        position,
        event_tx,
        _popup_guard: popup_guard,
    });
    // SAFETY: `_dispatch_main_q` is GCD's static main queue symbol in libSystem, and `boxed`
    // transfers exclusive ownership to `run_deferred_mac_popup`.
    unsafe {
        dispatch_async_f(
            std::ptr::addr_of!(_dispatch_main_q),
            Box::into_raw(boxed).cast::<c_void>(),
            run_deferred_mac_popup,
        );
    }
    Ok(())
}

#[cfg(target_os = "windows")]
struct PopupTarget {
    window_id: String,
    hwnd: isize,
}

#[cfg(target_os = "windows")]
fn resolve_popup_target(store: &NativeMenuStore) -> Result<PopupTarget, MenuError> {
    let (win_id, hwnd) = store.hwnds.active().ok_or_else(|| {
        MenuError::BackendFailed(
            "no live native Win32 HWND attached; call on_window_ready before popping up a context menu"
                .to_string(),
        )
    })?;
    Ok(PopupTarget {
        window_id: win_id.to_string(),
        hwnd,
    })
}

#[cfg(target_os = "windows")]
struct DeferredWinPopup {
    handle_id: u64,
    menu_id: String,
    menu: muda::Menu,
    window_id: String,
    hwnd: isize,
    position: Option<(f32, f32)>,
    event_tx: flume::Sender<MenuEvent>,
    _popup_guard: NativePopupGuard,
}

#[cfg(target_os = "windows")]
thread_local! {
    static DEFERRED_WIN_POPUPS: RefCell<HashMap<usize, DeferredWinPopup>> =
        RefCell::new(HashMap::new());
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
unsafe extern "system" {
    fn SetTimer(
        hwnd: isize,
        id_event: usize,
        elapse: u32,
        timer_func: Option<unsafe extern "system" fn(isize, u32, usize, u32)>,
    ) -> usize;
    fn KillTimer(hwnd: isize, id_event: usize) -> i32;
}

#[cfg(target_os = "windows")]
fn cancel_deferred_win_popups_for_handle(handle_id: u64) {
    let cancelled: Vec<(usize, DeferredWinPopup)> = DEFERRED_WIN_POPUPS
        .try_with(|tls| {
            let Ok(mut map) = tls.try_borrow_mut() else {
                return Vec::new();
            };
            let timer_ids: Vec<usize> = map
                .iter()
                .filter_map(|(timer_id, popup)| (popup.handle_id == handle_id).then_some(*timer_id))
                .collect();
            timer_ids
                .into_iter()
                .filter_map(|tid| map.remove(&tid).map(|popup| (tid, popup)))
                .collect()
        })
        .unwrap_or_default();
    for (timer_id, popup) in cancelled {
        // SAFETY: `timer_id` is an active thread timer allocated on this thread via `SetTimer(0, ...)`.
        unsafe {
            let _ = KillTimer(0, timer_id);
        }
        drop(popup);
    }
}

#[cfg(target_os = "windows")]
fn schedule_deferred_platform_context_menu(
    handle_id: u64,
    menu_id: String,
    menu: muda::Menu,
    target: PopupTarget,
    position: Option<(f32, f32)>,
    event_tx: flume::Sender<MenuEvent>,
    popup_guard: NativePopupGuard,
) -> Result<(), MenuError> {
    unsafe extern "system" fn run_deferred_win_popup(
        _hwnd: isize,
        _msg: u32,
        id_event: usize,
        _time: u32,
    ) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: `id_event` is the thread timer identifier returned by `SetTimer(0, ...)`.
            unsafe {
                let _ = KillTimer(0, id_event);
            }
            let maybe_payload = DEFERRED_WIN_POPUPS
                .try_with(|tls| tls.borrow_mut().remove(&id_event))
                .ok()
                .flatten();
            let Some(payload) = maybe_payload else {
                return;
            };
            let still_attached = MAIN_THREAD_MENUS
                .try_with(|tls| {
                    let Ok(borrow) = tls.try_borrow() else {
                        return false;
                    };
                    borrow
                        .stores
                        .get(&payload.handle_id)
                        .and_then(|st| st.hwnds.handles.get(&payload.window_id).copied())
                        == Some(payload.hwnd)
                })
                .unwrap_or(false);
            if !still_attached {
                return;
            }
            let pos = payload
                .position
                .map(|(x, y)| muda::dpi::LogicalPosition::new(f64::from(x), f64::from(y)).into());
            // SAFETY: `payload.hwnd` was verified still attached on the UI thread after `on_event` returned.
            unsafe {
                payload.menu.show_context_menu_for_hwnd(payload.hwnd, pos);
            }
            let (x, y) = match payload.position {
                Some((px, py)) => (Some(px), Some(py)),
                None => (None, None),
            };
            let _ = payload.event_tx.try_send(MenuEvent::ContextMenuOpened {
                id: payload.menu_id.clone(),
                x,
                y,
            });
        }));
    }

    // SAFETY: `SetTimer(0, 0, 10, ...)` posts `WM_TIMER` to the calling UI thread's message queue.
    let timer_id = unsafe { SetTimer(0, 0, 10, Some(run_deferred_win_popup)) };
    if timer_id == 0 {
        return Err(MenuError::BackendFailed(
            "failed to schedule deferred Win32 context menu popup timer".to_string(),
        ));
    }
    DEFERRED_WIN_POPUPS.with(|tls| {
        tls.borrow_mut().insert(
            timer_id,
            DeferredWinPopup {
                handle_id,
                menu_id,
                menu,
                window_id: target.window_id,
                hwnd: target.hwnd,
                position,
                event_tx,
                _popup_guard: popup_guard,
            },
        );
    });
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
struct PopupTarget;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn resolve_popup_target(store: &NativeMenuStore) -> Result<PopupTarget, MenuError> {
    if store.windows.active().is_none() {
        return Err(MenuError::BackendFailed(
            "no live native window attached; call on_window_ready before popping up a context menu"
                .to_string(),
        ));
    }
    Ok(PopupTarget)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn schedule_deferred_platform_context_menu(
    _handle_id: u64,
    _menu_id: String,
    _menu: muda::Menu,
    _target: PopupTarget,
    _position: Option<(f32, f32)>,
    _event_tx: flume::Sender<MenuEvent>,
    _popup_guard: NativePopupGuard,
) -> Result<(), MenuError> {
    Err(MenuError::BackendFailed(
        "native context menu popup is not supported for raw-window-handle on Linux".to_string(),
    ))
}

/// Native `muda` menus are implemented for macOS and Windows only.
pub const NATIVE_MENU_TARGETS: &[TargetPlatform] =
    &[TargetPlatform::Macos, TargetPlatform::Windows];

/// Native desktop menu backend wrapping `muda` for menu bars and context menus.
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeMenuBackend;

impl NativeMenuBackend {
    pub fn new() -> Self {
        Self
    }

    /// Reaps any native menu stores owned by the current thread whose handles were dropped off-thread.
    pub fn drain_pending_reaps() -> usize {
        drain_pending_reaps_on_current_thread()
    }
}

#[cfg(target_os = "macos")]
fn is_macos_main_thread() -> bool {
    unsafe extern "C" {
        fn pthread_main_np() -> std::ffi::c_int;
    }
    // SAFETY: `pthread_main_np` is a thread-safe libSystem query taking no arguments.
    unsafe { pthread_main_np() != 0 }
}

impl MenuBackend for NativeMenuBackend {
    fn create(&self, config: &MenuConfig) -> Result<CreatedMenu, MenuError> {
        let _ = drain_pending_reaps_on_current_thread();
        config.validate()?;
        #[cfg(target_os = "macos")]
        if (config.menu_bar.is_some() || !config.context_menus.is_empty())
            && !is_macos_main_thread()
        {
            return Err(MenuError::BackendFailed(
                "native macOS menus must be created on the main AppKit thread".to_string(),
            ));
        }

        let mut items = HashMap::new();
        let mut parent_submenus = HashMap::new();
        let menu_bar = match &config.menu_bar {
            Some(bar) => {
                index_parent_submenus(&bar.items, None, &mut parent_submenus);
                Some(build_muda_menu(&bar.items, &mut items)?)
            }
            None => None,
        };

        let mut context_menus = HashMap::with_capacity(config.context_menus.len());
        for ctx_menu in &config.context_menus {
            index_parent_submenus(&ctx_menu.items, None, &mut parent_submenus);
            let built = build_muda_menu(&ctx_menu.items, &mut items)?;
            context_menus.insert(ctx_menu.id.clone(), built);
        }

        let router = Arc::clone(native_menu_router());
        let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let owner_thread = std::thread::current().id();
        let item_ids = config.collect_clickable_item_ids();
        let check_ids: HashSet<String> = config.collect_check_item_states().into_keys().collect();
        let (tx, rx) = flume::bounded(NATIVE_EVENT_CHANNEL_CAPACITY);

        let store = NativeMenuStore {
            menu_bar,
            context_menus,
            items,
            parent_submenus,
            #[cfg(target_os = "macos")]
            nsviews: AttachedWindows::default(),
            #[cfg(target_os = "macos")]
            attached_nsapp: false,
            #[cfg(target_os = "windows")]
            hwnds: AttachedWindows::default(),
            #[cfg(target_os = "windows")]
            attached_menu_window: None,
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            windows: AttachedWindows::default(),
        };
        // Insert into TLS first so a concurrent borrow or thread teardown fails cleanly without
        // leaving orphaned entries in `PENDING_MENU_REAPS` or `NativeMenuRouter`.
        MAIN_THREAD_MENUS
            .try_with(|tls| {
                let Ok(mut borrow) = tls.try_borrow_mut() else {
                    return Err(MenuError::BackendFailed(
                        "main-thread menu store is already mutably borrowed".to_string(),
                    ));
                };
                borrow.stores.insert(handle_id, store);
                Ok(())
            })
            .unwrap_or_else(|_| {
                Err(MenuError::BackendFailed(
                    "main-thread menu store is unavailable during thread teardown".to_string(),
                ))
            })?;

        pending_menu_reaps().record_owner(handle_id, owner_thread);
        router.register(handle_id, &item_ids, &check_ids, tx.clone());

        Ok(CreatedMenu {
            handle: Box::new(NativeMenuHandle {
                handle_id,
                owner_thread,
                item_ids,
                event_tx: tx,
                router,
            }),
            event_source: Box::new(ChannelMenuEventSource::new(rx)),
        })
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        // Linux native menus are not implemented (`show_context_menu` returns BackendFailed).
        NATIVE_MENU_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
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
    use crate::MenuBarConfig;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    fn empty_native_store() -> NativeMenuStore {
        NativeMenuStore {
            menu_bar: None,
            context_menus: HashMap::new(),
            items: HashMap::new(),
            parent_submenus: HashMap::new(),
            #[cfg(target_os = "macos")]
            nsviews: AttachedWindows::default(),
            #[cfg(target_os = "macos")]
            attached_nsapp: false,
            #[cfg(target_os = "windows")]
            hwnds: AttachedWindows::default(),
            #[cfg(target_os = "windows")]
            attached_menu_window: None,
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            windows: AttachedWindows::default(),
        }
    }

    fn install_check_item(handle_id: u64, id: &str, checked: bool) -> muda::CheckMenuItem {
        let item = muda::CheckMenuItem::with_id(id, id, true, checked, None);
        MAIN_THREAD_MENUS.with(|tls| {
            let mut borrow = tls.borrow_mut();
            let store = borrow
                .stores
                .entry(handle_id)
                .or_insert_with(empty_native_store);
            store
                .items
                .insert(id.to_string(), NativeItemRef::Check(item.clone()));
        });
        item
    }

    fn remove_test_stores(ids: &[u64]) {
        MAIN_THREAD_MENUS.with(|tls| {
            let mut borrow = tls.borrow_mut();
            for id in ids {
                borrow.stores.remove(id);
            }
        });
    }

    #[test]
    fn native_menu_router_reports_live_check_state_without_flipping_a_cache() {
        let handle_a = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let handle_b = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let router = NativeMenuRouter::default();
        let (tx_a, rx_a) = flume::bounded(8);
        let (tx_b, rx_b) = flume::bounded(8);

        let wrap = install_check_item(handle_a, "wrap", false);
        let items_a = HashSet::from(["save".to_string(), "wrap".to_string()]);
        let checks_a = HashSet::from(["wrap".to_string()]);
        let items_b = HashSet::from(["export".to_string()]);
        let checks_b = HashSet::new();

        router.register(handle_a, &items_a, &checks_a, tx_a);
        router.register(handle_b, &items_b, &checks_b, tx_b);

        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("save"),
        }));
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("wrap"),
        }));
        // A second event must keep reporting the live checked bit, not toggle a cached bool.
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("wrap"),
        }));
        wrap.set_checked(true);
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
        assert_eq!(
            rx_a.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "wrap".to_string(),
                checked: true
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

        router.unregister(handle_a, &items_a);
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
        remove_test_stores(&[handle_a, handle_b]);
    }

    #[test]
    fn native_menu_router_isolates_shared_ids_and_handles_full_channels() {
        let handle_a = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let handle_b = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let router = NativeMenuRouter::default();
        let (tx_a, rx_a) = flume::bounded(1);
        let (tx_b, rx_b) = flume::bounded(4);

        let wrap_a = install_check_item(handle_a, "wrap", false);
        let _wrap_b = install_check_item(handle_b, "wrap", true);
        let shared = HashSet::from(["save".to_string(), "wrap".to_string()]);
        let checks = HashSet::from(["wrap".to_string()]);
        router.register(handle_a, &shared, &checks, tx_a);
        router.register(handle_b, &shared, &checks, tx_b);

        // Platform state is per item. Updating handle A must not change handle B's check.
        wrap_a.set_checked(true);

        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("wrap"),
        }));
        // rx_a is now full (capacity 1); handle B must still receive subsequent events cleanly.
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("save"),
        }));

        assert_eq!(
            rx_a.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "wrap".to_string(),
                checked: true
            })
        );
        assert_eq!(rx_a.try_recv(), Err(flume::TryRecvError::Empty));

        assert_eq!(
            rx_b.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "wrap".to_string(),
                checked: true
            })
        );
        assert_eq!(
            rx_b.try_recv(),
            Ok(MenuEvent::ItemClicked {
                id: "save".to_string()
            })
        );
        assert_eq!(rx_b.try_recv(), Err(flume::TryRecvError::Empty));

        router.unregister(handle_a, &shared);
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
        remove_test_stores(&[handle_a, handle_b]);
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
        router.register(handle_id, &item_ids, &HashSet::new(), tx.clone());

        let owner_thread = std::thread::current().id();
        pending_menu_reaps().record_owner(handle_id, owner_thread);
        let store = empty_native_store();
        MAIN_THREAD_MENUS.with(|tls| {
            tls.borrow_mut().stores.insert(handle_id, store);
        });

        let mut handle = NativeMenuHandle {
            handle_id,
            owner_thread,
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
            handle.set_label("save", "Bad\0Label"),
            Err(MenuError::InvalidPayload { ref kind, .. }) if kind == "label"
        ));
        assert!(matches!(
            handle.set_label("missing", "Save"),
            Err(MenuError::ItemNotFound { ref id }) if id == "missing"
        ));
        assert!(matches!(
            handle.popup_context_menu("missing-ctx", Some((f32::NAN, 0.0))),
            Err(MenuError::InvalidPayload { ref kind, .. }) if kind == "popup"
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
            MAIN_THREAD_MENUS.with(|tls| !tls.borrow().stores.contains_key(&handle_id));
        assert!(store_removed, "Drop must remove NativeMenuStore from TLS");
        assert!(!router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("save"),
        }));
    }

    #[test]
    fn attached_windows_tracks_multi_window_lifetimes_and_falls_back_on_detach() {
        let mut windows = AttachedWindows::<usize>::default();
        assert_eq!(windows.active(), None);

        windows.attach("main", 100);
        windows.attach("inspector", 200);
        assert_eq!(windows.active(), Some(("inspector", 200)));
        assert_eq!(windows.handles.get("main").copied(), Some(100));

        // Closing the active window falls back to the remaining live window.
        assert_eq!(windows.detach("inspector"), Some(200));
        assert_eq!(windows.handles.get("inspector").copied(), None);
        assert_eq!(windows.active(), Some(("main", 100)));

        // Re-attaching a window updates its handle and promotes it as most recent.
        windows.attach("editor", 300);
        windows.attach("main", 101);
        assert_eq!(windows.active(), Some(("main", 101)));

        // Closing a non-active window keeps the active window intact.
        assert_eq!(windows.detach("editor"), Some(300));
        assert_eq!(windows.active(), Some(("main", 101)));

        // Closing the last window leaves no live handles.
        assert_eq!(windows.detach("main"), Some(101));
        assert_eq!(windows.active(), None);
        assert_eq!(windows.detach("missing"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_detach_window_prevents_popup_uaf_on_closed_nsviews() {
        use std::ptr::NonNull;

        let router = Arc::new(NativeMenuRouter::default());
        let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let owner_thread = std::thread::current().id();
        let (tx, _rx) = flume::bounded(4);
        pending_menu_reaps().record_owner(handle_id, owner_thread);

        let store = empty_native_store();
        MAIN_THREAD_MENUS.with(|tls| {
            tls.borrow_mut().stores.insert(handle_id, store);
        });

        let mut handle = NativeMenuHandle {
            handle_id,
            owner_thread,
            item_ids: HashSet::new(),
            event_tx: tx,
            router,
        };

        // Synthetic non-null pointers are never dereferenced because `menu_bar` is None and
        // we verify live NSView resolution directly without invoking AppKit on a test worker thread.
        let mut dummy_a = 1u8;
        let mut dummy_b = 2u8;
        let ptr_a = NonNull::from(&mut dummy_a).cast::<std::ffi::c_void>();
        let ptr_b = NonNull::from(&mut dummy_b).cast::<std::ffi::c_void>();

        let raw_a = raw_window_handle::RawWindowHandle::AppKit(
            raw_window_handle::AppKitWindowHandle::new(ptr_a),
        );
        let raw_b = raw_window_handle::RawWindowHandle::AppKit(
            raw_window_handle::AppKitWindowHandle::new(ptr_b),
        );

        // SAFETY: `dummy_a` outlives this handle. The pointer is stored and never dereferenced
        // as an AppKit object.
        let win_a = unsafe { WindowHandleRef::new("win-a", Some(raw_a), None) };
        // SAFETY: `dummy_b` outlives this handle. The pointer is stored and never dereferenced
        // as an AppKit object.
        let win_b = unsafe { WindowHandleRef::new("win-b", Some(raw_b), None) };
        handle.attach_window(&win_a).unwrap();
        handle.attach_window(&win_b).unwrap();

        MAIN_THREAD_MENUS.with(|tls| {
            let borrow = tls.borrow();
            let st = borrow.stores.get(&handle_id).unwrap();
            assert_eq!(resolve_live_nsview(st).unwrap(), ptr_b.as_ptr() as *const _);
        });

        // Detaching "win-b" preserves live "win-a".
        handle.detach_window("win-b");
        MAIN_THREAD_MENUS.with(|tls| {
            let borrow = tls.borrow();
            let st = borrow.stores.get(&handle_id).unwrap();
            assert_eq!(resolve_live_nsview(st).unwrap(), ptr_a.as_ptr() as *const _);
            assert_eq!(st.nsviews.handles.get("win-b").copied(), None);
        });

        // Detaching "win-a" leaves no live NSView; resolution fails cleanly without UAF.
        handle.detach_window("win-a");
        MAIN_THREAD_MENUS.with(|tls| {
            let borrow = tls.borrow();
            let st = borrow.stores.get(&handle_id).unwrap();
            let err = resolve_live_nsview(st)
                .expect_err("popup resolution with all windows closed must fail cleanly");
            assert!(matches!(
                err,
                MenuError::BackendFailed(ref msg) if msg.contains("no live native NSView attached")
            ));
        });
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_detach_window_prevents_popup_uaf_on_closed_hwnds() {
        use std::num::NonZeroIsize;

        let router = Arc::new(NativeMenuRouter::default());
        let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let owner_thread = std::thread::current().id();
        let (tx, _rx) = flume::bounded(4);
        pending_menu_reaps().record_owner(handle_id, owner_thread);

        let mut store = empty_native_store();
        store.attached_menu_window = Some(("win-b".to_string(), 0x2000));
        MAIN_THREAD_MENUS.with(|tls| {
            tls.borrow_mut().stores.insert(handle_id, store);
        });

        let mut handle = NativeMenuHandle {
            handle_id,
            owner_thread,
            item_ids: HashSet::new(),
            event_tx: tx,
            router,
        };

        // Synthetic non-zero HWNDs are never passed to Win32 APIs because `menu_bar` is None
        // and we verify `resolve_popup_target` directly without popping a native Win32 menu.
        let hwnd_a = NonZeroIsize::new(0x1001).expect("non-zero synthetic HWND A");
        let hwnd_b = NonZeroIsize::new(0x2002).expect("non-zero synthetic HWND B");
        let raw_a = raw_window_handle::RawWindowHandle::Win32(
            raw_window_handle::Win32WindowHandle::new(hwnd_a),
        );
        let raw_b = raw_window_handle::RawWindowHandle::Win32(
            raw_window_handle::Win32WindowHandle::new(hwnd_b),
        );

        // SAFETY: Synthetic Win32 HWNDs are only recorded in `AttachedWindows` and never
        // dereferenced or passed to Win32 syscalls when `menu_bar` is `None`.
        let win_a = unsafe { WindowHandleRef::new("win-a", Some(raw_a), None) };
        // SAFETY: Same as `win_a` above.
        let win_b = unsafe { WindowHandleRef::new("win-b", Some(raw_b), None) };
        handle.attach_window(&win_a).unwrap();
        MAIN_THREAD_MENUS.with(|tls| {
            let borrow = tls.borrow();
            let st = borrow.stores.get(&handle_id).unwrap();
            assert_eq!(
                st.attached_menu_window,
                Some(("win-b".to_string(), 0x2000)),
                "attaching a different window must not evict win-b's attached_menu_window"
            );
        });

        handle.attach_window(&win_b).unwrap();
        MAIN_THREAD_MENUS.with(|tls| {
            let mut borrow = tls.borrow_mut();
            let st = borrow.stores.get_mut(&handle_id).unwrap();
            let target = resolve_popup_target(st).expect("active Win32 popup target");
            assert_eq!(target.window_id, "win-b");
            assert_eq!(target.hwnd, hwnd_b.get());
            assert_eq!(
                st.attached_menu_window, None,
                "superseded HWND on re-attach must evict stale attached_menu_window"
            );
            st.attached_menu_window = Some(("win-b".to_string(), hwnd_b.get()));
        });

        handle.attach_window(&win_b).unwrap();
        MAIN_THREAD_MENUS.with(|tls| {
            let mut borrow = tls.borrow_mut();
            let st = borrow.stores.get_mut(&handle_id).unwrap();
            assert_eq!(
                st.attached_menu_window,
                Some(("win-b".to_string(), hwnd_b.get())),
                "re-attaching the same live HWND must preserve attached_menu_window"
            );
            st.attached_menu_window = Some(("win-a".to_string(), hwnd_a.get()));
        });

        // Detaching "win-b" falls back to live "win-a" without clearing win-a's menu ownership.
        handle.detach_window("win-b");
        MAIN_THREAD_MENUS.with(|tls| {
            let borrow = tls.borrow();
            let st = borrow.stores.get(&handle_id).unwrap();
            let target = resolve_popup_target(st).expect("fallback Win32 popup target");
            assert_eq!(target.window_id, "win-a");
            assert_eq!(target.hwnd, hwnd_a.get());
            assert_eq!(st.hwnds.handles.get("win-b").copied(), None);
            assert_eq!(
                st.attached_menu_window,
                Some(("win-a".to_string(), hwnd_a.get())),
                "detaching a non-owning window must preserve win-a's attached_menu_window"
            );
        });

        // Detaching "win-a" clears its attached_menu_window and leaves no live HWND for popups.
        handle.detach_window("win-a");
        MAIN_THREAD_MENUS.with(|tls| {
            let borrow = tls.borrow();
            let st = borrow.stores.get(&handle_id).unwrap();
            assert_eq!(
                st.attached_menu_window, None,
                "detaching the menu-owning window must clear attached_menu_window to prevent UAF"
            );
            assert!(st.hwnds.handles.is_empty());
            let err = resolve_popup_target(st)
                .err()
                .expect("popup resolution with all windows closed must fail cleanly");
            assert!(matches!(
                err,
                MenuError::BackendFailed(ref msg) if msg.contains("no live native Win32 HWND attached")
            ));
        });
    }

    #[test]
    fn cross_thread_drop_queues_pending_reap_without_panicking_and_reaps_on_owner_thread() {
        // Run on a dedicated owner thread so TLS and pending reaps stay isolated from parallel tests.
        std::thread::spawn(|| {
            let owner_thread = std::thread::current().id();
            let router = Arc::new(NativeMenuRouter::default());
            let item_ids = HashSet::from(["cross.save".to_string()]);
            let (tx, _rx) = flume::bounded(4);
            let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);

            router.register(handle_id, &item_ids, &HashSet::new(), tx.clone());
            pending_menu_reaps().record_owner(handle_id, owner_thread);
            let store = empty_native_store();
            MAIN_THREAD_MENUS.with(|tls| {
                tls.borrow_mut().stores.insert(handle_id, store);
            });

            let handle = NativeMenuHandle {
                handle_id,
                owner_thread,
                item_ids,
                event_tx: tx,
                router: Arc::clone(&router),
            };

            // Dropping off the owner thread must not panic (even in debug builds).
            std::thread::spawn(move || drop(handle))
                .join()
                .expect("cross-thread drop of NativeMenuHandle must not panic");

            // Router entries are removed immediately on drop.
            assert!(!router.dispatch_menu_event(&muda::MenuEvent {
                id: muda::MenuId::new("cross.save"),
            }));
            // TLS store remains until owner thread drains pending reaps.
            assert!(MAIN_THREAD_MENUS.with(|tls| tls.borrow().stores.contains_key(&handle_id)));

            // Draining on the owner thread reaps the store cleanly.
            let reaped = NativeMenuBackend::drain_pending_reaps();
            assert_eq!(reaped, 1);
            assert!(!MAIN_THREAD_MENUS.with(|tls| tls.borrow().stores.contains_key(&handle_id)));
            assert_eq!(NativeMenuBackend::drain_pending_reaps(), 0);
        })
        .join()
        .expect("owner thread test must succeed");
    }

    #[test]
    fn pending_reap_queue_prevents_leaks_after_owner_thread_exit() {
        fn insert_empty_store(handle_id: u64) {
            let store = empty_native_store();
            MAIN_THREAD_MENUS.with(|tls| {
                tls.borrow_mut().stores.insert(handle_id, store);
            });
        }

        // 1. Owner thread exits BEFORE off-thread NativeMenuHandle::drop -> real MainThreadMenuStore::drop
        //    clears owner registration so the late off-thread drop does not leak into pending.
        let router_a = Arc::new(NativeMenuRouter::default());
        let items_a = HashSet::from(["exit.before.drop".to_string()]);
        let router_a_clone = Arc::clone(&router_a);
        let items_a_clone = items_a.clone();
        let (tid_a, handle_a) = std::thread::spawn(move || {
            let tid = std::thread::current().id();
            let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
            let (tx, _rx) = flume::bounded(2);
            insert_empty_store(handle_id);
            pending_menu_reaps().record_owner(handle_id, tid);
            router_a_clone.register(handle_id, &items_a_clone, &HashSet::new(), tx.clone());
            let handle = NativeMenuHandle {
                handle_id,
                owner_thread: tid,
                item_ids: items_a_clone,
                event_tx: tx,
                router: router_a_clone,
            };
            (tid, handle)
        })
        .join()
        .expect("owner thread A must exit cleanly");

        drop(handle_a);
        assert!(
            pending_menu_reaps().take_for_thread(tid_a).is_empty(),
            "late off-thread drop after owner thread exit must not enqueue pending reap"
        );
        assert!(!router_a.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("exit.before.drop"),
        }));

        // 2. Off-thread NativeMenuHandle::drop happens BEFORE owner thread exits without draining ->
        //    real MainThreadMenuStore::drop clears the pending queue on thread exit.
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (exit_tx, exit_rx) = std::sync::mpsc::channel();
        let router_b = Arc::new(NativeMenuRouter::default());
        let router_b_clone = Arc::clone(&router_b);
        let owner_b = std::thread::spawn(move || {
            let tid = std::thread::current().id();
            let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
            let item_ids = HashSet::from(["drop.before.exit".to_string()]);
            let (tx, _rx) = flume::bounded(2);
            insert_empty_store(handle_id);
            pending_menu_reaps().record_owner(handle_id, tid);
            router_b_clone.register(handle_id, &item_ids, &HashSet::new(), tx.clone());
            let handle = NativeMenuHandle {
                handle_id,
                owner_thread: tid,
                item_ids,
                event_tx: tx,
                router: router_b_clone,
            };
            ready_tx.send((tid, handle)).unwrap();
            exit_rx.recv().unwrap();
            // Exit without calling drain_pending_reaps().
        });

        let (tid_b, handle_b) = ready_rx.recv().unwrap();
        drop(handle_b);
        exit_tx.send(()).unwrap();
        owner_b.join().expect("owner thread B must exit cleanly");
        assert!(
            pending_menu_reaps().take_for_thread(tid_b).is_empty(),
            "owner thread TLS teardown must clear un-drained pending reaps"
        );

        // 3. Sibling live thread isolation: draining on thread D must not steal thread C's pending reaps.
        let (c_ready_tx, c_ready_rx) = std::sync::mpsc::channel();
        let (c_drain_tx, c_drain_rx) = std::sync::mpsc::channel();
        let (c_result_tx, c_result_rx) = std::sync::mpsc::channel();
        let owner_c = std::thread::spawn(move || {
            let tid = std::thread::current().id();
            let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
            let (tx, _rx) = flume::bounded(2);
            insert_empty_store(handle_id);
            pending_menu_reaps().record_owner(handle_id, tid);
            let handle = NativeMenuHandle {
                handle_id,
                owner_thread: tid,
                item_ids: HashSet::new(),
                event_tx: tx,
                router: Arc::new(NativeMenuRouter::default()),
            };
            c_ready_tx.send(handle).unwrap();
            c_drain_rx.recv().unwrap();
            let reaped = NativeMenuBackend::drain_pending_reaps();
            let still_present =
                MAIN_THREAD_MENUS.with(|tls| tls.borrow().stores.contains_key(&handle_id));
            c_result_tx.send((reaped, still_present)).unwrap();
        });

        let handle_c = c_ready_rx.recv().unwrap();
        drop(handle_c);
        // Sibling thread D draining must reap 0 and leave thread C's entry intact.
        let sibling_reaped = std::thread::spawn(NativeMenuBackend::drain_pending_reaps)
            .join()
            .expect("sibling thread D must not panic");
        assert_eq!(sibling_reaped, 0);

        c_drain_tx.send(()).unwrap();
        let (c_reaped, c_still_present) = c_result_rx.recv().unwrap();
        owner_c.join().expect("owner thread C must exit cleanly");
        assert_eq!(c_reaped, 1);
        assert!(!c_still_present);
    }

    #[test]
    fn drain_pending_reaps_preserves_ids_when_tls_is_mutably_borrowed() {
        std::thread::spawn(|| {
            let owner_thread = std::thread::current().id();
            let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
            let (tx, _rx) = flume::bounded(2);
            let store = empty_native_store();
            MAIN_THREAD_MENUS.with(|tls| {
                tls.borrow_mut().stores.insert(handle_id, store);
            });
            pending_menu_reaps().record_owner(handle_id, owner_thread);
            let handle = NativeMenuHandle {
                handle_id,
                owner_thread,
                item_ids: HashSet::new(),
                event_tx: tx,
                router: Arc::new(NativeMenuRouter::default()),
            };

            std::thread::spawn(move || drop(handle))
                .join()
                .expect("off-thread drop must succeed");

            // While MAIN_THREAD_MENUS is mutably borrowed, drain must skip WITHOUT discarding IDs.
            let drained_while_borrowed = MAIN_THREAD_MENUS.with(|tls| {
                let _guard = tls.borrow_mut();
                NativeMenuBackend::drain_pending_reaps()
            });
            assert_eq!(drained_while_borrowed, 0);
            assert!(MAIN_THREAD_MENUS.with(|tls| tls.borrow().stores.contains_key(&handle_id)));

            // Once the RefMut borrow ends, the next drain reaps the preserved handle_id cleanly.
            assert_eq!(NativeMenuBackend::drain_pending_reaps(), 1);
            assert!(!MAIN_THREAD_MENUS.with(|tls| tls.borrow().stores.contains_key(&handle_id)));
        })
        .join()
        .expect("owner thread test must succeed");
    }

    #[test]
    fn native_popup_guard_rejects_same_thread_reentrancy_and_resets_on_drop() {
        let guard = NativePopupGuard::try_enter().expect("first popup entry succeeds");
        let err = NativePopupGuard::try_enter()
            .err()
            .expect("re-entrant popup entry must be rejected");
        assert!(matches!(
            err,
            MenuError::BackendFailed(ref msg) if msg.contains("already in progress")
        ));
        drop(guard);

        let second = NativePopupGuard::try_enter().expect("entry succeeds again after drop");
        drop(second);
    }

    #[test]
    fn native_router_and_reap_queues_recover_from_poison_and_enforce_ancestor_submenus() {
        // 1. Poison NativeMenuRouter & PendingMenuReaps mutexes and verify recovery.
        let router = NativeMenuRouter::default();
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _g = router.routes.lock().unwrap();
            panic!("poison router");
        }));
        assert!(router.routes.is_poisoned());
        let (tx, rx) = flume::bounded(4);
        let items = HashSet::from(["poison.save".to_string()]);
        router.register(777, &items, &HashSet::new(), tx);
        assert!(router.dispatch_menu_event(&muda::MenuEvent {
            id: muda::MenuId::new("poison.save"),
        }));
        assert_eq!(
            rx.try_recv(),
            Ok(MenuEvent::ItemClicked {
                id: "poison.save".to_string()
            })
        );
        router.unregister(777, &items);

        let reaps = PendingMenuReaps::default();
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _g = reaps.state.lock().unwrap();
            panic!("poison reaps");
        }));
        assert!(reaps.state.is_poisoned());
        let tid = std::thread::current().id();
        reaps.record_owner(888, tid);
        assert!(reaps.enqueue_if_live_for_drop(tid, 888));
        assert_eq!(reaps.take_for_thread(tid), vec![888]);

        // 2. Off-main-thread NativeMenuBackend::create on macOS fails gracefully without panicking.
        let nested_items = vec![MenuItem::Submenu {
            id: "file".to_string(),
            label: "File".to_string(),
            enabled: true,
            items: vec![MenuItem::Check {
                id: "file.autosave".to_string(),
                label: "Auto Save".to_string(),
                accelerator: None,
                enabled: true,
                checked: false,
            }],
        }];
        #[cfg(target_os = "macos")]
        if !is_macos_main_thread() {
            let cfg = MenuConfig::new().with_menu_bar(MenuBarConfig::new(nested_items.clone()));
            assert!(matches!(
                NativeMenuBackend::new().create(&cfg),
                Err(MenuError::BackendFailed(ref msg)) if msg.contains("main AppKit thread")
            ));
        }

        // 3. Ancestor disablement blocks native trigger_item without toggling check state.
        let handle_id = NEXT_MENU_HANDLE_ID.fetch_add(1, Ordering::Relaxed);
        let owner_thread = std::thread::current().id();
        let (ntx, nrx) = flume::bounded(8);
        let mut items_map = HashMap::new();
        items_map.insert(
            "file".to_string(),
            NativeItemRef::Action(muda::MenuItem::with_id("file", "File", true, None)),
        );
        items_map.insert(
            "file.autosave".to_string(),
            NativeItemRef::Check(muda::CheckMenuItem::with_id(
                "file.autosave",
                "Auto Save",
                true,
                false,
                None,
            )),
        );
        let mut parent_submenus = HashMap::new();
        index_parent_submenus(&nested_items, None, &mut parent_submenus);
        let mut store = empty_native_store();
        store.items = items_map;
        store.parent_submenus = parent_submenus;
        pending_menu_reaps().record_owner(handle_id, owner_thread);
        MAIN_THREAD_MENUS.with(|tls| {
            tls.borrow_mut().stores.insert(handle_id, store);
        });
        let mut handle = NativeMenuHandle {
            handle_id,
            owner_thread,
            item_ids: HashSet::from(["file.autosave".to_string()]),
            event_tx: ntx,
            router: Arc::new(NativeMenuRouter::default()),
        };

        // Disable ancestor "file" -> triggering leaf check item returns Ok(false) without toggling.
        handle.set_enabled("file", false).unwrap();
        assert!(!handle.trigger_item("file.autosave").unwrap());
        assert_eq!(nrx.try_recv(), Err(flume::TryRecvError::Empty));

        // Re-enable ancestor "file" -> triggering leaf check item toggles false -> true!
        handle.set_enabled("file", true).unwrap();
        assert!(handle.trigger_item("file.autosave").unwrap());
        assert_eq!(
            nrx.try_recv(),
            Ok(MenuEvent::CheckToggled {
                id: "file.autosave".to_string(),
                checked: true,
            })
        );

        let _ = MenuBarConfig::new(Vec::new());
        drop(handle);
    }
}
