import { StaticEvalError } from "@draki/core";

export type DndActivationConstraint =
  | { kind: "distance"; distance: number }
  | { kind: "delay"; delayMs: number; tolerance: number };

export type DndSensorSpec =
  | { type: "pointer"; constraint: DndActivationConstraint }
  | { type: "keyboard"; stepPx: number };

export interface PointerSensorOptions {
  /** Minimum Euclidean movement in px before drag activates (default: `0`). */
  distance?: number;
  /** Press-and-hold duration in ms before drag activates (mutually exclusive with `distance`). */
  delay?: number;
  /** Maximum movement tolerance in px while waiting for `delay` (default: `5`). */
  tolerance?: number;
}

export interface KeyboardSensorOptions {
  /** Free-move step in px when moving without a target droppable in that direction (default: `24`). */
  stepPx?: number;
}

/** Creates a declarative pointer (mouse/touch) sensor specification. */
export function pointerSensor(options: PointerSensorOptions = {}): DndSensorSpec {
  const hasDistance = options.distance !== undefined;
  const hasDelay = options.delay !== undefined;
  if (hasDistance && hasDelay) {
    throw new StaticEvalError(
      `pointerSensor() cannot specify both "distance" and "delay" simultaneously.`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  if (hasDelay) {
    const delayMs = options.delay!;
    if (typeof delayMs !== "number" || !Number.isFinite(delayMs) || delayMs < 0) {
      throw new StaticEvalError(
        `pointerSensor({ delay }) expects a non-negative finite number of milliseconds.`,
        { tag: "DndContext", prop: "sensors" },
      );
    }
    const tolerance = options.tolerance ?? 5;
    if (typeof tolerance !== "number" || !Number.isFinite(tolerance) || tolerance < 0) {
      throw new StaticEvalError(
        `pointerSensor({ tolerance }) expects a non-negative finite number of pixels.`,
        { tag: "DndContext", prop: "sensors" },
      );
    }
    return {
      type: "pointer",
      constraint: { kind: "delay", delayMs: Math.round(delayMs), tolerance },
    };
  }
  const distance = options.distance ?? 0;
  if (typeof distance !== "number" || !Number.isFinite(distance) || distance < 0) {
    throw new StaticEvalError(
      `pointerSensor({ distance }) expects a non-negative finite number of pixels.`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  return {
    type: "pointer",
    constraint: { kind: "distance", distance },
  };
}

/** Creates a declarative keyboard drag-and-drop sensor specification (Space/Enter/Arrows/Esc). */
export function keyboardSensor(options: KeyboardSensorOptions = {}): DndSensorSpec {
  const stepPx = options.stepPx ?? 24;
  if (typeof stepPx !== "number" || !Number.isFinite(stepPx) || stepPx <= 0) {
    throw new StaticEvalError(
      `keyboardSensor({ stepPx }) expects a positive finite number of pixels.`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  return { type: "keyboard", stepPx };
}

export type DndCollisionName =
  | "rect_intersection"
  | "closest_center"
  | "closest_corners"
  | "pointer_within"
  | "pointer_then_closest_corners";

export interface DndCollisionSpec {
  readonly kind: DndCollisionName;
}

/** Selects the droppable with the highest intersection ratio against the dragged rect. */
export const rectIntersection: DndCollisionSpec = Object.freeze({
  kind: "rect_intersection",
});

/** Selects the droppable whose center is closest to the dragged rect center. */
export const closestCenter: DndCollisionSpec = Object.freeze({
  kind: "closest_center",
});

/** Selects the droppable with the smallest average 4-corner distance (ideal for Kanban). */
export const closestCorners: DndCollisionSpec = Object.freeze({
  kind: "closest_corners",
});

/** Selects the innermost droppable containing the current pointer coordinates. */
export const pointerWithin: DndCollisionSpec = Object.freeze({
  kind: "pointer_within",
});

/** Prefers `pointerWithin`, falling back to `closestCorners` when outside all targets. */
export const pointerThenClosestCorners: DndCollisionSpec = Object.freeze({
  kind: "pointer_then_closest_corners",
});

export type DndModifierSpec =
  | { readonly kind: "restrict_to_vertical_axis" }
  | { readonly kind: "restrict_to_horizontal_axis" }
  | { readonly kind: "restrict_to_parent_element" }
  | { readonly kind: "restrict_to_window_edges" }
  | { readonly kind: "snap_center_to_cursor" }
  | { readonly kind: "snap_to_grid"; readonly gridSize: number };

export const restrictToVerticalAxis: DndModifierSpec = Object.freeze({
  kind: "restrict_to_vertical_axis",
});

export const restrictToHorizontalAxis: DndModifierSpec = Object.freeze({
  kind: "restrict_to_horizontal_axis",
});

export const restrictToParentElement: DndModifierSpec = Object.freeze({
  kind: "restrict_to_parent_element",
});

export const restrictToWindowEdges: DndModifierSpec = Object.freeze({
  kind: "restrict_to_window_edges",
});

export const snapCenterToCursor: DndModifierSpec = Object.freeze({
  kind: "snap_center_to_cursor",
});

/** Snaps drag translation deltas to multiples of `gridSize` pixels. */
export function createSnapModifier(gridSize: number): DndModifierSpec {
  if (typeof gridSize !== "number" || !Number.isFinite(gridSize) || gridSize <= 0) {
    throw new StaticEvalError(
      `createSnapModifier(gridSize) expects a positive finite grid size in pixels.`,
      { tag: "DndContext", prop: "modifiers" },
    );
  }
  return Object.freeze({ kind: "snap_to_grid", gridSize });
}

export type DndSortingStrategyName =
  | "vertical_list"
  | "horizontal_list"
  | "rect_sorting"
  | "grid_sorting";

export interface DndSortingStrategy {
  readonly kind: DndSortingStrategyName;
}

export const verticalListSortingStrategy: DndSortingStrategy = Object.freeze({
  kind: "vertical_list",
});

export const horizontalListSortingStrategy: DndSortingStrategy = Object.freeze({
  kind: "horizontal_list",
});

export const rectSortingStrategy: DndSortingStrategy = Object.freeze({
  kind: "rect_sorting",
});

export const gridSortingStrategy: DndSortingStrategy = Object.freeze({
  kind: "grid_sorting",
});

export interface AutoScrollOptions {
  enabled?: boolean;
  thresholdPx?: number;
  maxSpeedPxPerSec?: number;
}

export interface ResolvedAutoScrollSpec {
  enabled: boolean;
  thresholdPx: number;
  maxSpeedPxPerSec: number;
}

export interface DragDataInput {
  group?: string;
  container?: string;
  index?: number;
  attrs?: Record<string, string>;
}

/** Pure compile-time / utility helper mirroring `@dnd-kit/sortable`'s `arrayMove`. */
export function arrayMove<T>(items: readonly T[], from: number, to: number): T[] {
  const out = [...items];
  if (from < 0 || from >= out.length || to < 0 || to >= out.length || from === to) {
    return out;
  }
  const [moved] = out.splice(from, 1);
  out.splice(to, 0, moved!);
  return out;
}
