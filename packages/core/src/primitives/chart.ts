import type { ListInput } from "../ops.ts";
import { definePrimitive, type BaseStyleSugarProps } from "../primitives.ts";
import type { IrChartKind, LengthInput } from "../types.ts";

export type ChartType = IrChartKind;

export interface ChartSeriesDef {
  /** Legend and tooltip label for this series. */
  label?: string;
  /** Struct field name when `data` is an array/Vec of records. */
  dataKey?: string;
  /** Static `number[]` or dynamic Rust contract getter / `draki_ops` numeric slice (`Vec<f32>`). */
  values?: ListInput<number>;
  /** Light-mode Tailwind color token (e.g. `"indigo-500"`) or hex color. */
  color?: string;
  /** Optional dark-mode Tailwind color token (e.g. `"indigo-400"`) or hex color. */
  darkColor?: string;
  /** Fill translucent area beneath a line series. */
  area?: boolean;
  /** Line stroke width in logical pixels (default: `2`). */
  strokeWidth?: number;
}

export interface ChartProps extends BaseStyleSugarProps {
  chartType?: ChartType;
  /** Optional static record array or dynamic Rust `Vec<Struct>` binding. */
  data?: ListInput<Record<string, unknown>>;
  /** Record field name used for X-axis / slice labels when `data` is provided. */
  labelKey?: string;
  /** Static `string[]` or dynamic Rust contract getter / `useUiState(string[])` labels. */
  labels?: ListInput<string>;
  /** One or more data series to render. */
  series: readonly ChartSeriesDef[];
  width?: LengthInput;
  height?: LengthInput;
  /** Smooth Catmull-Rom cubic Bezier curves on line/area/sparkline charts. */
  smooth?: boolean;
  /** Show subtle horizontal reference gridlines. */
  grid?: boolean;
  /** Show Y-axis and X-axis tick labels. */
  axes?: boolean;
  /** Show inline series legend. */
  legend?: boolean;
  /** Enable interactive mouse hover crosshair and floating tooltip. */
  tooltip?: boolean;
  /** Enable smooth cubic ease-out entrance animation. */
  animate?: boolean;
  /** Inner cutout ratio for `donut` chart (`0` = full pie, default `0.62`). */
  donutRatio?: number;
  /** Top corner radius in pixels for `bar` charts (default `4`). */
  barRadius?: number;
}

/** Native GPU-rendered data visualization primitive (`Line`, `Area`, `Bar`, `Donut`, `Sparkline`). */
export const Chart = definePrimitive<ChartProps>({
  tag: "Chart",
  allowedProps: new Set(["width", "height"]),
  allowWidgetChild: false,
});
