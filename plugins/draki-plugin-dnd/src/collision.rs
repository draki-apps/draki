//! Pluggable collision detection strategies inspired by `dnd-kit`.

use serde::{Deserialize, Serialize};

use crate::geometry::{Point, Rect};
use crate::types::{DragData, DragId, DroppableNode};

/// Snapshot passed to any [`CollisionDetector`].
#[derive(Debug, Clone, Copy)]
pub struct CollisionContext<'a> {
    pub active_id: &'a str,
    pub active_rect: Rect,
    pub active_data: &'a DragData,
    pub pointer: Point,
    pub droppables: &'a [DroppableNode],
}

/// Ranked collision match returned by a [`CollisionDetector`].
#[derive(Debug, Clone, PartialEq)]
pub struct CollisionCandidate {
    pub id: DragId,
    /// Lower distance / higher priority score (ordered descending by caller priority).
    pub score: f32,
}

/// Extensible strategy trait for resolving which droppable target the active item collides with.
pub trait CollisionDetector: Send + Sync {
    fn detect(&self, ctx: &CollisionContext<'_>) -> Vec<CollisionCandidate>;
}

/// Built-in collision algorithms matching `dnd-kit/core`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinCollision {
    /// Highest intersection ratio between active rect and droppable rects.
    #[default]
    RectIntersection,
    /// Nearest Euclidean distance between active rect center and droppable center.
    ClosestCenter,
    /// Lowest average distance across all 4 rectangle corners (ideal for Kanban / nested containers).
    ClosestCorners,
    /// Droppables containing the current pointer coordinates (tie-broken by smallest area, then center distance).
    PointerWithin,
    /// Prefers `PointerWithin`, falling back to `ClosestCorners` when pointer is outside all droppables.
    PointerThenClosestCorners,
}

impl CollisionDetector for BuiltinCollision {
    fn detect(&self, ctx: &CollisionContext<'_>) -> Vec<CollisionCandidate> {
        match self {
            Self::RectIntersection => rect_intersection(ctx),
            Self::ClosestCenter => closest_center(ctx),
            Self::ClosestCorners => closest_corners(ctx),
            Self::PointerWithin => pointer_within(ctx),
            Self::PointerThenClosestCorners => {
                let within = pointer_within(ctx);
                if !within.is_empty() {
                    within
                } else {
                    closest_corners(ctx)
                }
            }
        }
    }
}

fn eligible_droppables<'a>(
    ctx: &'a CollisionContext<'a>,
) -> impl Iterator<Item = &'a DroppableNode> + 'a {
    ctx.droppables
        .iter()
        .filter(|d| d.accepts_draggable(ctx.active_data))
}

/// Selects droppables overlapping `active_rect`, ordered by highest intersection ratio first.
pub fn rect_intersection(ctx: &CollisionContext<'_>) -> Vec<CollisionCandidate> {
    let mut hits: Vec<CollisionCandidate> = eligible_droppables(ctx)
        .filter_map(|drop| {
            let ratio = ctx.active_rect.intersection_ratio(drop.rect);
            (ratio > 0.0).then(|| CollisionCandidate {
                id: drop.id.clone(),
                score: ratio,
            })
        })
        .collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits
}

/// Orders all eligible droppables by ascending distance between centers.
pub fn closest_center(ctx: &CollisionContext<'_>) -> Vec<CollisionCandidate> {
    let active_center = ctx.active_rect.center();
    let mut scored: Vec<(f32, DragId)> = eligible_droppables(ctx)
        .map(|drop| {
            (
                active_center.distance_to(drop.rect.center()),
                drop.id.clone(),
            )
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored
        .into_iter()
        .map(|(dist, id)| CollisionCandidate {
            id,
            score: 1.0 / (1.0 + dist),
        })
        .collect()
}

/// Orders all eligible droppables by ascending average 4-corner distance.
pub fn closest_corners(ctx: &CollisionContext<'_>) -> Vec<CollisionCandidate> {
    let active_corners = ctx.active_rect.corners();
    let mut scored: Vec<(f32, DragId)> = eligible_droppables(ctx)
        .map(|drop| {
            let drop_corners = drop.rect.corners();
            let avg_dist = active_corners
                .iter()
                .zip(drop_corners.iter())
                .map(|(a, b)| a.distance_to(*b))
                .sum::<f32>()
                * 0.25;
            (avg_dist, drop.id.clone())
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored
        .into_iter()
        .map(|(dist, id)| CollisionCandidate {
            id,
            score: 1.0 / (1.0 + dist),
        })
        .collect()
}

/// Selects droppables containing `ctx.pointer`, prioritizing smallest area (innermost nested container)
/// and breaking equal-area ties by nearest center to pointer.
pub fn pointer_within(ctx: &CollisionContext<'_>) -> Vec<CollisionCandidate> {
    let mut hits: Vec<(f32, f32, DragId)> = eligible_droppables(ctx)
        .filter(|drop| drop.rect.contains_point(ctx.pointer))
        .map(|drop| {
            (
                drop.rect.area(),
                ctx.pointer.distance_to(drop.rect.center()),
                drop.id.clone(),
            )
        })
        .collect();
    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    hits.into_iter()
        .map(|(area, dist, id)| CollisionCandidate {
            id,
            score: 1.0 / (1.0 + area + dist),
        })
        .collect()
}
