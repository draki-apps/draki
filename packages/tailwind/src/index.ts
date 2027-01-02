import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { __unstable__loadDesignSystem, compile } from "tailwindcss";
import {
  ALL_DRAKI_ENGINES,
  StaticEvalError,
  setActiveStylePlugin,
  type CompiledStyleRule,
  type CssDeclaration,
  type InteractionState,
  type ResolvedClassStyles,
  type StylePlugin,
  type StylePluginInitOptions,
} from "@draki/core";
import { parseCompiledTailwindCss } from "./ast.ts";

/**
 * Default maximum number of unique class-list combinations retained in `resolveCache`.
 * Bounds memory growth during long-running `draki dev` / warm daemon sessions via O(1) LRU eviction.
 */
export const DEFAULT_RESOLVE_CACHE_MAX_ENTRIES = 4096;

const DEFAULT_TAILWIND_ENTRY_CSS = [
  '@import "tailwindcss/theme.css" layer(theme);',
  '@import "tailwindcss/utilities.css" layer(utilities);',
  "@custom-variant dark (&:where([data-draki-dark]));",
].join("\n");

const req = createRequire(import.meta.url);
const TW_PKG_DIR = dirname(req.resolve("tailwindcss/package.json"));
const TW_INDEX_DIR = dirname(req.resolve("tailwindcss/index.css"));
const BUILTIN_TW_SHEETS = new Map<string, { path: string; base: string; content: string }>();

const SIMPLE_THEME_FN_RE = /^--theme\(\s*(--[a-zA-Z0-9_-]+)(?:\s*,\s*([^)]+))?\s*\)$/;
const PLAIN_CSS_VAR_NAME_RE = /^--[a-zA-Z0-9_-]+$/;
const CSS_THEME_FUNC_CHECK_RE = /(?:--alpha|--spacing|--theme|\btheme)\s*\(/;
const TAILWIND_IMPORT_RE = /@import\s+["']tailwindcss(?:\/[^"']*)?["']/;
const DARK_VARIANT_RE = /@custom-variant\s+dark\b/;
const THEME_OPTION_REFERENCE = 2;

const DRAKI_TAILWIND_DEBUG_STATS_SYMBOL = Symbol.for("draki.tailwind.debugStats");

function isVarIdentChar(c: number): boolean {
  return (
    (c >= 97 && c <= 122) || // a-z
    (c >= 65 && c <= 90) || // A-Z
    (c >= 48 && c <= 57) || // 0-9
    c === 45 || // -
    c === 95 // _
  );
}

function hasAsciiWhitespace(str: string): boolean {
  const len = str.length;
  if (len === 0) return false;
  if (str.charCodeAt(0) <= 32 || str.charCodeAt(len - 1) <= 32) return true;
  if (str.indexOf(" ") !== -1) return true;
  for (let i = 1; i < len - 1; i++) {
    if (str.charCodeAt(i) <= 32) return true;
  }
  return false;
}

function pushUniqueToken(
  target: string[],
  seenSet: Set<string> | null,
  tok: string,
): Set<string> | null {
  if (seenSet !== null) {
    if (!seenSet.has(tok)) {
      seenSet.add(tok);
      target.push(tok);
    }
    return seenSet;
  }
  for (let i = 0; i < target.length; i++) {
    if (target[i] === tok) return null;
  }
  target.push(tok);
  if (target.length > 16) {
    return new Set(target);
  }
  return null;
}

/**
 * Zero-regex class-list tokenizer that scans ASCII whitespace (`<= 32`) in a single pass
 * and returns deduplicated non-empty utility tokens in first-seen order.
 */
export function tokenizeClassList(raw: string): string[] {
  const len = raw.length;
  if (len === 0) return [];
  const out: string[] = [];
  let seenSet: Set<string> | null = null;
  let i = 0;

  while (i < len) {
    while (i < len && raw.charCodeAt(i) <= 32) i++;
    if (i >= len) break;
    const start = i;
    while (i < len && raw.charCodeAt(i) > 32) i++;
    seenSet = pushUniqueToken(out, seenSet, raw.slice(start, i));
  }
  return out;
}

function normalizeTokenInputs(tokens: readonly string[]): string[] {
  const uniqueTokens: string[] = [];
  let seenSet: Set<string> | null = null;

  for (let idx = 0; idx < tokens.length; idx++) {
    const raw = tokens[idx]!;
    const len = raw.length;
    if (len === 0) continue;

    let i = 0;
    while (i < len && raw.charCodeAt(i) <= 32) i++;
    if (i >= len) continue;

    let e = len;
    while (e > i && raw.charCodeAt(e - 1) <= 32) e--;
    let hasInnerWs = false;
    for (let k = i; k < e; k++) {
      if (raw.charCodeAt(k) <= 32) {
        hasInnerWs = true;
        break;
      }
    }

    if (!hasInnerWs) {
      const tok = i === 0 && e === len ? raw : raw.slice(i, e);
      seenSet = pushUniqueToken(uniqueTokens, seenSet, tok);
      continue;
    }

    while (i < e) {
      while (i < e && raw.charCodeAt(i) <= 32) i++;
      if (i >= e) break;
      const start = i;
      while (i < e && raw.charCodeAt(i) > 32) i++;
      seenSet = pushUniqueToken(uniqueTokens, seenSet, raw.slice(start, i));
    }
  }

  return uniqueTokens;
}

function stripCssComments(css: string): string {
  if (!css.includes("/*")) return css;
  let out = "";
  let i = 0;
  let quote = 0;
  while (i < css.length) {
    const c = css.charCodeAt(i);
    if (quote !== 0) {
      if (c === 92 /* \ */ && i + 1 < css.length) {
        out += css.slice(i, i + 2);
        i += 2;
        continue;
      }
      if (c === quote) quote = 0;
      out += css[i]!;
      i++;
      continue;
    }
    if (c === 34 /* " */ || c === 39 /* ' */) {
      quote = c;
      out += css[i]!;
      i++;
      continue;
    }
    if (c === 47 /* / */ && i + 1 < css.length && css.charCodeAt(i + 1) === 42 /* * */) {
      const closeIdx = css.indexOf("*/", i + 2);
      if (closeIdx === -1) break;
      out += " ";
      i = closeIdx + 2;
      continue;
    }
    out += css[i]!;
    i++;
  }
  return out;
}

function buildEntryStylesheet(userCss?: string): string {
  if (!userCss || userCss.trim().length === 0) {
    return DEFAULT_TAILWIND_ENTRY_CSS;
  }

  const detectable = stripCssComments(userCss);
  const hasTailwindImport = TAILWIND_IMPORT_RE.test(detectable);
  const hasDarkVariant = DARK_VARIANT_RE.test(detectable);

  const parts: string[] = [];
  if (!hasTailwindImport) {
    parts.push(
      '@import "tailwindcss/theme.css" layer(theme);',
      '@import "tailwindcss/utilities.css" layer(utilities);',
    );
  }
  parts.push(userCss);
  if (!hasDarkVariant) {
    parts.push("@custom-variant dark (&:where([data-draki-dark]));");
  }
  return parts.join("\n");
}

function createStylesheetLoader(projectDir: string) {
  const fileCache = new Map<string, { path: string; base: string; content: string }>();

  return async (id: string, base: string) => {
    const cacheKey = `${base}\0${id}`;
    const cached = fileCache.get(cacheKey);
    if (cached) return cached;

    // Normalize `@import "tailwindcss"` to theme + utilities without preflight reset rules.
    if (id === "tailwindcss") {
      const virtualSheet = {
        path: resolve(TW_PKG_DIR, "draki-virtual.css"),
        base: TW_PKG_DIR,
        content: [
          '@import "./theme.css" layer(theme);',
          '@import "./utilities.css" layer(utilities);',
        ].join("\n"),
      };
      fileCache.set(cacheKey, virtualSheet);
      return virtualSheet;
    }

    const searchPaths = [base, projectDir, TW_PKG_DIR, TW_INDEX_DIR];
    let resolvedPath: string;
    try {
      resolvedPath = req.resolve(id, { paths: searchPaths });
    } catch {
      resolvedPath = resolve(base, id);
    }

    // Tailwind's own installed package CSS files are immutable within a process;
    // reuse their contents across createStylePlugin calls while keeping user files fresh.
    if (resolvedPath.startsWith(TW_PKG_DIR)) {
      const builtin = BUILTIN_TW_SHEETS.get(resolvedPath);
      if (builtin) {
        fileCache.set(cacheKey, builtin);
        return builtin;
      }
    }

    try {
      const content = await readFile(resolvedPath, "utf8");
      const loaded = {
        path: resolvedPath,
        base: dirname(resolvedPath),
        content,
      };
      if (resolvedPath.startsWith(TW_PKG_DIR)) {
        BUILTIN_TW_SHEETS.set(resolvedPath, loaded);
      }
      fileCache.set(cacheKey, loaded);
      return loaded;
    } catch (err) {
      throw new StaticEvalError(
        `Failed to load CSS stylesheet "${id}" referenced from "${base}": ${
          err instanceof Error ? err.message : String(err)
        }`,
      );
    }
  };
}

function tryExtractDefaultThemeVars(
  designSystem: Awaited<ReturnType<typeof __unstable__loadDesignSystem>>,
): Map<string, string> | null {
  const vars = new Map<string, string>();
  for (const [key, entry] of designSystem.theme.entries()) {
    if (!key.startsWith("--")) continue;
    if ((entry.options & THEME_OPTION_REFERENCE) !== 0) continue;
    if (!PLAIN_CSS_VAR_NAME_RE.test(key)) return null;

    const val = entry.value;
    if (CSS_THEME_FUNC_CHECK_RE.test(val)) {
      const m = SIMPLE_THEME_FN_RE.exec(val.trim());
      if (!m) return null;
      const refKey = m[1]!;
      const fallback = m[2]?.trim();
      const hasRef = designSystem.theme.get([refKey as `--${string}`]) !== null;
      if (hasRef) {
        vars.set(key, `var(${refKey})`);
      } else if (fallback && fallback !== "initial") {
        vars.set(key, fallback);
      }
      continue;
    }
    vars.set(key, val);
  }
  return vars;
}

export interface TailwindPluginOptions extends StylePluginInitOptions {
  /** Optional inline CSS source (useful for tests or programmatic `@theme` injection). */
  cssSource?: string;
  /**
   * Maximum number of unique class-list combinations retained in `resolveCache` (LRU).
   * Defaults to `DEFAULT_RESOLVE_CACHE_MAX_ENTRIES` (`4096`).
   */
  maxResolveCacheEntries?: number;
}

type TokenVariant = Parameters<
  Awaited<ReturnType<typeof __unstable__loadDesignSystem>>["printVariant"]
>[0];

type TokenSortKey = {
  variants: readonly TokenVariant[];
  propertyOrder: readonly number[];
  propertyCount: number;
};

type MatchedRuleEntry = {
  isBase: boolean;
  order: number;
  sortKey: TokenSortKey | null;
  variantBits: bigint;
  rule: CompiledStyleRule;
};

interface ResolveLruNode {
  key: string;
  rules: CompiledStyleRule[];
  unknownTokens: string[];
  prev: ResolveLruNode | null;
  next: ResolveLruNode | null;
}

function compareNatural(a: string, b: string): number {
  const minLen = a.length < b.length ? a.length : b.length;
  for (let i = 0; i < minLen; i++) {
    const ca = a.charCodeAt(i);
    const cb = b.charCodeAt(i);
    if (ca >= 48 && ca <= 57 && cb >= 48 && cb <= 57) {
      let ea = i + 1;
      while (ea < a.length && a.charCodeAt(ea) >= 48 && a.charCodeAt(ea) <= 57) ea++;
      let eb = i + 1;
      while (eb < b.length && b.charCodeAt(eb) >= 48 && b.charCodeAt(eb) <= 57) eb++;
      const fa = a.slice(i, ea);
      const fb = b.slice(i, eb);
      const diff = Number(fa) - Number(fb);
      if (diff !== 0) return diff;
      if (fa < fb) return -1;
      if (fa > fb) return 1;
      continue;
    }
    if (ca !== cb) return ca - cb;
  }
  return a.length - b.length;
}

function comparePropertySort(
  orderA: readonly number[],
  countA: number,
  orderB: readonly number[],
  countB: number,
): number {
  let h = 0;
  while (h < orderA.length && h < orderB.length && orderA[h] === orderB[h]) h++;
  if (h < orderA.length || h < orderB.length) {
    return (orderA[h] ?? Infinity) - (orderB[h] ?? Infinity);
  }
  return countB - countA;
}

function computeVariantBits(
  variants: readonly TokenVariant[],
  variantOrder: ReadonlyMap<TokenVariant, number>,
): bigint {
  let bits = 0n;
  for (let i = 0; i < variants.length; i++) {
    const ord = variantOrder.get(variants[i]!);
    if (ord !== undefined) {
      bits |= 1n << BigInt(ord);
    }
  }
  return bits;
}

function computeTokenSortKey(
  designSystem: Awaited<ReturnType<typeof __unstable__loadDesignSystem>>,
  tok: string,
): TokenSortKey | null {
  if (designSystem.invalidCandidates.has(tok)) return null;
  const candidates = designSystem.parseCandidate(tok);
  let best: TokenSortKey | null = null;

  for (const cand of candidates) {
    const compiled = designSystem.compileAstNodes(cand, 1);
    for (const item of compiled) {
      const { order, count } = item.propertySort;
      if (
        !best ||
        comparePropertySort(order, count, best.propertyOrder, best.propertyCount) < 0
      ) {
        best = {
          variants: cand.variants,
          propertyOrder: order,
          propertyCount: count,
        };
      }
    }
  }

  return best;
}

/**
 * Zero-regex `var(--name)` scanner for dark-mode custom property dependency collection.
 */
function scanDirectVarRefs(raw: string, target: string[]): void {
  let idx = raw.indexOf("var(");
  if (idx === -1) return;
  const len = raw.length;

  while (idx !== -1) {
    let i = idx + 4;
    while (i < len && raw.charCodeAt(i) <= 32) i++;
    if (i + 2 < len && raw.charCodeAt(i) === 45 && raw.charCodeAt(i + 1) === 45) {
      let end = i + 2;
      while (end < len && isVarIdentChar(raw.charCodeAt(end))) end++;
      if (end > i + 2) {
        target.push(raw.slice(i, end));
      }
      idx = raw.indexOf("var(", end);
    } else {
      idx = raw.indexOf("var(", i);
    }
  }
}

function collectTransitiveDarkVarNames(
  rawValues: readonly string[],
  localVars: ReadonlyMap<string, string>,
  themeVars: ReadonlyMap<string, string>,
  effectiveDarkVars: ReadonlyMap<string, string>,
): Set<string> {
  const queue: string[] = [];
  for (let i = 0; i < rawValues.length; i++) {
    scanDirectVarRefs(rawValues[i]!, queue);
  }
  if (queue.length === 0) return new Set();

  const visited = new Set<string>();
  const needed = new Set<string>();

  for (let idx = 0; idx < queue.length; idx++) {
    const name = queue[idx]!;
    if (visited.has(name)) continue;
    visited.add(name);

    const localVal = localVars.get(name);
    if (localVal && localVal !== "initial") {
      scanDirectVarRefs(localVal, queue);
    }
    const lightVal = themeVars.get(name);
    if (lightVal && lightVal !== "initial") {
      scanDirectVarRefs(lightVal, queue);
    }
    const darkVal = effectiveDarkVars.get(name);
    if (darkVal !== undefined) {
      needed.add(name);
      if (darkVal !== "initial") {
        scanDirectVarRefs(darkVal, queue);
      }
    }
  }

  return needed;
}

function buildOrderedDarkVarDecls(
  needed: ReadonlySet<string>,
  effectiveDarkVars: ReadonlyMap<string, string>,
): CssDeclaration[] {
  const decls: CssDeclaration[] = [];
  for (const [k, v] of effectiveDarkVars) {
    if (needed.has(k)) {
      decls.push({ property: k, value: v });
    }
  }
  return decls;
}

function dataScopeKey(rule: CompiledStyleRule): string {
  const { dataAttr, dataValue } = rule.selector;
  if (dataAttr === undefined) return "";
  return dataValue === undefined ? `d:${dataAttr}` : `d:${dataAttr}=${dataValue}`;
}

/**
 * Injects dark-mode CSS custom property overrides (`.dark` / `[data-draki-dark]` /
 * `@media (prefers-color-scheme: dark)`) for any matched rules whose declarations
 * transitively reference overridden custom properties, placed before explicit `dark:*`
 * rules so explicit `dark:*` utilities always take precedence.
 */
function injectDarkThemeVariableRules(
  orderedRules: CompiledStyleRule[],
  effectiveDarkVars: ReadonlyMap<string, string>,
  themeVars: ReadonlyMap<string, string>,
): CompiledStyleRule[] {
  if (effectiveDarkVars.size === 0 || orderedRules.length === 0) {
    return orderedRules;
  }

  // Fast scan: skip allocation completely when no declaration contains `var(`.
  let anyVarRef = false;
  for (let i = 0; i < orderedRules.length && !anyVarRef; i++) {
    const decls = orderedRules[i]!.declarations;
    for (let j = 0; j < decls.length; j++) {
      if (decls[j]!.value.includes("var(")) {
        anyVarRef = true;
        break;
      }
    }
  }
  if (!anyVarRef) return orderedRules;

  const rootBaseLocalVars = new Map<string, string>();
  const rootBaseValues: string[] = [];
  let firstRootBaseToken: string | undefined;

  type ScopeGroupInfo = {
    dataAttr?: string;
    dataValue?: string;
    baseLocalVars: Map<string, string>;
    baseValues: string[];
    firstBaseToken?: string;
    stateRules: Map<InteractionState, CompiledStyleRule[]>;
  };

  const scopeGroups = new Map<string, ScopeGroupInfo>();
  const ensureScope = (key: string, dataAttr?: string, dataValue?: string): ScopeGroupInfo => {
    let g = scopeGroups.get(key);
    if (!g) {
      g = {
        ...(dataAttr !== undefined ? { dataAttr } : {}),
        ...(dataValue !== undefined ? { dataValue } : {}),
        baseLocalVars: new Map(),
        baseValues: [],
        stateRules: new Map(),
      };
      scopeGroups.set(key, g);
    }
    return g;
  };

  for (const rule of orderedRules) {
    const sel = rule.selector;
    const key = dataScopeKey(rule);
    const scope = ensureScope(key, sel.dataAttr, sel.dataValue);

    if (!sel.dark && !sel.state) {
      scope.firstBaseToken ??= rule.token;
      if (key === "") firstRootBaseToken ??= rule.token;
      for (const d of rule.declarations) {
        if (d.property.startsWith("--")) {
          scope.baseLocalVars.set(d.property, d.value);
          if (key === "") rootBaseLocalVars.set(d.property, d.value);
        }
        scope.baseValues.push(d.value);
        if (key === "") rootBaseValues.push(d.value);
      }
    } else if (!sel.dark && sel.state) {
      const list = scope.stateRules.get(sel.state) ?? [];
      list.push(rule);
      scope.stateRules.set(sel.state, list);
    }
  }

  // Build synthetic dark rules keyed by `(scopeKey, state ?? "")`, inserted right before the
  // first explicit `dark` rule of that bucket (or appended at the end if no explicit dark rule exists).
  const pendingInjections = new Map<string, CompiledStyleRule>();

  for (const [scopeKey, scope] of scopeGroups) {
    const mergedBaseVars =
      scopeKey === ""
        ? scope.baseLocalVars
        : new Map<string, string>([...rootBaseLocalVars, ...scope.baseLocalVars]);

    if (scope.baseValues.length > 0 && scope.firstBaseToken !== undefined) {
      const neededBaseDark = collectTransitiveDarkVarNames(
        scope.baseValues,
        mergedBaseVars,
        themeVars,
        effectiveDarkVars,
      );
      if (neededBaseDark.size > 0) {
        pendingInjections.set(`${scopeKey}|`, {
          token: scope.firstBaseToken,
          selector: {
            dark: true,
            ...(scope.dataAttr !== undefined ? { dataAttr: scope.dataAttr } : {}),
            ...(scope.dataValue !== undefined ? { dataValue: scope.dataValue } : {}),
          },
          declarations: buildOrderedDarkVarDecls(neededBaseDark, effectiveDarkVars),
        });
      }
    }

    // Interactive `!dark && state` rules (`hover:bg-[var(--accent)]`) need their dark-evaluated
    // declarations emitted into `darkStates[state]` before any explicit `dark:hover:*` rules.
    for (const [state, sRules] of scope.stateRules) {
      const mergedStateVars = new Map<string, string>(mergedBaseVars);
      const stateVarDecls: CssDeclaration[] = [];
      const stateNonVarDecls: CssDeclaration[] = [];
      const allStateValues: string[] = [];

      for (const sr of sRules) {
        for (const d of sr.declarations) {
          allStateValues.push(d.value);
          if (d.property.startsWith("--")) {
            mergedStateVars.set(d.property, d.value);
            stateVarDecls.push(d);
          } else {
            stateNonVarDecls.push(d);
          }
        }
      }

      const neededStateDark = collectTransitiveDarkVarNames(
        allStateValues,
        mergedStateVars,
        themeVars,
        effectiveDarkVars,
      );
      if (neededStateDark.size === 0) continue;

      const affectedNonVarDecls = stateNonVarDecls.filter(
        (d) =>
          collectTransitiveDarkVarNames(
            [d.value],
            mergedStateVars,
            themeVars,
            effectiveDarkVars,
          ).size > 0,
      );
      if (affectedNonVarDecls.length === 0 && stateVarDecls.length === 0) continue;

      // Also carry base `--*` declarations when state rules override multi-var utilities (gradients/shadows).
      const baseVarDecls: CssDeclaration[] = [];
      if (stateVarDecls.length > 0) {
        for (const [k, v] of mergedBaseVars) {
          baseVarDecls.push({ property: k, value: v });
        }
      }

      pendingInjections.set(`${scopeKey}|${state}`, {
        token: sRules[0]!.token,
        selector: {
          dark: true,
          state,
          ...(scope.dataAttr !== undefined ? { dataAttr: scope.dataAttr } : {}),
          ...(scope.dataValue !== undefined ? { dataValue: scope.dataValue } : {}),
        },
        declarations: [
          ...baseVarDecls,
          ...stateVarDecls,
          ...buildOrderedDarkVarDecls(neededStateDark, effectiveDarkVars),
          ...affectedNonVarDecls,
        ],
      });
    }
  }

  // Ensure root dark vars are also present when a child state/data rule depends on dark vars
  // inherited from root base local vars (e.g. `bg-linear-to-r from-blue-500 hover:to-[var(--accent)]`).
  if (
    pendingInjections.size > 0 &&
    !pendingInjections.has("|") &&
    firstRootBaseToken !== undefined
  ) {
    const allNeeded = new Set<string>();
    for (const inj of pendingInjections.values()) {
      for (const d of inj.declarations) {
        if (effectiveDarkVars.has(d.property)) {
          allNeeded.add(d.property);
        }
      }
    }
    if (allNeeded.size > 0 && rootBaseLocalVars.size > 0) {
      pendingInjections.set("|", {
        token: firstRootBaseToken,
        selector: { dark: true },
        declarations: buildOrderedDarkVarDecls(allNeeded, effectiveDarkVars),
      });
    }
  }

  if (pendingInjections.size === 0) return orderedRules;

  const out: CompiledStyleRule[] = [];
  for (const rule of orderedRules) {
    if (rule.selector.dark) {
      const bucketKey = `${dataScopeKey(rule)}|${rule.selector.state ?? ""}`;
      const inj = pendingInjections.get(bucketKey);
      if (inj) {
        out.push(inj);
        pendingInjections.delete(bucketKey);
      }
    }
    out.push(rule);
  }
  for (const inj of pendingInjections.values()) {
    out.push(inj);
  }
  return out;
}

/**
 * Creates a Draki `StylePlugin` powered by official Tailwind CSS v4.
 * Compiles only newly-seen class candidates incrementally (O(1) amortized per unique token)
 * while preserving exact Tailwind CSS v4 canonical cascade ordering.
 */
export async function createStylePlugin(
  options: TailwindPluginOptions = { projectDir: process.cwd() },
): Promise<StylePlugin> {
  const maxResolveCacheEntries =
    options.maxResolveCacheEntries ?? DEFAULT_RESOLVE_CACHE_MAX_ENTRIES;
  if (
    typeof maxResolveCacheEntries !== "number" ||
    !Number.isInteger(maxResolveCacheEntries) ||
    maxResolveCacheEntries < 1
  ) {
    throw new StaticEvalError(
      `Invalid maxResolveCacheEntries "${String(options.maxResolveCacheEntries)}" in @draki/tailwind; expected positive integer.`,
    );
  }

  const projectDir = resolve(options.projectDir ?? process.cwd());
  let userCss = options.cssSource;
  let baseDir = projectDir;

  if (userCss === undefined && options.cssPath) {
    const absCssPath = resolve(projectDir, options.cssPath);
    baseDir = dirname(absCssPath);
    userCss = await readFile(absCssPath, "utf8");
  }

  const entryCss = buildEntryStylesheet(userCss);
  const loadStylesheet = createStylesheetLoader(projectDir);
  const designSystem = await __unstable__loadDesignSystem(entryCss, {
    base: baseDir,
    loadStylesheet,
  });

  // For the default Tailwind entry stylesheet (no user CSS rules or overrides), extract theme
  // variables directly from the already-loaded DesignSystem to avoid compiling the stylesheet
  // graph a second time and re-parsing 400+ `:root` variables.
  let themeVars: Map<string, string>;
  const effectiveDarkVars = new Map<string, string>();
  let baseRulesByToken: Map<string, Array<{ order: number; rule: CompiledStyleRule }>>;
  let baseErrorsByToken: Map<string, string>;

  const directDefaultThemeVars =
    entryCss === DEFAULT_TAILWIND_ENTRY_CSS ? tryExtractDefaultThemeVars(designSystem) : null;

  if (directDefaultThemeVars !== null) {
    themeVars = directDefaultThemeVars;
    baseRulesByToken = new Map();
    baseErrorsByToken = new Map();
  } else {
    // Compile theme variables and static user CSS once via Tailwind v4's official compiler so
    // `@theme` CSS functions (`--alpha()`, `--theme()`, `--spacing()`), escaping, `reference`
    // exclusion, `:root`/`.dark` overrides, and plain/`@apply` user rules follow Tailwind's exact semantics.
    const themeVarCandidates: string[] = [];
    for (const [key] of designSystem.theme.entries()) {
      if (key.startsWith("--")) {
        themeVarCandidates.push(key.includes("\\") ? key.replace(/\\/g, "\\\\") : key);
      }
    }
    const baseCompiler = await compile(entryCss, {
      base: baseDir,
      loadStylesheet,
    });
    const parsedBase = parseCompiledTailwindCss(baseCompiler.build(themeVarCandidates));

    themeVars = parsedBase.themeVars;
    for (const [k, v] of parsedBase.darkThemeVars) {
      if (themeVars.get(k) !== v) {
        effectiveDarkVars.set(k, v);
      }
    }
    baseRulesByToken = parsedBase.rulesByToken;
    baseErrorsByToken = parsedBase.errorsByToken;
  }

  const hasBaseRules = baseRulesByToken.size > 0;
  const hasBaseErrors = baseErrorsByToken.size > 0;

  const utilityRulesByToken = new Map<string, Array<{ order: number; rule: CompiledStyleRule }>>();
  const utilityErrorsByToken = new Map<string, string>();
  const knownTokens = new Set<string>();
  const tokenOrderCache = new Map<string, TokenSortKey | null>();

  // Intrusive O(1) doubly-linked LRU index (zero Map delete/reinsert tombstone churn on cache hits).
  const resolveCache = new Map<string, ResolveLruNode>();
  let lruHead: ResolveLruNode | null = null;
  let lruTail: ResolveLruNode | null = null;

  let compileBatchCalls = 0;
  let sortKeyComputeCalls = 0;
  let resolveCacheHits = 0;
  let resolveCacheMisses = 0;
  let resolveCacheEvictions = 0;
  let sortCalls = 0;

  function moveNodeToTail(node: ResolveLruNode): void {
    if (node === lruTail) return;
    const prev = node.prev;
    const next = node.next;
    if (prev !== null) prev.next = next;
    else lruHead = next;
    if (next !== null) next.prev = prev;

    node.prev = lruTail;
    node.next = null;
    if (lruTail !== null) lruTail.next = node;
    else lruHead = node;
    lruTail = node;
  }

  function insertCacheEntry(
    key: string,
    rules: CompiledStyleRule[],
    unknownTokens: string[],
  ): void {
    if (resolveCache.size >= maxResolveCacheEntries && lruHead !== null) {
      const evicted = lruHead;
      lruHead = evicted.next;
      if (lruHead !== null) lruHead.prev = null;
      else lruTail = null;
      evicted.prev = null;
      evicted.next = null;
      resolveCache.delete(evicted.key);
      resolveCacheEvictions++;
    }

    const node: ResolveLruNode = {
      key,
      rules,
      unknownTokens,
      prev: lruTail,
      next: null,
    };
    if (lruTail !== null) lruTail.next = node;
    else lruHead = node;
    lruTail = node;
    resolveCache.set(key, node);
  }

  function touchCacheHit(node: ResolveLruNode): ResolvedClassStyles {
    resolveCacheHits++;
    moveNodeToTail(node);
    return {
      themeVars,
      rules: node.rules.slice(),
      unknownTokens:
        node.unknownTokens.length === 0 ? [] : node.unknownTokens.slice(),
    };
  }

  function ensureCompiled(tokens: readonly string[]): void {
    let pending: string[] | undefined;
    for (let i = 0; i < tokens.length; i++) {
      const tok = tokens[i]!;
      if (!knownTokens.has(tok)) {
        (pending ??= []).push(tok);
      }
    }
    if (!pending || pending.length === 0) return;

    compileBatchCalls++;
    const compiledChunks = designSystem.candidatesToCss(pending);
    let singleChunk: string | null = null;
    let multiChunks: string[] | null = null;

    for (let i = 0; i < compiledChunks.length; i++) {
      const chunk = compiledChunks[i];
      if (chunk !== null && chunk.length > 0 && chunk.trim().length > 0) {
        if (singleChunk === null && multiChunks === null) {
          singleChunk = chunk;
        } else {
          if (multiChunks === null) {
            multiChunks = [singleChunk!];
            singleChunk = null;
          }
          multiChunks.push(chunk);
        }
      }
    }

    const cssToParse =
      singleChunk !== null
        ? singleChunk
        : multiChunks !== null
          ? multiChunks.join("\n")
          : null;

    if (cssToParse !== null) {
      const parsed = parseCompiledTailwindCss(cssToParse);
      // `@property` initial values supply defaults without overwriting `@theme` or `:root` overrides.
      for (const [k, v] of parsed.themeVars) {
        if (!themeVars.has(k)) {
          themeVars.set(k, v);
        }
      }
      for (const [tok, entries] of parsed.rulesByToken) {
        utilityRulesByToken.set(tok, entries);
      }
      for (const [tok, errMsg] of parsed.errorsByToken) {
        if (!utilityErrorsByToken.has(tok)) {
          utilityErrorsByToken.set(tok, errMsg);
        }
      }
    }

    for (let i = 0; i < pending.length; i++) {
      const tok = pending[i]!;
      knownTokens.add(tok);
      if (utilityRulesByToken.has(tok) && !tokenOrderCache.has(tok)) {
        sortKeyComputeCalls++;
        tokenOrderCache.set(tok, computeTokenSortKey(designSystem, tok));
      }
    }
  }

  const plugin: StylePlugin = {
    name: "@draki/tailwind",
    supportedEngines: ALL_DRAKI_ENGINES,
    resolveTokens(tokens: readonly string[]): ResolvedClassStyles {
      const len = tokens.length;
      if (len === 0) {
        return { themeVars, rules: [], unknownTokens: [] };
      }

      // Ultra-fast 1-token path (zero array/Set allocation on cache hit).
      if (len === 1) {
        const t0 = tokens[0]!;
        if (t0.length > 0 && !hasAsciiWhitespace(t0)) {
          const cached = resolveCache.get(t0);
          if (cached !== undefined) {
            return touchCacheHit(cached);
          }
          return resolveNormalizedTokens([t0], t0);
        }
      }

      // Fast path for pre-tokenized, duplicate-free class lists up to 16 tokens (zero Set/array alloc on hit).
      if (len > 1 && len <= 16) {
        let cleanAndUnique = true;
        for (let i = 0; i < len; i++) {
          const tok = tokens[i]!;
          if (tok.length === 0 || hasAsciiWhitespace(tok)) {
            cleanAndUnique = false;
            break;
          }
          for (let j = 0; j < i; j++) {
            if (tokens[j] === tok) {
              cleanAndUnique = false;
              break;
            }
          }
          if (!cleanAndUnique) break;
        }

        if (cleanAndUnique) {
          const cacheKey = tokens.join("\0");
          const cached = resolveCache.get(cacheKey);
          if (cached !== undefined) {
            return touchCacheHit(cached);
          }
          return resolveNormalizedTokens(tokens, cacheKey);
        }
      }

      const uniqueTokens = normalizeTokenInputs(tokens);
      if (uniqueTokens.length === 0) {
        return { themeVars, rules: [], unknownTokens: [] };
      }

      const cacheKey =
        uniqueTokens.length === 1 ? uniqueTokens[0]! : uniqueTokens.join("\0");
      const cached = resolveCache.get(cacheKey);
      if (cached !== undefined) {
        return touchCacheHit(cached);
      }

      return resolveNormalizedTokens(uniqueTokens, cacheKey);
    },
  };

  function resolveNormalizedTokens(
    uniqueTokens: readonly string[],
    cacheKey: string,
  ): ResolvedClassStyles {
    resolveCacheMisses++;
    ensureCompiled(uniqueTokens);

    const matched: MatchedRuleEntry[] = [];
    const unknownTokens: string[] = [];
    let anyHasVariants = false;

    for (let i = 0; i < uniqueTokens.length; i++) {
      const tok = uniqueTokens[i]!;
      const selErr =
        utilityErrorsByToken.get(tok) ??
        (hasBaseErrors ? baseErrorsByToken.get(tok) : undefined);
      if (selErr !== undefined) {
        throw new StaticEvalError(selErr, { prop: "class" });
      }
      const utilEntries = utilityRulesByToken.get(tok);
      const baseEntries = hasBaseRules ? baseRulesByToken.get(tok) : undefined;
      const hasUtil = utilEntries !== undefined && utilEntries.length > 0;
      const hasBase = baseEntries !== undefined && baseEntries.length > 0;

      if (!hasUtil && !hasBase) {
        unknownTokens.push(tok);
        continue;
      }
      if (hasUtil) {
        const sortKey = tokenOrderCache.get(tok) ?? null;
        if (sortKey !== null && sortKey.variants.length > 0) {
          anyHasVariants = true;
        }
        for (let u = 0; u < utilEntries.length; u++) {
          const entry = utilEntries[u]!;
          matched.push({
            isBase: false,
            order: entry.order,
            sortKey,
            variantBits: 0n,
            rule: entry.rule,
          });
        }
      }
      if (hasBase) {
        for (let b = 0; b < baseEntries.length; b++) {
          const entry = baseEntries[b]!;
          matched.push({
            isBase: true,
            order: entry.order,
            sortKey: null,
            variantBits: 0n,
            rule: entry.rule,
          });
        }
      }
    }

    if (matched.length > 1) {
      sortCalls++;
      if (anyHasVariants) {
        // Query variant order after `ensureCompiled` so parameterized variants
        // (`data-[...]`) registered during `parseCandidate` are always included,
        // and precompute `variantBits` once per entry instead of inside the comparator.
        const variantOrder = designSystem.getVariantOrder();
        for (let i = 0; i < matched.length; i++) {
          const entry = matched[i]!;
          if (!entry.isBase && entry.sortKey !== null && entry.sortKey.variants.length > 0) {
            entry.variantBits = computeVariantBits(entry.sortKey.variants, variantOrder);
          }
        }
      }

      // Preserve exact Tailwind CSS v4 canonical cascade order across incremental batches,
      // keeping unlayered user CSS rules after `@layer utilities`.
      matched.sort((a, b) => {
        if (a.isBase !== b.isBase) {
          return a.isBase ? 1 : -1;
        }
        if (!a.isBase && a.rule.token !== b.rule.token) {
          const keyA = a.sortKey;
          const keyB = b.sortKey;
          if (keyA !== keyB) {
            if (keyA === null) return 1;
            if (keyB === null) return -1;
            if (anyHasVariants && a.variantBits !== b.variantBits) {
              return a.variantBits < b.variantBits ? -1 : 1;
            }
            const propCmp = comparePropertySort(
              keyA.propertyOrder,
              keyA.propertyCount,
              keyB.propertyOrder,
              keyB.propertyCount,
            );
            if (propCmp !== 0) return propCmp;
            const nameCmp = compareNatural(a.rule.token, b.rule.token);
            if (nameCmp !== 0) return nameCmp;
          }
        }
        return a.order - b.order;
      });
    }

    const orderedRules = new Array<CompiledStyleRule>(matched.length);
    for (let i = 0; i < matched.length; i++) {
      orderedRules[i] = matched[i]!.rule;
    }

    const rules =
      effectiveDarkVars.size > 0
        ? injectDarkThemeVariableRules(orderedRules, effectiveDarkVars, themeVars)
        : orderedRules;

    insertCacheEntry(cacheKey, rules, unknownTokens);

    return {
      themeVars,
      rules: rules.slice(),
      unknownTokens: unknownTokens.length === 0 ? [] : unknownTokens.slice(),
    };
  }

  Object.defineProperty(plugin, DRAKI_TAILWIND_DEBUG_STATS_SYMBOL, {
    enumerable: false,
    configurable: false,
    get() {
      return {
        compileBatchCalls,
        sortKeyComputeCalls,
        resolveCacheHits,
        resolveCacheMisses,
        resolveCacheEvictions,
        resolveCacheSize: resolveCache.size,
        resolveCacheMaxEntries: maxResolveCacheEntries,
        sortCalls,
        tokenOrderCacheSize: tokenOrderCache.size,
      };
    },
  });

  return plugin;
}

/** Convenience helper to initialize and register `@draki/tailwind` as the active style plugin. */
export async function registerTailwindStylePlugin(
  options?: TailwindPluginOptions,
): Promise<StylePlugin> {
  const plugin = await createStylePlugin(options);
  setActiveStylePlugin(plugin);
  return plugin;
}
