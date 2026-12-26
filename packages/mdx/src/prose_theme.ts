import type { ShikiThemeConfig } from "./shiki.ts";

export type ProseSize = "sm" | "base" | "lg";
export type ProseColor = "neutral" | "slate" | "zinc" | "gray" | "stone";

export interface ProseOptions {
  /** Typography scale (`prose-sm`, `prose` / `prose-base`, `prose-lg`). Defaults to `"base"`. */
  size?: ProseSize;
  /** Neutral color palette (`prose-neutral`, `prose-slate`, `prose-zinc`, etc.). Defaults to `"neutral"`. */
  color?: ProseColor;
  /** Max readable measure Tailwind class (default: `"max-w-3xl"`). Set `""` to fill full width. */
  maxWidth?: string;
  /** Dual-theme Shiki configuration for fenced code blocks. */
  shiki?: ShikiThemeConfig;
  /** Render a native clipboard Copy button on fenced code blocks (default: `true`). */
  copyableCode?: boolean;
  /** Display line numbers in fenced code blocks (default: `false`). */
  showLineNumbers?: boolean;
}

export interface ResolvedProseTokens {
  scale: ProseSize;
  palette: ProseColor;
  rootGap: string;
  maxWidth: string;
  bodyText: string;
  headingColor: string;
  mutedText: string;
  linkText: string;
  h1: string;
  h2: string;
  h3: string;
  h4: string;
  h5: string;
  h6: string;
  blockquote: string;
  blockquoteText: string;
  inlineCode: string;
  codeTextSize: string;
  codeLineHeight: string;
  listGap: string;
  listIndent: string;
  bulletColor: string;
  tableBorder: string;
  tableHeaderBg: string;
  tableRowBorder: string;
  hrPadding: string;
  shiki?: ShikiThemeConfig;
  copyableCode: boolean;
  showLineNumbers: boolean;
}

interface ScaleMetrics {
  rootGap: string;
  bodySize: string;
  h1Size: string;
  h2Size: string;
  h3Size: string;
  h4Size: string;
  h5Size: string;
  h6Size: string;
  codeSize: string;
  listGap: string;
  listIndent: string;
  hrPadding: string;
}

const SCALE_TABLE: Record<ProseSize, ScaleMetrics> = {
  sm: {
    rootGap: "gap-3",
    bodySize: "text-sm leading-relaxed",
    h1Size: "text-2xl leading-tight",
    h2Size: "text-xl leading-snug",
    h3Size: "text-lg leading-snug",
    h4Size: "text-base leading-normal",
    h5Size: "text-sm leading-normal",
    h6Size: "text-xs leading-normal",
    codeSize: "text-xs",
    listGap: "gap-1.5",
    listIndent: "pl-4",
    hrPadding: "py-3",
  },
  base: {
    rootGap: "gap-4",
    bodySize: "text-base leading-relaxed",
    h1Size: "text-3xl leading-tight",
    h2Size: "text-2xl leading-snug",
    h3Size: "text-xl leading-snug",
    h4Size: "text-lg leading-normal",
    h5Size: "text-base leading-normal",
    h6Size: "text-sm leading-normal",
    codeSize: "text-sm",
    listGap: "gap-2",
    listIndent: "pl-5",
    hrPadding: "py-4",
  },
  lg: {
    rootGap: "gap-5",
    bodySize: "text-lg leading-relaxed",
    h1Size: "text-4xl leading-tight",
    h2Size: "text-3xl leading-snug",
    h3Size: "text-2xl leading-snug",
    h4Size: "text-xl leading-normal",
    h5Size: "text-lg leading-normal",
    h6Size: "text-base leading-normal",
    codeSize: "text-sm",
    listGap: "gap-2.5",
    listIndent: "pl-6",
    hrPadding: "py-5",
  },
};

export function resolveProseTokens(options: ProseOptions = {}): ResolvedProseTokens {
  const scale = options.size ?? "base";
  const p = options.color ?? "neutral";
  const m = SCALE_TABLE[scale];

  const headingColor = `text-${p}-900 dark:text-${p}-50`;
  const bodyColor = `text-${p}-700 dark:text-${p}-300`;
  const mutedText = `text-${p}-500 dark:text-${p}-400`;

  return {
    scale,
    palette: p,
    rootGap: m.rootGap,
    maxWidth: options.maxWidth ?? "max-w-3xl",
    bodyText: `${m.bodySize} ${bodyColor}`,
    headingColor,
    mutedText,
    linkText: "text-blue-600 dark:text-blue-400 underline",
    h1: `${m.h1Size} font-bold ${headingColor}`,
    h2: `${m.h2Size} font-semibold ${headingColor}`,
    h3: `${m.h3Size} font-semibold ${headingColor}`,
    h4: `${m.h4Size} font-semibold ${headingColor}`,
    h5: `${m.h5Size} font-medium ${headingColor}`,
    h6: `${m.h6Size} font-medium ${mutedText}`,
    blockquote: `w-full border-l-4 border-${p}-300 dark:border-${p}-700 bg-${p}-50/60 dark:bg-${p}-900/40 pl-4 pr-4 py-3 rounded-r-lg`,
    blockquoteText: `${m.bodySize} italic text-${p}-600 dark:text-${p}-300`,
    inlineCode: `font-mono ${m.codeSize} text-${p}-900 dark:text-${p}-100 bg-${p}-100 dark:bg-${p}-800 rounded px-1`,
    codeTextSize: m.codeSize,
    codeLineHeight: "leading-relaxed",
    listGap: m.listGap,
    listIndent: m.listIndent,
    bulletColor: `text-${p}-400 dark:text-${p}-500`,
    tableBorder: `border border-${p}-200 dark:border-${p}-800`,
    tableHeaderBg: `bg-${p}-100/80 dark:bg-${p}-900/80`,
    tableRowBorder: `border-b border-${p}-200 dark:border-${p}-800`,
    hrPadding: m.hrPadding,
    ...(options.shiki ? { shiki: options.shiki } : {}),
    copyableCode: options.copyableCode ?? true,
    showLineNumbers: options.showLineNumbers ?? false,
  };
}
