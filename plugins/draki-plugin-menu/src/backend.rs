use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use draki_runtime::WindowHandleRef;

use crate::config::{MenuConfig, MenuItem};
use crate::{MenuError, MenuEvent};

const IN_MEMORY_EVENT_CAPACITY: usize = 128;

/// Owning handle representing active menu bar and context menu resources; dropping releases them.
pub trait MenuHandle: Send + 'static {
    fn attach_window(&mut self, _window: &WindowHandleRef<'_>) -> Result<(), MenuError> {
        Ok(())
    }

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
        let mut guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard.active = false;
        guard.event_tx = None;
    }
}

impl MenuHandle for InMemoryMenuHandle {
    fn attach_window(&mut self, window: &WindowHandleRef<'_>) -> Result<(), MenuError> {
        let mut guard = self
            .state
            .lock()
            .expect("in-memory menu state mutex poisoned");
        guard.attached_windows.push(window.window_id().to_string());
        Ok(())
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
