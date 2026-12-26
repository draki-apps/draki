import { readFile } from "node:fs/promises";
import {
  StaticEvalError,
  type ContractEnum,
  type ContractField,
  type ContractMethod,
  type ContractParam,
  type RustContractSpec,
} from "../types.ts";

const RUST_NUMS = new Set("usize isize i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64".split(" "));

function skipLiteral(src: string, i: number): number {
  const ch = src[i];
  if (ch === '"') {
    for (let j = i + 1; j < src.length; j++) {
      if (src[j] === "\\") j++;
      else if (src[j] === '"') return j + 1;
    }
    return src.length;
  }
  if (ch === "r" && !/[A-Za-z0-9_]/.test(src[i - 1] ?? "")) {
    let j = i + 1;
    while (src[j] === "#") j++;
    if (src[j] === '"') {
      const close = `"${"#".repeat(j - i - 1)}`;
      const end = src.indexOf(close, j + 1);
      return end === -1 ? src.length : end + close.length;
    }
  }
  if (ch === "'") {
    return src[i + 1] === "\\"
      ? src.indexOf("'", i + 3) + 1 || i + 1
      : src[i + 2] === "'"
        ? i + 3
        : -1;
  }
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

function findTopLevel(src: string, start: number, targets: string): number {
  let p = 0, b = 0;
  for (let i = start; i < src.length; i++) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) { i = lit - 1; continue; }
    const ch = src[i]!;
    if (ch === "(") p++; else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++; else if (ch === "]" && b > 0) b--;
    else if (!p && !b && targets.includes(ch)) return i;
  }
  return -1;
}

function skipItemBody(src: string, start: number): number {
  const idx = findTopLevel(src, start, ";{");
  return idx === -1 ? src.length : src[idx] === ";" ? idx + 1 : matchDelim(src, idx, "{", "}") + 1 || src.length;
}

function splitTopLevel(src: string): string[] {
  const parts: string[] = [];
  let p = 0, b = 0, c = 0, a = 0, start = 0;
  for (let i = 0; i < src.length; i++) {
    const lit = skipLiteral(src, i);
    if (lit !== -1) { i = lit - 1; continue; }
    const ch = src[i]!;
    if (ch === "(") p++; else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++; else if (ch === "]" && b > 0) b--;
    else if (ch === "{") c++; else if (ch === "}" && c > 0) c--;
    else if (ch === "<") a++;
    else if (ch === ">" && src[i - 1] !== "-" && src[i - 1] !== "=" && a > 0) a--;
    else if (ch === "," && !p && !b && !c && !a) { parts.push(src.slice(start, i)); start = i + 1; }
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

const hasMarkerAttr = (attrs: readonly string[], marker: string) =>
  attrs.some((a) => new RegExp(`^(?:[A-Za-z_][A-Za-z0-9_]*::)*${marker}(?:\\s*\\([\\s\\S]*\\))?$`).test(a));
const pascalToKebab = (name: string) =>
  name.replace(/([a-z0-9])([A-Z])/g, "$1-$2").replace(/([A-Z]+)([A-Z][a-z])/g, "$1-$2").toLowerCase();
const normType = (raw: string) =>
  raw.replace(/\s+/g, " ").replace(/\s*,\s*>/g, ">").replace(/<\s+/g, "<").replace(/\s+>/g, ">").replace(/\s*::\s*/g, "::").trim();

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

function expandType(rustType: string, useMap: ReadonlyMap<string, string>, enums: ReadonlySet<string>): string {
  if (useMap.size === 0) return rustType;
  return rustType.replace(
    /(?<![A-Za-z0-9_':])([A-Za-z_][A-Za-z0-9_]*)((?:::[A-Za-z_][A-Za-z0-9_]*)*)/g,
    (full, head: string, tail: string) =>
      enums.has(full) || (!tail && enums.has(head)) ? full : useMap.has(head) ? `${useMap.get(head)!}${tail}` : full,
  );
}

function rustTypeToTs(rustType: string, enums: ReadonlySet<string>): { tsType: string; enumName?: string } {
  const norm = normType(rustType);
  if (!norm || norm === "()") return { tsType: "void" };
  const deref = norm.replace(/^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?(?:mut\s+)?/, "").trim();
  if (enums.has(norm)) return { tsType: norm, enumName: norm };
  if (enums.has(deref)) return { tsType: deref, enumName: deref };
  if (deref === "bool") return { tsType: "boolean" };
  if (deref === "str" || deref === "String" || deref === "std::string::String" || /^(?:std::borrow::)?Cow<[^,]+,\s*str>$/.test(deref)) {
    return { tsType: "string" };
  }
  if (RUST_NUMS.has(deref)) return { tsType: "number" };
  const vecM = norm.match(/^(?:std::vec::)?Vec<([\s\S]+)>$/) ?? norm.match(/^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?\[([\s\S]+)\]$/);
  if (vecM) {
    const inner = rustTypeToTs(vecM[1]!, enums);
    if (inner.tsType === "string" || inner.tsType === "number" || inner.tsType === "boolean") {
      return { tsType: `readonly ${inner.tsType}[]` };
    }
    if (inner.enumName) return { tsType: `readonly ${inner.enumName}[]` };
  }
  return { tsType: "unknown" };
}

interface RawField { name: string; rustType: string; autoSet: boolean; autoToggle: boolean; }
interface RawMethod { name: string; receiver: "ref" | "mut"; params: Array<{ name: string; rustType: string }>; returnRustType?: string; thenMethod?: string; onMount?: boolean; }

function parseStructFields(body: string, rsPath: string): RawField[] {
  const fields: RawField[] = [];
  for (const part of splitTopLevel(body)) {
    const { attrs, next } = parseLeadingAttrs(part, 0);
    const rest = part.slice(next).trim();
    if (!rest) continue;
    let autoSet = false, autoToggle = false;
    for (const a of attrs) {
      const m = a.match(/^draki\s*\(([\s\S]*)\)$/);
      if (m) for (const tok of m[1]!.split(",").map((t) => t.trim())) {
        if (tok === "toggle") { autoToggle = true; autoSet = true; } else if (tok === "set") autoSet = true;
      }
    }
    const pm = rest.match(/^pub(?:\s*\([^)]*\))?\s+([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$/);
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

function parseImplMethods(body: string): RawMethod[] {
  const methods: RawMethod[] = [];
  for (let i = 0; i < body.length; ) {
    const { attrs, next } = parseLeadingAttrs(body, i);
    i = next;
    if (i >= body.length) break;
    if (body[i] === ";") { i++; continue; }
    const fnMatch = body.slice(i).match(/^pub(?:\s*\([^)]*\))?\s+(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^>]*>)?\s*\(/);
    if (!fnMatch) { i = skipItemBody(body, i); continue; }
    const openParen = i + fnMatch[0].length - 1;
    const closeParen = matchDelim(body, openParen, "(", ")");
    if (closeParen === -1) break;
    const delimIdx = findTopLevel(body, closeParen + 1, "{;");
    if (delimIdx === -1 || body[delimIdx] !== "{") { i = delimIdx === -1 ? body.length : delimIdx + 1; continue; }
    const closeBrace = matchDelim(body, delimIdx, "{", "}");
    const header = body.slice(closeParen + 1, delimIdx).trim();
    const rawParams = splitTopLevel(body.slice(openParen + 1, closeParen)).map((s) => s.trim()).filter(Boolean);
    i = closeBrace === -1 ? body.length : closeBrace + 1;
    if (rawParams.length === 0) continue;
    const receiver: "ref" | "mut" | null =
      /^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?mut\s+self$/.test(rawParams[0]!) ? "mut"
      : /^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?self$/.test(rawParams[0]!) ? "ref" : null;
    if (!receiver) continue;
    const params = rawParams.slice(1).flatMap((rp) => {
      const pm = rp.slice(parseLeadingAttrs(rp, 0).next).trim().match(/^(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$/);
      return pm ? [{ name: pm[1]!, rustType: normType(pm[2]!) }] : [];
    });
    const retClean = header.match(/^->\s*([\s\S]+)$/)?.[1]!.replace(/\bwhere\b[\s\S]*$/, "").trim();
    const drakiAttrBodies = attrs.map((a) => a.match(/^draki\s*\(([\s\S]*)\)$/)?.[1]).filter((b): b is string => Boolean(b));
    const thenMethod = drakiAttrBodies.map((b) => b.match(/\bthen\s*=\s*"([^"]+)"/)?.[1]).find(Boolean);
    const onMount = drakiAttrBodies.some((b) => b.split(",").map((t) => t.trim()).includes("on_mount"));
    methods.push({
      name: fnMatch[1]!, receiver, params,
      ...(retClean ? { returnRustType: normType(retClean) } : {}),
      ...(thenMethod ? { thenMethod } : {}),
      ...(onMount ? { onMount: true } : {}),
    });
  }
  return methods;
}

export async function parseRustContract(rsPath: string, genTsPath: string): Promise<RustContractSpec | null> {
  const cleaned = stripRustComments(await readFile(rsPath, "utf8"));
  if (!/#\[(?:[A-Za-z_][A-Za-z0-9_]*::)*draki_model\b/.test(cleaned)) return null;

  const useMap = new Map<string, string>();
  for (const m of cleaned.matchAll(/(?:^|[\s;{}])(?:pub(?:\s*\([^)]*\))?\s+)?use\s+([^;]+);/g)) recordUseTree("", m[1]!, useMap);
  const enums: ContractEnum[] = [];
  let structName: string | undefined;
  let rawFields: RawField[] = [];
  const rawMethods: RawMethod[] = [];

  for (let i = 0; i < cleaned.length; ) {
    const { attrs, next } = parseLeadingAttrs(cleaned, i);
    i = next;
    if (i >= cleaned.length) break;
    if (cleaned[i] === ";") { i++; continue; }
    const rest = cleaned.slice(i);
    const em = rest.match(/^pub(?:\s*\([^)]*\))?\s+enum\s+([A-Za-z_][A-Za-z0-9_]*)\b/);
    const sm = !em ? rest.match(/^pub(?:\s*\([^)]*\))?\s+struct\s+([A-Za-z_][A-Za-z0-9_]*)\b/) : null;
    if (em && hasMarkerAttr(attrs, "draki_enum")) {
      const b = cleaned.indexOf("{", i + em[0].length), e = b === -1 ? -1 : matchDelim(cleaned, b, "{", "}");
      if (e === -1) break;
      const variants = splitTopLevel(cleaned.slice(b + 1, e)).flatMap((part) => {
        const vm = part.slice(parseLeadingAttrs(part, 0).next).trim().match(/^([A-Za-z_][A-Za-z0-9_]*)\b/);
        return vm ? [{ name: vm[1]!, value: pascalToKebab(vm[1]!) }] : [];
      });
      enums.push({ name: em[1]!, variants }); i = e + 1;
    } else if (sm && hasMarkerAttr(attrs, "draki_model")) {
      const b = cleaned.indexOf("{", i + sm[0].length), e = b === -1 ? -1 : matchDelim(cleaned, b, "{", "}");
      if (b === -1) throw new StaticEvalError(`#[draki_model] struct "${sm[1]!}" in ${rsPath} must have named fields.`);
      if (e === -1) break;
      structName = sm[1]!; rawFields = parseStructFields(cleaned.slice(b + 1, e), rsPath); i = e + 1;
    } else if (/^(?:unsafe\s+)?impl\b/.test(rest) && hasMarkerAttr(attrs, "draki_actions")) {
      const b = cleaned.indexOf("{", i), e = b === -1 ? -1 : matchDelim(cleaned, b, "{", "}");
      if (e === -1) break;
      rawMethods.push(...parseImplMethods(cleaned.slice(b + 1, e))); i = e + 1;
    } else i = skipItemBody(cleaned, i);
  }

  if (!structName) throw new StaticEvalError(`Found #[draki_model] in ${rsPath}, but no paired \`pub struct\` declaration.`);
  const enumNames = new Set(enums.map((e) => e.name));
  const resolveType = (raw: string) => { const rustType = expandType(raw, useMap, enumNames); return { rustType, ...rustTypeToTs(rustType, enumNames) }; };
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
      const { rustType: returnRustType, tsType: returnTsType } = resolveType(m.returnRustType ?? "()");
      const isListReturn = /^(?:(?:std::vec::)?Vec<|&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?\[)/.test(returnRustType);
      return { name: m.name, kind: "getter", params, returnRustType, returnTsType, ...(isListReturn ? { isListReturn: true } : {}) };
    }
    if (m.onMount && params.length > 0) {
      throw new StaticEvalError(`Method "${m.name}" in ${rsPath} uses #[draki(on_mount)] and must take no parameters beyond &mut self.`);
    }
    if (m.thenMethod) {
      return {
        name: m.name,
        kind: "async_action",
        params,
        ...(m.returnRustType ? { returnRustType: m.returnRustType } : {}),
        thenMethod: m.thenMethod,
        ...(m.onMount ? { onMount: true } : {}),
      };
    }
    const retRust = m.returnRustType ? expandType(m.returnRustType, useMap, enumNames) : undefined;
    const returnsTask = Boolean(retRust && /^(?:[A-Za-z_][A-Za-z0-9_]*::)*Task<\s*\(\s*\)\s*>$/.test(retRust));
    return {
      name: m.name,
      kind: "action",
      params,
      ...(retRust ? { returnRustType: retRust } : {}),
      returnsTask,
      ...(m.onMount ? { onMount: true } : {}),
    };
  });

  for (const m of methods) {
    if (m.kind !== "async_action" || !m.thenMethod) continue;
    const target = methods.find((c) => c.name === m.thenMethod);
    if (!target) throw new StaticEvalError(`Async action "${m.name}" in ${rsPath} references #[draki(then = "${m.thenMethod}")], which was not found in #[draki_actions] impl ${structName}.`);
    if (target.kind !== "async_action") {
      target.kind = "callback";
    }
    if (target.params.length === 1) m.thenPayloadRustType = target.params[0]!.rustType;
  }

  const hasNewConstructor = /\bpub\s+fn\s+new\s*\(/.test(cleaned);

  return {
    rsPath,
    genTsPath,
    structName,
    messageName: "Message",
    ...(hasNewConstructor ? { hasNewConstructor: true } : {}),
    enums,
    fields,
    methods,
  };
}
