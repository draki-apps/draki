import { extractBinding } from "../proxy.ts";
import { validateStaticRouteHref } from "../router/url.ts";
import { CSS_STYLE_IR_PROPS } from "../style/transform.ts";
import {
  StaticEvalError,
  type IrValue,
  type PrimitiveSpec,
} from "../types.ts";
import {
  DARK_VISUAL_PROPS,
  PROP_ALIASES,
  REMOVED_FLAT_STYLE_ALIASES,
  REMOVED_STATE_STYLE_PROPS,
  lowerBoolOrBinding,
  lowerContentProp,
  lowerEventHandler,
  lowerSrcProp,
  stateBindingToIr,
  type ChildNodeValidator,
  type ValidationContext,
} from "./prop_helpers.ts";
import {
  describeInvalidValue,
  isRawComponentNode,
  isRawFragment,
  isRawHNode,
} from "./source_guard.ts";

export {
  DARK_VISUAL_PROPS,
  PROP_ALIASES,
  REMOVED_FLAT_STYLE_ALIASES,
  REMOVED_STATE_STYLE_PROPS,
  type ChildNodeValidator,
  type ValidationContext,
};

const VALID_POSITIONS = new Set(["top", "bottom", "left", "right", "follow"]);
const VALID_CONTENT_FITS = new Set(["contain", "cover", "fill", "none", "scale-down"]);
const VALID_WINDOW_CONTROL_AREAS = new Set(["drag", "close", "max", "min"]);

function normalizeSemanticPadding(
  value: unknown,
  tag: string,
  prop: string,
): IrValue {
  if (typeof value === "number" && Number.isFinite(value) && value >= 0) {
    return { kind: "padding", top: value, right: value, bottom: value, left: value };
  }
  if (
    Array.isArray(value) &&
    value.length === 2 &&
    typeof value[0] === "number" &&
    typeof value[1] === "number" &&
    Number.isFinite(value[0]) &&
    Number.isFinite(value[1]) &&
    value[0] >= 0 &&
    value[1] >= 0
  ) {
    return { kind: "padding", top: value[0], bottom: value[0], right: value[1], left: value[1] };
  }
  throw new StaticEvalError(
    `Invalid padding value for <${tag} ${prop}={...}>; expected non-negative finite number or [v, h], got ${describeInvalidValue(value)}.`,
    { tag, prop },
  );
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

  if (
    REMOVED_STATE_STYLE_PROPS.has(rawKey) ||
    REMOVED_FLAT_STYLE_ALIASES.has(rawKey) ||
    (CSS_STYLE_IR_PROPS.has(canonicalKey) && !spec.semanticProps?.has(canonicalKey))
  ) {
    throw new StaticEvalError(
      `Style prop "${rawKey}" is not accepted directly on <${tag}>. ` +
        `Use style={{ ... }} or className="..." (with a style plugin such as @draki/tailwind).`,
      { tag, prop: rawKey },
    );
  }

  if (!spec.allowedProps.has(canonicalKey)) {
    throw new StaticEvalError(
      `Unsupported prop "${rawKey}" on <${tag}> (value: ${describeInvalidValue(value)}).`,
      { tag, prop: rawKey },
    );
  }

  switch (canonicalKey) {
    case "padding":
      return normalizeSemanticPadding(value, tag, rawKey);
    case "spacing":
    case "gap":
    case "delay":
    case "size":
    case "thickness":
    case "step":
    case "girth":
    case "cell_size":
    case "total_size":
    case "fluid":
    case "scale":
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
        throw new StaticEvalError(
          `Expected tooltip position ("top" | "bottom" | "left" | "right" | "follow") for <${tag} ${rawKey}={...}>.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "string", value };
    case "content_fit":
      if (typeof value !== "string" || !VALID_CONTENT_FITS.has(value)) {
        throw new StaticEvalError(
          `Expected contentFit ("contain" | "cover" | "fill" | "none" | "scale-down") for <${tag} ${rawKey}={...}>.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "string", value };
    case "window_control_area":
      if (typeof value !== "string" || !VALID_WINDOW_CONTROL_AREAS.has(value)) {
        throw new StaticEvalError(
          `Expected windowControlArea ("drag" | "close" | "max" | "min") for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "string", value };
    case "window_drag":
      if (typeof value !== "boolean") {
        throw new StaticEvalError(
          `Expected boolean literal for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "boolean", value };
    case "src":
      return lowerSrcProp(tag, rawKey, value);
    case "handle": {
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) {
        return stateBindingToIr(binding);
      }
      if (binding?.kind === "loop_item") {
        return { kind: "loop_item", var_name: binding.varName, path: binding.path };
      }
      throw new StaticEvalError(
        `<${tag} ${rawKey}={...}> must bind to a symbolic state field or loop item, got ${describeInvalidValue(value)}.`,
        { tag, prop: rawKey },
      );
    }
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
      if (canonicalKey === "each" && binding?.kind === "loop_item") {
        return { kind: "loop_item", var_name: binding.varName, path: binding.path };
      }
      const msg =
        canonicalKey === "each"
          ? `<For each={...}> must receive a symbolic state array or computed expression, got ${describeInvalidValue(value)}.`
          : `<${tag} ${rawKey}={...}> must bind to a symbolic state field (e.g. state.field), got ${describeInvalidValue(value)}.`;
      throw new StaticEvalError(msg, { tag, prop: rawKey });
    }
    case "orientation":
      if (value !== "horizontal" && value !== "vertical") {
        throw new StaticEvalError(
          `Expected orientation ("horizontal" | "vertical") for <${tag} ${rawKey}={...}>.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "string", value };
    case "placeholder":
    case "label":
    case "source":
    case "highlight_theme":
    case "file_path": {
      if (typeof value === "string") return { kind: "string", value };
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "loop_item") return { kind: "loop_item", var_name: binding.varName, path: binding.path };
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(
        `Expected string or state/expr binding for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
        { tag, prop: rawKey },
      );
    }
    case "options": {
      if (Array.isArray(value) && value.every((v) => typeof v === "string")) {
        return { kind: "string_list", values: [...value] };
      }
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(
        `Expected string[] literal or state/expr binding for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
        { tag, prop: rawKey },
      );
    }
    case "value":
    case "selected": {
      if (typeof value === "string") return { kind: "string", value };
      if (typeof value === "number" && Number.isFinite(value)) return { kind: "number", value };
      if (typeof value === "number") {
        throw new StaticEvalError(
          `Expected finite number for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "loop_item") return { kind: "loop_item", var_name: binding.varName, path: binding.path };
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(
        `Expected string, number, or symbolic state/expr binding for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
        { tag, prop: rawKey },
      );
    }
    case "on_press":
    case "on_change":
    case "on_query_change":
    case "on_toggle":
    case "on_select":
    case "on_submit":
    case "on_focus":
    case "on_blur":
    case "on_action":
    case "on_link_click":
    case "on_point_click":
    case "on_resize":
    case "on_drag":
    case "on_scroll":
    case "on_release":
    case "on_double_click":
    case "on_right_press":
    case "on_middle_press":
    case "on_enter":
    case "on_exit":
      return lowerEventHandler(tag, rawKey, value);
    case "content":
      return lowerContentProp(tag, rawKey, value, ctx, validateNode);
    case "initial_value":
      if (typeof value !== "string") {
        throw new StaticEvalError(`Expected static string for <${tag} ${rawKey}={...}>.`, { tag, prop: rawKey });
      }
      return { kind: "string", value };
    case "snap":
    case "replace":
    case "back":
    case "forward":
      if (typeof value !== "boolean") {
        throw new StaticEvalError(
          `Expected boolean literal for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "boolean", value };
    case "href":
      if (tag === "Span") {
        if (typeof value !== "string" || value.trim().length === 0) {
          throw new StaticEvalError(`<Span href={...}> must be a non-empty static URL or route string.`, {
            tag,
            prop: rawKey,
          });
        }
        const trimmedHref = value.trim();
        if (trimmedHref.startsWith("/")) {
          try {
            validateStaticRouteHref(
              trimmedHref,
              `<Span href={...}> internal route must start with "/".`,
              `<Span ${rawKey}={...}>`,
            );
          } catch (err) {
            if (err instanceof StaticEvalError) {
              throw new StaticEvalError(err.message, { tag, prop: rawKey });
            }
            throw err;
          }
        }
        return { kind: "string", value: trimmedHref };
      }
      try {
        validateStaticRouteHref(
          value,
          `<Link href={...}> must be a static route string starting with "/".`,
          `<Link ${rawKey}={...}>`,
        );
      } catch (err) {
        if (err instanceof StaticEvalError) {
          throw new StaticEvalError(err.message, { tag, prop: rawKey });
        }
        throw err;
      }
      return { kind: "string", value: value as string };
    case "scroll_to_index": {
      if (typeof value === "number" && Number.isFinite(value)) {
        return { kind: "number", value };
      }
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "loop_item") {
        return { kind: "loop_item", var_name: binding.varName, path: binding.path };
      }
      if (binding?.kind === "loop_index") {
        return { kind: "loop_index", var_name: binding.varName };
      }
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(
        `Expected finite number or symbolic numeric expression for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
        { tag, prop: rawKey },
      );
    }
    case "when":
    case "disabled":
    case "checked":
    case "secure":
    case "playing":
      return lowerBoolOrBinding(tag, rawKey, value);
    case "loop":
      if (typeof value !== "boolean") {
        throw new StaticEvalError(
          `Expected boolean literal for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
          { tag, prop: rawKey },
        );
      }
      return { kind: "boolean", value };
    case "speed":
      if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) {
        throw new StaticEvalError(`Expected positive finite number for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`, {
          tag,
          prop: rawKey,
        });
      }
      return { kind: "number", value };
    case "fallback":
      if (isRawHNode(value) || isRawComponentNode(value) || isRawFragment(value)) {
        return { kind: "node", node: validateNode(value, ctx) };
      }
      throw new StaticEvalError(`<Show fallback={...}> must receive a primitive H-Tree node, got ${describeInvalidValue(value)}.`, {
        tag,
        prop: rawKey,
      });
    default: {
      if (typeof value === "string") return { kind: "string", value };
      if (typeof value === "number" && Number.isFinite(value)) return { kind: "number", value };
      if (typeof value === "boolean") return { kind: "boolean", value };
      const binding = extractBinding(value);
      if (binding?.kind === "state" && binding.path.length > 0) return stateBindingToIr(binding);
      if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
      throw new StaticEvalError(
        `Non-statically-evaluable value in <${tag} ${rawKey}={...}>: found ${describeInvalidValue(value)}.`,
        { tag, prop: rawKey },
      );
    }
  }
}
