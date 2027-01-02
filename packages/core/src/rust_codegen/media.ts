import { toSnakeCase } from "../router/url.ts";
import type {
  BakedLottieAsset,
  IrChartAxisSpec,
  IrChartColor,
  IrChartCurve,
  IrChartKind,
  IrChartLegendPosition,
  IrChartRefAxis,
  IrChartReferenceBand,
  IrChartReferenceLine,
  IrChartSeries,
  IrChartSeriesKind,
  IrChartSpec,
  IrChartStacking,
  IrChartValueFormat,
  IrExpr,
  IrLottieShape,
} from "../types.ts";
import { escapeRustIdent, escapeRustString, formatFloat, stripRawIdent } from "./primitives.ts";

export interface ChartEmitContext {
  hoistPool?: { isHoistedIdent(ident: string): boolean } | undefined;
}

export type ChartLabelCollection = "clone" | "stringify";

function emitChartColor(ns: string, c: IrChartColor): string {
  const r = Math.max(0, Math.min(255, Math.round(c.r)));
  const g = Math.max(0, Math.min(255, Math.round(c.g)));
  const b = Math.max(0, Math.min(255, Math.round(c.b)));
  if (c.a !== undefined && c.a < 0.999) {
    const a = Number(c.a.toFixed(4));
    return `${ns}::ChartColor::from_rgba8(${r}, ${g}, ${b}, ${formatFloat(a)})`;
  }
  return `${ns}::ChartColor::from_rgb8(${r}, ${g}, ${b})`;
}

function emitChartKind(ns: string, kind: IrChartKind): string {
  switch (kind) {
    case "line":
      return `${ns}::ChartKind::Line`;
    case "area":
      return `${ns}::ChartKind::Area`;
    case "bar":
      return `${ns}::ChartKind::Bar`;
    case "donut":
      return `${ns}::ChartKind::Donut`;
    case "scatter":
      return `${ns}::ChartKind::Scatter`;
    case "radar":
      return `${ns}::ChartKind::Radar`;
    case "combo":
      return `${ns}::ChartKind::Combo`;
    case "radial":
      return `${ns}::ChartKind::Radial`;
    case "sparkline":
      return `${ns}::ChartKind::Sparkline`;
  }
}

function emitSeriesKind(ns: string, kind: IrChartSeriesKind | undefined): string {
  switch (kind ?? "auto") {
    case "line":
      return `${ns}::SeriesKind::Line`;
    case "area":
      return `${ns}::SeriesKind::Area`;
    case "bar":
      return `${ns}::SeriesKind::Bar`;
    case "scatter":
      return `${ns}::SeriesKind::Scatter`;
    default:
      return `${ns}::SeriesKind::Auto`;
  }
}

function emitCurve(ns: string, curve: IrChartCurve): string {
  switch (curve) {
    case "linear":
      return `${ns}::CurveMode::Linear`;
    case "smooth":
      return `${ns}::CurveMode::Smooth`;
    case "stepAfter":
      return `${ns}::CurveMode::StepAfter`;
    case "stepBefore":
      return `${ns}::CurveMode::StepBefore`;
  }
}

function emitStacking(ns: string, stacking: IrChartStacking | undefined): string {
  switch (stacking ?? "none") {
    case "stacked":
      return `${ns}::StackingMode::Stacked`;
    case "percent":
      return `${ns}::StackingMode::Percent`;
    default:
      return `${ns}::StackingMode::None`;
  }
}

function emitLegendPos(ns: string, pos: IrChartLegendPosition | undefined): string {
  switch (pos ?? "top") {
    case "bottom":
      return `${ns}::LegendPosition::Bottom`;
    case "left":
      return `${ns}::LegendPosition::Left`;
    case "right":
      return `${ns}::LegendPosition::Right`;
    default:
      return `${ns}::LegendPosition::Top`;
  }
}

function emitRefAxis(ns: string, axis: IrChartRefAxis | undefined): string {
  switch (axis ?? "y") {
    case "yRight":
      return `${ns}::RefAxis::YRight`;
    case "x":
      return `${ns}::RefAxis::X`;
    default:
      return `${ns}::RefAxis::Y`;
  }
}

function emitValueFormat(ns: string, fmt: IrChartValueFormat | undefined): string {
  if (!fmt) return `${ns}::ValueFormat::default()`;
  const notation =
    fmt.notation === "compact"
      ? `${ns}::ValueNotation::Compact`
      : fmt.notation === "fixed"
        ? `${ns}::ValueNotation::Fixed`
        : fmt.notation === "percent"
          ? `${ns}::ValueNotation::Percent`
          : `${ns}::ValueNotation::Auto`;
  const decimals = fmt.decimals !== undefined ? `Some(${fmt.decimals}u8)` : "None";
  const prefix = fmt.prefix ? `${escapeRustString(fmt.prefix)}.to_string()` : "String::new()";
  const suffix = fmt.suffix ? `${escapeRustString(fmt.suffix)}.to_string()` : "String::new()";
  return `${ns}::ValueFormat { notation: ${notation}, decimals: ${decimals}, prefix: ${prefix}, suffix: ${suffix} }`;
}

function emitAxisSpec(ns: string, axis: IrChartAxisSpec | undefined, defaultShowGrid: boolean): string {
  if (!axis) {
    return `${ns}::AxisSpec { show_grid: ${defaultShowGrid}, ..${ns}::AxisSpec::default() }`;
  }
  const show = axis.show !== undefined ? Boolean(axis.show) : true;
  const title = axis.title ? `Some(${escapeRustString(axis.title)}.to_string())` : "None";
  const min = axis.min !== undefined ? `Some(${formatFloat(axis.min)})` : "None";
  const max = axis.max !== undefined ? `Some(${formatFloat(axis.max)})` : "None";
  const scale = axis.scale === "log" ? `${ns}::AxisScale::Log` : `${ns}::AxisScale::Linear`;
  const tickCount = axis.tick_count !== undefined ? `${axis.tick_count}u8` : "5u8";
  const showGrid = axis.show_grid !== undefined ? Boolean(axis.show_grid) : defaultShowGrid;
  return `${ns}::AxisSpec { show: ${show}, title: ${title}, min: ${min}, max: ${max}, scale: ${scale}, tick_count: ${tickCount}, show_grid: ${showGrid}, format: ${emitValueFormat(ns, axis.format)} }`;
}

function emitReferenceLine(ns: string, rl: IrChartReferenceLine): string {
  const col = emitChartColor(ns, rl.color);
  const darkCol = rl.dark_color ? emitChartColor(ns, rl.dark_color) : col;
  const label = rl.label ? `Some(${escapeRustString(rl.label)}.to_string())` : "None";
  return `${ns}::ReferenceLine { value: ${formatFloat(rl.value)}, axis: ${emitRefAxis(ns, rl.axis)}, label: ${label}, color: ${col}, dark_color: ${darkCol}, dashed: ${rl.dashed !== false} }`;
}

function emitReferenceBand(ns: string, rb: IrChartReferenceBand): string {
  const col = emitChartColor(ns, rb.color);
  const darkCol = rb.dark_color ? emitChartColor(ns, rb.dark_color) : col;
  const label = rb.label ? `Some(${escapeRustString(rb.label)}.to_string())` : "None";
  return `${ns}::ReferenceBand { from: ${formatFloat(rb.from)}, to: ${formatFloat(rb.to)}, axis: ${emitRefAxis(ns, rb.axis)}, label: ${label}, color: ${col}, dark_color: ${darkCol} }`;
}

function emitChartFieldIdent(rawKey: string, fieldLabel: string): string {
  const wasRaw = rawKey.startsWith("r#");
  const snake = toSnakeCase(stripRawIdent(rawKey));
  return escapeRustIdent(wasRaw ? `r#${snake}` : snake, fieldLabel);
}

function emitNumericVecExpr<Ctx extends ChartEmitContext>(
  staticVals: Array<number | null> | number[] | undefined,
  expr: IrExpr | undefined,
  dataRecv: string | undefined,
  dataKey: string | undefined,
  ctx: Ctx,
  fieldLabel: string,
  emitIrExpr: (expr: IrExpr, ctx: Ctx) => string,
): string {
  if (staticVals) {
    return `vec![${staticVals.map((n) => (n === null ? "f32::NAN" : formatFloat(n))).join(", ")}]`;
  }
  if (expr) {
    const rendered = emitIrExpr(expr, ctx);
    return expr.kind === "state" || ctx.hoistPool?.isHoistedIdent(rendered)
      ? `${rendered}.iter().map(|v| *v as f32).collect()`
      : `(${rendered}).into_iter().map(|v| v as f32).collect()`;
  }
  if (dataRecv && dataKey) {
    const keyIdent = emitChartFieldIdent(dataKey, fieldLabel);
    return `${dataRecv}.iter().map(|r| r.${keyIdent} as f32).collect()`;
  }
  return "Vec::new()";
}

function emitLabelsRust<Ctx extends ChartEmitContext>(
  spec: IrChartSpec,
  dataRecv: string | undefined,
  ctx: Ctx,
  emitIrExpr: (expr: IrExpr, ctx: Ctx) => string,
  labelCollection: ChartLabelCollection,
): string {
  if (spec.labels) {
    return `vec![${spec.labels.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
  }
  if (spec.labels_expr) {
    const rendered = emitIrExpr(spec.labels_expr, ctx);
    const dynamic =
      spec.labels_expr.kind === "state" || ctx.hoistPool?.isHoistedIdent(rendered);
    if (labelCollection === "stringify") {
      return dynamic
        ? `${rendered}.iter().map(ToString::to_string).collect()`
        : `(${rendered}).into_iter().map(|v| v.to_string()).collect()`;
    }
    return dynamic ? `${rendered}.clone()` : rendered;
  }
  if (dataRecv && spec.label_key) {
    const keyIdent = emitChartFieldIdent(spec.label_key, "chart labelKey");
    return `${dataRecv}.iter().map(|r| r.${keyIdent}.to_string()).collect()`;
  }
  return "Vec::new()";
}

function emitSeriesLiteral<Ctx extends ChartEmitContext>(
  ns: string,
  series: IrChartSeries,
  dataRecv: string | undefined,
  ctx: Ctx,
  emitIrExpr: (expr: IrExpr, ctx: Ctx) => string,
): string {
  const valuesRust = emitNumericVecExpr(
    series.values,
    series.values_expr,
    dataRecv,
    series.data_key,
    ctx,
    "chart dataKey",
    emitIrExpr,
  );
  const xValuesRust = emitNumericVecExpr(
    series.x_values,
    series.x_values_expr,
    dataRecv,
    series.x_key,
    ctx,
    "chart xKey",
    emitIrExpr,
  );
  const sizeValuesRust = emitNumericVecExpr(
    series.size_values,
    series.size_values_expr,
    dataRecv,
    series.size_key,
    ctx,
    "chart sizeKey",
    emitIrExpr,
  );
  const lightCol = emitChartColor(ns, series.color);
  const darkCol = series.dark_color ? emitChartColor(ns, series.dark_color) : lightCol;
  const yAxisSide = series.y_axis === "right" ? `${ns}::AxisSide::Right` : `${ns}::AxisSide::Left`;
  const curveOpt = series.curve ? `Some(${emitCurve(ns, series.curve)})` : "None";
  return `${ns}::ChartSeries { label: ${escapeRustString(series.label)}.to_string(), values: ${valuesRust}, x_values: ${xValuesRust}, size_values: ${sizeValuesRust}, color: ${lightCol}, dark_color: ${darkCol}, kind: ${emitSeriesKind(ns, series.series_type)}, y_axis: ${yAxisSide}, fill_area: ${Boolean(series.fill_area)}, stroke_width: ${formatFloat(series.stroke_width ?? 2)}, dashed: ${Boolean(series.dashed)}, show_points: ${Boolean(series.show_points)}, point_radius: ${formatFloat(series.point_radius ?? 3.5)}, curve: ${curveOpt} }`;
}

export function emitChartSpecRust<Ctx extends ChartEmitContext>(
  ns: string,
  spec: IrChartSpec,
  ctx: Ctx,
  emitIrExpr: (expr: IrExpr, ctx: Ctx) => string,
  labelCollection: ChartLabelCollection,
): string {
  const dataRecv = spec.data_expr ? emitIrExpr(spec.data_expr, ctx) : undefined;
  const labelsRust = emitLabelsRust(spec, dataRecv, ctx, emitIrExpr, labelCollection);
  const seriesExprs = spec.series.map((series) =>
    emitSeriesLiteral(ns, series, dataRecv, ctx, emitIrExpr),
  );
  const yRightExpr = spec.y_axis_right ? `Some(${emitAxisSpec(ns, spec.y_axis_right, false)})` : "None";
  const refLinesExpr = spec.reference_lines?.length
    ? `vec![${spec.reference_lines.map((line) => emitReferenceLine(ns, line)).join(", ")}]`
    : "Vec::new()";
  const refBandsExpr = spec.reference_bands?.length
    ? `vec![${spec.reference_bands.map((band) => emitReferenceBand(ns, band)).join(", ")}]`
    : "Vec::new()";
  const emptyTextExpr = spec.empty_text
    ? `Some(${escapeRustString(spec.empty_text)}.to_string())`
    : "None";
  return `${ns}::ChartSpec { kind: ${emitChartKind(ns, spec.chart_type)}, labels: ${labelsRust}, series: vec![${seriesExprs.join(", ")}], smooth: ${Boolean(spec.smooth)}, curve: ${emitCurve(ns, spec.curve ?? (spec.smooth ? "smooth" : "linear"))}, stacking: ${emitStacking(ns, spec.stacking)}, horizontal: ${Boolean(spec.horizontal)}, show_grid: ${Boolean(spec.show_grid)}, show_axes: ${Boolean(spec.show_axes)}, show_legend: ${Boolean(spec.show_legend)}, legend_position: ${emitLegendPos(ns, spec.legend_position)}, interactive_legend: ${spec.interactive_legend !== false}, show_tooltip: ${Boolean(spec.show_tooltip)}, show_values: ${Boolean(spec.show_values)}, connect_nulls: ${Boolean(spec.connect_nulls)}, animate: ${Boolean(spec.animate)}, zoomable: ${Boolean(spec.zoomable)}, donut_ratio: ${formatFloat(spec.donut_ratio ?? 0.62)}, bar_radius: ${formatFloat(spec.bar_radius ?? 4)}, start_angle_deg: ${formatFloat(spec.start_angle_deg ?? -90)}, end_angle_deg: ${formatFloat(spec.end_angle_deg ?? 270)}, x_axis: ${emitAxisSpec(ns, spec.x_axis, false)}, y_axis: ${emitAxisSpec(ns, spec.y_axis, Boolean(spec.show_grid))}, y_axis_right: ${yRightExpr}, reference_lines: ${refLinesExpr}, reference_bands: ${refBandsExpr}, empty_text: ${emptyTextExpr} }`;
}

export function emitLottieShapeLiteral(
  shape: IrLottieShape,
  shapeType: string,
  colorExpr: (rgba: [number, number, number, number]) => string,
): string {
  const fillExpr = shape.fill ? `Some(${colorExpr(shape.fill)})` : "None";
  const strokeExpr = shape.stroke ? `Some(${colorExpr(shape.stroke)})` : "None";
  const sw = formatFloat(shape.stroke_width ?? 1);
  const lc = shape.line_cap ?? 0;
  const lj = shape.line_join ?? 0;
  return `${shapeType} { op_start: ${shape.op_start}, op_len: ${shape.op_len}, pt_start: ${shape.pt_start}, fill: ${fillExpr}, stroke: ${strokeExpr}, stroke_width: ${sw}, line_cap: ${lc}, line_join: ${lj} }`;
}

export function emitLottieAssetConst(
  constName: string,
  asset: BakedLottieAsset,
  specType: string,
  shapeType: string,
  colorExpr: (rgba: [number, number, number, number]) => string,
  allowApproxConstant = false,
): string {
  const safeConstName = escapeRustIdent(constName, "lottie asset constant");
  const ops = asset.ops.join(", ");
  const pts = asset.pts.map((n) => formatFloat(n)).join(", ");
  const shapes = asset.shapes
    .map((shape) => emitLottieShapeLiteral(shape, shapeType, colorExpr))
    .join(", ");
  const frames = asset.frames.map(([st, ln]) => `(${st}, ${ln})`).join(", ");
  const timeline = asset.timeline.join(", ");
  const line = `const ${safeConstName}: ${specType} = ${specType} { width: ${formatFloat(asset.width)}, height: ${formatFloat(asset.height)}, fps: ${formatFloat(asset.fps)}, ops: &[${ops}], pts: &[${pts}], shapes: &[${shapes}], frames: &[${frames}], timeline: &[${timeline}] };`;
  if (!allowApproxConstant) return line;
  return ["#[allow(clippy::approx_constant)]", line].join("\n");
}
