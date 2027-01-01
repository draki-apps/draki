#!/usr/bin/env node
import { realpathSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { buildProject, clearRegisteredAssets, loadDrakiConfig } from "./config.ts";
import { evaluatePageFile } from "./eval.ts";
import { tryPrepareMdxFile, tryPrepareMdxProject } from "./mdx_hook.ts";
import { type DrakiEngine } from "./plugin.ts";
import { prepareCompilerPluginsForProject } from "./plugin_loader.ts";
import { findNearestProjectDir, prepareStylePluginForProject } from "./style/loader.ts";
import {
  StaticEvalError,
  type DrakiConfig,
  type DrakiMdxConfig,
  type DrakiTarget,
  type DrakiWindowConfig,
} from "./types.ts";
import { renderIrToXml } from "./xml.ts";

type ThemeMode = "light" | "dark" | "system";

const SAFE_MOUNT_ID_RE = /^[A-Za-z_][A-Za-z0-9_-]*$/;

export interface DrakiWebJsonConfig {
  mountSelector?: string;
  mountId?: string;
  useHashRouting?: boolean;
  syncBrowserHistory?: boolean;
  syncSystemTheme?: boolean;
}

export interface ResolvedDrakiJson {
  engine: DrakiEngine;
  enginePackage?: string;
  appDir: string;
  outDir: string;
  defaultTheme: ThemeMode;
  fileName: string;
  format: boolean;
  devtools: boolean;
  window?: DrakiWindowConfig;
  web?: DrakiWebJsonConfig;
  mountSelector?: string;
  plugins?: string[];
  mdx?: DrakiMdxConfig;
  css?: string;
  stylePlugin?: string;
}

export interface EngineTargetOptions {
  outDir: string;
  defaultTheme: ThemeMode;
  fileName: string;
  format: boolean;
  devtools: boolean;
  window?: DrakiWindowConfig;
  mountSelector?: string;
  useHashRouting?: boolean;
  syncBrowserHistory?: boolean;
  syncSystemTheme?: boolean;
  plugins?: string[];
  mdx?: DrakiMdxConfig;
  css?: string;
  stylePlugin?: string;
}

type TargetFactory = (options: EngineTargetOptions) => DrakiTarget;

const ENGINE_META: Record<
  DrakiEngine,
  { packageName: string; factoryName: string }
> = {
  iced: { packageName: "@draki/iced-core", factoryName: "iced" },
  gpui: { packageName: "@draki/gpui-core", factoryName: "gpui" },
  web: { packageName: "@draki/web-core", factoryName: "web" },
};

function isEngine(value: unknown): value is DrakiEngine {
  return value === "iced" || value === "gpui" || value === "web";
}

function isThemeMode(value: unknown): value is ThemeMode {
  return value === "light" || value === "dark" || value === "system";
}

function parseWindowConfig(raw: unknown, absConfig: string): DrakiWindowConfig | undefined {
  if (raw === undefined) return undefined;
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new StaticEvalError(`Config "${absConfig}" has invalid "window"; expected object.`);
  }
  const w = raw as Record<string, unknown>;
  const out: DrakiWindowConfig = {};

  if (w.title !== undefined) {
    if (typeof w.title !== "string" || w.title.length === 0) {
      throw new StaticEvalError(`Config "${absConfig}" has invalid "window.title"; expected non-empty string.`);
    }
    out.title = w.title;
  }

  for (const key of ["width", "height", "minWidth", "minHeight"] as const) {
    const val = w[key];
    if (val !== undefined) {
      if (typeof val !== "number" || !Number.isFinite(val) || val <= 0) {
        throw new StaticEvalError(
          `Config "${absConfig}" has invalid "window.${key}"; expected positive number.`,
        );
      }
      out[key] = val;
    }
  }

  if ((out.minWidth !== undefined) !== (out.minHeight !== undefined)) {
    throw new StaticEvalError(
      `Config "${absConfig}" must specify both "window.minWidth" and "window.minHeight" together.`,
    );
  }

  for (const key of [
    "decorations",
    "resizable",
    "alwaysOnTop",
    "transparentTitlebar",
    "blurredBackground",
    "accessory",
    "excludeFromSwitcher",
  ] as const) {
    const val = w[key];
    if (val !== undefined) {
      if (typeof val !== "boolean") {
        throw new StaticEvalError(
          `Config "${absConfig}" has invalid "window.${key}"; expected boolean.`,
        );
      }
      out[key] = val;
    }
  }

  return out;
}

function validateMountId(value: unknown, absConfig: string, fieldPath: string): string {
  if (typeof value !== "string" || !SAFE_MOUNT_ID_RE.test(value)) {
    throw new StaticEvalError(
      `Config "${absConfig}" has invalid "${fieldPath}"; expected a valid HTML id matching /^[A-Za-z_][A-Za-z0-9_-]*$/.`,
    );
  }
  return value;
}

function parseBundleWasmMountId(rawBundle: unknown, absConfig: string): string | undefined {
  if (rawBundle === undefined) return undefined;
  if (!rawBundle || typeof rawBundle !== "object" || Array.isArray(rawBundle)) {
    return undefined;
  }
  const wasm = (rawBundle as Record<string, unknown>).wasm;
  if (wasm === undefined || !wasm || typeof wasm !== "object" || Array.isArray(wasm)) {
    return undefined;
  }
  const mountId = (wasm as Record<string, unknown>).mountId;
  if (mountId === undefined) return undefined;
  return validateMountId(mountId, absConfig, "bundle.wasm.mountId");
}

function parseWebConfig(raw: unknown, absConfig: string): DrakiWebJsonConfig | undefined {
  if (raw === undefined) return undefined;
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new StaticEvalError(`Config "${absConfig}" has invalid "web"; expected object.`);
  }
  const w = raw as Record<string, unknown>;
  const out: DrakiWebJsonConfig = {};

  if (w.mountSelector !== undefined) {
    if (typeof w.mountSelector !== "string" || w.mountSelector.trim().length === 0) {
      throw new StaticEvalError(
        `Config "${absConfig}" has invalid "web.mountSelector"; expected non-empty string.`,
      );
    }
    out.mountSelector = w.mountSelector.trim();
  }

  if (w.mountId !== undefined) {
    out.mountId = validateMountId(w.mountId, absConfig, "web.mountId");
  }

  for (const key of ["useHashRouting", "syncBrowserHistory", "syncSystemTheme"] as const) {
    const val = w[key];
    if (val !== undefined) {
      if (typeof val !== "boolean") {
        throw new StaticEvalError(
          `Config "${absConfig}" has invalid "web.${key}"; expected boolean.`,
        );
      }
      out[key] = val;
    }
  }

  return out;
}

export async function parseDrakiJson(absConfig: string): Promise<ResolvedDrakiJson> {
  let raw: string;
  try {
    raw = await readFile(absConfig, "utf8");
  } catch (err) {
    throw new StaticEvalError(
      `Failed to read config "${absConfig}": ${err instanceof Error ? err.message : String(err)}`,
    );
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch (err) {
    throw new StaticEvalError(
      `Invalid JSON in "${absConfig}": ${err instanceof Error ? err.message : String(err)}`,
    );
  }

  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new StaticEvalError(`Config "${absConfig}" must be a JSON object.`);
  }

  const obj = parsed as Record<string, unknown>;
  if (!isEngine(obj.engine)) {
    throw new StaticEvalError(
      `Config "${absConfig}" must specify "engine" as "iced", "gpui", or "web".`,
    );
  }
  const enginePackage =
    typeof obj.enginePackage === "string" && obj.enginePackage.trim().length > 0
      ? obj.enginePackage.trim()
      : undefined;

  const appDir = obj.appDir ?? "./app";
  const outDir = obj.outDir ?? "./src/generated";
  const defaultTheme = obj.defaultTheme ?? "dark";
  const fileName = obj.fileName ?? "mod.rs";
  const format = obj.format === undefined ? true : obj.format;
  const devtools = obj.devtools === undefined ? false : obj.devtools;

  if (typeof appDir !== "string" || appDir.length === 0) {
    throw new StaticEvalError(`Config "${absConfig}" has invalid "appDir".`);
  }
  if (typeof outDir !== "string" || outDir.length === 0) {
    throw new StaticEvalError(`Config "${absConfig}" has invalid "outDir".`);
  }
  if (!isThemeMode(defaultTheme)) {
    throw new StaticEvalError(
      `Config "${absConfig}" has invalid "defaultTheme"; expected "light", "dark", or "system".`,
    );
  }
  if (typeof fileName !== "string" || fileName.length === 0) {
    throw new StaticEvalError(`Config "${absConfig}" has invalid "fileName".`);
  }
  if (typeof format !== "boolean") {
    throw new StaticEvalError(`Config "${absConfig}" has invalid "format"; expected boolean.`);
  }
  if (typeof devtools !== "boolean") {
    throw new StaticEvalError(`Config "${absConfig}" has invalid "devtools"; expected boolean.`);
  }

  const window = parseWindowConfig(obj.window, absConfig);
  const web = parseWebConfig(obj.web, absConfig);
  const bundleWasmMountId = parseBundleWasmMountId(obj.bundle, absConfig);
  const mountSelector =
    web?.mountSelector ??
    (web?.mountId ? `#${web.mountId}` : undefined) ??
    (bundleWasmMountId ? `#${bundleWasmMountId}` : undefined);
  const plugins = Array.isArray(obj.plugins)
    ? obj.plugins.filter((p): p is string => typeof p === "string")
    : undefined;
  const mdx =
    obj.mdx && typeof obj.mdx === "object" && !Array.isArray(obj.mdx)
      ? (obj.mdx as DrakiMdxConfig)
      : undefined;
  const css = typeof obj.css === "string" && obj.css.trim().length > 0 ? obj.css.trim() : undefined;
  const stylePlugin =
    typeof obj.stylePlugin === "string" && obj.stylePlugin.trim().length > 0
      ? obj.stylePlugin.trim()
      : undefined;

  return {
    engine: obj.engine,
    ...(enginePackage ? { enginePackage } : {}),
    appDir,
    outDir,
    defaultTheme,
    fileName,
    format,
    devtools,
    ...(window ? { window } : {}),
    ...(web ? { web } : {}),
    ...(mountSelector ? { mountSelector } : {}),
    ...(plugins ? { plugins } : {}),
    ...(mdx ? { mdx } : {}),
    ...(css ? { css } : {}),
    ...(stylePlugin ? { stylePlugin } : {}),
  };
}

async function readPackageEntry(pkgDir: string): Promise<string | undefined> {
  const pkgJsonPath = join(pkgDir, "package.json");
  try {
    const raw = await readFile(pkgJsonPath, "utf8");
    const pkg = JSON.parse(raw) as {
      exports?: unknown;
      main?: string;
    };
    const entry = extractRootExport(pkg.exports) ?? pkg.main ?? "index.js";
    return resolve(pkgDir, entry);
  } catch {
    return undefined;
  }
}

async function resolvePackageEntryFromNodeModules(
  packageName: string,
  startDir: string,
): Promise<string | undefined> {
  let current = resolve(startDir);
  while (true) {
    const pkgDir = join(current, "node_modules", ...packageName.split("/"));
    const entry = await readPackageEntry(pkgDir);
    if (entry) return entry;

    if (packageName.startsWith("@draki/")) {
      const workspaceDir = join(
        current,
        "packages",
        packageName.slice("@draki/".length),
      );
      const workspaceEntry = await readPackageEntry(workspaceDir);
      if (workspaceEntry) return workspaceEntry;
    }

    const parent = dirname(current);
    if (parent === current) return undefined;
    current = parent;
  }
}

function extractRootExport(exportsField: unknown): string | undefined {
  if (typeof exportsField === "string") return exportsField;
  if (!exportsField || typeof exportsField !== "object") return undefined;
  const record = exportsField as Record<string, unknown>;
  const root = record["."];
  if (typeof root === "string") return root;
  if (root && typeof root === "object") {
    const cond = root as Record<string, unknown>;
    if (typeof cond.import === "string") return cond.import;
    if (typeof cond.default === "string") return cond.default;
  }
  return undefined;
}

async function importEngineModule(
  packageName: string,
  projectDir: string,
): Promise<Record<string, unknown>> {
  try {
    const req = createRequire(join(projectDir, "package.json"));
    const resolved = req.resolve(packageName);
    return (await import(pathToFileURL(resolved).href)) as Record<string, unknown>;
  } catch {
    // Fall through to manual node_modules export resolution for ESM-only packages.
  }

  const entryPath = await resolvePackageEntryFromNodeModules(packageName, projectDir);
  if (entryPath) {
    return (await import(pathToFileURL(entryPath).href)) as Record<string, unknown>;
  }

  try {
    return (await import(packageName)) as Record<string, unknown>;
  } catch (err) {
    throw new StaticEvalError(
      `Failed to import engine package "${packageName}" from "${projectDir}": ${
        err instanceof Error ? err.message : String(err)
      }`,
    );
  }
}

async function loadJsonConfig(
  absConfig: string,
  projectDir: string,
  forceDevtools: boolean,
): Promise<DrakiConfig> {
  const jsonCfg = await parseDrakiJson(absConfig);
  const devtools = forceDevtools || jsonCfg.devtools;
  const meta = ENGINE_META[jsonCfg.engine];
  const pkgName = jsonCfg.enginePackage ?? meta.packageName;
  const mod = await importEngineModule(pkgName, projectDir);
  const factory = mod[meta.factoryName] ?? mod.default;

  if (typeof factory !== "function") {
    throw new StaticEvalError(
      `Engine package "${pkgName}" does not export factory "${meta.factoryName}()".`,
    );
  }

  const target = (factory as TargetFactory)({
    outDir: jsonCfg.outDir,
    defaultTheme: jsonCfg.defaultTheme,
    fileName: jsonCfg.fileName,
    format: jsonCfg.format,
    devtools,
    ...(jsonCfg.window ? { window: jsonCfg.window } : {}),
    ...(jsonCfg.engine === "web"
      ? {
          ...(jsonCfg.mountSelector ? { mountSelector: jsonCfg.mountSelector } : {}),
          ...(jsonCfg.web?.useHashRouting !== undefined
            ? { useHashRouting: jsonCfg.web.useHashRouting }
            : {}),
          ...(jsonCfg.web?.syncBrowserHistory !== undefined
            ? { syncBrowserHistory: jsonCfg.web.syncBrowserHistory }
            : {}),
          ...(jsonCfg.web?.syncSystemTheme !== undefined
            ? { syncSystemTheme: jsonCfg.web.syncSystemTheme }
            : {}),
        }
      : {}),
  });

  return {
    appDir: jsonCfg.appDir,
    target,
    ...(devtools ? { devtools: true } : {}),
    ...(jsonCfg.plugins ? { plugins: jsonCfg.plugins } : {}),
    ...(jsonCfg.mdx ? { mdx: jsonCfg.mdx } : {}),
    ...(jsonCfg.css ? { css: jsonCfg.css } : {}),
    ...(jsonCfg.stylePlugin ? { stylePlugin: jsonCfg.stylePlugin } : {}),
  };
}

function requireFlagValue(flag: string, rest: string[], index: number): string {
  const value = rest[index + 1];
  if (!value || value.startsWith("-")) {
    throw new StaticEvalError(`Runner flag "${flag}" requires a value.`);
  }
  return value;
}

async function runBuild(rest: string[]): Promise<void> {
  let configArg = "draki.json";
  let forceDevtools = false;
  for (let i = 0; i < rest.length; i++) {
    const flag = rest[i]!;
    if (flag === "--config" || flag === "-c") {
      configArg = requireFlagValue(flag, rest, i);
      i++;
    } else if (flag === "--devtools") {
      forceDevtools = true;
    } else if (flag.startsWith("-")) {
      throw new StaticEvalError(`Unknown runner flag "${flag}".`);
    } else {
      throw new StaticEvalError(`Unexpected runner argument "${flag}".`);
    }
  }

  const absConfig = resolve(configArg);
  const projectDir = dirname(absConfig);
  let config = absConfig.endsWith(".json")
    ? await loadJsonConfig(absConfig, projectDir, forceDevtools)
    : await loadDrakiConfig(absConfig);

  if (forceDevtools && !config.devtools) {
    config = { ...config, devtools: true };
  }

  const result = await buildProject(config, projectDir);
  for (const file of result.files) {
    const rel = relative(projectDir, file.path) || file.path;
    console.log(`[draki:${result.targets.join(",")}] generated ${rel}`);
  }
}

async function runEval(rest: string[]): Promise<void> {
  let entry: string | undefined;
  let kind: "page" | "layout" = "page";
  let engine: string | undefined;
  let xml = false;

  for (let i = 0; i < rest.length; i++) {
    const flag = rest[i]!;
    if (flag === "--entry") {
      entry = requireFlagValue(flag, rest, i);
      i++;
    } else if (flag === "--kind") {
      const k = requireFlagValue(flag, rest, i);
      i++;
      if (k !== "page" && k !== "layout") {
        throw new StaticEvalError(
          `Invalid --kind "${k}"; expected "page" or "layout".`,
        );
      }
      kind = k;
    } else if (flag === "--engine") {
      engine = requireFlagValue(flag, rest, i);
      i++;
    } else if (flag === "--xml") {
      xml = true;
    } else if (flag.startsWith("-")) {
      throw new StaticEvalError(`Unknown runner flag "${flag}".`);
    } else {
      throw new StaticEvalError(`Unexpected runner argument "${flag}".`);
    }
  }

  if (!entry) {
    throw new StaticEvalError(`runner eval requires --entry <path.tsx|path.mdx>.`);
  }

  const absEntry = resolve(entry);
  const projectDir = findNearestProjectDir(absEntry);
  if (absEntry.toLowerCase().endsWith(".mdx")) {
    await tryPrepareMdxFile(absEntry, projectDir);
  } else {
    await tryPrepareMdxProject(projectDir);
  }
  await prepareStylePluginForProject(projectDir);
  await prepareCompilerPluginsForProject(projectDir, {
    ...(engine ? { engine, engines: [engine] } : {}),
  });

  clearRegisteredAssets();
  const doc = await evaluatePageFile({
    entry,
    kind,
    ...(engine ? { engine } : {}),
  });
  console.log(xml ? renderIrToXml(doc.root) : JSON.stringify(doc, null, 2));
}

export async function runRunner(argv: string[]): Promise<void> {
  const [command, ...rest] = argv;

  if (!command || command === "--help" || command === "-h") {
    console.log(
      [
        "draki runner — internal TSX build/eval runner for draki-cli",
        "",
        "Usage:",
        "  runner build --config <draki.json|draki.config.ts> [--devtools]",
        "  runner eval --entry <page.tsx> [--kind page|layout] [--xml]",
      ].join("\n"),
    );
    return;
  }

  if (command === "build") {
    await runBuild(rest);
    return;
  }

  if (command === "eval") {
    await runEval(rest);
    return;
  }

  throw new StaticEvalError(`Unknown runner command "${command}".`);
}

function isExecutedDirectly(): boolean {
  const entry = process.argv[1];
  if (!entry) return false;
  try {
    return realpathSync(entry) === realpathSync(fileURLToPath(import.meta.url));
  } catch {
    return resolve(entry) === fileURLToPath(import.meta.url);
  }
}

if (isExecutedDirectly()) {
  runRunner(process.argv.slice(2)).catch((err) => {
    if (err instanceof StaticEvalError) {
      console.error(`[StaticEvalError] ${err.message}`);
    } else {
      console.error(err);
    }
    process.exit(1);
  });
}
