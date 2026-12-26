import type { IrExpr } from "./expr.ts";

export type IrChartKind = "line" | "area" | "bar" | "donut" | "sparkline";

export interface IrChartColor {
  r: number;
  g: number;
  b: number;
  a?: number;
}

export interface IrChartSeries {
  label: string;
  data_key?: string;
  values?: number[];
  values_expr?: IrExpr;
  color: IrChartColor;
  dark_color?: IrChartColor;
  fill_area?: boolean;
  stroke_width?: number;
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
  show_grid?: boolean;
  show_axes?: boolean;
  show_legend?: boolean;
  show_tooltip?: boolean;
  animate?: boolean;
  donut_ratio?: number;
  bar_radius?: number;
}
