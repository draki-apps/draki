import { StaticEvalError, type ChartValueFormat } from "@draki/core";

export interface ChartPaletteEntry {
  color: string;
  darkColor: string;
}

function assertValidDecimals(decimals: number, helper: string): number {
  if (
    typeof decimals !== "number" ||
    !Number.isInteger(decimals) ||
    decimals < 0 ||
    decimals > 12
  ) {
    throw new StaticEvalError(
      `Invalid decimals "${String(decimals)}" in chartFormats.${helper}(); expected integer in 0..12.`,
      { prop: "decimals" },
    );
  }
  return decimals;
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
      prefix: symbol,
    };
  },
  unit(suffix: string, decimals = 1): ChartValueFormat {
    return {
      notation: "compact",
      decimals: assertValidDecimals(decimals, "unit"),
      suffix,
    };
  },
} as const;
