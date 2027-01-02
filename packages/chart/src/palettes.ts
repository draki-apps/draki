import {
  StaticEvalError,
  parseCssColor,
  type ChartValueFormat,
  type ChartValueNotation,
} from "@draki/core";

export interface ChartPaletteEntry {
  color: string;
  darkColor: string;
}

const VALID_NOTATIONS = new Set<ChartValueNotation>([
  "auto",
  "compact",
  "fixed",
  "percent",
]);

function assertValidDecimals(decimals: number, helper: string): number {
  if (
    typeof decimals !== "number" ||
    !Number.isInteger(decimals) ||
    decimals < 0 ||
    decimals > 6
  ) {
    throw new StaticEvalError(
      `Invalid decimals "${String(decimals)}" in chartFormats.${helper}(); expected integer in 0..6.`,
      { prop: "decimals" },
    );
  }
  return decimals;
}

function assertNonEmptyFormatAffix(
  val: unknown,
  helper: string,
  prop: "symbol" | "suffix",
): string {
  if (typeof val !== "string" || val.length === 0) {
    throw new StaticEvalError(
      `Invalid ${prop} "${String(val)}" in chartFormats.${helper}(); expected non-empty string.`,
      { prop },
    );
  }
  return val;
}

/** Curated light/dark accessible chart color palettes. */
export const chartPalettes = {
  default: [
    { color: "#6366f1", darkColor: "#818cf8" },
    { color: "#10b981", darkColor: "#34d399" },
    { color: "#f59e0b", darkColor: "#fbbf24" },
    { color: "#f43f5e", darkColor: "#fb7185" },
    { color: "#0ea5e9", darkColor: "#38bdf8" },
    { color: "#8b5cf6", darkColor: "#a78bfa" },
    { color: "#14b8a6", darkColor: "#2dd4bf" },
    { color: "#f97316", darkColor: "#fb923c" },
  ],
  ocean: [
    { color: "#006cec", darkColor: "#419cff" },
    { color: "#0ea5e9", darkColor: "#38bdf8" },
    { color: "#14b8a6", darkColor: "#2dd4bf" },
    { color: "#6366f1", darkColor: "#818cf8" },
    { color: "#0284c7", darkColor: "#7dd3fc" },
    { color: "#0891b2", darkColor: "#22d3ee" },
  ],
  emerald: [
    { color: "#10b981", darkColor: "#34d399" },
    { color: "#14b8a6", darkColor: "#2dd4bf" },
    { color: "#22c55e", darkColor: "#4ade80" },
    { color: "#84cc16", darkColor: "#a3e635" },
    { color: "#059669", darkColor: "#6ee7b7" },
  ],
  warm: [
    { color: "#f59e0b", darkColor: "#fbbf24" },
    { color: "#f97316", darkColor: "#fb923c" },
    { color: "#f43f5e", darkColor: "#fb7185" },
    { color: "#ef4444", darkColor: "#f87171" },
    { color: "#eab308", darkColor: "#facc15" },
  ],
  monochrome: [
    { color: "#18181b", darkColor: "#f4f4f5" },
    { color: "#52525b", darkColor: "#a1a1aa" },
    { color: "#71717a", darkColor: "#71717a" },
    { color: "#a1a1aa", darkColor: "#52525b" },
  ],
} as const satisfies Record<string, readonly ChartPaletteEntry[]>;

export type ChartPaletteName = keyof typeof chartPalettes;
export type ChartPaletteInput = ChartPaletteName | readonly ChartPaletteEntry[];

/**
 * Validates and resolves a named palette (`"ocean"`, `"emerald"`, etc.) or custom
 * `ChartPaletteEntry[]` list into verified light/dark CSS color pairs.
 */
export function resolveChartPalette(
  palette: ChartPaletteInput,
  tag = "Chart",
): readonly ChartPaletteEntry[] {
  if (typeof palette === "string") {
    if (Object.prototype.hasOwnProperty.call(chartPalettes, palette)) {
      return chartPalettes[palette as ChartPaletteName];
    }
    throw new StaticEvalError(
      `Unknown chart palette "${palette}" on <${tag}>. Expected one of: ${Object.keys(chartPalettes).join(", ")}.`,
      { tag, prop: "palette" },
    );
  }

  if (!Array.isArray(palette) || palette.length === 0) {
    throw new StaticEvalError(
      `<${tag} palette={...}> must be a palette name or non-empty ChartPaletteEntry[] array.`,
      { tag, prop: "palette" },
    );
  }

  for (let i = 0; i < palette.length; i++) {
    const entry = palette[i] as ChartPaletteEntry | undefined;
    if (!entry || typeof entry !== "object") {
      throw new StaticEvalError(
        `<${tag} palette[${i}]> must be a { color, darkColor } object.`,
        { tag, prop: "palette" },
      );
    }
    if (
      typeof entry.color !== "string" ||
      entry.color.trim().length === 0 ||
      parseCssColor(entry.color.trim()) === null
    ) {
      throw new StaticEvalError(
        `Invalid CSS color "${String(entry.color)}" in <${tag} palette[${i}].color>.`,
        { tag, prop: "palette" },
      );
    }
    if (
      typeof entry.darkColor !== "string" ||
      entry.darkColor.trim().length === 0 ||
      parseCssColor(entry.darkColor.trim()) === null
    ) {
      throw new StaticEvalError(
        `Invalid CSS color "${String(entry.darkColor)}" in <${tag} palette[${i}].darkColor>.`,
        { tag, prop: "palette" },
      );
    }
  }

  return palette;
}

/**
 * Deterministically picks the `(color, darkColor)` pair for `seriesIndex`, wrapping cleanly
 * around the palette length when rendering multi-series charts with more series than swatches.
 */
export function resolvePaletteColor(
  palette: ChartPaletteInput,
  seriesIndex: number,
  tag = "Chart",
): ChartPaletteEntry {
  if (typeof seriesIndex !== "number" || !Number.isInteger(seriesIndex) || seriesIndex < 0) {
    throw new StaticEvalError(
      `Invalid seriesIndex "${String(seriesIndex)}" in resolvePaletteColor(); expected non-negative integer.`,
      { tag, prop: "seriesIndex" },
    );
  }
  const entries = resolveChartPalette(palette, tag);
  return entries[seriesIndex % entries.length]!;
}

/** Declarative zero-JS value formatter presets for axes, data labels, and tooltips. */
export const chartFormats = {
  compact(decimals = 1): ChartValueFormat {
    return { notation: "compact", decimals: assertValidDecimals(decimals, "compact") };
  },
  integer(): ChartValueFormat {
    return { notation: "fixed", decimals: 0 };
  },
  decimal(decimals = 2): ChartValueFormat {
    return { notation: "fixed", decimals: assertValidDecimals(decimals, "decimal") };
  },
  percent(decimals = 0): ChartValueFormat {
    return { notation: "percent", decimals: assertValidDecimals(decimals, "percent") };
  },
  currency(symbol = "$", decimals = 1): ChartValueFormat {
    return {
      notation: "compact",
      decimals: assertValidDecimals(decimals, "currency"),
      prefix: assertNonEmptyFormatAffix(symbol, "currency", "symbol"),
    };
  },
  unit(suffix: string, decimals = 1): ChartValueFormat {
    return {
      notation: "compact",
      decimals: assertValidDecimals(decimals, "unit"),
      suffix: assertNonEmptyFormatAffix(suffix, "unit", "suffix"),
    };
  },
  custom(format: ChartValueFormat): ChartValueFormat {
    if (!format || typeof format !== "object" || Array.isArray(format)) {
      throw new StaticEvalError(
        `Invalid format in chartFormats.custom(); expected ChartValueFormat object.`,
        { prop: "format" },
      );
    }
    const out: ChartValueFormat = {};
    if (format.notation !== undefined) {
      if (typeof format.notation !== "string" || !VALID_NOTATIONS.has(format.notation)) {
        throw new StaticEvalError(
          `Invalid notation "${String(format.notation)}" in chartFormats.custom(); expected "auto", "compact", "fixed", or "percent".`,
          { prop: "notation" },
        );
      }
      out.notation = format.notation;
    }
    if (format.decimals !== undefined) {
      out.decimals = assertValidDecimals(format.decimals, "custom");
    }
    if (format.prefix !== undefined) {
      if (typeof format.prefix !== "string") {
        throw new StaticEvalError(
          `Invalid prefix "${String(format.prefix)}" in chartFormats.custom(); expected string.`,
          { prop: "prefix" },
        );
      }
      if (format.prefix.length > 0) out.prefix = format.prefix;
    }
    if (format.suffix !== undefined) {
      if (typeof format.suffix !== "string") {
        throw new StaticEvalError(
          `Invalid suffix "${String(format.suffix)}" in chartFormats.custom(); expected string.`,
          { prop: "suffix" },
        );
      }
      if (format.suffix.length > 0) out.suffix = format.suffix;
    }
    return out;
  },
} as const;
