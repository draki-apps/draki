use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::announcer::{A11yPreferences, AnnouncementRecord, DEFAULT_MAX_ANNOUNCEMENTS};
use crate::error::A11yError;
#[cfg(target_arch = "wasm32")]
use crate::tree::A11yLivePoliteness;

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

struct WebAriaBackendState {
    aria_snapshots: BTreeMap<accesskit::NodeId, BTreeMap<String, String>>,
    author_index: BTreeMap<String, accesskit::NodeId>,
    latest_tree_update: Option<accesskit::TreeUpdate>,
    announcements: VecDeque<AnnouncementRecord>,
    max_announcements: usize,
    preferences: A11yPreferences,
}

/// Web / DOM ARIA backend bridging [`accesskit::TreeUpdate`] snapshots and live announcements
/// to DOM `[data-a11y-id]` elements and `aria-live` regions on `wasm32`, while maintaining an
/// inspectable ARIA attribute snapshot for headless and SSR tests.
pub struct WebAriaBackend {
    state: Mutex<WebAriaBackendState>,
}

impl WebAriaBackend {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_MAX_ANNOUNCEMENTS)
    }

    pub fn with_capacity(max_announcements: usize) -> Self {
        assert!(
            max_announcements > 0,
            "max_announcements must be greater than 0"
        );
        Self {
            state: Mutex::new(WebAriaBackendState {
                aria_snapshots: BTreeMap::new(),
                author_index: BTreeMap::new(),
                latest_tree_update: None,
                announcements: VecDeque::with_capacity(max_announcements),
                max_announcements,
                preferences: A11yPreferences::default(),
            }),
        }
    }

    /// Returns the latest ARIA attribute snapshot keyed by [`accesskit::NodeId`].
    pub fn aria_snapshots(&self) -> BTreeMap<accesskit::NodeId, BTreeMap<String, String>> {
        let guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        guard.aria_snapshots.clone()
    }

    /// Returns the recorded ARIA attributes for a specific [`accesskit::NodeId`], if present.
    pub fn node_aria_attributes(
        &self,
        node_id: accesskit::NodeId,
    ) -> Option<BTreeMap<String, String>> {
        let guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        guard.aria_snapshots.get(&node_id).cloned()
    }

    /// Returns the recorded ARIA attributes for the node matching `author_id` (`data-a11y-id`).
    pub fn author_aria_attributes(&self, author_id: &str) -> Option<BTreeMap<String, String>> {
        let guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        let node_id = guard.author_index.get(author_id)?;
        guard.aria_snapshots.get(node_id).cloned()
    }

    /// Returns the most recently pushed [`accesskit::TreeUpdate`].
    pub fn latest_tree_update(&self) -> Option<accesskit::TreeUpdate> {
        let guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        guard.latest_tree_update.clone()
    }

    /// Returns bounded live-region announcements recorded by this backend.
    pub fn announcements(&self) -> Vec<AnnouncementRecord> {
        let guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        guard.announcements.iter().cloned().collect()
    }

    /// Returns the latest accessibility preferences applied to this backend.
    pub fn preferences(&self) -> A11yPreferences {
        let guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        guard.preferences
    }
}

impl Default for WebAriaBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl A11yBackend for WebAriaBackend {
    fn push_tree_update(&self, update: accesskit::TreeUpdate) -> Result<(), A11yError> {
        let mut aria_snapshots = BTreeMap::new();
        let mut author_index = BTreeMap::new();
        let mut dom_targets: Vec<(String, BTreeMap<String, String>)> =
            Vec::with_capacity(update.nodes.len());

        for (node_id, node) in &update.nodes {
            let attrs = accesskit_node_to_aria_attrs(node);
            let selector_id = if let Some(author_id) = node.author_id() {
                author_index.insert(author_id.to_string(), *node_id);
                author_id.to_string()
            } else {
                node_id.0.to_string()
            };
            dom_targets.push((selector_id, attrs.clone()));
            aria_snapshots.insert(*node_id, attrs);
        }

        #[cfg(target_arch = "wasm32")]
        sync_aria_to_dom(&dom_targets);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = dom_targets;

        let mut guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        guard.aria_snapshots = aria_snapshots;
        guard.author_index = author_index;
        guard.latest_tree_update = Some(update);
        Ok(())
    }

    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
        #[cfg(target_arch = "wasm32")]
        sync_live_announcement_to_dom(record);

        let mut guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        if guard.announcements.len() == guard.max_announcements {
            guard.announcements.pop_front();
        }
        guard.announcements.push_back(record.clone());
        Ok(())
    }

    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        #[cfg(target_arch = "wasm32")]
        sync_preferences_to_dom(prefs);

        let mut guard = self
            .state
            .lock()
            .expect("web aria backend mutex poisoned");
        guard.preferences = prefs;
        Ok(())
    }
}

fn accesskit_role_to_aria(role: accesskit::Role) -> &'static str {
    match role {
        accesskit::Role::Window => "application",
        accesskit::Role::Main => "main",
        accesskit::Role::Navigation => "navigation",
        accesskit::Role::Banner => "banner",
        accesskit::Role::Complementary => "complementary",
        accesskit::Role::ContentInfo => "contentinfo",
        accesskit::Role::Region => "region",
        accesskit::Role::Dialog => "dialog",
        accesskit::Role::AlertDialog => "alertdialog",
        accesskit::Role::Alert => "alert",
        accesskit::Role::Button => "button",
        accesskit::Role::Link => "link",
        accesskit::Role::CheckBox => "checkbox",
        accesskit::Role::Switch => "switch",
        accesskit::Role::RadioButton => "radio",
        accesskit::Role::TextInput => "textbox",
        accesskit::Role::Slider => "slider",
        accesskit::Role::ProgressIndicator => "progressbar",
        accesskit::Role::TabList => "tablist",
        accesskit::Role::Tab => "tab",
        accesskit::Role::TabPanel => "tabpanel",
        accesskit::Role::Menu => "menu",
        accesskit::Role::MenuItem => "menuitem",
        accesskit::Role::List => "list",
        accesskit::Role::ListItem => "listitem",
        accesskit::Role::Tree => "tree",
        accesskit::Role::TreeItem => "treeitem",
        accesskit::Role::Table => "table",
        accesskit::Role::Heading => "heading",
        accesskit::Role::Status => "status",
        accesskit::Role::Tooltip => "tooltip",
        accesskit::Role::Group => "group",
        _ => "generic",
    }
}

fn accesskit_node_to_aria_attrs(node: &accesskit::Node) -> BTreeMap<String, String> {
    let mut attrs = BTreeMap::new();
    attrs.insert(
        "role".to_string(),
        accesskit_role_to_aria(node.role()).to_string(),
    );

    if let Some(label) = node.label() {
        attrs.insert("aria-label".to_string(), label.to_string());
    }
    if let Some(description) = node.description() {
        attrs.insert("aria-description".to_string(), description.to_string());
    }
    if node.is_disabled() {
        attrs.insert("aria-disabled".to_string(), "true".to_string());
    }
    if let Some(toggled) = node.toggled() {
        let value = match toggled {
            accesskit::Toggled::False => "false",
            accesskit::Toggled::True => "true",
            accesskit::Toggled::Mixed => "mixed",
        };
        let key = if node.role() == accesskit::Role::Button {
            "aria-pressed"
        } else {
            "aria-checked"
        };
        attrs.insert(key.to_string(), value.to_string());
    }
    if let Some(expanded) = node.is_expanded() {
        attrs.insert("aria-expanded".to_string(), expanded.to_string());
    }
    if let Some(selected) = node.is_selected() {
        attrs.insert("aria-selected".to_string(), selected.to_string());
    }
    if node.invalid().is_some() {
        attrs.insert("aria-invalid".to_string(), "true".to_string());
    }
    if node.is_required() {
        attrs.insert("aria-required".to_string(), "true".to_string());
    }
    if node.is_hidden() {
        attrs.insert("aria-hidden".to_string(), "true".to_string());
    }
    if node.is_modal() {
        attrs.insert("aria-modal".to_string(), "true".to_string());
    }
    if let Some(live) = node.live() {
        let value = match live {
            accesskit::Live::Off => "off",
            accesskit::Live::Polite => "polite",
            accesskit::Live::Assertive => "assertive",
        };
        attrs.insert("aria-live".to_string(), value.to_string());
    }
    if let Some(level) = node.level() {
        attrs.insert("aria-level".to_string(), (level + 1).to_string());
    }
    if let Some(val) = node.numeric_value() {
        attrs.insert("aria-valuenow".to_string(), val.to_string());
    }
    if let Some(min) = node.min_numeric_value() {
        attrs.insert("aria-valuemin".to_string(), min.to_string());
    }
    if let Some(max) = node.max_numeric_value() {
        attrs.insert("aria-valuemax".to_string(), max.to_string());
    }
    if let Some(value_text) = node.value() {
        attrs.insert("aria-valuetext".to_string(), value_text.to_string());
    }

    attrs
}

#[cfg(target_arch = "wasm32")]
fn escape_css_attr_value(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_arch = "wasm32")]
fn sync_aria_to_dom(targets: &[(String, BTreeMap<String, String>)]) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };

    for (a11y_id, attrs) in targets {
        let selector = format!("[data-a11y-id=\"{}\"]", escape_css_attr_value(a11y_id));
        let Ok(Some(element)) = document.query_selector(&selector) else {
            continue;
        };
        for (key, value) in attrs {
            let _ = element.set_attribute(key, value);
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn sync_live_announcement_to_dom(record: &AnnouncementRecord) {
    let politeness = match record.politeness {
        A11yLivePoliteness::Off => return,
        A11yLivePoliteness::Polite => "polite",
        A11yLivePoliteness::Assertive => "assertive",
    };

    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };

    let region_id = format!("draki-a11y-live-{politeness}");
    let region = match document.get_element_by_id(&region_id) {
        Some(el) => el,
        None => {
            let Ok(el) = document.create_element("div") else {
                return;
            };
            let _ = el.set_attribute("id", &region_id);
            let _ = el.set_attribute("aria-live", politeness);
            let _ = el.set_attribute("aria-atomic", "true");
            let _ = el.set_attribute(
                "role",
                if record.politeness == A11yLivePoliteness::Assertive {
                    "alert"
                } else {
                    "status"
                },
            );
            let _ = el.set_attribute(
                "style",
                "position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0",
            );
            if let Some(body) = document.body() {
                let _ = body.append_child(&el);
            }
            el
        }
    };

    region.set_text_content(Some(&record.message));
}

#[cfg(target_arch = "wasm32")]
fn sync_preferences_to_dom(prefs: A11yPreferences) {
    let Some(doc_el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    else {
        return;
    };
    let _ = doc_el.set_attribute(
        "data-a11y-reduced-motion",
        if prefs.reduced_motion { "true" } else { "false" },
    );
    let _ = doc_el.set_attribute(
        "data-a11y-high-contrast",
        if prefs.high_contrast { "true" } else { "false" },
    );
    let _ = doc_el.set_attribute(
        "data-a11y-screen-reader",
        if prefs.screen_reader_active {
            "true"
        } else {
            "false"
        },
    );
}
