import { isFontRef } from "../fonts.ts";
import { DARK_VISUAL_PROPS, DATA_VARIANT_PROPS, stateBindingToIr } from "../guard/prop_helpers.ts";
import { describeInvalidValue } from "../guard/source_guard.ts";
import { DRAKI_EXPR_KIND_SYMBOL } from "../ops.ts";
import { extractBinding } from "../proxy.ts";
import {
  StaticEvalError,
  type InteractionState,
  type IrValue,
  type PrimitiveSpec,
  type PrimitiveTag,
} from "../types.ts";
import { CSS_STYLE_IR_PROP_NAMES } from "./style_types.ts";
import { parseCssColor } from "./color.ts";
import type {
  CompiledStyleRule,
  CssDeclaration,
  ResolvedClassStyles,
} from "./plugin.ts";
import {
  collectReferencedCssVars,
  evaluateCssNumeric,
  parseCssAlignment,
  parseCssAnimationKind,
  parseCssDurationMs,
  parseCssFontWeight,
  parseCssLength,
  parseCssLinearGradient,
  parseCssLineHeight,
  parseCssOpacity,
  parseCssPx,
  parseCssRadiusPx,
  parseCssShadow,
  parseCssTransitionTiming,
  resolveCssVars,
} from "./values.ts";

/**
 * Canonical IR attributes owned exclusively by the built-in CSS Attribute Transform.
 * Passing any of these as flat JSX props (e.g. `<Text color="..." />`, `<Container bg="..." />`)
 * is rejected unless explicitly whitelisted in `spec.semanticProps`.
 */
export const CSS_STYLE_IR_PROPS: ReadonlySet<string> = new Set(CSS_STYLE_IR_PROP_NAMES);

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

const UNITLESS_STYLE_PROPS = new Set([
  "opacity",
  "line-height",
  "font-weight",
  "flex",
  "flex-grow",
  "flex-shrink",
  "z-index",
]);

const TRANSITION_COLORS_SHORTHAND_PROPS = new Set([
  "colors",
  "color",
  "background",
  "background-color",
  "border-color",
  "fill",
  "stroke",
]);

const TRANSITION_ALL_SHORTHAND_PROPS = new Set([
  "all",
  "opacity",
  "shadow",
  "box-shadow",
  "transform",
]);

const CSS_IMPORTANT_SUFFIX_RE = /!\s*important\s*$/i;

const EMPTY_VARS_MAP: ReadonlyMap<string, string> = new Map();
const CAMEL_TO_KEBAB_CACHE = new Map<string, string>();
const CAMEL_CACHE_MAX = 1024;
const TRANSFORM_CACHE_MAX = 2048;

export interface DynamicStylePropSpec {
  readonly irKey: string;
  readonly kind: "num" | "str";
}

/**
 * Supported dynamic inline `style={{ ... }}` properties lowered into `IrNode.dynamic_styles`.
 * Maps camelCase React-like style keys to canonical IR keys and expected symbolic value kind.
 */
export const DYNAMIC_STYLE_PROP_MAP: Readonly<Record<string, DynamicStylePropSpec>> =
  Object.freeze({
    width: { irKey: "width", kind: "num" },
    height: { irKey: "height", kind: "num" },
    minWidth: { irKey: "min_width", kind: "num" },
    maxWidth: { irKey: "max_width", kind: "num" },
    minHeight: { irKey: "min_height", kind: "num" },
    maxHeight: { irKey: "max_height", kind: "num" },
    opacity: { irKey: "opacity", kind: "num" },
    borderRadius: { irKey: "radius", kind: "num" },
    borderWidth: { irKey: "border_width", kind: "num" },
    padding: { irKey: "padding", kind: "num" },
    gap: { irKey: "spacing", kind: "num" },
    fontSize: { irKey: "size", kind: "num" },
    backgroundColor: { irKey: "bg", kind: "str" },
    color: { irKey: "color", kind: "str" },
    borderColor: { irKey: "border_color", kind: "str" },
    scale: { irKey: "scale", kind: "num" },
    scaleX: { irKey: "scale_x", kind: "num" },
    scaleY: { irKey: "scale_y", kind: "num" },
    rotate: { irKey: "rotate", kind: "num" },
    translateX: { irKey: "translate_x", kind: "num" },
    translateY: { irKey: "translate_y", kind: "num" },
    transform: { irKey: "transform", kind: "str" },
  });

const DYNAMIC_TRANSFORM_STYLE_KEYS: ReadonlySet<string> = new Set([
  "scale",
  "scaleX",
  "scaleY",
  "rotate",
  "translateX",
  "translateY",
  "transform",
]);

const SUPPORTED_DYNAMIC_STYLE_NAMES = Object.keys(DYNAMIC_STYLE_PROP_MAP).join(", ");

export type InlineStylePropName = "style" | "hoverStyle" | "darkStyle";

export interface PartitionedInlineStyles {
  declarations: CssDeclaration[];
  dynamicStyles: Record<string, IrValue>;
}

export interface LoweredDataRule {
  attr: string;
  value?: string;
  props: Record<string, IrValue>;
  states: Partial<Record<InteractionState, Record<string, IrValue>>>;
  darkProps: Record<string, IrValue>;
  darkStates: Partial<Record<InteractionState, Record<string, IrValue>>>;
}

export interface TransformedNodeStyles {
  props: Record<string, IrValue>;
  states: Partial<Record<InteractionState, Record<string, IrValue>>>;
  darkProps: Record<string, IrValue>;
  darkStates: Partial<Record<InteractionState, Record<string, IrValue>>>;
  dataRules: LoweredDataRule[];
}

interface TrackedDecl {
  property: string;
  value: string;
  source: string;
  propName: "class" | InlineStylePropName;
  optional?: boolean;
}

interface BucketState {
  vars: Map<string, string>;
  decls: TrackedDecl[];
}

function createBucketState(): BucketState {
  return { vars: new Map(), decls: [] };
}

interface RuleGroupBuckets {
  base: BucketState;
  dark: BucketState;
  states: Partial<Record<InteractionState, BucketState>>;
  darkStates: Partial<Record<InteractionState, BucketState>>;
}

function createRuleGroupBuckets(): RuleGroupBuckets {
  return {
    base: createBucketState(),
    dark: createBucketState(),
    states: {},
    darkStates: {},
  };
}

function camelToKebab(key: string): string {
  if (key.startsWith("--")) return key;
  const cached = CAMEL_TO_KEBAB_CACHE.get(key);
  if (cached !== undefined) return cached;
  const kebab = key.replace(/[A-Z]/g, (m) => `-${m.toLowerCase()}`);
  if (CAMEL_TO_KEBAB_CACHE.size >= CAMEL_CACHE_MAX) CAMEL_TO_KEBAB_CACHE.clear();
  CAMEL_TO_KEBAB_CACHE.set(key, kebab);
  return kebab;
}

function assertPlainStyleObject(
  value: unknown,
  tag: PrimitiveTag,
  propName: InlineStylePropName = "style",
): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new StaticEvalError(
      `Expected plain CSS style object for <${tag} ${propName}={{ ... }}>, got ${describeInvalidValue(value)}.`,
      { tag, prop: propName },
    );
  }
  const ctor = (value as { constructor?: { name?: string } }).constructor?.name;
  if (ctor && ctor !== "Object") {
    throw new StaticEvalError(
      `Expected plain CSS style object for <${tag} ${propName}={{ ... }}>, got ${describeInvalidValue(value)}.`,
      { tag, prop: propName },
    );
  }
  return value as Record<string, unknown>;
}

function lowerDynamicStyleValue(
  rawKey: string,
  rawVal: unknown,
  tag: PrimitiveTag,
  propName: InlineStylePropName = "style",
): { irKey: string; value: IrValue } | null {
  const binding = extractBinding(rawVal);
  if (!binding) return null;

  const spec = Object.prototype.hasOwnProperty.call(DYNAMIC_STYLE_PROP_MAP, rawKey)
    ? DYNAMIC_STYLE_PROP_MAP[rawKey]!
    : undefined;
  if (!spec) {
    throw new StaticEvalError(
      `Dynamic inline style "${rawKey}" is not supported on <${tag}>. ` +
        `Supported dynamic inline style properties: ${SUPPORTED_DYNAMIC_STYLE_NAMES}.`,
      { tag, prop: propName },
    );
  }

  const exprKind =
    typeof rawVal === "object" && rawVal !== null
      ? (rawVal as Record<symbol, unknown>)[DRAKI_EXPR_KIND_SYMBOL]
      : undefined;

  if (binding.kind === "state") {
    if (binding.path.length === 0) {
      throw new StaticEvalError(
        `Cannot pass root "state" proxy directly to <${tag} ${propName}={{ ${rawKey}: ... }}>; access a concrete field.`,
        { tag, prop: propName },
      );
    }
    if (exprKind !== undefined && exprKind !== spec.kind) {
      throw new StaticEvalError(
        `Dynamic style "${rawKey}" on <${tag}> expects a ${spec.kind === "num" ? "numeric" : "string/color"} expression, got "${String(exprKind)}" expression.`,
        { tag, prop: propName },
      );
    }
    return { irKey: spec.irKey, value: stateBindingToIr(binding) };
  }

  if (binding.kind === "expr") {
    if (exprKind !== undefined && exprKind !== spec.kind) {
      throw new StaticEvalError(
        `Dynamic style "${rawKey}" on <${tag}> expects a ${spec.kind === "num" ? "numeric" : "string/color"} expression, got "${String(exprKind)}" expression.`,
        { tag, prop: propName },
      );
    }
    return { irKey: spec.irKey, value: { kind: "expr", expr: binding.expr } };
  }

  if (binding.kind === "loop_item") {
    if (exprKind !== undefined && exprKind !== spec.kind) {
      throw new StaticEvalError(
        `Dynamic style "${rawKey}" on <${tag}> expects a ${spec.kind === "num" ? "numeric" : "string/color"} expression, got "${String(exprKind)}" expression.`,
        { tag, prop: propName },
      );
    }
    return {
      irKey: spec.irKey,
      value: { kind: "loop_item", var_name: binding.varName, path: binding.path },
    };
  }

  if (binding.kind === "loop_index") {
    if (spec.kind !== "num") {
      throw new StaticEvalError(
        `Dynamic style "${rawKey}" on <${tag}> expects a string/color expression, got loop index "${binding.varName}".`,
        { tag, prop: propName },
      );
    }
    return { irKey: spec.irKey, value: { kind: "loop_index", var_name: binding.varName } };
  }

  throw new StaticEvalError(
    `Unsupported symbolic binding "${binding.kind}" for <${tag} ${propName}={{ ${rawKey}: ... }}>. ` +
      `Expected a symbolic state, expression, loop item, or loop index binding.`,
    { tag, prop: propName },
  );
}

/**
 * Splits a React-like inline `style={{ ... }}` (or `hoverStyle` / `darkStyle`) object
 * into static CSS declarations (for the compile-time CSS Attribute Transform) and
 * symbolic/transform dynamic inline styles (`IrNode.dynamic_styles` / `dynamic_states` / `dynamic_dark_styles`).
 */
export function partitionInlineStyles(
  value: unknown,
  tag: PrimitiveTag,
  propName: InlineStylePropName = "style",
): PartitionedInlineStyles {
  const styleObj = assertPlainStyleObject(value, tag, propName);
  const declarations: CssDeclaration[] = [];
  const dynamicStyles: Record<string, IrValue> = {};

  for (const [rawKey, rawVal] of Object.entries(styleObj)) {
    if (rawVal === undefined) continue;
    const property = camelToKebab(rawKey);

    if (DYNAMIC_TRANSFORM_STYLE_KEYS.has(rawKey)) {
      const spec = DYNAMIC_STYLE_PROP_MAP[rawKey]!;
      const dynamic = lowerDynamicStyleValue(rawKey, rawVal, tag, propName);
      if (dynamic) {
        dynamicStyles[dynamic.irKey] = dynamic.value;
        continue;
      }
      if (spec.kind === "num") {
        if (typeof rawVal === "number" && Number.isFinite(rawVal)) {
          dynamicStyles[spec.irKey] = { kind: "number", value: rawVal };
          continue;
        }
        throw new StaticEvalError(
          `Transform style "${rawKey}" on <${tag} ${propName}={{ ... }}> expects a finite number or symbolic numeric expression, got ${describeInvalidValue(rawVal)}.`,
          { tag, prop: propName },
        );
      }
      // spec.kind === "str" (transform)
      if (typeof rawVal === "string" && rawVal.trim().length > 0) {
        dynamicStyles[spec.irKey] = { kind: "string", value: rawVal.trim() };
        continue;
      }
      throw new StaticEvalError(
        `Transform style "${rawKey}" on <${tag} ${propName}={{ ... }}> expects a non-empty string or symbolic string expression, got ${describeInvalidValue(rawVal)}.`,
        { tag, prop: propName },
      );
    }

    if (property === "font-family" && isFontRef(rawVal)) {
      declarations.push({ property, value: `"${rawVal.family}"` });
      continue;
    }
    if (typeof rawVal === "string") {
      declarations.push({ property, value: rawVal.trim() });
      continue;
    }
    if (typeof rawVal === "number" && Number.isFinite(rawVal)) {
      const formatted =
        property.startsWith("--") || UNITLESS_STYLE_PROPS.has(property)
          ? String(rawVal)
          : property === "transition-duration"
            ? `${rawVal}ms`
            : `${rawVal}px`;
      declarations.push({ property, value: formatted });
      continue;
    }

    const dynamic = lowerDynamicStyleValue(rawKey, rawVal, tag, propName);
    if (dynamic) {
      dynamicStyles[dynamic.irKey] = dynamic.value;
      continue;
    }

    throw new StaticEvalError(
      `Invalid value for <${tag} ${propName}={{ ${rawKey}: ... }}>: got ${describeInvalidValue(rawVal)}.`,
      { tag, prop: propName },
    );
  }

  return { declarations, dynamicStyles };
}

/**
 * Validates a React-like inline `style={{ ... }}` object and converts it into
 * standard kebab-case `CssDeclaration[]` for the unified Attribute Transform.
 */
export function normalizeInlineStyleToDeclarations(
  value: unknown,
  tag: PrimitiveTag,
): CssDeclaration[] {
  const styleObj = assertPlainStyleObject(value, tag);
  const out: CssDeclaration[] = [];
  for (const [rawKey, rawVal] of Object.entries(styleObj)) {
    if (rawVal === undefined) continue;
    const property = camelToKebab(rawKey);

    if (property === "font-family" && isFontRef(rawVal)) {
      out.push({ property, value: `"${rawVal.family}"` });
      continue;
    }
    if (typeof rawVal === "string") {
      out.push({ property, value: rawVal.trim() });
      continue;
    }
    if (typeof rawVal === "number" && Number.isFinite(rawVal)) {
      const formatted =
        property.startsWith("--") || UNITLESS_STYLE_PROPS.has(property)
          ? String(rawVal)
          : property === "transition-duration"
            ? `${rawVal}ms`
            : `${rawVal}px`;
      out.push({ property, value: formatted });
      continue;
    }
    throw new StaticEvalError(
      `Invalid value for <${tag} style={{ ${rawKey}: ... }}>: got ${describeInvalidValue(rawVal)}.`,
      { tag, prop: "style" },
    );
  }
  return out;
}

function splitCssBoxShorthand(raw: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = -1;
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i]!;
    if (ch === "(") {
      if (start === -1) start = i;
      depth++;
    } else if (ch === ")") {
      depth = Math.max(0, depth - 1);
    } else if (depth === 0 && /\s/.test(ch)) {
      if (start !== -1) {
        parts.push(raw.slice(start, i));
        start = -1;
      }
    } else if (start === -1) {
      start = i;
    }
  }
  if (start !== -1) parts.push(raw.slice(start));
  return parts;
}

function extractPrimaryFontFamily(raw: string): string | null {
  const trimmed = raw.trim();
  if (trimmed.length === 0) return null;
  const lower = trimmed.toLowerCase();
  if (
    lower === "monospace" ||
    lower.startsWith("ui-monospace") ||
    lower.includes("sfmono-regular")
  ) {
    return "__monospace__";
  }
  const first = trimmed.split(",")[0]?.trim() ?? "";
  const unquoted = first.replace(/^['"]|['"]$/g, "").trim();
  return unquoted.length > 0 ? unquoted : null;
}

interface LoweringAccumulator {
  pad: { top: number; right: number; bottom: number; left: number } | null;
  corners: { top_left: number; top_right: number; bottom_right: number; bottom_left: number } | null;
  absLineHeightPx: number | null;
}

function failStyle(
  decl: TrackedDecl,
  tag: PrimitiveTag,
  detail: string,
  resolvedValue?: string,
): never {
  const origin =
    decl.propName === "class"
      ? `class "${decl.source}" (${decl.property}: ${decl.value})`
      : `${decl.propName}.${decl.source}`;
  const varHint =
    resolvedValue !== undefined &&
    decl.value.includes("var(") &&
    (resolvedValue.length === 0 || resolvedValue.includes("var("))
      ? resolvedValue.includes("var(")
        ? ` Circular CSS custom property reference detected in "${decl.value}".`
        : ` Unresolved CSS custom property in "${decl.value}".`
      : "";
  throw new StaticEvalError(`${detail} from ${origin} on <${tag}>.${varHint}`, {
    tag,
    prop: decl.propName,
  });
}

function applySingleDeclaration(
  decl: TrackedDecl,
  resolvedValue: string,
  tag: PrimitiveTag,
  spec: PrimitiveSpec,
  out: Record<string, IrValue>,
  acc: LoweringAccumulator,
  variantAllowedKeys?: ReadonlySet<string>,
): void {
  const prop = decl.property.toLowerCase();
  const val = resolvedValue.trim();
  const crossAxisProp = spec.crossAxisProp ?? "align_x";

  if (CSS_IMPORTANT_SUFFIX_RE.test(val)) {
    failStyle(
      decl,
      tag,
      `Unsupported "!important" modifier in CSS ${prop} "${val}" (use inline style={{ ... }} or data-[...] variants for precedence)`,
    );
  }

  const ensurePad = () => (acc.pad ??= { top: 0, right: 0, bottom: 0, left: 0 });
  const ensureCorners = () => {
    if (!acc.corners) {
      const base = out.radius?.kind === "number" ? out.radius.value : 0;
      acc.corners = { top_left: base, top_right: base, bottom_right: base, bottom_left: base };
    }
    return acc.corners;
  };
  const setIr = (key: string, irVal: IrValue): boolean => {
    if (!spec.allowedProps.has(key) || (variantAllowedKeys && !variantAllowedKeys.has(key))) {
      if (decl.optional) return false;
      if (!spec.allowedProps.has(key)) {
        failStyle(decl, tag, `Unsupported style attribute "${key}"`);
      }
    }
    out[key] = irVal;
    return true;
  };

  // Padding
  if (prop === "padding") {
    const parts = splitCssBoxShorthand(val).map(parseCssPx);
    if (parts.length === 0 || parts.length > 4 || parts.some((p) => p === null || p < 0)) {
      failStyle(decl, tag, `Invalid CSS padding "${val}"`, val);
    }
    const nums = parts as number[];
    const [t, r, b, l] =
      nums.length === 1
        ? [nums[0]!, nums[0]!, nums[0]!, nums[0]!]
        : nums.length === 2
          ? [nums[0]!, nums[1]!, nums[0]!, nums[1]!]
          : nums.length === 3
            ? [nums[0]!, nums[1]!, nums[2]!, nums[1]!]
            : [nums[0]!, nums[1]!, nums[2]!, nums[3]!];
    acc.pad = { top: t, right: r, bottom: b, left: l };
    setIr("padding", { kind: "padding", ...acc.pad });
    return;
  }
  if (prop === "padding-inline") {
    const parts = splitCssBoxShorthand(val).map(parseCssPx);
    if (parts.length === 0 || parts.length > 2 || parts.some((p) => p === null || p < 0)) {
      failStyle(decl, tag, `Invalid CSS padding-inline "${val}"`, val);
    }
    const p = ensurePad();
    p.left = parts[0]!;
    p.right = parts[1] ?? parts[0]!;
    setIr("padding", { kind: "padding", ...p });
    return;
  }
  if (prop === "padding-block") {
    const parts = splitCssBoxShorthand(val).map(parseCssPx);
    if (parts.length === 0 || parts.length > 2 || parts.some((p) => p === null || p < 0)) {
      failStyle(decl, tag, `Invalid CSS padding-block "${val}"`, val);
    }
    const p = ensurePad();
    p.top = parts[0]!;
    p.bottom = parts[1] ?? parts[0]!;
    setIr("padding", { kind: "padding", ...p });
    return;
  }
  if (
    prop === "padding-top" ||
    prop === "padding-right" ||
    prop === "padding-bottom" ||
    prop === "padding-left" ||
    prop === "padding-inline-start" ||
    prop === "padding-inline-end" ||
    prop === "padding-block-start" ||
    prop === "padding-block-end"
  ) {
    const px = parseCssPx(val);
    if (px === null || px < 0) failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    const p = ensurePad();
    if (prop === "padding-top" || prop === "padding-block-start") p.top = px;
    else if (prop === "padding-right" || prop === "padding-inline-end") p.right = px;
    else if (prop === "padding-bottom" || prop === "padding-block-end") p.bottom = px;
    else p.left = px;
    setIr("padding", { kind: "padding", ...p });
    return;
  }

  // Sizing & Flex
  if (prop === "width" || prop === "height") {
    const len = parseCssLength(val);
    if (!len || (len.mode === "fixed" && len.value < 0)) {
      failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    }
    setIr(prop, len);
    return;
  }
  if (prop === "min-width" || prop === "min-height") {
    const irKey = prop === "min-width" ? "min_width" : "min_height";
    const dimKey = prop === "min-width" ? "width" : "height";
    const lower = val.toLowerCase();
    if (
      lower === "auto" ||
      lower === "min-content" ||
      lower === "max-content" ||
      lower === "fit-content"
    ) {
      if (!spec.allowedProps.has(irKey) && !decl.optional) {
        failStyle(decl, tag, `Unsupported style attribute "${irKey}"`);
      }
      delete out[irKey];
      return;
    }
    const evald = evaluateCssNumeric(lower);
    if (
      evald !== null &&
      (evald.unit === "%" || evald.unit === "viewport") &&
      Math.abs(evald.value - 100) < 0.01
    ) {
      if (!spec.allowedProps.has(irKey)) {
        if (!decl.optional) failStyle(decl, tag, `Unsupported style attribute "${irKey}"`);
        return;
      }
      if (out[dimKey] === undefined) {
        setIr(dimKey, { kind: "length", mode: "fill" });
      }
      return;
    }
    const px = parseCssPx(val);
    if (px === null || px < 0) failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    setIr(irKey, { kind: "number", value: px });
    return;
  }
  if (prop === "max-width" || prop === "max-height") {
    const irKey = prop === "max-width" ? "max_width" : "max_height";
    const lower = val.toLowerCase();
    const evald = evaluateCssNumeric(lower);
    if (
      lower === "none" ||
      lower === "fit-content" ||
      lower === "max-content" ||
      lower === "min-content" ||
      (evald !== null &&
        (evald.unit === "%" || evald.unit === "viewport") &&
        Math.abs(evald.value - 100) < 0.01)
    ) {
      if (!spec.allowedProps.has(irKey) && !decl.optional) {
        failStyle(decl, tag, `Unsupported style attribute "${irKey}"`);
      }
      delete out[irKey];
      return;
    }
    const px = parseCssPx(val);
    if (px === null || px < 0) failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    setIr(irKey, { kind: "number", value: px });
    return;
  }
  if (prop === "gap" || prop === "row-gap" || prop === "column-gap") {
    const px = parseCssPx(val);
    if (px === null || px < 0) failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    setIr("spacing", { kind: "number", value: px });
    return;
  }
  if (prop === "z-index") {
    if (val.toLowerCase() === "auto") return;
    const evald = evaluateCssNumeric(val);
    if (!evald || evald.unit !== "none" || !Number.isInteger(evald.value)) {
      failStyle(decl, tag, `Invalid CSS z-index "${val}"`, val);
    }
    return;
  }
  if (prop === "flex") {
    if (val === "none") {
      setIr("flex", { kind: "number", value: 0 });
      setIr("flex_shrink", { kind: "number", value: 0 });
      return;
    }
    if (val === "auto") {
      setIr("flex", { kind: "number", value: 1 });
      setIr("flex_shrink", { kind: "number", value: 1 });
      return;
    }
    if (val === "initial") {
      setIr("flex", { kind: "number", value: 0 });
      setIr("flex_shrink", { kind: "number", value: 1 });
      return;
    }
    const tokens = val.split(/\s+/).filter(Boolean);
    if (tokens.length === 1) {
      const grow = Number(tokens[0]);
      if (Number.isFinite(grow) && grow >= 0) {
        setIr("flex", { kind: "number", value: grow });
        return;
      }
    } else if (tokens.length === 2) {
      const grow = Number(tokens[0]);
      const second = tokens[1]!;
      if (Number.isFinite(grow) && grow >= 0) {
        if (/^(?:auto|0(?:\.0+)?(?:%|px|rem|em))$/.test(second)) {
          setIr("flex", { kind: "number", value: grow });
          return;
        }
        const shrink = Number(second);
        if (Number.isFinite(shrink) && shrink >= 0) {
          setIr("flex", { kind: "number", value: grow });
          if (shrink !== 1) setIr("flex_shrink", { kind: "number", value: shrink });
          return;
        }
      }
    } else if (tokens.length === 3) {
      const grow = Number(tokens[0]);
      const shrink = Number(tokens[1]);
      const basis = tokens[2]!;
      if (
        Number.isFinite(grow) &&
        grow >= 0 &&
        Number.isFinite(shrink) &&
        shrink >= 0 &&
        /^(?:auto|0(?:\.0+)?(?:%|px|rem|em)?)$/.test(basis)
      ) {
        setIr("flex", { kind: "number", value: grow });
        if (shrink !== 1) setIr("flex_shrink", { kind: "number", value: shrink });
        return;
      }
    }
    failStyle(decl, tag, `Unsupported CSS flex value "${val}"`, val);
  }
  if (prop === "flex-grow") {
    if (val.length > 0) {
      const grow = Number(val);
      if (Number.isFinite(grow) && grow >= 0) {
        setIr("flex", { kind: "number", value: grow });
        return;
      }
    }
    failStyle(decl, tag, `Unsupported CSS flex-grow value "${val}"`, val);
  }
  if (prop === "flex-shrink") {
    if (val.length > 0) {
      const shrink = Number(val);
      if (Number.isFinite(shrink) && shrink >= 0) {
        setIr("flex_shrink", { kind: "number", value: shrink });
        return;
      }
    }
    failStyle(decl, tag, `Unsupported CSS flex-shrink value "${val}"`, val);
  }
  if (prop === "flex-wrap") {
    if (val === "wrap") { setIr("wrap", { kind: "boolean", value: true }); return; }
    if (val === "nowrap") { setIr("wrap", { kind: "boolean", value: false }); return; }
    failStyle(decl, tag, `Unsupported CSS flex-wrap value "${val}"`, val);
  }

  // Border Radius
  if (prop === "border-radius") {
    const parts = splitCssBoxShorthand(val).map(parseCssRadiusPx);
    if (parts.length === 1 && parts[0] !== null) {
      acc.corners = null;
      setIr("radius", { kind: "number", value: parts[0] });
      return;
    }
    if (parts.length >= 2 && parts.length <= 4 && parts.every((p) => p !== null)) {
      const nums = parts as number[];
      const [tl, tr, br, bl] =
        nums.length === 2
          ? [nums[0]!, nums[1]!, nums[0]!, nums[1]!]
          : nums.length === 3
            ? [nums[0]!, nums[1]!, nums[2]!, nums[1]!]
            : [nums[0]!, nums[1]!, nums[2]!, nums[3]!];
      acc.corners = { top_left: tl, top_right: tr, bottom_right: br, bottom_left: bl };
      setIr("radius", { kind: "radius", ...acc.corners });
      return;
    }
    failStyle(decl, tag, `Invalid CSS border-radius "${val}"`, val);
  }
  if (
    prop === "border-top-left-radius" || prop === "border-start-start-radius" ||
    prop === "border-top-right-radius" || prop === "border-start-end-radius" ||
    prop === "border-bottom-right-radius" || prop === "border-end-end-radius" ||
    prop === "border-bottom-left-radius" || prop === "border-end-start-radius"
  ) {
    const px = parseCssRadiusPx(val);
    if (px === null) failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    const c = ensureCorners();
    if (prop === "border-top-left-radius" || prop === "border-start-start-radius") c.top_left = px;
    else if (prop === "border-top-right-radius" || prop === "border-start-end-radius") c.top_right = px;
    else if (prop === "border-bottom-right-radius" || prop === "border-end-end-radius") c.bottom_right = px;
    else c.bottom_left = px;
    setIr("radius", { kind: "radius", ...c });
    return;
  }

  // Borders
  if (prop === "border") {
    if (val === "none" || val === "0") {
      setIr("border_width", { kind: "number", value: 0 });
      return;
    }
    const tokens = splitCssBoxShorthand(val);
    let sawValid = false;
    for (const tok of tokens) {
      if (tok === "solid") { sawValid = true; continue; }
      const px = parseCssPx(tok);
      if (px !== null && px >= 0) {
        setIr("border_width", { kind: "number", value: px });
        sawValid = true;
        continue;
      }
      const col = parseCssColor(tok);
      if (col) { setIr("border_color", { kind: "color", ...col }); sawValid = true; continue; }
      failStyle(decl, tag, `Invalid CSS border shorthand "${val}"`, val);
    }
    if (!sawValid) failStyle(decl, tag, `Invalid CSS border shorthand "${val}"`, val);
    return;
  }
  if (prop === "border-width") {
    const px = parseCssPx(val);
    if (px === null || px < 0) failStyle(decl, tag, `Invalid CSS border-width "${val}"`, val);
    setIr("border_width", { kind: "number", value: px });
    return;
  }
  if (
    prop === "border-top-width" ||
    prop === "border-right-width" ||
    prop === "border-bottom-width" ||
    prop === "border-left-width" ||
    prop === "border-inline-start-width" ||
    prop === "border-inline-end-width" ||
    prop === "border-block-start-width" ||
    prop === "border-block-end-width"
  ) {
    const px = parseCssPx(val);
    if (px === null || px < 0) failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    const map: Record<string, string> = {
      "border-top-width": "border_top",
      "border-block-start-width": "border_top",
      "border-right-width": "border_right",
      "border-inline-end-width": "border_right",
      "border-bottom-width": "border_bottom",
      "border-block-end-width": "border_bottom",
      "border-left-width": "border_left",
      "border-inline-start-width": "border_left",
    };
    setIr(map[prop]!, { kind: "number", value: px });
    return;
  }
  if (prop === "border-inline-width" || prop === "border-block-width") {
    const px = parseCssPx(val);
    if (px === null || px < 0) failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    if (prop === "border-inline-width") {
      setIr("border_left", { kind: "number", value: px });
      setIr("border_right", { kind: "number", value: px });
    } else {
      setIr("border_top", { kind: "number", value: px });
      setIr("border_bottom", { kind: "number", value: px });
    }
    return;
  }
  if (
    prop === "border-color" ||
    prop === "border-top-color" ||
    prop === "border-right-color" ||
    prop === "border-bottom-color" ||
    prop === "border-left-color" ||
    prop === "border-inline-color" ||
    prop === "border-block-color" ||
    prop === "border-inline-start-color" ||
    prop === "border-inline-end-color" ||
    prop === "border-block-start-color" ||
    prop === "border-block-end-color"
  ) {
    const col = parseCssColor(val);
    if (!col) failStyle(decl, tag, `Invalid CSS ${prop} "${val}"`, val);
    setIr("border_color", { kind: "color", ...col });
    return;
  }
  if (
    prop === "border-style" ||
    prop === "border-top-style" ||
    prop === "border-right-style" ||
    prop === "border-bottom-style" ||
    prop === "border-left-style" ||
    prop === "border-inline-style" ||
    prop === "border-block-style" ||
    prop === "border-inline-start-style" ||
    prop === "border-inline-end-style" ||
    prop === "border-block-start-style" ||
    prop === "border-block-end-style"
  ) {
    if (val === "solid" || val === "") return;
    if (val === "none" || val === "hidden") {
      if (prop === "border-style") {
        setIr("border_width", { kind: "number", value: 0 });
      } else if (prop === "border-inline-style") {
        setIr("border_left", { kind: "number", value: 0 });
        setIr("border_right", { kind: "number", value: 0 });
      } else if (prop === "border-block-style") {
        setIr("border_top", { kind: "number", value: 0 });
        setIr("border_bottom", { kind: "number", value: 0 });
      }
      return;
    }
    failStyle(decl, tag, `Unsupported CSS ${prop} "${val}"`, val);
  }

  // Backgrounds & Gradients
  if (prop === "background-color") {
    const col = parseCssColor(val);
    if (!col) failStyle(decl, tag, `Invalid CSS background-color "${val}"`, val);
    setIr("bg", { kind: "color", ...col });
    return;
  }
  if (prop === "background-image") {
    if (val === "none") return;
    const grad = parseCssLinearGradient(val);
    if (!grad) failStyle(decl, tag, `Invalid or incomplete CSS linear-gradient "${val}"`, val);
    setIr("gradient", grad);
    return;
  }

  // Typography
  if (prop === "color") {
    const col = parseCssColor(val);
    if (!col) failStyle(decl, tag, `Invalid CSS color "${val}"`, val);
    setIr("color", { kind: "color", ...col });
    return;
  }
  if (prop === "font-size") {
    const px = parseCssPx(val);
    if (px === null || px <= 0) failStyle(decl, tag, `Invalid CSS font-size "${val}"`, val);
    const wroteSize = setIr("size", { kind: "number", value: px });
    if (wroteSize && acc.absLineHeightPx !== null && out.line_height !== undefined) {
      out.line_height = {
        kind: "number",
        value: Number((acc.absLineHeightPx / px).toFixed(4)),
      };
    }
    return;
  }
  if (prop === "line-height") {
    const baseFontPx = out.size?.kind === "number" && out.size.value > 0 ? out.size.value : 16;
    const parsed = parseCssLineHeight(val, baseFontPx);
    if (!parsed) {
      if (decl.optional) return;
      failStyle(decl, tag, `Invalid CSS line-height "${val}"`, val);
    }
    const wroteLh = setIr("line_height", { kind: "number", value: parsed.multiplier });
    if (wroteLh) {
      acc.absLineHeightPx = parsed.absPx ?? null;
    }
    return;
  }
  if (prop === "font-weight") {
    const weight = parseCssFontWeight(val);
    if (!weight) failStyle(decl, tag, `Invalid CSS font-weight "${val}"`, val);
    setIr("weight", { kind: "string", value: weight });
    return;
  }
  if (prop === "font-family") {
    const family = extractPrimaryFontFamily(val);
    if (!family) failStyle(decl, tag, `Invalid CSS font-family "${val}"`, val);
    setIr("font_family", { kind: "string", value: family });
    return;
  }
  if (prop === "font-style") {
    if (val === "italic" || val === "normal") {
      setIr("font_style", { kind: "string", value: val });
      return;
    }
    failStyle(decl, tag, `Unsupported CSS font-style "${val}"`, val);
  }
  if (prop === "text-align") {
    const align = parseCssAlignment(val);
    if (!align) failStyle(decl, tag, `Unsupported CSS text-align "${val}"`, val);
    setIr("align_x", { kind: "string", value: align });
    return;
  }
  if (prop === "text-decoration-line" || prop === "text-decoration") {
    const lower = val.toLowerCase();
    if (lower === "underline") { setIr("underline", { kind: "boolean", value: true }); return; }
    if (lower === "line-through") { setIr("strikethrough", { kind: "boolean", value: true }); return; }
    if (lower === "none") { setIr("underline", { kind: "boolean", value: false }); return; }
    failStyle(decl, tag, `Unsupported CSS ${prop} "${val}"`, val);
  }
  if (prop === "text-overflow") {
    if (val === "ellipsis") { setIr("truncate", { kind: "boolean", value: true }); return; }
    if (val === "clip") { setIr("truncate", { kind: "boolean", value: false }); return; }
    failStyle(decl, tag, `Unsupported CSS text-overflow "${val}"`, val);
  }
  if (prop === "white-space") {
    if (val === "nowrap") { setIr("wrapping", { kind: "string", value: "none" }); return; }
    if (val === "normal") { setIr("wrapping", { kind: "string", value: "word" }); return; }
    failStyle(decl, tag, `Unsupported CSS white-space "${val}"`, val);
  }
  if (prop === "word-break") {
    if (val === "break-all") { setIr("wrapping", { kind: "string", value: "glyph" }); return; }
    if (val === "break-word") { setIr("wrapping", { kind: "string", value: "word-or-glyph" }); return; }
    if (val === "normal") { setIr("wrapping", { kind: "string", value: "word" }); return; }
    failStyle(decl, tag, `Unsupported CSS word-break "${val}"`, val);
  }
  if (prop === "overflow-wrap") {
    if (val === "break-word" || val === "anywhere") {
      setIr("wrapping", { kind: "string", value: "word-or-glyph" });
      return;
    }
    if (val === "normal") { setIr("wrapping", { kind: "string", value: "word" }); return; }
    failStyle(decl, tag, `Unsupported CSS overflow-wrap "${val}"`, val);
  }

  // Alignment, Clipping, Cursor
  if (prop === "align-items") {
    const align = parseCssAlignment(val);
    if (!align) failStyle(decl, tag, `Unsupported CSS align-items "${val}"`, val);
    setIr(crossAxisProp, { kind: "string", value: align });
    return;
  }
  if (prop === "justify-content") {
    const align = parseCssAlignment(val);
    if (!align) failStyle(decl, tag, `Unsupported CSS justify-content "${val}"`, val);
    setIr("align_x", { kind: "string", value: align });
    return;
  }
  if (prop === "align-content") {
    const align = parseCssAlignment(val);
    if (!align) failStyle(decl, tag, `Unsupported CSS align-content "${val}"`, val);
    setIr("align_y", { kind: "string", value: align });
    return;
  }
  if (prop === "overflow" || prop === "overflow-x" || prop === "overflow-y") {
    if (val === "hidden" || val === "clip") { setIr("clip", { kind: "boolean", value: true }); return; }
    if (val === "visible") { setIr("clip", { kind: "boolean", value: false }); return; }
    failStyle(decl, tag, `Unsupported CSS ${prop} "${val}"`, val);
  }
  if (prop === "cursor") {
    const mapped = val === "default" ? "idle" : val;
    if (VALID_CURSORS.has(mapped)) { setIr("cursor", { kind: "string", value: mapped }); return; }
    failStyle(decl, tag, `Unsupported CSS cursor "${val}"`, val);
  }

  // Shadow, Opacity, Animation, Transitions
  if (prop === "box-shadow") {
    const shadow = parseCssShadow(val);
    if (!shadow) failStyle(decl, tag, `Invalid CSS box-shadow "${val}"`, val);
    setIr("shadow", shadow);
    return;
  }
  if (prop === "opacity") {
    const op = parseCssOpacity(val);
    if (op === null) failStyle(decl, tag, `Invalid CSS opacity "${val}"`, val);
    setIr("opacity", { kind: "number", value: op });
    return;
  }
  if (prop === "animation") {
    const kind = parseCssAnimationKind(val);
    if (!kind) failStyle(decl, tag, `Unsupported CSS animation "${val}"`, val);
    setIr("animate", { kind: "string", value: kind });
    return;
  }
  if (prop === "transition-property") {
    const lower = val.toLowerCase();
    if (lower === "none") { setIr("transition", { kind: "string", value: "none" }); return; }
    if (lower === "all") { setIr("transition", { kind: "string", value: "all" }); return; }
    if (lower.includes("color") || lower.includes("background")) {
      setIr("transition", { kind: "string", value: "colors" });
      return;
    }
    failStyle(decl, tag, `Unsupported CSS transition-property "${val}"`, val);
  }
  if (prop === "transition-duration") {
    const ms = parseCssDurationMs(val);
    if (ms === null) {
      if (decl.optional) return;
      failStyle(decl, tag, `Invalid CSS transition-duration "${val}"`, val);
    }
    setIr("duration", { kind: "number", value: ms });
    return;
  }
  if (prop === "transition-timing-function") {
    const ease = parseCssTransitionTiming(val);
    if (!ease) {
      if (decl.optional) return;
      failStyle(decl, tag, `Unsupported CSS transition-timing-function "${val}"`, val);
    }
    setIr("ease", { kind: "string", value: ease });
    return;
  }
  if (prop === "transition") {
    const lowerVal = val.toLowerCase();
    if (lowerVal === "none") { setIr("transition", { kind: "string", value: "none" }); return; }
    const tokens = splitCssBoxShorthand(val);
    let sawAny = false;
    let sawDuration = false;
    for (const tok of tokens) {
      const lowerTok = tok.toLowerCase();
      if (TRANSITION_ALL_SHORTHAND_PROPS.has(lowerTok)) {
        setIr("transition", { kind: "string", value: "all" });
        sawAny = true;
        continue;
      }
      if (TRANSITION_COLORS_SHORTHAND_PROPS.has(lowerTok)) {
        setIr("transition", { kind: "string", value: "colors" });
        sawAny = true;
        continue;
      }
      const ms = parseCssDurationMs(tok);
      if (ms !== null) {
        if (!sawDuration) {
          setIr("duration", { kind: "number", value: ms });
          sawDuration = true;
        }
        sawAny = true;
        continue;
      }
      const ease = parseCssTransitionTiming(tok);
      if (ease) { setIr("ease", { kind: "string", value: ease }); sawAny = true; continue; }
      failStyle(decl, tag, `Unsupported CSS transition "${val}" (unrecognized token "${tok}")`, val);
    }
    if (!sawAny) failStyle(decl, tag, `Unsupported CSS transition "${val}"`, val);
    return;
  }

  failStyle(decl, tag, `Unsupported CSS property "${decl.property}"`);
}

function collectTransitiveReferencedVars(
  raw: string,
  vars: ReadonlyMap<string, string>,
  themeVars: ReadonlyMap<string, string>,
  visited = new Set<string>(),
): Set<string> {
  const direct = collectReferencedCssVars(raw);
  for (const name of direct) {
    if (visited.has(name)) continue;
    visited.add(name);
    const val = vars.get(name) ?? themeVars.get(name);
    if (val && val !== "initial" && val.includes("var(")) {
      collectTransitiveReferencedVars(val, vars, themeVars, visited);
    }
  }
  return visited;
}

function resolveBucket(
  bucket: BucketState,
  parentBuckets: readonly BucketState[],
  themeVars: ReadonlyMap<string, string>,
  tag: PrimitiveTag,
  spec: PrimitiveSpec,
  variantAllowedKeys?: ReadonlySet<string>,
): Record<string, IrValue> {
  if (bucket.decls.length === 0 && bucket.vars.size === 0) return {};

  let mergedVars: ReadonlyMap<string, string>;
  if (parentBuckets.length === 0) {
    mergedVars = bucket.vars.size === 0 ? EMPTY_VARS_MAP : bucket.vars;
  } else {
    let anyVars = bucket.vars.size > 0;
    if (!anyVars) {
      for (const parent of parentBuckets) {
        if (parent.vars.size > 0) {
          anyVars = true;
          break;
        }
      }
    }
    if (!anyVars) {
      mergedVars = EMPTY_VARS_MAP;
    } else {
      const merged = new Map<string, string>();
      for (const parent of parentBuckets) {
        for (const [k, v] of parent.vars) merged.set(k, v);
      }
      for (const [k, v] of bucket.vars) merged.set(k, v);
      mergedVars = merged;
    }
  }

  // If this child bucket overrode CSS custom properties (e.g. `dark:from-indigo-900` or
  // `hover:shadow-blue-500/30`), re-evaluate any inherited parent declaration that depends on them.
  let effectiveDecls: readonly TrackedDecl[] = bucket.decls;
  if (bucket.vars.size > 0 && parentBuckets.length > 0) {
    const copied: TrackedDecl[] = [...bucket.decls];
    const explicitProps = new Set<string>();
    for (const d of bucket.decls) explicitProps.add(d.property);
    const latestParentByProp = new Map<string, TrackedDecl>();
    for (const parent of parentBuckets) {
      for (const d of parent.decls) {
        latestParentByProp.set(d.property, d);
      }
    }
    for (const [propName, parentDecl] of latestParentByProp) {
      if (explicitProps.has(propName)) continue;
      if (!parentDecl.value.includes("var(")) continue;
      const deps = collectTransitiveReferencedVars(parentDecl.value, mergedVars, themeVars);
      let affected = false;
      for (const v of bucket.vars.keys()) {
        if (deps.has(v)) {
          affected = true;
          break;
        }
      }
      if (affected) {
        copied.push(parentDecl);
      }
    }
    effectiveDecls = copied;
  }

  if (effectiveDecls.length === 0) return {};

  const out: Record<string, IrValue> = {};
  const acc: LoweringAccumulator = { pad: null, corners: null, absLineHeightPx: null };
  for (const decl of effectiveDecls) {
    const resolved = resolveCssVars(decl.value, mergedVars, themeVars);
    applySingleDeclaration(decl, resolved, tag, spec, out, acc, variantAllowedKeys);
  }
  return out;
}

function validateVisualOnly(
  spec: PrimitiveSpec,
  propsObj: Record<string, IrValue>,
  variantLabel: string,
  propName: "class" | InlineStylePropName = "class",
): void {
  for (const k of Object.keys(propsObj)) {
    if (!spec.allowedProps.has(k) || !DARK_VISUAL_PROPS.has(k)) {
      throw new StaticEvalError(
        `"${variantLabel}" variant on <${spec.tag}> cannot override prop "${k}". "${variantLabel}" supports visual style props only.`,
        { tag: spec.tag, prop: propName },
      );
    }
  }
}

function validateDataVariantProps(
  spec: PrimitiveSpec,
  propsObj: Record<string, IrValue>,
  variantLabel: string,
  propName: "class" | InlineStylePropName = "class",
): void {
  for (const k of Object.keys(propsObj)) {
    if (!spec.allowedProps.has(k) || !DATA_VARIANT_PROPS.has(k)) {
      throw new StaticEvalError(
        `"${variantLabel}" variant on <${spec.tag}> cannot override prop "${k}". "${variantLabel}" supports visual and non-layout typography style props only.`,
        { tag: spec.tag, prop: propName },
      );
    }
  }
}

function validateInteractiveStates(
  spec: PrimitiveSpec,
  statesObj: Partial<Record<InteractionState, Record<string, IrValue>>>,
  prefix: string,
): void {
  for (const [stateKey, stateProps] of Object.entries(statesObj)) {
    if (!stateProps || Object.keys(stateProps).length === 0) continue;
    if (!spec.interactiveStyleProps || spec.interactiveStyleProps.size === 0) {
      throw new StaticEvalError(
        `Interactive pseudo-class "${prefix}${stateKey}" is not supported on <${spec.tag}>.`,
        { tag: spec.tag, prop: "class" },
      );
    }
    for (const k of Object.keys(stateProps)) {
      if (!spec.interactiveStyleProps.has(k)) {
        throw new StaticEvalError(
          `Interactive pseudo-class "${prefix}${stateKey}" on <${spec.tag}> cannot override layout prop "${k}".`,
          { tag: spec.tag, prop: "class" },
        );
      }
    }
  }
}

function pushSingleDeclToBucket(
  bucket: BucketState,
  d: CssDeclaration,
  source: string,
  propName: "class" | InlineStylePropName,
): void {
  if (d.property.startsWith("--")) {
    bucket.vars.set(d.property, d.value);
  } else {
    bucket.decls.push({
      property: d.property,
      value: d.value,
      source,
      propName,
      ...(d.optional ? { optional: true } : {}),
    });
  }
}

function pushDeclsToBucket(
  bucket: BucketState,
  decls: readonly CssDeclaration[],
  source: string,
  propName: "class" | InlineStylePropName,
): void {
  for (const d of decls) {
    pushSingleDeclToBucket(bucket, d, source, propName);
  }
}

function appendRuleToGroup(group: RuleGroupBuckets, rule: CompiledStyleRule): void {
  const { dark, state } = rule.selector;
  let target: BucketState;
  if (dark && state) {
    target = (group.darkStates[state] ??= createBucketState());
  } else if (dark) {
    target = group.dark;
  } else if (state) {
    target = (group.states[state] ??= createBucketState());
  } else {
    target = group.base;
  }
  pushDeclsToBucket(target, rule.declarations, rule.token, "class");
}

function resolveGroupBuckets(
  group: RuleGroupBuckets,
  parentRoot: RuleGroupBuckets | null,
  themeVars: ReadonlyMap<string, string>,
  tag: PrimitiveTag,
  spec: PrimitiveSpec,
  labelPrefix: string,
): {
  props: Record<string, IrValue>;
  darkProps: Record<string, IrValue>;
  states: Partial<Record<InteractionState, Record<string, IrValue>>>;
  darkStates: Partial<Record<InteractionState, Record<string, IrValue>>>;
} {
  const baseParents = parentRoot ? [parentRoot.base] : [];
  const props = resolveBucket(
    group.base,
    baseParents,
    themeVars,
    tag,
    spec,
    parentRoot ? DATA_VARIANT_PROPS : undefined,
  );
  if (parentRoot) validateDataVariantProps(spec, props, labelPrefix);

  const darkParents = parentRoot ? [parentRoot.base, parentRoot.dark, group.base] : [group.base];
  const darkProps = resolveBucket(
    group.dark,
    darkParents,
    themeVars,
    tag,
    spec,
    parentRoot ? DATA_VARIANT_PROPS : DARK_VISUAL_PROPS,
  );
  if (parentRoot) {
    validateDataVariantProps(spec, darkProps, `dark:${labelPrefix}`);
  } else {
    validateVisualOnly(spec, darkProps, "dark:");
  }

  const states: Partial<Record<InteractionState, Record<string, IrValue>>> = {};
  for (const [sk, sb] of Object.entries(group.states)) {
    if (!sb) continue;
    const sKey = sk as InteractionState;
    const parents = parentRoot ? [parentRoot.base, group.base] : [group.base];
    const resolved = resolveBucket(sb, parents, themeVars, tag, spec);
    if (Object.keys(resolved).length > 0) states[sKey] = resolved;
  }
  validateInteractiveStates(spec, states, labelPrefix);

  const darkStates: Partial<Record<InteractionState, Record<string, IrValue>>> = {};
  for (const [sk, sb] of Object.entries(group.darkStates)) {
    if (!sb) continue;
    const sKey = sk as InteractionState;
    const parents = parentRoot
      ? [parentRoot.base, parentRoot.dark, group.base, group.dark]
      : [group.base, group.dark];
    const resolved = resolveBucket(sb, parents, themeVars, tag, spec);
    if (Object.keys(resolved).length > 0) darkStates[sKey] = resolved;
  }
  validateInteractiveStates(spec, darkStates, parentRoot ? `dark:${labelPrefix}` : "dark:");

  return { props, darkProps, states, darkStates };
}

interface ClassOnlyCacheBucket {
  themeSize: number;
  bySpec: WeakMap<PrimitiveSpec, Map<string, TransformedNodeStyles>>;
}

const CLASS_ONLY_TRANSFORM_CACHE = new WeakMap<
  ReadonlyMap<string, string>,
  ClassOnlyCacheBucket
>();
const EMPTY_THEME_SPEC_CACHE = new WeakMap<PrimitiveSpec, Map<string, TransformedNodeStyles>>();

function getClassOnlySpecCache(
  themeVars: ReadonlyMap<string, string>,
  spec: PrimitiveSpec,
): Map<string, TransformedNodeStyles> {
  if (themeVars.size === 0) {
    let map = EMPTY_THEME_SPEC_CACHE.get(spec);
    if (!map) {
      map = new Map();
      EMPTY_THEME_SPEC_CACHE.set(spec, map);
    }
    return map;
  }
  let bucket = CLASS_ONLY_TRANSFORM_CACHE.get(themeVars);
  if (!bucket || bucket.themeSize !== themeVars.size) {
    bucket = { themeSize: themeVars.size, bySpec: new WeakMap() };
    CLASS_ONLY_TRANSFORM_CACHE.set(themeVars, bucket);
  }
  let map = bucket.bySpec.get(spec);
  if (!map) {
    map = new Map();
    bucket.bySpec.set(spec, map);
  }
  return map;
}

function buildClassRulesCacheKey(tag: PrimitiveTag, rules: readonly CompiledStyleRule[]): string {
  let key = `${tag}\0`;
  for (let i = 0; i < rules.length; i++) {
    const r = rules[i]!;
    const sel = r.selector;
    key += r.token;
    key += "\x1f";
    if (sel.dark) key += "d";
    if (sel.state) key += `s:${sel.state}`;
    if (sel.dataAttr) {
      key += `a:${sel.dataAttr}`;
      if (sel.dataValue !== undefined) key += `=${sel.dataValue}`;
    }
    key += "\x1f";
    for (let j = 0; j < r.declarations.length; j++) {
      const d = r.declarations[j]!;
      key += d.property;
      key += ":";
      key += d.value;
      if (d.optional) key += "?";
      key += ";";
    }
    key += "\x1e";
  }
  return key;
}

function cloneStatesMap(
  src: Partial<Record<InteractionState, Record<string, IrValue>>>,
): Partial<Record<InteractionState, Record<string, IrValue>>> {
  const out: Partial<Record<InteractionState, Record<string, IrValue>>> = {};
  for (const [k, v] of Object.entries(src)) {
    if (v) out[k as InteractionState] = { ...v };
  }
  return out;
}

function cloneTransformedStyles(src: TransformedNodeStyles): TransformedNodeStyles {
  return {
    props: { ...src.props },
    darkProps: { ...src.darkProps },
    states: cloneStatesMap(src.states),
    darkStates: cloneStatesMap(src.darkStates),
    dataRules: src.dataRules.map((r) => ({
      attr: r.attr,
      ...(r.value !== undefined ? { value: r.value } : {}),
      props: { ...r.props },
      darkProps: { ...r.darkProps },
      states: cloneStatesMap(r.states),
      darkStates: cloneStatesMap(r.darkStates),
    })),
  };
}

/**
 * Built-in CSS-to-IR Attribute Transform.
 * Lowers both plugin-compiled `class`/`className` rules and inline `style={{ ... }}`
 * declarations through a single canonical CSS evaluation & validation pipeline.
 */
export function transformStylesToIr(options: {
  tag: PrimitiveTag;
  spec: PrimitiveSpec;
  classStyles?: ResolvedClassStyles;
  inlineDeclarations?: readonly CssDeclaration[];
  inlineHoverDeclarations?: readonly CssDeclaration[];
  inlineDarkDeclarations?: readonly CssDeclaration[];
}): TransformedNodeStyles {
  const {
    tag,
    spec,
    classStyles,
    inlineDeclarations,
    inlineHoverDeclarations,
    inlineDarkDeclarations,
  } = options;

  if (classStyles && classStyles.unknownTokens.length > 0) {
    throw new StaticEvalError(
      `Unsupported or unknown class "${classStyles.unknownTokens[0]!}" on <${tag}>.`,
      { tag, prop: "class" },
    );
  }

  const themeVars: ReadonlyMap<string, string> = classStyles?.themeVars ?? EMPTY_VARS_MAP;
  const isClassOnly =
    classStyles !== undefined &&
    (!inlineDeclarations || inlineDeclarations.length === 0) &&
    (!inlineHoverDeclarations || inlineHoverDeclarations.length === 0) &&
    (!inlineDarkDeclarations || inlineDarkDeclarations.length === 0);

  let classOnlyCacheMap: Map<string, TransformedNodeStyles> | undefined;
  let classOnlyKey: string | undefined;
  if (isClassOnly) {
    classOnlyCacheMap = getClassOnlySpecCache(themeVars, spec);
    classOnlyKey = buildClassRulesCacheKey(tag, classStyles.rules);
    const cached = classOnlyCacheMap.get(classOnlyKey);
    if (cached !== undefined) {
      return cloneTransformedStyles(cached);
    }
  }

  const rootGroup = createRuleGroupBuckets();
  const dataGroups = new Map<string, { attr: string; value?: string; group: RuleGroupBuckets }>();

  if (classStyles) {
    for (const rule of classStyles.rules) {
      if (rule.selector.dataAttr !== undefined) {
        const key =
          rule.selector.dataValue === undefined
            ? rule.selector.dataAttr
            : `${rule.selector.dataAttr}=${rule.selector.dataValue}`;
        let entry = dataGroups.get(key);
        if (!entry) {
          entry = {
            attr: rule.selector.dataAttr,
            ...(rule.selector.dataValue !== undefined ? { value: rule.selector.dataValue } : {}),
            group: createRuleGroupBuckets(),
          };
          dataGroups.set(key, entry);
        }
        appendRuleToGroup(entry.group, rule);
      } else {
        appendRuleToGroup(rootGroup, rule);
      }
    }
  }

  // Inline `style={{ ... }}` always takes precedence over base `class` rules (Web standard cascade).
  if (inlineDeclarations && inlineDeclarations.length > 0) {
    for (const decl of inlineDeclarations) {
      pushSingleDeclToBucket(rootGroup.base, decl, decl.property, "style");
    }
  }

  // Inline `darkStyle={{ ... }}` cascades after `dark:*` class rules.
  if (inlineDarkDeclarations && inlineDarkDeclarations.length > 0) {
    for (const decl of inlineDarkDeclarations) {
      pushSingleDeclToBucket(rootGroup.dark, decl, decl.property, "darkStyle");
    }
  }

  const rootResolved = resolveGroupBuckets(rootGroup, null, themeVars, tag, spec, "");

  // Inline `hoverStyle={{ ... }}` resolves static visual props and cascades after `hover:*` class rules.
  if (inlineHoverDeclarations && inlineHoverDeclarations.length > 0) {
    const hoverBucket = createBucketState();
    for (const decl of inlineHoverDeclarations) {
      pushSingleDeclToBucket(hoverBucket, decl, decl.property, "hoverStyle");
    }
    const hoverParents = rootGroup.states.hovered
      ? [rootGroup.base, rootGroup.states.hovered]
      : [rootGroup.base];
    const resolvedInlineHover = resolveBucket(hoverBucket, hoverParents, themeVars, tag, spec);
    validateVisualOnly(spec, resolvedInlineHover, "hoverStyle", "hoverStyle");
    if (Object.keys(resolvedInlineHover).length > 0) {
      rootResolved.states.hovered = {
        ...(rootResolved.states.hovered ?? {}),
        ...resolvedInlineHover,
      };
    }
  }

  const dataRules: LoweredDataRule[] = [];

  for (const entry of dataGroups.values()) {
    const label =
      entry.value !== undefined ? `data-[${entry.attr}=${entry.value}]:` : `data-[${entry.attr}]:`;
    const resolved = resolveGroupBuckets(entry.group, rootGroup, themeVars, tag, spec, label);
    dataRules.push({
      attr: entry.attr,
      ...(entry.value !== undefined ? { value: entry.value } : {}),
      ...resolved,
    });
  }

  const result: TransformedNodeStyles = {
    props: rootResolved.props,
    states: rootResolved.states,
    darkProps: rootResolved.darkProps,
    darkStates: rootResolved.darkStates,
    dataRules,
  };

  if (classOnlyCacheMap !== undefined && classOnlyKey !== undefined) {
    if (classOnlyCacheMap.size >= TRANSFORM_CACHE_MAX) classOnlyCacheMap.clear();
    classOnlyCacheMap.set(classOnlyKey, cloneTransformedStyles(result));
  }

  return result;
}
