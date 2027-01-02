use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use draki_runtime::sync::lock_or_recover;

use crate::announcer::{
    A11yPreferences, AnnouncementRecord, DEFAULT_MAX_ANNOUNCEMENTS, MAX_ANNOUNCEMENTS_CAPACITY,
    sanitize_a11y_announcement,
};
use crate::error::A11yError;
use crate::tree::A11yLivePoliteness;

/// Default bounded capacity for recorded AccessKit tree updates.
pub const DEFAULT_MAX_UPDATES: usize = 64;

/// Hard upper bound on configurable AccessKit tree update queue capacity.
pub const MAX_UPDATES_CAPACITY: usize = 4096;

const ZERO_WIDTH_SPACE: char = '\u{200B}';

fn validate_and_sanitize_record(
    record: &AnnouncementRecord,
) -> Result<AnnouncementRecord, A11yError> {
    if record.politeness == A11yLivePoliteness::Off {
        return Err(A11yError::AnnouncementPolitenessOff);
    }
    let clean_msg = sanitize_a11y_announcement(&record.message)?;
    Ok(AnnouncementRecord {
        sequence: record.sequence,
        message: clean_msg,
        politeness: record.politeness,
    })
}

/// Escapes a node identifier for safe interpolation inside a CSS `[data-a11y-id="..."]` selector.
pub(crate) fn escape_css_attr_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if c.is_control() => {
                let _ = write!(out, "\\{:x} ", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Engine-agnostic accessibility delivery backend receiving AccessKit updates, announcements,
/// and user preference changes.
pub trait A11yBackend: Send + Sync {
    fn push_tree_update(&self, update: accesskit::TreeUpdate) -> Result<(), A11yError>;
    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError>;
    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError>;

    /// Lifecycle hook invoked on [`crate::A11yPlugin::on_shutdown`] to clean up external
    /// accessibility resources (e.g. browser DOM live regions and root attributes).
    fn shutdown(&self) {}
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

    fn shutdown(&self) {
        (**self).shutdown();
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

    /// Creates an AccessKit backend with bounded update and announcement queues (clamping `0` to `1`
    /// and capping at [`MAX_UPDATES_CAPACITY`] / [`MAX_ANNOUNCEMENTS_CAPACITY`]).
    pub fn with_capacity(max_pending_updates: usize, max_announcements: usize) -> Self {
        let clamped_updates = max_pending_updates.clamp(1, MAX_UPDATES_CAPACITY);
        let clamped_announcements = max_announcements.clamp(1, MAX_ANNOUNCEMENTS_CAPACITY);
        Self {
            state: Mutex::new(AccessKitBackendState {
                latest_tree_update: None,
                pending_updates: VecDeque::with_capacity(clamped_updates.min(DEFAULT_MAX_UPDATES)),
                max_pending_updates: clamped_updates,
                announcements: VecDeque::with_capacity(
                    clamped_announcements.min(DEFAULT_MAX_ANNOUNCEMENTS),
                ),
                max_announcements: clamped_announcements,
                preferences: A11yPreferences::default(),
            }),
        }
    }

    /// Returns a cloned snapshot of the most recently pushed [`accesskit::TreeUpdate`]
    /// (for [`accesskit::ActivationHandler::request_initial_tree`]).
    pub fn latest_tree_update(&self) -> Option<accesskit::TreeUpdate> {
        let guard = lock_or_recover(&self.state);
        guard.latest_tree_update.clone()
    }

    /// Drains all pending [`accesskit::TreeUpdate`]s queued since the last drain.
    pub fn drain_pending_updates(&self) -> Vec<accesskit::TreeUpdate> {
        let mut guard = lock_or_recover(&self.state);
        guard.pending_updates.drain(..).collect()
    }

    pub fn announcements(&self) -> Vec<AnnouncementRecord> {
        let guard = lock_or_recover(&self.state);
        guard.announcements.iter().cloned().collect()
    }

    pub fn preferences(&self) -> A11yPreferences {
        let guard = lock_or_recover(&self.state);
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
        let mut guard = lock_or_recover(&self.state);
        guard.latest_tree_update = Some(update.clone());
        while guard.pending_updates.len() >= guard.max_pending_updates {
            guard.pending_updates.pop_front();
        }
        guard.pending_updates.push_back(update);
        Ok(())
    }

    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
        let clean = validate_and_sanitize_record(record)?;
        let mut guard = lock_or_recover(&self.state);
        while guard.announcements.len() >= guard.max_announcements {
            guard.announcements.pop_front();
        }
        guard.announcements.push_back(clean);
        Ok(())
    }

    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        let mut guard = lock_or_recover(&self.state);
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

    /// Creates an in-memory backend with bounded update and announcement queues (clamping `0` to `1`
    /// and capping at [`MAX_UPDATES_CAPACITY`] / [`MAX_ANNOUNCEMENTS_CAPACITY`]).
    pub fn with_capacity(max_updates: usize, max_announcements: usize) -> Self {
        let clamped_updates = max_updates.clamp(1, MAX_UPDATES_CAPACITY);
        let clamped_announcements = max_announcements.clamp(1, MAX_ANNOUNCEMENTS_CAPACITY);
        Self {
            state: Mutex::new(InMemoryBackendState {
                updates: VecDeque::with_capacity(clamped_updates.min(DEFAULT_MAX_UPDATES)),
                max_updates: clamped_updates,
                announcements: VecDeque::with_capacity(
                    clamped_announcements.min(DEFAULT_MAX_ANNOUNCEMENTS),
                ),
                max_announcements: clamped_announcements,
                preferences: A11yPreferences::default(),
            }),
        }
    }

    pub fn updates(&self) -> Vec<accesskit::TreeUpdate> {
        let guard = lock_or_recover(&self.state);
        guard.updates.iter().cloned().collect()
    }

    pub fn latest_update(&self) -> Option<accesskit::TreeUpdate> {
        let guard = lock_or_recover(&self.state);
        guard.updates.back().cloned()
    }

    pub fn announcements(&self) -> Vec<AnnouncementRecord> {
        let guard = lock_or_recover(&self.state);
        guard.announcements.iter().cloned().collect()
    }

    pub fn preferences(&self) -> A11yPreferences {
        let guard = lock_or_recover(&self.state);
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
        let mut guard = lock_or_recover(&self.state);
        while guard.updates.len() >= guard.max_updates {
            guard.updates.pop_front();
        }
        guard.updates.push_back(update);
        Ok(())
    }

    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
        let clean = validate_and_sanitize_record(record)?;
        let mut guard = lock_or_recover(&self.state);
        while guard.announcements.len() >= guard.max_announcements {
            guard.announcements.pop_front();
        }
        guard.announcements.push_back(clean);
        Ok(())
    }

    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        let mut guard = lock_or_recover(&self.state);
        guard.preferences = prefs;
        Ok(())
    }
}

/// Computed DOM attribute synchronization diff for a single `[data-a11y-id]` element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomAriaSyncDiff {
    pub a11y_id: String,
    pub set_attrs: BTreeMap<String, String>,
    pub remove_keys: Vec<String>,
}

impl DomAriaSyncDiff {
    /// Formats the escaped CSS attribute selector `[data-a11y-id="..."]` targeting this element.
    pub fn css_selector(&self) -> String {
        format!(
            "[data-a11y-id=\"{}\"]",
            escape_css_attr_value(&self.a11y_id)
        )
    }
}

fn compute_dom_aria_diffs(
    previous_keys: &mut BTreeMap<String, BTreeSet<String>>,
    targets: &[(String, BTreeMap<String, String>)],
) -> Vec<DomAriaSyncDiff> {
    let mut next_keys: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut diffs = Vec::with_capacity(targets.len());

    for (a11y_id, attrs) in targets {
        let current_keys: BTreeSet<String> = attrs.keys().cloned().collect();
        let remove_keys = previous_keys
            .get(a11y_id)
            .map(|prev| {
                prev.iter()
                    .filter(|key| !current_keys.contains(*key))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        next_keys.insert(a11y_id.clone(), current_keys);
        diffs.push(DomAriaSyncDiff {
            a11y_id: a11y_id.clone(),
            set_attrs: attrs.clone(),
            remove_keys,
        });
    }

    for (stale_id, old_keys) in previous_keys.iter() {
        if !next_keys.contains_key(stale_id) && !old_keys.is_empty() {
            diffs.push(DomAriaSyncDiff {
                a11y_id: stale_id.clone(),
                set_attrs: BTreeMap::new(),
                remove_keys: old_keys.iter().cloned().collect(),
            });
        }
    }

    *previous_keys = next_keys;
    diffs
}

/// Formats text for a DOM `aria-live` region so repeated identical consecutive announcements
/// alternate with a zero-width space suffix and always trigger a DOM text mutation.
fn format_live_announcement_text(message: &str, last_rendered: Option<&str>) -> String {
    if last_rendered == Some(message) {
        format!("{message}{ZERO_WIDTH_SPACE}")
    } else {
        message.to_string()
    }
}

struct WebAriaBackendState {
    aria_snapshots: BTreeMap<accesskit::NodeId, BTreeMap<String, String>>,
    author_index: BTreeMap<String, accesskit::NodeId>,
    synced_dom_keys: BTreeMap<String, BTreeSet<String>>,
    last_dom_diffs: Vec<DomAriaSyncDiff>,
    last_live_polite_text: Option<String>,
    last_live_assertive_text: Option<String>,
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

    /// Creates a web ARIA backend retaining at most `max_announcements` (clamped into
    /// `1..=MAX_ANNOUNCEMENTS_CAPACITY`).
    pub fn with_capacity(max_announcements: usize) -> Self {
        let clamped = max_announcements.clamp(1, MAX_ANNOUNCEMENTS_CAPACITY);
        Self {
            state: Mutex::new(WebAriaBackendState {
                aria_snapshots: BTreeMap::new(),
                author_index: BTreeMap::new(),
                synced_dom_keys: BTreeMap::new(),
                last_dom_diffs: Vec::new(),
                last_live_polite_text: None,
                last_live_assertive_text: None,
                latest_tree_update: None,
                announcements: VecDeque::with_capacity(clamped.min(DEFAULT_MAX_ANNOUNCEMENTS)),
                max_announcements: clamped,
                preferences: A11yPreferences::default(),
            }),
        }
    }

    /// Returns the latest ARIA attribute snapshot keyed by [`accesskit::NodeId`].
    pub fn aria_snapshots(&self) -> BTreeMap<accesskit::NodeId, BTreeMap<String, String>> {
        let guard = lock_or_recover(&self.state);
        guard.aria_snapshots.clone()
    }

    /// Returns the recorded ARIA attributes for a specific [`accesskit::NodeId`], if present.
    pub fn node_aria_attributes(
        &self,
        node_id: accesskit::NodeId,
    ) -> Option<BTreeMap<String, String>> {
        let guard = lock_or_recover(&self.state);
        guard.aria_snapshots.get(&node_id).cloned()
    }

    /// Returns the recorded ARIA attributes for the node matching `author_id` (`data-a11y-id`).
    pub fn author_aria_attributes(&self, author_id: &str) -> Option<BTreeMap<String, String>> {
        let guard = lock_or_recover(&self.state);
        let node_id = guard.author_index.get(author_id)?;
        guard.aria_snapshots.get(node_id).cloned()
    }

    /// Returns the DOM attribute diffs computed during the most recent `push_tree_update`,
    /// including removed stale attributes.
    pub fn last_dom_diffs(&self) -> Vec<DomAriaSyncDiff> {
        let guard = lock_or_recover(&self.state);
        guard.last_dom_diffs.clone()
    }

    /// Returns the last text written to the DOM live region for `politeness`, if any.
    pub fn last_live_region_text(&self, politeness: A11yLivePoliteness) -> Option<String> {
        let guard = lock_or_recover(&self.state);
        match politeness {
            A11yLivePoliteness::Off => None,
            A11yLivePoliteness::Polite => guard.last_live_polite_text.clone(),
            A11yLivePoliteness::Assertive => guard.last_live_assertive_text.clone(),
        }
    }

    /// Returns the most recently pushed [`accesskit::TreeUpdate`].
    pub fn latest_tree_update(&self) -> Option<accesskit::TreeUpdate> {
        let guard = lock_or_recover(&self.state);
        guard.latest_tree_update.clone()
    }

    /// Returns bounded live-region announcements recorded by this backend.
    pub fn announcements(&self) -> Vec<AnnouncementRecord> {
        let guard = lock_or_recover(&self.state);
        guard.announcements.iter().cloned().collect()
    }

    /// Returns the latest accessibility preferences applied to this backend.
    pub fn preferences(&self) -> A11yPreferences {
        let guard = lock_or_recover(&self.state);
        guard.preferences
    }

    fn cleanup_state(&self) {
        let stale_targets = {
            let mut guard = lock_or_recover(&self.state);
            let stale: Vec<DomAriaSyncDiff> = guard
                .synced_dom_keys
                .iter()
                .filter(|(_, keys)| !keys.is_empty())
                .map(|(a11y_id, keys)| DomAriaSyncDiff {
                    a11y_id: a11y_id.clone(),
                    set_attrs: BTreeMap::new(),
                    remove_keys: keys.iter().cloned().collect(),
                })
                .collect();
            guard.synced_dom_keys.clear();
            guard.last_dom_diffs.clear();
            guard.last_live_polite_text = None;
            guard.last_live_assertive_text = None;
            stale
        };

        #[cfg(target_arch = "wasm32")]
        {
            sync_aria_to_dom(&stale_targets);
            cleanup_web_dom();
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = stale_targets;
    }
}

impl Default for WebAriaBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WebAriaBackend {
    fn drop(&mut self) {
        self.cleanup_state();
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
                let clean_author = crate::tree::sanitize_a11y_inline_text(author_id);
                author_index.insert(clean_author.clone(), *node_id);
                clean_author
            } else {
                node_id.0.to_string()
            };
            dom_targets.push((selector_id, attrs.clone()));
            aria_snapshots.insert(*node_id, attrs);
        }

        let dom_diffs = {
            let mut guard = lock_or_recover(&self.state);
            let diffs = compute_dom_aria_diffs(&mut guard.synced_dom_keys, &dom_targets);
            guard.aria_snapshots = aria_snapshots;
            guard.author_index = author_index;
            guard.last_dom_diffs = diffs.clone();
            guard.latest_tree_update = Some(update);
            diffs
        };

        #[cfg(target_arch = "wasm32")]
        {
            ensure_live_regions_in_dom();
            sync_aria_to_dom(&dom_diffs);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = dom_diffs;

        Ok(())
    }

    fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
        let clean = validate_and_sanitize_record(record)?;
        let rendered_text = {
            let mut guard = lock_or_recover(&self.state);
            while guard.announcements.len() >= guard.max_announcements {
                guard.announcements.pop_front();
            }
            let rendered = match clean.politeness {
                A11yLivePoliteness::Off => None,
                A11yLivePoliteness::Polite => {
                    let text = format_live_announcement_text(
                        &clean.message,
                        guard.last_live_polite_text.as_deref(),
                    );
                    guard.last_live_polite_text = Some(text.clone());
                    Some(text)
                }
                A11yLivePoliteness::Assertive => {
                    let text = format_live_announcement_text(
                        &clean.message,
                        guard.last_live_assertive_text.as_deref(),
                    );
                    guard.last_live_assertive_text = Some(text.clone());
                    Some(text)
                }
            };
            guard.announcements.push_back(clean);
            rendered
        };

        #[cfg(target_arch = "wasm32")]
        if let Some(rendered) = rendered_text {
            sync_live_announcement_to_dom(record.politeness, &rendered);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = rendered_text;

        Ok(())
    }

    fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        {
            let mut guard = lock_or_recover(&self.state);
            guard.preferences = prefs;
        }

        #[cfg(target_arch = "wasm32")]
        sync_preferences_to_dom(prefs);

        Ok(())
    }

    fn shutdown(&self) {
        self.cleanup_state();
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
        let clean = crate::tree::sanitize_a11y_inline_text(label);
        if !clean.is_empty() {
            attrs.insert("aria-label".to_string(), clean);
        }
    }
    if let Some(description) = node.description() {
        let clean = crate::tree::sanitize_a11y_inline_text(description);
        if !clean.is_empty() {
            attrs.insert("aria-description".to_string(), clean);
        }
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
        let clean = crate::tree::sanitize_a11y_inline_text(value_text);
        if !clean.is_empty() {
            attrs.insert("aria-valuetext".to_string(), clean);
        }
    }

    attrs
}

#[cfg(target_arch = "wasm32")]
const LIVE_REGION_POLITE_ID: &str = "draki-a11y-live-polite";
#[cfg(target_arch = "wasm32")]
const LIVE_REGION_ASSERTIVE_ID: &str = "draki-a11y-live-assertive";
#[cfg(target_arch = "wasm32")]
const PREFERENCE_DOM_ATTRS: &[&str] = &[
    "data-a11y-reduced-motion",
    "data-a11y-high-contrast",
    "data-a11y-screen-reader",
];

#[cfg(target_arch = "wasm32")]
fn sync_aria_to_dom(diffs: &[DomAriaSyncDiff]) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };

    for diff in diffs {
        let selector = diff.css_selector();
        let Ok(Some(element)) = document.query_selector(&selector) else {
            continue;
        };
        for stale_key in &diff.remove_keys {
            let _ = element.remove_attribute(stale_key);
        }
        for (key, value) in &diff.set_attrs {
            let _ = element.set_attribute(key, value);
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn ensure_live_region(
    document: &web_sys::Document,
    politeness: A11yLivePoliteness,
) -> Option<web_sys::Element> {
    let (region_id, live_value, role_value) = match politeness {
        A11yLivePoliteness::Off => return None,
        A11yLivePoliteness::Polite => (LIVE_REGION_POLITE_ID, "polite", "status"),
        A11yLivePoliteness::Assertive => (LIVE_REGION_ASSERTIVE_ID, "assertive", "alert"),
    };
    if let Some(existing) = document.get_element_by_id(region_id) {
        return Some(existing);
    }
    let el = document.create_element("div").ok()?;
    let _ = el.set_attribute("id", region_id);
    let _ = el.set_attribute("aria-live", live_value);
    let _ = el.set_attribute("aria-atomic", "true");
    let _ = el.set_attribute("role", role_value);
    let _ = el.set_attribute(
        "style",
        "position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0",
    );
    if let Some(body) = document.body() {
        let _ = body.append_child(&el);
    }
    Some(el)
}

#[cfg(target_arch = "wasm32")]
fn ensure_live_regions_in_dom() {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let _ = ensure_live_region(&document, A11yLivePoliteness::Polite);
    let _ = ensure_live_region(&document, A11yLivePoliteness::Assertive);
}

#[cfg(target_arch = "wasm32")]
fn sync_live_announcement_to_dom(politeness: A11yLivePoliteness, rendered_text: &str) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Some(region) = ensure_live_region(&document, politeness) else {
        return;
    };
    region.set_text_content(Some(""));
    region.set_text_content(Some(rendered_text));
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
        if prefs.reduced_motion {
            "true"
        } else {
            "false"
        },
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

#[cfg(target_arch = "wasm32")]
fn cleanup_web_dom() {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    for region_id in [LIVE_REGION_POLITE_ID, LIVE_REGION_ASSERTIVE_ID] {
        if let Some(el) = document.get_element_by_id(region_id) {
            el.remove();
        }
    }
    if let Some(doc_el) = document.document_element() {
        for attr in PREFERENCE_DOM_ATTRS {
            let _ = doc_el.remove_attribute(attr);
        }
    }
}

#[cfg(test)]
mod poison_safety_tests {
    use super::*;
    use crate::tree::{A11yNode, A11yNodeId, A11yRole, A11yTree};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    fn poison_mutex<T>(mutex: &Mutex<T>) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _guard = mutex.lock().unwrap();
            panic!("simulated mutex poison");
        }));
        assert!(mutex.is_poisoned());
    }

    #[test]
    fn all_a11y_backends_recover_from_poisoned_mutexes_and_sanitize_direct_records() {
        let tree = A11yTree::new(
            A11yNode::new(A11yNodeId::new("root").unwrap(), A11yRole::Window).with_label("App"),
        );
        let rec = AnnouncementRecord {
            sequence: 1,
            message: "  Ready\r\n\tnow\x07\u{202E}  ".to_string(),
            politeness: A11yLivePoliteness::Polite,
        };
        let prefs = A11yPreferences {
            reduced_motion: true,
            high_contrast: true,
            screen_reader_active: true,
        };

        // 1. AccessKitBackend poison recovery
        let ak = AccessKitBackend::with_capacity(0, 0);
        poison_mutex(&ak.state);
        ak.push_tree_update(tree.to_accesskit_update()).unwrap();
        ak.announce(&rec).unwrap();
        ak.set_preferences(prefs).unwrap();
        assert!(ak.latest_tree_update().is_some());
        assert_eq!(ak.drain_pending_updates().len(), 1);
        assert_eq!(ak.announcements()[0].message, "Ready  now");
        assert_eq!(ak.preferences(), prefs);
        assert!(matches!(
            ak.announce(&AnnouncementRecord {
                sequence: 2,
                message: "bad\0nul".to_string(),
                politeness: A11yLivePoliteness::Polite,
            }),
            Err(A11yError::InvalidPayload(_))
        ));

        // 2. InMemoryA11yBackend poison recovery
        let mem = InMemoryA11yBackend::with_capacity(0, 0);
        poison_mutex(&mem.state);
        mem.push_tree_update(tree.to_accesskit_update()).unwrap();
        mem.announce(&rec).unwrap();
        mem.set_preferences(prefs).unwrap();
        assert_eq!(mem.updates().len(), 1);
        assert!(mem.latest_update().is_some());
        assert_eq!(mem.announcements()[0].message, "Ready  now");
        assert_eq!(mem.preferences(), prefs);

        // 3. WebAriaBackend poison recovery (including shutdown & Drop while poisoned)
        let web = WebAriaBackend::with_capacity(0);
        poison_mutex(&web.state);
        web.push_tree_update(tree.to_accesskit_update()).unwrap();
        web.announce(&rec).unwrap();
        web.set_preferences(prefs).unwrap();
        assert_eq!(web.aria_snapshots().len(), 1);
        assert!(web.author_aria_attributes("root").is_some());
        assert_eq!(web.announcements()[0].message, "Ready  now");
        assert_eq!(
            web.last_live_region_text(A11yLivePoliteness::Polite)
                .as_deref(),
            Some("Ready  now")
        );
        assert_eq!(web.preferences(), prefs);
        poison_mutex(&web.state);
        web.shutdown();
        assert!(web.last_dom_diffs().is_empty());
        poison_mutex(&web.state);
        drop(web);
    }

    #[test]
    fn css_selector_escapes_quotes_backslashes_and_control_chars() {
        let diff = DomAriaSyncDiff {
            a11y_id: "btn\"evil\\path\x07".to_string(),
            set_attrs: BTreeMap::new(),
            remove_keys: Vec::new(),
        };
        assert_eq!(
            diff.css_selector(),
            r#"[data-a11y-id="btn\"evil\\path\7 "]"#
        );
    }
}
