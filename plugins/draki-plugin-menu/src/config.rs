use std::collections::{HashMap, HashSet};

use draki_runtime::TargetPlatform;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Accelerator, MenuError};

/// Maximum permitted nested submenu depth (`1..=MAX_SUBMENU_DEPTH`).
pub const MAX_SUBMENU_DEPTH: usize = 16;

/// Maximum permitted total menu entries across menu bar and context menus.
pub const MAX_MENU_ITEMS: usize = 2048;

/// Maximum permitted byte length for a menu or menu-item identifier.
pub const MAX_MENU_ID_BYTES: usize = 256;

/// Maximum permitted byte length for a menu item or submenu label.
pub const MAX_MENU_LABEL_BYTES: usize = 512;

#[inline]
pub(crate) const fn is_bidi_override(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// OS-native predefined menu item roles supported across desktop platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PredefinedMenuItem {
    Copy,
    Cut,
    Paste,
    SelectAll,
    Undo,
    Redo,
    Minimize,
    Maximize,
    CloseWindow,
    Quit,
    About,
    Hide,
    HideOthers,
    ShowAll,
}

/// Declarative menu item specification for menu bars, submenus, and context menus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    Action {
        id: String,
        label: String,
        accelerator: Option<String>,
        enabled: bool,
    },
    Check {
        id: String,
        label: String,
        accelerator: Option<String>,
        enabled: bool,
        checked: bool,
    },
    Predefined(PredefinedMenuItem),
    Separator,
    Submenu {
        id: String,
        label: String,
        enabled: bool,
        items: Vec<MenuItem>,
    },
}

fn default_true() -> bool {
    true
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum MenuItemWireRef<'a> {
    Action {
        id: &'a str,
        label: &'a str,
        accelerator: Option<&'a str>,
        enabled: bool,
    },
    Check {
        id: &'a str,
        label: &'a str,
        accelerator: Option<&'a str>,
        enabled: bool,
        checked: bool,
    },
    Predefined {
        predefined: PredefinedMenuItem,
    },
    Separator,
    Submenu {
        id: &'a str,
        label: &'a str,
        enabled: bool,
        items: &'a [MenuItem],
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum MenuItemWire {
    Action {
        id: String,
        label: String,
        #[serde(default)]
        accelerator: Option<String>,
        #[serde(default = "default_true")]
        enabled: bool,
    },
    Check {
        id: String,
        label: String,
        #[serde(default)]
        accelerator: Option<String>,
        #[serde(default = "default_true")]
        enabled: bool,
        #[serde(default)]
        checked: bool,
    },
    Predefined {
        predefined: PredefinedMenuItem,
    },
    Separator,
    Submenu {
        id: String,
        label: String,
        #[serde(default = "default_true")]
        enabled: bool,
        #[serde(default)]
        items: Vec<MenuItem>,
    },
}

impl Serialize for MenuItem {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let wire = match self {
            Self::Action {
                id,
                label,
                accelerator,
                enabled,
            } => MenuItemWireRef::Action {
                id,
                label,
                accelerator: accelerator.as_deref(),
                enabled: *enabled,
            },
            Self::Check {
                id,
                label,
                accelerator,
                enabled,
                checked,
            } => MenuItemWireRef::Check {
                id,
                label,
                accelerator: accelerator.as_deref(),
                enabled: *enabled,
                checked: *checked,
            },
            Self::Predefined(predefined) => MenuItemWireRef::Predefined {
                predefined: *predefined,
            },
            Self::Separator => MenuItemWireRef::Separator,
            Self::Submenu {
                id,
                label,
                enabled,
                items,
            } => MenuItemWireRef::Submenu {
                id,
                label,
                enabled: *enabled,
                items,
            },
        };
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for MenuItem {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = MenuItemWire::deserialize(deserializer)?;
        Ok(match wire {
            MenuItemWire::Action {
                id,
                label,
                accelerator,
                enabled,
            } => Self::Action {
                id,
                label,
                accelerator,
                enabled,
            },
            MenuItemWire::Check {
                id,
                label,
                accelerator,
                enabled,
                checked,
            } => Self::Check {
                id,
                label,
                accelerator,
                enabled,
                checked,
            },
            MenuItemWire::Predefined { predefined } => Self::Predefined(predefined),
            MenuItemWire::Separator => Self::Separator,
            MenuItemWire::Submenu {
                id,
                label,
                enabled,
                items,
            } => Self::Submenu {
                id,
                label,
                enabled,
                items,
            },
        })
    }
}

/// Top-level application menu bar specification.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuBarConfig {
    pub items: Vec<MenuItem>,
}

impl MenuBarConfig {
    pub fn new(items: Vec<MenuItem>) -> Self {
        Self { items }
    }
}

/// Named context menu specification triggered on demand (for example, via right-click).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextMenuConfig {
    pub id: String,
    pub items: Vec<MenuItem>,
}

impl ContextMenuConfig {
    pub fn new(id: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Self {
            id: id.into(),
            items,
        }
    }
}

/// Root menu configuration combining an optional application menu bar and named context menus.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuConfig {
    #[serde(default)]
    pub menu_bar: Option<MenuBarConfig>,
    #[serde(default)]
    pub context_menus: Vec<ContextMenuConfig>,
}

impl MenuConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_menu_bar(mut self, menu_bar: MenuBarConfig) -> Self {
        self.menu_bar = Some(menu_bar);
        self
    }

    pub fn with_context_menu(mut self, context_menu: ContextMenuConfig) -> Self {
        self.context_menus.push(context_menu);
        self
    }

    /// Validates all menu IDs, item IDs, labels, nesting depth, total item bounds, and accelerators
    /// for the current platform.
    pub fn validate(&self) -> Result<(), MenuError> {
        self.validate_for_platform(TargetPlatform::current())
    }

    /// Validates all menu IDs, item IDs, labels, nesting depth, total item bounds, and accelerators
    /// for an explicit target platform.
    pub fn validate_for_platform(&self, platform: TargetPlatform) -> Result<(), MenuError> {
        let mut seen_item_ids = HashSet::new();
        let mut total_items = 0usize;
        if let Some(menu_bar) = &self.menu_bar {
            validate_items(
                &menu_bar.items,
                platform,
                0,
                &mut total_items,
                &mut seen_item_ids,
            )?;
        }

        let mut seen_menu_ids = HashSet::new();
        for context_menu in &self.context_menus {
            validate_identifier(&context_menu.id, true)?;
            if !seen_menu_ids.insert(context_menu.id.clone()) {
                return Err(MenuError::DuplicateMenuId {
                    id: context_menu.id.clone(),
                });
            }
            validate_items(
                &context_menu.items,
                platform,
                0,
                &mut total_items,
                &mut seen_item_ids,
            )?;
        }
        Ok(())
    }

    /// Collects all clickable action and check item IDs across the menu bar and context menus
    /// using explicit heap-stack iteration (immune to deep-recursion stack overflow).
    pub fn collect_clickable_item_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        if let Some(menu_bar) = &self.menu_bar {
            collect_clickable(&menu_bar.items, &mut ids);
        }
        for context_menu in &self.context_menus {
            collect_clickable(&context_menu.items, &mut ids);
        }
        ids
    }

    /// Collects initial checked states for all [`MenuItem::Check`] entries using explicit
    /// heap-stack iteration (immune to deep-recursion stack overflow).
    pub fn collect_check_item_states(&self) -> HashMap<String, bool> {
        let mut states = HashMap::new();
        if let Some(menu_bar) = &self.menu_bar {
            collect_check_states(&menu_bar.items, &mut states);
        }
        for context_menu in &self.context_menus {
            collect_check_states(&context_menu.items, &mut states);
        }
        states
    }
}

fn validate_items(
    items: &[MenuItem],
    platform: TargetPlatform,
    depth: usize,
    total_items: &mut usize,
    seen_ids: &mut HashSet<String>,
) -> Result<(), MenuError> {
    for item in items {
        *total_items = total_items.saturating_add(1);
        if *total_items > MAX_MENU_ITEMS {
            return Err(MenuError::TooManyItems {
                max_items: MAX_MENU_ITEMS,
            });
        }
        match item {
            MenuItem::Action {
                id,
                label,
                accelerator,
                ..
            }
            | MenuItem::Check {
                id,
                label,
                accelerator,
                ..
            } => {
                validate_item_identity(id, label, seen_ids)?;
                if let Some(accel) = accelerator {
                    Accelerator::parse_for_platform(accel, platform)?;
                }
            }
            MenuItem::Predefined(_) | MenuItem::Separator => {}
            MenuItem::Submenu {
                id, label, items, ..
            } => {
                let next_depth = depth.saturating_add(1);
                if next_depth > MAX_SUBMENU_DEPTH {
                    validate_identifier(id, false)?;
                    return Err(MenuError::SubmenuDepthExceeded {
                        id: id.clone(),
                        max_depth: MAX_SUBMENU_DEPTH,
                    });
                }
                validate_item_identity(id, label, seen_ids)?;
                validate_items(items, platform, next_depth, total_items, seen_ids)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_identifier(id: &str, is_menu: bool) -> Result<(), MenuError> {
    let kind = if is_menu { "menu_id" } else { "item_id" };
    if id.chars().any(|ch| ch.is_control() || is_bidi_override(ch)) {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: "identifier must not contain control or bidi override characters".to_string(),
        });
    }
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(if is_menu {
            MenuError::EmptyMenuId
        } else {
            MenuError::EmptyItemId
        });
    }
    if id.len() > MAX_MENU_ID_BYTES {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: format!(
                "identifier exceeds maximum length ({} > {MAX_MENU_ID_BYTES} bytes)",
                id.len()
            ),
        });
    }
    if trimmed.len() != id.len() || id.starts_with('{') {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: format!(
                "identifier `{id}` must not have leading/trailing whitespace or leading `{{`"
            ),
        });
    }
    Ok(())
}

pub(crate) fn validate_menu_label(id: &str, label: &str) -> Result<(), MenuError> {
    if label
        .chars()
        .any(|ch| ch.is_control() || is_bidi_override(ch))
    {
        return Err(MenuError::InvalidPayload {
            kind: "label".to_string(),
            reason: format!(
                "menu item `{id}` label must not contain control or bidi override characters"
            ),
        });
    }
    if label.len() > MAX_MENU_LABEL_BYTES {
        return Err(MenuError::InvalidPayload {
            kind: "label".to_string(),
            reason: format!(
                "menu item `{id}` label exceeds maximum length ({} > {MAX_MENU_LABEL_BYTES} bytes)",
                label.len()
            ),
        });
    }
    if label.trim().is_empty() {
        return Err(MenuError::EmptyLabel { id: id.to_string() });
    }
    Ok(())
}

fn validate_item_identity(
    id: &str,
    label: &str,
    seen_ids: &mut HashSet<String>,
) -> Result<(), MenuError> {
    validate_identifier(id, false)?;
    if !seen_ids.insert(id.to_string()) {
        return Err(MenuError::DuplicateItemId { id: id.to_string() });
    }
    validate_menu_label(id, label)?;
    Ok(())
}

fn collect_clickable(root_items: &[MenuItem], out: &mut HashSet<String>) {
    let mut stack = vec![root_items];
    while let Some(items) = stack.pop() {
        for item in items {
            match item {
                MenuItem::Action { id, .. } | MenuItem::Check { id, .. } => {
                    out.insert(id.clone());
                }
                MenuItem::Submenu { items, .. } => stack.push(items),
                MenuItem::Predefined(_) | MenuItem::Separator => {}
            }
        }
    }
}

fn collect_check_states(root_items: &[MenuItem], out: &mut HashMap<String, bool>) {
    let mut stack = vec![root_items];
    while let Some(items) = stack.pop() {
        for item in items {
            match item {
                MenuItem::Check { id, checked, .. } => {
                    out.insert(id.clone(), *checked);
                }
                MenuItem::Submenu { items, .. } => stack.push(items),
                MenuItem::Action { .. } | MenuItem::Predefined(_) | MenuItem::Separator => {}
            }
        }
    }
}
