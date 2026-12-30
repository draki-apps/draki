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
    return `.flex_grow(${formatFloat(len.value)}).flex_basis(gpui::px(0.0_f32))`;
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

  const maxW = readNumber(props, "max_width", tag);
  if (maxW !== undefined) methods.push(`.max_w(gpui::px(${formatFloat(maxW)}))`);
  const maxH = readNumber(props, "max_height", tag);
  if (maxH !== undefined) methods.push(`.max_h(gpui::px(${formatFloat(maxH)}))`);

  const pad = readPadding(props, "padding", tag);
  if (pad) methods.push(emitPaddingChain(pad));

  const spacing = readNumber(props, "spacing", tag);
  if (spacing !== undefined) methods.push(`.gap(gpui::px(${formatFloat(spacing)}))`);

  if (readBool(props, "clip", tag)) methods.push(".overflow_hidden()");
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
  if (wrapping === "none") methods.push(".whitespace_nowrap()");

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
): string | null {
  const lightState = node.states?.[stateKey];
  const darkState = node.dark?.states?.[stateKey];
  const lightMethods = emitVisualMethods(lightState, node.tag);
  const darkMethods = emitVisualMethods(darkState, node.tag);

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

  if (lightMethods.length === 0 && darkMethods.length === 0 && dataRuleStmts.length === 0) {
    return null;
  }

  const body: string[] = [];
  if (lightMethods.length > 0) body.push(`s = s${lightMethods.join("")};`);
  if (darkMethods.length > 0) body.push(`if __draki_dark { s = s${darkMethods.join("")}; }`);
  body.push(...dataRuleStmts);

  return `move |mut s| {\n${body.join("\n")}\ns\n}`;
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

function wrapFloatReceiver(expr: string): string {
  return expr.includes(" ") || expr.startsWith("-") ? `(${expr})` : expr;
}

function emitDynamicInlineStyles(
  dynamicStyles: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
  ctx: EmitViewContext,
): { numericChain: string; colorStmts: string[] } {
  if (!dynamicStyles) return { numericChain: "", colorStmts: [] };
  const numericMethods: string[] = [];
  const colorStmts: string[] = [];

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
      case "bg": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        const strRef = emitAsStrExpr(val, ctx);
        colorStmts.push(`if let Some(__c) = __draki_parse_hex_color(${strRef}) { __el = __el.bg(__c); }`);
        break;
      }
      case "color": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        const strRef = emitAsStrExpr(val, ctx);
        colorStmts.push(`if let Some(__c) = __draki_parse_hex_color(${strRef}) { __el = __el.text_color(__c); }`);
        break;
      }
      case "border_color": {
        if (ctx.dynamicColorUsed) ctx.dynamicColorUsed.value = true;
        const strRef = emitAsStrExpr(val, ctx);
        colorStmts.push(`if let Some(__c) = __draki_parse_hex_color(${strRef}) { __el = __el.border_color(__c); }`);
        break;
      }
      default:
        throw new StaticEvalError(
          `Unsupported dynamic inline style "${key}" on <${tag}>.`,
          { tag, prop: "style" },
        );
    }
  }

  return { numericChain: numericMethods.join(""), colorStmts };
}

/**
 * Applies all layout, typography, visual, `dark:`, `data-[...]:`, dynamic inline `style={{ ... }}`,
 * `hover:`, `active:`, and `disabled:` styles to a base GPUI `Styled` element expression.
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
  const lightVisual = emitVisualMethods(node.props, node.tag).join("");
  const darkDiff = diffDarkProps(node.props, node.dark?.props);
  const darkVisual = emitVisualMethods(darkDiff, node.tag).join("");

  const rules = node.data_styles ?? [];
  const dataLets: string[] = [];
  const dataVars: string[] = [];
  for (let i = 0; i < rules.length; i++) {
    const v = `__draki_d${i}`;
    dataVars.push(v);
    dataLets.push(`let ${v}: bool = ${emitDataStyleCondExpr(rules[i]!, ctx)};`);
  }

  const dataStmts: string[] = [];
  let needsDarkVar = darkVisual.length > 0;
  for (let i = 0; i < rules.length; i++) {
    const r = rules[i]!;
    const rLight = emitVisualMethods(r.props, node.tag);
    const rDark = emitVisualMethods(r.dark_props, node.tag);
    if (rLight.length > 0) {
      dataStmts.push(`if ${dataVars[i]!} { __el = __el${rLight.join("")}; }`);
    }
    if (rDark.length > 0) {
      needsDarkVar = true;
      dataStmts.push(`if ${dataVars[i]!} && __draki_dark { __el = __el${rDark.join("")}; }`);
    }
  }

  const { numericChain: dynamicNumericChain, colorStmts: dynamicColorStmts } =
    emitDynamicInlineStyles(node.dynamic_styles, node.tag, ctx);

  let hoverClosure: string | null = null;
  let activeClosure: string | null = null;
  if (opts.interactive) {
    hoverClosure = emitInteractiveStateClosure("hovered", node, dataVars);
    activeClosure = emitInteractiveStateClosure("pressed", node, dataVars);
    if (
      (hoverClosure && hoverClosure.includes("__draki_dark")) ||
      (activeClosure && activeClosure.includes("__draki_dark"))
    ) {
      needsDarkVar = true;
    }
  }

  const disabledLight = emitVisualMethods(node.states?.disabled, node.tag);
  const disabledDark = emitVisualMethods(node.dark?.states?.disabled, node.tag);
  const hasDisabledStyles =
    Boolean(opts.disabledExpr) && (disabledLight.length > 0 || disabledDark.length > 0);
  if (hasDisabledStyles && disabledDark.length > 0) {
    needsDarkVar = true;
  }

  const debugNodeId = ctx.devtools ? node.debug?.id : undefined;

  // Fast path: no dynamic dark, data-styles, dynamic color, or disabled blocks needed.
  if (
    !needsDarkVar &&
    dataLets.length === 0 &&
    !hasDisabledStyles &&
    dynamicColorStmts.length === 0
  ) {
    let out = `${baseExpr}${layoutChain}${lightVisual}${dynamicNumericChain}`;
    if (hoverClosure) out += `.hover(${hoverClosure})`;
    if (activeClosure) out += `.active(${activeClosure})`;
    if (debugNodeId) {
      out = `draki_gpui_core::devtools::apply_devtools_style(${out}, ${escapeRustString(debugNodeId)}, devtools_hub)`;
    }
    return out;
  }

  const stmts: string[] = [];
  if (needsDarkVar) stmts.push("let __draki_dark = theme_mode.is_dark();");
  stmts.push(...dataLets);
  stmts.push(`let mut __el = ${baseExpr}${layoutChain}${lightVisual};`);
  if (darkVisual.length > 0) {
    stmts.push(`if __draki_dark { __el = __el${darkVisual}; }`);
  }
  stmts.push(...dataStmts);
  if (dynamicNumericChain.length > 0) {
    stmts.push(`__el = __el${dynamicNumericChain};`);
  }
  stmts.push(...dynamicColorStmts);
  if (hoverClosure) {
    stmts.push(`__el = __el.hover(${hoverClosure});`);
  }
  if (activeClosure) {
    stmts.push(`__el = __el.active(${activeClosure});`);
  }
  if (hasDisabledStyles && opts.disabledExpr) {
    const dParts: string[] = [];
    if (disabledLight.length > 0) dParts.push(`__el = __el${disabledLight.join("")};`);
    if (disabledDark.length > 0) {
      dParts.push(`if __draki_dark { __el = __el${disabledDark.join("")}; }`);
    }
    stmts.push(`if ${opts.disabledExpr} { ${dParts.join(" ")} }`);
  }
  if (debugNodeId) {
    stmts.push(
      `__el = draki_gpui_core::devtools::apply_devtools_style(__el, ${escapeRustString(debugNodeId)}, devtools_hub);`,
    );
  }
  stmts.push("__el");
  return `{\n${stmts.join("\n")}\n}`;
}
