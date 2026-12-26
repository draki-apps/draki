import { extractBinding } from "../proxy.ts";
import { toIrExpr } from "../ops.ts";
import { parseColorSpec } from "../tailwind/palette.ts";
import {
  StaticEvalError,
  type IrChartColor,
  type IrChartKind,
  type IrChartSeries,
  type IrChartSpec,
  type IrExpr,
} from "../types.ts";

const VALID_CHART_TYPES = new Set<IrChartKind>([
  "line",
  "area",
  "bar",
  "donut",
  "sparkline",
]);

const DEFAULT_LIGHT_PALETTE = [
  "indigo-500",
  "emerald-500",
  "amber-500",
  "rose-500",
  "sky-500",
  "violet-500",
];

const DEFAULT_DARK_PALETTE = [
  "indigo-400",
  "emerald-400",
  "amber-400",
  "rose-400",
  "sky-400",
  "violet-400",
];

function resolveChartColor(raw: unknown, fallbackSpec: string, propLabel: string): IrChartColor {
  const spec = raw === undefined ? fallbackSpec : raw;
  if (typeof spec !== "string" || spec.trim().length === 0) {
    throw new StaticEvalError(`<Chart> ${propLabel} must be a Tailwind color name or hex color.`, {
      tag: "Chart",
      prop: propLabel,
    });
  }
  const parsed = parseColorSpec(spec.trim());
  if (!parsed) {
    throw new StaticEvalError(
      `Unsupported color "${spec}" in <Chart> ${propLabel}. Use Tailwind tokens (e.g. "indigo-500") or hex ("#4f46e5").`,
      { tag: "Chart", prop: propLabel },
    );
  }
  return parsed;
}

function asNumericArray(val: unknown, label: string): number[] | undefined {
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

/**
 * Compile-time validation and lowering for `<Chart>` into canonical `IrChartSpec`.
 * Supports static number arrays, static JS object arrays, dynamic Rust contract
 * getters (`model.*`), `draki_ops` list expressions, and `Vec<Struct>` bindings.
 */
export function lowerChartSpec(rawProps: Record<string, unknown>): IrChartSpec {
  const rawType = rawProps.chartType ?? rawProps.type ?? "line";
  if (typeof rawType !== "string" || !VALID_CHART_TYPES.has(rawType as IrChartKind)) {
    throw new StaticEvalError(
      `<Chart chartType={...}> must be one of "line", "area", "bar", "donut", or "sparkline".`,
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
    if (typeof rawLabelKey !== "string" || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(rawLabelKey)) {
      throw new StaticEvalError(`<Chart labelKey={...}> must be a valid field identifier.`, {
        tag: "Chart",
        prop: "labelKey",
      });
    }
    labelKey = rawLabelKey;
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
        ? resolveChartColor(rec.darkColor, DEFAULT_DARK_PALETTE[idx % DEFAULT_DARK_PALETTE.length]!, `series[${idx}].darkColor`)
        : rec.color === undefined
          ? resolveChartColor(undefined, DEFAULT_DARK_PALETTE[idx % DEFAULT_DARK_PALETTE.length]!, `series[${idx}].darkColor`)
          : undefined;

    let values = asNumericArray(rec.values, `series[${idx}].values`);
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
      if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(rec.dataKey)) {
        throw new StaticEvalError(
          `<Chart series[${idx}].dataKey> "${rec.dataKey}" must be a valid field identifier.`,
          { tag: "Chart", prop: "series" },
        );
      }
      if (staticRows) {
        values = staticRows.map((row) => {
          const v = Number(row[rec.dataKey as string]);
          return Number.isFinite(v) ? v : 0;
        });
      } else if (dataExpr) {
        dataKey = rec.dataKey;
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

    const strokeWidth =
      typeof rec.strokeWidth === "number" && Number.isFinite(rec.strokeWidth) && rec.strokeWidth > 0
        ? rec.strokeWidth
        : undefined;

    return {
      label,
      ...(dataKey ? { data_key: dataKey } : {}),
      ...(values ? { values } : {}),
      ...(valuesExpr ? { values_expr: valuesExpr } : {}),
      color,
      ...(darkColor ? { dark_color: darkColor } : {}),
      ...(rec.area === true || chartType === "area" ? { fill_area: true } : {}),
      ...(strokeWidth !== undefined ? { stroke_width: strokeWidth } : {}),
    };
  });

  const donutRatio =
    typeof rawProps.donutRatio === "number" &&
    Number.isFinite(rawProps.donutRatio) &&
    rawProps.donutRatio >= 0 &&
    rawProps.donutRatio < 0.95
      ? rawProps.donutRatio
      : chartType === "donut"
        ? 0.62
        : undefined;

  const barRadius =
    typeof rawProps.barRadius === "number" && Number.isFinite(rawProps.barRadius) && rawProps.barRadius >= 0
      ? rawProps.barRadius
      : chartType === "bar"
        ? 4
        : undefined;

  return {
    kind: "chart_spec",
    chart_type: chartType,
    ...(labels ? { labels } : {}),
    ...(labelsExpr ? { labels_expr: labelsExpr } : {}),
    ...(dataExpr ? { data_expr: dataExpr } : {}),
    ...(labelKey ? { label_key: labelKey } : {}),
    series,
    smooth: rawProps.smooth !== undefined ? Boolean(rawProps.smooth) : chartType !== "bar",
    show_grid: rawProps.grid !== undefined ? Boolean(rawProps.grid) : chartType !== "sparkline" && chartType !== "donut",
    show_axes: rawProps.axes !== undefined ? Boolean(rawProps.axes) : chartType !== "sparkline" && chartType !== "donut",
    show_legend: rawProps.legend !== undefined ? Boolean(rawProps.legend) : series.length > 1 || chartType === "donut",
    show_tooltip: rawProps.tooltip !== undefined ? Boolean(rawProps.tooltip) : chartType !== "sparkline",
    animate: rawProps.animate !== undefined ? Boolean(rawProps.animate) : true,
    ...(donutRatio !== undefined ? { donut_ratio: donutRatio } : {}),
    ...(barRadius !== undefined ? { bar_radius: barRadius } : {}),
  };
}
