import {
  StaticEvalError,
  type InteractionState,
  type IrDataStyleRule,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import type { EmitViewContext } from "./emit/context.ts";
import { emitIrExpr, emitStatePathExpr } from "./emit/expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitRouteTextExpr,
} from "./emit/messages.ts";
import {
  assertIdent,
  diffDarkProps,
  emitGpuiColor,
  emitGpuiFontWeight,
  emitGpuiGradient,
  emitGpuiShadow,
  escapeRustString,
  formatFloat,
  loopItemExpr,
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

export interface StyleEmitOptions {
  /** Whether the element supports `StatefulInteractiveElement` `.active(...)` and `.hover(...)`. */
  interactive?: boolean;
  /** Whether the element implements `InteractiveElement::hover(...)` (defaults to `Boolean(interactive)`). */
  hoverable?: boolean;
  /** Whether layout axis alignment uses flex-col (`column`), flex-row (`row`), box (`container`), or `text`. */
  axisMode?: "column" | "row" | "container" | "text" | "none";
  /** Optional disabled bool expression for applying `disabled:` style overrides. */
  disabledExpr?: string;
}

function emitLengthChain(
  len: Extract<IrValue, { kind: "length" }>,
  axis: "w" | "h",
): string {
  if (len.mode === "fill") return axis === "w" ? ".w_full()" : ".h_full()";
  if (len.mode === "shrink") return axis === "w" ? ".w_auto()" : ".h_auto()";
  if (len.mode === "portion") {
    const ratio = Math.max(0, Math.min(1, len.value / 1000));
    return `.${axis}(gpui::relative(${formatFloat(Number(ratio.toFixed(6)))}))`;
  }
  return `.${axis}(gpui::px(${formatFloat(len.value)}))`;
}

function emitPaddingChain(pad: Extract<IrValue, { kind: "padding" }>): string {
  const { top: t, right: r, bottom: b, left: l } = pad;
  if (t === r && r === b && b === l) return `.p(gpui::px(${formatFloat(t)}))`;
  if (t === b && l === r) {
    return `.py(gpui::px(${formatFloat(t)})).px(gpui::px(${formatFloat(l)}))`;
  }
  const parts: string[] = [];
  if (t > 0) parts.push(`.pt(gpui::px(${formatFloat(t)}))`);
  if (r > 0) parts.push(`.pr(gpui::px(${formatFloat(r)}))`);
  if (b > 0) parts.push(`.pb(gpui::px(${formatFloat(b)}))`);
  if (l > 0) parts.push(`.pl(gpui::px(${formatFloat(l)}))`);
  return parts.join("");
}

function emitRadiusChain(r: RadiusValue): string {
  if (typeof r === "number") {
    return r >= 9999 ? ".rounded_full()" : `.rounded(gpui::px(${formatFloat(r)}))`;
  }
  if (
    r.top_left === r.top_right &&
    r.top_right === r.bottom_right &&
    r.bottom_right === r.bottom_left
  ) {
    return r.top_left >= 9999
      ? ".rounded_full()"
      : `.rounded(gpui::px(${formatFloat(r.top_left)}))`;
  }
  return [
    `.rounded_tl(gpui::px(${formatFloat(r.top_left)}))`,
    `.rounded_tr(gpui::px(${formatFloat(r.top_right)}))`,
    `.rounded_br(gpui::px(${formatFloat(r.bottom_right)}))`,
    `.rounded_bl(gpui::px(${formatFloat(r.bottom_left)}))`,
  ].join("");
}

/** Emits layout, typography, and static (non-dark) geometry methods on a GPUI `Styled` element. */
export function emitLayoutAndTextMethods(
  props: Record<string, IrValue>,
  tag: PrimitiveTag,
  axisMode: StyleEmitOptions["axisMode"] = "none",
  inAppCx = false,
): string[] {
  const methods: string[] = [];

  const width = readLength(props, "width", tag);
  if (width) methods.push(emitLengthChain(width, "w"));
  const height = readLength(props, "height", tag);
  if (height) methods.push(emitLengthChain(height, "h"));

  const minW = readNumber(props, "min_width", tag);
  if (minW !== undefined) {
    methods.push(minW === 0 ? ".min_w_0()" : `.min_w(gpui::px(${formatFloat(minW)}))`);
  }
  const minH = readNumber(props, "min_height", tag);
  if (minH !== undefined) {
    methods.push(minH === 0 ? ".min_h_0()" : `.min_h(gpui::px(${formatFloat(minH)}))`);
  }

  const maxW = readNumber(props, "max_width", tag);
  if (maxW !== undefined) methods.push(`.max_w(gpui::px(${formatFloat(maxW)}))`);
  const maxH = readNumber(props, "max_height", tag);
  if (maxH !== undefined) methods.push(`.max_h(gpui::px(${formatFloat(maxH)}))`);

  const flexVal = readNumber(props, "flex", tag);
  const flexShrink = readNumber(props, "flex_shrink", tag);
  let handledShrink = false;
  if (flexVal !== undefined) {
    if (flexVal === 1) {
      methods.push(".flex_1()");
    } else if (flexVal === 0 && flexShrink === 0) {
      methods.push(".flex_none()");
      handledShrink = true;
    } else if (flexVal === 0) {
      methods.push(".map(|mut __s| { __s.style().flex_grow = Some(0.0_f32); __s })");
    } else {
      methods.push(
        `.map(|mut __s| { __s.style().flex_grow = Some(${formatFloat(flexVal)}); __s }).flex_basis(gpui::px(0.0_f32))`,
      );
    }
  }
  if (!handledShrink && flexShrink !== undefined) {
    if (flexShrink === 0) {
      methods.push(".flex_shrink_0()");
    } else if (flexShrink === 1) {
      methods.push(".flex_shrink()");
    } else {
      methods.push(
        `.map(|mut __s| { __s.style().flex_shrink = Some(${formatFloat(flexShrink)}); __s })`,
      );
    }
  }

  const pad = readPadding(props, "padding", tag);
  if (pad) methods.push(emitPaddingChain(pad));

  const spacing = readNumber(props, "spacing", tag);
  if (spacing !== undefined) methods.push(`.gap(gpui::px(${formatFloat(spacing)}))`);

  const isTruncate = readBool(props, "truncate", tag) === true;
  if (!isTruncate && readBool(props, "clip", tag)) methods.push(".overflow_hidden()");
  if (readBool(props, "wrap", tag)) methods.push(".flex_wrap()");

  const alignX = readString(props, "align_x", tag);
  const alignY = readString(props, "align_y", tag);
  if (axisMode === "column" && alignX) {
    methods.push(
      alignX === "center" ? ".items_center()" : alignX === "end" ? ".items_end()" : ".items_start()",
    );
  } else if (axisMode === "row" && alignY) {
    methods.push(
      alignY === "center" ? ".items_center()" : alignY === "end" ? ".items_end()" : ".items_start()",
    );
  } else if (axisMode === "container") {
    if (alignX) {
      methods.push(
        alignX === "center"
          ? ".items_center()"
          : alignX === "end"
            ? ".items_end()"
            : ".items_start()",
      );
    }
    if (alignY) {
      methods.push(
        alignY === "center"
          ? ".justify_center()"
          : alignY === "end"
            ? ".justify_end()"
            : ".justify_start()",
      );
    }
  } else if (axisMode === "text" && alignX) {
    methods.push(
      alignX === "center" ? ".text_center()" : alignX === "end" ? ".text_right()" : ".text_left()",
    );
  }

  const size = readNumber(props, "size", tag);
  if (size !== undefined) methods.push(`.text_size(gpui::px(${formatFloat(size)}))`);

  const lineHeight = readNumber(props, "line_height", tag);
  if (lineHeight !== undefined) {
    const lhExpr =
      lineHeight <= 4.0
        ? `gpui::relative(${formatFloat(lineHeight)})`
        : `gpui::px(${formatFloat(lineHeight)})`;
    methods.push(`.line_height(${lhExpr})`);
  }

  const weight = readString(props, "weight", tag);
  if (weight) methods.push(`.font_weight(${emitGpuiFontWeight(weight, tag)})`);

  const family = readString(props, "font_family", tag);
  if (family === "__monospace__") {
    const themeArg = inAppCx ? "cx" : "&**cx";
    methods.push(
      `.font_family(gpui_component::ActiveTheme::theme(${themeArg}).mono_font_family.clone())`,
    );
  } else if (family) {
    methods.push(`.font_family(${escapeRustString(family)})`);
  }

  const fontStyle = readString(props, "font_style", tag);
  if (fontStyle === "italic") methods.push(".italic()");

  if (readBool(props, "underline", tag) === true) methods.push(".underline()");
  if (readBool(props, "strikethrough", tag) === true) methods.push(".line_through()");

  const wrapping = readString(props, "wrapping", tag);
  if (isTruncate) {
    methods.push(".truncate()");
  } else if (wrapping === "none") {
    methods.push(".whitespace_nowrap()");
  }

  return methods;
}

/** Emits visual style methods (bg/gradient, color, border, radius, shadow, opacity) for a single props map. */
export function emitVisualMethods(
  props: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
): string[] {
  if (!props) return [];
  const methods: string[] = [];

  const grad = readGradient(props, "gradient", tag);
  const bg = readColor(props, "bg", tag);
  if (grad) {
    methods.push(`.bg(${emitGpuiGradient(grad)})`);
  } else if (bg) {
    methods.push(`.bg(${emitGpuiColor(bg)})`);
  }

  const color = readColor(props, "color", tag);
  if (color) methods.push(`.text_color(${emitGpuiColor(color)})`);

  const borderWidth = readNumber(props, "border_width", tag);
  if (borderWidth !== undefined && borderWidth > 0) {
    methods.push(`.border(gpui::px(${formatFloat(borderWidth)}))`);
  }
  const borderLeft = readNumber(props, "border_left", tag);
  if (borderLeft !== undefined && borderLeft > 0) {
    methods.push(`.border_l(gpui::px(${formatFloat(borderLeft)}))`);
  }
  const borderRight = readNumber(props, "border_right", tag);
  if (borderRight !== undefined && borderRight > 0) {
    methods.push(`.border_r(gpui::px(${formatFloat(borderRight)}))`);
  }
  const borderTop = readNumber(props, "border_top", tag);
  if (borderTop !== undefined && borderTop > 0) {
    methods.push(`.border_t(gpui::px(${formatFloat(borderTop)}))`);
  }
  const borderBottom = readNumber(props, "border_bottom", tag);
  if (borderBottom !== undefined && borderBottom > 0) {
    methods.push(`.border_b(gpui::px(${formatFloat(borderBottom)}))`);
  }
  const borderColor = readColor(props, "border_color", tag);
  if (borderColor) methods.push(`.border_color(${emitGpuiColor(borderColor)})`);

  const radius = readRadius(props, "radius", tag);
  if (radius !== undefined) methods.push(emitRadiusChain(radius));

  const shadow = readShadow(props, "shadow", tag);
  if (shadow) methods.push(`.shadow(${emitGpuiShadow(shadow)})`);

  const opacity = readNumber(props, "opacity", tag);
  if (opacity !== undefined) methods.push(`.opacity(${formatFloat(opacity)})`);

  return methods;
}

/** Emits non-layout typography style methods permitted inside `data-[...]:` state variants. */
export function emitDataTypographyMethods(
  props: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
): string[] {
  if (!props) return [];
  const methods: string[] = [];

  const size = readNumber(props, "size", tag);
  if (size !== undefined) methods.push(`.text_size(gpui::px(${formatFloat(size)}))`);

  const weight = readString(props, "weight", tag);
  if (weight) methods.push(`.font_weight(${emitGpuiFontWeight(weight, tag)})`);

  const fontStyle = readString(props, "font_style", tag);
  if (fontStyle === "italic") methods.push(".italic()");
  else if (fontStyle === "normal") methods.push(".not_italic()");

  const underline = readBool(props, "underline", tag);
  if (underline === true) methods.push(".underline()");
  else if (underline === false) methods.push(".text_decoration_none()");

  if (readBool(props, "strikethrough", tag) === true) methods.push(".line_through()");

  return methods;
}

function emitDataStyleCondExpr(rule: IrDataStyleRule, ctx: EmitViewContext): string {
  if (ctx.tooltipCaptures) {
    const outerExpr = emitDataStyleCondExpr(rule, { ...ctx, tooltipCaptures: undefined });
    const name = `__draki_tt_${ctx.tooltipCaptures.length}`;
    ctx.tooltipCaptures.push({ name, init: outerExpr });
    return name;
  }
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
      return `AsRef::<str>::as_ref(&${emitStatePathExpr(cond.path, ctx, cond.source, cond.index_var, cond.key_expr)}) == ${rhs}`;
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

function emitInteractiveStateClosure(
  stateKey: InteractionState,
  node: IrNode,
  dataVars: readonly string[],
  dynamicBodyStmts: readonly string[] = [],
  allowFluentMerge = false,
): string | null {
  const lightState = node.states?.[stateKey];
  const darkState = node.dark?.states?.[stateKey];
  const darkDiff = lightState ? diffDarkProps(lightState, darkState) : darkState;

  const dataRuleStmts: string[] = [];
  const rules = node.data_styles ?? [];
  for (let i = 0; i < rules.length; i++) {
    const r = rules[i]!;
    const rLight = emitVisualMethods(r.states?.[stateKey], node.tag);
    const rDark = emitVisualMethods(r.dark_states?.[stateKey], node.tag);
    if (rLight.length > 0) {
      dataRuleStmts.push(`if ${dataVars[i]!} { s = s${rLight.join("")}; }`);
    }
    if (rDark.length > 0) {
      dataRuleStmts.push(`if ${dataVars[i]!} && __draki_dark { s = s${rDark.join("")}; }`);
    }
  }

  if (dataRuleStmts.length === 0 && dynamicBodyStmts.length === 0) {
    const { lightChain, remainingDarkChain, usedDarkVar } = emitMergedLightAndDarkVisuals(
      lightState ?? {},
      darkDiff,
      node.tag,
      allowFluentMerge,
    );
    if (lightChain.length === 0 && remainingDarkChain.length === 0) {
      return null;
    }
    if (remainingDarkChain.length === 0) {
      return usedDarkVar ? `move |s| s${lightChain}` : `|s| s${lightChain}`;
    }
    if (lightChain.length === 0 && allowFluentMerge) {
      return `move |s| if __draki_dark { s${remainingDarkChain} } else { s }`;
    }
  }

  const lightMethods = emitVisualMethods(lightState, node.tag);
  const darkMethods = emitVisualMethods(darkDiff, node.tag);

  if (
    lightMethods.length === 0 &&
    darkMethods.length === 0 &&
    dataRuleStmts.length === 0 &&
    dynamicBodyStmts.length === 0
  ) {
    return null;
  }

  const body: string[] = [];
  if (lightMethods.length > 0) body.push(`s = s${lightMethods.join("")};`);
  if (darkMethods.length > 0) body.push(`if __draki_dark { s = s${darkMethods.join("")}; }`);
  body.push(...dataRuleStmts);
  body.push(...dynamicBodyStmts);

  return `move |mut s| {\n${body.join("\n")}\ns\n}`;
}

/**
 * Returns the boolean guard under which an interaction-state refinement has any effect when it
 * is composed only of conditional (`dark:` / `data-[...]:`) methods, or `null` when it applies
 * unconditionally (base `hover:` utilities or dynamic state styles). Guarding avoids registering
 * a no-op `.hover(...)` (extra hitbox + hover-change refreshes) in the inactive branch.
 */
function emitConditionalStateGuard(
  stateKey: InteractionState,
  node: IrNode,
  dataVars: readonly string[],
  dynamicBodyStmts: readonly string[] = [],
): string | null {
  const lightMethods = emitVisualMethods(node.states?.[stateKey], node.tag);
  if (lightMethods.length > 0 || dynamicBodyStmts.length > 0) return null;
  const darkMethods = emitVisualMethods(node.dark?.states?.[stateKey], node.tag);
  const terms: string[] = [];
  if (darkMethods.length > 0) terms.push("__draki_dark");
  const rules = node.data_styles ?? [];
  for (let i = 0; i < rules.length; i++) {
    const r = rules[i]!;
    const hasLight = emitVisualMethods(r.states?.[stateKey], node.tag).length > 0;
    const hasDark = emitVisualMethods(r.dark_states?.[stateKey], node.tag).length > 0;
    if (hasLight) {
      terms.push(dataVars[i]!);
    } else if (hasDark && darkMethods.length === 0) {
      // `data && dark` is absorbed by a plain `dark` term (keeps `clippy::nonminimal_bool` quiet).
      terms.push(`(${dataVars[i]!} && __draki_dark)`);
    }
  }
  if (terms.length === 0) return null;
  if (terms.length === 1) return terms[0]!.replace(/^\((.*)\)$/, "$1");
  return terms.join(" || ");
}

/** Emits the compact `#RGB`/`#RGBA`/`#RRGGBB`/`#RRGGBBAA`/`transparent` parser used by dynamic inline color styles. */
export function emitDynamicHexColorHelper(): string[] {
  return [
    "#[allow(dead_code)]",
    "fn __draki_parse_hex_color(raw: &str) -> Option<gpui::Hsla> {",
    "    let s = raw.trim();",
    '    if s.eq_ignore_ascii_case("transparent") {',
    "        return Some(gpui::transparent_black());",
    "    }",
    "    let hex = s.strip_prefix('#')?;",
    "    let bytes = hex.as_bytes();",
    "    let nibble = |b: u8| -> Option<u8> {",
    "        match b {",
    "            b'0'..=b'9' => Some(b - b'0'),",
    "            b'a'..=b'f' => Some(b - b'a' + 10),",
    "            b'A'..=b'F' => Some(b - b'A' + 10),",
    "            _ => None,",
    "        }",
    "    };",
    "    let pair = |hi: u8, lo: u8| -> Option<u8> { Some((nibble(hi)? << 4) | nibble(lo)?) };",
    "    match bytes.len() {",
    "        3 => {",
    "            let r = nibble(bytes[0])? * 17;",
    "            let g = nibble(bytes[1])? * 17;",
    "            let b = nibble(bytes[2])? * 17;",
    "            Some(draki_gpui_core::rgb_u8(r, g, b))",
    "        }",
    "        4 => {",
    "            let r = nibble(bytes[0])? * 17;",
    "            let g = nibble(bytes[1])? * 17;",
    "            let b = nibble(bytes[2])? * 17;",
    "            let a = nibble(bytes[3])? * 17;",
    "            Some(draki_gpui_core::rgba_u32(r, g, b, a))",
    "        }",
    "        6 => {",
    "            let r = pair(bytes[0], bytes[1])?;",
    "            let g = pair(bytes[2], bytes[3])?;",
    "            let b = pair(bytes[4], bytes[5])?;",
    "            Some(draki_gpui_core::rgb_u8(r, g, b))",
    "        }",
    "        8 => {",
    "            let r = pair(bytes[0], bytes[1])?;",
    "            let g = pair(bytes[2], bytes[3])?;",
    "            let b = pair(bytes[4], bytes[5])?;",
    "            let a = pair(bytes[6], bytes[7])?;",
    "            Some(draki_gpui_core::rgba_u32(r, g, b, a))",
    "        }",
    "        _ => None,",
    "    }",
    "}",
  ];
}

/** Emits a lightweight CSS `translateX` / `translateY` / `translate` parser for dynamic `transform` strings. */
export function emitDynamicTransformHelper(): string[] {
  return [
    "#[allow(dead_code)]",
    "fn __draki_parse_css_translate(raw: &str) -> (Option<f32>, Option<f32>) {",
    "    let mut tx: Option<f32> = None;",
    "    let mut ty: Option<f32> = None;",
    "    let mut rest = raw;",
    "    let parse_px = |s: &str| -> Option<f32> {",
    "        let t = s.trim();",
    '        let num = t.strip_suffix("px").unwrap_or(t).trim();',
    "        num.parse::<f32>().ok().filter(|v| v.is_finite())",
    "    };",
    "    while let Some(open) = rest.find('(') {",
    "        let fn_name = rest[..open]",
    "            .trim_end()",
    "            .rsplit(|c: char| c.is_ascii_whitespace() || c == ')')",
    "            .next()",
    '            .unwrap_or("");',
    "        let after = &rest[open + 1..];",
    "        let Some(close) = after.find(')') else {",
    "            break;",
    "        };",
    "        let args = &after[..close];",
    '        if fn_name.eq_ignore_ascii_case("translatex")',
    "            && let Some(v) = parse_px(args)",
    "        {",
    "            tx = Some(v);",
    '        } else if fn_name.eq_ignore_ascii_case("translatey")',
    "            && let Some(v) = parse_px(args)",
    "        {",
    "            ty = Some(v);",
    '        } else if fn_name.eq_ignore_ascii_case("translate") {',
    "            let mut parts = args.split(',');",
    "            if let Some(v) = parts.next().and_then(parse_px) {",
    "                tx = Some(v);",
    "            }",
    "            if let Some(v) = parts.next().and_then(parse_px) {",
    "                ty = Some(v);",
    "            }",
    "        }",
    "        rest = &after[close + 1..];",
    "    }",
    "    (tx, ty)",
    "}",
  ];
}

function wrapFloatReceiver(expr: string): string {
  return expr.includes(" ") || expr.startsWith("-") ? `(${expr})` : expr;
}

function readStaticFixedSize(node: IrNode): { fixedW?: number; fixedH?: number } {
  const w = readLength(node.props, "width", node.tag);
  const h = readLength(node.props, "height", node.tag);
  return {
    ...(w?.mode === "fixed" ? { fixedW: w.value } : {}),
    ...(h?.mode === "fixed" ? { fixedH: h.value } : {}),
  };
}

function emitDynamicInlineStyles(
  dynamicStyles: Record<string, IrValue> | undefined,
  node: IrNode,
  ctx: EmitViewContext,
): { numericChain: string; extraStmts: string[] } {
  if (!dynamicStyles) return { numericChain: "", extraStmts: [] };
  const tag = node.tag;
  const numericMethods: string[] = [];
  const extraStmts: string[] = [];
  const { fixedW, fixedH } = readStaticFixedSize(node);
  const hasDynW = Object.prototype.hasOwnProperty.call(dynamicStyles, "width");
  const hasDynH = Object.prototype.hasOwnProperty.call(dynamicStyles, "height");
  let addedRelative = false;
  const ensureRelative = (): string => {
    if (addedRelative) return "";
    addedRelative = true;
    return ".relative()";
  };

  for (const [key, val] of Object.entries(dynamicStyles)) {
    switch (key) {
      case "width":
        numericMethods.push(`.w(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "height":
        numericMethods.push(`.h(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "min_width":
        numericMethods.push(`.min_w(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "max_width":
        numericMethods.push(`.max_w(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "min_height":
        numericMethods.push(`.min_h(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "max_height":
        numericMethods.push(`.max_h(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "opacity":
        numericMethods.push(`.opacity(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.clamp(0.0_f32, 1.0_f32))`);
        break;
      case "radius":
        numericMethods.push(`.rounded(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "border_width":
        numericMethods.push(`.border(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "padding":
        numericMethods.push(`.p(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "spacing":
        numericMethods.push(`.gap(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32)))`);
        break;
      case "size":
        numericMethods.push(`.text_size(gpui::px(${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(1.0_f32)))`);
        break;
      case "translate_x":
        numericMethods.push(`${ensureRelative()}.left(gpui::px(${emitFloatValueExpr(val, ctx)}))`);
        break;
      case "translate_y":
        numericMethods.push(`${ensureRelative()}.top(gpui::px(${emitFloatValueExpr(val, ctx)}))`);
        break;
      case "scale": {
        const canScaleW = fixedW !== undefined && !hasDynW;
        const canScaleH = fixedH !== undefined && !hasDynH;
        const rawExpr = emitFloatValueExpr(val, ctx);
        if (canScaleW || canScaleH) {
          extraStmts.push(`let __draki_sc: f32 = ${wrapFloatReceiver(rawExpr)}.max(0.0_f32);`);
          if (canScaleW) extraStmts.push(`__el = __el.w(gpui::px(${formatFloat(fixedW)} * __draki_sc));`);
          if (canScaleH) extraStmts.push(`__el = __el.h(gpui::px(${formatFloat(fixedH)} * __draki_sc));`);
        } else {
          extraStmts.push(`let _ = ${rawExpr};`);
        }
        break;
      }
      case "scale_x": {
        const rawExpr = emitFloatValueExpr(val, ctx);
        if (fixedW !== undefined && !hasDynW) {
          extraStmts.push(
            `__el = __el.w(gpui::px(${formatFloat(fixedW)} * ${wrapFloatReceiver(rawExpr)}.max(0.0_f32)));`,
          );
        } else {
          extraStmts.push(`let _ = ${rawExpr};`);
        }
        break;
      }
      case "scale_y": {
        const rawExpr = emitFloatValueExpr(val, ctx);
        if (fixedH !== undefined && !hasDynH) {
          extraStmts.push(
            `__el = __el.h(gpui::px(${formatFloat(fixedH)} * ${wrapFloatReceiver(rawExpr)}.max(0.0_f32)));`,
          );
        } else {
          extraStmts.push(`let _ = ${rawExpr};`);
        }
        break;
      }
      case "rotate":
        extraStmts.push(`let _ = ${emitFloatValueExpr(val, ctx)};`);
        break;
      case "transform": {
        if (ctx.dynamicTransformUsed) ctx.dynamicTransformUsed.value = true;
        const strRef = emitAsStrExpr(val, ctx);
        extraStmts.push(
          `let (__draki_tx, __draki_ty) = __draki_parse_css_translate(${strRef});`,
          "if let Some(__tx) = __draki_tx { __el = __el.relative().left(gpui::px(__tx)); }",
          "if let Some(__ty) = __draki_ty { __el = __el.relative().top(gpui::px(__ty)); }",
        );
        break;
      }
      case "bg": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        const strRef = emitAsStrExpr(val, ctx);
        extraStmts.push(`if let Some(__c) = __draki_parse_hex_color(${strRef}) { __el = __el.bg(__c); }`);
        break;
      }
      case "color": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        const strRef = emitAsStrExpr(val, ctx);
        extraStmts.push(`if let Some(__c) = __draki_parse_hex_color(${strRef}) { __el = __el.text_color(__c); }`);
        break;
      }
      case "border_color": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        const strRef = emitAsStrExpr(val, ctx);
        extraStmts.push(`if let Some(__c) = __draki_parse_hex_color(${strRef}) { __el = __el.border_color(__c); }`);
        break;
      }
      default:
        throw new StaticEvalError(
          `Unsupported dynamic inline style "${key}" on <${tag}>.`,
          { tag, prop: "style" },
        );
    }
  }

  return { numericChain: numericMethods.join(""), extraStmts };
}

/**
 * Pre-evaluates dynamic interaction state (`hovered` / `pressed`) values into `Copy` local
 * bindings (`f32`, `gpui::Pixels`, `Option<gpui::Hsla>`, `(Option<f32>, Option<f32>)`) so they
 * can be captured into `move |mut s| { ... s }` closures without borrowing `state`.
 */
function emitDynamicStateParts(
  dynamicState: Record<string, IrValue> | undefined,
  node: IrNode,
  ctx: EmitViewContext,
  varPrefix: string,
): { preLets: string[]; bodyStmts: string[] } {
  if (!dynamicState) return { preLets: [], bodyStmts: [] };
  const tag = node.tag;
  const preLets: string[] = [];
  const bodyStmts: string[] = [];
  const { fixedW, fixedH } = readStaticFixedSize(node);
  const hasDynW = Object.prototype.hasOwnProperty.call(dynamicState, "width");
  const hasDynH = Object.prototype.hasOwnProperty.call(dynamicState, "height");
  let idx = 0;

  for (const [key, val] of Object.entries(dynamicState)) {
    const v = `__draki_${varPrefix}_${idx}`;
    switch (key) {
      case "width":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.w(gpui::px(${v}));`);
        break;
      case "height":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.h(gpui::px(${v}));`);
        break;
      case "min_width":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.min_w(gpui::px(${v}));`);
        break;
      case "max_width":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.max_w(gpui::px(${v}));`);
        break;
      case "min_height":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.min_h(gpui::px(${v}));`);
        break;
      case "max_height":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.max_h(gpui::px(${v}));`);
        break;
      case "opacity":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.clamp(0.0_f32, 1.0_f32);`);
        bodyStmts.push(`s = s.opacity(${v});`);
        break;
      case "radius":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.rounded(gpui::px(${v}));`);
        break;
      case "border_width":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.border(gpui::px(${v}));`);
        break;
      case "padding":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.p(gpui::px(${v}));`);
        break;
      case "spacing":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(0.0_f32);`);
        bodyStmts.push(`s = s.gap(gpui::px(${v}));`);
        break;
      case "size":
        idx++;
        preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(emitFloatValueExpr(val, ctx))}.max(1.0_f32);`);
        bodyStmts.push(`s = s.text_size(gpui::px(${v}));`);
        break;
      case "translate_x":
        idx++;
        preLets.push(`let ${v}: gpui::Pixels = gpui::px(${emitFloatValueExpr(val, ctx)});`);
        bodyStmts.push(`s = s.relative().left(${v});`);
        break;
      case "translate_y":
        idx++;
        preLets.push(`let ${v}: gpui::Pixels = gpui::px(${emitFloatValueExpr(val, ctx)});`);
        bodyStmts.push(`s = s.relative().top(${v});`);
        break;
      case "scale": {
        const canScaleW = fixedW !== undefined && !hasDynW;
        const canScaleH = fixedH !== undefined && !hasDynH;
        const rawExpr = emitFloatValueExpr(val, ctx);
        if (canScaleW || canScaleH) {
          idx++;
          preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(rawExpr)}.max(0.0_f32);`);
          if (canScaleW) bodyStmts.push(`s = s.w(gpui::px(${formatFloat(fixedW)} * ${v}));`);
          if (canScaleH) bodyStmts.push(`s = s.h(gpui::px(${formatFloat(fixedH)} * ${v}));`);
        } else {
          preLets.push(`let _ = ${rawExpr};`);
        }
        break;
      }
      case "scale_x": {
        const rawExpr = emitFloatValueExpr(val, ctx);
        if (fixedW !== undefined && !hasDynW) {
          idx++;
          preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(rawExpr)}.max(0.0_f32);`);
          bodyStmts.push(`s = s.w(gpui::px(${formatFloat(fixedW)} * ${v}));`);
        } else {
          preLets.push(`let _ = ${rawExpr};`);
        }
        break;
      }
      case "scale_y": {
        const rawExpr = emitFloatValueExpr(val, ctx);
        if (fixedH !== undefined && !hasDynH) {
          idx++;
          preLets.push(`let ${v}: f32 = ${wrapFloatReceiver(rawExpr)}.max(0.0_f32);`);
          bodyStmts.push(`s = s.h(gpui::px(${formatFloat(fixedH)} * ${v}));`);
        } else {
          preLets.push(`let _ = ${rawExpr};`);
        }
        break;
      }
      case "rotate":
        preLets.push(`let _ = ${emitFloatValueExpr(val, ctx)};`);
        break;
      case "transform": {
        if (ctx.dynamicTransformUsed) ctx.dynamicTransformUsed.value = true;
        idx++;
        const strRef = emitAsStrExpr(val, ctx);
        preLets.push(`let ${v}: (Option<f32>, Option<f32>) = __draki_parse_css_translate(${strRef});`);
        bodyStmts.push(
          `if let Some(__tx) = ${v}.0 { s = s.relative().left(gpui::px(__tx)); }`,
          `if let Some(__ty) = ${v}.1 { s = s.relative().top(gpui::px(__ty)); }`,
        );
        break;
      }
      case "bg": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        idx++;
        preLets.push(`let ${v}: Option<gpui::Hsla> = __draki_parse_hex_color(${emitAsStrExpr(val, ctx)});`);
        bodyStmts.push(`if let Some(__c) = ${v} { s = s.bg(__c); }`);
        break;
      }
      case "color": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        idx++;
        preLets.push(`let ${v}: Option<gpui::Hsla> = __draki_parse_hex_color(${emitAsStrExpr(val, ctx)});`);
        bodyStmts.push(`if let Some(__c) = ${v} { s = s.text_color(__c); }`);
        break;
      }
      case "border_color": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        idx++;
        preLets.push(`let ${v}: Option<gpui::Hsla> = __draki_parse_hex_color(${emitAsStrExpr(val, ctx)});`);
        bodyStmts.push(`if let Some(__c) = ${v} { s = s.border_color(__c); }`);
        break;
      }
      default:
        throw new StaticEvalError(
          `Unsupported dynamic inline style "${key}" on <${tag}>.`,
          { tag, prop: "hoverStyle" },
        );
    }
  }

  return { preLets, bodyStmts };
}

function resolveWindowControlAreaVariant(raw: string, tag: PrimitiveTag): string {
  switch (raw) {
    case "drag":
      return "gpui::WindowControlArea::Drag";
    case "close":
      return "gpui::WindowControlArea::Close";
    case "max":
      return "gpui::WindowControlArea::Max";
    case "min":
      return "gpui::WindowControlArea::Min";
    default:
      throw new StaticEvalError(
        `Unsupported window_control_area "${raw}" on <${tag}>.`,
        { tag, prop: "windowControlArea" },
      );
  }
}

function emitWindowControlAreaChain(node: IrNode): string {
  const explicit = readString(node.props, "window_control_area", node.tag);
  if (explicit) {
    return `.window_control_area(${resolveWindowControlAreaVariant(explicit, node.tag)})`;
  }
  if (
    (node.tag === "Container" || node.tag === "Row" || node.tag === "Column") &&
    node.attrs?.["data-window-drag"]
  ) {
    const dw = node.attrs["data-window-drag"];
    if (
      (dw.kind === "boolean" && dw.value) ||
      (dw.kind === "string" && (dw.value === "" || dw.value === "true" || dw.value === "drag"))
    ) {
      return ".window_control_area(gpui::WindowControlArea::Drag)";
    }
  }
  return "";
}

function emitMergedLightAndDarkVisuals(
  lightProps: Record<string, IrValue>,
  darkDiff: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
  allowFluentMerge: boolean,
): { lightChain: string; remainingDarkChain: string; usedDarkVar: boolean } {
  if (!allowFluentMerge || !darkDiff) {
    const lightChain = emitVisualMethods(lightProps, tag).join("");
    const remainingDarkChain = [
      ...emitVisualMethods(darkDiff, tag),
      ...emitDataTypographyMethods(darkDiff, tag),
    ].join("");
    return {
      lightChain,
      remainingDarkChain,
      usedDarkVar: remainingDarkChain.length > 0,
    };
  }

  const remainingDark: Record<string, IrValue> = { ...darkDiff };
  const methods: string[] = [];
  let usedDarkVar = false;

  const lightGrad = readGradient(lightProps, "gradient", tag);
  const darkGrad = readGradient(remainingDark, "gradient", tag);
  const lightBg = readColor(lightProps, "bg", tag);
  const darkBg = readColor(remainingDark, "bg", tag);
  if (lightGrad) {
    methods.push(`.bg(${emitGpuiGradient(lightGrad)})`);
  } else if (lightBg && darkBg && !darkGrad) {
    usedDarkVar = true;
    delete remainingDark.bg;
    methods.push(
      `.bg(if __draki_dark { ${emitGpuiColor(darkBg)} } else { ${emitGpuiColor(lightBg)} })`,
    );
  } else if (lightBg) {
    methods.push(`.bg(${emitGpuiColor(lightBg)})`);
  }

  const lightColor = readColor(lightProps, "color", tag);
  const darkColor = readColor(remainingDark, "color", tag);
  if (lightColor && darkColor) {
    usedDarkVar = true;
    delete remainingDark.color;
    methods.push(
      `.text_color(if __draki_dark { ${emitGpuiColor(darkColor)} } else { ${emitGpuiColor(lightColor)} })`,
    );
  } else if (lightColor) {
    methods.push(`.text_color(${emitGpuiColor(lightColor)})`);
  }

  const borderWidth = readNumber(lightProps, "border_width", tag);
  if (borderWidth !== undefined && borderWidth > 0) {
    methods.push(`.border(gpui::px(${formatFloat(borderWidth)}))`);
  }
  const borderLeft = readNumber(lightProps, "border_left", tag);
  if (borderLeft !== undefined && borderLeft > 0) {
    methods.push(`.border_l(gpui::px(${formatFloat(borderLeft)}))`);
  }
  const borderRight = readNumber(lightProps, "border_right", tag);
  if (borderRight !== undefined && borderRight > 0) {
    methods.push(`.border_r(gpui::px(${formatFloat(borderRight)}))`);
  }
  const borderTop = readNumber(lightProps, "border_top", tag);
  if (borderTop !== undefined && borderTop > 0) {
    methods.push(`.border_t(gpui::px(${formatFloat(borderTop)}))`);
  }
  const borderBottom = readNumber(lightProps, "border_bottom", tag);
  if (borderBottom !== undefined && borderBottom > 0) {
    methods.push(`.border_b(gpui::px(${formatFloat(borderBottom)}))`);
  }

  const lightBorderColor = readColor(lightProps, "border_color", tag);
  const darkBorderColor = readColor(remainingDark, "border_color", tag);
  if (lightBorderColor && darkBorderColor) {
    usedDarkVar = true;
    delete remainingDark.border_color;
    methods.push(
      `.border_color(if __draki_dark { ${emitGpuiColor(darkBorderColor)} } else { ${emitGpuiColor(lightBorderColor)} })`,
    );
  } else if (lightBorderColor) {
    methods.push(`.border_color(${emitGpuiColor(lightBorderColor)})`);
  }

  const radius = readRadius(lightProps, "radius", tag);
  if (radius !== undefined) methods.push(emitRadiusChain(radius));

  const lightShadow = readShadow(lightProps, "shadow", tag);
  const darkShadow = readShadow(remainingDark, "shadow", tag);
  if (lightShadow && darkShadow) {
    usedDarkVar = true;
    delete remainingDark.shadow;
    methods.push(
      `.shadow(if __draki_dark { ${emitGpuiShadow(darkShadow)} } else { ${emitGpuiShadow(lightShadow)} })`,
    );
  } else if (lightShadow) {
    methods.push(`.shadow(${emitGpuiShadow(lightShadow)})`);
  }

  const lightOpacity = readNumber(lightProps, "opacity", tag);
  const darkOpacity = readNumber(remainingDark, "opacity", tag);
  if (lightOpacity !== undefined && darkOpacity !== undefined) {
    usedDarkVar = true;
    delete remainingDark.opacity;
    methods.push(
      `.opacity(if __draki_dark { ${formatFloat(darkOpacity)} } else { ${formatFloat(lightOpacity)} })`,
    );
  } else if (lightOpacity !== undefined) {
    methods.push(`.opacity(${formatFloat(lightOpacity)})`);
  }

  const remainingDarkChain =
    Object.keys(remainingDark).length > 0
      ? [
          ...emitVisualMethods(remainingDark, tag),
          ...emitDataTypographyMethods(remainingDark, tag),
        ].join("")
      : "";
  if (remainingDarkChain.length > 0) usedDarkVar = true;

  return {
    lightChain: methods.join(""),
    remainingDarkChain,
    usedDarkVar,
  };
}

/**
 * Applies all layout, typography, visual, `dark:`, `data-[...]:`, dynamic inline `style={{ ... }}`,
 * `darkStyle={{ ... }}`, `hoverStyle={{ ... }}`, `hover:`, `active:`, and `disabled:` styles
 * to a base GPUI `Styled` element expression.
 */
export function applyGpuiStyles(
  baseExpr: string,
  node: IrNode,
  ctx: EmitViewContext,
  opts: StyleEmitOptions = {},
): string {
  const layoutChain = emitLayoutAndTextMethods(
    node.props,
    node.tag,
    opts.axisMode,
    Boolean(ctx.inAppCx),
  ).join("");
  const windowControlChain = emitWindowControlAreaChain(node);
  const darkDiff = diffDarkProps(node.props, node.dark?.props);
  const {
    lightChain: lightVisual,
    remainingDarkChain: darkVisual,
    usedDarkVar: mergedUsedDark,
  } = emitMergedLightAndDarkVisuals(
    node.props,
    darkDiff,
    node.tag,
    Boolean(ctx.darkVarInScope),
  );

  const rules = node.data_styles ?? [];
  const dataLets: string[] = [];
  const dataVars: string[] = [];
  for (let i = 0; i < rules.length; i++) {
    const v = `__draki_d${i}`;
    dataVars.push(v);
    dataLets.push(`let ${v}: bool = ${emitDataStyleCondExpr(rules[i]!, ctx)};`);
  }

  const dataStmts: string[] = [];
  let needsDarkVar = mergedUsedDark;
  for (let i = 0; i < rules.length; i++) {
    const r = rules[i]!;
    const rLight = [
      ...emitVisualMethods(r.props, node.tag),
      ...emitDataTypographyMethods(r.props, node.tag),
    ];
    const rDark = [
      ...emitVisualMethods(r.dark_props, node.tag),
      ...emitDataTypographyMethods(r.dark_props, node.tag),
    ];
    if (rLight.length > 0) {
      dataStmts.push(`if ${dataVars[i]!} { __el = __el${rLight.join("")}; }`);
    }
    if (rDark.length > 0) {
      needsDarkVar = true;
      dataStmts.push(`if ${dataVars[i]!} && __draki_dark { __el = __el${rDark.join("")}; }`);
    }
  }

  const { numericChain: dynamicNumericChain, extraStmts: dynamicExtraStmts } =
    emitDynamicInlineStyles(node.dynamic_styles, node, ctx);
  const { numericChain: darkDynNumericChain, extraStmts: darkDynExtraStmts } =
    emitDynamicInlineStyles(node.dynamic_dark_styles, node, ctx);
  if (darkDynNumericChain.length > 0 || darkDynExtraStmts.length > 0) {
    needsDarkVar = true;
  }

  const canHover = opts.hoverable ?? Boolean(opts.interactive);
  const { preLets: hoverPreLets, bodyStmts: hoverDynStmts } = canHover
    ? emitDynamicStateParts(node.dynamic_states?.hovered, node, ctx, "hov")
    : { preLets: [], bodyStmts: [] };
  const { preLets: activePreLets, bodyStmts: activeDynStmts } = opts.interactive
    ? emitDynamicStateParts(node.dynamic_states?.pressed, node, ctx, "act")
    : { preLets: [], bodyStmts: [] };

  const allowFluentMerge = Boolean(ctx.darkVarInScope);
  const hoverClosure = canHover
    ? emitInteractiveStateClosure("hovered", node, dataVars, hoverDynStmts, allowFluentMerge)
    : null;
  const activeClosure = opts.interactive
    ? emitInteractiveStateClosure("pressed", node, dataVars, activeDynStmts, allowFluentMerge)
    : null;
  if (
    (hoverClosure && hoverClosure.includes("__draki_dark")) ||
    (activeClosure && activeClosure.includes("__draki_dark"))
  ) {
    needsDarkVar = true;
  }

  const disabledLight = emitVisualMethods(node.states?.disabled, node.tag);
  const disabledDark = emitVisualMethods(node.dark?.states?.disabled, node.tag);
  const { numericChain: disabledDynNumericChain, extraStmts: disabledDynExtraStmts } =
    opts.disabledExpr
      ? emitDynamicInlineStyles(node.dynamic_states?.disabled, node, ctx)
      : { numericChain: "", extraStmts: [] };
  const hasDisabledStyles =
    Boolean(opts.disabledExpr) &&
    (disabledLight.length > 0 ||
      disabledDark.length > 0 ||
      disabledDynNumericChain.length > 0 ||
      disabledDynExtraStmts.length > 0);
  if (hasDisabledStyles && disabledDark.length > 0) {
    needsDarkVar = true;
  }

  const debugNodeUid = ctx.devtools ? node.debug?.uid : undefined;
  const gatesInteractiveOnDisabled = Boolean(
    opts.disabledExpr && (hoverClosure || activeClosure),
  );
  const hoverGuard = hoverClosure
    ? emitConditionalStateGuard("hovered", node, dataVars, hoverDynStmts)
    : null;
  const needsLocalDarkLet = needsDarkVar && !ctx.darkVarInScope;

  const staticStyleChain = `${layoutChain}${lightVisual}`;
  const styledBaseExpr = ctx.stylePool
    ? `${ctx.stylePool.wrapCandidate(baseExpr, staticStyleChain)}${windowControlChain}`
    : `${baseExpr}${staticStyleChain}${windowControlChain}`;

  // Fast path: no local dark binding, unmerged dark block, data-styles, dynamic stmt blocks,
  // conditional hover guard, pre-evaluated state lets, or disabled blocks needed.
  if (
    !needsLocalDarkLet &&
    darkVisual.length === 0 &&
    darkDynNumericChain.length === 0 &&
    darkDynExtraStmts.length === 0 &&
    hoverGuard === null &&
    dataLets.length === 0 &&
    !hasDisabledStyles &&
    !gatesInteractiveOnDisabled &&
    dynamicExtraStmts.length === 0 &&
    hoverPreLets.length === 0 &&
    activePreLets.length === 0
  ) {
    let out = `${styledBaseExpr}${dynamicNumericChain}`;
    if (hoverClosure) out += `.hover(${hoverClosure})`;
    if (activeClosure) out += `.active(${activeClosure})`;
    if (debugNodeUid !== undefined) {
      out = ctx.compactDevtools
        ? `__dt_sty(${out}, ${debugNodeUid}, devtools_active, devtools_hub)`
        : `draki_gpui_core::devtools::apply_devtools_style_uid(${out}, ${debugNodeUid}u32, devtools_active, devtools_hub)`;
    }
    return out;
  }

  const stmts: string[] = [];
  if (needsLocalDarkLet) stmts.push("let __draki_dark = theme_mode.is_dark();");
  stmts.push(...dataLets);
  stmts.push(...hoverPreLets);
  stmts.push(...activePreLets);

  const mutatesEl =
    darkVisual.length > 0 ||
    dataStmts.length > 0 ||
    dynamicNumericChain.length > 0 ||
    dynamicExtraStmts.length > 0 ||
    darkDynNumericChain.length > 0 ||
    darkDynExtraStmts.length > 0 ||
    Boolean(hoverClosure) ||
    Boolean(activeClosure) ||
    hasDisabledStyles ||
    gatesInteractiveOnDisabled ||
    Boolean(debugNodeUid !== undefined);

  if (!mutatesEl) {
    stmts.push(styledBaseExpr);
    return stmts.length === 1 ? stmts[0]! : `{\n${stmts.join("\n")}\n}`;
  }

  stmts.push(`let mut __el = ${styledBaseExpr};`);
  if (darkVisual.length > 0) {
    stmts.push(`if __draki_dark { __el = __el${darkVisual}; }`);
  }
  stmts.push(...dataStmts);
  if (dynamicNumericChain.length > 0) {
    stmts.push(`__el = __el${dynamicNumericChain};`);
  }
  stmts.push(...dynamicExtraStmts);
  if (darkDynNumericChain.length > 0 || darkDynExtraStmts.length > 0) {
    const darkDynParts: string[] = [];
    if (darkDynNumericChain.length > 0) {
      darkDynParts.push(`__el = __el${darkDynNumericChain};`);
    }
    darkDynParts.push(...darkDynExtraStmts);
    if (darkDynParts.length === 1 && darkDynParts[0]!.startsWith("if ")) {
      stmts.push(`if __draki_dark && ${darkDynParts[0]!.slice(3)}`);
    } else {
      stmts.push(`if __draki_dark {\n${darkDynParts.join("\n")}\n}`);
    }
  }
  if (hoverClosure) {
    const fullHoverGuard =
      opts.disabledExpr && hoverGuard
        ? `!(${opts.disabledExpr}) && (${hoverGuard})`
        : opts.disabledExpr
          ? `!(${opts.disabledExpr})`
          : hoverGuard;
    stmts.push(
      fullHoverGuard
        ? `if ${fullHoverGuard} { __el = __el.hover(${hoverClosure}); }`
        : `__el = __el.hover(${hoverClosure});`,
    );
  }
  if (activeClosure) {
    stmts.push(
      opts.disabledExpr
        ? `if !(${opts.disabledExpr}) { __el = __el.active(${activeClosure}); }`
        : `__el = __el.active(${activeClosure});`,
    );
  }
  if (hasDisabledStyles && opts.disabledExpr) {
    const dParts: string[] = [];
    if (disabledLight.length > 0) dParts.push(`__el = __el${disabledLight.join("")};`);
    if (disabledDark.length > 0) {
      dParts.push(`if __draki_dark { __el = __el${disabledDark.join("")}; }`);
    }
    if (disabledDynNumericChain.length > 0) {
      dParts.push(`__el = __el${disabledDynNumericChain};`);
    }
    dParts.push(...disabledDynExtraStmts);
    if (dParts.length === 1 && dParts[0]!.startsWith("if ")) {
      stmts.push(`if (${opts.disabledExpr}) && ${dParts[0]!.slice(3)}`);
    } else {
      stmts.push(`if ${opts.disabledExpr} {\n${dParts.join("\n")}\n}`);
    }
  }
  if (debugNodeUid !== undefined) {
    stmts.push(
      ctx.compactDevtools
        ? `__dt_sty_mut(&mut __el, ${debugNodeUid}, devtools_active, devtools_hub);`
        : `draki_gpui_core::devtools::apply_devtools_style_uid_in_place(&mut __el, ${debugNodeUid}u32, devtools_active, devtools_hub);`,
    );
  }
  stmts.push("__el");
  return `{\n${stmts.join("\n")}\n}`;
}
