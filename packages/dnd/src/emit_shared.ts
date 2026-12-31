import {
  escapeRustString,
  formatRustFloat,
  StaticEvalError,
  type EngineEmitHelpers,
  type IrNode,
  type IrValue,
} from "@draki/core";
export { escapeRustString, formatRustFloat };
import type {
  DndCollisionName,
  DndModifierSpec,
  DndSensorSpec,
  DndSortingStrategyName,
  DragDataInput,
  ResolvedAutoScrollSpec,
} from "./config.ts";
import { DND_PLUGIN_NAME } from "./primitives.ts";

export interface CompiledContextConfig {
  sensors?: DndSensorSpec[];
  collision: DndCollisionName;
  modifiers: DndModifierSpec[];
  autoScroll?: ResolvedAutoScrollSpec;
}

const MAX_WASM32_USIZE = 0xffff_ffff;

function formatRustU64(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return "0";
  const rounded = Math.round(n);
  if (!Number.isSafeInteger(rounded)) return `${Number.MAX_SAFE_INTEGER}`;
  return `${rounded}`;
}

function formatRustUsize(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return "0";
  const rounded = Math.round(n);
  if (rounded >= MAX_WASM32_USIZE) return `${MAX_WASM32_USIZE}`;
  return `${rounded}`;
}

export function readPluginData<T>(
  node: IrNode,
  propKey: string,
  expectedType: string,
): T | undefined {
  const val = node.props[propKey];
  if (!val) return undefined;
  if (val.kind !== "plugin_data" || val.plugin !== DND_PLUGIN_NAME || val.type !== expectedType) {
    throw new StaticEvalError(
      `<${node.tag}> expected plugin_data "${expectedType}" in prop "${propKey}".`,
      { tag: node.tag, prop: propKey },
    );
  }
  return val.data as T;
}

export function emitSensorsRust(sensors: readonly DndSensorSpec[]): string {
  const items = sensors.map((s) => {
    if (s.type === "pointer") {
      if (s.constraint.kind === "delay") {
        return `draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_delay(${formatRustU64(s.constraint.delayMs)}, ${formatRustFloat(s.constraint.tolerance)}))`;
      }
      if (s.constraint.distance > 0) {
        return `draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_distance(${formatRustFloat(s.constraint.distance)}))`;
      }
      return `draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::immediate())`;
    }
    return `draki_plugin_dnd::SensorConfig::Keyboard(draki_plugin_dnd::KeyboardSensorConfig::with_step(${formatRustFloat(s.stepPx)}))`;
  });
  return `vec![${items.join(", ")}]`;
}

export function emitCollisionRust(collision: DndCollisionName): string {
  switch (collision) {
    case "rect_intersection":
      return "draki_plugin_dnd::BuiltinCollision::RectIntersection";
    case "closest_center":
      return "draki_plugin_dnd::BuiltinCollision::ClosestCenter";
    case "closest_corners":
      return "draki_plugin_dnd::BuiltinCollision::ClosestCorners";
    case "pointer_within":
      return "draki_plugin_dnd::BuiltinCollision::PointerWithin";
    case "pointer_then_closest_corners":
      return "draki_plugin_dnd::BuiltinCollision::PointerThenClosestCorners";
  }
}

export function emitModifiersRust(modifiers: readonly DndModifierSpec[]): string {
  const items = modifiers.map((m) => {
    switch (m.kind) {
      case "restrict_to_vertical_axis":
        return "draki_plugin_dnd::BuiltinModifier::RestrictToVerticalAxis";
      case "restrict_to_horizontal_axis":
        return "draki_plugin_dnd::BuiltinModifier::RestrictToHorizontalAxis";
      case "restrict_to_parent_element":
        return "draki_plugin_dnd::BuiltinModifier::RestrictToParentElement";
      case "restrict_to_window_edges":
        return "draki_plugin_dnd::BuiltinModifier::RestrictToWindowEdges";
      case "snap_center_to_cursor":
        return "draki_plugin_dnd::BuiltinModifier::SnapCenterToCursor";
      case "snap_to_grid":
        return `draki_plugin_dnd::BuiltinModifier::SnapToGrid { grid_size: ${formatRustFloat(m.gridSize)} }`;
    }
  });
  return `vec![${items.join(", ")}]`;
}

export function emitAutoScrollRust(cfg: ResolvedAutoScrollSpec): string {
  return `draki_plugin_dnd::AutoScrollConfig { enabled: ${cfg.enabled}, threshold_px: ${formatRustFloat(cfg.thresholdPx)}, max_speed_px_per_sec: ${formatRustFloat(cfg.maxSpeedPxPerSec)} }`;
}

export function emitSortingStrategyRust(strategy: DndSortingStrategyName): string {
  switch (strategy) {
    case "vertical_list":
      return "draki_plugin_dnd::BuiltinSortingStrategy::VerticalList";
    case "horizontal_list":
      return "draki_plugin_dnd::BuiltinSortingStrategy::HorizontalList";
    case "rect_sorting":
      return "draki_plugin_dnd::BuiltinSortingStrategy::RectSorting";
    case "grid_sorting":
      return "draki_plugin_dnd::BuiltinSortingStrategy::GridSorting";
  }
}

export function emitDragDataRust(data: DragDataInput): string {
  let expr = "draki_plugin_dnd::DragData::new()";
  if (data.group !== undefined) {
    expr += `.with_group(${escapeRustString(data.group)})`;
  }
  if (data.container !== undefined) {
    expr += `.with_container(${escapeRustString(data.container)})`;
  }
  if (data.index !== undefined) {
    expr += `.with_index(${formatRustUsize(data.index)})`;
  }
  if (data.attrs) {
    for (const [k, v] of Object.entries(data.attrs)) {
      expr += `.with_attr(${escapeRustString(k)}, ${escapeRustString(v)})`;
    }
  }
  return expr;
}

export type DndEventKind = "start" | "move" | "over" | "end" | "cancel" | "drop";

export function dndEventRustType(kind: DndEventKind): string {
  switch (kind) {
    case "start":
      return "draki_plugin_dnd::DragStartEvent";
    case "move":
      return "draki_plugin_dnd::DragMoveEvent";
    case "over":
      return "draki_plugin_dnd::DragOverEvent";
    case "end":
    case "drop":
      return "draki_plugin_dnd::DragEndEvent";
    case "cancel":
      return "draki_plugin_dnd::DragCancelEvent";
  }
}

/**
 * Selects the Rust expression extracted from `__dnd_ev` to pass to a payload-accepting
 * handler: full event struct for `#[draki_actions]` contracts, or typed projection for
 * `useUiState` local setters.
 */
export function resolveDndEventPayloadExpr(
  val: IrValue,
  kind: DndEventKind,
  helpers: EngineEmitHelpers,
): string {
  if (val.kind !== "local_setter") {
    return "__dnd_ev";
  }
  if (val.valueKind === "string") {
    switch (kind) {
      case "start":
      case "cancel":
      case "drop":
        return "__dnd_ev.active_id.clone()";
      case "move":
        return "__dnd_ev.over_id.clone().unwrap_or_else(|| __dnd_ev.active_id.clone())";
      case "over":
        return "__dnd_ev.over_id.clone().unwrap_or_default()";
      case "end":
        return "__dnd_ev.summary()";
    }
  }
  if (val.valueKind === "bool") {
    switch (kind) {
      case "start":
        return "true";
      case "cancel":
        return "false";
      case "move":
      case "over":
      case "end":
      case "drop":
        return "__dnd_ev.over_id.is_some()";
    }
  }
  if (val.valueKind === "number") {
    const decl = helpers.getLocalSetterDecl(val.field);
    const isFloat = decl?.kind === "float";
    const cast = isFloat ? "f32" : "i32";
    const negOne = isFloat ? "-1.0_f32" : "-1";
    switch (kind) {
      case "start":
        return `__dnd_ev.active_index.map(|i| i as ${cast}).unwrap_or(${negOne})`;
      case "over":
      case "end":
      case "drop":
        return `__dnd_ev.over_index.map(|i| i as ${cast}).unwrap_or(${negOne})`;
      case "move":
        return isFloat ? "__dnd_ev.delta.y" : "__dnd_ev.delta.y as i32";
      case "cancel":
        return isFloat ? "0.0_f32" : "0";
    }
  }
  return "__dnd_ev";
}
