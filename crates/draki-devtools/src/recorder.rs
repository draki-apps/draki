//! Test recorder core, trace bundle persistence, pointer trail overlay state, and Playwright-style guard.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use web_time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::compositor::{VideoFormat, export_video_with_ffmpeg_cancellable, is_ffmpeg_available};
use crate::hub::DevToolsHub;
use crate::protocol::ActionLogEntry;

/// Schema version written into `.draki-trace.json` bundles.
pub const TRACE_BUNDLE_VERSION: u32 = 1;
/// Default frame capture rate when recording.
pub const DEFAULT_RECORDER_FPS: u32 = 15;
/// Default bounded frame capacity retained in memory.
pub const DEFAULT_MAX_FRAMES: usize = 900;
/// Default bounded input event capacity retained in memory.
pub const DEFAULT_MAX_EVENTS: usize = 20_000;
/// Hard cap on total base64 PNG bytes retained across all recorded frames (oldest evicted first).
pub const MAX_RECORDER_TOTAL_BYTES: usize = 64 * 1024 * 1024;
/// Replacement text used when redacting typed key labels in release `read_only` traces.
pub const REDACTED_KEY_LABEL: &str = "[redacted]";
/// Replacement text used when redacting keystrokes or `InsertText` payloads while a masked
/// (`<Input secure>`) field has keyboard focus.
pub const REDACTED_SECRET_INPUT: &str = "••••";
/// Minimum interval between stored `PointerMove` events in the trace log.
pub const POINTER_MOVE_THROTTLE_MS: u64 = 12;
/// Lifetime of pointer trail samples in milliseconds.
pub const TRAIL_LIFETIME_MS: u64 = 500;
/// Lifetime of click ripple animations in milliseconds.
pub const RIPPLE_LIFETIME_MS: u64 = 650;
/// Lifetime of keypress HUD badges in milliseconds.
pub const KEY_BADGE_LIFETIME_MS: u64 = 1_400;

const MAX_TRAIL_POINTS: usize = 64;
const MAX_LIVE_RIPPLES: usize = 16;
const MAX_LIVE_KEYS: usize = 6;
const LIVE_NOTIFY_INTERVAL: Duration = Duration::from_millis(250);

/// Mouse button associated with pointer press/release events and ripple styling.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    #[default]
    Left,
    Right,
    Middle,
    Other,
}

/// Discriminated input event captured during a recording session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordedInputKind {
    PointerMove {
        x: f32,
        y: f32,
    },
    PointerDown {
        x: f32,
        y: f32,
        button: PointerButton,
        click_index: u32,
    },
    PointerUp {
        x: f32,
        y: f32,
        button: PointerButton,
    },
    PointerScroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    KeyDown {
        key: String,
        modifiers: Vec<String>,
    },
    KeyUp {
        key: String,
    },
}

/// Single timestamped input event recorded in a Draki trace bundle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedInputEvent {
    pub t_ms: u64,
    #[serde(flatten)]
    pub event: RecordedInputKind,
    pub route: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_node: Option<String>,
}

/// Single PNG-encoded frame captured during a recording session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedFrame {
    pub seq: u64,
    pub t_ms: u64,
    pub width: u32,
    pub height: u32,
    pub route: String,
    pub png_base64: String,
}

/// Configuration for a recording session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecorderConfig {
    pub fps: u32,
    pub show_overlay: bool,
    pub draw_cursor_in_video: bool,
    pub max_frames: usize,
    pub max_events: usize,
    pub output_dir: Option<PathBuf>,
}

impl Default for RecorderConfig {
    fn default() -> Self {
        Self {
            fps: DEFAULT_RECORDER_FPS,
            show_overlay: true,
            draw_cursor_in_video: true,
            max_frames: DEFAULT_MAX_FRAMES,
            max_events: DEFAULT_MAX_EVENTS,
            output_dir: None,
        }
    }
}

impl RecorderConfig {
    pub fn normalized(mut self) -> Self {
        self.fps = self.fps.clamp(1, 60);
        self.max_frames = self.max_frames.max(1);
        self.max_events = self.max_events.max(1);
        self
    }
}

/// Live recorder status embedded in `DevToolsSnapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecorderStatusSnapshot {
    pub recording: bool,
    pub overlay_enabled: bool,
    pub fps: u32,
    pub started_at_ms: Option<u64>,
    pub duration_ms: u64,
    pub frame_count: usize,
    pub event_count: usize,
    pub click_count: u32,
    pub last_export_path: Option<String>,
    pub last_export_error: Option<String>,
    pub ffmpeg_available: bool,
}

impl Default for RecorderStatusSnapshot {
    fn default() -> Self {
        Self {
            recording: false,
            overlay_enabled: false,
            fps: DEFAULT_RECORDER_FPS,
            started_at_ms: None,
            duration_ms: 0,
            frame_count: 0,
            event_count: 0,
            click_count: 0,
            last_export_path: None,
            last_export_error: None,
            ffmpeg_available: false,
        }
    }
}

/// Single cursor sample along the fading mouse trail.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrailPoint {
    pub x: f32,
    pub y: f32,
    pub age_ms: u64,
}

/// Expanding click ripple visual state.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClickRipple {
    pub x: f32,
    pub y: f32,
    pub button: PointerButton,
    pub click_index: u32,
    pub age_ms: u64,
}

/// Keypress HUD pill entry shown on overlay/replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBadge {
    pub label: String,
    pub age_ms: u64,
}

/// Instantaneous pointer overlay state consumed by native canvas overlays and the software compositor.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LivePointerTrailState {
    pub overlay_enabled: bool,
    pub recording: bool,
    pub cursor: Option<(f32, f32)>,
    pub trail: Vec<TrailPoint>,
    pub ripples: Vec<ClickRipple>,
    pub recent_keys: Vec<KeyBadge>,
}

/// Complete portable Playwright-style trace bundle (`.draki-trace.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrakiTraceBundle {
    pub version: u32,
    pub engine: String,
    pub app_title: String,
    pub fps: u32,
    pub duration_ms: u64,
    pub viewport: (u32, u32),
    pub events: Vec<RecordedInputEvent>,
    pub actions: Vec<ActionLogEntry>,
    pub frames: Vec<RecordedFrame>,
}

impl DrakiTraceBundle {
    /// Serializes this trace bundle to a compact JSON string.
    pub fn to_json_string(&self) -> io::Result<String> {
        serde_json::to_string(self).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    pub fn save_to_path(&self, path: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec(self)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        crate::security::write_file_atomically_no_symlink(path, &bytes)
    }

    pub fn load_from_path(path: &Path) -> io::Result<Self> {
        let bytes = std::fs::read(path)?;
        serde_json::from_slice(&bytes)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    pub fn overlay_at_time(&self, t_ms: u64) -> LivePointerTrailState {
        build_overlay_at_time(&self.events, t_ms)
    }

    /// Replaces every `KeyDown`/`KeyUp` key label and modifier list with [`REDACTED_KEY_LABEL`]
    /// so text typed by users (for example passwords) never leaks through release traces.
    pub fn redact_key_input(&mut self) {
        for ev in &mut self.events {
            match &mut ev.event {
                RecordedInputKind::KeyDown { key, modifiers } => {
                    *key = REDACTED_KEY_LABEL.to_string();
                    modifiers.clear();
                }
                RecordedInputKind::KeyUp { key } => {
                    *key = REDACTED_KEY_LABEL.to_string();
                }
                _ => {}
            }
        }
    }

    /// Drops the oldest frames until the summed base64 payload fits within `max_frame_bytes`,
    /// returning the number of frames dropped. Keeps responses under the transport frame limit.
    pub fn truncate_frames_to_budget(&mut self, max_frame_bytes: usize) -> usize {
        let mut total: usize = self.frames.iter().map(|f| f.png_base64.len()).sum();
        let mut dropped = 0;
        while total > max_frame_bytes && !self.frames.is_empty() {
            let removed = self.frames.remove(0);
            total = total.saturating_sub(removed.png_base64.len());
            dropped += 1;
        }
        dropped
    }
}

/// Reconstructs the pointer cursor, fading trail, active click ripples, and key badges at `t_ms`.
pub fn build_overlay_at_time(events: &[RecordedInputEvent], t_ms: u64) -> LivePointerTrailState {
    let mut cursor: Option<(f32, f32)> = None;
    let mut trail: VecDeque<TrailPoint> = VecDeque::new();
    let mut ripples: VecDeque<ClickRipple> = VecDeque::new();
    let mut recent_keys: VecDeque<KeyBadge> = VecDeque::new();

    for ev in events {
        if ev.t_ms > t_ms {
            continue;
        }
        let age_ms = t_ms - ev.t_ms;
        match &ev.event {
            RecordedInputKind::PointerMove { x, y } => {
                if x.is_finite() && y.is_finite() {
                    cursor = Some((*x, *y));
                    if age_ms <= TRAIL_LIFETIME_MS {
                        push_bounded(
                            &mut trail,
                            TrailPoint {
                                x: *x,
                                y: *y,
                                age_ms,
                            },
                            MAX_TRAIL_POINTS,
                        );
                    }
                }
            }
            RecordedInputKind::PointerDown {
                x,
                y,
                button,
                click_index,
            } => {
                if x.is_finite() && y.is_finite() {
                    cursor = Some((*x, *y));
                    if age_ms <= TRAIL_LIFETIME_MS {
                        push_bounded(
                            &mut trail,
                            TrailPoint {
                                x: *x,
                                y: *y,
                                age_ms,
                            },
                            MAX_TRAIL_POINTS,
                        );
                    }
                    if age_ms <= RIPPLE_LIFETIME_MS {
                        push_bounded(
                            &mut ripples,
                            ClickRipple {
                                x: *x,
                                y: *y,
                                button: *button,
                                click_index: *click_index,
                                age_ms,
                            },
                            MAX_LIVE_RIPPLES,
                        );
                    }
                }
            }
            RecordedInputKind::PointerUp { x, y, .. }
            | RecordedInputKind::PointerScroll { x, y, .. } => {
                if x.is_finite() && y.is_finite() {
                    cursor = Some((*x, *y));
                }
            }
            RecordedInputKind::KeyDown { key, modifiers } => {
                if age_ms <= KEY_BADGE_LIFETIME_MS {
                    let label = format_key_badge(key, modifiers);
                    if !label.is_empty() {
                        if label == REDACTED_SECRET_INPUT
                            && let Some(back) = recent_keys.back_mut()
                            && back.label == REDACTED_SECRET_INPUT
                        {
                            back.age_ms = age_ms;
                        } else {
                            push_bounded(
                                &mut recent_keys,
                                KeyBadge { label, age_ms },
                                MAX_LIVE_KEYS,
                            );
                        }
                    }
                }
            }
            RecordedInputKind::KeyUp { .. } => {}
        }
    }

    LivePointerTrailState {
        overlay_enabled: true,
        recording: false,
        cursor,
        trail: trail.into_iter().collect(),
        ripples: ripples.into_iter().collect(),
        recent_keys: recent_keys.into_iter().collect(),
    }
}

/// Environment-driven auto-recording and overlay settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvRecordSettings {
    pub auto_start: bool,
    pub fps: u32,
    pub overlay: bool,
    pub output_path: Option<PathBuf>,
}

impl EnvRecordSettings {
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub(crate) fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let record_flag = get("DRAKI_DEVTOOLS_RECORD").is_some_and(|v| is_truthy(&v));
        let output_path = get("DRAKI_DEVTOOLS_RECORD_OUT")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let auto_start = record_flag || output_path.is_some();

        let fps = get("DRAKI_DEVTOOLS_RECORD_FPS")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|v| v.clamp(1, 60))
            .unwrap_or(DEFAULT_RECORDER_FPS);

        let overlay = match get("DRAKI_DEVTOOLS_OVERLAY")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        {
            Some(v) => is_truthy(&v),
            None => auto_start,
        };

        Self {
            auto_start,
            fps,
            overlay,
            output_path,
        }
    }
}

/// Controls when `TestRecorderGuard` persists recorded artifacts on drop/finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetainPolicy {
    OnFailure,
    Always,
    Never,
}

/// Options configuring a Playwright-style `TestRecorderGuard`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestRecordOptions {
    pub name: String,
    pub output_dir: PathBuf,
    pub retain: RetainPolicy,
    pub fps: u32,
    pub draw_cursor: bool,
    pub export_trace: bool,
    pub export_mp4: bool,
    pub export_gif: bool,
}

impl Default for TestRecordOptions {
    fn default() -> Self {
        Self {
            name: "test".to_string(),
            output_dir: std::env::temp_dir().join("draki-test-artifacts"),
            retain: RetainPolicy::OnFailure,
            fps: DEFAULT_RECORDER_FPS,
            draw_cursor: true,
            export_trace: true,
            export_mp4: false,
            export_gif: false,
        }
    }
}

/// RAII test recording guard that starts recording immediately and conditionally exports
/// trace/video artifacts on finish or unwinding drop based on `RetainPolicy`.
pub struct TestRecorderGuard {
    hub: Arc<DevToolsHub>,
    options: TestRecordOptions,
    failed: bool,
    finished: bool,
}

impl TestRecorderGuard {
    pub fn start(hub: Arc<DevToolsHub>, options: TestRecordOptions) -> Self {
        hub.start_recording(RecorderConfig {
            fps: options.fps,
            show_overlay: options.draw_cursor,
            draw_cursor_in_video: options.draw_cursor,
            output_dir: Some(options.output_dir.clone()),
            ..RecorderConfig::default()
        });
        Self {
            hub,
            options,
            failed: false,
            finished: false,
        }
    }

    pub fn mark_failed(&mut self) {
        self.failed = true;
    }

    pub fn finish(mut self) -> Vec<PathBuf> {
        self.finalize()
    }

    fn finalize(&mut self) -> Vec<PathBuf> {
        if self.finished {
            return Vec::new();
        }
        self.finished = true;

        let should_retain = match self.options.retain {
            RetainPolicy::Always => true,
            RetainPolicy::Never => false,
            RetainPolicy::OnFailure => self.failed || std::thread::panicking(),
        };

        if !should_retain {
            self.hub.stop_and_clear_recording();
            return Vec::new();
        }

        let bundle = self.hub.stop_recording();
        let output_dir = self.options.output_dir.clone();
        let safe_name = sanitize_filename(&self.options.name);
        let export_trace = self.options.export_trace;
        let export_mp4 = self.options.export_mp4;
        let export_gif = self.options.export_gif;
        let draw_cursor = self.options.draw_cursor;

        self.hub
            .export_coordinator()
            .run_queued_blocking(None, move |cancel| {
                std::fs::create_dir_all(&output_dir)
                    .map_err(|err| format!("failed to create test output dir: {err}"))?;
                let mut written = Vec::new();

                if export_trace && !cancel.is_cancelled() {
                    let trace_path = output_dir.join(format!("{safe_name}.draki-trace.json"));
                    if bundle.save_to_path(&trace_path).is_ok() {
                        written.push(trace_path);
                    }
                }

                if export_mp4
                    && !bundle.frames.is_empty()
                    && !cancel.is_cancelled()
                    && is_ffmpeg_available()
                {
                    let mp4_path = output_dir.join(format!("{safe_name}.mp4"));
                    if let Ok(saved) = export_video_with_ffmpeg_cancellable(
                        &bundle,
                        &mp4_path,
                        VideoFormat::Mp4,
                        draw_cursor,
                        Some(cancel),
                    ) {
                        written.push(saved);
                    }
                }

                if export_gif
                    && !bundle.frames.is_empty()
                    && !cancel.is_cancelled()
                    && is_ffmpeg_available()
                {
                    let gif_path = output_dir.join(format!("{safe_name}.gif"));
                    if let Ok(saved) = export_video_with_ffmpeg_cancellable(
                        &bundle,
                        &gif_path,
                        VideoFormat::Gif,
                        draw_cursor,
                        Some(cancel),
                    ) {
                        written.push(saved);
                    }
                }

                Ok(written)
            })
            .unwrap_or_default()
    }
}

impl Drop for TestRecorderGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // A panic inside Drop while already unwinding aborts the process.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.finalize();
            }));
        } else {
            let _ = self.finalize();
        }
    }
}

struct TimedPoint {
    x: f32,
    y: f32,
    at: Instant,
}

struct TimedRipple {
    x: f32,
    y: f32,
    button: PointerButton,
    click_index: u32,
    at: Instant,
}

struct TimedKey {
    label: String,
    at: Instant,
}

/// Internal recorder buffer owned by `DevToolsHub` behind a dedicated `Mutex`.
pub(crate) struct RecorderStore {
    config: RecorderConfig,
    recording: bool,
    overlay_enabled: bool,
    started_at: Option<Instant>,
    started_at_unix_ms: Option<u64>,
    stopped_duration_ms: u64,
    current_route: String,
    viewport: (u32, u32),
    events: VecDeque<RecordedInputEvent>,
    frames: VecDeque<RecordedFrame>,
    total_frame_bytes: usize,
    max_total_bytes: usize,
    next_frame_seq: u64,
    click_count: u32,
    live_click_seq: u32,
    last_move_recorded_at: Option<Instant>,
    last_notify_at: Option<Instant>,
    live_cursor: Option<(f32, f32)>,
    live_trail: VecDeque<TimedPoint>,
    live_ripples: VecDeque<TimedRipple>,
    live_keys: VecDeque<TimedKey>,
    last_export_path: Option<String>,
    last_export_error: Option<String>,
}

impl RecorderStore {
    pub(crate) fn new(initial_route: String) -> Self {
        Self {
            config: RecorderConfig::default(),
            recording: false,
            overlay_enabled: false,
            started_at: None,
            started_at_unix_ms: None,
            stopped_duration_ms: 0,
            current_route: initial_route,
            viewport: (0, 0),
            events: VecDeque::new(),
            frames: VecDeque::new(),
            total_frame_bytes: 0,
            max_total_bytes: MAX_RECORDER_TOTAL_BYTES,
            next_frame_seq: 1,
            click_count: 0,
            live_click_seq: 0,
            last_move_recorded_at: None,
            last_notify_at: None,
            live_cursor: None,
            live_trail: VecDeque::new(),
            live_ripples: VecDeque::new(),
            live_keys: VecDeque::new(),
            last_export_path: None,
            last_export_error: None,
        }
    }

    pub(crate) fn set_current_route(&mut self, route: String) {
        self.current_route = route;
    }

    pub(crate) fn config(&self) -> RecorderConfig {
        self.config.clone()
    }

    pub(crate) fn fps(&self) -> u32 {
        self.config.fps
    }

    pub(crate) fn output_dir(&self) -> Option<PathBuf> {
        self.config.output_dir.clone()
    }

    /// Total base64 PNG bytes retained across stored frames.
    pub(crate) fn total_frame_bytes(&self) -> usize {
        self.total_frame_bytes
    }

    /// Overrides the total frame byte budget (tests and embedders with tighter memory limits).
    #[cfg(test)]
    pub(crate) fn set_max_total_bytes(&mut self, max_total_bytes: usize) {
        self.max_total_bytes = max_total_bytes.max(1);
        self.evict_frames_over_budget();
    }

    fn evict_frames_over_budget(&mut self) {
        let max_frames = self.config.max_frames.max(1);
        while self.frames.len() > max_frames || self.total_frame_bytes > self.max_total_bytes {
            let Some(old) = self.frames.pop_front() else {
                break;
            };
            self.total_frame_bytes = self.total_frame_bytes.saturating_sub(old.png_base64.len());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn latest_frame_png_base64(&self) -> Option<String> {
        self.frames.back().map(|f| f.png_base64.clone())
    }

    pub(crate) fn start(&mut self, config: RecorderConfig) {
        let config = config.normalized();
        self.overlay_enabled = config.show_overlay;
        self.config = config;
        self.recording = true;
        self.started_at = Some(Instant::now());
        self.started_at_unix_ms = Some(now_unix_ms());
        self.stopped_duration_ms = 0;
        self.viewport = (0, 0);
        self.events.clear();
        self.frames.clear();
        self.total_frame_bytes = 0;
        self.next_frame_seq = 1;
        self.click_count = 0;
        self.live_click_seq = 0;
        self.last_move_recorded_at = None;
        self.last_notify_at = None;
        self.live_trail.clear();
        self.live_ripples.clear();
        self.live_keys.clear();
        self.last_export_error = None;
    }

    pub(crate) fn stop(&mut self) {
        if self.recording {
            self.stopped_duration_ms = self.current_duration_ms();
            self.recording = false;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.viewport = (0, 0);
        self.events.clear();
        self.frames.clear();
        self.total_frame_bytes = 0;
        self.next_frame_seq = 1;
        self.click_count = 0;
        self.live_click_seq = 0;
        self.stopped_duration_ms = 0;
        self.last_move_recorded_at = None;
        self.last_notify_at = None;
        self.live_trail.clear();
        self.live_ripples.clear();
        self.live_keys.clear();
        self.last_export_path = None;
        self.last_export_error = None;
        if self.recording {
            self.started_at = Some(Instant::now());
            self.started_at_unix_ms = Some(now_unix_ms());
        } else {
            self.started_at = None;
            self.started_at_unix_ms = None;
        }
    }

    pub(crate) fn set_overlay_enabled(&mut self, enabled: bool) {
        self.overlay_enabled = enabled;
        self.config.show_overlay = enabled;
        if !enabled && !self.recording {
            self.live_trail.clear();
            self.live_ripples.clear();
            self.live_keys.clear();
        }
    }

    pub(crate) fn set_export_result(&mut self, result: Result<&Path, &str>) {
        match result {
            Ok(path) => {
                self.last_export_path = Some(path.display().to_string());
                self.last_export_error = None;
            }
            Err(err) => {
                self.last_export_error = Some(err.to_string());
            }
        }
    }

    pub(crate) fn record_pointer_move_at(&mut self, x: f32, y: f32, now: Instant) {
        if !x.is_finite() || !y.is_finite() || (!self.recording && !self.overlay_enabled) {
            return;
        }
        self.live_cursor = Some((x, y));
        self.prune_live(now);
        push_bounded(
            &mut self.live_trail,
            TimedPoint { x, y, at: now },
            MAX_TRAIL_POINTS,
        );

        if !self.recording {
            return;
        }

        let throttled = self.last_move_recorded_at.is_some_and(|prev| {
            now.duration_since(prev) < Duration::from_millis(POINTER_MOVE_THROTTLE_MS)
        });
        if throttled {
            return;
        }

        self.last_move_recorded_at = Some(now);
        self.push_event(RecordedInputKind::PointerMove { x, y }, None);
    }

    pub(crate) fn record_pointer_down(
        &mut self,
        x: f32,
        y: f32,
        button: PointerButton,
        target_node: Option<String>,
    ) -> bool {
        if !x.is_finite() || !y.is_finite() || (!self.recording && !self.overlay_enabled) {
            return false;
        }
        let now = Instant::now();
        self.live_cursor = Some((x, y));
        self.prune_live(now);
        push_bounded(
            &mut self.live_trail,
            TimedPoint { x, y, at: now },
            MAX_TRAIL_POINTS,
        );

        let click_index = if self.recording {
            self.click_count = self.click_count.saturating_add(1);
            self.live_click_seq = self.click_count;
            self.click_count
        } else {
            self.live_click_seq = self.live_click_seq.saturating_add(1);
            self.live_click_seq
        };

        push_bounded(
            &mut self.live_ripples,
            TimedRipple {
                x,
                y,
                button,
                click_index,
                at: now,
            },
            MAX_LIVE_RIPPLES,
        );

        if self.recording {
            self.push_event(
                RecordedInputKind::PointerDown {
                    x,
                    y,
                    button,
                    click_index,
                },
                target_node,
            );
            return true;
        }
        false
    }

    pub(crate) fn record_pointer_up(&mut self, x: f32, y: f32, button: PointerButton) {
        if !x.is_finite() || !y.is_finite() || (!self.recording && !self.overlay_enabled) {
            return;
        }
        self.live_cursor = Some((x, y));
        if self.recording {
            self.push_event(RecordedInputKind::PointerUp { x, y, button }, None);
        }
    }

    pub(crate) fn record_pointer_scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        if !x.is_finite()
            || !y.is_finite()
            || !dx.is_finite()
            || !dy.is_finite()
            || (!self.recording && !self.overlay_enabled)
        {
            return;
        }
        self.live_cursor = Some((x, y));
        if self.recording {
            self.push_event(RecordedInputKind::PointerScroll { x, y, dx, dy }, None);
        }
    }

    pub(crate) fn record_key_down(&mut self, key: String, modifiers: Vec<String>) {
        if !self.recording && !self.overlay_enabled {
            return;
        }
        let now = Instant::now();
        self.prune_live(now);
        let label = format_key_badge(&key, &modifiers);
        if !label.is_empty() {
            if label == REDACTED_SECRET_INPUT
                && let Some(back) = self.live_keys.back_mut()
                && back.label == REDACTED_SECRET_INPUT
            {
                back.at = now;
            } else {
                push_bounded(
                    &mut self.live_keys,
                    TimedKey { label, at: now },
                    MAX_LIVE_KEYS,
                );
            }
        }
        if self.recording {
            self.push_event(RecordedInputKind::KeyDown { key, modifiers }, None);
        }
    }

    pub(crate) fn record_key_up(&mut self, key: String) {
        if !self.recording {
            return;
        }
        self.push_event(RecordedInputKind::KeyUp { key }, None);
    }

    /// Stores a pre-encoded PNG frame and returns `true` when subscribers should be notified.
    pub(crate) fn push_frame(&mut self, width: u32, height: u32, png_base64: String) -> bool {
        if !self.recording || width == 0 || height == 0 {
            return false;
        }
        let frame_bytes = png_base64.len();
        if frame_bytes > self.max_total_bytes {
            // A single frame larger than the whole budget is never retained.
            return false;
        }
        self.viewport = (width, height);
        let seq = self.next_frame_seq;
        self.next_frame_seq = self.next_frame_seq.saturating_add(1);
        let t_ms = self.elapsed_ms();
        let frame = RecordedFrame {
            seq,
            t_ms,
            width,
            height,
            route: self.current_route.clone(),
            png_base64,
        };
        self.frames.push_back(frame);
        self.total_frame_bytes = self.total_frame_bytes.saturating_add(frame_bytes);
        self.evict_frames_over_budget();

        let now = Instant::now();
        let should_notify = self
            .last_notify_at
            .is_none_or(|prev| now.duration_since(prev) >= LIVE_NOTIFY_INTERVAL);
        if should_notify {
            self.last_notify_at = Some(now);
        }
        should_notify
    }

    pub(crate) fn live_overlay(&mut self) -> LivePointerTrailState {
        let now = Instant::now();
        self.prune_live(now);
        LivePointerTrailState {
            overlay_enabled: self.overlay_enabled,
            recording: self.recording,
            cursor: self.live_cursor,
            trail: self
                .live_trail
                .iter()
                .map(|p| TrailPoint {
                    x: p.x,
                    y: p.y,
                    age_ms: now.duration_since(p.at).as_millis() as u64,
                })
                .collect(),
            ripples: self
                .live_ripples
                .iter()
                .map(|r| ClickRipple {
                    x: r.x,
                    y: r.y,
                    button: r.button,
                    click_index: r.click_index,
                    age_ms: now.duration_since(r.at).as_millis() as u64,
                })
                .collect(),
            recent_keys: self
                .live_keys
                .iter()
                .map(|k| KeyBadge {
                    label: k.label.clone(),
                    age_ms: now.duration_since(k.at).as_millis() as u64,
                })
                .collect(),
        }
    }

    pub(crate) fn status_snapshot(&self, ffmpeg_available: bool) -> RecorderStatusSnapshot {
        RecorderStatusSnapshot {
            recording: self.recording,
            overlay_enabled: self.overlay_enabled,
            fps: self.config.fps,
            started_at_ms: self.started_at_unix_ms,
            duration_ms: self.current_duration_ms(),
            frame_count: self.frames.len(),
            event_count: self.events.len(),
            click_count: self.click_count,
            last_export_path: self.last_export_path.clone(),
            last_export_error: self.last_export_error.clone(),
            ffmpeg_available,
        }
    }

    pub(crate) fn build_trace_bundle(
        &self,
        engine: String,
        app_title: String,
        hub_actions: Vec<ActionLogEntry>,
    ) -> DrakiTraceBundle {
        let actions = match self.started_at_unix_ms {
            Some(start_unix) => hub_actions
                .into_iter()
                .filter(|entry| entry.timestamp_ms >= start_unix)
                .map(|mut entry| {
                    entry.timestamp_ms = entry.timestamp_ms.saturating_sub(start_unix);
                    entry
                })
                .collect(),
            None => Vec::new(),
        };

        let viewport = if self.viewport.0 > 0 && self.viewport.1 > 0 {
            self.viewport
        } else {
            self.frames
                .back()
                .map_or((0, 0), |frame| (frame.width, frame.height))
        };

        DrakiTraceBundle {
            version: TRACE_BUNDLE_VERSION,
            engine,
            app_title,
            fps: self.config.fps,
            duration_ms: self.current_duration_ms(),
            viewport,
            events: self.events.iter().cloned().collect(),
            actions,
            frames: self.frames.iter().cloned().collect(),
        }
    }

    fn push_event(&mut self, event: RecordedInputKind, target_node: Option<String>) {
        let entry = RecordedInputEvent {
            t_ms: self.elapsed_ms(),
            event,
            route: self.current_route.clone(),
            target_node,
        };
        push_bounded(&mut self.events, entry, self.config.max_events);
    }

    fn elapsed_ms(&self) -> u64 {
        self.started_at
            .map_or(0, |start| start.elapsed().as_millis() as u64)
    }

    fn current_duration_ms(&self) -> u64 {
        let last_event_ms = self.events.back().map_or(0, |e| e.t_ms);
        let last_frame_ms = self.frames.back().map_or(0, |f| f.t_ms);
        let content_max = last_event_ms.max(last_frame_ms);
        if self.recording {
            self.elapsed_ms().max(content_max)
        } else {
            self.stopped_duration_ms.max(content_max)
        }
    }

    fn prune_live(&mut self, now: Instant) {
        while self
            .live_trail
            .front()
            .is_some_and(|p| now.duration_since(p.at).as_millis() as u64 > TRAIL_LIFETIME_MS)
        {
            self.live_trail.pop_front();
        }
        while self
            .live_ripples
            .front()
            .is_some_and(|r| now.duration_since(r.at).as_millis() as u64 > RIPPLE_LIFETIME_MS)
        {
            self.live_ripples.pop_front();
        }
        while self
            .live_keys
            .front()
            .is_some_and(|k| now.duration_since(k.at).as_millis() as u64 > KEY_BADGE_LIFETIME_MS)
        {
            self.live_keys.pop_front();
        }
    }
}

/// Resolves the local auto-export target for `DRAKI_DEVTOOLS_RECORD_OUT`.
///
/// Only `.draki-trace.json`/`.json` (trace), `.mp4`, and `.gif` targets are written verbatim.
/// Any other extension (for example `.plist`, `.toml`, `.sh`) or no extension gets
/// `.draki-trace.json` appended so the environment toggle can never overwrite arbitrary files.
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(not(feature = "server"), allow(dead_code))]
pub(crate) fn resolve_auto_export_target(path: &Path) -> (&'static str, PathBuf) {
    if path.is_dir() {
        return ("trace", path.join("recording.draki-trace.json"));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("mp4") => ("mp4", path.to_path_buf()),
        Some("gif") => ("gif", path.to_path_buf()),
        Some("json") => ("trace", path.to_path_buf()),
        _ => {
            let mut raw = path.as_os_str().to_os_string();
            raw.push(".draki-trace.json");
            ("trace", PathBuf::from(raw))
        }
    }
}

pub(crate) fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_start_matches(['_', '-']).trim_end_matches('_');
    if trimmed.is_empty() {
        "recording".to_string()
    } else {
        trimmed.to_string()
    }
}

fn is_modifier_only_key(trimmed: &str) -> bool {
    matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "shift"
            | "shiftleft"
            | "shiftright"
            | "ctrl"
            | "control"
            | "controlleft"
            | "controlright"
            | "alt"
            | "opt"
            | "option"
            | "altleft"
            | "altright"
            | "cmd"
            | "command"
            | "meta"
            | "super"
            | "win"
            | "logo"
            | "platform"
            | "fn"
            | "function"
            | "capslock"
            | "caps_lock"
    )
}

/// Redacts a `KeyDown` / `InsertText` payload when a masked (`<Input secure>`) field has focus.
///
/// Suppresses bare modifier-only presses (`Shift`, `Ctrl`, `Alt`, `Cmd`, `Fn`) so password
/// capitalization or chord structure is never leaked, preserves non-secret form navigation keys
/// (`Enter`, `Tab`, `Escape` without chord modifiers), and replaces every typed character,
/// shifted symbol, space, backspace/delete, paste chord, or multi-character `InsertText` payload
/// with [`REDACTED_SECRET_INPUT`] (`"••••"`) and an empty modifier list.
pub fn redact_masked_key_event(
    key: &str,
    modifiers: &[String],
    text: Option<&str>,
) -> Option<(String, Vec<String>)> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return text
            .is_some_and(|s| !s.is_empty())
            .then(|| (REDACTED_SECRET_INPUT.to_string(), Vec::new()));
    }
    if is_modifier_only_key(trimmed) {
        return None;
    }
    if modifiers.is_empty()
        && (trimmed.eq_ignore_ascii_case("enter")
            || trimmed.eq_ignore_ascii_case("return")
            || trimmed.eq_ignore_ascii_case("tab")
            || trimmed.eq_ignore_ascii_case("escape")
            || trimmed.eq_ignore_ascii_case("esc"))
    {
        return Some((trimmed.to_string(), Vec::new()));
    }
    Some((REDACTED_SECRET_INPUT.to_string(), Vec::new()))
}

/// Redacts a `KeyUp` label when a masked (`<Input secure>`) field has focus.
pub fn redact_masked_key_up(key: &str) -> Option<String> {
    redact_masked_key_event(key, &[], None).map(|(k, _)| k)
}

pub(crate) fn format_key_badge(key: &str, modifiers: &[String]) -> String {
    let key_trimmed = key.trim();
    if key_trimmed.is_empty() {
        return String::new();
    }
    let mut parts: Vec<&str> = Vec::with_capacity(modifiers.len() + 1);
    for m in modifiers {
        let mt = m.trim();
        if !mt.is_empty() && !mt.eq_ignore_ascii_case(key_trimmed) && !parts.contains(&mt) {
            parts.push(mt);
        }
    }
    parts.push(key_trimmed);
    parts.join("+")
}

fn push_bounded<T>(buf: &mut VecDeque<T>, item: T, limit: usize) {
    let cap = limit.max(1);
    while buf.len() >= cap {
        buf.pop_front();
    }
    buf.push_back(item);
}

fn is_truthy(val: &str) -> bool {
    crate::security::is_truthy_env(val)
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDirGuard;
    use std::collections::HashMap;

    #[test]
    fn pointer_move_throttling_collapses_within_window_without_dropping_live_trail() {
        let mut store = RecorderStore::new("/".into());
        store.start(RecorderConfig::default());

        let t0 = Instant::now();
        store.record_pointer_move_at(10.0, 20.0, t0);
        store.record_pointer_move_at(25.0, 35.0, t0 + Duration::from_millis(5));
        store.record_pointer_move_at(
            40.0,
            50.0,
            t0 + Duration::from_millis(POINTER_MOVE_THROTTLE_MS - 1),
        );

        // Only the first move is stored in the trace, while live overlay tracks all 3 points.
        assert_eq!(store.status_snapshot(false).event_count, 1);
        assert_eq!(store.live_cursor, Some((40.0, 50.0)));
        assert_eq!(store.live_trail.len(), 3);

        // At exact throttle boundary (12ms), the next move is recorded.
        store.record_pointer_move_at(
            60.0,
            70.0,
            t0 + Duration::from_millis(POINTER_MOVE_THROTTLE_MS),
        );
        assert_eq!(store.status_snapshot(false).event_count, 2);
        let bundle = store.build_trace_bundle("iced".into(), "Unit".into(), vec![]);
        assert_eq!(
            bundle.events.iter().map(|e| &e.event).collect::<Vec<_>>(),
            vec![
                &RecordedInputKind::PointerMove { x: 10.0, y: 20.0 },
                &RecordedInputKind::PointerMove { x: 60.0, y: 70.0 },
            ]
        );
    }

    #[test]
    fn click_counting_and_bounded_frame_and_event_eviction() {
        let hub = DevToolsHub::new("iced", "Recorder Unit", "{}");
        hub.start_recording(RecorderConfig {
            fps: 15,
            show_overlay: true,
            draw_cursor_in_video: true,
            max_frames: 3,
            max_events: 5,
            output_dir: None,
        });

        for i in 0..6 {
            hub.record_pointer_down(
                100.0 + i as f32 * 5.0,
                120.0,
                PointerButton::Left,
                Some(format!("btn-{i}")),
            );
        }

        let rgba = vec![0x33u8; 4 * 4 * 4];
        for _ in 0..5 {
            hub.record_frame_rgba(4, 4, &rgba);
        }

        let status = hub.recorder_status();
        assert!(status.recording);
        assert_eq!(status.click_count, 6);
        assert_eq!(status.event_count, 5);
        assert_eq!(status.frame_count, 3);

        let bundle = hub.stop_recording();
        assert_eq!(bundle.events.len(), 5);
        assert_eq!(bundle.frames.len(), 3);
        assert_eq!(bundle.frames[0].seq, 3);
        assert_eq!(bundle.frames[2].seq, 5);

        match &bundle.events.first().expect("first event").event {
            RecordedInputKind::PointerDown { click_index, .. } => assert_eq!(*click_index, 2),
            other => panic!("expected PointerDown #2, got {other:?}"),
        }
        match &bundle.events.last().expect("last event").event {
            RecordedInputKind::PointerDown { click_index, .. } => assert_eq!(*click_index, 6),
            other => panic!("expected PointerDown #6, got {other:?}"),
        }
    }

    #[test]
    fn build_overlay_at_time_ages_trail_ripples_keys_and_ignores_non_finite() {
        let events = vec![
            RecordedInputEvent {
                t_ms: 100,
                event: RecordedInputKind::PointerMove { x: 10.0, y: 10.0 },
                route: "/".into(),
                target_node: None,
            },
            RecordedInputEvent {
                t_ms: 200,
                event: RecordedInputKind::PointerMove {
                    x: f32::NAN,
                    y: 20.0,
                },
                route: "/".into(),
                target_node: None,
            },
            RecordedInputEvent {
                t_ms: 400,
                event: RecordedInputKind::PointerMove { x: 50.0, y: 60.0 },
                route: "/".into(),
                target_node: None,
            },
            RecordedInputEvent {
                t_ms: 450,
                event: RecordedInputKind::PointerDown {
                    x: 50.0,
                    y: 60.0,
                    button: PointerButton::Right,
                    click_index: 1,
                },
                route: "/".into(),
                target_node: Some("menu".into()),
            },
            RecordedInputEvent {
                t_ms: 500,
                event: RecordedInputKind::KeyDown {
                    key: "K".into(),
                    modifiers: vec!["Cmd".into()],
                },
                route: "/".into(),
                target_node: None,
            },
            RecordedInputEvent {
                t_ms: 950,
                event: RecordedInputKind::PointerMove { x: 300.0, y: 300.0 },
                route: "/".into(),
                target_node: None,
            },
        ];

        // Exact trail expiry boundary: at t=600ms, t=100 has age 500ms (still included).
        let at_600 = build_overlay_at_time(&events, 600);
        assert_eq!(at_600.trail.len(), 3);
        assert_eq!(at_600.trail[0].age_ms, 500);

        // At t=601ms, t=100 has age 501ms (expired).
        let at_601 = build_overlay_at_time(&events, 601);
        assert_eq!(at_601.trail.len(), 2);

        // At t=700ms: non-finite move ignored, trail/ripple/key ages exact, future t=950 ignored.
        let overlay = build_overlay_at_time(&events, 700);
        assert_eq!(overlay.cursor, Some((50.0, 60.0)));
        assert_eq!(overlay.trail.len(), 2);
        assert_eq!(overlay.trail[0].age_ms, 300);
        assert_eq!(overlay.trail[1].age_ms, 250);
        assert_eq!(overlay.ripples.len(), 1);
        assert_eq!(overlay.ripples[0].button, PointerButton::Right);
        assert_eq!(overlay.ripples[0].age_ms, 250);
        assert_eq!(overlay.recent_keys.len(), 1);
        assert_eq!(overlay.recent_keys[0].label, "Cmd+K");
        assert_eq!(overlay.recent_keys[0].age_ms, 200);

        // Exact ripple expiry boundary: t=450 + 650 = 1100 included, 1101 expired.
        assert_eq!(build_overlay_at_time(&events, 1100).ripples.len(), 1);
        let at_1101 = build_overlay_at_time(&events, 1101);
        assert!(at_1101.ripples.is_empty());
        assert_eq!(at_1101.cursor, Some((300.0, 300.0)));
    }

    #[test]
    fn trace_bundle_save_and_load_roundtrip() {
        let dir = TempDirGuard::new("trace-roundtrip");
        let path = dir.path().join("nested").join("session.draki-trace.json");

        let bundle = DrakiTraceBundle {
            version: TRACE_BUNDLE_VERSION,
            engine: "gpui".into(),
            app_title: "Trace Roundtrip".into(),
            fps: 20,
            duration_ms: 1200,
            viewport: (800, 600),
            events: vec![RecordedInputEvent {
                t_ms: 250,
                event: RecordedInputKind::PointerDown {
                    x: 120.5,
                    y: 240.5,
                    button: PointerButton::Left,
                    click_index: 1,
                },
                route: "/dashboard".into(),
                target_node: Some("submit-btn".into()),
            }],
            actions: vec![ActionLogEntry {
                seq: 1,
                timestamp_ms: 255,
                kind: "action".into(),
                label: "Submit".into(),
                duration_us: 420,
                route_before: "/dashboard".into(),
                route_after: "/done".into(),
            }],
            frames: vec![RecordedFrame {
                seq: 1,
                t_ms: 0,
                width: 800,
                height: 600,
                route: "/dashboard".into(),
                png_base64: "AAAA".into(),
            }],
        };

        bundle.save_to_path(&path).expect("save trace bundle");
        let loaded = DrakiTraceBundle::load_from_path(&path).expect("load trace bundle");
        assert_eq!(loaded, bundle);
    }

    #[test]
    fn env_record_settings_and_filename_helpers_handle_edge_cases() {
        let mut map = HashMap::new();
        map.insert("DRAKI_DEVTOOLS_RECORD", "true");
        map.insert("DRAKI_DEVTOOLS_RECORD_FPS", "90");
        map.insert("DRAKI_DEVTOOLS_RECORD_OUT", "/tmp/demo.mp4");
        let settings = EnvRecordSettings::from_lookup(|k| map.get(k).map(|s| (*s).to_string()));
        assert!(settings.auto_start);
        assert_eq!(settings.fps, 60);
        assert!(settings.overlay);
        assert_eq!(settings.output_path, Some(PathBuf::from("/tmp/demo.mp4")));

        // Explicit OVERLAY=0 overrides RECORD=1 default, FPS=0 clamps to 1, blank OUT ignored.
        let mut override_map = HashMap::new();
        override_map.insert("DRAKI_DEVTOOLS_RECORD", "1");
        override_map.insert("DRAKI_DEVTOOLS_OVERLAY", "0");
        override_map.insert("DRAKI_DEVTOOLS_RECORD_FPS", "0");
        override_map.insert("DRAKI_DEVTOOLS_RECORD_OUT", "   ");
        let s_ov =
            EnvRecordSettings::from_lookup(|k| override_map.get(k).map(|s| (*s).to_string()));
        assert!(s_ov.auto_start);
        assert!(!s_ov.overlay);
        assert_eq!(s_ov.fps, 1);
        assert_eq!(s_ov.output_path, None);

        let mut overlay_only = HashMap::new();
        overlay_only.insert("DRAKI_DEVTOOLS_OVERLAY", "yes");
        let s2 = EnvRecordSettings::from_lookup(|k| overlay_only.get(k).map(|s| (*s).to_string()));
        assert!(!s2.auto_start);
        assert!(s2.overlay);
        assert_eq!(s2.fps, DEFAULT_RECORDER_FPS);

        // Filename sanitization strips traversal, leading '-'/'_', and falls back for symbol-only strings.
        assert_eq!(sanitize_filename("../../my test!"), "my_test");
        assert_eq!(sanitize_filename("///..."), "recording");
        assert_eq!(sanitize_filename("-flag"), "flag");
        assert_eq!(sanitize_filename("---"), "recording");
        assert_eq!(sanitize_filename("_-_-_flag"), "flag");
        assert_eq!(sanitize_filename("-_-"), "recording");
        assert_eq!(sanitize_filename("my-app"), "my-app");

        #[cfg(not(target_arch = "wasm32"))]
        {
            // Auto-export format inference using isolated TempDirGuard for missing stem & existing dir.
            let dir = TempDirGuard::new("resolve-export-target");
            assert_eq!(
                resolve_auto_export_target(&dir.path().join("a.MP4")),
                ("mp4", dir.path().join("a.MP4"))
            );
            assert_eq!(
                resolve_auto_export_target(&dir.path().join("a.gif")),
                ("gif", dir.path().join("a.gif"))
            );
            assert_eq!(
                resolve_auto_export_target(&dir.path().join("a.json")),
                ("trace", dir.path().join("a.json"))
            );
            assert_eq!(
                resolve_auto_export_target(&dir.path().join("a.draki-trace.json")),
                ("trace", dir.path().join("a.draki-trace.json"))
            );
            assert_eq!(
                resolve_auto_export_target(&dir.path().join("run")),
                ("trace", dir.path().join("run.draki-trace.json"))
            );
            // Arbitrary non-media/non-trace extensions must NEVER be overwritten directly.
            for dangerous in ["Info.plist", "Cargo.toml", "deploy.sh", "notes.txt"] {
                let target = dir.path().join(dangerous);
                assert_eq!(
                    resolve_auto_export_target(&target),
                    (
                        "trace",
                        dir.path().join(format!("{dangerous}.draki-trace.json"))
                    ),
                    "must append .draki-trace.json to {dangerous}"
                );
            }
            assert_eq!(
                resolve_auto_export_target(dir.path()),
                ("trace", dir.path().join("recording.draki-trace.json"))
            );
            // Even an existing directory named *.json resolves inside the directory.
            let json_dir = dir.path().join("dir.json");
            std::fs::create_dir(&json_dir).expect("create dir.json");
            assert_eq!(
                resolve_auto_export_target(&json_dir),
                ("trace", json_dir.join("recording.draki-trace.json"))
            );
        }
    }

    #[test]
    fn recorder_store_enforces_total_byte_budget_and_redacts_or_truncates_bundles() {
        let mut store = RecorderStore::new("/".into());
        store.set_max_total_bytes(25);
        store.start(RecorderConfig {
            max_frames: 100,
            ..RecorderConfig::default()
        });

        // Push 3 frames of 10 bytes each under a 25-byte budget -> oldest frame evicted.
        store.push_frame(4, 4, "a".repeat(10));
        assert_eq!(store.total_frame_bytes(), 10);
        store.push_frame(4, 4, "b".repeat(10));
        assert_eq!(store.total_frame_bytes(), 20);
        store.push_frame(4, 4, "c".repeat(10));
        assert_eq!(store.total_frame_bytes(), 20);

        // Single frame larger than the entire budget is rejected cleanly without wiping existing frames.
        assert!(!store.push_frame(4, 4, "x".repeat(30)));
        assert_eq!(store.total_frame_bytes(), 20);

        store.record_key_down("s".into(), vec!["Shift".into()]);
        store.record_key_up("s".into());
        store.record_pointer_down(10.0, 20.0, PointerButton::Left, Some("pwd".into()));

        let mut bundle = store.build_trace_bundle("gpui".into(), "Budget".into(), Vec::new());
        assert_eq!(bundle.frames.len(), 2);
        assert_eq!(bundle.frames[0].png_base64, "b".repeat(10));
        assert_eq!(bundle.frames[1].png_base64, "c".repeat(10));

        // Redacting key input masks KeyDown/KeyUp without touching pointer events.
        bundle.redact_key_input();
        assert_eq!(
            bundle.events[0].event,
            RecordedInputKind::KeyDown {
                key: REDACTED_KEY_LABEL.into(),
                modifiers: Vec::new(),
            }
        );
        assert_eq!(
            bundle.events[1].event,
            RecordedInputKind::KeyUp {
                key: REDACTED_KEY_LABEL.into(),
            }
        );
        assert!(matches!(
            bundle.events[2].event,
            RecordedInputKind::PointerDown { .. }
        ));

        // Truncating frames to a tighter budget drops oldest frames first.
        assert_eq!(bundle.truncate_frames_to_budget(12), 1);
        assert_eq!(bundle.frames.len(), 1);
        assert_eq!(bundle.frames[0].png_base64, "c".repeat(10));

        // Clear resets retained byte count to 0.
        store.clear();
        assert_eq!(store.total_frame_bytes(), 0);
    }

    #[test]
    fn test_recorder_guard_respects_all_retain_policies() {
        let dir = TempDirGuard::new("guard-policies");

        // 1. OnFailure when test passes -> NO files written.
        {
            let hub = DevToolsHub::new("iced", "Guard Pass", "{}");
            let guard = TestRecorderGuard::start(
                Arc::clone(&hub),
                TestRecordOptions {
                    name: "passing-case".into(),
                    output_dir: dir.path().to_path_buf(),
                    retain: RetainPolicy::OnFailure,
                    fps: 10,
                    draw_cursor: true,
                    export_trace: true,
                    export_mp4: false,
                    export_gif: false,
                },
            );
            hub.record_pointer_down(10.0, 10.0, PointerButton::Left, None);
            let written = guard.finish();
            assert!(written.is_empty());
            assert!(!dir.path().join("passing-case.draki-trace.json").exists());
        }

        // 2. OnFailure with explicit mark_failed() (non-panicking) -> trace file IS retained.
        {
            let hub = DevToolsHub::new("iced", "Guard Marked Fail", "{}");
            let mut guard = TestRecorderGuard::start(
                Arc::clone(&hub),
                TestRecordOptions {
                    name: "marked-failed".into(),
                    output_dir: dir.path().to_path_buf(),
                    retain: RetainPolicy::OnFailure,
                    fps: 10,
                    draw_cursor: true,
                    export_trace: true,
                    export_mp4: false,
                    export_gif: false,
                },
            );
            hub.record_pointer_down(22.0, 33.0, PointerButton::Right, Some("err".into()));
            guard.mark_failed();
            let written = guard.finish();
            assert_eq!(written.len(), 1);
            let loaded = DrakiTraceBundle::load_from_path(&written[0]).expect("load marked-failed");
            assert_eq!(loaded.events.len(), 1);
            assert_eq!(loaded.events[0].target_node.as_deref(), Some("err"));
        }

        // 3. OnFailure when test panics (catch_unwind) -> trace file IS retained.
        let panic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let hub = DevToolsHub::new("gpui", "Guard Panic", "{}");
            let _guard = TestRecorderGuard::start(
                Arc::clone(&hub),
                TestRecordOptions {
                    name: "panicking-case".into(),
                    output_dir: dir.path().to_path_buf(),
                    retain: RetainPolicy::OnFailure,
                    fps: 10,
                    draw_cursor: true,
                    export_trace: true,
                    export_mp4: false,
                    export_gif: false,
                },
            );
            hub.record_pointer_down(42.0, 84.0, PointerButton::Left, Some("crash-btn".into()));
            panic!("simulated assertion failure");
        }));
        assert!(panic_result.is_err());
        let panic_trace = dir.path().join("panicking-case.draki-trace.json");
        let loaded = DrakiTraceBundle::load_from_path(&panic_trace).expect("load panic trace");
        assert_eq!(loaded.engine, "gpui");
        assert_eq!(loaded.events.len(), 1);
        assert_eq!(loaded.events[0].target_node.as_deref(), Some("crash-btn"));

        // 4. Always -> trace file IS retained even when passing.
        {
            let hub = DevToolsHub::new("iced", "Guard Always", "{}");
            let guard = TestRecorderGuard::start(
                Arc::clone(&hub),
                TestRecordOptions {
                    name: "always-case".into(),
                    output_dir: dir.path().to_path_buf(),
                    retain: RetainPolicy::Always,
                    fps: 10,
                    draw_cursor: true,
                    export_trace: true,
                    export_mp4: false,
                    export_gif: false,
                },
            );
            hub.record_key_down("Enter".into(), vec![]);
            let written = guard.finish();
            assert_eq!(written.len(), 1);
            let loaded = DrakiTraceBundle::load_from_path(&written[0]).expect("load always trace");
            assert_eq!(loaded.events.len(), 1);
            assert_eq!(
                loaded.events[0].event,
                RecordedInputKind::KeyDown {
                    key: "Enter".into(),
                    modifiers: vec![],
                }
            );
        }

        // 5. Never -> NO files written even when marked failed.
        {
            let hub = DevToolsHub::new("iced", "Guard Never", "{}");
            let mut guard = TestRecorderGuard::start(
                Arc::clone(&hub),
                TestRecordOptions {
                    name: "never-case".into(),
                    output_dir: dir.path().to_path_buf(),
                    retain: RetainPolicy::Never,
                    fps: 10,
                    draw_cursor: true,
                    export_trace: true,
                    export_mp4: false,
                    export_gif: false,
                },
            );
            hub.record_pointer_down(15.0, 25.0, PointerButton::Middle, None);
            guard.mark_failed();
            let written = guard.finish();
            assert!(written.is_empty());
            assert!(!dir.path().join("never-case.draki-trace.json").exists());
        }
    }
}
