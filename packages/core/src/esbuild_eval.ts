import { AsyncLocalStorage } from "node:async_hooks";
import { createHash } from "node:crypto";
import { existsSync, realpathSync, rmSync, statSync } from "node:fs";
import { mkdir, readFile, stat, unlink, writeFile } from "node:fs/promises";
import * as nodeModule from "node:module";
import { tmpdir } from "node:os";
import { dirname, extname, isAbsolute, join, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import * as esbuild from "esbuild";
import { generateContractTs, parseRustContract } from "./contract.ts";
import { assertNoDynamicStateBranching } from "./guard.ts";
import { readCompiledMdxSourceIfLoaded } from "./mdx_hook.ts";
import { withEvalSourceBaseDirAsync } from "./session.ts";
import { StaticEvalError } from "./types.ts";

const THIS_FILE = fileURLToPath(import.meta.url);
const THIS_DIR = dirname(THIS_FILE);
const CORE_EXT = extname(THIS_FILE) === ".js" ? ".js" : ".ts";
const CORE_SRC_DIR = resolve(THIS_DIR);
const WORKSPACE_PACKAGES_DIR = resolve(CORE_SRC_DIR, "../..");

const CORE_SPECIFIER_URLS: Readonly<Record<string, string>> = {
  "@draki/core": pathToFileURL(join(CORE_SRC_DIR, `index${CORE_EXT}`)).href,
  "@draki/core/jsx-runtime": pathToFileURL(join(CORE_SRC_DIR, `jsx-runtime${CORE_EXT}`)).href,
  "@draki/core/jsx-dev-runtime": pathToFileURL(join(CORE_SRC_DIR, `jsx-dev-runtime${CORE_EXT}`)).href,
  "@draki/core/eval": pathToFileURL(join(CORE_SRC_DIR, `eval${CORE_EXT}`)).href,
  "@draki/core/runner": pathToFileURL(join(CORE_SRC_DIR, `runner${CORE_EXT}`)).href,
};

let sourceMapsEnabledInitialized = false;
const EVAL_BUNDLE_DIR = join(
  (() => {
    try {
      return realpathSync(tmpdir());
    } catch {
      return tmpdir();
    }
  })(),
  `draki-esbuild-eval-${process.pid}`,
);
const EVAL_BUNDLE_CACHE_LIMIT = 32;
interface CachedEvalBundle {
  filePath: string;
  epoch: number;
}
const loadedEvalBundles = new Map<string, CachedEvalBundle>();
let evalBundleCleanupRegistered = false;
let assetRegistryEpoch = 0;

const HOST_STATE_SIDE_EFFECT_RE =
  /\b(?:localFont|fontsource|localImage|registerImageFromPath|localLottie|bakeLottieJson|registerCompilerPlugin|setActiveStylePlugin)\b|\*\s+as\s+|process\.(?:env|cwd)\b/;

/**
 * Notifies the ESM bundle evaluator that compile-time asset registries were cleared,
 * forcing modules with top-level asset/env side effects (`localFont`, `localLottie`,
 * `localImage`, etc.) to re-execute on the next build while keeping pure component
 * bundles cached across daemon rebuilds.
 */
export function notifyAssetRegistriesCleared(): void {
  assetRegistryEpoch += 1;
}

function ensureEvalBundleCleanup(): void {
  if (evalBundleCleanupRegistered) return;
  evalBundleCleanupRegistered = true;
  process.once("exit", () => {
    try {
      rmSync(EVAL_BUNDLE_DIR, { recursive: true, force: true });
    } catch {
      // Best-effort cleanup of ephemeral eval bundles.
    }
  });
}

function rememberEvalBundle(hash: string, entry: CachedEvalBundle): void {
  const prev = loadedEvalBundles.get(hash);
  if (prev) {
    loadedEvalBundles.delete(hash);
    if (prev.filePath !== entry.filePath) {
      void unlink(prev.filePath).catch(() => {});
    }
    loadedEvalBundles.set(hash, entry);
    return;
  }
  loadedEvalBundles.set(hash, entry);
  while (loadedEvalBundles.size > EVAL_BUNDLE_CACHE_LIMIT) {
    const oldest = loadedEvalBundles.keys().next().value;
    if (!oldest) break;
    const oldEntry = loadedEvalBundles.get(oldest);
    loadedEvalBundles.delete(oldest);
    if (oldEntry) void unlink(oldEntry.filePath).catch(() => {});
  }
}

function ensureSourceMapsEnabled(): void {
  if (sourceMapsEnabledInitialized) return;
  sourceMapsEnabledInitialized = true;
  if (typeof process.setSourceMapsEnabled === "function") {
    process.setSourceMapsEnabled(true);
  }
}

function isWithinDirectory(candidatePath: string, rootDir: string): boolean {
  const rel = relative(rootDir, candidatePath);
  return (
    rel === "" ||
    (rel !== ".." &&
      !rel.startsWith("../") &&
      !rel.startsWith("..\\") &&
      !isAbsolute(rel))
  );
}

function canonicalOrResolved(filePath: string): string {
  const abs = resolve(filePath);
  try {
    return realpathSync(abs);
  } catch {
    return abs;
  }
}

const CANONICAL_CORE_SRC_DIR = canonicalOrResolved(CORE_SRC_DIR);
const CORE_SOURCE_FILE_CACHE_LIMIT = 4096;
const coreSourceFileCache = new Map<string, boolean>();
const ENCLOSING_PKG_ROOT_CACHE_LIMIT = 2048;
const enclosingPackageRootCache = new Map<string, string | null>();
const EXTERNAL_MDX_URL_CACHE_LIMIT = 512;
const externalMdxRuntimeUrlCache = new Map<string, string | undefined>();
interface BranchGuardStat {
  mtimeNs: bigint;
  ctimeNs: bigint;
  size: bigint;
  ino: bigint;
}

const BRANCH_GUARD_CACHE_LIMIT = 4096;
const branchGuardPassCache = new Map<string, BranchGuardStat>();
const mdxGuardPassCache = new Map<string, string>();

function isCoreSourceFile(filePath: string): boolean {
  const abs = resolve(filePath);
  const cached = coreSourceFileCache.get(abs);
  if (cached !== undefined) return cached;
  const result =
    isWithinDirectory(abs, CORE_SRC_DIR) ||
    isWithinDirectory(canonicalOrResolved(abs), CANONICAL_CORE_SRC_DIR);
  if (coreSourceFileCache.size >= CORE_SOURCE_FILE_CACHE_LIMIT) {
    coreSourceFileCache.clear();
  }
  coreSourceFileCache.set(abs, result);
  return result;
}

export function findEnclosingPackageRoot(entryPath: string): string | null {
  const startDir = dirname(resolve(entryPath));
  const cached = enclosingPackageRootCache.get(startDir);
  if (cached !== undefined) return cached;

  let current = startDir;
  let found: string | null = null;
  while (true) {
    if (existsSync(join(current, "package.json"))) {
      found = current;
      break;
    }
    const parent = dirname(current);
    if (parent === current) break;
    current = parent;
  }
  if (enclosingPackageRootCache.size >= ENCLOSING_PKG_ROOT_CACHE_LIMIT) {
    enclosingPackageRootCache.clear();
  }
  enclosingPackageRootCache.set(startDir, found);
  return found;
}

function isFile(filePath: string): boolean {
  try {
    return statSync(filePath).isFile();
  } catch {
    return false;
  }
}

function shouldSkipBranchGuard(filePath: string): boolean {
  const normalized = filePath.replace(/\\/g, "/");
  if (normalized.includes("/node_modules/")) return true;
  if (/\/\.draki\/[^/]*\.gen(?:\.[cm]?[jt]s)?$/i.test(normalized)) return true;
  if (isCoreSourceFile(filePath)) return true;
  return false;
}

function inferLoader(filePath: string): esbuild.Loader {
  const ext = extname(filePath).toLowerCase();
  switch (ext) {
    case ".tsx":
      return "tsx";
    case ".ts":
    case ".mts":
    case ".cts":
      return "ts";
    case ".jsx":
      return "jsx";
    case ".json":
      return "json";
    default:
      return "js";
  }
}

async function resolveWorkspacePackageEntry(pkgSubdir: string): Promise<string | undefined> {
  const pkgDir = join(WORKSPACE_PACKAGES_DIR, pkgSubdir);
  const pkgJsonPath = join(pkgDir, "package.json");
  if (!isFile(pkgJsonPath)) return undefined;
  try {
    const raw = await readFile(pkgJsonPath, "utf8");
    const pkg = JSON.parse(raw) as { exports?: unknown; main?: string };
    let relEntry: string | undefined;
    if (typeof pkg.exports === "string") {
      relEntry = pkg.exports;
    } else if (pkg.exports && typeof pkg.exports === "object") {
      const root = (pkg.exports as Record<string, unknown>)["."];
      if (typeof root === "string") {
        relEntry = root;
      } else if (root && typeof root === "object") {
        const cond = root as Record<string, unknown>;
        relEntry =
          (typeof cond.import === "string" ? cond.import : undefined) ??
          (typeof cond.default === "string" ? cond.default : undefined);
      }
    }
    relEntry ??= pkg.main ?? "src/index.ts";
    const full = resolve(pkgDir, relEntry);
    return isFile(full) ? full : undefined;
  } catch {
    return undefined;
  }
}

async function resolveExternalMdxRuntimeUrl(startDir: string): Promise<string | undefined> {
  const absStartDir = resolve(startDir);
  if (externalMdxRuntimeUrlCache.has(absStartDir)) {
    return externalMdxRuntimeUrlCache.get(absStartDir);
  }

  let resolvedUrl: string | undefined;
  try {
    const req = nodeModule.createRequire(join(absStartDir, "package.json"));
    const resolved = req.resolve("@draki/mdx");
    resolvedUrl = pathToFileURL(resolved).href;
  } catch {
    // Fall back to ancestor / monorepo walk.
  }

  if (resolvedUrl === undefined) {
    let current = absStartDir;
    while (true) {
      const candidates = [
        join(current, "node_modules", "@draki", "mdx", "src", "index.ts"),
        join(current, "node_modules", "@draki", "mdx", "dist", "index.js"),
        join(current, "packages", "mdx", "src", "index.ts"),
        join(current, "packages", "mdx", "dist", "index.js"),
      ];
      for (const candidate of candidates) {
        if (isFile(candidate)) {
          resolvedUrl = pathToFileURL(candidate).href;
          break;
        }
      }
      if (resolvedUrl !== undefined) break;
      const parent = dirname(current);
      if (parent === current) break;
      current = parent;
    }
  }

  if (resolvedUrl === undefined) {
    const fallback = await resolveWorkspacePackageEntry("mdx");
    resolvedUrl = fallback ? pathToFileURL(fallback).href : undefined;
  }

  if (externalMdxRuntimeUrlCache.size >= EXTERNAL_MDX_URL_CACHE_LIMIT) {
    externalMdxRuntimeUrlCache.clear();
  }
  externalMdxRuntimeUrlCache.set(absStartDir, resolvedUrl);
  return resolvedUrl;
}

/**
 * Default per-route module count threshold at which a single `node_modules/<pkg>`
 * triggers a compile-time barrel-import bloat warning.
 */
export const BARREL_IMPORT_MODULE_THRESHOLD = 80;

/**
 * Tailored direct-subpath import guidance for well-known large icon packages.
 */
export const KNOWN_ICON_BARREL_HINTS: Readonly<Record<string, string>> = Object.freeze({
  "@phosphor-icons/react":
    'Use direct subpath imports (e.g. `@phosphor-icons/react/dist/ssr/<Icon>`) instead of importing from `"@phosphor-icons/react"`.',
  "lucide-react":
    'Use direct subpath imports (e.g. `lucide-react/dist/esm/icons/<icon-kebab>`) instead of importing from `"lucide-react"`.',
  "@tabler/icons-react":
    'Use direct subpath imports (e.g. `@tabler/icons-react/dist/esm/icons/Icon<Name>.mjs`) instead of importing from `"@tabler/icons-react"`.',
  "react-icons":
    'Import individual icon modules (e.g. `@react-icons/all-files/<set>/<Icon>`) instead of full icon-set barrels (`react-icons/<set>`).',
  "@heroicons/react":
    'Use direct subpath imports (e.g. `@heroicons/react/24/outline/<Icon>Icon`) instead of importing from an icon-set barrel.',
  "iconoir-react":
    'Use direct subpath imports (e.g. `iconoir-react/regular/<Icon>`) instead of importing from `"iconoir-react"`.',
  "@mui/icons-material":
    'Use direct subpath imports (e.g. `@mui/icons-material/<Icon>`) instead of importing from `"@mui/icons-material"`.',
  "@radix-ui/react-icons":
    'Use direct subpath imports (e.g. `@radix-ui/react-icons/dist/<Icon>Icon.js`) instead of importing from `"@radix-ui/react-icons"`.',
});

export interface BarrelImportDiagnostic {
  /** Package name extracted from `node_modules/<pkg>` (e.g. `"@phosphor-icons/react"`). */
  packageName: string;
  /** Total modules from this package traversed by esbuild (`metafile.inputs`) for the route. */
  moduleCount: number;
  /** Modules from this package retained with non-zero bytes in the tree-shaken bundle output. */
  usedModuleCount: number;
  /** Modules from this package parsed by esbuild that contributed zero bytes to the output. */
  unusedModuleCount: number;
  /** Display path of the route/entry module that triggered the barrel traversal. */
  entry: string;
  /** Actionable subpath import recommendation for this package. */
  recommendation: string;
  /** True when `packageName` is listed in {@link KNOWN_ICON_BARREL_HINTS}. */
  knownIconPackage: boolean;
}

const BARREL_WARN_STORAGE_KEY = Symbol.for("draki.esbuild.barrelWarningStorage");
const BARREL_WARN_DEFAULT_SET_KEY = Symbol.for("draki.esbuild.barrelWarningDefaultSet");

function getBarrelWarningStorage(): AsyncLocalStorage<Set<string>> {
  const g = globalThis as Record<symbol, unknown>;
  let storage = g[BARREL_WARN_STORAGE_KEY] as AsyncLocalStorage<Set<string>> | undefined;
  if (!storage) {
    storage = new AsyncLocalStorage<Set<string>>();
    g[BARREL_WARN_STORAGE_KEY] = storage;
  }
  return storage;
}

function getDefaultBarrelWarningSet(): Set<string> {
  const g = globalThis as Record<symbol, unknown>;
  let set = g[BARREL_WARN_DEFAULT_SET_KEY] as Set<string> | undefined;
  if (!set) {
    set = new Set<string>();
    g[BARREL_WARN_DEFAULT_SET_KEY] = set;
  }
  return set;
}

function getActiveBarrelWarningSet(): Set<string> {
  return getBarrelWarningStorage().getStore() ?? getDefaultBarrelWarningSet();
}

/**
 * Scopes barrel-import warning deduplication to a single logical build (`buildProject` or
 * `discoverAndEvaluateAppTree`). Nested calls reuse the enclosing build scope so each bloated
 * package emits at most one warning per build regardless of route or target count.
 */
export function withBarrelImportWarningScope<T>(fn: () => T): T {
  const storage = getBarrelWarningStorage();
  if (storage.getStore() !== undefined) {
    return fn();
  }
  return storage.run(new Set<string>(), fn);
}

/** Clears deduplicated barrel-import package state for standalone `bundleWithEsbuild` calls. */
export function resetBarrelImportWarnings(): void {
  getBarrelWarningStorage().getStore()?.clear();
  getDefaultBarrelWarningSet().clear();
}

/**
 * Extracts the innermost npm package name (`"pkg"` or `"@scope/pkg"`) from a filesystem path
 * inside `node_modules` (supporting hoisted, nested, pnpm `.pnpm/.../node_modules/...`, and Windows paths).
 */
export function extractNodeModulesPackageName(filePath: string): string | null {
  const normalized = filePath.replace(/\\/g, "/");
  const marker = "/node_modules/";
  let searchEnd = normalized.length;

  while (searchEnd > 0) {
    let rest: string | undefined;
    const idx = normalized.lastIndexOf(marker, searchEnd - 1);
    if (idx !== -1) {
      rest = normalized.slice(idx + marker.length);
      searchEnd = idx;
    } else if (normalized.startsWith("node_modules/")) {
      rest = normalized.slice("node_modules/".length);
      searchEnd = 0;
    } else {
      break;
    }

    const parts = rest.split("/");
    const first = parts[0];
    if (!first || first.startsWith(".")) {
      continue;
    }
    if (first.startsWith("@")) {
      const second = parts[1];
      if (!second || second.startsWith(".") || parts.length < 3) {
        continue;
      }
      return `${first}/${second}`;
    }
    if (parts.length < 2) {
      continue;
    }
    return first;
  }

  return null;
}

function isVirtualMetafileInput(inputKey: string): boolean {
  return /^[a-z0-9_+-]+:/i.test(inputKey) && !/^[A-Za-z]:[\\/]/.test(inputKey);
}

function formatEntryForWarning(absEntry: string, baseDir: string): string {
  const rel = relative(baseDir, absEntry);
  if (
    rel &&
    rel !== ".." &&
    !rel.startsWith("../") &&
    !rel.startsWith("..\\") &&
    !isAbsolute(rel)
  ) {
    return rel.replace(/\\/g, "/");
  }
  return absEntry;
}

/**
 * Inspects an esbuild `Metafile` for `node_modules/<pkg>` packages contributing at least
 * `threshold` modules (`default: 80`) to a single route bundle.
 */
export function analyzeBarrelImports(
  metafile: esbuild.Metafile,
  baseDir: string,
  entryPath: string,
  threshold = BARREL_IMPORT_MODULE_THRESHOLD,
): BarrelImportDiagnostic[] {
  const firstOutput = Object.values(metafile.outputs)[0];
  const outputInputs = firstOutput?.inputs ?? {};
  const counts = new Map<string, { total: number; used: number }>();

  for (const inputKey of Object.keys(metafile.inputs)) {
    if (isVirtualMetafileInput(inputKey)) continue;
    const absInput = resolve(baseDir, inputKey);
    const pkgName = extractNodeModulesPackageName(absInput);
    if (!pkgName) continue;

    let entry = counts.get(pkgName);
    if (!entry) {
      entry = { total: 0, used: 0 };
      counts.set(pkgName, entry);
    }
    entry.total += 1;
    if ((outputInputs[inputKey]?.bytesInOutput ?? 0) > 0) {
      entry.used += 1;
    }
  }

  const displayEntry = formatEntryForWarning(entryPath, baseDir);
  const diagnostics: BarrelImportDiagnostic[] = [];
  const sortedPackages = Array.from(counts.keys()).sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));

  for (const pkgName of sortedPackages) {
    const stats = counts.get(pkgName)!;
    if (stats.total < threshold) continue;

    const knownHint = KNOWN_ICON_BARREL_HINTS[pkgName];
    const recommendation =
      knownHint ??
      `Import specific submodules directly (e.g. \`${pkgName}/<subpath>\`) instead of importing from the \`"${pkgName}"\` package barrel.`;

    diagnostics.push({
      packageName: pkgName,
      moduleCount: stats.total,
      usedModuleCount: stats.used,
      unusedModuleCount: Math.max(0, stats.total - stats.used),
      entry: displayEntry,
      recommendation,
      knownIconPackage: knownHint !== undefined,
    });
  }

  return diagnostics;
}

/** Formats a single actionable compile-time warning line for a {@link BarrelImportDiagnostic}. */
export function formatBarrelImportWarning(diag: BarrelImportDiagnostic): string {
  const unusedDetail =
    diag.unusedModuleCount > 0
      ? ` (${diag.unusedModuleCount} unused barrel modules parsed; ${diag.usedModuleCount} retained)`
      : "";
  return (
    `[draki] Warning: Route "${diag.entry}" pulled in ${diag.moduleCount} modules from "${diag.packageName}"${unusedDetail}, ` +
    `slowing compile-time bundling. ${diag.recommendation}`
  );
}

export interface EsbuildBundleOptions {
  /** Entry `.tsx`, `.ts`, `.mdx`, or `.js` module path. */
  entry: string;
  /** Enforce Draki compile-time static state branching guard on local project modules (default: `true`). */
  guardBranching?: boolean;
  /** Additional compile-time `define` replacements for dead-code elimination / pruning. */
  define?: Readonly<Record<string, string>>;
  /** Emit compile-time barrel-import bloat diagnostics from esbuild's `metafile` (default: `true`). */
  checkBarrelImports?: boolean;
  /** Override per-package module threshold for barrel diagnostics (default: `80`). */
  barrelModuleThreshold?: number;
  /** Optional explicit per-build deduplication set of already-warned package names. */
  warnedBarrelPackages?: Set<string>;
  /** Optional sink for barrel-import warnings (defaults to `console.warn`). */
  onBarrelWarning?: (warning: string, diagnostic: BarrelImportDiagnostic) => void;
}

export interface BundledPageArtifact {
  /** Bundled, tree-shaken ESM JavaScript source with inline source map. */
  code: string;
  /** Ephemeral output filename in the entry directory matching the inline source map origin. */
  virtualOutfile: string;
  /** Working directory passed to esbuild (`absWorkingDir`) used to resolve relative `jsxDEV` paths. */
  baseDir: string;
  /** Sorted absolute filesystem paths of all input modules included in the bundle graph. */
  dependencies: string[];
  /** UTF-8 byte length of the bundled output. */
  bytes: number;
  /** Detected barrel-import diagnostics for this route bundle before deduplication filtering. */
  barrelDiagnostics: BarrelImportDiagnostic[];
}

interface VirtualContractData {
  rsPath: string;
  genTsPath: string;
}

function createDrakiEsbuildPlugin(options: {
  absEntry: string;
  projectRoot: string | null;
  guardBranching: boolean;
}): esbuild.Plugin {
  const { absEntry, projectRoot, guardBranching } = options;
  const searchBaseDir = projectRoot ?? dirname(absEntry);

  return {
    name: "draki-compile-time-eval",
    setup(build) {
      // 1. Externalize `@draki/core` (& subpaths) to the active host runtime instance so
      //    compile-time registries (images, fonts, lotties, style/compiler plugins, EvalContext)
      //    remain singletons across bundled components.
      build.onResolve({ filter: /^@draki\/core(?:\/.*)?$/ }, (args) => {
        const mapped = CORE_SPECIFIER_URLS[args.path];
        if (mapped) {
          return { path: mapped, external: true };
        }
        const subpath = args.path.slice("@draki/core/".length);
        const candidate = resolve(CORE_SRC_DIR, subpath);
        if (isFile(candidate)) {
          return { path: pathToFileURL(canonicalOrResolved(candidate)).href, external: true };
        }
        return null;
      });

      // 2. Externalize `@draki/mdx` runtime so preloaded Shiki grammars & Prose config
      //    are shared directly without re-bundling Shiki into every page bundle.
      build.onResolve({ filter: /^@draki\/mdx$/ }, async () => {
        const mdxUrl = await resolveExternalMdxRuntimeUrl(searchBaseDir);
        if (mdxUrl) {
          return { path: mdxUrl, external: true };
        }
        return null;
      });

      // 3. Support workspace `@draki/<pkg>` packages even in out-of-tree temp projects
      //    when not present in local `node_modules` (bundled & tree-shaken by esbuild!).
      build.onResolve({ filter: /^@draki\/[a-z0-9-]+$/ }, async (args) => {
        if (args.pluginData?.skipDrakiFallback) return null;
        if (args.path === "@draki/core" || args.path === "@draki/mdx") return null;

        const res = await build.resolve(args.path, {
          resolveDir: args.resolveDir,
          kind: args.kind,
          pluginData: { skipDrakiFallback: true },
        });
        if (res.errors.length === 0 && res.path) {
          return { path: res.path };
        }

        const pkgSubdir = args.path.slice("@draki/".length);
        const wsEntry = await resolveWorkspacePackageEntry(pkgSubdir);
        if (wsEntry) {
          return { path: wsEntry };
        }
        return null;
      });

      // 4. Support explicit `file://` import specifiers (used in runner/devtools tests).
      build.onResolve({ filter: /^file:\/\// }, (args) => {
        const cleanUrl = args.path.split(/[?#]/)[0]!;
        let fsPath: string;
        try {
          fsPath = fileURLToPath(cleanUrl);
        } catch {
          return null;
        }
        if (isCoreSourceFile(fsPath)) {
          return { path: pathToFileURL(canonicalOrResolved(fsPath)).href, external: true };
        }
        return { path: fsPath };
      });

      // 5. Externalize direct absolute/relative filesystem imports pointing into `@draki/core/src/`,
      //    and synthesize missing `.draki/<unit>.gen.ts` contracts in memory for standalone `draki eval`.
      build.onResolve({ filter: /^[./]|^[A-Za-z]:[\\/]/ }, async (args) => {
        if (args.pluginData?.skipLocalCheck) return null;

        if (isAbsolute(args.path) && isFile(args.path) && isCoreSourceFile(args.path)) {
          return { path: pathToFileURL(canonicalOrResolved(args.path)).href, external: true };
        }

        const genMatch = /(?:^|[\\/])\.draki[\\/]([^\\/]+)\.gen(?:\.[cm]?ts)?$/.exec(args.path);
        if (genMatch && args.resolveDir) {
          const cleanRel = args.path.split(/[?#]/)[0]!;
          const targetBase = resolve(args.resolveDir, cleanRel);
          const diskCandidates = /\.[cm]?ts$/i.test(targetBase)
            ? [targetBase]
            : [`${targetBase}.ts`, targetBase];
          if (!diskCandidates.some(isFile)) {
            const stem = genMatch[1]!;
            const drakiDir = dirname(targetBase);
            const unitDir = dirname(drakiDir);
            const rsPath = join(unitDir, `${stem}.rs`);
            if (isFile(rsPath)) {
              const genTsPath = /\.[cm]?ts$/i.test(targetBase) ? targetBase : `${targetBase}.ts`;
              return {
                path: genTsPath,
                namespace: "draki-virtual-contract",
                pluginData: { rsPath, genTsPath } satisfies VirtualContractData,
              };
            }
          }
        }

        const resolved = await build.resolve(args.path, {
          resolveDir: args.resolveDir,
          kind: args.kind,
          pluginData: { skipLocalCheck: true },
        });
        if (resolved.errors.length === 0 && resolved.path && isCoreSourceFile(resolved.path)) {
          return { path: pathToFileURL(canonicalOrResolved(resolved.path)).href, external: true };
        }
        return null;
      });

      build.onLoad({ filter: /.*/, namespace: "draki-virtual-contract" }, async (args) => {
        const data = args.pluginData as VirtualContractData;
        const spec = await parseRustContract(data.rsPath, data.genTsPath);
        if (!spec) {
          throw new StaticEvalError(
            `Rust module "${data.rsPath}" must annotate its state struct with #[draki_model].`,
          );
        }
        return {
          contents: generateContractTs(spec),
          loader: "ts",
          resolveDir: dirname(data.genTsPath),
        };
      });

      // 6. Load precompiled `.mdx` modules directly into the esbuild bundle graph.
      build.onLoad({ filter: /\.mdx$/i }, (args) => {
        const compiled = readCompiledMdxSourceIfLoaded(args.path);
        if (compiled === undefined) {
          throw new StaticEvalError(
            `No precompiled MDX artifact found for "${args.path}". ` +
              `Ensure @draki/mdx prepared the project before evaluating this .mdx file.`,
          );
        }
        const absMdx = resolve(args.path);
        if (
          guardBranching &&
          (projectRoot === null || isWithinDirectory(absMdx, projectRoot))
        ) {
          if (mdxGuardPassCache.get(absMdx) !== compiled) {
            assertNoDynamicStateBranching(compiled, args.path);
            if (mdxGuardPassCache.size >= BRANCH_GUARD_CACHE_LIMIT) {
              mdxGuardPassCache.clear();
            }
            mdxGuardPassCache.set(absMdx, compiled);
          }
        }
        return {
          contents: compiled,
          loader: "js",
          resolveDir: dirname(args.path),
        };
      });

      // 7. Enforce Draki compile-time static state branching guard on every bundled local module.
      if (guardBranching) {
        build.onLoad({ filter: /\.[cm]?[jt]sx?$/i }, async (args) => {
          const absPath = resolve(args.path);
          if (shouldSkipBranchGuard(absPath)) {
            return null;
          }
          if (projectRoot !== null && !isWithinDirectory(absPath, projectRoot)) {
            return null;
          }
          let fileStat: BranchGuardStat | undefined;
          try {
            const st = await stat(absPath, { bigint: true });
            fileStat = {
              mtimeNs: st.mtimeNs,
              ctimeNs: st.ctimeNs,
              size: st.size,
              ino: st.ino,
            };
            const cached = branchGuardPassCache.get(absPath);
            if (
              cached &&
              cached.mtimeNs === fileStat.mtimeNs &&
              cached.ctimeNs === fileStat.ctimeNs &&
              cached.size === fileStat.size &&
              cached.ino === fileStat.ino
            ) {
              return null;
            }
          } catch {
            // Fall through to readFile so any fs error surfaces identically.
          }
          const source = await readFile(absPath, "utf8");
          assertNoDynamicStateBranching(source, absPath);
          if (fileStat) {
            if (branchGuardPassCache.size >= BRANCH_GUARD_CACHE_LIMIT) {
              branchGuardPassCache.clear();
            }
            branchGuardPassCache.set(absPath, fileStat);
          }
          return {
            contents: source,
            loader: inferLoader(absPath),
            resolveDir: dirname(absPath),
          };
        });
      }
    },
  };
}

function unwrapEsbuildFailure(err: unknown, entryPath: string): never {
  if (err instanceof StaticEvalError) {
    throw err;
  }
  if (err && typeof err === "object" && "errors" in err) {
    const messages = (err as esbuild.BuildFailure).errors ?? [];
    for (const msg of messages) {
      if (msg.detail instanceof StaticEvalError) {
        throw msg.detail;
      }
      if (msg.detail instanceof Error) {
        throw msg.detail;
      }
    }
    if (messages.length > 0) {
      const formatted = messages
        .map((m) => {
          const loc = m.location
            ? `${m.location.file}:${m.location.line}:${m.location.column}: `
            : "";
          return `${loc}${m.text}`;
        })
        .join("\n");
      throw new StaticEvalError(`Failed to bundle "${entryPath}" with esbuild:\n${formatted}`);
    }
  }
  throw err;
}

/**
 * Bundles and tree-shakes a TSX/TS/MDX entry module in memory via `esbuild`,
 * running Draki's compile-time branching guards on all reachable local modules
 * and extracting the transitive dependency list from esbuild's `metafile`.
 */
export async function bundleWithEsbuild(
  options: EsbuildBundleOptions,
): Promise<BundledPageArtifact> {
  const absEntry = canonicalOrResolved(options.entry);
  if (!isFile(absEntry)) {
    throw new StaticEvalError(`Entry module not found: "${absEntry}".`);
  }

  const guardBranching = options.guardBranching ?? true;
  const projectRoot = findEnclosingPackageRoot(absEntry);
  const entryDir = dirname(absEntry);
  // Keep the esbuild outfile name out of the user's source tree. The file is
  // only materialized later, under os.tmpdir(), when the bundle is imported.
  const virtualOutfile = join(EVAL_BUNDLE_DIR, "bundle.mjs");

  let result: esbuild.BuildResult<{ write: false; metafile: true }>;
  try {
    result = await esbuild.build({
      entryPoints: [absEntry],
      outfile: virtualOutfile,
      bundle: true,
      write: false,
      format: "esm",
      platform: "node",
      target: "es2022",
      treeShaking: true,
      minifySyntax: true,
      metafile: true,
      sourcemap: "inline",
      sourcesContent: false,
      jsx: "automatic",
      jsxDev: true,
      jsxImportSource: "@draki/core",
      absWorkingDir: projectRoot ?? entryDir,
      logLevel: "silent",
      define: {
        "process.env.NODE_ENV": '"production"',
        ...(options.define ?? {}),
      },
      plugins: [
        createDrakiEsbuildPlugin({
          absEntry,
          projectRoot,
          guardBranching,
        }),
      ],
    });
  } catch (err) {
    unwrapEsbuildFailure(err, absEntry);
  }

  const outFile = result.outputFiles[0];
  if (!outFile) {
    throw new StaticEvalError(`esbuild produced no output for "${absEntry}".`);
  }

  const baseDir = projectRoot ?? entryDir;
  const dependencies = Object.keys(result.metafile.inputs)
    .filter((input) => !isVirtualMetafileInput(input))
    .map((input) => resolve(baseDir, input))
    .sort();

  const barrelDiagnostics =
    options.checkBarrelImports === false
      ? []
      : analyzeBarrelImports(
          result.metafile,
          baseDir,
          absEntry,
          options.barrelModuleThreshold ?? BARREL_IMPORT_MODULE_THRESHOLD,
        );

  if (barrelDiagnostics.length > 0) {
    const warnedSet = options.warnedBarrelPackages ?? getActiveBarrelWarningSet();
    const emitWarning = options.onBarrelWarning ?? ((msg: string) => console.warn(msg));
    for (const diag of barrelDiagnostics) {
      if (warnedSet.has(diag.packageName)) continue;
      warnedSet.add(diag.packageName);
      emitWarning(formatBarrelImportWarning(diag), diag);
    }
  }

  return {
    code: outFile.text,
    virtualOutfile,
    baseDir,
    dependencies,
    bytes: outFile.contents.byteLength,
    barrelDiagnostics,
  };
}

/**
 * Bundles `options.entry` in memory with `esbuild` (tree-shaking unused exports and
 * dead branches) and evaluates the resulting ESM module with full V8 inline source-map
 * stack fidelity and zero stale transitive module cache entries.
 */
export async function evaluateModuleWithEsbuild<T = Record<string, unknown>>(
  options: EsbuildBundleOptions,
): Promise<{ module: T; artifact: BundledPageArtifact }> {
  ensureSourceMapsEnabled();
  ensureEvalBundleCleanup();
  const artifact = await bundleWithEsbuild(options);
  const releaseTag = process.env.DRAKI_RELEASE ?? "";
  const hash = createHash("sha256")
    .update(releaseTag)
    .update("\0")
    .update(artifact.code)
    .digest("hex");
  const hasHostSideEffects = HOST_STATE_SIDE_EFFECT_RE.test(artifact.code);
  const targetEpoch = hasHostSideEffects ? assetRegistryEpoch : 0;
  const cached = loadedEvalBundles.get(hash);
  const reused = cached !== undefined && cached.epoch === targetEpoch;
  const fileName = targetEpoch > 0 ? `${hash}-e${targetEpoch}.mjs` : `${hash}.mjs`;
  const filePath = reused ? cached.filePath : join(EVAL_BUNDLE_DIR, fileName);
  await mkdir(EVAL_BUNDLE_DIR, { recursive: true });
  let wrote = false;
  try {
    if (!reused) {
      await writeFile(filePath, artifact.code, "utf8");
      wrote = true;
    }
    const mod = (await withEvalSourceBaseDirAsync(
      artifact.baseDir,
      () => import(pathToFileURL(filePath).href),
    )) as T;
    rememberEvalBundle(hash, { filePath, epoch: targetEpoch });
    wrote = false;
    return {
      module: mod,
      artifact: { ...artifact, virtualOutfile: filePath },
    };
  } finally {
    if (wrote) await unlink(filePath).catch(() => {});
  }
}
