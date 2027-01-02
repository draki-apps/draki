import {
  StaticEvalError,
  matchHrefToRoute,
  type InteractionState,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import { shouldDeferOnPress } from "./actions.ts";
import {
  hasColorTransition,
  isPulseAnimated,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import {
  emitButtonDataStyleMutations,
  emitButtonStateDataMutations,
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
  wrapWithPreludeLets,
} from "./dynamic_style.ts";
import { emitNegatedBoolExpr, emitTextChildren, emitUnitMessageExpr } from "./messages.ts";
import {
  diffDarkProps, emitBackgroundExpr, emitBorder, emitColor, emitFontStruct, emitGradient,
  emitHorizontalAlign, emitLength, emitPadding, emitRadius, emitShadow, emitTextAlign,
  emitVerticalAlign, escapeRustString, formatFloat, formatIntOrFloat, readBool, readColor,
  readGradient, readNumber, readPadding, readRadius, readShadow, readString,
  resolveCrossAxisLengths, wrapIcedCrossAxisFraction,
} from "./primitives.ts";
import { appendCollectionChildren, emitSingleOrColumnChildren } from "./widgets_basic.ts";

function emitButtonOpacityDimStyle(srcVar: string, opLit: string): string {
  return `iced::widget::button::Style { background: ${srcVar}.background.map(|bg| bg.scale_alpha(${opLit})), text_color: ${srcVar}.text_color.scale_alpha(${opLit}), border: iced::Border { color: ${srcVar}.border.color.scale_alpha(${opLit}), ..${srcVar}.border }, ..${srcVar} }`;
}

function emitButtonStateOverride(
  tag: PrimitiveTag,
  stateProps: Record<string, IrValue>,
): string {
  const bg = readColor(stateProps, "bg", tag);
  const gradient = readGradient(stateProps, "gradient", tag);
  const textColor = readColor(stateProps, "color", tag);
  const borderColor = readColor(stateProps, "border_color", tag);
  const borderWidth = readNumber(stateProps, "border_width", tag);
  const radius = readRadius(stateProps, "radius", tag);
  const shadow = readShadow(stateProps, "shadow", tag);
  const opacity = readNumber(stateProps, "opacity", tag);

  const fields: string[] = [];
  const bgExpr = emitBackgroundExpr(bg, gradient);
  if (bgExpr) fields.push(`background: Some(${bgExpr})`);
  if (textColor) fields.push(`text_color: ${emitColor(textColor)}`);
  if (borderColor || borderWidth !== undefined || radius !== undefined) {
    fields.push(`border: ${emitBorder(borderColor, borderWidth, radius, "base.border")}`);
  }
  if (shadow) fields.push(`shadow: ${emitShadow(shadow)}`);

  if (opacity !== undefined) {
    const opLit = formatFloat(Math.max(0, Math.min(1, opacity)));
    if (fields.length === 0) {
      return emitButtonOpacityDimStyle("base", opLit);
    }
    return `{ let __s = iced::widget::button::Style { ${fields.join(", ")}, ..base }; ${emitButtonOpacityDimStyle("__s", opLit)} }`;
  }

  if (fields.length === 0) return "base";
  return `iced::widget::button::Style { ${fields.join(", ")}, ..base }`;
}

function emitButtonLike(
  node: IrNode,
  onPressExpr: string | undefined,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const hasOnlyTextOrState =
    node.children.length > 0 &&
    node.children.every((c) => c.kind !== "node");
  const dyn = node.dynamic_styles;
  const { width, height, crossWidthRatio, crossHeightRatio } = resolveCrossAxisLengths(
    node.props,
    dyn,
    node.tag,
    ctx.parentAxis,
  );
  const hasNonShrinkW = Boolean(dyn?.width || (width && width.mode !== "shrink"));
  const hasNonShrinkH = Boolean(dyn?.height || (height && height.mode !== "shrink"));
  const alignX = readString(node.props, "align_x", node.tag);
  const alignY = readString(node.props, "align_y", node.tag);
  const dir = readString(node.props, "direction", node.tag);
  const isCol = dir === "column" || dir === "col";

  let content: string;
  if (hasOnlyTextOrState) {
    const arg = emitTextChildren(node.children, node.tag, ctx);
    content = `iced::widget::text(${arg})`;
    const size = readNumber(node.props, "size", node.tag);
    if (dyn?.size) content += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
    else if (size !== undefined) content += `.size(${formatIntOrFloat(size)})`;
    const fontExpr = emitFontStruct(node.props, node.tag, ctx.stylePool);
    if (fontExpr) content += `.font(${fontExpr})`;
    if (hasNonShrinkW) {
      content += `.width(iced::Length::Fill).align_x(${alignX ? emitTextAlign(alignX, node.tag) : "iced::widget::text::Alignment::Center"})`;
    }
    if (hasNonShrinkH) {
      content += `.height(iced::Length::Fill).align_y(${alignY ? emitVerticalAlign(alignY, node.tag) : "iced::alignment::Vertical::Center"})`;
    }
  } else if (node.children.length > 1) {
    const childAxis: "row" | "column" = isCol ? "column" : "row";
    const childCtx: EmitViewContext = { ...ctx, parentAxis: childAxis };
    const spacing = readNumber(node.props, "spacing", node.tag);
    if (isCol) {
      content = `iced::widget::Column::new()${appendCollectionChildren(node.children, node.tag, childCtx, emitNode)}`;
      if (dyn?.spacing) content += `.spacing(${emitDynamicPixels(dyn.spacing, ctx)})`;
      else if (spacing !== undefined) content += `.spacing(${formatIntOrFloat(spacing)})`;
      content += `.align_x(${alignX ? emitHorizontalAlign(alignX, node.tag) : "iced::alignment::Horizontal::Center"})`;
    } else {
      content = `iced::widget::Row::new()${appendCollectionChildren(node.children, node.tag, childCtx, emitNode)}`;
      if (dyn?.spacing) content += `.spacing(${emitDynamicPixels(dyn.spacing, ctx)})`;
      else if (spacing !== undefined) content += `.spacing(${formatIntOrFloat(spacing)})`;
      content += `.align_y(${alignY ? emitVerticalAlign(alignY, node.tag) : "iced::alignment::Vertical::Center"})`;
    }
    if (hasNonShrinkW || hasNonShrinkH) {
      content = `iced::widget::container(${content})`;
      if (hasNonShrinkW) {
        content += `.width(iced::Length::Fill).align_x(${alignX ? emitHorizontalAlign(alignX, node.tag) : "iced::alignment::Horizontal::Center"})`;
      }
      if (hasNonShrinkH) {
        content += `.height(iced::Length::Fill).align_y(${alignY ? emitVerticalAlign(alignY, node.tag) : "iced::alignment::Vertical::Center"})`;
      }
    }
  } else {
    const childCtx: EmitViewContext = { ...ctx, parentAxis: isCol ? "column" : "row" };
    content = emitSingleOrColumnChildren(node.children, node.tag, childCtx, emitNode);
    if (node.children.length > 0 && (hasNonShrinkW || hasNonShrinkH)) {
      content = `iced::widget::container(${content})`;
      if (hasNonShrinkW) {
        content += `.width(iced::Length::Fill).align_x(${alignX ? emitHorizontalAlign(alignX, node.tag) : "iced::alignment::Horizontal::Center"})`;
      }
      if (hasNonShrinkH) {
        content += `.height(iced::Length::Fill).align_y(${alignY ? emitVerticalAlign(alignY, node.tag) : "iced::alignment::Vertical::Center"})`;
      }
    }
  }

  let expr = `iced::widget::button(${content})`;

  if (onPressExpr) {
    const disabled = node.props.disabled;
    if (!disabled || (disabled.kind === "boolean" && !disabled.value)) {
      expr += shouldDeferOnPress(onPressExpr, ctx)
        ? `.on_press_with(move || ${onPressExpr})`
        : `.on_press(${onPressExpr})`;
    } else if (disabled.kind === "boolean" && disabled.value) {
      // Omitting `.on_press` puts the iced button in its disabled state.
    } else {
      const negated = emitNegatedBoolExpr(disabled, ctx, "disabled");
      expr += `.on_press_maybe((${negated}).then_some(${onPressExpr}))`;
    }
  }

  const padding = readPadding(node.props, "padding", node.tag);
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;

  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;

  const clip = readBool(node.props, "clip", node.tag);
  if (clip !== undefined) expr += `.clip(${clip})`;

  const bg = readColor(node.props, "bg", node.tag);
  const gradient = readGradient(node.props, "gradient", node.tag);
  const textColor = readColor(node.props, "color", node.tag);
  const borderColor = readColor(node.props, "border_color", node.tag);
  const borderWidth = readNumber(node.props, "border_width", node.tag);
  const radius = readRadius(node.props, "radius", node.tag);
  const shadow = readShadow(node.props, "shadow", node.tag);

  const hasBaseStyle = Boolean(
    bg ||
      gradient ||
      textColor ||
      borderColor ||
      borderWidth !== undefined ||
      radius !== undefined ||
      shadow,
  );
  const lightStates = node.states ?? {};
  const darkBaseProps = diffDarkProps(node.props, node.dark?.props);
  const darkStates = node.dark?.states ?? {};
  const hasDarkBase = Boolean(darkBaseProps && Object.keys(darkBaseProps).length > 0);
  const dataRules = node.data_styles ?? [];
  const dataConds = dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const baseData = dataConds
    ? emitButtonDataStyleMutations(dataRules, dataConds.vars, node.tag, "base")
    : null;
  const usedDataIndices = new Set<number>(baseData?.usedIndices ?? []);

  const stateKeySet = new Set<InteractionState>([
    ...(Object.keys(lightStates) as InteractionState[]),
    ...(Object.keys(darkStates) as InteractionState[]),
  ]);
  for (const rule of dataRules) {
    if (rule.states) {
      for (const k of Object.keys(rule.states) as InteractionState[]) stateKeySet.add(k);
    }
    if (rule.dark_states) {
      for (const k of Object.keys(rule.dark_states) as InteractionState[]) stateKeySet.add(k);
    }
  }
  const dynHoverBox = emitBoxDynamicStyleInfo(
    node.dynamic_states?.hovered,
    ctx,
    "s",
    false,
    "dyn_hover",
  );
  if (dynHoverBox.baseStmts.length > 0) {
    stateKeySet.add("hovered");
  }

  const statusMap: Record<InteractionState, string> = {
    hovered: "iced::widget::button::Status::Hovered",
    pressed: "iced::widget::button::Status::Pressed",
    disabled: "iced::widget::button::Status::Disabled",
  };

  let stateArmsNeedIsDark = false;
  const compiledArms: string[] = [];
  for (const stateKey of stateKeySet) {
    const lightOverride = lightStates[stateKey];
    const darkOverride = darkStates[stateKey];
    const hasLight = Boolean(lightOverride && Object.keys(lightOverride).length > 0);
    const hasDark = Boolean(darkOverride && Object.keys(darkOverride).length > 0);
    const stateData = dataConds
      ? emitButtonStateDataMutations(dataRules, dataConds.vars, node.tag, stateKey, "s")
      : null;
    const hasStateData = Boolean(stateData && stateData.stmts.length > 0);
    const dynStateStmts = stateKey === "hovered" ? dynHoverBox.baseStmts : [];
    const hasDynState = dynStateStmts.length > 0;
    if (!hasLight && !hasDark && !hasStateData && !hasDynState) continue;

    let staticArmBody: string;
    if (hasLight && hasDark) {
      const lightExpr = emitButtonStateOverride(node.tag, lightOverride!);
      const darkExpr = emitButtonStateOverride(node.tag, darkOverride!);
      if (lightExpr === darkExpr) {
        staticArmBody = lightExpr;
      } else {
        stateArmsNeedIsDark = true;
        staticArmBody = `if is_dark { ${darkExpr} } else { ${lightExpr} }`;
      }
    } else if (hasDark) {
      const darkExpr = emitButtonStateOverride(node.tag, darkOverride!);
      if (darkExpr === "base") {
        staticArmBody = "base";
      } else {
        stateArmsNeedIsDark = true;
        staticArmBody = `if is_dark { ${darkExpr} } else { base }`;
      }
    } else if (hasLight) {
      staticArmBody = emitButtonStateOverride(node.tag, lightOverride!);
    } else {
      staticArmBody = "base";
    }

    let armBody = staticArmBody;
    if ((hasStateData && stateData) || hasDynState) {
      if (stateData) {
        for (const idx of stateData.usedIndices) usedDataIndices.add(idx);
        if (stateData.needsIsDark) stateArmsNeedIsDark = true;
      }
      const armStmts = [...(stateData?.stmts ?? []), ...dynStateStmts];
      armBody = `{ let mut s = ${staticArmBody}; ${armStmts.join("\n")} s }`;
    }
    compiledArms.push(`${statusMap[stateKey]} => ${armBody}`);
  }
  if (
    hasBaseStyle &&
    node.props.disabled !== undefined &&
    !(node.props.disabled.kind === "boolean" && !node.props.disabled.value) &&
    !compiledArms.some((arm) => arm.startsWith("iced::widget::button::Status::Disabled =>"))
  ) {
    compiledArms.push(
      `iced::widget::button::Status::Disabled => ${emitButtonOpacityDimStyle("base", "0.5_f32")}`,
    );
  }

  const hasBaseData = Boolean(baseData && baseData.stmts.length > 0);
  const hasDataStyles = usedDataIndices.size > 0;
  const pulse = isPulseAnimated(node);
  const colorTransition = hasColorTransition(node) && hasDarkBase;
  const dynBox = emitBoxDynamicStyleInfo(dyn, ctx, "base", false, "dyn");
  const dynDarkBox = emitBoxDynamicStyleInfo(
    node.dynamic_dark_styles,
    ctx,
    "base",
    false,
    "dyn_dark",
  );
  const hasAnyDark =
    hasDarkBase || stateArmsNeedIsDark || Boolean(baseData?.needsIsDark) || dynDarkBox.hasAny;
  const hasDynStyle = dynBox.hasAny || dynDarkBox.hasAny || dynHoverBox.hasAny;
  const opCascadeStmt = emitBoxOpacityCascade("style", false, {
    base: dynBox,
    dark: dynDarkBox,
    hover: dynHoverBox,
    hoverCond: "matches!(status, iced::widget::button::Status::Hovered)",
  });

  if (
    hasBaseStyle ||
    compiledArms.length > 0 ||
    hasAnyDark ||
    pulse ||
    hasDataStyles ||
    hasDynStyle
  ) {
    let lightBaseExpr: string;
    if (hasBaseStyle) {
      const fields: string[] = [];
      const bgExpr = emitBackgroundExpr(bg, gradient);
      if (bgExpr) fields.push(`background: Some(${bgExpr})`);
      if (textColor) fields.push(`text_color: ${emitColor(textColor)}`);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        fields.push(`border: ${emitBorder(borderColor, borderWidth, radius)}`);
      }
      if (shadow) fields.push(`shadow: ${emitShadow(shadow)}`);
      lightBaseExpr = `iced::widget::button::Style { ${fields.join(", ")}, ..Default::default() }`;
    } else {
      lightBaseExpr = "iced::widget::button::primary(theme, status)";
    }

    if (compiledArms.length === 0 && !hasAnyDark && !pulse && !hasDataStyles && !hasDynStyle) {
      const inlineClosure = `|_theme, _status| ${lightBaseExpr}`;
      const styleArg = ctx.stylePool
        ? ctx.stylePool.internButtonStyle(inlineClosure, lightBaseExpr, false, false)
        : inlineClosure;
      expr += `.style(${styleArg})`;
    } else {
      const needsIsDark =
        (hasDarkBase && !colorTransition) ||
        stateArmsNeedIsDark ||
        Boolean(baseData?.needsIsDark) ||
        dynDarkBox.hasAny;
      const needsTheme = !hasBaseStyle || needsIsDark;
      const needsStatus = !hasBaseStyle || compiledArms.length > 0 || dynHoverBox.hasOpacity;
      const themeParam = needsTheme ? "theme: &iced::Theme" : "_theme";
      const statusParam = needsStatus ? "status" : "_status";
      const closurePrefix =
        pulse || colorTransition || hasDataStyles || hasDynStyle ? "move " : "";

      const lines: string[] = [];
      let styleHandled = false;
      if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");

      let baseExprStmt: string;
      if (colorTransition && darkBaseProps) {
        const darkBg = readColor(darkBaseProps, "bg", node.tag);
        const darkGrad = readGradient(darkBaseProps, "gradient", node.tag);
        const darkText = readColor(darkBaseProps, "color", node.tag);
        const darkBorder = readColor(darkBaseProps, "border_color", node.tag);
        const darkBorderW = readNumber(darkBaseProps, "border_width", node.tag);
        const darkRadius = readRadius(darkBaseProps, "radius", node.tag);
        const darkShadow = readShadow(darkBaseProps, "shadow", node.tag);

        const tFields: string[] = [];
        if (darkGrad) {
          tFields.push(
            `background: if anim.dark_t >= 0.5 { Some(${emitGradient(darkGrad)}) } else { base.background }`,
          );
        } else if (bg && darkBg) {
          tFields.push(
            `background: Some(draki_lerp_color(${emitColor(bg)}, ${emitColor(darkBg)}, anim.dark_t).into())`,
          );
        } else if (darkBg) {
          tFields.push(`background: Some(${emitColor(darkBg)}.into())`);
        }
        if (textColor && darkText) {
          tFields.push(
            `text_color: draki_lerp_color(${emitColor(textColor)}, ${emitColor(darkText)}, anim.dark_t)`,
          );
        } else if (darkText) {
          tFields.push(`text_color: ${emitColor(darkText)}`);
        }
        if (darkBorder || darkBorderW !== undefined || darkRadius !== undefined) {
          const bFields: string[] = [];
          if (borderColor && darkBorder) {
            bFields.push(
              `color: draki_lerp_color(${emitColor(borderColor)}, ${emitColor(darkBorder)}, anim.dark_t)`,
            );
          } else if (darkBorder) {
            bFields.push(`color: ${emitColor(darkBorder)}`);
          }
          if (darkBorderW !== undefined) bFields.push(`width: ${formatFloat(darkBorderW)}`);
          if (darkRadius !== undefined) bFields.push(`radius: ${emitRadius(darkRadius)}`);
          const bExpr =
            bFields.length === 3
              ? `iced::Border { ${bFields.join(", ")} }`
              : `iced::Border { ${bFields.join(", ")}, ..base.border }`;
          tFields.push(`border: ${bExpr}`);
        }
        if (darkShadow) {
          tFields.push(
            `shadow: if anim.dark_t >= 0.5 { ${emitShadow(darkShadow)} } else { base.shadow }`,
          );
        }
        baseExprStmt =
          tFields.length > 0
            ? `{ let base = ${lightBaseExpr}; iced::widget::button::Style { ${tFields.join(", ")}, ..base } }`
            : lightBaseExpr;
      } else if (hasDarkBase && darkBaseProps) {
        const darkBaseOverride = emitButtonStateOverride(node.tag, darkBaseProps);
        baseExprStmt = `{ let base = ${lightBaseExpr}; if is_dark { ${darkBaseOverride} } else { base } }`;
      } else {
        baseExprStmt = lightBaseExpr;
      }

      const hasBaseMut =
        hasBaseData || dynBox.baseStmts.length > 0 || dynDarkBox.baseStmts.length > 0;
      if (compiledArms.length === 0 && !pulse && !hasBaseMut && !opCascadeStmt) {
        if (hasDarkBase && !colorTransition && darkBaseProps) {
          const darkBaseOverride = emitButtonStateOverride(node.tag, darkBaseProps);
          lines.push(`let base = ${lightBaseExpr};`);
          lines.push(`if is_dark { ${darkBaseOverride} } else { base }`);
        } else {
          lines.push(baseExprStmt);
        }
      } else {
        const singleRuleTrue =
          dataRules.length === 1 &&
          baseData &&
          hasBaseData &&
          dynBox.baseStmts.length === 0 &&
          dynDarkBox.baseStmts.length === 0 &&
          compiledArms.length === 0 &&
          !pulse &&
          !opCascadeStmt &&
          !colorTransition
            ? splitSingleRuleDataStmts(baseData.stmts, dataConds!.vars[0]!)
            : undefined;
        if (singleRuleTrue) {
          // Branch outside `.style(...)`: both closures capture nothing (ZST, no `Box::new` heap alloc).
          const isDarkLine = needsIsDark ? "let is_dark = theme.extended_palette().is_dark; " : "";
          const styleParams = `${themeParam}, ${statusParam}`;
          const bodyTrue = `${isDarkLine}let mut base = ${baseExprStmt}; ${singleRuleTrue.join(" ")} base`;
          const bodyFalse = `${isDarkLine}${baseExprStmt}`;
          const closureTrue = `|${styleParams}| { ${bodyTrue} }`;
          const closureFalse = `|${styleParams}| { ${bodyFalse} }`;
          const argTrue = ctx.stylePool
            ? ctx.stylePool.internButtonStyle(closureTrue, bodyTrue, needsTheme, needsStatus)
            : closureTrue;
          const argFalse = ctx.stylePool
            ? ctx.stylePool.internButtonStyle(closureFalse, bodyFalse, needsTheme, needsStatus)
            : closureFalse;
          const styleTrue = `.style(${argTrue})`;
          const styleFalse = `.style(${argFalse})`;
          expr = emitBranchedStyle(expr, dataConds!.vars[0]!, styleTrue, styleFalse);
          styleHandled = true;
        } else if (hasBaseMut) {
          const mutStmts = [
            ...(baseData?.stmts ?? []),
            ...dynBox.baseStmts,
            ...(dynDarkBox.baseStmts.length > 0
              ? [emitGuardedStmts("is_dark", dynDarkBox.baseStmts)]
              : []),
          ];
          lines.push(`let mut base = ${baseExprStmt}; ${mutStmts.join("\n")}`);
        } else {
          lines.push(`let base = ${baseExprStmt};`);
        }
        const finalExpr =
          compiledArms.length === 0
            ? "base"
            : `match status { ${compiledArms.join(", ")}, _ => base }`;
        if (pulse || opCascadeStmt) {
          const postStmts: string[] = [`let mut style = ${finalExpr};`];
          if (opCascadeStmt) postStmts.push(opCascadeStmt);
          if (pulse) {
            postStmts.push(
              "let alpha = anim.pulse(); style.background = style.background.map(|bg| bg.scale_alpha(alpha)); style.text_color = style.text_color.scale_alpha(alpha); style.border.color = style.border.color.scale_alpha(alpha);",
            );
          }
          postStmts.push("style");
          lines.push(postStmts.join("\n"));
        } else {
          lines.push(finalExpr);
        }
      }

      if (!styleHandled) {
        const bodyStr = lines.join("\n");
        const inlineClosure = `${closurePrefix}|${themeParam}, ${statusParam}| { ${bodyStr} }`;
        const styleArg =
          closurePrefix === "" && ctx.stylePool
            ? ctx.stylePool.internButtonStyle(inlineClosure, bodyStr, needsTheme, needsStatus)
            : inlineClosure;
        expr += `.style(${styleArg})`;
      }
    }
  }

  const preludeLets: string[] = [];
  if (dataConds && hasDataStyles) {
    preludeLets.push(...dataConds.lets.filter((_, idx) => usedDataIndices.has(idx)));
  }
  preludeLets.push(...dynBox.lets, ...dynDarkBox.lets, ...dynHoverBox.lets);
  return wrapIcedCrossAxisFraction(
    wrapWithPreludeLets(expr, preludeLets),
    crossWidthRatio,
    crossHeightRatio,
  );
}

export function emitButton(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const onPress = node.props.on_press;
  const onPressExpr = onPress
    ? emitUnitMessageExpr(onPress, "Button", "onClick", ctx)
    : undefined;
  return emitButtonLike(node, onPressExpr, ctx, emitNode);
}

export function emitLink(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const isBack = readBool(node.props, "back", "Link") ?? false;
  const isForward = readBool(node.props, "forward", "Link") ?? false;
  const isReplace = readBool(node.props, "replace", "Link") ?? false;

  let routerMsg: string;
  if (isBack) {
    routerMsg = "RouterMessage::Back";
  } else if (isForward) {
    routerMsg = "RouterMessage::Forward";
  } else {
    const href = readString(node.props, "href", "Link");
    if (!href) {
      throw new StaticEvalError(`<Link> requires href="/...", back={true}, or forward={true}.`);
    }
    const matched = matchHrefToRoute(href, ctx.mode.pages);
    if (!matched) {
      throw new StaticEvalError(`<Link href="${href}"> does not match any route in app/.`);
    }
    const locExpr = `Location::parse(${escapeRustString(href)})`;
    routerMsg = isReplace
      ? `RouterMessage::Replace(${locExpr})`
      : `RouterMessage::Push(${locExpr})`;
  }

  const wrappedMsg =
    ctx.mode.kind === "routed_page"
      ? `RouteEvent::Router(${routerMsg})`
      : `AppMessage::Router(${routerMsg})`;

  return emitButtonLike(node, wrappedMsg, ctx, emitNode);
}
