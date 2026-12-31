import { emitChartSpecRust, StaticEvalError, type IrNode } from "@draki/core";
import { emitAppMessageExpr, emitWebValueCallback, isUnitActionValue } from "./emit/actions.ts";
import type { EmitViewContext } from "./emit/context.ts";
import { emitIrExpr } from "./emit/expr.ts";
import { formatFloat, readLength } from "./emit/primitives.ts";
import { applyWebStyles } from "./style_emit.ts";

const NS = "draki_web_core::draki_chart";

/** Emits a `draki_web_core::chart(draki_chart::ChartSpec { ... }, width, height)` expression. */
export function emitChart(node: IrNode, ctx: EmitViewContext): string {
  const spec = node.props.chart_spec;
  if (!spec || spec.kind !== "chart_spec") {
    throw new StaticEvalError(`<Chart> missing compiled chart specification.`);
  }

  const chartSpecRust = emitChartSpecRust(NS, spec, ctx, emitIrExpr, "stringify");
  const width = readLength(node.props, "width", "Chart");
  const widthPx = width && width.mode === "fixed" ? width.value : 480;
  const height = readLength(node.props, "height", "Chart");
  const heightPx = height && height.mode === "fixed" ? height.value : 240;

  let base = `draki_web_core::chart(${chartSpecRust}, ${formatFloat(widthPx)}, ${formatFloat(heightPx)})`;
  const onPointClick = node.props.on_point_click;
  if (onPointClick) {
    if (isUnitActionValue(onPointClick)) {
      base += `.on_click(${emitAppMessageExpr(onPointClick, "Chart", "onPointClick", ctx)})`;
    } else if (onPointClick.kind === "local_setter" && onPointClick.valueKind === "number") {
      base += `.on_slide(${emitWebValueCallback(onPointClick, "Chart", "onPointClick", ctx, "f32")})`;
    } else {
      base += `.on_select(${emitWebValueCallback(onPointClick, "Chart", "onPointClick", ctx, "String")})`;
    }
  }
  return applyWebStyles(base, node, ctx);
}
