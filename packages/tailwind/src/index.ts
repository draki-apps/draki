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
const CSS_VAR_REF_RE = /var\(\s*(--[a-zA-Z0-9_-]+)/g;
const THEME_OPTION_REFERENCE = 2;

const DRAKI_TAILWIND_DEBUG_STATS_SYMBOL = Symbol.for("draki.tailwind.debugStats");

function stripCssComments(css: string): string {
  return css.replace(/\/\*[\s\S]*?\*\//g, " ");
}

function buildEntryStylesheet(userCss?: string): string {
  if (!userCss || userCss.trim().length === 0) {
    return DEFAULT_TAILWIND_ENTRY_CSS;
  }

  const detectable = stripCssComments(userCss);
  const hasTailwindImport = /@import\s+["']tailwindcss(?:\/[^"']*)?["']/.test(detectable);
  const hasDarkVariant = /@custom-variant\s+dark\b/.test(detectable);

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

type MatchedRuleEntry = {
  isBase: boolean;
  order: number;
  rule: CompiledStyleRule;
};

type TokenVariant = Parameters<
  Awaited<ReturnType<typeof __unstable__loadDesignSystem>>["printVariant"]
>[0];

type TokenSortKey = {
  variants: readonly TokenVariant[];
  propertyOrder: readonly number[];
  propertyCount: number;
};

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

function scanDirectVarRefs(raw: string, target: string[]): void {
  if (!raw.includes("var(")) return;
  CSS_VAR_REF_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = CSS_VAR_REF_RE.exec(raw)) !== null) {
    target.push(m[1]!);
  }
}

function collectTransitiveDarkVarNames(
  rawValues: readonly string[],
  localVars: ReadonlyMap<string, string>,
  themeVars: ReadonlyMap<string, string>,
  effectiveDarkVars: ReadonlyMap<string, string>,
): Set<string> {
  const queue: string[] = [];
  for (const raw of rawValues) {
    scanDirectVarRefs(raw, queue);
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
 * Creates a Draki `StylePlugin` powered by official Tailwind CSS v4 + LightningCSS.
 * Compiles only newly-seen class candidates incrementally (O(1) amortized per unique token)
 * while preserving exact Tailwind CSS v4 canonical cascade ordering via `DesignSystem.getClassOrder`.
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
  // graph a second time and re-parsing 400+ `:root` variables through LightningCSS.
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
        themeVarCandidates.push(key.replace(/\\/g, "\\\\"));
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

  const utilityRulesByToken = new Map<string, Array<{ order: number; rule: CompiledStyleRule }>>();
  const utilityErrorsByToken = new Map<string, string>();
  const knownTokens = new Set<string>();
  const tokenOrderCache = new Map<string, TokenSortKey | null>();
  const resolveCache = new Map<
    string,
    { rules: CompiledStyleRule[]; unknownTokens: string[] }
  >();

  let compileBatchCalls = 0;
  let sortKeyComputeCalls = 0;
  let resolveCacheHits = 0;
  let resolveCacheMisses = 0;
  let resolveCacheEvictions = 0;
  let sortCalls = 0;

  function ensureCompiled(tokens: readonly string[]): void {
    const pending: string[] = [];
    for (const tok of tokens) {
      if (!knownTokens.has(tok)) {
        pending.push(tok);
      }
    }
    if (pending.length === 0) return;

    compileBatchCalls++;
    const compiledChunks = designSystem.candidatesToCss(pending);
    const nonEmptyChunks: string[] = [];
    for (const chunk of compiledChunks) {
      if (chunk !== null && chunk.trim().length > 0) {
        nonEmptyChunks.push(chunk);
      }
    }

    if (nonEmptyChunks.length > 0) {
      const parsed = parseCompiledTailwindCss(nonEmptyChunks.join("\n"));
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

    for (const tok of pending) {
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
      if (tokens.length === 0) {
        return { themeVars, rules: [], unknownTokens: [] };
      }

      const uniqueTokens: string[] = [];
      if (tokens.length === 1) {
        const tok = tokens[0]!.trim();
        if (tok.length > 0) uniqueTokens.push(tok);
      } else {
        const seen = new Set<string>();
        for (let i = 0; i < tokens.length; i++) {
          const tok = tokens[i]!.trim();
          if (tok.length > 0 && !seen.has(tok)) {
            seen.add(tok);
            uniqueTokens.push(tok);
          }
        }
      }

      if (uniqueTokens.length === 0) {
        return { themeVars, rules: [], unknownTokens: [] };
      }

      const cacheKey = uniqueTokens.length === 1 ? uniqueTokens[0]! : uniqueTokens.join("\0");
      const cached = resolveCache.get(cacheKey);
      if (cached) {
        resolveCacheHits++;
        // Refresh key insertion order for O(1) LRU eviction.
        resolveCache.delete(cacheKey);
        resolveCache.set(cacheKey, cached);
        return {
          themeVars,
          rules: cached.rules.slice(),
          unknownTokens: cached.unknownTokens.slice(),
        };
      }
      resolveCacheMisses++;

      ensureCompiled(uniqueTokens);

      const matched: MatchedRuleEntry[] = [];
      const unknownTokens: string[] = [];

      for (const tok of uniqueTokens) {
        const selErr = utilityErrorsByToken.get(tok) ?? baseErrorsByToken.get(tok);
        if (selErr) {
          throw new StaticEvalError(selErr, { prop: "class" });
        }
        const utilEntries = utilityRulesByToken.get(tok);
        const baseEntries = baseRulesByToken.get(tok);
        if (
          (!utilEntries || utilEntries.length === 0) &&
          (!baseEntries || baseEntries.length === 0)
        ) {
          unknownTokens.push(tok);
          continue;
        }
        if (utilEntries && utilEntries.length > 0) {
          for (const entry of utilEntries) {
            matched.push({ isBase: false, order: entry.order, rule: entry.rule });
          }
        }
        if (baseEntries && baseEntries.length > 0) {
          for (const entry of baseEntries) {
            matched.push({ isBase: true, order: entry.order, rule: entry.rule });
          }
        }
      }

      if (matched.length > 1) {
        sortCalls++;
        let variantOrder: ReadonlyMap<TokenVariant, number> | null = null;
        for (let i = 0; i < matched.length; i++) {
          const entry = matched[i]!;
          if (!entry.isBase) {
            const key = tokenOrderCache.get(entry.rule.token);
            if (key && key.variants.length > 0) {
              variantOrder = designSystem.getVariantOrder();
              break;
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
            const keyA = tokenOrderCache.get(a.rule.token) ?? null;
            const keyB = tokenOrderCache.get(b.rule.token) ?? null;
            if (keyA !== keyB) {
              if (keyA === null) return 1;
              if (keyB === null) return -1;
              if (variantOrder !== null) {
                const bitsA =
                  keyA.variants.length > 0 ? computeVariantBits(keyA.variants, variantOrder) : 0n;
                const bitsB =
                  keyB.variants.length > 0 ? computeVariantBits(keyB.variants, variantOrder) : 0n;
                if (bitsA !== bitsB) {
                  return bitsA < bitsB ? -1 : 1;
                }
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

      const rules = injectDarkThemeVariableRules(
        matched.map((m) => m.rule),
        effectiveDarkVars,
        themeVars,
      );

      if (resolveCache.size >= maxResolveCacheEntries) {
        const oldestKey = resolveCache.keys().next().value;
        if (oldestKey !== undefined) {
          resolveCache.delete(oldestKey);
          resolveCacheEvictions++;
        }
      }
      resolveCache.set(cacheKey, { rules, unknownTokens });

      return {
        themeVars,
        rules: rules.slice(),
        unknownTokens: unknownTokens.slice(),
      };
    },
  };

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
