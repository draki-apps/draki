//! Multi-window live node bounds staging, lazy merged snapshot cache, and node lookup helpers.

use std::collections::{BTreeMap, VecDeque};

use draki_runtime::PRIMARY_WINDOW_LABEL;

use crate::codemap::{CodeMap, format_fallback_node_id, parse_uid_from_node_id};
use crate::protocol::{LiveNodeBounds, LiveNodesSnapshot};

pub(super) const MAX_DRAINED_CMD_FRAMES: usize = 128;

#[derive(Default)]
pub(super) struct WindowFrameNodes {
    pub(super) staging_viewport: (f32, f32),
    pub(super) staging_nodes: Vec<LiveNodeBounds>,
    pub(super) staging_parent_stack: Vec<usize>,
    pub(super) committed_nodes: Vec<LiveNodeBounds>,
    pub(super) viewport: (f32, f32),
    pub(super) participating: bool,
    pub(super) commit_seq: u64,
    pub(super) frame_seq: u64,
    pub(super) meta_registered: bool,
    pub(super) title: String,
    pub(super) route: String,
    pub(super) visible: bool,
    pub(super) page_state_debug: String,
}

#[derive(Default)]
pub(super) struct LiveNodesStore {
    pub(super) windows: BTreeMap<String, WindowFrameNodes>,
    pub(super) staging_label: String,
    /// Monotonic merged frame sequence bumped on every window commit or window removal.
    pub(super) frame_seq: u64,
    /// Lazily rebuilt merged snapshot served by [`super::DevToolsHub::live_nodes`].
    pub(super) cached: LiveNodesSnapshot,
    /// `frame_seq` the cached snapshot was built for (`None` = never built).
    pub(super) cached_frame_seq: Option<u64>,
    /// Number of merged snapshot rebuilds (diagnostics / tests).
    pub(super) cache_rebuilds: u64,
    pub(super) next_commit_seq: u64,
    pub(super) drained_cmd_frames: VecDeque<(u64, u64)>,
}

impl LiveNodesStore {
    pub(super) fn total_committed_nodes(&self) -> usize {
        self.windows
            .values()
            .filter(|w| w.participating)
            .map(|w| w.committed_nodes.len())
            .sum()
    }

    pub(super) fn window_count(&self) -> usize {
        self.windows
            .values()
            .filter(|w| w.participating || w.meta_registered)
            .count()
    }

    pub(super) fn commit_window_frame(&mut self, window_label: &str) {
        let seq = self.next_commit_seq;
        self.next_commit_seq = self.next_commit_seq.saturating_add(1);
        {
            let entry = self.windows.entry(window_label.to_string()).or_default();
            entry.viewport = entry.staging_viewport;
            entry.committed_nodes = std::mem::take(&mut entry.staging_nodes);
            entry.staging_parent_stack.clear();
            entry.participating = true;
            entry.commit_seq = seq;
            entry.frame_seq = entry.frame_seq.saturating_add(1);
        }
        self.mark_dirty();
    }

    /// Bumps the merged frame sequence; the merged snapshot itself is rebuilt lazily on read.
    pub(super) fn mark_dirty(&mut self) {
        self.frame_seq = self.frame_seq.saturating_add(1);
    }

    pub(super) fn rebuild_cache(&mut self) {
        let mut nodes = Vec::with_capacity(self.total_committed_nodes());
        let mut viewport_width: f32 = 0.0;
        let mut viewport_height: f32 = 0.0;
        for window in self.windows.values() {
            if !window.participating {
                continue;
            }
            viewport_width = viewport_width.max(window.viewport.0);
            viewport_height = viewport_height.max(window.viewport.1);
            let base = nodes.len() as u32;
            for node in &window.committed_nodes {
                let mut rebased = node.clone();
                if let Some(parent) = rebased.parent_idx {
                    rebased.parent_idx = Some(base.saturating_add(parent));
                }
                nodes.push(rebased);
            }
        }
        self.cached = LiveNodesSnapshot {
            build_id: 0,
            build_id_hex: String::new(),
            frame_seq: self.frame_seq,
            viewport_width,
            viewport_height,
            nodes,
        };
        self.cached_frame_seq = Some(self.frame_seq);
        self.cache_rebuilds = self.cache_rebuilds.saturating_add(1);
    }
}

pub(super) fn sanitize_viewport(width: f32, height: f32) -> (f32, f32) {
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

pub(super) fn normalize_window_label(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        PRIMARY_WINDOW_LABEL.to_string()
    } else {
        trimmed.to_string()
    }
}

pub(super) fn enrich_live_node(
    mut node: LiveNodeBounds,
    codemap: Option<&CodeMap>,
) -> LiveNodeBounds {
    if let Some(cm) = codemap
        && node.uid != 0
        && let Some(meta) = cm.node(node.uid)
    {
        if node.node_id.is_empty() || parse_uid_from_node_id(&node.node_id) == Some(node.uid) {
            node.node_id = match node.loop_key.as_deref().filter(|k| !k.is_empty()) {
                Some(key) => format!("{}[{key}]", meta.id),
                None => meta.id.clone(),
            };
        }
        if node.test_id.is_none() {
            node.test_id = meta.test_id.clone();
        }
        if node.tag.is_none() {
            node.tag = Some(meta.tag.clone());
        }
        node.clip_children = node.clip_children || meta.clip_children;
    } else if node.node_id.is_empty() && node.uid != 0 {
        node.node_id = format_fallback_node_id(node.uid, node.loop_key.as_deref());
    }
    node
}

pub(super) fn select_node_by_id<'a>(
    nodes: &'a [LiveNodeBounds],
    needle: &str,
    target_uid: Option<u32>,
) -> Option<&'a LiveNodeBounds> {
    let is_visible = |n: &&LiveNodeBounds| n.width > 0.0 && n.height > 0.0;
    nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some(needle) && is_visible(n))
        .or_else(|| nodes.iter().find(|n| n.test_id.as_deref() == Some(needle)))
        .or_else(|| nodes.iter().find(|n| n.node_id == needle && is_visible(n)))
        .or_else(|| nodes.iter().find(|n| n.node_id == needle))
        .or_else(|| {
            target_uid.and_then(|uid| {
                nodes
                    .iter()
                    .find(|n| n.uid == uid && is_visible(n))
                    .or_else(|| nodes.iter().find(|n| n.uid == uid))
            })
        })
}

pub(super) fn nonempty_label(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_string)
}
