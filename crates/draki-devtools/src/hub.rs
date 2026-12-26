//! Thread-safe state store, action ring buffer, command queue, and live subscriber fan-out.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use draki_runtime::anim_debug;
use draki_runtime::chart_debug;
use draki_runtime::{Location, Router, ThemeMode, ThemePreference};

use crate::protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsSnapshot, PerfSummary, RouterSnapshot, StyleOverride,
    ThemeSnapshot,
};

/// Maximum number of action/navigation entries retained in the live ring buffer.
pub const MAX_ACTION_LOG_ENTRIES: usize = 300;
/// Bounded capacity of the host command channel drained by the native UI engine.
pub const COMMAND_CHANNEL_CAPACITY: usize = 256;
const RECENT_PERF_WINDOW: usize = 64;

struct HubState {
    engine: String,
    app_title: String,
    manifest: serde_json::Value,
    router: RouterSnapshot,
    theme: ThemeSnapshot,
    page_state_debug: String,
    layouts_state_debug: String,
    slots_state_debug: String,
    actions: VecDeque<ActionLogEntry>,
    next_action_seq: u64,
    total_actions: u64,
    total_duration_us: u64,
    max_duration_us: u64,
    style_overrides: BTreeMap<String, StyleOverride>,
    selected_node: Option<String>,
    hovered_node: Option<String>,
    layout_explain: bool,
}

impl HubState {
    fn perf_summary(&self) -> PerfSummary {
        let avg_us = if self.total_actions == 0 {
            0.0
        } else {
            self.total_duration_us as f64 / self.total_actions as f64
        };

        let mut durations: Vec<u64> = self.actions.iter().map(|entry| entry.duration_us).collect();
        let p95_us = if durations.is_empty() {
            0
        } else {
            durations.sort_unstable();
            let rank = ((durations.len() as f64) * 0.95).ceil() as usize;
            let idx = rank.saturating_sub(1).min(durations.len() - 1);
            durations[idx]
        };

        let skip = self.actions.len().saturating_sub(RECENT_PERF_WINDOW);
        let recent_us = self
            .actions
            .iter()
            .skip(skip)
            .map(|entry| entry.duration_us)
            .collect();

        PerfSummary {
            total_actions: self.total_actions,
            avg_us,
            p95_us,
            max_us: self.max_duration_us,
            recent_us,
        }
    }
}

struct Subscriber {
    id: u64,
    tx: flume::Sender<()>,
}

/// Shared DevTools hub bridging the running native app with HTTP/WebSocket inspection clients.
pub struct DevToolsHub {
    state: RwLock<HubState>,
    cmd_tx: flume::Sender<DevToolsCommand>,
    cmd_rx: flume::Receiver<DevToolsCommand>,
    next_sub_id: AtomicU64,
    subscribers: Mutex<Vec<Subscriber>>,
}

impl DevToolsHub {
    pub fn new(
        engine: impl Into<String>,
        app_title: impl Into<String>,
        manifest_json: &str,
    ) -> Arc<Self> {
        let manifest =
            serde_json::from_str(manifest_json).unwrap_or_else(|_| serde_json::json!({}));
        let (cmd_tx, cmd_rx) = flume::bounded(COMMAND_CHANNEL_CAPACITY);
        let initial_router = RouterSnapshot::from_router(
            &Router::new(Location::parse("/")),
            None,
            Vec::new(),
            Vec::new(),
        );

        Arc::new(Self {
            state: RwLock::new(HubState {
                engine: engine.into(),
                app_title: app_title.into(),
                manifest,
                router: initial_router,
                theme: ThemeSnapshot::default(),
                page_state_debug: String::new(),
                layouts_state_debug: String::new(),
                slots_state_debug: String::new(),
                actions: VecDeque::with_capacity(MAX_ACTION_LOG_ENTRIES),
                next_action_seq: 1,
                total_actions: 0,
                total_duration_us: 0,
                max_duration_us: 0,
                style_overrides: BTreeMap::new(),
                selected_node: None,
                hovered_node: None,
                layout_explain: false,
            }),
            cmd_tx,
            cmd_rx,
            next_sub_id: AtomicU64::new(1),
            subscribers: Mutex::new(Vec::new()),
        })
    }

    fn read_state(&self) -> RwLockReadGuard<'_, HubState> {
        self.state.read().expect("devtools hub state lock poisoned")
    }

    fn write_state(&self) -> RwLockWriteGuard<'_, HubState> {
        self.state.write().expect("devtools hub state lock poisoned")
    }

    fn lock_subscribers(&self) -> MutexGuard<'_, Vec<Subscriber>> {
        self.subscribers
            .lock()
            .expect("devtools hub subscribers lock poisoned")
    }

    pub fn engine(&self) -> String {
        self.read_state().engine.clone()
    }

    pub fn update_router(
        &self,
        router: &Router,
        matched_route: Option<String>,
        active_layouts: Vec<String>,
        active_slots: Vec<String>,
    ) {
        let next = RouterSnapshot::from_router(router, matched_route, active_layouts, active_slots);
        let changed = {
            let mut state = self.write_state();
            if state.router == next {
                false
            } else {
                state.router = next;
                true
            }
        };
        if changed {
            self.notify_subscribers();
        }
    }

    pub fn update_theme(&self, mode: ThemeMode, pref: ThemePreference) {
        let next = ThemeSnapshot::from_runtime(mode, pref);
        let changed = {
            let mut state = self.write_state();
            if state.theme == next {
                false
            } else {
                state.theme = next;
                true
            }
        };
        if changed {
            self.notify_subscribers();
        }
    }

    pub fn update_state(
        &self,
        page_debug: String,
        layouts_debug: String,
        slots_debug: String,
    ) {
        let changed = {
            let mut state = self.write_state();
            if state.page_state_debug == page_debug
                && state.layouts_state_debug == layouts_debug
                && state.slots_state_debug == slots_debug
            {
                false
            } else {
                state.page_state_debug = page_debug;
                state.layouts_state_debug = layouts_debug;
                state.slots_state_debug = slots_debug;
                true
            }
        };
        if changed {
            self.notify_subscribers();
        }
    }

    pub fn record_action(
        &self,
        kind: &str,
        label: String,
        duration_us: u64,
        route_before: String,
        route_after: String,
    ) {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        {
            let mut state = self.write_state();
            let seq = state.next_action_seq;
            state.next_action_seq = state.next_action_seq.saturating_add(1);
            if state.actions.len() >= MAX_ACTION_LOG_ENTRIES {
                state.actions.pop_front();
            }
            state.actions.push_back(ActionLogEntry {
                seq,
                timestamp_ms,
                kind: kind.to_string(),
                label,
                duration_us,
                route_before,
                route_after,
            });
            state.total_actions = state.total_actions.saturating_add(1);
            state.total_duration_us = state.total_duration_us.saturating_add(duration_us);
            state.max_duration_us = state.max_duration_us.max(duration_us);
        }
        self.notify_subscribers();
    }

    /// Applies a DevTools command immediately to hub/runtime debug controllers and forwards it
    /// non-blockingly onto the host command channel for the native UI engine.
    pub fn apply_command(&self, cmd: DevToolsCommand) -> DevToolsSnapshot {
        match &cmd {
            DevToolsCommand::RouterPush { url } => {
                let loc = Location::parse(url);
                let normalized = loc.to_url();
                let mut state = self.write_state();
                if state.router.history.is_empty() {
                    state.router.history.push(normalized);
                    state.router.cursor = 0;
                    state.router.apply_location(&loc);
                } else if state.router.current_url != normalized {
                    let truncate_len = state.router.cursor + 1;
                    state.router.history.truncate(truncate_len);
                    state.router.history.push(normalized);
                    state.router.cursor = state.router.history.len() - 1;
                    state.router.apply_location(&loc);
                }
            }
            DevToolsCommand::RouterReplace { url } => {
                let loc = Location::parse(url);
                let normalized = loc.to_url();
                let mut state = self.write_state();
                if state.router.history.is_empty() {
                    state.router.history.push(normalized);
                    state.router.cursor = 0;
                } else {
                    let cursor = state.router.cursor;
                    state.router.history[cursor] = normalized;
                }
                state.router.apply_location(&loc);
            }
            DevToolsCommand::RouterBack => {
                let mut state = self.write_state();
                if state.router.cursor > 0 {
                    state.router.cursor -= 1;
                    let target = state.router.history[state.router.cursor].clone();
                    state.router.apply_location(&Location::parse(&target));
                }
            }
            DevToolsCommand::RouterForward => {
                let mut state = self.write_state();
                if state.router.cursor + 1 < state.router.history.len() {
                    state.router.cursor += 1;
                    let target = state.router.history[state.router.cursor].clone();
                    state.router.apply_location(&Location::parse(&target));
                }
            }
            DevToolsCommand::RouterJump { index } => {
                let mut state = self.write_state();
                if *index < state.router.history.len() {
                    state.router.cursor = *index;
                    let target = state.router.history[*index].clone();
                    state.router.apply_location(&Location::parse(&target));
                }
            }
            DevToolsCommand::ThemeSet { mode } => {
                let mut state = self.write_state();
                match mode.trim().to_ascii_lowercase().as_str() {
                    "light" => {
                        state.theme.mode = "light".to_string();
                        state.theme.preference = "light".to_string();
                    }
                    "dark" => {
                        state.theme.mode = "dark".to_string();
                        state.theme.preference = "dark".to_string();
                    }
                    "system" => {
                        state.theme.preference = "system".to_string();
                    }
                    "toggle" => {
                        let next = if state.theme.mode == "dark" {
                            "light"
                        } else {
                            "dark"
                        };
                        state.theme.mode = next.to_string();
                        state.theme.preference = next.to_string();
                    }
                    _ => {}
                }
            }
            DevToolsCommand::SetStyleOverride { node_id, patch } => {
                let mut state = self.write_state();
                let entry = state.style_overrides.entry(node_id.clone()).or_default();
                entry.merge_from(patch.clone());
                if entry.is_empty() {
                    state.style_overrides.remove(node_id);
                }
            }
            DevToolsCommand::ClearStyleOverride { node_id } => {
                let mut state = self.write_state();
                match node_id {
                    Some(id) => {
                        state.style_overrides.remove(id);
                    }
                    None => {
                        state.style_overrides.clear();
                    }
                }
            }
            DevToolsCommand::SelectElement { node_id } => {
                self.write_state().selected_node = node_id.clone();
            }
            DevToolsCommand::HoverElement { node_id } => {
                self.write_state().hovered_node = node_id.clone();
            }
            DevToolsCommand::ToggleLayoutExplain { enabled } => {
                self.write_state().layout_explain = *enabled;
            }
            DevToolsCommand::ClearLogs => {
                let mut state = self.write_state();
                state.actions.clear();
                state.total_actions = 0;
                state.total_duration_us = 0;
                state.max_duration_us = 0;
            }
            DevToolsCommand::AnimSetPaused { paused } => {
                anim_debug::set_anim_paused(*paused);
            }
            DevToolsCommand::AnimSetTimeScale { scale } => {
                anim_debug::set_anim_time_scale(*scale);
            }
            DevToolsCommand::AnimSetScrub { secs } => {
                anim_debug::set_anim_scrub_secs(*secs);
            }
            DevToolsCommand::AnimReplay => {
                anim_debug::trigger_anim_replay();
            }
            DevToolsCommand::AnimReset => {
                anim_debug::reset_anim_debug();
            }
            DevToolsCommand::ChartSetOverride { chart_id, patch } => {
                chart_debug::set_chart_override(chart_id.clone(), patch.clone());
            }
            DevToolsCommand::ChartClearOverride { chart_id } => {
                chart_debug::clear_chart_override(chart_id.as_deref());
            }
        }

        let _ = self.cmd_tx.try_send(cmd);
        let snap = self.snapshot();
        self.notify_subscribers();
        snap
    }

    pub fn drain_commands(&self) -> Vec<DevToolsCommand> {
        self.cmd_rx.try_iter().collect()
    }

    pub fn style_override(&self, node_id: &str) -> Option<StyleOverride> {
        self.read_state().style_overrides.get(node_id).cloned()
    }

    pub fn is_highlighted(&self, node_id: &str) -> bool {
        let state = self.read_state();
        state.selected_node.as_deref() == Some(node_id)
            || state.hovered_node.as_deref() == Some(node_id)
    }

    pub fn selected_node(&self) -> Option<String> {
        self.read_state().selected_node.clone()
    }

    pub fn hovered_node(&self) -> Option<String> {
        self.read_state().hovered_node.clone()
    }

    pub fn layout_explain(&self) -> bool {
        self.read_state().layout_explain
    }

    pub fn snapshot(&self) -> DevToolsSnapshot {
        // Clone hub fields under a narrow read lock before reading global runtime registries.
        let (
            engine,
            app_title,
            manifest,
            router,
            theme,
            page_state_debug,
            layouts_state_debug,
            slots_state_debug,
            actions,
            perf,
            style_overrides,
            selected_node,
            hovered_node,
            layout_explain,
        ) = {
            let state = self.read_state();
            (
                state.engine.clone(),
                state.app_title.clone(),
                state.manifest.clone(),
                state.router.clone(),
                state.theme.clone(),
                state.page_state_debug.clone(),
                state.layouts_state_debug.clone(),
                state.slots_state_debug.clone(),
                state.actions.iter().cloned().collect(),
                state.perf_summary(),
                state.style_overrides.clone(),
                state.selected_node.clone(),
                state.hovered_node.clone(),
                state.layout_explain,
            )
        };

        DevToolsSnapshot {
            engine,
            app_title,
            manifest,
            router,
            theme,
            page_state_debug,
            layouts_state_debug,
            slots_state_debug,
            actions,
            perf,
            style_overrides,
            selected_node,
            hovered_node,
            layout_explain,
            anim_debug: anim_debug::anim_debug_snapshot(),
            live_charts: chart_debug::live_charts(),
            chart_overrides: chart_debug::all_chart_overrides(),
        }
    }

    pub fn recent_actions(&self, limit: usize) -> Vec<ActionLogEntry> {
        let state = self.read_state();
        let skip = state.actions.len().saturating_sub(limit);
        state.actions.iter().skip(skip).cloned().collect()
    }

    pub fn manifest(&self) -> serde_json::Value {
        self.read_state().manifest.clone()
    }

    pub(crate) fn subscribe(&self) -> (u64, flume::Receiver<()>) {
        // Capacity 1 coalesces rapid bursts so subscribers always pull the latest snapshot.
        let (tx, rx) = flume::bounded(1);
        let id = self.next_sub_id.fetch_add(1, Ordering::Relaxed);
        self.lock_subscribers().push(Subscriber { id, tx });
        (id, rx)
    }

    pub(crate) fn unsubscribe(&self, id: u64) {
        self.lock_subscribers().retain(|sub| sub.id != id);
    }

    pub(crate) fn close_subscribers(&self) {
        self.lock_subscribers().clear();
    }

    fn notify_subscribers(&self) {
        self.lock_subscribers().retain(|sub| match sub.tx.try_send(()) {
            Ok(()) | Err(flume::TrySendError::Full(())) => true,
            Err(flume::TrySendError::Disconnected(())) => false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_runtime::ChartOverride;

    #[test]
    fn hub_tracks_router_theme_state_actions_perf_and_style_overrides() {
        let hub = DevToolsHub::new("iced", "Demo App", r#"{"routes":["/","/settings"]}"#);
        assert_eq!(hub.manifest()["routes"][1], "/settings");

        let mut router = Router::new(Location::parse("/"));
        router.push(Location::parse("/settings?tab=general#top"));
        hub.update_router(
            &router,
            Some("/settings".into()),
            vec!["root".into()],
            vec!["sidebar".into()],
        );
        hub.update_theme(ThemeMode::Light, ThemePreference::Light);
        hub.update_state("Page { count: 3 }".into(), "Layouts {}".into(), "Slots {}".into());

        // Record more than MAX_ACTION_LOG_ENTRIES to verify bounded ring buffer.
        for i in 1..=305u64 {
            hub.record_action(
                "action",
                format!("Click #{i}"),
                i * 10,
                "/".into(),
                "/settings".into(),
            );
        }

        let snap = hub.snapshot();
        assert_eq!(snap.engine, "iced");
        assert_eq!(snap.app_title, "Demo App");
        assert_eq!(snap.router.pathname, "/settings");
        assert_eq!(snap.router.cursor, 1);
        assert_eq!(snap.router.history.len(), 2);
        assert_eq!(snap.theme.mode, "light");
        assert_eq!(snap.actions.len(), MAX_ACTION_LOG_ENTRIES);
        assert_eq!(snap.perf.total_actions, 305);
        assert_eq!(snap.perf.max_us, 3050);
        assert!(snap.perf.p95_us >= 2800);
        assert_eq!(hub.recent_actions(5).len(), 5);
        assert_eq!(hub.recent_actions(1)[0].seq, 305);

        // Style overrides merge, highlight checks, and layout explain toggle.
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "node-1".into(),
            patch: StyleOverride {
                bg: Some("#112233".into()),
                opacity: Some(0.8),
                ..Default::default()
            },
        });
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "node-1".into(),
            patch: StyleOverride {
                padding: Some(12.0),
                ..Default::default()
            },
        });
        let ov = hub.style_override("node-1").expect("override present");
        assert_eq!(ov.bg.as_deref(), Some("#112233"));
        assert_eq!(ov.padding, Some(12.0));
        assert_eq!(ov.opacity, Some(0.8));

        hub.apply_command(DevToolsCommand::SelectElement {
            node_id: Some("node-1".into()),
        });
        hub.apply_command(DevToolsCommand::HoverElement {
            node_id: Some("node-2".into()),
        });
        assert!(hub.is_highlighted("node-1"));
        assert!(hub.is_highlighted("node-2"));
        assert!(!hub.is_highlighted("node-3"));
        assert_eq!(hub.selected_node().as_deref(), Some("node-1"));

        hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });
        assert!(hub.layout_explain());

        // Clear logs resets actions & perf stats.
        let cleared = hub.apply_command(DevToolsCommand::ClearLogs);
        assert!(cleared.actions.is_empty());
        assert_eq!(cleared.perf.total_actions, 0);
        assert_eq!(cleared.perf.max_us, 0);

        // Commands are forwarded to host command queue.
        let cmds = hub.drain_commands();
        assert_eq!(cmds.len(), 6);
        assert!(hub.drain_commands().is_empty());
    }

    #[test]
    fn hub_applies_chart_and_anim_commands_and_notifies_subscribers() {
        let _debug_guard = crate::test_support::RuntimeDebugGuard::lock();
        let hub = DevToolsHub::new("gpui", "Studio", "{}");
        let (sub_id, rx) = hub.subscribe();

        let snap = hub.apply_command(DevToolsCommand::ChartSetOverride {
            chart_id: "hub-test-chart".into(),
            patch: ChartOverride {
                smooth: Some(false),
                show_grid: Some(true),
                ..Default::default()
            },
        });
        assert_eq!(
            snap.chart_overrides.get("hub-test-chart").and_then(|c| c.smooth),
            Some(false)
        );
        assert_eq!(rx.try_recv(), Ok(()));

        let snap = hub.apply_command(DevToolsCommand::ChartClearOverride {
            chart_id: Some("hub-test-chart".into()),
        });
        assert!(!snap.chart_overrides.contains_key("hub-test-chart"));
        assert_eq!(rx.try_recv(), Ok(()));

        let snap = hub.apply_command(DevToolsCommand::AnimSetPaused { paused: true });
        assert!(snap.anim_debug.paused);
        assert_eq!(rx.try_recv(), Ok(()));

        hub.unsubscribe(sub_id);
        assert_eq!(rx.try_recv(), Err(flume::TryRecvError::Disconnected));
    }
}
