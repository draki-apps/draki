//! Composable coordinate-transform modifier pipeline inspired by `@dnd-kit/modifiers`.

use serde::{Deserialize, Serialize};

use crate::geometry::{Point, Rect, Transform};

/// Context passed into each [`DragModifier`] in the chain.
#[derive(Debug, Clone, Copy)]
pub struct ModifierContext {
    pub active_rect: Rect,
    pub container_rect: Option<Rect>,
    pub viewport_rect: Option<Rect>,
    pub pointer: Point,
    pub origin: Point,
}

/// Pluggable transform modifier executed in sequence on every drag frame.
pub trait DragModifier: Send + Sync {
    fn apply(&self, transform: Transform, ctx: &ModifierContext) -> Transform;
}

/// Built-in modifiers matching `@dnd-kit/modifiers`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BuiltinModifier {
    RestrictToVerticalAxis,
    RestrictToHorizontalAxis,
    RestrictToParentElement,
    RestrictToWindowEdges,
    SnapCenterToCursor,
    SnapToGrid { grid_size: f32 },
}

impl DragModifier for BuiltinModifier {
    fn apply(&self, mut transform: Transform, ctx: &ModifierContext) -> Transform {
        match *self {
            Self::RestrictToVerticalAxis => {
                transform.x = 0.0;
                transform
            }
            Self::RestrictToHorizontalAxis => {
                transform.y = 0.0;
                transform
            }
            Self::RestrictToParentElement => match ctx.container_rect {
                Some(bounds) => clamp_transform_to_bounds(transform, ctx.active_rect, bounds),
                None => transform,
            },
            Self::RestrictToWindowEdges => match ctx.viewport_rect {
                Some(bounds) => clamp_transform_to_bounds(transform, ctx.active_rect, bounds),
                None => transform,
            },
            Self::SnapCenterToCursor => {
                let center = ctx.active_rect.center();
                transform.x += ctx.origin.x - center.x;
                transform.y += ctx.origin.y - center.y;
                transform
            }
            Self::SnapToGrid { grid_size } => {
                if grid_size > 0.0 && grid_size.is_finite() {
                    transform.x = (transform.x / grid_size).round() * grid_size;
                    transform.y = (transform.y / grid_size).round() * grid_size;
                }
                transform
            }
        }
    }
}

fn clamp_transform_to_bounds(transform: Transform, active: Rect, bounds: Rect) -> Transform {
    let min_x = bounds.left() - active.left();
    let max_x = (bounds.right() - active.right()).max(min_x);
    let min_y = bounds.top() - active.top();
    let max_y = (bounds.bottom() - active.bottom()).max(min_y);
    Transform {
        x: transform.x.clamp(min_x, max_x),
        y: transform.y.clamp(min_y, max_y),
        ..transform
    }
}

/// Applies an ordered slice of [`BuiltinModifier`]s and custom boxed modifiers to `initial`.
pub fn apply_modifiers(
    initial: Transform,
    ctx: &ModifierContext,
    builtins: &[BuiltinModifier],
    custom: &[Box<dyn DragModifier>],
) -> Transform {
    let mut current = initial;
    for modifier in builtins {
        current = modifier.apply(current, ctx);
    }
    for modifier in custom {
        current = modifier.apply(current, ctx);
    }
    current
}
