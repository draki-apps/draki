//! Thread-safe state store, action ring buffer, command queue, and live subscriber fan-out.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use web_time::{Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use draki_runtime::anim_debug;
use draki_runtime::chart_debug;
use draki_runtime::{Location, Router, ThemeMode, ThemePreference};

use crate::compositor::{VideoFormat, encode_rgba_to_png, export_video_with_ffmpeg};
use crate::protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsSnapshot, LiveNodeBounds, LiveNodesSnapshot,
    PerfSummary, RouterSnapshot, StyleOverride, ThemeSnapshot,
};
use crate::recorder::{
    DrakiTraceBundle, LivePointerTrailState, PointerButton, RecorderConfig, RecorderStatusSnapshot,
    RecorderStore,
};

/// Maximum number of action/navigation entries retained in the live ring buffer.
pub const MAX_ACTION_LOG_ENTRIES: usize = 300;
/// Maximum client-writable style overrides retained by the hub.
pub const MAX_STYLE_OVERRIDES: usize = 1024;
/// Maximum router history entries retained in the DevTools snapshot.
pub const MAX_DEVTOOLS_ROUTER_HISTORY: usize = 512;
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
    style_override_order: VecDeque<String>,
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

#[derive(Default)]
struct LiveNodesStore {
    staging_viewport: (f32, f32),
    staging_nodes: Vec<LiveNodeBounds>,
    committed: LiveNodesSnapshot,
}

struct Subscriber {
    #[cfg(not(target_arch = "wasm32"))]
    id: u64,
    tx: flume::Sender<()>,
}

/// Shared DevTools hub bridging the running native app with HTTP/WebSocket inspection clients.
pub struct DevToolsHub {
    #[cfg(not(target_arch = "wasm32"))]
    self_ref: std::sync::Weak<DevToolsHub>,
    state: RwLock<HubState>,
    recorder: Mutex<RecorderStore>,
    live_nodes: Mutex<LiveNodesStore>,
    allowed_export_dir: Mutex<Option<PathBuf>>,
    recording_active: AtomicBool,
    overlay_active: AtomicBool,
    has_visual_state: AtomicBool,
    recording_session_id: AtomicU64,
    cmd_tx: flume::Sender<DevToolsCommand>,
    cmd_rx: flume::Receiver<DevToolsCommand>,
    #[cfg(not(target_arch = "wasm32"))]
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
        let initial_route = initial_router.current_url.clone();

        Arc::new_cyclic(|weak| {
            #[cfg(target_arch = "wasm32")]
            let _ = &weak;
            Self {
            #[cfg(not(target_arch = "wasm32"))]
            self_ref: weak.clone(),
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
                style_override_order: VecDeque::new(),
                selected_node: None,
                hovered_node: None,
                layout_explain: false,
            }),
            recorder: Mutex::new(RecorderStore::new(initial_route)),
            live_nodes: Mutex::new(LiveNodesStore::default()),
            allowed_export_dir: Mutex::new(None),
            recording_active: AtomicBool::new(false),
            overlay_active: AtomicBool::new(false),
            has_visual_state: AtomicBool::new(false),
            recording_session_id: AtomicU64::new(0),
            cmd_tx,
            cmd_rx,
            #[cfg(not(target_arch = "wasm32"))]
            next_sub_id: AtomicU64::new(1),
            subscribers: Mutex::new(Vec::new()),
        }
        })
    }

    /// Returns the default per-user directory used to confine trace/video exports.
    pub fn default_export_dir() -> PathBuf {
        crate::security::default_export_dir()
    }

    /// Confines client-supplied export paths to `dir` and returns `self` for chaining.
    pub fn with_allowed_export_dir(self: Arc<Self>, dir: impl Into<PathBuf>) -> Arc<Self> {
        self.set_allowed_export_dir(dir);
        self
    }

    /// Updates the directory permitted to receive trace/video exports.
    pub fn set_allowed_export_dir(&self, dir: impl Into<PathBuf>) {
        let mut guard = self
            .allowed_export_dir
            .lock()
            .expect("devtools hub export dir lock poisoned");
        *guard = Some(dir.into());
    }

    /// Returns the effective confinement directory for trace/video exports.
    pub fn allowed_export_dir(&self) -> PathBuf {
        let explicit = {
            self.allowed_export_dir
                .lock()
                .expect("devtools hub export dir lock poisoned")
                .clone()
        };
        explicit
            .or_else(|| self.lock_recorder().output_dir())
            .unwrap_or_else(Self::default_export_dir)
    }

    fn read_state(&self) -> RwLockReadGuard<'_, HubState> {
        self.state.read().expect("devtools hub state lock poisoned")
    }

    fn write_state(&self) -> RwLockWriteGuard<'_, HubState> {
        self.state.write().expect("devtools hub state lock poisoned")
    }

    fn lock_recorder(&self) -> MutexGuard<'_, RecorderStore> {
        self.recorder
            .lock()
            .expect("devtools hub recorder lock poisoned")
    }

    fn lock_live_nodes(&self) -> MutexGuard<'_, LiveNodesStore> {
        self.live_nodes
            .lock()
            .expect("devtools hub live_nodes lock poisoned")
    }

    pub fn begin_frame_nodes(&self, viewport_width: f32, viewport_height: f32) {
        let mut store = self.lock_live_nodes();
        store.staging_viewport = (
            if viewport_width.is_finite() { viewport_width.max(0.0) } else { 0.0 },
            if viewport_height.is_finite() { viewport_height.max(0.0) } else { 0.0 },
        );
        store.staging_nodes.clear();
    }

    pub fn record_node_bounds(&self, node: LiveNodeBounds) {
        if !node.x.is_finite()
            || !node.y.is_finite()
            || !node.width.is_finite()
            || !node.height.is_finite()
        {
            return;
        }
        self.lock_live_nodes().staging_nodes.push(node);
    }

    pub fn commit_frame_nodes(&self) {
        let mut store = self.lock_live_nodes();
        let next_seq = store.committed.frame_seq.saturating_add(1);
        let (viewport_width, viewport_height) = store.staging_viewport;
        let nodes = std::mem::take(&mut store.staging_nodes);
        store.committed = LiveNodesSnapshot {
            frame_seq: next_seq,
            viewport_width,
            viewport_height,
            nodes,
        };
    }

    pub fn live_nodes(&self) -> LiveNodesSnapshot {
        self.lock_live_nodes().committed.clone()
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
        let mut next = RouterSnapshot::from_router(router, matched_route, active_layouts, active_slots);
        cap_devtools_router_history(&mut next);
        let next_url = next.current_url.clone();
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
            self.lock_recorder().set_current_route(next_url);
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
                let new_route = {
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
                    cap_devtools_router_history(&mut state.router);
                    state.router.current_url.clone()
                };
                self.lock_recorder().set_current_route(new_route);
            }
            DevToolsCommand::RouterReplace { url } => {
                let loc = Location::parse(url);
                let normalized = loc.to_url();
                let new_route = {
                    let mut state = self.write_state();
                    if state.router.history.is_empty() {
                        state.router.history.push(normalized);
                        state.router.cursor = 0;
                    } else {
                        let cursor = state.router.cursor;
                        state.router.history[cursor] = normalized;
                    }
                    state.router.apply_location(&loc);
                    state.router.current_url.clone()
                };
                self.lock_recorder().set_current_route(new_route);
            }
            DevToolsCommand::RouterBack => {
                let new_route = {
                    let mut state = self.write_state();
                    if state.router.cursor > 0 {
                        state.router.cursor -= 1;
                        let target = state.router.history[state.router.cursor].clone();
                        state.router.apply_location(&Location::parse(&target));
                    }
                    state.router.current_url.clone()
                };
                self.lock_recorder().set_current_route(new_route);
            }
            DevToolsCommand::RouterForward => {
                let new_route = {
                    let mut state = self.write_state();
                    if state.router.cursor + 1 < state.router.history.len() {
                        state.router.cursor += 1;
                        let target = state.router.history[state.router.cursor].clone();
                        state.router.apply_location(&Location::parse(&target));
                    }
                    state.router.current_url.clone()
                };
                self.lock_recorder().set_current_route(new_route);
            }
            DevToolsCommand::RouterJump { index } => {
                let new_route = {
                    let mut state = self.write_state();
                    if *index < state.router.history.len() {
                        state.router.cursor = *index;
                        let target = state.router.history[*index].clone();
                        state.router.apply_location(&Location::parse(&target));
                    }
                    state.router.current_url.clone()
                };
                self.lock_recorder().set_current_route(new_route);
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
                upsert_style_override(&mut state, node_id.clone(), patch.clone());
                self.sync_visual_state_flag(&state);
            }
            DevToolsCommand::ClearStyleOverride { node_id } => {
                let mut state = self.write_state();
                match node_id {
                    Some(id) => {
                        state.style_overrides.remove(id);
                        state.style_override_order.retain(|existing| existing != id);
                    }
                    None => {
                        state.style_overrides.clear();
                        state.style_override_order.clear();
                    }
                }
                self.sync_visual_state_flag(&state);
            }
            DevToolsCommand::SelectElement { node_id } => {
                let mut state = self.write_state();
                state.selected_node = node_id.clone();
                self.sync_visual_state_flag(&state);
            }
            DevToolsCommand::HoverElement { node_id } => {
                let mut state = self.write_state();
                state.hovered_node = node_id.clone();
                self.sync_visual_state_flag(&state);
            }
            DevToolsCommand::ToggleLayoutExplain { enabled } => {
                let mut state = self.write_state();
                state.layout_explain = *enabled;
                self.sync_visual_state_flag(&state);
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
            DevToolsCommand::RecordStart { fps, show_overlay } => {
                let mut cfg = self.lock_recorder().config();
                if let Some(fps) = fps {
                    cfg.fps = *fps;
                }
                if let Some(show_overlay) = show_overlay {
                    cfg.show_overlay = *show_overlay;
                }
                self.start_recording_inner(cfg);
            }
            DevToolsCommand::RecordStop => {
                self.stop_recording_inner();
            }
            DevToolsCommand::RecordClear => {
                self.clear_recording_inner();
            }
            DevToolsCommand::RecordToggleOverlay { enabled } => {
                self.set_pointer_overlay_inner(*enabled);
            }
            DevToolsCommand::RecordExport {
                format,
                path,
                draw_cursor,
            } => {
                let draw_cursor = draw_cursor.unwrap_or(true);
                if VideoFormat::from_str_label(format).is_some() {
                    #[cfg(not(target_arch = "wasm32"))]
                    self.spawn_background_export(format.clone(), path.clone(), draw_cursor);
                    #[cfg(target_arch = "wasm32")]
                    {
                        let _ = self.export_recording(
                            format,
                            path.as_deref().map(Path::new),
                            draw_cursor,
                        );
                    }
                } else {
                    let _ = self.export_recording(
                        format,
                        path.as_deref().map(Path::new),
                        draw_cursor,
                    );
                }
            }
            DevToolsCommand::InjectInput { .. } => {}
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

    fn sync_visual_state_flag(&self, state: &HubState) {
        let active = !state.style_overrides.is_empty()
            || state.selected_node.is_some()
            || state.hovered_node.is_some()
            || state.layout_explain;
        self.has_visual_state.store(active, Ordering::Release);
    }

    /// Lock-free check indicating whether any style override, highlight, or layout-explain flag is active.
    #[inline]
    pub fn has_visual_state(&self) -> bool {
        self.has_visual_state.load(Ordering::Acquire)
    }

    pub fn layout_explain(&self) -> bool {
        if !self.has_visual_state() {
            return false;
        }
        self.read_state().layout_explain
    }

    pub fn start_recording(&self, config: RecorderConfig) {
        self.start_recording_inner(config);
        self.notify_subscribers();
    }

    fn start_recording_inner(&self, config: RecorderConfig) {
        crate::compositor::warm_ffmpeg_availability_async();
        let mut rec = self.lock_recorder();
        let show_overlay = config.show_overlay;
        rec.start(config);
        self.recording_session_id.fetch_add(1, Ordering::AcqRel);
        self.recording_active.store(true, Ordering::Release);
        self.overlay_active.store(show_overlay, Ordering::Release);
    }

    pub fn stop_recording(&self) -> DrakiTraceBundle {
        self.stop_recording_inner();
        let bundle = self.export_trace_bundle();
        self.notify_subscribers();
        bundle
    }

    fn stop_recording_inner(&self) {
        let mut rec = self.lock_recorder();
        rec.stop();
        self.recording_active.store(false, Ordering::Release);
    }

    pub(crate) fn stop_and_clear_recording(&self) {
        {
            let mut rec = self.lock_recorder();
            rec.stop();
            rec.clear();
            self.recording_active.store(false, Ordering::Release);
        }
        self.notify_subscribers();
    }

    pub fn clear_recording(&self) {
        self.clear_recording_inner();
        self.notify_subscribers();
    }

    fn clear_recording_inner(&self) {
        self.lock_recorder().clear();
    }

    pub fn set_pointer_overlay(&self, enabled: bool) {
        self.set_pointer_overlay_inner(enabled);
        self.notify_subscribers();
    }

    fn set_pointer_overlay_inner(&self, enabled: bool) {
        let mut rec = self.lock_recorder();
        rec.set_overlay_enabled(enabled);
        self.overlay_active.store(enabled, Ordering::Release);
    }

    pub fn is_recording(&self) -> bool {
        self.recording_active.load(Ordering::Acquire)
    }

    pub fn is_overlay_enabled(&self) -> bool {
        self.overlay_active.load(Ordering::Acquire)
    }

    pub fn recording_session_id(&self) -> u64 {
        self.recording_session_id.load(Ordering::Acquire)
    }

    pub fn recorder_fps(&self) -> u32 {
        self.lock_recorder().fps()
    }

    pub fn record_pointer_move(&self, x: f32, y: f32) {
        self.record_pointer_move_at(x, y, Instant::now());
    }

    pub fn record_pointer_move_at(&self, x: f32, y: f32, now: Instant) {
        if !self.is_recording() && !self.is_overlay_enabled() {
            return;
        }
        self.lock_recorder().record_pointer_move_at(x, y, now);
    }

    pub fn record_pointer_down(
        &self,
        x: f32,
        y: f32,
        button: PointerButton,
        target_node: Option<String>,
    ) {
        if !self.is_recording() && !self.is_overlay_enabled() {
            return;
        }
        let recorded = self
            .lock_recorder()
            .record_pointer_down(x, y, button, target_node);
        if recorded {
            self.notify_subscribers();
        }
    }

    pub fn record_pointer_up(&self, x: f32, y: f32, button: PointerButton) {
        if !self.is_recording() && !self.is_overlay_enabled() {
            return;
        }
        self.lock_recorder().record_pointer_up(x, y, button);
    }

    pub fn record_pointer_scroll(&self, x: f32, y: f32, dx: f32, dy: f32) {
        if !self.is_recording() && !self.is_overlay_enabled() {
            return;
        }
        self.lock_recorder().record_pointer_scroll(x, y, dx, dy);
    }

    pub fn record_key_down(&self, key: String, modifiers: Vec<String>) {
        if !self.is_recording() && !self.is_overlay_enabled() {
            return;
        }
        self.lock_recorder().record_key_down(key, modifiers);
    }

    pub fn record_key_up(&self, key: String) {
        if !self.is_recording() {
            return;
        }
        self.lock_recorder().record_key_up(key);
    }

    pub fn record_frame_rgba(&self, width: u32, height: u32, rgba: &[u8]) {
        if !self.is_recording() {
            return;
        }
        // Encode PNG and base64 strictly outside the recorder mutex.
        let Ok(png_bytes) = encode_rgba_to_png(width, height, rgba) else {
            return;
        };
        let png_base64 = BASE64_STANDARD.encode(&png_bytes);
        let should_notify = self.lock_recorder().push_frame(width, height, png_base64);
        if should_notify {
            self.notify_subscribers();
        }
    }

    pub fn record_frame_png(&self, width: u32, height: u32, png_bytes: &[u8]) {
        if !self.is_recording() || width == 0 || height == 0 || png_bytes.is_empty() {
            return;
        }
        let png_base64 = BASE64_STANDARD.encode(png_bytes);
        let should_notify = self.lock_recorder().push_frame(width, height, png_base64);
        if should_notify {
            self.notify_subscribers();
        }
    }

    pub fn live_pointer_overlay(&self) -> LivePointerTrailState {
        if !self.is_recording() && !self.is_overlay_enabled() {
            return LivePointerTrailState::default();
        }
        self.lock_recorder().live_overlay()
    }

    pub fn recorder_status(&self) -> RecorderStatusSnapshot {
        // Read cached ffmpeg status without blocking GUI render threads on subprocess execution.
        let ffmpeg_available = match crate::compositor::cached_ffmpeg_available() {
            Some(available) => available,
            None => {
                crate::compositor::warm_ffmpeg_availability_async();
                false
            }
        };
        self.lock_recorder().status_snapshot(ffmpeg_available)
    }

    pub fn export_trace_bundle(&self) -> DrakiTraceBundle {
        let (engine, app_title, actions) = {
            let state = self.read_state();
            (
                state.engine.clone(),
                state.app_title.clone(),
                state.actions.iter().cloned().collect(),
            )
        };
        self.lock_recorder()
            .build_trace_bundle(engine, app_title, actions)
    }


    #[cfg(not(target_arch = "wasm32"))]
    fn spawn_background_export(&self, format: String, path: Option<String>, draw_cursor: bool) {
        let Some(hub) = self.self_ref.upgrade() else {
            let _ = self.export_recording(&format, path.as_deref().map(Path::new), draw_cursor);
            return;
        };
        let format_for_thread = format.clone();
        let path_for_thread = path.clone();
        let spawned = std::thread::Builder::new()
            .name("draki-devtools-export".into())
            .spawn(move || {
                let _ = hub.export_recording(
                    &format_for_thread,
                    path_for_thread.as_deref().map(Path::new),
                    draw_cursor,
                );
            });
        if spawned.is_err() {
            let _ = self.export_recording(&format, path.as_deref().map(Path::new), draw_cursor);
        }
    }

    pub fn export_recording(
        &self,
        format: &str,
        path: Option<&Path>,
        draw_cursor: bool,
    ) -> Result<PathBuf, String> {
        let (ext, video_fmt) = match parse_export_format(format) {
            Ok(parsed) => parsed,
            Err(err) => {
                self.record_export_outcome(&Err(err.clone()));
                return Err(err);
            }
        };

        let explicit_path = path.filter(|p| {
            !p.as_os_str().is_empty() && p.to_str().is_none_or(|s| !s.trim().is_empty())
        });
        let allowed_dir = self.allowed_export_dir();
        let target_path = match crate::security::resolve_safe_export_path(
            &allowed_dir,
            explicit_path,
            ext,
        ) {
            Ok(resolved) => resolved,
            Err(err) => {
                self.record_export_outcome(&Err(err.clone()));
                return Err(err);
            }
        };

        // Snapshot trace frames/events only after format & path validation succeed.
        let bundle = self.export_trace_bundle();
        let outcome = write_export_bundle(&bundle, &target_path, video_fmt, draw_cursor);
        self.record_export_outcome(&outcome);
        outcome
    }

    /// Exports a recording to a process-local path configured via `DRAKI_DEVTOOLS_RECORD_OUT`
    /// without expanding the confinement directory for remote HTTP/WS clients.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_recording_to_local_path(
        &self,
        format: &str,
        target: &Path,
        draw_cursor: bool,
    ) -> Result<PathBuf, String> {
        let (_, video_fmt) = match parse_export_format(format) {
            Ok(parsed) => parsed,
            Err(err) => {
                self.record_export_outcome(&Err(err.clone()));
                return Err(err);
            }
        };

        let abs_target = match crate::security::prepare_canonical_output_path(target) {
            Ok(resolved) => resolved,
            Err(err) => {
                self.record_export_outcome(&Err(err.clone()));
                return Err(err);
            }
        };

        let bundle = self.export_trace_bundle();
        let outcome = write_export_bundle(&bundle, &abs_target, video_fmt, draw_cursor);
        self.record_export_outcome(&outcome);
        outcome
    }

    fn record_export_outcome(&self, outcome: &Result<PathBuf, String>) {
        match outcome {
            Ok(saved) => self.lock_recorder().set_export_result(Ok(saved)),
            Err(err) => self.lock_recorder().set_export_result(Err(err)),
        }
        self.notify_subscribers();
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
            recorder: self.recorder_status(),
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

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn subscribe(&self) -> (u64, flume::Receiver<()>) {
        // Capacity 1 coalesces rapid bursts so subscribers always pull the latest snapshot.
        let (tx, rx) = flume::bounded(1);
        let id = self.next_sub_id.fetch_add(1, Ordering::Relaxed);
        self.lock_subscribers().push(Subscriber { id, tx });
        (id, rx)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn unsubscribe(&self, id: u64) {
        self.lock_subscribers().retain(|sub| sub.id != id);
    }

    #[cfg(not(target_arch = "wasm32"))]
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


fn cap_devtools_router_history(router: &mut RouterSnapshot) {
    if router.history.len() <= MAX_DEVTOOLS_ROUTER_HISTORY {
        return;
    }
    let overflow = router.history.len() - MAX_DEVTOOLS_ROUTER_HISTORY;
    router.history.drain(0..overflow);
    let last = router.history.len().saturating_sub(1);
    router.cursor = router.cursor.saturating_sub(overflow).min(last);
    router.can_go_back = router.cursor > 0;
    router.can_go_forward = router.cursor + 1 < router.history.len();
}

fn upsert_style_override(state: &mut HubState, node_id: String, patch: StyleOverride) {
    let is_new = !state.style_overrides.contains_key(&node_id);
    if is_new {
        while state.style_overrides.len() >= MAX_STYLE_OVERRIDES {
            let Some(oldest) = state.style_override_order.pop_front() else {
                break;
            };
            state.style_overrides.remove(&oldest);
        }
    }
    let entry = state.style_overrides.entry(node_id.clone()).or_default();
    entry.merge_from(patch);
    if entry.is_empty() {
        state.style_overrides.remove(&node_id);
        state
            .style_override_order
            .retain(|existing| existing != &node_id);
        return;
    }
    state
        .style_override_order
        .retain(|existing| existing != &node_id);
    state.style_override_order.push_back(node_id);
}

fn parse_export_format(format: &str) -> Result<(&'static str, Option<VideoFormat>), String> {
    let normalized = format.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "trace" | "json" | "draki-trace" => Ok(("draki-trace.json", None)),
        other => match VideoFormat::from_str_label(other) {
            Some(vf) => Ok((vf.extension(), Some(vf))),
            None => Err(format!("unsupported export format: {format}")),
        },
    }
}

fn write_export_bundle(
    bundle: &DrakiTraceBundle,
    target_path: &Path,
    video_fmt: Option<VideoFormat>,
    draw_cursor: bool,
) -> Result<PathBuf, String> {
    match video_fmt {
        None => bundle
            .save_to_path(target_path)
            .map(|()| target_path.to_path_buf())
            .map_err(|err| format!("failed to write trace file: {err}")),
        Some(vf) => export_video_with_ffmpeg(bundle, target_path, vf, draw_cursor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_arch = "wasm32"))]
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

    #[cfg(not(target_arch = "wasm32"))]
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

    #[test]
    fn hub_recorder_commands_update_state_and_forward_to_host_queue() {
        let dir = crate::test_support::TempDirGuard::new("hub-rec-cmds");
        let hub = DevToolsHub::new("gpui", "Rec Cmds", "{}");
        assert_eq!(hub.recording_session_id(), 0);

        let snap = hub.apply_command(DevToolsCommand::RecordStart {
            fps: Some(24),
            show_overlay: Some(true),
        });
        assert!(snap.recorder.recording);
        assert!(snap.recorder.overlay_enabled);
        assert_eq!(snap.recorder.fps, 24);
        assert!(hub.is_recording());
        assert!(hub.is_overlay_enabled());
        assert_eq!(hub.recorder_fps(), 24);
        assert_eq!(hub.recording_session_id(), 1);

        hub.record_pointer_down(40.0, 60.0, PointerButton::Left, Some("cta".into()));
        let png = encode_rgba_to_png(4, 4, &[0x22u8; 4 * 4 * 4]).expect("encode png");
        hub.record_frame_png(4, 4, &png);
        assert_eq!(hub.export_trace_bundle().viewport, (4, 4));

        let snap = hub.apply_command(DevToolsCommand::RecordToggleOverlay { enabled: false });
        assert!(!snap.recorder.overlay_enabled);
        assert!(!hub.is_overlay_enabled());

        let snap = hub.apply_command(DevToolsCommand::RecordStop);
        assert!(!snap.recorder.recording);
        assert_eq!(snap.recorder.frame_count, 1);
        assert_eq!(snap.recorder.click_count, 1);

        let snap = hub.apply_command(DevToolsCommand::RecordClear);
        assert_eq!(snap.recorder.frame_count, 0);
        assert_eq!(snap.recorder.event_count, 0);
        assert_eq!(hub.export_trace_bundle().viewport, (0, 0));

        // Second start increments session ID monotonically and respects whitespace export path fallback.
        hub.start_recording(RecorderConfig {
            output_dir: Some(dir.path().to_path_buf()),
            ..RecorderConfig::default()
        });
        assert_eq!(hub.recording_session_id(), 2);
        let saved = hub
            .export_recording("trace", Some(Path::new("   ")), true)
            .expect("whitespace path falls back to default output_dir");
        assert!(saved.starts_with(dir.path()));
        assert!(saved.exists());

        let cmds = hub.drain_commands();
        assert_eq!(cmds.len(), 4);
        assert!(matches!(cmds[0], DevToolsCommand::RecordStart { fps: Some(24), .. }));
        assert!(matches!(cmds[1], DevToolsCommand::RecordToggleOverlay { enabled: false }));
        assert!(matches!(cmds[2], DevToolsCommand::RecordStop));
        assert!(matches!(cmds[3], DevToolsCommand::RecordClear));
    }

    #[test]
    fn hub_tracks_per_frame_live_node_bounds_atomically() {
        let hub = DevToolsHub::new("iced", "Nodes Test", "{}");
        assert_eq!(hub.live_nodes().frame_seq, 0);
        assert!(hub.live_nodes().nodes.is_empty());

        hub.begin_frame_nodes(1280.0, 800.0);
        hub.record_node_bounds(LiveNodeBounds {
            node_id: "page:Home#1".into(),
            test_id: Some("save-btn".into()),
            tag: Some("Button".into()),
            text: Some("Save".into()),
            x: 120.0,
            y: 44.0,
            width: 96.0,
            height: 36.0,
        });
        // Non-finite coordinates are ignored.
        hub.record_node_bounds(LiveNodeBounds {
            node_id: "page:Home#2".into(),
            test_id: Some("bad".into()),
            tag: None,
            text: None,
            x: f32::NAN,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        });
        // Uncommitted frame does not overwrite previously committed snapshot.
        assert_eq!(hub.live_nodes().frame_seq, 0);

        hub.commit_frame_nodes();
        let f1 = hub.live_nodes();
        assert_eq!(f1.frame_seq, 1);
        assert_eq!((f1.viewport_width, f1.viewport_height), (1280.0, 800.0));
        assert_eq!(f1.nodes.len(), 1);
        assert_eq!(f1.nodes[0].node_id, "page:Home#1");
        assert_eq!(f1.nodes[0].test_id.as_deref(), Some("save-btn"));
        assert_eq!(f1.nodes[0].tag.as_deref(), Some("Button"));
        assert_eq!(f1.nodes[0].text.as_deref(), Some("Save"));
        assert_eq!(
            (f1.nodes[0].x, f1.nodes[0].y, f1.nodes[0].width, f1.nodes[0].height),
            (120.0, 44.0, 96.0, 36.0)
        );

        // Staging Frame 2 must not disturb committed Frame 1 until commit_frame_nodes(),
        // and negative / non-finite viewport dimensions clamp cleanly to 0.0.
        hub.begin_frame_nodes(-5.0, f32::NAN);
        hub.record_node_bounds(LiveNodeBounds {
            node_id: "page:Other#1".into(),
            test_id: Some("other".into()),
            tag: Some("Text".into()),
            text: Some("Other".into()),
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 16.0,
        });
        assert_eq!(hub.live_nodes(), f1);

        hub.commit_frame_nodes();
        let f2 = hub.live_nodes();
        assert_eq!(f2.frame_seq, 2);
        assert_eq!((f2.viewport_width, f2.viewport_height), (0.0, 0.0));
        assert_eq!(f2.nodes.len(), 1);
        assert_eq!(f2.nodes[0].test_id.as_deref(), Some("other"));

        // Empty frame atomically clears stale nodes from previous route/view.
        hub.begin_frame_nodes(1280.0, 800.0);
        hub.commit_frame_nodes();
        let f3 = hub.live_nodes();
        assert_eq!(f3.frame_seq, 3);
        assert!(f3.nodes.is_empty());
    }

    #[test]
    fn hub_export_recording_confines_paths_validates_payloads_and_isolates_local_exports() {
        let allowed = crate::test_support::TempDirGuard::new("hub-allowed");
        let outside = crate::test_support::TempDirGuard::new("hub-outside");
        let hub = DevToolsHub::new("iced", "Confined", "{}")
            .with_allowed_export_dir(allowed.path());
        hub.start_recording(RecorderConfig::default());
        hub.record_pointer_down(10.0, 20.0, PointerButton::Left, Some("save-btn".into()));

        // Relative safe path inside allowed_export_dir writes a valid trace bundle and updates status.
        let saved = hub
            .export_recording("trace", Some(Path::new("nested/ok.draki-trace.json")), true)
            .expect("safe relative path inside allowed dir");
        assert_eq!(saved, allowed.path().join("nested").join("ok.draki-trace.json"));
        let loaded = DrakiTraceBundle::load_from_path(&saved).expect("load persisted trace");
        assert_eq!(loaded.engine, "iced");
        assert_eq!(loaded.app_title, "Confined");
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.events[0].target_node.as_deref(), Some("save-btn"));
        let status = hub.recorder_status();
        assert_eq!(
            status.last_export_path.as_deref(),
            Some(saved.to_string_lossy().as_ref())
        );
        assert_eq!(status.last_export_error, None);

        // Traversal, leading '-', and outside absolute paths are rejected with exact errors.
        let outside_target = outside.path().join("escape.draki-trace.json");
        let rejected_cases: &[(&Path, &str)] = &[
            (Path::new("../escape.draki-trace.json"), "parent directory traversal"),
            (Path::new("-flag.draki-trace.json"), "must not start with '-'"),
            (outside_target.as_path(), "outside allowed export directory"),
        ];
        for &(bad, expected_substr) in rejected_cases {
            let err = hub
                .export_recording("trace", Some(bad), true)
                .expect_err("unsafe path must be rejected");
            assert!(
                err.contains(expected_substr),
                "expected {expected_substr:?} for {bad:?}, got: {err}"
            );
            assert_eq!(
                hub.recorder_status().last_export_error.as_deref(),
                Some(err.as_str())
            );
        }
        assert!(!outside_target.exists());
        assert!(!allowed.path().join("-flag.draki-trace.json").exists());

        // DevToolsCommand::RecordExport applies the same confinement through apply_command.
        let cmd_ok = hub.apply_command(DevToolsCommand::RecordExport {
            format: "trace".into(),
            path: Some("via-cmd.draki-trace.json".into()),
            draw_cursor: Some(true),
        });
        let cmd_path = allowed.path().join("via-cmd.draki-trace.json");
        assert_eq!(cmd_ok.recorder.last_export_error, None);
        assert_eq!(
            cmd_ok.recorder.last_export_path.as_deref(),
            Some(cmd_path.to_string_lossy().as_ref())
        );
        assert_eq!(
            DrakiTraceBundle::load_from_path(&cmd_path)
                .expect("load cmd trace")
                .events
                .len(),
            1
        );

        let cmd_bad = hub.apply_command(DevToolsCommand::RecordExport {
            format: "trace".into(),
            path: Some(outside_target.display().to_string()),
            draw_cursor: Some(true),
        });
        assert!(
            cmd_bad
                .recorder
                .last_export_error
                .as_deref()
                .is_some_and(|e| e.contains("outside allowed export directory"))
        );
        assert!(!outside_target.exists());

        #[cfg(not(target_arch = "wasm32"))]
        {
            // Local env export writes outside allowed_dir without expanding remote confinement.
            let local_target = outside.path().join("local-env.draki-trace.json");
            let saved_local = hub
                .export_recording_to_local_path("trace", &local_target, true)
                .expect("local env export succeeds");
            assert_eq!(saved_local, local_target);
            assert_eq!(
                DrakiTraceBundle::load_from_path(&saved_local)
                    .expect("load local trace")
                    .events
                    .len(),
                1
            );
            let flag_local_err = hub
                .export_recording_to_local_path("trace", &outside.path().join("-flag.json"), true)
                .expect_err("local env export still rejects leading '-'");
            assert!(flag_local_err.contains("must not start with '-'"));
            // Remote export_recording remains strictly confined to `allowed`.
            let still_blocked = hub
                .export_recording("trace", Some(&outside_target), true)
                .expect_err("confinement must not expand after local export");
            assert!(still_blocked.contains("outside allowed export directory"));
        }
    }

    #[test]
    fn hub_caps_style_overrides_and_router_history() {
        let hub = DevToolsHub::new("iced", "Caps", "{}");
        for idx in 0..MAX_STYLE_OVERRIDES {
            hub.apply_command(DevToolsCommand::SetStyleOverride {
                node_id: format!("node-{idx:04}"),
                patch: StyleOverride {
                    bg: Some("#111111".into()),
                    ..StyleOverride::default()
                },
            });
        }
        assert_eq!(hub.snapshot().style_overrides.len(), MAX_STYLE_OVERRIDES);
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "node-extra".into(),
            patch: StyleOverride {
                bg: Some("#abcdef".into()),
                ..StyleOverride::default()
            },
        });
        let styles = hub.snapshot().style_overrides;
        assert_eq!(styles.len(), MAX_STYLE_OVERRIDES);
        assert!(!styles.contains_key("node-0000"));
        assert_eq!(
            styles.get("node-extra").and_then(|style| style.bg.as_deref()),
            Some("#abcdef")
        );

        for idx in 0..(MAX_DEVTOOLS_ROUTER_HISTORY + 20) {
            hub.apply_command(DevToolsCommand::RouterPush {
                url: format!("/hist/{idx}"),
            });
        }
        let snap = hub.snapshot();
        assert_eq!(snap.router.history.len(), MAX_DEVTOOLS_ROUTER_HISTORY);
        assert_eq!(snap.router.cursor, MAX_DEVTOOLS_ROUTER_HISTORY - 1);
        let newest = format!("/hist/{}", MAX_DEVTOOLS_ROUTER_HISTORY + 19);
        assert_eq!(snap.router.history.last().map(String::as_str), Some(newest.as_str()));
        assert_ne!(snap.router.history.first().map(String::as_str), Some("/"));
    }
}
