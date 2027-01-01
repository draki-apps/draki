import {
  emitChartSpecRust,
  StaticEvalError,
  type IrNode,
  type IrValue,
} from "@draki/core";
import type { EmitViewContext } from "./emit/context.ts";
import { emitIrExpr } from "./emit/expr.ts";
import { emitPayloadMessageClosure, emitUnitMessageExpr } from "./emit/messages.ts";
import { emitLength, escapeRustString, readLength } from "./emit/primitives.ts";

const NS = "draki_iced_core::chart";

function isUnitChartAction(val: IrValue): boolean {
  return (
    val.kind === "router_action" ||
    val.kind === "route_action" ||
    val.kind === "theme_action" ||
    val.kind === "local_action" ||
    val.kind === "combined_action" ||
    (val.kind === "contract_action" && ((val.args && val.args.length > 0) || !val.acceptsPayload))
  );
}

function emitChartClickHandler(val: IrValue, ctx: EmitViewContext): string {
  if (isUnitChartAction(val)) {
    const unitMsg = emitUnitMessageExpr(val, "Chart", "onPointClick", ctx);
    return `{ let __draki_msg = ${unitMsg}; move |_| __draki_msg.clone() }`;
  }
  let argExpr = "v.label";
  if (val.kind === "local_setter" && val.valueKind === "number") {
    const decl = ctx.autoMessages?.decls.find((d) => d.id === val.field);
    argExpr = decl?.kind === "int" ? "v.point_index as i32" : "v.value";
  }
  return emitPayloadMessageClosure(val, "Chart", "onPointClick", ctx, argExpr);
}

export function emitChart(node: IrNode, ctx: EmitViewContext): string {
  const spec = node.props.chart_spec;
  if (!spec || spec.kind !== "chart_spec") {
    throw new StaticEvalError(`<Chart> missing compiled chart specification.`);
  }

  const chartSpecRust = emitChartSpecRust(NS, spec, ctx, emitIrExpr, "clone");
  let programExpr = `${NS}::DrakiChartProgram::new(${chartSpecRust})`;
  const chartDebugId =
    ctx.devtools && node.debug
      ? node.debug.uid && node.debug.uid > 0
        ? `u:${node.debug.uid}`
        : node.debug.id
      : undefined;
  if (chartDebugId) {
    programExpr += `.with_debug_id(${escapeRustString(chartDebugId)})`;
  }
  const onPointClick = node.props.on_point_click;
  if (onPointClick) {
    programExpr += `.on_point_click(${emitChartClickHandler(onPointClick, ctx)})`;
  }

  let expr = `iced::widget::canvas(${programExpr})`;
  const width = readLength(node.props, "width", "Chart");
  expr += `.width(${width ? emitLength(width) : "iced::Length::Fill"})`;
  const height = readLength(node.props, "height", "Chart");
  expr += `.height(${height ? emitLength(height) : "iced::Length::Fixed(220.0_f32)"})`;
  return expr;
}
