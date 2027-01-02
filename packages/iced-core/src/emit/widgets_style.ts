import type { IrNode, IrValue, PrimitiveTag } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import { emitDataStyleConds } from "./data_style.ts";
import { emitDynamicHexColor, emitDynamicPixels, emitGuardedStmts } from "./dynamic_style.ts";
import {
  diffDarkProps,
  emitBackgroundExpr,
  emitBorder,
  emitColor,
  emitRadius,
  formatFloat,
  readColor,
  readGradient,
  readNumber,
  readRadius,
} from "./primitives.ts";

export interface AdaptiveStyleEmission {
  suffix: string;
  lets: string[];
}

interface DynamicAdaptiveStyleSpec {
  bgStmt?: (colorVar: string) => string;
  colorStmt?: (colorVar: string) => string;
  borderColorStmt?: (colorVar: string) => string;
  borderWidthStmt?: (pxVar: string) => string;
  radiusStmt?: (pxVar: string) => string;
  opacityStmt?: (opExpr: string) => string;
}

function collectDynamicAdaptiveLines(
  dyn: Record<string, IrValue> | undefined,
  ctx: EmitViewContext,
  spec: DynamicAdaptiveStyleSpec,
  prefix: string,
  lets: string[],
): string[] {
  if (!dyn) return [];
  const lines: string[] = [];
  if (dyn.bg && spec.bgStmt) {
    const v = `__draki_${prefix}_bg`;
    lets.push(`let ${v}: Option<iced::Color> = ${emitDynamicHexColor(dyn.bg, ctx)};`);
    lines.push(`if let Some(__c) = ${v} { ${spec.bgStmt("__c")} }`);
  }
  if (dyn.color && spec.colorStmt) {
    const v = `__draki_${prefix}_color`;
    lets.push(`let ${v}: Option<iced::Color> = ${emitDynamicHexColor(dyn.color, ctx)};`);
    lines.push(`if let Some(__c) = ${v} { ${spec.colorStmt("__c")} }`);
  }
  if (dyn.border_color && spec.borderColorStmt) {
    const v = `__draki_${prefix}_border_color`;
    lets.push(`let ${v}: Option<iced::Color> = ${emitDynamicHexColor(dyn.border_color, ctx)};`);
    lines.push(`if let Some(__c) = ${v} { ${spec.borderColorStmt("__c")} }`);
  }
  if (dyn.border_width && spec.borderWidthStmt) {
    const v = `__draki_${prefix}_border_width`;
    lets.push(`let ${v}: f32 = ${emitDynamicPixels(dyn.border_width, ctx, 0)};`);
    lines.push(spec.borderWidthStmt(v));
  }
  if (dyn.radius && spec.radiusStmt) {
    const v = `__draki_${prefix}_radius`;
    lets.push(`let ${v}: f32 = ${emitDynamicPixels(dyn.radius, ctx, 0)};`);
    lines.push(spec.radiusStmt(v));
  }
  return lines;
}

function buildAdaptiveStyleClosure(
  node: IrNode,
  defaultCall: string,
  hasStatusParam: boolean,
  emitMutLines: (props: Record<string, IrValue>, tag: PrimitiveTag) => string[],
  ctx?: EmitViewContext,
  dynSpec?: DynamicAdaptiveStyleSpec,
  hoverMatchExpr?: string,
  internKind?: "INP",
): AdaptiveStyleEmission {
  const lightLines = emitMutLines(node.props, node.tag);
  const darkDiff = diffDarkProps(node.props, node.dark?.props);
  const darkLines = darkDiff ? emitMutLines(darkDiff, node.tag) : [];
  const staticHoverLines =
    hasStatusParam && hoverMatchExpr && node.states?.hovered
      ? emitMutLines(node.states.hovered, node.tag)
      : [];

  const lets: string[] = [];
  const dataRules = ctx ? (node.data_styles ?? []) : [];
  const dataConds = ctx && dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const usedDataIndices = new Set<number>();
  const dataLightStmts: string[] = [];
  const dataDarkStmts: string[] = [];
  const dataHoverStmts: string[] = [];

  const emitLinesWithOpacity = (
    props: Record<string, IrValue> | undefined,
  ): string[] => {
    if (!props) return [];
    const lines = emitMutLines(props, node.tag);
    const op = readNumber(props, "opacity", node.tag);
    if (op !== undefined && dynSpec?.opacityStmt) {
      lines.push(dynSpec.opacityStmt(formatFloat(op)));
    }
    return lines;
  };

  if (dataConds) {
    for (let i = 0; i < dataRules.length; i++) {
      const rule = dataRules[i]!;
      const varName = dataConds.vars[i]!;
      const rLight = emitLinesWithOpacity(rule.props);
      const rDark = emitLinesWithOpacity(rule.dark_props);
      if (rLight.length > 0) {
        usedDataIndices.add(i);
        dataLightStmts.push(`if ${varName} { ${rLight.join(" ")} }`);
      }
      if (rDark.length > 0) {
        usedDataIndices.add(i);
        dataDarkStmts.push(`if ${varName} { ${rDark.join(" ")} }`);
      }
      if (hasStatusParam && hoverMatchExpr) {
        const rHov = emitLinesWithOpacity(rule.states?.hovered);
        const rDarkHov = emitLinesWithOpacity(rule.dark_states?.hovered);
        if (rHov.length > 0) {
          usedDataIndices.add(i);
          dataHoverStmts.push(`if ${varName} { ${rHov.join(" ")} }`);
        }
        if (rDarkHov.length > 0) {
          usedDataIndices.add(i);
          dataHoverStmts.push(`if ${varName} && theme.extended_palette().is_dark { ${rDarkHov.join(" ")} }`);
        }
      }
    }
    lets.push(...dataConds.lets.filter((_, idx) => usedDataIndices.has(idx)));
  }

  const dynLines =
    ctx && dynSpec
      ? collectDynamicAdaptiveLines(node.dynamic_styles, ctx, dynSpec, "dyn", lets)
      : [];
  const dynDarkLines =
    ctx && dynSpec
      ? collectDynamicAdaptiveLines(node.dynamic_dark_styles, ctx, dynSpec, "dyn_dark", lets)
      : [];
  const dynHoverLines =
    ctx && dynSpec && hasStatusParam && hoverMatchExpr
      ? collectDynamicAdaptiveLines(
          node.dynamic_states?.hovered,
          ctx,
          dynSpec,
          "dyn_hover",
          lets,
        )
      : [];

  const allDarkLines = [...darkLines, ...dataDarkStmts, ...dynDarkLines];
  const allHoverLines = [...staticHoverLines, ...dataHoverStmts, ...dynHoverLines];

  if (
    lightLines.length === 0 &&
    dataLightStmts.length === 0 &&
    allDarkLines.length === 0 &&
    dynLines.length === 0 &&
    allHoverLines.length === 0
  ) {
    return { suffix: "", lets: [] };
  }

  const params = hasStatusParam ? "theme: &iced::Theme, status" : "theme: &iced::Theme";
  const bodyParts = [
    `let mut style = ${defaultCall};`,
    ...lightLines,
    ...dataLightStmts,
    ...dynLines,
  ];
  if (allDarkLines.length > 0) {
    bodyParts.push(emitGuardedStmts("theme.extended_palette().is_dark", allDarkLines));
  }
  if (allHoverLines.length > 0 && hoverMatchExpr) {
    bodyParts.push(emitGuardedStmts(hoverMatchExpr, allHoverLines));
  }
  bodyParts.push("style");
  const bodyStr = bodyParts.join(" ");
  const movePrefix = lets.length > 0 ? "move " : "";
  const inlineClosure = `${movePrefix}|${params}| { ${bodyStr} }`;
  const styleArg =
    lets.length === 0 && internKind === "INP" && ctx?.stylePool
      ? ctx.stylePool.internInputStyle(inlineClosure, bodyStr, true, hasStatusParam)
      : inlineClosure;
  return {
    suffix: `.style(${styleArg})`,
    lets,
  };
}

export function emitInputStyle(node: IrNode, ctx?: EmitViewContext): AdaptiveStyleEmission {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::text_input::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.value = ${emitColor(color)};`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(`style.border = ${emitBorder(borderColor, borderWidth, radius, "style.border")};`);
      }
      return lines;
    },
    ctx,
    {
      bgStmt: (c) => `style.background = ${c}.into();`,
      colorStmt: (c) => `style.value = ${c};`,
      borderColorStmt: (c) => `style.border.color = ${c};`,
      borderWidthStmt: (w) => `style.border.width = ${w};`,
      radiusStmt: (r) => `style.border.radius = ${r}.into();`,
      opacityStmt: (op) => `{ let __op = ${op}; style.value = style.value.scale_alpha(__op); style.border.color = style.border.color.scale_alpha(__op); }`,
    },
    "matches!(status, iced::widget::text_input::Status::Hovered | iced::widget::text_input::Status::Focused { is_hovered: true })",
    "INP",
  );
}

export function emitCheckboxStyle(node: IrNode, ctx?: EmitViewContext): AdaptiveStyleEmission {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::checkbox::primary(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.text_color = Some(${emitColor(color)});`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(`style.border = ${emitBorder(borderColor, borderWidth, radius, "style.border")};`);
      }
      return lines;
    },
    ctx,
    {
      bgStmt: (c) => `style.background = ${c}.into();`,
      colorStmt: (c) => `style.text_color = Some(${c});`,
      borderColorStmt: (c) => `style.border.color = ${c};`,
      borderWidthStmt: (w) => `style.border.width = ${w};`,
      radiusStmt: (r) => `style.border.radius = ${r}.into();`,
      opacityStmt: (op) => `{ let __op = ${op}; style.text_color = style.text_color.map(|c| c.scale_alpha(__op)); style.border.color = style.border.color.scale_alpha(__op); }`,
    },
    "matches!(status, iced::widget::checkbox::Status::Hovered { .. })",
  );
}

export function emitSwitchStyle(node: IrNode, ctx?: EmitViewContext): AdaptiveStyleEmission {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::toggler::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.text_color = Some(${emitColor(color)});`);
      const borderColor = readColor(props, "border_color", tag);
      if (borderColor) lines.push(`style.background_border_color = ${emitColor(borderColor)};`);
      const borderWidth = readNumber(props, "border_width", tag);
      if (borderWidth !== undefined) lines.push(`style.background_border_width = ${formatFloat(borderWidth)};`);
      const radius = readRadius(props, "radius", tag);
      if (radius !== undefined) lines.push(`style.border_radius = Some(${emitRadius(radius)});`);
      return lines;
    },
    ctx,
    {
      bgStmt: (c) => `style.background = ${c}.into();`,
      colorStmt: (c) => `style.text_color = Some(${c});`,
      borderColorStmt: (c) => `style.background_border_color = ${c};`,
      borderWidthStmt: (w) => `style.background_border_width = ${w};`,
      radiusStmt: (r) => `style.border_radius = Some(${r}.into());`,
      opacityStmt: (op) => `{ let __op = ${op}; style.text_color = style.text_color.map(|c| c.scale_alpha(__op)); style.background_border_color = style.background_border_color.scale_alpha(__op); }`,
    },
    "matches!(status, iced::widget::toggler::Status::Hovered { .. })",
  );
}

export function emitSliderStyle(node: IrNode, ctx?: EmitViewContext): AdaptiveStyleEmission {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::slider::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.rail.backgrounds.1 = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.rail.backgrounds.0 = ${emitColor(color)}.into();`);
      const borderColor = readColor(props, "border_color", tag);
      if (borderColor) lines.push(`style.handle.border_color = ${emitColor(borderColor)};`);
      const borderWidth = readNumber(props, "border_width", tag);
      if (borderWidth !== undefined) lines.push(`style.handle.border_width = ${formatFloat(borderWidth)};`);
      return lines;
    },
    ctx,
    {
      bgStmt: (c) => `style.rail.backgrounds.1 = ${c}.into();`,
      colorStmt: (c) => `style.rail.backgrounds.0 = ${c}.into();`,
      borderColorStmt: (c) => `style.handle.border_color = ${c};`,
      borderWidthStmt: (w) => `style.handle.border_width = ${w};`,
      opacityStmt: (op) => `{ let __op = ${op}; style.handle.border_color = style.handle.border_color.scale_alpha(__op); }`,
    },
    "matches!(status, iced::widget::slider::Status::Hovered)",
  );
}

export function emitProgressStyle(node: IrNode, ctx?: EmitViewContext): AdaptiveStyleEmission {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::progress_bar::primary(theme)",
    false,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const barExpr = emitBackgroundExpr(
        readColor(props, "color", tag),
        readGradient(props, "gradient", tag),
      );
      if (barExpr) lines.push(`style.bar = ${barExpr};`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(`style.border = ${emitBorder(borderColor, borderWidth, radius, "style.border")};`);
      }
      return lines;
    },
    ctx,
    {
      bgStmt: (c) => `style.background = ${c}.into();`,
      colorStmt: (c) => `style.bar = ${c}.into();`,
      borderColorStmt: (c) => `style.border.color = ${c};`,
      borderWidthStmt: (w) => `style.border.width = ${w};`,
      radiusStmt: (r) => `style.border.radius = ${r}.into();`,
      opacityStmt: (op) => `{ let __op = ${op}; style.border.color = style.border.color.scale_alpha(__op); }`,
    },
  );
}

export function emitScrollAreaStyle(node: IrNode, ctx?: EmitViewContext): AdaptiveStyleEmission {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::scrollable::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.container.background = Some(${emitColor(bg)}.into());`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(
          `style.container.border = ${emitBorder(borderColor, borderWidth, radius, "style.container.border")};`,
        );
      }
      return lines;
    },
    ctx,
    {
      bgStmt: (c) => `style.container.background = Some(${c}.into());`,
      borderColorStmt: (c) => `style.container.border.color = ${c};`,
      borderWidthStmt: (w) => `style.container.border.width = ${w};`,
      radiusStmt: (r) => `style.container.border.radius = ${r}.into();`,
      opacityStmt: (op) => `{ let __op = ${op}; style.container.border.color = style.container.border.color.scale_alpha(__op); }`,
    },
    "matches!(status, iced::widget::scrollable::Status::Hovered { .. })",
  );
}

export function emitSelectStyle(node: IrNode, ctx?: EmitViewContext): AdaptiveStyleEmission {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::pick_list::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.text_color = ${emitColor(color)};`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(`style.border = ${emitBorder(borderColor, borderWidth, radius, "style.border")};`);
      }
      return lines;
    },
    ctx,
    {
      bgStmt: (c) => `style.background = ${c}.into();`,
      colorStmt: (c) => `style.text_color = ${c};`,
      borderColorStmt: (c) => `style.border.color = ${c};`,
      borderWidthStmt: (w) => `style.border.width = ${w};`,
      radiusStmt: (r) => `style.border.radius = ${r}.into();`,
      opacityStmt: (op) => `{ let __op = ${op}; style.text_color = style.text_color.scale_alpha(__op); style.border.color = style.border.color.scale_alpha(__op); }`,
    },
    "matches!(status, iced::widget::pick_list::Status::Hovered)",
  );
}

export function emitRadioStyle(node: IrNode, ctx?: EmitViewContext): AdaptiveStyleEmission {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::radio::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) {
        lines.push(`style.text_color = Some(${emitColor(color)});`);
        lines.push(`style.dot_color = ${emitColor(color)};`);
      }
      const borderColor = readColor(props, "border_color", tag);
      if (borderColor) lines.push(`style.border_color = ${emitColor(borderColor)};`);
      const borderWidth = readNumber(props, "border_width", tag);
      if (borderWidth !== undefined) lines.push(`style.border_width = ${formatFloat(borderWidth)};`);
      return lines;
    },
    ctx,
    {
      bgStmt: (c) => `style.background = ${c}.into();`,
      colorStmt: (c) => `{ style.text_color = Some(${c}); style.dot_color = ${c}; }`,
      borderColorStmt: (c) => `style.border_color = ${c};`,
      borderWidthStmt: (w) => `style.border_width = ${w};`,
      opacityStmt: (op) => `{ let __op = ${op}; style.text_color = style.text_color.map(|c| c.scale_alpha(__op)); style.dot_color = style.dot_color.scale_alpha(__op); style.border_color = style.border_color.scale_alpha(__op); }`,
    },
    "matches!(status, iced::widget::radio::Status::Hovered { .. })",
  );
}
