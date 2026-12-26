import {
  StaticEvalError,
  type IrDataStyleRule,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import type { EmitViewContext } from "./emit/context.ts";
import { emitIrExpr } from "./emit/expr.ts";
import { emitBoolExpr, emitRouteTextExpr } from "./emit/messages.ts";
import {
  assertIdent,
  diffDarkProps,
  emitTuiColor,
  escapeRustString,
  loopItemExpr,
  readBool,
  readColor,
  readLength,
  readNumber,
  readPadding,
  readRadius,
  readString,
  statePathExpr,
} from "./emit/primitives.ts";

const BOLD_WEIGHTS = new Set(["semibold", "bold", "extrabold", "black"]);

export interface TuiStyleEmitOptions {
  disabledExpr?: string;
}

function pxToCellsX(px: number): number {
  return Math.min(65535, Math.max(1, Math.round(px / 8)));
}

function pxToCellsY(px: number): number {
  return Math.min(65535, Math.max(1, Math.round(px / 16)));
}

function pxToPadCells(px: number): number {
  if (px <= 0) return 0;
  if (px <= 16) return 1;
  return 2;
}

function pxToSpacingCells(px: number): number {
  if (px <= 0) return 0;
  if (px <= 16) return 1;
  return 2;
}

function emitTuiLength(
  len: Extract<IrValue, { kind: "length" }>,
  axis: "x" | "y",
): string {
  if (len.mode === "fill") return "draki_tui_core::TuiLength::Fill";
  if (len.mode === "shrink") return "draki_tui_core::TuiLength::Shrink";
  if (len.mode === "portion") {
    return `draki_tui_core::TuiLength::Portion(${Math.max(1, Math.round(len.value))}u16)`;
  }
  const cells = axis === "x" ? pxToCellsX(len.value) : pxToCellsY(len.value);
  return `draki_tui_core::TuiLength::Fixed(${cells}u16)`;
}

function emitTuiAlign(raw: string): string {
  if (raw === "center") return "draki_tui_core::TuiAlign::Center";
  if (raw === "end") return "draki_tui_core::TuiAlign::End";
  return "draki_tui_core::TuiAlign::Start";
}

function hasPositiveRadius(props: Record<string, IrValue>, tag: PrimitiveTag): boolean {
  const r = readRadius(props, "radius", tag);
  if (r === undefined) return false;
  if (typeof r === "number") return r > 0;
  return r.top_left > 0 || r.top_right > 0 || r.bottom_right > 0 || r.bottom_left > 0;
}

export function emitLayoutAndTextMethods(
  props: Record<string, IrValue>,
  tag: PrimitiveTag,
): string[] {
  const methods: string[] = [];

  const width = readLength(props, "width", tag);
  if (width) methods.push(`.width(${emitTuiLength(width, "x")})`);
  const height = readLength(props, "height", tag);
  if (height) methods.push(`.height(${emitTuiLength(height, "y")})`);

  const maxW = readNumber(props, "max_width", tag);
  if (maxW !== undefined) methods.push(`.max_width(${Math.max(10, pxToCellsX(maxW))}u16)`);
  const maxH = readNumber(props, "max_height", tag);
  if (maxH !== undefined) methods.push(`.max_height(${Math.max(3, pxToCellsY(maxH))}u16)`);

  const pad = readPadding(props, "padding", tag);
  if (pad) {
    const t = pxToPadCells(pad.top);
    const r = pxToPadCells(pad.right);
    const b = pxToPadCells(pad.bottom);
    const l = pxToPadCells(pad.left);
    if (t > 0 || r > 0 || b > 0 || l > 0) {
      methods.push(`.padding(draki_tui_core::TuiPadding::new(${t}u16, ${r}u16, ${b}u16, ${l}u16))`);
    }
  }

  const spacing = readNumber(props, "spacing", tag);
  if (spacing !== undefined) {
    const cells = pxToSpacingCells(spacing);
    if (cells > 0) methods.push(`.spacing(${cells}u16)`);
  }

  const alignX = readString(props, "align_x", tag);
  if (alignX) methods.push(`.align_x(${emitTuiAlign(alignX)})`);
  const alignY = readString(props, "align_y", tag);
  if (alignY) methods.push(`.align_y(${emitTuiAlign(alignY)})`);

  const weight = readString(props, "weight", tag);
  if (weight && BOLD_WEIGHTS.has(weight)) methods.push(".bold(true)");
  if (readString(props, "font_style", tag) === "italic") methods.push(".italic(true)");
  if (readBool(props, "underline", tag) === true) methods.push(".underline(true)");
  if (readBool(props, "strikethrough", tag) === true) methods.push(".strikethrough(true)");

  return methods;
}

export function emitVisualMethods(
  props: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
): string[] {
  if (!props) return [];
  const methods: string[] = [];

  const bg = readColor(props, "bg", tag);
  if (bg) methods.push(`.bg(${emitTuiColor(bg)})`);

  const color = readColor(props, "color", tag);
  if (color) methods.push(`.fg(${emitTuiColor(color)})`);

  const bw = readNumber(props, "border_width", tag);
  const bt = readNumber(props, "border_top", tag);
  const br = readNumber(props, "border_right", tag);
  const bb = readNumber(props, "border_bottom", tag);
  const bl = readNumber(props, "border_left", tag);
  const rounded = hasPositiveRadius(props, tag);

  if (bw !== undefined && bw > 0) {
    methods.push(
      rounded
        ? ".border(draki_tui_core::TuiBorder::Rounded)"
        : ".border(draki_tui_core::TuiBorder::Plain)",
    );
  } else if (
    (bt !== undefined && bt > 0) ||
    (br !== undefined && br > 0) ||
    (bb !== undefined && bb > 0) ||
    (bl !== undefined && bl > 0)
  ) {
    methods.push(
      `.border_sides(draki_tui_core::TuiBorderSides { top: ${Boolean(bt && bt > 0)}, right: ${Boolean(br && br > 0)}, bottom: ${Boolean(bb && bb > 0)}, left: ${Boolean(bl && bl > 0)} })`,
    );
  }

  const borderColor = readColor(props, "border_color", tag);
  if (borderColor) methods.push(`.border_color(${emitTuiColor(borderColor)})`);

  const opacity = readNumber(props, "opacity", tag);
  if (opacity !== undefined && opacity < 0.7) methods.push(".dim(true)");

  const weight = readString(props, "weight", tag);
  if (weight && BOLD_WEIGHTS.has(weight)) methods.push(".bold(true)");
  if (readString(props, "font_style", tag) === "italic") methods.push(".italic(true)");
  if (readBool(props, "underline", tag) === true) methods.push(".underline(true)");
  if (readBool(props, "strikethrough", tag) === true) methods.push(".strikethrough(true)");

  return methods;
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
      cond.kind === "theme_name"
    ) {
      return `!${emitRouteTextExpr(cond)}.is_empty()`;
    }
    return emitBoolExpr(cond, ctx, `data-${attr}`);
  }

  const rhs = escapeRustString(value);
  switch (cond.kind) {
    case "state":
      return `AsRef::<str>::as_ref(&${statePathExpr(cond.path, ctx, cond.source)}) == ${rhs}`;
    case "expr":
      return `AsRef::<str>::as_ref(&${emitIrExpr(cond.expr, ctx)}) == ${rhs}`;
    case "loop_item":
      return `AsRef::<str>::as_ref(&${loopItemExpr(cond.var_name, cond.path)}) == ${rhs}`;
    case "param":
      return `params.${assertIdent(cond.name, "route param")} == ${rhs}`;
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "theme_name":
      return `${emitRouteTextExpr(cond)} == ${rhs}`;
    default:
      throw new StaticEvalError(
        `Unsupported dynamic binding "${cond.kind}" for data-[${attr}=${value}].`,
      );
  }
}

/** Applies static, `dark:`, `data-[...]:`, and `disabled:` visual styles to a `TuiNode<AppMessage>`. */
export function applyTuiStyles(
  baseExpr: string,
  node: IrNode,
  ctx: EmitViewContext,
  opts: TuiStyleEmitOptions = {},
): string {
  const layoutChain = emitLayoutAndTextMethods(node.props, node.tag).join("");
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

  const disabledLight = emitVisualMethods(node.states?.disabled, node.tag);
  const disabledDark = emitVisualMethods(node.dark?.states?.disabled, node.tag);
  const hasDisabledStyles =
    Boolean(opts.disabledExpr) && (disabledLight.length > 0 || disabledDark.length > 0);
  if (hasDisabledStyles && disabledDark.length > 0) {
    needsDarkVar = true;
  }

  if (!needsDarkVar && dataLets.length === 0 && !hasDisabledStyles) {
    return `${baseExpr}${layoutChain}${lightVisual}`;
  }

  const stmts: string[] = [];
  if (needsDarkVar) stmts.push("let __draki_dark = theme_mode.is_dark();");
  stmts.push(...dataLets);
  stmts.push(`let mut __el = ${baseExpr}${layoutChain}${lightVisual};`);
  if (darkVisual.length > 0) {
    stmts.push(`if __draki_dark { __el = __el${darkVisual}; }`);
  }
  stmts.push(...dataStmts);
  if (hasDisabledStyles && opts.disabledExpr) {
    const dParts: string[] = [];
    if (disabledLight.length > 0) dParts.push(`__el = __el${disabledLight.join("")};`);
    if (disabledDark.length > 0) {
      dParts.push(`if __draki_dark { __el = __el${disabledDark.join("")}; }`);
    }
    stmts.push(`if ${opts.disabledExpr} { ${dParts.join(" ")} }`);
  }
  stmts.push("__el");
  return `{\n${stmts.join("\n")}\n}`;
}
