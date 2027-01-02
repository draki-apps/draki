import type { IrNode, IrValue } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import { emitAsStrExpr, emitFloatValueExpr } from "./messages.ts";
import { formatFloat } from "./primitives.ts";

export function emitDynamicFixedLength(val: IrValue, ctx: EmitViewContext): string {
  return `iced::Length::Fixed((${emitFloatValueExpr(val, ctx)}).max(0.0_f32))`;
}

export function emitDynamicPixels(val: IrValue, ctx: EmitViewContext, min = 0): string {
  return `(${emitFloatValueExpr(val, ctx)}).max(${formatFloat(min)})`;
}

export function emitDynamicOpacity(val: IrValue, ctx: EmitViewContext): string {
  return `(${emitFloatValueExpr(val, ctx, "1.0_f32")}).clamp(0.0_f32, 1.0_f32)`;
}

export function emitDynamicHexColor(val: IrValue, ctx: EmitViewContext): string {
  return `__draki_parse_hex_color(${emitAsStrExpr(val, ctx, '""', true)})`;
}

export function wrapWithPreludeLets(expr: string, lets: readonly string[]): string {
  if (lets.length === 0) return expr;
  return `{ ${lets.join(" ")} ${expr} }`;
}

/** Emits `if <cond> { ... }`, collapsing single nested `if` / `if let` into a Rust 2024 `&&` chain for clippy cleanliness. */
export function emitGuardedStmts(cond: string, stmts: readonly string[]): string {
  if (stmts.length === 0) return "";
  if (stmts.length === 1 && stmts[0]!.startsWith("if ")) {
    return `if ${cond} && ${stmts[0]!.slice(3)}`;
  }
  return `if ${cond} { ${stmts.join("\n")} }`;
}

export interface BoxDynamicStyleInfo {
  lets: string[];
  baseStmts: string[];
  hasOpacity: boolean;
  opacityVar: string;
  hasAny: boolean;
  opacityApplyStmt: (styleVar: string) => string;
}

export function emitBoxOpacityScaleStmt(
  styleVar: string,
  opacityExpr: string,
  textColorAsOption: boolean,
): string {
  return textColorAsOption
    ? `${styleVar}.background = ${styleVar}.background.map(|bg| bg.scale_alpha(${opacityExpr})); ${styleVar}.text_color = ${styleVar}.text_color.map(|tc| tc.scale_alpha(${opacityExpr})); ${styleVar}.border.color = ${styleVar}.border.color.scale_alpha(${opacityExpr});`
    : `${styleVar}.background = ${styleVar}.background.map(|bg| bg.scale_alpha(${opacityExpr})); ${styleVar}.text_color = ${styleVar}.text_color.scale_alpha(${opacityExpr}); ${styleVar}.border.color = ${styleVar}.border.color.scale_alpha(${opacityExpr});`;
}

export function emitBoxDynamicStyleInfo(
  dyn: Record<string, IrValue> | undefined,
  ctx: EmitViewContext,
  targetVar: string,
  textColorAsOption: boolean,
  prefix = "dyn",
): BoxDynamicStyleInfo {
  const lets: string[] = [];
  const baseStmts: string[] = [];
  let hasOpacity = false;
  const opacityVar = `__draki_${prefix}_opacity`;

  if (dyn) {
    if (dyn.bg) {
      const v = `__draki_${prefix}_bg`;
      lets.push(`let ${v}: Option<iced::Color> = ${emitDynamicHexColor(dyn.bg, ctx)};`);
      baseStmts.push(
        `if let Some(__c) = ${v} { ${targetVar}.background = Some(__c.into()); }`,
      );
    }
    if (dyn.color) {
      const v = `__draki_${prefix}_color`;
      lets.push(
        `let ${v}: Option<iced::Color> = ${emitDynamicHexColor(dyn.color, ctx)};`,
      );
      baseStmts.push(
        textColorAsOption
          ? `if let Some(__c) = ${v} { ${targetVar}.text_color = Some(__c); }`
          : `if let Some(__c) = ${v} { ${targetVar}.text_color = __c; }`,
      );
    }
    if (dyn.border_color) {
      const v = `__draki_${prefix}_border_color`;
      lets.push(
        `let ${v}: Option<iced::Color> = ${emitDynamicHexColor(dyn.border_color, ctx)};`,
      );
      baseStmts.push(
        `if let Some(__c) = ${v} { ${targetVar}.border.color = __c; }`,
      );
    }
    if (dyn.border_width) {
      const v = `__draki_${prefix}_border_width`;
      lets.push(
        `let ${v}: f32 = ${emitDynamicPixels(dyn.border_width, ctx, 0)};`,
      );
      baseStmts.push(`${targetVar}.border.width = ${v};`);
    }
    if (dyn.radius) {
      const v = `__draki_${prefix}_radius`;
      lets.push(`let ${v}: f32 = ${emitDynamicPixels(dyn.radius, ctx, 0)};`);
      baseStmts.push(`${targetVar}.border.radius = ${v}.into();`);
    }
    if (dyn.opacity) {
      hasOpacity = true;
      lets.push(`let ${opacityVar}: f32 = ${emitDynamicOpacity(dyn.opacity, ctx)};`);
    }
  }

  return {
    lets,
    baseStmts,
    hasOpacity,
    opacityVar,
    hasAny: lets.length > 0,
    opacityApplyStmt: (styleVar: string) =>
      emitBoxOpacityScaleStmt(styleVar, opacityVar, textColorAsOption),
  };
}

export function emitBoxOpacityCascade(
  styleVar: string,
  textColorAsOption: boolean,
  opts: {
    base?: BoxDynamicStyleInfo;
    dark?: BoxDynamicStyleInfo;
    hover?: BoxDynamicStyleInfo;
    hoverCond?: string;
  },
): string | null {
  const hasBase = Boolean(opts.base?.hasOpacity);
  const hasDark = Boolean(opts.dark?.hasOpacity);
  const hasHover = Boolean(opts.hover?.hasOpacity && opts.hoverCond);
  if (!hasBase && !hasDark && !hasHover) return null;

  const scale = (opExpr: string) =>
    emitBoxOpacityScaleStmt(styleVar, opExpr, textColorAsOption);

  if (hasHover && hasDark && hasBase) {
    return `let __draki_op = if ${opts.hoverCond} { ${opts.hover!.opacityVar} } else if is_dark { ${opts.dark!.opacityVar} } else { ${opts.base!.opacityVar} }; ${scale("__draki_op")}`;
  }
  if (hasHover && hasBase) {
    return `let __draki_op = if ${opts.hoverCond} { ${opts.hover!.opacityVar} } else { ${opts.base!.opacityVar} }; ${scale("__draki_op")}`;
  }
  if (hasDark && hasBase) {
    return `let __draki_op = if is_dark { ${opts.dark!.opacityVar} } else { ${opts.base!.opacityVar} }; ${scale("__draki_op")}`;
  }
  if (hasHover && hasDark) {
    return `if ${opts.hoverCond} { ${scale(opts.hover!.opacityVar)} } else if is_dark { ${scale(opts.dark!.opacityVar)} }`;
  }
  if (hasHover) {
    return `if ${opts.hoverCond} { ${scale(opts.hover!.opacityVar)} }`;
  }
  if (hasDark) {
    return `if is_dark { ${scale(opts.dark!.opacityVar)} }`;
  }
  return scale(opts.base!.opacityVar);
}

export function hasBoxVisualDynamicProps(dyn: Record<string, IrValue> | undefined): boolean {
  if (!dyn) return false;
  return Boolean(
    dyn.bg ||
      dyn.color ||
      dyn.border_color ||
      dyn.border_width ||
      dyn.radius ||
      dyn.opacity,
  );
}

export interface TextDynamicStyleInfo {
  colorExpr?: string;
  lets: string[];
  colorStmts: string[];
  stmts: string[];
  hasColor: boolean;
  hasOpacity: boolean;
  opacityVar: string;
  hasAny: boolean;
}

export function emitTextDynamicStyleInfo(
  dyn: Record<string, IrValue> | undefined,
  ctx: EmitViewContext,
  targetVar = "style",
  prefix = "dyn",
): TextDynamicStyleInfo {
  const lets: string[] = [];
  const colorStmts: string[] = [];
  const stmts: string[] = [];
  let colorExpr: string | undefined;
  let hasColor = false;
  let hasOpacity = false;
  const opacityVar = `__draki_${prefix}_opacity`;

  if (dyn) {
    if (dyn.color) {
      hasColor = true;
      colorExpr = emitDynamicHexColor(dyn.color, ctx);
      const v = `__draki_${prefix}_color`;
      lets.push(`let ${v}: Option<iced::Color> = ${colorExpr};`);
      const s = `if let Some(__c) = ${v} { ${targetVar}.color = Some(__c); }`;
      colorStmts.push(s);
      stmts.push(s);
    }
    if (dyn.opacity) {
      hasOpacity = true;
      lets.push(`let ${opacityVar}: f32 = ${emitDynamicOpacity(dyn.opacity, ctx)};`);
      stmts.push(
        `${targetVar}.color = Some(${targetVar}.color.unwrap_or_else(|| theme.palette().text).scale_alpha(${opacityVar}));`,
      );
    }
  }

  return {
    colorExpr,
    lets,
    colorStmts,
    stmts,
    hasColor,
    hasOpacity,
    opacityVar,
    hasAny: lets.length > 0,
  };
}

export function emitTextOpacityCascade(
  styleVar: string,
  base?: TextDynamicStyleInfo,
  dark?: TextDynamicStyleInfo,
): string | null {
  const hasBase = Boolean(base?.hasOpacity);
  const hasDark = Boolean(dark?.hasOpacity);
  if (!hasBase && !hasDark) return null;
  const scale = (opExpr: string) =>
    `${styleVar}.color = Some(${styleVar}.color.unwrap_or_else(|| theme.palette().text).scale_alpha(${opExpr}));`;
  if (hasBase && hasDark) {
    return `let __draki_op = if is_dark { ${dark!.opacityVar} } else { ${base!.opacityVar} }; ${scale("__draki_op")}`;
  }
  if (hasDark) {
    return `if is_dark { ${scale(dark!.opacityVar)} }`;
  }
  return scale(base!.opacityVar);
}

function isDynamicExprValue(val: IrValue | undefined): boolean {
  return Boolean(val && val.kind !== "number" && val.kind !== "string" && val.kind !== "boolean");
}

function emitAdaptiveTransformScalar(
  baseVal: IrValue | undefined,
  darkVal: IrValue | undefined,
  ctx: EmitViewContext,
  defaultExpr: string,
): string | null {
  if (baseVal && darkVal) {
    return `if theme_mode.is_dark() { ${emitFloatValueExpr(darkVal, ctx)} } else { ${emitFloatValueExpr(baseVal, ctx)} }`;
  }
  if (darkVal) {
    return `if theme_mode.is_dark() { ${emitFloatValueExpr(darkVal, ctx)} } else { ${defaultExpr} }`;
  }
  if (baseVal) {
    return emitFloatValueExpr(baseVal, ctx);
  }
  return null;
}

function parenthesizeIfNeeded(expr: string): string {
  return expr.startsWith("(") && expr.endsWith(")") ? expr : `(${expr})`;
}

function emitAdaptiveTransformTupleExpr(
  baseVal: IrValue | undefined,
  darkVal: IrValue | undefined,
  ctx: EmitViewContext,
): string | null {
  if (baseVal && darkVal) {
    return `__draki_parse_css_transform(if theme_mode.is_dark() { ${emitAsStrExpr(darkVal, ctx, '""', true)} } else { ${emitAsStrExpr(baseVal, ctx, '""', true)} })`;
  }
  if (darkVal) {
    return `if theme_mode.is_dark() { __draki_parse_css_transform(${emitAsStrExpr(darkVal, ctx, '""', true)}) } else { (0.0_f32, 0.0_f32, 1.0_f32, 0.0_f32) }`;
  }
  if (baseVal) {
    return `__draki_parse_css_transform(${emitAsStrExpr(baseVal, ctx, '""', true)})`;
  }
  return null;
}

/** Emits a dynamic rotation expression in radians for widgets with native `.rotation()` (`Svg`, `Image`). */
export function emitDynamicRotationRadiansExpr(
  node: IrNode,
  ctx: EmitViewContext,
): string | null {
  const dyn = node.dynamic_styles;
  const darkDyn = node.dynamic_dark_styles;
  const rotDeg = emitAdaptiveTransformScalar(dyn?.rotate, darkDyn?.rotate, ctx, "0.0_f32");
  const tfTuple = emitAdaptiveTransformTupleExpr(dyn?.transform, darkDyn?.transform, ctx);
  if (!rotDeg && !tfTuple) return null;
  const tfRot = tfTuple
    ? tfTuple.startsWith("if ")
      ? `(${tfTuple}).3`
      : `${tfTuple}.3`
    : null;
  if (rotDeg && tfRot) return `(${rotDeg} + ${tfRot}).to_radians()`;
  if (rotDeg) return `${parenthesizeIfNeeded(rotDeg)}.to_radians()`;
  return `${tfRot}.to_radians()`;
}

/** Emits a dynamic uniform scale factor expression from `scale`, `scale_x`, and `scale_y`. */
export function emitDynamicScaleFactorExpr(
  dyn: Record<string, IrValue> | undefined,
  darkDyn: Record<string, IrValue> | undefined,
  ctx: EmitViewContext,
): string | null {
  const s = emitAdaptiveTransformScalar(dyn?.scale, darkDyn?.scale, ctx, "1.0_f32");
  const sx = emitAdaptiveTransformScalar(dyn?.scale_x, darkDyn?.scale_x, ctx, "1.0_f32");
  const sy = emitAdaptiveTransformScalar(dyn?.scale_y, darkDyn?.scale_y, ctx, "1.0_f32");
  if (!s && !sx && !sy) return null;

  const terms: string[] = [];
  if (s) terms.push(`${parenthesizeIfNeeded(s)}.max(0.001_f32)`);
  if (sx && sy) {
    terms.push(
      `(${parenthesizeIfNeeded(sx)}.max(0.001_f32) * ${parenthesizeIfNeeded(sy)}.max(0.001_f32)).sqrt()`,
    );
  } else if (sx) {
    terms.push(`${parenthesizeIfNeeded(sx)}.max(0.001_f32).sqrt()`);
  } else if (sy) {
    terms.push(`${parenthesizeIfNeeded(sy)}.max(0.001_f32).sqrt()`);
  }
  return terms.join(" * ");
}

/**
 * Wraps an emitted Iced widget expression in `iced::widget::float(...)` when dynamic transform
 * styles (`scale`, `scale_x`, `scale_y`, `translate_x`, `translate_y`, `transform`) are present,
 * and safely evaluates any dynamic `rotate` / hover-transform expressions without unused-var warnings.
 */
export function wrapWithDynamicTransform(
  expr: string,
  node: IrNode,
  ctx: EmitViewContext,
): string {
  if (
    node.tag === "Slot" ||
    node.tag === "Show" ||
    node.tag === "For" ||
    node.tag === "Motion" ||
    node.tag === "Float"
  ) {
    return expr;
  }

  const dyn = node.dynamic_styles;
  const darkDyn = node.dynamic_dark_styles;
  const hoverDyn = node.dynamic_states?.hovered;

  const tfTuple = emitAdaptiveTransformTupleExpr(dyn?.transform, darkDyn?.transform, ctx);
  const txExpr = emitAdaptiveTransformScalar(dyn?.translate_x, darkDyn?.translate_x, ctx, "0.0_f32");
  const tyExpr = emitAdaptiveTransformScalar(dyn?.translate_y, darkDyn?.translate_y, ctx, "0.0_f32");
  // `Image` already handles `scale`/`scale_x`/`scale_y` natively via `.scale(...)`.
  const scaleFactor =
    node.tag === "Image" ? null : emitDynamicScaleFactorExpr(dyn, darkDyn, ctx);

  const lets: string[] = [];
  const hasTf = tfTuple !== null;
  if (hasTf) {
    lets.push(
      `let (__draki_tf_tx, __draki_tf_ty, __draki_tf_scale, _) = ${tfTuple};`,
    );
  }

  const needsScale = scaleFactor !== null || hasTf;
  const needsTranslate = txExpr !== null || tyExpr !== null || hasTf;

  if (needsScale) {
    const combinedScale =
      scaleFactor && hasTf
        ? `(${scaleFactor} * __draki_tf_scale).max(0.001_f32)`
        : scaleFactor
          ? scaleFactor
          : "__draki_tf_scale.max(0.001_f32)";
    lets.push(`let __draki_dyn_scale: f32 = ${combinedScale};`);
  }

  if (needsTranslate) {
    const combinedTx =
      txExpr && hasTf
        ? `${parenthesizeIfNeeded(txExpr)} + __draki_tf_tx`
        : txExpr
          ? txExpr
          : hasTf
            ? "__draki_tf_tx"
            : "0.0_f32";
    const combinedTy =
      tyExpr && hasTf
        ? `${parenthesizeIfNeeded(tyExpr)} + __draki_tf_ty`
        : tyExpr
          ? tyExpr
          : hasTf
            ? "__draki_tf_ty"
            : "0.0_f32";
    lets.push(`let __draki_dyn_tx: f32 = ${combinedTx};`);
    lets.push(`let __draki_dyn_ty: f32 = ${combinedTy};`);
  }

  // `Svg` and `Image` natively apply `rotate`; on other widgets evaluate dynamic `rotate`
  // expressions cleanly without unused-variable warnings.
  if (node.tag !== "Svg" && node.tag !== "Image") {
    if (isDynamicExprValue(dyn?.rotate) || isDynamicExprValue(darkDyn?.rotate)) {
      const rotExpr = emitAdaptiveTransformScalar(dyn?.rotate, darkDyn?.rotate, ctx, "0.0_f32");
      if (rotExpr) lets.push(`let _ = ${rotExpr};`);
    }
  }

  // Evaluate any dynamic hover transform bindings so loop variables stay used cleanly.
  if (hoverDyn) {
    for (const key of ["scale", "scale_x", "scale_y", "rotate", "translate_x", "translate_y"] as const) {
      if (isDynamicExprValue(hoverDyn[key])) {
        lets.push(`let _ = ${emitFloatValueExpr(hoverDyn[key], ctx)};`);
      }
    }
    if (isDynamicExprValue(hoverDyn.transform)) {
      lets.push(`let _ = __draki_parse_css_transform(${emitAsStrExpr(hoverDyn.transform, ctx, '""', true)});`);
    }
  }

  if (!needsScale && !needsTranslate) {
    return wrapWithPreludeLets(expr, lets);
  }

  let wrapped = `iced::widget::float(${expr})`;
  if (needsScale) wrapped += ".scale(__draki_dyn_scale)";
  if (needsTranslate) {
    wrapped += ".translate(move |_, _| iced::Vector::new(__draki_dyn_tx, __draki_dyn_ty))";
  }
  return wrapWithPreludeLets(wrapped, lets);
}
