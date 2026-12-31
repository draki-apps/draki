import { realpathSync } from "node:fs";
import * as nodeModule from "node:module";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  compileMdxFile,
  discoverMdxFiles,
  type CompileMdxOptions,
} from "./compiler.ts";
import { configureMdx, resetMdxConfig } from "./prose.tsx";
import type { ProseOptions } from "./prose_theme.ts";
import { prepareShiki, resetShikiDefaults, type ShikiThemeConfig } from "./shiki.ts";

export interface MdxBuildConfig {
  /** Project-wide Tailwind-Typography-style Prose defaults. */
  prose?: ProseOptions;
  /** Project-wide Shiki dual-theme defaults (e.g. `{ light: "github-light", dark: "github-dark" }`). */
  shiki?: ShikiThemeConfig;
  /** MDX / remark / rehype compiler options. */
  compile?: CompileMdxOptions;
}

export interface PreparedMdxProject {
  files: string[];
  languages: string[];
}

const LOADER_STATE_KEY = Symbol.for("draki.mdx.loaderState");

interface MdxLoaderState {
  registered: boolean;
  compiledSourceByPath: Map<string, string>;
}

const globalStore = globalThis as Record<symbol, MdxLoaderState | undefined>;

function getLoaderState(): MdxLoaderState {
  return (globalStore[LOADER_STATE_KEY] ??= {
    registered: false,
    compiledSourceByPath: new Map(),
  });
}

function canonicalizePath(p: string): string {
  const abs = resolve(p);
  try {
    return realpathSync(abs);
  } catch {
    return abs;
  }
}

function stripQueryAndHash(url: string): string {
  const qIdx = url.indexOf("?");
  const hIdx = url.indexOf("#");
  const end = qIdx === -1 ? hIdx : hIdx === -1 ? qIdx : Math.min(qIdx, hIdx);
  return end === -1 ? url : url.slice(0, end);
}

const SELF_INDEX_URL = new URL("./index.ts", import.meta.url).href;

type RegisterHooksFn = (hooks: {
  resolve: (
    specifier: string,
    context: { parentURL?: string },
    nextResolve: (specifier: string, context?: unknown) => { url: string; shortCircuit?: boolean },
  ) => { url: string; shortCircuit?: boolean };
  load: (
    url: string,
    context: unknown,
    nextLoad: (url: string, context?: unknown) => unknown,
  ) => unknown;
}) => void;

/**
 * Registers an optional in-process Node ESM hook (`module.registerHooks`, when supported)
 * for direct Node `import("*.mdx")` calls outside the `esbuild` bundle pipeline.
 */
export function registerMdxLoader(): void {
  const state = getLoaderState();
  if (state.registered) return;
  const registerHooks = (nodeModule as unknown as { registerHooks?: RegisterHooksFn }).registerHooks;
  if (typeof registerHooks !== "function") return;
  state.registered = true;

  registerHooks({
    resolve(specifier, context, nextResolve) {
      const cleanSpec = stripQueryAndHash(specifier);
      if (cleanSpec.toLowerCase().endsWith(".mdx")) {
        if (specifier.startsWith("file://")) {
          return { url: specifier, shortCircuit: true };
        }
        if (context.parentURL && (specifier.startsWith(".") || specifier.startsWith("/"))) {
          return { url: new URL(specifier, context.parentURL).href, shortCircuit: true };
        }
        const abs = resolve(cleanSpec);
        const suffix = specifier.slice(cleanSpec.length);
        return { url: `${pathToFileURL(abs).href}${suffix}`, shortCircuit: true };
      }
      try {
        return nextResolve(specifier, context);
      } catch (err) {
        if (specifier === "@draki/mdx") {
          return { url: SELF_INDEX_URL, shortCircuit: true };
        }
        if (specifier === "@draki/core" || specifier.startsWith("@draki/core/")) {
          return nextResolve(specifier, { ...context, parentURL: SELF_INDEX_URL });
        }
        throw err;
      }
    },

    load(url, context, nextLoad) {
      if (url.startsWith("node:")) {
        return { format: "builtin", shortCircuit: true };
      }
      const cleanUrl = stripQueryAndHash(url);
      if (cleanUrl.startsWith("file://") && cleanUrl.toLowerCase().endsWith(".mdx")) {
        const fsPath = canonicalizePath(fileURLToPath(cleanUrl));
        const source = state.compiledSourceByPath.get(fsPath);
        if (source === undefined) {
          throw new Error(
            `No precompiled MDX artifact found for "${fsPath}". ` +
              `Ensure prepareMdxProject() or prepareMdxFile() was run before importing this .mdx file.`,
          );
        }
        return {
          format: "module",
          source,
          shortCircuit: true,
        };
      }
      return nextLoad(url, context);
    },
  });
}

/** Registers a precompiled MDX module source directly in memory (used by esbuild & tests). */
export function registerCompiledMdxSource(mdxFilePath: string, compiledJs: string): void {
  getLoaderState().compiledSourceByPath.set(canonicalizePath(mdxFilePath), compiledJs);
}

/** Looks up the compiled ESM source for an `.mdx` file path (used by `@draki/core` esbuild loader). */
export function getCompiledMdxSource(mdxFilePath: string): string | undefined {
  return getLoaderState().compiledSourceByPath.get(canonicalizePath(mdxFilePath));
}

export function clearCompiledMdxSources(): void {
  getLoaderState().compiledSourceByPath.clear();
}

function applyBuildProseConfig(config?: MdxBuildConfig): void {
  resetMdxConfig();
  resetShikiDefaults();
  if (!config?.prose && !config?.shiki) return;
  configureMdx({
    prose: {
      ...(config.prose ?? {}),
      ...(config.shiki ? { shiki: config.shiki } : {}),
    },
  });
}

/**
 * Compiles a single `.mdx` file with `@mdx-js/mdx` + remark, stores its compiled ESM
 * in memory for `esbuild` bundling, and preloads Shiki grammars for its code blocks.
 */
export async function prepareMdxFile(
  mdxFilePath: string,
  config?: MdxBuildConfig,
): Promise<PreparedMdxProject> {
  clearCompiledMdxSources();
  const absPath = canonicalizePath(mdxFilePath);
  const compiled = await compileMdxFile(absPath, config?.compile);
  registerCompiledMdxSource(absPath, compiled.code);
  applyBuildProseConfig(config);
  await prepareShiki(compiled.languages, config?.shiki ?? config?.prose?.shiki);
  return {
    files: [absPath],
    languages: compiled.languages,
  };
}

/**
 * Discovers and compiles all `.mdx` files in `projectDir` ahead-of-time using `@mdx-js/mdx`
 * + `remark-gfm` + `remark-frontmatter`, stores compiled ESM in memory for `esbuild`
 * bundling, applies Prose defaults, and preloads dual-theme Shiki highlighters.
 */
export async function prepareMdxProject(
  projectDir: string,
  config?: MdxBuildConfig,
): Promise<PreparedMdxProject> {
  clearCompiledMdxSources();
  const mdxFiles = await discoverMdxFiles(projectDir);
  if (mdxFiles.length === 0) {
    resetMdxConfig();
    resetShikiDefaults();
    return { files: [], languages: [] };
  }

  const state = getLoaderState();
  const langSet = new Set<string>();

  for (const filePath of mdxFiles) {
    const compiled = await compileMdxFile(filePath, config?.compile);
    state.compiledSourceByPath.set(canonicalizePath(filePath), compiled.code);
    for (const lang of compiled.languages) langSet.add(lang);
  }

  applyBuildProseConfig(config);
  const languages = Array.from(langSet).sort();
  await prepareShiki(languages, config?.shiki ?? config?.prose?.shiki);

  return { files: mdxFiles, languages };
}
