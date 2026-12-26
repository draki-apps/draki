use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use draki_runtime::{PRIMARY_WINDOW_LABEL, WindowOpenOptions};

use crate::MultiWindowError;
use crate::spec::{WindowInfo, validate_dimensions, validate_position, validate_route};

#[derive(Debug)]
struct RegistryInner {
    windows: BTreeMap<String, WindowInfo>,
    focused: Option<String>,
    max_windows: usize,
}

/// Outcome of reserving a window slot prior to dispatching `WindowCommand::Open`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OpenReservation {
    Opened(WindowInfo),
    FocusExisting {
        info: WindowInfo,
        navigate_to: Option<String>,
    },
}

/// Thread-safe live registry of open application windows keyed by logical label.
#[derive(Debug, Clone)]
pub struct WindowRegistry {
    inner: Arc<Mutex<RegistryInner>>,
}

impl WindowRegistry {
    pub(crate) fn new(max_windows: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(RegistryInner {
                windows: BTreeMap::new(),
                focused: None,
                max_windows: max_windows.max(1),
            })),
        }
    }

    pub(crate) fn ensure_primary(&self) {
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard
            .windows
            .entry(PRIMARY_WINDOW_LABEL.to_string())
            .or_insert_with(WindowInfo::primary);
        if guard.focused.is_none() {
            guard.focused = Some(PRIMARY_WINDOW_LABEL.to_string());
        }
    }

    pub(crate) fn reserve_open(
        &self,
        options: &WindowOpenOptions,
    ) -> Result<OpenReservation, MultiWindowError> {
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        if let Some(existing) = guard.windows.get(&options.label).cloned() {
            if options.focus_if_exists {
                let navigate_to = (existing.route != options.route).then(|| options.route.clone());
                return Ok(OpenReservation::FocusExisting {
                    info: existing,
                    navigate_to,
                });
            }
            return Err(MultiWindowError::DuplicateWindow {
                label: options.label.clone(),
            });
        }
        if guard.windows.len() >= guard.max_windows {
            return Err(MultiWindowError::MaxWindowsReached {
                max: guard.max_windows,
            });
        }
        let info = WindowInfo::from_open_options(options);
        guard.windows.insert(options.label.clone(), info.clone());
        Ok(OpenReservation::Opened(info))
    }

    pub(crate) fn rollback_open(&self, label: &str) {
        let _ = self.remove(label);
    }

    pub(crate) fn mark_ready(&self, label: &str) -> Option<WindowInfo> {
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        let entry = guard.windows.get_mut(label)?;
        entry.ready = true;
        Some(entry.clone())
    }

    pub(crate) fn mark_focused(&self, label: &str) -> bool {
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        if !guard.windows.contains_key(label) {
            return false;
        }
        for (key, info) in guard.windows.iter_mut() {
            info.focused = key == label;
        }
        guard.focused = Some(label.to_string());
        true
    }

    pub(crate) fn update_route(
        &self,
        label: &str,
        route: &str,
    ) -> Result<WindowInfo, MultiWindowError> {
        let normalized = validate_route(route)?;
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.route = normalized;
        Ok(entry.clone())
    }

    pub(crate) fn update_title(
        &self,
        label: &str,
        title: String,
    ) -> Result<WindowInfo, MultiWindowError> {
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.title = Some(title);
        Ok(entry.clone())
    }

    pub(crate) fn update_size(
        &self,
        label: &str,
        width: f32,
        height: f32,
    ) -> Result<WindowInfo, MultiWindowError> {
        validate_dimensions(width, height)?;
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.width = width;
        entry.height = height;
        Ok(entry.clone())
    }

    pub(crate) fn update_position(
        &self,
        label: &str,
        x: f32,
        y: f32,
    ) -> Result<WindowInfo, MultiWindowError> {
        validate_position(x, y)?;
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.x = Some(x);
        entry.y = Some(y);
        Ok(entry.clone())
    }

    pub(crate) fn update_always_on_top(
        &self,
        label: &str,
        always_on_top: bool,
    ) -> Result<WindowInfo, MultiWindowError> {
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.always_on_top = always_on_top;
        Ok(entry.clone())
    }

    pub(crate) fn remove(&self, label: &str) -> Option<WindowInfo> {
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        let removed = guard.windows.remove(label)?;
        if guard.focused.as_deref() == Some(label) {
            guard.focused = None;
        }
        Some(removed)
    }

    pub(crate) fn clear(&self) {
        let mut guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard.windows.clear();
        guard.focused = None;
    }

    /// Returns metadata for the window named `label`, if currently tracked.
    pub fn get(&self, label: &str) -> Option<WindowInfo> {
        let guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard.windows.get(label).cloned()
    }

    /// Returns whether a window with `label` is currently open.
    pub fn exists(&self, label: &str) -> bool {
        let guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard.windows.contains_key(label)
    }

    /// Returns all currently open windows ordered deterministically by label.
    pub fn list(&self) -> Vec<WindowInfo> {
        let guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard.windows.values().cloned().collect()
    }

    /// Returns all currently open window labels in sorted order.
    pub fn labels(&self) -> Vec<String> {
        let guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard.windows.keys().cloned().collect()
    }

    /// Returns all currently open secondary window labels (excluding `"main"`).
    pub fn secondary_labels(&self) -> Vec<String> {
        let guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard
            .windows
            .iter()
            .filter(|(_, info)| !info.is_primary)
            .map(|(label, _)| label.clone())
            .collect()
    }

    /// Returns the number of currently tracked open windows.
    pub fn len(&self) -> usize {
        let guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard.windows.len()
    }

    /// Returns `true` when no windows remain open.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the label of the currently focused window, if known.
    pub fn focused_label(&self) -> Option<String> {
        let guard = self
            .inner
            .lock()
            .expect("multi-window registry mutex poisoned");
        guard.focused.clone()
    }
}
