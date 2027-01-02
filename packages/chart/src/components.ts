import {
  Chart,
  StaticEvalError,
  parseCssColor,
  type ChartAxisDef,
  type ChartProps,
  type ChartReferenceLineDef,
  type ChartSeriesDef,
  type ListInput,
  type RawHNode,
} from "@draki/core";
import { jsx } from "@draki/core/jsx-runtime";
import { resolveChartPalette, type ChartPaletteInput } from "./palettes.ts";

export { Chart, type ChartProps, type ChartSeriesDef };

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

function assertValidOptionalCssColor(
  raw: unknown,
  tag: string,
  prop: string,
): void {
  if (raw === undefined) return;
  if (
    typeof raw !== "string" ||
    raw.trim().length === 0 ||
    parseCssColor(raw.trim()) === null
  ) {
    throw new StaticEvalError(
      `Invalid CSS color "${String(raw)}" for <${tag} ${prop}={...}>.`,
      { tag, prop },
    );
  }
}

function validateAxisEdgeCases(
  axis: ChartAxisDef | undefined,
  tag: string,
  prop: "xAxis" | "yAxis" | "yAxisRight",
): void {
  if (axis === undefined || typeof axis !== "object" || axis === null || Array.isArray(axis)) {
    return;
  }
  const hasMin = typeof axis.min === "number" && Number.isFinite(axis.min);
  const hasMax = typeof axis.max === "number" && Number.isFinite(axis.max);
  if (hasMin && hasMax && axis.min! >= axis.max!) {
    throw new StaticEvalError(
      `<${tag} ${prop}> requires min (${axis.min}) < max (${axis.max}).`,
      { tag, prop },
    );
  }
  if (axis.scale === "log") {
    if (hasMin && axis.min! <= 0) {
      throw new StaticEvalError(
        `<${tag} ${prop}> with scale="log" requires positive min > 0, got ${axis.min}.`,
        { tag, prop },
      );
    }
    if (hasMax && axis.max! <= 0) {
      throw new StaticEvalError(
        `<${tag} ${prop}> with scale="log" requires positive max > 0, got ${axis.max}.`,
        { tag, prop },
      );
    }
  }
  if (axis.format && typeof axis.format === "object" && !Array.isArray(axis.format)) {
    if (axis.format.prefix !== undefined && typeof axis.format.prefix !== "string") {
      throw new StaticEvalError(
        `<${tag} ${prop}.format.prefix> must be a string, got ${String(axis.format.prefix)}.`,
        { tag, prop: `${prop}.format` },
      );
    }
    if (axis.format.suffix !== undefined && typeof axis.format.suffix !== "string") {
      throw new StaticEvalError(
        `<${tag} ${prop}.format.suffix> must be a string, got ${String(axis.format.suffix)}.`,
        { tag, prop: `${prop}.format` },
      );
    }
  }
}

function validateAndPrepareChartProps(
  tag: string,
  rawProps: ChartProps & { palette?: ChartPaletteInput },
): ChartProps {
  const { palette, ...props } = rawProps;

  if (props.donutRatio !== undefined) {
    if (
      typeof props.donutRatio !== "number" ||
      !Number.isFinite(props.donutRatio) ||
      props.donutRatio < 0 ||
      props.donutRatio >= 0.95
    ) {
      throw new StaticEvalError(
        `Invalid <${tag} donutRatio={${String(props.donutRatio)}}>; expected finite number in [0, 0.95).`,
        { tag, prop: "donutRatio" },
      );
    }
  }

  if (props.barRadius !== undefined) {
    if (
      typeof props.barRadius !== "number" ||
      !Number.isFinite(props.barRadius) ||
      props.barRadius < 0
    ) {
      throw new StaticEvalError(
        `Invalid <${tag} barRadius={${String(props.barRadius)}}>; expected non-negative finite number.`,
        { tag, prop: "barRadius" },
      );
    }
  }

  if (props.startAngle !== undefined) {
    if (typeof props.startAngle !== "number" || !Number.isFinite(props.startAngle)) {
      throw new StaticEvalError(
        `Invalid <${tag} startAngle={${String(props.startAngle)}}>; expected finite number.`,
        { tag, prop: "startAngle" },
      );
    }
  }

  if (props.endAngle !== undefined) {
    if (typeof props.endAngle !== "number" || !Number.isFinite(props.endAngle)) {
      throw new StaticEvalError(
        `Invalid <${tag} endAngle={${String(props.endAngle)}}>; expected finite number.`,
        { tag, prop: "endAngle" },
      );
    }
  }

  if (
    props.startAngle !== undefined &&
    props.endAngle !== undefined &&
    props.startAngle === props.endAngle
  ) {
    throw new StaticEvalError(
      `Invalid zero-degree arc on <${tag}>: startAngle and endAngle cannot both be ${props.startAngle}.`,
      { tag, prop: "endAngle" },
    );
  }

  if (props.emptyText !== undefined && typeof props.emptyText !== "string") {
    throw new StaticEvalError(
      `Expected string for <${tag} emptyText={...}>, got ${String(props.emptyText)}.`,
      { tag, prop: "emptyText" },
    );
  }

  validateAxisEdgeCases(props.xAxis, tag, "xAxis");
  validateAxisEdgeCases(props.yAxis, tag, "yAxis");
  validateAxisEdgeCases(props.yAxisRight, tag, "yAxisRight");

  const resolvedPalette =
    palette !== undefined ? resolveChartPalette(palette, tag) : undefined;

  if (Array.isArray(props.series) && props.series.length > 0) {
    let seriesCopied = false;
    const nextSeries = props.series.slice();

    for (let i = 0; i < nextSeries.length; i++) {
      const entry = nextSeries[i];
      if (!entry || typeof entry !== "object" || Array.isArray(entry)) continue;

      if (entry.strokeWidth !== undefined) {
        if (
          typeof entry.strokeWidth !== "number" ||
          !Number.isFinite(entry.strokeWidth) ||
          entry.strokeWidth <= 0
        ) {
          throw new StaticEvalError(
            `Expected positive finite number for <${tag} series[${i}].strokeWidth>, got ${String(entry.strokeWidth)}.`,
            { tag, prop: `series[${i}].strokeWidth` },
          );
        }
      }

      if (entry.pointRadius !== undefined) {
        if (
          typeof entry.pointRadius !== "number" ||
          !Number.isFinite(entry.pointRadius) ||
          entry.pointRadius <= 0
        ) {
          throw new StaticEvalError(
            `Expected positive finite number for <${tag} series[${i}].pointRadius>, got ${String(entry.pointRadius)}.`,
            { tag, prop: `series[${i}].pointRadius` },
          );
        }
      }

      if (resolvedPalette && entry.color === undefined) {
        const swatch = resolvedPalette[i % resolvedPalette.length]!;
        nextSeries[i] = {
          ...entry,
          color: swatch.color,
          ...(entry.darkColor === undefined ? { darkColor: swatch.darkColor } : {}),
        };
        seriesCopied = true;
      }
    }

    if (seriesCopied) {
      return { ...props, series: nextSeries };
    }
  }

  return props;
}

function createChartNode(
  tag: string,
  props: ChartProps & { palette?: ChartPaletteInput },
): RawHNode {
  const prepared = validateAndPrepareChartProps(tag, props);
  return jsx(Chart, { ...prepared }) as RawHNode;
}

export type BaseChartComponentProps = Omit<ChartProps, "chartType"> & {
  height?: number;
  /** Optional named `chartPalettes` key (e.g. `"ocean"`) or custom `{ color, darkColor }[]` palette cycled across series. */
  palette?: ChartPaletteInput;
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
  return createChartNode("LineChart", {
    chartType: "line",
    style: { height, ...style },
    smooth,
    grid,
    axes,
    tooltip,
    animate,
    ...rest,
  });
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
  return createChartNode("AreaChart", {
    chartType: "area",
    style: { height, ...style },
    smooth,
    grid,
    axes,
    tooltip,
    animate,
    ...rest,
  });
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
  return createChartNode("BarChart", {
    chartType: "bar",
    style: { height, ...style },
    grid,
    axes,
    tooltip,
    animate,
    barRadius,
    ...rest,
  });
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
  return createChartNode("DonutChart", {
    chartType: "donut",
    style: { height, ...style },
    legend,
    tooltip,
    animate,
    donutRatio,
    ...rest,
  });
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
  return createChartNode("ScatterChart", {
    chartType: "scatter",
    style: { height, ...style },
    grid,
    axes,
    tooltip,
    animate,
    ...rest,
  });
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
  return createChartNode("RadarChart", {
    chartType: "radar",
    style: { height, ...style },
    grid,
    axes,
    legend,
    tooltip,
    animate,
    ...rest,
  });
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
  return createChartNode("ComboChart", {
    chartType: "combo",
    style: { height, ...style },
    grid,
    axes,
    legend,
    tooltip,
    animate,
    barRadius,
    ...rest,
  });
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
  return createChartNode("RadialChart", {
    chartType: "radial",
    style: { height, ...style },
    startAngle: resolvedStart,
    endAngle: resolvedEnd,
    tooltip,
    animate,
    donutRatio,
    ...rest,
  });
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
  /** Optional fallback text when `values` has no finite points. */
  emptyText?: string;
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
  emptyText,
}: SparklineProps): RawHNode {
  assertPositiveDimension(width, "Sparkline", "width");
  assertPositiveDimension(height, "Sparkline", "height");
  assertValidOptionalCssColor(color, "Sparkline", "color");
  assertValidOptionalCssColor(darkColor, "Sparkline", "darkColor");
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
      ? [
          {
            value: referenceValue,
            dashed: true,
            color: resolvedColor,
            darkColor: resolvedDarkColor,
          },
        ]
      : undefined;

  return createChartNode("Sparkline", {
    chartType: "sparkline",
    style: { ...(width !== undefined ? { width } : {}), height },
    smooth,
    grid: false,
    axes: false,
    legend: false,
    tooltip: false,
    animate,
    ...(emptyText !== undefined ? { emptyText } : {}),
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
  });
}
