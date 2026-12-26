//! Sortable container primitives and sorting strategies inspired by `@dnd-kit/sortable`.

use serde::{Deserialize, Serialize};

use crate::geometry::{Rect, Transform};
use crate::types::DragId;

/// Context passed into a [`SortingStrategy`] when computing a sibling item's visual displacement.
#[derive(Debug, Clone, Copy)]
pub struct SortingContext<'a> {
    pub rects: &'a [Option<Rect>],
    pub active_index: usize,
    pub over_index: usize,
    pub index: usize,
}

/// Pluggable strategy calculating displacement transforms for sortable items during an active drag.
pub trait SortingStrategy: Send + Sync {
    fn displacement(&self, ctx: &SortingContext<'_>) -> Transform;
}

/// Built-in sorting strategies matching `@dnd-kit/sortable`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinSortingStrategy {
    #[default]
    VerticalList,
    HorizontalList,
    RectSorting,
    GridSorting,
}

impl SortingStrategy for BuiltinSortingStrategy {
    fn displacement(&self, ctx: &SortingContext<'_>) -> Transform {
        if ctx.index == ctx.active_index || ctx.active_index == ctx.over_index {
            return Transform::IDENTITY;
        }
        match self {
            Self::VerticalList => vertical_list_displacement(ctx),
            Self::HorizontalList => horizontal_list_displacement(ctx),
            Self::RectSorting | Self::GridSorting => rect_sorting_displacement(ctx),
        }
    }
}

fn vertical_gap(rects: &[Option<Rect>], active_index: usize) -> f32 {
    if let (Some(a), Some(b)) = (
        rects.get(active_index).copied().flatten(),
        rects.get(active_index + 1).copied().flatten(),
    ) {
        return (b.top() - a.bottom()).max(0.0);
    }
    if active_index > 0
        && let (Some(prev), Some(curr)) = (
            rects.get(active_index - 1).copied().flatten(),
            rects.get(active_index).copied().flatten(),
        )
    {
        return (curr.top() - prev.bottom()).max(0.0);
    }
    0.0
}

fn horizontal_gap(rects: &[Option<Rect>], active_index: usize) -> f32 {
    if let (Some(a), Some(b)) = (
        rects.get(active_index).copied().flatten(),
        rects.get(active_index + 1).copied().flatten(),
    ) {
        return (b.left() - a.right()).max(0.0);
    }
    if active_index > 0
        && let (Some(prev), Some(curr)) = (
            rects.get(active_index - 1).copied().flatten(),
            rects.get(active_index).copied().flatten(),
        )
    {
        return (curr.left() - prev.right()).max(0.0);
    }
    0.0
}

fn vertical_list_displacement(ctx: &SortingContext<'_>) -> Transform {
    let Some(active_rect) = ctx.rects.get(ctx.active_index).copied().flatten() else {
        return Transform::IDENTITY;
    };
    let step = active_rect.height + vertical_gap(ctx.rects, ctx.active_index);
    if ctx.active_index < ctx.over_index
        && ctx.index > ctx.active_index
        && ctx.index <= ctx.over_index
    {
        Transform::translate(0.0, -step)
    } else if ctx.active_index > ctx.over_index
        && ctx.index >= ctx.over_index
        && ctx.index < ctx.active_index
    {
        Transform::translate(0.0, step)
    } else {
        Transform::IDENTITY
    }
}

fn horizontal_list_displacement(ctx: &SortingContext<'_>) -> Transform {
    let Some(active_rect) = ctx.rects.get(ctx.active_index).copied().flatten() else {
        return Transform::IDENTITY;
    };
    let step = active_rect.width + horizontal_gap(ctx.rects, ctx.active_index);
    if ctx.active_index < ctx.over_index
        && ctx.index > ctx.active_index
        && ctx.index <= ctx.over_index
    {
        Transform::translate(-step, 0.0)
    } else if ctx.active_index > ctx.over_index
        && ctx.index >= ctx.over_index
        && ctx.index < ctx.active_index
    {
        Transform::translate(step, 0.0)
    } else {
        Transform::IDENTITY
    }
}

fn rect_sorting_displacement(ctx: &SortingContext<'_>) -> Transform {
    let Some(current) = ctx.rects.get(ctx.index).copied().flatten() else {
        return Transform::IDENTITY;
    };
    let target_index = if ctx.active_index < ctx.over_index
        && ctx.index > ctx.active_index
        && ctx.index <= ctx.over_index
    {
        ctx.index.checked_sub(1)
    } else if ctx.active_index > ctx.over_index
        && ctx.index >= ctx.over_index
        && ctx.index < ctx.active_index
    {
        Some(ctx.index + 1)
    } else {
        None
    };

    let Some(target) = target_index.and_then(|idx| ctx.rects.get(idx).copied().flatten()) else {
        return Transform::IDENTITY;
    };
    Transform::translate(target.x - current.x, target.y - current.y)
}

/// Ordered sortable group registered inside a [`crate::DndEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortableContainer {
    pub id: DragId,
    pub items: Vec<DragId>,
    pub strategy: BuiltinSortingStrategy,
}

impl SortableContainer {
    pub fn new(
        id: impl Into<DragId>,
        items: Vec<DragId>,
        strategy: BuiltinSortingStrategy,
    ) -> Self {
        Self {
            id: id.into(),
            items,
            strategy,
        }
    }

    pub fn index_of(&self, item_id: &str) -> Option<usize> {
        self.items.iter().position(|id| id == item_id)
    }
}

/// Pure helper moving the element at `from` to `to` while preserving relative order of all other items,
/// matching `@dnd-kit/sortable`'s `arrayMove`.
pub fn array_move<T>(items: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= items.len() || to >= items.len() || from == to {
        return false;
    }
    let item = items.remove(from);
    items.insert(to, item);
    true
}

/// Non-mutating variant returning a newly reordered `Vec<T>`.
pub fn array_moved<T: Clone>(items: &[T], from: usize, to: usize) -> Vec<T> {
    let mut out = items.to_vec();
    let _ = array_move(&mut out, from, to);
    out
}
