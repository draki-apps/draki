//! Thread-safe state store, action ring buffer, command queue, and live subscriber fan-out.

mod commands;
mod frame_encoder;
mod live_nodes;
mod screenshots;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
use tokio::sync::Notify;
use web_time::{Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use draki_runtime::anim_debug;
use draki_runtime::chart_debug;
use draki_runtime::{Location, PRIMARY_WINDOW_LABEL, Router, ThemeMode, ThemePreference};
use thiserror::Error;

use crate::codemap::{
    CodeMap, CodeMapError, CodeMapStatus, WindowInspectInput, build_inspect_snapshot,
    format_build_id_hex, format_fallback_node_id, parse_uid_from_node_id,
};
use crate::compositor::{VideoFormat, encode_rgba_to_png, export_video_with_ffmpeg_cancellable};
#[cfg(all(not(target_arch = "wasm32"), any(test, feature = "server")))]
use crate::export::ExportTicket;
use crate::export::{ExportCancelToken, ExportCoordinator, ExportError};
use crate::protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsSnapshot, DiagnosticsSnapshot, InspectSnapshot,
    LiveNodeBounds, LiveNodesSnapshot, LiveWindowInfo, LiveWindowsSnapshot, PerfSummary,
    RouterSnapshot, StagedNodeBounds, StyleOverride, ThemeSnapshot,
};
use crate::recorder::{
    DrakiTraceBundle, LivePointerTrailState, PointerButton, RecorderConfig, RecorderStatusSnapshot,
    RecorderStore,
};
use crate::sync::{lock_or_recover, read_or_recover, write_or_recover};

pub use commands::{COMMAND_CHANNEL_CAPACITY, CommandDispatchError};
pub use screenshots::{PendingScreenshotRequest, ScreenshotRequestError};

use commands::CommandDispatcher;
use frame_encoder::FrameEncoderQueue;
use live_nodes::{
    LazyWindowDebugProvider, LiveNodesStore, MAX_DRAINED_CMD_FRAMES, WindowFrameNodes,
    enrich_live_node, nonempty_label, normalize_window_label, normalize_window_label_str,
    sanitize_viewport, select_staged_node_by_id,
};
#[cfg(not(target_arch = "wasm32"))]
use screenshots::ScreenshotPlan;
use screenshots::{ScreenshotHandler, ScreenshotStore};

/// Maximum number of action/navigation entries retained in the live ring buffer.
pub const MAX_ACTION_LOG_ENTRIES: usize = 300;
/// Maximum client-writable style overrides retained by the hub.
pub const MAX_STYLE_OVERRIDES: usize = 1024;
/// Maximum router history entries retained in the DevTools snapshot.
pub const MAX_DEVTOOLS_ROUTER_HISTORY: usize = 512;
/// Maximum live nodes staged per window per frame; excess nodes are dropped to bound memory.
pub const MAX_LIVE_NODES_PER_WINDOW: usize = 16_384;
/// Maximum concurrent `watch_snapshots` subscribers (oldest evicted once disconnected ones are pruned).
pub const MAX_SUBSCRIBERS: usize = 64;
/// Maximum UTF-8 byte length produced by lazy `{:#?}` state-debug formatters (`64 KiB`).
pub const MAX_LAZY_STATE_DEBUG_BYTES: usize = 64 * 1024;
/// Frame duration (milliseconds) above which a frame counts as janky (60 Hz frame budget).
pub const JANK_THRESHOLD_MS: f64 = 1000.0 / 60.0;
/// Number of recent frame durations retained for FPS and percentile diagnostics.
pub const FRAME_TIMING_WINDOW: usize = 240;
const RECENT_PERF_WINDOW: usize = 64;

static NEXT_HUB_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

type LazyStateDebugProvider = Arc<dyn Fn() -> (String, String, String) + Send + Sync>;

fn cap_lazy_state_debug(mut raw: String) -> String {
    if raw.len() <= MAX_LAZY_STATE_DEBUG_BYTES {
        return raw;
    }
    const SUFFIX: &str = "\n… [truncated to 64 KiB]";
    let budget = MAX_LAZY_STATE_DEBUG_BYTES.saturating_sub(SUFFIX.len());
    let mut cut = budget;
    while cut > 0 && !raw.is_char_boundary(cut) {
        cut -= 1;
    }
    raw.truncate(cut);
    raw.push_str(SUFFIX);
    raw
}

struct HubState {
    engine: String,
    app_title: String,
    manifest: serde_json::Value,
    router: RouterSnapshot,
    theme: ThemeSnapshot,
    page_state_debug: String,
    layouts_state_debug: String,
    slots_state_debug: String,
    lazy_state_provider: Option<LazyStateDebugProvider>,
    lazy_state_generation: u64,
    lazy_state_evaluated_gen: u64,
    actions: VecDeque<ActionLogEntry>,
    next_action_seq: u64,
    total_actions: u64,
    total_duration_us: u64,
    max_duration_us: u64,
    style_overrides: BTreeMap<String, StyleOverride>,
    style_overrides_by_uid: HashMap<u32, StyleOverride>,
    /// Insertion order of style overrides paired with the `uid` indexed in
    /// `style_overrides_by_uid`, so evicting the oldest entry always drops its uid index too.
    style_override_order: VecDeque<(String, Option<u32>)>,
    selected_node: Option<String>,
    selected_uid: Option<u32>,
    hovered_node: Option<String>,
    hovered_uid: Option<u32>,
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

/// Rolling frame timing statistics recorded via [`DevToolsHub::record_frame_duration_us`].
#[derive(Default)]
struct FrameTimings {
    samples: VecDeque<(Instant, u64)>,
    frame_count: u64,
    total_us: u64,
    max_us: u64,
    slow_frame_count: u64,
}

/// Error returned by [`DevToolsHub::inspect`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum InspectError {
    #[error("{0}")]
    WindowNotFound(String),
    #[error("{0}")]
    CodeMapError(String),
    #[error("{0}")]
    CodeMapMismatch(String),
}

/// RAII guard marking an active window DevTools poller attached to a [`DevToolsHub`].
pub struct LivePollerGuard {
    hub: std::sync::Weak<DevToolsHub>,
}

impl Drop for LivePollerGuard {
    fn drop(&mut self) {
        if let Some(hub) = self.hub.upgrade() {
            hub.live_pollers.fetch_sub(1, Ordering::AcqRel);
            hub.refresh_active_flag();
            hub.notify_frame_waiters();
        }
    }
}

/// RAII guard marking an active consumer of `page_state_debug` / `layouts_state_debug` /
/// `slots_state_debug` (such as `StateApi.snapshot`, `StateApi.windows`, or `watch_snapshots`).
pub struct StateDebugConsumerGuard {
    hub: Arc<DevToolsHub>,
}

impl Drop for StateDebugConsumerGuard {
    fn drop(&mut self) {
        self.hub
            .state_debug_consumers
            .fetch_sub(1, Ordering::AcqRel);
    }
}

/// Event-driven async wakeup subscription for UI pollers (`0 Hz` when idle).
pub struct PollerWakeSubscription {
    rx: flume::Receiver<()>,
}

impl PollerWakeSubscription {
    /// Suspends asynchronously until a command, screenshot request, recording frame tick, or hub
    /// shutdown wakes the poller. Returns `false` once the hub drops.
    pub async fn recv_async(&self) -> bool {
        self.rx.recv_async().await.is_ok()
    }

    /// Drains any coalesced wakeup token already buffered on this subscription.
    #[inline]
    pub fn try_drain(&self) {
        while self.rx.try_recv().is_ok() {}
    }
}

/// RAII guard marking an open in-app inspector (for example the GPUI Inspector panel).
///
/// While at least one guard is alive, [`DevToolsHub::is_active`] returns `true` so the UI records
/// live node bounds; dropping the last guard returns the hub to its dormant fast path.
pub struct InspectorActiveGuard {
    hub: Arc<DevToolsHub>,
}

impl Drop for InspectorActiveGuard {
    fn drop(&mut self) {
        self.hub.inspector_open_count.fetch_sub(1, Ordering::AcqRel);
        self.hub.refresh_active_flag();
    }
}

/// RAII guard marking an active embedded JSON-RPC IPC server attached to a [`DevToolsHub`].
#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
pub(crate) struct ActiveServerGuard {
    hub: Arc<DevToolsHub>,
}

#[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
impl Drop for ActiveServerGuard {
    fn drop(&mut self) {
        self.hub.server_count.fetch_sub(1, Ordering::AcqRel);
        self.hub.refresh_active_flag();
    }
}

/// Panic-safe RAII guard popping the current node from the thread-local staging parent stack on drop.
pub struct FrameNodeGuard<'a> {
    hub_id: u64,
    slot_idx: usize,
    pushed: bool,
    _marker: std::marker::PhantomData<&'a DevToolsHub>,
}

impl FrameNodeGuard<'_> {
    #[inline]
    const fn noop() -> Self {
        Self {
            hub_id: 0,
            slot_idx: 0,
            pushed: false,
            _marker: std::marker::PhantomData,
        }
    }
}

impl Drop for FrameNodeGuard<'_> {
    fn drop(&mut self) {
        if self.pushed {
            live_nodes::tls_pop_node_scope(self.hub_id, self.slot_idx);
        }
    }
}

struct CodeMapStore {
    codemap: Option<Arc<CodeMap>>,
    status: CodeMapStatus,
}

struct Subscriber {
    #[cfg(not(target_arch = "wasm32"))]
    id: u64,
    tx: flume::Sender<()>,
}

/// Shared DevTools hub bridging the running native app with JSON-RPC IPC inspection clients.
pub struct DevToolsHub {
    self_ref: std::sync::Weak<DevToolsHub>,
    instance_id: u64,
    build_id: u64,
    codemap: RwLock<CodeMapStore>,
    state: RwLock<HubState>,
    recorder: Mutex<RecorderStore>,
    frame_encoder: FrameEncoderQueue,
    live_nodes: Mutex<LiveNodesStore>,
    live_nodes_locks: AtomicU64,
    frame_sync: Condvar,
    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    frame_notify: Notify,
    frame_timings: Mutex<FrameTimings>,
    created_at: Instant,
    allowed_export_dir: Mutex<Option<PathBuf>>,
    active: AtomicBool,
    chart_debug_registered: Mutex<bool>,
    server_count: AtomicUsize,
    inspector_open_count: AtomicUsize,
    inspection_forced: AtomicBool,
    redact_sensitive: AtomicBool,
    focused_input_masked: AtomicBool,
    state_debug_consumers: AtomicUsize,
    exports: ExportCoordinator,
    recording_active: AtomicBool,
    overlay_active: AtomicBool,
    has_visual_state: AtomicBool,
    visual_generation: AtomicU64,
    recording_session_id: AtomicU64,
    commands: CommandDispatcher,
    focused_window: Mutex<Option<String>>,
    live_pollers: AtomicUsize,
    poller_wakers: Mutex<Vec<flume::Sender<()>>>,
    has_poller_wakers: AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    recording_ticker_active: AtomicBool,
    screenshots: ScreenshotStore,
    #[cfg(not(target_arch = "wasm32"))]
    next_sub_id: AtomicU64,
    live_subscriber_count: AtomicUsize,
    subscribers: Mutex<Vec<Subscriber>>,
}

impl DevToolsHub {
    /// Creates a lightweight DevTools hub identified by a deterministic 64-bit `build_id`
    /// with zero embedded manifest JSON. Starts dormant (`is_active() == false`) until an IPC
    /// server, poller, recorder, overlay, or visual override activates it.
    pub fn with_build_id(
        engine: impl Into<String>,
        app_title: impl Into<String>,
        build_id: u64,
    ) -> Arc<Self> {
        Self::new_inner(
            engine,
            app_title,
            build_id,
            serde_json::Value::Object(serde_json::Map::new()),
        )
    }

    /// Creates a DevTools hub with an optional inline manifest JSON (used in unit/BDD tests).
    pub fn new(
        engine: impl Into<String>,
        app_title: impl Into<String>,
        manifest_json: &str,
    ) -> Arc<Self> {
        let manifest = serde_json::from_str(manifest_json)
            .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
        Self::new_inner(engine, app_title, 0, manifest)
    }

    fn new_inner(
        engine: impl Into<String>,
        app_title: impl Into<String>,
        build_id: u64,
        manifest: serde_json::Value,
    ) -> Arc<Self> {
        let instance_id = NEXT_HUB_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let initial_router = RouterSnapshot::initial_root();
        let initial_route = initial_router.current_url.clone();

        Arc::new_cyclic(|weak| Self {
            self_ref: weak.clone(),
            instance_id,
            build_id,
            codemap: RwLock::new(CodeMapStore {
                codemap: None,
                status: CodeMapStatus::None,
            }),
            state: RwLock::new(HubState {
                engine: engine.into(),
                app_title: app_title.into(),
                manifest,
                router: initial_router,
                theme: ThemeSnapshot::default(),
                page_state_debug: String::new(),
                layouts_state_debug: String::new(),
                slots_state_debug: String::new(),
                lazy_state_provider: None,
                lazy_state_generation: 0,
                lazy_state_evaluated_gen: 0,
                actions: VecDeque::new(),
                next_action_seq: 1,
                total_actions: 0,
                total_duration_us: 0,
                max_duration_us: 0,
                style_overrides: BTreeMap::new(),
                style_overrides_by_uid: HashMap::new(),
                style_override_order: VecDeque::new(),
                selected_node: None,
                selected_uid: None,
                hovered_node: None,
                hovered_uid: None,
                layout_explain: false,
            }),
            recorder: Mutex::new(RecorderStore::new(initial_route)),
            frame_encoder: FrameEncoderQueue::new(),
            live_nodes: Mutex::new(LiveNodesStore::default()),
            live_nodes_locks: AtomicU64::new(0),
            frame_sync: Condvar::new(),
            #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
            frame_notify: Notify::new(),
            frame_timings: Mutex::new(FrameTimings::default()),
            created_at: Instant::now(),
            allowed_export_dir: Mutex::new(None),
            active: AtomicBool::new(false),
            chart_debug_registered: Mutex::new(false),
            server_count: AtomicUsize::new(0),
            inspector_open_count: AtomicUsize::new(0),
            inspection_forced: AtomicBool::new(false),
            redact_sensitive: AtomicBool::new(false),
            focused_input_masked: AtomicBool::new(false),
            state_debug_consumers: AtomicUsize::new(0),
            exports: ExportCoordinator::default(),
            recording_active: AtomicBool::new(false),
            overlay_active: AtomicBool::new(false),
            has_visual_state: AtomicBool::new(false),
            visual_generation: AtomicU64::new(0),
            recording_session_id: AtomicU64::new(0),
            commands: CommandDispatcher::new(),
            focused_window: Mutex::new(None),
            live_pollers: AtomicUsize::new(0),
            poller_wakers: Mutex::new(Vec::new()),
            has_poller_wakers: AtomicBool::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            recording_ticker_active: AtomicBool::new(false),
            screenshots: ScreenshotStore::new(),
            #[cfg(not(target_arch = "wasm32"))]
            next_sub_id: AtomicU64::new(1),
            live_subscriber_count: AtomicUsize::new(0),
            subscribers: Mutex::new(Vec::new()),
        })
    }

    /// Returns the shared bounded [`ExportCoordinator`] enforcing serialized export concurrency.
    #[inline]
    pub fn export_coordinator(&self) -> &ExportCoordinator {
        &self.exports
    }

    /// Returns a cloned [`Arc<DevToolsHub>`] pointing to `self`.
    pub fn upgrade_arc(&self) -> Option<Arc<Self>> {
        self.self_ref.upgrade()
    }

    /// Returns the deterministic 64-bit build ID embedded in the application binary.
    #[inline]
    pub fn build_id(&self) -> u64 {
        self.build_id
    }

    /// Returns the canonical 16-char lowercase hex string for [`Self::build_id`].
    pub fn build_id_hex(&self) -> String {
        format_build_id_hex(self.build_id)
    }

    /// Single-atomic-load frame-entry gate controlling dormant vs active UI instrumentation.
    #[inline(always)]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    /// Explicitly toggles active geometry/bounds inspection (useful in unit tests without an IPC server).
    pub fn set_inspection_active(&self, enabled: bool) {
        self.inspection_forced.store(enabled, Ordering::Release);
        self.refresh_active_flag();
    }

    fn refresh_active_flag(&self) {
        let mut registered = lock_or_recover(&self.chart_debug_registered);
        // Attached pollers intentionally do NOT activate tracking: a dormant poller loop must never
        // force per-frame instrumentation. Only real consumers (IPC server, recorder, overlay,
        // visual overrides, an open in-app inspector, or explicit forcing) activate the hub.
        let active = self.server_count.load(Ordering::Acquire) > 0
            || self.recording_active.load(Ordering::Acquire)
            || self.overlay_active.load(Ordering::Acquire)
            || self.has_visual_state.load(Ordering::Acquire)
            || self.inspector_open_count.load(Ordering::Acquire) > 0
            || self.inspection_forced.load(Ordering::Acquire);
        self.active.store(active, Ordering::Release);
        if active && !*registered {
            *registered = true;
            chart_debug::increment_active_chart_debug();
        } else if !active && *registered {
            *registered = false;
            chart_debug::decrement_active_chart_debug();
        }
    }

    /// Marks an in-app inspector as open; tracking stays active until the guard is dropped.
    pub fn register_inspector_active(self: &Arc<Self>) -> InspectorActiveGuard {
        self.inspector_open_count.fetch_add(1, Ordering::AcqRel);
        self.refresh_active_flag();
        InspectorActiveGuard {
            hub: Arc::clone(self),
        }
    }

    /// Returns `true` while at least one [`InspectorActiveGuard`] is alive.
    #[inline]
    pub fn is_inspector_open(&self) -> bool {
        self.inspector_open_count.load(Ordering::Acquire) > 0
    }

    /// Returns `true` when RPC responses must redact page state, router query/hash values, and
    /// typed key labels (release `read_only` mode unless `DRAKI_DEVTOOLS_EXPOSE_STATE` is set).
    #[inline]
    pub fn redact_sensitive(&self) -> bool {
        self.redact_sensitive.load(Ordering::Acquire)
    }

    /// Enables or disables PII/secret redaction for RPC responses.
    pub fn set_redact_sensitive(&self, enabled: bool) {
        self.redact_sensitive.store(enabled, Ordering::Release);
    }

    /// Marks whether the currently focused UI input is a masked/password field (`<Input secure>`).
    ///
    /// While `true`, recorder key-HUD badges and `.draki-trace.json` keyboard/text events redact
    /// typed payloads to [`crate::recorder::REDACTED_SECRET_INPUT`] (`"••••"`).
    #[inline]
    pub fn set_focused_input_masked(&self, masked: bool) {
        self.focused_input_masked.store(masked, Ordering::Release);
    }

    /// Returns `true` when the focused UI input is marked as a masked/password field.
    #[inline]
    pub fn is_focused_input_masked(&self) -> bool {
        self.focused_input_masked.load(Ordering::Acquire)
    }

    /// Returns `true` when at least one active consumer (`StateApi.snapshot`, `StateApi.windows`,
    /// `StateApi.watch_snapshots`, or an explicit [`StateDebugConsumerGuard`]) is reading
    /// `{:#?}` state-debug strings.
    #[inline]
    pub fn has_state_debug_consumers(&self) -> bool {
        self.state_debug_consumers.load(Ordering::Acquire) > 0
    }

    /// Registers an active consumer of state-debug strings; dropping the guard decrements the count.
    pub fn register_state_debug_consumer(self: &Arc<Self>) -> StateDebugConsumerGuard {
        self.state_debug_consumers.fetch_add(1, Ordering::AcqRel);
        StateDebugConsumerGuard {
            hub: Arc::clone(self),
        }
    }

    /// Subscribes an event-driven UI poller wakeup channel (`0 Hz` when idle).
    pub fn subscribe_poller_wake(&self) -> PollerWakeSubscription {
        let (tx, rx) = flume::bounded(1);
        {
            let mut wakers = lock_or_recover(&self.poller_wakers);
            wakers.retain(|w| !w.is_disconnected());
            wakers.push(tx);
            self.has_poller_wakers.store(true, Ordering::Release);
        }
        if self.has_pending_commands() || self.has_pending_screenshot_requests() {
            self.notify_pollers();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.is_recording() {
            self.ensure_recording_poller_ticker();
        }
        PollerWakeSubscription { rx }
    }

    /// Wakes all subscribed event-driven UI pollers non-blockingly.
    pub fn notify_pollers(&self) {
        if !self.has_poller_wakers.load(Ordering::Acquire) {
            return;
        }
        let mut wakers = lock_or_recover(&self.poller_wakers);
        wakers.retain(|tx| match tx.try_send(()) {
            Ok(()) | Err(flume::TrySendError::Full(())) => true,
            Err(flume::TrySendError::Disconnected(())) => false,
        });
        self.has_poller_wakers
            .store(!wakers.is_empty(), Ordering::Release);
    }

    /// Lazily spawns a background frame-pacing ticker while recording is active and at least one
    /// event-driven UI poller subscription is attached.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn ensure_recording_poller_ticker(&self) {
        if !self.is_recording() || !self.has_poller_wakers.load(Ordering::Acquire) {
            return;
        }
        if self
            .recording_ticker_active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let hub_weak = self.self_ref.clone();
        let spawned = std::thread::Builder::new()
            .name("draki-devtools-rec-pace".to_string())
            .spawn(move || {
                loop {
                    let interval_ms = match hub_weak.upgrade() {
                        Some(hub)
                            if hub.is_recording()
                                && hub.has_poller_wakers.load(Ordering::Acquire) =>
                        {
                            let fps = hub.recorder_fps().clamp(1, 60);
                            (1000 / u64::from(fps)).max(16)
                        }
                        Some(hub) => {
                            hub.recording_ticker_active.store(false, Ordering::Release);
                            break;
                        }
                        None => break,
                    };
                    std::thread::sleep(Duration::from_millis(interval_ms));
                    match hub_weak.upgrade() {
                        Some(hub)
                            if hub.is_recording()
                                && hub.has_poller_wakers.load(Ordering::Acquire) =>
                        {
                            hub.notify_pollers();
                        }
                        Some(hub) => {
                            hub.recording_ticker_active.store(false, Ordering::Release);
                            break;
                        }
                        None => break,
                    }
                }
            });
        if spawned.is_err() {
            self.recording_ticker_active.store(false, Ordering::Release);
        }
    }

    /// No-op recording poller ticker stub on `wasm32` (browser animation frames drive capture).
    #[cfg(target_arch = "wasm32")]
    pub fn ensure_recording_poller_ticker(&self) {}

    /// Wakes both synchronous (`Condvar`) and asynchronous (`Notify`) frame waiters.
    fn notify_frame_waiters(&self) {
        self.frame_sync.notify_all();
        #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
        self.frame_notify.notify_waiters();
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    pub(crate) fn wake_frame_waiters(&self) {
        self.notify_frame_waiters();
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    pub(crate) fn frame_notify(&self) -> &Notify {
        &self.frame_notify
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    pub(crate) fn register_active_server(self: &Arc<Self>) -> ActiveServerGuard {
        self.server_count.fetch_add(1, Ordering::AcqRel);
        self.refresh_active_flag();
        ActiveServerGuard {
            hub: Arc::clone(self),
        }
    }

    fn read_codemap(&self) -> RwLockReadGuard<'_, CodeMapStore> {
        read_or_recover(&self.codemap)
    }

    fn write_codemap(&self) -> RwLockWriteGuard<'_, CodeMapStore> {
        write_or_recover(&self.codemap)
    }

    /// Returns the loaded sidecar [`CodeMap`], if verified and attached.
    pub fn codemap(&self) -> Option<Arc<CodeMap>> {
        self.read_codemap().codemap.clone()
    }

    /// Returns the current [`CodeMapStatus`].
    pub fn codemap_status(&self) -> CodeMapStatus {
        self.read_codemap().status.clone()
    }

    /// Attaches an already-parsed [`CodeMap`], verifying `build_id` matches when `self.build_id != 0`.
    pub fn attach_codemap(&self, codemap: CodeMap) -> Result<Arc<CodeMap>, CodeMapError> {
        if let Err(err) = codemap.verify_build_id(self.build_id) {
            if let CodeMapError::BuildIdMismatch { expected, actual } = &err {
                let mut store = self.write_codemap();
                store.codemap = None;
                store.status = CodeMapStatus::BuildIdMismatch {
                    expected: *expected,
                    actual: *actual,
                };
            }
            return Err(err);
        }
        let arc = Arc::new(codemap);
        {
            let mut store = self.write_codemap();
            store.codemap = Some(Arc::clone(&arc));
            store.status = CodeMapStatus::Loaded;
        }
        self.rebuild_uid_visual_indexes();
        self.bump_visual_generation();
        self.notify_subscribers();
        Ok(arc)
    }

    /// Validates, loads, and verifies a sidecar `<app>.draki-codemap.json` file from `path`.
    ///
    /// On failure (path error, I/O, JSON parse, or `build_id` mismatch), records the diagnostic
    /// status on the hub so `StateApi.inspect()` can either degrade gracefully or fail in strict mode.
    pub fn load_codemap_from_path(&self, path: &Path) -> Result<Arc<CodeMap>, CodeMapError> {
        match CodeMap::load_from_path(path, Some(self.build_id)) {
            Ok(cm) => {
                let arc = Arc::new(cm);
                {
                    let mut store = self.write_codemap();
                    store.codemap = Some(Arc::clone(&arc));
                    store.status = CodeMapStatus::Loaded;
                }
                self.rebuild_uid_visual_indexes();
                self.bump_visual_generation();
                self.notify_subscribers();
                Ok(arc)
            }
            Err(err) => {
                {
                    let mut store = self.write_codemap();
                    store.codemap = None;
                    store.status = match &err {
                        CodeMapError::BuildIdMismatch { expected, actual } => {
                            CodeMapStatus::BuildIdMismatch {
                                expected: *expected,
                                actual: *actual,
                            }
                        }
                        other => CodeMapStatus::Error(other.to_string()),
                    };
                }
                self.notify_subscribers();
                Err(err)
            }
        }
    }

    /// Loads `DRAKI_CODEMAP` from the process environment if set and non-empty.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_codemap_from_env(&self) -> Option<Result<Arc<CodeMap>, CodeMapError>> {
        self.load_codemap_from_lookup(|key| std::env::var(key).ok())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn load_codemap_from_lookup(
        &self,
        get: impl Fn(&str) -> Option<String>,
    ) -> Option<Result<Arc<CodeMap>, CodeMapError>> {
        let raw = get("DRAKI_CODEMAP")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())?;
        let path = PathBuf::from(&raw);
        let res = self.load_codemap_from_path(&path);
        match &res {
            Ok(cm) => eprintln!(
                "[draki-devtools] Loaded CodeMap {} (build_id={})",
                path.display(),
                cm.build_id_hex()
            ),
            Err(err) => eprintln!(
                "[draki-devtools] Failed to load DRAKI_CODEMAP {}: {err}",
                path.display()
            ),
        }
        Some(res)
    }

    fn resolve_target_uid(&self, raw_id: &str) -> Option<u32> {
        if let Some(uid) = parse_uid_from_node_id(raw_id) {
            return Some(uid);
        }
        let cm = self.codemap()?;
        cm.uid_for_id(raw_id).or_else(|| cm.uid_for_test_id(raw_id))
    }

    fn rebuild_uid_visual_indexes(&self) {
        let cm = self.codemap();
        let mut state = self.write_state();
        state.style_overrides_by_uid.clear();
        let resolve = |key: &str| -> Option<u32> {
            parse_uid_from_node_id(key).or_else(|| {
                cm.as_ref()
                    .and_then(|map| map.uid_for_id(key).or_else(|| map.uid_for_test_id(key)))
            })
        };
        let entries: Vec<(u32, StyleOverride)> = state
            .style_overrides
            .iter()
            .filter_map(|(k, v)| resolve(k).map(|uid| (uid, v.clone())))
            .collect();
        for (uid, ov) in entries {
            state.style_overrides_by_uid.insert(uid, ov);
        }
        let resolved_order: VecDeque<(String, Option<u32>)> = state
            .style_override_order
            .iter()
            .map(|(key, _)| (key.clone(), resolve(key)))
            .collect();
        state.style_override_order = resolved_order;
        state.selected_uid = state.selected_node.as_deref().and_then(resolve);
        state.hovered_uid = state.hovered_node.as_deref().and_then(resolve);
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
        *lock_or_recover(&self.allowed_export_dir) = Some(dir.into());
    }

    /// Returns the effective confinement directory for trace/video exports.
    pub fn allowed_export_dir(&self) -> PathBuf {
        let explicit = lock_or_recover(&self.allowed_export_dir).clone();
        explicit
            .or_else(|| self.lock_recorder().output_dir())
            .unwrap_or_else(Self::default_export_dir)
    }

    fn read_state(&self) -> RwLockReadGuard<'_, HubState> {
        read_or_recover(&self.state)
    }

    fn write_state(&self) -> RwLockWriteGuard<'_, HubState> {
        write_or_recover(&self.state)
    }

    fn lock_recorder(&self) -> MutexGuard<'_, RecorderStore> {
        lock_or_recover(&self.recorder)
    }

    fn lock_live_nodes(&self) -> MutexGuard<'_, LiveNodesStore> {
        self.live_nodes_locks.fetch_add(1, Ordering::Relaxed);
        lock_or_recover(&self.live_nodes)
    }

    /// Total acquisitions of the live-nodes store mutex on this hub (used by perf budget tests).
    #[inline]
    pub fn live_nodes_lock_count(&self) -> u64 {
        self.live_nodes_locks.load(Ordering::Relaxed)
    }

    fn lock_focused_window(&self) -> MutexGuard<'_, Option<String>> {
        lock_or_recover(&self.focused_window)
    }

    fn lock_frame_timings(&self) -> MutexGuard<'_, FrameTimings> {
        lock_or_recover(&self.frame_timings)
    }

    /// Registers an active window poller loop; dropping the returned guard decrements the count.
    pub fn register_live_poller(self: &Arc<Self>) -> LivePollerGuard {
        self.live_pollers.fetch_add(1, Ordering::AcqRel);
        self.refresh_active_flag();
        LivePollerGuard {
            hub: Arc::downgrade(self),
        }
    }

    /// Returns `true` when at least one live window poller is attached.
    #[inline]
    pub fn has_live_poller(&self) -> bool {
        self.live_pollers.load(Ordering::Acquire) > 0
    }

    /// Returns the monotonically increasing committed live-nodes frame sequence number.
    pub fn frame_seq(&self) -> u64 {
        self.lock_live_nodes().frame_seq
    }

    pub fn begin_frame_nodes(&self, viewport_width: f32, viewport_height: f32) {
        self.begin_frame_nodes_for(PRIMARY_WINDOW_LABEL, viewport_width, viewport_height);
    }

    /// Starts a frame for `window_label` in the thread-local [`FrameStagingBuffer`] with zero
    /// mutex locks and zero heap allocations on steady-state frames.
    pub fn begin_frame_nodes_for(
        &self,
        window_label: &str,
        viewport_width: f32,
        viewport_height: f32,
    ) {
        live_nodes::tls_begin_frame(
            self.instance_id,
            window_label,
            viewport_width,
            viewport_height,
        );
    }

    /// Stages a rendered node in the thread-local [`FrameStagingBuffer`] and pushes it onto the
    /// thread-local parent stack with zero mutex locks and zero `window_label` clones.
    #[inline]
    pub fn push_staged_node(&self, node: StagedNodeBounds) -> FrameNodeGuard<'_> {
        self.push_staged_node_for_window(None, node)
    }

    fn push_staged_node_for_window(
        &self,
        explicit_window: Option<&str>,
        node: StagedNodeBounds,
    ) -> FrameNodeGuard<'_> {
        if !node.x.is_finite()
            || !node.y.is_finite()
            || !node.width.is_finite()
            || !node.height.is_finite()
        {
            return FrameNodeGuard::noop();
        }
        match live_nodes::tls_push_node(
            self.instance_id,
            explicit_window,
            node,
            MAX_LIVE_NODES_PER_WINDOW,
        ) {
            Some(slot_idx) => FrameNodeGuard {
                hub_id: self.instance_id,
                slot_idx,
                pushed: true,
                _marker: std::marker::PhantomData,
            },
            None => FrameNodeGuard::noop(),
        }
    }

    /// Stages a leaf rendered node in the thread-local [`FrameStagingBuffer`] without pushing onto
    /// the parent stack (zero mutex locks, zero `window_label` clones).
    #[inline]
    pub fn record_staged_node(&self, node: StagedNodeBounds) {
        self.record_staged_node_for_window(None, node);
    }

    fn record_staged_node_for_window(&self, explicit_window: Option<&str>, node: StagedNodeBounds) {
        if !node.x.is_finite()
            || !node.y.is_finite()
            || !node.width.is_finite()
            || !node.height.is_finite()
        {
            return;
        }
        live_nodes::tls_record_node(
            self.instance_id,
            explicit_window,
            node,
            MAX_LIVE_NODES_PER_WINDOW,
        );
    }

    /// Records a rendered node in the current frame and pushes it onto the staging parent stack.
    ///
    /// Dropping the returned [`FrameNodeGuard`] pops this node from the parent stack (even on panic),
    /// capturing the exact runtime parent-child hierarchy across both Iced and GPUI.
    pub fn push_node_bounds(&self, node: LiveNodeBounds) -> FrameNodeGuard<'_> {
        if !node.x.is_finite()
            || !node.y.is_finite()
            || !node.width.is_finite()
            || !node.height.is_finite()
        {
            return FrameNodeGuard::noop();
        }
        let (raw_win, staged) = StagedNodeBounds::from_live_node_bounds(node);
        let explicit_win =
            (!raw_win.trim().is_empty()).then(|| normalize_window_label_str(&raw_win));
        self.push_staged_node_for_window(explicit_win, staged)
    }

    pub fn record_node_bounds(&self, node: LiveNodeBounds) {
        if !node.x.is_finite()
            || !node.y.is_finite()
            || !node.width.is_finite()
            || !node.height.is_finite()
        {
            return;
        }
        let (raw_win, staged) = StagedNodeBounds::from_live_node_bounds(node);
        let explicit_win =
            (!raw_win.trim().is_empty()).then(|| normalize_window_label_str(&raw_win));
        self.record_staged_node_for_window(explicit_win, staged);
    }

    pub fn commit_frame_nodes(&self) {
        {
            let mut store = self.lock_live_nodes();
            live_nodes::tls_commit_into_store(self.instance_id, None, &mut store);
        }
        self.notify_frame_waiters();
    }

    /// Commits only `window_label`'s thread-local staged nodes into the merged `/api/nodes`
    /// snapshot while acquiring `lock_live_nodes()` **once** and preserving `Vec` capacity.
    pub fn commit_frame_nodes_for(&self, window_label: &str) {
        let label = normalize_window_label_str(window_label);
        {
            let mut store = self.lock_live_nodes();
            live_nodes::tls_commit_into_store(self.instance_id, Some(label), &mut store);
        }
        self.notify_frame_waiters();
    }

    /// Drops committed nodes, window metadata, and cached screenshots for a closed window
    /// while leaving every other window intact.
    pub fn clear_window_nodes(&self, window_label: &str) {
        let label = normalize_window_label(window_label);
        let removed = {
            let mut store = self.lock_live_nodes();
            if store.windows.remove(&label).is_some() {
                store.mark_dirty();
                true
            } else {
                false
            }
        };
        self.screenshots.remove_window_png(&label);
        {
            let mut focused = self.lock_focused_window();
            if focused.as_deref() == Some(label.as_str()) {
                *focused = None;
            }
        }
        if removed {
            self.notify_frame_waiters();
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
        entry.lazy_page_debug = None;
        if viewport.0 > 0.0 || viewport.1 > 0.0 {
            entry.viewport = viewport;
        }
    }

    /// Updates live window metadata while deferring `{:#?}` page-state debug formatting until
    /// [`Self::live_windows`] is actually read (capped to [`MAX_LAZY_STATE_DEBUG_BYTES`]).
    pub fn upsert_window_info_lazy<F>(&self, mut info: LiveWindowInfo, page_debug_provider: F)
    where
        F: Fn() -> String + Send + Sync + 'static,
    {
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
        entry.lazy_page_generation = entry.lazy_page_generation.wrapping_add(1);
        if entry.lazy_page_generation == entry.lazy_page_evaluated_gen {
            entry.lazy_page_generation = entry.lazy_page_generation.wrapping_add(1);
        }
        entry.lazy_page_debug = Some(Arc::new(page_debug_provider));
        if viewport.0 > 0.0 || viewport.1 > 0.0 {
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
        let pending_evals: Vec<(String, u64, LazyWindowDebugProvider)> = {
            let store = self.lock_live_nodes();
            store
                .windows
                .iter()
                .filter_map(|(label, entry)| {
                    if !entry.participating && !entry.meta_registered {
                        return None;
                    }
                    let provider = entry.lazy_page_debug.as_ref()?;
                    if entry.lazy_page_evaluated_gen == entry.lazy_page_generation {
                        return None;
                    }
                    Some((
                        label.clone(),
                        entry.lazy_page_generation,
                        Arc::clone(provider),
                    ))
                })
                .collect()
        };
        if !pending_evals.is_empty() {
            let evaluated: Vec<(String, u64, String)> = pending_evals
                .into_iter()
                .map(|(label, gen_id, provider)| (label, gen_id, cap_lazy_state_debug(provider())))
                .collect();
            let mut store = self.lock_live_nodes();
            for (label, gen_id, formatted) in evaluated {
                if let Some(entry) = store.windows.get_mut(&label)
                    && entry.lazy_page_debug.is_some()
                    && entry.lazy_page_generation == gen_id
                {
                    entry.page_state_debug = formatted;
                    entry.lazy_page_evaluated_gen = gen_id;
                }
            }
        }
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

    /// Looks up live committed node bounds by `test_id` (falling back to exact `node_id` or `uid`).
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
        let target_uid = self.resolve_target_uid(needle);
        let codemap = self.codemap();
        let focused = self.focused_window_label();
        let store = self.lock_live_nodes();

        if let Some(explicit) = nonempty_label(window_label) {
            let entry = store.windows.get(&explicit)?;
            return entry
                .participating
                .then(|| {
                    select_staged_node_by_id(&entry.committed_nodes, needle, target_uid).map(|n| {
                        enrich_live_node(n.to_live_node_bounds(&explicit), codemap.as_deref())
                    })
                })
                .flatten();
        }

        if let Some(ref focused_label) = focused
            && let Some(entry) = store.windows.get(focused_label)
            && entry.participating
            && let Some(node) = select_staged_node_by_id(&entry.committed_nodes, needle, target_uid)
        {
            return Some(enrich_live_node(
                node.to_live_node_bounds(focused_label),
                codemap.as_deref(),
            ));
        }

        let mut best: Option<(u64, &str, &StagedNodeBounds)> = None;
        for (win_label, entry) in &store.windows {
            if !entry.participating {
                continue;
            }
            if let Some(node) = select_staged_node_by_id(&entry.committed_nodes, needle, target_uid)
            {
                let replace = best
                    .as_ref()
                    .is_none_or(|(seq, _, _)| entry.commit_seq >= *seq);
                if replace {
                    best = Some((entry.commit_seq, win_label.as_str(), node));
                }
            }
        }
        best.map(|(_, win_label, node)| {
            enrich_live_node(node.to_live_node_bounds(win_label), codemap.as_deref())
        })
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
        self.screenshots.set_window_png(label, png_bytes);
    }

    /// Registers a fallback screenshot capture handler (used by Linux `XcapBackend` or tests).
    pub fn set_screenshot_handler(&self, handler: ScreenshotHandler) {
        self.screenshots.set_handler(handler);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn screenshot_handler(&self) -> Option<ScreenshotHandler> {
        self.screenshots.handler()
    }

    /// Returns `true` when at least one HTTP client is waiting on an on-demand screenshot.
    ///
    /// Dormant ticks resolve via a single atomic load without acquiring any mutex.
    pub fn has_pending_screenshot_requests(&self) -> bool {
        self.screenshots.has_pending_requests()
    }

    /// Drains on-demand screenshot requests targeting `window_label`.
    pub fn drain_screenshot_requests_for_window(
        &self,
        window_label: &str,
    ) -> Vec<PendingScreenshotRequest> {
        let label = normalize_window_label(window_label);
        self.screenshots.drain_for_window(&label)
    }

    /// Resolves the screenshot target and, when a live poller can service it, enqueues an
    /// on-demand request returning its reply receiver.
    #[cfg(not(target_arch = "wasm32"))]
    fn begin_screenshot_request(
        &self,
        window_label: Option<&str>,
    ) -> Result<ScreenshotPlan, ScreenshotRequestError> {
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
        let has_cached = self.screenshots.contains_window_png(&target);

        if explicit.is_some() && self.has_live_poller() && !window_known && !has_cached {
            return Err(ScreenshotRequestError::WindowNotFound(format!(
                "window `{target}` is not registered"
            )));
        }

        let reply_rx = if self.has_live_poller() && (window_known || explicit.is_none()) {
            let rx = self.screenshots.enqueue_request(target.clone());
            self.notify_pollers();
            Some(rx)
        } else {
            None
        };

        Ok(ScreenshotPlan {
            explicit: explicit.is_some(),
            target,
            window_known,
            reply_rx,
        })
    }

    /// Resolves cached/recorded fallbacks after the live capture path failed (no handler call).
    #[cfg(not(target_arch = "wasm32"))]
    fn finish_screenshot_fallback(
        &self,
        plan: &ScreenshotPlan,
    ) -> Result<Vec<u8>, ScreenshotRequestError> {
        self.flush_pending_recorder_frames();
        let target = &plan.target;
        if let Some(png) = self.screenshots.get_window_png(target) {
            return Ok(png);
        }

        if !plan.explicit {
            if let Some(png) = self.screenshots.first_window_png() {
                return Ok(png);
            }
            if let Some(b64) = self.lock_recorder().latest_frame_png_base64()
                && let Ok(png) = BASE64_STANDARD.decode(b64)
                && !png.is_empty()
            {
                return Ok(png);
            }
        }

        if plan.explicit && !plan.window_known {
            Err(ScreenshotRequestError::WindowNotFound(format!(
                "window `{target}` is not registered"
            )))
        } else {
            Err(ScreenshotRequestError::Unavailable(format!(
                "no screenshot available for window `{target}`"
            )))
        }
    }

    /// Requests a live PNG screenshot for `window_label` (or focused/primary window when `None`).
    ///
    /// Blocks the calling thread for up to `timeout`; async callers should prefer
    /// [`Self::request_screenshot_async`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn request_screenshot(
        &self,
        window_label: Option<&str>,
        timeout: Duration,
    ) -> Result<Vec<u8>, ScreenshotRequestError> {
        let mut plan = self.begin_screenshot_request(window_label)?;
        if let Some(reply_rx) = plan.reply_rx.take()
            && let Ok(Ok(png)) = reply_rx.recv_timeout(timeout)
            && !png.is_empty()
        {
            self.set_window_screenshot_png(&plan.target, png.clone());
            return Ok(png);
        }

        if let Some(handler) = self.screenshot_handler()
            && let Ok(png) = handler(&plan.target)
            && !png.is_empty()
        {
            self.set_window_screenshot_png(&plan.target, png.clone());
            return Ok(png);
        }

        self.finish_screenshot_fallback(&plan)
    }

    /// Async variant of [`Self::request_screenshot`] that awaits the UI poller's reply without
    /// parking any OS thread (`recv_async` + `tokio::time::timeout`). A registered fallback
    /// capture handler (which may perform blocking OS capture) runs on the blocking pool.
    ///
    /// Must be awaited inside a Tokio runtime with the time driver enabled.
    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    pub async fn request_screenshot_async(
        &self,
        window_label: Option<&str>,
        timeout: Duration,
    ) -> Result<Vec<u8>, ScreenshotRequestError> {
        let mut plan = self.begin_screenshot_request(window_label)?;
        if let Some(reply_rx) = plan.reply_rx.take()
            && let Ok(Ok(Ok(png))) = tokio::time::timeout(timeout, reply_rx.recv_async()).await
            && !png.is_empty()
        {
            self.set_window_screenshot_png(&plan.target, png.clone());
            return Ok(png);
        }

        if let Some(handler) = self.screenshot_handler() {
            let target = plan.target.clone();
            if let Ok(Ok(png)) = tokio::task::spawn_blocking(move || handler(&target)).await
                && !png.is_empty()
            {
                self.set_window_screenshot_png(&plan.target, png.clone());
                return Ok(png);
            }
        }

        self.finish_screenshot_fallback(&plan)
    }

    fn finalize_live_nodes(&self, snap: &mut LiveNodesSnapshot, codemap: Option<&CodeMap>) {
        snap.build_id = self.build_id;
        snap.build_id_hex = format_build_id_hex(self.build_id);
        if codemap.is_some() {
            snap.nodes = std::mem::take(&mut snap.nodes)
                .into_iter()
                .map(|node| enrich_live_node(node, codemap))
                .collect();
        } else {
            for node in &mut snap.nodes {
                if node.node_id.is_empty() && node.uid != 0 {
                    node.node_id = format_fallback_node_id(node.uid, node.loop_key.as_deref());
                }
            }
        }
    }

    /// Returns the merged live-node snapshot across all participating windows.
    ///
    /// The merged snapshot is rebuilt lazily only when a window committed or closed since the last
    /// read, so painting frames never clones node strings when nobody is inspecting.
    pub fn live_nodes(&self) -> LiveNodesSnapshot {
        let codemap = self.codemap();
        let mut snap = {
            let mut store = self.lock_live_nodes();
            if store.cached_frame_seq != Some(store.frame_seq) {
                store.rebuild_cache();
            }
            store.cached.clone()
        };
        self.finalize_live_nodes(&mut snap, codemap.as_deref());
        snap
    }

    /// Returns the live-node snapshot across all participating windows (`None` or blank) or
    /// filtered to `window_label` with that window's viewport and `frame_seq`.
    pub fn live_nodes_for(&self, window_label: Option<&str>) -> LiveNodesSnapshot {
        let Some(label) = nonempty_label(window_label) else {
            return self.live_nodes();
        };
        let codemap = self.codemap();
        let mut snap = {
            let store = self.lock_live_nodes();
            match store.windows.get(&label) {
                Some(entry) if entry.participating => LiveNodesSnapshot {
                    build_id: self.build_id,
                    build_id_hex: String::new(),
                    frame_seq: entry.frame_seq,
                    viewport_width: entry.viewport.0,
                    viewport_height: entry.viewport.1,
                    nodes: entry
                        .committed_nodes
                        .iter()
                        .map(|n| n.to_live_node_bounds(&label))
                        .collect(),
                },
                Some(entry) => LiveNodesSnapshot {
                    build_id: self.build_id,
                    build_id_hex: String::new(),
                    frame_seq: entry.frame_seq,
                    viewport_width: entry.viewport.0,
                    viewport_height: entry.viewport.1,
                    nodes: Vec::new(),
                },
                None => LiveNodesSnapshot::default(),
            }
        };
        self.finalize_live_nodes(&mut snap, codemap.as_deref());
        snap
    }

    #[cfg(test)]
    pub(crate) fn live_nodes_cache_rebuilds(&self) -> u64 {
        self.lock_live_nodes().cache_rebuilds
    }

    /// Assembles a hierarchical [`InspectSnapshot`] (raw or CodeMap-symbolized) with cross-engine
    /// layout anomaly flags (`clipped`, `overflow_x`, `overflow_y`, `zero_size`).
    ///
    /// When `strict` is `true`, surfaces CodeMap load errors or `build_id` mismatches as
    /// [`InspectError`]; when `false`, degrades gracefully to raw nodes with `codemap_status` and
    /// `codemap_error` populated.
    pub fn inspect(
        &self,
        window_label: Option<&str>,
        strict: bool,
    ) -> Result<InspectSnapshot, InspectError> {
        let (codemap, status) = {
            let store = self.read_codemap();
            (store.codemap.clone(), store.status.clone())
        };
        if strict {
            match &status {
                CodeMapStatus::BuildIdMismatch { .. } => {
                    return Err(InspectError::CodeMapMismatch(
                        status
                            .error_message()
                            .unwrap_or_else(|| "codemap build_id mismatch".to_string()),
                    ));
                }
                CodeMapStatus::Error(msg) => {
                    return Err(InspectError::CodeMapError(msg.clone()));
                }
                CodeMapStatus::None | CodeMapStatus::Loaded => {}
            }
        }

        let engine = self.engine();
        let explicit = nonempty_label(window_label);
        let owned_windows: Vec<(f32, f32, u64, Vec<LiveNodeBounds>)> = {
            let store = self.lock_live_nodes();
            if let Some(ref label) = explicit {
                let Some(entry) = store.windows.get(label) else {
                    return Err(InspectError::WindowNotFound(format!(
                        "window `{label}` is not registered"
                    )));
                };
                if !entry.participating && !entry.meta_registered {
                    return Err(InspectError::WindowNotFound(format!(
                        "window `{label}` is not registered"
                    )));
                }
                vec![(
                    entry.viewport.0,
                    entry.viewport.1,
                    entry.frame_seq,
                    entry
                        .committed_nodes
                        .iter()
                        .map(|n| n.to_live_node_bounds(label))
                        .collect(),
                )]
            } else {
                let mut windows: Vec<(&str, &WindowFrameNodes)> = store
                    .windows
                    .iter()
                    .filter(|(_, w)| w.participating)
                    .map(|(k, v)| (k.as_str(), v))
                    .collect();
                windows.sort_by(|(a, _), (b, _)| {
                    let a_primary = *a == PRIMARY_WINDOW_LABEL;
                    let b_primary = *b == PRIMARY_WINDOW_LABEL;
                    b_primary.cmp(&a_primary).then_with(|| a.cmp(b))
                });
                windows
                    .into_iter()
                    .map(|(label, entry)| {
                        (
                            entry.viewport.0,
                            entry.viewport.1,
                            entry.frame_seq,
                            entry
                                .committed_nodes
                                .iter()
                                .map(|n| n.to_live_node_bounds(label))
                                .collect(),
                        )
                    })
                    .collect()
            }
        };

        let inputs: Vec<WindowInspectInput<'_>> = owned_windows
            .iter()
            .map(|(vw, vh, seq, nodes)| WindowInspectInput {
                viewport_width: *vw,
                viewport_height: *vh,
                frame_seq: *seq,
                nodes: nodes.as_slice(),
            })
            .collect();

        Ok(build_inspect_snapshot(
            &engine,
            self.build_id,
            &inputs,
            codemap.as_deref(),
            &status,
        ))
    }

    fn lock_subscribers(&self) -> MutexGuard<'_, Vec<Subscriber>> {
        lock_or_recover(&self.subscribers)
    }

    pub fn engine(&self) -> String {
        self.read_state().engine.clone()
    }

    /// Returns the application title registered with this hub.
    pub fn app_title(&self) -> String {
        self.read_state().app_title.clone()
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
            let had_lazy = state.lazy_state_provider.take().is_some();
            if !had_lazy
                && state.page_state_debug == page_debug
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

    /// Registers a generation-gated lazy `{:#?}` state-debug provider.
    ///
    /// Normal UI dispatches incur **zero** debug formatting when no `StateApi.snapshot` /
    /// `StateApi.watch_snapshots` consumer reads the snapshot. When read, `provider` executes at
    /// most once per generation and caps each string to [`MAX_LAZY_STATE_DEBUG_BYTES`] (`64 KiB`).
    pub fn update_state_lazy<F>(&self, provider: F)
    where
        F: Fn() -> (String, String, String) + Send + Sync + 'static,
    {
        {
            let mut state = self.write_state();
            state.lazy_state_generation = state.lazy_state_generation.wrapping_add(1);
            if state.lazy_state_generation == state.lazy_state_evaluated_gen {
                state.lazy_state_generation = state.lazy_state_generation.wrapping_add(1);
            }
            state.lazy_state_provider = Some(Arc::new(provider));
        }
        if self.live_subscriber_count.load(Ordering::Acquire) > 0 {
            self.notify_subscribers();
        }
    }

    fn ensure_lazy_state_evaluated(&self) {
        let pending = {
            let state = self.read_state();
            match &state.lazy_state_provider {
                Some(provider) if state.lazy_state_evaluated_gen != state.lazy_state_generation => {
                    Some((Arc::clone(provider), state.lazy_state_generation))
                }
                _ => None,
            }
        };
        let Some((provider, gen_id)) = pending else {
            return;
        };
        let (raw_page, raw_layouts, raw_slots) = provider();
        let page = cap_lazy_state_debug(raw_page);
        let layouts = cap_lazy_state_debug(raw_layouts);
        let slots = cap_lazy_state_debug(raw_slots);
        let mut state = self.write_state();
        if state.lazy_state_provider.is_some() && state.lazy_state_generation == gen_id {
            state.page_state_debug = page;
            state.layouts_state_debug = layouts;
            state.slots_state_debug = slots;
            state.lazy_state_evaluated_gen = gen_id;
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
    ///
    /// If the bounded host command queue is full or closed, shadow state is left untouched and the
    /// current [`DevToolsSnapshot`] is returned. Callers that need structured backpressure errors
    /// should use [`Self::try_apply_command`] or [`Self::apply_command_tracked`].
    pub fn apply_command(&self, cmd: DevToolsCommand) -> DevToolsSnapshot {
        match self.apply_command_tracked(cmd) {
            Ok((snap, _, _)) => snap,
            Err(_) => self.snapshot(),
        }
    }

    /// Fallible variant of [`Self::apply_command`] returning a structured [`CommandDispatchError`]
    /// without mutating shadow state when the host command queue is full or closed.
    pub fn try_apply_command(
        &self,
        cmd: DevToolsCommand,
    ) -> Result<DevToolsSnapshot, CommandDispatchError> {
        self.apply_command_tracked(cmd).map(|(snap, _, _)| snap)
    }

    /// Enqueues `cmd` onto the bounded host channel first, commits shadow state only on success,
    /// wakes subscribed UI pollers/subscribers, and returns `(cmd_id, frame_seq_before)` without
    /// materializing an eager [`DevToolsSnapshot`].
    pub fn dispatch_command_tracked(
        &self,
        cmd: DevToolsCommand,
    ) -> Result<(u64, u64), CommandDispatchError> {
        let seq_before = self.frame_seq();
        let export_request = match &cmd {
            DevToolsCommand::RecordExport {
                format,
                path,
                draw_cursor,
            } => Some((format.clone(), path.clone(), draw_cursor.unwrap_or(true))),
            _ => None,
        };

        let cmd_id = self
            .commands
            .try_enqueue_then_commit(cmd, |committed_cmd| {
                self.commit_command_shadow_state(committed_cmd);
            })?;

        if let Some((format, path, draw_cursor)) = export_request {
            self.execute_record_export_command(format, path, draw_cursor);
        }

        self.notify_pollers();
        self.notify_subscribers();
        Ok((cmd_id, seq_before))
    }

    /// Enqueues `cmd` onto the bounded host channel first, commits shadow state only on success,
    /// and returns `(snapshot, cmd_id, frame_seq_before)` so callers (such as `ControlApi.*`
    /// methods with `sync.await_frame = true`) can deterministically wait for the post-drain frame.
    ///
    /// Returns [`CommandDispatchError::QueueFull`] or [`CommandDispatchError::QueueClosed`] with
    /// zero shadow-state mutation if the command cannot be delivered to the UI engine.
    pub fn apply_command_tracked(
        &self,
        cmd: DevToolsCommand,
    ) -> Result<(DevToolsSnapshot, u64, u64), CommandDispatchError> {
        let (cmd_id, seq_before) = self.dispatch_command_tracked(cmd)?;
        Ok((self.snapshot(), cmd_id, seq_before))
    }

    /// Closes the host command channel and drops any undrained commands, causing subsequent
    /// [`Self::apply_command_tracked`] calls to fail cleanly with
    /// [`CommandDispatchError::QueueClosed`].
    pub fn close_command_channel(&self) {
        self.commands.close();
        self.notify_pollers();
        self.notify_frame_waiters();
    }

    /// Returns `true` after [`Self::close_command_channel`] has closed the host command queue.
    pub fn is_command_channel_closed(&self) -> bool {
        self.commands.is_closed()
    }

    fn execute_record_export_command(
        &self,
        format: String,
        path: Option<String>,
        draw_cursor: bool,
    ) {
        if VideoFormat::from_str_label(&format).is_some() {
            #[cfg(not(target_arch = "wasm32"))]
            self.spawn_background_export(format, path, draw_cursor);
            #[cfg(target_arch = "wasm32")]
            {
                let _ = self.export_recording(&format, path.as_deref().map(Path::new), draw_cursor);
            }
        } else {
            let _ = self.export_recording(&format, path.as_deref().map(Path::new), draw_cursor);
        }
    }

    fn commit_command_shadow_state(&self, cmd: &DevToolsCommand) {
        match cmd {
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
                let codemap = self.codemap();
                let target_uid = resolve_uid_with_codemap(node_id, codemap.as_deref());
                let mut state = self.write_state();
                upsert_style_override(
                    &mut state,
                    node_id.clone(),
                    target_uid,
                    patch.clone(),
                    codemap.as_deref(),
                );
                self.sync_visual_state_flag(&state);
            }
            DevToolsCommand::ClearStyleOverride { node_id } => {
                let target_uid = node_id
                    .as_deref()
                    .and_then(|id| self.resolve_target_uid(id));
                let mut state = self.write_state();
                match node_id {
                    Some(id) => {
                        state.style_overrides.remove(id);
                        let mut stored_uids = Vec::new();
                        state.style_override_order.retain(|(existing, uid)| {
                            if existing == id {
                                stored_uids.extend(*uid);
                                false
                            } else {
                                true
                            }
                        });
                        for uid in stored_uids.into_iter().chain(target_uid) {
                            state.style_overrides_by_uid.remove(&uid);
                        }
                    }
                    None => {
                        state.style_overrides.clear();
                        state.style_overrides_by_uid.clear();
                        state.style_override_order.clear();
                    }
                }
                self.sync_visual_state_flag(&state);
            }
            DevToolsCommand::SelectElement { node_id } => {
                let target_uid = node_id
                    .as_deref()
                    .and_then(|id| self.resolve_target_uid(id));
                let mut state = self.write_state();
                state.selected_node = node_id.clone();
                state.selected_uid = target_uid;
                self.sync_visual_state_flag(&state);
            }
            DevToolsCommand::HoverElement { node_id } => {
                let target_uid = node_id
                    .as_deref()
                    .and_then(|id| self.resolve_target_uid(id));
                let mut state = self.write_state();
                state.hovered_node = node_id.clone();
                state.hovered_uid = target_uid;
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
            DevToolsCommand::RecordExport { .. }
            | DevToolsCommand::InjectInput { .. }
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
    }

    fn record_drained_cmd_ids(&self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        {
            let mut store = self.lock_live_nodes();
            let frame_seq = store.frame_seq;
            for &id in ids {
                if store.drained_cmd_frames.len() >= MAX_DRAINED_CMD_FRAMES {
                    store.drained_cmd_frames.pop_front();
                }
                store.drained_cmd_frames.push_back((id, frame_seq));
            }
        }
        self.notify_frame_waiters();
    }

    /// Evaluates whether the frame following `cmd_id` (or any frame after `seq_before` on a
    /// standalone hub without pollers) has committed.
    #[cfg(not(target_arch = "wasm32"))]
    fn command_frame_ready(&self, store: &LiveNodesStore, cmd_id: u64, seq_before: u64) -> bool {
        if self.has_live_poller() {
            store
                .drained_cmd_frames
                .iter()
                .rev()
                .find(|(id, _)| *id == cmd_id)
                .is_some_and(|(_, drain_frame)| store.frame_seq > *drain_frame)
        } else {
            store.frame_seq > seq_before
        }
    }

    /// Waits up to `timeout` until a frame commits after `cmd_id` has been drained (when a live
    /// poller is attached) or until `frame_seq` advances past `seq_before` (standalone hub).
    ///
    /// Blocks the calling thread; async callers should prefer [`Self::wait_for_command_frame_async`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_for_command_frame(&self, cmd_id: u64, seq_before: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut guard = self.lock_live_nodes();
        loop {
            if self.command_frame_ready(&guard, cmd_id, seq_before) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next_guard, wait_res) =
                crate::sync::wait_timeout_or_recover(&self.frame_sync, guard, remaining);
            guard = next_guard;
            if wait_res.timed_out() {
                return self.command_frame_ready(&guard, cmd_id, seq_before);
            }
        }
    }

    /// Async variant of [`Self::wait_for_command_frame`] driven by a `tokio::sync::Notify` that
    /// fires on every frame commit, window close, command drain, or poller detach. Never parks an
    /// OS thread. Must be awaited inside a Tokio runtime with the time driver enabled.
    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    pub async fn wait_for_command_frame_async(
        &self,
        cmd_id: u64,
        seq_before: u64,
        timeout: Duration,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.frame_notify.notified();
            tokio::pin!(notified);
            // Register interest BEFORE checking readiness so a commit racing between the check and
            // the await can never be missed.
            notified.as_mut().enable();
            if self.command_frame_ready(&self.lock_live_nodes(), cmd_id, seq_before) {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.command_frame_ready(&self.lock_live_nodes(), cmd_id, seq_before);
            }
        }
    }

    /// Returns `true` when at least one host command is queued and has not yet been drained by
    /// the UI engine.
    pub fn has_pending_commands(&self) -> bool {
        self.commands.has_pending()
    }

    pub fn drain_commands(&self) -> Vec<DevToolsCommand> {
        let (ids, cmds) = self.commands.drain_all();
        self.record_drained_cmd_ids(&ids);
        cmds
    }

    /// Drains commands that should run on `window_label`, leaving the rest queued.
    ///
    /// Window-targeted commands (`InjectInput`, `FocusWindow`, `CloseWindow`, `FocusInput`,
    /// `ClickNode`, `TypeInto`) route to their resolved window. Every other command stays on
    /// the primary window so secondary pollers cannot double-apply navigation or theme changes.
    pub fn drain_commands_for_window(&self, window_label: &str) -> Vec<DevToolsCommand> {
        let label = normalize_window_label(window_label);
        let (mine_ids, mine_cmds) = self
            .commands
            .drain_for_window(|cmd| self.command_targets_window(&label, cmd));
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

    /// O(1) lookup of an active style override by compact binary `uid: u32`.
    pub fn style_override_by_uid(&self, uid: u32) -> Option<StyleOverride> {
        if !self.has_visual_state() || uid == 0 {
            return None;
        }
        let state = self.read_state();
        if let Some(ov) = state.style_overrides_by_uid.get(&uid) {
            return Some(ov.clone());
        }
        drop(state);
        let id = self.codemap()?.node(uid)?.id.clone();
        self.read_state().style_overrides.get(&id).cloned()
    }

    pub fn is_highlighted(&self, node_id: &str) -> bool {
        let state = self.read_state();
        state.selected_node.as_deref() == Some(node_id)
            || state.hovered_node.as_deref() == Some(node_id)
    }

    /// O(1) check indicating whether `uid: u32` is currently selected or hovered in DevTools.
    pub fn is_highlighted_uid(&self, uid: u32) -> bool {
        if !self.has_visual_state() || uid == 0 {
            return false;
        }
        let state = self.read_state();
        if state.selected_uid == Some(uid) || state.hovered_uid == Some(uid) {
            return true;
        }
        let has_str_selection = state.selected_node.is_some() || state.hovered_node.is_some();
        if !has_str_selection {
            return false;
        }
        let selected = state.selected_node.clone();
        let hovered = state.hovered_node.clone();
        drop(state);
        let Some(cm) = self.codemap() else {
            return false;
        };
        let Some(node) = cm.node(uid) else {
            return false;
        };
        selected.as_deref().is_some_and(|s| s == node.id)
            || hovered.as_deref().is_some_and(|h| h == node.id)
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
        self.refresh_active_flag();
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
        let show_overlay = config.show_overlay;
        {
            let mut rec = self.lock_recorder();
            rec.start(config);
        }
        self.recording_session_id.fetch_add(1, Ordering::AcqRel);
        self.recording_active.store(true, Ordering::Release);
        self.overlay_active.store(show_overlay, Ordering::Release);
        self.refresh_active_flag();
        self.bump_visual_generation();
        self.notify_pollers();
        #[cfg(not(target_arch = "wasm32"))]
        self.ensure_recording_poller_ticker();
    }

    pub fn stop_recording(&self) -> DrakiTraceBundle {
        self.flush_pending_recorder_frames();
        self.stop_recording_inner();
        let bundle = self.export_trace_bundle();
        self.notify_subscribers();
        bundle
    }

    fn stop_recording_inner(&self) {
        self.flush_pending_recorder_frames();
        {
            let mut rec = self.lock_recorder();
            rec.stop();
        }
        self.recording_active.store(false, Ordering::Release);
        self.refresh_active_flag();
        self.bump_visual_generation();
        self.notify_pollers();
    }

    pub(crate) fn stop_and_clear_recording(&self) {
        self.flush_pending_recorder_frames();
        {
            let mut rec = self.lock_recorder();
            rec.stop();
            rec.clear();
            self.recording_active.store(false, Ordering::Release);
            self.refresh_active_flag();
            self.bump_visual_generation();
        }
        self.notify_pollers();
        self.notify_subscribers();
    }

    pub fn clear_recording(&self) {
        self.clear_recording_inner();
        self.notify_subscribers();
    }

    fn clear_recording_inner(&self) {
        self.flush_pending_recorder_frames();
        self.lock_recorder().clear();
    }

    pub fn set_pointer_overlay(&self, enabled: bool) {
        self.set_pointer_overlay_inner(enabled);
        self.notify_subscribers();
    }

    fn set_pointer_overlay_inner(&self, enabled: bool) {
        {
            let mut rec = self.lock_recorder();
            rec.set_overlay_enabled(enabled);
        }
        self.overlay_active.store(enabled, Ordering::Release);
        self.refresh_active_flag();
        self.bump_visual_generation();
        self.notify_pollers();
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

    /// Offloads HiDPI RGBA downsampling, PNG compression, and Base64 encoding onto the lazy
    /// background frame-encoder queue so native UI threads never block on PNG compression.
    pub fn record_frame_rgba_scaled_off_thread(
        &self,
        width: u32,
        height: u32,
        scale_factor: f32,
        rgba: Vec<u8>,
    ) {
        if !self.is_recording() {
            return;
        }
        let session_id = self.recording_session_id();
        let active_label = self
            .focused_window_label()
            .unwrap_or_else(|| PRIMARY_WINDOW_LABEL.to_string());
        self.frame_encoder.submit_rgba_scaled(
            self,
            session_id,
            active_label,
            width,
            height,
            scale_factor,
            rgba,
        );
    }

    /// Flushes any in-flight off-thread recorder frames (zero-cost no-op when none are queued).
    #[inline]
    pub fn flush_pending_recorder_frames(&self) {
        self.frame_encoder.flush();
    }

    pub(crate) fn push_encoded_recorder_frame_for_session(
        &self,
        session_id: u64,
        width: u32,
        height: u32,
        png_base64: String,
    ) {
        if !self.is_recording() || self.recording_session_id() != session_id {
            return;
        }
        let should_notify = {
            let mut rec = self.lock_recorder();
            if self.recording_session_id() != session_id {
                return;
            }
            rec.push_frame(width, height, png_base64)
        };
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
        self.flush_pending_recorder_frames();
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
        self.flush_pending_recorder_frames();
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
        let submitted = self.exports.submit_exclusive(None, move |cancel| {
            let outcome = hub.export_recording_direct(
                &format,
                path.as_deref().map(Path::new),
                draw_cursor,
                Some(cancel),
            );
            hub.record_export_outcome(&outcome);
            outcome
        });
        if let Err(err) = submitted {
            let msg = match err {
                ExportError::Busy => "another recording export is already in progress".to_string(),
                other => other.to_string(),
            };
            self.record_export_outcome(&Err(msg));
        }
    }

    /// Returns `true` while an export job is actively executing on [`Self::export_coordinator`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_background_export_in_progress(&self) -> bool {
        self.exports.active_count() > 0
    }

    fn export_recording_direct(
        &self,
        format: &str,
        path: Option<&Path>,
        draw_cursor: bool,
        cancel: Option<&ExportCancelToken>,
    ) -> Result<PathBuf, String> {
        let (ext, video_fmt) = parse_export_format(format)?;
        let explicit_path = path.filter(|p| {
            !p.as_os_str().is_empty() && p.to_str().is_none_or(|s| !s.trim().is_empty())
        });
        let allowed_dir = self.allowed_export_dir();
        let target_path =
            crate::security::resolve_safe_export_path(&allowed_dir, explicit_path, ext)?;
        let bundle = self.export_trace_bundle();
        write_export_bundle(&bundle, &target_path, video_fmt, draw_cursor, cancel)
    }

    pub fn export_recording(
        &self,
        format: &str,
        path: Option<&Path>,
        draw_cursor: bool,
    ) -> Result<PathBuf, String> {
        let outcome = if let Some(hub) = self.self_ref.upgrade() {
            let fmt_owned = format.to_string();
            let path_owned = path.map(Path::to_path_buf);
            self.exports
                .run_exclusive_blocking(None, move |cancel| {
                    hub.export_recording_direct(
                        &fmt_owned,
                        path_owned.as_deref(),
                        draw_cursor,
                        Some(cancel),
                    )
                })
                .map_err(|err| err.to_string())
        } else {
            self.export_recording_direct(format, path, draw_cursor, None)
        };
        self.record_export_outcome(&outcome);
        outcome
    }

    /// Asynchronously exports a recording through [`Self::export_coordinator`] without blocking
    /// any Tokio runtime thread.
    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    pub async fn export_recording_async(
        &self,
        format: String,
        path: Option<PathBuf>,
        draw_cursor: bool,
        cancel: Option<ExportCancelToken>,
    ) -> Result<PathBuf, String> {
        let Some(hub) = self.self_ref.upgrade() else {
            return Err("devtools hub is shutting down".to_string());
        };
        let outcome = self
            .exports
            .run_exclusive_async(cancel, move |token| {
                hub.export_recording_direct(&format, path.as_deref(), draw_cursor, Some(token))
            })
            .await
            .map_err(|err| err.to_string());
        self.record_export_outcome(&outcome);
        outcome
    }

    /// Submits a confined PNG screenshot file write onto [`Self::export_coordinator`] and awaits
    /// completion up to `timeout` without spawning raw OS threads.
    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    pub async fn export_screenshot_bytes_async(
        &self,
        raw_path: String,
        png_bytes: Vec<u8>,
        timeout: Duration,
        cancel: Option<ExportCancelToken>,
    ) -> Result<PathBuf, String> {
        let allowed_dir = self.allowed_export_dir();
        let ticket = self
            .exports
            .submit_queued(cancel, move |token| {
                if token.is_cancelled() {
                    return Err("screenshot export cancelled".to_string());
                }
                let target = crate::security::resolve_safe_export_path(
                    &allowed_dir,
                    Some(Path::new(&raw_path)),
                    "png",
                )?;
                crate::security::write_file_atomically_no_symlink(&target, &png_bytes)
                    .map_err(|err| format!("failed to write screenshot: {err}"))?;
                Ok(target)
            })
            .map_err(|err| err.to_string())?;

        let cancel_on_timeout = ticket.cancel_token().clone();
        match tokio::time::timeout(timeout, ticket.wait_async()).await {
            Ok(Ok(saved)) => Ok(saved),
            Ok(Err(err)) => Err(err.to_string()),
            Err(_) => {
                cancel_on_timeout.cancel();
                Err(format!(
                    "screenshot file export timed out after {timeout:?}"
                ))
            }
        }
    }

    /// Submits a process-local `DRAKI_DEVTOOLS_RECORD_OUT` export onto [`Self::export_coordinator`]
    /// without expanding remote export confinement, returning an [`ExportTicket`] so `Drop` can
    /// bound its wait while `DevToolsSession::close()` can await full completion.
    #[cfg(all(not(target_arch = "wasm32"), any(test, feature = "server")))]
    pub(crate) fn submit_local_export(
        &self,
        format: String,
        target: PathBuf,
        draw_cursor: bool,
        cancel: Option<ExportCancelToken>,
    ) -> Result<ExportTicket<PathBuf>, String> {
        let (_, video_fmt) = match parse_export_format(&format) {
            Ok(parsed) => parsed,
            Err(err) => {
                self.record_export_outcome(&Err(err.clone()));
                return Err(err);
            }
        };

        let abs_target = match crate::security::prepare_canonical_output_path(&target) {
            Ok(resolved) => resolved,
            Err(err) => {
                self.record_export_outcome(&Err(err.clone()));
                return Err(err);
            }
        };

        let bundle = self.export_trace_bundle();
        let hub_weak = self.self_ref.clone();
        self.exports
            .submit_queued(cancel, move |token| {
                let outcome =
                    write_export_bundle(&bundle, &abs_target, video_fmt, draw_cursor, Some(token));
                if let Some(hub) = hub_weak.upgrade() {
                    hub.record_export_outcome(&outcome);
                }
                outcome
            })
            .map_err(|err| {
                let msg = err.to_string();
                self.record_export_outcome(&Err(msg.clone()));
                msg
            })
    }

    /// Exports a recording to a process-local path configured via `DRAKI_DEVTOOLS_RECORD_OUT`
    /// without expanding the confinement directory for remote HTTP/WS clients.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn export_recording_to_local_path(
        &self,
        format: &str,
        target: &Path,
        draw_cursor: bool,
    ) -> Result<PathBuf, String> {
        self.submit_local_export(format.to_string(), target.to_path_buf(), draw_cursor, None)?
            .wait()
            .map_err(|err| err.to_string())
    }

    fn record_export_outcome(&self, outcome: &Result<PathBuf, String>) {
        match outcome {
            Ok(saved) => self.lock_recorder().set_export_result(Ok(saved)),
            Err(err) => self.lock_recorder().set_export_result(Err(err)),
        }
        self.notify_subscribers();
    }

    pub fn snapshot(&self) -> DevToolsSnapshot {
        self.ensure_lazy_state_evaluated();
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

        let codemap_status = self.codemap_status().as_str().to_string();

        DevToolsSnapshot {
            engine,
            app_title,
            build_id: self.build_id,
            build_id_hex: format_build_id_hex(self.build_id),
            codemap_status,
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

    /// Returns the total base64 PNG bytes currently retained by the recorder.
    pub fn recorder_bytes(&self) -> u64 {
        self.lock_recorder().total_frame_bytes() as u64
    }

    /// Milliseconds elapsed since this hub was created.
    pub fn uptime_ms(&self) -> u64 {
        u64::try_from(self.created_at.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Number of windows that committed nodes or registered metadata.
    pub fn window_count(&self) -> u32 {
        u32::try_from(self.lock_live_nodes().window_count()).unwrap_or(u32::MAX)
    }

    /// Records the wall-clock duration of one rendered UI frame.
    ///
    /// Returns immediately (single relaxed atomic load, no lock) while the hub is dormant.
    pub fn record_frame_duration_us(&self, duration_us: u64) {
        if !self.is_active() {
            return;
        }
        let now = Instant::now();
        let mut timings = self.lock_frame_timings();
        timings.frame_count = timings.frame_count.saturating_add(1);
        timings.total_us = timings.total_us.saturating_add(duration_us);
        timings.max_us = timings.max_us.max(duration_us);
        if duration_us as f64 / 1000.0 > JANK_THRESHOLD_MS {
            timings.slow_frame_count = timings.slow_frame_count.saturating_add(1);
        }
        while timings.samples.len() >= FRAME_TIMING_WINDOW {
            timings.samples.pop_front();
        }
        timings.samples.push_back((now, duration_us));
    }

    /// Aggregates frame timing, live node, subscriber, command queue, and recorder memory
    /// diagnostics into a single [`DiagnosticsSnapshot`].
    pub fn diagnostics_snapshot(&self) -> DiagnosticsSnapshot {
        let (frame_count, fps, avg_frame_ms, p95_frame_ms, max_frame_ms, slow_frame_count) = {
            let timings = self.lock_frame_timings();
            let avg_frame_ms = if timings.frame_count == 0 {
                0.0
            } else {
                timings.total_us as f64 / timings.frame_count as f64 / 1000.0
            };
            let mut recent: Vec<u64> = timings.samples.iter().map(|(_, us)| *us).collect();
            let p95_frame_ms = if recent.is_empty() {
                0.0
            } else {
                recent.sort_unstable();
                let rank = ((recent.len() as f64) * 0.95).ceil() as usize;
                let idx = rank.saturating_sub(1).min(recent.len() - 1);
                recent[idx] as f64 / 1000.0
            };
            let fps = match (timings.samples.front(), timings.samples.back()) {
                (Some((first, _)), Some((last, _))) if timings.samples.len() >= 2 => {
                    let span = last.duration_since(*first).as_secs_f64();
                    if span > 0.0 {
                        (timings.samples.len() - 1) as f64 / span
                    } else {
                        0.0
                    }
                }
                _ => 0.0,
            };
            (
                timings.frame_count,
                fps,
                avg_frame_ms,
                p95_frame_ms,
                timings.max_us as f64 / 1000.0,
                timings.slow_frame_count,
            )
        };
        let (total_live_nodes, window_count) = {
            let store = self.lock_live_nodes();
            (store.total_committed_nodes(), store.window_count())
        };
        let pending_commands = self.commands.pending_len();
        DiagnosticsSnapshot {
            uptime_ms: self.uptime_ms(),
            frame_count,
            fps,
            avg_frame_ms,
            p95_frame_ms,
            max_frame_ms,
            slow_frame_count,
            jank_threshold_ms: JANK_THRESHOLD_MS,
            total_live_nodes: total_live_nodes as u64,
            window_count: u32::try_from(window_count).unwrap_or(u32::MAX),
            active_subscribers: u32::try_from(self.active_subscribers()).unwrap_or(u32::MAX),
            pending_commands: pending_commands as u64,
            recorder_bytes: self.recorder_bytes(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[cfg_attr(not(feature = "server"), allow(dead_code))]
    pub(crate) fn subscribe(&self) -> (u64, flume::Receiver<()>) {
        // Capacity 1 coalesces rapid bursts so subscribers always pull the latest snapshot.
        let (tx, rx) = flume::bounded(1);
        let id = self.next_sub_id.fetch_add(1, Ordering::Relaxed);
        let mut subs = self.lock_subscribers();
        if subs.len() >= MAX_SUBSCRIBERS {
            subs.retain(|sub| !sub.tx.is_disconnected());
        }
        while subs.len() >= MAX_SUBSCRIBERS {
            // Dropping the sender terminates the oldest subscriber's stream cleanly.
            subs.remove(0);
        }
        subs.push(Subscriber { id, tx });
        self.live_subscriber_count
            .store(subs.len(), Ordering::Release);
        (id, rx)
    }

    /// Returns the number of live (connected) snapshot subscribers.
    pub fn active_subscribers(&self) -> usize {
        if self.live_subscriber_count.load(Ordering::Acquire) == 0 {
            return 0;
        }
        let mut subs = self.lock_subscribers();
        subs.retain(|sub| !sub.tx.is_disconnected());
        let len = subs.len();
        self.live_subscriber_count.store(len, Ordering::Release);
        len
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[cfg_attr(not(feature = "server"), allow(dead_code))]
    pub(crate) fn unsubscribe(&self, id: u64) {
        let mut subs = self.lock_subscribers();
        subs.retain(|sub| sub.id != id && !sub.tx.is_disconnected());
        self.live_subscriber_count
            .store(subs.len(), Ordering::Release);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[cfg_attr(not(feature = "server"), allow(dead_code))]
    pub(crate) fn close_subscribers(&self) {
        self.lock_subscribers().clear();
        self.live_subscriber_count.store(0, Ordering::Release);
    }

    fn notify_subscribers(&self) {
        if self.live_subscriber_count.load(Ordering::Acquire) == 0 {
            return;
        }
        let mut subs = self.lock_subscribers();
        subs.retain(|sub| match sub.tx.try_send(()) {
            Ok(()) | Err(flume::TrySendError::Full(())) => true,
            Err(flume::TrySendError::Disconnected(())) => false,
        });
        self.live_subscriber_count
            .store(subs.len(), Ordering::Release);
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

fn resolve_uid_with_codemap(key: &str, codemap: Option<&CodeMap>) -> Option<u32> {
    parse_uid_from_node_id(key)
        .or_else(|| codemap.and_then(|cm| cm.uid_for_id(key).or_else(|| cm.uid_for_test_id(key))))
}

fn upsert_style_override(
    state: &mut HubState,
    node_id: String,
    target_uid: Option<u32>,
    patch: StyleOverride,
    codemap: Option<&CodeMap>,
) {
    let is_new = !state.style_overrides.contains_key(&node_id);
    if is_new {
        while state.style_overrides.len() >= MAX_STYLE_OVERRIDES {
            let Some((oldest, oldest_uid)) = state.style_override_order.pop_front() else {
                break;
            };
            state.style_overrides.remove(&oldest);
            // Prefer the uid recorded at insertion time; fall back to re-resolution for entries
            // whose uid could only be resolved after a later CodeMap attach.
            if let Some(uid) = oldest_uid.or_else(|| resolve_uid_with_codemap(&oldest, codemap)) {
                state.style_overrides_by_uid.remove(&uid);
            }
        }
    }
    let entry = state.style_overrides.entry(node_id.clone()).or_default();
    entry.merge_from(patch);
    let previous_uids: Vec<u32> = state
        .style_override_order
        .iter()
        .filter(|(existing, _)| existing == &node_id)
        .filter_map(|(_, uid)| *uid)
        .collect();
    if state
        .style_overrides
        .get(&node_id)
        .is_none_or(StyleOverride::is_empty)
    {
        state.style_overrides.remove(&node_id);
        state
            .style_override_order
            .retain(|(existing, _)| existing != &node_id);
        for uid in previous_uids.into_iter().chain(target_uid) {
            state.style_overrides_by_uid.remove(&uid);
        }
        return;
    }
    for uid in previous_uids {
        if Some(uid) != target_uid {
            state.style_overrides_by_uid.remove(&uid);
        }
    }
    if let Some(uid) = target_uid
        && let Some(merged) = state.style_overrides.get(&node_id).cloned()
    {
        state.style_overrides_by_uid.insert(uid, merged);
    }
    state
        .style_override_order
        .retain(|(existing, _)| existing != &node_id);
    state.style_override_order.push_back((node_id, target_uid));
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
    cancel: Option<&ExportCancelToken>,
) -> Result<PathBuf, String> {
    if cancel.is_some_and(ExportCancelToken::is_cancelled) {
        return Err("export cancelled".to_string());
    }
    match video_fmt {
        None => bundle
            .save_to_path(target_path)
            .map(|()| target_path.to_path_buf())
            .map_err(|err| format!("failed to write trace file: {err}")),
        Some(vf) => {
            export_video_with_ffmpeg_cancellable(bundle, target_path, vf, draw_cursor, cancel)
        }
    }
}

impl Drop for DevToolsHub {
    fn drop(&mut self) {
        live_nodes::tls_evict_hub(self.instance_id);
        self.has_poller_wakers.store(false, Ordering::Release);
        match self.poller_wakers.get_mut() {
            Ok(wakers) => wakers.clear(),
            Err(poisoned) => poisoned.into_inner().clear(),
        }
        self.exports.shutdown_nonblocking();
        let registered = match self.chart_debug_registered.get_mut() {
            Ok(flag) => flag,
            Err(poisoned) => poisoned.into_inner(),
        };
        if *registered {
            *registered = false;
            chart_debug::decrement_active_chart_debug();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::DevToolsInputEvent;
    #[cfg(not(target_arch = "wasm32"))]
    use draki_runtime::ChartOverride;

    #[test]
    fn hub_tracks_router_theme_state_actions_perf_and_style_overrides() {
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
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
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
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
            uid: 1,
            loop_key: None,
            parent_idx: None,
            node_id: "page:Home#1".into(),
            test_id: Some("save-btn".into()),
            tag: Some("Button".into()),
            text: Some("Save".into()),
            window_label: String::new(),
            x: 120.0,
            y: 44.0,
            width: 96.0,
            height: 36.0,
            clip_children: false,
        });
        // Non-finite coordinates are ignored.
        hub.record_node_bounds(LiveNodeBounds {
            uid: 2,
            loop_key: None,
            parent_idx: None,
            node_id: "page:Home#2".into(),
            test_id: Some("bad".into()),
            tag: None,
            text: None,
            window_label: String::new(),
            x: f32::NAN,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            clip_children: false,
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
            uid: 3,
            loop_key: None,
            parent_idx: None,
            node_id: "page:Other#1".into(),
            test_id: Some("other".into()),
            tag: Some("Text".into()),
            text: Some("Other".into()),
            window_label: String::new(),
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 16.0,
            clip_children: false,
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
            uid: 0,
            loop_key: None,
            parent_idx: None,
            node_id: node_id.to_string(),
            test_id: Some(test_id.to_string()),
            tag: Some("Button".to_string()),
            text: Some(test_id.to_string()),
            window_label: String::new(),
            x,
            y: 10.0,
            width: 80.0,
            height: 24.0,
            clip_children: false,
        }
    }

    #[test]
    fn multi_window_nodes_merge_for_api_nodes_and_input_routes_by_window_label() {
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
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
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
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
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Caps", "{}");
        for idx in 0..MAX_STYLE_OVERRIDES {
            hub.apply_command(DevToolsCommand::SetStyleOverride {
                node_id: format!("node-{idx:04}"),
                patch: StyleOverride {
                    bg: Some("#111111".into()),
                    ..StyleOverride::default()
                },
            });
            let _ = hub.drain_commands();
        }
        assert_eq!(hub.snapshot().style_overrides.len(), MAX_STYLE_OVERRIDES);
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "node-extra".into(),
            patch: StyleOverride {
                bg: Some("#abcdef".into()),
                ..StyleOverride::default()
            },
        });
        let _ = hub.drain_commands();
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
            let _ = hub.drain_commands();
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
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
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
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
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

    #[test]
    fn hub_dormant_gate_frame_guard_panic_safety_and_uid_visual_indexes() {
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
        let hub = DevToolsHub::with_build_id("gpui", "Hub CodeMap", 0x1122_3344_5566_7788);
        assert!(!hub.is_active());

        // Overlapping activation sources keep hub active until all are cleared.
        let poller = hub.register_live_poller();
        hub.set_inspection_active(true);
        assert!(hub.is_active());
        drop(poller);
        assert!(
            hub.is_active(),
            "still active while inspection_forced is true"
        );
        hub.set_inspection_active(false);
        assert!(!hub.is_active());

        // Style override & selection applied BEFORE attach_codemap must index by uid once loaded.
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#1".into(),
            patch: StyleOverride {
                bg: Some("#112233".into()),
                ..Default::default()
            },
        });
        hub.apply_command(DevToolsCommand::SelectElement {
            node_id: Some("page:Home#1".into()),
        });
        assert!(hub.is_active());
        assert!(hub.style_override_by_uid(2).is_none());

        let cm = CodeMap::from_json_str(
            r#"{
                "version": 1,
                "buildId": "1122334455667788",
                "engine": "gpui",
                "nodes": [
                    { "uid": 1, "id": "page:Home#0", "tag": "Column", "clipChildren": false },
                    { "uid": 2, "id": "page:Home#1", "parentUid": 1, "testId": "cta", "tag": "Button", "clipChildren": false }
                ]
            }"#,
        )
        .expect("parse codemap");
        hub.attach_codemap(cm).expect("attach codemap");
        assert_eq!(
            hub.style_override_by_uid(2).and_then(|s| s.bg),
            Some("#112233".to_string())
        );
        assert!(hub.is_highlighted_uid(2));

        // FrameNodeGuard unwinds cleanly on panic, and non-finite bounds do not pop parent scope.
        hub.begin_frame_nodes_for("main", 400.0, 300.0);
        {
            let _root = hub.push_node_bounds(LiveNodeBounds {
                uid: 1,
                loop_key: None,
                parent_idx: None,
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 300.0,
                clip_children: false,
            });
            let _bad = hub.push_node_bounds(LiveNodeBounds {
                uid: 99,
                loop_key: None,
                parent_idx: None,
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: f32::NAN,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                clip_children: false,
            });
            drop(_bad);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _panicking = hub.push_node_bounds(LiveNodeBounds {
                    uid: 2,
                    loop_key: Some("a".into()),
                    parent_idx: None,
                    node_id: String::new(),
                    test_id: None,
                    tag: None,
                    text: None,
                    window_label: "main".into(),
                    x: 10.0,
                    y: 10.0,
                    width: 50.0,
                    height: 20.0,
                    clip_children: false,
                });
                panic!("child draw panic");
            }));
            let _sibling = hub.push_node_bounds(LiveNodeBounds {
                uid: 2,
                loop_key: Some("b".into()),
                parent_idx: None,
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 10.0,
                y: 40.0,
                width: 50.0,
                height: 20.0,
                clip_children: false,
            });
        }
        hub.commit_frame_nodes_for("main");

        // Secondary window builds its own rebased parent-child hierarchy under hub.inspect(None, true).
        hub.begin_frame_nodes_for("inspector", 320.0, 240.0);
        {
            let _sec_root = hub.push_node_bounds(LiveNodeBounds {
                uid: 1,
                loop_key: None,
                parent_idx: None,
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "inspector".into(),
                x: 0.0,
                y: 0.0,
                width: 320.0,
                height: 240.0,
                clip_children: false,
            });
            let _sec_child = hub.push_node_bounds(LiveNodeBounds {
                uid: 2,
                loop_key: Some("sec".into()),
                parent_idx: None,
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "inspector".into(),
                x: 8.0,
                y: 8.0,
                width: 80.0,
                height: 24.0,
                clip_children: false,
            });
        }
        hub.commit_frame_nodes_for("inspector");

        let main_inspect = hub.inspect(Some("main"), true).expect("main inspect");
        assert_eq!(main_inspect.nodes.len(), 3);
        assert_eq!(main_inspect.nodes[0].children, vec![1, 2]);
        assert_eq!(main_inspect.nodes[2].parent_idx, Some(0));

        let merged_inspect = hub.inspect(None, true).expect("multi-window inspect");
        assert_eq!(merged_inspect.nodes.len(), 5);
        let sec_child = merged_inspect
            .nodes
            .iter()
            .find(|n| n.window_label == "inspector" && n.loop_key.as_deref() == Some("sec"))
            .expect("secondary child present");
        let sec_root = merged_inspect
            .nodes
            .iter()
            .find(|n| n.window_label == "inspector" && n.parent_idx.is_none())
            .expect("secondary root present");
        assert_eq!(sec_child.parent_idx, Some(sec_root.index));
        assert_eq!(sec_child.depth, 1);

        // Evicting a readable-ID override at MAX_STYLE_OVERRIDES must also evict its uid entry.
        let _ = hub.drain_commands();
        for idx in 0..MAX_STYLE_OVERRIDES {
            hub.apply_command(DevToolsCommand::SetStyleOverride {
                node_id: format!("evict-{idx:04}"),
                patch: StyleOverride {
                    bg: Some("#000000".into()),
                    ..Default::default()
                },
            });
            let _ = hub.drain_commands();
        }
        assert!(
            hub.style_override_by_uid(2).is_none(),
            "evicted readable-ID style override must be removed from style_overrides_by_uid"
        );
    }

    #[test]
    fn hub_dormant_poller_inspector_guard_lazy_nodes_and_atomic_screenshot_check() {
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
        let hub = DevToolsHub::with_build_id("gpui", "Dormant Fast Paths", 0x1234);
        assert!(!hub.is_active());
        assert!(!hub.is_inspector_open());
        assert!(!hub.has_pending_screenshot_requests());

        // LivePollerGuard alone MUST NOT force is_active() == true (dormant poller fast path).
        let poller = hub.register_live_poller();
        assert!(hub.has_live_poller());
        assert!(
            !hub.is_active(),
            "live poller alone must not activate per-frame instrumentation"
        );

        // InspectorActiveGuard activates tracking while open and deactivates on drop.
        let inspector = hub.register_inspector_active();
        assert!(hub.is_inspector_open());
        assert!(hub.is_active());
        drop(inspector);
        assert!(!hub.is_inspector_open());
        assert!(!hub.is_active());
        drop(poller);

        // Lazy live_nodes() rebuild: committing 5 frames without reading performs 0 rebuilds;
        // reading twice rebuilds once; committing again and reading rebuilds a second time.
        assert_eq!(hub.live_nodes_cache_rebuilds(), 0);
        for i in 0..5 {
            hub.begin_frame_nodes(400.0, 300.0);
            hub.record_node_bounds(LiveNodeBounds {
                uid: i + 1,
                loop_key: None,
                parent_idx: None,
                node_id: format!("n-{i}"),
                test_id: None,
                tag: Some("Box".into()),
                text: None,
                window_label: "main".into(),
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
                clip_children: false,
            });
            hub.commit_frame_nodes();
        }
        assert_eq!(hub.frame_seq(), 5);
        assert_eq!(
            hub.live_nodes_cache_rebuilds(),
            0,
            "commit_frame_nodes must not eagerly rebuild merged snapshot"
        );
        let snap1 = hub.live_nodes();
        assert_eq!(snap1.frame_seq, 5);
        assert_eq!(snap1.nodes.len(), 1);
        assert_eq!(hub.live_nodes_cache_rebuilds(), 1);
        let snap2 = hub.live_nodes();
        assert_eq!(snap2.frame_seq, 5);
        assert_eq!(
            hub.live_nodes_cache_rebuilds(),
            1,
            "repeated live_nodes() read on clean frame must hit cache"
        );
        hub.begin_frame_nodes(400.0, 300.0);
        hub.commit_frame_nodes();
        let snap3 = hub.live_nodes();
        assert_eq!(snap3.frame_seq, 6);
        assert_eq!(hub.live_nodes_cache_rebuilds(), 2);

        // Atomic pending_screenshot_count tracks queued/drained/disconnected requests accurately.
        assert_eq!(hub.screenshots.pending_count(), 0);
        assert!(hub.drain_screenshot_requests_for_window("main").is_empty());
        let rx = hub.screenshots.enqueue_request("main".into());
        assert!(hub.has_pending_screenshot_requests());
        drop(rx);
        // Disconnected request is pruned and resets atomic count to 0.
        assert!(!hub.has_pending_screenshot_requests());
        assert_eq!(hub.screenshots.pending_count(), 0);
    }

    #[test]
    fn hub_caps_live_nodes_subscribers_and_style_override_uid_eviction() {
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Memory Caps", "{}");

        // 1. Live nodes per window cap (MAX_LIVE_NODES_PER_WINDOW) via both push and record.
        hub.begin_frame_nodes(800.0, 600.0);
        for i in 0..(MAX_LIVE_NODES_PER_WINDOW + 32) {
            let node = LiveNodeBounds {
                uid: (i as u32) + 1,
                loop_key: None,
                parent_idx: None,
                node_id: format!("node-{i}"),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
                clip_children: false,
            };
            if i % 2 == 0 {
                let _g = hub.push_node_bounds(node);
            } else {
                hub.record_node_bounds(node);
            }
        }
        hub.commit_frame_nodes();
        assert_eq!(hub.live_nodes().nodes.len(), MAX_LIVE_NODES_PER_WINDOW);

        // 2. MAX_SUBSCRIBERS cap prunes disconnected subscribers first, then drops oldest live.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut live_rxs = Vec::new();
            for _ in 0..MAX_SUBSCRIBERS {
                let (_id, rx) = hub.subscribe();
                live_rxs.push(rx);
            }
            assert_eq!(hub.active_subscribers(), MAX_SUBSCRIBERS);
            // Adding one more subscriber while all 64 are live drops the oldest (index 0).
            let (_newest_id, _newest_rx) = hub.subscribe();
            assert_eq!(hub.active_subscribers(), MAX_SUBSCRIBERS);
            assert_eq!(
                live_rxs[0].try_recv(),
                Err(flume::TryRecvError::Disconnected)
            );
            // Drop half and verify disconnected ones are pruned cleanly without evicting live ones.
            live_rxs.drain(0..10);
            let (_extra_id, extra_rx) = hub.subscribe();
            assert!(hub.active_subscribers() <= MAX_SUBSCRIBERS);
            assert_eq!(extra_rx.try_recv(), Err(flume::TryRecvError::Empty));
            hub.close_subscribers();
            assert_eq!(hub.active_subscribers(), 0);
        }

        // 3. style_overrides_by_uid eviction removes stored uid even if CodeMap is detached later.
        let cm = CodeMap::from_json_str(
            &serde_json::json!({
                "version": 1,
                "buildId": "0000000000000000",
                "engine": "iced",
                "nodes": [
                    {
                        "uid": 99,
                        "id": "page:Secret#99",
                        "scope": "page:Secret",
                        "tag": "Box",
                        "componentStack": ["Secret"],
                        "clipChildren": false,
                        "props": {},
                        "hasDark": false,
                        "hasHover": false,
                        "dataAttrs": []
                    }
                ]
            })
            .to_string(),
        )
        .expect("parse codemap");
        hub.attach_codemap(cm).expect("attach codemap");
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Secret#99".into(),
            patch: StyleOverride {
                bg: Some("#ff0000".into()),
                ..Default::default()
            },
        });
        assert!(hub.style_override_by_uid(99).is_some());
        // Detach codemap before eviction: stored (node_id, Some(99)) in style_override_order
        // MUST still evict uid 99 from style_overrides_by_uid!
        hub.write_codemap().codemap = None;
        let _ = hub.drain_commands();
        for idx in 0..MAX_STYLE_OVERRIDES {
            hub.apply_command(DevToolsCommand::SetStyleOverride {
                node_id: format!("fill-{idx:04}"),
                patch: StyleOverride {
                    bg: Some("#111111".into()),
                    ..Default::default()
                },
            });
            let _ = hub.drain_commands();
        }
        assert!(
            !hub.read_state().style_overrides_by_uid.contains_key(&99),
            "stored uid must be evicted even without a codemap"
        );
    }

    #[test]
    fn hub_records_frame_timings_only_when_active_and_exposes_diagnostics() {
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
        let hub = DevToolsHub::with_build_id("gpui", "Diagnostics", 0x55);
        // Dormant fast-path ignores frame timing recordings.
        hub.record_frame_duration_us(20_000);
        let dormant_diag = hub.diagnostics_snapshot();
        assert_eq!(dormant_diag.frame_count, 0);
        assert_eq!(dormant_diag.slow_frame_count, 0);
        assert_eq!(dormant_diag.window_count, 0);
        assert_eq!(dormant_diag.recorder_bytes, 0);

        // Activate via inspector guard and record a mix of fast and janky (>16.67ms) frames.
        let _guard = hub.register_inspector_active();
        hub.begin_frame_nodes(640.0, 480.0);
        hub.record_node_bounds(LiveNodeBounds {
            uid: 1,
            loop_key: None,
            parent_idx: None,
            node_id: "root".into(),
            test_id: None,
            tag: None,
            text: None,
            window_label: "main".into(),
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 480.0,
            clip_children: false,
        });
        hub.commit_frame_nodes();
        let _ = hub.apply_command(DevToolsCommand::ThemeSet {
            mode: "light".into(),
        });

        for &us in &[4_000_u64, 8_000, 10_000, 25_000] {
            hub.record_frame_duration_us(us);
        }
        hub.start_recording(RecorderConfig::default());
        let png = encode_rgba_to_png(2, 2, &[0xffu8; 16]).expect("encode png");
        hub.record_frame_png(2, 2, &png);

        let diag = hub.diagnostics_snapshot();
        assert_eq!(diag.frame_count, 4);
        assert!((diag.avg_frame_ms - 11.75).abs() < 0.01);
        assert!((diag.max_frame_ms - 25.0).abs() < 0.01);
        assert!((diag.p95_frame_ms - 25.0).abs() < 0.01);
        assert_eq!(diag.slow_frame_count, 1);
        assert!((diag.jank_threshold_ms - JANK_THRESHOLD_MS).abs() < 0.01);
        assert_eq!(diag.total_live_nodes, 1);
        assert_eq!(diag.window_count, 1);
        assert_eq!(hub.window_count(), 1);
        assert!(diag.pending_commands >= 1);
        assert!(diag.recorder_bytes > 0);
        assert_eq!(diag.recorder_bytes, hub.recorder_bytes());
        assert!(hub.uptime_ms() <= diag.uptime_ms + 50);
    }

    #[test]
    fn hub_recovers_from_poisoned_internal_locks_without_panicking() {
        let hub = DevToolsHub::new("gpui", "Poison Resilience", "{}");
        let hub_clone = Arc::clone(&hub);
        let res = std::thread::spawn(move || {
            let _state = hub_clone.state.write().expect("lock state");
            let _nodes = hub_clone.live_nodes.lock().expect("lock nodes");
            panic!("simulated render-thread panic while holding hub locks");
        })
        .join();
        assert!(res.is_err());
        assert!(hub.state.is_poisoned());
        assert!(hub.live_nodes.is_poisoned());

        // Subsequent reads/writes recover cleanly instead of cascading panics.
        hub.update_state("recovered".into(), String::new(), String::new());
        assert_eq!(hub.snapshot().page_state_debug, "recovered");
        hub.begin_frame_nodes(100.0, 100.0);
        hub.commit_frame_nodes();
        assert_eq!(hub.frame_seq(), 1);
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "server"))]
    #[test]
    fn hub_async_frame_wait_async_screenshot_and_background_export_guard() {
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");

        rt.block_on(async {
            let hub = DevToolsHub::new("gpui", "Async Hub", "{}");

            // 1. wait_for_command_frame_async wakes cleanly on commit_frame_nodes.
            let poller = hub.register_live_poller();
            let (_snap, cmd_id, seq_before) = hub
                .apply_command_tracked(DevToolsCommand::ThemeSet {
                    mode: "light".into(),
                })
                .expect("enqueue ThemeSet");
            let hub_driver = Arc::clone(&hub);
            let driver = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(15)).await;
                let _ = hub_driver.drain_commands();
                hub_driver.begin_frame_nodes(200.0, 100.0);
                hub_driver.commit_frame_nodes();
            });
            assert!(
                hub.wait_for_command_frame_async(cmd_id, seq_before, Duration::from_secs(1))
                    .await,
                "async frame waiter must wake when post-drain frame commits"
            );
            driver.await.expect("join driver");

            // Timeout returns false cleanly when no new frame arrives.
            let (_snap2, cmd_id2, seq2) = hub
                .apply_command_tracked(DevToolsCommand::ClearLogs)
                .expect("enqueue ClearLogs");
            assert!(
                !hub.wait_for_command_frame_async(cmd_id2, seq2, Duration::from_millis(25))
                    .await
            );

            // 2. request_screenshot_async receives PNG from live poller without blocking an OS thread.
            let expected_png = encode_rgba_to_png(4, 4, &[0x33u8; 64]).expect("png");
            let png_for_poller = expected_png.clone();
            let hub_poller = Arc::clone(&hub);
            let responder = tokio::spawn(async move {
                for _ in 0..50 {
                    let reqs = hub_poller.drain_screenshot_requests_for_window("main");
                    if !reqs.is_empty() {
                        for req in reqs {
                            req.respond(Ok(png_for_poller.clone()));
                        }
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            let captured = hub
                .request_screenshot_async(Some("main"), Duration::from_secs(1))
                .await
                .expect("async screenshot capture");
            responder.await.expect("join responder");
            assert_eq!(captured, expected_png);
            drop(poller);

            // 3. ExportCoordinator rejects overlapping concurrent background exports cleanly.
            let (entered_tx, entered_rx) = flume::bounded(1);
            let (release_tx, release_rx) = flume::bounded(1);
            let blocker = hub
                .export_coordinator()
                .submit_exclusive(None, move |_cancel| {
                    let _ = entered_tx.send(());
                    let _ = release_rx.recv();
                    Ok(())
                })
                .expect("reserve exclusive export slot");
            entered_rx.recv().expect("export worker entered");
            assert!(hub.is_background_export_in_progress());
            hub.spawn_background_export("mp4".into(), None, true);
            assert_eq!(
                hub.recorder_status().last_export_error.as_deref(),
                Some("another recording export is already in progress")
            );
            release_tx.send(()).expect("release blocker");
            blocker.wait().expect("blocker completed");
            assert!(!hub.is_background_export_in_progress());
        });
    }

    #[test]
    fn hub_active_transitions_and_drop_refcount_chart_debug_gate_and_preserve_viewport() {
        #[cfg(not(target_arch = "wasm32"))]
        let _rt_guard = crate::test_support::RuntimeDebugGuard::lock();
        chart_debug::reset_chart_debug_active();

        let hub_a = DevToolsHub::with_build_id("gpui", "Chart Gate A", 0x11);
        let hub_b = DevToolsHub::with_build_id("iced", "Chart Gate B", 0x22);
        assert!(!*lock_or_recover(&hub_a.chart_debug_registered));
        assert!(!*lock_or_recover(&hub_b.chart_debug_registered));

        // Known non-zero window viewport before first draw must not be overwritten by 0x0 upsert.
        hub_a.upsert_window_info(LiveWindowInfo {
            label: "main".into(),
            title: "Chart Gate A".into(),
            route: "/".into(),
            visible: true,
            focused: true,
            viewport_width: 960.0,
            viewport_height: 600.0,
            frame_seq: 0,
            page_state_debug: String::new(),
        });
        hub_a.upsert_window_info(LiveWindowInfo {
            label: "main".into(),
            title: "Chart Gate A Updated".into(),
            route: "/next".into(),
            visible: true,
            focused: true,
            viewport_width: 0.0,
            viewport_height: 0.0,
            frame_seq: 0,
            page_state_debug: String::new(),
        });
        let wins = hub_a.live_windows();
        assert_eq!(
            (
                wins.windows[0].viewport_width,
                wins.windows[0].viewport_height
            ),
            (960.0, 600.0)
        );

        let inspector_a = hub_a.register_inspector_active();
        assert!(*lock_or_recover(&hub_a.chart_debug_registered));
        assert!(chart_debug::active_chart_debug_count() >= 1);
        assert!(chart_debug::is_chart_debug_active());

        // Activating a second hub increments refcount; deactivating hub_a keeps chart_debug active.
        hub_b.set_inspection_active(true);
        assert!(*lock_or_recover(&hub_b.chart_debug_registered));
        assert!(chart_debug::active_chart_debug_count() >= 2);
        drop(inspector_a);
        assert!(!hub_a.is_active());
        assert!(!*lock_or_recover(&hub_a.chart_debug_registered));
        assert!(chart_debug::active_chart_debug_count() >= 1);
        assert!(chart_debug::is_chart_debug_active());

        // Dropping an active hub without explicitly deactivating it releases its refcount slot cleanly.
        drop(hub_b);
    }
}
