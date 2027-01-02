import type { IrNode, IrValue } from "@draki/core";
import {
  hasColorTransition,
  isPulseAnimated,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import {
  emitButtonDataStyleMutations,
  emitButtonStateDataMutations,
  emitContainerDataStyleMutations,
  emitBranchedStyle,
  emitDataStyleConds,
  splitSingleRuleDataStmts,
} from "./data_style.ts";
import {
  emitBoxDynamicStyleInfo,
  emitBoxOpacityCascade,
  emitDynamicFixedLength,
  emitDynamicPixels,
  emitGuardedStmts,
  hasBoxVisualDynamicProps,
  wrapWithPreludeLets,
} from "./dynamic_style.ts";
import {
  diffDarkProps,
  emitBackgroundExpr,
  emitBorder,
  emitColor,
  emitHorizontalAlign,
  emitLength,
  emitPadding,
  emitRadius,
  emitShadow,
  emitVerticalAlign,
  formatFloat,
  readBool,
  readColor,
  readGradient,
  readLength,
  readNumber,
  readPadding,
  readRadius,
  readShadow,
  readString,
  resolveCrossAxisLengths,
  wrapIcedCrossAxisFraction,
} from "./primitives.ts";
import { emitSingleOrColumnChildren } from "./widgets_basic.ts";

function emitContainerStyleStruct(
  props: Record<string, IrValue>,
  fallback: string,
  borderFallback: string,
  perSideOnly = false,
): string | null {
  const textColor = readColor(props, "color", "Container");
  const bg = readColor(props, "bg", "Container");
  const gradient = readGradient(props, "gradient", "Container");
  const borderColor = readColor(props, "border_color", "Container");
  const borderWidth = readNumber(props, "border_width", "Container");
  const radius = readRadius(props, "radius", "Container");
  const shadow = readShadow(props, "shadow", "Container");

  const fields: string[] = [];
  if (textColor) fields.push(`text_color: Some(${emitColor(textColor)})`);
  const bgExpr = emitBackgroundExpr(bg, gradient);
  if (bgExpr) fields.push(`background: Some(${bgExpr})`);
  if (perSideOnly) {
    if (radius !== undefined) {
      fields.push(`border: ${emitBorder(undefined, undefined, radius, borderFallback)}`);
    }
  } else if (borderColor || borderWidth !== undefined || radius !== undefined) {
    fields.push(`border: ${emitBorder(borderColor, borderWidth, radius, borderFallback)}`);
  }
  if (shadow) fields.push(`shadow: ${emitShadow(shadow)}`);
  if (fields.length === 0) return null;
  return `iced::widget::container::Style { ${fields.join(", ")}, ..${fallback} }`;
}

function emitButtonStyleOverrideFromProps(
  props: Record<string, IrValue>,
  fallback: string,
  borderFallback: string,
  perSideOnly = false,
): string {
  const bg = readColor(props, "bg", "Container");
  const gradient = readGradient(props, "gradient", "Container");
  const textColor = readColor(props, "color", "Container");
  const borderColor = readColor(props, "border_color", "Container");
  const borderWidth = readNumber(props, "border_width", "Container");
  const radius = readRadius(props, "radius", "Container");
  const shadow = readShadow(props, "shadow", "Container");

  const fields: string[] = [];
  const bgExpr = emitBackgroundExpr(bg, gradient);
  if (bgExpr) fields.push(`background: Some(${bgExpr})`);
  if (textColor) fields.push(`text_color: ${emitColor(textColor)}`);
  if (perSideOnly) {
    if (radius !== undefined) {
      fields.push(`border: ${emitBorder(undefined, undefined, radius, borderFallback)}`);
    }
  } else if (borderColor || borderWidth !== undefined || radius !== undefined) {
    fields.push(`border: ${emitBorder(borderColor, borderWidth, radius, borderFallback)}`);
  }
  if (shadow) fields.push(`shadow: ${emitShadow(shadow)}`);
  if (fields.length === 0) return fallback;
  return `iced::widget::button::Style { ${fields.join(", ")}, ..${fallback} }`;
}

function emitHoverInteractiveContainer(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const dyn = node.dynamic_styles;
  const dynDark = node.dynamic_dark_styles;
  const dynHover = node.dynamic_states?.hovered;
  const childCtx: EmitViewContext = { ...ctx, parentAxis: "column" };
  let innerContent = emitSingleOrColumnChildren(node.children, "Container", childCtx, emitNode);

  const alignX = readString(node.props, "align_x", "Container");
  const alignY = readString(node.props, "align_y", "Container");
  if (alignX || alignY) {
    innerContent = `iced::widget::container(${innerContent})`;
    if (alignX) {
      innerContent += `.width(iced::Length::Fill).align_x(${emitHorizontalAlign(alignX, "Container")})`;
    }
    if (alignY) {
      innerContent += `.height(iced::Length::Fill).align_y(${emitVerticalAlign(alignY, "Container")})`;
    }
  }

  const noop = ctx.mode.kind === "routed_page" ? "RouteEvent::Noop" : "AppMessage::Noop";
  let expr = `iced::widget::button(${innerContent}).on_press(${noop})`;

  const padding = readPadding(node.props, "padding", "Container");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;
  else expr += ".padding(0)";

  const { width, height, crossWidthRatio, crossHeightRatio } = resolveCrossAxisLengths(
    node.props,
    dyn,
    "Container",
    ctx.parentAxis,
  );
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;

  const clip = readBool(node.props, "clip", "Container");
  if (clip !== undefined) expr += `.clip(${clip})`;

  const perSideOnly =
    dyn?.border_width === undefined &&
    readNumber(node.props, "border_width", "Container") === undefined &&
    (readNumber(node.props, "border_left", "Container") !== undefined ||
      readNumber(node.props, "border_right", "Container") !== undefined ||
      readNumber(node.props, "border_top", "Container") !== undefined ||
      readNumber(node.props, "border_bottom", "Container") !== undefined);

  const textColor = readColor(node.props, "color", "Container");
  const bg = readColor(node.props, "bg", "Container");
  const gradient = readGradient(node.props, "gradient", "Container");
  const borderColor = readColor(node.props, "border_color", "Container");
  const borderWidth = readNumber(node.props, "border_width", "Container");
  const radius = readRadius(node.props, "radius", "Container");
  const shadow = readShadow(node.props, "shadow", "Container");

  const baseFields: string[] = [
    `text_color: ${textColor ? emitColor(textColor) : "theme.palette().text"}`,
  ];
  const bgExpr = emitBackgroundExpr(bg, gradient);
  if (bgExpr) baseFields.push(`background: Some(${bgExpr})`);
  if (perSideOnly) {
    if (radius !== undefined) {
      baseFields.push(`border: ${emitBorder(undefined, undefined, radius)}`);
    }
  } else if (borderColor || borderWidth !== undefined || radius !== undefined) {
    baseFields.push(`border: ${emitBorder(borderColor, borderWidth, radius)}`);
  }
  if (shadow) baseFields.push(`shadow: ${emitShadow(shadow)}`);
  const lightBaseExpr = `iced::widget::button::Style { ${baseFields.join(", ")}, ..Default::default() }`;

  const effectiveDarkProps = diffDarkProps(node.props, node.dark?.props);
  const darkBaseOverride = effectiveDarkProps
    ? emitButtonStyleOverrideFromProps(effectiveDarkProps, "base", "base.border", perSideOnly)
    : null;
  const lightHoverProps = node.states?.hovered;
  const darkHoverProps = node.dark?.states?.hovered;
  const hasLightHover = Boolean(lightHoverProps && Object.keys(lightHoverProps).length > 0);
  const hasDarkHover = Boolean(darkHoverProps && Object.keys(darkHoverProps).length > 0);

  const dataRules = node.data_styles ?? [];
  const dataConds = dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const baseData = dataConds
    ? emitButtonDataStyleMutations(dataRules, dataConds.vars, "Container", "base")
    : null;
  const hoverData = dataConds
    ? emitButtonStateDataMutations(dataRules, dataConds.vars, "Container", "hovered", "s")
    : null;
  const usedDataIndices = new Set<number>([
    ...(baseData?.usedIndices ?? []),
    ...(hoverData?.usedIndices ?? []),
  ]);

  const dynBox = emitBoxDynamicStyleInfo(dyn, ctx, "base", false, "dyn");
  const dynDarkBox = emitBoxDynamicStyleInfo(dynDark, ctx, "base", false, "dyn_dark");
  const dynHoverBox = emitBoxDynamicStyleInfo(dynHover, ctx, "s", false, "dyn_hover");
  const pulse = isPulseAnimated(node);

  let hoverArmNeedsIsDark = false;
  let staticHoverExpr = "base";
  if (hasLightHover && hasDarkHover) {
    const lExpr = emitButtonStyleOverrideFromProps(lightHoverProps!, "base", "base.border", perSideOnly);
    const dExpr = emitButtonStyleOverrideFromProps(darkHoverProps!, "base", "base.border", perSideOnly);
    if (lExpr === dExpr) {
      staticHoverExpr = lExpr;
    } else {
      hoverArmNeedsIsDark = true;
      staticHoverExpr = `if is_dark { ${dExpr} } else { ${lExpr} }`;
    }
  } else if (hasDarkHover) {
    const dExpr = emitButtonStyleOverrideFromProps(darkHoverProps!, "base", "base.border", perSideOnly);
    if (dExpr !== "base") {
      hoverArmNeedsIsDark = true;
      staticHoverExpr = `if is_dark { ${dExpr} } else { base }`;
    }
  } else if (hasLightHover) {
    staticHoverExpr = emitButtonStyleOverrideFromProps(lightHoverProps!, "base", "base.border", perSideOnly);
  }

  const hoverStmts = [...(hoverData?.stmts ?? []), ...dynHoverBox.baseStmts];
  const hoveredArmBody =
    hoverStmts.length > 0
      ? `{ let mut s = ${staticHoverExpr}; ${hoverStmts.join("\n")} s }`
      : staticHoverExpr;

  const needsIsDark =
    Boolean(darkBaseOverride && darkBaseOverride !== "base") ||
    hoverArmNeedsIsDark ||
    Boolean(baseData?.needsIsDark) ||
    Boolean(hoverData?.needsIsDark) ||
    dynDarkBox.hasAny;

  const lines: string[] = [];
  if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");

  const baseInit =
    darkBaseOverride && darkBaseOverride !== "base"
      ? `{ let base = ${lightBaseExpr}; if is_dark { ${darkBaseOverride} } else { base } }`
      : lightBaseExpr;
  const baseMutStmts = [
    ...(baseData?.stmts ?? []),
    ...dynBox.baseStmts,
    ...(dynDarkBox.baseStmts.length > 0 ? [emitGuardedStmts("is_dark", dynDarkBox.baseStmts)] : []),
  ];
  if (baseMutStmts.length > 0) {
    lines.push(`let mut base = ${baseInit}; ${baseMutStmts.join("\n")}`);
  } else {
    lines.push(`let base = ${baseInit};`);
  }

  const matchExpr = `match status { iced::widget::button::Status::Hovered => ${hoveredArmBody}, _ => base }`;
  const opStmt = emitBoxOpacityCascade("style", false, {
    base: dynBox,
    dark: dynDarkBox,
    hover: dynHoverBox,
    hoverCond: "matches!(status, iced::widget::button::Status::Hovered)",
  });
  if (opStmt || pulse) {
    lines.push(`let mut style = ${matchExpr};`);
    if (opStmt) lines.push(opStmt);
    if (pulse) {
      lines.push(
        "let alpha = anim.pulse(); style.background = style.background.map(|bg| bg.scale_alpha(alpha)); style.text_color = style.text_color.scale_alpha(alpha); style.border.color = style.border.color.scale_alpha(alpha);",
      );
    }
    lines.push("style");
  } else {
    lines.push(matchExpr);
  }

  const needsTheme = !textColor || needsIsDark;
  const themeParam = needsTheme ? "theme: &iced::Theme" : "_theme";
  const capturesEnv =
    pulse || usedDataIndices.size > 0 || dynBox.hasAny || dynDarkBox.hasAny || dynHoverBox.hasAny;
  const bodyStr = lines.join("\n");
  const inlineClosure = `${capturesEnv ? "move " : ""}|${themeParam}, status| { ${bodyStr} }`;
  const styleArg =
    !capturesEnv && ctx.stylePool
      ? ctx.stylePool.internButtonStyle(inlineClosure, bodyStr, needsTheme, true)
      : inlineClosure;
  expr += `.style(${styleArg})`;

  const maxWidth = readNumber(node.props, "max_width", "Container");
  const maxHeight = readNumber(node.props, "max_height", "Container");
  if (dyn?.max_width || maxWidth !== undefined || dyn?.max_height || maxHeight !== undefined) {
    expr = `iced::widget::container(${expr})`;
    if (dyn?.max_width) expr += `.max_width(${emitDynamicPixels(dyn.max_width, ctx)})`;
    else if (maxWidth !== undefined) expr += `.max_width(${formatFloat(maxWidth)})`;
    if (dyn?.max_height) expr += `.max_height(${emitDynamicPixels(dyn.max_height, ctx)})`;
    else if (maxHeight !== undefined) expr += `.max_height(${formatFloat(maxHeight)})`;
  }

  const preludeLets: string[] = [];
  if (dataConds && usedDataIndices.size > 0) {
    preludeLets.push(...dataConds.lets.filter((_, idx) => usedDataIndices.has(idx)));
  }
  preludeLets.push(...dynBox.lets, ...dynDarkBox.lets, ...dynHoverBox.lets);
  const finalExpr = wrapWithPreludeLets(expr, preludeLets);
  return wrapIcedCrossAxisFraction(
    wrapPerSideBorders(finalExpr, node, ctx, width),
    crossWidthRatio,
    crossHeightRatio,
  );
}

export function emitContainer(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (hasBoxVisualDynamicProps(node.dynamic_states?.hovered)) {
    return emitHoverInteractiveContainer(node, ctx, emitNode);
  }
  const childCtx: EmitViewContext = { ...ctx, parentAxis: "column" };
  const content = emitSingleOrColumnChildren(node.children, "Container", childCtx, emitNode);
  let expr = `iced::widget::container(${content})`;
  const dyn = node.dynamic_styles;
  const dynDark = node.dynamic_dark_styles;

  const padding = readPadding(node.props, "padding", "Container");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;

  const { width, height, crossWidthRatio, crossHeightRatio } = resolveCrossAxisLengths(
    node.props,
    dyn,
    "Container",
    ctx.parentAxis,
  );
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;

  const maxWidth = readNumber(node.props, "max_width", "Container");
  if (dyn?.max_width) expr += `.max_width(${emitDynamicPixels(dyn.max_width, ctx)})`;
  else if (maxWidth !== undefined) expr += `.max_width(${formatFloat(maxWidth)})`;

  const maxHeight = readNumber(node.props, "max_height", "Container");
  if (dyn?.max_height) expr += `.max_height(${emitDynamicPixels(dyn.max_height, ctx)})`;
  else if (maxHeight !== undefined) expr += `.max_height(${formatFloat(maxHeight)})`;

  const alignX = readString(node.props, "align_x", "Container");
  if (alignX) expr += `.align_x(${emitHorizontalAlign(alignX, "Container")})`;

  const alignY = readString(node.props, "align_y", "Container");
  if (alignY) expr += `.align_y(${emitVerticalAlign(alignY, "Container")})`;

  const clip = readBool(node.props, "clip", "Container");
  if (clip !== undefined) expr += `.clip(${clip})`;

  const perSideOnly =
    dyn?.border_width === undefined &&
    readNumber(node.props, "border_width", "Container") === undefined &&
    (readNumber(node.props, "border_left", "Container") !== undefined ||
      readNumber(node.props, "border_right", "Container") !== undefined ||
      readNumber(node.props, "border_top", "Container") !== undefined ||
      readNumber(node.props, "border_bottom", "Container") !== undefined);

  const baseStyle = emitContainerStyleStruct(
    node.props,
    "Default::default()",
    "Default::default()",
    perSideOnly,
  );
  const effectiveDarkProps = diffDarkProps(node.props, node.dark?.props);
  const darkStyle = effectiveDarkProps
    ? emitContainerStyleStruct(effectiveDarkProps, "base", "base.border", perSideOnly)
    : null;
  const pulse = isPulseAnimated(node);
  const colorTransition = hasColorTransition(node) && Boolean(effectiveDarkProps);
  const dataRules = node.data_styles ?? [];
  const dataConds = dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const dataMut = dataConds
    ? emitContainerDataStyleMutations(dataRules, dataConds.vars, "style")
    : null;
  const hasDataStyles = Boolean(dataMut && dataMut.stmts.length > 0);
  const dynBox = emitBoxDynamicStyleInfo(dyn, ctx, "style", true, "dyn");
  const dynDarkBox = emitBoxDynamicStyleInfo(dynDark, ctx, "style", true, "dyn_dark");
  const hasDynStyle = dynBox.hasAny || dynDarkBox.hasAny;
  const opCascadeStmt = emitBoxOpacityCascade("style", true, {
    base: dynBox,
    dark: dynDarkBox,
  });
  const pulseApply =
    "let alpha = anim.pulse(); style.background = style.background.map(|bg| bg.scale_alpha(alpha)); style.text_color = style.text_color.map(|tc| tc.scale_alpha(alpha)); style.border.color = style.border.color.scale_alpha(alpha);";

  if (colorTransition && effectiveDarkProps) {
    const lightText = readColor(node.props, "color", "Container");
    const darkText = readColor(effectiveDarkProps, "color", "Container");
    const lightBg = readColor(node.props, "bg", "Container");
    const darkBg = readColor(effectiveDarkProps, "bg", "Container");
    const lightGrad = readGradient(node.props, "gradient", "Container");
    const darkGrad = readGradient(effectiveDarkProps, "gradient", "Container");
    const lightBorder = readColor(node.props, "border_color", "Container");
    const darkBorder = readColor(effectiveDarkProps, "border_color", "Container");
    const borderWidth =
      readNumber(effectiveDarkProps, "border_width", "Container") ??
      readNumber(node.props, "border_width", "Container");
    const radius =
      readRadius(effectiveDarkProps, "radius", "Container") ??
      readRadius(node.props, "radius", "Container");

    let needsTheme = false;
    const fields: string[] = [];

    if (lightText && darkText) {
      fields.push(
        `text_color: Some(draki_lerp_color(${emitColor(lightText)}, ${emitColor(darkText)}, anim.dark_t))`,
      );
    } else if (darkText) {
      needsTheme = true;
      fields.push(
        `text_color: if theme.extended_palette().is_dark { Some(${emitColor(darkText)}) } else { None }`,
      );
    } else if (lightText) {
      fields.push(`text_color: Some(${emitColor(lightText)})`);
    }

    if (lightGrad && darkGrad && lightGrad.stops.length === darkGrad.stops.length) {
      const angleExpr =
        lightGrad.angle_deg === darkGrad.angle_deg
          ? formatFloat(lightGrad.angle_deg)
          : `${formatFloat(lightGrad.angle_deg)} + (${formatFloat(darkGrad.angle_deg - lightGrad.angle_deg)}) * anim.dark_t`;
      const stopsExpr = lightGrad.stops
        .map((ls, idx) => {
          const ds = darkGrad.stops[idx]!;
          return `.add_stop(${formatFloat(ls.offset)}, draki_lerp_color(${emitColor(ls)}, ${emitColor(ds)}, anim.dark_t))`;
        })
        .join("");
      fields.push(
        `background: Some(iced::Background::Gradient(iced::Gradient::Linear(iced::gradient::Linear::new(iced::Degrees(${angleExpr}))${stopsExpr})))`,
      );
    } else if (lightGrad || darkGrad) {
      const lExpr = emitBackgroundExpr(lightBg, lightGrad);
      const dExpr = emitBackgroundExpr(darkBg, darkGrad) ?? lExpr;
      if (lExpr && dExpr && lExpr !== dExpr) {
        needsTheme = true;
        fields.push(
          `background: if theme.extended_palette().is_dark { Some(${dExpr}) } else { Some(${lExpr}) }`,
        );
      } else if (dExpr && !lExpr) {
        needsTheme = true;
        fields.push(
          `background: if theme.extended_palette().is_dark { Some(${dExpr}) } else { None }`,
        );
      } else if (lExpr) {
        fields.push(`background: Some(${lExpr})`);
      }
    } else if (lightBg && darkBg) {
      fields.push(
        `background: Some(draki_lerp_color(${emitColor(lightBg)}, ${emitColor(darkBg)}, anim.dark_t).into())`,
      );
    } else if (darkBg) {
      needsTheme = true;
      fields.push(
        `background: if theme.extended_palette().is_dark { Some(${emitColor(darkBg)}.into()) } else { None }`,
      );
    } else if (lightBg) {
      fields.push(`background: Some(${emitColor(lightBg)}.into())`);
    }

    if (lightBorder || darkBorder || borderWidth !== undefined || radius !== undefined) {
      const bFields: string[] = [];
      if (lightBorder && darkBorder) {
        bFields.push(
          `color: draki_lerp_color(${emitColor(lightBorder)}, ${emitColor(darkBorder)}, anim.dark_t)`,
        );
      } else if (darkBorder) {
        needsTheme = true;
        bFields.push(
          `color: if theme.extended_palette().is_dark { ${emitColor(darkBorder)} } else { iced::Color::TRANSPARENT }`,
        );
      } else if (lightBorder) {
        bFields.push(`color: ${emitColor(lightBorder)}`);
      }
      if (borderWidth !== undefined) bFields.push(`width: ${formatFloat(borderWidth)}`);
      if (radius !== undefined) bFields.push(`radius: ${emitRadius(radius)}`);
      const borderExpr =
        bFields.length === 3
          ? `iced::Border { ${bFields.join(", ")} }`
          : `iced::Border { ${bFields.join(", ")}, ..Default::default() }`;
      fields.push(`border: ${borderExpr}`);
    }

    const lightShadow = readShadow(node.props, "shadow", "Container");
    const darkShadow = readShadow(effectiveDarkProps, "shadow", "Container");
    if (lightShadow && darkShadow) {
      needsTheme = true;
      fields.push(
        `shadow: if theme.extended_palette().is_dark { ${emitShadow(darkShadow)} } else { ${emitShadow(lightShadow)} }`,
      );
    } else if (darkShadow) {
      needsTheme = true;
      fields.push(
        `shadow: if theme.extended_palette().is_dark { ${emitShadow(darkShadow)} } else { iced::Shadow::default() }`,
      );
    } else if (lightShadow) {
      fields.push(`shadow: ${emitShadow(lightShadow)}`);
    }

    const needsIsDark = Boolean(dataMut?.needsIsDark) || dynDarkBox.hasAny;
    const themeParam = needsTheme || needsIsDark ? "theme: &iced::Theme" : "_theme";
    const styleStruct = `iced::widget::container::Style { ${fields.join(", ")}, ..Default::default() }`;
    if (hasDataStyles || hasDynStyle) {
      const lines: string[] = [];
      if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");
      lines.push(`let mut style = ${styleStruct};`);
      if (dataMut) lines.push(...dataMut.stmts);
      lines.push(...dynBox.baseStmts);
      if (dynDarkBox.baseStmts.length > 0) {
        lines.push(emitGuardedStmts("is_dark", dynDarkBox.baseStmts));
      }
      if (opCascadeStmt) lines.push(opCascadeStmt);
      if (pulse) lines.push(pulseApply);
      lines.push("style");
      expr += `.style(move |${themeParam}| { ${lines.join("\n")} })`;
    } else if (pulse) {
      expr += `.style(move |${themeParam}| { let mut style = ${styleStruct}; ${pulseApply} style })`;
    } else {
      expr += `.style(move |${themeParam}| ${styleStruct})`;
    }
  } else if (hasDataStyles || hasDynStyle) {
    const needsIsDark = Boolean(dataMut?.needsIsDark) || Boolean(darkStyle) || dynDarkBox.hasAny;
    const themeParam = needsIsDark ? "theme: &iced::Theme" : "_theme";
    const baseInit = baseStyle ?? "iced::widget::container::Style::default()";
    const styleInit = darkStyle
      ? `{ let base = ${baseInit}; if is_dark { ${darkStyle} } else { base } }`
      : baseInit;
    const singleRuleTrue =
      dataRules.length === 1 && dataMut && !hasDynStyle && !pulse && !opCascadeStmt
        ? splitSingleRuleDataStmts(dataMut.stmts, dataConds!.vars[0]!)
        : undefined;
    if (singleRuleTrue) {
      const isDarkLine = needsIsDark ? "let is_dark = theme.extended_palette().is_dark; " : "";
      const bodyTrue = `${isDarkLine}let mut style = ${styleInit}; ${singleRuleTrue.join(" ")} style`;
      const bodyFalse = `${isDarkLine}${styleInit}`;
      const closureTrue = `|${themeParam}| { ${bodyTrue} }`;
      const closureFalse = `|${themeParam}| { ${bodyFalse} }`;
      const argTrue = ctx.stylePool
        ? ctx.stylePool.internContainerStyle(closureTrue, bodyTrue, needsIsDark)
        : closureTrue;
      const argFalse = ctx.stylePool
        ? ctx.stylePool.internContainerStyle(closureFalse, bodyFalse, needsIsDark)
        : closureFalse;
      const styleTrue = `.style(${argTrue})`;
      const styleFalse = `.style(${argFalse})`;
      expr = emitBranchedStyle(expr, dataConds!.vars[0]!, styleTrue, styleFalse);
    } else {
    const lines: string[] = [];
    if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");
    lines.push(`let mut style = ${styleInit};`);
    if (dataMut) lines.push(...dataMut.stmts);
    lines.push(...dynBox.baseStmts);
    if (dynDarkBox.baseStmts.length > 0) {
      lines.push(emitGuardedStmts("is_dark", dynDarkBox.baseStmts));
    }
    if (opCascadeStmt) lines.push(opCascadeStmt);
    if (pulse) lines.push(pulseApply);
    lines.push("style");
    expr += `.style(move |${themeParam}| { ${lines.join("\n")} })`;
    }
  } else if (pulse) {
    const styleInit = darkStyle
      ? `{ let base = ${baseStyle ?? "iced::widget::container::Style::default()"}; if theme.extended_palette().is_dark { ${darkStyle} } else { base } }`
      : (baseStyle ?? "iced::widget::container::Style::default()");
    const themeParam = darkStyle ? "theme: &iced::Theme" : "_theme";
    expr += `.style(move |${themeParam}| { let mut style = ${styleInit}; ${pulseApply} style })`;
  } else if (darkStyle) {
    const baseInit = baseStyle ?? "iced::widget::container::Style::default()";
    const body = `let base = ${baseInit}; if theme.extended_palette().is_dark { ${darkStyle} } else { base }`;
    const inlineClosure = `|theme: &iced::Theme| { ${body} }`;
    const styleArg = ctx.stylePool
      ? ctx.stylePool.internContainerStyle(inlineClosure, body, true)
      : inlineClosure;
    expr += `.style(${styleArg})`;
  } else if (baseStyle) {
    const inlineClosure = `|_theme| ${baseStyle}`;
    const styleArg = ctx.stylePool
      ? ctx.stylePool.internContainerStyle(inlineClosure, baseStyle, false)
      : inlineClosure;
    expr += `.style(${styleArg})`;
  }

  const preludeLets: string[] = [];
  if (dataConds && hasDataStyles && dataMut) {
    preludeLets.push(...dataConds.lets.filter((_, idx) => dataMut.usedIndices.has(idx)));
  }
  preludeLets.push(...dynBox.lets, ...dynDarkBox.lets);
  const finalExpr = wrapWithPreludeLets(expr, preludeLets);
  return wrapIcedCrossAxisFraction(
    wrapPerSideBorders(finalExpr, node, ctx, width),
    crossWidthRatio,
    crossHeightRatio,
  );
}

function emitPerSideBarStyle(node: IrNode, ctx: EmitViewContext): string {
  const light = readColor(node.props, "border_color", "Container") ?? {
    r: 212,
    g: 212,
    b: 216,
  };
  const dark = node.dark?.props
    ? readColor(node.dark.props, "border_color", "Container")
    : undefined;
  if (dark) {
    const body = `iced::widget::container::Style { background: Some(if theme.extended_palette().is_dark { ${emitColor(dark)} } else { ${emitColor(light)} }.into()), ..Default::default() }`;
    const inlineClosure = `|theme: &iced::Theme| ${body}`;
    const arg = ctx.stylePool
      ? ctx.stylePool.internContainerStyle(inlineClosure, body, true)
      : inlineClosure;
    return `.style(${arg})`;
  }
  const body = `iced::widget::container::Style { background: Some(${emitColor(light)}.into()), ..Default::default() }`;
  const inlineClosure = `|_theme| ${body}`;
  const arg = ctx.stylePool
    ? ctx.stylePool.internContainerStyle(inlineClosure, body, false)
    : inlineClosure;
  return `.style(${arg})`;
}

function wrapPerSideBorders(
  innerExpr: string,
  node: IrNode,
  ctx: EmitViewContext,
  resolvedWidth?: Extract<IrValue, { kind: "length" }>,
): string {
  if (readNumber(node.props, "border_width", "Container") !== undefined) {
    return innerExpr;
  }
  const bLeft = readNumber(node.props, "border_left", "Container") ?? 0;
  const bRight = readNumber(node.props, "border_right", "Container") ?? 0;
  const bTop = readNumber(node.props, "border_top", "Container") ?? 0;
  const bBottom = readNumber(node.props, "border_bottom", "Container") ?? 0;
  if (bLeft <= 0 && bRight <= 0 && bTop <= 0 && bBottom <= 0) {
    return innerExpr;
  }

  const barStyle = emitPerSideBarStyle(node, ctx);
  const width = resolvedWidth ?? readLength(node.props, "width", "Container", ctx.parentAxis);
  let out = innerExpr;

  if (bLeft > 0 || bRight > 0) {
    let stack = `iced::widget::Stack::new().push(${out})`;
    if (bLeft > 0) {
      const leftBar = `iced::widget::container(iced::widget::Space::new()).width(iced::Length::Fixed(${formatFloat(bLeft)})).height(iced::Length::Fill)${barStyle}`;
      stack += `.push(${leftBar})`;
    }
    if (bRight > 0) {
      const rightBar = `iced::widget::container(iced::widget::container(iced::widget::Space::new()).width(iced::Length::Fixed(${formatFloat(bRight)})).height(iced::Length::Fill)${barStyle}).width(iced::Length::Fill).height(iced::Length::Fill).align_x(iced::alignment::Horizontal::Right)`;
      stack += `.push(${rightBar})`;
    }
    if (width) stack += `.width(${emitLength(width)})`;
    out = stack;
  }

  if (bTop > 0 || bBottom > 0) {
    let col = "iced::widget::Column::new()";
    if (bTop > 0) {
      const topBar = `iced::widget::container(iced::widget::Space::new()).width(iced::Length::Fill).height(iced::Length::Fixed(${formatFloat(bTop)}))${barStyle}`;
      col += `.push(${topBar})`;
    }
    col += `.push(${out})`;
    if (bBottom > 0) {
      const bottomBar = `iced::widget::container(iced::widget::Space::new()).width(iced::Length::Fill).height(iced::Length::Fixed(${formatFloat(bBottom)}))${barStyle}`;
      col += `.push(${bottomBar})`;
    }
    if (width) col += `.width(${emitLength(width)})`;
    out = col;
  }

  return out;
}
