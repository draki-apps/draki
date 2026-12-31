import { statSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  pluginSupportsEngine,
  registerCompilerPlugin,
  type CompilerPlugin,
  type CompilerPluginModule,
} from "./plugin.ts";
import { resolveEngineCapabilities, type EngineCapabilities } from "./target.ts";
import { isDrakiPackageName } from "./style/loader.ts";
import { StaticEvalError } from "./types.ts";

interface PackageJsonShape {
  name?: string;
  exports?: unknown;
  main?: string;
  dependencies?: Record<string, string>;
  devDependencies?: Record<string, string>;
  draki?: {
    engine?: string;
    engines?: string[];
    compilerPlugin?: string | boolean;
  };
}

function collectManifestEngines(draki: PackageJsonShape["draki"]): string[] {
  const allowed: string[] = [];
  if (typeof draki?.engine === "string" && draki.engine.trim().length > 0) {
    allowed.push(draki.engine.trim());
  }
  if (Array.isArray(draki?.engines)) {
    for (const e of draki.engines) {
      if (typeof e === "string" && e.trim().length > 0 && !allowed.includes(e.trim())) {
        allowed.push(e.trim());
      }
    }
  }
  return allowed;
}

function extractPluginEntry(pkg: PackageJsonShape, field: string | boolean): string {
  if (typeof field === "string" && field.trim().length > 0) {
    return field.trim();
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

interface CompilerPluginCacheEntry {
  plugins: CompilerPlugin[];
  stamps: ReadonlyArray<readonly [string, number]>;
}

const COMPILER_PLUGIN_CACHE = new Map<string, CompilerPluginCacheEntry>();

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

export function clearCompilerPluginCache(): void {
  COMPILER_PLUGIN_CACHE.clear();
}

export interface PrepareCompilerPluginsOptions {
  /** Optional explicit plugin names configured in `draki.json`. */
  plugins?: readonly string[];
  /** Primary active target engine name passed to `createCompilerPlugin({ engine, capabilities })`. */
  engine?: string;
  /** Active target engine name(s) used to validate plugin engine compatibility. */
  engines?: readonly string[];
  /** Optional capability overrides for the active target engine. */
  capabilities?: Readonly<Partial<EngineCapabilities>>;
}

/**
 * Discovers, loads, and registers any installed Draki compiler plugins
 * (`draki.compilerPlugin`) from `<projectDir>/package.json` using Draki's
 * prefix filter (`@draki/*`, `draki-*`, `@<scope>/draki-*`).
 */
export async function prepareCompilerPluginsForProject(
  projectDir: string,
  options: PrepareCompilerPluginsOptions = {},
): Promise<CompilerPlugin[]> {
  const absProjectDir = resolve(projectDir);
  const explicitKey = options.plugins ? [...options.plugins].sort().join(",") : "";
  const rawEngines = [
    ...(options.engine && options.engine.trim().length > 0 ? [options.engine.trim()] : []),
    ...(options.engines ?? []).map((e) => e.trim()).filter(Boolean),
  ];
  const targetEngines = Array.from(new Set(rawEngines));
  const primaryEngine =
    options.engine && options.engine.trim().length > 0
      ? options.engine.trim()
      : targetEngines.length === 1
        ? targetEngines[0]
        : undefined;
  const resolvedCapabilities = primaryEngine
    ? resolveEngineCapabilities(primaryEngine, options.capabilities)
    : options.capabilities
      ? Object.freeze({ ...options.capabilities })
      : undefined;
  const enginesKey = [...targetEngines].sort().join(",");
  const capsKey = resolvedCapabilities
    ? JSON.stringify(Object.entries(resolvedCapabilities).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)))
    : "";
  const cacheKey = `${absProjectDir}::${explicitKey}::${primaryEngine ?? ""}::${enginesKey}::${capsKey}`;

  const cached = COMPILER_PLUGIN_CACHE.get(cacheKey);
  if (cached && stampsCurrent(cached.stamps)) {
    for (const plugin of cached.plugins) registerCompilerPlugin(plugin);
    return cached.plugins;
  }

  const projectPkg = await readJsonFile(join(absProjectDir, "package.json"));
  const depNames = new Set<string>([
    ...Object.keys(projectPkg?.dependencies ?? {}),
    ...Object.keys(projectPkg?.devDependencies ?? {}),
  ]);

  const explicitSet = new Set<string>();
  for (const name of options.plugins ?? []) {
    const trimmed = name.trim();
    if (trimmed.length > 0 && isDrakiPackageName(trimmed)) {
      depNames.add(trimmed);
      explicitSet.add(trimmed);
    }
  }

  const pkgPath = join(absProjectDir, "package.json");
  const stamps: Array<readonly [string, number]> = [[pkgPath, fileStamp(pkgPath)]];
  const loaded: CompilerPlugin[] = [];
  for (const name of depNames) {
    if (!isDrakiPackageName(name)) continue;
    const found = await resolveInstalledPackageDir(name, absProjectDir);
    if (!found?.pkg.draki?.compilerPlugin) continue;

    const manifestEngines = collectManifestEngines(found.pkg.draki);
    if (manifestEngines.length > 0 && targetEngines.length > 0) {
      const unsupported = targetEngines.find((e) => !manifestEngines.includes(e));
      if (unsupported) {
        if (explicitSet.has(name)) {
          throw new StaticEvalError(
            `Compiler plugin "${name}" does not support engine "${unsupported}" (supported: ${manifestEngines.join(", ")}).`,
          );
        }
        continue;
      }
    }

    const relEntry = extractPluginEntry(found.pkg, found.pkg.draki.compilerPlugin);
    const entryPath = resolve(found.dir, relEntry);
    stamps.push([entryPath, fileStamp(entryPath)]);
    const mod = (await import(
      `${pathToFileURL(entryPath).href}?draki_mtime=${fileStamp(entryPath)}`
    )) as Partial<CompilerPluginModule>;
    if (typeof mod.createCompilerPlugin !== "function") {
      throw new StaticEvalError(
        `Compiler plugin "${name}" (${entryPath}) must export createCompilerPlugin().`,
      );
    }
    const plugin = await mod.createCompilerPlugin({
      projectDir: absProjectDir,
      ...(primaryEngine ? { engine: primaryEngine } : {}),
      ...(targetEngines.length > 0 ? { engines: targetEngines } : {}),
      ...(resolvedCapabilities ? { capabilities: resolvedCapabilities } : {}),
    });
    if (targetEngines.length > 0) {
      const unsupported = targetEngines.find((e) => !pluginSupportsEngine(plugin, e));
      if (unsupported) {
        if (explicitSet.has(name)) {
          const supported =
            plugin.supportedEngines && plugin.supportedEngines.length > 0
              ? plugin.supportedEngines
              : Object.keys(plugin.emitters ?? {});
          throw new StaticEvalError(
            `Compiler plugin "${plugin.name}" does not support engine "${unsupported}" (supported: ${supported.join(", ")}).`,
          );
        }
        continue;
      }
    }
    registerCompilerPlugin(plugin);
    loaded.push(plugin);
  }

  COMPILER_PLUGIN_CACHE.set(cacheKey, { plugins: loaded, stamps });
  return loaded;
}
