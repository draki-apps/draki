import { realpathSync } from "node:fs";
import { stat } from "node:fs/promises";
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
const MDX_COMPILE_CONCURRENCY = 8;

interface CachedMdxEntry {
  mtimeMs: number;
  size: number;
  configKey: string;
  code: string;
  languages: string[];
}

interface MdxLoaderState {
  registered: boolean;
  compiledSourceByPath: Map<string, string>;
  cachedEntriesByPath: Map<string, CachedMdxEntry>;
  stats: {
    lastCacheHits: number;
    lastCompiledCount: number;
    lastMaxConcurrency: number;
  };
}

const globalStore = globalThis as Record<symbol, MdxLoaderState | undefined>;

function getLoaderState(): MdxLoaderState {
  const existing = globalStore[LOADER_STATE_KEY];
  if (existing) {
    existing.cachedEntriesByPath ??= new Map();
    existing.stats ??= { lastCacheHits: 0, lastCompiledCount: 0, lastMaxConcurrency: 0 };
    return existing;
  }
  const created: MdxLoaderState = {
    registered: false,
    compiledSourceByPath: new Map(),
    cachedEntriesByPath: new Map(),
    stats: { lastCacheHits: 0, lastCompiledCount: 0, lastMaxConcurrency: 0 },
  };
  globalStore[LOADER_STATE_KEY] = created;
  return created;
}

const pluginIdentityIds = new WeakMap<object, number>();
let nextPluginIdentityId = 1;

function serializePluginValue(value: unknown): string {
  if (value === null || value === undefined) return String(value);
  const t = typeof value;
  if (t === "string" || t === "number" || t === "boolean") {
    return JSON.stringify(value);
  }
  if (Array.isArray(value)) {
    return `[${value.map(serializePluginValue).join(",")}]`;
  }
  if (t === "object" || t === "function") {
    const obj = value as object;
    let id = pluginIdentityIds.get(obj);
    if (id === undefined) {
      id = nextPluginIdentityId++;
      pluginIdentityIds.set(obj, id);
    }
    return `#${id}`;
  }
  return String(value);
}

function computeCompileConfigKey(opts?: CompileMdxOptions): string {
  if (!opts) return "default";
  return [
    opts.jsxImportSource ?? "@draki/core",
    opts.providerImportSource ?? "@draki/mdx",
    String(opts.gfm ?? true),
    String(opts.frontmatter ?? true),
    String(opts.development ?? false),
    opts.remarkPlugins ? serializePluginValue(opts.remarkPlugins) : "",
    opts.rehypePlugins ? serializePluginValue(opts.rehypePlugins) : "",
  ].join("\0");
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
  const canon = canonicalizePath(mdxFilePath);
  const state = getLoaderState();
  state.compiledSourceByPath.set(canon, compiledJs);
  state.cachedEntriesByPath.delete(canon);
}

/** Looks up the compiled ESM source for an `.mdx` file path (used by `@draki/core` esbuild loader). */
export function getCompiledMdxSource(mdxFilePath: string): string | undefined {
  return getLoaderState().compiledSourceByPath.get(canonicalizePath(mdxFilePath));
}

export function clearCompiledMdxSources(): void {
  const state = getLoaderState();
  state.compiledSourceByPath.clear();
  state.cachedEntriesByPath.clear();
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

async function evictMissingDiskEntries(
  state: MdxLoaderState,
  activeCanonPaths: ReadonlySet<string>,
): Promise<void> {
  const candidates = new Set<string>();
  for (const key of state.cachedEntriesByPath.keys()) {
    if (!activeCanonPaths.has(key)) candidates.add(key);
  }
  for (const key of state.compiledSourceByPath.keys()) {
    if (!activeCanonPaths.has(key)) candidates.add(key);
  }
  if (candidates.size === 0) return;

  await Promise.all(
    Array.from(candidates, async (cachedPath) => {
      try {
        await stat(cachedPath);
      } catch {
        state.cachedEntriesByPath.delete(cachedPath);
        state.compiledSourceByPath.delete(cachedPath);
      }
    }),
  );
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
  const state = getLoaderState();
  const mdxFiles = await discoverMdxFiles(projectDir);
  const activeCanonPaths = new Set<string>();
  const fileItems: Array<{ filePath: string; canonPath: string }> = [];

  for (const filePath of mdxFiles) {
    const canonPath = canonicalizePath(filePath);
    activeCanonPaths.add(canonPath);
    fileItems.push({ filePath, canonPath });
  }

  await evictMissingDiskEntries(state, activeCanonPaths);

  if (mdxFiles.length === 0) {
    state.stats = { lastCacheHits: 0, lastCompiledCount: 0, lastMaxConcurrency: 0 };
    resetMdxConfig();
    resetShikiDefaults();
    return { files: [], languages: [] };
  }

  const configKey = computeCompileConfigKey(config?.compile);
  const langSet = new Set<string>();
  const dirty: Array<{ filePath: string; canonPath: string; mtimeMs: number; size: number }> = [];
  let cacheHits = 0;

  const statsResults = await Promise.all(
    fileItems.map(async (item) => {
      const st = await stat(item.canonPath);
      return { ...item, mtimeMs: st.mtimeMs, size: st.size };
    }),
  );

  for (const item of statsResults) {
    const cached = state.cachedEntriesByPath.get(item.canonPath);
    if (
      cached &&
      cached.mtimeMs === item.mtimeMs &&
      cached.size === item.size &&
      cached.configKey === configKey
    ) {
      cacheHits++;
      state.compiledSourceByPath.set(item.canonPath, cached.code);
      for (const lang of cached.languages) langSet.add(lang);
    } else {
      dirty.push(item);
    }
  }

  let inFlight = 0;
  let maxConcurrency = 0;
  if (dirty.length > 0) {
    const workerCount = Math.min(MDX_COMPILE_CONCURRENCY, dirty.length);
    let nextIdx = 0;
    const workers = Array.from({ length: workerCount }, async () => {
      while (true) {
        const idx = nextIdx++;
        if (idx >= dirty.length) return;
        const item = dirty[idx]!;
        inFlight++;
        if (inFlight > maxConcurrency) maxConcurrency = inFlight;
        try {
          const compiled = await compileMdxFile(item.filePath, config?.compile);
          state.compiledSourceByPath.set(item.canonPath, compiled.code);
          state.cachedEntriesByPath.set(item.canonPath, {
            mtimeMs: item.mtimeMs,
            size: item.size,
            configKey,
            code: compiled.code,
            languages: compiled.languages,
          });
          for (const lang of compiled.languages) langSet.add(lang);
        } finally {
          inFlight--;
        }
      }
    });
    await Promise.all(workers);
  }

  state.stats = {
    lastCacheHits: cacheHits,
    lastCompiledCount: dirty.length,
    lastMaxConcurrency: maxConcurrency,
  };

  applyBuildProseConfig(config);
  const languages = Array.from(langSet).sort();
  await prepareShiki(languages, config?.shiki ?? config?.prose?.shiki);

  return { files: mdxFiles, languages };
}
