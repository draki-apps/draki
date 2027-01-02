import {
  StaticEvalError,
  matchHrefToRoute,
  type IrChild,
  type IrNode,
  type IrValue,
} from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import {
  emitDataStyleConds,
  emitTextDataStyleMutations,
  resolveDataTypography,
} from "./data_style.ts";
import {
  emitDynamicFixedLength,
  emitDynamicPixels,
  emitGuardedStmts,
  emitTextDynamicStyleInfo,
  emitTextOpacityCascade,
  wrapWithPreludeLets,
} from "./dynamic_style.ts";
import {
  emitPayloadMessageClosure,
  emitTextChildren,
  emitUnitMessageExpr,
} from "./messages.ts";
import {
  colorsEqual,
  emitBorder,
  emitColor,
  emitFontStruct,
  emitHorizontalAlign,
  emitLength,
  emitPadding,
  emitTextAlign,
  emitTextWrapping,
  emitVerticalAlign,
  escapeRustString,
  formatFloat,
  formatIntOrFloat,
  readBool,
  readColor,
  readLength,
  readNumber,
  readPadding,
  readRadius,
  readString,
} from "./primitives.ts";

function emitSpanColorExpr(
  lightColor: ReturnType<typeof readColor>,
  darkColor: ReturnType<typeof readColor>,
): string | null {
  if (lightColor && darkColor && !colorsEqual(lightColor, darkColor)) {
    return `if theme_mode.is_dark() { ${emitColor(darkColor)} } else { ${emitColor(lightColor)} }`;
  }
  if (darkColor && !lightColor) {
    return `if theme_mode.is_dark() { ${emitColor(darkColor)} } else { iced::Color::BLACK }`;
  }
  if (lightColor) return emitColor(lightColor);
  return null;
}

function resolveSpanLinkMessage(
  spanNode: IrNode,
  richTextOnLinkClick: IrValue | undefined,
  ctx: EmitViewContext,
): string | null {
  if (spanNode.props.on_press) {
    return emitUnitMessageExpr(spanNode.props.on_press, "Span", "onClick", ctx);
  }
  const href = readString(spanNode.props, "href", "Span");
  if (!href) return null;

  if (richTextOnLinkClick) {
    const closure = emitPayloadMessageClosure(
      richTextOnLinkClick,
      "RichText",
      "onLinkClick",
      ctx,
    );
    return `(${closure})(${escapeRustString(href)}.to_string())`;
  }

  if (href.startsWith("/")) {
    const matched = matchHrefToRoute(href, ctx.mode.pages);
    if (!matched) {
      throw new StaticEvalError(`<Span href="${href}"> does not match any route in app/.`, {
        tag: "Span",
        prop: "href",
      });
    }
    const routerMsg = `RouterMessage::Push(Location::parse(${escapeRustString(href)}))`;
    return ctx.mode.kind === "routed_page"
      ? `RouteEvent::Router(${routerMsg})`
      : `AppMessage::Router(${routerMsg})`;
  }

  return null;
}

interface EmittedSpanParts {
  baseExpr: string;
  fontExpr: string | null;
  colorExpr: string | null;
  tailSuffix: string;
}

function buildSingleSpanParts(
  child: IrChild,
  parentFontFamily: string | undefined,
  richTextOnLinkClick: IrValue | undefined,
  linkArms: Array<{ idx: number; msgExpr: string }>,
  ctx: EmitViewContext,
): EmittedSpanParts {
  if (child.kind !== "node") {
    const arg = emitTextChildren([child], "RichText", ctx);
    return {
      baseExpr: `iced::widget::span(${arg})`,
      fontExpr: null,
      colorExpr: null,
      tailSuffix: "",
    };
  }

  const spanNode = child.node;
  if (spanNode.tag !== "Span") {
    throw new StaticEvalError(`<RichText> expected <Span> child, got <${spanNode.tag}>.`, {
      tag: "RichText",
    });
  }

  const arg = emitTextChildren(spanNode.children, "Span", ctx);
  let baseExpr = `iced::widget::span(${arg})`;

  const size = readNumber(spanNode.props, "size", "Span");
  if (size !== undefined) baseExpr += `.size(${formatIntOrFloat(size)})`;

  const spanPropsForFont: Record<string, IrValue> =
    parentFontFamily &&
    !spanNode.props.font_family &&
    (spanNode.props.weight || spanNode.props.font_style)
      ? { ...spanNode.props, font_family: { kind: "string", value: parentFontFamily } }
      : spanNode.props;
  const fontExpr = emitFontStruct(spanPropsForFont, "Span");

  const lightColor = readColor(spanNode.props, "color", "Span");
  const darkColor = spanNode.dark?.props
    ? readColor(spanNode.dark.props, "color", "Span")
    : undefined;
  const colorExpr = emitSpanColorExpr(lightColor, darkColor);

  let tailSuffix = "";
  const lightBg = readColor(spanNode.props, "bg", "Span");
  const darkBg = spanNode.dark?.props
    ? readColor(spanNode.dark.props, "bg", "Span")
    : undefined;
  if (lightBg && darkBg && !colorsEqual(lightBg, darkBg)) {
    tailSuffix += `.background(if theme_mode.is_dark() { ${emitColor(darkBg)} } else { ${emitColor(lightBg)} })`;
  } else if (darkBg && !lightBg) {
    tailSuffix += `.background_maybe(if theme_mode.is_dark() { Some(${emitColor(darkBg)}) } else { None })`;
  } else if (lightBg) {
    tailSuffix += `.background(${emitColor(lightBg)})`;
  }

  const borderColor = readColor(spanNode.props, "border_color", "Span");
  const darkBorderColor = spanNode.dark?.props
    ? readColor(spanNode.dark.props, "border_color", "Span")
    : undefined;
  const borderWidth = readNumber(spanNode.props, "border_width", "Span");
  const radius = readRadius(spanNode.props, "radius", "Span");
  if (borderColor || darkBorderColor || borderWidth !== undefined || radius !== undefined) {
    if (darkBorderColor && (!borderColor || !colorsEqual(borderColor, darkBorderColor))) {
      const lightBorder = emitBorder(borderColor, borderWidth, radius);
      const darkBorder = emitBorder(darkBorderColor, borderWidth, radius);
      tailSuffix += `.border(if theme_mode.is_dark() { ${darkBorder} } else { ${lightBorder} })`;
    } else {
      tailSuffix += `.border(${emitBorder(borderColor, borderWidth, radius)})`;
    }
  }

  const padding = readPadding(spanNode.props, "padding", "Span");
  if (padding) tailSuffix += `.padding(${emitPadding(padding)})`;

  if (readBool(spanNode.props, "underline", "Span") === true) {
    tailSuffix += ".underline(true)";
  }
  if (readBool(spanNode.props, "strikethrough", "Span") === true) {
    tailSuffix += ".strikethrough(true)";
  }

  const linkMsg = resolveSpanLinkMessage(spanNode, richTextOnLinkClick, ctx);
  if (linkMsg) {
    const idx = linkArms.length;
    linkArms.push({ idx, msgExpr: linkMsg });
    tailSuffix += `.link(${idx}usize)`;
  }

  return { baseExpr, fontExpr, colorExpr, tailSuffix };
}

/** Emits Iced 0.14 `iced::widget::rich_text` with nested `<Span>` styling, dark mode, and link dispatch. */
export function emitRichText(node: IrNode, ctx: EmitViewContext): string {
  const parentFontFamily = readString(node.props, "font_family", "RichText");
  const onLinkClick = node.props.on_link_click;
  const linkArms: Array<{ idx: number; msgExpr: string }> = [];

  const spanParts = node.children.map((child) =>
    buildSingleSpanParts(child, parentFontFamily, onLinkClick, linkArms, ctx),
  );

  // Hoist repeated Copy `iced::Font` / `iced::Color` expressions across spans when >= 3 spans share them.
  const fontCounts = new Map<string, number>();
  const colorCounts = new Map<string, number>();
  for (const sp of spanParts) {
    if (sp.fontExpr) fontCounts.set(sp.fontExpr, (fontCounts.get(sp.fontExpr) ?? 0) + 1);
    if (sp.colorExpr) colorCounts.set(sp.colorExpr, (colorCounts.get(sp.colorExpr) ?? 0) + 1);
  }
  const spanHoistLets: string[] = [];
  const fontVars = new Map<string, string>();
  const colorVars = new Map<string, string>();
  for (const [fExpr, cnt] of fontCounts.entries()) {
    if (cnt >= 3 && fExpr.length >= 32) {
      const v = `__sf${fontVars.size}`;
      fontVars.set(fExpr, v);
      spanHoistLets.push(`let ${v} = ${fExpr};`);
    }
  }
  for (const [cExpr, cnt] of colorCounts.entries()) {
    if (cnt >= 3 && cExpr.length >= 32) {
      const v = `__sc${colorVars.size}`;
      colorVars.set(cExpr, v);
      spanHoistLets.push(`let ${v} = ${cExpr};`);
    }
  }

  const spans = spanParts.map((sp) => {
    let s = sp.baseExpr;
    if (sp.fontExpr) {
      const localFont = fontVars.get(sp.fontExpr);
      s += `.font(${localFont ?? (ctx.stylePool ? ctx.stylePool.internFont(sp.fontExpr) : sp.fontExpr)})`;
    }
    if (sp.colorExpr) s += `.color(${colorVars.get(sp.colorExpr) ?? sp.colorExpr})`;
    s += sp.tailSuffix;
    return s;
  });

  const hasLinks = linkArms.length > 0;
  // `[Span; N]: AsRef<[Span]>` keeps the span list on the stack (0 heap allocations).
  const spanList = spans.length === 0 ? "vec![]" : `[${spans.join(", ")}]`;
  let expr = hasLinks
    ? `iced::widget::rich_text(${spanList})`
    : `iced::widget::rich_text::<(), _, _, _>(${spanList})`;

  const dyn = node.dynamic_styles;
  const size = readNumber(node.props, "size", "RichText");
  const dataTypo = resolveDataTypography(node, ctx, size);
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  else if (dataTypo.sizeExpr) expr += `.size(${dataTypo.sizeExpr})`;
  else if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;

  const lineHeight = readNumber(node.props, "line_height", "RichText");
  if (lineHeight !== undefined) expr += `.line_height(${formatFloat(lineHeight)})`;

  const wrapping = readString(node.props, "wrapping", "RichText");
  if (wrapping) expr += `.wrapping(${emitTextWrapping(wrapping, "RichText")})`;

  const fontExpr = dataTypo.fontExpr ?? emitFontStruct(node.props, "RichText", ctx.stylePool);
  if (fontExpr) expr += `.font(${fontExpr})`;

  const color = readColor(node.props, "color", "RichText");
  const rawDarkColor = node.dark?.props
    ? readColor(node.dark.props, "color", "RichText")
    : undefined;
  const darkColor =
    rawDarkColor && (!color || !colorsEqual(rawDarkColor, color)) ? rawDarkColor : undefined;
  const dataRules = node.data_styles ?? [];
  const dataConds = dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const dataMut = dataConds
    ? emitTextDataStyleMutations(dataRules, dataConds.vars, "style")
    : null;
  const hasDataStyles = Boolean(dataMut && dataMut.stmts.length > 0);
  const dynText = emitTextDynamicStyleInfo(dyn, ctx, "style", "dyn");
  const dynDarkText = emitTextDynamicStyleInfo(node.dynamic_dark_styles, ctx, "style", "dyn_dark");
  const textOpCascade = emitTextOpacityCascade("style", dynText, dynDarkText);
  const preludeLets: string[] = [...spanHoistLets, ...dataTypo.lets];
  if (dataConds && hasDataStyles && dataMut) {
    preludeLets.push(...dataConds.lets.filter((_, idx) => dataMut.usedIndices.has(idx)));
  }

  if (!hasDataStyles && !darkColor && !dynDarkText.hasAny && dynText.hasColor && !dynText.hasOpacity && dynText.colorExpr) {
    const colorOptExpr = color
      ? `${dynText.colorExpr}.or(Some(${emitColor(color)}))`
      : dynText.colorExpr;
    expr += `.color_maybe(${colorOptExpr})`;
  } else if (hasDataStyles || dynText.hasAny || dynDarkText.hasAny) {
    preludeLets.push(...dynText.lets, ...dynDarkText.lets);
    const needsIsDark = Boolean(dataMut?.needsIsDark) || Boolean(darkColor) || dynDarkText.hasAny;
    const needsTheme =
      needsIsDark || Boolean(dataMut?.needsTheme) || dynText.hasOpacity || dynDarkText.hasOpacity;
    const themeParam = needsTheme ? "theme: &iced::Theme" : "_theme: &iced::Theme";
    const lines: string[] = [];
    if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");
    if (darkColor) {
      const lightOpt = color ? `Some(${emitColor(color)})` : "None";
      lines.push(
        `let mut style = iced::widget::text::Style { color: if is_dark { Some(${emitColor(darkColor)}) } else { ${lightOpt} } };`,
      );
    } else if (color) {
      lines.push(`let mut style = iced::widget::text::Style { color: Some(${emitColor(color)}) };`);
    } else {
      lines.push("let mut style = iced::widget::text::Style::default();");
    }
    if (dataMut) lines.push(...dataMut.stmts);
    lines.push(...dynText.colorStmts);
    if (dynDarkText.colorStmts.length > 0) {
      lines.push(emitGuardedStmts("is_dark", dynDarkText.colorStmts));
    }
    if (textOpCascade) lines.push(textOpCascade);
    lines.push("style");
    expr += `.style(move |${themeParam}| { ${lines.join("\n")} })`;
  } else if (darkColor) {
    const lightOpt = color ? `Some(${emitColor(color)})` : "None";
    const body = `iced::widget::text::Style { color: if theme.extended_palette().is_dark { Some(${emitColor(darkColor)}) } else { ${lightOpt} } }`;
    const inlineClosure = `|theme: &iced::Theme| ${body}`;
    const styleArg = ctx.stylePool
      ? ctx.stylePool.internTextStyle(inlineClosure, body, true)
      : inlineClosure;
    expr += `.style(${styleArg})`;
  } else if (color) {
    expr += `.color(${emitColor(color)})`;
  }

  const width = readLength(node.props, "width", "RichText");
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  const height = readLength(node.props, "height", "RichText");
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;

  const alignX = readString(node.props, "align_x", "RichText");
  if (alignX) expr += `.align_x(${emitTextAlign(alignX, "RichText")})`;

  const alignY = readString(node.props, "align_y", "RichText");
  if (alignY) expr += `.align_y(${emitVerticalAlign(alignY, "RichText")})`;

  if (hasLinks) {
    const noop = ctx.mode.kind === "routed_page" ? "RouteEvent::Noop" : "AppMessage::Noop";
    const arms = linkArms.map((a) => `${a.idx}usize => ${a.msgExpr}`).join(", ");
    expr += `.on_link_click(move |__draki_link_idx: usize| match __draki_link_idx { ${arms}, _ => ${noop} })`;
  }

  return wrapWithPreludeLets(expr, preludeLets);
}

/**
 * Helper for `<Text underline>` / `<Text strikethrough>` on Iced 0.14 (which only exposes
 * underline/strikethrough on `rich_text::Span`), seamlessly preserving all `<Text>` props.
 */
export function emitDecoratedTextAsRich(node: IrNode, ctx: EmitViewContext): string {
  const arg = emitTextChildren(node.children, "Text", ctx);
  let spanExpr = `iced::widget::span(${arg})`;
  if (readBool(node.props, "underline", "Text") === true) spanExpr += ".underline(true)";
  if (readBool(node.props, "strikethrough", "Text") === true) spanExpr += ".strikethrough(true)";

  let expr = `iced::widget::rich_text::<(), _, _, _>([${spanExpr}])`;
  const dyn = node.dynamic_styles;
  const size = readNumber(node.props, "size", "Text");
  const dataTypo = resolveDataTypography(node, ctx, size);
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  else if (dataTypo.sizeExpr) expr += `.size(${dataTypo.sizeExpr})`;
  else if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;
  const lineHeight = readNumber(node.props, "line_height", "Text");
  if (lineHeight !== undefined) expr += `.line_height(${formatFloat(lineHeight)})`;
  const wrapping = readString(node.props, "wrapping", "Text");
  if (wrapping) expr += `.wrapping(${emitTextWrapping(wrapping, "Text")})`;
  const fontExpr = dataTypo.fontExpr ?? emitFontStruct(node.props, "Text", ctx.stylePool);
  if (fontExpr) expr += `.font(${fontExpr})`;

  const color = readColor(node.props, "color", "Text");
  const rawDarkColor = node.dark?.props ? readColor(node.dark.props, "color", "Text") : undefined;
  const darkColor =
    rawDarkColor && (!color || !colorsEqual(rawDarkColor, color)) ? rawDarkColor : undefined;
  const dataRules = node.data_styles ?? [];
  const dataConds = dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const dataMut = dataConds
    ? emitTextDataStyleMutations(dataRules, dataConds.vars, "style")
    : null;
  const hasDataStyles = Boolean(dataMut && dataMut.stmts.length > 0);
  const dynText = emitTextDynamicStyleInfo(dyn, ctx, "style", "dyn");
  const dynDarkText = emitTextDynamicStyleInfo(node.dynamic_dark_styles, ctx, "style", "dyn_dark");
  const textOpCascade = emitTextOpacityCascade("style", dynText, dynDarkText);
  const preludeLets: string[] = [...dataTypo.lets];
  if (dataConds && hasDataStyles && dataMut) {
    preludeLets.push(...dataConds.lets.filter((_, idx) => dataMut.usedIndices.has(idx)));
  }

  if (!hasDataStyles && !darkColor && !dynDarkText.hasAny && dynText.hasColor && !dynText.hasOpacity && dynText.colorExpr) {
    const colorOptExpr = color
      ? `${dynText.colorExpr}.or(Some(${emitColor(color)}))`
      : dynText.colorExpr;
    expr += `.color_maybe(${colorOptExpr})`;
  } else if (hasDataStyles || dynText.hasAny || dynDarkText.hasAny) {
    preludeLets.push(...dynText.lets, ...dynDarkText.lets);
    const needsIsDark = Boolean(dataMut?.needsIsDark) || Boolean(darkColor) || dynDarkText.hasAny;
    const needsTheme =
      needsIsDark || Boolean(dataMut?.needsTheme) || dynText.hasOpacity || dynDarkText.hasOpacity;
    const themeParam = needsTheme ? "theme: &iced::Theme" : "_theme: &iced::Theme";
    const lines: string[] = [];
    if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");
    if (darkColor) {
      const lightOpt = color ? `Some(${emitColor(color)})` : "None";
      lines.push(
        `let mut style = iced::widget::text::Style { color: if is_dark { Some(${emitColor(darkColor)}) } else { ${lightOpt} } };`,
      );
    } else if (color) {
      lines.push(`let mut style = iced::widget::text::Style { color: Some(${emitColor(color)}) };`);
    } else {
      lines.push("let mut style = iced::widget::text::Style::default();");
    }
    if (dataMut) lines.push(...dataMut.stmts);
    lines.push(...dynText.colorStmts);
    if (dynDarkText.colorStmts.length > 0) {
      lines.push(emitGuardedStmts("is_dark", dynDarkText.colorStmts));
    }
    if (textOpCascade) lines.push(textOpCascade);
    lines.push("style");
    expr += `.style(move |${themeParam}| { ${lines.join("\n")} })`;
  } else if (darkColor) {
    const lightOpt = color ? `Some(${emitColor(color)})` : "None";
    const body = `iced::widget::text::Style { color: if theme.extended_palette().is_dark { Some(${emitColor(darkColor)}) } else { ${lightOpt} } }`;
    const inlineClosure = `|theme: &iced::Theme| ${body}`;
    const styleArg = ctx.stylePool
      ? ctx.stylePool.internTextStyle(inlineClosure, body, true)
      : inlineClosure;
    expr += `.style(${styleArg})`;
  } else if (color) {
    expr += `.color(${emitColor(color)})`;
  }

  const width = readLength(node.props, "width", "Text");
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  const height = readLength(node.props, "height", "Text");
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;
  const alignX = readString(node.props, "align_x", "Text");
  if (alignX) expr += `.align_x(${emitHorizontalAlign(alignX, "Text")})`;
  const alignY = readString(node.props, "align_y", "Text");
  if (alignY) expr += `.align_y(${emitVerticalAlign(alignY, "Text")})`;

  return wrapWithPreludeLets(expr, preludeLets);
}
