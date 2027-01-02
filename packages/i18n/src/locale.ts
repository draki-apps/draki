import { StaticEvalError } from "@draki/core";

export type TextDirection = "ltr" | "rtl";
export type PluralCategory = "zero" | "one" | "two" | "few" | "many" | "other";

export const RTL_LANGUAGES: readonly string[] = [
  "ar",
  "he",
  "fa",
  "ur",
  "ps",
  "sd",
  "yi",
  "ug",
  "dv",
];

export const RTL_SCRIPTS: readonly string[] = ["Arab", "Hebr", "Syrc", "Thaa", "Nkoo", "Adlm"];

const RTL_LANGUAGE_SET = new Set(RTL_LANGUAGES);
const RTL_SCRIPT_SET = new Set(RTL_SCRIPTS);
export const INVARIABLE_PLURAL_LANGS: ReadonlySet<string> = new Set([
  "zh",
  "ja",
  "ko",
  "vi",
  "th",
  "id",
  "ms",
  "lo",
  "km",
  "my",
]);
export const FRENCH_LIKE_LANGS: ReadonlySet<string> = new Set(["fr", "hy", "ff", "kab"]);
export const EAST_SLAVIC_LANGS: ReadonlySet<string> = new Set(["ru", "uk", "be", "sr", "hr", "bs"]);
export const MODULO_PLURAL_LANGS: ReadonlySet<string> = new Set([
  "ar",
  "ru",
  "uk",
  "be",
  "sr",
  "hr",
  "bs",
  "pl",
]);

export interface ParsedLocale {
  readonly canonical: string;
  readonly language: string;
  readonly script?: string;
  readonly region?: string;
  readonly subtags: readonly string[];
}

function isAsciiAlpha(str: string): boolean {
  return /^[A-Za-z]+$/.test(str);
}

function isAsciiAlnum(str: string): boolean {
  return /^[A-Za-z0-9]+$/.test(str);
}

function isRegionSubtag(str: string): boolean {
  return (str.length === 2 && isAsciiAlpha(str)) || (str.length === 3 && /^[0-9]{3}$/.test(str));
}

function isVariantSubtag(str: string): boolean {
  return (str.length >= 5 && str.length <= 8) || (str.length === 4 && /^[0-9]/.test(str));
}

function titlecaseAscii(str: string): string {
  return str.length === 0 ? "" : str[0]!.toUpperCase() + str.slice(1).toLowerCase();
}

export function parseLocale(raw: string): ParsedLocale {
  if (typeof raw !== "string" || raw.length === 0) {
    throw new StaticEvalError(`Invalid BCP-47 locale "${String(raw)}": locale tag must not be empty.`);
  }
  if (raw !== raw.trim() || /[\s\x00-\x1f\x7f]/.test(raw)) {
    throw new StaticEvalError(
      `Invalid BCP-47 locale "${raw}": locale tag must not contain whitespace or control characters.`,
    );
  }

  const parts = raw.split(/[-_]/);
  if (parts.some((p) => p.length === 0)) {
    throw new StaticEvalError(`Invalid BCP-47 locale "${raw}": locale tag contains an empty subtag.`);
  }

  const primary = parts[0]!;
  if (primary.length < 2 || primary.length > 8 || !isAsciiAlpha(primary)) {
    throw new StaticEvalError(
      `Invalid BCP-47 locale "${raw}": primary language subtag must be 2 to 8 ASCII letters.`,
    );
  }

  const language = primary.toLowerCase();
  const subtags: string[] = [language];
  let script: string | undefined;
  let region: string | undefined;
  let idx = 1;

  if (language.length <= 3 && idx < parts.length && parts[idx]!.length === 3 && isAsciiAlpha(parts[idx]!)) {
    subtags.push(parts[idx]!.toLowerCase());
    idx += 1;
  }

  if (idx < parts.length && parts[idx]!.length === 4 && isAsciiAlpha(parts[idx]!)) {
    script = titlecaseAscii(parts[idx]!);
    subtags.push(script);
    idx += 1;
  }

  if (idx < parts.length && isRegionSubtag(parts[idx]!)) {
    region = parts[idx]!.toUpperCase();
    subtags.push(region);
    idx += 1;
  }

  let inExtension = false;
  let inPrivateUse = false;
  let expectExtensionValue = false;
  while (idx < parts.length) {
    const part = parts[idx]!;
    if (part.length < 1 || part.length > 8 || !isAsciiAlnum(part)) {
      throw new StaticEvalError(
        `Invalid BCP-47 locale "${raw}": subtags must be 1 to 8 ASCII alphanumeric characters.`,
      );
    }
    if (inPrivateUse) {
      subtags.push(part.toLowerCase());
    } else if (expectExtensionValue) {
      if (part.length < 2) {
        throw new StaticEvalError(
          `Invalid BCP-47 locale "${raw}": extension singleton must be followed by a 2 to 8 character subtag, not "${part}".`,
        );
      }
      expectExtensionValue = false;
      subtags.push(part.toLowerCase());
    } else if (part.length === 1) {
      if (idx + 1 >= parts.length) {
        throw new StaticEvalError(
          `Invalid BCP-47 locale "${raw}": singleton subtag "${part}" must be followed by a value.`,
        );
      }
      const lower = part.toLowerCase();
      if (lower === "x") {
        inPrivateUse = true;
      } else {
        inExtension = true;
        expectExtensionValue = true;
      }
      subtags.push(lower);
    } else if (inExtension || isVariantSubtag(part)) {
      subtags.push(part.toLowerCase());
    } else {
      throw new StaticEvalError(
        `Invalid BCP-47 locale "${raw}": unexpected or malformed subtag "${part}".`,
      );
    }
    idx += 1;
  }

  return {
    canonical: subtags.join("-"),
    language,
    ...(script ? { script } : {}),
    ...(region ? { region } : {}),
    subtags,
  };
}

export function canonicalizeLocale(raw: string): string {
  return parseLocale(raw).canonical;
}

export function getDefaultDirection(locale: string): TextDirection {
  const parsed = parseLocale(locale);
  if (RTL_LANGUAGE_SET.has(parsed.language)) return "rtl";
  if (parsed.script && RTL_SCRIPT_SET.has(parsed.script)) return "rtl";
  return "ltr";
}

function isDanglingSingletonPrefix(subtags: readonly string[], len: number): boolean {
  const lastIdx = len - 1;
  if (subtags[lastIdx]!.length !== 1) return false;
  // Inside private-use (`-x-...`), 1-char subtags after `x` are valid values, not singletons.
  for (let i = 1; i < lastIdx; i += 1) {
    if (subtags[i] === "x") return false;
  }
  return true;
}

function pushTruncations(parsed: ParsedLocale, out: string[]): void {
  for (let len = parsed.subtags.length; len >= 1; len -= 1) {
    if (isDanglingSingletonPrefix(parsed.subtags, len)) continue;
    const candidate = parsed.subtags.slice(0, len).join("-");
    if (!out.includes(candidate)) out.push(candidate);
  }
}

export function buildFallbackChain(locale: string, defaultLocale?: string): string[] {
  const out: string[] = [];
  pushTruncations(parseLocale(locale), out);
  if (defaultLocale !== undefined) {
    pushTruncations(parseLocale(defaultLocale), out);
  }
  return out;
}

export function cldrPluralCategory(locale: string, n: number): PluralCategory {
  if (!Number.isFinite(n)) return "other";
  const lang = parseLocale(locale).language;
  const abs = Math.abs(n);
  const isInt = Number.isInteger(abs);
  const i = Math.trunc(abs);

  if (INVARIABLE_PLURAL_LANGS.has(lang)) return "other";

  if (FRENCH_LIKE_LANGS.has(lang)) {
    return i === 0 || i === 1 ? "one" : "other";
  }

  if (EAST_SLAVIC_LANGS.has(lang)) {
    if (!isInt) return "other";
    const mod10 = i % 10;
    const mod100 = i % 100;
    if (mod10 === 1 && mod100 !== 11) return "one";
    if (mod10 >= 2 && mod10 <= 4 && !(mod100 >= 12 && mod100 <= 14)) return "few";
    return "many";
  }

  if (lang === "pl") {
    if (!isInt) return "other";
    const mod10 = i % 10;
    const mod100 = i % 100;
    if (i === 1) return "one";
    if (mod10 >= 2 && mod10 <= 4 && !(mod100 >= 12 && mod100 <= 14)) return "few";
    return "many";
  }

  if (lang === "ar") {
    if (!isInt) return "other";
    if (abs === 0) return "zero";
    if (abs === 1) return "one";
    if (abs === 2) return "two";
    const mod100 = i % 100;
    if (mod100 >= 3 && mod100 <= 10) return "few";
    if (mod100 >= 11 && mod100 <= 99) return "many";
    return "other";
  }

  return isInt && i === 1 ? "one" : "other";
}

/**
 * Strips POSIX encoding/modifier suffixes (e.g. `"zh_CN.UTF-8@euro"` -> `"zh-CN"`),
 * returning `undefined` for `"C"`, `"POSIX"`, or empty inputs.
 */
export function normalizePosixLocaleTag(raw: string): string | undefined {
  const trimmed = raw.trim();
  if (!trimmed || trimmed === "C" || trimmed === "POSIX") return undefined;
  const base = trimmed.split(/[.@]/)[0]?.trim() ?? "";
  if (!base || base === "C" || base === "POSIX") return undefined;
  return base.replace(/_/g, "-");
}

/**
 * Negotiates the best available catalog locale for one or more preferred BCP-47 / POSIX
 * locale tags, walking subtag truncations (`zh-Hans-CN -> zh-Hans -> zh`), region-matched
 * or primary-language catalog siblings (`zh -> zh-CN`), and finally `fallbackLocale`.
 */
export function negotiateLocale<TLocale extends string = string>(
  preferred: string | readonly string[],
  availableLocales: readonly TLocale[],
  fallbackLocale: TLocale,
): TLocale {
  const canonicalFallback = canonicalizeLocale(fallbackLocale) as TLocale;
  if (availableLocales.length === 0) return canonicalFallback;

  const availableByCanonical = new Map<string, TLocale>();
  const parsedAvailable: Array<{ tag: TLocale; parsed: ParsedLocale }> = [];
  for (const avail of availableLocales) {
    const parsed = parseLocale(avail);
    availableByCanonical.set(parsed.canonical, parsed.canonical as TLocale);
    parsedAvailable.push({ tag: parsed.canonical as TLocale, parsed });
  }

  const list = typeof preferred === "string" ? [preferred] : preferred;
  for (const rawCandidate of list) {
    if (typeof rawCandidate !== "string") continue;
    const normalized = normalizePosixLocaleTag(rawCandidate);
    if (!normalized) continue;
    let parsed: ParsedLocale;
    try {
      parsed = parseLocale(normalized);
    } catch {
      continue;
    }

    for (const step of buildFallbackChain(parsed.canonical)) {
      const direct = availableByCanonical.get(step);
      if (direct !== undefined) return direct;
    }

    if (parsed.region) {
      const regionMatch = parsedAvailable.find(
        (item) =>
          item.parsed.language === parsed.language && item.parsed.region === parsed.region,
      );
      if (regionMatch) return regionMatch.tag;
    }

    const langMatch = parsedAvailable.find((item) => item.parsed.language === parsed.language);
    if (langMatch) return langMatch.tag;
  }

  return availableByCanonical.get(canonicalFallback) ?? canonicalFallback;
}

