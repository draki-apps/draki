import { StaticEvalError, type EngineEmitHelpers, type IrNode, type IrValue } from "@draki/core";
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

export function formatRustFloat(n: number): string {
  if (Number.isNaN(n)) return "f32::NAN";
  if (n === Infinity) return "f32::INFINITY";
  if (n === -Infinity) return "f32::NEG_INFINITY";
  if (Object.is(n, -0)) return "0.0_f32";
  if (!Number.isFinite(Math.fround(n))) {
    return n > 0 ? "f32::INFINITY" : "f32::NEG_INFINITY";
  }
  const s = String(n);
  if (s.includes(".") || s.includes("e") || s.includes("E")) {
    return `${s}_f32`;
  }
  return `${s}.0_f32`;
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

export function escapeRustString(str: string): string {
  let out = '"';
  for (let i = 0; i < str.length; i++) {
    const ch = str[i]!;
    switch (ch) {
      case "\\":
        out += "\\\\";
        continue;
      case '"':
        out += '\\"';
        continue;
      case "\n":
        out += "\\n";
        continue;
      case "\r":
        out += "\\r";
        continue;
      case "\t":
        out += "\\t";
        continue;
      case "\0":
        out += "\\0";
        continue;
    }

    const code = str.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      out += `\\u{${code.toString(16).padStart(2, "0")}}`;
    } else if (code >= 0xd800 && code <= 0xdbff) {
      const next = i + 1 < str.length ? str.charCodeAt(i + 1) : 0;
      if (next >= 0xdc00 && next <= 0xdfff) {
        out += ch + str[i + 1]!;
        i++;
      } else {
        out += "\\u{fffd}";
      }
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      out += "\\u{fffd}";
    } else if (
      (code >= 0x202a && code <= 0x202e) ||
      (code >= 0x2066 && code <= 0x2069)
    ) {
      out += `\\u{${code.toString(16).padStart(4, "0")}}`;
    } else {
      out += ch;
    }
  }
  return `${out}"`;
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
