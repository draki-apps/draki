//! Core identifiers, metadata payloads, node registrations, and lifecycle events.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::geometry::{Delta, Point, Rect};

/// Unique identifier for a draggable item, droppable target, or sortable container.
pub type DragId = String;

/// Errors produced by `draki-plugin-dnd` operations.
#[derive(Debug, Error)]
pub enum DndError {
    #[error("dnd context `{context_id}` not found")]
    ContextNotFound { context_id: String },

    #[error("invalid dnd command payload for `{command}`: {message}")]
    InvalidPayload { command: String, message: String },
}

/// Optional structured metadata attached to a draggable or droppable node.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DragData {
    /// Logical type or group tag (e.g. `"card"`, `"column"`, `"file"`).
    pub group: Option<String>,
    /// Optional owning sortable/drop container id (useful for cross-container Kanban).
    pub container: Option<String>,
    /// Optional zero-based index within a sortable container.
    pub index: Option<usize>,
    /// Arbitrary key-value attributes attached by the application.
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
}

impl DragData {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    pub fn with_container(mut self, container: impl Into<String>) -> Self {
        self.container = Some(container.into());
        self
    }

    pub fn with_index(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }

    pub fn with_attr(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.attrs.insert(key.into(), value.into());
        self
    }
}

/// Registered draggable item snapshot inside a [`crate::DndEngine`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraggableNode {
    pub id: DragId,
    pub rect: Rect,
    pub disabled: bool,
    pub handle_only: bool,
    pub handle_rects: Vec<Rect>,
    pub data: DragData,
}

impl DraggableNode {
    pub fn new(id: impl Into<DragId>, rect: Rect) -> Self {
        Self {
            id: id.into(),
            rect,
            disabled: false,
            handle_only: false,
            handle_rects: Vec::new(),
            data: DragData::default(),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn handle_only(mut self, handle_only: bool) -> Self {
        self.handle_only = handle_only;
        self
    }

    pub fn with_handle_rect(mut self, rect: Rect) -> Self {
        self.handle_rects.push(rect);
        self
    }

    pub fn with_data(mut self, data: DragData) -> Self {
        self.data = data;
        self
    }

    /// Returns `true` if `point` is allowed to activate a drag on this node.
    pub fn hit_test_activator(&self, point: Point) -> bool {
        if self.disabled {
            return false;
        }
        if self.handle_only {
            self.handle_rects.iter().any(|r| r.contains_point(point))
        } else {
            self.rect.contains_point(point)
        }
    }
}

/// Registered droppable target snapshot inside a [`crate::DndEngine`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DroppableNode {
    pub id: DragId,
    pub rect: Rect,
    pub disabled: bool,
    /// Optional whitelist of draggable `data.group` values accepted by this target.
    /// Empty means all draggables are accepted.
    #[serde(default)]
    pub accepts: Vec<String>,
    pub data: DragData,
}

impl DroppableNode {
    pub fn new(id: impl Into<DragId>, rect: Rect) -> Self {
        Self {
            id: id.into(),
            rect,
            disabled: false,
            accepts: Vec::new(),
            data: DragData::default(),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn accepts<I, S>(mut self, groups: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.accepts = groups.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_data(mut self, data: DragData) -> Self {
        self.data = data;
        self
    }

    /// Returns `true` when this target is enabled and accepts `active_data`.
    pub fn accepts_draggable(&self, active_data: &DragData) -> bool {
        if self.disabled {
            return false;
        }
        if self.accepts.is_empty() {
            return true;
        }
        active_data
            .group
            .as_ref()
            .is_some_and(|group| self.accepts.iter().any(|allowed| allowed == group))
    }
}

/// Cause recorded on [`DragCancelEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DragCancelReason {
    KeyboardEscape,
    PointerLost,
    Programmatic,
    ContextReset,
}

/// Emitted once when a sensor activates a drag session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragStartEvent {
    pub active_id: DragId,
    pub active_data: DragData,
    pub active_index: Option<usize>,
    pub origin: Point,
}

/// Emitted whenever the active draggable moves (after modifiers have been applied).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragMoveEvent {
    pub active_id: DragId,
    pub over_id: Option<DragId>,
    pub delta: Delta,
    pub pointer: Point,
    pub dragging_rect: Rect,
}

/// Emitted whenever the resolved drop target (`over_id`) changes during a drag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragOverEvent {
    pub active_id: DragId,
    pub over_id: Option<DragId>,
    pub active_data: DragData,
    pub over_data: Option<DragData>,
    pub active_index: Option<usize>,
    pub over_index: Option<usize>,
    pub delta: Delta,
}

/// Emitted when an active drag finishes cleanly (pointer release or keyboard drop).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragEndEvent {
    pub active_id: DragId,
    pub over_id: Option<DragId>,
    pub active_data: DragData,
    pub over_data: Option<DragData>,
    pub active_index: Option<usize>,
    pub over_index: Option<usize>,
    pub delta: Delta,
}

impl DragEndEvent {
    /// Compact human-readable transition string (`"<active>-><over>"` or `"<active>"`).
    pub fn summary(&self) -> String {
        match &self.over_id {
            Some(over) => format!("{}->{}", self.active_id, over),
            None => self.active_id.clone(),
        }
    }
}

/// Emitted when an active drag is cancelled without dropping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragCancelEvent {
    pub active_id: DragId,
    pub active_data: DragData,
    pub reason: DragCancelReason,
}

/// Unified lifecycle event emitted by [`crate::DndEngine`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DndEvent {
    Start(DragStartEvent),
    Move(DragMoveEvent),
    Over(DragOverEvent),
    End(DragEndEvent),
    Cancel(DragCancelEvent),
}

/// Edge-proximity auto-scroll configuration for scrollable DnD contexts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AutoScrollConfig {
    pub enabled: bool,
    /// Distance in pixels from container edge where auto-scrolling starts.
    pub threshold_px: f32,
    /// Maximum scroll velocity in pixels per second at the container edge.
    pub max_speed_px_per_sec: f32,
}

impl Default for AutoScrollConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_px: 40.0,
            max_speed_px_per_sec: 480.0,
        }
    }
}

/// Computed scroll velocity vector in logical pixels per second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AutoScrollVelocity {
    pub x: f32,
    pub y: f32,
}

impl AutoScrollVelocity {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub fn is_zero(self) -> bool {
        self.x.abs() < 1e-4 && self.y.abs() < 1e-4
    }
}
