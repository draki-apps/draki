import {
  StaticEvalError,
  toSnakeCase,
  type IrChartSpec,
  type IrNode,
} from "@draki/core";
import type { EmitViewContext } from "./emit/context.ts";
import { emitIrExpr } from "./emit/expr.ts";
import {
  assertIdent,
  emitColor,
  emitLength,
  escapeRustString,
  formatFloat,
  readLength,
} from "./emit/primitives.ts";

function emitChartKind(kind: IrChartSpec["chart_type"]): string {
  switch (kind) {
    case "line": return "draki_iced_core::chart::DrakiChartKind::Line";
    case "area": return "draki_iced_core::chart::DrakiChartKind::Area";
    case "bar": return "draki_iced_core::chart::DrakiChartKind::Bar";
    case "donut": return "draki_iced_core::chart::DrakiChartKind::Donut";
    case "sparkline": return "draki_iced_core::chart::DrakiChartKind::Sparkline";
  }
}

export function emitChart(node: IrNode, ctx: EmitViewContext): string {
  const spec = node.props.chart_spec;
  if (!spec || spec.kind !== "chart_spec") {
    throw new StaticEvalError(`<Chart> missing compiled chart specification.`);
  }

  const dataRecv = spec.data_expr ? emitIrExpr(spec.data_expr, ctx) : undefined;
  let labelsRust: string;
  if (spec.labels) {
    labelsRust = `vec![${spec.labels.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
  } else if (spec.labels_expr) {
    const e = emitIrExpr(spec.labels_expr, ctx);
    labelsRust =
      spec.labels_expr.kind === "state" || ctx.hoistPool?.isHoistedIdent(e)
        ? `${e}.clone()`
        : e;
  } else if (dataRecv && spec.label_key) {
    const keyIdent = assertIdent(toSnakeCase(spec.label_key), "chart labelKey");
    labelsRust = `${dataRecv}.iter().map(|r| r.${keyIdent}.to_string()).collect()`;
  } else {
    labelsRust = "Vec::new()";
  }

  const seriesExprs = spec.series.map((s) => {
    let valuesRust: string;
    if (s.values) {
      valuesRust = `vec![${s.values.map((n) => formatFloat(n)).join(", ")}]`;
    } else if (s.values_expr) {
      const e = emitIrExpr(s.values_expr, ctx);
      valuesRust =
        s.values_expr.kind === "state" || ctx.hoistPool?.isHoistedIdent(e)
          ? `${e}.clone()`
          : e;
    } else if (dataRecv && s.data_key) {
      const keyIdent = assertIdent(toSnakeCase(s.data_key), "chart dataKey");
      valuesRust = `${dataRecv}.iter().map(|r| r.${keyIdent} as f32).collect()`;
    } else {
      valuesRust = "Vec::new()";
    }
    const lightCol = emitColor(s.color);
    const darkCol = s.dark_color ? emitColor(s.dark_color) : lightCol;
    const strokeW = formatFloat(s.stroke_width ?? 2);
    return `draki_iced_core::chart::DrakiChartSeries { label: ${escapeRustString(s.label)}.to_string(), values: ${valuesRust}, color: ${lightCol}, dark_color: ${darkCol}, fill_area: ${Boolean(s.fill_area)}, stroke_width: ${strokeW} }`;
  });

  const program = `draki_iced_core::chart::DrakiChartProgram { kind: ${emitChartKind(spec.chart_type)}, labels: ${labelsRust}, series: vec![${seriesExprs.join(", ")}], smooth: ${Boolean(spec.smooth)}, show_grid: ${Boolean(spec.show_grid)}, show_axes: ${Boolean(spec.show_axes)}, show_legend: ${Boolean(spec.show_legend)}, show_tooltip: ${Boolean(spec.show_tooltip)}, animate: ${Boolean(spec.animate)}, donut_ratio: ${formatFloat(spec.donut_ratio ?? 0.62)}, bar_radius: ${formatFloat(spec.bar_radius ?? 4)} }`;

  const chartProgramExpr =
    ctx.devtools && node.debug?.id
      ? `draki_iced_core::chart::DrakiDebugChartProgram::new(${escapeRustString(node.debug.id)}, ${program})`
      : program;

  let expr = `iced::widget::canvas(${chartProgramExpr})`;
  const width = readLength(node.props, "width", "Chart");
  expr += `.width(${width ? emitLength(width) : "iced::Length::Fill"})`;
  const height = readLength(node.props, "height", "Chart");
  expr += `.height(${height ? emitLength(height) : "iced::Length::Fixed(220.0_f32)"})`;
  return expr;
}
