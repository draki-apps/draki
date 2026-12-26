import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { compile } from "tailwindcss";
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

function buildEntryStylesheet(userCss?: string): string {
  if (!userCss || userCss.trim().length === 0) {
    return DEFAULT_TAILWIND_ENTRY_CSS;
  }

  const hasTailwindImport = /@import\s+["']tailwindcss(?:\/[^"']*)?["']/.test(userCss);
  const hasDarkVariant = /@custom-variant\s+dark\b/.test(userCss);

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

  return async (id: string, base: string) => {
    // Normalize `@import "tailwindcss"` to theme + utilities without preflight reset rules.
    if (id === "tailwindcss") {
      return {
        path: resolve(twPkgDir, "draki-virtual.css"),
        base: twPkgDir,
        content: [
          '@import "./theme.css" layer(theme);',
          '@import "./utilities.css" layer(utilities);',
        ].join("\n"),
      };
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
      return {
        path: resolvedPath,
        base: dirname(resolvedPath),
        content,
      };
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

/**
 * Creates a Draki `StylePlugin` powered by official Tailwind CSS v4 + LightningCSS.
 * Compiles only exact evaluated class candidates (no filesystem scanning needed) and
 * returns canonical CSS rules for `@draki/core`'s built-in Attribute Transform.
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
  const compiler = await compile(entryCss, {
    base: baseDir,
    loadStylesheet: createStylesheetLoader(projectDir),
  });

  const knownTokens = new Set<string>();
  let themeVars = new Map<string, string>();
  let rulesByToken = new Map<string, Array<{ order: number; rule: CompiledStyleRule }>>();
  let errorsByToken = new Map<string, string>();

  function ensureCompiled(tokens: readonly string[]): void {
    const pending: string[] = [];
    for (const tok of tokens) {
      if (!knownTokens.has(tok)) {
        pending.push(tok);
      }
    }
    if (pending.length === 0) return;

    const nextCandidates = [...knownTokens, ...pending];
    const rawCss = compiler.build(nextCandidates);
    const parsed = parseCompiledTailwindCss(rawCss);
    for (const tok of pending) knownTokens.add(tok);
    themeVars = parsed.themeVars;
    rulesByToken = parsed.rulesByToken;
    errorsByToken = parsed.errorsByToken;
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

      const matched: Array<{ order: number; rule: CompiledStyleRule }> = [];
      const unknownTokens: string[] = [];

      for (const tok of uniqueTokens) {
        const selErr = errorsByToken.get(tok);
        if (selErr) {
          throw new StaticEvalError(selErr, { prop: "class" });
        }
        const entries = rulesByToken.get(tok);
        if (!entries || entries.length === 0) {
          unknownTokens.push(tok);
          continue;
        }
        matched.push(...entries);
      }

      // Preserve exact Tailwind CSS v4 canonical cascade order.
      matched.sort((a, b) => a.order - b.order);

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
