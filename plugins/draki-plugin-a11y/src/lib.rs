//! Cross-engine accessibility plugin bridging Draki semantic trees to AccessKit,
//! deterministic focus/trap management, live announcements, and WCAG 2.1 auditing.

mod announcer;
mod audit;
mod backend;
mod error;
mod focus;
mod tree;

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::ThreadId;

use draki_runtime::sync::lock_or_recover;
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AppHandle, BootContext, DrakiPlugin, EngineKind, PluginError,
    SystemEvent, TargetPlatform, WindowHandleRef,
};
use serde::{Deserialize, Serialize};

pub use announcer::{
    A11yPreferences, AnnouncementRecord, DEFAULT_MAX_ANNOUNCEMENTS, LiveRegionAnnouncer,
    MAX_ANNOUNCEMENT_BYTES, MAX_ANNOUNCEMENTS_CAPACITY, sanitize_a11y_announcement,
};
pub use audit::{
    A11yAuditFinding, A11yAuditOptions, A11yAuditReport, A11yAuditRule, A11yAuditSeverity,
    WCAG_AA_LARGE_CONTRAST, WCAG_AA_NORMAL_CONTRAST, WCAG_AAA_NORMAL_CONTRAST, audit_tree,
    audit_tree_with_options, composite_over, contrast_ratio, relative_luminance,
};
pub use backend::{
    A11yBackend, AccessKitBackend, DEFAULT_MAX_UPDATES, DomAriaSyncDiff, InMemoryA11yBackend,
    MAX_UPDATES_CAPACITY, WebAriaBackend,
};
pub use error::A11yError;
pub use focus::{FocusManager, FocusTrapFrame, MAX_FOCUS_TRAP_DEPTH};
pub use tree::{
    A11yLivePoliteness, A11yNode, A11yNodeId, A11yRect, A11yRole, A11yState, A11yTree,
    CheckedState, MAX_NODE_ID_BYTES,
};

/// Unique plugin identifier registered with [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "a11y";

/// Maximum permitted raw byte length for an `"a11y"` plugin command payload (64 KiB).
pub const MAX_A11Y_PAYLOAD_BYTES: usize = 64 * 1024;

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
    active_delivery: Option<(ThreadId, usize)>,
    tree_gen: u64,
    announcer_gen: u64,
    prefs_gen: u64,
}

/// RAII delivery turn serializing cross-thread backend calls without holding any `MutexGuard`
/// across external callbacks, while allowing same-thread re-entrant backend callbacks to proceed
/// without deadlocking.
struct DeliveryTurn<'a> {
    state: &'a Mutex<A11yPluginState>,
    cv: &'a Condvar,
    active: bool,
}

impl<'a> DeliveryTurn<'a> {
    fn new(state: &'a Mutex<A11yPluginState>, cv: &'a Condvar) -> Self {
        Self {
            state,
            cv,
            active: false,
        }
    }

    fn enter(&mut self) -> MutexGuard<'a, A11yPluginState> {
        let current = std::thread::current().id();
        let mut guard = lock_or_recover(self.state);
        while let Some((owner, _)) = guard.active_delivery {
            if owner == current {
                break;
            }
            guard = self
                .cv
                .wait(guard)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        match &mut guard.active_delivery {
            Some((_, depth)) => *depth = depth.saturating_add(1),
            None => guard.active_delivery = Some((current, 1)),
        }
        self.active = true;
        guard
    }

    fn release(mut self) {
        self.release_inner();
        self.active = false;
    }

    fn release_inner(&self) {
        if !self.active {
            return;
        }
        let should_notify = {
            let mut guard = lock_or_recover(self.state);
            match &mut guard.active_delivery {
                Some((_, depth)) if *depth > 1 => {
                    *depth -= 1;
                    false
                }
                Some(_) => {
                    guard.active_delivery = None;
                    true
                }
                None => false,
            }
        };
        if should_notify {
            self.cv.notify_all();
        }
    }
}

impl Drop for DeliveryTurn<'_> {
    fn drop(&mut self) {
        if self.active {
            self.release_inner();
            self.active = false;
        }
    }
}

enum PendingRollback {
    Tree {
        prev_tree: Box<A11yTree>,
        prev_focus: FocusManager,
        prev_gen: u64,
        expected_gen: u64,
    },
    Announcer {
        prev_announcer: LiveRegionAnnouncer,
        prev_gen: u64,
        expected_gen: u64,
    },
    Preferences {
        prev_prefs: A11yPreferences,
        prev_gen: u64,
        expected_gen: u64,
    },
}

/// RAII guard restoring prior state and generation if a backend call returns `Err` or panics
/// before [`Self::commit`] is called.
///
/// Always construct after releasing the state `MutexGuard` while an outer [`DeliveryTurn`] is
/// live, so LIFO drop executes rollback before releasing the delivery turn.
struct RollbackGuard<'a> {
    state: &'a Mutex<A11yPluginState>,
    pending: Option<PendingRollback>,
}

impl<'a> RollbackGuard<'a> {
    fn new(state: &'a Mutex<A11yPluginState>, pending: PendingRollback) -> Self {
        Self {
            state,
            pending: Some(pending),
        }
    }

    fn commit(mut self) {
        self.pending = None;
    }
}

impl Drop for RollbackGuard<'_> {
    fn drop(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let mut guard = lock_or_recover(self.state);
        match pending {
            PendingRollback::Tree {
                prev_tree,
                prev_focus,
                prev_gen,
                expected_gen,
            } => {
                if guard.tree_gen == expected_gen {
                    guard.tree = *prev_tree;
                    guard.focus = prev_focus;
                    guard.tree_gen = prev_gen;
                }
            }
            PendingRollback::Announcer {
                prev_announcer,
                prev_gen,
                expected_gen,
            } => {
                if guard.announcer_gen == expected_gen {
                    guard.announcer = prev_announcer;
                    guard.announcer_gen = prev_gen;
                }
            }
            PendingRollback::Preferences {
                prev_prefs,
                prev_gen,
                expected_gen,
            } => {
                if guard.prefs_gen == expected_gen {
                    guard.preferences = prev_prefs;
                    guard.prefs_gen = prev_gen;
                }
            }
        }
    }
}

/// Draki accessibility plugin combining an AccessKit semantic bridge, nested focus trap stack,
/// bounded live-region announcer, and automated WCAG 2.1 auditor.
pub struct A11yPlugin<B: A11yBackend = AccessKitBackend> {
    backend: B,
    state: Mutex<A11yPluginState>,
    delivery_cv: Condvar,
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
            state: Mutex::new(A11yPluginState {
                tree: A11yTree::default(),
                focus: FocusManager::new(),
                announcer: LiveRegionAnnouncer::default(),
                preferences: A11yPreferences::default(),
                app_handle: None,
                active_delivery: None,
                tree_gen: 0,
                announcer_gen: 0,
                prefs_gen: 0,
            }),
            delivery_cv: Condvar::new(),
            listener: Arc::new(DummyA11yEventListener),
        }
    }

    pub fn with_tree(self, tree: A11yTree) -> Self {
        {
            let mut guard = lock_or_recover(&self.state);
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

    pub fn set_tree(&self, mut tree: A11yTree) -> Result<accesskit::TreeUpdate, A11yError> {
        let mut turn = DeliveryTurn::new(&self.state, &self.delivery_cv);
        let (update, events, handle, pending) = {
            let mut guard = turn.enter();
            let prev_focus_id = guard.focus.focused().cloned();
            let prev_trap = guard.focus.active_trap().cloned();
            let prev_depth = guard.focus.trap_depth();

            let mut next_focus = guard.focus.clone();
            next_focus.sync_with_tree(&mut tree);
            let next_focus_id = next_focus.focused().cloned();
            let next_trap = next_focus.active_trap().cloned();
            let next_depth = next_focus.trap_depth();
            let update = tree.to_accesskit_update();

            let prev_tree = std::mem::replace(&mut guard.tree, tree);
            let prev_focus = std::mem::replace(&mut guard.focus, next_focus);
            let prev_gen = guard.tree_gen;
            let expected_gen = prev_gen.wrapping_add(1);
            guard.tree_gen = expected_gen;

            let mut events = Vec::new();
            if prev_trap != next_trap || prev_depth != next_depth {
                events.push(A11yEvent::FocusTrapChanged {
                    active_container: next_trap,
                    depth: next_depth,
                });
            }
            if prev_focus_id != next_focus_id {
                events.push(A11yEvent::FocusChanged {
                    previous: prev_focus_id,
                    current: next_focus_id,
                });
            }
            (
                update,
                events,
                guard.app_handle.clone(),
                PendingRollback::Tree {
                    prev_tree: Box::new(prev_tree),
                    prev_focus,
                    prev_gen,
                    expected_gen,
                },
            )
        };

        let rollback = RollbackGuard::new(&self.state, pending);
        self.backend.push_tree_update(update.clone())?;
        rollback.commit();

        turn.release();
        for event in &events {
            self.broadcast(handle.as_ref(), event);
        }
        Ok(update)
    }

    pub fn tree_snapshot(&self) -> A11yTree {
        let guard = lock_or_recover(&self.state);
        guard.tree.clone()
    }

    pub fn to_accesskit_update(&self) -> accesskit::TreeUpdate {
        let guard = lock_or_recover(&self.state);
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
        let guard = lock_or_recover(&self.state);
        guard.focus.focused().cloned()
    }

    pub fn active_trap(&self) -> Option<A11yNodeId> {
        let guard = lock_or_recover(&self.state);
        guard.focus.active_trap().cloned()
    }

    /// Returns `true` when at least one focus trap is currently active.
    pub fn is_focus_trapped(&self) -> bool {
        let guard = lock_or_recover(&self.state);
        guard.focus.is_trapped()
    }

    pub fn trap_depth(&self) -> usize {
        let guard = lock_or_recover(&self.state);
        guard.focus.trap_depth()
    }

    fn apply_focus_transition<T>(
        &self,
        emit_trap_change: bool,
        mutate: impl FnOnce(&mut A11yTree, &mut FocusManager) -> Result<T, A11yError>,
    ) -> Result<T, A11yError> {
        let mut turn = DeliveryTurn::new(&self.state, &self.delivery_cv);
        let (result, update, events, handle, pending) = {
            let mut guard = turn.enter();
            let previous = guard.focus.focused().cloned();
            let mut candidate_tree = guard.tree.clone();
            let mut candidate_focus = guard.focus.clone();

            let result = mutate(&mut candidate_tree, &mut candidate_focus)?;
            let next_focus = candidate_focus.focused().cloned();
            let active_container = candidate_focus.active_trap().cloned();
            let depth = candidate_focus.trap_depth();
            let update = candidate_tree.to_accesskit_update();

            let prev_tree = std::mem::replace(&mut guard.tree, candidate_tree);
            let prev_focus = std::mem::replace(&mut guard.focus, candidate_focus);
            let prev_gen = guard.tree_gen;
            let expected_gen = prev_gen.wrapping_add(1);
            guard.tree_gen = expected_gen;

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
            (
                result,
                update,
                events,
                guard.app_handle.clone(),
                PendingRollback::Tree {
                    prev_tree: Box::new(prev_tree),
                    prev_focus,
                    prev_gen,
                    expected_gen,
                },
            )
        };

        let rollback = RollbackGuard::new(&self.state, pending);
        self.backend.push_tree_update(update)?;
        rollback.commit();

        turn.release();
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            for event in &events {
                if let A11yEvent::FocusChanged {
                    current: Some(node_id),
                    ..
                } = event
                {
                    hub.a11y_focus(node_id.as_str());
                }
            }
        }
        for event in &events {
            self.broadcast(handle.as_ref(), event);
        }
        Ok(result)
    }

    pub fn focus_node(&self, id: &A11yNodeId) -> Result<A11yNodeId, A11yError> {
        let already_focused = self.focused_node().as_ref() == Some(id);
        let focused =
            self.apply_focus_transition(false, |tree, focus| focus.focus_node(tree, id))?;
        if already_focused && let Some(hub) = draki_runtime::mock_io::global_hub() {
            hub.a11y_focus(focused.as_str());
        }
        Ok(focused)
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
        let mut turn = DeliveryTurn::new(&self.state, &self.delivery_cv);
        let (record, handle, pending) = {
            let mut guard = turn.enter();
            let mut candidate = guard.announcer.clone();
            let record = candidate.announce(message, politeness)?;
            let prev_announcer = std::mem::replace(&mut guard.announcer, candidate);
            let prev_gen = guard.announcer_gen;
            let expected_gen = prev_gen.wrapping_add(1);
            guard.announcer_gen = expected_gen;
            (
                record,
                guard.app_handle.clone(),
                PendingRollback::Announcer {
                    prev_announcer,
                    prev_gen,
                    expected_gen,
                },
            )
        };

        let rollback = RollbackGuard::new(&self.state, pending);
        self.backend.announce(&record)?;
        rollback.commit();

        turn.release();
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            hub.a11y_announce(&record.message, politeness_label(record.politeness));
        }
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
        let guard = lock_or_recover(&self.state);
        guard.announcer.history().iter().cloned().collect()
    }

    pub fn preferences(&self) -> A11yPreferences {
        let guard = lock_or_recover(&self.state);
        guard.preferences
    }

    /// Queries whether reduced motion is currently enabled across macOS, Windows, Linux, or `wasm32`.
    pub fn is_reduced_motion(&self) -> bool {
        self.preferences().reduced_motion
    }

    /// Queries whether high contrast mode is currently enabled.
    pub fn is_high_contrast(&self) -> bool {
        self.preferences().high_contrast
    }

    /// Queries whether an assistive screen reader is currently marked active.
    pub fn is_screen_reader_active(&self) -> bool {
        self.preferences().screen_reader_active
    }

    fn update_preferences(
        &self,
        mutate: impl FnOnce(&mut A11yPreferences),
    ) -> Result<(), A11yError> {
        let mut turn = DeliveryTurn::new(&self.state, &self.delivery_cv);
        let (prefs, handle, pending) = {
            let mut guard = turn.enter();
            let prev_prefs = guard.preferences;
            let mut next_prefs = prev_prefs;
            mutate(&mut next_prefs);
            guard.preferences = next_prefs;
            let prev_gen = guard.prefs_gen;
            let expected_gen = prev_gen.wrapping_add(1);
            guard.prefs_gen = expected_gen;
            (
                next_prefs,
                guard.app_handle.clone(),
                PendingRollback::Preferences {
                    prev_prefs,
                    prev_gen,
                    expected_gen,
                },
            )
        };

        let rollback = RollbackGuard::new(&self.state, pending);
        self.backend.set_preferences(prefs)?;
        rollback.commit();

        turn.release();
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

        let mut turn = DeliveryTurn::new(&self.state, &self.delivery_cv);
        let (node_id, handle, pending_focus) = {
            let mut guard = turn.enter();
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

            let pending_focus = if request.action == accesskit::Action::Focus {
                let previous = guard.focus.focused().cloned();
                let mut candidate_tree = guard.tree.clone();
                let mut candidate_focus = guard.focus.clone();
                candidate_focus.focus_node(&mut candidate_tree, &node_id)?;
                let next_focus = candidate_focus.focused().cloned();
                let update = candidate_tree.to_accesskit_update();
                let prev_tree = std::mem::replace(&mut guard.tree, candidate_tree);
                let prev_focus = std::mem::replace(&mut guard.focus, candidate_focus);
                let prev_gen = guard.tree_gen;
                let expected_gen = prev_gen.wrapping_add(1);
                guard.tree_gen = expected_gen;
                let focus_event = (previous != next_focus).then_some(A11yEvent::FocusChanged {
                    previous,
                    current: next_focus,
                });
                Some((
                    update,
                    PendingRollback::Tree {
                        prev_tree: Box::new(prev_tree),
                        prev_focus,
                        prev_gen,
                        expected_gen,
                    },
                    focus_event,
                ))
            } else {
                None
            };

            (node_id, guard.app_handle.clone(), pending_focus)
        };

        let mut focus_event = None;
        if let Some((update, pending, maybe_ev)) = pending_focus {
            let rollback = RollbackGuard::new(&self.state, pending);
            self.backend.push_tree_update(update)?;
            rollback.commit();
            focus_event = maybe_ev;
        }

        turn.release();
        if let Some(ev) = &focus_event {
            if let (
                Some(hub),
                A11yEvent::FocusChanged {
                    current: Some(focused_id),
                    ..
                },
            ) = (draki_runtime::mock_io::global_hub(), ev)
            {
                hub.a11y_focus(focused_id.as_str());
            }
            self.broadcast(handle.as_ref(), ev);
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
        if let Some(app_handle) = handle
            && let Ok(payload) = serde_json::to_string(event)
        {
            let _ = app_handle.emit_plugin_event(PLUGIN_NAME, event.event_kind(), payload);
        }
    }

    fn dispatch_plugin_command(&self, kind: &str, payload: &str) -> Option<Result<(), A11yError>> {
        let is_known_command = matches!(
            kind,
            "announce"
                | "push_trap"
                | "pop_trap"
                | "focus"
                | "focus_next"
                | "focus_prev"
                | "set_reduced_motion"
                | "set_high_contrast"
                | "set_screen_reader_active"
        );
        if !is_known_command {
            return None;
        }
        if payload.len() > MAX_A11Y_PAYLOAD_BYTES {
            return Some(Err(A11yError::InvalidPayload(format!(
                "accessibility `{kind}` payload exceeds maximum length ({} > {MAX_A11Y_PAYLOAD_BYTES} bytes)",
                payload.len()
            ))));
        }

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
            "set_screen_reader_active" => {
                parse_bool_payload(payload).and_then(|active| self.set_screen_reader_active(active))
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
        let mut turn = DeliveryTurn::new(&self.state, &self.delivery_cv);
        let initial_update = {
            let mut guard = turn.enter();
            guard.app_handle = Some(ctx.handle().clone());
            guard.tree.to_accesskit_update()
        };
        let res = self.backend.push_tree_update(initial_update);
        turn.release();
        res.map_err(|err| PluginError::InitFailed {
            plugin: PLUGIN_NAME,
            message: err.to_string(),
        })
    }

    fn on_window_ready(
        &mut self,
        _ctx: &BootContext,
        _window: &WindowHandleRef<'_>,
    ) -> Result<(), PluginError> {
        let mut turn = DeliveryTurn::new(&self.state, &self.delivery_cv);
        let update = {
            let guard = turn.enter();
            guard.tree.to_accesskit_update()
        };
        let res = self.backend.push_tree_update(update);
        turn.release();
        res.map_err(|err| PluginError::OperationFailed {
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
            let mut guard = lock_or_recover(&self.state);
            if guard.app_handle.is_none() {
                guard.app_handle = Some(ctx.handle().clone());
            }
        }

        if let Some(Err(err)) =
            self.dispatch_plugin_command(&plugin_event.kind, &plugin_event.payload)
        {
            let payload = draki_runtime::StructuredPluginError::new(err.to_string())
                .with_kind(&plugin_event.kind)
                .with_command(&plugin_event.kind)
                .with_correlation_from_payload(&plugin_event.payload)
                .to_json_string();
            let _ = ctx
                .handle()
                .emit_plugin_event(PLUGIN_NAME, "failed", payload);
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        {
            let mut guard = lock_or_recover(&self.state);
            guard.app_handle = None;
        }
        self.backend.shutdown();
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
    if raw.contains('\0') {
        return Err(A11yError::InvalidPayload(
            "live region announcement payload must not contain NUL bytes".to_string(),
        ));
    }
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
    if raw.contains('\0') {
        let safe_id: String = raw
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_NODE_ID_BYTES)
            .collect();
        return Err(A11yError::InvalidNodeId { id: safe_id });
    }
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
    if raw.contains('\0') {
        return Err(A11yError::InvalidPayload(
            "boolean payload must not contain NUL bytes".to_string(),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|err| A11yError::InvalidPayload(err.to_string()))?;
        return value
            .get("enabled")
            .or_else(|| value.get("active"))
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

const fn politeness_label(politeness: A11yLivePoliteness) -> &'static str {
    match politeness {
        A11yLivePoliteness::Off => "off",
        A11yLivePoliteness::Polite => "polite",
        A11yLivePoliteness::Assertive => "assertive",
    }
}

#[cfg(test)]
mod mock_io_tests {
    use super::*;
    use draki_runtime::mock_io::{MockIoHub, install_scoped};
    use draki_runtime::{AppLifecycle, PluginEvent};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn mock_io_mirrors_announce_and_focus_into_hub_journal() {
        let hub = Arc::new(MockIoHub::new());
        let _guard = install_scoped(Arc::clone(&hub));

        let root_id = A11yNodeId::new("root").unwrap();
        let save_id = A11yNodeId::new("save-btn").unwrap();
        let mut tree =
            A11yTree::new(A11yNode::new(root_id.clone(), A11yRole::Window).with_label("App"));
        tree.insert_child(
            &root_id,
            A11yNode::new(save_id.clone(), A11yRole::Button).with_label("Save"),
        )
        .unwrap();

        let mut host = AppLifecycle::with_target_and_capacity(
            "MockA11y",
            "dev.draki.mocka11y",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let plugin = A11yPlugin::new().with_tree(tree);
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "focus",
            r#"{"node_id":"save-btn"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "focus",
            r#"{"node_id":"save-btn"}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "announce",
            r#"{"message":"Saved document","politeness":"assertive"}"#,
        )));

        let snap = hub.a11y_snapshot();
        assert_eq!(snap.focused_nodes, vec!["save-btn", "save-btn"]);
        assert_eq!(
            snap.announcements,
            vec![("Saved document".to_string(), "assertive".to_string())]
        );

        let journal = hub.journal();
        assert_eq!(journal.len(), 3);
        assert_eq!(journal[0].plugin, "a11y");
        assert_eq!(journal[0].op, "focus");
        assert_eq!(journal[1].plugin, "a11y");
        assert_eq!(journal[1].op, "focus");
        assert_eq!(journal[2].plugin, "a11y");
        assert_eq!(journal[2].op, "announce");
        assert_eq!(journal[2].request["politeness"], "assertive");
        assert!(journal[0].seq < journal[1].seq && journal[1].seq < journal[2].seq);
    }

    #[test]
    fn a11y_plugin_recovers_from_poisoned_state_mutex_across_delivery_and_rollback() {
        struct FailToggleBackend {
            fail: AtomicBool,
            inner: InMemoryA11yBackend,
        }

        impl A11yBackend for FailToggleBackend {
            fn push_tree_update(&self, update: accesskit::TreeUpdate) -> Result<(), A11yError> {
                if self.fail.load(Ordering::SeqCst) {
                    return Err(A11yError::BackendError("simulated failure".to_string()));
                }
                self.inner.push_tree_update(update)
            }

            fn announce(&self, record: &AnnouncementRecord) -> Result<(), A11yError> {
                if self.fail.load(Ordering::SeqCst) {
                    return Err(A11yError::BackendError("simulated failure".to_string()));
                }
                self.inner.announce(record)
            }

            fn set_preferences(&self, prefs: A11yPreferences) -> Result<(), A11yError> {
                if self.fail.load(Ordering::SeqCst) {
                    return Err(A11yError::BackendError("simulated failure".to_string()));
                }
                self.inner.set_preferences(prefs)
            }
        }

        let root_id = A11yNodeId::new("root").unwrap();
        let btn_id = A11yNodeId::new("btn").unwrap();
        let modal_id = A11yNodeId::new("modal").unwrap();
        let modal_btn_id = A11yNodeId::new("modal-ok").unwrap();
        let mut tree =
            A11yTree::new(A11yNode::new(root_id.clone(), A11yRole::Window).with_label("App"));
        tree.insert_child(
            &root_id,
            A11yNode::new(btn_id.clone(), A11yRole::Button).with_label("Action"),
        )
        .unwrap();
        tree.insert_child(
            &root_id,
            A11yNode::new(modal_id.clone(), A11yRole::Dialog).with_state(A11yState {
                label: Some("Modal".to_string()),
                modal: true,
                ..Default::default()
            }),
        )
        .unwrap();
        tree.insert_child(
            &modal_id,
            A11yNode::new(modal_btn_id.clone(), A11yRole::Button).with_label("OK"),
        )
        .unwrap();

        let backend = Arc::new(FailToggleBackend {
            fail: AtomicBool::new(false),
            inner: InMemoryA11yBackend::new(),
        });
        let plugin = A11yPlugin::with_backend(Arc::clone(&backend)).with_tree(tree);

        // Poison A11yPlugin.state directly.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _guard = plugin.state.lock().unwrap();
            panic!("simulated A11yPlugin state mutex poison");
        }));
        assert!(plugin.state.is_poisoned());

        // DeliveryTurn, queries, traps, preferences, and announcements all recover cleanly.
        assert_eq!(plugin.focus_node(&btn_id), Ok(btn_id.clone()));
        assert!(!plugin.is_focus_trapped());
        assert_eq!(
            plugin.push_trap(modal_id.clone()),
            Ok(Some(modal_btn_id.clone()))
        );
        assert!(plugin.is_focus_trapped());
        assert_eq!(plugin.trap_depth(), 1);
        assert_eq!(plugin.pop_trap(), Ok(Some(btn_id.clone())));
        assert!(!plugin.is_focus_trapped());

        plugin.set_reduced_motion(true).unwrap();
        plugin.set_high_contrast(true).unwrap();
        plugin.set_screen_reader_active(true).unwrap();
        assert!(plugin.is_reduced_motion());
        assert!(plugin.is_high_contrast());
        assert!(plugin.is_screen_reader_active());

        let rec = plugin
            .announce("Recovered\r\nannouncement", A11yLivePoliteness::Assertive)
            .unwrap();
        assert_eq!(rec.message, "Recovered announcement");

        // RollbackGuard while mutex is poisoned restores prior state without panicking or leaking turn.
        backend.fail.store(true, Ordering::SeqCst);
        assert!(plugin.set_reduced_motion(false).is_err());
        assert!(plugin.is_reduced_motion());
        assert!(
            plugin
                .announce("Dropped", A11yLivePoliteness::Polite)
                .is_err()
        );
        assert_eq!(plugin.announcements().len(), 1);

        backend.fail.store(false, Ordering::SeqCst);
        let rec2 = plugin
            .announce("Post-rollback works", A11yLivePoliteness::Polite)
            .unwrap();
        assert_eq!(rec2.sequence, 2);
    }
}
