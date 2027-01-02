//! Wire protocol types shared between the DevTools hub, JSON-RPC IPC server, and Web bridge.

use std::borrow::Cow;
use std::collections::BTreeMap;

use draki_runtime::{
    AnimDebugSnapshot, ChartOverride, LiveChartSnapshot, Location, PRIMARY_WINDOW_LABEL, Router,
    ThemeMode, ThemePreference,
};
use serde::{Deserialize, Serialize};

use crate::recorder::{PointerButton, RecorderStatusSnapshot};

/// Snapshot of the active router state, history stack, and matched layout/slot topology.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterSnapshot {
    pub current_url: String,
    pub pathname: String,
    pub query: BTreeMap<String, String>,
    pub hash: Option<String>,
    pub matched_route: Option<String>,
    pub history: Vec<String>,
    pub cursor: usize,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub active_layouts: Vec<String>,
    pub active_slots: Vec<String>,
}

impl RouterSnapshot {
    pub(crate) fn initial_root() -> Self {
        Self {
            current_url: "/".to_string(),
            pathname: "/".to_string(),
            query: BTreeMap::new(),
            hash: None,
            matched_route: None,
            history: vec!["/".to_string()],
            cursor: 0,
            can_go_back: false,
            can_go_forward: false,
            active_layouts: Vec::new(),
            active_slots: Vec::new(),
        }
    }

    pub fn from_router(
        router: &Router,
        matched_route: Option<String>,
        active_layouts: Vec<String>,
        active_slots: Vec<String>,
    ) -> Self {
        let current = router.current();
        Self {
            current_url: current.to_url(),
            pathname: current.pathname().to_string(),
            query: current.query.clone(),
            hash: current.hash.clone(),
            matched_route,
            history: router.history().iter().map(Location::to_url).collect(),
            cursor: router.cursor(),
            can_go_back: router.can_go_back(),
            can_go_forward: router.can_go_forward(),
            active_layouts,
            active_slots,
        }
    }

    pub(crate) fn apply_location(&mut self, location: &Location) {
        self.current_url = location.to_url();
        self.pathname = location.pathname.clone();
        self.query = location.query.clone();
        self.hash = location.hash.clone();
        self.can_go_back = self.cursor > 0;
        self.can_go_forward = self.cursor + 1 < self.history.len();
    }
}

/// Snapshot of the resolved theme mode and user preference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeSnapshot {
    pub mode: String,
    pub preference: String,
}

impl Default for ThemeSnapshot {
    fn default() -> Self {
        Self {
            mode: "dark".to_string(),
            preference: "system".to_string(),
        }
    }
}

impl ThemeSnapshot {
    pub fn from_runtime(mode: ThemeMode, pref: ThemePreference) -> Self {
        let preference = match pref {
            ThemePreference::System => "system",
            ThemePreference::Light => "light",
            ThemePreference::Dark => "dark",
        };
        Self {
            mode: mode.as_str().to_string(),
            preference: preference.to_string(),
        }
    }
}

/// Single entry in the bounded action & navigation ring buffer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionLogEntry {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub kind: String,
    pub label: String,
    pub duration_us: u64,
    pub route_before: String,
    pub route_after: String,
}

/// Aggregate latency metrics across recorded actions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PerfSummary {
    pub total_actions: u64,
    pub avg_us: f64,
    pub p95_us: u64,
    pub max_us: u64,
    pub recent_us: Vec<u64>,
}

/// Live CSS-like style overrides applied to an inspected node from DevTools.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StyleOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

impl StyleOverride {
    /// Merges non-`None` fields from `patch` into `self`. Empty color strings clear that field.
    pub fn merge_from(&mut self, patch: StyleOverride) {
        if let Some(bg) = patch.bg {
            let trimmed = bg.trim();
            self.bg = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        if let Some(color) = patch.color {
            let trimmed = color.trim();
            self.color = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        if let Some(border_color) = patch.border_color {
            let trimmed = border_color.trim();
            self.border_color = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        if let Some(border_width) = patch.border_width
            && border_width.is_finite()
        {
            self.border_width = Some(border_width.max(0.0));
        }
        if let Some(padding) = patch.padding
            && padding.is_finite()
        {
            self.padding = Some(padding.max(0.0));
        }
        if let Some(radius) = patch.radius
            && radius.is_finite()
        {
            self.radius = Some(radius.max(0.0));
        }
        if let Some(opacity) = patch.opacity
            && opacity.is_finite()
        {
            self.opacity = Some(opacity.clamp(0.0, 1.0));
        }
        if patch.hidden.is_some() {
            self.hidden = patch.hidden;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.bg.is_none()
            && self.color.is_none()
            && self.border_color.is_none()
            && self.border_width.is_none()
            && self.padding.is_none()
            && self.radius.is_none()
            && self.opacity.is_none()
            && self.hidden.is_none()
    }
}

/// Parses `#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa` (with optional leading `#`) into `(r, g, b, a)`.
pub fn parse_hex_rgba(hex: &str) -> Option<(u8, u8, u8, f32)> {
    let raw = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    let bytes = raw.as_bytes();
    let hex_nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let hex_byte =
        |hi: u8, lo: u8| -> Option<u8> { Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?) };

    match bytes.len() {
        3 => {
            let r = hex_nibble(bytes[0])? * 17;
            let g = hex_nibble(bytes[1])? * 17;
            let b = hex_nibble(bytes[2])? * 17;
            Some((r, g, b, 1.0))
        }
        4 => {
            let r = hex_nibble(bytes[0])? * 17;
            let g = hex_nibble(bytes[1])? * 17;
            let b = hex_nibble(bytes[2])? * 17;
            let a = (hex_nibble(bytes[3])? * 17) as f32 / 255.0;
            Some((r, g, b, a))
        }
        6 => {
            let r = hex_byte(bytes[0], bytes[1])?;
            let g = hex_byte(bytes[2], bytes[3])?;
            let b = hex_byte(bytes[4], bytes[5])?;
            Some((r, g, b, 1.0))
        }
        8 => {
            let r = hex_byte(bytes[0], bytes[1])?;
            let g = hex_byte(bytes[2], bytes[3])?;
            let b = hex_byte(bytes[4], bytes[5])?;
            let a = hex_byte(bytes[6], bytes[7])? as f32 / 255.0;
            Some((r, g, b, a))
        }
        _ => None,
    }
}

fn default_window_label() -> String {
    PRIMARY_WINDOW_LABEL.to_string()
}

/// Parses an optional button label (`"left"`, `"right"`, `"middle"`, `"other"`) into a [`PointerButton`].
pub fn parse_pointer_button(raw: Option<&str>) -> PointerButton {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("right") => PointerButton::Right,
        Some("middle") => PointerButton::Middle,
        Some("other") => PointerButton::Other,
        _ => PointerButton::Left,
    }
}

/// Inline-optimized loop key avoiding heap allocations for static literals, integer indices,
/// and short keys (`<= 22` UTF-8 bytes).
#[derive(Debug, Clone)]
pub enum CompactLoopKey {
    Static(&'static str),
    Inline { len: u8, buf: [u8; 22] },
    Heap(Box<str>),
}

impl CompactLoopKey {
    pub const MAX_INLINE_BYTES: usize = 22;

    #[inline]
    pub const fn from_static(s: &'static str) -> Self {
        Self::Static(s)
    }

    #[inline]
    pub fn from_str_inline(s: &str) -> Self {
        let bytes = s.as_bytes();
        if bytes.len() <= Self::MAX_INLINE_BYTES {
            let mut buf = [0u8; Self::MAX_INLINE_BYTES];
            buf[..bytes.len()].copy_from_slice(bytes);
            Self::Inline {
                len: bytes.len() as u8,
                buf,
            }
        } else {
            Self::Heap(s.into())
        }
    }

    /// Formats a `usize` loop index directly into the inline buffer with zero heap allocations.
    #[inline]
    pub fn from_usize(mut n: usize) -> Self {
        let mut buf = [0u8; Self::MAX_INLINE_BYTES];
        if n == 0 {
            buf[0] = b'0';
            return Self::Inline { len: 1, buf };
        }
        let mut tmp = [0u8; 20];
        let mut pos = tmp.len();
        while n > 0 {
            pos -= 1;
            tmp[pos] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        let len = tmp.len() - pos;
        buf[..len].copy_from_slice(&tmp[pos..]);
        Self::Inline {
            len: len as u8,
            buf,
        }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Static(s) => s,
            Self::Inline { len, buf } => {
                // SAFETY: `buf[..len]` was copied from valid UTF-8 (`&str`) or ASCII decimal digits.
                unsafe { std::str::from_utf8_unchecked(&buf[..usize::from(*len)]) }
            }
            Self::Heap(s) => s,
        }
    }
}

impl PartialEq for CompactLoopKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for CompactLoopKey {}

impl AsRef<str> for CompactLoopKey {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl From<&str> for CompactLoopKey {
    #[inline]
    fn from(s: &str) -> Self {
        Self::from_str_inline(s)
    }
}

impl From<String> for CompactLoopKey {
    #[inline]
    fn from(s: String) -> Self {
        if s.len() <= Self::MAX_INLINE_BYTES {
            Self::from_str_inline(&s)
        } else {
            Self::Heap(s.into_boxed_str())
        }
    }
}

/// Zero-lock, zero-`window_label`-clone per-frame staged node record written into a thread-local
/// staging buffer during `paint()` / `draw()` and materialized into [`LiveNodeBounds`] lazily.
#[derive(Debug, Clone, PartialEq)]
pub struct StagedNodeBounds {
    pub uid: u32,
    pub loop_key: Option<CompactLoopKey>,
    pub parent_idx: Option<u32>,
    pub node_id: Option<Cow<'static, str>>,
    pub test_id: Option<Cow<'static, str>>,
    pub tag: Option<Cow<'static, str>>,
    pub text: Option<Cow<'static, str>>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub clip_children: bool,
}

impl StagedNodeBounds {
    /// Materializes a wire-compatible [`LiveNodeBounds`] by attaching `window_label`.
    pub fn to_live_node_bounds(&self, window_label: &str) -> LiveNodeBounds {
        LiveNodeBounds {
            uid: self.uid,
            loop_key: self.loop_key.as_ref().map(|k| k.as_str().to_string()),
            parent_idx: self.parent_idx,
            node_id: self
                .node_id
                .as_deref()
                .map_or_else(String::new, str::to_string),
            test_id: self.test_id.as_deref().map(str::to_string),
            tag: self.tag.as_deref().map(str::to_string),
            text: self.text.as_deref().map(str::to_string),
            window_label: window_label.to_string(),
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
            clip_children: self.clip_children,
        }
    }

    /// Moves an existing [`LiveNodeBounds`] into `(window_label, StagedNodeBounds)`.
    pub fn from_live_node_bounds(node: LiveNodeBounds) -> (String, Self) {
        let node_id = (!node.node_id.is_empty()).then_some(Cow::Owned(node.node_id));
        (
            node.window_label,
            Self {
                uid: node.uid,
                loop_key: node.loop_key.map(CompactLoopKey::from),
                parent_idx: node.parent_idx,
                node_id,
                test_id: node.test_id.map(Cow::Owned),
                tag: node.tag.map(Cow::Owned),
                text: node.text.map(Cow::Owned),
                x: node.x,
                y: node.y,
                width: node.width,
                height: node.height,
                clip_children: node.clip_children,
            },
        )
    }
}

/// Single rendered UI element bounding rectangle and optional rendered text captured per frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveNodeBounds {
    #[serde(default)]
    pub uid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_idx: Option<u32>,
    #[serde(default)]
    pub node_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default = "default_window_label")]
    pub window_label: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub clip_children: bool,
}

/// Atomic per-frame snapshot of live rendered elements served via `StateApi.nodes`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveNodesSnapshot {
    #[serde(default)]
    pub build_id: u64,
    #[serde(default)]
    pub build_id_hex: String,
    pub frame_seq: u64,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub nodes: Vec<LiveNodeBounds>,
}

/// Original TSX source location resolved from a sidecar CodeMap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    pub file: String,
    pub line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<u32>,
}

/// Per-node layout anomaly flags computed deterministically across Iced and GPUI.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LayoutAnomaly {
    pub clipped: bool,
    pub overflow_x: f32,
    pub overflow_y: f32,
    pub zero_size: bool,
}

impl LayoutAnomaly {
    /// Returns `true` when any layout anomaly flag is active on this node.
    pub fn has_any(&self) -> bool {
        self.clipped || self.overflow_x > 0.0 || self.overflow_y > 0.0 || self.zero_size
    }
}

/// Hierarchical inspected node returned by `StateApi.inspect` (raw or CodeMap-symbolized).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectNode {
    pub index: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_idx: Option<u32>,
    #[serde(default)]
    pub children: Vec<u32>,
    pub depth: u32,
    pub uid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_key: Option<String>,
    pub node_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub window_label: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub clip_children: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceLocation>,
    #[serde(default)]
    pub component_stack: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    pub anomalies: LayoutAnomaly,
}

/// Complete hierarchical inspect tree returned by `StateApi.inspect`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectSnapshot {
    pub engine: String,
    pub build_id: u64,
    pub build_id_hex: String,
    pub frame_seq: u64,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub symbolized: bool,
    pub codemap_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codemap_error: Option<String>,
    pub anomaly_count: u32,
    pub nodes: Vec<InspectNode>,
}

/// Live metadata for a single registered application window served via `GET /api/windows`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveWindowInfo {
    pub label: String,
    pub title: String,
    pub route: String,
    pub visible: bool,
    pub focused: bool,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub frame_seq: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page_state_debug: String,
}

/// Atomic snapshot of all live windows served via `GET /api/windows`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveWindowsSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused_window: Option<String>,
    pub windows: Vec<LiveWindowInfo>,
}

/// Complete live DevTools state streamed by `StateApi.watch_snapshots` and served via `StateApi.snapshot`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DevToolsSnapshot {
    pub engine: String,
    pub app_title: String,
    #[serde(default)]
    pub build_id: u64,
    #[serde(default)]
    pub build_id_hex: String,
    #[serde(default)]
    pub codemap_status: String,
    pub manifest: serde_json::Value,
    pub router: RouterSnapshot,
    pub theme: ThemeSnapshot,
    pub page_state_debug: String,
    pub layouts_state_debug: String,
    pub slots_state_debug: String,
    pub actions: Vec<ActionLogEntry>,
    pub perf: PerfSummary,
    pub style_overrides: BTreeMap<String, StyleOverride>,
    pub selected_node: Option<String>,
    pub hovered_node: Option<String>,
    pub layout_explain: bool,
    pub anim_debug: AnimDebugSnapshot,
    pub live_charts: Vec<LiveChartSnapshot>,
    pub chart_overrides: BTreeMap<String, ChartOverride>,
    #[serde(default)]
    pub recorder: RecorderStatusSnapshot,
}

/// Aggregate perf/memory diagnostics returned by [`crate::DevToolsHub::diagnostics_snapshot`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsSnapshot {
    /// Milliseconds since the hub was created.
    pub uptime_ms: u64,
    /// Total frames recorded via `record_frame_duration_us` while active.
    pub frame_count: u64,
    /// Frames per second over the recent timing window.
    pub fps: f64,
    /// Mean frame duration across all recorded frames (milliseconds).
    pub avg_frame_ms: f64,
    /// 95th percentile frame duration over the recent timing window (milliseconds).
    pub p95_frame_ms: f64,
    /// Longest recorded frame duration (milliseconds).
    pub max_frame_ms: f64,
    /// Frames exceeding `jank_threshold_ms`.
    pub slow_frame_count: u64,
    /// Jank threshold used to classify slow frames (milliseconds).
    pub jank_threshold_ms: f64,
    /// Committed live nodes across all participating windows.
    pub total_live_nodes: u64,
    /// Windows that committed nodes or registered metadata.
    pub window_count: u32,
    /// Connected `watch_snapshots` subscribers.
    pub active_subscribers: u32,
    /// Host commands queued but not yet drained by the UI engine.
    pub pending_commands: u64,
    /// Base64 PNG bytes retained by the recorder.
    pub recorder_bytes: u64,
}

/// Synthetic input event dispatched to the active app window via `DevToolsCommand::InjectInput`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DevToolsInputEvent {
    MouseMove {
        x: f32,
        y: f32,
    },
    MouseDown {
        x: f32,
        y: f32,
        #[serde(default)]
        button: PointerButton,
    },
    MouseUp {
        x: f32,
        y: f32,
        #[serde(default)]
        button: PointerButton,
    },
    Scroll {
        x: f32,
        y: f32,
        #[serde(default)]
        delta_x: f32,
        delta_y: f32,
    },
    KeyDown {
        key: String,
        #[serde(default)]
        modifiers: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    KeyUp {
        key: String,
        #[serde(default)]
        modifiers: Vec<String>,
    },
    InsertText {
        text: String,
    },
}

/// Commands dispatched by `ControlApi.*` JSON-RPC methods or the in-process DevTools hub.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DevToolsCommand {
    RouterPush {
        url: String,
    },
    RouterReplace {
        url: String,
    },
    RouterBack,
    RouterForward,
    RouterJump {
        index: usize,
    },
    ThemeSet {
        mode: String,
    },
    SetStyleOverride {
        node_id: String,
        patch: StyleOverride,
    },
    ClearStyleOverride {
        #[serde(default)]
        node_id: Option<String>,
    },
    SelectElement {
        #[serde(default)]
        node_id: Option<String>,
    },
    HoverElement {
        #[serde(default)]
        node_id: Option<String>,
    },
    ToggleLayoutExplain {
        enabled: bool,
    },
    ClearLogs,
    AnimSetPaused {
        paused: bool,
    },
    AnimSetTimeScale {
        scale: f32,
    },
    AnimSetScrub {
        #[serde(default)]
        secs: Option<f32>,
    },
    AnimReplay,
    AnimReset,
    ChartSetOverride {
        chart_id: String,
        patch: ChartOverride,
    },
    ChartClearOverride {
        #[serde(default)]
        chart_id: Option<String>,
    },
    RecordStart {
        #[serde(default)]
        fps: Option<u32>,
        #[serde(default)]
        show_overlay: Option<bool>,
    },
    RecordStop,
    RecordClear,
    RecordToggleOverlay {
        enabled: bool,
    },
    RecordExport {
        format: String,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        draw_cursor: Option<bool>,
    },
    InjectInput {
        event: DevToolsInputEvent,
        /// Explicit target window. Wins over `test_id` and the focused window.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_label: Option<String>,
        /// Routes to the window whose live nodes contain this `test_id` when `window_label` is absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
    },
    FocusWindow {
        label: String,
    },
    CloseWindow {
        label: String,
    },
    FocusInput {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_label: Option<String>,
    },
    ClickNode {
        test_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_label: Option<String>,
    },
    TypeInto {
        test_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clear: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_label: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_rgba_supports_3_4_6_8_digits_and_rejects_invalid() {
        assert_eq!(parse_hex_rgba("#ff8800"), Some((255, 136, 0, 1.0)));
        assert_eq!(parse_hex_rgba("00ffaa"), Some((0, 255, 170, 1.0)));

        let (r, g, b, a) = parse_hex_rgba("#12345680").expect("8-digit hex");
        assert_eq!((r, g, b), (0x12, 0x34, 0x56));
        assert!((a - (128.0 / 255.0)).abs() < 1e-4);

        assert_eq!(parse_hex_rgba("#0f8"), Some((0, 255, 136, 1.0)));
        let (r, g, b, a) = parse_hex_rgba("#f0a8").expect("4-digit hex");
        assert_eq!((r, g, b), (255, 0, 170));
        assert!((a - (136.0 / 255.0)).abs() < 1e-4);

        assert_eq!(parse_hex_rgba(""), None);
        assert_eq!(parse_hex_rgba("#12"), None);
        assert_eq!(parse_hex_rgba("#12345"), None);
        assert_eq!(parse_hex_rgba("#zzzzzz"), None);
    }

    #[test]
    fn devtools_command_serde_tag_roundtrip() {
        let cmd: DevToolsCommand =
            serde_json::from_str(r#"{"type":"router_jump","index":2}"#).expect("parse jump");
        assert_eq!(cmd, DevToolsCommand::RouterJump { index: 2 });

        let clear: DevToolsCommand =
            serde_json::from_str(r#"{"type":"clear_style_override"}"#).expect("parse clear");
        assert_eq!(clear, DevToolsCommand::ClearStyleOverride { node_id: None });

        let scrub: DevToolsCommand =
            serde_json::from_str(r#"{"type":"anim_set_scrub","secs":1.25}"#).expect("parse scrub");
        assert_eq!(scrub, DevToolsCommand::AnimSetScrub { secs: Some(1.25) });

        let rec_start: DevToolsCommand =
            serde_json::from_str(r#"{"type":"record_start","fps":30}"#).expect("parse rec start");
        assert_eq!(
            rec_start,
            DevToolsCommand::RecordStart {
                fps: Some(30),
                show_overlay: None
            }
        );

        let rec_export: DevToolsCommand =
            serde_json::from_str(r#"{"type":"record_export","format":"mp4"}"#)
                .expect("parse rec export");
        assert_eq!(
            rec_export,
            DevToolsCommand::RecordExport {
                format: "mp4".into(),
                path: None,
                draw_cursor: None
            }
        );

        for variant in [
            DevToolsCommand::RecordStop,
            DevToolsCommand::RecordClear,
            DevToolsCommand::RecordToggleOverlay { enabled: true },
            DevToolsCommand::RecordStart {
                fps: Some(15),
                show_overlay: Some(false),
            },
        ] {
            let wire = serde_json::to_string(&variant).expect("serialize cmd");
            let parsed: DevToolsCommand = serde_json::from_str(&wire).expect("deserialize cmd");
            assert_eq!(parsed, variant);
        }

        // Explicit wire-JSON contract checks for all 7 DevToolsInputEvent variants & defaults.
        let inject_cases: &[(&str, DevToolsCommand)] = &[
            (
                r#"{"type":"inject_input","event":{"action":"mouse_move","x":12.5,"y":34.0}}"#,
                DevToolsCommand::InjectInput {
                    event: DevToolsInputEvent::MouseMove { x: 12.5, y: 34.0 },
                    window_label: None,
                    test_id: None,
                },
            ),
            (
                r#"{"type":"inject_input","event":{"action":"mouse_down","x":120.5,"y":44.0}}"#,
                DevToolsCommand::InjectInput {
                    event: DevToolsInputEvent::MouseDown {
                        x: 120.5,
                        y: 44.0,
                        button: PointerButton::Left,
                    },
                    window_label: None,
                    test_id: None,
                },
            ),
            (
                r#"{"type":"inject_input","event":{"action":"mouse_up","x":120.5,"y":44.0,"button":"right"}}"#,
                DevToolsCommand::InjectInput {
                    event: DevToolsInputEvent::MouseUp {
                        x: 120.5,
                        y: 44.0,
                        button: PointerButton::Right,
                    },
                    window_label: None,
                    test_id: None,
                },
            ),
            (
                r#"{"type":"inject_input","event":{"action":"scroll","x":10.0,"y":20.0,"delta_y":-3.0}}"#,
                DevToolsCommand::InjectInput {
                    event: DevToolsInputEvent::Scroll {
                        x: 10.0,
                        y: 20.0,
                        delta_x: 0.0,
                        delta_y: -3.0,
                    },
                    window_label: None,
                    test_id: None,
                },
            ),
            (
                r#"{"type":"inject_input","event":{"action":"key_down","key":"a"}}"#,
                DevToolsCommand::InjectInput {
                    event: DevToolsInputEvent::KeyDown {
                        key: "a".into(),
                        modifiers: Vec::new(),
                        text: None,
                    },
                    window_label: None,
                    test_id: None,
                },
            ),
            (
                r#"{"type":"inject_input","event":{"action":"key_up","key":"a","modifiers":["cmd"]}}"#,
                DevToolsCommand::InjectInput {
                    event: DevToolsInputEvent::KeyUp {
                        key: "a".into(),
                        modifiers: vec!["cmd".into()],
                    },
                    window_label: None,
                    test_id: None,
                },
            ),
            (
                r#"{"type":"inject_input","event":{"action":"insert_text","text":"hello"}}"#,
                DevToolsCommand::InjectInput {
                    event: DevToolsInputEvent::InsertText {
                        text: "hello".into(),
                    },
                    window_label: None,
                    test_id: None,
                },
            ),
        ];
        for (raw, expected) in inject_cases {
            let parsed: DevToolsCommand =
                serde_json::from_str(raw).unwrap_or_else(|e| panic!("parse {raw}: {e}"));
            assert_eq!(&parsed, expected);
        }

        let key_no_text = serde_json::to_value(DevToolsCommand::InjectInput {
            event: DevToolsInputEvent::KeyDown {
                key: "a".into(),
                modifiers: vec!["cmd".into()],
                text: None,
            },
            window_label: None,
            test_id: None,
        })
        .expect("serialize key_down");
        assert_eq!(key_no_text["type"], "inject_input");
        assert_eq!(key_no_text["event"]["action"], "key_down");
        assert!(key_no_text["event"].get("text").is_none());

        let key_with_text = serde_json::to_value(DevToolsCommand::InjectInput {
            event: DevToolsInputEvent::KeyDown {
                key: "A".into(),
                modifiers: vec!["shift".into()],
                text: Some("A".into()),
            },
            window_label: None,
            test_id: None,
        })
        .expect("serialize key_down with text");
        assert_eq!(key_with_text["event"]["text"], "A");

        let unknown_cmd = serde_json::from_str::<DevToolsCommand>(r#"{"type":"unknown_cmd"}"#)
            .expect_err("unknown command type");
        assert!(
            unknown_cmd.to_string().contains("unknown variant"),
            "unexpected: {unknown_cmd}"
        );
        let unknown_action = serde_json::from_str::<DevToolsCommand>(
            r#"{"type":"inject_input","event":{"action":"bogus"}}"#,
        )
        .expect_err("unknown input action");
        assert!(
            unknown_action.to_string().contains("unknown variant"),
            "unexpected: {unknown_action}"
        );
        let missing_field = serde_json::from_str::<DevToolsCommand>(
            r#"{"type":"inject_input","event":{"action":"scroll","x":1.0,"y":2.0}}"#,
        )
        .expect_err("missing delta_y");
        assert!(
            missing_field.to_string().contains("delta_y"),
            "unexpected: {missing_field}"
        );

        // Multi-window & high-level BDD command variants roundtrip.
        let high_level_cases: &[(&str, DevToolsCommand)] = &[
            (
                r#"{"type":"focus_window","label":"settings"}"#,
                DevToolsCommand::FocusWindow {
                    label: "settings".into(),
                },
            ),
            (
                r#"{"type":"close_window","label":"settings"}"#,
                DevToolsCommand::CloseWindow {
                    label: "settings".into(),
                },
            ),
            (
                r#"{"type":"focus_input","id":"email"}"#,
                DevToolsCommand::FocusInput {
                    id: "email".into(),
                    window_label: None,
                },
            ),
            (
                r#"{"type":"click_node","test_id":"save-btn","button":"right","window_label":"settings"}"#,
                DevToolsCommand::ClickNode {
                    test_id: "save-btn".into(),
                    button: Some("right".into()),
                    window_label: Some("settings".into()),
                },
            ),
            (
                r#"{"type":"type_into","test_id":"search","text":"简体中文 rust!","clear":true}"#,
                DevToolsCommand::TypeInto {
                    test_id: "search".into(),
                    text: "简体中文 rust!".into(),
                    clear: Some(true),
                    window_label: None,
                },
            ),
        ];
        for (raw, expected) in high_level_cases {
            let parsed: DevToolsCommand =
                serde_json::from_str(raw).unwrap_or_else(|e| panic!("parse {raw}: {e}"));
            assert_eq!(&parsed, expected);
            let encoded = serde_json::to_string(&parsed).expect("serialize high-level cmd");
            let reparsed: DevToolsCommand =
                serde_json::from_str(&encoded).expect("reparse high-level cmd");
            assert_eq!(&reparsed, expected);
        }

        // LiveNodeBounds defaults window_label to "main" when omitted in legacy JSON.
        let legacy_node: LiveNodeBounds = serde_json::from_str(
            r#"{"node_id":"page:Home#0","x":1.0,"y":2.0,"width":10.0,"height":20.0}"#,
        )
        .expect("parse legacy LiveNodeBounds");
        assert_eq!(legacy_node.window_label, PRIMARY_WINDOW_LABEL);
    }

    #[test]
    fn style_override_merge_clears_clamps_and_rejects_non_finite() {
        let mut ov = StyleOverride::default();
        assert!(ov.is_empty());

        ov.merge_from(StyleOverride {
            bg: Some(" #112233 ".into()),
            color: Some("#ffffff".into()),
            border_color: Some("#38bdf8".into()),
            border_width: Some(2.0),
            padding: Some(8.0),
            radius: Some(6.0),
            opacity: Some(0.75),
            hidden: Some(true),
        });
        assert!(!ov.is_empty());
        assert_eq!(ov.bg.as_deref(), Some("#112233"));
        assert_eq!(ov.opacity, Some(0.75));
        assert_eq!(ov.hidden, Some(true));

        // Non-finite numeric inputs are ignored (existing values preserved).
        ov.merge_from(StyleOverride {
            border_width: Some(f32::NAN),
            padding: Some(f32::INFINITY),
            radius: Some(f32::NEG_INFINITY),
            opacity: Some(f32::NAN),
            ..Default::default()
        });
        assert_eq!(ov.border_width, Some(2.0));
        assert_eq!(ov.padding, Some(8.0));
        assert_eq!(ov.radius, Some(6.0));
        assert_eq!(ov.opacity, Some(0.75));

        // Negative geometry clamps to 0.0; opacity clamps to [0.0, 1.0].
        ov.merge_from(StyleOverride {
            border_width: Some(-3.0),
            padding: Some(-10.0),
            radius: Some(-1.0),
            opacity: Some(2.5),
            ..Default::default()
        });
        assert_eq!(ov.border_width, Some(0.0));
        assert_eq!(ov.padding, Some(0.0));
        assert_eq!(ov.radius, Some(0.0));
        assert_eq!(ov.opacity, Some(1.0));

        ov.merge_from(StyleOverride {
            opacity: Some(-0.5),
            ..Default::default()
        });
        assert_eq!(ov.opacity, Some(0.0));

        // Empty / whitespace strings clear color fields.
        ov.merge_from(StyleOverride {
            bg: Some("".into()),
            color: Some("   ".into()),
            border_color: Some("\t".into()),
            ..Default::default()
        });
        assert_eq!(ov.bg, None);
        assert_eq!(ov.color, None);
        assert_eq!(ov.border_color, None);
        assert!(!ov.is_empty());

        // Zeroing out remaining options yields an empty override again.
        ov.border_width = None;
        ov.padding = None;
        ov.radius = None;
        ov.opacity = None;
        ov.hidden = None;
        assert!(ov.is_empty());
    }
}
