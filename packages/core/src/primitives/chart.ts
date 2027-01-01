import type { ListInput } from "../ops.ts";
import { definePrimitive, type BaseStyleSugarProps } from "../primitives.ts";
import type { AllowedStyleIrProps } from "../style/plugin.ts";
import type { EventHandler } from "./layout.ts";
import type {
  IrChartAxisScale,
  IrChartAxisSide,
  IrChartCurve,
  IrChartKind,
  IrChartLegendPosition,
  IrChartRefAxis,
  IrChartSeriesKind,
  IrChartStacking,
  IrChartValueNotation,
} from "../types.ts";

export type ChartType = IrChartKind;
export type ChartSeriesType = IrChartSeriesKind;
export type ChartCurveMode = IrChartCurve;
export type ChartStackingMode = IrChartStacking;
export type ChartAxisScale = IrChartAxisScale;
export type ChartAxisSide = IrChartAxisSide;
export type ChartLegendPosition = IrChartLegendPosition;
export type ChartValueNotation = IrChartValueNotation;
export type ChartRefAxis = IrChartRefAxis;

export interface ChartValueFormat {
  notation?: ChartValueNotation;
  decimals?: number;
  prefix?: string;
  suffix?: string;
}

export interface ChartAxisDef {
  show?: boolean;
  title?: string;
  min?: number;
  max?: number;
  scale?: ChartAxisScale;
  tickCount?: number;
  grid?: boolean;
  format?: ChartValueFormat;
}

export interface ChartReferenceLineDef {
  value: number;
  axis?: ChartRefAxis;
  label?: string;
  color?: string;
  darkColor?: string;
  dashed?: boolean;
}

export interface ChartReferenceBandDef {
  from: number;
  to: number;
  axis?: ChartRefAxis;
  label?: string;
  color?: string;
  darkColor?: string;
}

export interface ChartSeriesDef {
  /** Legend and tooltip label for this series. */
  label?: string;
  /** Struct field name when `data` is an array/Vec of records. */
  dataKey?: string;
  /** Static `(number | null)[]` or dynamic Rust contract getter / `draki_ops` numeric slice (`Vec<f32>`). */
  values?: ListInput<number> | readonly (number | null)[];
  /** Record field name for X coordinates on `scatter` charts. */
  xKey?: string;
  /** Static `number[]` or dynamic numeric slice for X coordinates on `scatter` charts. */
  xValues?: ListInput<number>;
  /** Record field name for bubble sizes on `scatter` charts. */
  sizeKey?: string;
  /** Static `number[]` or dynamic numeric slice for bubble sizes on `scatter` charts. */
  sizeValues?: ListInput<number>;
  /** Light-mode standard CSS color (e.g. `"#4f46e5"` or `"rgb(...)"`). */
  color?: string;
  /** Optional dark-mode standard CSS color (e.g. `"#818cf8"`). */
  darkColor?: string;
  /** Explicit per-series rendering kind (used by `combo` and bar-mode `sparkline`). */
  seriesType?: ChartSeriesType;
  /** Attach series to `"left"` (default) or `"right"` secondary Y-axis. */
  yAxis?: ChartAxisSide;
  /** Fill translucent area beneath a line series. */
  area?: boolean;
  /** Line stroke width in logical pixels (default: `2`). */
  strokeWidth?: number;
  /** Render stroke with a dashed pattern. */
  dashed?: boolean;
  /** Render circular markers at each data point. */
  showPoints?: boolean;
  /** Data point marker radius in pixels (default: `3.5`). */
  pointRadius?: number;
  /** Per-series curve interpolation override (`"linear" | "smooth" | "stepAfter" | "stepBefore"`). */
  curve?: ChartCurveMode;
}

const CHART_ALLOWED_PROPS = [
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "on_point_click",
] as const;

export interface ChartProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof CHART_ALLOWED_PROPS>> {
  chartType?: ChartType;
  /** Optional static record array or dynamic Rust `Vec<Struct>` binding. */
  data?: ListInput<Record<string, unknown>>;
  /** Record field name used for X-axis / slice labels when `data` is provided. */
  labelKey?: string;
  /** Static `string[]` or dynamic Rust contract getter / `useUiState(string[])` labels. */
  labels?: ListInput<string>;
  /** One or more data series to render. */
  series: readonly ChartSeriesDef[];
  /** Smooth Catmull-Rom cubic Bezier curves on line/area/sparkline charts. */
  smooth?: boolean;
  /** Curve interpolation mode (`"linear" | "smooth" | "stepAfter" | "stepBefore"`). */
  curve?: ChartCurveMode;
  /** Stacking mode for bar & area charts (`"none" | "stacked" | "percent"`). */
  stacking?: ChartStackingMode;
  /** Render horizontal bars when `chartType="bar"`. */
  horizontal?: boolean;
  /** Show subtle reference gridlines. */
  grid?: boolean;
  /** Show axis tick labels. */
  axes?: boolean;
  /** Show series legend. */
  legend?: boolean;
  /** Legend placement (`"top" | "bottom" | "left" | "right"`). */
  legendPosition?: ChartLegendPosition;
  /** Allow clicking legend entries to toggle series visibility (default: `true`). */
  interactiveLegend?: boolean;
  /** Enable interactive mouse hover crosshair and floating tooltip. */
  tooltip?: boolean;
  /** Display formatted value labels directly on bars, points, or slices. */
  showValues?: boolean;
  /** Connect lines across `null` / `NaN` gaps instead of breaking the stroke. */
  connectNulls?: boolean;
  /** Enable smooth cubic ease-out entrance & data update transitions. */
  animate?: boolean;
  /** Enable mouse-wheel X zoom, drag pan, and double-click / Reset Zoom pill. */
  zoomable?: boolean;
  /** Inner cutout ratio for `donut`/`radial` charts (`0` = full pie, default `0.62`). */
  donutRatio?: number;
  /** Outer corner radius in pixels for `bar` charts (default `4`). */
  barRadius?: number;
  /** Start angle in degrees for `donut` / `radial` charts (default `-90`). */
  startAngle?: number;
  /** End angle in degrees for `donut` / `radial` charts (default `270`). */
  endAngle?: number;
  /** X-axis configuration (title, min/max, scale, tick count, grid, value format). */
  xAxis?: ChartAxisDef;
  /** Primary left Y-axis configuration. */
  yAxis?: ChartAxisDef;
  /** Optional secondary right Y-axis configuration (for dual-axis `combo` / `line` charts). */
  yAxisRight?: ChartAxisDef;
  /** Static threshold reference lines across the plot area. */
  referenceLines?: readonly ChartReferenceLineDef[];
  /** Static shaded reference bands across the plot area. */
  referenceBands?: readonly ChartReferenceBandDef[];
  /** Fallback text rendered when no finite data points are available. */
  emptyText?: string;
  /** Click handler invoked when the user clicks a point, bar, or slice (receives datum label or index/value). */
  onPointClick?: EventHandler;
  /** Alias for `onPointClick` on Donut / Pie / Radial charts. */
  onSliceClick?: EventHandler;
}

/** Engine-agnostic native GPU data visualization primitive (Iced & GPUI via `draki-chart`). */
export const Chart = definePrimitive<ChartProps>({
  tag: "Chart",
  allowedProps: new Set(CHART_ALLOWED_PROPS),
  allowWidgetChild: false,
});
