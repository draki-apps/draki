import {
  StaticEvalError,
  toSnakeCase,
  type IrChartAxisSpec,
  type IrChartColor,
  type IrChartCurve,
  type IrChartKind,
  type IrChartLegendPosition,
  type IrChartRefAxis,
  type IrChartReferenceBand,
  type IrChartReferenceLine,
  type IrChartSeriesKind,
  type IrChartSpec,
  type IrChartStacking,
  type IrChartValueFormat,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { emitAppMessageExpr, emitPayloadAppMessageExpr } from "./emit/actions.ts";
import { allocElementIdExpr, type EmitViewContext } from "./emit/context.ts";
import { emitIrExpr } from "./emit/expr.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  readLength,
} from "./emit/primitives.ts";

const NS = "draki_gpui_core::chart";

function emitChartColor(c: IrChartColor): string {
  const r = Math.max(0, Math.min(255, Math.round(c.r)));
  const g = Math.max(0, Math.min(255, Math.round(c.g)));
  const b = Math.max(0, Math.min(255, Math.round(c.b)));
  if (c.a !== undefined && c.a < 0.999) {
    const a = Number(c.a.toFixed(4));
    return `${NS}::ChartColor::from_rgba8(${r}, ${g}, ${b}, ${formatFloat(a)})`;
  }
  return `${NS}::ChartColor::from_rgb8(${r}, ${g}, ${b})`;
}

function emitChartKind(kind: IrChartKind): string {
  switch (kind) {
    case "line": return `${NS}::ChartKind::Line`;
    case "area": return `${NS}::ChartKind::Area`;
    case "bar": return `${NS}::ChartKind::Bar`;
    case "donut": return `${NS}::ChartKind::Donut`;
    case "scatter": return `${NS}::ChartKind::Scatter`;
    case "radar": return `${NS}::ChartKind::Radar`;
    case "combo": return `${NS}::ChartKind::Combo`;
    case "radial": return `${NS}::ChartKind::Radial`;
    case "sparkline": return `${NS}::ChartKind::Sparkline`;
  }
}

function emitSeriesKind(kind: IrChartSeriesKind | undefined): string {
  switch (kind ?? "auto") {
    case "line": return `${NS}::SeriesKind::Line`;
    case "area": return `${NS}::SeriesKind::Area`;
    case "bar": return `${NS}::SeriesKind::Bar`;
    case "scatter": return `${NS}::SeriesKind::Scatter`;
    default: return `${NS}::SeriesKind::Auto`;
  }
}

function emitCurve(curve: IrChartCurve): string {
  switch (curve) {
    case "linear": return `${NS}::CurveMode::Linear`;
    case "smooth": return `${NS}::CurveMode::Smooth`;
    case "stepAfter": return `${NS}::CurveMode::StepAfter`;
    case "stepBefore": return `${NS}::CurveMode::StepBefore`;
  }
}

function emitStacking(stacking: IrChartStacking | undefined): string {
  switch (stacking ?? "none") {
    case "stacked": return `${NS}::StackingMode::Stacked`;
    case "percent": return `${NS}::StackingMode::Percent`;
    default: return `${NS}::StackingMode::None`;
  }
}

function emitLegendPos(pos: IrChartLegendPosition | undefined): string {
  switch (pos ?? "top") {
    case "bottom": return `${NS}::LegendPosition::Bottom`;
    case "left": return `${NS}::LegendPosition::Left`;
    case "right": return `${NS}::LegendPosition::Right`;
    default: return `${NS}::LegendPosition::Top`;
  }
}

function emitRefAxis(axis: IrChartRefAxis | undefined): string {
  switch (axis ?? "y") {
    case "yRight": return `${NS}::RefAxis::YRight`;
    case "x": return `${NS}::RefAxis::X`;
    default: return `${NS}::RefAxis::Y`;
  }
}

function emitValueFormat(fmt: IrChartValueFormat | undefined): string {
  if (!fmt) return `${NS}::ValueFormat::default()`;
  const notation =
    fmt.notation === "compact"
      ? `${NS}::ValueNotation::Compact`
      : fmt.notation === "fixed"
        ? `${NS}::ValueNotation::Fixed`
        : fmt.notation === "percent"
          ? `${NS}::ValueNotation::Percent`
          : `${NS}::ValueNotation::Auto`;
  const decimals = fmt.decimals !== undefined ? `Some(${fmt.decimals}u8)` : "None";
  const prefix = fmt.prefix ? `${escapeRustString(fmt.prefix)}.to_string()` : "String::new()";
  const suffix = fmt.suffix ? `${escapeRustString(fmt.suffix)}.to_string()` : "String::new()";
  return `${NS}::ValueFormat { notation: ${notation}, decimals: ${decimals}, prefix: ${prefix}, suffix: ${suffix} }`;
}

function emitAxisSpec(axis: IrChartAxisSpec | undefined, defaultShowGrid: boolean): string {
  if (!axis) {
    return `${NS}::AxisSpec { show_grid: ${defaultShowGrid}, ..${NS}::AxisSpec::default() }`;
  }
  const show = axis.show !== undefined ? Boolean(axis.show) : true;
  const title = axis.title ? `Some(${escapeRustString(axis.title)}.to_string())` : "None";
  const min = axis.min !== undefined ? `Some(${formatFloat(axis.min)})` : "None";
  const max = axis.max !== undefined ? `Some(${formatFloat(axis.max)})` : "None";
  const scale =
    axis.scale === "log" ? `${NS}::AxisScale::Log` : `${NS}::AxisScale::Linear`;
  const tickCount = axis.tick_count !== undefined ? `${axis.tick_count}u8` : "5u8";
  const showGrid = axis.show_grid !== undefined ? Boolean(axis.show_grid) : defaultShowGrid;
  return `${NS}::AxisSpec { show: ${show}, title: ${title}, min: ${min}, max: ${max}, scale: ${scale}, tick_count: ${tickCount}, show_grid: ${showGrid}, format: ${emitValueFormat(axis.format)} }`;
}

function emitReferenceLine(rl: IrChartReferenceLine): string {
  const col = emitChartColor(rl.color);
  const darkCol = rl.dark_color ? emitChartColor(rl.dark_color) : col;
  const label = rl.label ? `Some(${escapeRustString(rl.label)}.to_string())` : "None";
  return `${NS}::ReferenceLine { value: ${formatFloat(rl.value)}, axis: ${emitRefAxis(rl.axis)}, label: ${label}, color: ${col}, dark_color: ${darkCol}, dashed: ${rl.dashed !== false} }`;
}

function emitReferenceBand(rb: IrChartReferenceBand): string {
  const col = emitChartColor(rb.color);
  const darkCol = rb.dark_color ? emitChartColor(rb.dark_color) : col;
  const label = rb.label ? `Some(${escapeRustString(rb.label)}.to_string())` : "None";
  return `${NS}::ReferenceBand { from: ${formatFloat(rb.from)}, to: ${formatFloat(rb.to)}, axis: ${emitRefAxis(rb.axis)}, label: ${label}, color: ${col}, dark_color: ${darkCol} }`;
}

function emitNumericVecExpr(
  staticVals: Array<number | null> | number[] | undefined,
  expr: IrChartSpec["labels_expr"],
  dataRecv: string | undefined,
  dataKey: string | undefined,
  ctx: EmitViewContext,
  fieldLabel: string,
): string {
  if (staticVals) {
    return `vec![${staticVals.map((n) => (n === null ? "f32::NAN" : formatFloat(n))).join(", ")}]`;
  }
  if (expr) {
    const e = emitIrExpr(expr, ctx);
    return expr.kind === "state" || ctx.hoistPool?.isHoistedIdent(e) ? `${e}.clone()` : e;
  }
  if (dataRecv && dataKey) {
    const keyIdent = assertIdent(toSnakeCase(dataKey), fieldLabel);
    return `${dataRecv}.iter().map(|r| r.${keyIdent} as f32).collect()`;
  }
  return "Vec::new()";
}

function isUnitChartAction(val: IrValue): boolean {
  return (
    val.kind === "router_action" ||
    val.kind === "theme_action" ||
    val.kind === "local_action" ||
    val.kind === "combined_action" ||
    (val.kind === "contract_action" &&
      ((val.args && val.args.length > 0) || !val.acceptsPayload))
  );
}

function emitGpuiChartClickClosure(val: IrValue, ctx: EmitViewContext): string {
  if (isUnitChartAction(val)) {
    const msgExpr = emitAppMessageExpr(val, "Chart", "onPointClick", ctx);
    return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
  }
  let payloadExpr = "__ev.label";
  if (val.kind === "local_setter" && val.valueKind === "number") {
    const decl = ctx.autoMessages?.decls.find((d) => d.id === val.field);
    payloadExpr = decl?.kind === "int" ? "__ev.point_index as i32" : "__ev.value";
  }
  const msgExpr = emitPayloadAppMessageExpr(val, "Chart", "onPointClick", ctx, payloadExpr);
  return `{ let __draki_app = cx.entity(); move |__ev: ${NS}::ChartClickEvent, window, cx| { let __draki_msg = ${msgExpr}; __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg, window, cx)); } }`;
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
    const valuesRust = emitNumericVecExpr(
      s.values,
      s.values_expr,
      dataRecv,
      s.data_key,
      ctx,
      "chart dataKey",
    );
    const xValuesRust = emitNumericVecExpr(
      s.x_values,
      s.x_values_expr,
      dataRecv,
      s.x_key,
      ctx,
      "chart xKey",
    );
    const sizeValuesRust = emitNumericVecExpr(
      s.size_values,
      s.size_values_expr,
      dataRecv,
      s.size_key,
      ctx,
      "chart sizeKey",
    );
    const lightCol = emitChartColor(s.color);
    const darkCol = s.dark_color ? emitChartColor(s.dark_color) : lightCol;
    const yAxisSide =
      s.y_axis === "right" ? `${NS}::AxisSide::Right` : `${NS}::AxisSide::Left`;
    const curveOpt = s.curve ? `Some(${emitCurve(s.curve)})` : "None";
    return `${NS}::ChartSeries { label: ${escapeRustString(s.label)}.to_string(), values: ${valuesRust}, x_values: ${xValuesRust}, size_values: ${sizeValuesRust}, color: ${lightCol}, dark_color: ${darkCol}, kind: ${emitSeriesKind(s.series_type)}, y_axis: ${yAxisSide}, fill_area: ${Boolean(s.fill_area)}, stroke_width: ${formatFloat(s.stroke_width ?? 2)}, dashed: ${Boolean(s.dashed)}, show_points: ${Boolean(s.show_points)}, point_radius: ${formatFloat(s.point_radius ?? 3.5)}, curve: ${curveOpt} }`;
  });

  const yRightExpr = spec.y_axis_right
    ? `Some(${emitAxisSpec(spec.y_axis_right, false)})`
    : "None";
  const refLinesExpr = spec.reference_lines?.length
    ? `vec![${spec.reference_lines.map(emitReferenceLine).join(", ")}]`
    : "Vec::new()";
  const refBandsExpr = spec.reference_bands?.length
    ? `vec![${spec.reference_bands.map(emitReferenceBand).join(", ")}]`
    : "Vec::new()";
  const emptyTextExpr = spec.empty_text
    ? `Some(${escapeRustString(spec.empty_text)}.to_string())`
    : "None";

  const chartSpecRust = `${NS}::ChartSpec { kind: ${emitChartKind(spec.chart_type)}, labels: ${labelsRust}, series: vec![${seriesExprs.join(", ")}], smooth: ${Boolean(spec.smooth)}, curve: ${emitCurve(spec.curve ?? (spec.smooth ? "smooth" : "linear"))}, stacking: ${emitStacking(spec.stacking)}, horizontal: ${Boolean(spec.horizontal)}, show_grid: ${Boolean(spec.show_grid)}, show_axes: ${Boolean(spec.show_axes)}, show_legend: ${Boolean(spec.show_legend)}, legend_position: ${emitLegendPos(spec.legend_position)}, interactive_legend: ${spec.interactive_legend !== false}, show_tooltip: ${Boolean(spec.show_tooltip)}, show_values: ${Boolean(spec.show_values)}, connect_nulls: ${Boolean(spec.connect_nulls)}, animate: ${Boolean(spec.animate)}, zoomable: ${Boolean(spec.zoomable)}, donut_ratio: ${formatFloat(spec.donut_ratio ?? 0.62)}, bar_radius: ${formatFloat(spec.bar_radius ?? 4)}, start_angle_deg: ${formatFloat(spec.start_angle_deg ?? -90)}, end_angle_deg: ${formatFloat(spec.end_angle_deg ?? 270)}, x_axis: ${emitAxisSpec(spec.x_axis, false)}, y_axis: ${emitAxisSpec(spec.y_axis, Boolean(spec.show_grid))}, y_axis_right: ${yRightExpr}, reference_lines: ${refLinesExpr}, reference_bands: ${refBandsExpr}, empty_text: ${emptyTextExpr} }`;

  const idExpr = allocElementIdExpr("chart", undefined, ctx, node.debug?.id);
  let expr = `${NS}::DrakiChart::new(${idExpr}, ${chartSpecRust}, theme_mode.is_dark())`;

  const width = readLength(node.props, "width", "Chart");
  if (width && width.mode === "fixed") {
    expr += `.width(gpui::px(${formatFloat(width.value)}))`;
  }
  const height = readLength(node.props, "height", "Chart");
  if (height && height.mode === "fixed") {
    expr += `.height(gpui::px(${formatFloat(height.value)}))`;
  } else {
    expr += `.height(gpui::px(220.0_f32))`;
  }
  if (ctx.devtools && node.debug?.id) {
    expr += `.with_debug_id(${escapeRustString(node.debug.id)})`;
  }
  const onPointClick = node.props.on_point_click;
  if (onPointClick) {
    expr += `.on_point_click(${emitGpuiChartClickClosure(onPointClick, ctx)})`;
  }
  return `${expr}.into_any_element()`;
}
