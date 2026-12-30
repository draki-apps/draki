import type { IrValue } from "@draki/core";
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

export interface BoxDynamicStyleInfo {
  lets: string[];
  baseStmts: string[];
  hasOpacity: boolean;
  hasAny: boolean;
  opacityApplyStmt: (styleVar: string) => string;
}

export function emitBoxDynamicStyleInfo(
  dyn: Record<string, IrValue> | undefined,
  ctx: EmitViewContext,
  targetVar: string,
  textColorAsOption: boolean,
): BoxDynamicStyleInfo {
  const lets: string[] = [];
  const baseStmts: string[] = [];
  let hasOpacity = false;

  if (dyn) {
    if (dyn.bg) {
      lets.push(`let __draki_dyn_bg: Option<iced::Color> = ${emitDynamicHexColor(dyn.bg, ctx)};`);
      baseStmts.push(
        `if let Some(__c) = __draki_dyn_bg { ${targetVar}.background = Some(__c.into()); }`,
      );
    }
    if (dyn.color) {
      lets.push(
        `let __draki_dyn_color: Option<iced::Color> = ${emitDynamicHexColor(dyn.color, ctx)};`,
      );
      baseStmts.push(
        textColorAsOption
          ? `if let Some(__c) = __draki_dyn_color { ${targetVar}.text_color = Some(__c); }`
          : `if let Some(__c) = __draki_dyn_color { ${targetVar}.text_color = __c; }`,
      );
    }
    if (dyn.border_color) {
      lets.push(
        `let __draki_dyn_border_color: Option<iced::Color> = ${emitDynamicHexColor(dyn.border_color, ctx)};`,
      );
      baseStmts.push(
        `if let Some(__c) = __draki_dyn_border_color { ${targetVar}.border.color = __c; }`,
      );
    }
    if (dyn.border_width) {
      lets.push(
        `let __draki_dyn_border_width: f32 = ${emitDynamicPixels(dyn.border_width, ctx, 0)};`,
      );
      baseStmts.push(`${targetVar}.border.width = __draki_dyn_border_width;`);
    }
    if (dyn.radius) {
      lets.push(`let __draki_dyn_radius: f32 = ${emitDynamicPixels(dyn.radius, ctx, 0)};`);
      baseStmts.push(`${targetVar}.border.radius = __draki_dyn_radius.into();`);
    }
    if (dyn.opacity) {
      hasOpacity = true;
      lets.push(`let __draki_dyn_opacity: f32 = ${emitDynamicOpacity(dyn.opacity, ctx)};`);
    }
  }

  return {
    lets,
    baseStmts,
    hasOpacity,
    hasAny: lets.length > 0,
    opacityApplyStmt: (styleVar: string) =>
      textColorAsOption
        ? `${styleVar}.background = ${styleVar}.background.map(|bg| bg.scale_alpha(__draki_dyn_opacity)); ${styleVar}.text_color = ${styleVar}.text_color.map(|tc| tc.scale_alpha(__draki_dyn_opacity)); ${styleVar}.border.color = ${styleVar}.border.color.scale_alpha(__draki_dyn_opacity);`
        : `${styleVar}.background = ${styleVar}.background.map(|bg| bg.scale_alpha(__draki_dyn_opacity)); ${styleVar}.text_color = ${styleVar}.text_color.scale_alpha(__draki_dyn_opacity); ${styleVar}.border.color = ${styleVar}.border.color.scale_alpha(__draki_dyn_opacity);`,
  };
}

export interface TextDynamicStyleInfo {
  colorExpr?: string;
  lets: string[];
  stmts: string[];
  hasColor: boolean;
  hasOpacity: boolean;
  hasAny: boolean;
}

export function emitTextDynamicStyleInfo(
  dyn: Record<string, IrValue> | undefined,
  ctx: EmitViewContext,
  targetVar = "style",
): TextDynamicStyleInfo {
  const lets: string[] = [];
  const stmts: string[] = [];
  let colorExpr: string | undefined;
  let hasColor = false;
  let hasOpacity = false;

  if (dyn) {
    if (dyn.color) {
      hasColor = true;
      colorExpr = emitDynamicHexColor(dyn.color, ctx);
      lets.push(`let __draki_dyn_color: Option<iced::Color> = ${colorExpr};`);
      stmts.push(`if let Some(__c) = __draki_dyn_color { ${targetVar}.color = Some(__c); }`);
    }
    if (dyn.opacity) {
      hasOpacity = true;
      lets.push(`let __draki_dyn_opacity: f32 = ${emitDynamicOpacity(dyn.opacity, ctx)};`);
      stmts.push(
        `${targetVar}.color = Some(${targetVar}.color.unwrap_or_else(|| theme.palette().text).scale_alpha(__draki_dyn_opacity));`,
      );
    }
  }

  return {
    colorExpr,
    lets,
    stmts,
    hasColor,
    hasOpacity,
    hasAny: lets.length > 0,
  };
}
