import {
  StaticEvalError,
  type IrDataStyleRule,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import type { EmitViewContext } from "./emit/context.ts";
import { emitIrExpr, statePathExpr } from "./emit/expr.ts";
import {
  emitAttrValueExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitOwnedStringExpr,
  emitRouteTextExpr,
} from "./emit/messages.ts";
import {
  assertIdent,
  colorToCssLiteral,
  diffDarkProps,
  emitWebColor,
  emitWebGradientCss,
  emitWebShadow,
  escapeRustString,
  formatFloat,
  loopItemExpr,
  mapFontWeight,
  readBool,
  readColor,
  readGradient,
  readLength,
  readNumber,
  readPadding,
  readRadius,
  readShadow,
  readString,
  type RadiusValue,
} from "./emit/primitives.ts";

export interface WebStyleEmitOptions {
  /** Whether layout axis alignment uses flex-col (`column`), flex-row (`row`), box (`container`), or `text`. */
  axisMode?: "column" | "row" | "container" | "text" | "none";
  /** Whether interactive pseudo-classes (`hover:`, `active:`, `focus:`) should be emitted. */
  interactive?: boolean;
  /** Optional disabled bool expression for applying `disabled:` style overrides. */
  disabledExpr?: string;
}

type ExtendedStateMap = Partial<Record<string, Record<string, IrValue> | undefined>>;

function emitWebLength(len: Extract<IrValue, { kind: "length" }>): string {
  switch (len.mode) {
    case "fill":
      return "draki_web_core::WebLength::Fill";
    case "shrink":
      return "draki_web_core::WebLength::Shrink";
    case "fixed":
      return `draki_web_core::WebLength::Px(${formatFloat(len.value)})`;
    case "portion":
      return `draki_web_core::WebLength::Flex(${formatFloat(len.value)})`;
  }
}

function emitWebAlign(raw: string): string {
  if (raw === "center") return "draki_web_core::WebAlign::Center";
  if (raw === "end") return "draki_web_core::WebAlign::End";
  return "draki_web_core::WebAlign::Start";
}

function emitWebJustify(raw: string): string {
  if (raw === "center") return "draki_web_core::WebJustify::Center";
  if (raw === "end") return "draki_web_core::WebJustify::End";
  return "draki_web_core::WebJustify::Start";
}

function emitWebTextAlign(raw: string): string {
  if (raw === "center") return "draki_web_core::WebTextAlign::Center";
  if (raw === "end") return "draki_web_core::WebTextAlign::Right";
  return "draki_web_core::WebTextAlign::Left";
}

function emitWebSpacing(pad: Extract<IrValue, { kind: "padding" }>): string {
  const { top: t, right: r, bottom: b, left: l } = pad;
  if (t === r && r === b && b === l) {
    return `draki_web_core::WebSpacing::all(${formatFloat(t)})`;
  }
  if (t === b && l === r) {
    return `draki_web_core::WebSpacing::xy(${formatFloat(l)}, ${formatFloat(t)})`;
  }
  return `draki_web_core::WebSpacing::trbl(${formatFloat(t)}, ${formatFloat(r)}, ${formatFloat(b)}, ${formatFloat(l)})`;
}

function emitRadiusMethod(r: RadiusValue): string {
  if (typeof r === "number") {
    return `.radius(${formatFloat(r)})`;
  }
  if (
    r.top_left === r.top_right &&
    r.top_right === r.bottom_right &&
    r.bottom_right === r.bottom_left
  ) {
    return `.radius(${formatFloat(r.top_left)})`;
  }
  const css = `${r.top_left}px ${r.top_right}px ${r.bottom_right}px ${r.bottom_left}px`;
  return `.custom_prop("border-radius", ${escapeRustString(css)})`;
}

/** Emits `WebStyle` builder methods for layout, spacing, overflow, cursor, and typography. */
export function emitLayoutAndTextStyleMethods(
  props: Record<string, IrValue>,
  tag: PrimitiveTag,
  axisMode: WebStyleEmitOptions["axisMode"] = "none",
): string[] {
  const methods: string[] = [];

  const width = readLength(props, "width", tag);
  if (width) {
    if (width.mode === "portion") {
      methods.push(`.flex_grow(${formatFloat(width.value)})`);
    } else {
      methods.push(`.width(${emitWebLength(width)})`);
    }
  }
  const height = readLength(props, "height", tag);
  if (height) {
    if (height.mode === "portion") {
      methods.push(`.flex_grow(${formatFloat(height.value)})`);
    } else {
      methods.push(`.height(${emitWebLength(height)})`);
    }
  }

  const minW = readNumber(props, "min_width", tag);
  if (minW !== undefined) methods.push(`.min_width(draki_web_core::WebLength::Px(${formatFloat(minW)}))`);
  const minH = readNumber(props, "min_height", tag);
  if (minH !== undefined) methods.push(`.min_height(draki_web_core::WebLength::Px(${formatFloat(minH)}))`);

  const maxW = readNumber(props, "max_width", tag);
  if (maxW !== undefined) methods.push(`.max_width(draki_web_core::WebLength::Px(${formatFloat(maxW)}))`);
  const maxH = readNumber(props, "max_height", tag);
  if (maxH !== undefined) methods.push(`.max_height(draki_web_core::WebLength::Px(${formatFloat(maxH)}))`);

  const flexVal = readNumber(props, "flex", tag);
  if (flexVal !== undefined) {
    if (flexVal === 1) {
      methods.push('.custom_prop("flex", "1 1 0%")');
    } else {
      methods.push(`.flex_grow(${formatFloat(flexVal)})`);
    }
  }
  const flexShrink = readNumber(props, "flex_shrink", tag);
  if (flexShrink !== undefined) {
    methods.push(`.flex_shrink(${formatFloat(flexShrink)})`);
  }

  const pad = readPadding(props, "padding", tag);
  if (pad) methods.push(`.padding(${emitWebSpacing(pad)})`);

  const spacing = readNumber(props, "spacing", tag);
  if (spacing !== undefined) methods.push(`.gap(${formatFloat(spacing)})`);

  const isTruncate = readBool(props, "truncate", tag) === true;
  if (!isTruncate && readBool(props, "clip", tag)) {
    methods.push(".overflow(draki_web_core::WebOverflow::Hidden)");
  }
  if (readBool(props, "wrap", tag)) {
    methods.push('.flex_wrap("wrap")');
  }

  const alignX = readString(props, "align_x", tag);
  const alignY = readString(props, "align_y", tag);
  if (axisMode === "column" || axisMode === "container") {
    if (alignX) methods.push(`.align_items(${emitWebAlign(alignX)})`);
    if (alignY) methods.push(`.justify_content(${emitWebJustify(alignY)})`);
  } else if (axisMode === "row") {
    if (alignY) methods.push(`.align_items(${emitWebAlign(alignY)})`);
    if (alignX) methods.push(`.justify_content(${emitWebJustify(alignX)})`);
  } else if (axisMode === "text" && alignX) {
    methods.push(`.text_align(${emitWebTextAlign(alignX)})`);
  }

  const cursor = readString(props, "cursor", tag);
  if (cursor) {
    const cssCursor = cursor === "idle" ? "default" : cursor;
    methods.push(`.cursor(${escapeRustString(cssCursor)})`);
  }

  const size = readNumber(props, "size", tag);
  if (size !== undefined) methods.push(`.font_size(${formatFloat(size)})`);

  const lineHeight = readNumber(props, "line_height", tag);
  if (lineHeight !== undefined) methods.push(`.line_height(${formatFloat(lineHeight)})`);

  const weight = readString(props, "weight", tag);
  if (weight) methods.push(`.font_weight(${mapFontWeight(weight, tag)}u16)`);

  const family = readString(props, "font_family", tag);
  if (family === "__monospace__") {
    methods.push('.font_family("ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace")');
  } else if (family) {
    methods.push(`.font_family(${escapeRustString(family)})`);
  }

  if (readString(props, "font_style", tag) === "italic") {
    methods.push(".italic(true)");
  }

  const underline = readBool(props, "underline", tag) === true;
  const strikethrough = readBool(props, "strikethrough", tag) === true;
  if (underline && strikethrough) {
    methods.push('.text_decoration("underline line-through")');
  } else if (underline) {
    methods.push('.text_decoration("underline")');
  } else if (strikethrough) {
    methods.push('.text_decoration("line-through")');
  }

  const wrapping = readString(props, "wrapping", tag);
  if (isTruncate) {
    methods.push(
      ".overflow(draki_web_core::WebOverflow::Hidden)",
      '.custom_prop("text-overflow", "ellipsis")',
      '.custom_prop("white-space", "nowrap")',
    );
  } else if (wrapping === "none") {
    methods.push('.custom_prop("white-space", "nowrap")');
  }

  const transition = readString(props, "transition", tag);
  const duration = readNumber(props, "duration", tag);
  const ease = readString(props, "ease", tag);
  if (transition === "none") {
    methods.push('.transition("none")');
  } else if (transition || duration !== undefined) {
    const propName = transition === "colors" ? "color, background-color, border-color" : "all";
    const ms = Math.round(duration ?? 150);
    const timing =
      ease === "linear"
        ? "linear"
        : ease === "in"
          ? "ease-in"
          : ease === "out"
            ? "ease-out"
            : "ease-in-out";
    methods.push(`.transition(${escapeRustString(`${propName} ${ms}ms ${timing}`)})`);
  }

  const animate = readString(props, "animate", tag);
  if (animate === "spin") {
    methods.push('.custom_prop("animation", "draki-spin 1s linear infinite")');
  } else if (animate === "pulse") {
    methods.push('.custom_prop("animation", "draki-pulse 2s cubic-bezier(0.4, 0, 0.6, 1) infinite")');
  } else if (animate === "bounce") {
    methods.push('.custom_prop("animation", "draki-bounce 1s infinite")');
  }

  return methods;
}

/** Emits `WebStyle` builder methods for colors, gradients, borders, radius, shadow, and opacity. */
export function emitVisualStyleMethods(
  props: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
  fallbackBaseProps?: Record<string, IrValue>,
): string[] {
  if (!props) return [];
  const methods: string[] = [];

  const grad = readGradient(props, "gradient", tag);
  const bg = readColor(props, "bg", tag);
  if (grad) {
    methods.push(`.bg_css(${escapeRustString(emitWebGradientCss(grad))})`);
  } else if (bg) {
    methods.push(`.bg(${emitWebColor(bg)})`);
  }

  const color = readColor(props, "color", tag);
  if (color) methods.push(`.text_color(${emitWebColor(color)})`);

  const bw = readNumber(props, "border_width", tag);
  const borderColor = readColor(props, "border_color", tag);
  const fallbackColor = fallbackBaseProps
    ? readColor(fallbackBaseProps, "border_color", tag)
    : undefined;
  const fallbackWidth = fallbackBaseProps
    ? readNumber(fallbackBaseProps, "border_width", tag)
    : undefined;
  const effectiveBorderColor = borderColor ?? fallbackColor ?? { r: 148, g: 163, b: 184, a: 0.35 };

  if (bw !== undefined && bw > 0) {
    methods.push(`.border(${formatFloat(bw)}, ${emitWebColor(effectiveBorderColor)})`);
  } else if (borderColor) {
    if (fallbackWidth !== undefined && fallbackWidth > 0) {
      methods.push(`.border(${formatFloat(fallbackWidth)}, ${emitWebColor(borderColor)})`);
    } else {
      methods.push(
        `.custom_prop("border-color", ${escapeRustString(colorToCssLiteral(borderColor))})`,
      );
    }
  }

  const sideColorCss = colorToCssLiteral(effectiveBorderColor);
  const sideEntries: Array<[string, string]> = [
    ["border_top", "border-top"],
    ["border_right", "border-right"],
    ["border_bottom", "border-bottom"],
    ["border_left", "border-left"],
  ];
  for (const [propKey, cssKey] of sideEntries) {
    const w = readNumber(props, propKey, tag);
    if (w !== undefined && w > 0) {
      methods.push(`.custom_prop(${escapeRustString(cssKey)}, ${escapeRustString(`${w}px solid ${sideColorCss}`)})`);
    }
  }

  const radius = readRadius(props, "radius", tag);
  if (radius !== undefined) methods.push(emitRadiusMethod(radius));

  const shadow = readShadow(props, "shadow", tag);
  if (shadow && (shadow.a > 0 || shadow.blur_radius > 0 || shadow.offset_x !== 0 || shadow.offset_y !== 0)) {
    methods.push(`.shadow(${emitWebShadow(shadow)})`);
  }

  const opacity = readNumber(props, "opacity", tag);
  if (opacity !== undefined) methods.push(`.opacity(${formatFloat(opacity)})`);

  return methods;
}

function wrapForMethodCall(expr: string): string {
  return /\bas\b/.test(expr) ? `(${expr})` : expr;
}

/** Emits `WebStyle` builder methods for dynamic inline `style={{ ... }}` expressions. */
export function emitDynamicStyleMethods(
  dynamicStyles: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
  ctx: EmitViewContext,
): string[] {
  if (!dynamicStyles) return [];
  const methods: string[] = [];
  for (const [key, val] of Object.entries(dynamicStyles)) {
    switch (key) {
      case "width": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.width(draki_web_core::WebLength::Px(${num}.max(0.0_f32)))`);
        break;
      }
      case "height": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.height(draki_web_core::WebLength::Px(${num}.max(0.0_f32)))`);
        break;
      }
      case "min_width": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.min_width(draki_web_core::WebLength::Px(${num}.max(0.0_f32)))`);
        break;
      }
      case "max_width": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.max_width(draki_web_core::WebLength::Px(${num}.max(0.0_f32)))`);
        break;
      }
      case "min_height": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.min_height(draki_web_core::WebLength::Px(${num}.max(0.0_f32)))`);
        break;
      }
      case "max_height": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.max_height(draki_web_core::WebLength::Px(${num}.max(0.0_f32)))`);
        break;
      }
      case "opacity": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.opacity(${num}.clamp(0.0_f32, 1.0_f32))`);
        break;
      }
      case "radius": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.radius(${num}.max(0.0_f32))`);
        break;
      }
      case "border_width": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.custom_prop("border-width", format!("{}px", ${num}.max(0.0_f32)))`);
        break;
      }
      case "padding": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.padding(draki_web_core::WebSpacing::all(${num}.max(0.0_f32)))`);
        break;
      }
      case "spacing": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.gap(${num}.max(0.0_f32))`);
        break;
      }
      case "size": {
        const num = wrapForMethodCall(emitFloatValueExpr(val, ctx));
        methods.push(`.font_size(${num}.max(1.0_f32))`);
        break;
      }
      case "bg": {
        const str = emitOwnedStringExpr(val, ctx);
        methods.push(`.custom_prop("background-color", ${str})`);
        break;
      }
      case "color": {
        const str = emitOwnedStringExpr(val, ctx);
        methods.push(`.custom_prop("color", ${str})`);
        break;
      }
      case "border_color": {
        const str = emitOwnedStringExpr(val, ctx);
        methods.push(`.custom_prop("border-color", ${str})`);
        break;
      }
      case "scale": {
        const num = emitFloatValueExpr(val, ctx);
        methods.push(`.scale(${num})`);
        break;
      }
      case "scale_x": {
        const num = emitFloatValueExpr(val, ctx);
        methods.push(`.scale_x(${num})`);
        break;
      }
      case "scale_y": {
        const num = emitFloatValueExpr(val, ctx);
        methods.push(`.scale_y(${num})`);
        break;
      }
      case "rotate": {
        const num = emitFloatValueExpr(val, ctx);
        methods.push(`.rotate_deg(${num})`);
        break;
      }
      case "translate_x": {
        const num = emitFloatValueExpr(val, ctx);
        methods.push(`.translate_x(${num})`);
        break;
      }
      case "translate_y": {
        const num = emitFloatValueExpr(val, ctx);
        methods.push(`.translate_y(${num})`);
        break;
      }
      case "transform": {
        const str = emitOwnedStringExpr(val, ctx);
        methods.push(`.transform(${str})`);
        break;
      }
      default:
        throw new StaticEvalError(
          `Unsupported dynamic inline style "${key}" on <${tag}> in @draki/web-core.`,
          { tag, prop: "style" },
        );
    }
  }
  return methods;
}

function buildWebStyleExpr(methods: readonly string[]): string | null {
  if (methods.length === 0) return null;
  return `draki_web_core::WebStyle::new()${methods.join("")}`;
}

function emitDataStyleCondExpr(rule: IrDataStyleRule, ctx: EmitViewContext): string {
  const { cond, attr, value } = rule;
  if (value === undefined) {
    if (cond.kind === "param") {
      return `!params.${assertIdent(cond.name, "route param")}.is_empty()`;
    }
    if (
      cond.kind === "route_pathname" ||
      cond.kind === "route_hash" ||
      cond.kind === "route_query" ||
      cond.kind === "route_error_message" ||
      cond.kind === "theme_name"
    ) {
      return `!${emitRouteTextExpr(cond)}.is_empty()`;
    }
    return emitBoolExpr(cond, ctx, `data-${attr}`);
  }

  const rhs = escapeRustString(value);
  switch (cond.kind) {
    case "state":
      return `AsRef::<str>::as_ref(&${statePathExpr(cond.path, ctx, cond.source, cond.index_var, cond.key_expr)}) == ${rhs}`;
    case "expr":
      return `AsRef::<str>::as_ref(&${emitIrExpr(cond.expr, ctx)}) == ${rhs}`;
    case "loop_item":
      return `AsRef::<str>::as_ref(&${loopItemExpr(cond.var_name, cond.path)}) == ${rhs}`;
    case "param":
      return `params.${assertIdent(cond.name, "route param")} == ${rhs}`;
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return `${emitRouteTextExpr(cond)} == ${rhs}`;
    default:
      throw new StaticEvalError(
        `Unsupported dynamic binding "${cond.kind}" for data-[${attr}=${value}].`,
      );
  }
}

const A11Y_ARIA_BRIDGE: Readonly<Record<string, string>> = {
  "data-a11y-label": "label",
  "data-a11y-description": "description",
  "data-a11y-live": "live",
  "data-a11y-atomic": "atomic",
  "data-a11y-expanded": "expanded",
  "data-a11y-checked": "checked",
  "data-a11y-selected": "selected",
  "data-a11y-disabled": "disabled",
  "data-a11y-invalid": "invalid",
  "data-a11y-required": "required",
  "data-a11y-hidden": "hidden",
  "data-a11y-modal": "modal",
  "data-a11y-level": "level",
};

function isInternalA11yAuditSentinel(key: string): boolean {
  return (
    key.startsWith("data-a11y-role-") ||
    key.startsWith("data-a11y-level-") ||
    (key.startsWith("data-a11y-") && (key.endsWith("-false") || key.endsWith("-dynamic"))) ||
    key === "data-a11y-tabindex-negative" ||
    key === "data-a11y-tabindex-focusable"
  );
}

/** Emits DOM attribute forwarding chains (`id`, `testId`, `role`, `aria-*`, `data-*`, `title`, `tabindex`). */
export function emitDomAttrChains(node: IrNode, ctx: EmitViewContext): string[] {
  const chains: string[] = [];
  const props = node.props;
  const merged: Record<string, IrValue> = { ...(node.attrs ?? {}), ...props };

  if (ctx.devtools && node.debug?.id) {
    chains.push(`.data("draki-node-id", ${escapeRustString(node.debug.id)})`);
  }

  if (props.id) {
    chains.push(`.id(${emitAttrValueExpr(props.id, ctx)})`);
  }
  const testIdVal = props.test_id ?? props.testId ?? merged["data-testid"];
  if (testIdVal) {
    chains.push(`.test_id(${emitAttrValueExpr(testIdVal, ctx)})`);
  }
  if (merged.role) {
    chains.push(`.role(${emitAttrValueExpr(merged.role, ctx)})`);
  }
  const explicitAriaLabel = props.aria_label ?? props.ariaLabel;
  if (explicitAriaLabel) {
    chains.push(`.aria("label", ${emitAttrValueExpr(explicitAriaLabel, ctx)})`);
  }
  if (props.title_attr) {
    chains.push(`.title_attr(${emitAttrValueExpr(props.title_attr, ctx)})`);
  }
  if (props.tab_index) {
    chains.push(`.attr("tabindex", ${emitAttrValueExpr(props.tab_index, ctx)})`);
  }

  const hasExplicitRole = Boolean(merged.role);
  const hasExplicitAriaLabel = Boolean(explicitAriaLabel || merged["aria-label"]);
  const hasExplicitTabIndex = Boolean(props.tab_index || merged.tabindex);

  for (const key of Object.keys(merged).sort()) {
    const val = merged[key];
    if (!val) continue;
    if (key.startsWith("aria-")) {
      chains.push(`.aria(${escapeRustString(key)}, ${emitAttrValueExpr(val, ctx)})`);
    } else if (key.startsWith("data-")) {
      if (key === "data-testid" || isInternalA11yAuditSentinel(key)) {
        continue;
      }
      const expr = emitAttrValueExpr(val, ctx);
      chains.push(`.data(${escapeRustString(key)}, ${expr})`);
      if (key === "data-a11y-role" && !hasExplicitRole) {
        chains.push(`.role(${expr})`);
      } else if (key === "data-a11y-tabindex" && !hasExplicitTabIndex) {
        chains.push(`.attr("tabindex", ${expr})`);
      } else if (key in A11Y_ARIA_BRIDGE) {
        const ariaName = A11Y_ARIA_BRIDGE[key]!;
        const hasExplicit =
          ariaName === "label" ? hasExplicitAriaLabel : Boolean(merged[`aria-${ariaName}`]);
        if (!hasExplicit) {
          chains.push(`.aria(${escapeRustString(ariaName)}, ${expr})`);
        }
      }
    }
  }

  return chains;
}

/**
 * Applies `WebStyle` (layout, spacing, colors, gradients, borders, radius, shadow,
 * typography, opacity, overflow, transitions) plus `dark:`, `hover:`, `active:`,
 * `focus:`, `data-[...]:`, `disabled:` styles and forwards `id`/`testId`/`role`/`aria-*`/`data-*`
 * attributes onto a `draki_web_core::WebNode<AppMessage>`.
 */
export function applyWebStyles(
  baseExpr: string,
  node: IrNode,
  ctx: EmitViewContext,
  opts: WebStyleEmitOptions = {},
): string {
  const attrChain = emitDomAttrChains(node, ctx).join("");

  const baseMethods = [
    ...emitLayoutAndTextStyleMethods(node.props, node.tag, opts.axisMode),
    ...emitVisualStyleMethods(node.props, node.tag),
  ];
  const dynamicMethods = emitDynamicStyleMethods(node.dynamic_styles, node.tag, ctx);

  const darkDiff = diffDarkProps(node.props, node.dark?.props);
  const staticDarkMethods = emitVisualStyleMethods(darkDiff, node.tag, node.props);
  const dynamicDarkMethods = emitDynamicStyleMethods(node.dynamic_dark_styles, node.tag, ctx);
  const combinedDarkStyleExpr = buildWebStyleExpr([...staticDarkMethods, ...dynamicDarkMethods]);

  const states = node.states as ExtendedStateMap | undefined;
  const dynamicStates = node.dynamic_states as ExtendedStateMap | undefined;
  const darkStates = node.dark?.states as ExtendedStateMap | undefined;

  const pseudoSpecs: Array<{
    stateKey: string;
    methodName: "hover_style" | "active_style" | "focus_style";
  }> = [
    { stateKey: "hovered", methodName: "hover_style" },
    { stateKey: "pressed", methodName: "active_style" },
    { stateKey: "focused", methodName: "focus_style" },
  ];

  const staticPseudoChains: string[] = [];
  const darkPseudoStmts: string[] = [];
  let needsDarkVar = false;

  if (opts.interactive !== false) {
    for (const { stateKey, methodName } of pseudoSpecs) {
      const lightPseudo = buildWebStyleExpr([
        ...emitVisualStyleMethods(states?.[stateKey], node.tag, node.props),
        ...emitDynamicStyleMethods(dynamicStates?.[stateKey], node.tag, ctx),
      ]);
      if (lightPseudo) {
        staticPseudoChains.push(`.${methodName}(${lightPseudo})`);
      }
      const darkPseudo = buildWebStyleExpr(
        emitVisualStyleMethods(darkStates?.[stateKey], node.tag, node.props),
      );
      if (darkPseudo) {
        needsDarkVar = true;
        darkPseudoStmts.push(`if __draki_dark { __el = __el.${methodName}(${darkPseudo}); }`);
      }
    }
  }

  const rules = node.data_styles ?? [];
  const dataLets: string[] = [];
  const dataVars: string[] = [];
  for (let i = 0; i < rules.length; i++) {
    const v = `__draki_d${i}`;
    dataVars.push(v);
    dataLets.push(`let ${v}: bool = ${emitDataStyleCondExpr(rules[i]!, ctx)};`);
  }

  const dataStmts: string[] = [];
  for (let i = 0; i < rules.length; i++) {
    const r = rules[i]!;
    const v = dataVars[i]!;
    const rLight = buildWebStyleExpr(emitVisualStyleMethods(r.props, node.tag, node.props));
    const rDark = buildWebStyleExpr(emitVisualStyleMethods(r.dark_props, node.tag, node.props));
    const hasExplicitDataProp =
      `data-${r.attr}` in node.props || Boolean(node.attrs && `data-${r.attr}` in node.attrs);

    if (!hasExplicitDataProp) {
      dataStmts.push(
        `if ${v} { __el = __el.data(${escapeRustString(r.attr)}, ${escapeRustString(r.value ?? "true")}); }`,
      );
    }
    if (rLight) {
      dataStmts.push(
        combinedDarkStyleExpr
          ? `if ${v} { __el = __el.style(${rLight}).dark_style(${rLight}); }`
          : `if ${v} { __el = __el.style(${rLight}); }`,
      );
    }
    if (rDark) {
      dataStmts.push(`if ${v} { __el = __el.dark_style(${rDark}); }`);
    }

    if (opts.interactive !== false) {
      const rStates = r.states as ExtendedStateMap | undefined;
      const rDarkStates = r.dark_states as ExtendedStateMap | undefined;
      for (const { stateKey, methodName } of pseudoSpecs) {
        const psLight = buildWebStyleExpr(
          emitVisualStyleMethods(rStates?.[stateKey], node.tag, node.props),
        );
        if (psLight) {
          dataStmts.push(`if ${v} { __el = __el.${methodName}(${psLight}); }`);
        }
        const psDark = buildWebStyleExpr(
          emitVisualStyleMethods(rDarkStates?.[stateKey], node.tag, node.props),
        );
        if (psDark) {
          needsDarkVar = true;
          dataStmts.push(`if ${v} && __draki_dark { __el = __el.${methodName}(${psDark}); }`);
        }
      }
    }
  }

  const disabledLight = buildWebStyleExpr([
    ...emitVisualStyleMethods(states?.disabled, node.tag, node.props),
    ...emitDynamicStyleMethods(dynamicStates?.disabled, node.tag, ctx),
  ]);
  const disabledDark = buildWebStyleExpr(
    emitVisualStyleMethods(darkStates?.disabled, node.tag, node.props),
  );
  const disabledExpr =
    opts.disabledExpr ??
    (node.props.disabled ? emitBoolExpr(node.props.disabled, ctx, "disabled") : undefined);
  const hasDisabledStyles = Boolean(disabledExpr) && Boolean(disabledLight || disabledDark);

  const mergedStyleExpr = buildWebStyleExpr([...baseMethods, ...dynamicMethods]);
  const darkSuffix = combinedDarkStyleExpr ? `.dark_style(${combinedDarkStyleExpr})` : "";
  const staticSuffix =
    attrChain +
    (mergedStyleExpr ? `.style(${mergedStyleExpr})` : "") +
    darkSuffix +
    staticPseudoChains.join("");

  if (!needsDarkVar && dataLets.length === 0 && !hasDisabledStyles && darkPseudoStmts.length === 0) {
    return `${baseExpr}${staticSuffix}`;
  }

  const stmts: string[] = [];
  if (needsDarkVar) stmts.push("let __draki_dark = theme_mode.is_dark();");
  stmts.push(...dataLets);
  stmts.push(`let mut __el = ${baseExpr}${staticSuffix};`);
  stmts.push(...darkPseudoStmts);
  stmts.push(...dataStmts);
  if (hasDisabledStyles && disabledExpr) {
    const dParts: string[] = [];
    if (disabledLight) {
      dParts.push(
        combinedDarkStyleExpr
          ? `__el = __el.style(${disabledLight}).dark_style(${disabledLight});`
          : `__el = __el.style(${disabledLight});`,
      );
    }
    if (disabledDark) dParts.push(`__el = __el.dark_style(${disabledDark});`);
    stmts.push(`if ${disabledExpr} { ${dParts.join(" ")} }`);
  }
  stmts.push("__el");
  return `{\n${stmts.join("\n")}\n}`;
}
