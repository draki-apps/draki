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

interface MdastNode {
  type: string;
  value?: string;
  lang?: string | null;
  meta?: string | null;
  data?: Record<string, unknown>;
  children?: MdastNode[];
}

const UNSAFE_OBJECT_KEYS = new Set(["__proto__", "constructor", "prototype"]);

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
        if (/^[0-9a-fA-F]{4}$/.test(hex)) {
          out += String.fromCodePoint(Number.parseInt(hex, 16));
          i += 5;
          flushStart = i + 1;
          continue;
        }
        out += next;
      } else if (next === "U" && i + 9 < raw.length) {
        const hex = raw.slice(i + 2, i + 10);
        const cp = Number.parseInt(hex, 16);
        if (/^[0-9a-fA-F]{8}$/.test(hex) && cp <= 0x10ffff) {
          out += String.fromCodePoint(cp);
          i += 9;
          flushStart = i + 1;
          continue;
        }
        out += next;
      } else if (next === "\n" || next === "\r") {
        // TOML multiline basic string line-ending backslash trims trailing whitespace/newlines.
        let skip = i + 1;
        while (skip < raw.length && (raw[skip] === " " || raw[skip] === "\t" || raw[skip] === "\r" || raw[skip] === "\n")) {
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
      const existing = Object.prototype.hasOwnProperty.call(parent, last) ? parent[last] : undefined;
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

function normalizeJsonCompatibleRecord(
  record: Record<string, unknown>,
): Record<string, unknown> {
  try {
    const serialized = JSON.stringify(record);
    if (!serialized) return {};
    const parsed = JSON.parse(serialized);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
  } catch {
    // Fallback to shallow copy if custom remark plugin injected non-JSON values.
  }
  return { ...record };
}

function createRemarkDrakiCollector(collector: {
  frontmatter?: Record<string, unknown>;
  languages: Set<string>;
}) {
  return function remarkDrakiCollector() {
    return (tree: MdastNode) => {
      function visit(node: MdastNode): void {
        if (node.type === "yaml" && typeof node.value === "string") {
          const parsed = parseYaml(node.value);
          if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
            collector.frontmatter = normalizeJsonCompatibleRecord(
              parsed as Record<string, unknown>,
            );
          } else {
            collector.frontmatter = {};
          }
        } else if (node.type === "toml" && typeof node.value === "string") {
          collector.frontmatter = normalizeJsonCompatibleRecord(
            parseSimpleTomlFrontmatter(node.value),
          );
        } else if (node.type === "code") {
          const lang = node.lang?.trim().toLowerCase();
          if (lang) collector.languages.add(lang);
          const meta = node.meta?.trim();
          if (meta || lang) {
            const data = (node.data ??= {});
            const hProps = ((data.hProperties as Record<string, unknown> | undefined) ??= {});
            if (meta) hProps["data-code-meta"] = meta;
            if (lang) hProps["data-code-lang"] = lang;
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
  const normalizedSource = source.charCodeAt(0) === 0xfeff ? source.slice(1) : source;
  const gfm = opts.gfm ?? true;
  const frontmatterEnabled = opts.frontmatter ?? true;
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
      value: normalizedSource,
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

  let code = String(vfile);
  if (!EXPLICIT_FRONTMATTER_EXPORT_RE.test(code)) {
    const fmLiteral =
      collector.frontmatter !== undefined
        ? JSON.stringify(collector.frontmatter)
        : "undefined";
    code = `export const frontmatter = ${fmLiteral};\n${code}`;
  }
  code += "\nif (typeof _createMdxContent === \"function\") { _createMdxContent[Symbol.for(\"draki.mdx.eager\")] = true; }\n";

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
