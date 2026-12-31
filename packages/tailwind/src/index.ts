import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { __unstable__loadDesignSystem, compile } from "tailwindcss";
import {
  ALL_DRAKI_ENGINES,
  StaticEvalError,
  setActiveStylePlugin,
  type CompiledStyleRule,
  type ResolvedClassStyles,
  type StylePlugin,
  type StylePluginInitOptions,
} from "@draki/core";
import { parseCompiledTailwindCss } from "./ast.ts";

const DEFAULT_TAILWIND_ENTRY_CSS = [
  '@import "tailwindcss/theme.css" layer(theme);',
  '@import "tailwindcss/utilities.css" layer(utilities);',
  "@custom-variant dark (&:where([data-draki-dark]));",
].join("\n");

const req = createRequire(import.meta.url);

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
  const twPkgDir = dirname(req.resolve("tailwindcss/package.json"));
  const fileCache = new Map<string, { path: string; base: string; content: string }>();

  return async (id: string, base: string) => {
    const cacheKey = `${base}\0${id}`;
    const cached = fileCache.get(cacheKey);
    if (cached) return cached;

    // Normalize `@import "tailwindcss"` to theme + utilities without preflight reset rules.
    if (id === "tailwindcss") {
      const virtualSheet = {
        path: resolve(twPkgDir, "draki-virtual.css"),
        base: twPkgDir,
        content: [
          '@import "./theme.css" layer(theme);',
          '@import "./utilities.css" layer(utilities);',
        ].join("\n"),
      };
      fileCache.set(cacheKey, virtualSheet);
      return virtualSheet;
    }

    const searchPaths = [base, projectDir, twPkgDir, dirname(req.resolve("tailwindcss/index.css"))];
    let resolvedPath: string;
    try {
      resolvedPath = req.resolve(id, { paths: searchPaths });
    } catch {
      resolvedPath = resolve(base, id);
    }

    try {
      const content = await readFile(resolvedPath, "utf8");
      const loaded = {
        path: resolvedPath,
        base: dirname(resolvedPath),
        content,
      };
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

export interface TailwindPluginOptions extends StylePluginInitOptions {
  /** Optional inline CSS source (useful for tests or programmatic `@theme` injection). */
  cssSource?: string;
}

type MatchedRuleEntry = {
  isBase: boolean;
  order: number;
  rule: CompiledStyleRule;
};

/**
 * Creates a Draki `StylePlugin` powered by official Tailwind CSS v4 + LightningCSS.
 * Compiles only newly-seen class candidates incrementally (O(1) amortized per unique token)
 * while preserving exact Tailwind CSS v4 canonical cascade ordering via `DesignSystem.getClassOrder`.
 */
export async function createStylePlugin(
  options: TailwindPluginOptions = { projectDir: process.cwd() },
): Promise<StylePlugin> {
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

  // Compile theme variables and static user CSS once via Tailwind v4's official compiler so
  // `@theme` CSS functions (`--alpha()`, `--theme()`, `--spacing()`), escaping, `reference`
  // exclusion, `:root` overrides, and plain/`@apply` user rules follow Tailwind's exact semantics.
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

  const themeVars = parsedBase.themeVars;
  const baseRulesByToken = parsedBase.rulesByToken;
  const baseErrorsByToken = parsedBase.errorsByToken;
  const utilityRulesByToken = new Map<string, Array<{ order: number; rule: CompiledStyleRule }>>();
  const utilityErrorsByToken = new Map<string, string>();
  const knownTokens = new Set<string>();

  function ensureCompiled(tokens: readonly string[]): void {
    const pending: string[] = [];
    for (const tok of tokens) {
      if (!knownTokens.has(tok)) {
        pending.push(tok);
      }
    }
    if (pending.length === 0) return;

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
    }
  }

  return {
    name: "@draki/tailwind",
    supportedEngines: ALL_DRAKI_ENGINES,
    resolveTokens(tokens: readonly string[]): ResolvedClassStyles {
      const uniqueTokens: string[] = [];
      const seen = new Set<string>();
      for (const raw of tokens) {
        const tok = raw.trim();
        if (tok.length > 0 && !seen.has(tok)) {
          seen.add(tok);
          uniqueTokens.push(tok);
        }
      }

      if (uniqueTokens.length === 0) {
        return { themeVars, rules: [], unknownTokens: [] };
      }

      ensureCompiled(uniqueTokens);

      const matched: MatchedRuleEntry[] = [];
      const matchedUtilityTokens: string[] = [];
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
          matchedUtilityTokens.push(tok);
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
        const classOrder = new Map<string, bigint>();
        if (matchedUtilityTokens.length > 1) {
          for (const [tok, ord] of designSystem.getClassOrder(matchedUtilityTokens)) {
            if (ord !== null) {
              classOrder.set(tok, ord);
            }
          }
        }

        // Preserve exact Tailwind CSS v4 canonical cascade order across incremental batches,
        // keeping unlayered user CSS rules after `@layer utilities`.
        matched.sort((a, b) => {
          if (a.isBase !== b.isBase) {
            return a.isBase ? 1 : -1;
          }
          if (!a.isBase) {
            const ordA = classOrder.get(a.rule.token);
            const ordB = classOrder.get(b.rule.token);
            if (ordA !== ordB) {
              if (ordA === undefined) return 1;
              if (ordB === undefined) return -1;
              return ordA < ordB ? -1 : 1;
            }
          }
          return a.order - b.order;
        });
      }

      return {
        themeVars,
        rules: matched.map((m) => m.rule),
        unknownTokens,
      };
    },
  };
}

/** Convenience helper to initialize and register `@draki/tailwind` as the active style plugin. */
export async function registerTailwindStylePlugin(
  options?: TailwindPluginOptions,
): Promise<StylePlugin> {
  const plugin = await createStylePlugin(options);
  setActiveStylePlugin(plugin);
  return plugin;
}
