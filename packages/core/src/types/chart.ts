import type { IrExpr } from "./expr.ts";

export type IrChartKind =
  | "line"
  | "area"
  | "bar"
  | "donut"
  | "scatter"
  | "radar"
  | "combo"
  | "radial"
  | "sparkline";

export type IrChartSeriesKind = "auto" | "line" | "area" | "bar" | "scatter";
export type IrChartCurve = "linear" | "smooth" | "stepAfter" | "stepBefore";
export type IrChartStacking = "none" | "stacked" | "percent";
export type IrChartAxisScale = "linear" | "log";
export type IrChartAxisSide = "left" | "right";
export type IrChartLegendPosition = "top" | "bottom" | "left" | "right";
export type IrChartValueNotation = "auto" | "compact" | "fixed" | "percent";
export type IrChartRefAxis = "y" | "yRight" | "x";

export interface IrChartColor {
  r: number;
  g: number;
  b: number;
  a?: number;
}

export interface IrChartValueFormat {
  notation?: IrChartValueNotation;
  decimals?: number;
  prefix?: string;
  suffix?: string;
}

export interface IrChartAxisSpec {
  show?: boolean;
  title?: string;
  min?: number;
  max?: number;
  scale?: IrChartAxisScale;
  tick_count?: number;
  show_grid?: boolean;
  format?: IrChartValueFormat;
}

export interface IrChartReferenceLine {
  value: number;
  axis?: IrChartRefAxis;
  label?: string;
  color: IrChartColor;
  dark_color?: IrChartColor;
  dashed?: boolean;
}

export interface IrChartReferenceBand {
  from: number;
  to: number;
  axis?: IrChartRefAxis;
  label?: string;
  color: IrChartColor;
  dark_color?: IrChartColor;
}

export interface IrChartSeries {
  label: string;
  data_key?: string;
  values?: Array<number | null>;
  values_expr?: IrExpr;
  x_key?: string;
  x_values?: number[];
  x_values_expr?: IrExpr;
  size_key?: string;
  size_values?: number[];
  size_values_expr?: IrExpr;
  color: IrChartColor;
  dark_color?: IrChartColor;
  series_type?: IrChartSeriesKind;
  y_axis?: IrChartAxisSide;
  fill_area?: boolean;
  stroke_width?: number;
  dashed?: boolean;
  show_points?: boolean;
  point_radius?: number;
  curve?: IrChartCurve;
}

export interface IrChartSpec {
  kind: "chart_spec";
  chart_type: IrChartKind;
  labels?: string[];
  labels_expr?: IrExpr;
  data_expr?: IrExpr;
  label_key?: string;
  series: IrChartSeries[];
  smooth?: boolean;
  curve?: IrChartCurve;
  stacking?: IrChartStacking;
  horizontal?: boolean;
  show_grid?: boolean;
  show_axes?: boolean;
  show_legend?: boolean;
  legend_position?: IrChartLegendPosition;
  interactive_legend?: boolean;
  show_tooltip?: boolean;
  show_values?: boolean;
  connect_nulls?: boolean;
  animate?: boolean;
  zoomable?: boolean;
  donut_ratio?: number;
  bar_radius?: number;
  start_angle_deg?: number;
  end_angle_deg?: number;
  x_axis?: IrChartAxisSpec;
  y_axis?: IrChartAxisSpec;
  y_axis_right?: IrChartAxisSpec;
  reference_lines?: IrChartReferenceLine[];
  reference_bands?: IrChartReferenceBand[];
  empty_text?: string;
}
