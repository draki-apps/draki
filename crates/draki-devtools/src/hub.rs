//! Thread-safe state store, action ring buffer, command queue, and live subscriber fan-out.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
use web_time::{Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use draki_runtime::anim_debug;
use draki_runtime::chart_debug;
use draki_runtime::{Location, PRIMARY_WINDOW_LABEL, Router, ThemeMode, ThemePreference};

use crate::compositor::{VideoFormat, encode_rgba_to_png, export_video_with_ffmpeg};
use crate::protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsSnapshot, LiveNodeBounds, LiveNodesSnapshot,
    LiveWindowInfo, LiveWindowsSnapshot, PerfSummary, RouterSnapshot, StyleOverride, ThemeSnapshot,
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
struct WindowFrameNodes {
    staging_viewport: (f32, f32),
    staging_nodes: Vec<LiveNodeBounds>,
    committed_nodes: Vec<LiveNodeBounds>,
    viewport: (f32, f32),
    participating: bool,
    commit_seq: u64,
    frame_seq: u64,
    meta_registered: bool,
    title: String,
    route: String,
    visible: bool,
    page_state_debug: String,
}

#[derive(Default)]
struct LiveNodesStore {
    windows: BTreeMap<String, WindowFrameNodes>,
    staging_label: String,
    committed: LiveNodesSnapshot,
    next_commit_seq: u64,
    drained_cmd_frames: VecDeque<(u64, u64)>,
}

const MAX_DRAINED_CMD_FRAMES: usize = 128;
#[cfg(not(target_arch = "wasm32"))]
const MAX_PENDING_SCREENSHOT_REQUESTS: usize = 16;

/// On-demand screenshot request dispatched to a live window poller.
pub struct PendingScreenshotRequest {
    pub window_label: String,
    reply_tx: flume::Sender<Result<Vec<u8>, String>>,
}

impl PendingScreenshotRequest {
    /// Delivers the captured PNG bytes (or capture error) back to the waiting HTTP client.
    pub fn respond(self, result: Result<Vec<u8>, String>) {
        let _ = self.reply_tx.try_send(result);
    }

    fn is_disconnected(&self) -> bool {
        self.reply_tx.is_disconnected()
    }
}

/// Error returned by [`DevToolsHub::request_screenshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenshotRequestError {
    WindowNotFound(String),
    Unavailable(String),
}

impl ScreenshotRequestError {
    pub fn message(&self) -> &str {
        match self {
            Self::WindowNotFound(msg) | Self::Unavailable(msg) => msg.as_str(),
        }
    }
}

/// RAII guard marking an active window DevTools poller attached to a [`DevToolsHub`].
pub struct LivePollerGuard {
    hub: Arc<DevToolsHub>,
}

impl Drop for LivePollerGuard {
    fn drop(&mut self) {
        self.hub.live_pollers.fetch_sub(1, Ordering::AcqRel);
        self.hub.frame_sync.notify_all();
    }
}

type ScreenshotHandler = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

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
    frame_sync: Condvar,
    allowed_export_dir: Mutex<Option<PathBuf>>,
    recording_active: AtomicBool,
    overlay_active: AtomicBool,
    has_visual_state: AtomicBool,
    visual_generation: AtomicU64,
    recording_session_id: AtomicU64,
    next_cmd_id: AtomicU64,
    cmd_tx: flume::Sender<(u64, DevToolsCommand)>,
    cmd_rx: flume::Receiver<(u64, DevToolsCommand)>,
    pending_commands: Mutex<VecDeque<(u64, DevToolsCommand)>>,
    focused_window: Mutex<Option<String>>,
    live_pollers: AtomicUsize,
    latest_window_pngs: Mutex<BTreeMap<String, Vec<u8>>>,
    screenshot_requests: Mutex<VecDeque<PendingScreenshotRequest>>,
    screenshot_handler: Mutex<Option<ScreenshotHandler>>,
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
                frame_sync: Condvar::new(),
                allowed_export_dir: Mutex::new(None),
                recording_active: AtomicBool::new(false),
                overlay_active: AtomicBool::new(false),
                has_visual_state: AtomicBool::new(false),
                visual_generation: AtomicU64::new(0),
                recording_session_id: AtomicU64::new(0),
                next_cmd_id: AtomicU64::new(1),
                cmd_tx,
                cmd_rx,
                pending_commands: Mutex::new(VecDeque::new()),
                focused_window: Mutex::new(None),
                live_pollers: AtomicUsize::new(0),
                latest_window_pngs: Mutex::new(BTreeMap::new()),
                screenshot_requests: Mutex::new(VecDeque::new()),
                screenshot_handler: Mutex::new(None),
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
        self.state
            .write()
            .expect("devtools hub state lock poisoned")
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

    fn lock_pending_commands(&self) -> MutexGuard<'_, VecDeque<(u64, DevToolsCommand)>> {
        self.pending_commands
            .lock()
            .expect("devtools hub pending commands lock poisoned")
    }

    fn lock_focused_window(&self) -> MutexGuard<'_, Option<String>> {
        self.focused_window
            .lock()
            .expect("devtools hub focused window lock poisoned")
    }

    fn lock_latest_window_pngs(&self) -> MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
        self.latest_window_pngs
            .lock()
            .expect("devtools hub latest window pngs lock poisoned")
    }

    fn lock_screenshot_requests(&self) -> MutexGuard<'_, VecDeque<PendingScreenshotRequest>> {
        self.screenshot_requests
            .lock()
            .expect("devtools hub screenshot requests lock poisoned")
    }

    /// Registers an active window poller loop; dropping the returned guard decrements the count.
    pub fn register_live_poller(self: &Arc<Self>) -> LivePollerGuard {
        self.live_pollers.fetch_add(1, Ordering::AcqRel);
        LivePollerGuard {
            hub: Arc::clone(self),
        }
    }

    /// Returns `true` when at least one live window poller is attached.
    #[inline]
    pub fn has_live_poller(&self) -> bool {
        self.live_pollers.load(Ordering::Acquire) > 0
    }

    /// Returns the monotonically increasing committed live-nodes frame sequence number.
    pub fn frame_seq(&self) -> u64 {
        self.lock_live_nodes().committed.frame_seq
    }

    pub fn begin_frame_nodes(&self, viewport_width: f32, viewport_height: f32) {
        self.begin_frame_nodes_for(PRIMARY_WINDOW_LABEL, viewport_width, viewport_height);
    }

    /// Starts a frame for `window_label` without clearing any other window's committed nodes.
    pub fn begin_frame_nodes_for(
        &self,
        window_label: &str,
        viewport_width: f32,
        viewport_height: f32,
    ) {
        let label = normalize_window_label(window_label);
        let mut store = self.lock_live_nodes();
        store.staging_label = label.clone();
        let entry = store.windows.entry(label).or_default();
        entry.staging_viewport = sanitize_viewport(viewport_width, viewport_height);
        entry.staging_nodes.clear();
    }

    pub fn record_node_bounds(&self, mut node: LiveNodeBounds) {
        if !node.x.is_finite()
            || !node.y.is_finite()
            || !node.width.is_finite()
            || !node.height.is_finite()
        {
            return;
        }
        let mut store = self.lock_live_nodes();
        let staging_label = normalize_window_label(&store.staging_label);
        let target_label = if node.window_label.trim().is_empty() {
            staging_label
        } else {
            normalize_window_label(&node.window_label)
        };
        node.window_label = target_label.clone();
        store
            .windows
            .entry(target_label)
            .or_default()
            .staging_nodes
            .push(node);
    }

    pub fn commit_frame_nodes(&self) {
        {
            let mut store = self.lock_live_nodes();
            let label = normalize_window_label(&store.staging_label);
            Self::commit_window_frame(&mut store, &label);
        }
        self.frame_sync.notify_all();
    }

    /// Commits only `window_label`'s staged nodes into the merged `/api/nodes` snapshot.
    pub fn commit_frame_nodes_for(&self, window_label: &str) {
        let label = normalize_window_label(window_label);
        {
            let mut store = self.lock_live_nodes();
            Self::commit_window_frame(&mut store, &label);
        }
        self.frame_sync.notify_all();
    }

    /// Drops committed nodes, window metadata, and cached screenshots for a closed window
    /// while leaving every other window intact.
    pub fn clear_window_nodes(&self, window_label: &str) {
        let label = normalize_window_label(window_label);
        let removed = {
            let mut store = self.lock_live_nodes();
            if store.windows.remove(&label).is_some() {
                Self::rebuild_live_nodes(&mut store);
                true
            } else {
                false
            }
        };
        self.lock_latest_window_pngs().remove(&label);
        {
            let mut focused = self.lock_focused_window();
            if focused.as_deref() == Some(label.as_str()) {
                *focused = None;
            }
        }
        if removed {
            self.frame_sync.notify_all();
            self.notify_subscribers();
        }
    }

    /// Updates live metadata for a single window served by `GET /api/windows`.
    pub fn upsert_window_info(&self, mut info: LiveWindowInfo) {
        let label = normalize_window_label(&info.label);
        info.label = label.clone();
        let viewport = sanitize_viewport(info.viewport_width, info.viewport_height);
        if info.focused {
            self.set_focused_window_label(&label);
        }
        let mut store = self.lock_live_nodes();
        let entry = store.windows.entry(label).or_default();
        entry.meta_registered = true;
        entry.title = info.title;
        entry.route = info.route;
        entry.visible = info.visible;
        entry.page_state_debug = info.page_state_debug;
        if viewport.0 > 0.0 || viewport.1 > 0.0 || !entry.participating {
            entry.viewport = viewport;
        }
    }

    /// Returns metadata for all registered or live-node-participating windows (`GET /api/windows`).
    pub fn live_windows(&self) -> LiveWindowsSnapshot {
        let focused = self.focused_window_label();
        let (default_title, default_route) = {
            let state = self.read_state();
            (state.app_title.clone(), state.router.current_url.clone())
        };
        let store = self.lock_live_nodes();
        let mut windows = Vec::with_capacity(store.windows.len());
        for (label, entry) in &store.windows {
            if !entry.participating && !entry.meta_registered {
                continue;
            }
            let title = if entry.title.is_empty() && label == PRIMARY_WINDOW_LABEL {
                default_title.clone()
            } else {
                entry.title.clone()
            };
            let route = if entry.route.is_empty() && label == PRIMARY_WINDOW_LABEL {
                default_route.clone()
            } else {
                entry.route.clone()
            };
            let visible = if entry.meta_registered {
                entry.visible
            } else {
                true
            };
            windows.push(LiveWindowInfo {
                label: label.clone(),
                title,
                route,
                visible,
                focused: focused.as_deref() == Some(label.as_str()),
                viewport_width: entry.viewport.0,
                viewport_height: entry.viewport.1,
                frame_seq: entry.frame_seq,
                page_state_debug: entry.page_state_debug.clone(),
            });
        }
        // Keep primary window first for deterministic BDD assertions, then alphabetical.
        windows.sort_by(|a, b| {
            let a_primary = a.label == PRIMARY_WINDOW_LABEL;
            let b_primary = b.label == PRIMARY_WINDOW_LABEL;
            b_primary
                .cmp(&a_primary)
                .then_with(|| a.label.cmp(&b.label))
        });
        LiveWindowsSnapshot {
            focused_window: focused,
            windows,
        }
    }

    /// Looks up live committed node bounds by `test_id` (falling back to exact `node_id`).
    ///
    /// When `window_label` is provided, restricts the search to that window. Otherwise prefers
    /// the focused window, then the most recently committed window owning the node.
    pub fn find_node_bounds(
        &self,
        test_id: &str,
        window_label: Option<&str>,
    ) -> Option<LiveNodeBounds> {
        let needle = test_id.trim();
        if needle.is_empty() {
            return None;
        }
        let focused = self.focused_window_label();
        let store = self.lock_live_nodes();

        if let Some(explicit) = nonempty_label(window_label) {
            let entry = store.windows.get(&explicit)?;
            return entry
                .participating
                .then(|| select_node_by_id(&entry.committed_nodes, needle).cloned())
                .flatten();
        }

        if let Some(ref focused_label) = focused
            && let Some(entry) = store.windows.get(focused_label)
            && entry.participating
            && let Some(node) = select_node_by_id(&entry.committed_nodes, needle)
        {
            return Some(node.clone());
        }

        let mut best: Option<(u64, &LiveNodeBounds)> = None;
        for entry in store.windows.values() {
            if !entry.participating {
                continue;
            }
            if let Some(node) = select_node_by_id(&entry.committed_nodes, needle) {
                let replace = best
                    .as_ref()
                    .is_none_or(|(seq, _)| entry.commit_seq >= *seq);
                if replace {
                    best = Some((entry.commit_seq, node));
                }
            }
        }
        best.map(|(_, node)| node.clone())
    }

    /// Resolves the owning window label and logical center `(x, y)` of `test_id` for clicking.
    pub fn resolve_click_node(
        &self,
        test_id: &str,
        window_label: Option<&str>,
    ) -> Option<(String, f32, f32)> {
        let node = self.find_node_bounds(test_id, window_label)?;
        let cx = node.x + node.width * 0.5;
        let cy = node.y + node.height * 0.5;
        if !cx.is_finite() || !cy.is_finite() {
            return None;
        }
        Some((node.window_label, cx, cy))
    }

    /// Stores the latest PNG screenshot bytes captured for `window_label`.
    pub fn set_window_screenshot_png(&self, window_label: &str, png_bytes: Vec<u8>) {
        if png_bytes.is_empty() {
            return;
        }
        let label = normalize_window_label(window_label);
        self.lock_latest_window_pngs().insert(label, png_bytes);
    }

    /// Registers a fallback screenshot capture handler (used by Linux `XcapBackend` or tests).
    pub fn set_screenshot_handler(&self, handler: ScreenshotHandler) {
        *self
            .screenshot_handler
            .lock()
            .expect("devtools hub screenshot handler lock poisoned") = Some(handler);
    }

    /// Returns `true` when at least one HTTP client is waiting on an on-demand screenshot.
    pub fn has_pending_screenshot_requests(&self) -> bool {
        let mut queue = self.lock_screenshot_requests();
        queue.retain(|req| !req.is_disconnected());
        !queue.is_empty()
    }

    /// Drains on-demand screenshot requests targeting `window_label`.
    pub fn drain_screenshot_requests_for_window(
        &self,
        window_label: &str,
    ) -> Vec<PendingScreenshotRequest> {
        let label = normalize_window_label(window_label);
        let mut queue = self.lock_screenshot_requests();
        let mut mine = Vec::new();
        let mut rest = VecDeque::with_capacity(queue.len());
        while let Some(req) = queue.pop_front() {
            if req.is_disconnected() {
                continue;
            }
            if req.window_label == label {
                mine.push(req);
            } else {
                rest.push_back(req);
            }
        }
        *queue = rest;
        mine
    }

    /// Requests a live PNG screenshot for `window_label` (or focused/primary window when `None`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn request_screenshot(
        &self,
        window_label: Option<&str>,
        timeout: Duration,
    ) -> Result<Vec<u8>, ScreenshotRequestError> {
        let explicit = nonempty_label(window_label);
        let target = explicit.clone().unwrap_or_else(|| {
            self.focused_window_label()
                .unwrap_or_else(|| PRIMARY_WINDOW_LABEL.to_string())
        });

        let window_known = {
            let store = self.lock_live_nodes();
            store
                .windows
                .get(&target)
                .is_some_and(|w| w.participating || w.meta_registered)
        };
        let has_cached = self.lock_latest_window_pngs().contains_key(&target);

        if explicit.is_some() && self.has_live_poller() && !window_known && !has_cached {
            return Err(ScreenshotRequestError::WindowNotFound(format!(
                "window `{target}` is not registered"
            )));
        }

        if self.has_live_poller() && (window_known || explicit.is_none()) {
            let (reply_tx, reply_rx) = flume::bounded(1);
            {
                let mut queue = self.lock_screenshot_requests();
                queue.retain(|req| !req.is_disconnected());
                while queue.len() >= MAX_PENDING_SCREENSHOT_REQUESTS {
                    queue.pop_front();
                }
                queue.push_back(PendingScreenshotRequest {
                    window_label: target.clone(),
                    reply_tx,
                });
            }
            if let Ok(Ok(png)) = reply_rx.recv_timeout(timeout)
                && !png.is_empty()
            {
                self.set_window_screenshot_png(&target, png.clone());
                return Ok(png);
            }
        }

        let handler = self
            .screenshot_handler
            .lock()
            .expect("devtools hub screenshot handler lock poisoned")
            .clone();
        if let Some(handler) = handler
            && let Ok(png) = handler(&target)
            && !png.is_empty()
        {
            self.set_window_screenshot_png(&target, png.clone());
            return Ok(png);
        }

        if let Some(png) = self.lock_latest_window_pngs().get(&target).cloned() {
            return Ok(png);
        }

        if explicit.is_none() {
            if let Some((_, png)) = self.lock_latest_window_pngs().iter().next() {
                return Ok(png.clone());
            }
            if let Some(b64) = self.lock_recorder().latest_frame_png_base64()
                && let Ok(png) = BASE64_STANDARD.decode(b64)
                && !png.is_empty()
            {
                return Ok(png);
            }
        }

        if explicit.is_some() && !window_known {
            Err(ScreenshotRequestError::WindowNotFound(format!(
                "window `{target}` is not registered"
            )))
        } else {
            Err(ScreenshotRequestError::Unavailable(format!(
                "no screenshot available for window `{target}`"
            )))
        }
    }

    fn commit_window_frame(store: &mut LiveNodesStore, window_label: &str) {
        let seq = store.next_commit_seq;
        store.next_commit_seq = store.next_commit_seq.saturating_add(1);
        {
            let entry = store.windows.entry(window_label.to_string()).or_default();
            entry.viewport = entry.staging_viewport;
            entry.committed_nodes = std::mem::take(&mut entry.staging_nodes);
            entry.participating = true;
            entry.commit_seq = seq;
            entry.frame_seq = entry.frame_seq.saturating_add(1);
        }
        Self::rebuild_live_nodes(store);
    }

    fn rebuild_live_nodes(store: &mut LiveNodesStore) {
        let mut nodes = Vec::new();
        let mut viewport_width: f32 = 0.0;
        let mut viewport_height: f32 = 0.0;
        for window in store.windows.values() {
            if !window.participating {
                continue;
            }
            viewport_width = viewport_width.max(window.viewport.0);
            viewport_height = viewport_height.max(window.viewport.1);
            nodes.extend(window.committed_nodes.iter().cloned());
        }
        store.committed.frame_seq = store.committed.frame_seq.saturating_add(1);
        store.committed.viewport_width = viewport_width;
        store.committed.viewport_height = viewport_height;
        store.committed.nodes = nodes;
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
        let mut next =
            RouterSnapshot::from_router(router, matched_route, active_layouts, active_slots);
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

    pub fn update_state(&self, page_debug: String, layouts_debug: String, slots_debug: String) {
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
        self.apply_command_tracked(cmd).0
    }

    /// Applies `cmd` and returns `(snapshot, cmd_id, frame_seq_before)` so callers (such as
    /// `ControlApi.*` methods with `sync.await_frame = true`) can deterministically wait for the
    /// post-drain frame.
    pub fn apply_command_tracked(&self, cmd: DevToolsCommand) -> (DevToolsSnapshot, u64, u64) {
        let seq_before = self.frame_seq();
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
                self.bump_visual_generation();
            }
            DevToolsCommand::AnimSetTimeScale { scale } => {
                anim_debug::set_anim_time_scale(*scale);
                self.bump_visual_generation();
            }
            DevToolsCommand::AnimSetScrub { secs } => {
                anim_debug::set_anim_scrub_secs(*secs);
                self.bump_visual_generation();
            }
            DevToolsCommand::AnimReplay => {
                anim_debug::trigger_anim_replay();
                self.bump_visual_generation();
            }
            DevToolsCommand::AnimReset => {
                anim_debug::reset_anim_debug();
                self.bump_visual_generation();
            }
            DevToolsCommand::ChartSetOverride { chart_id, patch } => {
                chart_debug::set_chart_override(chart_id.clone(), patch.clone());
                self.bump_visual_generation();
            }
            DevToolsCommand::ChartClearOverride { chart_id } => {
                chart_debug::clear_chart_override(chart_id.as_deref());
                self.bump_visual_generation();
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
                    let _ =
                        self.export_recording(format, path.as_deref().map(Path::new), draw_cursor);
                }
            }
            DevToolsCommand::InjectInput { .. }
            | DevToolsCommand::CloseWindow { .. }
            | DevToolsCommand::FocusInput { .. }
            | DevToolsCommand::ClickNode { .. }
            | DevToolsCommand::TypeInto { .. } => {}
            DevToolsCommand::FocusWindow { label } => {
                if !label.trim().is_empty() {
                    self.set_focused_window_label(label);
                }
            }
        }

        let cmd_id = self.next_cmd_id.fetch_add(1, Ordering::AcqRel);
        let _ = self.cmd_tx.try_send((cmd_id, cmd));
        let snap = self.snapshot();
        self.notify_subscribers();
        (snap, cmd_id, seq_before)
    }

    fn record_drained_cmd_ids(&self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        {
            let mut store = self.lock_live_nodes();
            let frame_seq = store.committed.frame_seq;
            for &id in ids {
                if store.drained_cmd_frames.len() >= MAX_DRAINED_CMD_FRAMES {
                    store.drained_cmd_frames.pop_front();
                }
                store.drained_cmd_frames.push_back((id, frame_seq));
            }
        }
        self.frame_sync.notify_all();
    }

    /// Waits up to `timeout` until a frame commits after `cmd_id` has been drained (when a live
    /// poller is attached) or until `frame_seq` advances past `seq_before` (standalone hub).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_for_command_frame(&self, cmd_id: u64, seq_before: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut guard = self.lock_live_nodes();
        loop {
            let ready = if self.has_live_poller() {
                guard
                    .drained_cmd_frames
                    .iter()
                    .rev()
                    .find(|(id, _)| *id == cmd_id)
                    .is_some_and(|(_, drain_frame)| guard.committed.frame_seq > *drain_frame)
            } else {
                guard.committed.frame_seq > seq_before
            };
            if ready {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next_guard, wait_res) = self
                .frame_sync
                .wait_timeout(guard, remaining)
                .expect("devtools hub frame_sync condvar poisoned");
            guard = next_guard;
            if wait_res.timed_out() {
                return if self.has_live_poller() {
                    guard
                        .drained_cmd_frames
                        .iter()
                        .rev()
                        .find(|(id, _)| *id == cmd_id)
                        .is_some_and(|(_, drain_frame)| guard.committed.frame_seq > *drain_frame)
                } else {
                    guard.committed.frame_seq > seq_before
                };
            }
        }
    }

    /// Returns `true` when at least one host command is queued and has not yet been drained by
    /// the UI engine.
    pub fn has_pending_commands(&self) -> bool {
        !self.cmd_rx.is_empty() || !self.lock_pending_commands().is_empty()
    }

    pub fn drain_commands(&self) -> Vec<DevToolsCommand> {
        let drained: Vec<(u64, DevToolsCommand)> = {
            let mut pending = self.lock_pending_commands();
            let mut out: Vec<(u64, DevToolsCommand)> = pending.drain(..).collect();
            out.extend(self.cmd_rx.try_iter());
            out
        };
        let ids: Vec<u64> = drained.iter().map(|(id, _)| *id).collect();
        self.record_drained_cmd_ids(&ids);
        drained.into_iter().map(|(_, cmd)| cmd).collect()
    }

    /// Drains commands that should run on `window_label`, leaving the rest queued.
    ///
    /// Window-targeted commands (`InjectInput`, `FocusWindow`, `CloseWindow`, `FocusInput`,
    /// `ClickNode`, `TypeInto`) route to their resolved window. Every other command stays on
    /// the primary window so secondary pollers cannot double-apply navigation or theme changes.
    pub fn drain_commands_for_window(&self, window_label: &str) -> Vec<DevToolsCommand> {
        let label = normalize_window_label(window_label);
        let (mine_ids, mine_cmds) = {
            let mut pending = self.lock_pending_commands();
            let mut queued: Vec<(u64, DevToolsCommand)> = pending.drain(..).collect();
            queued.extend(self.cmd_rx.try_iter());
            let mut mine_ids = Vec::new();
            let mut mine_cmds = Vec::new();
            let mut deferred = VecDeque::new();
            for (cmd_id, cmd) in queued {
                if self.command_targets_window(&label, &cmd) {
                    mine_ids.push(cmd_id);
                    mine_cmds.push(cmd);
                } else {
                    deferred.push_back((cmd_id, cmd));
                }
            }
            if deferred.len() > COMMAND_CHANNEL_CAPACITY {
                // `try_send` drops the newest commands once the queue is full. Keep that bound
                // after commands are parked for another window.
                deferred.truncate(COMMAND_CHANNEL_CAPACITY);
            }
            *pending = deferred;
            (mine_ids, mine_cmds)
        };
        self.record_drained_cmd_ids(&mine_ids);
        mine_cmds
    }

    fn command_targets_window(&self, window_label: &str, cmd: &DevToolsCommand) -> bool {
        match cmd {
            DevToolsCommand::InjectInput {
                window_label: target,
                test_id,
                ..
            } => self.resolve_input_window(target.as_deref(), test_id.as_deref()) == window_label,
            DevToolsCommand::FocusWindow { label } | DevToolsCommand::CloseWindow { label } => {
                normalize_window_label(label) == window_label
            }
            DevToolsCommand::FocusInput {
                id,
                window_label: target,
            } => self.resolve_input_window(target.as_deref(), Some(id.as_str())) == window_label,
            DevToolsCommand::ClickNode {
                test_id,
                window_label: target,
                ..
            }
            | DevToolsCommand::TypeInto {
                test_id,
                window_label: target,
                ..
            } => {
                self.resolve_input_window(target.as_deref(), Some(test_id.as_str())) == window_label
            }
            _ => window_label == PRIMARY_WINDOW_LABEL,
        }
    }

    /// Records which window currently has keyboard focus for input routing.
    pub fn set_focused_window_label(&self, window_label: impl AsRef<str>) {
        let label = window_label.as_ref().trim();
        let mut guard = self.lock_focused_window();
        if label.is_empty() {
            *guard = None;
        } else {
            *guard = Some(label.to_string());
        }
    }

    /// Returns the window label last reported as focused.
    pub fn focused_window_label(&self) -> Option<String> {
        self.lock_focused_window().clone()
    }

    /// Picks the window that should receive an input event.
    ///
    /// Priority is the explicit `window_label`, then the window that owns `test_id`, then the
    /// focused window, then the primary window.
    pub fn resolve_input_window(
        &self,
        window_label: Option<&str>,
        test_id: Option<&str>,
    ) -> String {
        if let Some(label) = nonempty_label(window_label) {
            return label;
        }
        if let Some(test_id) = nonempty_label(test_id)
            && let Some(owner) = self.window_label_for_test_id(&test_id)
        {
            return owner;
        }
        self.focused_window_label()
            .unwrap_or_else(|| PRIMARY_WINDOW_LABEL.to_string())
    }

    /// Returns the window whose committed nodes contain `test_id`.
    ///
    /// When several windows share the id, the focused window wins; otherwise the most recently
    /// committed owner wins.
    pub fn window_label_for_test_id(&self, test_id: &str) -> Option<String> {
        let focused = self.focused_window_label();
        let store = self.lock_live_nodes();
        let mut fallback: Option<(u64, String)> = None;
        for (label, window) in &store.windows {
            if !window.participating {
                continue;
            }
            let owns = window
                .committed_nodes
                .iter()
                .any(|node| node.test_id.as_deref() == Some(test_id));
            if !owns {
                continue;
            }
            if focused.as_deref() == Some(label.as_str()) {
                return Some(label.clone());
            }
            let replace = fallback
                .as_ref()
                .is_none_or(|(seq, _)| window.commit_seq >= *seq);
            if replace {
                fallback = Some((window.commit_seq, label.clone()));
            }
        }
        fallback.map(|(_, label)| label)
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

    #[inline]
    fn bump_visual_generation(&self) {
        self.visual_generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Monotonically increasing generation counter bumped whenever any DevTools visual override,
    /// highlight, layout wireframe, animation/chart debug state, or recorder overlay/recording
    /// mode changes.
    #[inline]
    pub fn visual_generation(&self) -> u64 {
        self.visual_generation.load(Ordering::Acquire)
    }

    fn sync_visual_state_flag(&self, state: &HubState) {
        let active = !state.style_overrides.is_empty()
            || state.selected_node.is_some()
            || state.hovered_node.is_some()
            || state.layout_explain;
        self.has_visual_state.store(active, Ordering::Release);
        self.bump_visual_generation();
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
        self.bump_visual_generation();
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
        self.bump_visual_generation();
    }

    pub(crate) fn stop_and_clear_recording(&self) {
        {
            let mut rec = self.lock_recorder();
            rec.stop();
            rec.clear();
            self.recording_active.store(false, Ordering::Release);
            self.bump_visual_generation();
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
        self.bump_visual_generation();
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
        let active_label = self
            .focused_window_label()
            .unwrap_or_else(|| PRIMARY_WINDOW_LABEL.to_string());
        self.set_window_screenshot_png(&active_label, png_bytes.clone());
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
        let active_label = self
            .focused_window_label()
            .unwrap_or_else(|| PRIMARY_WINDOW_LABEL.to_string());
        self.set_window_screenshot_png(&active_label, png_bytes.to_vec());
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
        let target_path =
            match crate::security::resolve_safe_export_path(&allowed_dir, explicit_path, ext) {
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
        self.lock_subscribers()
            .retain(|sub| match sub.tx.try_send(()) {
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

fn sanitize_viewport(width: f32, height: f32) -> (f32, f32) {
    (
        if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        },
        if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        },
    )
}

fn normalize_window_label(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        PRIMARY_WINDOW_LABEL.to_string()
    } else {
        trimmed.to_string()
    }
}

fn select_node_by_id<'a>(nodes: &'a [LiveNodeBounds], needle: &str) -> Option<&'a LiveNodeBounds> {
    let is_visible = |n: &&LiveNodeBounds| n.width > 0.0 && n.height > 0.0;
    nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some(needle) && is_visible(n))
        .or_else(|| nodes.iter().find(|n| n.test_id.as_deref() == Some(needle)))
        .or_else(|| nodes.iter().find(|n| n.node_id == needle && is_visible(n)))
        .or_else(|| nodes.iter().find(|n| n.node_id == needle))
}

fn nonempty_label(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::DevToolsInputEvent;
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
        hub.update_state(
            "Page { count: 3 }".into(),
            "Layouts {}".into(),
            "Slots {}".into(),
        );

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
            snap.chart_overrides
                .get("hub-test-chart")
                .and_then(|c| c.smooth),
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
        assert!(matches!(
            cmds[0],
            DevToolsCommand::RecordStart { fps: Some(24), .. }
        ));
        assert!(matches!(
            cmds[1],
            DevToolsCommand::RecordToggleOverlay { enabled: false }
        ));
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
            window_label: String::new(),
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
            window_label: String::new(),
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
            (
                f1.nodes[0].x,
                f1.nodes[0].y,
                f1.nodes[0].width,
                f1.nodes[0].height
            ),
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
            window_label: String::new(),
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

    fn sample_node(node_id: &str, test_id: &str, x: f32) -> LiveNodeBounds {
        LiveNodeBounds {
            node_id: node_id.to_string(),
            test_id: Some(test_id.to_string()),
            tag: Some("Button".to_string()),
            text: Some(test_id.to_string()),
            window_label: String::new(),
            x,
            y: 10.0,
            width: 80.0,
            height: 24.0,
        }
    }

    #[test]
    fn multi_window_nodes_merge_for_api_nodes_and_input_routes_by_window_label() {
        let hub = DevToolsHub::new("gpui", "Multi Window", "{}");
        hub.begin_frame_nodes_for("main", 800.0, 600.0);
        hub.record_node_bounds(sample_node("page:Home#1", "main-btn", 12.0));
        hub.commit_frame_nodes_for("main");

        hub.begin_frame_nodes_for("settings", 400.0, 300.0);
        hub.record_node_bounds(sample_node("page:Settings#1", "settings-btn", 20.0));
        // Staging the settings frame must not drop the main window's committed nodes.
        let staged = hub.live_nodes();
        assert_eq!(staged.nodes.len(), 1);
        assert_eq!(staged.nodes[0].test_id.as_deref(), Some("main-btn"));
        hub.commit_frame_nodes_for("settings");

        let merged = hub.live_nodes();
        assert_eq!(merged.frame_seq, 2);
        assert_eq!(
            (merged.viewport_width, merged.viewport_height),
            (800.0, 600.0)
        );
        let body = serde_json::to_string(&merged).expect("serialize /api/nodes snapshot");
        let parsed: LiveNodesSnapshot =
            serde_json::from_str(&body).expect("parse /api/nodes snapshot");
        assert_eq!(parsed, merged);
        let ids: Vec<_> = parsed
            .nodes
            .iter()
            .filter_map(|node| node.test_id.as_deref())
            .collect();
        assert_eq!(ids, vec!["main-btn", "settings-btn"]);

        hub.begin_frame_nodes_for("main", 800.0, 600.0);
        hub.record_node_bounds(sample_node("page:Home#2", "main-btn-2", 16.0));
        hub.commit_frame_nodes_for("main");
        let replaced = hub.live_nodes();
        let ids: Vec<_> = replaced
            .nodes
            .iter()
            .filter_map(|node| node.test_id.as_deref())
            .collect();
        assert_eq!(ids, vec!["main-btn-2", "settings-btn"]);

        hub.clear_window_nodes("settings");
        let remaining = hub.live_nodes();
        assert_eq!(remaining.nodes.len(), 1);
        assert_eq!(remaining.nodes[0].test_id.as_deref(), Some("main-btn-2"));
        assert_eq!(
            hub.window_label_for_test_id("main-btn-2").as_deref(),
            Some("main")
        );
        assert_eq!(hub.window_label_for_test_id("settings-btn"), None);

        hub.set_focused_window_label("main");
        assert_eq!(
            hub.resolve_input_window(Some("settings"), Some("main-btn-2")),
            "settings"
        );
        assert_eq!(hub.resolve_input_window(None, Some("main-btn-2")), "main");
        assert_eq!(hub.resolve_input_window(None, Some("missing")), "main");
        hub.set_focused_window_label("settings");
        assert_eq!(hub.resolve_input_window(None, None), "settings");

        hub.apply_command(DevToolsCommand::InjectInput {
            event: DevToolsInputEvent::MouseDown {
                x: 4.0,
                y: 8.0,
                button: PointerButton::Left,
            },
            window_label: Some("settings".to_string()),
            test_id: None,
        });
        hub.apply_command(DevToolsCommand::InjectInput {
            event: DevToolsInputEvent::KeyDown {
                key: "a".to_string(),
                modifiers: Vec::new(),
                text: None,
            },
            window_label: None,
            test_id: Some("main-btn-2".to_string()),
        });
        hub.apply_command(DevToolsCommand::InjectInput {
            event: DevToolsInputEvent::InsertText {
                text: "focus".to_string(),
            },
            window_label: None,
            test_id: None,
        });
        hub.apply_command(DevToolsCommand::RouterBack);

        let settings_cmds = hub.drain_commands_for_window("settings");
        assert_eq!(settings_cmds.len(), 2);
        assert!(matches!(
            &settings_cmds[0],
            DevToolsCommand::InjectInput {
                window_label: Some(label),
                ..
            } if label == "settings"
        ));
        assert!(matches!(
            &settings_cmds[1],
            DevToolsCommand::InjectInput {
                event: DevToolsInputEvent::InsertText { .. },
                ..
            }
        ));
        let main_cmds = hub.drain_commands_for_window("main");
        assert_eq!(main_cmds.len(), 2);
        assert!(matches!(
            &main_cmds[0],
            DevToolsCommand::InjectInput {
                test_id: Some(test_id),
                ..
            } if test_id == "main-btn-2"
        ));
        assert!(matches!(main_cmds[1], DevToolsCommand::RouterBack));
        assert!(hub.drain_commands_for_window("settings").is_empty());
        assert!(hub.drain_commands().is_empty());
    }

    #[test]
    fn hub_export_recording_confines_paths_validates_payloads_and_isolates_local_exports() {
        let allowed = crate::test_support::TempDirGuard::new("hub-allowed");
        let outside = crate::test_support::TempDirGuard::new("hub-outside");
        let hub =
            DevToolsHub::new("iced", "Confined", "{}").with_allowed_export_dir(allowed.path());
        hub.start_recording(RecorderConfig::default());
        hub.record_pointer_down(10.0, 20.0, PointerButton::Left, Some("save-btn".into()));

        // Relative safe path inside allowed_export_dir writes a valid trace bundle and updates status.
        let saved = hub
            .export_recording("trace", Some(Path::new("nested/ok.draki-trace.json")), true)
            .expect("safe relative path inside allowed dir");
        assert_eq!(
            saved,
            allowed.path().join("nested").join("ok.draki-trace.json")
        );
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
            (
                Path::new("../escape.draki-trace.json"),
                "parent directory traversal",
            ),
            (
                Path::new("-flag.draki-trace.json"),
                "must not start with '-'",
            ),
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
            styles
                .get("node-extra")
                .and_then(|style| style.bg.as_deref()),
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
        assert_eq!(
            snap.router.history.last().map(String::as_str),
            Some(newest.as_str())
        );
        assert_ne!(snap.router.history.first().map(String::as_str), Some("/"));
    }

    #[test]
    fn hub_tracks_multi_window_metadata_node_labels_click_resolution_and_high_level_commands() {
        let hub = DevToolsHub::new("gpui", "Studio", "{}");

        hub.upsert_window_info(LiveWindowInfo {
            label: "main".into(),
            title: "Studio Main".into(),
            route: "/".into(),
            visible: true,
            focused: true,
            viewport_width: 1280.0,
            viewport_height: 800.0,
            frame_seq: 0,
            page_state_debug: "HomeState { count: 1 }".into(),
        });
        hub.begin_frame_nodes_for("main", 1280.0, 800.0);
        hub.record_node_bounds(sample_node("page:Home#1", "open-settings", 100.0));
        hub.commit_frame_nodes_for("main");

        hub.upsert_window_info(LiveWindowInfo {
            label: "settings".into(),
            title: "Studio Settings".into(),
            route: "/settings".into(),
            visible: true,
            focused: true,
            viewport_width: 640.0,
            viewport_height: 480.0,
            frame_seq: 0,
            page_state_debug: "SettingsState {}".into(),
        });
        hub.begin_frame_nodes_for("settings", 640.0, 480.0);
        hub.record_node_bounds(sample_node("page:Settings#2", "save-btn", 40.0));
        hub.commit_frame_nodes_for("settings");

        // Live nodes auto-tag their owning window_label.
        let nodes = hub.live_nodes();
        let main_node = nodes
            .nodes
            .iter()
            .find(|n| n.test_id.as_deref() == Some("open-settings"))
            .expect("main node");
        assert_eq!(main_node.window_label, "main");
        let sec_node = nodes
            .nodes
            .iter()
            .find(|n| n.test_id.as_deref() == Some("save-btn"))
            .expect("settings node");
        assert_eq!(sec_node.window_label, "settings");

        // live_windows orders primary first, then alphabetical, with accurate focus & frame_seq.
        let wins = hub.live_windows();
        assert_eq!(wins.focused_window.as_deref(), Some("settings"));
        assert_eq!(wins.windows.len(), 2);
        assert_eq!(wins.windows[0].label, "main");
        assert!(!wins.windows[0].focused);
        assert_eq!(wins.windows[0].frame_seq, 1);
        assert_eq!(wins.windows[1].label, "settings");
        assert!(wins.windows[1].focused);
        assert_eq!(wins.windows[1].route, "/settings");
        assert_eq!(wins.windows[1].frame_seq, 1);

        // resolve_click_node computes center coordinates and owning window.
        let (owner, cx, cy) = hub
            .resolve_click_node("save-btn", None)
            .expect("resolve save-btn");
        assert_eq!(owner, "settings");
        assert!((cx - 80.0).abs() < 1e-3);
        assert!((cy - 22.0).abs() < 1e-3);

        // High-level commands route to their target windows.
        hub.apply_command(DevToolsCommand::FocusWindow {
            label: "main".into(),
        });
        assert_eq!(hub.focused_window_label().as_deref(), Some("main"));
        hub.apply_command(DevToolsCommand::ClickNode {
            test_id: "save-btn".into(),
            button: Some("left".into()),
            window_label: None,
        });
        hub.apply_command(DevToolsCommand::TypeInto {
            test_id: "save-btn".into(),
            text: "简体中文".into(),
            clear: Some(true),
            window_label: None,
        });
        hub.apply_command(DevToolsCommand::FocusInput {
            id: "email".into(),
            window_label: Some("main".into()),
        });
        hub.apply_command(DevToolsCommand::CloseWindow {
            label: "settings".into(),
        });

        let main_cmds = hub.drain_commands_for_window("main");
        assert_eq!(main_cmds.len(), 2);
        assert!(matches!(
            &main_cmds[0],
            DevToolsCommand::FocusWindow { label } if label == "main"
        ));
        assert!(matches!(
            &main_cmds[1],
            DevToolsCommand::FocusInput { id, .. } if id == "email"
        ));

        let settings_cmds = hub.drain_commands_for_window("settings");
        assert_eq!(settings_cmds.len(), 3);
        assert!(matches!(
            &settings_cmds[0],
            DevToolsCommand::ClickNode { test_id, .. } if test_id == "save-btn"
        ));
        assert!(matches!(
            &settings_cmds[1],
            DevToolsCommand::TypeInto { test_id, clear: Some(true), .. } if test_id == "save-btn"
        ));
        assert!(matches!(
            &settings_cmds[2],
            DevToolsCommand::CloseWindow { label } if label == "settings"
        ));

        // Closing settings clears both its nodes and its window metadata.
        hub.clear_window_nodes("settings");
        let after_close = hub.live_windows();
        assert_eq!(after_close.windows.len(), 1);
        assert_eq!(after_close.windows[0].label, "main");
    }

    #[test]
    fn hub_tracks_visual_generation_and_pending_commands() {
        let hub = DevToolsHub::new("iced", "Visual Gen", "{}");
        assert_eq!(hub.visual_generation(), 0);
        assert!(!hub.has_pending_commands());

        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#0".into(),
            patch: StyleOverride {
                bg: Some("#112233".into()),
                ..StyleOverride::default()
            },
        });
        assert_eq!(hub.visual_generation(), 1);
        assert!(hub.has_pending_commands());
        assert_eq!(hub.drain_commands().len(), 1);
        assert!(!hub.has_pending_commands());

        hub.start_recording(RecorderConfig::default());
        assert_eq!(hub.visual_generation(), 2);
        assert!(!hub.has_pending_commands());

        hub.set_pointer_overlay(false);
        assert_eq!(hub.visual_generation(), 3);

        let _ = hub.stop_recording();
        assert_eq!(hub.visual_generation(), 4);
    }
}
