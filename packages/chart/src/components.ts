import {
  Chart,
  StaticEvalError,
  type ChartProps,
  type ChartReferenceLineDef,
  type ChartSeriesDef,
  type ListInput,
  type RawHNode,
} from "@draki/core";
import { jsx } from "@draki/core/jsx-runtime";

export { Chart, type ChartProps, type ChartSeriesDef };

function createChartNode(props: ChartProps): RawHNode {
  return jsx(Chart, { ...props }) as RawHNode;
}

function assertPositiveDimension(
  val: number | undefined,
  tag: string,
  prop: "width" | "height",
): void {
  if (val === undefined) return;
  if (typeof val !== "number" || !Number.isFinite(val) || val <= 0) {
    throw new StaticEvalError(
      `Expected positive finite number for <${tag} ${prop}={...}>, got ${String(val)}.`,
      { tag, prop },
    );
  }
}

export type BaseChartComponentProps = Omit<ChartProps, "chartType"> & {
  height?: number;
};

/** Engine-agnostic native Line Chart (smooth / linear / step, dashed lines, markers, zoom, dual Y-axis). */
export function LineChart({
  height = 220,
  style,
  smooth = true,
  grid = true,
  axes = true,
  tooltip = true,
  animate = true,
  ...rest
}: BaseChartComponentProps): RawHNode {
  assertPositiveDimension(height, "LineChart", "height");
  return createChartNode({
    chartType: "line",
    style: { height, ...style },
    smooth,
    grid,
    axes,
    tooltip,
    animate,
    ...rest,
  }) as RawHNode;
}

/** Engine-agnostic native Area Chart (standard, stacked, or percent-stacked). */
export function AreaChart({
  height = 220,
  style,
  smooth = true,
  grid = true,
  axes = true,
  tooltip = true,
  animate = true,
  ...rest
}: BaseChartComponentProps): RawHNode {
  assertPositiveDimension(height, "AreaChart", "height");
  return createChartNode({
    chartType: "area",
    style: { height, ...style },
    smooth,
    grid,
    axes,
    tooltip,
    animate,
    ...rest,
  }) as RawHNode;
}

/** Engine-agnostic native Bar Chart (grouped, stacked, percent-stacked, vertical or horizontal, supports negative values). */
export function BarChart({
  height = 220,
  style,
  grid = true,
  axes = true,
  tooltip = true,
  animate = true,
  barRadius = 5,
  ...rest
}: BaseChartComponentProps): RawHNode {
  assertPositiveDimension(height, "BarChart", "height");
  return createChartNode({
    chartType: "bar",
    style: { height, ...style },
    grid,
    axes,
    tooltip,
    animate,
    barRadius,
    ...rest,
  }) as RawHNode;
}

/** Convenience Stacked Bar Chart (`stacking="stacked"` by default). */
export function StackedBarChart({
  stacking = "stacked",
  ...rest
}: BaseChartComponentProps): RawHNode {
  return BarChart({ stacking, ...rest });
}

/** Convenience Horizontal Bar Chart (`horizontal={true}`). */
export function HorizontalBarChart({
  horizontal = true,
  ...rest
}: BaseChartComponentProps): RawHNode {
  return BarChart({ horizontal, ...rest });
}

/** Engine-agnostic native Donut Chart with center KPI readout, legend, and slice hover/click. */
export function DonutChart({
  height = 220,
  style,
  legend = true,
  tooltip = true,
  animate = true,
  donutRatio = 0.62,
  ...rest
}: BaseChartComponentProps): RawHNode {
  assertPositiveDimension(height, "DonutChart", "height");
  return createChartNode({
    chartType: "donut",
    style: { height, ...style },
    legend,
    tooltip,
    animate,
    donutRatio,
    ...rest,
  }) as RawHNode;
}

/** Engine-agnostic native full Pie Chart (`donutRatio={0}`). */
export function PieChart({
  donutRatio = 0,
  ...rest
}: BaseChartComponentProps): RawHNode {
  return DonutChart({ donutRatio, ...rest });
}

/** Engine-agnostic native Scatter & Bubble Chart with numeric X/Y axes and optional size encoding. */
export function ScatterChart({
  height = 220,
  style,
  grid = true,
  axes = true,
  tooltip = true,
  animate = true,
  ...rest
}: BaseChartComponentProps): RawHNode {
  assertPositiveDimension(height, "ScatterChart", "height");
  return createChartNode({
    chartType: "scatter",
    style: { height, ...style },
    grid,
    axes,
    tooltip,
    animate,
    ...rest,
  }) as RawHNode;
}

/** Engine-agnostic native multi-series Radar / Spider Chart. */
export function RadarChart({
  height = 240,
  style,
  grid = true,
  axes = true,
  legend = true,
  tooltip = true,
  animate = true,
  ...rest
}: BaseChartComponentProps): RawHNode {
  assertPositiveDimension(height, "RadarChart", "height");
  return createChartNode({
    chartType: "radar",
    style: { height, ...style },
    grid,
    axes,
    legend,
    tooltip,
    animate,
    ...rest,
  }) as RawHNode;
}

/** Engine-agnostic native Combo Chart combining bar, line, and area series with optional dual Y-axes. */
export function ComboChart({
  height = 240,
  style,
  grid = true,
  axes = true,
  legend = true,
  tooltip = true,
  animate = true,
  barRadius = 5,
  ...rest
}: BaseChartComponentProps): RawHNode {
  assertPositiveDimension(height, "ComboChart", "height");
  return createChartNode({
    chartType: "combo",
    style: { height, ...style },
    grid,
    axes,
    legend,
    tooltip,
    animate,
    barRadius,
    ...rest,
  }) as RawHNode;
}

export interface RadialChartProps extends BaseChartComponentProps {
  /** Render a 180° semi-circular gauge arc (`startAngle={-180}`, `endAngle={0}`). */
  semiCircle?: boolean;
}

/** Engine-agnostic native Radial Progress / Gauge Chart. */
export function RadialChart({
  height = 200,
  style,
  semiCircle = false,
  startAngle,
  endAngle,
  tooltip = true,
  animate = true,
  donutRatio = 0.62,
  ...rest
}: RadialChartProps): RawHNode {
  assertPositiveDimension(height, "RadialChart", "height");
  if (typeof semiCircle !== "boolean") {
    throw new StaticEvalError(
      `Expected boolean for <RadialChart semiCircle={...}>, got ${String(semiCircle)}.`,
      { tag: "RadialChart", prop: "semiCircle" },
    );
  }
  const resolvedStart = startAngle ?? (semiCircle ? -180 : -90);
  const resolvedEnd = endAngle ?? (semiCircle ? 0 : 270);
  return createChartNode({
    chartType: "radial",
    style: { height, ...style },
    startAngle: resolvedStart,
    endAngle: resolvedEnd,
    tooltip,
    animate,
    donutRatio,
    ...rest,
  }) as RawHNode;
}

export interface SparklineProps {
  values: ListInput<number> | readonly (number | null)[];
  /** Micro-chart visual style (`"area"` default, `"line"`, or `"bar"`). */
  variant?: "line" | "area" | "bar";
  color?: string;
  darkColor?: string;
  width?: number;
  height?: number;
  area?: boolean;
  smooth?: boolean;
  animate?: boolean;
  /** Highlight minimum and maximum extrema points on line/area sparklines. */
  showMinMax?: boolean;
  /** Optional subtle dashed reference line value (e.g. target or baseline). */
  referenceValue?: number;
}

/** Compact edge-to-edge inline Sparkline for KPI cards (supports line, area, or bar variant). */
export function Sparkline({
  values,
  variant = "area",
  color,
  darkColor,
  width,
  height = 38,
  area,
  smooth = true,
  animate = true,
  showMinMax = false,
  referenceValue,
}: SparklineProps): RawHNode {
  assertPositiveDimension(width, "Sparkline", "width");
  assertPositiveDimension(height, "Sparkline", "height");
  if (variant !== "line" && variant !== "area" && variant !== "bar") {
    throw new StaticEvalError(
      `Invalid <Sparkline variant="${String(variant)}">. Expected "line", "area", or "bar".`,
      { tag: "Sparkline", prop: "variant" },
    );
  }
  if (
    referenceValue !== undefined &&
    (typeof referenceValue !== "number" || !Number.isFinite(referenceValue))
  ) {
    throw new StaticEvalError(
      `Expected finite number for <Sparkline referenceValue={...}>, got ${String(referenceValue)}.`,
      { tag: "Sparkline", prop: "referenceValue" },
    );
  }

  // Inherit custom `color` for `darkColor` when only `color` is specified (matching `<Chart>` series behavior).
  const resolvedColor = color ?? "#6366f1";
  const resolvedDarkColor = darkColor ?? (color !== undefined ? color : "#818cf8");

  const fillArea = area ?? variant === "area";
  const seriesType = variant === "bar" ? "bar" : variant === "area" ? "area" : "line";
  const referenceLines: ChartReferenceLineDef[] | undefined =
    referenceValue !== undefined
      ? [{ value: referenceValue, dashed: true, color: resolvedColor, darkColor: resolvedDarkColor }]
      : undefined;

  return createChartNode({
    chartType: "sparkline",
    style: { ...(width !== undefined ? { width } : {}), height },
    smooth,
    grid: false,
    axes: false,
    legend: false,
    tooltip: false,
    animate,
    ...(referenceLines ? { referenceLines } : {}),
    series: [
      {
        label: "Trend",
        values,
        color: resolvedColor,
        darkColor: resolvedDarkColor,
        seriesType,
        area: fillArea,
        showPoints: showMinMax,
        strokeWidth: 2,
      },
    ],
  }) as RawHNode;
}
