use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::announcer::{A11yPreferences, AnnouncementRecord, DEFAULT_MAX_ANNOUNCEMENTS};
use crate::error::A11yError;

/// Default bounded capacity for recorded AccessKit tree updates.
pub const DEFAULT_MAX_UPDATES: usize = 64;

/// Engine-agnostic accessibility delivery backend receiving AccessKit updates, announcements,
/// and user preference changes.
pub trait A11yBackend: Send + Sync {
    fn push_tree_update(&self, update: accesskit::TreeUpdate) -> Result<(), A11yError>;
    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError>;
    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError>;
}

impl<B: A11yBackend + ?Sized> A11yBackend for Arc<B> {
    fn push_tree_update(&self, update: accesskit::TreeUpdate) -> Result<(), A11yError> {
        (**self).push_tree_update(update)
    }

    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
        (**self).announce(record)
    }

    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        (**self).set_preferences(prefs)
    }
}

struct AccessKitBackendState {
    latest_tree_update: Option<accesskit::TreeUpdate>,
    pending_updates: VecDeque<accesskit::TreeUpdate>,
    max_pending_updates: usize,
    announcements: VecDeque<AnnouncementRecord>,
    max_announcements: usize,
    preferences: A11yPreferences,
}

/// AccessKit-backed accessibility bridge holding the latest [`accesskit::TreeUpdate`] and bounded
/// pending update queue ready for consumption by native window adapters (Iced, GPUI, winit).
pub struct AccessKitBackend {
    state: Mutex<AccessKitBackendState>,
}

impl AccessKitBackend {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_MAX_UPDATES, DEFAULT_MAX_ANNOUNCEMENTS)
    }

    pub fn with_capacity(max_pending_updates: usize, max_announcements: usize) -> Self {
        assert!(
            max_pending_updates > 0,
            "max_pending_updates must be greater than 0"
        );
        assert!(
            max_announcements > 0,
            "max_announcements must be greater than 0"
        );
        Self {
            state: Mutex::new(AccessKitBackendState {
                latest_tree_update: None,
                pending_updates: VecDeque::with_capacity(max_pending_updates),
                max_pending_updates,
                announcements: VecDeque::with_capacity(max_announcements),
                max_announcements,
                preferences: A11yPreferences::default(),
            }),
        }
    }

    /// Returns a cloned snapshot of the most recently pushed [`accesskit::TreeUpdate`]
    /// (for [`accesskit::ActivationHandler::request_initial_tree`]).
    pub fn latest_tree_update(&self) -> Option<accesskit::TreeUpdate> {
        let guard = self.state.lock().expect("accesskit backend mutex poisoned");
        guard.latest_tree_update.clone()
    }

    /// Drains all pending [`accesskit::TreeUpdate`]s queued since the last drain.
    pub fn drain_pending_updates(&self) -> Vec<accesskit::TreeUpdate> {
        let mut guard = self.state.lock().expect("accesskit backend mutex poisoned");
        guard.pending_updates.drain(..).collect()
    }

    pub fn announcements(&self) -> Vec<AnnouncementRecord> {
        let guard = self.state.lock().expect("accesskit backend mutex poisoned");
        guard.announcements.iter().cloned().collect()
    }

    pub fn preferences(&self) -> A11yPreferences {
        let guard = self.state.lock().expect("accesskit backend mutex poisoned");
        guard.preferences
    }
}

impl Default for AccessKitBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl A11yBackend for AccessKitBackend {
    fn push_tree_update(&self, update: accesskit::TreeUpdate) -> Result<(), A11yError> {
        let mut guard = self.state.lock().expect("accesskit backend mutex poisoned");
        guard.latest_tree_update = Some(update.clone());
        if guard.pending_updates.len() == guard.max_pending_updates {
            guard.pending_updates.pop_front();
        }
        guard.pending_updates.push_back(update);
        Ok(())
    }

    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
        let mut guard = self.state.lock().expect("accesskit backend mutex poisoned");
        if guard.announcements.len() == guard.max_announcements {
            guard.announcements.pop_front();
        }
        guard.announcements.push_back(record.clone());
        Ok(())
    }

    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        let mut guard = self.state.lock().expect("accesskit backend mutex poisoned");
        guard.preferences = prefs;
        Ok(())
    }
}

struct InMemoryBackendState {
    updates: VecDeque<accesskit::TreeUpdate>,
    max_updates: usize,
    announcements: VecDeque<AnnouncementRecord>,
    max_announcements: usize,
    preferences: A11yPreferences,
}

/// Deterministic in-memory backend for headless hosts, WASM environments, and automated tests.
pub struct InMemoryA11yBackend {
    state: Mutex<InMemoryBackendState>,
}

impl InMemoryA11yBackend {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_MAX_UPDATES, DEFAULT_MAX_ANNOUNCEMENTS)
    }

    pub fn with_capacity(max_updates: usize, max_announcements: usize) -> Self {
        assert!(max_updates > 0, "max_updates must be greater than 0");
        assert!(
            max_announcements > 0,
            "max_announcements must be greater than 0"
        );
        Self {
            state: Mutex::new(InMemoryBackendState {
                updates: VecDeque::with_capacity(max_updates),
                max_updates,
                announcements: VecDeque::with_capacity(max_announcements),
                max_announcements,
                preferences: A11yPreferences::default(),
            }),
        }
    }

    pub fn updates(&self) -> Vec<accesskit::TreeUpdate> {
        let guard = self
            .state
            .lock()
            .expect("in-memory a11y backend mutex poisoned");
        guard.updates.iter().cloned().collect()
    }

    pub fn latest_update(&self) -> Option<accesskit::TreeUpdate> {
        let guard = self
            .state
            .lock()
            .expect("in-memory a11y backend mutex poisoned");
        guard.updates.back().cloned()
    }

    pub fn announcements(&self) -> Vec<AnnouncementRecord> {
        let guard = self
            .state
            .lock()
            .expect("in-memory a11y backend mutex poisoned");
        guard.announcements.iter().cloned().collect()
    }

    pub fn preferences(&self) -> A11yPreferences {
        let guard = self
            .state
            .lock()
            .expect("in-memory a11y backend mutex poisoned");
        guard.preferences
    }
}

impl Default for InMemoryA11yBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl A11yBackend for InMemoryA11yBackend {
    fn push_tree_update(&self, update: accesskit::TreeUpdate) -> Result<(), A11yError> {
        let mut guard = self
            .state
            .lock()
            .expect("in-memory a11y backend mutex poisoned");
        if guard.updates.len() == guard.max_updates {
            guard.updates.pop_front();
        }
        guard.updates.push_back(update);
        Ok(())
    }

    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
        let mut guard = self
            .state
            .lock()
            .expect("in-memory a11y backend mutex poisoned");
        if guard.announcements.len() == guard.max_announcements {
            guard.announcements.pop_front();
        }
        guard.announcements.push_back(record.clone());
        Ok(())
    }

    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        let mut guard = self
            .state
            .lock()
            .expect("in-memory a11y backend mutex poisoned");
        guard.preferences = prefs;
        Ok(())
    }
}
