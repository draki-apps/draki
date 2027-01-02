import { StaticEvalError, type IrNode } from "@draki/core";
import type { EmitViewContext, NodeEmitter } from "./context.ts";
import { emitDynamicScaleFactorExpr, wrapWithPreludeLets } from "./dynamic_style.ts";
import { emitFloatValueExpr, emitPayloadMessageClosure } from "./messages.ts";
import {
  emitHorizontalAlign,
  emitLength,
  emitVerticalAlign,
  escapeRustString,
  formatFloat,
  formatIntOrFloat,
  readLength,
  readNumber,
  readPadding,
  statePathExpr,
} from "./primitives.ts";
import { OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT } from "./outline.ts";
import { emitSingleOrColumnChildren, maybeOutlineIcedNode } from "./widgets_basic.ts";

export function emitOpaque(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const child = emitSingleOrColumnChildren(node.children, "Opaque", { ...ctx, parentAxis: "column" }, emitNode);
  return `iced::widget::opaque(${child})`;
}

export function emitFloat(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const child = emitSingleOrColumnChildren(node.children, "Float", { ...ctx, parentAxis: "column" }, emitNode);
  let expr = `iced::widget::float(${child})`;
  const dyn = node.dynamic_styles;
  const lets: string[] = [];

  const dynScale = emitDynamicScaleFactorExpr(dyn, node.dynamic_dark_styles, ctx);
  const scale = readNumber(node.props, "scale", "Float");
  if (dynScale) expr += `.scale(${dynScale})`;
  else if (scale !== undefined) expr += `.scale(${formatFloat(scale)})`;

  const tx = readNumber(node.props, "translate_x", "Float");
  const ty = readNumber(node.props, "translate_y", "Float");
  if (dyn?.translate_x || dyn?.translate_y) {
    const txExpr = dyn?.translate_x
      ? emitFloatValueExpr(dyn.translate_x, ctx)
      : formatFloat(tx ?? 0);
    const tyExpr = dyn?.translate_y
      ? emitFloatValueExpr(dyn.translate_y, ctx)
      : formatFloat(ty ?? 0);
    lets.push(`let __draki_dyn_tx: f32 = ${txExpr};`);
    lets.push(`let __draki_dyn_ty: f32 = ${tyExpr};`);
    expr += ".translate(move |_, _| iced::Vector::new(__draki_dyn_tx, __draki_dyn_ty))";
  } else if (tx !== undefined || ty !== undefined) {
    expr += `.translate(|_, _| iced::Vector::new(${formatFloat(tx ?? 0)}, ${formatFloat(ty ?? 0)}))`;
  }

  return wrapWithPreludeLets(expr, lets);
}

export function emitTable(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.table_spec;
  if (!spec || spec.kind !== "table_spec") {
    throw new StaticEvalError(`<Table> missing compiled table_spec.`);
  }

  const colExprs = spec.columns.map((col) => {
    const headerExpr = col.header_node
      ? maybeOutlineIcedNode(col.header_node, ctx, emitNode)
      : `iced::widget::text(${escapeRustString(col.header_text ?? "")})`;

    let viewClosure: string;
    if (spec.rows_state) {
      const innerCtx: EmitViewContext = { ...ctx, inLocalScope: true, inlineChainDepth: 0 };
      const cellExpr = maybeOutlineIcedNode(
        col.cell!,
        innerCtx,
        emitNode,
        OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT,
      );
      viewClosure = `|row| iced::Element::from(${cellExpr})`;
    } else {
      const cells = col.static_cells ?? [];
      const arms = cells
        .map(
          (cellNode, idx) =>
            `${idx} => iced::Element::from(${maybeOutlineIcedNode(cellNode, ctx, emitNode)})`,
        )
        .join(", ");
      viewClosure = `|row_idx: usize| match row_idx { ${arms}${arms ? ", " : ""}_ => iced::widget::Space::new().into() }`;
    }

    let colExpr = `iced::widget::table::column(${headerExpr}, ${viewClosure})`;
    if (col.width) colExpr += `.width(${emitLength(col.width)})`;
    if (col.align_x) colExpr += `.align_x(${emitHorizontalAlign(col.align_x, "Table")})`;
    if (col.align_y) colExpr += `.align_y(${emitVerticalAlign(col.align_y, "Table")})`;
    return colExpr;
  });

  const rowsExpr = spec.rows_state
    ? `${statePathExpr(spec.rows_state, ctx, spec.rows_state_source)}.iter()`
    : `0usize..${spec.static_row_count ?? 0}`;

  let expr = `iced::widget::table([${colExprs.join(", ")}], ${rowsExpr})`;

  const width = readLength(node.props, "width", "Table", ctx.parentAxis);
  if (width) expr += `.width(${emitLength(width)})`;

  const padding = readPadding(node.props, "padding", "Table");
  if (padding) {
    if (padding.top === padding.left && padding.top === padding.right && padding.top === padding.bottom) {
      expr += `.padding(${formatFloat(padding.top)})`;
    } else {
      expr += `.padding_x(${formatFloat(padding.left)}).padding_y(${formatFloat(padding.top)})`;
    }
  }

  const paddingX = readNumber(node.props, "padding_x", "Table");
  if (paddingX !== undefined) expr += `.padding_x(${formatFloat(paddingX)})`;

  const paddingY = readNumber(node.props, "padding_y", "Table");
  if (paddingY !== undefined) expr += `.padding_y(${formatFloat(paddingY)})`;

  const sep = readNumber(node.props, "separator", "Table");
  if (sep !== undefined) expr += `.separator(${formatFloat(sep)})`;

  const sepX = readNumber(node.props, "separator_x", "Table");
  if (sepX !== undefined) expr += `.separator_x(${formatFloat(sepX)})`;

  const sepY = readNumber(node.props, "separator_y", "Table");
  if (sepY !== undefined) expr += `.separator_y(${formatFloat(sepY)})`;

  return expr;
}

export function emitPaneGrid(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.pane_grid_spec;
  if (!spec || spec.kind !== "pane_grid_spec") {
    throw new StaticEvalError(`<PaneGrid> missing compiled pane_grid_spec.`);
  }
  const stateProp = node.props.state;
  if (!stateProp || stateProp.kind !== "state") {
    throw new StaticEvalError(`<PaneGrid> missing pane_grid::State binding.`);
  }

  const stateRef = `&${statePathExpr(stateProp.path, ctx, stateProp.source)}`;
  const bodyArms = spec.panes
    .map((p, idx) => `${idx} => iced::Element::from(${maybeOutlineIcedNode(p.body, ctx, emitNode)})`)
    .join(", ");

  const hasAnyTitle = spec.panes.some((p) => p.title !== undefined);
  let contentExpr: string;
  if (hasAnyTitle) {
    const titleArms = spec.panes
      .map((p, idx) =>
        p.title !== undefined
          ? `${idx} => content.title_bar(iced::widget::pane_grid::TitleBar::new(iced::widget::text(${escapeRustString(p.title)}).size(13)).padding(6))`
          : `${idx} => content`,
      )
      .join(", ");
    contentExpr = `{ let body: iced::Element<'_, _> = match *pane_idx { ${bodyArms}, _ => iced::widget::Space::new().into() }; let content = iced::widget::pane_grid::Content::new(body); match *pane_idx { ${titleArms}, _ => content } }`;
  } else {
    contentExpr = `{ let body: iced::Element<'_, _> = match *pane_idx { ${bodyArms}, _ => iced::widget::Space::new().into() }; iced::widget::pane_grid::Content::new(body) }`;
  }

  let expr = `iced::widget::pane_grid(${stateRef}, |_pane, pane_idx, _is_maximized| ${contentExpr})`;

  const spacing = readNumber(node.props, "spacing", "PaneGrid");
  if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;

  const width = readLength(node.props, "width", "PaneGrid", ctx.parentAxis);
  if (width) expr += `.width(${emitLength(width)})`;

  const height = readLength(node.props, "height", "PaneGrid", ctx.parentAxis);
  if (height) expr += `.height(${emitLength(height)})`;

  const onResize = node.props.on_resize;
  if (onResize) {
    expr += `.on_resize(10, ${emitPayloadMessageClosure(onResize, "PaneGrid", "onResize", ctx)})`;
  }

  const onDrag = node.props.on_drag;
  if (onDrag) {
    expr += `.on_drag(${emitPayloadMessageClosure(onDrag, "PaneGrid", "onDrag", ctx)})`;
  }

  return expr;
}
