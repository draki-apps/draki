import {
  escapeRustString as escapeRustStringLiteral,
  RUST_2024_KEYWORDS,
  StaticEvalError,
} from "@draki/core";
import { relative, resolve, sep } from "node:path";
import type { CatalogFormat } from "./formats.ts";
import { extractPlaceholders } from "./icu.ts";
import {
  buildFallbackChain,
  canonicalizeLocale,
  getDefaultDirection,
  type TextDirection,
} from "./locale.ts";

export { escapeRustStringLiteral };

export interface MessageTree {
  readonly [key: string]: string | MessageTree;
}

export type CatalogMapInput = Readonly<Record<string, MessageTree>>;

type JoinKey<K extends string, P extends string> = `${K}.${P}`;

export type FlattenCatalogKeys<T> = {
  [K in keyof T & string]: T[K] extends string
    ? K
    : T[K] extends Record<string, unknown>
      ? JoinKey<K, FlattenCatalogKeys<T[K]>>
      : never;
}[keyof T & string];

export type CatalogLocale<TCatalogs extends CatalogMapInput> = keyof TCatalogs & string;
export type CatalogKeys<TCatalogs extends CatalogMapInput> = FlattenCatalogKeys<
  TCatalogs[CatalogLocale<TCatalogs>]
>;

export interface DefineCatalogOptions<TLocale extends string = string> {
  readonly defaultLocale?: TLocale;
  readonly fallbackLocale?: TLocale;
  readonly validate?: boolean;
  readonly allowPartialLocales?: boolean;
  readonly directionOverrides?: Readonly<Partial<Record<string, TextDirection>>>;
}

export interface CatalogSourceFile {
  /** Absolute filesystem path of the external locale file. */
  readonly path: string;
  /** Detected file format (`"json"`, `"yaml"`, or `"toml"`). */
  readonly format: CatalogFormat;
  /** Canonical BCP-47 locale tag (`undefined` only for `rust-i18n` `_version: 2` shared files). */
  readonly locale?: string;
  /** Dot-separated namespace prefix derived from `<localesDir>/<locale>/<namespace>.ext`. */
  readonly namespace?: string;
  /** True when this file is a `rust-i18n` `_version: 2` multi-locale shared catalog. */
  readonly sharedV2?: boolean;
}

export interface CatalogDefinition<
  TLocale extends string = string,
  TKey extends string = string,
> {
  readonly locales: readonly TLocale[];
  readonly defaultLocale: TLocale;
  readonly keys: readonly TKey[];
  readonly messages: Readonly<Record<TLocale, Readonly<Record<TKey, string>>>>;
  readonly directionOverrides: Readonly<Record<string, TextDirection>>;
  /** Resolved `locales/` directory when backed by external locale files. */
  readonly localesDir?: string;
  /** Discovered external locale files backing this catalog, in deterministic load order. */
  readonly sourceFiles?: readonly CatalogSourceFile[];
}

export interface PlaceholderMismatch {
  readonly key: string;
  readonly expectedLocale: string;
  readonly expected: readonly string[];
  readonly actualLocale: string;
  readonly actual: readonly string[];
}

export interface CatalogDiagnostics {
  readonly locales: readonly string[];
  readonly defaultLocale: string;
  readonly keys: readonly string[];
  /** Missing keys per locale relative to the full catalog key set. */
  readonly missingKeys: Readonly<Record<string, readonly string[]>>;
  /** Keys defined in a non-default locale that do not exist in `defaultLocale`. */
  readonly extraKeys: Readonly<Record<string, readonly string[]>>;
  /** Cross-locale ICU placeholder mismatches. */
  readonly placeholderMismatches: readonly PlaceholderMismatch[];
}

export interface RustBootstrapOptions {
  readonly registerFnName?: string;
  readonly pluginFnName?: string;
  /**
   * How locale catalogs are embedded into the generated Rust bootstrap module:
   * - `"include_str"`: emits `include_str!(...)` pointing directly to external locale files
   *   when `catalog.sourceFiles` and `fromDir` are available.
   * - `"inline-json"`: embeds pre-flattened JSON literals directly.
   * Defaults to `"include_str"` when `fromDir` is provided on a file-backed catalog, else `"inline-json"`.
   */
  readonly embedMode?: "inline-json" | "include_str";
  /** Directory where the generated `.rs` file will live (used to compute relative `include_str!` paths). */
  readonly fromDir?: string;
}

export interface CatalogReloader<
  TLocale extends string = string,
  TKey extends string = string,
> {
  reloadIfStale(): CatalogDefinition<TLocale, TKey>;
}

const DRAKI_CATALOG_RELOADER_SYMBOL = Symbol.for("draki.i18n.catalogReloader");
const WARNED_INLINE_CALLSITES = new Set<string>();

export function attachCatalogReloader<TLocale extends string, TKey extends string>(
  catalog: CatalogDefinition<TLocale, TKey>,
  reloader: CatalogReloader<TLocale, TKey>,
): CatalogDefinition<TLocale, TKey> {
  const target: Record<PropertyKey, unknown> = {
    ...catalog,
    [DRAKI_CATALOG_RELOADER_SYMBOL]: reloader,
  };
  Object.defineProperty(target, DRAKI_CATALOG_RELOADER_SYMBOL, {
    value: reloader,
    enumerable: false,
    configurable: false,
    writable: false,
  });
  return Object.freeze(target) as unknown as CatalogDefinition<TLocale, TKey>;
}

/**
 * Returns the up-to-date [`CatalogDefinition`], transparently reloading external `locales/`
 * files if any tracked file or directory mtime changed inside a warm daemon (`draki dev`).
 */
export function refreshCatalogIfNeeded<TLocale extends string, TKey extends string>(
  catalog: CatalogDefinition<TLocale, TKey>,
): CatalogDefinition<TLocale, TKey> {
  const reloader = (catalog as unknown as Record<symbol, CatalogReloader<TLocale, TKey> | undefined>)[
    DRAKI_CATALOG_RELOADER_SYMBOL
  ];
  return reloader ? reloader.reloadIfStale() : catalog;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function validateKeySegment(segment: string, locale: string, sourceLabel?: string): void {
  if (
    segment.trim().length === 0 ||
    segment !== segment.trim() ||
    /[\x00-\x1f\x7f-\x9f]/.test(segment) ||
    segment.startsWith(".") ||
    segment.endsWith(".") ||
    segment.includes("..")
  ) {
    const where = sourceLabel ? ` (${sourceLabel})` : "";
    throw new StaticEvalError(
      `Invalid message key segment "${segment}" in locale "${locale}"${where}.`,
    );
  }
}

export function flattenMessageTree(
  locale: string,
  tree: unknown,
  prefix: string,
  out: Record<string, string>,
  sourceLabel?: string,
): void {
  if (!isPlainObject(tree)) {
    const where = sourceLabel ? ` (${sourceLabel})` : "";
    throw new StaticEvalError(
      `Catalog for locale "${locale}"${prefix ? ` at "${prefix}"` : ""}${where} must be a plain object of strings or nested objects.`,
    );
  }

  for (const [segment, value] of Object.entries(tree)) {
    if (segment.includes(".")) {
      const parts = segment.split(".");
      if (parts.some((p) => p.length === 0)) {
        validateKeySegment(segment, locale, sourceLabel);
      }
      for (const part of parts) {
        validateKeySegment(part, locale, sourceLabel);
      }
    } else {
      validateKeySegment(segment, locale, sourceLabel);
    }

    const fullKey = prefix.length > 0 ? `${prefix}.${segment}` : segment;
    if (typeof value === "string") {
      if (Object.prototype.hasOwnProperty.call(out, fullKey)) {
        const where = sourceLabel ? ` (${sourceLabel})` : "";
        throw new StaticEvalError(
          `Duplicate flattened i18n key "${fullKey}" in locale "${locale}"${where}.`,
        );
      }
      out[fullKey] = value;
    } else if (isPlainObject(value)) {
      flattenMessageTree(locale, value, fullKey, out, sourceLabel);
    } else {
      const where = sourceLabel ? ` (${sourceLabel})` : "";
      throw new StaticEvalError(
        `Invalid message value for key "${fullKey}" in locale "${locale}"${where}: expected string or nested object.`,
      );
    }
  }
}

export function normalizeDirectionOverrides(
  overrides: Readonly<Partial<Record<string, TextDirection>>> | undefined,
): Record<string, TextDirection> {
  const normalized: Record<string, TextDirection> = {};
  if (!overrides) return normalized;
  for (const [rawLocale, dir] of Object.entries(overrides)) {
    if (dir === undefined) continue;
    if (dir !== "ltr" && dir !== "rtl") {
      throw new StaticEvalError(
        `Invalid direction override "${String(dir)}" for locale "${rawLocale}": expected "ltr" or "rtl".`,
      );
    }
    normalized[canonicalizeLocale(rawLocale)] = dir;
  }
  return normalized;
}

function extractFlatCatalogs(
  catalogs: CatalogMapInput,
): { locales: string[]; flatByLocale: Record<string, Record<string, string>> } {
  if (!isPlainObject(catalogs)) {
    throw new StaticEvalError(`i18n catalogs must be a non-empty locale-to-messages object.`);
  }
  const rawLocales = Object.keys(catalogs);
  if (rawLocales.length === 0) {
    throw new StaticEvalError(`i18n catalogs must define at least one locale.`);
  }

  const locales: string[] = [];
  const seenCanonical = new Set<string>();
  const flatByLocale: Record<string, Record<string, string>> = {};

  for (const rawLocale of rawLocales) {
    const canonical = canonicalizeLocale(rawLocale);
    if (seenCanonical.has(canonical)) {
      throw new StaticEvalError(
        `Duplicate locale "${rawLocale}" canonicalizes to "${canonical}", which is already defined.`,
      );
    }
    seenCanonical.add(canonical);
    locales.push(canonical);

    const flat: Record<string, string> = {};
    flattenMessageTree(canonical, catalogs[rawLocale], "", flat);
    flatByLocale[canonical] = flat;
  }

  return { locales, flatByLocale };
}

export function isCatalogDefinition(
  value: unknown,
): value is CatalogDefinition<string, string> {
  return (
    isPlainObject(value) &&
    Array.isArray(value.locales) &&
    isPlainObject(value.messages) &&
    typeof value.defaultLocale === "string"
  );
}

/**
 * Inspects catalogs and returns structured missing-key, extra-key, and placeholder-mismatch
 * diagnostics (while still throwing [`StaticEvalError`] on malformed locale tags or invalid ICU syntax).
 */
export function diagnoseCatalogs<TCatalogs extends CatalogMapInput>(
  catalogs: TCatalogs | CatalogDefinition<string, string>,
  options: DefineCatalogOptions<string> = {},
): CatalogDiagnostics {
  const refreshed = isCatalogDefinition(catalogs) ? refreshCatalogIfNeeded(catalogs) : catalogs;
  const isDefinition = isCatalogDefinition(refreshed);

  const { locales, flatByLocale } = isDefinition
    ? extractFlatCatalogs(refreshed.messages)
    : extractFlatCatalogs(refreshed);

  const requestedDefault =
    options.defaultLocale ??
    options.fallbackLocale ??
    (isDefinition ? refreshed.defaultLocale : locales[0]!);
  const canonicalDefault = canonicalizeLocale(requestedDefault);
  if (!locales.includes(canonicalDefault)) {
    throw new StaticEvalError(
      `Default locale "${requestedDefault}" (canonical "${canonicalDefault}") is not defined in catalogs [${locales.join(", ")}].`,
    );
  }

  normalizeDirectionOverrides(options.directionOverrides);

  const allKeys = new Set<string>();
  const placeholdersByLocale: Record<string, Record<string, Set<string>>> = {};

  for (const locale of locales) {
    const entries = flatByLocale[locale]!;
    const perKey: Record<string, Set<string>> = {};
    for (const [key, template] of Object.entries(entries)) {
      allKeys.add(key);
      perKey[key] = extractPlaceholders(template);
    }
    placeholdersByLocale[locale] = perKey;
  }

  const sortedKeys = [...allKeys].sort();
  const defaultEntries = flatByLocale[canonicalDefault]!;

  const missingKeys: Record<string, readonly string[]> = {};
  const extraKeys: Record<string, readonly string[]> = {};
  for (const locale of locales) {
    const entries = flatByLocale[locale]!;
    const missing = sortedKeys.filter((k) => !Object.prototype.hasOwnProperty.call(entries, k));
    if (missing.length > 0) {
      missingKeys[locale] = Object.freeze(missing);
    }
    if (locale !== canonicalDefault) {
      const extras = Object.keys(entries)
        .filter((k) => !Object.prototype.hasOwnProperty.call(defaultEntries, k))
        .sort();
      if (extras.length > 0) {
        extraKeys[locale] = Object.freeze(extras);
      }
    }
  }

  const orderedLocales = [
    canonicalDefault,
    ...locales.filter((loc) => loc !== canonicalDefault),
  ];
  const placeholderMismatches: PlaceholderMismatch[] = [];

  for (const key of sortedKeys) {
    let refLocale: string | undefined;
    let refPlaceholders: string[] | undefined;

    for (const locale of orderedLocales) {
      const vars = placeholdersByLocale[locale]?.[key];
      if (!vars) continue;
      const sortedVars = [...vars].sort();
      if (refLocale === undefined || refPlaceholders === undefined) {
        refLocale = locale;
        refPlaceholders = sortedVars;
        continue;
      }
      if (
        sortedVars.length !== refPlaceholders.length ||
        sortedVars.some((v, idx) => v !== refPlaceholders![idx])
      ) {
        placeholderMismatches.push(
          Object.freeze({
            key,
            expectedLocale: refLocale,
            expected: Object.freeze([...refPlaceholders]),
            actualLocale: locale,
            actual: Object.freeze(sortedVars),
          }),
        );
      }
    }
  }

  return Object.freeze({
    locales: Object.freeze([...locales]),
    defaultLocale: canonicalDefault,
    keys: Object.freeze(sortedKeys),
    missingKeys: Object.freeze(missingKeys),
    extraKeys: Object.freeze(extraKeys),
    placeholderMismatches: Object.freeze(placeholderMismatches),
  });
}

/**
 * Validates raw or defined catalogs at compile time, throwing [`StaticEvalError`] on:
 * - invalid or duplicate BCP-47 locale tags
 * - invalid ICU template syntax
 * - missing keys across locales (unless `allowPartialLocales: true`)
 * - placeholder mismatches across locales for the same translation key
 */
export function validateCatalogs<TCatalogs extends CatalogMapInput>(
  catalogs: TCatalogs | CatalogDefinition<string, string>,
  options: DefineCatalogOptions<string> = {},
): void {
  const diag = diagnoseCatalogs(catalogs, options);

  if (!options.allowPartialLocales) {
    for (const locale of diag.locales) {
      const missing = diag.missingKeys[locale];
      if (missing && missing.length > 0) {
        throw new StaticEvalError(
          `Locale "${locale}" is missing required translation key(s): ${missing.join(", ")}.`,
        );
      }
    }
  }

  if (diag.placeholderMismatches.length > 0) {
    const first = diag.placeholderMismatches[0]!;
    throw new StaticEvalError(
      `Placeholder mismatch for key "${first.key}": locale "${first.expectedLocale}" expects {${first.expected.join(", ")}} but locale "${first.actualLocale}" uses {${first.actual.join(", ")}}.`,
    );
  }
}

export function buildCatalogDefinitionFromFlat<
  TLocale extends string = string,
  TKey extends string = string,
>(params: {
  locales: readonly string[];
  flatByLocale: Readonly<Record<string, Readonly<Record<string, string>>>>;
  options?: DefineCatalogOptions<string>;
  localesDir?: string;
  sourceFiles?: readonly CatalogSourceFile[];
}): CatalogDefinition<TLocale, TKey> {
  const { locales, flatByLocale, options = {}, localesDir, sourceFiles } = params;
  if (locales.length === 0) {
    throw new StaticEvalError(`i18n catalogs must define at least one locale.`);
  }

  const requestedDefault =
    options.defaultLocale ??
    options.fallbackLocale ??
    (locales.includes("en") ? "en" : locales[0]!);
  const canonicalDefault = canonicalizeLocale(requestedDefault);
  const directionOverrides = normalizeDirectionOverrides(options.directionOverrides);

  const keySet = new Set<string>();
  const frozenMessages: Record<string, Readonly<Record<string, string>>> = {};
  for (const locale of locales) {
    const entries = flatByLocale[locale] ?? {};
    for (const k of Object.keys(entries)) keySet.add(k);
    frozenMessages[locale] = Object.freeze({ ...entries });
  }

  const definition: CatalogDefinition<TLocale, TKey> = Object.freeze({
    locales: Object.freeze([...locales]) as readonly TLocale[],
    defaultLocale: canonicalDefault as TLocale,
    keys: Object.freeze([...keySet].sort()) as readonly TKey[],
    messages: Object.freeze(frozenMessages) as Readonly<
      Record<TLocale, Readonly<Record<TKey, string>>>
    >,
    directionOverrides: Object.freeze(directionOverrides),
    ...(localesDir !== undefined ? { localesDir } : {}),
    ...(sourceFiles !== undefined
      ? { sourceFiles: Object.freeze(sourceFiles.map((f) => Object.freeze({ ...f }))) }
      : {}),
  });

  if (options.validate !== false) {
    validateCatalogs(definition, {
      ...options,
      defaultLocale: canonicalDefault,
    });
  } else if (!locales.includes(canonicalDefault)) {
    throw new StaticEvalError(
      `Default locale "${requestedDefault}" (canonical "${canonicalDefault}") is not defined in catalogs [${locales.join(", ")}].`,
    );
  }

  return definition;
}

/**
 * Defines an inline in-memory multi-locale catalog with TypeScript key inference.
 *
 * @deprecated Prefer external locale catalog files (`locales/en.json`, `locales/zh-CN.json`,
 * `locales/*.yml`, or `locales/*.toml`) loaded via `defineI18n({ localesDir: "locales", defaultLocale: "en" })`
 * so translations live cleanly in standalone locale files rather than `.ts`/`.tsx` source code.
 */
export function defineCatalog<const TCatalogs extends CatalogMapInput>(
  catalogs: TCatalogs,
  options: DefineCatalogOptions<CatalogLocale<TCatalogs>> = {},
): CatalogDefinition<CatalogLocale<TCatalogs>, CatalogKeys<TCatalogs>> {
  if (process.env.DRAKI_WARN_INLINE_I18N === "1") {
    const site = new Error().stack?.split("\n")[2]?.trim() ?? "defineCatalog";
    if (!WARNED_INLINE_CALLSITES.has(site)) {
      WARNED_INLINE_CALLSITES.add(site);
      console.warn(
        `[@draki/i18n] Deprecated inline defineCatalog(...) usage (${site}). Move locale strings into standalone files under locales/ and use defineI18n({ localesDir: "locales", defaultLocale: "en" }).`,
      );
    }
  }

  const { locales, flatByLocale } = extractFlatCatalogs(catalogs);
  const requestedDefault = options.defaultLocale ?? options.fallbackLocale ?? locales[0]!;
  return buildCatalogDefinitionFromFlat<CatalogLocale<TCatalogs>, CatalogKeys<TCatalogs>>({
    locales,
    flatByLocale,
    options: {
      ...options,
      defaultLocale: requestedDefault,
    },
  });
}

function assertRustIdent(name: string, label: string): string {
  if (!/^[a-z_][a-z0-9_]*$/.test(name) || name === "_" || RUST_2024_KEYWORDS.has(name)) {
    throw new StaticEvalError(`Invalid Rust ${label} identifier "${name}".`);
  }
  return name;
}

function rustCatalogFormatVariant(format: CatalogFormat): string {
  switch (format) {
    case "json":
      return "draki_plugin_i18n::CatalogFormat::Json";
    case "yaml":
      return "draki_plugin_i18n::CatalogFormat::Yaml";
    case "toml":
      return "draki_plugin_i18n::CatalogFormat::Toml";
  }
}

function toPosixRelativePath(fromDir: string, targetPath: string): string {
  const rel = relative(resolve(fromDir), resolve(targetPath));
  const posix = rel.split(sep).join("/");
  return posix.startsWith(".") ? posix : `./${posix}`;
}

/**
 * Emits pure-Rust bootstrap code registering compile-time catalogs into `draki_plugin_i18n::I18nEngine`.
 *
 * When `catalog` was loaded from external locale files (`defineI18n` / `loadLocalesDir`) and
 * `options.fromDir` (or `embedMode: "include_str"`) is provided, emits `include_str!(...)` bindings
 * referencing the external `.json` / `.yml` / `.toml` files directly so Cargo tracks file changes
 * without duplicating locale strings in generated Rust code.
 */
export function emitRustCatalogBootstrap<TLocale extends string, TKey extends string>(
  rawCatalog: CatalogDefinition<TLocale, TKey>,
  options: RustBootstrapOptions = {},
): string {
  const catalog = refreshCatalogIfNeeded(rawCatalog);
  const registerFn = assertRustIdent(
    options.registerFnName ?? "register_i18n_catalogs",
    "function",
  );
  const pluginFn = assertRustIdent(options.pluginFnName ?? "create_i18n_plugin", "function");

  const hasSourceFiles = Boolean(catalog.sourceFiles && catalog.sourceFiles.length > 0);
  const useIncludeStr =
    options.embedMode === "include_str" ||
    (options.embedMode === undefined && options.fromDir !== undefined && hasSourceFiles);

  if (options.embedMode === "include_str" && (!hasSourceFiles || !options.fromDir)) {
    throw new StaticEvalError(
      `emitRustCatalogBootstrap(..., { embedMode: "include_str" }) requires a file-backed catalog (defineI18n / loadLocalesDir) and "fromDir".`,
    );
  }

  const lines: string[] = [
    "// @generated by @draki/i18n — compile-time catalog bootstrap for draki-plugin-i18n.",
    "",
    `pub fn ${registerFn}(`,
    "    engine: &draki_plugin_i18n::I18nEngine,",
    ") -> Result<(), draki_plugin_i18n::I18nError> {",
  ];

  if (useIncludeStr && catalog.sourceFiles && options.fromDir) {
    for (const srcFile of catalog.sourceFiles) {
      const relPath = toPosixRelativePath(options.fromDir, srcFile.path);
      const includeExpr = `include_str!(${escapeRustStringLiteral(relPath)})`;
      const fmtVariant = rustCatalogFormatVariant(srcFile.format);
      if (srcFile.sharedV2) {
        lines.push(`    engine.load_shared_catalog_str(${fmtVariant}, ${includeExpr})?;`);
      } else if (srcFile.namespace && srcFile.namespace.length > 0) {
        lines.push(
          `    engine.load_catalog_str_with_prefix(${escapeRustStringLiteral(srcFile.locale!)}, ${fmtVariant}, ${escapeRustStringLiteral(srcFile.namespace)}, ${includeExpr})?;`,
        );
      } else if (srcFile.format === "json") {
        lines.push(
          `    engine.load_catalog_json(${escapeRustStringLiteral(srcFile.locale!)}, ${includeExpr})?;`,
        );
      } else if (srcFile.format === "yaml") {
        lines.push(
          `    engine.load_catalog_yaml(${escapeRustStringLiteral(srcFile.locale!)}, ${includeExpr})?;`,
        );
      } else {
        lines.push(
          `    engine.load_catalog_toml(${escapeRustStringLiteral(srcFile.locale!)}, ${includeExpr})?;`,
        );
      }
    }
  } else {
    for (const locale of catalog.locales) {
      const entries = catalog.messages[locale] ?? {};
      const sortedEntries: Record<string, string> = {};
      for (const key of Object.keys(entries).sort()) {
        sortedEntries[key] = (entries as Record<string, string>)[key]!;
      }
      const jsonLiteral = escapeRustStringLiteral(JSON.stringify(sortedEntries));
      lines.push(
        `    engine.load_catalog_json(${escapeRustStringLiteral(locale)}, ${jsonLiteral})?;`,
      );
    }
  }

  for (const [locale, dir] of Object.entries(catalog.directionOverrides).sort(([a], [b]) =>
    a < b ? -1 : a > b ? 1 : 0,
  )) {
    const variant =
      dir === "rtl"
        ? "draki_plugin_i18n::TextDirection::Rtl"
        : "draki_plugin_i18n::TextDirection::Ltr";
    lines.push(
      `    engine.set_direction_override(${escapeRustStringLiteral(locale)}, ${variant})?;`,
    );
  }

  lines.push(
    "    Ok(())",
    "}",
    "",
    `pub fn ${pluginFn}() -> Result<draki_plugin_i18n::I18nPlugin, draki_plugin_i18n::I18nError> {`,
    `    let engine = draki_plugin_i18n::I18nEngine::new(${escapeRustStringLiteral(catalog.defaultLocale)})?;`,
    `    ${registerFn}(&engine)?;`,
    "    Ok(draki_plugin_i18n::I18nPlugin::with_engine(engine))",
    "}",
    "",
  );

  return lines.join("\n");
}

export function resolveCatalogDirection(
  rawCatalog: CatalogDefinition<string, string>,
  locale: string,
  extraOverrides?: Readonly<Partial<Record<string, TextDirection>>>,
): TextDirection {
  const catalog = refreshCatalogIfNeeded(rawCatalog);
  const canonical = canonicalizeLocale(locale);
  const mergedOverrides: Record<string, TextDirection> = {
    ...catalog.directionOverrides,
    ...normalizeDirectionOverrides(extraOverrides),
  };
  for (const candidate of buildFallbackChain(canonical)) {
    const dir = mergedOverrides[candidate];
    if (dir !== undefined) return dir;
  }
  return getDefaultDirection(canonical);
}
