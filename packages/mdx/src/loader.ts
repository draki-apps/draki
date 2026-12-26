import { realpathSync } from "node:fs";
import { registerHooks } from "node:module";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  compileMdxFile,
  discoverMdxFiles,
  type CompileMdxOptions,
} from "./compiler.ts";
import { configureMdx } from "./prose.tsx";
import type { ProseOptions } from "./prose_theme.ts";
import { prepareShiki, type ShikiThemeConfig } from "./shiki.ts";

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

/**
 * Registers an in-process Node ESM hook (`module.registerHooks`) that serves precompiled
 * `.mdx` modules under their original `.mdx` file URL — preserving exact relative imports
 * (`.tsx`, `.ts`, images, sibling `.mdx`) inside every `.mdx` file.
 */
export function registerMdxLoader(): void {
  const state = getLoaderState();
  if (state.registered) return;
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
        // Allow out-of-tree temp projects / standalone evals to resolve `@draki/mdx` and `@draki/core`.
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

/** Registers a precompiled MDX module source directly in memory (used by compiler & tests). */
export function registerCompiledMdxSource(mdxFilePath: string, compiledJs: string): void {
  registerMdxLoader();
  getLoaderState().compiledSourceByPath.set(canonicalizePath(mdxFilePath), compiledJs);
}

/** Looks up the compiled ESM source for an `.mdx` file path (used by `@draki/core` static source guards). */
export function getCompiledMdxSource(mdxFilePath: string): string | undefined {
  return getLoaderState().compiledSourceByPath.get(canonicalizePath(mdxFilePath));
}

export function clearCompiledMdxSources(): void {
  getLoaderState().compiledSourceByPath.clear();
}

function applyBuildProseConfig(config?: MdxBuildConfig): void {
  if (!config?.prose && !config?.shiki) return;
  configureMdx({
    prose: {
      ...(config.prose ?? {}),
      ...(config.shiki ? { shiki: config.shiki } : {}),
    },
  });
}

/**
 * Compiles a single `.mdx` file with `@mdx-js/mdx` + remark, registers it in the
 * in-process ESM loader, and preloads Shiki grammars for its code blocks.
 */
export async function prepareMdxFile(
  mdxFilePath: string,
  config?: MdxBuildConfig,
): Promise<PreparedMdxProject> {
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
 * + `remark-gfm` + `remark-frontmatter`, registers the Node ESM `.mdx` loader, applies
 * Prose defaults, and preloads dual-theme Shiki highlighters for all referenced languages.
 */
export async function prepareMdxProject(
  projectDir: string,
  config?: MdxBuildConfig,
): Promise<PreparedMdxProject> {
  const mdxFiles = await discoverMdxFiles(projectDir);
  if (mdxFiles.length === 0) {
    return { files: [], languages: [] };
  }

  registerMdxLoader();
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
