import { StaticEvalError } from "@draki/core";
import { extname } from "node:path";
import type { MessageTree } from "./catalog.ts";
import { canonicalizeLocale } from "./locale.ts";

export type CatalogFormat = "json" | "yaml" | "toml";

export const CATALOG_FILE_EXTENSIONS: readonly string[] = [
  ".json",
  ".yml",
  ".yaml",
  ".toml",
];

export type ParsedCatalogDocument =
  | {
      readonly kind: "single";
      readonly tree: MessageTree;
    }
  | {
      readonly kind: "multi_v2";
      readonly byLocale: Readonly<Record<string, MessageTree>>;
    };

export function detectCatalogFormat(filePath: string): CatalogFormat | undefined {
  const ext = extname(filePath).toLowerCase();
  switch (ext) {
    case ".json":
      return "json";
    case ".yml":
    case ".yaml":
      return "yaml";
    case ".toml":
      return "toml";
    default:
      return undefined;
  }
}

export function stripUtf8Bom(raw: string): string {
  return raw.charCodeAt(0) === 0xfeff ? raw.slice(1) : raw;
}

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function formatSourcePrefix(sourceLabel?: string, line?: number): string {
  if (sourceLabel && line !== undefined) return `${sourceLabel}:${line}`;
  if (sourceLabel) return sourceLabel;
  if (line !== undefined) return `line ${line}`;
  return "catalog";
}

function failFormat(
  format: string,
  message: string,
  sourceLabel?: string,
  line?: number,
): never {
  throw new StaticEvalError(
    `Invalid ${format.toUpperCase()} i18n catalog (${formatSourcePrefix(sourceLabel, line)}): ${message}`,
  );
}

function isInvalidKeySegment(segment: string): boolean {
  if (
    segment.trim().length === 0 ||
    segment !== segment.trim() ||
    /[\x00-\x1f\x7f-\x9f]/.test(segment) ||
    segment.startsWith(".") ||
    segment.endsWith(".") ||
    segment.includes("..")
  ) {
    return true;
  }
  if (segment.includes(".")) {
    const parts = segment.split(".");
    return parts.some((part) => isInvalidKeySegment(part));
  }
  return false;
}

function setNestedPath(
  target: Record<string, unknown>,
  segments: readonly string[],
  value: unknown,
  format: string,
  sourceLabel?: string,
  line?: number,
): void {
  let cursor = target;
  for (let i = 0; i < segments.length - 1; i += 1) {
    const seg = segments[i]!;
    const existing = Object.prototype.hasOwnProperty.call(cursor, seg) ? cursor[seg] : undefined;
    if (existing === undefined) {
      const child: Record<string, unknown> = Object.create(null);
      cursor[seg] = child;
      cursor = child;
    } else if (isPlainRecord(existing)) {
      cursor = existing;
    } else {
      failFormat(
        format,
        `key "${segments.slice(0, i + 1).join(".")}" conflicts with an existing string value.`,
        sourceLabel,
        line,
      );
    }
  }
  const leaf = segments[segments.length - 1]!;
  if (Object.prototype.hasOwnProperty.call(cursor, leaf)) {
    failFormat(
      format,
      `duplicate key "${segments.join(".")}".`,
      sourceLabel,
      line,
    );
  }
  cursor[leaf] = value;
}

function toPlainObjectTree(input: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(input)) {
    out[k] = isPlainRecord(v) ? toPlainObjectTree(v) : v;
  }
  return out;
}

function formatRawPath(keyPath: readonly string[]): string {
  return keyPath.map((seg) => JSON.stringify(seg)).join(" -> ");
}

function normalizeParsedRoot(
  root: unknown,
  format: CatalogFormat,
  sourceLabel?: string,
): ParsedCatalogDocument {
  if (!isPlainRecord(root)) {
    failFormat(format, "catalog root must be a key-value mapping/object.", sourceLabel);
  }

  const copy: Record<string, unknown> = { ...toPlainObjectTree(root) };
  if (Object.prototype.hasOwnProperty.call(copy, "_version")) {
    const rawVersion = copy._version;
    delete copy._version;
    const versionNum =
      typeof rawVersion === "number"
        ? rawVersion
        : typeof rawVersion === "string" && /^\d+$/.test(rawVersion.trim())
          ? Number(rawVersion.trim())
          : Number.NaN;
    if (versionNum === 2) {
      const byLocale: Record<string, Record<string, string>> = {};
      const leafOriginByKey = new Map<string, string>();
      const prefixOriginByKey = new Map<string, { childKey: string; origin: string }>();

      const pivot = (node: Record<string, unknown>, keyPath: string[]): void => {
        const entries = Object.entries(node);
        if (entries.length === 0) {
          if (keyPath.length > 0) {
            failFormat(
              format,
              `_version 2 entry "${keyPath.join(".")}" must define at least one locale translation.`,
              sourceLabel,
            );
          }
          return;
        }
        const allStrings =
          entries.length > 0 && entries.every(([, child]) => typeof child === "string");
        if (allStrings && keyPath.length > 0) {
          const flatKey = keyPath.join(".");
          const rawPathDesc = formatRawPath(keyPath);
          const prevOrigin = leafOriginByKey.get(flatKey);
          if (prevOrigin !== undefined) {
            failFormat(
              format,
              `flattened key collision on "${flatKey}": path ${rawPathDesc} collides with ${prevOrigin}.`,
              sourceLabel,
            );
          }
          const childConflict = prefixOriginByKey.get(flatKey);
          if (childConflict !== undefined) {
            failFormat(
              format,
              `flattened key collision: leaf key "${flatKey}" (${rawPathDesc}) conflicts with nested key "${childConflict.childKey}" (${childConflict.origin}).`,
              sourceLabel,
            );
          }
          const parts = flatKey.split(".");
          for (let i = 1; i < parts.length; i += 1) {
            const anc = parts.slice(0, i).join(".");
            const ancLeaf = leafOriginByKey.get(anc);
            if (ancLeaf !== undefined) {
              failFormat(
                format,
                `flattened key collision: nested key "${flatKey}" (${rawPathDesc}) conflicts with leaf key "${anc}" (${ancLeaf}).`,
                sourceLabel,
              );
            }
            if (!prefixOriginByKey.has(anc)) {
              prefixOriginByKey.set(anc, { childKey: flatKey, origin: rawPathDesc });
            }
          }
          leafOriginByKey.set(flatKey, rawPathDesc);

          const seenLocalesInEntry = new Map<string, string>();
          for (const [rawLocale, text] of entries) {
            const canonical = canonicalizeLocale(rawLocale);
            const prevRawLocale = seenLocalesInEntry.get(canonical);
            if (prevRawLocale !== undefined) {
              failFormat(
                format,
                `duplicate locale tags "${prevRawLocale}" and "${rawLocale}" under key "${flatKey}" both canonicalize to "${canonical}".`,
                sourceLabel,
              );
            }
            seenLocalesInEntry.set(canonical, rawLocale);
            let localeRoot = byLocale[canonical];
            if (!localeRoot) {
              localeRoot = {};
              byLocale[canonical] = localeRoot;
            }
            localeRoot[flatKey] = text as string;
          }
          return;
        }

        for (const [seg, child] of entries) {
          if (isInvalidKeySegment(seg)) {
            const where = sourceLabel ? ` (${sourceLabel})` : "";
            throw new StaticEvalError(
              `Invalid message key segment "${seg}" in shared _version 2 catalog${where}.`,
            );
          }
          if (isPlainRecord(child)) {
            pivot(child, [...keyPath, seg]);
          } else {
            failFormat(
              format,
              `_version 2 entry "${[...keyPath, seg].join(".")}" must map locale tags to translation strings.`,
              sourceLabel,
            );
          }
        }
      };
      pivot(copy, []);
      return {
        kind: "multi_v2",
        byLocale: byLocale as Readonly<Record<string, MessageTree>>,
      };
    }
    if (versionNum !== 1) {
      failFormat(
        format,
        `unsupported "_version" value "${String(rawVersion)}" (expected 1 or 2).`,
        sourceLabel,
      );
    }
  }

  return {
    kind: "single",
    tree: copy as MessageTree,
  };
}

// ---------------------------------------------------------------------------
// JSON Duplicate Object Key Scanner
// ---------------------------------------------------------------------------

/**
 * Validates that a valid JSON source string contains zero duplicate literal object keys
 * (including Unicode-escaped equivalents such as `"a"` vs `"\u0061"`), reporting the exact
 * 1-based line number and object key path when a duplicate is detected.
 */
function assertNoDuplicateJsonObjectKeys(src: string, sourceLabel?: string): void {
  let pos = 0;
  let line = 1;

  const skipWs = (): void => {
    while (pos < src.length) {
      const ch = src[pos]!;
      if (ch === "\n") {
        line += 1;
        pos += 1;
      } else if (ch === " " || ch === "\t" || ch === "\r") {
        pos += 1;
      } else {
        break;
      }
    }
  };

  const readJsonString = (): { value: string; line: number } => {
    const start = pos;
    const strLine = line;
    pos += 1; // opening '"'
    while (pos < src.length) {
      const ch = src[pos]!;
      if (ch === "\\") {
        pos += 2;
        continue;
      }
      if (ch === '"') {
        pos += 1;
        const decoded = JSON.parse(src.slice(start, pos)) as string;
        return { value: decoded, line: strLine };
      }
      if (ch === "\n") {
        line += 1;
      }
      pos += 1;
    }
    return { value: "", line: strLine };
  };

  const scanValue = (pathPrefix: string): void => {
    skipWs();
    const ch = src[pos];
    if (ch === "{") {
      pos += 1;
      skipWs();
      if (src[pos] === "}") {
        pos += 1;
        return;
      }
      const seen = new Map<string, number>();
      while (pos < src.length) {
        skipWs();
        if (src[pos] !== '"') return;
        const keyTok = readJsonString();
        const prevLine = seen.get(keyTok.value);
        const fullKey = pathPrefix ? `${pathPrefix}.${keyTok.value}` : keyTok.value;
        if (prevLine !== undefined) {
          failFormat(
            "json",
            `duplicate key "${fullKey}" (previously defined on line ${prevLine}).`,
            sourceLabel,
            keyTok.line,
          );
        }
        seen.set(keyTok.value, keyTok.line);
        skipWs();
        if (src[pos] === ":") pos += 1;
        scanValue(fullKey);
        skipWs();
        if (src[pos] === ",") {
          pos += 1;
          continue;
        }
        if (src[pos] === "}") {
          pos += 1;
        }
        return;
      }
      return;
    }
    if (ch === "[") {
      pos += 1;
      skipWs();
      if (src[pos] === "]") {
        pos += 1;
        return;
      }
      while (pos < src.length) {
        scanValue(pathPrefix);
        skipWs();
        if (src[pos] === ",") {
          pos += 1;
          continue;
        }
        if (src[pos] === "]") {
          pos += 1;
        }
        return;
      }
      return;
    }
    if (ch === '"') {
      readJsonString();
      return;
    }
    while (pos < src.length && !/[\s,\]}]/.test(src[pos]!)) {
      pos += 1;
    }
  };

  scanValue("");
}

// ---------------------------------------------------------------------------
// Escape Helper (shared by YAML double-quoted & TOML basic strings)
// ---------------------------------------------------------------------------

function decodeUnicodeCodePoint(
  hex: string,
  format: string,
  sourceLabel?: string,
  line?: number,
): string {
  if (!/^[0-9A-Fa-f]+$/.test(hex)) {
    failFormat(format, `invalid unicode escape "\\u${hex}".`, sourceLabel, line);
  }
  const cp = Number.parseInt(hex, 16);
  if (cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) {
    failFormat(
      format,
      `unicode escape U+${hex.toUpperCase()} is not a valid Unicode scalar value.`,
      sourceLabel,
      line,
    );
  }
  return String.fromCodePoint(cp);
}

// ---------------------------------------------------------------------------
// YAML Catalog Parser
// ---------------------------------------------------------------------------

function stripYamlInlineComment(text: string): string {
  let inSingle = false;
  let inDouble = false;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i]!;
    if (inSingle) {
      if (ch === "'") {
        if (text[i + 1] === "'") {
          i += 1;
        } else {
          inSingle = false;
        }
      }
      continue;
    }
    if (inDouble) {
      if (ch === "\\") {
        i += 1;
      } else if (ch === '"') {
        inDouble = false;
      }
      continue;
    }
    if (ch === "'") {
      inSingle = true;
    } else if (ch === '"') {
      inDouble = true;
    } else if (ch === "#" && (i === 0 || /\s/.test(text[i - 1]!))) {
      return text.slice(0, i).trimEnd();
    }
  }
  return text.trimEnd();
}

function parseYamlDoubleQuoted(
  raw: string,
  sourceLabel?: string,
  line?: number,
): { value: string; rest: string } {
  let out = "";
  let i = 1;
  while (i < raw.length) {
    const ch = raw[i]!;
    if (ch === '"') {
      return { value: out, rest: raw.slice(i + 1) };
    }
    if (ch === "\\") {
      const next = raw[i + 1];
      if (next === undefined) {
        failFormat("yaml", "unterminated escape sequence in double-quoted string.", sourceLabel, line);
      }
      i += 2;
      switch (next) {
        case '"':
          out += '"';
          break;
        case "\\":
          out += "\\";
          break;
        case "/":
          out += "/";
          break;
        case "0":
          out += "\0";
          break;
        case "a":
          out += "\x07";
          break;
        case "b":
          out += "\b";
          break;
        case "t":
        case "\t":
          out += "\t";
          break;
        case "n":
          out += "\n";
          break;
        case "v":
          out += "\v";
          break;
        case "f":
          out += "\f";
          break;
        case "r":
          out += "\r";
          break;
        case "e":
          out += "\x1b";
          break;
        case " ":
          out += " ";
          break;
        case "N":
          out += "\u0085";
          break;
        case "_":
          out += "\u00a0";
          break;
        case "x": {
          const hex = raw.slice(i, i + 2);
          if (hex.length !== 2) {
            failFormat("yaml", "incomplete \\xHH escape in double-quoted string.", sourceLabel, line);
          }
          out += decodeUnicodeCodePoint(hex, "yaml", sourceLabel, line);
          i += 2;
          break;
        }
        case "u": {
          const hex = raw.slice(i, i + 4);
          if (hex.length !== 4) {
            failFormat("yaml", "incomplete \\uXXXX escape in double-quoted string.", sourceLabel, line);
          }
          out += decodeUnicodeCodePoint(hex, "yaml", sourceLabel, line);
          i += 4;
          break;
        }
        case "U": {
          const hex = raw.slice(i, i + 8);
          if (hex.length !== 8) {
            failFormat(
              "yaml",
              "incomplete \\UXXXXXXXX escape in double-quoted string.",
              sourceLabel,
              line,
            );
          }
          out += decodeUnicodeCodePoint(hex, "yaml", sourceLabel, line);
          i += 8;
          break;
        }
        default:
          failFormat("yaml", `unsupported escape "\\${next}" in double-quoted string.`, sourceLabel, line);
      }
      continue;
    }
    out += ch;
    i += 1;
  }
  failFormat("yaml", "unclosed double-quoted string.", sourceLabel, line);
}

function parseYamlSingleQuoted(
  raw: string,
  sourceLabel?: string,
  line?: number,
): { value: string; rest: string } {
  let out = "";
  let i = 1;
  while (i < raw.length) {
    const ch = raw[i]!;
    if (ch === "'") {
      if (raw[i + 1] === "'") {
        out += "'";
        i += 2;
        continue;
      }
      return { value: out, rest: raw.slice(i + 1) };
    }
    out += ch;
    i += 1;
  }
  failFormat("yaml", "unclosed single-quoted string.", sourceLabel, line);
}

function splitYamlKeyValue(
  content: string,
  sourceLabel?: string,
  line?: number,
): { key: string; rawValue: string } {
  const trimmed = content.trimStart();
  if (trimmed.startsWith("- ") || trimmed === "-") {
    failFormat(
      "yaml",
      "YAML sequences/arrays are not valid in i18n catalogs; expected key-value mappings.",
      sourceLabel,
      line,
    );
  }

  if (trimmed.startsWith('"')) {
    const parsedKey = parseYamlDoubleQuoted(trimmed, sourceLabel, line);
    const afterKey = parsedKey.rest.trimStart();
    if (!afterKey.startsWith(":")) {
      failFormat("yaml", `expected ":" after quoted key "${parsedKey.value}".`, sourceLabel, line);
    }
    const afterColon = afterKey.slice(1);
    if (afterColon.length > 0 && !/^\s/.test(afterColon)) {
      failFormat("yaml", `expected whitespace after ":" for key "${parsedKey.value}".`, sourceLabel, line);
    }
    return { key: parsedKey.value, rawValue: stripYamlInlineComment(afterColon.trimStart()) };
  }

  if (trimmed.startsWith("'")) {
    const parsedKey = parseYamlSingleQuoted(trimmed, sourceLabel, line);
    const afterKey = parsedKey.rest.trimStart();
    if (!afterKey.startsWith(":")) {
      failFormat("yaml", `expected ":" after quoted key "${parsedKey.value}".`, sourceLabel, line);
    }
    const afterColon = afterKey.slice(1);
    if (afterColon.length > 0 && !/^\s/.test(afterColon)) {
      failFormat("yaml", `expected whitespace after ":" for key "${parsedKey.value}".`, sourceLabel, line);
    }
    return { key: parsedKey.value, rawValue: stripYamlInlineComment(afterColon.trimStart()) };
  }

  for (let i = 0; i < trimmed.length; i += 1) {
    if (trimmed[i] === ":" && (i + 1 === trimmed.length || /\s/.test(trimmed[i + 1]!))) {
      const key = trimmed.slice(0, i).trimEnd();
      if (key.length === 0) {
        failFormat("yaml", "mapping key must not be empty.", sourceLabel, line);
      }
      const afterColon = trimmed.slice(i + 1).trimStart();
      return { key, rawValue: stripYamlInlineComment(afterColon) };
    }
  }

  failFormat("yaml", `expected "key: value" mapping entry, got "${trimmed}".`, sourceLabel, line);
}

function parseYamlFlowMap(
  raw: string,
  sourceLabel?: string,
  line?: number,
): Record<string, unknown> {
  const inner = raw.slice(1, -1).trim();
  const out: Record<string, unknown> = Object.create(null);
  if (inner.length === 0) return out;

  const parts: string[] = [];
  let start = 0;
  let depth = 0;
  let inSingle = false;
  let inDouble = false;
  for (let i = 0; i < inner.length; i += 1) {
    const ch = inner[i]!;
    if (inSingle) {
      if (ch === "'" && inner[i + 1] === "'") i += 1;
      else if (ch === "'") inSingle = false;
      continue;
    }
    if (inDouble) {
      if (ch === "\\") i += 1;
      else if (ch === '"') inDouble = false;
      continue;
    }
    if (ch === "'") inSingle = true;
    else if (ch === '"') inDouble = true;
    else if (ch === "{" || ch === "[") depth += 1;
    else if (ch === "}" || ch === "]") depth -= 1;
    else if (ch === "," && depth === 0) {
      parts.push(inner.slice(start, i));
      start = i + 1;
    }
  }
  if (inSingle || inDouble || depth !== 0) {
    failFormat("yaml", "malformed inline YAML flow mapping.", sourceLabel, line);
  }
  parts.push(inner.slice(start));

  for (const part of parts) {
    const trimmed = part.trim();
    if (trimmed.length === 0) continue;
    const { key, rawValue } = splitYamlKeyValue(trimmed, sourceLabel, line);
    if (Object.prototype.hasOwnProperty.call(out, key)) {
      failFormat("yaml", `duplicate key "${key}".`, sourceLabel, line);
    }
    out[key] = parseYamlInlineValue(key, rawValue, false, sourceLabel, line);
  }
  return out;
}

function isYamlNonStringScalarLiteral(raw: string): boolean {
  if (/^(?:true|false|null|~)$/i.test(raw)) return true;
  if (/^[+-]?(?:0|[1-9][0-9_]*)(?:\.[0-9_]+)?(?:[eE][+-]?[0-9]+)?$/.test(raw)) return true;
  if (/^0x[0-9a-fA-F_]+$/.test(raw) || /^0o[0-7_]+$/.test(raw)) return true;
  return false;
}

function parseYamlInlineValue(
  key: string,
  rawValue: string,
  isRootLevel: boolean,
  sourceLabel?: string,
  line?: number,
): unknown {
  if (rawValue.startsWith("[")) {
    failFormat(
      "yaml",
      `key "${key}" has unsupported array value (expected string or nested mapping).`,
      sourceLabel,
      line,
    );
  }
  if (rawValue.startsWith("{")) {
    if (!rawValue.endsWith("}")) {
      failFormat("yaml", `unclosed inline flow mapping for key "${key}".`, sourceLabel, line);
    }
    return parseYamlFlowMap(rawValue, sourceLabel, line);
  }
  if (rawValue.startsWith('"')) {
    const parsed = parseYamlDoubleQuoted(rawValue, sourceLabel, line);
    const trailing = stripYamlInlineComment(parsed.rest).trim();
    if (trailing.length > 0) {
      failFormat(
        "yaml",
        `unexpected trailing characters after double-quoted value for key "${key}".`,
        sourceLabel,
        line,
      );
    }
    return parsed.value;
  }
  if (rawValue.startsWith("'")) {
    const parsed = parseYamlSingleQuoted(rawValue, sourceLabel, line);
    const trailing = stripYamlInlineComment(parsed.rest).trim();
    if (trailing.length > 0) {
      failFormat(
        "yaml",
        `unexpected trailing characters after single-quoted value for key "${key}".`,
        sourceLabel,
        line,
      );
    }
    return parsed.value;
  }
  if (isRootLevel && key === "_version" && /^\d+$/.test(rawValue)) {
    return Number(rawValue);
  }
  if (isYamlNonStringScalarLiteral(rawValue)) {
    failFormat(
      "yaml",
      `key "${key}" has non-string scalar "${rawValue}" (quote it if you intended a literal string).`,
      sourceLabel,
      line,
    );
  }
  return rawValue;
}

function parseYamlBlockScalar(
  rawHeader: string,
  parentIndent: number,
  rawLines: readonly string[],
  startLineIdx: number,
  sourceLabel?: string,
  headerLineNo?: number,
): { value: string; nextLineIdx: number } {
  const style = rawHeader[0] as "|" | ">";
  const modifiers = rawHeader.slice(1).trim();
  let chomp: "clip" | "strip" | "keep" = "clip";
  let explicitIndent: number | undefined;

  for (const ch of modifiers) {
    if (ch === "-") {
      chomp = "strip";
    } else if (ch === "+") {
      chomp = "keep";
    } else if (ch >= "1" && ch <= "9") {
      explicitIndent = Number(ch);
    } else {
      failFormat(
        "yaml",
        `invalid block scalar header "${rawHeader}".`,
        sourceLabel,
        headerLineNo,
      );
    }
  }

  const collected: string[] = [];
  let idx = startLineIdx;
  let blockIndent: number | undefined =
    explicitIndent !== undefined ? parentIndent + explicitIndent : undefined;

  while (idx < rawLines.length) {
    const line = rawLines[idx]!;
    let spaces = 0;
    while (spaces < line.length && line[spaces] === " ") spaces += 1;
    if (line[spaces] === "\t") {
      failFormat("yaml", "tab characters are not allowed for YAML indentation.", sourceLabel, idx + 1);
    }

    const isBlank = spaces === line.length;
    if (isBlank) {
      collected.push("");
      idx += 1;
      continue;
    }

    if (spaces <= parentIndent) {
      break;
    }
    if (blockIndent === undefined) {
      blockIndent = spaces;
    }
    if (spaces < blockIndent) {
      failFormat(
        "yaml",
        "inconsistent indentation inside YAML block scalar.",
        sourceLabel,
        idx + 1,
      );
    }
    collected.push(line.slice(blockIndent));
    idx += 1;
  }

  if (blockIndent === undefined) {
    return { value: chomp === "keep" ? "\n" : "", nextLineIdx: idx };
  }

  let trailingEmpty = 0;
  while (collected.length > 0 && collected[collected.length - 1] === "") {
    collected.pop();
    trailingEmpty += 1;
  }

  let body: string;
  if (style === "|") {
    body = collected.join("\n");
  } else {
    let acc = "";
    let i = 0;
    while (i < collected.length) {
      const cur = collected[i]!;
      if (i === 0) {
        acc = cur;
        i += 1;
        continue;
      }
      if (cur === "") {
        let emptyCount = 0;
        const prevLine = collected[i - 1]!;
        while (i < collected.length && collected[i] === "") {
          emptyCount += 1;
          i += 1;
        }
        const nextLine = collected[i];
        const aroundIndented =
          prevLine.startsWith(" ") || (nextLine !== undefined && nextLine.startsWith(" "));
        acc += "\n".repeat(aroundIndented ? emptyCount + 1 : emptyCount);
        if (nextLine !== undefined) {
          acc += nextLine;
          i += 1;
        }
        continue;
      }
      const prev = collected[i - 1]!;
      if (cur.startsWith(" ") || prev.startsWith(" ")) {
        acc += `\n${cur}`;
      } else {
        acc += ` ${cur}`;
      }
      i += 1;
    }
    body = acc;
  }

  if (collected.length === 0) {
    return {
      value: chomp === "keep" ? "\n".repeat(trailingEmpty) : "",
      nextLineIdx: idx,
    };
  }

  const suffix =
    chomp === "strip"
      ? ""
      : chomp === "keep"
        ? "\n".repeat(1 + trailingEmpty)
        : "\n";
  return { value: body + suffix, nextLineIdx: idx };
}

export function parseYamlCatalog(
  rawInput: string,
  sourceLabel?: string,
): ParsedCatalogDocument {
  const cleaned = stripUtf8Bom(rawInput).replace(/\r\n?/g, "\n");
  const rawLines = cleaned.split("\n");

  const tokens: Array<
    | { kind: "entry"; lineNo: number; indent: number; key: string; rawValue: string; rawLineIdx: number }
    | { kind: "flow_root"; lineNo: number; rawValue: string }
  > = [];

  let docEnded = false;
  let lineIdx = 0;
  while (lineIdx < rawLines.length) {
    const rawLine = rawLines[lineIdx]!;
    const lineNo = lineIdx + 1;
    let indent = 0;
    while (indent < rawLine.length && rawLine[indent] === " ") indent += 1;
    if (rawLine[indent] === "\t") {
      failFormat("yaml", "tab characters are not allowed for YAML indentation.", sourceLabel, lineNo);
    }
    const rest = rawLine.slice(indent);
    const trimmed = rest.trim();
    if (trimmed.length === 0 || trimmed.startsWith("#")) {
      lineIdx += 1;
      continue;
    }
    if (indent === 0 && (trimmed === "---" || trimmed.startsWith("--- "))) {
      if (tokens.length > 0) {
        failFormat("yaml", "multiple YAML documents in one catalog file are not supported.", sourceLabel, lineNo);
      }
      docEnded = false;
      lineIdx += 1;
      continue;
    }
    if (indent === 0 && (trimmed === "..." || trimmed.startsWith("... "))) {
      docEnded = true;
      lineIdx += 1;
      continue;
    }
    if (docEnded) {
      failFormat("yaml", "unexpected content after YAML document end marker \"...\".", sourceLabel, lineNo);
    }
    if (indent === 0 && tokens.length === 0 && trimmed.startsWith("{") && trimmed.endsWith("}")) {
      tokens.push({ kind: "flow_root", lineNo, rawValue: stripYamlInlineComment(trimmed) });
      lineIdx += 1;
      continue;
    }

    const { key, rawValue } = splitYamlKeyValue(rest, sourceLabel, lineNo);
    if (rawValue.startsWith("|") || rawValue.startsWith(">")) {
      const block = parseYamlBlockScalar(rawValue, indent, rawLines, lineIdx + 1, sourceLabel, lineNo);
      tokens.push({
        kind: "entry",
        lineNo,
        indent,
        key,
        rawValue: JSON.stringify(block.value),
        rawLineIdx: lineIdx,
      });
      lineIdx = block.nextLineIdx;
      continue;
    }

    tokens.push({ kind: "entry", lineNo, indent, key, rawValue, rawLineIdx: lineIdx });
    lineIdx += 1;
  }

  if (tokens.length === 0) {
    return { kind: "single", tree: {} };
  }

  if (tokens.length === 1 && tokens[0]!.kind === "flow_root") {
    const flowRoot = parseYamlFlowMap(tokens[0]!.rawValue, sourceLabel, tokens[0]!.lineNo);
    return normalizeParsedRoot(flowRoot, "yaml", sourceLabel);
  }

  const entryTokens = tokens.filter(
    (tok): tok is Extract<(typeof tokens)[number], { kind: "entry" }> => tok.kind === "entry",
  );
  if (entryTokens.length !== tokens.length) {
    failFormat("yaml", "cannot mix root flow mapping with block mappings.", sourceLabel);
  }

  let cursor = 0;
  const parseBlock = (expectedIndent: number, isRoot: boolean): Record<string, unknown> => {
    const map: Record<string, unknown> = Object.create(null);
    while (cursor < entryTokens.length) {
      const tok = entryTokens[cursor]!;
      if (tok.indent < expectedIndent) {
        break;
      }
      if (tok.indent > expectedIndent) {
        failFormat(
          "yaml",
          `unexpected indentation (${tok.indent} spaces, expected ${expectedIndent}).`,
          sourceLabel,
          tok.lineNo,
        );
      }
      if (Object.prototype.hasOwnProperty.call(map, tok.key)) {
        failFormat("yaml", `duplicate key "${tok.key}".`, sourceLabel, tok.lineNo);
      }
      cursor += 1;

      if (tok.rawValue.length === 0) {
        const next = entryTokens[cursor];
        if (!next || next.indent <= expectedIndent) {
          failFormat(
            "yaml",
            `key "${tok.key}" has an empty value; use "" for an empty string or indent nested keys.`,
            sourceLabel,
            tok.lineNo,
          );
        }
        map[tok.key] = parseBlock(next.indent, false);
      } else {
        map[tok.key] = parseYamlInlineValue(tok.key, tok.rawValue, isRoot, sourceLabel, tok.lineNo);
      }
    }
    return map;
  };

  const rootIndent = entryTokens[0]!.indent;
  const rootMap = parseBlock(rootIndent, true);
  if (cursor < entryTokens.length) {
    const stray = entryTokens[cursor]!;
    failFormat("yaml", `unexpected indentation at key "${stray.key}".`, sourceLabel, stray.lineNo);
  }

  return normalizeParsedRoot(rootMap, "yaml", sourceLabel);
}

// ---------------------------------------------------------------------------
// TOML Catalog Parser
// ---------------------------------------------------------------------------

class TomlParser {
  private pos = 0;
  private line = 1;
  private readonly root: Record<string, unknown> = Object.create(null);
  private readonly definedTables = new Set<string>();
  private readonly inlineTables = new Set<string>();

  constructor(
    private readonly src: string,
    private readonly sourceLabel?: string,
  ) {}

  private fail(msg: string, line = this.line): never {
    failFormat("toml", msg, this.sourceLabel, line);
  }

  private peek(offset = 0): string | undefined {
    return this.src[this.pos + offset];
  }

  private advance(count = 1): void {
    for (let i = 0; i < count; i += 1) {
      if (this.src[this.pos] === "\n") this.line += 1;
      this.pos += 1;
    }
  }

  private skipHorizontalWs(): void {
    while (this.pos < this.src.length) {
      const ch = this.src[this.pos]!;
      if (ch === " " || ch === "\t") {
        this.pos += 1;
      } else {
        break;
      }
    }
  }

  private skipWsAndComments(): void {
    while (this.pos < this.src.length) {
      const ch = this.src[this.pos]!;
      if (ch === " " || ch === "\t" || ch === "\n") {
        this.advance();
      } else if (ch === "#") {
        while (this.pos < this.src.length && this.src[this.pos] !== "\n") {
          this.pos += 1;
        }
      } else {
        break;
      }
    }
  }

  private skipRestOfLine(): void {
    this.skipHorizontalWs();
    if (this.peek() === "#") {
      while (this.pos < this.src.length && this.src[this.pos] !== "\n") {
        this.pos += 1;
      }
    }
    if (this.pos < this.src.length) {
      if (this.peek() === "\n") {
        this.advance();
      } else {
        this.fail(`unexpected trailing token "${this.peek()}".`);
      }
    }
  }

  private parseBasicString(multiline: boolean): string {
    const startLine = this.line;
    this.advance(multiline ? 3 : 1);
    if (multiline && this.peek() === "\n") {
      this.advance();
    }

    let out = "";
    while (this.pos < this.src.length) {
      if (multiline) {
        if (this.peek(0) === '"' && this.peek(1) === '"' && this.peek(2) === '"') {
          let quoteRun = 0;
          while (this.peek(quoteRun) === '"') quoteRun += 1;
          if (quoteRun > 5) {
            this.fail("too many consecutive quotes in multiline basic string.", startLine);
          }
          const extra = quoteRun - 3;
          out += '"'.repeat(extra);
          this.advance(quoteRun);
          return out;
        }
      } else {
        if (this.peek() === '"') {
          this.advance();
          return out;
        }
        if (this.peek() === "\n") {
          this.fail("unclosed single-line basic string.", startLine);
        }
      }

      const ch = this.peek()!;
      if (ch === "\\") {
        this.advance();
        if (multiline) {
          let look = 0;
          while (this.peek(look) === " " || this.peek(look) === "\t") look += 1;
          if (this.peek(look) === "\n") {
            this.advance(look + 1);
            while (
              this.peek() === " " ||
              this.peek() === "\t" ||
              this.peek() === "\n"
            ) {
              this.advance();
            }
            continue;
          }
        }
        const esc = this.peek();
        if (esc === undefined) {
          this.fail("unterminated escape sequence.", startLine);
        }
        this.advance();
        switch (esc) {
          case '"':
            out += '"';
            break;
          case "\\":
            out += "\\";
            break;
          case "b":
            out += "\b";
            break;
          case "f":
            out += "\f";
            break;
          case "n":
            out += "\n";
            break;
          case "r":
            out += "\r";
            break;
          case "t":
            out += "\t";
            break;
          case "e":
            out += "\x1b";
            break;
          case "u": {
            const hex = this.src.slice(this.pos, this.pos + 4);
            if (hex.length !== 4) this.fail("incomplete \\uXXXX escape.");
            out += decodeUnicodeCodePoint(hex, "toml", this.sourceLabel, this.line);
            this.advance(4);
            break;
          }
          case "U": {
            const hex = this.src.slice(this.pos, this.pos + 8);
            if (hex.length !== 8) this.fail("incomplete \\UXXXXXXXX escape.");
            out += decodeUnicodeCodePoint(hex, "toml", this.sourceLabel, this.line);
            this.advance(8);
            break;
          }
          default:
            this.fail(`unsupported TOML escape "\\${esc}".`);
        }
        continue;
      }

      out += ch;
      this.advance();
    }

    this.fail("unclosed TOML basic string.", startLine);
  }

  private parseLiteralString(multiline: boolean): string {
    const startLine = this.line;
    this.advance(multiline ? 3 : 1);
    if (multiline && this.peek() === "\n") {
      this.advance();
    }

    let out = "";
    while (this.pos < this.src.length) {
      if (multiline) {
        if (this.peek(0) === "'" && this.peek(1) === "'" && this.peek(2) === "'") {
          let quoteRun = 0;
          while (this.peek(quoteRun) === "'") quoteRun += 1;
          if (quoteRun > 5) {
            this.fail("too many consecutive quotes in multiline literal string.", startLine);
          }
          const extra = quoteRun - 3;
          out += "'".repeat(extra);
          this.advance(quoteRun);
          return out;
        }
      } else {
        if (this.peek() === "'") {
          this.advance();
          return out;
        }
        if (this.peek() === "\n") {
          this.fail("unclosed single-line literal string.", startLine);
        }
      }
      out += this.peek()!;
      this.advance();
    }

    this.fail("unclosed TOML literal string.", startLine);
  }

  private parseKeySegment(): string {
    this.skipHorizontalWs();
    const ch = this.peek();
    if (ch === '"') {
      if (this.peek(1) === '"' && this.peek(2) === '"') {
        this.fail("multiline strings cannot be used as TOML keys.");
      }
      return this.parseBasicString(false);
    }
    if (ch === "'") {
      if (this.peek(1) === "'" && this.peek(2) === "'") {
        this.fail("multiline strings cannot be used as TOML keys.");
      }
      return this.parseLiteralString(false);
    }
    const start = this.pos;
    while (this.pos < this.src.length && /[A-Za-z0-9_-]/.test(this.src[this.pos]!)) {
      this.pos += 1;
    }
    if (this.pos === start) {
      this.fail(`expected TOML key segment, got "${ch ?? "EOF"}".`);
    }
    return this.src.slice(start, this.pos);
  }

  private parseKeyPath(): string[] {
    const segments = [this.parseKeySegment()];
    while (true) {
      this.skipHorizontalWs();
      if (this.peek() === ".") {
        this.advance();
        segments.push(this.parseKeySegment());
      } else {
        break;
      }
    }
    return segments;
  }

  private parseInlineTable(): Record<string, unknown> {
    const tableLine = this.line;
    this.advance(); // '{'
    const out: Record<string, unknown> = Object.create(null);

    this.skipWsAndComments();
    if (this.peek() === "}") {
      this.advance();
      return out;
    }

    while (this.pos < this.src.length) {
      this.skipWsAndComments();
      if (this.peek() === "}") {
        this.advance();
        return out;
      }
      const keyPath = this.parseKeyPath();
      this.skipHorizontalWs();
      if (this.peek() !== "=") {
        this.fail(`expected "=" after key "${keyPath.join(".")}" in inline table.`);
      }
      this.advance();
      this.skipHorizontalWs();
      const val = this.parseValue(keyPath, false);
      setNestedPath(out, keyPath, val, "toml", this.sourceLabel, this.line);

      this.skipWsAndComments();
      if (this.peek() === ",") {
        this.advance();
        continue;
      }
      if (this.peek() === "}") {
        this.advance();
        return out;
      }
      this.fail("expected \",\" or \"}\" inside TOML inline table.", tableLine);
    }

    this.fail("unclosed TOML inline table.", tableLine);
  }

  private parseValue(fullPath: readonly string[], isTopLevelVersion: boolean): unknown {
    const ch = this.peek();
    if (ch === undefined || ch === "\n" || ch === "#") {
      this.fail(`missing value for key "${fullPath.join(".")}".`);
    }
    if (ch === '"') {
      const multi = this.peek(1) === '"' && this.peek(2) === '"';
      return this.parseBasicString(multi);
    }
    if (ch === "'") {
      const multi = this.peek(1) === "'" && this.peek(2) === "'";
      return this.parseLiteralString(multi);
    }
    if (ch === "{") {
      return this.parseInlineTable();
    }
    if (ch === "[") {
      this.fail(
        `key "${fullPath.join(".")}" has unsupported array value (expected string or table).`,
      );
    }

    const start = this.pos;
    while (
      this.pos < this.src.length &&
      !/[\s#,}\]]/.test(this.src[this.pos]!)
    ) {
      this.pos += 1;
    }
    const token = this.src.slice(start, this.pos);
    if (isTopLevelVersion && /^\d+$/.test(token)) {
      return Number(token);
    }
    this.fail(
      `key "${fullPath.join(".")}" has non-string value "${token}" (TOML i18n messages must be quoted strings).`,
    );
  }

  private ensureTable(path: readonly string[], explicitHeader: boolean): void {
    const joined = path.join("\u0000");
    if (explicitHeader) {
      if (this.definedTables.has(joined) || this.inlineTables.has(joined)) {
        this.fail(`duplicate TOML table "[${path.join(".")}]".`);
      }
      this.definedTables.add(joined);
    }

    let cursor = this.root;
    for (let i = 0; i < path.length; i += 1) {
      const prefixKey = path.slice(0, i + 1).join("\u0000");
      if (this.inlineTables.has(prefixKey)) {
        this.fail(`cannot extend closed inline table "${path.slice(0, i + 1).join(".")}".`);
      }
      const seg = path[i]!;
      const existing = Object.prototype.hasOwnProperty.call(cursor, seg) ? cursor[seg] : undefined;
      if (existing === undefined) {
        const child: Record<string, unknown> = Object.create(null);
        cursor[seg] = child;
        cursor = child;
      } else if (isPlainRecord(existing)) {
        cursor = existing;
      } else {
        this.fail(`table "${path.slice(0, i + 1).join(".")}" conflicts with an existing string value.`);
      }
    }
  }

  public parse(): Record<string, unknown> {
    let currentTable: string[] = [];

    while (this.pos < this.src.length) {
      this.skipWsAndComments();
      if (this.pos >= this.src.length) break;

      if (this.peek() === "[") {
        const lineNo = this.line;
        if (this.peek(1) === "[") {
          this.fail("TOML array-of-tables \"[[...]]\" is not supported in i18n catalogs.", lineNo);
        }
        this.advance(); // '['
        const tablePath = this.parseKeyPath();
        this.skipHorizontalWs();
        if (this.peek() !== "]") {
          this.fail("expected closing \"]\" for TOML table header.", lineNo);
        }
        this.advance(); // ']'
        this.ensureTable(tablePath, true);
        currentTable = tablePath;
        this.skipRestOfLine();
        continue;
      }

      const lineNo = this.line;
      const relKey = this.parseKeyPath();
      this.skipHorizontalWs();
      if (this.peek() !== "=") {
        this.fail(`expected "=" after key "${relKey.join(".")}".`, lineNo);
      }
      this.advance(); // '='
      this.skipHorizontalWs();

      const fullPath = [...currentTable, ...relKey];
      for (let i = 1; i < fullPath.length; i += 1) {
        const prefixKey = fullPath.slice(0, i).join("\u0000");
        if (this.inlineTables.has(prefixKey)) {
          this.fail(
            `cannot add keys to inline table "${fullPath.slice(0, i).join(".")}".`,
            lineNo,
          );
        }
      }

      const isTopVersion = fullPath.length === 1 && fullPath[0] === "_version";
      const val = this.parseValue(fullPath, isTopVersion);
      if (isPlainRecord(val)) {
        this.inlineTables.add(fullPath.join("\u0000"));
      }
      setNestedPath(this.root, fullPath, val, "toml", this.sourceLabel, lineNo);
      this.skipRestOfLine();
    }

    return this.root;
  }
}

export function parseTomlCatalog(
  rawInput: string,
  sourceLabel?: string,
): ParsedCatalogDocument {
  const cleaned = stripUtf8Bom(rawInput).replace(/\r\n?/g, "\n");
  const parser = new TomlParser(cleaned, sourceLabel);
  return normalizeParsedRoot(parser.parse(), "toml", sourceLabel);
}

export function parseJsonCatalog(
  rawInput: string,
  sourceLabel?: string,
): ParsedCatalogDocument {
  const cleaned = stripUtf8Bom(rawInput);
  if (cleaned.trim().length === 0) {
    failFormat(
      "json",
      'file is empty (expected a JSON object such as "{}").',
      sourceLabel,
    );
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(cleaned);
  } catch (err) {
    failFormat(
      "json",
      err instanceof Error ? err.message : String(err),
      sourceLabel,
    );
  }
  assertNoDuplicateJsonObjectKeys(cleaned, sourceLabel);
  return normalizeParsedRoot(parsed, "json", sourceLabel);
}

export function parseCatalogContent(
  rawInput: string,
  format: CatalogFormat,
  sourceLabel?: string,
): ParsedCatalogDocument {
  switch (format) {
    case "json":
      return parseJsonCatalog(rawInput, sourceLabel);
    case "yaml":
      return parseYamlCatalog(rawInput, sourceLabel);
    case "toml":
      return parseTomlCatalog(rawInput, sourceLabel);
  }
}
