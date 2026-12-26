//! Composable, headless drag-and-drop primitives & mechanisms for Draki (inspired by `dnd-kit`).
//!
//! This crate extends Draki externally as a standalone plugin rather than embedding DnD logic into
//! core crates. Enable the optional `iced` or `gpui` feature to access thin native widget/element
//! adapters backed by the same deterministic pure-Rust [`DndEngine`].

pub mod collision;
pub mod geometry;
pub mod modifier;
pub mod plugin;
pub mod sensor;
pub mod sortable;
pub mod state;
pub mod types;

#[cfg(feature = "iced")]
pub mod iced;

#[cfg(feature = "gpui")]
pub mod gpui;

#[cfg(feature = "web")]
pub mod web;

pub use collision::{
    BuiltinCollision, CollisionCandidate, CollisionContext, CollisionDetector, closest_center,
    closest_corners, pointer_within, rect_intersection,
};
pub use geometry::{Delta, Point, Rect, Size, Transform};
pub use modifier::{BuiltinModifier, DragModifier, ModifierContext, apply_modifiers};
pub use plugin::{DndPlugin, DndRegistry};
pub use sensor::{
    ActivationConstraint, KeyboardKey, KeyboardSensorConfig, PointerSensorConfig, SensorConfig,
};
pub use sortable::{
    BuiltinSortingStrategy, SortableContainer, SortingContext, SortingStrategy, array_move,
    array_moved,
};
pub use state::{
    ActiveDrag, DndConfig, DndEngine, DndEventListener, DndSnapshot, NullDndEventListener,
};
pub use types::{
    AutoScrollConfig, AutoScrollVelocity, DndError, DndEvent, DragCancelEvent, DragCancelReason,
    DragData, DragEndEvent, DragId, DragMoveEvent, DragOverEvent, DragStartEvent, DraggableNode,
    DroppableNode,
};
