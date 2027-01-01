use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::TrayError;

/// Declarative system tray menu item specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrayMenuItem {
    Action {
        id: String,
        label: String,
        enabled: bool,
    },
    Separator,
    Submenu {
        label: String,
        items: Vec<TrayMenuItem>,
    },
}

/// Validated RGBA icon bitmap (`rgba.len() == width * height * 4`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayIconData {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl TrayIconData {
    /// Creates validated RGBA tray icon data.
    pub fn from_rgba(rgba: Vec<u8>, width: u32, height: u32) -> Result<Self, TrayError> {
        validate_rgba_dimensions(&rgba, width, height)?;
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn validate(&self) -> Result<(), TrayError> {
        validate_rgba_dimensions(&self.rgba, self.width, self.height)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

/// Configuration for creating a native system tray icon and menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayConfig {
    pub id: String,
    pub tooltip: Option<String>,
    pub icon: Option<TrayIconData>,
    pub menu: Vec<TrayMenuItem>,
    pub show_menu_on_left_click: bool,
    /// Draw the macOS status item as a template image. Other platforms ignore this.
    #[serde(default)]
    pub icon_as_template: bool,
}

impl TrayConfig {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            tooltip: None,
            icon: None,
            menu: Vec::new(),
            show_menu_on_left_click: true,
            icon_as_template: false,
        }
    }

    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn with_icon(mut self, icon: TrayIconData) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn with_menu(mut self, menu: Vec<TrayMenuItem>) -> Self {
        self.menu = menu;
        self
    }

    pub fn with_show_menu_on_left_click(mut self, show: bool) -> Self {
        self.show_menu_on_left_click = show;
        self
    }

    /// Marks the icon as a macOS template image so the menu bar tints it.
    pub fn with_icon_as_template(mut self, icon_as_template: bool) -> Self {
        self.icon_as_template = icon_as_template;
        self
    }

    /// Validates tray identity, optional icon dimensions, and menu item ID uniqueness.
    pub fn validate(&self) -> Result<(), TrayError> {
        if self.id.trim().is_empty() {
            return Err(TrayError::EmptyTrayId);
        }
        if let Some(icon) = &self.icon {
            icon.validate()?;
        }
        validate_menu(&self.menu)?;
        Ok(())
    }

    /// Collects every action item ID in the menu tree.
    pub fn collect_menu_item_ids(&self) -> HashSet<String> {
        collect_menu_item_ids(&self.menu)
    }
}

pub(crate) fn validate_menu(items: &[TrayMenuItem]) -> Result<(), TrayError> {
    let mut seen_ids = HashSet::new();
    validate_menu_items(items, &mut seen_ids)
}

pub(crate) fn collect_menu_item_ids(items: &[TrayMenuItem]) -> HashSet<String> {
    let mut ids = HashSet::new();
    collect_ids(items, &mut ids);
    ids
}

fn validate_rgba_dimensions(rgba: &[u8], width: u32, height: u32) -> Result<(), TrayError> {
    if width == 0 || height == 0 {
        return Err(TrayError::InvalidIconDimensions {
            width,
            height,
            actual_bytes: rgba.len(),
            expected_bytes: 0,
        });
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(TrayError::IconDimensionsOverflow { width, height })?;
    if rgba.len() != expected {
        return Err(TrayError::InvalidIconDimensions {
            width,
            height,
            actual_bytes: rgba.len(),
            expected_bytes: expected,
        });
    }
    Ok(())
}

fn validate_menu_items(
    items: &[TrayMenuItem],
    seen_ids: &mut HashSet<String>,
) -> Result<(), TrayError> {
    for item in items {
        match item {
            TrayMenuItem::Action { id, .. } => {
                if id.trim().is_empty() {
                    return Err(TrayError::EmptyMenuItemId);
                }
                if !seen_ids.insert(id.clone()) {
                    return Err(TrayError::DuplicateMenuItemId { id: id.clone() });
                }
            }
            TrayMenuItem::Separator => {}
            TrayMenuItem::Submenu { label, items } => {
                if label.trim().is_empty() {
                    return Err(TrayError::EmptySubmenuLabel);
                }
                validate_menu_items(items, seen_ids)?;
            }
        }
    }
    Ok(())
}

fn collect_ids(items: &[TrayMenuItem], out: &mut HashSet<String>) {
    for item in items {
        match item {
            TrayMenuItem::Action { id, .. } => {
                out.insert(id.clone());
            }
            TrayMenuItem::Separator => {}
            TrayMenuItem::Submenu { items, .. } => collect_ids(items, out),
        }
    }
}
