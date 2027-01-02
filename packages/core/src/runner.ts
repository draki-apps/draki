#!/usr/bin/env node
import { existsSync, realpathSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join, relative, resolve } from "node:path";
import * as readline from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";
import { format as formatUtil } from "node:util";
import { buildProject, clearRegisteredAssets, loadDrakiConfig } from "./config.ts";
import { evaluatePageFile } from "./eval.ts";
import { tryPrepareMdxFile, tryPrepareMdxProject } from "./mdx_hook.ts";
import { type DrakiEngine } from "./plugin.ts";
import { prepareCompilerPluginsForProject } from "./plugin_loader.ts";
import { findNearestProjectDir, prepareStylePluginForProject } from "./style/loader.ts";
import { parseInlineAssetMaxBytes } from "./svg_pool.ts";
import {
  StaticEvalError,
  type DrakiConfig,
  type DrakiMdxConfig,
  type DrakiTarget,
  type DrakiWindowConfig,
} from "./types.ts";
import { renderIrToXml } from "./xml.ts";

type ThemeMode = "light" | "dark" | "system";

export interface DrakiJsonDevtoolsOptions {
  enabled?: boolean;
  codemap?: boolean;
  stripAbsPaths?: boolean;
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
  devtoolsOptions?: DrakiJsonDevtoolsOptions;
  window?: DrakiWindowConfig;
  plugins?: string[];
  mdx?: DrakiMdxConfig;
  css?: string;
  stylePlugin?: string;
  inlineAssetMaxBytes?: number;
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
  inlineAssetMaxBytes?: number;
}

type TargetFactory = (options: EngineTargetOptions) => DrakiTarget;

const ENGINE_META: Record<
  DrakiEngine,
  { packageName: string; factoryName: string }
> = {
  iced: { packageName: "@draki/iced-core", factoryName: "iced" },
  gpui: { packageName: "@draki/gpui-core", factoryName: "gpui" },
};

function isEngine(value: unknown): value is DrakiEngine {
  return value === "iced" || value === "gpui";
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


function parseDevtoolsConfig(
  raw: unknown,
  absConfig: string,
): { enabled: boolean; options?: DrakiJsonDevtoolsOptions } {
  if (raw === undefined) {
    return { enabled: false };
  }
  if (typeof raw === "boolean") {
    return { enabled: raw };
  }
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new StaticEvalError(
      `Config "${absConfig}" has invalid "devtools"; expected boolean or object.`,
    );
  }
  const obj = raw as Record<string, unknown>;
  const options: DrakiJsonDevtoolsOptions = {};
  for (const key of ["enabled", "codemap", "stripAbsPaths"] as const) {
    const val = obj[key];
    if (val !== undefined) {
      if (typeof val !== "boolean") {
        throw new StaticEvalError(
          `Config "${absConfig}" has invalid "devtools.${key}"; expected boolean.`,
        );
      }
      options[key] = val;
    }
  }
  const enabled = options.enabled ?? true;
  return {
    enabled,
    options: {
      enabled,
      codemap: options.codemap ?? enabled,
      stripAbsPaths: options.stripAbsPaths ?? true,
    },
  };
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
      `Config "${absConfig}" must specify "engine" as "iced" or "gpui".`,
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
  const parsedDevtools = parseDevtoolsConfig(obj.devtools, absConfig);
  const devtools = parsedDevtools.enabled;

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

  const window = parseWindowConfig(obj.window, absConfig);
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

  let inlineAssetMaxBytes: number | undefined;
  if (obj.bundle && typeof obj.bundle === "object" && !Array.isArray(obj.bundle)) {
    const rootBundle = obj.bundle as Record<string, unknown>;
    let engineBundle: Record<string, unknown> | undefined;
    if (obj.targets && typeof obj.targets === "object" && !Array.isArray(obj.targets)) {
      const engineEntry = (obj.targets as Record<string, unknown>)[obj.engine];
      if (engineEntry && typeof engineEntry === "object" && !Array.isArray(engineEntry)) {
        const ovBundle = (engineEntry as Record<string, unknown>).bundle;
        if (ovBundle && typeof ovBundle === "object" && !Array.isArray(ovBundle)) {
          engineBundle = ovBundle as Record<string, unknown>;
        }
      }
    }
    const configuredTargets =
      Array.isArray(engineBundle?.targets) && engineBundle.targets.length > 0
        ? engineBundle.targets
        : Array.isArray(rootBundle.targets) && rootBundle.targets.length > 0
          ? rootBundle.targets
          : undefined;
    const wasmOnly =
      configuredTargets !== undefined &&
      configuredTargets.every(
        (item) => typeof item === "string" && item.trim().toLowerCase() === "wasm",
      );
    if (!wasmOnly) {
      if (engineBundle && "inlineAssetMaxBytes" in engineBundle) {
        inlineAssetMaxBytes = parseInlineAssetMaxBytes(
          engineBundle.inlineAssetMaxBytes,
          `targets.${obj.engine}.bundle.inlineAssetMaxBytes`,
        );
      } else if ("inlineAssetMaxBytes" in rootBundle) {
        inlineAssetMaxBytes = parseInlineAssetMaxBytes(
          rootBundle.inlineAssetMaxBytes,
          "bundle.inlineAssetMaxBytes",
        );
      }
    }
  }

  return {
    engine: obj.engine,
    ...(enginePackage ? { enginePackage } : {}),
    appDir,
    outDir,
    defaultTheme,
    fileName,
    format,
    devtools,
    ...(parsedDevtools.options ? { devtoolsOptions: parsedDevtools.options } : {}),
    ...(window ? { window } : {}),
    ...(plugins ? { plugins } : {}),
    ...(mdx ? { mdx } : {}),
    ...(css ? { css } : {}),
    ...(stylePlugin ? { stylePlugin } : {}),
    ...(inlineAssetMaxBytes !== undefined ? { inlineAssetMaxBytes } : {}),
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
    ...(jsonCfg.inlineAssetMaxBytes !== undefined
      ? { inlineAssetMaxBytes: jsonCfg.inlineAssetMaxBytes }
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
    ...(jsonCfg.inlineAssetMaxBytes !== undefined
      ? { bundle: { inlineAssetMaxBytes: jsonCfg.inlineAssetMaxBytes } }
      : {}),
  };
}

function requireFlagValue(flag: string, rest: string[], index: number): string {
  const value = rest[index + 1];
  if (!value || value.startsWith("-")) {
    throw new StaticEvalError(`Runner flag "${flag}" requires a value.`);
  }
  return value;
}

export interface RunnerDaemonRequest {
  /** Optional correlation identifier echoed back on the NDJSON response line. */
  id?: number | string;
  /** Optional project root directory used to resolve relative `config` and `codemapOut` paths. */
  rootDir?: string;
  /** Path to `draki.json` or `draki.config.ts` (defaults to `"draki.json"` inside `rootDir` or `cwd`). */
  config?: string;
  /** Enable DevTools instrumentation and sidecar `.draki-codemap.json` emission (`--devtools`). */
  devtools?: boolean;
  /** Optional override output path for the generated `.draki-codemap.json` sidecar file. */
  codemapOut?: string;
  /** Run build in release mode (`DRAKI_RELEASE=1`). */
  release?: boolean;
}

export type RunnerDaemonResponse =
  | {
      ok: true;
      id?: number | string;
      projectDir: string;
      targets: string[];
      files: string[];
    }
  | {
      ok: false;
      id?: number | string;
      error: string;
      kind: "StaticEvalError" | "Error";
    };

export interface RunnerDaemonStreamOptions {
  input?: NodeJS.ReadableStream;
  output?: NodeJS.WritableStream;
  errorOutput?: NodeJS.WritableStream;
}

interface ExecutedBuildSummary {
  projectDir: string;
  targets: string[];
  files: string[];
}

async function withScopedBuildEnv<T>(
  options: { release: boolean | undefined; projectDir: string },
  fn: () => Promise<T>,
): Promise<T> {
  const prevRelease = process.env.DRAKI_RELEASE;
  const prevCwd = process.cwd();
  if (options.release !== undefined) {
    if (options.release) {
      process.env.DRAKI_RELEASE = "1";
    } else {
      delete process.env.DRAKI_RELEASE;
    }
  }
  if (existsSync(options.projectDir)) {
    try {
      process.chdir(options.projectDir);
    } catch {
      // Keep current working directory if chdir is unavailable.
    }
  }
  try {
    return await fn();
  } finally {
    if (options.release !== undefined) {
      if (prevRelease === undefined) {
        delete process.env.DRAKI_RELEASE;
      } else {
        process.env.DRAKI_RELEASE = prevRelease;
      }
    }
    if (process.cwd() !== prevCwd) {
      try {
        process.chdir(prevCwd);
      } catch {
        // Best-effort cwd restoration if previous directory was deleted.
      }
    }
  }
}

async function executeBuildRequest(
  req: RunnerDaemonRequest,
  logLine: (line: string) => void,
  options: { isolateReleaseDefaultFalse?: boolean } = {},
): Promise<ExecutedBuildSummary> {
  const explicitRoot = req.rootDir !== undefined ? resolve(req.rootDir) : undefined;
  const configArg = req.config ?? "draki.json";
  const absConfig = explicitRoot ? resolve(explicitRoot, configArg) : resolve(configArg);
  const projectDir = explicitRoot ?? dirname(absConfig);
  const forceDevtools = Boolean(req.devtools);
  const scopedRelease =
    options.isolateReleaseDefaultFalse ? Boolean(req.release) : req.release;

  return withScopedBuildEnv({ release: scopedRelease, projectDir }, async () => {
    let config = absConfig.endsWith(".json")
      ? await loadJsonConfig(absConfig, projectDir, forceDevtools)
      : await loadDrakiConfig(absConfig);

    if (forceDevtools && !config.devtools) {
      config = { ...config, devtools: true };
    }

    const result = await buildProject(config, projectDir, {
      ...(req.codemapOut !== undefined ? { codemapOut: req.codemapOut } : {}),
    });
    const relFiles: string[] = [];
    for (const file of result.files) {
      const rel = relative(projectDir, file.path) || file.path;
      relFiles.push(rel);
      logLine(`[draki:${result.targets.join(",")}] generated ${rel}`);
    }
    return {
      projectDir: result.projectDir,
      targets: result.targets,
      files: relFiles,
    };
  });
}

class DaemonRequestParseError extends StaticEvalError {
  readonly requestId?: number | string;

  constructor(message: string, requestId?: number | string) {
    super(message);
    this.requestId = requestId;
  }
}

function parseDaemonRequestLine(rawLine: string): RunnerDaemonRequest {
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawLine);
  } catch (err) {
    throw new DaemonRequestParseError(
      `Invalid NDJSON build request: ${err instanceof Error ? err.message : String(err)}`,
    );
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new DaemonRequestParseError("NDJSON build request must be a JSON object.");
  }

  const obj = parsed as Record<string, unknown>;
  let id: number | string | undefined;
  if (obj.id !== undefined) {
    if (
      (typeof obj.id === "number" && Number.isFinite(obj.id)) ||
      typeof obj.id === "string"
    ) {
      id = obj.id;
    } else {
      throw new DaemonRequestParseError(
        'Daemon request field "id" must be a string or finite number.',
      );
    }
  }

  for (const key of ["rootDir", "config", "codemapOut"] as const) {
    const val = obj[key];
    if (val !== undefined && (typeof val !== "string" || val.trim().length === 0)) {
      throw new DaemonRequestParseError(
        `Daemon request field "${key}" must be a non-empty string.`,
        id,
      );
    }
  }

  for (const key of ["devtools", "release"] as const) {
    const val = obj[key];
    if (val !== undefined && typeof val !== "boolean") {
      throw new DaemonRequestParseError(
        `Daemon request field "${key}" must be a boolean.`,
        id,
      );
    }
  }

  return {
    ...(id !== undefined ? { id } : {}),
    ...(typeof obj.rootDir === "string" ? { rootDir: obj.rootDir } : {}),
    ...(typeof obj.config === "string" ? { config: obj.config } : {}),
    ...(typeof obj.devtools === "boolean" ? { devtools: obj.devtools } : {}),
    ...(typeof obj.codemapOut === "string" ? { codemapOut: obj.codemapOut } : {}),
    ...(typeof obj.release === "boolean" ? { release: obj.release } : {}),
  };
}

async function writeNdjsonLine(
  stream: NodeJS.WritableStream,
  payload: RunnerDaemonResponse,
  rawWrite?: (chunk: string) => boolean,
): Promise<void> {
  const line = `${JSON.stringify(payload)}\n`;
  const wrote = rawWrite ? rawWrite(line) : stream.write(line);
  if (!wrote) {
    await new Promise<void>((resolveDrain) => stream.once("drain", resolveDrain));
  }
}

/**
 * Runs the persistent NDJSON build daemon: reads one JSON build request per line from
 * `input` (`stdin`), keeps all compile-time caches warm across rebuilds, routes diagnostic
 * logs to `errorOutput` (`stderr`), writes exactly one NDJSON response line per request to
 * `output` (`stdout`), and exits cleanly on `input` EOF.
 */
export async function runRunnerDaemon(
  options: RunnerDaemonStreamOptions = {},
): Promise<void> {
  const input = options.input ?? process.stdin;
  const output = options.output ?? process.stdout;
  const errorOutput = options.errorOutput ?? process.stderr;

  const interceptProcessStdout = output === process.stdout;
  const origStdoutWrite = process.stdout.write;
  const rawProtocolWrite = interceptProcessStdout
    ? (chunk: string) => origStdoutWrite.call(process.stdout, chunk)
    : undefined;

  const origLog = console.log;
  const origInfo = console.info;
  const origDebug = console.debug;
  const origWarn = console.warn;
  const origDir = console.dir;

  if (interceptProcessStdout) {
    process.stdout.write = ((
      chunk: Uint8Array | string,
      encodingOrCb?: BufferEncoding | ((err?: Error | null) => void),
      cb?: (err?: Error | null) => void,
    ): boolean => {
      if (typeof encodingOrCb === "function") {
        return errorOutput.write(chunk, encodingOrCb);
      }
      if (typeof chunk === "string" && encodingOrCb !== undefined) {
        return errorOutput.write(chunk, encodingOrCb, cb);
      }
      return errorOutput.write(chunk, cb);
    }) as typeof process.stdout.write;
  }

  const redirectToErrorOutput = (...args: unknown[]) => {
    errorOutput.write(`${formatUtil(...args)}\n`);
  };
  console.log = redirectToErrorOutput;
  console.info = redirectToErrorOutput;
  console.debug = redirectToErrorOutput;
  if (errorOutput !== process.stderr) {
    console.warn = redirectToErrorOutput;
  }
  console.dir = (item: unknown) => {
    errorOutput.write(`${formatUtil("%O", item)}\n`);
  };

  const rl = readline.createInterface({
    input,
    crlfDelay: Infinity,
    terminal: false,
  });

  try {
    for await (const rawLine of rl) {
      const trimmed = rawLine.trim();
      if (trimmed.length === 0) {
        continue;
      }

      let reqId: number | string | undefined;
      let response: RunnerDaemonResponse;
      try {
        const req = parseDaemonRequestLine(trimmed);
        reqId = req.id;
        const summary = await executeBuildRequest(
          req,
          (msg) => {
            errorOutput.write(`${msg}\n`);
          },
          { isolateReleaseDefaultFalse: true },
        );
        response = {
          ok: true,
          ...(reqId !== undefined ? { id: reqId } : {}),
          projectDir: summary.projectDir,
          targets: summary.targets,
          files: summary.files,
        };
      } catch (err) {
        if (reqId === undefined && err instanceof DaemonRequestParseError) {
          reqId = err.requestId;
        }
        const isStatic = err instanceof StaticEvalError;
        const message = isStatic
          ? `[StaticEvalError] ${err.message}`
          : err instanceof Error
            ? err.message
            : String(err);
        response = {
          ok: false,
          ...(reqId !== undefined ? { id: reqId } : {}),
          error: message,
          kind: isStatic ? "StaticEvalError" : "Error",
        };
      }

      await writeNdjsonLine(output, response, rawProtocolWrite);
    }
  } finally {
    rl.close();
    if (interceptProcessStdout) {
      process.stdout.write = origStdoutWrite;
    }
    console.log = origLog;
    console.info = origInfo;
    console.debug = origDebug;
    console.warn = origWarn;
    console.dir = origDir;
  }
}

async function runBuild(rest: string[]): Promise<void> {
  if (rest.length === 1 && rest[0] === "--daemon") {
    await runRunnerDaemon();
    return;
  }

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

  await executeBuildRequest(
    { config: configArg, devtools: forceDevtools },
    (msg) => console.log(msg),
  );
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

  if (
    ((command === "--daemon" || command === "daemon") && rest.length === 0) ||
    (!command && process.env.DRAKI_RUNNER_DAEMON === "1")
  ) {
    await runRunnerDaemon();
    return;
  }

  if (!command || command === "--help" || command === "-h") {
    console.log(
      [
        "draki runner — internal TSX build/eval runner for draki-cli",
        "",
        "Usage:",
        "  runner build --config <draki.json|draki.config.ts> [--devtools]",
        "  runner eval --entry <page.tsx> [--kind page|layout] [--xml]",
        "  runner --daemon   (or DRAKI_RUNNER_DAEMON=1; persistent NDJSON build loop)",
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
