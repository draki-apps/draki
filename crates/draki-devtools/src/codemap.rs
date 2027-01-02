//! Sidecar CodeMap loader, validator, O(1) symbolizer, and cross-engine layout anomaly analyzer.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

use crate::protocol::{
    InspectNode, InspectSnapshot, LayoutAnomaly, LiveNodeBounds, LiveNodesSnapshot, SourceLocation,
};

/// Supported `<app>.draki-codemap.json` schema version.
pub const CODEMAP_SCHEMA_VERSION: u32 = 1;
/// Hard upper bound on sidecar CodeMap file size (32 MiB) to prevent OOM on untrusted paths.
pub const MAX_CODEMAP_BYTES: u64 = 32 * 1024 * 1024;
/// Subpixel tolerance (logical px) used when detecting clipping and parent overflow.
pub const LAYOUT_ANOMALY_EPSILON: f32 = 0.5;

/// Formats a 64-bit CodeMap `build_id` as a canonical 16-character lowercase hex string.
pub fn format_build_id_hex(build_id: u64) -> String {
    format!("{build_id:016x}")
}

/// Parses a `build_id` from a hex string (with optional `0x` prefix).
pub fn parse_build_id_hex(raw: &str) -> Result<u64, CodeMapError> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() || hex.len() > 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CodeMapError::InvalidBuildId(trimmed.to_string()));
    }
    u64::from_str_radix(hex, 16).map_err(|_| CodeMapError::InvalidBuildId(trimmed.to_string()))
}

/// Error returned while validating, loading, parsing, or verifying a sidecar CodeMap.
#[derive(Debug, Error)]
pub enum CodeMapError {
    #[error("invalid codemap path: {0}")]
    InvalidPath(String),
    #[error("failed to read codemap `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("codemap `{path}` exceeds maximum allowed size of {max_bytes} bytes")]
    FileTooLarge { path: PathBuf, max_bytes: u64 },
    #[error("failed to parse codemap JSON: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("unsupported codemap schema version {0}; expected {CODEMAP_SCHEMA_VERSION}")]
    UnsupportedVersion(u32),
    #[error("invalid codemap buildId `{0}`")]
    InvalidBuildId(String),
    #[error(
        "codemap build_id mismatch: binary expects {} but codemap has {}",
        format_build_id_hex(*.expected),
        format_build_id_hex(*.actual)
    )]
    BuildIdMismatch { expected: u64, actual: u64 },
}

/// Current CodeMap load/verification state attached to a [`crate::DevToolsHub`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CodeMapStatus {
    /// `DRAKI_CODEMAP` was not configured; `StateApi.inspect()` returns raw unsymbolized nodes.
    #[default]
    None,
    /// Sidecar CodeMap passed path checks and `build_id` verification.
    Loaded,
    /// Sidecar CodeMap parsed cleanly, but its `build_id` did not match the running binary.
    BuildIdMismatch { expected: u64, actual: u64 },
    /// Sidecar CodeMap failed path security validation, I/O, or JSON parsing.
    Error(String),
}

impl CodeMapStatus {
    /// Stable wire status string exposed in `HealthInfo`, `SnapshotDto`, and `InspectSnapshotDto`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Loaded => "loaded",
            Self::BuildIdMismatch { .. } => "build_id_mismatch",
            Self::Error(_) => "error",
        }
    }

    /// Optional diagnostic message describing why symbolization is unavailable.
    pub fn error_message(&self) -> Option<String> {
        match self {
            Self::None | Self::Loaded => None,
            Self::BuildIdMismatch { expected, actual } => Some(format!(
                "codemap build_id mismatch: binary expects {} but codemap has {}",
                format_build_id_hex(*expected),
                format_build_id_hex(*actual)
            )),
            Self::Error(msg) => Some(msg.clone()),
        }
    }
}

/// Original TSX source location stored in a sidecar CodeMap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeMapSourceLocation {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abs_file: Option<String>,
    pub line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<u32>,
}

/// Route metadata entry stored in a sidecar CodeMap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeMapRoute {
    pub variant: String,
    pub pattern: String,
    #[serde(default)]
    pub params: Vec<String>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub layout_ids: Vec<String>,
    #[serde(default)]
    pub slots: Vec<String>,
}

/// Static IR node metadata entry stored in a sidecar CodeMap, keyed by compact `uid: u32`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeMapNode {
    pub uid: u32,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_uid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_id: Option<String>,
    #[serde(default)]
    pub scope: String,
    pub tag: String,
    #[serde(default)]
    pub component_stack: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<CodeMapSourceLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    #[serde(default)]
    pub clip_children: bool,
    #[serde(default)]
    pub has_dark: bool,
    #[serde(default)]
    pub has_hover: bool,
    #[serde(default)]
    pub data_attrs: Vec<String>,
}

fn serialize_build_id<S: Serializer>(val: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&format_build_id_hex(*val))
}

fn deserialize_build_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawBuildId {
        Str(String),
        Num(u64),
    }

    match RawBuildId::deserialize(deserializer)? {
        RawBuildId::Num(n) => Ok(n),
        RawBuildId::Str(s) => parse_build_id_hex(&s).map_err(serde::de::Error::custom),
    }
}

/// Parsed sidecar `<app>.draki-codemap.json` with prebuilt O(1) lookup tables.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeMap {
    pub version: u32,
    #[serde(
        serialize_with = "serialize_build_id",
        deserialize_with = "deserialize_build_id"
    )]
    pub build_id: u64,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub routes: Vec<CodeMapRoute>,
    #[serde(default)]
    pub nodes: Vec<CodeMapNode>,
    #[serde(skip)]
    by_uid: HashMap<u32, usize>,
    #[serde(skip)]
    by_id: HashMap<String, u32>,
    #[serde(skip)]
    by_test_id: HashMap<String, u32>,
}

impl CodeMap {
    /// Parses a CodeMap JSON payload and builds O(1) lookup indexes.
    pub fn from_json_str(raw: &str) -> Result<Self, CodeMapError> {
        let mut cm: Self = serde_json::from_str(raw)?;
        if cm.version != CODEMAP_SCHEMA_VERSION {
            return Err(CodeMapError::UnsupportedVersion(cm.version));
        }
        cm.rebuild_indexes();
        Ok(cm)
    }

    /// Validates `path`, reads `<app>.draki-codemap.json` safely without following symlinks,
    /// parses it, and verifies `build_id` when `expected_build_id` is `Some(id)` with `id != 0`.
    pub fn load_from_path(
        path: &Path,
        expected_build_id: Option<u64>,
    ) -> Result<Self, CodeMapError> {
        let contents = read_safe_codemap_file(path)?;
        let cm = Self::from_json_str(&contents)?;
        if let Some(expected) = expected_build_id
            && expected != 0
            && cm.build_id != expected
        {
            return Err(CodeMapError::BuildIdMismatch {
                expected,
                actual: cm.build_id,
            });
        }
        Ok(cm)
    }

    fn rebuild_indexes(&mut self) {
        self.by_uid = HashMap::with_capacity(self.nodes.len());
        self.by_id = HashMap::with_capacity(self.nodes.len());
        self.by_test_id = HashMap::new();
        for (idx, node) in self.nodes.iter().enumerate() {
            if node.uid != 0 {
                self.by_uid.insert(node.uid, idx);
                if !node.id.is_empty() {
                    self.by_id.insert(node.id.clone(), node.uid);
                }
                if let Some(ref tid) = node.test_id
                    && !tid.is_empty()
                {
                    self.by_test_id.entry(tid.clone()).or_insert(node.uid);
                }
            }
        }
    }

    /// Returns the canonical 16-char lowercase hex representation of `build_id`.
    pub fn build_id_hex(&self) -> String {
        format_build_id_hex(self.build_id)
    }

    /// Verifies that this CodeMap matches `expected_build_id`.
    pub fn verify_build_id(&self, expected_build_id: u64) -> Result<(), CodeMapError> {
        if expected_build_id != 0 && self.build_id != expected_build_id {
            return Err(CodeMapError::BuildIdMismatch {
                expected: expected_build_id,
                actual: self.build_id,
            });
        }
        Ok(())
    }

    /// O(1) lookup of static node metadata by compact binary `uid: u32`.
    pub fn node(&self, uid: u32) -> Option<&CodeMapNode> {
        let &idx = self.by_uid.get(&uid)?;
        self.nodes.get(idx)
    }

    /// O(1) lookup of `uid` by readable node ID (e.g. `"page:Home#5"` or `"page:Home#5[0]"`).
    pub fn uid_for_id(&self, id: &str) -> Option<u32> {
        let trimmed = id.trim();
        if let Some(&uid) = self.by_id.get(trimmed) {
            return Some(uid);
        }
        let base = strip_loop_suffix(trimmed);
        self.by_id.get(base).copied()
    }

    /// O(1) lookup of `uid` by static `data-testid`.
    pub fn uid_for_test_id(&self, test_id: &str) -> Option<u32> {
        self.by_test_id.get(test_id.trim()).copied()
    }

    /// Formats a symbolized readable node ID for `(uid, loop_key)`.
    pub fn resolve_node_id(&self, uid: u32, loop_key: Option<&str>) -> Option<String> {
        let node = self.node(uid)?;
        Some(append_loop_key(&node.id, loop_key))
    }

    /// Offline symbolization of a raw [`LiveNodesSnapshot`] returned by an app without `DRAKI_CODEMAP`.
    pub fn symbolize_live_nodes(
        &self,
        engine: &str,
        snapshot: &LiveNodesSnapshot,
        window_label: Option<&str>,
    ) -> Result<InspectSnapshot, CodeMapError> {
        self.verify_build_id(snapshot.build_id)?;
        let filtered: Vec<LiveNodeBounds> = match window_label
            .map(str::trim)
            .filter(|label| !label.is_empty())
        {
            Some(label) => {
                let mut old_to_new: Vec<Option<u32>> = vec![None; snapshot.nodes.len()];
                let mut out = Vec::new();
                for (old_idx, node) in snapshot.nodes.iter().enumerate() {
                    if node.window_label == label {
                        let new_idx = out.len() as u32;
                        old_to_new[old_idx] = Some(new_idx);
                        out.push(node.clone());
                    }
                }
                for node in &mut out {
                    node.parent_idx = node
                        .parent_idx
                        .and_then(|old_p| old_to_new.get(old_p as usize).copied().flatten());
                }
                out
            }
            None => snapshot.nodes.clone(),
        };
        let window_frame = WindowInspectInput {
            viewport_width: snapshot.viewport_width,
            viewport_height: snapshot.viewport_height,
            frame_seq: snapshot.frame_seq,
            nodes: &filtered,
        };
        Ok(build_inspect_snapshot(
            engine,
            if snapshot.build_id != 0 {
                snapshot.build_id
            } else {
                self.build_id
            },
            &[window_frame],
            Some(self),
            &CodeMapStatus::Loaded,
        ))
    }
}

/// Formats a compact fallback node ID (`"uid:42"` or `"uid:42[0]"`) when no CodeMap is loaded.
pub fn format_fallback_node_id(uid: u32, loop_key: Option<&str>) -> String {
    let base = format!("uid:{uid}");
    append_loop_key(&base, loop_key)
}

/// Parses a `uid: u32` from `"uid:42"`, `"uid:42[0]"`, `"u:42[0]"`, or bare `"42"`.
pub fn parse_uid_from_node_id(raw: &str) -> Option<u32> {
    let base = strip_loop_suffix(raw.trim());
    let digits = base
        .strip_prefix("uid:")
        .or_else(|| base.strip_prefix("u:"))
        .unwrap_or(base);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok().filter(|&uid| uid != 0)
}

fn strip_loop_suffix(id: &str) -> &str {
    id.split('[').next().unwrap_or(id)
}

fn append_loop_key(base: &str, loop_key: Option<&str>) -> String {
    match loop_key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(key) => format!("{base}[{key}]"),
        None => base.to_string(),
    }
}

/// Validates and reads a local sidecar CodeMap JSON file without following target symlinks or
/// permitting `..` path traversal, non-regular files, or oversized payloads.
pub fn read_safe_codemap_file(path: &Path) -> Result<String, CodeMapError> {
    let raw = path
        .to_str()
        .ok_or_else(|| CodeMapError::InvalidPath("path must be valid UTF-8".to_string()))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CodeMapError::InvalidPath(
            "path must not be empty".to_string(),
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(CodeMapError::InvalidPath(
            "path must not contain control characters".to_string(),
        ));
    }

    let checked = Path::new(trimmed);
    if trimmed.split(['/', '\\']).any(|seg| seg == "..")
        || checked
            .components()
            .any(|comp| matches!(comp, Component::ParentDir) || comp.as_os_str() == "..")
    {
        return Err(CodeMapError::InvalidPath(
            "path must not contain parent directory traversal ('..')".to_string(),
        ));
    }

    let file_name = checked
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| CodeMapError::InvalidPath("path must point to a JSON file".to_string()))?;
    if !file_name.to_ascii_lowercase().ends_with(".json") {
        return Err(CodeMapError::InvalidPath(
            "codemap file must have a `.json` extension".to_string(),
        ));
    }

    let lstat = std::fs::symlink_metadata(checked).map_err(|source| CodeMapError::Io {
        path: checked.to_path_buf(),
        source,
    })?;
    if lstat.file_type().is_symlink() {
        return Err(CodeMapError::InvalidPath(
            "codemap path must not be a symlink".to_string(),
        ));
    }
    if !lstat.file_type().is_file() {
        return Err(CodeMapError::InvalidPath(
            "codemap path must be a regular file".to_string(),
        ));
    }
    if lstat.len() > MAX_CODEMAP_BYTES {
        return Err(CodeMapError::FileTooLarge {
            path: checked.to_path_buf(),
            max_bytes: MAX_CODEMAP_BYTES,
        });
    }

    let file = File::open(checked).map_err(|source| CodeMapError::Io {
        path: checked.to_path_buf(),
        source,
    })?;
    let fstat = file.metadata().map_err(|source| CodeMapError::Io {
        path: checked.to_path_buf(),
        source,
    })?;
    if !fstat.is_file() {
        return Err(CodeMapError::InvalidPath(
            "codemap target changed to a non-regular file".to_string(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if fstat.dev() != lstat.dev() || fstat.ino() != lstat.ino() {
            return Err(CodeMapError::InvalidPath(
                "codemap target changed during open (possible symlink swap)".to_string(),
            ));
        }
    }
    if fstat.len() > MAX_CODEMAP_BYTES {
        return Err(CodeMapError::FileTooLarge {
            path: checked.to_path_buf(),
            max_bytes: MAX_CODEMAP_BYTES,
        });
    }

    let mut bytes = Vec::with_capacity(fstat.len().min(MAX_CODEMAP_BYTES) as usize);
    file.take(MAX_CODEMAP_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|source| CodeMapError::Io {
            path: checked.to_path_buf(),
            source,
        })?;
    if bytes.len() as u64 > MAX_CODEMAP_BYTES {
        return Err(CodeMapError::FileTooLarge {
            path: checked.to_path_buf(),
            max_bytes: MAX_CODEMAP_BYTES,
        });
    }
    String::from_utf8(bytes)
        .map_err(|err| CodeMapError::InvalidPath(format!("codemap file is not valid UTF-8: {err}")))
}

/// Per-window live geometry input passed to [`build_inspect_snapshot`].
pub struct WindowInspectInput<'a> {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub frame_seq: u64,
    pub nodes: &'a [LiveNodeBounds],
}

#[derive(Clone, Copy)]
struct Rect {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl Rect {
    fn from_xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            min_x: x,
            min_y: y,
            max_x: x + w.max(0.0),
            max_y: y + h.max(0.0),
        }
    }

    fn intersect(self, other: Self) -> Self {
        let min_x = self.min_x.max(other.min_x);
        let min_y = self.min_y.max(other.min_y);
        let max_x = self.max_x.min(other.max_x).max(min_x);
        let max_y = self.max_y.min(other.max_y).max(min_y);
        Self {
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }
}

fn snap_overflow(delta: f32) -> f32 {
    if delta > LAYOUT_ANOMALY_EPSILON && delta.is_finite() {
        delta
    } else {
        0.0
    }
}

fn compute_overflow(child: Rect, container: Rect) -> (f32, f32) {
    let over_x = (container.min_x - child.min_x)
        .max(child.max_x - container.max_x)
        .max(0.0);
    let over_y = (container.min_y - child.min_y)
        .max(child.max_y - container.max_y)
        .max(0.0);
    (snap_overflow(over_x), snap_overflow(over_y))
}

fn is_clipped_by(child: Rect, clip: Rect) -> bool {
    child.min_x < clip.min_x - LAYOUT_ANOMALY_EPSILON
        || child.min_y < clip.min_y - LAYOUT_ANOMALY_EPSILON
        || child.max_x > clip.max_x + LAYOUT_ANOMALY_EPSILON
        || child.max_y > clip.max_y + LAYOUT_ANOMALY_EPSILON
}

/// Joins live per-window node geometry with an optional [`CodeMap`] in O(1) per node,
/// assembling parent/child indices, depths, and `clipped` / `overflow` / `zero_size` flags.
pub fn build_inspect_snapshot(
    engine: &str,
    build_id: u64,
    windows: &[WindowInspectInput<'_>],
    codemap: Option<&CodeMap>,
    status: &CodeMapStatus,
) -> InspectSnapshot {
    let total_nodes: usize = windows.iter().map(|w| w.nodes.len()).sum();
    let mut out_nodes = Vec::with_capacity(total_nodes);
    let mut max_frame_seq: u64 = 0;
    let mut max_vw: f32 = 0.0;
    let mut max_vh: f32 = 0.0;
    let mut anomaly_count: u32 = 0;

    for win in windows {
        max_frame_seq = max_frame_seq.max(win.frame_seq);
        max_vw = max_vw.max(win.viewport_width);
        max_vh = max_vh.max(win.viewport_height);

        let base_idx = out_nodes.len() as u32;
        let count = win.nodes.len();
        let viewport_rect = (win.viewport_width > 0.0 && win.viewport_height > 0.0)
            .then(|| Rect::from_xywh(0.0, 0.0, win.viewport_width, win.viewport_height));

        // Precompute valid local parent links, children lists, effective clip flags, depths, and
        // inherited clip rectangles cleanly (guarding against out-of-range or cyclic indices).
        let mut parents: Vec<Option<usize>> = vec![None; count];
        let mut children_local: Vec<Vec<u32>> = vec![Vec::new(); count];
        let mut effective_clip: Vec<bool> = Vec::with_capacity(count);
        for (i, raw) in win.nodes.iter().enumerate() {
            let cm_node = codemap.and_then(|cm| cm.node(raw.uid));
            effective_clip.push(raw.clip_children || cm_node.is_some_and(|m| m.clip_children));
            if let Some(p) = raw.parent_idx.map(|v| v as usize)
                && p < count
                && p != i
            {
                parents[i] = Some(p);
                children_local[p].push(base_idx + i as u32);
            }
        }

        let mut depths: Vec<Option<u32>> = vec![None; count];
        let mut inherited_clips: Vec<Option<Option<Rect>>> = vec![None; count];
        for i in 0..count {
            resolve_depth_and_clip(
                i,
                &parents,
                win.nodes,
                &effective_clip,
                viewport_rect,
                &mut depths,
                &mut inherited_clips,
            );
        }

        for (i, raw) in win.nodes.iter().enumerate() {
            let cm_node = codemap.and_then(|cm| cm.node(raw.uid));
            let child_rect = Rect::from_xywh(raw.x, raw.y, raw.width, raw.height);
            let zero_size = raw.width <= 0.0 || raw.height <= 0.0;

            let container_rect = parents[i]
                .and_then(|p| {
                    let parent = &win.nodes[p];
                    (parent.width > 0.0 && parent.height > 0.0)
                        .then(|| Rect::from_xywh(parent.x, parent.y, parent.width, parent.height))
                })
                .or(viewport_rect);
            let (overflow_x, overflow_y) = match (zero_size, container_rect) {
                (false, Some(container)) => compute_overflow(child_rect, container),
                _ => (0.0, 0.0),
            };
            let active_clip = inherited_clips[i].flatten();
            let clipped =
                !zero_size && active_clip.is_some_and(|clip| is_clipped_by(child_rect, clip));

            let anomalies = LayoutAnomaly {
                clipped,
                overflow_x,
                overflow_y,
                zero_size,
            };
            if anomalies.has_any() {
                anomaly_count = anomaly_count.saturating_add(1);
            }

            let node_id = if let Some(cm) = cm_node {
                append_loop_key(&cm.id, raw.loop_key.as_deref())
            } else if !raw.node_id.is_empty() {
                raw.node_id.clone()
            } else if raw.uid != 0 {
                format_fallback_node_id(raw.uid, raw.loop_key.as_deref())
            } else {
                format!("node:{i}")
            };

            let test_id = raw
                .test_id
                .clone()
                .or_else(|| cm_node.and_then(|m| m.test_id.clone()));
            let scope = cm_node.map(|m| m.scope.clone());
            let tag = cm_node.map(|m| m.tag.clone()).or_else(|| raw.tag.clone());
            let source = cm_node.and_then(|m| {
                m.source.as_ref().map(|s| SourceLocation {
                    file: s.file.clone(),
                    line: s.line,
                    col: s.col,
                })
            });
            let component_stack = cm_node
                .map(|m| m.component_stack.clone())
                .unwrap_or_default();
            let class_name = cm_node.and_then(|m| m.class_name.clone());
            let props = cm_node.map(|m| m.props.clone()).unwrap_or_default();

            out_nodes.push(InspectNode {
                index: base_idx + i as u32,
                parent_idx: parents[i].map(|p| base_idx + p as u32),
                children: std::mem::take(&mut children_local[i]),
                depth: depths[i].unwrap_or(0),
                uid: raw.uid,
                loop_key: raw.loop_key.clone(),
                node_id,
                test_id,
                scope,
                tag,
                text: raw.text.clone(),
                window_label: raw.window_label.clone(),
                x: raw.x,
                y: raw.y,
                width: raw.width,
                height: raw.height,
                clip_children: effective_clip[i],
                source,
                component_stack,
                class_name,
                props,
                anomalies,
            });
        }
    }

    InspectSnapshot {
        engine: engine.to_string(),
        build_id,
        build_id_hex: format_build_id_hex(build_id),
        frame_seq: max_frame_seq,
        viewport_width: max_vw,
        viewport_height: max_vh,
        symbolized: codemap.is_some(),
        codemap_status: status.as_str().to_string(),
        codemap_error: status.error_message(),
        anomaly_count,
        nodes: out_nodes,
    }
}

fn resolve_depth_and_clip(
    start: usize,
    parents: &[Option<usize>],
    nodes: &[LiveNodeBounds],
    effective_clip: &[bool],
    viewport_rect: Option<Rect>,
    depths: &mut [Option<u32>],
    inherited_clips: &mut [Option<Option<Rect>>],
) {
    if depths[start].is_some() {
        return;
    }

    // Walk up iteratively to avoid recursion on deep UI trees and break any accidental cycle.
    let mut chain = Vec::new();
    let mut cur = start;
    while depths[cur].is_none() {
        if chain.contains(&cur) {
            // Defensive cycle break: treat cycle head as root.
            depths[cur] = Some(0);
            inherited_clips[cur] = Some(viewport_rect);
            break;
        }
        chain.push(cur);
        match parents[cur] {
            Some(p) => cur = p,
            None => break,
        }
    }

    for &idx in chain.iter().rev() {
        if depths[idx].is_some() {
            continue;
        }
        match parents[idx] {
            None => {
                depths[idx] = Some(0);
                inherited_clips[idx] = Some(viewport_rect);
            }
            Some(p) => {
                let p_depth = depths[p].unwrap_or(0);
                depths[idx] = Some(p_depth.saturating_add(1));
                let p_clip = inherited_clips[p].flatten();
                let next_clip = if effective_clip[p] {
                    let p_bounds =
                        Rect::from_xywh(nodes[p].x, nodes[p].y, nodes[p].width, nodes[p].height);
                    Some(match p_clip {
                        Some(existing) => existing.intersect(p_bounds),
                        None => p_bounds,
                    })
                } else {
                    p_clip
                };
                inherited_clips[idx] = Some(next_clip);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDirGuard;

    fn sample_codemap_json(build_id_hex: &str) -> String {
        serde_json::json!({
            "version": 1,
            "buildId": build_id_hex,
            "engine": "gpui",
            "routes": [
                {
                    "variant": "Home",
                    "pattern": "/",
                    "params": [],
                    "source": "app/page.tsx",
                    "layoutIds": ["Root"],
                    "slots": []
                }
            ],
            "nodes": [
                {
                    "uid": 1,
                    "id": "page:Home#0",
                    "scope": "page:Home",
                    "tag": "Container",
                    "componentStack": ["HomePage"],
                    "source": { "file": "app/page.tsx", "line": 10, "col": 5 },
                    "className": "overflow-hidden w-20",
                    "props": { "clip": "true" },
                    "clipChildren": true,
                    "hasDark": false,
                    "hasHover": false,
                    "dataAttrs": []
                },
                {
                    "uid": 2,
                    "id": "page:Home#1",
                    "parentUid": 1,
                    "testId": "item-row",
                    "scope": "page:Home",
                    "tag": "Button",
                    "componentStack": ["HomePage", "SidebarItem"],
                    "source": { "file": "app/page.tsx", "line": 14, "col": 7 },
                    "className": "px-3 py-2",
                    "props": { "on_press": "action:Open" },
                    "clipChildren": false,
                    "hasDark": true,
                    "hasHover": true,
                    "dataAttrs": ["active"]
                },
                {
                    "uid": 3,
                    "id": "page:Home#2",
                    "parentUid": 1,
                    "scope": "page:Home",
                    "tag": "Text",
                    "componentStack": ["HomePage"],
                    "source": { "file": "app/page.tsx", "line": 16, "col": 7 },
                    "props": { "content": "state.title" },
                    "clipChildren": false,
                    "hasDark": false,
                    "hasHover": false,
                    "dataAttrs": []
                }
            ]
        })
        .to_string()
    }

    #[test]
    fn codemap_load_validates_build_id_path_traversal_symlinks_and_extension() {
        let dir = TempDirGuard::new("codemap-sec");
        let valid_path = dir.path().join("demo.draki-codemap.json");
        std::fs::write(&valid_path, sample_codemap_json("0123456789abcdef"))
            .expect("write valid codemap");

        let loaded = CodeMap::load_from_path(&valid_path, Some(0x0123_4567_89ab_cdef))
            .expect("matching build_id loads");
        assert_eq!(loaded.build_id, 0x0123_4567_89ab_cdef);
        assert_eq!(loaded.build_id_hex(), "0123456789abcdef");
        assert_eq!(loaded.uid_for_id("page:Home#1[2]"), Some(2));
        assert_eq!(loaded.uid_for_test_id("item-row"), Some(2));
        assert_eq!(
            loaded.resolve_node_id(2, Some("item-a")).as_deref(),
            Some("page:Home#1[item-a]")
        );

        let mismatch = CodeMap::load_from_path(&valid_path, Some(0xfedc_ba98_7654_3210))
            .expect_err("mismatched build_id must fail");
        assert!(matches!(
            mismatch,
            CodeMapError::BuildIdMismatch {
                expected: 0xfedc_ba98_7654_3210,
                actual: 0x0123_4567_89ab_cdef
            }
        ));

        let assert_invalid_path =
            |path: &Path, expected_substr: &str| match CodeMap::load_from_path(path, None) {
                Err(CodeMapError::InvalidPath(msg)) => assert!(
                    msg.contains(expected_substr),
                    "expected InvalidPath containing {expected_substr:?} for {}, got {msg:?}",
                    path.display()
                ),
                other => panic!("expected InvalidPath for {}, got {other:?}", path.display()),
            };

        // Parent traversal `..` is rejected before touching disk (including verbatim Windows paths).
        for bad_traversal in [
            PathBuf::from("sub/../demo.draki-codemap.json"),
            PathBuf::from(r"sub\..\demo.draki-codemap.json"),
            PathBuf::from(r"\\?\C:\temp\sub\..\demo.draki-codemap.json"),
            PathBuf::from(format!(
                "{}/sub/../demo.draki-codemap.json",
                dir.path().display()
            )),
        ] {
            assert_invalid_path(&bad_traversal, "parent directory traversal");
        }

        // Double dots within a filename segment (`..` substring, not a parent traversal) remain valid.
        let double_dot_file = dir.path().join("demo..draki-codemap.json");
        std::fs::write(&double_dot_file, sample_codemap_json("0123456789abcdef"))
            .expect("write double-dot filename");
        assert!(CodeMap::load_from_path(&double_dot_file, Some(0x0123_4567_89ab_cdef)).is_ok());

        // Empty and control-char paths rejected.
        assert_invalid_path(Path::new("   "), "must not be empty");
        assert_invalid_path(Path::new("bad\nname.json"), "control characters");

        // Non-JSON extension rejected.
        let bad_ext = dir.path().join("demo.txt");
        std::fs::write(&bad_ext, "{}").expect("write txt");
        assert_invalid_path(&bad_ext, ".json");

        // Directory rejected.
        let dir_json = dir.path().join("dir.json");
        std::fs::create_dir(&dir_json).expect("mkdir");
        assert_invalid_path(&dir_json, "regular file");

        // Symlink rejected on Unix.
        #[cfg(unix)]
        {
            let link_path = dir.path().join("link.draki-codemap.json");
            std::os::unix::fs::symlink(&valid_path, &link_path).expect("create symlink");
            assert_invalid_path(&link_path, "symlink");
        }

        // Unsupported version rejected.
        let bad_ver = serde_json::json!({
            "version": 99,
            "buildId": "0123456789abcdef",
            "engine": "gpui",
            "nodes": []
        })
        .to_string();
        assert!(matches!(
            CodeMap::from_json_str(&bad_ver),
            Err(CodeMapError::UnsupportedVersion(99))
        ));

        // Build ID hex/numeric parsing and UID node ID parsing edge cases.
        assert_eq!(parse_build_id_hex("0X00ff").expect("0X hex"), 0xff);
        assert_eq!(
            parse_build_id_hex("  ABCDEF01  ").expect("uppercase hex"),
            0xabcdef01
        );
        assert!(matches!(
            parse_build_id_hex(""),
            Err(CodeMapError::InvalidBuildId(_))
        ));
        assert!(matches!(
            parse_build_id_hex("10000000000000000"),
            Err(CodeMapError::InvalidBuildId(_))
        ));
        assert!(matches!(
            parse_build_id_hex("0xzzzz"),
            Err(CodeMapError::InvalidBuildId(_))
        ));
        let numeric_cm = CodeMap::from_json_str(
            r#"{"version": 1, "buildId": 42, "engine": "iced", "nodes": []}"#,
        )
        .expect("numeric buildId");
        assert_eq!(numeric_cm.build_id, 42);
        assert_eq!(parse_uid_from_node_id("uid:0"), None);
        assert_eq!(parse_uid_from_node_id("u:42[row-1]"), Some(42));
        assert_eq!(parse_uid_from_node_id("42"), Some(42));
        assert_eq!(parse_uid_from_node_id("page:Home#1"), None);
    }

    #[test]
    fn inspect_builds_hierarchy_symbolizes_in_o1_and_flags_clipped_overflow_and_zero_size() {
        let cm = CodeMap::from_json_str(&sample_codemap_json("00000000deadbeef"))
            .expect("parse codemap");
        let raw_nodes = vec![
            LiveNodeBounds {
                uid: 1,
                loop_key: None,
                parent_idx: None,
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".to_string(),
                x: 0.0,
                y: 0.0,
                width: 80.0,
                height: 200.0,
                clip_children: true,
            },
            LiveNodeBounds {
                uid: 2,
                loop_key: Some("row-0".to_string()),
                parent_idx: Some(0),
                node_id: String::new(),
                test_id: Some("item-row".to_string()),
                tag: None,
                text: Some("Wide Sidebar Button".to_string()),
                window_label: "main".to_string(),
                x: 10.0,
                y: 12.0,
                width: 150.0, // overflows 80px clipping container by 80px (10+150 - 80)
                height: 32.0,
                clip_children: false,
            },
            LiveNodeBounds {
                uid: 3,
                loop_key: None,
                parent_idx: Some(0),
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: Some("Collapsed".to_string()),
                window_label: "main".to_string(),
                x: 10.0,
                y: 50.0,
                width: 0.0, // zero_size anomaly
                height: 20.0,
                clip_children: false,
            },
        ];

        // 1. Unsymbolized (no CodeMap): raw compact uid tree still computes hierarchy & anomalies.
        let raw_inspect = build_inspect_snapshot(
            "gpui",
            0x0000_0000_dead_beef,
            &[WindowInspectInput {
                viewport_width: 800.0,
                viewport_height: 600.0,
                frame_seq: 5,
                nodes: &raw_nodes,
            }],
            None,
            &CodeMapStatus::None,
        );
        assert!(!raw_inspect.symbolized);
        assert_eq!(raw_inspect.codemap_status, "none");
        assert_eq!(raw_inspect.anomaly_count, 2);
        assert_eq!(raw_inspect.nodes[0].node_id, "uid:1");
        assert_eq!(raw_inspect.nodes[0].children, vec![1, 2]);
        assert_eq!(raw_inspect.nodes[1].node_id, "uid:2[row-0]");
        assert_eq!(raw_inspect.nodes[1].parent_idx, Some(0));
        assert_eq!(raw_inspect.nodes[1].depth, 1);
        assert!(raw_inspect.nodes[1].anomalies.clipped);
        assert!((raw_inspect.nodes[1].anomalies.overflow_x - 80.0).abs() < 1e-3);
        assert_eq!(raw_inspect.nodes[1].anomalies.overflow_y, 0.0);
        assert!(!raw_inspect.nodes[1].anomalies.zero_size);
        assert!(raw_inspect.nodes[2].anomalies.zero_size);
        assert!(!raw_inspect.nodes[2].anomalies.clipped);

        // 2. Symbolized (with CodeMap): enriches source, component_stack, class_name, props, tag.
        let sym_inspect = build_inspect_snapshot(
            "gpui",
            0x0000_0000_dead_beef,
            &[WindowInspectInput {
                viewport_width: 800.0,
                viewport_height: 600.0,
                frame_seq: 5,
                nodes: &raw_nodes,
            }],
            Some(&cm),
            &CodeMapStatus::Loaded,
        );
        assert!(sym_inspect.symbolized);
        assert_eq!(sym_inspect.codemap_status, "loaded");
        assert_eq!(sym_inspect.nodes[0].node_id, "page:Home#0");
        assert_eq!(sym_inspect.nodes[1].node_id, "page:Home#1[row-0]");
        assert_eq!(sym_inspect.nodes[1].tag.as_deref(), Some("Button"));
        assert_eq!(
            sym_inspect.nodes[1].component_stack,
            vec!["HomePage", "SidebarItem"]
        );
        assert_eq!(
            sym_inspect.nodes[1].source,
            Some(SourceLocation {
                file: "app/page.tsx".to_string(),
                line: 14,
                col: Some(7),
            })
        );
        assert_eq!(
            sym_inspect.nodes[1].class_name.as_deref(),
            Some("px-3 py-2")
        );
        assert_eq!(
            sym_inspect.nodes[1]
                .props
                .get("on_press")
                .map(String::as_str),
            Some("action:Open")
        );
    }

    #[test]
    fn inspect_handles_codemap_clip_fallback_epsilon_cycles_and_multi_window_symbolization() {
        let cm = CodeMap::from_json_str(&sample_codemap_json("00000000deadbeef"))
            .expect("parse codemap");

        // 1. CodeMapNode.clip_children supplies clipping even when raw.clip_children == false,
        //    and LAYOUT_ANOMALY_EPSILON (0.5px) suppresses 0.4px noise while flagging 0.6px overflow.
        let epsilon_nodes = vec![
            LiveNodeBounds {
                uid: 1, // CodeMap has clipChildren: true
                loop_key: None,
                parent_idx: None,
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 10.0,
                y: 10.0,
                width: 100.0,
                height: 50.0,
                clip_children: false,
            },
            LiveNodeBounds {
                uid: 2,
                loop_key: Some("subpixel".into()),
                parent_idx: Some(0),
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 9.6, // 0.4px left overflow <= 0.5px epsilon
                y: 10.0,
                width: 100.4,
                height: 50.4, // 0.4px bottom overflow <= 0.5px epsilon
                clip_children: false,
            },
            LiveNodeBounds {
                uid: 2,
                loop_key: Some("vertical".into()),
                parent_idx: Some(0),
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 10.0,
                y: 10.0,
                width: 90.0,
                height: 50.6, // 0.6px bottom overflow > 0.5px epsilon
                clip_children: false,
            },
        ];
        let eps_inspect = build_inspect_snapshot(
            "iced",
            0x0000_0000_dead_beef,
            &[WindowInspectInput {
                viewport_width: 800.0,
                viewport_height: 600.0,
                frame_seq: 1,
                nodes: &epsilon_nodes,
            }],
            Some(&cm),
            &CodeMapStatus::Loaded,
        );
        assert!(eps_inspect.nodes[0].clip_children);
        assert!(!eps_inspect.nodes[1].anomalies.has_any());
        assert!(eps_inspect.nodes[2].anomalies.clipped);
        assert!((eps_inspect.nodes[2].anomalies.overflow_y - 0.6).abs() < 1e-3);

        // 2. Cyclic parent_idx (0 <-> 1) and self-parent (2 -> 2) terminate cleanly without panicking.
        let cyclic_nodes = vec![
            LiveNodeBounds {
                uid: 1,
                loop_key: None,
                parent_idx: Some(1),
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
                clip_children: false,
            },
            LiveNodeBounds {
                uid: 2,
                loop_key: None,
                parent_idx: Some(0),
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 50.0,
                clip_children: false,
            },
            LiveNodeBounds {
                uid: 3,
                loop_key: None,
                parent_idx: Some(2), // self-parent ignored
                node_id: String::new(),
                test_id: None,
                tag: None,
                text: None,
                window_label: "main".into(),
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 20.0,
                clip_children: false,
            },
        ];
        let cyc_inspect = build_inspect_snapshot(
            "iced",
            0x0000_0000_dead_beef,
            &[WindowInspectInput {
                viewport_width: 800.0,
                viewport_height: 600.0,
                frame_seq: 2,
                nodes: &cyclic_nodes,
            }],
            Some(&cm),
            &CodeMapStatus::Loaded,
        );
        assert_eq!(cyc_inspect.nodes.len(), 3);
        assert_eq!(cyc_inspect.nodes[2].parent_idx, None);
        assert_eq!(cyc_inspect.nodes[2].depth, 0);

        // 3. Multi-window offline symbolize_live_nodes filtering a non-first window remaps parent_idx.
        let merged = LiveNodesSnapshot {
            build_id: 0x0000_0000_dead_beef,
            build_id_hex: "00000000deadbeef".into(),
            frame_seq: 9,
            viewport_width: 800.0,
            viewport_height: 600.0,
            nodes: vec![
                LiveNodeBounds {
                    uid: 1,
                    loop_key: None,
                    parent_idx: None,
                    node_id: "uid:1".into(),
                    test_id: None,
                    tag: None,
                    text: None,
                    window_label: "main".into(),
                    x: 0.0,
                    y: 0.0,
                    width: 400.0,
                    height: 300.0,
                    clip_children: false,
                },
                LiveNodeBounds {
                    uid: 1,
                    loop_key: None,
                    parent_idx: None,
                    node_id: "uid:1".into(),
                    test_id: None,
                    tag: None,
                    text: None,
                    window_label: "inspector".into(),
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 60.0,
                    clip_children: true,
                },
                LiveNodeBounds {
                    uid: 2,
                    loop_key: Some("sec-0".into()),
                    parent_idx: Some(1), // index 1 in merged snapshot == index 0 in filtered "inspector"
                    node_id: "uid:2[sec-0]".into(),
                    test_id: Some("item-row".into()),
                    tag: None,
                    text: Some("Overflow".into()),
                    window_label: "inspector".into(),
                    x: 0.0,
                    y: 0.0,
                    width: 150.0,
                    height: 24.0,
                    clip_children: false,
                },
            ],
        };
        let sec = cm
            .symbolize_live_nodes("gpui", &merged, Some("inspector"))
            .expect("filter secondary window");
        assert!(sec.symbolized);
        assert_eq!(sec.nodes.len(), 2);
        assert_eq!(sec.nodes[0].children, vec![1]);
        assert_eq!(sec.nodes[1].parent_idx, Some(0));
        assert_eq!(sec.nodes[1].depth, 1);
        assert_eq!(sec.nodes[1].node_id, "page:Home#1[sec-0]");
        assert!(sec.nodes[1].anomalies.clipped);
        assert!((sec.nodes[1].anomalies.overflow_x - 50.0).abs() < 1e-3);
    }
}
