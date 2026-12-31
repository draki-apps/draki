import { existsSync, statSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { StaticEvalError } from "../types.ts";
import {
  setActiveStylePlugin,
  type StylePlugin,
  type StylePluginModule,
} from "./plugin.ts";

interface PackageJsonShape {
  name?: string;
  exports?: unknown;
  main?: string;
  dependencies?: Record<string, string>;
  devDependencies?: Record<string, string>;
  draki?: {
    stylePlugin?: string | boolean;
  };
}

/** Matches Draki's zero-scan package naming convention (`@draki/*`, `draki-*`, `@<scope>/draki-*`). */
export function isDrakiPackageName(name: string): boolean {
  if (name.startsWith("@draki/")) {
    const rest = name.slice("@draki/".length);
    return rest.length > 0 && !rest.includes("/");
  }
  if (name.startsWith("draki-")) {
    const rest = name.slice("draki-".length);
    return rest.length > 0 && !rest.includes("/");
  }
  if (name.startsWith("@")) {
    const slash = name.indexOf("/");
    if (slash > 1) {
      const pkg = name.slice(slash + 1);
      return !pkg.includes("/") && pkg.startsWith("draki-") && pkg.length > "draki-".length;
    }
  }
  return false;
}

function extractPackageEntry(pkg: PackageJsonShape, stylePluginField: string | boolean): string {
  if (typeof stylePluginField === "string" && stylePluginField.trim().length > 0) {
    return stylePluginField.trim();
  }
  if (typeof pkg.exports === "string") return pkg.exports;
  if (pkg.exports && typeof pkg.exports === "object") {
    const root = (pkg.exports as Record<string, unknown>)["."];
    if (typeof root === "string") return root;
    if (root && typeof root === "object") {
      const cond = root as Record<string, unknown>;
      if (typeof cond.import === "string") return cond.import;
      if (typeof cond.default === "string") return cond.default;
    }
  }
  return pkg.main ?? "src/index.ts";
}

async function readJsonFile(path: string): Promise<PackageJsonShape | null> {
  try {
    const raw = await readFile(path, "utf8");
    return JSON.parse(raw) as PackageJsonShape;
  } catch {
    return null;
  }
}

async function resolveInstalledPackageDir(
  packageName: string,
  projectDir: string,
): Promise<{ dir: string; pkg: PackageJsonShape } | null> {
  try {
    const req = createRequire(join(projectDir, "package.json"));
    const pkgJsonPath = req.resolve(`${packageName}/package.json`);
    const pkg = await readJsonFile(pkgJsonPath);
    if (pkg) return { dir: dirname(pkgJsonPath), pkg };
  } catch {
    // Fall through to ancestor walk (handles ESM-only exports that omit `./package.json`).
  }

  const searchRoots = [resolve(projectDir), dirname(fileURLToPath(import.meta.url))];
  for (const startDir of searchRoots) {
    let current = startDir;
    while (true) {
      const candidates = [join(current, "node_modules", ...packageName.split("/"))];
      if (packageName.startsWith("@draki/")) {
        candidates.push(join(current, "packages", packageName.slice("@draki/".length)));
      }
      for (const dir of candidates) {
        const pkg = await readJsonFile(join(dir, "package.json"));
        if (pkg) return { dir, pkg };
      }
      const parent = dirname(current);
      if (parent === current) break;
      current = parent;
    }
  }
  return null;
}

/** Walks upward from `entryPath` to find the nearest directory containing a `package.json`. */
export function findNearestProjectDir(entryPath: string): string {
  let current = dirname(resolve(entryPath));
  while (true) {
    if (existsSync(join(current, "package.json"))) return current;
    const parent = dirname(current);
    if (parent === current) return dirname(resolve(entryPath));
    current = parent;
  }
}

function detectCssPath(projectDir: string, explicitCss?: string): string | undefined {
  if (explicitCss) {
    const resolved = resolve(projectDir, explicitCss);
    if (!existsSync(resolved)) {
      throw new StaticEvalError(`Configured CSS entry "${explicitCss}" not found at "${resolved}".`);
    }
    return resolved;
  }
  for (const rel of ["app/globals.css", "globals.css"]) {
    const candidate = join(projectDir, rel);
    if (existsSync(candidate)) return candidate;
  }
  return undefined;
}

interface StylePluginCacheEntry {
  plugin: StylePlugin | null;
  stamps: ReadonlyArray<readonly [string, number]>;
}

const PLUGIN_CACHE = new Map<string, StylePluginCacheEntry>();

function fileStamp(path: string): number {
  try {
    return statSync(path).mtimeMs;
  } catch {
    return -1;
  }
}

function stampsCurrent(stamps: ReadonlyArray<readonly [string, number]>): boolean {
  return stamps.every(([path, mtime]) => fileStamp(path) === mtime);
}

export function clearStylePluginCache(): void {
  PLUGIN_CACHE.clear();
}

export interface PrepareStylePluginOptions {
  /** Optional explicit CSS file path (relative to `projectDir`). */
  cssPath?: string;
  /** Optional explicit style plugin package name (disambiguates when multiple plugins are installed). */
  stylePlugin?: string;
}

/**
 * Discovers and activates any installed Draki style plugin (`draki.stylePlugin`)
 * from `<projectDir>/package.json` using Draki's prefix filter.
 * - 0 installed -> sets active plugin to `null` (only inline `style={{ ... }}` allowed).
 * - 1 installed -> loads, initializes, and activates it automatically.
 * - >1 installed -> fails fast unless `stylePlugin` is explicitly specified.
 */
export async function prepareStylePluginForProject(
  projectDir: string,
  options: PrepareStylePluginOptions = {},
): Promise<StylePlugin | null> {
  const absProjectDir = resolve(projectDir);
  const resolvedCssPath = detectCssPath(absProjectDir, options.cssPath);
  const cacheKey = `${absProjectDir}::${resolvedCssPath ?? ""}::${options.stylePlugin ?? ""}`;

  const cached = PLUGIN_CACHE.get(cacheKey);
  if (cached && stampsCurrent(cached.stamps)) {
    setActiveStylePlugin(cached.plugin);
    return cached.plugin;
  }

  const projectPkg = await readJsonFile(join(absProjectDir, "package.json"));
  const depNames = new Set<string>([
    ...Object.keys(projectPkg?.dependencies ?? {}),
    ...Object.keys(projectPkg?.devDependencies ?? {}),
  ]);

  if (options.stylePlugin) {
    depNames.add(options.stylePlugin);
  }

  const discovered: Array<{ name: string; entryPath: string }> = [];
  for (const name of depNames) {
    if (!isDrakiPackageName(name)) continue;
    const found = await resolveInstalledPackageDir(name, absProjectDir);
    if (!found?.pkg.draki?.stylePlugin) continue;
    const relEntry = extractPackageEntry(found.pkg, found.pkg.draki.stylePlugin);
    discovered.push({ name, entryPath: resolve(found.dir, relEntry) });
  }

  let chosen: { name: string; entryPath: string } | undefined;
  if (options.stylePlugin) {
    chosen = discovered.find((d) => d.name === options.stylePlugin);
    if (!chosen) {
      throw new StaticEvalError(
        `Configured style plugin "${options.stylePlugin}" is not installed or does not declare "draki.stylePlugin" in its package.json.`,
      );
    }
  } else if (discovered.length === 1) {
    chosen = discovered[0];
  } else if (discovered.length > 1) {
    const names = discovered.map((d) => `"${d.name}"`).join(", ");
    throw new StaticEvalError(
      `Multiple Draki style plugins are installed in "${absProjectDir}": ${names}. ` +
        `Keep only one style plugin or explicitly choose one via "stylePlugin" in draki.json.`,
    );
  }

  const pkgPath = join(absProjectDir, "package.json");
  const stamps: Array<readonly [string, number]> = [[pkgPath, fileStamp(pkgPath)]];
  if (resolvedCssPath) stamps.push([resolvedCssPath, fileStamp(resolvedCssPath)]);

  if (!chosen) {
    PLUGIN_CACHE.set(cacheKey, { plugin: null, stamps });
    setActiveStylePlugin(null);
    return null;
  }

  stamps.push([chosen.entryPath, fileStamp(chosen.entryPath)]);
  const mod = (await import(
    `${pathToFileURL(chosen.entryPath).href}?draki_mtime=${fileStamp(chosen.entryPath)}`
  )) as Partial<StylePluginModule>;
  if (typeof mod.createStylePlugin !== "function") {
    throw new StaticEvalError(
      `Style plugin "${chosen.name}" (${chosen.entryPath}) must export createStylePlugin().`,
    );
  }

  const plugin = await mod.createStylePlugin({
    projectDir: absProjectDir,
    ...(resolvedCssPath ? { cssPath: resolvedCssPath } : {}),
  });

  PLUGIN_CACHE.set(cacheKey, { plugin, stamps });
  setActiveStylePlugin(plugin);
  return plugin;
}
