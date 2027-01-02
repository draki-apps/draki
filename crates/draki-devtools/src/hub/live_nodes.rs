//! Multi-window live node bounds staging, thread-local lock-free [`FrameStagingBuffer`],
//! lazy merged snapshot cache, and node lookup helpers.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use draki_runtime::PRIMARY_WINDOW_LABEL;

use crate::codemap::{CodeMap, format_fallback_node_id, parse_uid_from_node_id};
use crate::protocol::{LiveNodeBounds, LiveNodesSnapshot, StagedNodeBounds};

pub(super) const MAX_DRAINED_CMD_FRAMES: usize = 128;
const MAX_TLS_STAGING_SLOTS: usize = 32;

/// Reused-capacity thread-local frame staging buffer eliminating per-node mutex locks and
/// `window_label` allocations during `paint()` / `draw()`.
pub(super) struct FrameStagingBuffer {
    pub(super) hub_id: u64,
    pub(super) window_label: String,
    pub(super) viewport: (f32, f32),
    pub(super) nodes: Vec<StagedNodeBounds>,
    pub(super) parent_stack: Vec<u32>,
    pub(super) in_frame: bool,
    pub(super) last_touch: u64,
}

impl FrameStagingBuffer {
    fn new(hub_id: u64, window_label: &str, viewport: (f32, f32), touch: u64) -> Self {
        Self {
            hub_id,
            window_label: window_label.to_string(),
            viewport,
            nodes: Vec::new(),
            parent_stack: Vec::new(),
            in_frame: false,
            last_touch: touch,
        }
    }
}

#[derive(Default)]
struct FrameStagingTls {
    touch_clock: u64,
    /// `(hub_id, slot_idx)` of the most recent `begin_frame_nodes[_for]` on this thread.
    current_active: Option<(u64, usize)>,
    slots: Vec<FrameStagingBuffer>,
}

impl FrameStagingTls {
    #[inline]
    fn next_touch(&mut self) -> u64 {
        self.touch_clock = self.touch_clock.wrapping_add(1);
        self.touch_clock
    }

    fn find_slot_idx(&self, hub_id: u64, window_label: &str) -> Option<usize> {
        if let Some((active_hub, active_idx)) = self.current_active
            && active_hub == hub_id
            && let Some(slot) = self.slots.get(active_idx)
            && slot.hub_id == hub_id
            && slot.window_label == window_label
        {
            return Some(active_idx);
        }
        self.slots
            .iter()
            .position(|s| s.hub_id == hub_id && s.window_label == window_label)
    }

    fn find_or_insert_slot(
        &mut self,
        hub_id: u64,
        window_label: &str,
        default_viewport: (f32, f32),
    ) -> usize {
        if let Some(idx) = self.find_slot_idx(hub_id, window_label) {
            let touch = self.next_touch();
            self.slots[idx].last_touch = touch;
            return idx;
        }
        let touch = self.next_touch();
        if self.slots.len() >= MAX_TLS_STAGING_SLOTS {
            let evict_idx = self
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.in_frame)
                .min_by_key(|(_, s)| s.last_touch)
                .or_else(|| {
                    self.slots
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, s)| s.last_touch)
                })
                .map_or(0, |(idx, _)| idx);
            self.slots[evict_idx] =
                FrameStagingBuffer::new(hub_id, window_label, default_viewport, touch);
            if self
                .current_active
                .is_some_and(|(_, active_idx)| active_idx == evict_idx)
            {
                self.current_active = None;
            }
            return evict_idx;
        }
        let idx = self.slots.len();
        self.slots.push(FrameStagingBuffer::new(
            hub_id,
            window_label,
            default_viewport,
            touch,
        ));
        idx
    }

    fn resolve_target_slot(&mut self, hub_id: u64, explicit_window: Option<&str>) -> usize {
        if let Some((active_hub, active_idx)) = self.current_active
            && active_hub == hub_id
            && let Some(slot) = self.slots.get(active_idx)
            && slot.hub_id == hub_id
            && explicit_window.is_none_or(|w| w == slot.window_label)
        {
            return active_idx;
        }
        if let Some(win) = explicit_window {
            return self.find_or_insert_slot(hub_id, win, (0.0, 0.0));
        }
        if let Some(idx) = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.hub_id == hub_id)
            .max_by_key(|(_, s)| s.last_touch)
            .map(|(idx, _)| idx)
        {
            self.current_active = Some((hub_id, idx));
            return idx;
        }
        let idx = self.find_or_insert_slot(hub_id, PRIMARY_WINDOW_LABEL, (0.0, 0.0));
        self.current_active = Some((hub_id, idx));
        idx
    }
}

thread_local! {
    static FRAME_STAGING_TLS: RefCell<FrameStagingTls> = RefCell::new(FrameStagingTls::default());
}

pub(super) fn tls_begin_frame(hub_id: u64, window_label: &str, vw: f32, vh: f32) {
    let label = normalize_window_label_str(window_label);
    let viewport = sanitize_viewport(vw, vh);
    FRAME_STAGING_TLS.with(|cell| {
        let mut tls = cell.borrow_mut();
        let idx = tls.find_or_insert_slot(hub_id, label, viewport);
        let touch = tls.next_touch();
        let slot = &mut tls.slots[idx];
        slot.viewport = viewport;
        slot.nodes.clear();
        slot.parent_stack.clear();
        slot.in_frame = true;
        slot.last_touch = touch;
        tls.current_active = Some((hub_id, idx));
    });
}

pub(super) fn tls_push_node(
    hub_id: u64,
    explicit_window: Option<&str>,
    mut node: StagedNodeBounds,
    max_nodes: usize,
) -> Option<usize> {
    FRAME_STAGING_TLS.with(|cell| {
        let mut tls = cell.borrow_mut();
        let slot_idx = tls.resolve_target_slot(hub_id, explicit_window);
        let slot = &mut tls.slots[slot_idx];
        if slot.nodes.len() >= max_nodes {
            return None;
        }
        if node.parent_idx.is_none() {
            node.parent_idx = slot.parent_stack.last().copied();
        }
        let node_idx = u32::try_from(slot.nodes.len()).ok()?;
        slot.nodes.push(node);
        slot.parent_stack.push(node_idx);
        Some(slot_idx)
    })
}

pub(super) fn tls_record_node(
    hub_id: u64,
    explicit_window: Option<&str>,
    mut node: StagedNodeBounds,
    max_nodes: usize,
) {
    FRAME_STAGING_TLS.with(|cell| {
        let mut tls = cell.borrow_mut();
        let slot_idx = tls.resolve_target_slot(hub_id, explicit_window);
        let slot = &mut tls.slots[slot_idx];
        if slot.nodes.len() >= max_nodes {
            return;
        }
        if node.parent_idx.is_none() {
            node.parent_idx = slot.parent_stack.last().copied();
        }
        slot.nodes.push(node);
    });
}

pub(super) fn tls_pop_node_scope(hub_id: u64, slot_idx: usize) {
    let _ = FRAME_STAGING_TLS.try_with(|cell| {
        if let Ok(mut tls) = cell.try_borrow_mut()
            && let Some(slot) = tls.slots.get_mut(slot_idx)
            && slot.hub_id == hub_id
        {
            slot.parent_stack.pop();
        }
    });
}

pub(super) fn tls_commit_into_store(
    hub_id: u64,
    explicit_window: Option<&str>,
    store: &mut LiveNodesStore,
) {
    FRAME_STAGING_TLS.with(|cell| {
        let mut tls = cell.borrow_mut();
        let slot_idx = match explicit_window {
            Some(label) => tls.find_slot_idx(hub_id, label),
            None => {
                if let Some((active_hub, active_idx)) = tls.current_active
                    && active_hub == hub_id
                    && tls
                        .slots
                        .get(active_idx)
                        .is_some_and(|s| s.hub_id == hub_id)
                {
                    Some(active_idx)
                } else {
                    tls.slots
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.hub_id == hub_id)
                        .max_by_key(|(_, s)| s.last_touch)
                        .map(|(idx, _)| idx)
                }
            }
        };

        if let Some(idx) = slot_idx {
            let slot = &mut tls.slots[idx];
            store.commit_from_staging_slot(slot);
        } else {
            let fallback_label = explicit_window.unwrap_or(PRIMARY_WINDOW_LABEL);
            store.commit_empty_window_frame(fallback_label);
        }
    });
}

pub(super) fn tls_evict_hub(hub_id: u64) {
    let _ = FRAME_STAGING_TLS.try_with(|cell| {
        if let Ok(mut tls) = cell.try_borrow_mut() {
            tls.slots.retain(|slot| slot.hub_id != hub_id);
            tls.current_active = None;
        }
    });
}

pub(super) type LazyWindowDebugProvider = Arc<dyn Fn() -> String + Send + Sync>;

#[derive(Default)]
pub(super) struct WindowFrameNodes {
    pub(super) committed_nodes: Vec<StagedNodeBounds>,
    pub(super) viewport: (f32, f32),
    pub(super) participating: bool,
    pub(super) commit_seq: u64,
    pub(super) frame_seq: u64,
    pub(super) meta_registered: bool,
    pub(super) title: String,
    pub(super) route: String,
    pub(super) visible: bool,
    pub(super) page_state_debug: String,
    pub(super) lazy_page_debug: Option<LazyWindowDebugProvider>,
    pub(super) lazy_page_generation: u64,
    pub(super) lazy_page_evaluated_gen: u64,
}

#[derive(Default)]
pub(super) struct LiveNodesStore {
    pub(super) windows: BTreeMap<String, WindowFrameNodes>,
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

    fn get_or_insert_window(&mut self, window_label: &str) -> &mut WindowFrameNodes {
        if !self.windows.contains_key(window_label) {
            self.windows
                .insert(window_label.to_string(), WindowFrameNodes::default());
        }
        self.windows
            .get_mut(window_label)
            .expect("window entry just inserted")
    }

    fn commit_from_staging_slot(&mut self, slot: &mut FrameStagingBuffer) {
        let seq = self.next_commit_seq;
        self.next_commit_seq = self.next_commit_seq.saturating_add(1);
        {
            let entry = self.get_or_insert_window(&slot.window_label);
            entry.viewport = slot.viewport;
            std::mem::swap(&mut entry.committed_nodes, &mut slot.nodes);
            slot.nodes.clear();
            slot.parent_stack.clear();
            slot.in_frame = false;
            let needed_cap = entry.committed_nodes.len();
            if slot.nodes.capacity() < needed_cap {
                slot.nodes.reserve(needed_cap);
            }
            entry.participating = true;
            entry.commit_seq = seq;
            entry.frame_seq = entry.frame_seq.saturating_add(1);
        }
        self.mark_dirty();
    }

    fn commit_empty_window_frame(&mut self, window_label: &str) {
        let seq = self.next_commit_seq;
        self.next_commit_seq = self.next_commit_seq.saturating_add(1);
        {
            let entry = self.get_or_insert_window(window_label);
            entry.committed_nodes.clear();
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
        for (window_label, window) in &self.windows {
            if !window.participating {
                continue;
            }
            viewport_width = viewport_width.max(window.viewport.0);
            viewport_height = viewport_height.max(window.viewport.1);
            let base = nodes.len() as u32;
            for staged in &window.committed_nodes {
                let mut rebased = staged.to_live_node_bounds(window_label);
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

#[inline]
pub(super) fn normalize_window_label_str(label: &str) -> &str {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        PRIMARY_WINDOW_LABEL
    } else {
        trimmed
    }
}

pub(super) fn normalize_window_label(label: &str) -> String {
    normalize_window_label_str(label).to_string()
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

pub(super) fn select_staged_node_by_id<'a>(
    nodes: &'a [StagedNodeBounds],
    needle: &str,
    target_uid: Option<u32>,
) -> Option<&'a StagedNodeBounds> {
    let is_visible = |n: &&StagedNodeBounds| n.width > 0.0 && n.height > 0.0;
    nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some(needle) && is_visible(n))
        .or_else(|| nodes.iter().find(|n| n.test_id.as_deref() == Some(needle)))
        .or_else(|| {
            nodes
                .iter()
                .find(|n| n.node_id.as_deref() == Some(needle) && is_visible(n))
        })
        .or_else(|| nodes.iter().find(|n| n.node_id.as_deref() == Some(needle)))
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
