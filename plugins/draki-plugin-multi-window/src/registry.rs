use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use draki_runtime::sync::lock_or_recover;
use draki_runtime::{PRIMARY_WINDOW_LABEL, WindowOpenOptions};

use crate::MultiWindowError;
use crate::spec::{WindowInfo, clamp_dimensions_with_min, clamp_position, validate_route};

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
        let mut guard = lock_or_recover(&self.inner);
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
        let mut guard = lock_or_recover(&self.inner);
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
        let mut guard = lock_or_recover(&self.inner);
        let entry = guard.windows.get_mut(label)?;
        entry.ready = true;
        Some(entry.clone())
    }

    pub(crate) fn mark_focused(&self, label: &str) -> bool {
        let mut guard = lock_or_recover(&self.inner);
        if !guard.windows.contains_key(label) {
            return false;
        }
        for (key, info) in guard.windows.iter_mut() {
            info.focused = key == label;
        }
        guard.focused = Some(label.to_string());
        true
    }

    pub(crate) fn mark_blurred(&self, label: &str) -> bool {
        let mut guard = lock_or_recover(&self.inner);
        let Some(entry) = guard.windows.get_mut(label) else {
            return false;
        };
        entry.focused = false;
        if guard.focused.as_deref() == Some(label) {
            guard.focused = None;
        }
        true
    }

    pub(crate) fn update_route(
        &self,
        label: &str,
        route: &str,
    ) -> Result<WindowInfo, MultiWindowError> {
        let normalized = validate_route(route)?;
        let mut guard = lock_or_recover(&self.inner);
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
        let mut guard = lock_or_recover(&self.inner);
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.title = Some(title);
        Ok(entry.clone())
    }

    pub(crate) fn resolve_clamped_size(
        &self,
        label: &str,
        width: f32,
        height: f32,
    ) -> Result<(f32, f32), MultiWindowError> {
        let min_size = {
            let guard = lock_or_recover(&self.inner);
            let Some(entry) = guard.windows.get(label) else {
                return Err(MultiWindowError::WindowNotFound {
                    label: label.to_string(),
                });
            };
            entry.min_size
        };
        clamp_dimensions_with_min(width, height, min_size)
    }

    pub(crate) fn update_size(
        &self,
        label: &str,
        width: f32,
        height: f32,
    ) -> Result<WindowInfo, MultiWindowError> {
        let mut guard = lock_or_recover(&self.inner);
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        let (clamped_w, clamped_h) = clamp_dimensions_with_min(width, height, entry.min_size)?;
        entry.width = clamped_w;
        entry.height = clamped_h;
        Ok(entry.clone())
    }

    pub(crate) fn update_position(
        &self,
        label: &str,
        x: f32,
        y: f32,
    ) -> Result<WindowInfo, MultiWindowError> {
        let (clamped_x, clamped_y) = clamp_position(x, y)?;
        let mut guard = lock_or_recover(&self.inner);
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.x = Some(clamped_x);
        entry.y = Some(clamped_y);
        Ok(entry.clone())
    }

    pub(crate) fn update_always_on_top(
        &self,
        label: &str,
        always_on_top: bool,
    ) -> Result<WindowInfo, MultiWindowError> {
        let mut guard = lock_or_recover(&self.inner);
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.always_on_top = always_on_top;
        Ok(entry.clone())
    }

    pub(crate) fn update_decorations(
        &self,
        label: &str,
        decorations: bool,
    ) -> Result<WindowInfo, MultiWindowError> {
        let mut guard = lock_or_recover(&self.inner);
        let Some(entry) = guard.windows.get_mut(label) else {
            return Err(MultiWindowError::WindowNotFound {
                label: label.to_string(),
            });
        };
        entry.decorations = decorations;
        Ok(entry.clone())
    }

    pub(crate) fn remove(&self, label: &str) -> Option<WindowInfo> {
        let mut guard = lock_or_recover(&self.inner);
        let removed = guard.windows.remove(label)?;
        if guard.focused.as_deref() == Some(label) {
            guard.focused = None;
        }
        Some(removed)
    }

    pub(crate) fn clear(&self) {
        let mut guard = lock_or_recover(&self.inner);
        guard.windows.clear();
        guard.focused = None;
    }

    /// Returns metadata for the window named `label`, if currently tracked.
    pub fn get(&self, label: &str) -> Option<WindowInfo> {
        let guard = lock_or_recover(&self.inner);
        guard.windows.get(label).cloned()
    }

    /// Returns whether a window with `label` is currently open.
    pub fn exists(&self, label: &str) -> bool {
        let guard = lock_or_recover(&self.inner);
        guard.windows.contains_key(label)
    }

    /// Returns all currently open windows ordered deterministically by label.
    pub fn list(&self) -> Vec<WindowInfo> {
        let guard = lock_or_recover(&self.inner);
        guard.windows.values().cloned().collect()
    }

    /// Returns all currently open window labels in sorted order.
    pub fn labels(&self) -> Vec<String> {
        let guard = lock_or_recover(&self.inner);
        guard.windows.keys().cloned().collect()
    }

    /// Returns all currently open secondary window labels (excluding `"main"`).
    pub fn secondary_labels(&self) -> Vec<String> {
        let guard = lock_or_recover(&self.inner);
        guard
            .windows
            .iter()
            .filter(|(_, info)| !info.is_primary)
            .map(|(label, _)| label.clone())
            .collect()
    }

    /// Returns the number of currently tracked open windows.
    pub fn len(&self) -> usize {
        let guard = lock_or_recover(&self.inner);
        guard.windows.len()
    }

    /// Returns `true` when no windows remain open.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the label of the currently focused window, if known.
    pub fn focused_label(&self) -> Option<String> {
        let guard = lock_or_recover(&self.inner);
        guard.focused.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_registry_mutex_recovers_without_panicking() {
        let registry = WindowRegistry::new(4);
        registry.ensure_primary();
        {
            let arc = Arc::clone(&registry.inner);
            let _ = std::thread::spawn(move || {
                let _g = arc.lock().unwrap();
                panic!("poison multi-window registry");
            })
            .join();
        }
        assert!(registry.inner.lock().is_err());
        assert_eq!(registry.labels(), vec!["main"]);
        assert!(registry.exists("main"));
        assert!(registry.mark_blurred("main"));
        assert_eq!(registry.focused_label(), None);
    }
}
