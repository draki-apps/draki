import {
  StaticEvalError,
  findNearestProjectDir,
  getActiveEvalSession,
  type CompilerPlugin,
  type CompilerPluginInitOptions,
} from "@draki/core";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  statSync,
  writeFileSync,
} from "node:fs";
import {
  basename,
  dirname,
  extname,
  isAbsolute,
  join,
  relative,
  resolve,
  sep,
  win32,
} from "node:path";
import { fileURLToPath } from "node:url";
import {
  attachCatalogReloader,
  buildCatalogDefinitionFromFlat,
  codeUnitCompare,
  createKeyOriginTracker,
  emitRustCatalogBootstrap,
  flattenMessageTree,
  normalizeDirectionOverrides,
  refreshCatalogIfNeeded,
  type CatalogDefinition,
  type CatalogSourceFile,
  type DefineCatalogOptions,
  type FlattenCatalogKeys,
  type KeyOriginTracker,
  type RustBootstrapOptions,
} from "./catalog.ts";
import {
  CATALOG_FILE_EXTENSIONS,
  detectCatalogFormat,
  parseCatalogContent,
  stripUtf8Bom,
  type CatalogFormat,
  type ParsedCatalogDocument,
} from "./formats.ts";
import { extractPlaceholders } from "./icu.ts";
import { canonicalizeLocale, type TextDirection } from "./locale.ts";

/**
 * Augmentable compile-time type registry populated by generated `i18n.gen.d.ts` files.
 *
 * When augmented via `declare module "@draki/i18n" { interface DrakiI18nRegistry { locale: ...; key: ... } }`,
 * zero-generic `defineI18n()` and `useI18n()` automatically infer the project's exact locale and key unions.
 */
// eslint-disable-next-line @typescript-eslint/no-empty-object-type
export interface DrakiI18nRegistry {}

export type RegisteredLocale = DrakiI18nRegistry extends {
  readonly locale: infer L extends string;
}
  ? L
  : string;

export type RegisteredTranslationKey = DrakiI18nRegistry extends {
  readonly key: infer K extends string;
}
  ? K
  : string;

export type InferSchemaKeys<TSchema> = [TSchema] extends [never]
  ? RegisteredTranslationKey
  : [TSchema] extends [string]
    ? TSchema
    : TSchema extends Record<string, unknown>
      ? FlattenCatalogKeys<Omit<TSchema, "_version">>
      : RegisteredTranslationKey;

/** Project-level `"i18n"` configuration block supported in `draki.json` and `draki.config.ts`. */
export interface DrakiI18nProjectConfig {
  /** Directory containing external locale catalog files (`.json`, `.yml`, `.yaml`, `.toml`). Defaults to `"locales"`. */
  readonly localesDir?: string;
  /** Default/fallback BCP-47 locale tag (defaults to `"en"` when present, else first discovered locale). */
  readonly defaultLocale?: string;
  /** Alias for `defaultLocale`. */
  readonly fallbackLocale?: string;
  /** Allow non-default locales to omit keys and fall back to `defaultLocale` (default: `false`). */
  readonly allowPartialLocales?: boolean;
  /** Run compile-time cross-locale key and ICU placeholder validation (default: `true`). */
  readonly validate?: boolean;
  /** Optional BCP-47 text direction overrides (`"ltr"` | `"rtl"`). */
  readonly directionOverrides?: Readonly<Partial<Record<string, TextDirection>>>;
  /** Optional `.d.ts` output path for generated TypeScript locale & translation-key union types. */
  readonly typesOutFile?: string;
  /** Optional `.rs` output path for generated Rust `include_str!` catalog bootstrap code. */
  readonly rustOutFile?: string;
}

declare module "@draki/core" {
  interface DrakiConfig {
    /** Optional external locale catalog configuration consumed by `@draki/i18n`. */
    i18n?: DrakiI18nProjectConfig;
  }
}

export interface DefineI18nOptions<TLocale extends string = string>
  extends DefineCatalogOptions<TLocale> {
  /** Directory containing standalone locale files (`.json`, `.yml`, `.yaml`, `.toml`). Defaults to `"locales"`. */
  readonly localesDir?: string;
  /** Explicit project root directory used to read `draki.json` and resolve relative paths. */
  readonly projectDir?: string;
  /** Explicit base directory used to resolve a relative `localesDir`. */
  readonly resolveFrom?: string;
  /** Optional `.d.ts` output path to materialize typed translation key declarations. */
  readonly typesOutFile?: string;
  /** Optional `.rs` output path to materialize a Rust `include_str!` bootstrap module. */
  readonly rustOutFile?: string;
  /** Optional options forwarded when `rustOutFile` is emitted. */
  readonly rustBootstrap?: Omit<RustBootstrapOptions, "fromDir">;
}

export interface EmitI18nTypesOptions {
  /** Module specifier augmented in `declare module "..."` (default: `"@draki/i18n"`). */
  readonly moduleName?: string;
  /** Exported locale union type name (default: `"AppLocale"`). */
  readonly localeTypeName?: string;
  /** Exported translation key union type name (default: `"AppTranslationKey"`). */
  readonly keyTypeName?: string;
}

const TS_RESERVED_TYPE_IDENTIFIERS: ReadonlySet<string> = new Set([
  "any",
  "bigint",
  "boolean",
  "break",
  "case",
  "catch",
  "class",
  "const",
  "continue",
  "debugger",
  "default",
  "delete",
  "do",
  "else",
  "enum",
  "export",
  "extends",
  "false",
  "finally",
  "for",
  "function",
  "if",
  "import",
  "in",
  "instanceof",
  "interface",
  "let",
  "never",
  "new",
  "null",
  "number",
  "object",
  "return",
  "string",
  "super",
  "switch",
  "symbol",
  "this",
  "throw",
  "true",
  "try",
  "type",
  "typeof",
  "undefined",
  "unknown",
  "var",
  "void",
  "while",
  "with",
  "yield",
]);

function assertTsTypeIdentifier(name: string, label: string): string {
  if (!/^[A-Za-z_$][A-Za-z0-9_$]*$/.test(name) || TS_RESERVED_TYPE_IDENTIFIERS.has(name)) {
    throw new StaticEvalError(`Invalid TypeScript ${label} identifier "${name}".`);
  }
  return name;
}

/**
 * Escapes a string into a double-quoted TypeScript string literal safe for `.d.ts` emission,
 * escaping quotes, backslashes, ASCII/C1 controls, U+2028/U+2029 line terminators, BiDi controls,
 * and lone UTF-16 surrogates.
 */
export function escapeTsStringLiteral(str: string): string {
  let out = '"';
  for (let i = 0; i < str.length; i += 1) {
    const code = str.charCodeAt(i);
    switch (code) {
      case 0x22: // "
        out += '\\"';
        break;
      case 0x5c: // \
        out += "\\\\";
        break;
      case 0x08:
        out += "\\b";
        break;
      case 0x09:
        out += "\\t";
        break;
      case 0x0a:
        out += "\\n";
        break;
      case 0x0c:
        out += "\\f";
        break;
      case 0x0d:
        out += "\\r";
        break;
      default:
        if (
          code < 0x20 ||
          (code >= 0x7f && code <= 0x9f) ||
          code === 0x2028 ||
          code === 0x2029 ||
          (code >= 0x202a && code <= 0x202e) ||
          (code >= 0x2066 && code <= 0x2069)
        ) {
          out += `\\u${code.toString(16).padStart(4, "0")}`;
        } else if (code >= 0xd800 && code <= 0xdbff) {
          const next = i + 1 < str.length ? str.charCodeAt(i + 1) : 0;
          if (next >= 0xdc00 && next <= 0xdfff) {
            out += str[i]! + str[i + 1]!;
            i += 1;
          } else {
            out += `\\u${code.toString(16).padStart(4, "0")}`;
          }
        } else if (code >= 0xdc00 && code <= 0xdfff) {
          out += `\\u${code.toString(16).padStart(4, "0")}`;
        } else {
          out += str[i]!;
        }
        break;
    }
  }
  return `${out}"`;
}

const ACTIVE_PLUGIN_PROJECT_DIR_KEY = Symbol.for("draki.i18n.activeProjectDir");
const PROJECT_DEFAULT_CATALOG_CACHE = new Map<string, CatalogDefinition<string, string>>();

function setActivePluginProjectDir(projectDir: string | undefined): void {
  (globalThis as Record<symbol, unknown>)[ACTIVE_PLUGIN_PROJECT_DIR_KEY] = projectDir;
}

function getActivePluginProjectDir(): string | undefined {
  const val = (globalThis as Record<symbol, unknown>)[ACTIVE_PLUGIN_PROJECT_DIR_KEY];
  if (typeof val === "string" && val.length > 0 && existsSync(val)) {
    return val;
  }
  return undefined;
}

function extractCallerDirFromV8Stack(stack: string | undefined): string | undefined {
  if (!stack) return undefined;
  const lines = stack.split("\n").slice(1);
  for (const rawLine of lines) {
    const trimmed = rawLine.trim();
    if (!trimmed.startsWith("at ")) continue;
    let locPart: string;
    if (trimmed.endsWith(")")) {
      const openIdx = trimmed.indexOf(" (");
      if (openIdx === -1) continue;
      locPart = trimmed.slice(openIdx + 2, -1);
    } else {
      locPart = trimmed.replace(/^at\s+(?:async\s+)?/, "");
    }
    const match = /^(.*?)(?:\?[^:]*)?:\d+:\d+$/.exec(locPart);
    if (!match) continue;
    let filePath = match[1]!.trim();
    if (!filePath || filePath.startsWith("node:") || filePath.startsWith("internal/")) continue;
    if (filePath.startsWith("file://")) {
      try {
        filePath = fileURLToPath(filePath);
      } catch {
        continue;
      }
    }
    const norm = filePath.replace(/\\/g, "/");
    if (
      norm.includes("/packages/i18n/src/") ||
      norm.includes("/packages/i18n/dist/") ||
      norm.includes("/node_modules/@draki/i18n/") ||
      norm.includes("/packages/draki/src/") ||
      norm.includes("/packages/draki/dist/") ||
      norm.includes("/node_modules/draki/") ||
      norm.includes("/packages/core/src/") ||
      norm.includes("/packages/core/dist/") ||
      norm.includes("/node_modules/@draki/core/") ||
      norm.includes("/draki-esbuild-eval-")
    ) {
      continue;
    }
    if (!/\.(?:[cm]?[jt]sx?|mdx)$/i.test(filePath)) continue;
    if (/^[A-Za-z]:[\\/]/.test(filePath) || filePath.startsWith("\\\\")) {
      return win32.dirname(filePath);
    }
    return dirname(filePath);
  }
  return undefined;
}

function findExplicitDrakiRoot(anchorDir: string): string | undefined {
  let cur = resolve(anchorDir);
  while (true) {
    if (existsSync(join(cur, "draki.json")) || existsSync(join(cur, "draki.config.ts"))) {
      return cur;
    }
    const parent = dirname(cur);
    if (parent === cur) return undefined;
    cur = parent;
  }
}

function findProjectRootFromAnchor(anchorDir: string): string {
  return findExplicitDrakiRoot(anchorDir) ?? findNearestProjectDir(resolve(anchorDir));
}

function detectProjectContext(options?: {
  projectDir?: string;
  resolveFrom?: string;
}): { projectDir: string; callerDir?: string } {
  const callerDir = extractCallerDirFromV8Stack(new Error().stack);
  if (options?.projectDir) {
    return {
      projectDir: resolve(options.projectDir),
      ...(callerDir ? { callerDir } : {}),
    };
  }
  if (options?.resolveFrom) {
    return {
      projectDir: findProjectRootFromAnchor(options.resolveFrom),
      callerDir: resolve(options.resolveFrom),
    };
  }

  const session = getActiveEvalSession();
  const sessionBaseDir = session?.evalSourceBaseDirStack.at(-1);
  const sessionEntryDir = session?.evalEntryDirStack.at(-1);
  const pluginProjectDir = getActivePluginProjectDir();
  const callerExplicitRoot = callerDir ? findExplicitDrakiRoot(callerDir) : undefined;

  const anchor =
    sessionBaseDir ??
    sessionEntryDir ??
    callerExplicitRoot ??
    pluginProjectDir ??
    callerDir ??
    process.cwd();

  return {
    projectDir: findProjectRootFromAnchor(anchor),
    ...(callerDir ? { callerDir } : sessionEntryDir ? { callerDir: sessionEntryDir } : {}),
  };
}

function formatDisplayPath(targetPath: string, baseDir?: string): string {
  if (baseDir) {
    const rel = relative(resolve(baseDir), resolve(targetPath));
    if (rel && !rel.startsWith("..") && !isAbsolute(rel)) {
      return rel.split(sep).join("/").replace(/\\/g, "/");
    }
  }
  return basename(targetPath);
}

/**
 * Reads and validates the optional `"i18n"` configuration block from `<projectDir>/draki.json`.
 */
export function readProjectI18nConfig(projectDir: string): DrakiI18nProjectConfig | undefined {
  const drakiJsonPath = join(resolve(projectDir), "draki.json");
  if (!existsSync(drakiJsonPath)) return undefined;

  let parsed: unknown;
  try {
    parsed = JSON.parse(stripUtf8Bom(readFileSync(drakiJsonPath, "utf8")));
  } catch (err) {
    throw new StaticEvalError(
      `Failed to parse draki.json: ${err instanceof Error ? err.message : String(err)}`,
    );
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return undefined;

  const rawI18n = (parsed as Record<string, unknown>).i18n;
  if (rawI18n === undefined) return undefined;
  if (!rawI18n || typeof rawI18n !== "object" || Array.isArray(rawI18n)) {
    throw new StaticEvalError(`Invalid "i18n" field in draki.json: expected an object.`);
  }

  const obj = rawI18n as Record<string, unknown>;
  for (const strKey of [
    "localesDir",
    "defaultLocale",
    "fallbackLocale",
    "typesOutFile",
    "rustOutFile",
  ] as const) {
    const val = obj[strKey];
    if (val !== undefined && (typeof val !== "string" || val.trim().length === 0)) {
      throw new StaticEvalError(
        `Invalid "i18n.${strKey}" in draki.json: expected a non-empty string.`,
      );
    }
  }
  for (const boolKey of ["allowPartialLocales", "validate"] as const) {
    const val = obj[boolKey];
    if (val !== undefined && typeof val !== "boolean") {
      throw new StaticEvalError(`Invalid "i18n.${boolKey}" in draki.json: expected a boolean.`);
    }
  }
  if (obj.directionOverrides !== undefined) {
    if (
      !obj.directionOverrides ||
      typeof obj.directionOverrides !== "object" ||
      Array.isArray(obj.directionOverrides)
    ) {
      throw new StaticEvalError(
        `Invalid "i18n.directionOverrides" in draki.json: expected an object.`,
      );
    }
    normalizeDirectionOverrides(
      obj.directionOverrides as Readonly<Partial<Record<string, TextDirection>>>,
    );
  }

  return {
    ...(typeof obj.localesDir === "string" ? { localesDir: obj.localesDir.trim() } : {}),
    ...(typeof obj.defaultLocale === "string" ? { defaultLocale: obj.defaultLocale.trim() } : {}),
    ...(typeof obj.fallbackLocale === "string"
      ? { fallbackLocale: obj.fallbackLocale.trim() }
      : {}),
    ...(typeof obj.allowPartialLocales === "boolean"
      ? { allowPartialLocales: obj.allowPartialLocales }
      : {}),
    ...(typeof obj.validate === "boolean" ? { validate: obj.validate } : {}),
    ...(obj.directionOverrides
      ? {
          directionOverrides: obj.directionOverrides as Readonly<
            Partial<Record<string, TextDirection>>
          >,
        }
      : {}),
    ...(typeof obj.typesOutFile === "string" ? { typesOutFile: obj.typesOutFile.trim() } : {}),
    ...(typeof obj.rustOutFile === "string" ? { rustOutFile: obj.rustOutFile.trim() } : {}),
  };
}

/**
 * Parses a single standalone locale file (`.json`, `.yml`, `.yaml`, or `.toml`).
 */
export function loadCatalogFile(
  filePath: string,
  options: { format?: CatalogFormat; baseDir?: string } = {},
): ParsedCatalogDocument {
  const absPath = resolve(filePath);
  const label = formatDisplayPath(absPath, options.baseDir);
  if (!existsSync(absPath)) {
    throw new StaticEvalError(`Locale catalog file "${label}" was not found.`);
  }
  const format = options.format ?? detectCatalogFormat(absPath);
  if (!format) {
    throw new StaticEvalError(
      `Unsupported locale file extension "${extname(absPath)}" on "${label}". Supported extensions: ${CATALOG_FILE_EXTENSIONS.join(", ")}.`,
    );
  }
  const raw = readFileSync(absPath, "utf8");
  return parseCatalogContent(raw, format, label);
}

interface DiscoveredSnapshot {
  readonly catalog: CatalogDefinition<string, string>;
  readonly stamps: ReadonlyArray<readonly [string, number]>;
}

function statMtime(targetPath: string): number {
  try {
    return statSync(targetPath).mtimeMs;
  } catch {
    return -1;
  }
}

function hasAnyCatalogFile(absDir: string): boolean {
  if (!existsSync(absDir)) return false;
  let st;
  try {
    st = statSync(absDir);
  } catch {
    return false;
  }
  if (!st.isDirectory()) return false;
  for (const entry of readdirSync(absDir, { withFileTypes: true })) {
    if (entry.name.startsWith(".")) continue;
    if (entry.isFile() && detectCatalogFormat(entry.name) !== undefined) {
      return true;
    }
    if (entry.isDirectory() && hasAnyCatalogFile(join(absDir, entry.name))) {
      return true;
    }
  }
  return false;
}

function collectNamespaceFiles(
  absDir: string,
  relSegments: readonly string[],
  out: Array<{ absPath: string; format: CatalogFormat; namespace: string }>,
  stamps: Array<readonly [string, number]>,
  baseDir: string,
): void {
  stamps.push([absDir, statMtime(absDir)]);
  const entries = readdirSync(absDir, { withFileTypes: true }).sort((a, b) =>
    codeUnitCompare(a.name, b.name),
  );

  const seenNamespaceStems = new Map<string, string>();

  for (const entry of entries) {
    if (entry.name.startsWith(".")) continue;
    const fullPath = join(absDir, entry.name);
    if (entry.isDirectory()) {
      collectNamespaceFiles(fullPath, [...relSegments, entry.name], out, stamps, baseDir);
      continue;
    }
    if (!entry.isFile()) continue;
    const format = detectCatalogFormat(entry.name);
    if (!format) continue;

    const stem = basename(entry.name, extname(entry.name));
    const prevFile = seenNamespaceStems.get(stem);
    if (prevFile) {
      throw new StaticEvalError(
        `Duplicate locale namespace files "${formatDisplayPath(prevFile, baseDir)}" and "${formatDisplayPath(fullPath, baseDir)}" resolve to the same namespace "${[...relSegments, stem].join(".")}".`,
      );
    }
    seenNamespaceStems.set(stem, fullPath);

    const nsParts = stem === "index" ? [...relSegments] : [...relSegments, stem];
    out.push({
      absPath: fullPath,
      format,
      namespace: nsParts.join("."),
    });
    stamps.push([fullPath, statMtime(fullPath)]);
  }
}

function loadSnapshotFromDir(
  absLocalesDir: string,
  baseDir: string,
  options: DefineCatalogOptions<string>,
): DiscoveredSnapshot {
  const dirLabel = formatDisplayPath(absLocalesDir, baseDir);
  if (!existsSync(absLocalesDir) || !statSync(absLocalesDir).isDirectory()) {
    throw new StaticEvalError(
      `i18n locales directory "${dirLabel}" does not exist. Create "${dirLabel}/en.json" (or .yml / .toml) or set "localesDir" in defineI18n(...) / draki.json.`,
    );
  }

  const stamps: Array<readonly [string, number]> = [[absLocalesDir, statMtime(absLocalesDir)]];
  const entries = readdirSync(absLocalesDir, { withFileTypes: true }).sort((a, b) =>
    codeUnitCompare(a.name, b.name),
  );

  const discoveredLocales = new Set<string>();
  const flatByLocale: Record<string, Record<string, string>> = {};
  const trackersByLocale = new Map<string, KeyOriginTracker>();
  const fileOriginsByLocale: Record<string, Record<string, string>> = {};
  const topLevelLocaleFile = new Map<string, { path: string; stem: string }>();
  const seenLocaleDirs = new Map<string, { path: string; dirName: string }>();
  const sourceFiles: CatalogSourceFile[] = [];

  const ensureLocaleState = (
    canonical: string,
  ): {
    slot: Record<string, string>;
    tracker: KeyOriginTracker;
    fileOrigins: Record<string, string>;
  } => {
    let slot = flatByLocale[canonical];
    let tracker = trackersByLocale.get(canonical);
    let fileOrigins = fileOriginsByLocale[canonical];
    if (!slot || !tracker || !fileOrigins) {
      slot = {};
      tracker = createKeyOriginTracker();
      fileOrigins = {};
      flatByLocale[canonical] = slot;
      trackersByLocale.set(canonical, tracker);
      fileOriginsByLocale[canonical] = fileOrigins;
      discoveredLocales.add(canonical);
    }
    return { slot, tracker, fileOrigins };
  };

  const recordNewFileOrigins = (
    slot: Readonly<Record<string, string>>,
    beforeKeys: ReadonlySet<string>,
    fileOrigins: Record<string, string>,
    fileLabel: string,
  ): void => {
    for (const k of Object.keys(slot)) {
      if (!beforeKeys.has(k)) {
        fileOrigins[k] = fileLabel;
      }
    }
  };

  for (const entry of entries) {
    if (entry.name.startsWith(".")) continue;
    const fullPath = join(absLocalesDir, entry.name);

    if (entry.isFile()) {
      const format = detectCatalogFormat(entry.name);
      if (!format) continue;

      stamps.push([fullPath, statMtime(fullPath)]);
      const fileLabel = formatDisplayPath(fullPath, baseDir);
      const parsed = loadCatalogFile(fullPath, { format, baseDir });

      if (parsed.kind === "multi_v2") {
        sourceFiles.push({
          path: fullPath,
          format,
          sharedV2: true,
        });
        for (const [rawLocale, localeTree] of Object.entries(parsed.byLocale)) {
          const canonical = canonicalizeLocale(rawLocale);
          const { slot, tracker, fileOrigins } = ensureLocaleState(canonical);
          const beforeKeys = new Set(Object.keys(slot));
          flattenMessageTree(canonical, localeTree, "", slot, fileLabel, tracker);
          recordNewFileOrigins(slot, beforeKeys, fileOrigins, fileLabel);
        }
        continue;
      }

      const stem = basename(entry.name, extname(entry.name));
      const canonical = canonicalizeLocale(stem);
      const existingTop = topLevelLocaleFile.get(canonical);
      if (existingTop) {
        throw new StaticEvalError(
          `Duplicate locale catalog files "${formatDisplayPath(existingTop.path, baseDir)}" and "${fileLabel}" both canonicalize to locale "${canonical}".`,
        );
      }
      const existingDir = seenLocaleDirs.get(canonical);
      if (existingDir && existingDir.dirName !== stem) {
        throw new StaticEvalError(
          `Duplicate locale catalog sources "${formatDisplayPath(existingDir.path, baseDir)}/" and "${fileLabel}" both canonicalize to locale "${canonical}".`,
        );
      }
      topLevelLocaleFile.set(canonical, { path: fullPath, stem });

      const { slot, tracker, fileOrigins } = ensureLocaleState(canonical);
      const beforeKeys = new Set(Object.keys(slot));
      flattenMessageTree(canonical, parsed.tree, "", slot, fileLabel, tracker);
      recordNewFileOrigins(slot, beforeKeys, fileOrigins, fileLabel);
      sourceFiles.push({
        path: fullPath,
        format,
        locale: canonical,
      });
      continue;
    }

    if (entry.isDirectory()) {
      const nsFiles: Array<{ absPath: string; format: CatalogFormat; namespace: string }> = [];
      collectNamespaceFiles(fullPath, [], nsFiles, stamps, baseDir);
      if (nsFiles.length === 0) continue;

      const canonical = canonicalizeLocale(entry.name);
      const prevDir = seenLocaleDirs.get(canonical);
      if (prevDir) {
        throw new StaticEvalError(
          `Duplicate locale catalog directories "${formatDisplayPath(prevDir.path, baseDir)}" and "${formatDisplayPath(fullPath, baseDir)}" both canonicalize to locale "${canonical}".`,
        );
      }
      const existingTop = topLevelLocaleFile.get(canonical);
      if (existingTop && existingTop.stem !== entry.name) {
        throw new StaticEvalError(
          `Duplicate locale catalog sources "${formatDisplayPath(existingTop.path, baseDir)}" and "${formatDisplayPath(fullPath, baseDir)}/" both canonicalize to locale "${canonical}".`,
        );
      }
      seenLocaleDirs.set(canonical, { path: fullPath, dirName: entry.name });

      const { slot, tracker, fileOrigins } = ensureLocaleState(canonical);
      for (const nsFile of nsFiles) {
        const fileLabel = formatDisplayPath(nsFile.absPath, baseDir);
        const parsed = loadCatalogFile(nsFile.absPath, {
          format: nsFile.format,
          baseDir,
        });
        if (parsed.kind === "multi_v2") {
          throw new StaticEvalError(
            `Locale namespace file "${fileLabel}" inside "${entry.name}/" must not use multi-locale "_version: 2".`,
          );
        }
        const beforeKeys = new Set(Object.keys(slot));
        flattenMessageTree(canonical, parsed.tree, nsFile.namespace, slot, fileLabel, tracker);
        recordNewFileOrigins(slot, beforeKeys, fileOrigins, fileLabel);
        sourceFiles.push({
          path: nsFile.absPath,
          format: nsFile.format,
          locale: canonical,
          ...(nsFile.namespace ? { namespace: nsFile.namespace } : {}),
        });
      }
    }
  }

  if (discoveredLocales.size === 0) {
    if (sourceFiles.length > 0) {
      throw new StaticEvalError(
        `Locale catalog files in "${dirLabel}" did not define any locales.`,
      );
    }
    throw new StaticEvalError(
      `No locale catalog files (${CATALOG_FILE_EXTENSIONS.join(", ")}) were found in "${dirLabel}".`,
    );
  }

  const sortedLocales = [...discoveredLocales].sort(codeUnitCompare);
  sourceFiles.sort((a, b) =>
    codeUnitCompare(formatDisplayPath(a.path, baseDir), formatDisplayPath(b.path, baseDir)),
  );

  const frozenFileOrigins: Record<string, Readonly<Record<string, string>>> = {};
  for (const loc of sortedLocales) {
    frozenFileOrigins[loc] = Object.freeze({ ...(fileOriginsByLocale[loc] ?? {}) });
  }

  const catalog = buildCatalogDefinitionFromFlat({
    locales: sortedLocales,
    flatByLocale,
    options,
    localesDir: absLocalesDir,
    sourceFiles,
    fileOriginsByLocale: Object.freeze(frozenFileOrigins),
  });

  return { catalog, stamps };
}

function writeFileIfChanged(absPath: string, content: string): boolean {
  if (existsSync(absPath)) {
    try {
      if (readFileSync(absPath, "utf8") === content) {
        return false;
      }
    } catch {
      // Proceed to write.
    }
  }
  mkdirSync(dirname(absPath), { recursive: true });
  writeFileSync(absPath, content, "utf8");
  return true;
}

/**
 * Emits a deterministic TypeScript declaration file (`.d.ts`) providing compile-time autocomplete
 * and typechecking for all discovered external locale tags, dot-flattened translation keys, and
 * placeholder names (zero diff churn across OSes).
 */
export function emitI18nTypes<TLocale extends string, TKey extends string>(
  rawCatalog: CatalogDefinition<TLocale, TKey>,
  options: EmitI18nTypesOptions = {},
): string {
  const catalog = refreshCatalogIfNeeded(rawCatalog);
  const moduleName = options.moduleName ?? "@draki/i18n";
  if (moduleName.trim().length === 0) {
    throw new StaticEvalError(`emitI18nTypes({ moduleName }) requires a non-empty module specifier.`);
  }
  const localeTypeName = assertTsTypeIdentifier(
    options.localeTypeName ?? "AppLocale",
    "localeTypeName",
  );
  const keyTypeName = assertTsTypeIdentifier(
    options.keyTypeName ?? "AppTranslationKey",
    "keyTypeName",
  );

  const sortedLocales = [...catalog.locales].sort(codeUnitCompare);
  const sortedKeys = [...catalog.keys].sort(codeUnitCompare);

  const localeUnion =
    sortedLocales.length > 0
      ? sortedLocales.map((l) => escapeTsStringLiteral(l)).join(" | ")
      : "never";

  const keyLines =
    sortedKeys.length > 0
      ? sortedKeys.map((k) => `  | ${escapeTsStringLiteral(k)}`).join("\n")
      : "  | never";

  const probeLocales = [
    catalog.defaultLocale,
    ...sortedLocales.filter((loc) => loc !== catalog.defaultLocale),
  ];

  const paramEntries: string[] = [];
  for (const key of sortedKeys) {
    const mergedVars = new Set<string>();
    for (const loc of probeLocales) {
      const tpl = (
        catalog.messages[loc as TLocale] as Readonly<Record<string, string>> | undefined
      )?.[key];
      if (tpl !== undefined) {
        for (const v of extractPlaceholders(tpl)) {
          mergedVars.add(v);
        }
      }
    }
    const vars = [...mergedVars].sort(codeUnitCompare);
    if (vars.length > 0) {
      const fields = vars
        .map((v) => `readonly ${escapeTsStringLiteral(v)}: I18nParamValue`)
        .join("; ");
      paramEntries.push(`  readonly ${escapeTsStringLiteral(key)}: { ${fields} };`);
    }
  }

  const escapedModule = escapeTsStringLiteral(moduleName);
  const lines = [
    "// @generated by @draki/i18n from external locale files — DO NOT EDIT.",
    `import type { I18nParamValue } from ${escapedModule};`,
    "",
    `export type ${localeTypeName} = ${localeUnion};`,
    "",
    `export type ${keyTypeName} =`,
    `${keyLines};`,
    "",
    "export interface AppTranslationParams {",
    ...paramEntries,
    "}",
    "",
    `declare module ${escapedModule} {`,
    "  interface DrakiI18nRegistry {",
    `    readonly locale: ${localeTypeName};`,
    `    readonly key: ${keyTypeName};`,
    "  }",
    "}",
    "",
  ];

  return lines.join("\n");
}

/**
 * Writes the generated TypeScript `.d.ts` declarations for `catalog` to `outFile` if changed.
 */
export function writeI18nTypes<TLocale extends string, TKey extends string>(
  catalog: CatalogDefinition<TLocale, TKey>,
  outFile: string,
  options: EmitI18nTypesOptions = {},
): string {
  const absOut = resolve(outFile);
  const content = emitI18nTypes(catalog, options);
  writeFileIfChanged(absOut, content);
  return absOut;
}

/**
 * Writes a Rust `draki_plugin_i18n` bootstrap module embedding `catalog`'s external locale files
 * via `include_str!(...)` (when `catalog.sourceFiles` is available) to `outFile` if changed.
 */
export function writeRustCatalogBootstrap<TLocale extends string, TKey extends string>(
  catalog: CatalogDefinition<TLocale, TKey>,
  outFile: string,
  options: Omit<RustBootstrapOptions, "fromDir"> = {},
): string {
  const absOut = resolve(outFile);
  const content = emitRustCatalogBootstrap(catalog, {
    ...options,
    fromDir: dirname(absOut),
  });
  writeFileIfChanged(absOut, content);
  return absOut;
}

/**
 * Loads and validates external locale catalog files (`.json`, `.yml`, `.yaml`, `.toml`)
 * from `localesDir` with warm-daemon live mtime reloading.
 */
export function loadLocalesDir<
  TSchema = never,
  TLocale extends string = RegisteredLocale,
>(
  localesDir: string,
  options: Omit<DefineI18nOptions<TLocale>, "localesDir"> = {},
): CatalogDefinition<TLocale, InferSchemaKeys<TSchema>> {
  return defineI18n<TSchema, TLocale>({
    ...options,
    localesDir,
  });
}

/**
 * First-class external locale catalog loader for Draki TSX applications.
 *
 * Automatically discovers standalone locale files (`locales/en.json`, `locales/zh-CN.json`,
 * `locales/*.yml`, `locales/*.toml`, and namespaced `locales/<locale>/<ns>.*` subdirectories),
 * merges project defaults from `draki.json`'s `"i18n"` section, validates missing keys and ICU
 * placeholder parity across all locales at compile time, and refreshes automatically in `draki dev`.
 */
export function defineI18n<
  TSchema = never,
  TLocale extends string = RegisteredLocale,
>(
  options: DefineI18nOptions<TLocale> = {},
): CatalogDefinition<TLocale, InferSchemaKeys<TSchema>> {
  const { projectDir, callerDir } = detectProjectContext({
    ...(options.projectDir !== undefined ? { projectDir: options.projectDir } : {}),
    ...(options.resolveFrom !== undefined ? { resolveFrom: options.resolveFrom } : {}),
  });
  const projectCfg = readProjectI18nConfig(projectDir);

  const rawLocalesDir = options.localesDir ?? projectCfg?.localesDir ?? "locales";
  let absLocalesDir: string;
  if (isAbsolute(rawLocalesDir)) {
    absLocalesDir = resolve(rawLocalesDir);
  } else if (options.resolveFrom) {
    absLocalesDir = resolve(options.resolveFrom, rawLocalesDir);
  } else {
    const fromProject = resolve(projectDir, rawLocalesDir);
    if (existsSync(fromProject)) {
      absLocalesDir = fromProject;
    } else if (callerDir && existsSync(resolve(callerDir, rawLocalesDir))) {
      absLocalesDir = resolve(callerDir, rawLocalesDir);
    } else {
      absLocalesDir = fromProject;
    }
  }

  const validateOption = options.validate ?? projectCfg?.validate ?? true;
  const allowPartialOption =
    options.allowPartialLocales ?? projectCfg?.allowPartialLocales ?? false;
  const defaultLocaleOption =
    options.defaultLocale ??
    options.fallbackLocale ??
    (projectCfg?.defaultLocale as TLocale | undefined) ??
    (projectCfg?.fallbackLocale as TLocale | undefined);
  const directionOverridesOption =
    options.directionOverrides !== undefined || projectCfg?.directionOverrides !== undefined
      ? {
          ...normalizeDirectionOverrides(projectCfg?.directionOverrides),
          ...normalizeDirectionOverrides(options.directionOverrides),
        }
      : undefined;

  const catalogOptions: DefineCatalogOptions<string> = {
    ...(defaultLocaleOption !== undefined ? { defaultLocale: defaultLocaleOption } : {}),
    validate: validateOption,
    allowPartialLocales: allowPartialOption,
    ...(directionOverridesOption !== undefined
      ? { directionOverrides: directionOverridesOption }
      : {}),
  };

  const typesOutRel = options.typesOutFile ?? projectCfg?.typesOutFile;
  const rustOutRel = options.rustOutFile ?? projectCfg?.rustOutFile;
  const absTypesOut = typesOutRel ? resolve(projectDir, typesOutRel) : undefined;
  const absRustOut = rustOutRel ? resolve(projectDir, rustOutRel) : undefined;

  const materializeOutputs = (cat: CatalogDefinition<string, string>): void => {
    if (absTypesOut) {
      writeI18nTypes(cat, absTypesOut);
    }
    if (absRustOut) {
      writeRustCatalogBootstrap(cat, absRustOut, options.rustBootstrap);
    }
  };

  let currentSnapshot = loadSnapshotFromDir(absLocalesDir, projectDir, catalogOptions);
  materializeOutputs(currentSnapshot.catalog);

  type TypedCatalog = CatalogDefinition<TLocale, InferSchemaKeys<TSchema>>;
  let wrapped!: TypedCatalog;

  const reloader = {
    reloadIfStale(): TypedCatalog {
      const stillFresh = currentSnapshot.stamps.every(
        ([trackedPath, mtime]) => statMtime(trackedPath) === mtime,
      );
      if (stillFresh) {
        return wrapped;
      }
      currentSnapshot = loadSnapshotFromDir(absLocalesDir, projectDir, catalogOptions);
      materializeOutputs(currentSnapshot.catalog);
      wrapped = attachCatalogReloader(
        currentSnapshot.catalog as unknown as TypedCatalog,
        reloader,
      );
      return wrapped;
    },
  };

  wrapped = attachCatalogReloader(
    currentSnapshot.catalog as unknown as TypedCatalog,
    reloader,
  );
  return wrapped;
}

/**
 * Resolves (and caches with warm-daemon mtime invalidation) the default project external catalog
 * for convention-based zero-argument `useI18n()` calls.
 */
export function resolveProjectDefaultCatalog(): CatalogDefinition<
  RegisteredLocale,
  RegisteredTranslationKey
> {
  const { projectDir } = detectProjectContext();
  const cached = PROJECT_DEFAULT_CATALOG_CACHE.get(projectDir);
  if (cached) {
    const refreshed = refreshCatalogIfNeeded(cached);
    PROJECT_DEFAULT_CATALOG_CACHE.set(projectDir, refreshed);
    return refreshed as CatalogDefinition<RegisteredLocale, RegisteredTranslationKey>;
  }
  const loaded = defineI18n({ projectDir });
  PROJECT_DEFAULT_CATALOG_CACHE.set(
    projectDir,
    loaded as unknown as CatalogDefinition<string, string>,
  );
  return loaded;
}

/**
 * Draki compiler plugin entry point (`packages/i18n/package.json` `"draki": { "compilerPlugin": true }`).
 *
 * Automatically validates external `locales/` catalogs and materializes any configured
 * `typesOutFile` / `rustOutFile` artifacts when `draki build`, `draki dev`, or `draki eval` runs.
 */
export function createCompilerPlugin(
  initOptions?: CompilerPluginInitOptions,
): CompilerPlugin {
  const projectDir = initOptions?.projectDir ? resolve(initOptions.projectDir) : undefined;
  if (projectDir) {
    setActivePluginProjectDir(projectDir);
    const projectCfg = readProjectI18nConfig(projectDir);
    const candidateLocalesDir = resolve(projectDir, projectCfg?.localesDir ?? "locales");
    const hasExplicitConfig = projectCfg !== undefined;
    const hasConventionDir = hasAnyCatalogFile(candidateLocalesDir);

    if (hasExplicitConfig || hasConventionDir) {
      const cat = defineI18n({ projectDir });
      PROJECT_DEFAULT_CATALOG_CACHE.set(
        projectDir,
        cat as unknown as CatalogDefinition<string, string>,
      );
    }
  }

  return {
    name: "@draki/i18n",
    supportedEngines: ["iced", "gpui"],
  };
}
