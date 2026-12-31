import { StaticEvalError } from "@draki/core";
import { extractPlaceholders } from "./icu.ts";
import {
  buildFallbackChain,
  canonicalizeLocale,
  getDefaultDirection,
  type TextDirection,
} from "./locale.ts";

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
  readonly validate?: boolean;
  readonly allowPartialLocales?: boolean;
  readonly directionOverrides?: Readonly<Partial<Record<string, TextDirection>>>;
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
}

export interface RustBootstrapOptions {
  readonly registerFnName?: string;
  readonly pluginFnName?: string;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function flattenMessageTree(
  locale: string,
  tree: unknown,
  prefix: string,
  out: Record<string, string>,
): void {
  if (!isPlainObject(tree)) {
    throw new StaticEvalError(
      `Catalog for locale "${locale}"${prefix ? ` at "${prefix}"` : ""} must be a plain object of strings or nested objects.`,
    );
  }

  for (const [segment, value] of Object.entries(tree)) {
    if (
      segment.trim().length === 0 ||
      segment !== segment.trim() ||
      /[\x00-\x1f\x7f-\x9f]/.test(segment) ||
      segment.startsWith(".") ||
      segment.endsWith(".") ||
      segment.includes("..")
    ) {
      throw new StaticEvalError(
        `Invalid message key segment "${segment}" in locale "${locale}".`,
      );
    }
    const fullKey = prefix.length > 0 ? `${prefix}.${segment}` : segment;
    if (typeof value === "string") {
      if (Object.prototype.hasOwnProperty.call(out, fullKey)) {
        throw new StaticEvalError(
          `Duplicate flattened i18n key "${fullKey}" in locale "${locale}".`,
        );
      }
      out[fullKey] = value;
    } else if (isPlainObject(value)) {
      flattenMessageTree(locale, value, fullKey, out);
    } else {
      throw new StaticEvalError(
        `Invalid message value for key "${fullKey}" in locale "${locale}": expected string or nested object.`,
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

function isCatalogDefinition(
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
  const isDefinition = isCatalogDefinition(catalogs);

  const { locales, flatByLocale } = isDefinition
    ? extractFlatCatalogs(catalogs.messages)
    : extractFlatCatalogs(catalogs);

  const requestedDefault =
    options.defaultLocale ?? (isDefinition ? catalogs.defaultLocale : locales[0]!);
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

  if (!options.allowPartialLocales) {
    for (const locale of locales) {
      const entries = flatByLocale[locale]!;
      const missing = sortedKeys.filter((k) => !Object.prototype.hasOwnProperty.call(entries, k));
      if (missing.length > 0) {
        throw new StaticEvalError(
          `Locale "${locale}" is missing required translation key(s): ${missing.join(", ")}.`,
        );
      }
    }
  }

  for (const key of sortedKeys) {
    let refLocale: string | undefined;
    let refPlaceholders: string[] | undefined;

    for (const locale of locales) {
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
        throw new StaticEvalError(
          `Placeholder mismatch for key "${key}": locale "${refLocale}" expects {${refPlaceholders.join(", ")}} but locale "${locale}" uses {${sortedVars.join(", ")}}.`,
        );
      }
    }
  }
}

/**
 * Defines a compile-time validated, dot-key flattened multi-locale catalog with full TS key inference.
 */
export function defineCatalog<const TCatalogs extends CatalogMapInput>(
  catalogs: TCatalogs,
  options: DefineCatalogOptions<CatalogLocale<TCatalogs>> = {},
): CatalogDefinition<CatalogLocale<TCatalogs>, CatalogKeys<TCatalogs>> {
  const { locales, flatByLocale } = extractFlatCatalogs(catalogs);
  const requestedDefault = options.defaultLocale ?? locales[0]!;
  const canonicalDefault = canonicalizeLocale(requestedDefault);
  const directionOverrides = normalizeDirectionOverrides(options.directionOverrides);

  if (options.validate !== false) {
    validateCatalogs(catalogs, {
      ...options,
      defaultLocale: canonicalDefault,
    });
  } else if (!locales.includes(canonicalDefault)) {
    throw new StaticEvalError(
      `Default locale "${requestedDefault}" (canonical "${canonicalDefault}") is not defined in catalogs [${locales.join(", ")}].`,
    );
  }

  const keySet = new Set<string>();
  const frozenMessages: Record<string, Readonly<Record<string, string>>> = {};
  for (const locale of locales) {
    const entries = flatByLocale[locale]!;
    for (const k of Object.keys(entries)) keySet.add(k);
    frozenMessages[locale] = Object.freeze({ ...entries });
  }

  return Object.freeze({
    locales: Object.freeze([...locales]) as readonly CatalogLocale<TCatalogs>[],
    defaultLocale: canonicalDefault as CatalogLocale<TCatalogs>,
    keys: Object.freeze([...keySet].sort()) as readonly CatalogKeys<TCatalogs>[],
    messages: Object.freeze(frozenMessages) as Readonly<
      Record<CatalogLocale<TCatalogs>, Readonly<Record<CatalogKeys<TCatalogs>, string>>>
    >,
    directionOverrides: Object.freeze(directionOverrides),
  });
}

const RUST_RESERVED_IDENTS: ReadonlySet<string> = new Set([
  "_",
  "abstract",
  "as",
  "async",
  "await",
  "become",
  "box",
  "break",
  "const",
  "continue",
  "crate",
  "do",
  "dyn",
  "else",
  "enum",
  "extern",
  "false",
  "final",
  "fn",
  "for",
  "gen",
  "if",
  "impl",
  "in",
  "let",
  "loop",
  "macro",
  "match",
  "mod",
  "move",
  "mut",
  "override",
  "priv",
  "pub",
  "ref",
  "return",
  "self",
  "static",
  "struct",
  "super",
  "trait",
  "true",
  "try",
  "type",
  "typeof",
  "unsafe",
  "unsized",
  "use",
  "virtual",
  "where",
  "while",
  "yield",
]);

function assertRustIdent(name: string, label: string): string {
  if (!/^[a-z_][a-z0-9_]*$/.test(name) || RUST_RESERVED_IDENTS.has(name)) {
    throw new StaticEvalError(`Invalid Rust ${label} identifier "${name}".`);
  }
  return name;
}

export function escapeRustStringLiteral(raw: string): string {
  let out = '"';
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i]!;
    switch (ch) {
      case "\\":
        out += "\\\\";
        continue;
      case '"':
        out += '\\"';
        continue;
      case "\n":
        out += "\\n";
        continue;
      case "\r":
        out += "\\r";
        continue;
      case "\t":
        out += "\\t";
        continue;
      case "\0":
        out += "\\0";
        continue;
    }

    const code = raw.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      out += `\\u{${code.toString(16).padStart(2, "0")}}`;
    } else if (code >= 0xd800 && code <= 0xdbff) {
      const next = i + 1 < raw.length ? raw.charCodeAt(i + 1) : 0;
      if (next >= 0xdc00 && next <= 0xdfff) {
        out += ch + raw[i + 1]!;
        i++;
      } else {
        out += "\\u{fffd}";
      }
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      out += "\\u{fffd}";
    } else if (
      (code >= 0x202a && code <= 0x202e) ||
      (code >= 0x2066 && code <= 0x2069)
    ) {
      out += `\\u{${code.toString(16).padStart(4, "0")}}`;
    } else {
      out += ch;
    }
  }
  return `${out}"`;
}

/**
 * Emits pure-Rust bootstrap code registering compile-time catalogs into `draki_plugin_i18n::I18nEngine`.
 */
export function emitRustCatalogBootstrap<TLocale extends string, TKey extends string>(
  catalog: CatalogDefinition<TLocale, TKey>,
  options: RustBootstrapOptions = {},
): string {
  const registerFn = assertRustIdent(
    options.registerFnName ?? "register_i18n_catalogs",
    "function",
  );
  const pluginFn = assertRustIdent(options.pluginFnName ?? "create_i18n_plugin", "function");

  const lines: string[] = [
    "// @generated by @draki/i18n — compile-time catalog bootstrap for draki-plugin-i18n.",
    "",
    `pub fn ${registerFn}(`,
    "    engine: &draki_plugin_i18n::I18nEngine,",
    ") -> Result<(), draki_plugin_i18n::I18nError> {",
  ];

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
  catalog: CatalogDefinition<string, string>,
  locale: string,
  extraOverrides?: Readonly<Partial<Record<string, TextDirection>>>,
): TextDirection {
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
