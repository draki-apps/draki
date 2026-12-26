import { realpathSync } from "node:fs";
import { readdir, readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { StaticEvalError, type DrakiMdxConfig } from "./types.ts";

const SKIP_DIRS = new Set([".git", ".draki", "node_modules", "target", "dist", ".next"]);
const MDX_LOADER_STATE_KEY = Symbol.for("draki.mdx.loaderState");

interface MdxPluginModule {
  prepareMdxProject(projectDir: string, config?: DrakiMdxConfig): Promise<unknown>;
  prepareMdxFile(mdxFilePath: string, config?: DrakiMdxConfig): Promise<unknown>;
}

/** Fast check for whether any `.mdx` file exists under `rootDir`. */
export async function hasAnyMdxFiles(rootDir: string): Promise<boolean> {
  const absRoot = resolve(rootDir);

  async function walk(dir: string): Promise<boolean> {
    let entries;
    try {
      entries = await readdir(dir, { withFileTypes: true });
    } catch {
      return false;
    }
    for (const entry of entries) {
      if (SKIP_DIRS.has(entry.name)) continue;
      const fullPath = join(dir, entry.name);
      if (entry.isDirectory()) {
        if (await walk(fullPath)) return true;
      } else if (entry.isFile() && extname(entry.name).toLowerCase() === ".mdx") {
        return true;
      }
    }
    return false;
  }

  return walk(absRoot);
}

async function resolveMdxPackageEntry(startDir: string): Promise<string | undefined> {
  let current = resolve(startDir);
  while (true) {
    for (const pkgDir of [
      join(current, "node_modules", "@draki", "mdx"),
      join(current, "packages", "mdx"),
    ]) {
      try {
        const raw = await readFile(join(pkgDir, "package.json"), "utf8");
        const pkg = JSON.parse(raw) as { exports?: unknown; main?: string };
        let entry: string | undefined;
        if (typeof pkg.exports === "string") {
          entry = pkg.exports;
        } else if (pkg.exports && typeof pkg.exports === "object") {
          const root = (pkg.exports as Record<string, unknown>)["."];
          if (typeof root === "string") entry = root;
          else if (root && typeof root === "object") {
            const cond = root as Record<string, unknown>;
            entry =
              (typeof cond.import === "string" ? cond.import : undefined) ??
              (typeof cond.default === "string" ? cond.default : undefined);
          }
        }
        entry ??= pkg.main ?? "src/index.ts";
        return resolve(pkgDir, entry);
      } catch {
        // Continue searching upward.
      }
    }
    const parent = dirname(current);
    if (parent === current) return undefined;
    current = parent;
  }
}

async function importMdxPlugin(projectDir: string): Promise<MdxPluginModule> {
  try {
    const req = createRequire(join(projectDir, "package.json"));
    const resolved = req.resolve("@draki/mdx");
    return (await import(pathToFileURL(resolved).href)) as MdxPluginModule;
  } catch {
    // Fall through to workspace/node_modules walk.
  }

  const entryPath =
    (await resolveMdxPackageEntry(projectDir)) ??
    (await resolveMdxPackageEntry(dirname(fileURLToPath(import.meta.url))));
  if (entryPath) {
    return (await import(pathToFileURL(entryPath).href)) as MdxPluginModule;
  }

  try {
    const optionalMdxPkg = "@draki/mdx";
    return (await import(optionalMdxPkg)) as MdxPluginModule;
  } catch (err) {
    throw new StaticEvalError(
      `MDX files or "mdx" plugin config were detected in "${projectDir}", ` +
        `but "@draki/mdx" is not installed. Install it via \`draki add @draki/mdx\` ` +
        `(detail: ${err instanceof Error ? err.message : String(err)}).`,
    );
  }
}

/**
 * Lazily prepares `@draki/mdx` (remark compilation + Node ESM `.mdx` loader + Shiki preloading)
 * only when the project explicitly enables MDX or contains `.mdx` files.
 */
export async function tryPrepareMdxProject(
  projectDir: string,
  mdxConfig?: DrakiMdxConfig,
  explicitlyEnabled = false,
): Promise<boolean> {
  const hasMdx = explicitlyEnabled || (await hasAnyMdxFiles(projectDir));
  if (!hasMdx) return false;

  const mod = await importMdxPlugin(projectDir);
  await mod.prepareMdxProject(projectDir, mdxConfig);
  return true;
}

/** Prepares a single `.mdx` entry file (used by `draki eval --entry foo.mdx`). */
export async function tryPrepareMdxFile(
  entryPath: string,
  projectDir: string,
  mdxConfig?: DrakiMdxConfig,
): Promise<void> {
  const mod = await importMdxPlugin(projectDir);
  await mod.prepareMdxFile(entryPath, mdxConfig);
}

/** Reads the precompiled JS source for an `.mdx` file from the active `@draki/mdx` loader cache. */
export function readCompiledMdxSourceIfLoaded(mdxFilePath: string): string | undefined {
  const state = (globalThis as Record<symbol, unknown>)[MDX_LOADER_STATE_KEY] as
    | { compiledSourceByPath?: Map<string, string> }
    | undefined;
  if (!state?.compiledSourceByPath) return undefined;
  const abs = resolve(mdxFilePath);
  let canonical = abs;
  try {
    canonical = realpathSync(abs);
  } catch {
    // Keep resolved path.
  }
  return state.compiledSourceByPath.get(canonical) ?? state.compiledSourceByPath.get(abs);
}
