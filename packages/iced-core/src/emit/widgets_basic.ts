import {
  StaticEvalError,
  type IrChild,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import {
  hasColorTransition,
  isPulseAnimated,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import {
  emitDataStyleConds,
  emitTextDataStyleMutations,
  wrapWithDataConds,
} from "./data_style.ts";
import { emitIrExpr, exprUsesLoopIndex, exprUsesLoopItem } from "./expr.ts";
import {
  emitPayloadMessageClosure,
  emitShowCondition,
  emitTextChildren,
} from "./messages.ts";
import {
  assertIdent, colorsEqual, emitColor, emitFontStruct, emitHorizontalAlign, emitLength,
  emitPadding, emitStateValueExpr, emitTextAlign, emitTextWrapping, emitVerticalAlign,
  escapeRustString, formatFloat, formatIntOrFloat, getLoopVarInfo, loopItemExpr, readBool,
  readColor, readLength, readNumber, readPadding, readString,
} from "./primitives.ts";
import {
  emitInput, emitProgress, emitRadio, emitSelect, emitSlider, emitToggleControl,
} from "./widgets_form.ts";
import { emitDecoratedTextAsRich } from "./rich_text.ts";
import { emitScrollAreaStyle } from "./widgets_style.ts";

export { emitInput, emitProgress, emitRadio, emitSelect, emitSlider, emitToggleControl };

export function emitChildAsWidget(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (child.kind === "node") return emitNode(child.node, ctx);
  if (child.kind === "text") return `iced::widget::text(${escapeRustString(child.value)})`;
  throw new StaticEvalError(`State binding inside <${parentTag}> must be wrapped in <Text>.`);
}

export function emitSingleOrColumnChildren(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (children.length === 0) return "iced::widget::Space::new()";
  if (children.length === 1) return emitChildAsWidget(children[0]!, parentTag, ctx, emitNode);
  let expr = "iced::widget::Column::new()";
  for (const child of children) {
    expr += `.push(${emitChildAsWidget(child, parentTag, ctx, emitNode)})`;
  }
  return expr;
}

function scanLoopUsage(
  node: IrNode,
  itemVar: string,
  indexVar: string,
): { usesIndex: boolean; usesItem: boolean } {
  let usesIndex = false;
  let usesItem = false;

  function scanLocalAction(val: Extract<IrValue, { kind: "local_action" }>): void {
    for (const op of val.ops) {
      if ("index_var" in op && op.index_var === indexVar) usesIndex = true;
      if ("source_index_var" in op && op.source_index_var === indexVar) usesIndex = true;
      if ("scope_index_var" in op && op.scope_index_var === indexVar) usesIndex = true;
      if (op.op === "set_expr") {
        if (exprUsesLoopIndex(op.expr, indexVar)) usesIndex = true;
        if (exprUsesLoopItem(op.expr, itemVar)) usesItem = true;
      } else if (op.op === "clipboard_write") {
        if (op.value.kind === "state" && op.value.index_var === indexVar) usesIndex = true;
      } else if (op.op === "plugin_effect") {
        if (op.args.some((a) => a.kind === "state" && a.index_var === indexVar)) {
          usesIndex = true;
        }
      }
    }
  }

  function scanContractAction(val: Extract<IrValue, { kind: "contract_action" }>): void {
    if (val.args) {
      for (const arg of val.args) {
        if (exprUsesLoopIndex(arg, indexVar)) usesIndex = true;
        if (exprUsesLoopItem(arg, itemVar)) usesItem = true;
      }
    }
  }

  function scanValue(val: IrValue): void {
    if (val.kind === "loop_index") {
      if (val.var_name === indexVar) usesIndex = true;
    } else if (val.kind === "loop_item") {
      if (val.var_name === itemVar) usesItem = true;
    } else if (val.kind === "state") {
      if (val.index_var === indexVar) usesIndex = true;
    } else if (val.kind === "local_setter") {
      if (val.index_var === indexVar) usesIndex = true;
    } else if (val.kind === "expr") {
      if (exprUsesLoopIndex(val.expr, indexVar)) usesIndex = true;
      if (exprUsesLoopItem(val.expr, itemVar)) usesItem = true;
    } else if (val.kind === "local_action") {
      scanLocalAction(val);
    } else if (val.kind === "contract_action") {
      scanContractAction(val);
    } else if (val.kind === "combined_action") {
      for (const act of val.actions) {
        if (act.kind === "local_action") scanLocalAction(act);
        else if (act.kind === "contract_action") scanContractAction(act);
      }
    } else if (val.kind === "node") {
      visit(val.node);
    } else if (val.kind === "table_spec") {
      for (const col of val.columns) {
        if (col.header_node) visit(col.header_node);
        if (col.cell) visit(col.cell);
        if (col.static_cells) {
          for (const cell of col.static_cells) visit(cell);
        }
      }
    } else if (val.kind === "pane_grid_spec") {
      for (const pane of val.panes) visit(pane.body);
    } else if (val.kind === "chart_spec") {
      const exprs = [
        val.data_expr,
        val.labels_expr,
        ...val.series.flatMap((s) => [s.values_expr, s.x_values_expr, s.size_values_expr]),
      ];
      for (const e of exprs) {
        if (!e) continue;
        if (exprUsesLoopIndex(e, indexVar)) usesIndex = true;
        if (exprUsesLoopItem(e, itemVar)) usesItem = true;
      }
    }
  }

  function visit(n: IrNode): void {
    for (const val of Object.values(n.props)) {
      scanValue(val);
    }
    if (n.data_styles) {
      for (const rule of n.data_styles) {
        scanValue(rule.cond);
      }
    }
    for (const child of n.children) {
      if (child.kind === "loop_index") {
        if (child.var_name === indexVar) usesIndex = true;
      } else if (child.kind === "loop_item") {
        if (child.var_name === itemVar) usesItem = true;
      } else if (child.kind === "state") {
        if (child.index_var === indexVar) usesIndex = true;
      } else if (child.kind === "expr") {
        if (exprUsesLoopIndex(child.expr, indexVar)) usesIndex = true;
        if (exprUsesLoopItem(child.expr, itemVar)) usesItem = true;
      } else if (child.kind === "node") {
        visit(child.node);
      }
    }
  }

  visit(node);
  return { usesIndex, usesItem };
}

export function emitForIterExpr(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const each = node.props.each;
  if (
    !each ||
    (each.kind !== "state" && each.kind !== "expr" && each.kind !== "loop_item")
  ) {
    throw new StaticEvalError(
      `<For> requires each={state.items}, a nested loop list, or a computed expression.`,
    );
  }
  const bodyChild = node.children[0];
  if (!bodyChild || bodyChild.kind !== "node") {
    throw new StaticEvalError(`<For> requires a body widget node.`);
  }
  const itemVar = assertIdent(
    readString(node.props, "item_var", "For") ?? "item",
    "loop variable",
  );
  const indexVar = assertIdent(
    readString(node.props, "index_var", "For") ?? "index",
    "loop index",
  );

  let iterPrefix: string;
  let itemOwned = false;
  let itemLocalBorrow = false;

  if (each.kind === "expr") {
    const exprCode = emitIrExpr(each.expr, ctx);
    const isHoisted = Boolean(ctx.hoistPool?.isHoistedIdent(exprCode));
    iterPrefix = isHoisted
      ? `${exprCode}.iter()`
      : each.expr.kind === "method_call" || each.expr.kind === "op_call"
        ? `${exprCode}.into_iter()`
        : `(${exprCode}).into_iter()`;
    itemOwned = !isHoisted;
    itemLocalBorrow = isHoisted;
  } else if (each.kind === "loop_item") {
    iterPrefix = `${loopItemExpr(each.var_name, each.path)}.iter()`;
    const parentInfo = getLoopVarInfo(each.var_name, ctx);
    itemLocalBorrow = parentInfo.owned || parentInfo.localBorrow;
  } else {
    iterPrefix = `${emitStateValueExpr(each.path, ctx, each.source, each.index_var)}.iter()`;
  }

  const nextLoopVars = new Map(ctx.loopVars);
  nextLoopVars.set(itemVar, { owned: itemOwned, localBorrow: itemLocalBorrow });
  const innerCtx: EmitViewContext = {
    ...ctx,
    loopItemOwned: itemOwned,
    loopItemLocalBorrow: itemLocalBorrow,
    loopVars: nextLoopVars,
  };
  const bodyExpr = emitNode(bodyChild.node, innerCtx);
  const { usesIndex, usesItem } = scanLoopUsage(bodyChild.node, itemVar, indexVar);
  const itemPat = usesItem ? itemVar : `_${itemVar}`;
  if (usesIndex) {
    return `${iterPrefix}.enumerate().map(|(${indexVar}, ${itemPat})| iced::Element::from(${bodyExpr}))`;
  }
  return `${iterPrefix}.map(|${itemPat}| iced::Element::from(${bodyExpr}))`;
}

export function appendCollectionChildren(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let out = "";
  for (const child of children) {
    if (child.kind === "node" && child.node.tag === "Show") {
      const show = child.node;
      const cond = emitShowCondition(show, ctx);
      const thenIsFor =
        show.children.length === 1 &&
        show.children[0]?.kind === "node" &&
        show.children[0].node.tag === "For";
      const fallback = show.props.fallback;
      const elseIsFor = fallback?.kind === "node" && fallback.node.tag === "For";

      if (thenIsFor || elseIsFor) {
        const thenVec = thenIsFor
          ? `${emitForIterExpr((show.children[0] as { kind: "node"; node: IrNode }).node, ctx, emitNode)}.collect::<Vec<_>>()`
          : show.children.length === 0
            ? "Vec::new()"
            : `vec![${show.children.map((c) => `iced::Element::from(${emitChildAsWidget(c, "Show", ctx, emitNode)})`).join(", ")}]`;
        const elseVec = elseIsFor
          ? `${emitForIterExpr(fallback.node, ctx, emitNode)}.collect::<Vec<_>>()`
          : fallback && fallback.kind === "node"
            ? `vec![iced::Element::from(${emitNode(fallback.node, ctx)})]`
            : "Vec::new()";
        out += `.extend(if ${cond} { ${thenVec} } else { ${elseVec} })`;
      } else if (fallback && fallback.kind === "node") {
        const thenExpr = emitSingleOrColumnChildren(show.children, "Show", ctx, emitNode);
        const elseExpr = emitNode(fallback.node, ctx);
        out += `.push(if ${cond} { iced::Element::from(${thenExpr}) } else { iced::Element::from(${elseExpr}) })`;
      } else {
        const thenExpr = emitSingleOrColumnChildren(show.children, "Show", ctx, emitNode);
        out += `.extend(if ${cond} { Some(iced::Element::from(${thenExpr})) } else { None })`;
      }
    } else if (child.kind === "node" && child.node.tag === "For") {
      out += `.extend(${emitForIterExpr(child.node, ctx, emitNode)})`;
    } else {
      out += `.push(${emitChildAsWidget(child, parentTag, ctx, emitNode)})`;
    }
  }
  return out;
}

export function emitShowStandalone(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const cond = emitShowCondition(node, ctx);
  const thenExpr = emitSingleOrColumnChildren(node.children, "Show", ctx, emitNode);
  const fallback = node.props.fallback;
  if (fallback && fallback.kind === "node") {
    const elseExpr = emitNode(fallback.node, ctx);
    return `if ${cond} { iced::Element::from(${thenExpr}) } else { iced::Element::from(${elseExpr}) }`;
  }
  return `if ${cond} { iced::Element::from(${thenExpr}) } else { iced::widget::Space::new().into() }`;
}

export function emitStack(
  node: IrNode,
  kind: "Column" | "Row",
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let expr = `iced::widget::${kind}::new()${appendCollectionChildren(node.children, kind, ctx, emitNode)}`;

  const spacing = readNumber(node.props, "spacing", kind);
  if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;

  const padding = readPadding(node.props, "padding", kind);
  if (padding) expr += `.padding(${emitPadding(padding)})`;

  const width = readLength(node.props, "width", kind);
  if (width) expr += `.width(${emitLength(width)})`;

  const height = readLength(node.props, "height", kind);
  if (height) expr += `.height(${emitLength(height)})`;

  if (kind === "Column") {
    const maxWidth = readNumber(node.props, "max_width", kind);
    if (maxWidth !== undefined) expr += `.max_width(${formatFloat(maxWidth)})`;
    const alignX = readString(node.props, "align_x", kind);
    if (alignX) expr += `.align_x(${emitHorizontalAlign(alignX, kind)})`;
  } else {
    const alignY = readString(node.props, "align_y", kind);
    if (alignY) expr += `.align_y(${emitVerticalAlign(alignY, kind)})`;
  }

  const clip = readBool(node.props, "clip", kind);
  if (clip !== undefined) expr += `.clip(${clip})`;

  // `.wrap()` consumes `Row` and returns `Wrapping`, so it MUST be chained last.
  if (kind === "Row" && readBool(node.props, "wrap", kind) === true) {
    expr += ".wrap()";
  }

  return expr;
}

export function emitText(node: IrNode, ctx: EmitViewContext): string {
  if (
    readBool(node.props, "underline", "Text") === true ||
    readBool(node.props, "strikethrough", "Text") === true
  ) {
    return emitDecoratedTextAsRich(node, ctx);
  }
  const arg = emitTextChildren(node.children, "Text", ctx);
  let expr = `iced::widget::text(${arg})`;

  const size = readNumber(node.props, "size", "Text");
  if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;

  const lineHeight = readNumber(node.props, "line_height", "Text");
  if (lineHeight !== undefined) expr += `.line_height(${formatFloat(lineHeight)})`;

  const wrapping = readString(node.props, "wrapping", "Text");
  if (wrapping) expr += `.wrapping(${emitTextWrapping(wrapping, "Text")})`;

  const fontExpr = emitFontStruct(node.props, "Text");
  if (fontExpr) expr += `.font(${fontExpr})`;

  const color = readColor(node.props, "color", "Text");
  const rawDarkColor = node.dark?.props ? readColor(node.dark.props, "color", "Text") : undefined;
  const darkColor =
    rawDarkColor && (!color || !colorsEqual(rawDarkColor, color)) ? rawDarkColor : undefined;
  const pulse = isPulseAnimated(node);
  const colorTransition = hasColorTransition(node) && Boolean(color && darkColor);
  const dataRules = node.data_styles ?? [];
  const dataConds = dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const dataMut = dataConds
    ? emitTextDataStyleMutations(dataRules, dataConds.vars, "style")
    : null;
  const hasDataStyles = Boolean(dataMut && dataMut.stmts.length > 0);

  if (hasDataStyles && dataMut) {
    const needsIsDark = dataMut.needsIsDark || (Boolean(darkColor) && !colorTransition);
    const needsTheme = needsIsDark || pulse;
    const themeParam = needsTheme ? "theme: &iced::Theme" : "_theme: &iced::Theme";
    const lines: string[] = [];
    if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");
    if (colorTransition && color && darkColor) {
      lines.push(
        `let mut style = iced::widget::text::Style { color: Some(draki_lerp_color(${emitColor(color)}, ${emitColor(darkColor)}, anim.dark_t)) };`,
      );
    } else if (darkColor) {
      const lightOpt = color ? `Some(${emitColor(color)})` : "None";
      lines.push(
        `let mut style = iced::widget::text::Style { color: if is_dark { Some(${emitColor(darkColor)}) } else { ${lightOpt} } };`,
      );
    } else if (color) {
      lines.push(`let mut style = iced::widget::text::Style { color: Some(${emitColor(color)}) };`);
    } else {
      lines.push("let mut style = iced::widget::text::Style::default();");
    }
    lines.push(...dataMut.stmts);
    if (pulse) {
      lines.push(
        "style.color = Some(style.color.unwrap_or_else(|| theme.palette().text).scale_alpha(anim.pulse()));",
      );
    }
    lines.push("style");
    expr += `.style(move |${themeParam}| { ${lines.join(" ")} })`;
  } else if (colorTransition && color && darkColor) {
    const cExpr = pulse
      ? `draki_lerp_color(${emitColor(color)}, ${emitColor(darkColor)}, anim.dark_t).scale_alpha(anim.pulse())`
      : `draki_lerp_color(${emitColor(color)}, ${emitColor(darkColor)}, anim.dark_t)`;
    expr += `.style(move |_theme: &iced::Theme| iced::widget::text::Style { color: Some(${cExpr}) })`;
  } else if (pulse) {
    if (darkColor) {
      const lightExpr = color ? emitColor(color) : "theme.palette().text";
      expr += `.style(move |theme: &iced::Theme| iced::widget::text::Style { color: Some((if theme.extended_palette().is_dark { ${emitColor(darkColor)} } else { ${lightExpr} }).scale_alpha(anim.pulse())) })`;
    } else if (color) {
      expr += `.style(move |_theme: &iced::Theme| iced::widget::text::Style { color: Some(${emitColor(color)}.scale_alpha(anim.pulse())) })`;
    } else {
      expr += `.style(move |theme: &iced::Theme| iced::widget::text::Style { color: Some(theme.palette().text.scale_alpha(anim.pulse())) })`;
    }
  } else if (darkColor) {
    const lightOpt = color ? `Some(${emitColor(color)})` : "None";
    const darkOpt = `Some(${emitColor(darkColor)})`;
    expr += `.style(|theme: &iced::Theme| iced::widget::text::Style { color: if theme.extended_palette().is_dark { ${darkOpt} } else { ${lightOpt} } })`;
  } else if (color) {
    expr += `.color(${emitColor(color)})`;
  }

  const width = readLength(node.props, "width", "Text");
  if (width) expr += `.width(${emitLength(width)})`;

  const height = readLength(node.props, "height", "Text");
  if (height) expr += `.height(${emitLength(height)})`;

  const alignX = readString(node.props, "align_x", "Text");
  if (alignX) expr += `.align_x(${emitTextAlign(alignX, "Text")})`;

  const alignY = readString(node.props, "align_y", "Text");
  if (alignY) expr += `.align_y(${emitVerticalAlign(alignY, "Text")})`;

  return dataConds && hasDataStyles && dataMut
    ? wrapWithDataConds(expr, dataConds.lets, dataMut.usedIndices)
    : expr;
}

export function emitScrollArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const content = emitSingleOrColumnChildren(node.children, "ScrollArea", ctx, emitNode);
  let expr = `iced::widget::scrollable(${content})`;
  const widgetId = readString(node.props, "id", "ScrollArea");
  if (widgetId) expr += `.id(iced::widget::Id::new(${escapeRustString(widgetId)}))`;
  const onScroll = node.props.on_scroll;
  if (onScroll) {
    let argExpr = "vp.absolute_offset().y";
    if (onScroll.kind === "local_setter") {
      const decl = ctx.autoMessages?.decls.find((d) => d.id === onScroll.field);
      if (decl?.kind === "int") {
        argExpr = "vp.absolute_offset().y as i32";
      } else if (decl?.kind === "string") {
        argExpr = "vp.absolute_offset().y.to_string()";
      }
    }
    expr += `.on_scroll(${emitPayloadMessageClosure(onScroll, "ScrollArea", "onScroll", ctx, argExpr, "vp")})`;
  }
  const width = readLength(node.props, "width", "ScrollArea");
  if (width) expr += `.width(${emitLength(width)})`;
  const height = readLength(node.props, "height", "ScrollArea");
  if (height) expr += `.height(${emitLength(height)})`;
  expr += emitScrollAreaStyle(node);
  return expr;
}

export function emitSpacer(node: IrNode): string {
  let expr = "iced::widget::Space::new()";
  const width = readLength(node.props, "width", "Spacer");
  const height = readLength(node.props, "height", "Spacer");
  if (!width && !height) {
    expr += ".width(iced::Length::Fill)";
  } else {
    if (width) expr += `.width(${emitLength(width)})`;
    if (height) expr += `.height(${emitLength(height)})`;
  }
  return expr;
}

export function emitDivider(node: IrNode): string {
  const orientation = readString(node.props, "orientation", "Divider") ?? "horizontal";
  const thickness = readNumber(node.props, "thickness", "Divider") ?? 1;
  return `iced::widget::rule::${orientation === "vertical" ? "vertical" : "horizontal"}(${formatIntOrFloat(thickness)})`;
}
