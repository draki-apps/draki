use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use draki_runtime::WindowHandleRef;

use crate::accelerator::{Accelerator, AcceleratorKey, AcceleratorModifiers};
use crate::config::{ContextMenuConfig, MenuBarConfig, MenuConfig, MenuItem};
use crate::{MenuError, MenuEvent};

const IN_MEMORY_EVENT_CAPACITY: usize = 128;

/// Owning handle representing active menu bar and context menu resources; dropping releases them.
pub trait MenuHandle: Send + 'static {
    fn attach_window(&mut self, _window: &WindowHandleRef<'_>) -> Result<(), MenuError> {
        Ok(())
    }

    fn detach_window(&mut self, _window_id: &str) {}

    fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), MenuError>;

    fn set_checked(&mut self, id: &str, checked: bool) -> Result<(), MenuError>;

    fn set_label(&mut self, id: &str, label: &str) -> Result<(), MenuError>;

    fn popup_context_menu(
        &mut self,
        menu_id: &str,
        position: Option<(f32, f32)>,
    ) -> Result<(), MenuError>;

    fn trigger_item(&mut self, id: &str) -> Result<bool, MenuError>;
}

/// Event stream polled by the background menu pump until `stop_rx` signals shutdown.
pub trait MenuEventSource: Send + 'static {
    /// Blocks until either a [`MenuEvent`] arrives or `stop_rx` signals shutdown.
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<MenuEvent>;

    /// Non-blocking poll used by single-threaded / Web runtimes that do not spawn OS pump threads.
    fn try_recv_event(&self) -> Option<MenuEvent> {
        None
    }
}

/// Active menu handle paired with its event stream.
pub struct CreatedMenu {
    pub handle: Box<dyn MenuHandle>,
    pub event_source: Box<dyn MenuEventSource>,
}

/// Platform backend abstraction creating native or headless menu trees and event streams.
pub trait MenuBackend: Send + Sync {
    fn create(&self, config: &MenuConfig) -> Result<CreatedMenu, MenuError>;
}

/// Bounded-channel event source suitable for headless backends and custom integrations.
pub struct ChannelMenuEventSource {
    rx: flume::Receiver<MenuEvent>,
}

impl ChannelMenuEventSource {
    pub fn new(rx: flume::Receiver<MenuEvent>) -> Self {
        Self { rx }
    }
}

impl MenuEventSource for ChannelMenuEventSource {
    fn wait_event(&self, stop_rx: &flume::Receiver<()>) -> Option<MenuEvent> {
        if !matches!(stop_rx.try_recv(), Err(flume::TryRecvError::Empty)) {
            return None;
        }
        flume::Selector::new()
            .recv(stop_rx, |_| None)
            .recv(&self.rx, |res| res.ok())
            .wait()
    }

    fn try_recv_event(&self) -> Option<MenuEvent> {
        self.rx.try_recv().ok()
    }
}

/// Kind of mutable entry tracked inside [`InMemoryMenuBackend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InMemoryItemKind {
    Action,
    Check,
    Submenu,
}

/// Snapshot of a single menu item managed by [`InMemoryMenuBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InMemoryItemState {
    pub id: String,
    pub kind: InMemoryItemKind,
    pub label: String,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub accelerator: Option<String>,
}

/// Record of a context menu popup request handled by [`InMemoryMenuBackend`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContextMenuPopupRecord {
    pub menu_id: String,
    pub position: Option<(f32, f32)>,
}

#[derive(Default)]
struct InMemoryState {
    active: bool,
    create_count: usize,
    items: HashMap<String, InMemoryItemState>,
    context_menus: HashSet<String>,
    attached_windows: Vec<String>,
    popup_history: Vec<ContextMenuPopupRecord>,
    event_tx: Option<flume::Sender<MenuEvent>>,
}

/// Headless in-memory [`MenuBackend`] usable in automated verification and non-GUI environments.
#[derive(Clone, Default)]
pub struct InMemoryMenuBackend {
    state: Arc<Mutex<InMemoryState>>,
}

impl InMemoryMenuBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        let guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard.active
    }

    pub fn create_count(&self) -> usize {
        let guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard.create_count
    }

    pub fn item_state(&self, id: &str) -> Option<InMemoryItemState> {
        let guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard.items.get(id).cloned()
    }

    pub fn popup_history(&self) -> Vec<ContextMenuPopupRecord> {
        let guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard.popup_history.clone()
    }

    pub fn attached_windows(&self) -> Vec<String> {
        let guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard.attached_windows.clone()
    }

    /// Simulates a user clicking an action or check menu item.
    ///
    /// Returns `Ok(true)` if an event was emitted, or `Ok(false)` if the item is disabled.
    pub fn trigger_item(&self, id: &str) -> Result<bool, MenuError> {
        let (tx, event) = {
            let mut guard = self
                .state
                .lock()
                .expect("in-memory menu state mutex poisoned");
            if !guard.active {
                return Err(MenuError::NotInitialized);
            }
            let Some(item) = guard.items.get_mut(id) else {
                return Err(MenuError::ItemNotFound { id: id.to_string() });
            };
            if !item.enabled {
                return Ok(false);
            }
            let event = match item.kind {
                InMemoryItemKind::Action => MenuEvent::ItemClicked { id: id.to_string() },
                InMemoryItemKind::Check => {
                    let next = !item.checked.unwrap_or(false);
                    item.checked = Some(next);
                    MenuEvent::CheckToggled {
                        id: id.to_string(),
                        checked: next,
                    }
                }
                InMemoryItemKind::Submenu => {
                    return Err(MenuError::BackendFailed(format!(
                        "submenu `{id}` cannot be triggered directly as a leaf action"
                    )));
                }
            };
            let tx = guard.event_tx.clone().ok_or(MenuError::NotInitialized)?;
            (tx, event)
        };

        tx.try_send(event)
            .map_err(|err| MenuError::BackendFailed(err.to_string()))?;
        Ok(true)
    }
}

impl MenuBackend for InMemoryMenuBackend {
    fn create(&self, config: &MenuConfig) -> Result<CreatedMenu, MenuError> {
        config.validate()?;
        let (tx, rx) = flume::bounded(IN_MEMORY_EVENT_CAPACITY);

        let mut items = HashMap::new();
        if let Some(menu_bar) = &config.menu_bar {
            index_in_memory_items(&menu_bar.items, &mut items);
        }
        let mut context_menus = HashSet::new();
        for ctx_menu in &config.context_menus {
            context_menus.insert(ctx_menu.id.clone());
            index_in_memory_items(&ctx_menu.items, &mut items);
        }

        {
            let mut guard = self
                .state
                .lock()
                .expect("in-memory menu state mutex poisoned");
            guard.active = true;
            guard.create_count += 1;
            guard.items = items;
            guard.context_menus = context_menus;
            guard.attached_windows.clear();
            guard.event_tx = Some(tx);
        }

        Ok(CreatedMenu {
            handle: Box::new(InMemoryMenuHandle {
                state: Arc::clone(&self.state),
            }),
            event_source: Box::new(ChannelMenuEventSource::new(rx)),
        })
    }
}

struct InMemoryMenuHandle {
    state: Arc<Mutex<InMemoryState>>,
}

impl Drop for InMemoryMenuHandle {
    fn drop(&mut self) {
        match self.state.lock() {
            Ok(mut guard) => {
                guard.active = false;
                guard.attached_windows.clear();
                guard.event_tx = None;
            }
            Err(_) if std::thread::panicking() => {}
            Err(poisoned) => panic!("in-memory menu state mutex poisoned: {poisoned}"),
        }
    }
}

impl MenuHandle for InMemoryMenuHandle {
    fn attach_window(&mut self, window: &WindowHandleRef<'_>) -> Result<(), MenuError> {
        let id = window.window_id().to_string();
        let mut guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard.attached_windows.retain(|existing| existing != &id);
        guard.attached_windows.push(id);
        Ok(())
    }

    fn detach_window(&mut self, window_id: &str) {
        let mut guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard
            .attached_windows
            .retain(|existing| existing != window_id);
    }

    fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), MenuError> {
        let mut guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        let Some(item) = guard.items.get_mut(id) else {
            return Err(MenuError::ItemNotFound { id: id.to_string() });
        };
        item.enabled = enabled;
        Ok(())
    }

    fn set_checked(&mut self, id: &str, checked: bool) -> Result<(), MenuError> {
        let mut guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        let Some(item) = guard.items.get_mut(id) else {
            return Err(MenuError::ItemNotFound { id: id.to_string() });
        };
        if item.kind != InMemoryItemKind::Check {
            return Err(MenuError::ItemNotCheckable { id: id.to_string() });
        }
        item.checked = Some(checked);
        Ok(())
    }

    fn set_label(&mut self, id: &str, label: &str) -> Result<(), MenuError> {
        if label.trim().is_empty() {
            return Err(MenuError::EmptyLabel { id: id.to_string() });
        }
        let mut guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        let Some(item) = guard.items.get_mut(id) else {
            return Err(MenuError::ItemNotFound { id: id.to_string() });
        };
        item.label = label.to_string();
        Ok(())
    }

    fn popup_context_menu(
        &mut self,
        menu_id: &str,
        position: Option<(f32, f32)>,
    ) -> Result<(), MenuError> {
        let tx = {
            let mut guard = self
                .state
                .lock()
                .expect("in-memory menu state mutex poisoned");
            if !guard.context_menus.contains(menu_id) {
                return Err(MenuError::ContextMenuNotFound {
                    id: menu_id.to_string(),
                });
            }
            guard.popup_history.push(ContextMenuPopupRecord {
                menu_id: menu_id.to_string(),
                position,
            });
            guard.event_tx.clone()
        };

        if let Some(tx) = tx {
            let (x, y) = match position {
                Some((px, py)) => (Some(px), Some(py)),
                None => (None, None),
            };
            let _ = tx.try_send(MenuEvent::ContextMenuOpened {
                id: menu_id.to_string(),
                x,
                y,
            });
        }
        Ok(())
    }

    fn trigger_item(&mut self, id: &str) -> Result<bool, MenuError> {
        let backend = InMemoryMenuBackend {
            state: Arc::clone(&self.state),
        };
        backend.trigger_item(id)
    }
}

fn index_in_memory_items(items: &[MenuItem], out: &mut HashMap<String, InMemoryItemState>) {
    for item in items {
        match item {
            MenuItem::Action {
                id,
                label,
                accelerator,
                enabled,
            } => {
                out.insert(
                    id.clone(),
                    InMemoryItemState {
                        id: id.clone(),
                        kind: InMemoryItemKind::Action,
                        label: label.clone(),
                        enabled: *enabled,
                        checked: None,
                        accelerator: accelerator.clone(),
                    },
                );
            }
            MenuItem::Check {
                id,
                label,
                accelerator,
                enabled,
                checked,
            } => {
                out.insert(
                    id.clone(),
                    InMemoryItemState {
                        id: id.clone(),
                        kind: InMemoryItemKind::Check,
                        label: label.clone(),
                        enabled: *enabled,
                        checked: Some(*checked),
                        accelerator: accelerator.clone(),
                    },
                );
            }
            MenuItem::Submenu {
                id,
                label,
                enabled,
                items,
            } => {
                out.insert(
                    id.clone(),
                    InMemoryItemState {
                        id: id.clone(),
                        kind: InMemoryItemKind::Submenu,
                        label: label.clone(),
                        enabled: *enabled,
                        checked: None,
                        accelerator: None,
                    },
                );
                index_in_memory_items(items, out);
            }
            MenuItem::Predefined(_) | MenuItem::Separator => {}
        }
    }
}

type WebMenuCallback = Arc<dyn Fn(&MenuEvent) + Send + Sync>;

#[derive(Default)]
struct WebMenuState {
    active: bool,
    menu_bar: Option<MenuBarConfig>,
    context_menus: Vec<ContextMenuConfig>,
    items: HashMap<String, InMemoryItemState>,
    accelerators: HashMap<Accelerator, String>,
    popup_history: Vec<ContextMenuPopupRecord>,
    active_context_menu: Option<ContextMenuPopupRecord>,
    callbacks: Vec<WebMenuCallback>,
    event_tx: Option<flume::Sender<MenuEvent>>,
}

/// Web / WASM [`MenuBackend`] storing menu bar & context menu trees, matching [`Accelerator`]
/// keyboard shortcuts, and invoking click callbacks synchronously without OS threads.
#[derive(Clone, Default)]
pub struct WebMenuBackend {
    state: Arc<Mutex<WebMenuState>>,
}

impl WebMenuBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a synchronous callback invoked whenever a menu item is clicked, toggled, or a
    /// context menu is opened.
    pub fn with_on_event<F>(self, callback: F) -> Self
    where
        F: Fn(&MenuEvent) + Send + Sync + 'static,
    {
        self.on_event(callback);
        self
    }

    /// Appends a synchronous callback invoked on menu events without spawning OS threads.
    pub fn on_event<F>(&self, callback: F)
    where
        F: Fn(&MenuEvent) + Send + Sync + 'static,
    {
        let mut guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.callbacks.push(Arc::new(callback));
    }

    pub fn is_active(&self) -> bool {
        let guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.active
    }

    pub fn menu_bar(&self) -> Option<MenuBarConfig> {
        let guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.menu_bar.clone()
    }

    pub fn context_menus(&self) -> Vec<ContextMenuConfig> {
        let guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.context_menus.clone()
    }

    pub fn context_menu(&self, id: &str) -> Option<ContextMenuConfig> {
        let guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.context_menus.iter().find(|m| m.id == id).cloned()
    }

    pub fn item_state(&self, id: &str) -> Option<InMemoryItemState> {
        let guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.items.get(id).cloned()
    }

    pub fn popup_history(&self) -> Vec<ContextMenuPopupRecord> {
        let guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.popup_history.clone()
    }

    pub fn active_context_menu(&self) -> Option<ContextMenuPopupRecord> {
        let guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.active_context_menu.clone()
    }

    pub fn dismiss_context_menu(&self) {
        let mut guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.active_context_menu = None;
    }

    /// Returns the ID of the enabled menu item bound to `accelerator`, if any.
    pub fn match_accelerator(&self, accelerator: Accelerator) -> Option<String> {
        let guard = self.state.lock().expect("web menu state mutex poisoned");
        let item_id = guard.accelerators.get(&accelerator)?;
        let item = guard.items.get(item_id)?;
        item.enabled.then(|| item_id.clone())
    }

    /// Matches `accelerator` against registered menu shortcuts and triggers the corresponding
    /// item if it is enabled, returning `Ok(Some(item_id))` when triggered.
    pub fn handle_accelerator(&self, accelerator: Accelerator) -> Result<Option<String>, MenuError> {
        let Some(item_id) = self.match_accelerator(accelerator) else {
            return Ok(None);
        };
        if self.trigger_item(&item_id)? {
            Ok(Some(item_id))
        } else {
            Ok(None)
        }
    }

    /// Matches a key and modifier combination against registered shortcuts and triggers the item.
    pub fn handle_key_event(
        &self,
        key: AcceleratorKey,
        modifiers: AcceleratorModifiers,
    ) -> Result<Option<String>, MenuError> {
        self.handle_accelerator(Accelerator::new(modifiers, key))
    }

    /// Triggers an action or toggles a check menu item synchronously, invoking registered
    /// callbacks and queuing the event for the enclosing [`crate::MenuPlugin`].
    pub fn trigger_item(&self, id: &str) -> Result<bool, MenuError> {
        let (tx, callbacks, event) = {
            let mut guard = self.state.lock().expect("web menu state mutex poisoned");
            if !guard.active {
                return Err(MenuError::NotInitialized);
            }
            let Some(item) = guard.items.get_mut(id) else {
                return Err(MenuError::ItemNotFound { id: id.to_string() });
            };
            if !item.enabled {
                return Ok(false);
            }
            let event = match item.kind {
                InMemoryItemKind::Action => MenuEvent::ItemClicked { id: id.to_string() },
                InMemoryItemKind::Check => {
                    let next = !item.checked.unwrap_or(false);
                    item.checked = Some(next);
                    if let Some(menu_bar) = &mut guard.menu_bar {
                        update_tree_checked(&mut menu_bar.items, id, next);
                    }
                    for ctx_menu in &mut guard.context_menus {
                        update_tree_checked(&mut ctx_menu.items, id, next);
                    }
                    MenuEvent::CheckToggled {
                        id: id.to_string(),
                        checked: next,
                    }
                }
                InMemoryItemKind::Submenu => {
                    return Err(MenuError::BackendFailed(format!(
                        "submenu `{id}` cannot be triggered directly as a leaf action"
                    )));
                }
            };
            let tx = guard.event_tx.clone();
            let callbacks = guard.callbacks.clone();
            (tx, callbacks, event)
        };

        for cb in callbacks {
            cb(&event);
        }
        if let Some(tx) = tx {
            let _ = tx.try_send(event);
        }
        Ok(true)
    }
}

impl MenuBackend for WebMenuBackend {
    fn create(&self, config: &MenuConfig) -> Result<CreatedMenu, MenuError> {
        config.validate()?;
        let (tx, rx) = flume::bounded(IN_MEMORY_EVENT_CAPACITY);

        let mut items = HashMap::new();
        let mut accelerators = HashMap::new();
        if let Some(menu_bar) = &config.menu_bar {
            index_in_memory_items(&menu_bar.items, &mut items);
            index_web_accelerators(&menu_bar.items, &mut accelerators)?;
        }
        for ctx_menu in &config.context_menus {
            index_in_memory_items(&ctx_menu.items, &mut items);
            index_web_accelerators(&ctx_menu.items, &mut accelerators)?;
        }

        {
            let mut guard = self.state.lock().expect("web menu state mutex poisoned");
            guard.active = true;
            guard.menu_bar = config.menu_bar.clone();
            guard.context_menus = config.context_menus.clone();
            guard.items = items;
            guard.accelerators = accelerators;
            guard.active_context_menu = None;
            guard.event_tx = Some(tx);
        }

        Ok(CreatedMenu {
            handle: Box::new(WebMenuHandle {
                state: Arc::clone(&self.state),
            }),
            event_source: Box::new(ChannelMenuEventSource::new(rx)),
        })
    }
}

struct WebMenuHandle {
    state: Arc<Mutex<WebMenuState>>,
}

impl Drop for WebMenuHandle {
    fn drop(&mut self) {
        let mut guard = self.state.lock().expect("web menu state mutex poisoned");
        guard.active = false;
        guard.active_context_menu = None;
        guard.event_tx = None;
    }
}

impl MenuHandle for WebMenuHandle {
    fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), MenuError> {
        let mut guard = self.state.lock().expect("web menu state mutex poisoned");
        let Some(item) = guard.items.get_mut(id) else {
            return Err(MenuError::ItemNotFound { id: id.to_string() });
        };
        item.enabled = enabled;
        if let Some(menu_bar) = &mut guard.menu_bar {
            update_tree_enabled(&mut menu_bar.items, id, enabled);
        }
        for ctx_menu in &mut guard.context_menus {
            update_tree_enabled(&mut ctx_menu.items, id, enabled);
        }
        Ok(())
    }

    fn set_checked(&mut self, id: &str, checked: bool) -> Result<(), MenuError> {
        let mut guard = self.state.lock().expect("web menu state mutex poisoned");
        let Some(item) = guard.items.get_mut(id) else {
            return Err(MenuError::ItemNotFound { id: id.to_string() });
        };
        if item.kind != InMemoryItemKind::Check {
            return Err(MenuError::ItemNotCheckable { id: id.to_string() });
        }
        item.checked = Some(checked);
        if let Some(menu_bar) = &mut guard.menu_bar {
            update_tree_checked(&mut menu_bar.items, id, checked);
        }
        for ctx_menu in &mut guard.context_menus {
            update_tree_checked(&mut ctx_menu.items, id, checked);
        }
        Ok(())
    }

    fn set_label(&mut self, id: &str, label: &str) -> Result<(), MenuError> {
        if label.trim().is_empty() {
            return Err(MenuError::EmptyLabel { id: id.to_string() });
        }
        let mut guard = self.state.lock().expect("web menu state mutex poisoned");
        let Some(item) = guard.items.get_mut(id) else {
            return Err(MenuError::ItemNotFound { id: id.to_string() });
        };
        item.label = label.to_string();
        if let Some(menu_bar) = &mut guard.menu_bar {
            update_tree_label(&mut menu_bar.items, id, label);
        }
        for ctx_menu in &mut guard.context_menus {
            update_tree_label(&mut ctx_menu.items, id, label);
        }
        Ok(())
    }

    fn popup_context_menu(
        &mut self,
        menu_id: &str,
        position: Option<(f32, f32)>,
    ) -> Result<(), MenuError> {
        let (tx, callbacks, event) = {
            let mut guard = self.state.lock().expect("web menu state mutex poisoned");
            if !guard.context_menus.iter().any(|m| m.id == menu_id) {
                return Err(MenuError::ContextMenuNotFound {
                    id: menu_id.to_string(),
                });
            }
            let record = ContextMenuPopupRecord {
                menu_id: menu_id.to_string(),
                position,
            };
            guard.active_context_menu = Some(record.clone());
            guard.popup_history.push(record);
            let (x, y) = match position {
                Some((px, py)) => (Some(px), Some(py)),
                None => (None, None),
            };
            let event = MenuEvent::ContextMenuOpened {
                id: menu_id.to_string(),
                x,
                y,
            };
            (guard.event_tx.clone(), guard.callbacks.clone(), event)
        };

        for cb in callbacks {
            cb(&event);
        }
        if let Some(tx) = tx {
            let _ = tx.try_send(event);
        }
        Ok(())
    }

    fn trigger_item(&mut self, id: &str) -> Result<bool, MenuError> {
        let backend = WebMenuBackend {
            state: Arc::clone(&self.state),
        };
        backend.trigger_item(id)
    }
}

fn index_web_accelerators(
    items: &[MenuItem],
    out: &mut HashMap<Accelerator, String>,
) -> Result<(), MenuError> {
    for item in items {
        match item {
            MenuItem::Action {
                id, accelerator, ..
            }
            | MenuItem::Check {
                id, accelerator, ..
            } => {
                if let Some(raw) = accelerator {
                    let parsed = Accelerator::parse(raw)?;
                    out.insert(parsed, id.clone());
                }
            }
            MenuItem::Submenu { items, .. } => {
                index_web_accelerators(items, out)?;
            }
            MenuItem::Predefined(_) | MenuItem::Separator => {}
        }
    }
    Ok(())
}

fn update_tree_enabled(items: &mut [MenuItem], target_id: &str, value: bool) {
    for item in items {
        match item {
            MenuItem::Action { id, enabled, .. } | MenuItem::Check { id, enabled, .. } => {
                if id == target_id {
                    *enabled = value;
                }
            }
            MenuItem::Submenu {
                id, enabled, items, ..
            } => {
                if id == target_id {
                    *enabled = value;
                }
                update_tree_enabled(items, target_id, value);
            }
            MenuItem::Predefined(_) | MenuItem::Separator => {}
        }
    }
}

fn update_tree_checked(items: &mut [MenuItem], target_id: &str, value: bool) {
    for item in items {
        match item {
            MenuItem::Check { id, checked, .. } => {
                if id == target_id {
                    *checked = value;
                }
            }
            MenuItem::Submenu { items, .. } => update_tree_checked(items, target_id, value),
            MenuItem::Action { .. } | MenuItem::Predefined(_) | MenuItem::Separator => {}
        }
    }
}

fn update_tree_label(items: &mut [MenuItem], target_id: &str, value: &str) {
    for item in items {
        match item {
            MenuItem::Action { id, label, .. } | MenuItem::Check { id, label, .. } => {
                if id == target_id {
                    *label = value.to_string();
                }
            }
            MenuItem::Submenu {
                id, label, items, ..
            } => {
                if id == target_id {
                    *label = value.to_string();
                }
                update_tree_label(items, target_id, value);
            }
            MenuItem::Predefined(_) | MenuItem::Separator => {}
        }
    }
}
