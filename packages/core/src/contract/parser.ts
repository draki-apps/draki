import { readFile } from "node:fs/promises";
import { toPascalCase } from "../router/url.ts";
import {
  StaticEvalError,
  type ContractEnum,
  type ContractField,
  type ContractMethod,
  type ContractParam,
  type ContractStruct,
  type RustContractSpec,
} from "../types.ts";

const RUST_NUMS = new Set("usize isize i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64".split(" "));
const SIMPLE_CHAR_ESCAPES = new Set(["n", "r", "t", "\\", "0", "'", '"']);
const EXTERNAL_PUB_VIS_SRC = String.raw`pub(?:\s*\(\s*(?:crate|super|in\s+(?!self\b)[^)]+)\s*\))?`;
const EXTERN_MOD_SRC = String.raw`(?:extern\s+(?:"[^"]*"\s+)?)?`;
const STRUCT_FIELD_RE = new RegExp(
  String.raw`^${EXTERNAL_PUB_VIS_SRC}\s+([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$`,
);
const PUB_ENUM_RE = new RegExp(
  String.raw`^${EXTERNAL_PUB_VIS_SRC}\s+enum\s+([A-Za-z_][A-Za-z0-9_]*)\b`,
);
const PUB_STRUCT_RE = new RegExp(
  String.raw`^${EXTERNAL_PUB_VIS_SRC}\s+struct\s+([A-Za-z_][A-Za-z0-9_]*)\b`,
);
const IMPL_PUB_FN_NEW_RE = new RegExp(
  String.raw`^${EXTERNAL_PUB_VIS_SRC}\s+(?:const\s+)?(?:unsafe\s+)?${EXTERN_MOD_SRC}fn\s+new\b`,
);
const IMPL_METHOD_RE = new RegExp(
  String.raw`^(?:(${EXTERNAL_PUB_VIS_SRC})\s+|pub\s*\(\s*(?:self|in\s+self)\s*\)\s+)?(?:const\s+)?(?:(async)\s+)?(?:unsafe\s+)?${EXTERN_MOD_SRC}fn\s+([A-Za-z_][A-Za-z0-9_]*)\b`,
);

function skipQuotedString(src: string, quoteIdx: number): number {
  for (let j = quoteIdx + 1; j < src.length; j++) {
    if (src[j] === "\\") j++;
    else if (src[j] === '"') return j + 1;
  }
  return src.length;
}

function skipCharLiteral(src: string, quoteIdx: number, allowUnicodeEscape: boolean): number {
  if (src[quoteIdx] !== "'") return -1;
  const next = src[quoteIdx + 1];
  if (next === undefined || next === "'" || next === "\n" || next === "\r") return -1;
  if (next === "\\") {
    const esc = src[quoteIdx + 2];
    if (!esc) return -1;
    if (SIMPLE_CHAR_ESCAPES.has(esc) && src[quoteIdx + 3] === "'") return quoteIdx + 4;
    if (esc === "x" && /^[0-9A-Fa-f]{2}'/.test(src.slice(quoteIdx + 3, quoteIdx + 6))) {
      return quoteIdx + 6;
    }
    if (allowUnicodeEscape && esc === "u" && src[quoteIdx + 3] === "{") {
      const m = src.slice(quoteIdx + 3).match(/^\{[0-9A-Fa-f_]*[0-9A-Fa-f][0-9A-Fa-f_]*\}'/);
      if (m) return quoteIdx + 3 + m[0].length;
    }
    return -1;
  }
  if (!allowUnicodeEscape) {
    const code = src.charCodeAt(quoteIdx + 1);
    return code < 0x80 && src[quoteIdx + 2] === "'" ? quoteIdx + 3 : -1;
  }
  const cp = src.codePointAt(quoteIdx + 1)!;
  const charLen = cp > 0xffff ? 2 : 1;
  return src[quoteIdx + 1 + charLen] === "'" ? quoteIdx + 2 + charLen : -1;
}

function skipLiteral(src: string, i: number): number {
  const ch = src[i];
  if (ch === '"') return skipQuotedString(src, i);

  const canStartPrefixed = !/[A-Za-z0-9_'#]/.test(src[i - 1] ?? "");
  if (canStartPrefixed) {
    if ((ch === "b" || ch === "c") && src[i + 1] === '"') {
      return skipQuotedString(src, i + 1);
    }
    const rawRIdx =
      ch === "r" ? i : (ch === "b" || ch === "c") && src[i + 1] === "r" ? i + 1 : -1;
    if (rawRIdx !== -1) {
      let j = rawRIdx + 1;
      while (src[j] === "#") j++;
      if (src[j] === '"') {
        const close = `"${"#".repeat(j - rawRIdx - 1)}`;
        const end = src.indexOf(close, j + 1);
        return end === -1 ? src.length : end + close.length;
      }
    }
    if (ch === "b" && src[i + 1] === "'") {
      return skipCharLiteral(src, i + 1, false);
    }
  }

  if (ch === "'") return skipCharLiteral(src, i, true);
  return -1;
}

function stripRustComments(src: string): string {
  let out = "";
  for (let i = 0; i < src.length; ) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) {
      out += src.slice(i, lit);
      i = lit;
    } else if (src[i] === "/" && src[i + 1] === "/") {
      for (i += 2; i < src.length && src[i] !== "\n"; ) i++;
    } else if (src[i] === "/" && src[i + 1] === "*") {
      let depth = 1;
      for (i += 2; i < src.length && depth > 0; ) {
        if (src[i] === "/" && src[i + 1] === "*") { depth++; i += 2; }
        else if (src[i] === "*" && src[i + 1] === "/") { depth--; i += 2; }
        else i++;
      }
      out += " ";
    } else out += src[i++];
  }
  return out;
}

function matchDelim(src: string, openIdx: number, open: string, close: string): number {
  let depth = 0;
  for (let i = openIdx; i < src.length; i++) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) { i = lit - 1; continue; }
    if (src[i] === open) depth++;
    else if (src[i] === close && --depth === 0) return i;
  }
  return -1;
}

function matchAngleDelim(src: string, openIdx: number): number {
  if (src[openIdx] !== "<") return -1;
  let a = 0, p = 0, b = 0, c = 0;
  for (let i = openIdx; i < src.length; i++) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) { i = lit - 1; continue; }
    const ch = src[i]!;
    if (ch === "(") p++;
    else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++;
    else if (ch === "]" && b > 0) b--;
    else if (ch === "{") c++;
    else if (ch === "}" && c > 0) c--;
    else if (!p && !b && !c) {
      if (ch === "<") a++;
      else if (ch === ">" && src[i - 1] !== "-" && src[i - 1] !== "=" && a > 0 && --a === 0) {
        return i;
      }
    }
  }
  return -1;
}

function findTopLevel(src: string, start: number, targets: string): number {
  let p = 0, b = 0, c = 0;
  for (let i = start; i < src.length; i++) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) { i = lit - 1; continue; }
    const ch = src[i]!;
    if (!p && !b && !c && targets.includes(ch)) return i;
    if (ch === "(") p++; else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++; else if (ch === "]" && b > 0) b--;
    else if (ch === "{") c++; else if (ch === "}" && c > 0) c--;
  }
  return -1;
}

function findHeaderBodyDelim(src: string, start: number, targets: string): number {
  let p = 0, b = 0, c = 0, a = 0;
  for (let i = start; i < src.length; i++) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) { i = lit - 1; continue; }
    const ch = src[i]!;
    if (!p && !b && !c && !a && targets.includes(ch)) return i;
    if (ch === "(") p++; else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++; else if (ch === "]" && b > 0) b--;
    else if (ch === "{") c++; else if (ch === "}" && c > 0) c--;
    else if (!p && !b && !c) {
      if (ch === "<") a++;
      else if (ch === ">" && src[i - 1] !== "-" && src[i - 1] !== "=" && a > 0) a--;
    }
  }
  return -1;
}

function findTopLevelKeyword(src: string, keyword: string): number {
  let p = 0, b = 0, c = 0, a = 0;
  const kwLen = keyword.length;
  for (let i = 0; i < src.length; i++) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) { i = lit - 1; continue; }
    const ch = src[i]!;
    if (!p && !b && !c && !a && src.startsWith(keyword, i)) {
      const prev = src[i - 1] ?? "";
      const next = src[i + kwLen] ?? "";
      if (!/[A-Za-z0-9_#:]/.test(prev) && !/[A-Za-z0-9_]/.test(next)) return i;
    }
    if (ch === "(") p++; else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++; else if (ch === "]" && b > 0) b--;
    else if (ch === "{") c++; else if (ch === "}" && c > 0) c--;
    else if (!p && !b && !c) {
      if (ch === "<") a++;
      else if (ch === ">" && src[i - 1] !== "-" && src[i - 1] !== "=" && a > 0) a--;
    }
  }
  return -1;
}

const ITEM_WITH_HEADER_RE =
  /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:default|const|async|unsafe)\s+)*(?:extern\s+(?:"[^"]*"\s+)?)?(?:fn|struct|enum|impl|trait|union)\b/;

function skipItemBody(src: string, start: number): number {
  const useHeader = ITEM_WITH_HEADER_RE.test(src.slice(start));
  const idx = useHeader ? findHeaderBodyDelim(src, start, ";{") : findTopLevel(src, start, ";{");
  if (idx === -1) return src.length;
  if (src[idx] === ";") return idx + 1;
  const close = matchDelim(src, idx, "{", "}");
  return close === -1 ? src.length : close + 1;
}

function splitTopLevel(src: string, angleMode: "all" | "turbofish" = "all"): string[] {
  const parts: string[] = [];
  let p = 0, b = 0, c = 0, a = 0, start = 0;
  for (let i = 0; i < src.length; i++) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) { i = lit - 1; continue; }
    const ch = src[i]!;
    if (ch === "(") p++; else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++; else if (ch === "]" && b > 0) b--;
    else if (ch === "{") c++; else if (ch === "}" && c > 0) c--;
    else if (!p && !b && !c) {
      if (ch === "<") {
        if (angleMode === "all" || a > 0) {
          a++;
        } else {
          let k = i - 1;
          while (k >= 0 && /\s/.test(src[k]!)) k--;
          if (k >= 1 && src[k] === ":" && src[k - 1] === ":") a++;
        }
      } else if (ch === ">" && src[i - 1] !== "-" && src[i - 1] !== "=" && a > 0) a--;
      else if (ch === "," && !a) { parts.push(src.slice(start, i)); start = i + 1; }
    }
  }
  parts.push(src.slice(start));
  return parts;
}

function parseLeadingAttrs(src: string, start: number): { attrs: string[]; next: number } {
  const attrs: string[] = [];
  let i = start;
  while (i < src.length) {
    while (i < src.length && /\s/.test(src[i]!)) i++;
    if (src[i] === "#" && (src[i + 1] === "[" || (src[i + 1] === "!" && src[i + 2] === "["))) {
      const inner = src[i + 1] === "!", bracket = i + (inner ? 2 : 1);
      const end = matchDelim(src, bracket, "[", "]");
      if (end === -1) break;
      if (!inner) attrs.push(src.slice(bracket + 1, end).trim());
      i = end + 1;
    } else break;
  }
  return { attrs, next: i };
}

function cfgDependsOnTest(pred: string): boolean {
  const trimmed = pred.trim();
  if (trimmed === "test") return true;
  const wrapped = /^(all|any)\s*\(([\s\S]*)\)$/.exec(trimmed);
  if (!wrapped) return false;
  const parts = splitTopLevel(wrapped[2]!).map((part) => part.trim()).filter(Boolean);
  if (parts.length === 0) return false;
  return wrapped[1] === "all"
    ? parts.some((part) => cfgDependsOnTest(part))
    : parts.every((part) => cfgDependsOnTest(part));
}

const hasCfgTestAttr = (attrs: readonly string[]) =>
  attrs.some((attr) => {
    const match = /^cfg\s*\(([\s\S]*)\)$/.exec(attr.trim());
    return match ? cfgDependsOnTest(match[1]!) : false;
  });

const MARKER_ATTR_RE_CACHE = new Map<string, RegExp>();

function getMarkerAttrRe(marker: string): RegExp {
  let re = MARKER_ATTR_RE_CACHE.get(marker);
  if (!re) {
    re = new RegExp(`^(?:[A-Za-z_][A-Za-z0-9_]*::)*${marker}(?![A-Za-z0-9_])([\\s\\S]*)$`);
    MARKER_ATTR_RE_CACHE.set(marker, re);
  }
  return re;
}

function findMarkerAttr(attrs: readonly string[], marker: string, rsPath: string): boolean {
  const re = getMarkerAttrRe(marker);
  for (const a of attrs) {
    const m = a.match(re);
    if (!m) continue;
    if (m[1]!.trim().length > 0) {
      throw new StaticEvalError(`#[${marker}] in ${rsPath} does not accept attribute arguments (got \`${a}\`).`);
    }
    return true;
  }
  return false;
}

const isDrakiHelperAttr = (attr: string) => /^draki(?![A-Za-z0-9_])/.test(attr);
const isValidRustIdent = (name: string) => name !== "_" && /^[A-Za-z_][A-Za-z0-9_]*$/.test(name);

function parseRustStringLiteral(raw: string): string | null {
  const s = raw.trim();
  if (s.startsWith('"') && s.endsWith('"') && s.length >= 2) {
    let out = "";
    for (let i = 1; i < s.length - 1; i++) {
      const ch = s[i]!;
      if (ch === "\\") {
        const esc = s[++i];
        if (esc === undefined || i >= s.length - 1) return null;
        switch (esc) {
          case "\\": out += "\\"; break;
          case '"': out += '"'; break;
          case "'": out += "'"; break;
          case "n": out += "\n"; break;
          case "r": out += "\r"; break;
          case "t": out += "\t"; break;
          case "0": out += "\0"; break;
          default: return null;
        }
      } else if (ch === '"') {
        return null;
      } else {
        out += ch;
      }
    }
    return out;
  }
  if (s.startsWith("r")) {
    let hashes = 0;
    while (s[1 + hashes] === "#") hashes++;
    const rest = s.slice(1 + hashes);
    const suffix = `"${"#".repeat(hashes)}`;
    if (rest.startsWith('"') && rest.endsWith(suffix) && rest.length > suffix.length) {
      const inner = rest.slice(1, rest.length - suffix.length);
      return inner.includes(suffix) ? null : inner;
    }
  }
  return null;
}

function extractDrakiHelperItems(scopeName: string, attr: string, rsPath: string): string[] {
  const tail = attr.slice("draki".length).trim();
  if (!tail) {
    throw new StaticEvalError(
      `Invalid #[draki] attribute on ${scopeName} in ${rsPath}: expected parenthesized arguments #[draki(...)].`,
    );
  }
  if (!tail.startsWith("(") || matchDelim(tail, 0, "(", ")") !== tail.length - 1) {
    throw new StaticEvalError(
      `Invalid #[draki${tail}] attribute on ${scopeName} in ${rsPath}: expected #[draki(...)].`,
    );
  }
  const inner = tail.slice(1, -1);
  if (!inner.trim()) {
    throw new StaticEvalError(`Expected at least one argument inside #[draki(...)] on ${scopeName} in ${rsPath}.`);
  }
  const rawParts = splitTopLevel(inner);
  if (rawParts.length > 1 && rawParts[rawParts.length - 1]!.trim() === "") rawParts.pop();
  const items: string[] = [];
  for (const part of rawParts) {
    const trimmed = part.trim();
    if (!trimmed) {
      throw new StaticEvalError(`Unexpected empty item before \`,\` in #[draki(...)] on ${scopeName} in ${rsPath}.`);
    }
    items.push(trimmed);
  }
  return items;
}

function assertNoDrakiHelperAttrs(scopeName: string, attrs: readonly string[], rsPath: string): void {
  if (attrs.some(isDrakiHelperAttr)) {
    throw new StaticEvalError(`#[draki(...)] helper attributes are not supported on ${scopeName} items in ${rsPath}.`);
  }
}

function parseModelFieldDrakiAttrs(attrs: readonly string[], rsPath: string): { autoSet: boolean; autoToggle: boolean } {
  let sawSet = false;
  let sawToggle = false;
  for (const a of attrs) {
    if (!isDrakiHelperAttr(a)) continue;
    for (const item of extractDrakiHelperItems("#[draki_model]", a, rsPath)) {
      if (item === "set") {
        if (sawSet) throw new StaticEvalError(`Duplicate \`set\` in #[draki(...)] attribute on #[draki_model] in ${rsPath}.`);
        sawSet = true;
      } else if (item === "toggle") {
        if (sawToggle) throw new StaticEvalError(`Duplicate \`toggle\` in #[draki(...)] attribute on #[draki_model] in ${rsPath}.`);
        sawToggle = true;
      } else {
        throw new StaticEvalError(
          `Invalid #[draki(...)] attribute \`${item}\` on #[draki_model] in ${rsPath}; expected \`set\` or \`toggle\`.`,
        );
      }
    }
  }
  return { autoSet: sawSet || sawToggle, autoToggle: sawToggle };
}

const ACTION_ATTR_EXPECT = 'expected `on_mount`, `then = "<ident>"`, or `on_plugin_event = "<plugin>:<kind>"`';

function parsePluginEventLiteral(rawRhs: string, rsPath: string): { plugin: string; kind: string } {
  const rhs = rawRhs.trim();
  const spec = parseRustStringLiteral(rhs);
  if (spec === null) {
    throw new StaticEvalError(
      `Invalid #[draki(on_plugin_event = ${rhs})] attribute on #[draki_actions] in ${rsPath}; expected a string literal like \`on_plugin_event = "plugin:kind"\`.`,
    );
  }
  const colon = spec.indexOf(":");
  if (colon < 0) {
    throw new StaticEvalError(
      `Invalid #[draki(on_plugin_event = "${spec}")] attribute on #[draki_actions] in ${rsPath}; expected \`"<plugin>:<kind>"\` containing \`:\`.`,
    );
  }
  const plugin = spec.slice(0, colon);
  const kind = spec.slice(colon + 1);
  if (plugin.length === 0) {
    throw new StaticEvalError(
      `Invalid #[draki(on_plugin_event = "${spec}")] attribute on #[draki_actions] in ${rsPath}; plugin name must be non-empty.`,
    );
  }
  if (kind.length === 0) {
    throw new StaticEvalError(
      `Invalid #[draki(on_plugin_event = "${spec}")] attribute on #[draki_actions] in ${rsPath}; event kind must be non-empty.`,
    );
  }
  return { plugin, kind };
}

function parseActionMethodDrakiAttrs(
  attrs: readonly string[],
  rsPath: string,
): { onMount: boolean; thenMethod?: string; onPluginEvent?: { plugin: string; kind: string }; hasAny: boolean } {
  let sawOnMount = false;
  let thenMethod: string | undefined;
  let onPluginEvent: { plugin: string; kind: string } | undefined;
  let hasAny = false;
  for (const a of attrs) {
    if (!isDrakiHelperAttr(a)) continue;
    hasAny = true;
    for (const item of extractDrakiHelperItems("#[draki_actions]", a, rsPath)) {
      if (item === "on_mount") {
        if (sawOnMount) {
          throw new StaticEvalError(`Duplicate \`on_mount\` in #[draki(...)] attribute on #[draki_actions] in ${rsPath}.`);
        }
        sawOnMount = true;
        continue;
      }
      const thenMatch = item.match(/^then\s*=\s*([\s\S]+)$/);
      if (thenMatch && !thenMatch[1]!.trimStart().startsWith("=")) {
        if (thenMethod !== undefined) {
          throw new StaticEvalError(`Duplicate \`then\` in #[draki(...)] attribute on #[draki_actions] in ${rsPath}.`);
        }
        const rhs = thenMatch[1]!.trim();
        const target = parseRustStringLiteral(rhs);
        if (target === null) {
          throw new StaticEvalError(
            `Invalid #[draki(then = ${rhs})] attribute on #[draki_actions] in ${rsPath}; expected a string literal identifier like \`then = "on_done"\`.`,
          );
        }
        if (!isValidRustIdent(target)) {
          throw new StaticEvalError(
            `Invalid #[draki(then = "${target}")] attribute on #[draki_actions] in ${rsPath}; \`${target}\` is not a valid Rust identifier.`,
          );
        }
        thenMethod = target;
        continue;
      }
      const pluginMatch = item.match(/^on_plugin_event\s*=\s*([\s\S]+)$/);
      if (pluginMatch && !pluginMatch[1]!.trimStart().startsWith("=")) {
        if (onPluginEvent !== undefined) {
          throw new StaticEvalError(`Duplicate \`on_plugin_event\` in #[draki(...)] attribute on #[draki_actions] in ${rsPath}.`);
        }
        onPluginEvent = parsePluginEventLiteral(pluginMatch[1]!, rsPath);
        continue;
      }
      throw new StaticEvalError(
        `Invalid #[draki(...)] attribute \`${item}\` on #[draki_actions] in ${rsPath}; ${ACTION_ATTR_EXPECT}.`,
      );
    }
  }
  return {
    onMount: sawOnMount,
    ...(thenMethod !== undefined ? { thenMethod } : {}),
    ...(onPluginEvent !== undefined ? { onPluginEvent } : {}),
    hasAny,
  };
}

const pascalToKebab = (name: string) =>
  name.replace(/([a-z0-9])([A-Z])/g, "$1-$2").replace(/([A-Z]+)([A-Z][a-z])/g, "$1-$2").toLowerCase();

function enumVariantValue(name: string): string {
  const kebab = pascalToKebab(name);
  return toPascalCase(kebab) === name ? kebab : name;
}

function normType(raw: string): string {
  const blocks: string[] = [];
  let masked = "";
  for (let i = 0; i < raw.length; ) {
    if (raw[i] === "{") {
      const end = matchDelim(raw, i, "{", "}");
      if (end !== -1) {
        const idx = blocks.length;
        blocks.push(raw.slice(i, end + 1).replace(/\s+/g, " "));
        masked += `__DRAKI_BLK_${idx}__`;
        i = end + 1;
        continue;
      }
    }
    const lit = skipLiteral(raw, i);
    if (lit !== -1) {
      const idx = blocks.length;
      blocks.push(raw.slice(i, lit));
      masked += `__DRAKI_BLK_${idx}__`;
      i = lit;
      continue;
    }
    masked += raw[i++];
  }
  const normalized = masked
    .replace(/\s+/g, " ")
    .replace(/\s*,\s*>/g, ">")
    .replace(/<\s+/g, "<")
    .replace(/\s+>/g, ">")
    .replace(/\s*::\s*/g, "::")
    .trim();
  return blocks.length === 0
    ? normalized
    : normalized.replace(/__DRAKI_BLK_(\d+)__/g, (_, n: string) => blocks[Number(n)]!);
}

function recordUseTree(prefix: string, tree: string, out: Map<string, string>): void {
  const t = tree.trim();
  if (!t || t === "*") return;
  if (t.startsWith("{") && t.endsWith("}")) {
    for (const part of splitTopLevel(t.slice(1, -1))) recordUseTree(prefix, part, out);
    return;
  }
  const b = t.indexOf("{");
  if (b !== -1 && t.endsWith("}")) {
    const sub = t.slice(0, b).replace(/::\s*$/, "").trim();
    return recordUseTree(prefix ? `${prefix}::${sub}` : sub, t.slice(b), out);
  }
  const asM = t.match(/^(.+?)\s+as\s+([A-Za-z_][A-Za-z0-9_]*)$/);
  const p = (asM ? asM[1]! : t).trim();
  const full = p === "self" ? prefix : prefix ? `${prefix}::${p}` : p;
  if (!full || full.startsWith("self::") || full.startsWith("super::")) return;
  const alias = asM ? asM[2]! : full.split("::").pop()!;
  if (alias && alias !== "_" && !alias.includes("*")) out.set(alias, full);
}

function expandType(
  rustType: string,
  useMap: ReadonlyMap<string, string>,
  localTypes: ReadonlySet<string>,
): string {
  if (useMap.size === 0) return rustType;
  return rustType.replace(
    /(?<![A-Za-z0-9_':])([A-Za-z_][A-Za-z0-9_]*)((?:::[A-Za-z_][A-Za-z0-9_]*)*)/g,
    (full, head: string, tail: string) =>
      localTypes.has(full) || (!tail && localTypes.has(head))
        ? full
        : useMap.has(head)
          ? `${useMap.get(head)!}${tail}`
          : full,
  );
}

function stripLeadingRefs(raw: string): string {
  let cur = raw.trim().replace(/^::/, "");
  while (true) {
    const next = cur.replace(/^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?(?:mut\s+)?/, "").trim();
    if (next === cur) return cur;
    cur = next.replace(/^::/, "");
  }
}

function unwrapKnownWrappers(raw: string): string {
  let cur = stripLeadingRefs(raw);
  for (let depth = 0; depth < 8; depth++) {
    const boxed = /^(?:(?:std|alloc|core)::(?:boxed::Box|sync::Arc|rc::Rc)|Box|Arc|Rc)<([\s\S]+)>$/.exec(cur);
    const option = /^(?:(?:std|core)::option::)?Option<([\s\S]+)>$/.exec(cur);
    const inner = boxed?.[1] ?? option?.[1];
    if (!inner) return cur;
    cur = stripLeadingRefs(inner);
  }
  return cur;
}

function matchVecInner(raw: string): string | null {
  const cur = stripLeadingRefs(raw);
  const vec = /^(?:(?:std|alloc)::vec::)?Vec<([\s\S]+)>$/.exec(cur);
  if (vec) return vec[1]!;
  const slice = /^\[([\s\S]+)\]$/.exec(cur);
  return slice ? slice[1]! : null;
}

const STRING_RUST_TYPES = new Set([
  "str",
  "String",
  "std::string::String",
  "alloc::string::String",
]);

function isOwnedStringRustType(rustType: string): boolean {
  const norm = rustType.trim().replace(/^::/, "");
  return norm === "String" || norm === "std::string::String" || norm === "alloc::string::String";
}

function rustTypeToTs(
  rustType: string,
  enums: ReadonlySet<string>,
  structs: ReadonlySet<string> = new Set(),
): { tsType: string; enumName?: string } {
  const norm = normType(rustType);
  if (!norm || norm === "()") return { tsType: "void" };
  const deref = unwrapKnownWrappers(norm);
  if (enums.has(norm)) return { tsType: norm, enumName: norm };
  if (enums.has(deref)) return { tsType: deref, enumName: deref };
  if (deref === "bool") return { tsType: "boolean" };
  if (STRING_RUST_TYPES.has(deref) || /^(?:std::borrow::)?Cow<[^,]+,\s*str>$/.test(deref)) {
    return { tsType: "string" };
  }
  if (RUST_NUMS.has(deref)) return { tsType: "number" };
  if (structs.has(norm)) return { tsType: norm };
  if (structs.has(deref)) return { tsType: deref };
  const vecInner = matchVecInner(deref);
  if (vecInner) {
    const inner = rustTypeToTs(vecInner, enums, structs);
    if (inner.tsType !== "unknown") {
      const innerTs = /[\s|]/.test(inner.tsType) ? `(${inner.tsType})` : inner.tsType;
      return { tsType: `readonly ${innerTs}[]` };
    }
  }
  return { tsType: "unknown" };
}

function applyTypeAliases(
  rustType: string,
  aliases: ReadonlyMap<string, string>,
  localTypes: ReadonlySet<string>,
): string {
  let cur = rustType;
  for (let pass = 0; pass < 8; pass++) {
    let changed = false;
    const next = cur.replace(
      /(?<![A-Za-z0-9_:])([A-Za-z_][A-Za-z0-9_]*)/g,
      (full, name: string) => {
        if (localTypes.has(name) || !aliases.has(name)) return full;
        changed = true;
        return aliases.get(name)!;
      },
    );
    if (!changed) return cur;
    cur = next;
  }
  return cur;
}

interface RawField { name: string; rustType: string; autoSet: boolean; autoToggle: boolean; }
interface RawPlainStruct { name: string; rawFields: Array<{ name: string; rustType: string }>; }
interface RawMethod { name: string; receiver: "ref" | "mut"; params: Array<{ name: string; rustType: string }>; returnRustType?: string; thenMethod?: string; onMount?: boolean; onPluginEvent?: { plugin: string; kind: string }; }

function parsePlainStructFields(body: string): Array<{ name: string; rustType: string }> {
  const fields: Array<{ name: string; rustType: string }> = [];
  for (const part of splitTopLevel(body)) {
    const { attrs, next } = parseLeadingAttrs(part, 0);
    if (hasCfgTestAttr(attrs)) continue;
    const rest = part.slice(next).trim();
    if (!rest) continue;
    const pm = rest.match(STRUCT_FIELD_RE);
    if (!pm) continue;
    fields.push({ name: pm[1]!, rustType: normType(pm[2]!) });
  }
  return fields;
}

function parseStructFields(body: string, rsPath: string): RawField[] {
  const fields: RawField[] = [];
  for (const part of splitTopLevel(body)) {
    const { attrs, next } = parseLeadingAttrs(part, 0);
    if (hasCfgTestAttr(attrs)) continue;
    const { autoSet, autoToggle } = parseModelFieldDrakiAttrs(attrs, rsPath);
    const rest = part.slice(next).trim();
    if (!rest) continue;
    const pm = rest.match(STRUCT_FIELD_RE);
    if (!pm) {
      if (autoSet || autoToggle) throw new StaticEvalError(`Field "${rest.split(":")[0]?.trim()}" in ${rsPath} with #[draki(...)] must be pub.`);
      continue;
    }
    const rustType = normType(pm[2]!);
    if (autoToggle && rustType !== "bool") {
      throw new StaticEvalError(`Field "${pm[1]!}" in ${rsPath} uses #[draki(toggle)] but has type "${rustType}" (expected "bool").`);
    }
    fields.push({ name: pm[1]!, rustType, autoSet, autoToggle });
  }
  return fields;
}

function parseEnumVariants(enumName: string, body: string, rsPath: string): ContractEnum["variants"] {
  const variants: ContractEnum["variants"] = [];
  for (const part of splitTopLevel(body, "turbofish")) {
    const { attrs, next } = parseLeadingAttrs(part, 0);
    if (hasCfgTestAttr(attrs)) continue;
    assertNoDrakiHelperAttrs("#[draki_enum]", attrs, rsPath);
    const rest = part.slice(next).trim();
    if (!rest) continue;
    const vm = rest.match(/^([A-Za-z_][A-Za-z0-9_]*)([\s\S]*)$/);
    if (!vm) {
      throw new StaticEvalError(`Malformed variant \`${rest}\` in #[draki_enum] "${enumName}" in ${rsPath}.`);
    }
    const vName = vm[1]!;
    const tail = vm[2]!.trim();
    if (tail.length > 0) {
      if (tail.startsWith("(")) {
        throw new StaticEvalError(
          `#[draki_enum] "${enumName}" variant "${vName}" in ${rsPath} is a tuple variant; only unit variants are supported.`,
        );
      }
      if (tail.startsWith("{")) {
        throw new StaticEvalError(
          `#[draki_enum] "${enumName}" variant "${vName}" in ${rsPath} is a struct variant; only unit variants are supported.`,
        );
      }
      if (!/^=\s*\S[\s\S]*$/.test(tail)) {
        throw new StaticEvalError(
          `#[draki_enum] "${enumName}" variant "${vName}" in ${rsPath} has unsupported syntax \`${tail}\`; only unit variants (with optional discriminant) are supported.`,
        );
      }
    }
    variants.push({ name: vName, value: enumVariantValue(vName) });
  }
  return variants;
}

function hasGenericParams(src: string, start: number): boolean {
  let pos = start;
  while (pos < src.length && /\s/.test(src[pos]!)) pos++;
  return src[pos] === "<";
}

function skipOptionalGenerics(src: string, start: number): number {
  let pos = start;
  while (pos < src.length && /\s/.test(src[pos]!)) pos++;
  if (src[pos] === "<") {
    const close = matchAngleDelim(src, pos);
    if (close === -1) return -1;
    pos = close + 1;
    while (pos < src.length && /\s/.test(src[pos]!)) pos++;
  }
  return pos;
}

function isSelfParam(rawParam: string): boolean {
  const cleaned = rawParam.slice(parseLeadingAttrs(rawParam, 0).next).trim();
  return /^(?:&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?(?:mut\s+)?)?(?:mut\s+)?self\b/.test(cleaned);
}

function extractInherentImplTarget(implHeader: string): string | null {
  const m = implHeader.match(/^(?:unsafe\s+)?impl\b/);
  if (!m) return null;
  const afterGenerics = skipOptionalGenerics(implHeader, m[0].length);
  if (afterGenerics === -1) return null;
  let targetPart = implHeader.slice(afterGenerics).trim();
  const whereIdx = findTopLevelKeyword(targetPart, "where");
  if (whereIdx !== -1) targetPart = targetPart.slice(0, whereIdx).trim();
  if (findTopLevelKeyword(targetPart, "for") !== -1) return null;
  const nameMatch = targetPart.match(/^(?:self::)?([A-Za-z_][A-Za-z0-9_]*)(?:\s*<[\s\S]*>)?$/);
  return nameMatch ? nameMatch[1]! : null;
}

function implHasPubFnNew(body: string): boolean {
  for (let i = 0; i < body.length; ) {
    const { attrs, next } = parseLeadingAttrs(body, i);
    i = next;
    if (i >= body.length) break;
    if (body[i] === ";") { i++; continue; }
    if (hasCfgTestAttr(attrs)) { i = skipItemBody(body, i); continue; }
    const fnMatch = body.slice(i).match(IMPL_PUB_FN_NEW_RE);
    if (!fnMatch) { i = skipItemBody(body, i); continue; }
    const openParen = skipOptionalGenerics(body, i + fnMatch[0].length);
    if (openParen === -1 || body[openParen] !== "(") { i = skipItemBody(body, i); continue; }
    const closeParen = matchDelim(body, openParen, "(", ")");
    if (closeParen === -1) break;
    const delimIdx = findHeaderBodyDelim(body, closeParen + 1, "{;");
    const rawParams = splitTopLevel(body.slice(openParen + 1, closeParen)).map((s) => s.trim()).filter(Boolean);
    if (delimIdx !== -1 && body[delimIdx] === "{" && (rawParams.length === 0 || !isSelfParam(rawParams[0]!))) {
      return true;
    }
    i = delimIdx === -1 ? body.length : body[delimIdx] === ";" ? delimIdx + 1 : (matchDelim(body, delimIdx, "{", "}") + 1 || body.length);
  }
  return false;
}

function parseImplMethods(body: string, rsPath: string): RawMethod[] {
  const methods: RawMethod[] = [];
  for (let i = 0; i < body.length; ) {
    const { attrs, next } = parseLeadingAttrs(body, i);
    i = next;
    if (i >= body.length) break;
    if (body[i] === ";") { i++; continue; }
    if (hasCfgTestAttr(attrs)) { i = skipItemBody(body, i); continue; }
    const drakiAttrs = parseActionMethodDrakiAttrs(attrs, rsPath);
    const fnMatch = body.slice(i).match(IMPL_METHOD_RE);
    if (!fnMatch) {
      if (drakiAttrs.hasAny) {
        throw new StaticEvalError(`#[draki(...)] inside #[draki_actions] in ${rsPath} may only be placed on \`pub fn\` methods.`);
      }
      i = skipItemBody(body, i);
      continue;
    }
    const isPub = Boolean(fnMatch[1]);
    const isAsync = Boolean(fnMatch[2]);
    const methodName = fnMatch[3]!;
    const openParen = skipOptionalGenerics(body, i + fnMatch[0].length);
    if (openParen === -1 || body[openParen] !== "(") { i = skipItemBody(body, i); continue; }
    const closeParen = matchDelim(body, openParen, "(", ")");
    if (closeParen === -1) break;
    const delimIdx = findHeaderBodyDelim(body, closeParen + 1, "{;");
    if (delimIdx === -1 || body[delimIdx] !== "{") { i = delimIdx === -1 ? body.length : delimIdx + 1; continue; }
    const closeBrace = matchDelim(body, delimIdx, "{", "}");
    const header = body.slice(closeParen + 1, delimIdx).trim();
    const rawParams = splitTopLevel(body.slice(openParen + 1, closeParen)).map((s) => s.trim()).filter(Boolean);
    i = closeBrace === -1 ? body.length : closeBrace + 1;

    if (!isPub) {
      if (drakiAttrs.hasAny) {
        throw new StaticEvalError(`Method "${methodName}" in ${rsPath} with #[draki(...)] must be pub.`);
      }
      continue;
    }
    const firstParam = rawParams[0] ? rawParams[0].slice(parseLeadingAttrs(rawParams[0], 0).next).trim() : "";
    const receiver: "ref" | "mut" | null =
      /^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?mut\s+self$/.test(firstParam) ? "mut"
      : /^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?self$/.test(firstParam) ? "ref" : null;
    if (!receiver) {
      if (drakiAttrs.hasAny) {
        throw new StaticEvalError(`Method "${methodName}" in ${rsPath} uses #[draki(...)] and must take &mut self.`);
      }
      continue;
    }
    if (isAsync) {
      throw new StaticEvalError(
        `Method "${methodName}" in ${rsPath} uses \`async fn\` inside #[draki_actions], which is unsupported because async methods borrow \`self\`. Return \`impl Future<Output = T> + Send + 'static\` from a sync \`pub fn\` with \`#[draki(then = "on_done")]\` (or return \`iced::Task<()>\`) instead.`,
      );
    }
    const params: Array<{ name: string; rustType: string }> = [];
    for (const rp of rawParams.slice(1)) {
      const cleanedParam = rp.slice(parseLeadingAttrs(rp, 0).next).trim();
      if (!cleanedParam) continue;
      if (cleanedParam.startsWith("(") || cleanedParam.startsWith("ref ") || /^ref\s+/.test(cleanedParam)) {
        throw new StaticEvalError(
          `Method "${methodName}" in ${rsPath} has unsupported parameter \`${cleanedParam}\`. Use a plain \`name: Type\` parameter.`,
        );
      }
      const pm = /^(?:mut\s+)?((?:r#)?[A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$/.exec(cleanedParam);
      if (!pm) {
        throw new StaticEvalError(
          `Method "${methodName}" in ${rsPath} has unsupported parameter \`${cleanedParam}\`. Use a plain \`name: Type\` parameter (raw identifiers like \`r#type\` are supported).`,
        );
      }
      const rawName = pm[1]!;
      const name = rawName.startsWith("r#") ? rawName.slice(2) : rawName;
      params.push({ name, rustType: normType(pm[2]!) });
    }
    const whereIdx = findTopLevelKeyword(header, "where");
    const retSection = (whereIdx === -1 ? header : header.slice(0, whereIdx)).trim();
    const retClean = retSection.match(/^->\s*([\s\S]+)$/)?.[1]!.trim();
    methods.push({
      name: methodName, receiver, params,
      ...(retClean ? { returnRustType: normType(retClean) } : {}),
      ...(drakiAttrs.thenMethod ? { thenMethod: drakiAttrs.thenMethod } : {}),
      ...(drakiAttrs.onMount ? { onMount: true } : {}),
      ...(drakiAttrs.onPluginEvent ? { onPluginEvent: drakiAttrs.onPluginEvent } : {}),
    });
  }
  return methods;
}

export async function parseRustContract(rsPath: string, genTsPath: string): Promise<RustContractSpec | null> {
  const cleaned = stripRustComments(await readFile(rsPath, "utf8"));
  const useMap = new Map<string, string>();
  const enums: ContractEnum[] = [];
  const rawStructs: RawPlainStruct[] = [];
  let sawDrakiModel = false;
  let structName: string | undefined;
  let rawFields: RawField[] = [];
  const rawMethods: RawMethod[] = [];
  const inherentImpls: Array<{ targetName: string; body: string }> = [];
  const typeAliases = new Map<string, string>();
  const actionsImplTargets: string[] = [];
  const seenEnumNames = new Set<string>();
  const seenPlainStructs = new Set<string>();

  for (let i = 0; i < cleaned.length; ) {
    const { attrs, next } = parseLeadingAttrs(cleaned, i);
    i = next;
    if (hasCfgTestAttr(attrs)) {
      if (i >= cleaned.length) break;
      i = skipItemBody(cleaned, i);
      continue;
    }
    const hasModelAttr = findMarkerAttr(attrs, "draki_model", rsPath);
    const hasEnumAttr = findMarkerAttr(attrs, "draki_enum", rsPath);
    const hasActionsAttr = findMarkerAttr(attrs, "draki_actions", rsPath);
    if (hasModelAttr) sawDrakiModel = true;
    if (i >= cleaned.length) {
      if (hasEnumAttr) {
        throw new StaticEvalError(`Found #[draki_enum] in ${rsPath}, but no paired \`pub enum\` declaration.`);
      }
      if (hasActionsAttr) {
        throw new StaticEvalError(`Found #[draki_actions] in ${rsPath}, but no paired \`impl\` block.`);
      }
      break;
    }
    if (cleaned[i] === ";") {
      if (hasEnumAttr) {
        throw new StaticEvalError(`Found #[draki_enum] in ${rsPath}, but no paired \`pub enum\` declaration.`);
      }
      if (hasActionsAttr) {
        throw new StaticEvalError(`Found #[draki_actions] in ${rsPath}, but no paired \`impl\` block.`);
      }
      i++;
      continue;
    }
    const rest = cleaned.slice(i);

    const um = rest.match(/^(?:pub(?:\s*\([^)]*\))?\s+)?use\s+/);
    if (um) {
      if (hasEnumAttr) {
        throw new StaticEvalError(`Found #[draki_enum] in ${rsPath}, but no paired \`pub enum\` declaration.`);
      }
      if (hasActionsAttr) {
        throw new StaticEvalError(`Found #[draki_actions] in ${rsPath}, but no paired \`impl\` block.`);
      }
      const semi = findTopLevel(cleaned, i + um[0].length, ";");
      if (semi === -1) break;
      recordUseTree("", cleaned.slice(i + um[0].length, semi), useMap);
      i = semi + 1;
      continue;
    }

    const em = rest.match(PUB_ENUM_RE);
    const sm = !em ? rest.match(PUB_STRUCT_RE) : null;
    if (hasEnumAttr && !em) {
      throw new StaticEvalError(`Found #[draki_enum] in ${rsPath}, but no paired \`pub enum\` declaration.`);
    }
    if (hasActionsAttr && !/^(?:unsafe\s+)?impl\b/.test(rest)) {
      throw new StaticEvalError(`Found #[draki_actions] in ${rsPath}, but no paired \`impl\` block.`);
    }
    if (em && hasEnumAttr) {
      assertNoDrakiHelperAttrs("#[draki_enum]", attrs, rsPath);
      if (hasGenericParams(cleaned, i + em[0].length)) {
        throw new StaticEvalError(
          `#[draki_enum] "${em[1]!}" in ${rsPath} is generic. Generic enums are not supported.`,
        );
      }
      if (seenEnumNames.has(em[1]!)) {
        throw new StaticEvalError(`Duplicate #[draki_enum] "${em[1]!}" in ${rsPath}.`);
      }
      seenEnumNames.add(em[1]!);
      const afterGenerics = skipOptionalGenerics(cleaned, i + em[0].length);
      const b = afterGenerics === -1 ? -1 : findHeaderBodyDelim(cleaned, afterGenerics, "{;");
      if (b === -1 || cleaned[b] !== "{") {
        throw new StaticEvalError(`#[draki_enum] "${em[1]!}" in ${rsPath} must have a braced enum body.`);
      }
      const e = matchDelim(cleaned, b, "{", "}");
      if (e === -1) throw new StaticEvalError(`Unclosed #[draki_enum] "${em[1]!}" body in ${rsPath}.`);
      enums.push({ name: em[1]!, variants: parseEnumVariants(em[1]!, cleaned.slice(b + 1, e), rsPath) });
      i = e + 1;
    } else if (sm && hasModelAttr) {
      assertNoDrakiHelperAttrs("#[draki_model] struct", attrs, rsPath);
      if (structName) {
        throw new StaticEvalError(
          `Duplicate #[draki_model] struct "${sm[1]!}" in ${rsPath} (already parsed "${structName}").`,
        );
      }
      if (hasGenericParams(cleaned, i + sm[0].length)) {
        throw new StaticEvalError(
          `#[draki_model] struct "${sm[1]!}" in ${rsPath} is generic. Generic models are not supported.`,
        );
      }
      const afterGenerics = skipOptionalGenerics(cleaned, i + sm[0].length);
      if (afterGenerics === -1) {
        throw new StaticEvalError(`#[draki_model] struct "${sm[1]!}" in ${rsPath} has unclosed generic parameters.`);
      }
      if (cleaned[afterGenerics] === "(") {
        throw new StaticEvalError(
          `#[draki_model] struct "${sm[1]!}" in ${rsPath} must have named fields (tuple structs are not supported).`,
        );
      }
      if (cleaned[afterGenerics] === ";") {
        throw new StaticEvalError(
          `#[draki_model] struct "${sm[1]!}" in ${rsPath} must have named fields (unit structs are not supported).`,
        );
      }
      const b = findHeaderBodyDelim(cleaned, afterGenerics, "{;");
      if (b === -1 || cleaned[b] !== "{") {
        throw new StaticEvalError(`#[draki_model] struct "${sm[1]!}" in ${rsPath} must have named fields.`);
      }
      const e = matchDelim(cleaned, b, "{", "}");
      if (e === -1) throw new StaticEvalError(`Unclosed #[draki_model] struct "${sm[1]!}" body in ${rsPath}.`);
      structName = sm[1]!;
      rawFields = parseStructFields(cleaned.slice(b + 1, e), rsPath);
      i = e + 1;
    } else if (sm && !hasModelAttr) {
      if (hasGenericParams(cleaned, i + sm[0].length)) {
        i = skipItemBody(cleaned, i);
        continue;
      }
      if (seenPlainStructs.has(sm[1]!)) {
        throw new StaticEvalError(`Duplicate struct "${sm[1]!}" in ${rsPath}.`);
      }
      const afterGenerics = skipOptionalGenerics(cleaned, i + sm[0].length);
      if (
        afterGenerics !== -1 &&
        cleaned[afterGenerics] !== "(" &&
        cleaned[afterGenerics] !== ";"
      ) {
        const b = findHeaderBodyDelim(cleaned, afterGenerics, "{;");
        if (b !== -1 && cleaned[b] === "{") {
          const e = matchDelim(cleaned, b, "{", "}");
          if (e !== -1) {
            seenPlainStructs.add(sm[1]!);
            rawStructs.push({
              name: sm[1]!,
              rawFields: parsePlainStructFields(cleaned.slice(b + 1, e)),
            });
            i = e + 1;
            continue;
          }
        }
      }
      i = skipItemBody(cleaned, i);
    } else if (/^(?:unsafe\s+)?impl\b/.test(rest)) {
      const b = findHeaderBodyDelim(cleaned, i, "{;");
      if (b === -1 || cleaned[b] !== "{") { i = b === -1 ? cleaned.length : b + 1; continue; }
      const e = matchDelim(cleaned, b, "{", "}");
      if (e === -1) break;
      const implHeader = cleaned.slice(i, b).trim();
      const implBody = cleaned.slice(b + 1, e);
      const targetName = extractInherentImplTarget(implHeader);
      if (targetName) inherentImpls.push({ targetName, body: implBody });
      if (hasActionsAttr) {
        assertNoDrakiHelperAttrs("#[draki_actions] impl", attrs, rsPath);
        if (!targetName) {
          throw new StaticEvalError(
            `#[draki_actions] in ${rsPath} must be an inherent impl (impl Struct), not a trait impl (impl Trait for Struct).`,
          );
        }
        actionsImplTargets.push(targetName);
        rawMethods.push(...parseImplMethods(implBody, rsPath));
      }
      i = e + 1;
    } else {
      const alias = rest.match(/^(?:pub(?:\s*\([^)]*\))?\s+)?type\s+([A-Za-z_][A-Za-z0-9_]*)/);
      if (alias && !hasModelAttr && !hasEnumAttr && !hasActionsAttr) {
        const nameEnd = i + alias[0].length;
        if (!hasGenericParams(cleaned, nameEnd)) {
          const semi = findTopLevel(cleaned, nameEnd, ";");
          if (semi !== -1) {
            let rhs = cleaned.slice(nameEnd, semi).trim().replace(/^=\s*/, "");
            const whereIdx = findTopLevelKeyword(rhs, "where");
            if (whereIdx !== -1) rhs = rhs.slice(0, whereIdx).trim();
            if (rhs.length > 0) {
              if (typeAliases.has(alias[1]!)) {
                throw new StaticEvalError(`Duplicate type alias "${alias[1]!}" in ${rsPath}.`);
              }
              typeAliases.set(alias[1]!, normType(rhs));
            }
            i = semi + 1;
            continue;
          }
        }
      }
      i = skipItemBody(cleaned, i);
    }
  }

  if (!sawDrakiModel) return null;
  if (!structName) throw new StaticEvalError(`Found #[draki_model] in ${rsPath}, but no paired \`pub struct\` declaration.`);
  for (const target of actionsImplTargets) {
    if (target !== structName) {
      throw new StaticEvalError(
        `#[draki_actions] impl ${target} in ${rsPath} does not match #[draki_model] struct ${structName}.`,
      );
    }
  }
  const seenMethods = new Set<string>();
  for (const method of rawMethods) {
    if (seenMethods.has(method.name)) {
      throw new StaticEvalError(`Duplicate method "${method.name}" in #[draki_actions] impl ${structName} in ${rsPath}.`);
    }
    seenMethods.add(method.name);
  }
  const enumNames = new Set(enums.map((e) => e.name));
  const structNames = new Set(rawStructs.map((s) => s.name));
  const localTypes = new Set([...enumNames, ...structNames]);
  const resolveType = (raw: string) => {
    const rustType = applyTypeAliases(expandType(raw, useMap, localTypes), typeAliases, localTypes);
    return { rustType, ...rustTypeToTs(rustType, enumNames, structNames) };
  };
  const structs: ContractStruct[] = rawStructs.map((s) => ({
    name: s.name,
    fields: s.rawFields.map((f) => {
      const { rustType, tsType, enumName } = resolveType(f.rustType);
      return { name: f.name, rustType, tsType, ...(enumName ? { enumName } : {}) };
    }),
  }));
  const fields: ContractField[] = rawFields.map((f) => {
    const { rustType, tsType, enumName } = resolveType(f.rustType);
    return { name: f.name, rustType, tsType, autoSet: f.autoSet, autoToggle: f.autoToggle, ...(enumName ? { enumName } : {}) };
  });
  const methods: ContractMethod[] = rawMethods.map((m) => {
    const params: ContractParam[] = m.params.map((p) => {
      const { rustType, tsType, enumName } = resolveType(p.rustType);
      return { name: p.name, rustType, tsType, ...(enumName ? { enumName } : {}) };
    });
    if (m.receiver === "ref") {
      if (m.onMount) {
        throw new StaticEvalError(`Method "${m.name}" in ${rsPath} uses #[draki(on_mount)] but takes &self (expected &mut self).`);
      }
      if (m.thenMethod) {
        throw new StaticEvalError(`Method "${m.name}" in ${rsPath} uses #[draki(then = "${m.thenMethod}")] but takes &self (expected &mut self).`);
      }
      if (m.onPluginEvent) {
        throw new StaticEvalError(`Method "${m.name}" in ${rsPath} uses #[draki(on_plugin_event = "${m.onPluginEvent.plugin}:${m.onPluginEvent.kind}")] but takes &self (expected &mut self).`);
      }
      const { rustType: returnRustType, tsType: returnTsType } = resolveType(m.returnRustType ?? "()");
      const isListReturn = matchVecInner(returnRustType) !== null;
      return { name: m.name, kind: "getter", params, returnRustType, returnTsType, ...(isListReturn ? { isListReturn: true } : {}) };
    }
    if (m.onMount && params.length > 0) {
      throw new StaticEvalError(`Method "${m.name}" in ${rsPath} uses #[draki(on_mount)] and must take no parameters beyond &mut self.`);
    }
    if (m.onPluginEvent) {
      const ok = params.length === 0 || (params.length === 1 && isOwnedStringRustType(params[0]!.rustType));
      if (!ok) {
        throw new StaticEvalError(
          `Method "${m.name}" in ${rsPath} uses #[draki(on_plugin_event = "${m.onPluginEvent.plugin}:${m.onPluginEvent.kind}")] and must take no parameters or one \`String\` parameter beyond &mut self.`,
        );
      }
    }
    const retRust = m.returnRustType ? applyTypeAliases(expandType(m.returnRustType, useMap, localTypes), typeAliases, localTypes) : undefined;
    if (m.thenMethod) {
      return {
        name: m.name,
        kind: "async_action",
        params,
        ...(retRust ? { returnRustType: retRust } : {}),
        thenMethod: m.thenMethod,
        ...(m.onMount ? { onMount: true } : {}),
        ...(m.onPluginEvent ? { onPluginEvent: m.onPluginEvent } : {}),
      };
    }
    const returnsTask = Boolean(retRust && /^(?:[A-Za-z_][A-Za-z0-9_]*::)*Task<\s*\(\s*\)\s*>$/.test(retRust));
    return {
      name: m.name,
      kind: "action",
      params,
      ...(retRust ? { returnRustType: retRust } : {}),
      returnsTask,
      ...(m.onMount ? { onMount: true } : {}),
      ...(m.onPluginEvent ? { onPluginEvent: m.onPluginEvent } : {}),
    };
  });

  const methodByName = new Map(methods.map((m) => [m.name, m]));
  for (const m of methods) {
    if (m.kind !== "async_action" || !m.thenMethod) continue;
    if (m.thenMethod === m.name) {
      throw new StaticEvalError(
        `Async action "${m.name}" in ${rsPath} cannot reference itself via #[draki(then = "${m.thenMethod}")].`,
      );
    }
    const target = methodByName.get(m.thenMethod);
    if (!target) {
      throw new StaticEvalError(
        `Async action "${m.name}" in ${rsPath} references #[draki(then = "${m.thenMethod}")], which was not found in #[draki_actions] impl ${structName}.`,
      );
    }
    if (target.kind === "getter") {
      throw new StaticEvalError(
        `Async action "${m.name}" in ${rsPath} references #[draki(then = "${m.thenMethod}")], which takes &self (expected a &mut self method).`,
      );
    }
    if (target.params.length > 1) {
      throw new StaticEvalError(
        `Async action "${m.name}" in ${rsPath} references #[draki(then = "${m.thenMethod}")], which accepts ${target.params.length} parameters (expected 0 or 1 parameter beyond &mut self).`,
      );
    }
    if (target.kind !== "async_action") target.kind = "callback";
    if (target.params.length === 1) m.thenPayloadRustType = target.params[0]!.rustType;
  }

  for (const m of methods) {
    if (m.kind !== "async_action" || !m.thenMethod) continue;
    const trail = [m.name];
    const visited = new Set(trail);
    let curr: ContractMethod | undefined = m;
    while (curr?.kind === "async_action" && curr.thenMethod) {
      const nextName = curr.thenMethod;
      if (visited.has(nextName)) {
        const cycleStart = trail.indexOf(nextName);
        const cyclePath = [...trail.slice(cycleStart), nextName].join(" -> ");
        throw new StaticEvalError(
          `Cyclic #[draki(then = ...)] chain detected in ${rsPath}: ${cyclePath}.`,
        );
      }
      trail.push(nextName);
      visited.add(nextName);
      curr = methodByName.get(nextName);
    }
  }

  const hasNewConstructor = inherentImpls.some(
    (imp) => imp.targetName === structName && implHasPubFnNew(imp.body),
  );

  return {
    rsPath,
    genTsPath,
    structName,
    messageName: "Message",
    ...(hasNewConstructor ? { hasNewConstructor: true } : {}),
    enums,
    ...(structs.length > 0 ? { structs } : {}),
    fields,
    methods,
  };
}
