//! Cross-engine accessibility plugin bridging Draki semantic trees to AccessKit,
//! deterministic focus/trap management, live announcements, and WCAG 2.1 auditing.

mod announcer;
mod audit;
mod backend;
mod error;
mod focus;
mod tree;

use std::sync::{Arc, Mutex};

use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AppHandle, BootContext, DrakiPlugin, EngineKind, PluginError,
    SystemEvent, TargetPlatform, WindowHandleRef,
};
use serde::{Deserialize, Serialize};

pub use announcer::{
    A11yPreferences, AnnouncementRecord, DEFAULT_MAX_ANNOUNCEMENTS, LiveRegionAnnouncer,
};
pub use audit::{
    A11yAuditFinding, A11yAuditOptions, A11yAuditReport, A11yAuditRule, A11yAuditSeverity,
    WCAG_AA_LARGE_CONTRAST, WCAG_AA_NORMAL_CONTRAST, WCAG_AAA_NORMAL_CONTRAST, audit_tree,
    audit_tree_with_options, composite_over, contrast_ratio, relative_luminance,
};
pub use backend::{
    A11yBackend, AccessKitBackend, DEFAULT_MAX_UPDATES, InMemoryA11yBackend, WebAriaBackend,
};
pub use error::A11yError;
pub use focus::{FocusManager, FocusTrapFrame};
pub use tree::{
    A11yLivePoliteness, A11yNode, A11yNodeId, A11yRect, A11yRole, A11yState, A11yTree, CheckedState,
};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "a11y";

/// Structured accessibility events emitted to [`A11yEventListener`] and [`AppHandle`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum A11yEvent {
    FocusChanged {
        previous: Option<A11yNodeId>,
        current: Option<A11yNodeId>,
    },
    Announcement {
        sequence: u64,
        message: String,
        politeness: A11yLivePoliteness,
    },
    FocusTrapChanged {
        active_container: Option<A11yNodeId>,
        depth: usize,
    },
    PreferencesChanged(A11yPreferences),
    ActionRequested {
        node_id: A11yNodeId,
        action: String,
    },
}

impl A11yEvent {
    pub const fn event_kind(&self) -> &'static str {
        match self {
            Self::FocusChanged { .. } => "focus_changed",
            Self::Announcement { .. } => "announcement",
            Self::FocusTrapChanged { .. } => "focus_trap_changed",
            Self::PreferencesChanged(_) => "preferences_changed",
            Self::ActionRequested { .. } => "action_requested",
        }
    }
}

/// Observer notified whenever accessibility focus, trap, announcement, preference, or action
/// events occur.
pub trait A11yEventListener: Send + Sync {
    fn on_a11y_event(&self, event: &A11yEvent);
}

/// Null Object implementation of [`A11yEventListener`] that discards all events.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyA11yEventListener;

impl A11yEventListener for DummyA11yEventListener {
    fn on_a11y_event(&self, _event: &A11yEvent) {}
}

struct A11yPluginState {
    tree: A11yTree,
    focus: FocusManager,
    announcer: LiveRegionAnnouncer,
    preferences: A11yPreferences,
    app_handle: Option<AppHandle>,
}

/// Draki accessibility plugin combining an AccessKit semantic bridge, nested focus trap stack,
/// bounded live-region announcer, and automated WCAG 2.1 auditor.
pub struct A11yPlugin<B: A11yBackend = AccessKitBackend> {
    backend: B,
    mutation_lock: Mutex<()>,
    state: Mutex<A11yPluginState>,
    listener: Arc<dyn A11yEventListener>,
}

impl A11yPlugin<AccessKitBackend> {
    pub fn new() -> Self {
        Self::with_backend(AccessKitBackend::new())
    }
}

impl A11yPlugin<WebAriaBackend> {
    /// Creates an accessibility plugin backed by [`WebAriaBackend`] for Web/DOM targets.
    pub fn web() -> Self {
        Self::with_backend(WebAriaBackend::new())
    }
}

impl Default for A11yPlugin<AccessKitBackend> {
    fn default() -> Self {
        Self::new()
    }
}

impl<B: A11yBackend> A11yPlugin<B> {
    pub fn with_backend(backend: B) -> Self {
        Self {
            backend,
            mutation_lock: Mutex::new(()),
            state: Mutex::new(A11yPluginState {
                tree: A11yTree::default(),
                focus: FocusManager::new(),
                announcer: LiveRegionAnnouncer::default(),
                preferences: A11yPreferences::default(),
                app_handle: None,
            }),
            listener: Arc::new(DummyA11yEventListener),
        }
    }

    pub fn with_tree(self, tree: A11yTree) -> Self {
        {
            let mut guard = self.state.lock().expect("a11y plugin state mutex poisoned");
            guard.tree = tree;
            guard.focus = FocusManager::new();
        }
        self
    }

    pub fn with_listener(mut self, listener: Arc<dyn A11yEventListener>) -> Self {
        self.listener = listener;
        self
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn set_tree(&self, tree: A11yTree) -> Result<accesskit::TreeUpdate, A11yError> {
        let (update, events, handle) = {
            let _op = self
                .mutation_lock
                .lock()
                .expect("a11y mutation lock poisoned");
            let (prev_focus, prev_trap, prev_depth, mut candidate_tree, mut candidate_focus) = {
                let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
                (
                    guard.focus.focused().cloned(),
                    guard.focus.active_trap().cloned(),
                    guard.focus.trap_depth(),
                    tree,
                    guard.focus.clone(),
                )
            };

            candidate_focus.sync_with_tree(&mut candidate_tree);
            let next_focus = candidate_focus.focused().cloned();
            let next_trap = candidate_focus.active_trap().cloned();
            let next_depth = candidate_focus.trap_depth();
            let update = candidate_tree.to_accesskit_update();

            self.backend.push_tree_update(update.clone())?;

            let handle = {
                let mut guard = self.state.lock().expect("a11y plugin state mutex poisoned");
                guard.tree = candidate_tree;
                guard.focus = candidate_focus;
                guard.app_handle.clone()
            };

            let mut events = Vec::new();
            if prev_trap != next_trap || prev_depth != next_depth {
                events.push(A11yEvent::FocusTrapChanged {
                    active_container: next_trap,
                    depth: next_depth,
                });
            }
            if prev_focus != next_focus {
                events.push(A11yEvent::FocusChanged {
                    previous: prev_focus,
                    current: next_focus,
                });
            }
            (update, events, handle)
        };

        for event in &events {
            self.broadcast(handle.as_ref(), event);
        }
        Ok(update)
    }

    pub fn tree_snapshot(&self) -> A11yTree {
        let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
        guard.tree.clone()
    }

    pub fn to_accesskit_update(&self) -> accesskit::TreeUpdate {
        let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
        guard.tree.to_accesskit_update()
    }

    pub fn audit(&self) -> A11yAuditReport {
        let snapshot = self.tree_snapshot();
        audit_tree(&snapshot)
    }

    pub fn audit_with_options(&self, options: A11yAuditOptions) -> A11yAuditReport {
        let snapshot = self.tree_snapshot();
        audit_tree_with_options(&snapshot, options)
    }

    pub fn focused_node(&self) -> Option<A11yNodeId> {
        let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
        guard.focus.focused().cloned()
    }

    pub fn active_trap(&self) -> Option<A11yNodeId> {
        let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
        guard.focus.active_trap().cloned()
    }

    pub fn trap_depth(&self) -> usize {
        let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
        guard.focus.trap_depth()
    }

    fn apply_focus_transition<T>(
        &self,
        emit_trap_change: bool,
        mutate: impl FnOnce(&mut A11yTree, &mut FocusManager) -> Result<T, A11yError>,
    ) -> Result<T, A11yError> {
        let (result, events, handle) = {
            let _op = self
                .mutation_lock
                .lock()
                .expect("a11y mutation lock poisoned");
            let (previous, mut tree, mut focus) = {
                let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
                (
                    guard.focus.focused().cloned(),
                    guard.tree.clone(),
                    guard.focus.clone(),
                )
            };

            let result = mutate(&mut tree, &mut focus)?;
            let next_focus = focus.focused().cloned();
            let active_container = focus.active_trap().cloned();
            let depth = focus.trap_depth();
            let update = tree.to_accesskit_update();

            self.backend.push_tree_update(update)?;

            let handle = {
                let mut guard = self.state.lock().expect("a11y plugin state mutex poisoned");
                guard.tree = tree;
                guard.focus = focus;
                guard.app_handle.clone()
            };

            let mut events = Vec::new();
            if emit_trap_change {
                events.push(A11yEvent::FocusTrapChanged {
                    active_container,
                    depth,
                });
            }
            if previous != next_focus {
                events.push(A11yEvent::FocusChanged {
                    previous,
                    current: next_focus,
                });
            }
            (result, events, handle)
        };

        for event in &events {
            self.broadcast(handle.as_ref(), event);
        }
        Ok(result)
    }

    pub fn focus_node(&self, id: &A11yNodeId) -> Result<A11yNodeId, A11yError> {
        self.apply_focus_transition(false, |tree, focus| focus.focus_node(tree, id))
    }

    pub fn focus_next(&self) -> Result<Option<A11yNodeId>, A11yError> {
        self.apply_focus_transition(false, |tree, focus| Ok(focus.focus_next(tree)))
    }

    pub fn focus_prev(&self) -> Result<Option<A11yNodeId>, A11yError> {
        self.apply_focus_transition(false, |tree, focus| Ok(focus.focus_prev(tree)))
    }

    pub fn push_trap(&self, container_id: A11yNodeId) -> Result<Option<A11yNodeId>, A11yError> {
        self.apply_focus_transition(true, |tree, focus| focus.push_trap(tree, container_id))
    }

    pub fn pop_trap(&self) -> Result<Option<A11yNodeId>, A11yError> {
        self.apply_focus_transition(true, |tree, focus| focus.pop_trap(tree))
    }

    pub fn move_in_group(
        &self,
        group_id: &A11yNodeId,
        delta: isize,
    ) -> Result<Option<A11yNodeId>, A11yError> {
        self.apply_focus_transition(false, |tree, focus| {
            focus.move_in_group(tree, group_id, delta)
        })
    }

    pub fn announce(
        &self,
        message: impl Into<String>,
        politeness: A11yLivePoliteness,
    ) -> Result<AnnouncementRecord, A11yError> {
        let message = message.into();
        let (record, handle) = {
            let _op = self
                .mutation_lock
                .lock()
                .expect("a11y mutation lock poisoned");
            let mut announcer = {
                let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
                guard.announcer.clone()
            };
            let record = announcer.announce(message, politeness)?;

            self.backend.announce(&record)?;

            let handle = {
                let mut guard = self.state.lock().expect("a11y plugin state mutex poisoned");
                guard.announcer = announcer;
                guard.app_handle.clone()
            };
            (record, handle)
        };
        self.broadcast(
            handle.as_ref(),
            &A11yEvent::Announcement {
                sequence: record.sequence,
                message: record.message.clone(),
                politeness: record.politeness,
            },
        );
        Ok(record)
    }

    pub fn announcements(&self) -> Vec<AnnouncementRecord> {
        let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
        guard.announcer.history().iter().cloned().collect()
    }

    pub fn preferences(&self) -> A11yPreferences {
        let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
        guard.preferences
    }

    fn update_preferences(
        &self,
        mutate: impl FnOnce(&mut A11yPreferences),
    ) -> Result<(), A11yError> {
        let (prefs, handle) = {
            let _op = self
                .mutation_lock
                .lock()
                .expect("a11y mutation lock poisoned");
            let mut prefs = {
                let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
                guard.preferences
            };
            mutate(&mut prefs);
            self.backend.set_preferences(prefs)?;
            let handle = {
                let mut guard = self.state.lock().expect("a11y plugin state mutex poisoned");
                guard.preferences = prefs;
                guard.app_handle.clone()
            };
            (prefs, handle)
        };
        self.broadcast(handle.as_ref(), &A11yEvent::PreferencesChanged(prefs));
        Ok(())
    }

    pub fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
        self.update_preferences(|current| *current = prefs)
    }

    pub fn set_reduced_motion(&self, enabled: bool) -> Result<(), A11yError> {
        self.update_preferences(|prefs| prefs.reduced_motion = enabled)
    }

    pub fn set_high_contrast(&self, enabled: bool) -> Result<(), A11yError> {
        self.update_preferences(|prefs| prefs.high_contrast = enabled)
    }

    pub fn set_screen_reader_active(&self, active: bool) -> Result<(), A11yError> {
        self.update_preferences(|prefs| prefs.screen_reader_active = active)
    }

    /// Processes an incoming [`accesskit::ActionRequest`] from an assistive technology adapter.
    pub fn handle_accesskit_action(
        &self,
        request: &accesskit::ActionRequest,
    ) -> Result<(), A11yError> {
        if request.target_tree != accesskit::TreeId::ROOT {
            return Err(A11yError::NodeNotFound {
                id: format!("tree:{:?}", request.target_tree),
            });
        }

        let (node_id, handle) = {
            let guard = self.state.lock().expect("a11y plugin state mutex poisoned");
            let node_id = guard
                .tree
                .node_id_for_accesskit(request.target_node)
                .cloned()
                .ok_or_else(|| A11yError::NodeNotFound {
                    id: format!("accesskit#{}", request.target_node.0),
                })?;

            let node = guard
                .tree
                .node(&node_id)
                .ok_or_else(|| A11yError::NodeNotFound {
                    id: node_id.to_string(),
                })?;
            let out_of_trap = guard
                .focus
                .active_trap()
                .is_some_and(|trap| !guard.tree.is_descendant_or_self(trap, &node_id));
            if node.state.disabled || guard.tree.is_hidden_in_tree(&node_id) || out_of_trap {
                return Err(A11yError::NotFocusable {
                    id: node_id.to_string(),
                });
            }

            (node_id, guard.app_handle.clone())
        };

        if request.action == accesskit::Action::Focus {
            self.focus_node(&node_id)?;
        }

        self.broadcast(
            handle.as_ref(),
            &A11yEvent::ActionRequested {
                node_id,
                action: format!("{:?}", request.action),
            },
        );
        Ok(())
    }

    fn broadcast(&self, handle: Option<&AppHandle>, event: &A11yEvent) {
        self.listener.on_a11y_event(event);
        if let Some(app_handle) = handle {
            let payload =
                serde_json::to_string(event).expect("A11yEvent serialization cannot fail");
            let _ = app_handle.emit_plugin_event(PLUGIN_NAME, event.event_kind(), payload);
        }
    }

    fn dispatch_plugin_command(&self, kind: &str, payload: &str) -> Option<Result<(), A11yError>> {
        let outcome = match kind {
            "announce" => parse_announce_payload(payload)
                .and_then(|(message, politeness)| self.announce(message, politeness).map(|_| ())),
            "push_trap" => parse_id_payload(payload, "container_id")
                .and_then(|container_id| self.push_trap(container_id).map(|_| ())),
            "pop_trap" => self.pop_trap().map(|_| ()),
            "focus" => parse_id_payload(payload, "node_id")
                .and_then(|node_id| self.focus_node(&node_id).map(|_| ())),
            "focus_next" => self.focus_next().map(|_| ()),
            "focus_prev" => self.focus_prev().map(|_| ()),
            "set_reduced_motion" => {
                parse_bool_payload(payload).and_then(|enabled| self.set_reduced_motion(enabled))
            }
            "set_high_contrast" => {
                parse_bool_payload(payload).and_then(|enabled| self.set_high_contrast(enabled))
            }
            _ => return None,
        };
        Some(outcome)
    }
}

impl<B: A11yBackend + 'static> DrakiPlugin for A11yPlugin<B> {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        let initial_update = {
            let mut guard = self.state.lock().expect("a11y plugin state mutex poisoned");
            guard.app_handle = Some(ctx.handle().clone());
            guard.tree.to_accesskit_update()
        };
        self.backend
            .push_tree_update(initial_update)
            .map_err(|err| PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            })
    }

    fn on_window_ready(
        &mut self,
        _ctx: &BootContext,
        _window: &WindowHandleRef<'_>,
    ) -> Result<(), PluginError> {
        let update = self.to_accesskit_update();
        self.backend
            .push_tree_update(update)
            .map_err(|err| PluginError::OperationFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            })
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME {
            return;
        }

        {
            let mut guard = self.state.lock().expect("a11y plugin state mutex poisoned");
            if guard.app_handle.is_none() {
                guard.app_handle = Some(ctx.handle().clone());
            }
        }

        if let Some(Err(err)) =
            self.dispatch_plugin_command(&plugin_event.kind, &plugin_event.payload)
        {
            let payload = serde_json::json!({
                "command": plugin_event.kind,
                "error": err.to_string(),
            })
            .to_string();
            let _ = ctx
                .handle()
                .emit_plugin_event(PLUGIN_NAME, "failed", payload);
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        let mut guard = self.state.lock().expect("a11y plugin state mutex poisoned");
        guard.app_handle = None;
    }
}

#[derive(Deserialize)]
struct AnnouncePayload {
    message: String,
    #[serde(default = "default_polite")]
    politeness: A11yLivePoliteness,
}

const fn default_polite() -> A11yLivePoliteness {
    A11yLivePoliteness::Polite
}

fn parse_announce_payload(raw: &str) -> Result<(String, A11yLivePoliteness), A11yError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(A11yError::EmptyAnnouncement);
    }

    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        let parsed: AnnouncePayload = serde_json::from_str(trimmed)
            .map_err(|err| A11yError::InvalidPayload(err.to_string()))?;
        return Ok((parsed.message, parsed.politeness));
    }

    // Compiled `pluginEffect("a11y", "announce", [msg, politeness])` joins arguments with `\n`.
    if let Some((msg, tail)) = raw.rsplit_once('\n') {
        match tail.trim().to_ascii_lowercase().as_str() {
            "polite" => return Ok((msg.to_string(), A11yLivePoliteness::Polite)),
            "assertive" => return Ok((msg.to_string(), A11yLivePoliteness::Assertive)),
            "off" => return Err(A11yError::AnnouncementPolitenessOff),
            _ => {}
        }
    }

    Ok((trimmed.to_string(), A11yLivePoliteness::Polite))
}

fn parse_id_payload(raw: &str, primary_key: &str) -> Result<A11yNodeId, A11yError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(A11yError::EmptyNodeId);
    }

    if trimmed.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|err| A11yError::InvalidPayload(err.to_string()))?;
        let id = value
            .get(primary_key)
            .or_else(|| value.get("id"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                A11yError::InvalidPayload(format!("missing string field `{primary_key}`"))
            })?;
        return A11yNodeId::new(id);
    }

    if trimmed.starts_with('"') {
        let parsed: String = serde_json::from_str(trimmed)
            .map_err(|err| A11yError::InvalidPayload(err.to_string()))?;
        return A11yNodeId::new(parsed);
    }

    A11yNodeId::new(trimmed)
}

fn parse_bool_payload(raw: &str) -> Result<bool, A11yError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|err| A11yError::InvalidPayload(err.to_string()))?;
        return value
            .get("enabled")
            .or_else(|| value.get("value"))
            .and_then(serde_json::Value::as_bool)
            .ok_or_else(|| {
                A11yError::InvalidPayload("missing boolean field `enabled`".to_string())
            });
    }

    match trimmed.to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(A11yError::InvalidPayload(format!(
            "expected boolean payload, got `{trimmed}`"
        ))),
    }
}
