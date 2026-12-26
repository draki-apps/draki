import {
  normalizeExplicitAlignment,
  normalizeExplicitColor,
  normalizeExplicitGradient,
  normalizeExplicitLength,
  normalizeExplicitPadding,
  normalizeExplicitRadius,
  normalizeExplicitShadow,
  normalizeExplicitWeight,
} from "../desugar.ts";
import { isFontRef } from "../fonts.ts";
import { extractBinding } from "../proxy.ts";
import {
  StaticEvalError,
  type IrValue,
  type PrimitiveSpec,
} from "../types.ts";
import {
  DARK_VISUAL_PROPS,
  EXPLICIT_STATE_PROP_MAP,
  PROP_ALIASES,
  lowerBoolOrBinding,
  lowerContentProp,
  lowerEventHandler,
  lowerSrcProp,
  stateBindingToIr,
  type ChildNodeValidator,
  type ValidationContext,
} from "./prop_helpers.ts";
import { describeInvalidValue, isRawHNode } from "./source_guard.ts";

export {
  DARK_VISUAL_PROPS,
  EXPLICIT_STATE_PROP_MAP,
  PROP_ALIASES,
  type ChildNodeValidator,
  type ValidationContext,
};

const VALID_CURSORS = new Set([
  "idle",
  "pointer",
  "grab",
  "grabbing",
  "text",
  "crosshair",
  "not-allowed",
  "zoom-in",
  "zoom-out",
]);

const VALID_WRAPPINGS = new Set(["none", "word", "glyph", "word-or-glyph"]);
const VALID_POSITIONS = new Set(["top", "bottom", "left", "right", "follow"]);
const VALID_CONTENT_FITS = new Set(["contain", "cover", "fill", "none", "scale-down"]);

export function lowerExplicitStateStyle(
  spec: PrimitiveSpec,
  rawKey: string,
  value: unknown,
  ctx: ValidationContext,
  validateNode: ChildNodeValidator,
): Record<string, IrValue> {
  const { tag, interactiveStyleProps } = spec;
  if (!interactiveStyleProps || interactiveStyleProps.size === 0) {
    throw new StaticEvalError(
      `Interactive state prop "${rawKey}" is not supported on <${tag}>.`,
      { tag, prop: rawKey },
    );
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new StaticEvalError(
      `Expected plain style object for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
      { tag, prop: rawKey },
    );
  }
  const ctor = (value as { constructor?: { name?: string } }).constructor?.name;
  if (ctor && ctor !== "Object") {
    throw new StaticEvalError(
      `Expected plain style object for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
      { tag, prop: rawKey },
    );
  }

  const out: Record<string, IrValue> = {};
  for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
    if (v === undefined) continue;
    const canonical = PROP_ALIASES[k] ?? k;
    if (!interactiveStyleProps.has(canonical)) {
      throw new StaticEvalError(
        `Property "${k}" is not supported inside <${tag} ${rawKey}={...}>.`,
        { tag, prop: rawKey },
      );
    }
    out[canonical] = lowerExplicitProp(spec, `${rawKey}.${k}`, canonical, v, ctx, validateNode);
  }
  return out;
}

export function lowerExplicitProp(
  spec: PrimitiveSpec,
  rawKey: string,
  canonicalKey: string,
  value: unknown,
  ctx: ValidationContext,
  validateNode: ChildNodeValidator,
): IrValue {
  const { tag } = spec;
  if (!spec.allowedProps.has(canonicalKey)) {
    throw new StaticEvalError(
      `Unsupported prop "${rawKey}" on <${tag}> (value: ${describeInvalidValue(value)}).`,
      { tag, prop: rawKey },
    );
  }

  switch (canonicalKey) {
    case "padding":
      return normalizeExplicitPadding(value, tag, rawKey);
    case "width":
    case "height":
      return normalizeExplicitLength(value, tag, rawKey);
    case "bg":
    case "color":
    case "border_color":
      return normalizeExplicitColor(value, tag, rawKey);
    case "gradient":
      return normalizeExplicitGradient(value, tag, rawKey);
    case "shadow":
      return normalizeExplicitShadow(value, tag, rawKey);
    case "weight":
      return normalizeExplicitWeight(value, tag, rawKey);
    case "radius":
      return normalizeExplicitRadius(value, tag, rawKey);
    case "font_family": {
      if (isFontRef(value)) return { kind: "string", value: value.family };
      if (typeof value === "string" && value.trim().length > 0) {
        return { kind: "string", value: value.trim() };
      }
      throw new StaticEvalError(
        `Expected FontRef (from fontsource()/localFont()) or font family string for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
        { tag, prop: rawKey },
      );
    }
    case "font_style": {
      if (value !== "normal" && value !== "italic") {
        throw new StaticEvalError(`Expected fontStyle ("normal" | "italic") for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    }
    case "align_x":
    case "align_y":
      return normalizeExplicitAlignment(value, tag, rawKey);
    case "spacing":
    case "gap":
    case "delay":
    case "border_width":
    case "size":
    case "duration":
    case "thickness":
    case "step":
    case "girth":
    case "cell_size":
    case "total_size":
    case "fluid":
    case "scale":
    case "max_width":
    case "max_height":
    case "line_height":
    case "padding_x":
    case "padding_y":
    case "separator":
    case "separator_x":
    case "separator_y": {
      if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
        throw new StaticEvalError(
          `Expected non-negative finite number for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "number", value };
    }
    case "ratio": {
      if (typeof value !== "number" || !Number.isFinite(value) || value <= 0 || value >= 1) {
        throw new StaticEvalError(
          `Expected ratio in (0, 1) for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "number", value };
    }
    case "id": {
      if (typeof value !== "string" || value.trim().length === 0) {
        throw new StaticEvalError(
          `Expected non-empty static string for <${tag} ${rawKey}={...}>.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "string", value: value.trim() };
    }
    case "axis": {
      if (value !== "horizontal" && value !== "vertical") {
        throw new StaticEvalError(
          `Expected axis ("horizontal" | "vertical") for <${tag} ${rawKey}={...}>.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "string", value };
    }
    case "columns": {
      if (typeof value !== "number" || !Number.isInteger(value) || value < 1) {
        throw new StaticEvalError(
          `Expected positive integer for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "number", value };
    }
    case "min":
    case "max":
    case "x":
    case "y":
    case "translate_x":
    case "translate_y": {
      if (typeof value !== "number" || !Number.isFinite(value)) {
        throw new StaticEvalError(
          `Expected finite number for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "number", value };
    }
    case "position":
      if (typeof value !== "string" || !VALID_POSITIONS.has(value)) {
        throw new StaticEvalError(`Expected tooltip position ("top" | "bottom" | "left" | "right" | "follow") for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "content_fit":
      if (typeof value !== "string" || !VALID_CONTENT_FITS.has(value)) {
        throw new StaticEvalError(`Expected contentFit ("contain" | "cover" | "fill" | "none" | "scale-down") for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "cursor":
      if (typeof value !== "string" || !VALID_CURSORS.has(value)) {
        throw new StaticEvalError(`Expected valid cursor interaction for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "wrapping":
      if (typeof value !== "string" || !VALID_WRAPPINGS.has(value)) {
        throw new StaticEvalError(`Expected wrapping ("none" | "word" | "glyph" | "word-or-glyph") for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "src":
      return lowerSrcProp(tag, rawKey, value);
    case "handle":
    case "items":
    case "data":
    case "state":
    case "sync_preview":
    case "dirty_flag":
    case "each": {
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) {
        return stateBindingToIr(binding);
      }
      if (canonicalKey === "each" && binding?.kind === "expr") {
        return { kind: "expr", expr: binding.expr };
      }
      const msg =
        canonicalKey === "each"
          ? `<For each={...}> must receive a symbolic state array or computed expression, got ${describeInvalidValue(value)}.`
          : `<${tag} ${rawKey}={...}> must bind to a symbolic state field (e.g. state.field), got ${describeInvalidValue(value)}.`;
      throw new StaticEvalError(msg, { tag, prop: rawKey });
    }
    case "orientation":
      if (value !== "horizontal" && value !== "vertical") {
        throw new StaticEvalError(`Expected orientation ("horizontal" | "vertical") for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "placeholder":
    case "label":
    case "highlight_theme": {
      if (typeof value === "string") return { kind: "string", value };
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "loop_item") return { kind: "loop_item", var_name: binding.varName, path: binding.path };
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(`Expected string or state/expr binding for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
    }
    case "options": {
      if (Array.isArray(value) && value.every((v) => typeof v === "string")) {
        return { kind: "string_list", values: [...value] };
      }
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(`Expected string[] literal or state/expr binding for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
    }
    case "value":
    case "selected": {
      if (typeof value === "string") return { kind: "string", value };
      if (typeof value === "number" && Number.isFinite(value)) return { kind: "number", value };
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "loop_item") return { kind: "loop_item", var_name: binding.varName, path: binding.path };
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(`Expected string, number, or symbolic state/expr binding for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
    }
    case "on_press":
    case "on_change":
    case "on_query_change":
    case "on_toggle":
    case "on_select":
    case "on_submit":
    case "on_action":
    case "on_link_click":
    case "on_resize":
    case "on_drag":
    case "on_release":
    case "on_double_click":
    case "on_right_press":
    case "on_middle_press":
    case "on_enter":
    case "on_exit":
      return lowerEventHandler(tag, rawKey, value);
    case "opacity":
      if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 1) {
        throw new StaticEvalError(`Expected opacity in [0, 1] for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
      }
      return { kind: "number", value };
    case "animate":
      if (value !== "none" && value !== "spin" && value !== "pulse" && value !== "bounce") {
        throw new StaticEvalError(`Expected animation kind ("none" | "spin" | "pulse" | "bounce") for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "transition":
      if (value !== "none" && value !== "colors" && value !== "all") {
        throw new StaticEvalError(`Expected transition kind ("none" | "colors" | "all") for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "ease":
      if (value !== "linear" && value !== "in" && value !== "out" && value !== "in-out") {
        throw new StaticEvalError(`Expected easing kind ("linear" | "in" | "out" | "in-out") for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "content":
      return lowerContentProp(tag, rawKey, value, ctx, validateNode);
    case "initial_value":
      if (typeof value !== "string") {
        throw new StaticEvalError(`Expected static string for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "clip":
    case "wrap":
    case "snap":
    case "replace":
    case "back":
    case "forward":
      if (typeof value !== "boolean") {
        throw new StaticEvalError(`Expected boolean literal for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
      }
      return { kind: "boolean", value };
    case "href":
      if (typeof value !== "string" || !value.startsWith("/")) {
        throw new StaticEvalError(`<Link href={...}> must be a static route string starting with "/".`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "when":
    case "disabled":
    case "checked":
    case "secure":
    case "playing":
      return lowerBoolOrBinding(tag, rawKey, value);
    case "loop":
      if (typeof value !== "boolean") {
        throw new StaticEvalError(`Expected boolean literal for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
      }
      return { kind: "boolean", value };
    case "speed":
      if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) {
        throw new StaticEvalError(`Expected positive finite number for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
      }
      return { kind: "number", value };
    case "fallback":
      if (isRawHNode(value)) return { kind: "node", node: validateNode(value, ctx) };
      throw new StaticEvalError(`<Show fallback={...}> must receive a primitive H-Tree node, got ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
    default: {
      if (typeof value === "string") return { kind: "string", value };
      if (typeof value === "number" && Number.isFinite(value)) return { kind: "number", value };
      if (typeof value === "boolean") return { kind: "boolean", value };
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(`Non-statically-evaluable value in <${tag} ${rawKey}={...}>: found ${describeInvalidValue(value)}.`, { tag, prop: rawKey });
    }
  }
}
