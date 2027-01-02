import { extractBinding } from "../proxy.ts";
import { toIrExpr } from "../ops.ts";
import { parseCssColor } from "../style/color.ts";
import {
  StaticEvalError,
  type IrChartAxisScale,
  type IrChartAxisSide,
  type IrChartAxisSpec,
  type IrChartColor,
  type IrChartCurve,
  type IrChartKind,
  type IrChartLegendPosition,
  type IrChartRefAxis,
  type IrChartReferenceBand,
  type IrChartReferenceLine,
  type IrChartSeries,
  type IrChartSeriesKind,
  type IrChartSpec,
  type IrChartStacking,
  type IrChartValueFormat,
  type IrChartValueNotation,
  type IrExpr,
} from "../types.ts";
import { describeInvalidValue } from "./source_guard.ts";

const VALID_CHART_TYPES = new Set<IrChartKind>([
  "line",
  "area",
  "bar",
  "donut",
  "scatter",
  "radar",
  "combo",
  "radial",
  "sparkline",
]);

const VALID_SERIES_TYPES = new Set<IrChartSeriesKind>(["auto", "line", "area", "bar", "scatter"]);
const VALID_CURVES = new Set<IrChartCurve>(["linear", "smooth", "stepAfter", "stepBefore"]);
const VALID_STACKING = new Set<IrChartStacking>(["none", "stacked", "percent"]);
const VALID_AXIS_SCALES = new Set<IrChartAxisScale>(["linear", "log"]);
const VALID_AXIS_SIDES = new Set<IrChartAxisSide>(["left", "right"]);
const VALID_LEGEND_POSITIONS = new Set<IrChartLegendPosition>(["top", "bottom", "left", "right"]);
const VALID_NOTATIONS = new Set<IrChartValueNotation>(["auto", "compact", "fixed", "percent"]);
const VALID_REF_AXES = new Set<IrChartRefAxis>(["y", "yRight", "x"]);

const DEFAULT_LIGHT_PALETTE = [
  "#6366f1",
  "#10b981",
  "#f59e0b",
  "#f43f5e",
  "#0ea5e9",
  "#8b5cf6",
  "#14b8a6",
  "#f97316",
];

const DEFAULT_DARK_PALETTE = [
  "#818cf8",
  "#34d399",
  "#fbbf24",
  "#fb7185",
  "#38bdf8",
  "#a78bfa",
  "#2dd4bf",
  "#fb923c",
];

function resolveChartColor(raw: unknown, fallbackSpec: string, propLabel: string): IrChartColor {
  const spec = raw === undefined ? fallbackSpec : raw;
  if (typeof spec !== "string" || spec.trim().length === 0) {
    throw new StaticEvalError(
      `<Chart> ${propLabel} must be a standard CSS color (e.g. "#4f46e5" or "rgb(...)").`,
      { tag: "Chart", prop: propLabel },
    );
  }
  const parsed = parseCssColor(spec.trim());
  if (!parsed) {
    throw new StaticEvalError(
      `Unsupported color "${spec}" in <Chart> ${propLabel}. Use standard CSS colors (e.g. "#4f46e5", "rgb(...)", or "oklch(...)").`,
      { tag: "Chart", prop: propLabel },
    );
  }
  return parsed;
}

function asNullableNumericArray(val: unknown, label: string): Array<number | null> | undefined {
  if (!Array.isArray(val)) return undefined;
  const nums: Array<number | null> = [];
  for (const item of val) {
    if (item === null || (typeof item === "number" && Number.isNaN(item))) {
      nums.push(null);
    } else if (typeof item === "number" && Number.isFinite(item)) {
      nums.push(item);
    } else {
      throw new StaticEvalError(`<Chart> ${label} must contain only finite numbers or null.`, {
        tag: "Chart",
        prop: label,
      });
    }
  }
  return nums;
}

function asFiniteNumericArray(val: unknown, label: string): number[] | undefined {
  if (!Array.isArray(val)) return undefined;
  const nums: number[] = [];
  for (const item of val) {
    if (typeof item !== "number" || !Number.isFinite(item)) {
      throw new StaticEvalError(`<Chart> ${label} must contain only finite numbers.`, {
        tag: "Chart",
        prop: label,
      });
    }
    nums.push(item);
  }
  return nums;
}

function lowerValueFormat(raw: unknown, propLabel: string): IrChartValueFormat | undefined {
  if (raw === undefined) return undefined;
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    throw new StaticEvalError(`<Chart ${propLabel}> must be an object.`, {
      tag: "Chart",
      prop: propLabel,
    });
  }
  const rec = raw as Record<string, unknown>;
  const out: IrChartValueFormat = {};
  if (rec.notation !== undefined) {
    if (typeof rec.notation !== "string" || !VALID_NOTATIONS.has(rec.notation as IrChartValueNotation)) {
      throw new StaticEvalError(
        `<Chart ${propLabel}.notation> must be "auto", "compact", "fixed", or "percent".`,
        { tag: "Chart", prop: propLabel },
      );
    }
    out.notation = rec.notation as IrChartValueNotation;
  }
  if (rec.decimals !== undefined) {
    if (typeof rec.decimals !== "number" || !Number.isInteger(rec.decimals) || rec.decimals < 0 || rec.decimals > 6) {
      throw new StaticEvalError(`<Chart ${propLabel}.decimals> must be an integer between 0 and 6.`, {
        tag: "Chart",
        prop: propLabel,
      });
    }
    out.decimals = rec.decimals;
  }
  if (typeof rec.prefix === "string" && rec.prefix.length > 0) out.prefix = rec.prefix;
  if (typeof rec.suffix === "string" && rec.suffix.length > 0) out.suffix = rec.suffix;
  return out;
}

function lowerAxisSpec(raw: unknown, propLabel: string): IrChartAxisSpec | undefined {
  if (raw === undefined) return undefined;
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    throw new StaticEvalError(`<Chart ${propLabel}> must be an object.`, {
      tag: "Chart",
      prop: propLabel,
    });
  }
  const rec = raw as Record<string, unknown>;
  const out: IrChartAxisSpec = {};
  if (rec.show !== undefined) out.show = Boolean(rec.show);
  if (typeof rec.title === "string" && rec.title.length > 0) out.title = rec.title;
  if (rec.min !== undefined) {
    if (typeof rec.min !== "number" || !Number.isFinite(rec.min)) {
      throw new StaticEvalError(
        `<Chart ${propLabel}.min> must be a finite number, got ${describeInvalidValue(rec.min)}.`,
        { tag: "Chart", prop: propLabel },
      );
    }
    out.min = rec.min;
  }
  if (rec.max !== undefined) {
    if (typeof rec.max !== "number" || !Number.isFinite(rec.max)) {
      throw new StaticEvalError(
        `<Chart ${propLabel}.max> must be a finite number, got ${describeInvalidValue(rec.max)}.`,
        { tag: "Chart", prop: propLabel },
      );
    }
    out.max = rec.max;
  }
  if (out.min !== undefined && out.max !== undefined && out.min > out.max) {
    throw new StaticEvalError(
      `<Chart ${propLabel}> min (${out.min}) cannot be greater than max (${out.max}).`,
      { tag: "Chart", prop: propLabel },
    );
  }
  if (rec.scale !== undefined) {
    if (typeof rec.scale !== "string" || !VALID_AXIS_SCALES.has(rec.scale as IrChartAxisScale)) {
      throw new StaticEvalError(`<Chart ${propLabel}.scale> must be "linear" or "log".`, {
        tag: "Chart",
        prop: propLabel,
      });
    }
    out.scale = rec.scale as IrChartAxisScale;
  }
  if (rec.tickCount !== undefined) {
    if (typeof rec.tickCount !== "number" || !Number.isInteger(rec.tickCount) || rec.tickCount < 2 || rec.tickCount > 12) {
      throw new StaticEvalError(`<Chart ${propLabel}.tickCount> must be an integer between 2 and 12.`, {
        tag: "Chart",
        prop: propLabel,
      });
    }
    out.tick_count = rec.tickCount;
  }
  if (rec.grid !== undefined) out.show_grid = Boolean(rec.grid);
  const fmt = lowerValueFormat(rec.format, `${propLabel}.format`);
  if (fmt) out.format = fmt;
  return out;
}

function lowerReferenceLines(raw: unknown): IrChartReferenceLine[] | undefined {
  if (raw === undefined) return undefined;
  if (!Array.isArray(raw)) {
    throw new StaticEvalError(`<Chart referenceLines> must be an array.`, {
      tag: "Chart",
      prop: "referenceLines",
    });
  }
  return raw.map((item, idx) => {
    if (typeof item !== "object" || item === null || Array.isArray(item)) {
      throw new StaticEvalError(`<Chart referenceLines[${idx}]> must be an object.`, {
        tag: "Chart",
        prop: "referenceLines",
      });
    }
    const rec = item as Record<string, unknown>;
    if (typeof rec.value !== "number" || !Number.isFinite(rec.value)) {
      throw new StaticEvalError(`<Chart referenceLines[${idx}].value> must be a finite number.`, {
        tag: "Chart",
        prop: "referenceLines",
      });
    }
    let axis: IrChartRefAxis | undefined;
    if (rec.axis !== undefined) {
      if (typeof rec.axis !== "string" || !VALID_REF_AXES.has(rec.axis as IrChartRefAxis)) {
        throw new StaticEvalError(`<Chart referenceLines[${idx}].axis> must be "y", "yRight", or "x".`, {
          tag: "Chart",
          prop: "referenceLines",
        });
      }
      axis = rec.axis as IrChartRefAxis;
    }
    const color = resolveChartColor(rec.color, "#f59e0b", `referenceLines[${idx}].color`);
    const darkColor =
      rec.darkColor !== undefined
        ? resolveChartColor(rec.darkColor, "#fbbf24", `referenceLines[${idx}].darkColor`)
        : rec.color === undefined
          ? resolveChartColor(undefined, "#fbbf24", `referenceLines[${idx}].darkColor`)
          : undefined;
    return {
      value: rec.value,
      ...(axis ? { axis } : {}),
      ...(typeof rec.label === "string" && rec.label.length > 0 ? { label: rec.label } : {}),
      color,
      ...(darkColor ? { dark_color: darkColor } : {}),
      dashed: rec.dashed !== undefined ? Boolean(rec.dashed) : true,
    };
  });
}

function lowerReferenceBands(raw: unknown): IrChartReferenceBand[] | undefined {
  if (raw === undefined) return undefined;
  if (!Array.isArray(raw)) {
    throw new StaticEvalError(`<Chart referenceBands> must be an array.`, {
      tag: "Chart",
      prop: "referenceBands",
    });
  }
  return raw.map((item, idx) => {
    if (typeof item !== "object" || item === null || Array.isArray(item)) {
      throw new StaticEvalError(`<Chart referenceBands[${idx}]> must be an object.`, {
        tag: "Chart",
        prop: "referenceBands",
      });
    }
    const rec = item as Record<string, unknown>;
    if (
      typeof rec.from !== "number" ||
      !Number.isFinite(rec.from) ||
      typeof rec.to !== "number" ||
      !Number.isFinite(rec.to)
    ) {
      throw new StaticEvalError(`<Chart referenceBands[${idx}]> requires finite "from" and "to" numbers.`, {
        tag: "Chart",
        prop: "referenceBands",
      });
    }
    let axis: IrChartRefAxis | undefined;
    if (rec.axis !== undefined) {
      if (typeof rec.axis !== "string" || !VALID_REF_AXES.has(rec.axis as IrChartRefAxis)) {
        throw new StaticEvalError(`<Chart referenceBands[${idx}].axis> must be "y", "yRight", or "x".`, {
          tag: "Chart",
          prop: "referenceBands",
        });
      }
      axis = rec.axis as IrChartRefAxis;
    }
    const color = resolveChartColor(rec.color, "#10b981", `referenceBands[${idx}].color`);
    const darkColor =
      rec.darkColor !== undefined
        ? resolveChartColor(rec.darkColor, "#34d399", `referenceBands[${idx}].darkColor`)
        : rec.color === undefined
          ? resolveChartColor(undefined, "#34d399", `referenceBands[${idx}].darkColor`)
          : undefined;
    return {
      from: rec.from,
      to: rec.to,
      ...(axis ? { axis } : {}),
      ...(typeof rec.label === "string" && rec.label.length > 0 ? { label: rec.label } : {}),
      color,
      ...(darkColor ? { dark_color: darkColor } : {}),
    };
  });
}

function assertFieldIdent(raw: string, propLabel: string): string {
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(raw)) {
    throw new StaticEvalError(`<Chart ${propLabel}> "${raw}" must be a valid field identifier.`, {
      tag: "Chart",
      prop: propLabel,
    });
  }
  return raw;
}

/**
 * Compile-time validation and lowering for `<Chart>` into canonical `IrChartSpec`.
 * Supports static arrays (with `null` gaps), static record arrays, dynamic Rust contract
 * getters (`model.*`), `draki_ops` list expressions, and `Vec<Struct>` bindings.
 */
export function lowerChartSpec(rawProps: Record<string, unknown>): IrChartSpec {
  const rawType = rawProps.chartType ?? rawProps.type ?? "line";
  if (typeof rawType !== "string" || !VALID_CHART_TYPES.has(rawType as IrChartKind)) {
    throw new StaticEvalError(
      `<Chart chartType={...}> must be one of "line", "area", "bar", "donut", "scatter", "radar", "combo", "radial", or "sparkline".`,
      { tag: "Chart", prop: "chartType" },
    );
  }
  const chartType = rawType as IrChartKind;

  const rawData = rawProps.data;
  const rawLabels = rawProps.labels;
  const rawLabelKey = rawProps.labelKey;
  const rawSeries = rawProps.series;

  let labels: string[] | undefined;
  let labelsExpr: IrExpr | undefined;
  let dataExpr: IrExpr | undefined;
  let staticRows: Array<Record<string, unknown>> | undefined;
  let labelKey: string | undefined;

  if (rawLabelKey !== undefined) {
    if (typeof rawLabelKey !== "string") {
      throw new StaticEvalError(`<Chart labelKey={...}> must be a valid field identifier.`, {
        tag: "Chart",
        prop: "labelKey",
      });
    }
    labelKey = assertFieldIdent(rawLabelKey, "labelKey");
  }

  if (rawLabels !== undefined) {
    if (Array.isArray(rawLabels) && rawLabels.every((x) => typeof x === "string")) {
      labels = [...rawLabels];
    } else if (extractBinding(rawLabels)) {
      labelsExpr = toIrExpr(rawLabels);
    } else {
      throw new StaticEvalError(
        `<Chart labels={...}> must be a string[] literal or symbolic state/model expression.`,
        { tag: "Chart", prop: "labels" },
      );
    }
  }

  if (rawData !== undefined) {
    if (Array.isArray(rawData)) {
      staticRows = rawData.map((row, idx) => {
        if (typeof row !== "object" || row === null || Array.isArray(row)) {
          throw new StaticEvalError(`<Chart data[${idx}]> must be a plain record object.`, {
            tag: "Chart",
            prop: "data",
          });
        }
        return row as Record<string, unknown>;
      });
      if (!labels && labelKey) {
        labels = staticRows.map((row) => String(row[labelKey!] ?? ""));
      }
    } else if (extractBinding(rawData)) {
      dataExpr = toIrExpr(rawData);
    } else {
      throw new StaticEvalError(
        `<Chart data={...}> must be an array of records or a symbolic state/model expression.`,
        { tag: "Chart", prop: "data" },
      );
    }
  }

  if (!Array.isArray(rawSeries) || rawSeries.length === 0) {
    throw new StaticEvalError(`<Chart> requires a non-empty "series" array.`, {
      tag: "Chart",
      prop: "series",
    });
  }

  const series: IrChartSeries[] = rawSeries.map((entry, idx) => {
    if (typeof entry !== "object" || entry === null || Array.isArray(entry)) {
      throw new StaticEvalError(`<Chart series[${idx}]> must be an object.`, {
        tag: "Chart",
        prop: "series",
      });
    }
    const rec = entry as Record<string, unknown>;
    const label =
      typeof rec.label === "string" && rec.label.length > 0
        ? rec.label
        : typeof rec.dataKey === "string"
          ? rec.dataKey
          : `Series ${idx + 1}`;

    const color = resolveChartColor(
      rec.color,
      DEFAULT_LIGHT_PALETTE[idx % DEFAULT_LIGHT_PALETTE.length]!,
      `series[${idx}].color`,
    );
    const darkColor =
      rec.darkColor !== undefined
        ? resolveChartColor(
            rec.darkColor,
            DEFAULT_DARK_PALETTE[idx % DEFAULT_DARK_PALETTE.length]!,
            `series[${idx}].darkColor`,
          )
        : rec.color === undefined
          ? resolveChartColor(
              undefined,
              DEFAULT_DARK_PALETTE[idx % DEFAULT_DARK_PALETTE.length]!,
              `series[${idx}].darkColor`,
            )
          : undefined;

    let values = asNullableNumericArray(rec.values, `series[${idx}].values`);
    let valuesExpr: IrExpr | undefined;
    let dataKey: string | undefined;

    if (rec.values !== undefined && !values) {
      if (extractBinding(rec.values)) {
        valuesExpr = toIrExpr(rec.values);
      } else {
        throw new StaticEvalError(
          `<Chart series[${idx}].values> must be a number[] literal or symbolic state/model expression.`,
          { tag: "Chart", prop: "series" },
        );
      }
    }

    if (typeof rec.dataKey === "string" && rec.dataKey.length > 0) {
      const validKey = assertFieldIdent(rec.dataKey, `series[${idx}].dataKey`);
      if (staticRows) {
        values = staticRows.map((row) => {
          const rawCell = row[validKey];
          if (rawCell === null || rawCell === undefined) return null;
          const v = Number(rawCell);
          return Number.isFinite(v) ? v : null;
        });
      } else if (dataExpr) {
        dataKey = validKey;
      } else {
        throw new StaticEvalError(
          `<Chart series[${idx}].dataKey> requires a "data" prop on <Chart>.`,
          { tag: "Chart", prop: "series" },
        );
      }
    }

    if (!values && !valuesExpr && !dataKey) {
      throw new StaticEvalError(
        `<Chart series[${idx}]> must provide either "values" or "dataKey" (with data={...}).`,
        { tag: "Chart", prop: "series" },
      );
    }

    // Optional scatter X values
    let xValues = asFiniteNumericArray(rec.xValues, `series[${idx}].xValues`);
    let xValuesExpr: IrExpr | undefined;
    let xKey: string | undefined;
    if (rec.xValues !== undefined && !xValues) {
      if (extractBinding(rec.xValues)) {
        xValuesExpr = toIrExpr(rec.xValues);
      } else {
        throw new StaticEvalError(
          `<Chart series[${idx}].xValues> must be a number[] literal or symbolic expression.`,
          { tag: "Chart", prop: "series" },
        );
      }
    }
    if (typeof rec.xKey === "string" && rec.xKey.length > 0) {
      const validX = assertFieldIdent(rec.xKey, `series[${idx}].xKey`);
      if (staticRows) {
        xValues = staticRows.map((row) => {
          const v = Number(row[validX]);
          return Number.isFinite(v) ? v : 0;
        });
      } else if (dataExpr) {
        xKey = validX;
      } else {
        throw new StaticEvalError(`<Chart series[${idx}].xKey> requires a "data" prop.`, {
          tag: "Chart",
          prop: "series",
        });
      }
    }

    // Optional bubble size values
    let sizeValues = asFiniteNumericArray(rec.sizeValues, `series[${idx}].sizeValues`);
    let sizeValuesExpr: IrExpr | undefined;
    let sizeKey: string | undefined;
    if (rec.sizeValues !== undefined && !sizeValues) {
      if (extractBinding(rec.sizeValues)) {
        sizeValuesExpr = toIrExpr(rec.sizeValues);
      } else {
        throw new StaticEvalError(
          `<Chart series[${idx}].sizeValues> must be a number[] literal or symbolic expression.`,
          { tag: "Chart", prop: "series" },
        );
      }
    }
    if (typeof rec.sizeKey === "string" && rec.sizeKey.length > 0) {
      const validS = assertFieldIdent(rec.sizeKey, `series[${idx}].sizeKey`);
      if (staticRows) {
        sizeValues = staticRows.map((row) => {
          const v = Number(row[validS]);
          return Number.isFinite(v) ? v : 0;
        });
      } else if (dataExpr) {
        sizeKey = validS;
      } else {
        throw new StaticEvalError(`<Chart series[${idx}].sizeKey> requires a "data" prop.`, {
          tag: "Chart",
          prop: "series",
        });
      }
    }

    let seriesType: IrChartSeriesKind | undefined;
    if (rec.seriesType !== undefined) {
      if (typeof rec.seriesType !== "string" || !VALID_SERIES_TYPES.has(rec.seriesType as IrChartSeriesKind)) {
        throw new StaticEvalError(
          `<Chart series[${idx}].seriesType> must be "auto", "line", "area", "bar", or "scatter".`,
          { tag: "Chart", prop: "series" },
        );
      }
      seriesType = rec.seriesType as IrChartSeriesKind;
    }

    let yAxis: IrChartAxisSide | undefined;
    if (rec.yAxis !== undefined) {
      if (typeof rec.yAxis !== "string" || !VALID_AXIS_SIDES.has(rec.yAxis as IrChartAxisSide)) {
        throw new StaticEvalError(`<Chart series[${idx}].yAxis> must be "left" or "right".`, {
          tag: "Chart",
          prop: "series",
        });
      }
      yAxis = rec.yAxis as IrChartAxisSide;
    }

    let seriesCurve: IrChartCurve | undefined;
    if (rec.curve !== undefined) {
      if (typeof rec.curve !== "string" || !VALID_CURVES.has(rec.curve as IrChartCurve)) {
        throw new StaticEvalError(
          `<Chart series[${idx}].curve> must be "linear", "smooth", "stepAfter", or "stepBefore".`,
          { tag: "Chart", prop: "series" },
        );
      }
      seriesCurve = rec.curve as IrChartCurve;
    }

    let strokeWidth: number | undefined;
    if (rec.strokeWidth !== undefined) {
      if (typeof rec.strokeWidth !== "number" || !Number.isFinite(rec.strokeWidth) || rec.strokeWidth <= 0) {
        throw new StaticEvalError(
          `<Chart series[${idx}].strokeWidth> must be a positive finite number, got ${describeInvalidValue(rec.strokeWidth)}.`,
          { tag: "Chart", prop: "series" },
        );
      }
      strokeWidth = rec.strokeWidth;
    }

    let pointRadius: number | undefined;
    if (rec.pointRadius !== undefined) {
      if (typeof rec.pointRadius !== "number" || !Number.isFinite(rec.pointRadius) || rec.pointRadius <= 0) {
        throw new StaticEvalError(
          `<Chart series[${idx}].pointRadius> must be a positive finite number, got ${describeInvalidValue(rec.pointRadius)}.`,
          { tag: "Chart", prop: "series" },
        );
      }
      pointRadius = rec.pointRadius;
    }

    return {
      label,
      ...(dataKey ? { data_key: dataKey } : {}),
      ...(values ? { values } : {}),
      ...(valuesExpr ? { values_expr: valuesExpr } : {}),
      ...(xKey ? { x_key: xKey } : {}),
      ...(xValues ? { x_values: xValues } : {}),
      ...(xValuesExpr ? { x_values_expr: xValuesExpr } : {}),
      ...(sizeKey ? { size_key: sizeKey } : {}),
      ...(sizeValues ? { size_values: sizeValues } : {}),
      ...(sizeValuesExpr ? { size_values_expr: sizeValuesExpr } : {}),
      color,
      ...(darkColor ? { dark_color: darkColor } : {}),
      ...(seriesType ? { series_type: seriesType } : {}),
      ...(yAxis ? { y_axis: yAxis } : {}),
      ...(rec.area === true || chartType === "area" ? { fill_area: true } : {}),
      ...(strokeWidth !== undefined ? { stroke_width: strokeWidth } : {}),
      ...(rec.dashed === true ? { dashed: true } : {}),
      ...(rec.showPoints === true ? { show_points: true } : {}),
      ...(pointRadius !== undefined ? { point_radius: pointRadius } : {}),
      ...(seriesCurve ? { curve: seriesCurve } : {}),
    };
  });

  let curve: IrChartCurve | undefined;
  if (rawProps.curve !== undefined) {
    if (typeof rawProps.curve !== "string" || !VALID_CURVES.has(rawProps.curve as IrChartCurve)) {
      throw new StaticEvalError(
        `<Chart curve={...}> must be "linear", "smooth", "stepAfter", or "stepBefore".`,
        { tag: "Chart", prop: "curve" },
      );
    }
    curve = rawProps.curve as IrChartCurve;
  }

  let stacking: IrChartStacking | undefined;
  if (rawProps.stacking !== undefined) {
    if (typeof rawProps.stacking !== "string" || !VALID_STACKING.has(rawProps.stacking as IrChartStacking)) {
      throw new StaticEvalError(`<Chart stacking={...}> must be "none", "stacked", or "percent".`, {
        tag: "Chart",
        prop: "stacking",
      });
    }
    stacking = rawProps.stacking as IrChartStacking;
  }

  let legendPosition: IrChartLegendPosition | undefined;
  if (rawProps.legendPosition !== undefined) {
    if (
      typeof rawProps.legendPosition !== "string" ||
      !VALID_LEGEND_POSITIONS.has(rawProps.legendPosition as IrChartLegendPosition)
    ) {
      throw new StaticEvalError(
        `<Chart legendPosition={...}> must be "top", "bottom", "left", or "right".`,
        { tag: "Chart", prop: "legendPosition" },
      );
    }
    legendPosition = rawProps.legendPosition as IrChartLegendPosition;
  }

  let donutRatio: number | undefined;
  if (rawProps.donutRatio !== undefined) {
    if (
      typeof rawProps.donutRatio !== "number" ||
      !Number.isFinite(rawProps.donutRatio) ||
      rawProps.donutRatio < 0 ||
      rawProps.donutRatio >= 0.95
    ) {
      throw new StaticEvalError(
        `<Chart donutRatio={...}> must be a finite number in [0, 0.95), got ${describeInvalidValue(rawProps.donutRatio)}.`,
        { tag: "Chart", prop: "donutRatio" },
      );
    }
    donutRatio = rawProps.donutRatio;
  } else if (chartType === "donut" || chartType === "radial") {
    donutRatio = 0.62;
  }

  let barRadius: number | undefined;
  if (rawProps.barRadius !== undefined) {
    if (typeof rawProps.barRadius !== "number" || !Number.isFinite(rawProps.barRadius) || rawProps.barRadius < 0) {
      throw new StaticEvalError(
        `<Chart barRadius={...}> must be a non-negative finite number, got ${describeInvalidValue(rawProps.barRadius)}.`,
        { tag: "Chart", prop: "barRadius" },
      );
    }
    barRadius = rawProps.barRadius;
  } else if (chartType === "bar" || chartType === "combo") {
    barRadius = 4;
  }

  let startAngle: number | undefined;
  if (rawProps.startAngle !== undefined) {
    if (typeof rawProps.startAngle !== "number" || !Number.isFinite(rawProps.startAngle)) {
      throw new StaticEvalError(
        `<Chart startAngle={...}> must be a finite number, got ${describeInvalidValue(rawProps.startAngle)}.`,
        { tag: "Chart", prop: "startAngle" },
      );
    }
    startAngle = rawProps.startAngle;
  }

  let endAngle: number | undefined;
  if (rawProps.endAngle !== undefined) {
    if (typeof rawProps.endAngle !== "number" || !Number.isFinite(rawProps.endAngle)) {
      throw new StaticEvalError(
        `<Chart endAngle={...}> must be a finite number, got ${describeInvalidValue(rawProps.endAngle)}.`,
        { tag: "Chart", prop: "endAngle" },
      );
    }
    endAngle = rawProps.endAngle;
  }

  const xAxis = lowerAxisSpec(rawProps.xAxis, "xAxis");
  const yAxis = lowerAxisSpec(rawProps.yAxis, "yAxis");
  const yAxisRight = lowerAxisSpec(rawProps.yAxisRight, "yAxisRight");
  const referenceLines = lowerReferenceLines(rawProps.referenceLines);
  const referenceBands = lowerReferenceBands(rawProps.referenceBands);
  const emptyText =
    typeof rawProps.emptyText === "string" && rawProps.emptyText.length > 0
      ? rawProps.emptyText
      : undefined;

  const smoothDefault = curve !== undefined ? curve === "smooth" : chartType !== "bar";
  const smooth = rawProps.smooth !== undefined ? Boolean(rawProps.smooth) : smoothDefault;
  const resolvedCurve: IrChartCurve = curve ?? (smooth ? "smooth" : "linear");
  const isNoAxesDefault = chartType === "sparkline" || chartType === "donut" || chartType === "radial";

  return {
    kind: "chart_spec",
    chart_type: chartType,
    ...(labels ? { labels } : {}),
    ...(labelsExpr ? { labels_expr: labelsExpr } : {}),
    ...(dataExpr ? { data_expr: dataExpr } : {}),
    ...(labelKey ? { label_key: labelKey } : {}),
    series,
    smooth,
    curve: resolvedCurve,
    ...(stacking ? { stacking } : {}),
    ...(rawProps.horizontal === true ? { horizontal: true } : {}),
    show_grid: rawProps.grid !== undefined ? Boolean(rawProps.grid) : !isNoAxesDefault,
    show_axes: rawProps.axes !== undefined ? Boolean(rawProps.axes) : !isNoAxesDefault,
    show_legend:
      rawProps.legend !== undefined
        ? Boolean(rawProps.legend)
        : series.length > 1 || chartType === "donut" || chartType === "radar",
    ...(legendPosition ? { legend_position: legendPosition } : {}),
    interactive_legend: rawProps.interactiveLegend !== undefined ? Boolean(rawProps.interactiveLegend) : true,
    show_tooltip: rawProps.tooltip !== undefined ? Boolean(rawProps.tooltip) : chartType !== "sparkline",
    ...(rawProps.showValues === true ? { show_values: true } : {}),
    ...(rawProps.connectNulls === true ? { connect_nulls: true } : {}),
    animate: rawProps.animate !== undefined ? Boolean(rawProps.animate) : true,
    ...(rawProps.zoomable === true ? { zoomable: true } : {}),
    ...(donutRatio !== undefined ? { donut_ratio: donutRatio } : {}),
    ...(barRadius !== undefined ? { bar_radius: barRadius } : {}),
    ...(startAngle !== undefined ? { start_angle_deg: startAngle } : {}),
    ...(endAngle !== undefined ? { end_angle_deg: endAngle } : {}),
    ...(xAxis ? { x_axis: xAxis } : {}),
    ...(yAxis ? { y_axis: yAxis } : {}),
    ...(yAxisRight ? { y_axis_right: yAxisRight } : {}),
    ...(referenceLines && referenceLines.length > 0 ? { reference_lines: referenceLines } : {}),
    ...(referenceBands && referenceBands.length > 0 ? { reference_bands: referenceBands } : {}),
    ...(emptyText ? { empty_text: emptyText } : {}),
  };
}
