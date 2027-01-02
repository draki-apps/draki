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
    for (const k of Object.keys(data.attrs).sort()) {
      expr += `.with_attr(${escapeRustString(k)}, ${escapeRustString(data.attrs[k]!)})`;
    }
  }
  return expr;
}

function isForwardedDomAttrKey(key: string): boolean {
  return key === "role" || key.startsWith("data-") || key.startsWith("aria-");
}

function emitDragAttrValueExpr(val: IrValue, helpers: EngineEmitHelpers): string {
  switch (val.kind) {
    case "string":
      return escapeRustString(val.value);
    case "number":
    case "boolean":
      return escapeRustString(String(val.value));
    case "loop_index":
    case "param":
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return helpers.emitOwnedStringExpr(val);
    case "theme_is_dark":
    case "theme_is_light":
    case "theme_is_system":
    case "route_is":
    case "route_starts_with":
    case "route_query_has":
    case "route_can_go_back":
    case "route_can_go_forward":
    case "route_is_loading":
    case "route_has_error":
      return `if ${helpers.emitBoolExpr(val)} { "true" } else { "false" }`;
    case "state":
      return `format!("{}", ${helpers.emitExpr({
        kind: "state",
        path: val.path,
        ...(val.source ? { source: val.source } : {}),
        ...(val.index_var ? { index_var: val.index_var } : {}),
        ...(val.key_expr ? { key_expr: val.key_expr } : {}),
      })})`;
    case "loop_item":
      return `format!("{}", ${helpers.emitExpr({
        kind: "loop_item",
        var_name: val.var_name,
        path: val.path,
      })})`;
    case "expr":
      return `format!("{}", ${helpers.emitExpr(val.expr)})`;
    default:
      throw new StaticEvalError(
        `Unsupported forwarded attribute value kind "${val.kind}" on <DnD> node.`,
      );
  }
}

/**
 * Emits a `draki_plugin_dnd::DragData` Rust expression merging explicit `data={{ ... }}`
 * metadata with forwarded `data-*`, `aria-*`, and `role` attributes across GPUI and Iced.
 */
export function emitNodeDragDataRust(
  node: IrNode,
  data: DragDataInput | undefined,
  helpers: EngineEmitHelpers,
): string | undefined {
  const forwardedEntries = node.attrs
    ? Object.entries(node.attrs)
        .filter(([k]) => isForwardedDomAttrKey(k) && !(data?.attrs && k in data.attrs))
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    : [];

  if (!data && forwardedEntries.length === 0) {
    return undefined;
  }

  let expr = data ? emitDragDataRust(data) : "draki_plugin_dnd::DragData::new()";
  for (const [key, val] of forwardedEntries) {
    expr += `.with_attr(${escapeRustString(key)}, ${emitDragAttrValueExpr(val, helpers)})`;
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
  if (val.valueKind === "string_list") {
    switch (kind) {
      case "start":
      case "cancel":
        return "vec![__dnd_ev.active_id.clone()]";
      case "move":
      case "over":
        return "__dnd_ev.over_id.clone().into_iter().collect::<Vec<String>>()";
      case "end":
      case "drop":
        return "if let Some(__over) = &__dnd_ev.over_id { vec![__dnd_ev.active_id.clone(), __over.clone()] } else { vec![__dnd_ev.active_id.clone()] }";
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
