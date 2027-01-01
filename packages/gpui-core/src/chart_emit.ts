import {
  emitChartSpecRust,
  StaticEvalError,
  type IrNode,
  type IrValue,
} from "@draki/core";
import {
  emitAppMessageExpr,
  emitPayloadAppMessageBinding,
  isUnitActionValue,
} from "./emit/actions.ts";
import { allocElementIdExpr, type EmitViewContext } from "./emit/context.ts";
import { emitIrExpr } from "./emit/expr.ts";
import { escapeRustString, formatFloat, readLength } from "./emit/primitives.ts";

const NS = "draki_gpui_core::chart";

function emitGpuiChartClickClosure(val: IrValue, ctx: EmitViewContext): string {
  if (isUnitActionValue(val)) {
    const msgExpr = emitAppMessageExpr(val, "Chart", "onPointClick", ctx);
    return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
  }
  let payloadExpr = "__ev.label";
  if (val.kind === "local_setter" && val.valueKind === "number") {
    const decl = ctx.autoMessages?.decls.find((d) => d.id === val.field);
    payloadExpr = decl?.kind === "int" ? "__ev.point_index as i32" : "__ev.value";
  }
  const { preLet, msgExpr } = emitPayloadAppMessageBinding(
    val,
    "Chart",
    "onPointClick",
    ctx,
    payloadExpr,
  );
  return `{ let __draki_app = cx.entity(); ${preLet}move |__ev: ${NS}::ChartClickEvent, window, cx| { let __draki_msg = ${msgExpr}; __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg, window, cx)); } }`;
}

export function emitChart(node: IrNode, ctx: EmitViewContext): string {
  const spec = node.props.chart_spec;
  if (!spec || spec.kind !== "chart_spec") {
    throw new StaticEvalError(`<Chart> missing compiled chart specification.`);
  }

  const chartSpecRust = emitChartSpecRust(NS, spec, ctx, emitIrExpr, "clone");
  const idExpr = allocElementIdExpr("chart", undefined, ctx, node.debug?.uid);
  let expr = `${NS}::DrakiChart::new(${idExpr}, ${chartSpecRust}, theme_mode.is_dark())`;

  const width = readLength(node.props, "width", "Chart");
  if (width) {
    if (width.mode === "fixed") expr += `.width(gpui::px(${formatFloat(width.value)}))`;
    else if (width.mode === "fill") expr += ".width_fill()";
    else if (width.mode === "shrink") expr += ".width_shrink()";
    else if (width.mode === "portion") expr += `.width_portion(${formatFloat(width.value)})`;
  }
  const height = readLength(node.props, "height", "Chart");
  if (height) {
    if (height.mode === "fixed") expr += `.height(gpui::px(${formatFloat(height.value)}))`;
    else if (height.mode === "fill") expr += ".height_fill()";
    else if (height.mode === "shrink") expr += ".height_shrink()";
    else if (height.mode === "portion") expr += `.height_portion(${formatFloat(height.value)})`;
  } else {
    expr += `.height(gpui::px(220.0_f32))`;
  }
  const chartDebugId =
    ctx.devtools && node.debug
      ? node.debug.uid && node.debug.uid > 0
        ? `u:${node.debug.uid}`
        : node.debug.id
      : undefined;
  if (chartDebugId) {
    expr += `.with_debug_id(${escapeRustString(chartDebugId)})`;
  }
  const onPointClick = node.props.on_point_click;
  if (onPointClick) {
    expr += `.on_point_click(${emitGpuiChartClickClosure(onPointClick, ctx)})`;
  }
  return `${expr}.into_any_element()`;
}
