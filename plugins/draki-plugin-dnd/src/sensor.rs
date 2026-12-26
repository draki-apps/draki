//! Sensor configurations and activation constraint state machines (pointer & keyboard).

use serde::{Deserialize, Serialize};

use crate::geometry::Point;
use crate::types::DragId;

/// Activation constraint controlling when a pointer press transitions into an active drag.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActivationConstraint {
    /// Activate immediately on pointer press (or after moving at least `distance` logical px).
    Distance { distance: f32 },
    /// Activate after holding the pointer down for `delay_ms` while staying within `tolerance` px.
    Delay { delay_ms: u64, tolerance: f32 },
}

impl Default for ActivationConstraint {
    fn default() -> Self {
        Self::Distance { distance: 0.0 }
    }
}

/// Configuration for the pointer (mouse / touch) sensor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PointerSensorConfig {
    pub constraint: ActivationConstraint,
}

impl Default for PointerSensorConfig {
    fn default() -> Self {
        Self {
            constraint: ActivationConstraint::Distance { distance: 0.0 },
        }
    }
}

impl PointerSensorConfig {
    pub const fn immediate() -> Self {
        Self {
            constraint: ActivationConstraint::Distance { distance: 0.0 },
        }
    }

    pub const fn with_distance(distance: f32) -> Self {
        Self {
            constraint: ActivationConstraint::Distance { distance },
        }
    }

    pub const fn with_delay(delay_ms: u64, tolerance: f32) -> Self {
        Self {
            constraint: ActivationConstraint::Delay {
                delay_ms,
                tolerance,
            },
        }
    }
}

/// Logical key inputs recognized by the keyboard sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardKey {
    Space,
    Enter,
    Escape,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
}

/// Configuration for the accessible keyboard drag-and-drop sensor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KeyboardSensorConfig {
    /// Pixel step applied when moving freely outside a sortable/droppable snap target.
    pub step_px: f32,
}

impl Default for KeyboardSensorConfig {
    fn default() -> Self {
        Self { step_px: 24.0 }
    }
}

impl KeyboardSensorConfig {
    pub const fn with_step(step_px: f32) -> Self {
        Self { step_px }
    }
}

/// Declarative sensor entry attached to a [`crate::DndConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SensorConfig {
    Pointer(PointerSensorConfig),
    Keyboard(KeyboardSensorConfig),
}

/// Pending pointer press waiting to satisfy its [`ActivationConstraint`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PendingPointerDrag {
    pub active_id: DragId,
    pub origin: Point,
    pub current: Point,
    pub pressed_at_ms: u64,
    pub constraint: ActivationConstraint,
}

/// Outcome of evaluating a [`PendingPointerDrag`] against incoming pointer movement or time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingOutcome {
    StillPending,
    Activate,
    Abort,
}

impl PendingPointerDrag {
    pub fn evaluate_move(&mut self, next_point: Point) -> PendingOutcome {
        self.current = next_point;
        let moved = self.origin.distance_to(next_point);
        match self.constraint {
            ActivationConstraint::Distance { distance } => {
                if moved >= distance.max(0.0) {
                    PendingOutcome::Activate
                } else {
                    PendingOutcome::StillPending
                }
            }
            ActivationConstraint::Delay { tolerance, .. } => {
                if moved > tolerance.max(0.0) {
                    PendingOutcome::Abort
                } else {
                    PendingOutcome::StillPending
                }
            }
        }
    }

    pub fn evaluate_tick(&self, now_ms: u64) -> PendingOutcome {
        match self.constraint {
            ActivationConstraint::Distance { .. } => PendingOutcome::StillPending,
            ActivationConstraint::Delay {
                delay_ms,
                tolerance,
            } => {
                let moved = self.origin.distance_to(self.current);
                if moved > tolerance.max(0.0) {
                    return PendingOutcome::Abort;
                }
                if now_ms.saturating_sub(self.pressed_at_ms) >= delay_ms {
                    PendingOutcome::Activate
                } else {
                    PendingOutcome::StillPending
                }
            }
        }
    }
}
