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

function unescapeTomlString(raw: string): string {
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
      else out += next;
      i++;
      flushStart = i + 1;
    }
  }
  return flushStart < raw.length ? out + raw.slice(flushStart) : out;
}

function splitTomlTopLevel(raw: string, separator: string): string[] {
  const parts: string[] = [];
  let quote: string | null = null;
  let escape = false;
  let start = 0;
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i]!;
    if (escape) {
      escape = false;
      continue;
    }
    if (ch === "\\" && quote) {
      escape = true;
      continue;
    }
    if (quote) {
      if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (ch === separator) {
      parts.push(raw.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(raw.slice(start));
  return parts;
}

function stripTomlInlineComment(line: string): string {
  return splitTomlTopLevel(line, "#")[0] ?? "";
}

function parseSimpleTomlValue(raw: string): unknown {
  const trimmed = raw.trim();
  if (trimmed === "true") return true;
  if (trimmed === "false") return false;
  if (/^-?\d+$/.test(trimmed)) return Number.parseInt(trimmed, 10);
  if (/^-?\d+\.\d+$/.test(trimmed)) return Number.parseFloat(trimmed);
  if (
    (trimmed.startsWith('"') && trimmed.endsWith('"') && trimmed.length >= 2) ||
    (trimmed.startsWith("'") && trimmed.endsWith("'") && trimmed.length >= 2)
  ) {
    return unescapeTomlString(trimmed.slice(1, -1));
  }
  if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
    const inner = trimmed.slice(1, -1).trim();
    if (!inner) return [];
    return splitTomlTopLevel(inner, ",")
      .map((part) => part.trim())
      .filter((part) => part.length > 0)
      .map((part) => parseSimpleTomlValue(part));
  }
  return trimmed;
}

function parseSimpleTomlFrontmatter(raw: string): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = stripTomlInlineComment(line).trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const eqParts = splitTomlTopLevel(trimmed, "=");
    if (eqParts.length < 2) continue;
    const key = eqParts[0]!.trim();
    const val = eqParts.slice(1).join("=").trim();
    if (!key) continue;
    out[key] = parseSimpleTomlValue(val);
  }
  return out;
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
            collector.frontmatter = parsed as Record<string, unknown>;
          } else {
            collector.frontmatter = {};
          }
        } else if (node.type === "toml" && typeof node.value === "string") {
          collector.frontmatter = parseSimpleTomlFrontmatter(node.value);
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

/**
 * Compiles an `.mdx` source string ahead-of-time using `@mdx-js/mdx` + `remark-gfm` + `remark-frontmatter`,
 * wired to `@draki/core`'s automatic JSX runtime and `@draki/mdx`'s `useMDXComponents` provider.
 */
export async function compileMdxSource(
  source: string,
  opts: CompileMdxOptions = {},
): Promise<CompiledMdx> {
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
      value: source,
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
  if (collector.frontmatter !== undefined) {
    code = `export const frontmatter = ${JSON.stringify(collector.frontmatter)};\n${code}`;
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
