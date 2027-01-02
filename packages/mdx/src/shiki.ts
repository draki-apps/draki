import {
  bundledLanguages,
  bundledLanguagesAlias,
  bundledThemes,
  createHighlighter,
  type BundledLanguage,
  type BundledTheme,
  type Highlighter,
  type ThemedToken,
} from "shiki";

export interface ShikiThemeConfig {
  /** Shiki theme name used in light mode (default: `"github-light"`). */
  light?: BundledTheme | (string & {});
  /** Shiki theme name used in dark mode (default: `"github-dark"`). */
  dark?: BundledTheme | (string & {});
}

export interface HighlightedToken {
  text: string;
  lightColor?: string;
  darkColor?: string;
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strikethrough?: boolean;
}

export interface HighlightedCode {
  lines: HighlightedToken[][];
  lang?: string;
  lightBg?: string;
  darkBg?: string;
  lightFg?: string;
  darkFg?: string;
}

export const DEFAULT_SHIKI_THEMES: Required<{ light: BundledTheme; dark: BundledTheme }> = {
  light: "github-light",
  dark: "github-dark",
};

const SHIKI_STATE_KEY = Symbol.for("draki.mdx.shikiState");
const HIGHLIGHT_CACHE_MAX = 512;

interface ShikiRuntimeState {
  highlighter: Highlighter | null;
  loadedThemes: Set<string>;
  loadedLangs: Set<string>;
  defaultThemes: { light: BundledTheme; dark: BundledTheme };
  highlightCache: Map<string, HighlightedCode>;
}

const globalStore = globalThis as Record<symbol, ShikiRuntimeState | undefined>;

function getState(): ShikiRuntimeState {
  const existing = globalStore[SHIKI_STATE_KEY];
  if (existing) {
    existing.highlightCache ??= new Map();
    return existing;
  }
  const created: ShikiRuntimeState = {
    highlighter: null,
    loadedThemes: new Set(),
    loadedLangs: new Set(),
    defaultThemes: { ...DEFAULT_SHIKI_THEMES },
    highlightCache: new Map(),
  };
  globalStore[SHIKI_STATE_KEY] = created;
  return created;
}

const EXTRA_LANG_ALIASES: Record<string, string> = {
  rs: "rust",
  ts: "typescript",
  js: "javascript",
  sh: "bash",
  shell: "bash",
  zsh: "bash",
  yml: "yaml",
  md: "markdown",
  py: "python",
  rb: "ruby",
  "c++": "cpp",
  "c#": "csharp",
  cs: "csharp",
  objc: "objective-c",
  golang: "go",
  kt: "kotlin",
  tf: "hcl",
  htm: "html",
  dockerfile: "docker",
  plaintext: "text",
  txt: "text",
  plain: "text",
};

/** Normalizes a fenced code language tag to a valid Shiki bundled language id (or `undefined` for plain text). */
export function normalizeShikiLang(raw?: string): BundledLanguage | undefined {
  if (!raw) return undefined;
  const trimmed = raw.trim().toLowerCase();
  if (!trimmed) return undefined;
  // Strip attached fence modifiers such as `rust,no_run`, `ts{1,3}`, or `tsx:App.tsx`.
  const base = /^[a-z0-9_+#.-]+/.exec(trimmed)?.[0] ?? trimmed;
  if (!base || base === "text" || base === "plaintext" || base === "txt" || base === "plain") {
    return undefined;
  }
  const mapped = EXTRA_LANG_ALIASES[base] ?? base;
  if (mapped in bundledLanguages) return mapped as BundledLanguage;
  if (mapped in bundledLanguagesAlias) return mapped as BundledLanguage;
  return undefined;
}

function resolveBundledTheme(name: string | undefined, fallback: BundledTheme): BundledTheme {
  if (name && name in bundledThemes) {
    return name as BundledTheme;
  }
  return fallback;
}

/**
 * Preloads a Shiki highlighter asynchronously before synchronous Draki JSX partial evaluation.
 * Reuses the active highlighter instance across incremental rebuilds, loading only new
 * themes or languages on demand.
 */
export async function prepareShiki(
  langs: readonly string[] = [],
  themes?: ShikiThemeConfig,
): Promise<void> {
  const state = getState();
  const lightTheme = resolveBundledTheme(themes?.light, state.defaultThemes.light);
  const darkTheme = resolveBundledTheme(themes?.dark, state.defaultThemes.dark);
  if (themes?.light || themes?.dark) {
    state.defaultThemes = { light: lightTheme, dark: darkTheme };
  }

  const wantedThemes = Array.from(new Set<BundledTheme>([lightTheme, darkTheme]));
  const wantedLangs = Array.from(
    new Set(
      langs
        .map((l) => normalizeShikiLang(l))
        .filter((l): l is BundledLanguage => l !== undefined),
    ),
  );

  if (!state.highlighter) {
    state.highlighter = await createHighlighter({
      themes: wantedThemes,
      langs: wantedLangs,
    });
    for (const t of wantedThemes) state.loadedThemes.add(t);
    for (const l of wantedLangs) state.loadedLangs.add(l);
    return;
  }

  const missingThemes = wantedThemes.filter((t) => !state.loadedThemes.has(t));
  if (missingThemes.length > 0) {
    await state.highlighter.loadTheme(...missingThemes);
    for (const t of missingThemes) state.loadedThemes.add(t);
  }

  const missingLangs = wantedLangs.filter((l) => !state.loadedLangs.has(l));
  if (missingLangs.length > 0) {
    await state.highlighter.loadLanguage(...missingLangs);
    for (const l of missingLangs) state.loadedLangs.add(l);
  }
}

export function resetShikiDefaults(): void {
  getState().defaultThemes = { ...DEFAULT_SHIKI_THEMES };
}

export function getActiveShikiThemes(): { light: BundledTheme; dark: BundledTheme } {
  return { ...getState().defaultThemes };
}

function parseTokenStyle(token: ThemedToken): HighlightedToken {
  const htmlStyle =
    token.htmlStyle && typeof token.htmlStyle === "object"
      ? (token.htmlStyle as Record<string, string>)
      : undefined;

  const lightColor = htmlStyle?.color ?? token.color;
  const darkColor = htmlStyle?.["--shiki-dark"] ?? lightColor;

  const fontStyleBits = token.fontStyle ?? 0;
  const italic =
    (fontStyleBits & 1) !== 0 ||
    htmlStyle?.["font-style"] === "italic" ||
    htmlStyle?.["--shiki-dark-font-style"] === "italic";
  const bold =
    (fontStyleBits & 2) !== 0 ||
    htmlStyle?.["font-weight"] === "bold" ||
    htmlStyle?.["--shiki-dark-font-weight"] === "bold";
  const underline =
    (fontStyleBits & 4) !== 0 ||
    Boolean(htmlStyle?.["text-decoration"]?.includes("underline"));
  const strikethrough =
    (fontStyleBits & 8) !== 0 ||
    Boolean(htmlStyle?.["text-decoration"]?.includes("line-through"));

  return {
    text: token.content,
    ...(lightColor ? { lightColor } : {}),
    ...(darkColor ? { darkColor } : {}),
    ...(bold ? { bold: true } : {}),
    ...(italic ? { italic: true } : {}),
    ...(underline ? { underline: true } : {}),
    ...(strikethrough ? { strikethrough: true } : {}),
  };
}

function tokensHaveSameStyle(a: HighlightedToken, b: HighlightedToken): boolean {
  return (
    a.lightColor === b.lightColor &&
    a.darkColor === b.darkColor &&
    Boolean(a.bold) === Boolean(b.bold) &&
    Boolean(a.italic) === Boolean(b.italic) &&
    Boolean(a.underline) === Boolean(b.underline) &&
    Boolean(a.strikethrough) === Boolean(b.strikethrough)
  );
}

function coalesceLineTokens(tokens: HighlightedToken[]): HighlightedToken[] {
  if (tokens.length === 0) return [];
  const merged: HighlightedToken[] = [];
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i]!;
    if (tok.text.length === 0) continue;
    const prev = merged[merged.length - 1];
    if (prev && tokensHaveSameStyle(prev, tok)) {
      prev.text += tok.text;
    } else {
      merged.push({ ...tok });
    }
  }
  return merged;
}

function freezeHighlightedCode(entry: HighlightedCode): HighlightedCode {
  for (let i = 0; i < entry.lines.length; i++) {
    const line = entry.lines[i]!;
    for (let j = 0; j < line.length; j++) {
      Object.freeze(line[j]);
    }
    Object.freeze(line);
  }
  Object.freeze(entry.lines);
  return Object.freeze(entry);
}

/**
 * Synchronously highlights `code` with the preloaded Shiki dual-theme highlighter.
 * Returns `null` when Shiki has not been initialized or the language is plain text / unloaded.
 */
export function highlightCodeSync(
  code: string,
  rawLang?: string,
  themes?: ShikiThemeConfig,
): HighlightedCode | null {
  const state = getState();
  const hl = state.highlighter;
  if (!hl) return null;

  const lang = normalizeShikiLang(rawLang);
  if (!lang || !state.loadedLangs.has(lang)) return null;

  const lightTheme = resolveBundledTheme(themes?.light, state.defaultThemes.light);
  const darkTheme = resolveBundledTheme(themes?.dark, state.defaultThemes.dark);
  if (!state.loadedThemes.has(lightTheme) || !state.loadedThemes.has(darkTheme)) {
    return null;
  }

  const cacheKey = `${lang}\0${lightTheme}\0${darkTheme}\0${code}`;
  const cached = state.highlightCache.get(cacheKey);
  if (cached) {
    state.highlightCache.delete(cacheKey);
    state.highlightCache.set(cacheKey, cached);
    return cached;
  }

  const result = hl.codeToTokens(code, {
    lang,
    themes: {
      light: lightTheme,
      dark: darkTheme,
    },
  });

  const lightMeta = hl.getTheme(lightTheme);
  const darkMeta = hl.getTheme(darkTheme);

  const lines = result.tokens.map((line) =>
    coalesceLineTokens(line.map(parseTokenStyle)),
  );

  const highlighted = freezeHighlightedCode({
    lines,
    lang,
    lightBg: lightMeta.bg,
    darkBg: darkMeta.bg,
    lightFg: lightMeta.fg,
    darkFg: darkMeta.fg,
  });

  state.highlightCache.set(cacheKey, highlighted);
  if (state.highlightCache.size > HIGHLIGHT_CACHE_MAX) {
    const oldestKey = state.highlightCache.keys().next().value;
    if (oldestKey !== undefined) {
      state.highlightCache.delete(oldestKey);
    }
  }

  return highlighted;
}

/** Disposes the singleton Shiki highlighter (useful in tests). */
export function disposeShiki(): void {
  const state = getState();
  state.highlighter?.dispose();
  state.highlighter = null;
  state.loadedThemes.clear();
  state.loadedLangs.clear();
  state.highlightCache.clear();
  state.defaultThemes = { ...DEFAULT_SHIKI_THEMES };
}
