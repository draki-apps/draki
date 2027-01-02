import { readdir, readFile } from "node:fs/promises";
import { extname, join, resolve } from "node:path";
import { compile, type CompileOptions } from "@mdx-js/mdx";
import remarkFrontmatter from "remark-frontmatter";
import remarkGfm from "remark-gfm";
import { parse as parseYaml } from "yaml";

type MdxPluggableList = NonNullable<CompileOptions["remarkPlugins"]>;

export interface CompileMdxOptions {
  /** Source file path for diagnostics. */
  filepath?: string;
  /** JSX automatic runtime import source (defaults to `"@draki/core"`). */
  jsxImportSource?: string;
  /** MDX component provider import source (defaults to `"@draki/mdx"`). */
  providerImportSource?: string;
  /** Enable GitHub Flavored Markdown via `remark-gfm` (default: `true`). */
  gfm?: boolean;
  /** Enable YAML / TOML frontmatter parsing via `remark-frontmatter` (default: `true`). */
  frontmatter?: boolean;
  /** Additional custom remark plugins. */
  remarkPlugins?: MdxPluggableList;
  /** Additional custom rehype plugins. */
  rehypePlugins?: MdxPluggableList;
  /** Emit JSX development metadata (default: `false`). */
  development?: boolean;
}

export interface CompiledMdx {
  /** Compiled ESM JavaScript ready for `@draki/core` compile-time partial evaluation. */
  code: string;
  /** Parsed frontmatter object if YAML/TOML frontmatter was present. */
  frontmatter?: Record<string, unknown>;
  /** Sorted unique fenced code block language tags discovered in the MDX document. */
  languages: string[];
}

interface MdxJsxAttributeNode {
  type: string;
  name?: string;
  value?:
    | string
    | null
    | {
        type?: string;
        value?: string;
      };
}

interface MdastNode {
  type: string;
  name?: string | null;
  attributes?: MdxJsxAttributeNode[];
  value?: string;
  lang?: string | null;
  meta?: string | null;
  data?: Record<string, unknown>;
  children?: MdastNode[];
}

const UNSAFE_OBJECT_KEYS = new Set(["__proto__", "constructor", "prototype"]);

const PROSE_HTML_TAGS = new Set([
  "p",
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "blockquote",
  "ul",
  "ol",
  "li",
  "table",
  "thead",
  "tbody",
  "tfoot",
  "tr",
  "th",
  "td",
  "pre",
  "code",
  "em",
  "strong",
  "del",
  "a",
  "hr",
  "br",
  "img",
  "input",
]);

function setSafeProperty(target: Record<string, unknown>, key: string, value: unknown): void {
  if (!key || UNSAFE_OBJECT_KEYS.has(key)) return;
  Object.defineProperty(target, key, {
    value,
    enumerable: true,
    writable: true,
    configurable: true,
  });
}

function unescapeTomlBasicString(raw: string): string {
  const firstBackslash = raw.indexOf("\\");
  if (firstBackslash === -1) return raw;
  let out = "";
  let flushStart = 0;
  for (let i = firstBackslash; i < raw.length; i++) {
    if (raw[i] === "\\" && i + 1 < raw.length) {
      if (i > flushStart) out += raw.slice(flushStart, i);
      const next = raw[i + 1]!;
      if (next === "n") out += "\n";
      else if (next === "t") out += "\t";
      else if (next === "r") out += "\r";
      else if (next === "b") out += "\b";
      else if (next === "f") out += "\f";
      else if (next === '"' || next === "\\") out += next;
      else if (next === "u" && i + 5 < raw.length) {
        const hex = raw.slice(i + 2, i + 6);
        const cp = Number.parseInt(hex, 16);
        if (/^[0-9a-fA-F]{4}$/.test(hex) && !(cp >= 0xd800 && cp <= 0xdfff)) {
          out += String.fromCodePoint(cp);
          i += 5;
          flushStart = i + 1;
          continue;
        }
        out += next;
      } else if (next === "U" && i + 9 < raw.length) {
        const hex = raw.slice(i + 2, i + 10);
        const cp = Number.parseInt(hex, 16);
        if (/^[0-9a-fA-F]{8}$/.test(hex) && cp <= 0x10ffff && !(cp >= 0xd800 && cp <= 0xdfff)) {
          out += String.fromCodePoint(cp);
          i += 9;
          flushStart = i + 1;
          continue;
        }
        out += next;
      } else if (next === "\n" || next === "\r") {
        // TOML multiline basic string line-ending backslash trims trailing whitespace/newlines.
        let skip = i + 1;
        while (
          skip < raw.length &&
          (raw[skip] === " " || raw[skip] === "\t" || raw[skip] === "\r" || raw[skip] === "\n")
        ) {
          skip++;
        }
        i = skip - 1;
        flushStart = skip;
        continue;
      } else {
        out += next;
      }
      i++;
      flushStart = i + 1;
    }
  }
  return flushStart < raw.length ? out + raw.slice(flushStart) : out;
}

/**
 * Strips `#` comments outside quoted strings (respecting TOML basic `"..."` / `"""..."""`
 * backslash escapes and literal `'...'` / `'''...'''` unescaped strings) and splits logical
 * top-level statements across multi-line arrays `[...]` and inline tables `{...}`.
 */
function extractTomlStatements(raw: string): string[] {
  const statements: string[] = [];
  let current = "";
  let quote: '"' | "'" | '"""' | "'''" | null = null;
  let escape = false;
  let bracketDepth = 0;
  let braceDepth = 0;

  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i]!;

    if (quote !== null) {
      const isBasic = quote === '"' || quote === '"""';
      if (escape) {
        current += ch;
        escape = false;
        continue;
      }
      if (isBasic && ch === "\\") {
        current += ch;
        escape = true;
        continue;
      }
      if (quote.length === 3) {
        if (raw.slice(i, i + 3) === quote) {
          current += quote;
          i += 2;
          quote = null;
          continue;
        }
      } else if (ch === quote) {
        current += ch;
        quote = null;
        continue;
      }
      current += ch;
      continue;
    }

    if (ch === "#") {
      while (i < raw.length && raw[i] !== "\n") i++;
      if (bracketDepth === 0 && braceDepth === 0) {
        const trimmed = current.trim();
        if (trimmed) statements.push(trimmed);
        current = "";
      } else {
        current += "\n";
      }
      continue;
    }

    if (ch === '"' || ch === "'") {
      const triple = raw.slice(i, i + 3);
      if (triple === '"""' || triple === "'''") {
        quote = triple;
        current += triple;
        i += 2;
      } else {
        quote = ch;
        current += ch;
      }
      continue;
    }

    if (ch === "[") {
      bracketDepth++;
      current += ch;
      continue;
    }
    if (ch === "]") {
      if (bracketDepth > 0) bracketDepth--;
      current += ch;
      continue;
    }
    if (ch === "{") {
      braceDepth++;
      current += ch;
      continue;
    }
    if (ch === "}") {
      if (braceDepth > 0) braceDepth--;
      current += ch;
      continue;
    }

    if ((ch === "\n" || ch === "\r") && bracketDepth === 0 && braceDepth === 0) {
      const trimmed = current.trim();
      if (trimmed) statements.push(trimmed);
      current = "";
      continue;
    }

    current += ch;
  }

  const tail = current.trim();
  if (tail) statements.push(tail);
  return statements;
}

function splitTomlTopLevel(raw: string, separator: string): string[] {
  const parts: string[] = [];
  let quote: '"' | "'" | '"""' | "'''" | null = null;
  let escape = false;
  let bracketDepth = 0;
  let braceDepth = 0;
  let start = 0;

  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i]!;
    if (quote !== null) {
      const isBasic = quote === '"' || quote === '"""';
      if (escape) {
        escape = false;
        continue;
      }
      if (isBasic && ch === "\\") {
        escape = true;
        continue;
      }
      if (quote.length === 3) {
        if (raw.slice(i, i + 3) === quote) {
          i += 2;
          quote = null;
        }
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }

    if (ch === '"' || ch === "'") {
      const triple = raw.slice(i, i + 3);
      if (triple === '"""' || triple === "'''") {
        quote = triple;
        i += 2;
      } else {
        quote = ch;
      }
      continue;
    }

    if (ch === "[") {
      bracketDepth++;
      continue;
    }
    if (ch === "]") {
      if (bracketDepth > 0) bracketDepth--;
      continue;
    }
    if (ch === "{") {
      braceDepth++;
      continue;
    }
    if (ch === "}") {
      if (braceDepth > 0) braceDepth--;
      continue;
    }

    if (bracketDepth === 0 && braceDepth === 0 && ch === separator) {
      parts.push(raw.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(raw.slice(start));
  return parts;
}

function parseTomlKeySegments(rawKey: string): string[] {
  return splitTomlTopLevel(rawKey, ".")
    .map((seg) => {
      const t = seg.trim();
      if (t.startsWith('"') && t.endsWith('"') && t.length >= 2) {
        return unescapeTomlBasicString(t.slice(1, -1));
      }
      if (t.startsWith("'") && t.endsWith("'") && t.length >= 2) {
        return t.slice(1, -1);
      }
      return t;
    })
    .filter((seg) => seg.length > 0 && !UNSAFE_OBJECT_KEYS.has(seg));
}

function ensureNestedTable(
  root: Record<string, unknown>,
  path: readonly string[],
): Record<string, unknown> {
  let cursor = root;
  for (const seg of path) {
    const existing = Object.prototype.hasOwnProperty.call(cursor, seg) ? cursor[seg] : undefined;
    if (existing && typeof existing === "object" && !Array.isArray(existing)) {
      cursor = existing as Record<string, unknown>;
    } else {
      const created: Record<string, unknown> = {};
      setSafeProperty(cursor, seg, created);
      cursor = created;
    }
  }
  return cursor;
}

function parseSimpleTomlValue(raw: string): unknown {
  const trimmed = raw.trim();
  if (trimmed === "true") return true;
  if (trimmed === "false") return false;
  if (trimmed === "nan" || trimmed === "+nan" || trimmed === "-nan") return null;
  if (trimmed === "inf" || trimmed === "+inf" || trimmed === "-inf") return null;

  if (trimmed.startsWith('"""') && trimmed.endsWith('"""') && trimmed.length >= 6) {
    const inner = trimmed.slice(3, -3).replace(/^\r?\n/, "");
    return unescapeTomlBasicString(inner);
  }
  if (trimmed.startsWith("'''") && trimmed.endsWith("'''") && trimmed.length >= 6) {
    return trimmed.slice(3, -3).replace(/^\r?\n/, "");
  }
  if (trimmed.startsWith('"') && trimmed.endsWith('"') && trimmed.length >= 2) {
    return unescapeTomlBasicString(trimmed.slice(1, -1));
  }
  // Per TOML spec, single-quoted literal strings perform zero backslash escaping.
  if (trimmed.startsWith("'") && trimmed.endsWith("'") && trimmed.length >= 2) {
    return trimmed.slice(1, -1);
  }

  if (/^[+-]?0x[0-9a-fA-F](?:_?[0-9a-fA-F])*$/.test(trimmed)) {
    return Number.parseInt(trimmed.replace(/_/g, ""), 16);
  }
  if (/^[+-]?0o[0-7](?:_?[0-7])*$/.test(trimmed)) {
    const clean = trimmed.replace(/_/g, "");
    const sign = clean.startsWith("-") ? -1 : 1;
    return sign * Number.parseInt(clean.replace(/^[+-]?0o/, ""), 8);
  }
  if (/^[+-]?0b[01](?:_?[01])*$/.test(trimmed)) {
    const clean = trimmed.replace(/_/g, "");
    const sign = clean.startsWith("-") ? -1 : 1;
    return sign * Number.parseInt(clean.replace(/^[+-]?0b/, ""), 2);
  }
  if (/^[+-]?\d(?:_?\d)*$/.test(trimmed)) {
    return Number.parseInt(trimmed.replace(/_/g, ""), 10);
  }
  if (/^[+-]?\d(?:_?\d)*(?:\.\d(?:_?\d)*)?(?:[eE][+-]?\d(?:_?\d)*)?$/.test(trimmed)) {
    const num = Number.parseFloat(trimmed.replace(/_/g, ""));
    if (Number.isFinite(num)) return num;
  }

  if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
    const inner = trimmed.slice(1, -1).trim();
    if (!inner) return [];
    return splitTomlTopLevel(inner, ",")
      .map((part) => part.trim())
      .filter((part) => part.length > 0)
      .map((part) => parseSimpleTomlValue(part));
  }

  if (trimmed.startsWith("{") && trimmed.endsWith("}")) {
    const obj: Record<string, unknown> = {};
    const inner = trimmed.slice(1, -1).trim();
    if (!inner) return obj;
    for (const entry of splitTomlTopLevel(inner, ",")) {
      const clean = entry.trim();
      if (!clean) continue;
      const eqParts = splitTomlTopLevel(clean, "=");
      if (eqParts.length < 2) continue;
      const keySegs = parseTomlKeySegments(eqParts[0]!);
      if (keySegs.length === 0) continue;
      const val = parseSimpleTomlValue(eqParts.slice(1).join("="));
      const parent = ensureNestedTable(obj, keySegs.slice(0, -1));
      setSafeProperty(parent, keySegs[keySegs.length - 1]!, val);
    }
    return obj;
  }

  return trimmed;
}

function parseSimpleTomlFrontmatter(raw: string): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  let activeTable = out;

  for (const stmt of extractTomlStatements(raw)) {
    if (stmt.startsWith("[[") && stmt.endsWith("]]") && stmt.length > 4) {
      const segs = parseTomlKeySegments(stmt.slice(2, -2));
      if (segs.length === 0) continue;
      const parent = ensureNestedTable(out, segs.slice(0, -1));
      const last = segs[segs.length - 1]!;
      const existing = Object.prototype.hasOwnProperty.call(parent, last)
        ? parent[last]
        : undefined;
      let arr: Array<Record<string, unknown>>;
      if (Array.isArray(existing)) {
        arr = existing as Array<Record<string, unknown>>;
      } else {
        arr = [];
        setSafeProperty(parent, last, arr);
      }
      const item: Record<string, unknown> = {};
      arr.push(item);
      activeTable = item;
      continue;
    }

    if (stmt.startsWith("[") && stmt.endsWith("]") && stmt.length > 2) {
      const segs = parseTomlKeySegments(stmt.slice(1, -1));
      if (segs.length > 0) {
        activeTable = ensureNestedTable(out, segs);
      }
      continue;
    }

    const eqParts = splitTomlTopLevel(stmt, "=");
    if (eqParts.length < 2) continue;
    const keySegs = parseTomlKeySegments(eqParts[0]!);
    if (keySegs.length === 0) continue;
    const val = parseSimpleTomlValue(eqParts.slice(1).join("="));
    const parent = ensureNestedTable(activeTable, keySegs.slice(0, -1));
    setSafeProperty(parent, keySegs[keySegs.length - 1]!, val);
  }

  return out;
}

/**
 * Fallback Unicode-preserving line-level YAML key/value extractor used only if `yaml.parse`
 * throws on slightly malformed YAML (e.g. unquoted colons in values).
 */
function parseFallbackYamlLines(raw: string): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const colon = trimmed.indexOf(":");
    if (colon <= 0) continue;
    let key = trimmed.slice(0, colon).trim();
    if (
      (key.startsWith('"') && key.endsWith('"') && key.length >= 2) ||
      (key.startsWith("'") && key.endsWith("'") && key.length >= 2)
    ) {
      key = key.slice(1, -1);
    }
    let valRaw = trimmed.slice(colon + 1).trim();
    if (
      (valRaw.startsWith('"') && valRaw.endsWith('"') && valRaw.length >= 2) ||
      (valRaw.startsWith("'") && valRaw.endsWith("'") && valRaw.length >= 2)
    ) {
      valRaw = valRaw.slice(1, -1);
      setSafeProperty(out, key, valRaw);
    } else if (valRaw === "true") {
      setSafeProperty(out, key, true);
    } else if (valRaw === "false") {
      setSafeProperty(out, key, false);
    } else if (valRaw === "null" || valRaw === "~") {
      setSafeProperty(out, key, null);
    } else if (/^[+-]?\d+(?:\.\d+)?$/.test(valRaw)) {
      setSafeProperty(out, key, Number(valRaw));
    } else {
      setSafeProperty(out, key, valRaw);
    }
  }
  return out;
}

/**
 * Recursively sanitizes a frontmatter value into a JSON-compatible tree while preserving
 * all Unicode keys (CJK, Emoji, accented Latin, Arabic, Cyrillic, combining marks)
 * and stripping unsafe prototype-pollution keys (`__proto__`, `constructor`, `prototype`)
 * at every depth.
 */
function sanitizeFrontmatterValue(val: unknown): unknown {
  if (val === null || val === undefined) return null;
  const t = typeof val;
  if (t === "string" || t === "boolean") return val;
  if (t === "number") return Number.isFinite(val as number) ? val : null;
  if (t === "bigint") return String(val);
  if (val instanceof Date) {
    return Number.isNaN(val.getTime()) ? null : val.toISOString();
  }
  if (Array.isArray(val)) {
    return val.map((item) => (item === undefined ? null : sanitizeFrontmatterValue(item)));
  }
  if (val instanceof Map) {
    const out: Record<string, unknown> = {};
    for (const [k, v] of val.entries()) {
      if (v === undefined) continue;
      setSafeProperty(out, String(k), sanitizeFrontmatterValue(v));
    }
    return out;
  }
  if (t === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(val as Record<string, unknown>)) {
      if (v === undefined || typeof v === "function" || typeof v === "symbol") continue;
      setSafeProperty(out, k, sanitizeFrontmatterValue(v));
    }
    return out;
  }
  return undefined;
}

function normalizeJsonCompatibleRecord(
  record: Record<string, unknown>,
): Record<string, unknown> {
  const cleaned = sanitizeFrontmatterValue(record);
  if (cleaned && typeof cleaned === "object" && !Array.isArray(cleaned)) {
    return cleaned as Record<string, unknown>;
  }
  return {};
}

interface ActiveFenceState {
  char: "`" | "~";
  len: number;
}

const BLOCKQUOTE_PREFIX_RE = /^((?:[ \t]*>[ \t]?)*)/;
const LIST_MARKER_PREFIX_RE = /^([ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]+)/;
const OPENING_FENCE_RE = /^([ \t]{0,3})(`{3,}|~{3,})([^\r\n]*)$/;

function splitContainerPrefixForFence(
  line: string,
  allowListMarker: boolean,
): { prefix: string; rest: string } {
  const bq = BLOCKQUOTE_PREFIX_RE.exec(line)?.[1] ?? "";
  let prefix = bq;
  let rest = line.slice(bq.length);
  if (allowListMarker) {
    const lm = LIST_MARKER_PREFIX_RE.exec(rest)?.[1];
    if (lm) {
      prefix += lm;
      rest = rest.slice(lm.length);
    }
  }
  return { prefix, rest };
}

function isClosingFenceLine(line: string, active: ActiveFenceState): boolean {
  const { rest } = splitContainerPrefixForFence(line, false);
  const trimmedStart = rest.replace(/^[ \t]+/, "");
  if (!trimmedStart.startsWith(active.char)) return false;
  let count = 0;
  while (count < trimmedStart.length && trimmedStart[count] === active.char) {
    count++;
  }
  if (count < active.len) return false;
  for (let i = count; i < trimmedStart.length; i++) {
    const ch = trimmedStart[i];
    if (ch !== " " && ch !== "\t") return false;
  }
  return true;
}

/**
 * Splits a Markdown pipe row into raw cell contents (respecting `\|` escapes and `` `...` `` inline code),
 * returning `null` if the line does not contain any unescaped top-level pipe `|`.
 */
function splitPipeTableRow(rest: string): {
  hasLeadingPipe: boolean;
  hasTrailingPipe: boolean;
  cells: string[];
} | null {
  const trimmed = rest.trim();
  if (trimmed.length === 0) return null;

  const rawParts: string[] = [];
  let start = 0;
  let i = 0;
  let sawPipe = false;

  while (i < trimmed.length) {
    const ch = trimmed[i]!;
    if (ch === "\\" && i + 1 < trimmed.length) {
      i += 2;
      continue;
    }
    if (ch === "`") {
      let tickLen = 1;
      while (i + tickLen < trimmed.length && trimmed[i + tickLen] === "`") tickLen++;
      const closeIdx = trimmed.indexOf("`".repeat(tickLen), i + tickLen);
      if (closeIdx !== -1) {
        i = closeIdx + tickLen;
        continue;
      }
      i += tickLen;
      continue;
    }
    if (ch === "|") {
      sawPipe = true;
      rawParts.push(trimmed.slice(start, i));
      start = i + 1;
    }
    i++;
  }

  if (!sawPipe) return null;
  rawParts.push(trimmed.slice(start));

  const hasLeadingPipe = trimmed.startsWith("|");
  const hasTrailingPipe = trimmed.endsWith("|") && !trimmed.endsWith("\\|");
  let cells = rawParts;
  if (hasLeadingPipe && cells.length > 0) cells = cells.slice(1);
  if (hasTrailingPipe && cells.length > 0) cells = cells.slice(0, -1);
  return { hasLeadingPipe, hasTrailingPipe, cells };
}

const PIPE_DELIM_CELL_RE = /^\s*(:?)-{1,}(:?)\s*$/;

function parsePipeDelimiterCells(rest: string): string[] | null {
  const split = splitPipeTableRow(rest);
  if (!split || split.cells.length === 0) return null;
  const normalized: string[] = [];
  let sawDashCell = false;

  for (const rawCell of split.cells) {
    if (rawCell.trim().length === 0) {
      normalized.push("---");
      continue;
    }
    const m = PIPE_DELIM_CELL_RE.exec(rawCell);
    if (!m) return null;
    sawDashCell = true;
    normalized.push(`${m[1] ?? ""}---${m[2] ?? ""}`);
  }

  return sawDashCell ? normalized : null;
}

/**
 * Escapes non-JSX `<` comparisons (e.g. `<10ms`, `<= 5ms`, `<3`) and unbalanced `{` / `}`
 * inside a single pipe-table cell while preserving inline code `` `...` ``, valid balanced
 * `{expr}` interpolations, and valid inline `<Tag>...</Tag>` / `<Widget />` elements.
 */
function sanitizePipeCellContent(cell: string): string {
  if (!cell.includes("<") && !cell.includes("{") && !cell.includes("}")) {
    return cell;
  }

  // First check curly-brace balance outside inline code spans and quoted strings.
  let braceBalance = 0;
  let bracesBalanced = true;
  {
    let i = 0;
    let quote: string | null = null;
    while (i < cell.length) {
      const ch = cell[i]!;
      if (ch === "\\" && i + 1 < cell.length) {
        i += 2;
        continue;
      }
      if (!quote && ch === "`") {
        let tickLen = 1;
        while (i + tickLen < cell.length && cell[i + tickLen] === "`") tickLen++;
        const closeIdx = cell.indexOf("`".repeat(tickLen), i + tickLen);
        if (closeIdx !== -1) {
          i = closeIdx + tickLen;
          continue;
        }
        i += tickLen;
        continue;
      }
      if (quote) {
        if (ch === quote) quote = null;
        i++;
        continue;
      }
      if (ch === '"' || ch === "'") {
        quote = ch;
        i++;
        continue;
      }
      if (ch === "{") braceBalance++;
      else if (ch === "}") {
        braceBalance--;
        if (braceBalance < 0) bracesBalanced = false;
      }
      i++;
    }
    if (braceBalance !== 0) bracesBalanced = false;
  }

  let out = "";
  let i = 0;
  while (i < cell.length) {
    const ch = cell[i]!;
    if (ch === "\\" && i + 1 < cell.length) {
      out += cell.slice(i, i + 2);
      i += 2;
      continue;
    }
    if (ch === "`") {
      let tickLen = 1;
      while (i + tickLen < cell.length && cell[i + tickLen] === "`") tickLen++;
      const closeIdx = cell.indexOf("`".repeat(tickLen), i + tickLen);
      if (closeIdx !== -1) {
        out += cell.slice(i, closeIdx + tickLen);
        i = closeIdx + tickLen;
        continue;
      }
      out += "`".repeat(tickLen);
      i += tickLen;
      continue;
    }
    if (!bracesBalanced && (ch === "{" || ch === "}")) {
      out += `\\${ch}`;
      i++;
      continue;
    }
    if (ch === "<") {
      const rest = cell.slice(i);
      // Keep valid inline JSX/HTML tags (`<Tag ...>`, `</Tag>`, `<>`, `</>`) that close on this line.
      const isPlausibleTag =
        /^<\/?[A-Za-z_$][A-Za-z0-9_$.:-]*(?:[\s/>]|$)/.test(rest) ||
        rest.startsWith("<>") ||
        rest.startsWith("</>");
      const hasCloseBracket = rest.includes(">");
      if (!isPlausibleTag || !hasCloseBracket) {
        out += "\\<";
        i++;
        continue;
      }
    }
    out += ch;
    i++;
  }

  return out;
}

function sanitizePipeRowLine(bqPrefix: string, rest: string): string {
  const split = splitPipeTableRow(rest);
  if (!split || split.cells.length === 0) return `${bqPrefix}${rest}`;
  let changed = false;
  const nextCells = split.cells.map((c) => {
    const s = sanitizePipeCellContent(c);
    if (s !== c) changed = true;
    return s;
  });
  if (!changed) return `${bqPrefix}${rest}`;
  const lead = split.hasLeadingPipe ? "|" : "";
  const trail = split.hasTrailingPipe ? "|" : "";
  return `${bqPrefix}${lead}${nextCells.join("|")}${trail}`;
}

/**
 * Fence-aware MDX preprocessor:
 * 1. Preserves frontmatter (`---` / `+++`) and strips trailing whitespace on frontmatter fences.
 * 2. Strictly tracks nested code fences (`~~~~`, 4+ backticks, fences inside blockquotes/lists),
 *    repairing illegal backticks inside backtick-fence info strings so outer 4-backtick fences never break.
 * 3. Repairs mismatched GFM pipe-table delimiter column counts and escapes non-JSX `<` comparisons
 *    and unbalanced `{`/`}` braces inside pipe-table cells without touching fenced code blocks.
 */
function preprocessMdxSource(source: string): string {
  const normalized = source.includes("\r\n") ? source.replace(/\r\n/g, "\n") : source;
  const lines = normalized.split("\n");
  if (lines.length === 0) return normalized;

  // 1. Detect frontmatter block starting on line 0 (`---` or `+++`).
  let bodyStartIdx = 0;
  const firstTrimmed = lines[0]!.replace(/[ \t]+$/, "");
  if (firstTrimmed === "---" || firstTrimmed === "+++") {
    for (let i = 1; i < lines.length; i++) {
      if (lines[i]!.replace(/[ \t]+$/, "") === firstTrimmed) {
        lines[0] = firstTrimmed;
        lines[i] = firstTrimmed;
        bodyStartIdx = i + 1;
        break;
      }
    }
  }

  // 2. First pass: classify which lines are outside fenced code blocks (`~~~~`, ```` ```` ````, etc.).
  const isOutsideFence = new Uint8Array(lines.length);
  let activeFence: ActiveFenceState | null = null;

  for (let i = bodyStartIdx; i < lines.length; i++) {
    const line = lines[i]!;
    if (activeFence !== null) {
      if (isClosingFenceLine(line, activeFence)) {
        activeFence = null;
      }
      continue;
    }

    const { prefix, rest } = splitContainerPrefixForFence(line, true);
    const m = OPENING_FENCE_RE.exec(rest);
    if (m) {
      const indent = m[1]!;
      const fenceSeq = m[2]!;
      let info = m[3]!;
      const fenceChar = fenceSeq[0] as "`" | "~";
      if (fenceChar === "`" && info.includes("`")) {
        // CommonMark rejects backtick opening fences if the info string contains backticks.
        info = info.replace(/`([^`]*)`/g, '"$1"').replace(/`/g, "'");
        lines[i] = `${prefix}${indent}${fenceSeq}${info}`;
      }
      activeFence = { char: fenceChar, len: fenceSeq.length };
      continue;
    }

    isOutsideFence[i] = 1;
  }

  // 3. Second pass over lines outside code fences: repair malformed pipe-table delimiters & cells.
  let i = bodyStartIdx;
  while (i < lines.length) {
    if (isOutsideFence[i] !== 1) {
      i++;
      continue;
    }

    const line = lines[i]!;
    const bq = BLOCKQUOTE_PREFIX_RE.exec(line)?.[1] ?? "";
    const rest = line.slice(bq.length);

    // Check if `(i, i + 1)` forms a GFM pipe-table header + delimiter pair.
    if (i + 1 < lines.length && isOutsideFence[i + 1] === 1) {
      const nextLine = lines[i + 1]!;
      const nextBq = BLOCKQUOTE_PREFIX_RE.exec(nextLine)?.[1] ?? "";
      const nextRest = nextLine.slice(nextBq.length);

      if (bq.trim() === nextBq.trim()) {
        const headerSplit =
          parsePipeDelimiterCells(rest) === null ? splitPipeTableRow(rest) : null;
        const delimCells = headerSplit ? parsePipeDelimiterCells(nextRest) : null;

        if (headerSplit && headerSplit.cells.length > 0 && delimCells) {
          const targetCols = headerSplit.cells.length;
          if (delimCells.length !== targetCols || nextRest.includes("-")) {
            const fixedDelim: string[] = [];
            for (let c = 0; c < targetCols; c++) {
              fixedDelim.push(delimCells[c] ?? "---");
            }
            lines[i + 1] = `${nextBq}| ${fixedDelim.join(" | ")} |`;
          }
          lines[i] = sanitizePipeRowLine(bq, rest);

          let rowIdx = i + 2;
          while (rowIdx < lines.length && isOutsideFence[rowIdx] === 1) {
            const rLine = lines[rowIdx]!;
            const rBq = BLOCKQUOTE_PREFIX_RE.exec(rLine)?.[1] ?? "";
            const rRest = rLine.slice(rBq.length);
            if (rBq.trim() !== bq.trim() || splitPipeTableRow(rRest) === null) {
              break;
            }
            lines[rowIdx] = sanitizePipeRowLine(rBq, rRest);
            rowIdx++;
          }
          i = rowIdx;
          continue;
        }
      }
    }

    // Also sanitize standalone delimiter-less broken pipe rows (`| col1 | <10ms | {broken`).
    if (rest.trimStart().startsWith("|")) {
      lines[i] = sanitizePipeRowLine(bq, rest);
    }

    i++;
  }

  return lines.join("\n");
}

const HTML_TABLE_TAG_DETECT_RE = /<\/?(?:table|thead|tbody|tfoot|tr|th|td)\b/i;

/**
 * Fallback table sanitizer invoked only if `@mdx-js/mdx` throws a parse error on a document
 * containing malformed `<table>` JSX/HTML or broken pipe-table expressions outside code fences.
 */
function sanitizeMalformedTablesForFallback(preprocessed: string): string | null {
  const lines = preprocessed.split("\n");
  let bodyStartIdx = 0;
  if (lines[0] === "---" || lines[0] === "+++") {
    for (let i = 1; i < lines.length; i++) {
      if (lines[i] === lines[0]) {
        bodyStartIdx = i + 1;
        break;
      }
    }
  }

  let activeFence: ActiveFenceState | null = null;
  let sawTableMarkup = false;
  let changed = false;

  for (let i = bodyStartIdx; i < lines.length; i++) {
    const line = lines[i]!;
    if (activeFence !== null) {
      if (isClosingFenceLine(line, activeFence)) {
        activeFence = null;
      }
      continue;
    }
    const { rest } = splitContainerPrefixForFence(line, true);
    const m = OPENING_FENCE_RE.exec(rest);
    if (m) {
      activeFence = { char: m[2]![0] as "`" | "~", len: m[2]!.length };
      continue;
    }

    const hasHtmlTableTag = HTML_TABLE_TAG_DETECT_RE.test(line);
    const hasPipe = line.includes("|");
    if (!hasHtmlTableTag && !hasPipe) continue;
    sawTableMarkup = true;

    let sanitized = line;
    if (hasHtmlTableTag) {
      // Escape malformed/unclosed raw HTML table tags and braces so the line renders as safe fallback text.
      sanitized = sanitized
        .replace(/</g, "\\<")
        .replace(/\{/g, "\\{")
        .replace(/\}/g, "\\}");
    } else if (hasPipe) {
      const bq = BLOCKQUOTE_PREFIX_RE.exec(sanitized)?.[1] ?? "";
      const afterBq = sanitized.slice(bq.length);
      sanitized = `${bq}${afterBq
        .replace(/\{/g, "\\{")
        .replace(/\}/g, "\\}")
        .replace(/</g, "\\<")}`;
    }

    if (sanitized !== line) {
      lines[i] = sanitized;
      changed = true;
    }
  }

  return sawTableMarkup && changed ? lines.join("\n") : null;
}

function parseSimpleLiteralExpr(rawExpr: string): unknown {
  const t = rawExpr.trim();
  if (t === "true") return true;
  if (t === "false") return false;
  if (t === "null") return null;
  if (t === "undefined") return undefined;
  if (/^[+-]?\d+(?:\.\d+)?$/.test(t)) {
    const n = Number(t);
    if (Number.isFinite(n)) return n;
  }
  if (
    (t.startsWith('"') && t.endsWith('"') && t.length >= 2) ||
    (t.startsWith("'") && t.endsWith("'") && t.length >= 2)
  ) {
    return t.slice(1, -1);
  }
  return undefined;
}

function convertProseJsxAttributes(
  attrs: readonly MdxJsxAttributeNode[] | undefined,
): { props: Record<string, unknown>; canConvert: boolean } {
  const props: Record<string, unknown> = {};
  if (!Array.isArray(attrs)) return { props, canConvert: true };

  for (const attr of attrs) {
    if (attr.type !== "mdxJsxAttribute" || typeof attr.name !== "string") {
      // Spread attribute or unknown attribute node -> leave JSX element untouched.
      return { props, canConvert: false };
    }
    const name = attr.name === "class" ? "className" : attr.name;
    if (attr.value === null || attr.value === undefined) {
      props[name] = true;
      continue;
    }
    if (typeof attr.value === "string") {
      props[name] = attr.value;
      continue;
    }
    if (typeof attr.value === "object" && typeof attr.value.value === "string") {
      const parsed = parseSimpleLiteralExpr(attr.value.value);
      if (parsed === undefined && attr.value.value.trim() !== "undefined") {
        return { props, canConvert: false };
      }
      if (parsed !== undefined) {
        props[name] = parsed;
      }
    }
  }
  return { props, canConvert: true };
}

function splitFenceLangAndModifiers(
  rawLang: string | null | undefined,
  rawMeta: string | null | undefined,
): { lang?: string; meta?: string } {
  const trimmedLang = rawLang?.trim();
  let meta = rawMeta?.trim() || undefined;
  if (!trimmedLang) return { ...(meta ? { meta } : {}) };

  const match = /^([a-zA-Z0-9_+#.-]+)(.*)$/.exec(trimmedLang);
  const baseLang = (match?.[1] ?? trimmedLang).toLowerCase();
  const suffix = match?.[2]?.trim();

  if (suffix) {
    // Support `tsx:src/App.tsx` title shorthand if no explicit title/filename was given in meta.
    if (suffix.startsWith(":") && suffix.length > 1 && (!meta || !/\b(?:title|filename)=/.test(meta))) {
      const fileTitle = suffix.slice(1).trim();
      if (fileTitle) {
        meta = meta ? `title="${fileTitle}" ${meta}` : `title="${fileTitle}"`;
      }
    } else if (suffix.startsWith("{")) {
      meta = meta ? `${suffix} ${meta}` : suffix;
    }
  }

  return {
    ...(baseLang ? { lang: baseLang } : {}),
    ...(meta ? { meta } : {}),
  };
}

function createRemarkDrakiCollector(collector: {
  frontmatter?: Record<string, unknown>;
  languages: Set<string>;
}) {
  return function remarkDrakiCollector() {
    return (tree: MdastNode) => {
      function visit(node: MdastNode): void {
        if (node.type === "yaml" && typeof node.value === "string") {
          let parsed: unknown;
          try {
            parsed = parseYaml(node.value);
          } catch {
            parsed = parseFallbackYamlLines(node.value);
          }
          if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
            collector.frontmatter = normalizeJsonCompatibleRecord(
              parsed as Record<string, unknown>,
            );
          } else if (parsed instanceof Map) {
            collector.frontmatter = normalizeJsonCompatibleRecord(
              Object.fromEntries(parsed.entries()),
            );
          } else {
            collector.frontmatter = {};
          }
        } else if (node.type === "toml" && typeof node.value === "string") {
          collector.frontmatter = normalizeJsonCompatibleRecord(
            parseSimpleTomlFrontmatter(node.value),
          );
        } else if (node.type === "code") {
          const { lang, meta } = splitFenceLangAndModifiers(node.lang, node.meta);
          if (lang) {
            node.lang = lang;
            collector.languages.add(lang);
          }
          if (meta || lang) {
            const data = (node.data ??= {});
            const hProps = ((data.hProperties as Record<string, unknown> | undefined) ??= {});
            if (meta) hProps["data-code-meta"] = meta;
            if (lang) hProps["data-code-lang"] = lang;
          }
        } else if (
          (node.type === "mdxJsxFlowElement" || node.type === "mdxJsxTextElement") &&
          typeof node.name === "string" &&
          PROSE_HTML_TAGS.has(node.name)
        ) {
          const { props, canConvert } = convertProseJsxAttributes(node.attributes);
          if (canConvert) {
            const tagName = node.name;
            if (tagName === "code") {
              const cls =
                typeof props.className === "string" ? props.className : undefined;
              const match = cls ? /\blanguage-([a-zA-Z0-9_+#.-]+)/.exec(cls) : null;
              if (match?.[1]) {
                const lang = match[1].toLowerCase();
                collector.languages.add(lang);
                props["data-code-lang"] ??= lang;
              }
            }
            node.type = "drakiProseHtml";
            node.data = {
              ...(node.data ?? {}),
              hName: tagName,
              hProperties: props,
            };
          }
        }

        if (Array.isArray(node.children)) {
          for (const child of node.children) visit(child);
        }
      }

      visit(tree);
    };
  };
}

const EXPLICIT_FRONTMATTER_EXPORT_RE =
  /^export\s+(?:const|let|var|function)\s+frontmatter\b|^export\s*\{[^}]*\bfrontmatter\b/m;

/**
 * Compiles an `.mdx` source string ahead-of-time using `@mdx-js/mdx` + `remark-gfm` + `remark-frontmatter`,
 * wired to `@draki/core`'s automatic JSX runtime and `@draki/mdx`'s `useMDXComponents` provider.
 */
export async function compileMdxSource(
  source: string,
  opts: CompileMdxOptions = {},
): Promise<CompiledMdx> {
  const withoutBom = source.charCodeAt(0) === 0xfeff ? source.slice(1) : source;
  const preprocessedSource = preprocessMdxSource(withoutBom);
  const gfm = opts.gfm ?? true;
  const frontmatterEnabled = opts.frontmatter ?? true;

  const runCompile = async (input: string) => {
    const collector: { frontmatter?: Record<string, unknown>; languages: Set<string> } = {
      languages: new Set(),
    };
    const remarkPlugins: MdxPluggableList = [];
    if (gfm) remarkPlugins.push(remarkGfm);
    if (frontmatterEnabled) remarkPlugins.push([remarkFrontmatter, ["yaml", "toml"]]);
    remarkPlugins.push(createRemarkDrakiCollector(collector));
    if (opts.remarkPlugins) remarkPlugins.push(...opts.remarkPlugins);

    const vfile = await compile(
      {
        value: input,
        ...(opts.filepath ? { path: opts.filepath } : {}),
      },
      {
        jsx: false,
        development: opts.development ?? false,
        jsxImportSource: opts.jsxImportSource ?? "@draki/core",
        providerImportSource: opts.providerImportSource ?? "@draki/mdx",
        remarkPlugins,
        ...(opts.rehypePlugins ? { rehypePlugins: opts.rehypePlugins } : {}),
      },
    );
    return { vfile, collector };
  };

  let compiledResult: Awaited<ReturnType<typeof runCompile>>;
  try {
    compiledResult = await runCompile(preprocessedSource);
  } catch (err) {
    const fallbackInput = sanitizeMalformedTablesForFallback(preprocessedSource);
    if (fallbackInput === null) {
      throw err;
    }
    compiledResult = await runCompile(fallbackInput);
  }

  const { vfile, collector } = compiledResult;
  let code = String(vfile);
  if (!EXPLICIT_FRONTMATTER_EXPORT_RE.test(code)) {
    const fmLiteral =
      collector.frontmatter !== undefined
        ? JSON.stringify(collector.frontmatter)
        : "undefined";
    code = `export const frontmatter = ${fmLiteral};\n${code}`;
  }
  code +=
    '\nif (typeof _createMdxContent === "function") { _createMdxContent[Symbol.for("draki.mdx.eager")] = true; }\n';

  return {
    code,
    ...(collector.frontmatter !== undefined ? { frontmatter: collector.frontmatter } : {}),
    languages: Array.from(collector.languages).sort(),
  };
}

/** Reads and compiles a single `.mdx` file from disk. */
export async function compileMdxFile(
  filePath: string,
  opts: CompileMdxOptions = {},
): Promise<CompiledMdx> {
  const absPath = resolve(filePath);
  const source = await readFile(absPath, "utf8");
  return compileMdxSource(source, { ...opts, filepath: absPath });
}

const SKIP_DIRS = new Set([".git", ".draki", "node_modules", "target", "dist", ".next"]);

/** Recursively discovers all `.mdx` files inside `projectDir` (excluding vendor & build dirs). */
export async function discoverMdxFiles(projectDir: string): Promise<string[]> {
  const absRoot = resolve(projectDir);
  const found: string[] = [];

  async function walk(dir: string): Promise<void> {
    let entries;
    try {
      entries = await readdir(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      if (SKIP_DIRS.has(entry.name)) continue;
      const fullPath = join(dir, entry.name);
      if (entry.isDirectory()) {
        await walk(fullPath);
      } else if (entry.isFile() && extname(entry.name).toLowerCase() === ".mdx") {
        found.push(fullPath);
      }
    }
  }

  await walk(absRoot);
  found.sort();
  return found;
}
