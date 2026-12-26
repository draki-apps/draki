import {
  StaticEvalError,
  toSnakeCase,
  type IrChartSpec,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { applyTuiStyles } from "../style_emit.ts";
import { emitAppMessageExpr, emitValueCallbackExpr } from "./actions.ts";
import {
  allocWidgetIdExpr,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import { emitIrExpr } from "./expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitOwnedStringExpr,
} from "./messages.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  readNumber,
  readString,
  statePathExpr,
} from "./primitives.ts";
import { emitSingleOrColNode } from "./widgets_basic.ts";

export function emitInput(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", "Input");
  const idExpr = allocWidgetIdExpr("input", explicitId, ctx);
  const valueExpr = emitOwnedStringExpr(node.props.value, ctx);
  const placeholderExpr = emitOwnedStringExpr(node.props.placeholder, ctx);
  const onChangeExpr = emitValueCallbackExpr(
    node.props.on_change,
    "Input",
    "onChange",
    ctx,
    "String",
  );
  const onSubmitExpr = node.props.on_submit
    ? `Some(${emitAppMessageExpr(node.props.on_submit, "Input", "onSubmit", ctx)})`
    : "None";

  let base = `draki_tui_core::input(${idExpr}, ${valueExpr}, ${placeholderExpr}, ${onChangeExpr}, ${onSubmitExpr})`;
  if (node.props.secure) {
    base += `.masked(${emitBoolExpr(node.props.secure, ctx, "secure")})`;
  }
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) {
    base += `.disabled(${disabledExpr})`;
  }
  return applyTuiStyles(base, node, ctx, { disabledExpr });
}

export function emitTextEditor(node: IrNode, ctx: EmitViewContext): string {
  const idExpr = allocWidgetIdExpr("editor", undefined, ctx);
  const contentVal = node.props.content;
  const valueExpr = contentVal
    ? emitOwnedStringExpr(contentVal, ctx)
    : escapeRustString(readString(node.props, "initial_value", "TextEditor") ?? "");
  const onActionExpr = emitValueCallbackExpr(
    node.props.on_action,
    "TextEditor",
    "onAction",
    ctx,
    "String",
  );

  let base = `draki_tui_core::text_editor(${idExpr}, ${valueExpr}, ${onActionExpr})`;
  if (node.props.placeholder) {
    base += `.placeholder(${emitOwnedStringExpr(node.props.placeholder, ctx)})`;
  }
  return applyTuiStyles(base, node, ctx);
}

export function emitCheckbox(node: IrNode, ctx: EmitViewContext): string {
  const labelExpr = emitOwnedStringExpr(node.props.label, ctx);
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : "false";
  const onToggleExpr = emitValueCallbackExpr(
    node.props.on_toggle,
    "Checkbox",
    "onToggle",
    ctx,
    "bool",
  );
  let base = `draki_tui_core::checkbox(${labelExpr}, ${checkedExpr}, ${onToggleExpr})`;
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) base += `.disabled(${disabledExpr})`;
  return applyTuiStyles(base, node, ctx, { disabledExpr });
}

export function emitSwitch(node: IrNode, ctx: EmitViewContext): string {
  const labelExpr = emitOwnedStringExpr(node.props.label, ctx);
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : "false";
  const onToggleExpr = emitValueCallbackExpr(
    node.props.on_toggle,
    "Switch",
    "onToggle",
    ctx,
    "bool",
  );
  let base = `draki_tui_core::switch(${labelExpr}, ${checkedExpr}, ${onToggleExpr})`;
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) base += `.disabled(${disabledExpr})`;
  return applyTuiStyles(base, node, ctx, { disabledExpr });
}

export function emitSlider(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Slider") ?? 0;
  const max = readNumber(node.props, "max", "Slider") ?? 100;
  const step = readNumber(node.props, "step", "Slider") ?? 1;
  const valExpr = emitFloatValueExpr(node.props.value, ctx);
  const onChangeExpr = emitValueCallbackExpr(
    node.props.on_change,
    "Slider",
    "onChange",
    ctx,
    "f32",
  );
  const base = `draki_tui_core::slider(${valExpr}, ${formatFloat(min)}, ${formatFloat(max)}, ${formatFloat(step)}, ${onChangeExpr})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitProgress(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Progress") ?? 0;
  const max = readNumber(node.props, "max", "Progress") ?? 100;
  const valExpr = emitFloatValueExpr(node.props.value, ctx);
  const base = `draki_tui_core::progress(${valExpr}, ${formatFloat(min)}, ${formatFloat(max)})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitStringVecExpr(val: IrValue | undefined, ctx: EmitViewContext): string {
  if (!val) return "Vec::new()";
  if (val.kind === "string_list") {
    return `vec![${val.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
  }
  if (val.kind === "state") {
    return `${statePathExpr(val.path, ctx, val.source)}.iter().map(ToString::to_string).collect::<Vec<String>>()`;
  }
  if (val.kind === "expr") {
    const code = emitIrExpr(val.expr, ctx);
    return ctx.hoistPool?.isHoistedIdent(code)
      ? `${code}.iter().map(ToString::to_string).collect::<Vec<String>>()`
      : `(${code}).into_iter().map(|v| v.to_string()).collect::<Vec<String>>()`;
  }
  throw new StaticEvalError(`Expected string list or state/expr binding, got "${val.kind}".`);
}

export function emitSelect(node: IrNode, ctx: EmitViewContext): string {
  const optionsExpr = emitStringVecExpr(node.props.options, ctx);
  const selectedExpr = node.props.value
    ? `Some((${emitOwnedStringExpr(node.props.value, ctx)}).to_string())`
    : "None";
  const handler = node.props.on_change ?? node.props.on_select;
  const onSelectExpr = emitValueCallbackExpr(handler, "Select", "onChange", ctx, "String");

  let base = `draki_tui_core::select(${optionsExpr}, ${selectedExpr}, ${onSelectExpr})`;
  if (node.props.placeholder) {
    base += `.placeholder(${emitOwnedStringExpr(node.props.placeholder, ctx)})`;
  }
  return applyTuiStyles(base, node, ctx);
}

export function emitRadio(node: IrNode, ctx: EmitViewContext): string {
  const labelExpr = emitOwnedStringExpr(node.props.label, ctx);
  const valueExpr = emitOwnedStringExpr(node.props.value, ctx);
  const selectedCond = node.props.selected
    ? `AsRef::<str>::as_ref(&(${emitAsStrExpr(node.props.selected, ctx)})) == AsRef::<str>::as_ref(&(${emitAsStrExpr(node.props.value, ctx)}))`
    : "false";
  const handler = node.props.on_select ?? node.props.on_change;
  const onSelectExpr = emitValueCallbackExpr(handler, "Radio", "onSelect", ctx, "String");
  const base = `draki_tui_core::radio(${labelExpr}, ${valueExpr}, ${selectedCond}, ${onSelectExpr})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitTable(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.table_spec;
  if (!spec || spec.kind !== "table_spec") {
    throw new StaticEvalError(`<Table> is missing lowered table_spec.`);
  }

  const headerExprs = spec.columns.map((col) =>
    col.header_node
      ? `draki_tui_core::TuiNode::<AppMessage>::plain_text(&(${emitNode(col.header_node, ctx)}))`
      : `${escapeRustString(col.header_text ?? "")}.to_string()`,
  );

  let rowsExpr: string;
  if (spec.rows_state) {
    const depth = ctx.loopIndexVars?.length ?? 0;
    const idxVar = depth === 0 ? "index" : `index_${depth}`;
    const innerCtx: EmitViewContext = {
      ...ctx,
      loopIndexVars: [...(ctx.loopIndexVars ?? []), idxVar],
      loopItemOwned: false,
      loopItemLocalBorrow: false,
    };
    const cellExprs = spec.columns.map((col) =>
      col.cell
        ? `draki_tui_core::TuiNode::<AppMessage>::plain_text(&(${emitNode(col.cell, innerCtx)}))`
        : "String::new()",
    );
    const rowsRoot = toSnakeCase(spec.rows_state[0] ?? "");
    const rowsSource =
      spec.rows_state_source ??
      (spec.rows_state.length === 1 &&
      ctx.autoMessages?.decls.some((d) => toSnakeCase(d.id) === rowsRoot)
        ? "ui"
        : ctx.dataReceiver
          ? "data"
          : undefined);
    const iter = `${statePathExpr(spec.rows_state, ctx, rowsSource)}.iter()`;
    rowsExpr = `{ let mut __rows: Vec<Vec<String>> = Vec::new(); #[allow(unused_variables)] for (${idxVar}, row) in (${iter}).enumerate() { __rows.push(vec![${cellExprs.join(", ")}]); } __rows }`;
  } else {
    const count = spec.static_row_count ?? 0;
    const rows: string[] = [];
    for (let r = 0; r < count; r++) {
      const cellExprs = spec.columns.map((col) => {
        const cellNode = col.static_cells?.[r];
        return cellNode
          ? `draki_tui_core::TuiNode::<AppMessage>::plain_text(&(${emitNode(cellNode, ctx)}))`
          : "String::new()";
      });
      rows.push(`vec![${cellExprs.join(", ")}]`);
    }
    rowsExpr = `vec![${rows.join(", ")}]`;
  }

  const base = `draki_tui_core::table(vec![${headerExprs.join(", ")}], ${rowsExpr})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitTooltip(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const child = emitSingleOrColNode(node.children, "Tooltip", ctx, emitNode);
  const content = node.props.content;
  const tipExpr =
    content && content.kind === "node"
      ? `draki_tui_core::TuiNode::<AppMessage>::plain_text(&(${emitNode(content.node, ctx)}))`
      : emitOwnedStringExpr(content, ctx);
  const base = `draki_tui_core::tooltip(${child}, ${tipExpr})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitMarkdown(node: IrNode, ctx: EmitViewContext): string {
  let sourceExpr: string;
  if (node.props.source) {
    sourceExpr = emitOwnedStringExpr(node.props.source, ctx);
  } else if (node.props.items?.kind === "state") {
    sourceExpr = `${statePathExpr(node.props.items.path, ctx, node.props.items.source)}.clone()`;
  } else if (node.props.content?.kind === "string") {
    sourceExpr = escapeRustString(node.props.content.value);
  } else {
    sourceExpr = `""`;
  }
  return applyTuiStyles(`draki_tui_core::markdown(${sourceExpr})`, node, ctx);
}

export function emitMouseArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const child = emitSingleOrColNode(node.children, "MouseArea", ctx, emitNode);
  const onPress = node.props.on_press
    ? `Some(${emitAppMessageExpr(node.props.on_press, "MouseArea", "onClick", ctx)})`
    : "None";
  let base = `draki_tui_core::mouse_area(${child}, ${onPress})`;
  if (node.props.on_right_press) {
    base += `.on_right_press(${emitAppMessageExpr(node.props.on_right_press, "MouseArea", "onRightClick", ctx)})`;
  }
  return applyTuiStyles(base, node, ctx);
}

function emitChartValuesU64(
  spec: IrChartSpec,
  ctx: EmitViewContext,
): { titleExpr: string; labelsExpr: string; valuesExpr: string } {
  const firstSeries = spec.series[0];
  const titleExpr = firstSeries?.label
    ? `Some(${escapeRustString(firstSeries.label)}.to_string())`
    : "None";
  const dataRecv = spec.data_expr ? emitIrExpr(spec.data_expr, ctx) : undefined;

  let labelsExpr = "Vec::new()";
  if (spec.labels) {
    labelsExpr = `vec![${spec.labels.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
  } else if (spec.labels_expr) {
    const e = emitIrExpr(spec.labels_expr, ctx);
    labelsExpr = `${e}.iter().map(ToString::to_string).collect::<Vec<String>>()`;
  } else if (dataRecv && spec.label_key) {
    const keyIdent = assertIdent(toSnakeCase(spec.label_key), "chart labelKey");
    labelsExpr = `${dataRecv}.iter().map(|r| r.${keyIdent}.to_string()).collect::<Vec<String>>()`;
  }

  let valuesExpr = "Vec::new()";
  if (firstSeries) {
    if (firstSeries.values) {
      const nums = firstSeries.values.map((v) => {
        if (v === null || !Number.isFinite(v) || v <= 0) return "0u64";
        return `${Math.min(Number.MAX_SAFE_INTEGER, Math.round(v))}u64`;
      });
      valuesExpr = `vec![${nums.join(", ")}]`;
    } else if (firstSeries.values_expr) {
      const e = emitIrExpr(firstSeries.values_expr, ctx);
      valuesExpr = `${e}.iter().map(|v| (*v as f64).max(0.0).round() as u64).collect::<Vec<u64>>()`;
    } else if (dataRecv && firstSeries.data_key) {
      const keyIdent = assertIdent(toSnakeCase(firstSeries.data_key), "chart dataKey");
      valuesExpr = `${dataRecv}.iter().map(|r| (r.${keyIdent} as f64).max(0.0).round() as u64).collect::<Vec<u64>>()`;
    }
  }

  return { titleExpr, labelsExpr, valuesExpr };
}

export function emitChart(node: IrNode, ctx: EmitViewContext): string {
  const spec = node.props.chart_spec;
  if (!spec || spec.kind !== "chart_spec") {
    throw new StaticEvalError(`<Chart> missing compiled chart specification.`);
  }
  const kind =
    spec.chart_type === "bar" || spec.chart_type === "combo" || spec.chart_type === "donut"
      ? "draki_tui_core::TuiChartKind::Bar"
      : "draki_tui_core::TuiChartKind::Sparkline";
  const { titleExpr, labelsExpr, valuesExpr } = emitChartValuesU64(spec, ctx);
  const base = `draki_tui_core::chart(${titleExpr}, ${kind}, ${labelsExpr}, ${valuesExpr})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitPaneGrid(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.pane_grid_spec;
  if (!spec || spec.kind !== "pane_grid_spec") {
    throw new StaticEvalError(`<PaneGrid> is missing lowered pane_grid_spec.`);
  }
  const axis = readString(node.props, "axis", "PaneGrid") ?? "vertical";
  const panes = spec.panes.map((pane) => {
    const body = emitNode(pane.body, ctx);
    return pane.title
      ? `draki_tui_core::tui_box(Some(${escapeRustString(pane.title)}.to_string()), draki_tui_core::TuiBorder::Plain, ${body})`
      : body;
  });
  const containerFn = axis === "horizontal" ? "draki_tui_core::column" : "draki_tui_core::row";
  return applyTuiStyles(`${containerFn}(vec![${panes.join(", ")}])`, node, ctx);
}

export function emitComboBox(node: IrNode, ctx: EmitViewContext): string {
  const adapted: IrNode = {
    ...node,
    tag: "Select",
    props: {
      ...node.props,
      options: (node.props.options ?? node.props.state) as IrValue,
    },
  };
  return emitSelect(adapted, ctx);
}

export function emitQrCode(node: IrNode, ctx: EmitViewContext): string {
  const payload = node.props.data
    ? emitOwnedStringExpr(node.props.data, ctx)
    : emitOwnedStringExpr(node.props.value, ctx);
  const base = `draki_tui_core::tui_box(Some("QR".to_string()), draki_tui_core::TuiBorder::Plain, draki_tui_core::text(${payload}))`;
  return applyTuiStyles(base, node, ctx);
}

export function emitImageFallback(node: IrNode, ctx: EmitViewContext): string {
  const src = node.props.src;
  const label = src?.kind === "image_asset" ? `[Image: ${src.file_name}]` : "[Image]";
  return applyTuiStyles(`draki_tui_core::text(${escapeRustString(label)})`, node, ctx);
}

export function emitSvgFallback(node: IrNode, ctx: EmitViewContext): string {
  return applyTuiStyles(`draki_tui_core::text("◆")`, node, ctx);
}

export function emitLottieFallback(node: IrNode, ctx: EmitViewContext): string {
  return applyTuiStyles(`draki_tui_core::text("[Animation]")`, node, ctx);
}
