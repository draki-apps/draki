import {
  StaticEvalError,
  toSnakeCase,
  type IrExpr,
  type IrValue,
  type LocalStateDecl,
  type LocalStructField,
  type LocalStructFieldKind,
  type LocalStructInitialRecord,
  type LocalStructInitialValue,
  type PrimitiveTag,
} from "@draki/core";
import type { EmitViewContext, LoopVarInfo } from "./context.ts";

export interface RgbaColor {
  r: number;
  g: number;
  b: number;
  a?: number;
}

export type RadiusValue =
  | number
  | { top_left: number; top_right: number; bottom_right: number; bottom_left: number };

const RUST_2024_KEYWORDS = new Set([
  // Strict keywords (Rust 2024)
  "as",
  "async",
  "await",
  "break",
  "const",
  "continue",
  "crate",
  "dyn",
  "else",
  "enum",
  "extern",
  "false",
  "fn",
  "for",
  "gen",
  "if",
  "impl",
  "in",
  "let",
  "loop",
  "match",
  "mod",
  "move",
  "mut",
  "pub",
  "ref",
  "return",
  "self",
  "Self",
  "static",
  "struct",
  "super",
  "trait",
  "true",
  "type",
  "unsafe",
  "use",
  "where",
  "while",
  // Reserved keywords (Rust 2024)
  "abstract",
  "become",
  "box",
  "do",
  "final",
  "macro",
  "override",
  "priv",
  "try",
  "typeof",
  "unsized",
  "virtual",
  "yield",
]);

export function escapeRustString(str: string): string {
  let out = '"';
  for (let i = 0; i < str.length; i++) {
    const ch = str[i]!;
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

    const code = str.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      out += `\\u{${code.toString(16).padStart(2, "0")}}`;
    } else if (code >= 0xd800 && code <= 0xdbff) {
      const next = i + 1 < str.length ? str.charCodeAt(i + 1) : 0;
      if (next >= 0xdc00 && next <= 0xdfff) {
        out += ch + str[i + 1]!;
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

export function assertIdent(name: string, label = "identifier"): string {
  if (name === "_" || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) {
    throw new StaticEvalError(`Invalid Rust ${label} "${name}".`);
  }
  if (RUST_2024_KEYWORDS.has(name)) {
    throw new StaticEvalError(
      `Invalid Rust ${label} "${name}": "${name}" is a reserved Rust 2024 keyword.`,
    );
  }
  return name;
}

export function formatFloat(n: number): string {
  if (Number.isNaN(n)) return "f32::NAN";
  if (n === Infinity) return "f32::INFINITY";
  if (n === -Infinity) return "f32::NEG_INFINITY";
  if (Object.is(n, -0)) return "0.0_f32";
  if (!Number.isFinite(Math.fround(n))) return n > 0 ? "f32::INFINITY" : "f32::NEG_INFINITY";
  const text = String(n);
  if (text.includes(".") || text.includes("e") || text.includes("E")) return `${text}_f32`;
  return `${text}.0_f32`;
}

export function formatIntOrFloat(n: number): string {
  if (Number.isInteger(n) && n >= 0 && n <= 65535) return String(n);
  return formatFloat(n);
}

export type StateSource = "data" | "ui";

export function statePathExpr(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): string {
  const segments = path.map((seg) => assertIdent(toSnakeCase(seg), "field"));
  const recv =
    source === "data"
      ? (ctx.dataReceiver ?? "state")
      : source === "ui"
        ? (ctx.uiReceiver ?? "state")
        : "state";
  return `${recv}.${segments.join(".")}`;
}

export function loopItemExpr(varName: string, path: string[]): string {
  const ident = assertIdent(varName, "loop variable");
  if (path.length === 0) return ident;
  const segments = path.map((seg) => assertIdent(toSnakeCase(seg), "field"));
  return `${ident}.${segments.join(".")}`;
}

export function getLoopVarInfo(varName: string, ctx: EmitViewContext): LoopVarInfo {
  const entry = ctx.loopVars?.get(varName);
  if (entry) return entry;
  return {
    owned: Boolean(ctx.loopItemOwned),
    localBorrow: Boolean(ctx.loopItemLocalBorrow),
  };
}

export type ScopedCapableLocalStateDecl = Extract<
  LocalStateDecl,
  { kind: "bool" | "int" | "float" | "string" | "string_list" | "struct" | "struct_list" }
>;

export type ScopedLocalStateDecl = Extract<
  LocalStateDecl,
  { kind: "bool" | "int" | "float" | "string" | "string_list" }
> & { scoped_by_index: true };

export interface LocalStateInfo {
  decl: LocalStateDecl;
  structField?: LocalStructField;
  /** Validated snake_case field segments from root struct down to `structField` (e.g. `["profile", "full_bio"]`). */
  rustFieldPath?: string[];
  /** Original LocalStructField chain from root struct down to `structField`. */
  structFieldChain?: LocalStructField[];
}

export type ScopedLocalStateInfo =
  | {
      mode: "index";
      decl: ScopedCapableLocalStateDecl;
      structField?: LocalStructField;
      rustFieldPath?: string[];
      structFieldChain?: LocalStructField[];
      indexVar: string;
    }
  | {
      mode: "key";
      decl: ScopedCapableLocalStateDecl;
      structField?: LocalStructField;
      rustFieldPath?: string[];
      structFieldChain?: LocalStructField[];
      keyExpr: IrExpr;
    };

export function structFieldRustType(
  kind: LocalStructFieldKind,
  structName?: string,
): string {
  switch (kind) {
    case "bool":
      return "bool";
    case "int":
      return "i32";
    case "float":
      return "f32";
    case "string":
      return "String";
    case "string_list":
      return "Vec<String>";
    case "struct": {
      if (!structName) {
        throw new StaticEvalError(`Struct field is missing struct_name.`);
      }
      return assertIdent(structName, "struct");
    }
    case "struct_list": {
      if (!structName) {
        throw new StaticEvalError(`Struct list field is missing struct_name.`);
      }
      return `Vec<${assertIdent(structName, "struct")}>`;
    }
  }
}

export interface ResolvedStructFieldPath {
  field: LocalStructField;
  rustSegments: string[];
  dottedRustPath: string;
  chain: LocalStructField[];
}

export function resolveStructFieldPath(
  fields: readonly LocalStructField[],
  pathOrDotted: readonly string[] | string,
  contextLabel = "struct",
): ResolvedStructFieldPath {
  const rawSegments =
    typeof pathOrDotted === "string" ? pathOrDotted.split(".") : [...pathOrDotted];
  if (rawSegments.length === 0 || rawSegments.some((s) => s.length === 0)) {
    throw new StaticEvalError(`Empty struct field path on ${contextLabel}.`);
  }
  let currentFields = fields;
  const rustSegments: string[] = [];
  const chain: LocalStructField[] = [];
  let leaf: LocalStructField | undefined;

  for (let i = 0; i < rawSegments.length; i++) {
    const seg = rawSegments[i]!;
    const segSnake = toSnakeCase(seg);
    const match = currentFields.find(
      (f) => f.rust_name === seg || f.rust_name === segSnake || f.name === seg,
    );
    if (!match) {
      throw new StaticEvalError(
        `Unknown struct field "${rawSegments.join(".")}" on ${contextLabel}.`,
      );
    }
    rustSegments.push(assertIdent(toSnakeCase(match.rust_name), "struct field"));
    chain.push(match);
    if (i === rawSegments.length - 1) {
      leaf = match;
    } else {
      if (match.kind !== "struct" || !match.struct_fields) {
        throw new StaticEvalError(
          `Cannot traverse nested field "${rawSegments.join(".")}" through non-struct field "${match.rust_name}" (${match.kind}) on ${contextLabel}.`,
        );
      }
      currentFields = match.struct_fields;
    }
  }
  return {
    field: leaf!,
    rustSegments,
    dottedRustPath: rustSegments.join("."),
    chain,
  };
}

export function findStructFieldsByName(
  decls: readonly LocalStateDecl[] | undefined,
  structName: string | undefined,
): readonly LocalStructField[] | undefined {
  if (!decls || !structName) return undefined;
  const searchFields = (
    fields: readonly LocalStructField[],
  ): readonly LocalStructField[] | undefined => {
    for (const f of fields) {
      if ((f.kind === "struct" || f.kind === "struct_list") && f.struct_fields) {
        if (f.struct_name === structName) return f.struct_fields;
        const deeper = searchFields(f.struct_fields);
        if (deeper) return deeper;
      }
    }
    return undefined;
  };
  for (const decl of decls) {
    if (decl.kind === "struct" || decl.kind === "struct_list") {
      if (decl.struct_name === structName) return decl.fields;
      const deeper = searchFields(decl.fields);
      if (deeper) return deeper;
    }
  }
  return undefined;
}

export function emitStructFieldInitialValue(
  fieldOrKind: LocalStructField | LocalStructFieldKind,
  val: LocalStructInitialValue | undefined,
  modPrefix?: string,
): string {
  const kind = typeof fieldOrKind === "string" ? fieldOrKind : fieldOrKind.kind;
  switch (kind) {
    case "bool":
      return String(Boolean(val));
    case "int":
      return `${Math.round(Number(val ?? 0))}`;
    case "float":
      return formatFloat(Number(val ?? 0));
    case "string":
      return `${escapeRustString(String(val ?? ""))}.to_string()`;
    case "string_list": {
      const arr = Array.isArray(val) ? val : [];
      if (arr.length === 0) return "Vec::new()";
      const items = arr.map((s) => `${escapeRustString(String(s))}.to_string()`).join(", ");
      return `vec![${items}]`;
    }
    case "struct": {
      if (typeof fieldOrKind === "string" || !fieldOrKind.struct_name || !fieldOrKind.struct_fields) {
        throw new StaticEvalError(`Nested struct field is missing struct_name or struct_fields.`);
      }
      const record =
        val && typeof val === "object" && !Array.isArray(val)
          ? (val as LocalStructInitialRecord)
          : {};
      return emitStructInitExpr(
        fieldOrKind.struct_name,
        fieldOrKind.struct_fields,
        record,
        modPrefix,
      );
    }
    case "struct_list": {
      if (typeof fieldOrKind === "string" || !fieldOrKind.struct_name || !fieldOrKind.struct_fields) {
        throw new StaticEvalError(
          `Nested struct_list field is missing struct_name or struct_fields.`,
        );
      }
      const arr = Array.isArray(val) ? (val as LocalStructInitialRecord[]) : [];
      return emitStructListInitExpr(
        fieldOrKind.struct_name,
        fieldOrKind.struct_fields,
        arr,
        modPrefix,
      );
    }
  }
}

export function emitStructInitExpr(
  structName: string,
  fields: readonly LocalStructField[],
  initial: Record<string, LocalStructInitialValue>,
  modPrefix?: string,
): string {
  const nameIdent = assertIdent(structName, "struct");
  const qualName = modPrefix ? `${modPrefix}::${nameIdent}` : nameIdent;
  const assigns = fields.map((f) => {
    const rustField = assertIdent(toSnakeCase(f.rust_name), "field");
    const initVal =
      Object.prototype.hasOwnProperty.call(initial, f.rust_name)
        ? initial[f.rust_name]
        : initial[f.name];
    return `${rustField}: ${emitStructFieldInitialValue(f, initVal, modPrefix)}`;
  });
  return `${qualName} { ${assigns.join(", ")} }`;
}

export function emitStructListInitExpr(
  structName: string,
  fields: readonly LocalStructField[],
  initial: readonly Record<string, LocalStructInitialValue>[],
  modPrefix?: string,
): string {
  if (initial.length === 0) return "Vec::new()";
  const items = initial
    .map((row) => emitStructInitExpr(structName, fields, row, modPrefix))
    .join(", ");
  return `vec![${items}]`;
}

export function isDeclScopedByIndex(decl: LocalStateDecl): boolean {
  return "scoped_by_index" in decl && decl.scoped_by_index === true;
}

export function isDeclScopedByKey(decl: LocalStateDecl): boolean {
  return "scoped_by_key" in decl && decl.scoped_by_key === true;
}

export function lookupLocalStateInfo(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateInfo | undefined {
  if (source === "data" || path.length === 0 || !ctx.autoMessages) return undefined;
  const rootId = toSnakeCase(path[0]!);
  const decl = ctx.autoMessages.decls.find((d) => d.id === path[0] || d.id === rootId);
  if (!decl) return undefined;
  if (path.length === 1) return { decl };
  if (decl.kind === "struct") {
    let currentFields: readonly LocalStructField[] = decl.fields;
    const rustFieldPath: string[] = [];
    const structFieldChain: LocalStructField[] = [];
    let leaf: LocalStructField | undefined;
    for (let i = 1; i < path.length; i++) {
      const seg = path[i]!;
      const segSnake = toSnakeCase(seg);
      const match = currentFields.find(
        (f) => f.rust_name === seg || f.rust_name === segSnake || f.name === seg,
      );
      if (!match) return undefined;
      rustFieldPath.push(assertIdent(toSnakeCase(match.rust_name), "field"));
      structFieldChain.push(match);
      if (i === path.length - 1) {
        leaf = match;
      } else if (match.kind === "struct" && match.struct_fields) {
        currentFields = match.struct_fields;
      } else {
        return undefined;
      }
    }
    if (leaf) {
      return { decl, structField: leaf, rustFieldPath, structFieldChain };
    }
  }
  return undefined;
}

export function lookupEffectiveLocalStateKind(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateDecl["kind"] | undefined {
  const info = lookupLocalStateInfo(path, ctx, source);
  if (!info) return undefined;
  return info.structField ? info.structField.kind : info.decl.kind;
}

export function lookupLocalStateDecl(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateDecl | undefined {
  if (path.length !== 1) return undefined;
  return lookupLocalStateInfo(path, ctx, source)?.decl;
}

export function isScopedLocalStateInfo(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyExpr?: IrExpr,
): ScopedLocalStateInfo | undefined {
  const info = lookupLocalStateInfo(path, ctx, source);
  if (!info) return undefined;
  const nestedMeta =
    info.structField !== undefined
      ? {
          structField: info.structField,
          ...(info.rustFieldPath ? { rustFieldPath: info.rustFieldPath } : {}),
          ...(info.structFieldChain ? { structFieldChain: info.structFieldChain } : {}),
        }
      : {};
  if (keyExpr && isDeclScopedByKey(info.decl)) {
    return {
      mode: "key",
      decl: info.decl as ScopedCapableLocalStateDecl,
      ...nestedMeta,
      keyExpr,
    };
  }
  if (indexVar && isDeclScopedByIndex(info.decl)) {
    return {
      mode: "index",
      decl: info.decl as ScopedCapableLocalStateDecl,
      ...nestedMeta,
      indexVar,
    };
  }
  return undefined;
}

export function isScopedLocalState(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
): ScopedLocalStateDecl | undefined {
  if (!indexVar) return undefined;
  const decl = lookupLocalStateDecl(path, ctx, source);
  if (decl && "scoped_by_index" in decl && decl.scoped_by_index) {
    return decl as ScopedLocalStateDecl;
  }
  return undefined;
}

export function stateReceiverExpr(ctx: EmitViewContext, source?: StateSource): string {
  return source === "data"
    ? (ctx.dataReceiver ?? "state")
    : source === "ui"
      ? (ctx.uiReceiver ?? "state")
      : "state";
}

function lookupNestedInitialValue(
  initial: LocalStructInitialRecord,
  chain: readonly LocalStructField[],
): LocalStructInitialValue | undefined {
  let curr: LocalStructInitialValue | undefined = initial;
  for (const field of chain) {
    if (!curr || typeof curr !== "object" || Array.isArray(curr)) return undefined;
    const rec = curr as LocalStructInitialRecord;
    curr = Object.prototype.hasOwnProperty.call(rec, field.rust_name)
      ? rec[field.rust_name]
      : rec[field.name];
  }
  return curr;
}

export function emitScopedStateReadFromKeyRef(
  rootBase: string,
  recv: string,
  decl: ScopedCapableLocalStateDecl,
  structField: LocalStructField | undefined,
  keyRefExpr: string,
  rustFieldPath?: readonly string[],
  structFieldChain?: readonly LocalStructField[],
): string {
  if (structField && decl.kind === "struct") {
    const rfPath =
      rustFieldPath && rustFieldPath.length > 0
        ? rustFieldPath.join(".")
        : assertIdent(toSnakeCase(structField.rust_name), "field");
    const initVal =
      structFieldChain && structFieldChain.length > 0
        ? lookupNestedInitialValue(decl.initial, structFieldChain)
        : Object.prototype.hasOwnProperty.call(decl.initial, structField.rust_name)
          ? decl.initial[structField.rust_name]
          : decl.initial[structField.name];
    switch (structField.kind) {
      case "bool":
        return `${rootBase}.get(${keyRefExpr}).map(|__s| __s.${rfPath}).unwrap_or(${Boolean(initVal)})`;
      case "int":
        return `${rootBase}.get(${keyRefExpr}).map(|__s| __s.${rfPath}).unwrap_or(${Math.round(Number(initVal ?? 0))}_i32)`;
      case "float":
        return `${rootBase}.get(${keyRefExpr}).map(|__s| __s.${rfPath}).unwrap_or(${formatFloat(Number(initVal ?? 0))})`;
      case "string":
        return `${rootBase}.get(${keyRefExpr}).map(|__s| __s.${rfPath}.as_str()).unwrap_or(${escapeRustString(String(initVal ?? ""))})`;
      case "string_list": {
        const arr = Array.isArray(initVal) ? initVal : [];
        if (arr.length === 0) {
          return `${rootBase}.get(${keyRefExpr}).map(|__s| __s.${rfPath}.as_slice()).unwrap_or(&[])`;
        }
        const items = arr.map((s) => `${escapeRustString(String(s))}.to_string()`).join(", ");
        return `{ static __DRAKI_DEFAULT: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec![${items}]); ${rootBase}.get(${keyRefExpr}).map(|__s| __s.${rfPath}.as_slice()).unwrap_or(__DRAKI_DEFAULT.as_slice()) }`;
      }
      case "struct": {
        const fieldId = assertIdent(decl.id, "state field");
        return `${rootBase}.get(${keyRefExpr}).map(|__s| &__s.${rfPath}).unwrap_or_else(|| &${recv}.__draki_default_${fieldId}().${rfPath})`;
      }
      case "struct_list": {
        const fieldId = assertIdent(decl.id, "state field");
        return `${rootBase}.get(${keyRefExpr}).map(|__s| __s.${rfPath}.as_slice()).unwrap_or_else(|| ${recv}.__draki_default_${fieldId}().${rfPath}.as_slice())`;
      }
    }
  }
  switch (decl.kind) {
    case "bool":
      return `${rootBase}.get(${keyRefExpr}).copied().unwrap_or(${decl.initial})`;
    case "int":
      return `${rootBase}.get(${keyRefExpr}).copied().unwrap_or(${Math.round(decl.initial)}_i32)`;
    case "float":
      return `${rootBase}.get(${keyRefExpr}).copied().unwrap_or(${formatFloat(decl.initial)})`;
    case "string":
      return `${rootBase}.get(${keyRefExpr}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)})`;
    case "string_list": {
      if (decl.initial.length === 0) {
        return `${rootBase}.get(${keyRefExpr}).map(Vec::as_slice).unwrap_or(&[])`;
      }
      const items = decl.initial
        .map((s) => `${escapeRustString(s)}.to_string()`)
        .join(", ");
      return `{ static __DRAKI_DEFAULT: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec![${items}]); ${rootBase}.get(${keyRefExpr}).map(Vec::as_slice).unwrap_or(__DRAKI_DEFAULT.as_slice()) }`;
    }
    case "struct": {
      const fieldId = assertIdent(decl.id, "state field");
      return `${rootBase}.get(${keyRefExpr}).unwrap_or_else(|| ${recv}.__draki_default_${fieldId}())`;
    }
    case "struct_list": {
      const fieldId = assertIdent(decl.id, "state field");
      return `${rootBase}.get(${keyRefExpr}).map(Vec::as_slice).unwrap_or_else(|| ${recv}.__draki_default_${fieldId}())`;
    }
  }
}

export function emitScopedStateRead(
  base: string,
  decl: ScopedLocalStateDecl,
  indexVar: string,
): string {
  const idx = assertIdent(indexVar, "loop index");
  return emitScopedStateReadFromKeyRef(base, "state", decl, undefined, `&${idx}`);
}

export function emitStateValueExpr(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyExprCode?: string,
): string {
  const scoped = isScopedLocalStateInfo(
    path,
    ctx,
    source,
    indexVar,
    keyExprCode !== undefined ? { kind: "literal_string", value: "" } : undefined,
  );
  if (scoped) {
    const rootBase = statePathExpr([scoped.decl.id], ctx, source);
    const recv = stateReceiverExpr(ctx, source);
    if (scoped.mode === "key" && keyExprCode !== undefined) {
      return emitScopedStateReadFromKeyRef(
        rootBase,
        recv,
        scoped.decl,
        scoped.structField,
        `&${keyExprCode}`,
        scoped.rustFieldPath,
        scoped.structFieldChain,
      );
    }
    if (scoped.mode === "index") {
      const idx = assertIdent(scoped.indexVar, "loop index");
      return emitScopedStateReadFromKeyRef(
        rootBase,
        recv,
        scoped.decl,
        scoped.structField,
        `&${idx}`,
        scoped.rustFieldPath,
        scoped.structFieldChain,
      );
    }
  }
  return statePathExpr(path, ctx, source);
}

export function readNumber(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): number | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind !== "number") {
    throw new StaticEvalError(`<${tag}> prop "${key}" expected number.`);
  }
  return val.value;
}

export function readBool(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): boolean | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind !== "boolean") {
    throw new StaticEvalError(`<${tag}> prop "${key}" expected boolean.`);
  }
  return val.value;
}

export function readString(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): string | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind !== "string") {
    throw new StaticEvalError(`<${tag}> prop "${key}" expected string.`);
  }
  return val.value;
}

export function readColor(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): RgbaColor | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind !== "color") {
    throw new StaticEvalError(`<${tag}> prop "${key}" expected color.`);
  }
  return val.a !== undefined
    ? { r: val.r, g: val.g, b: val.b, a: val.a }
    : { r: val.r, g: val.g, b: val.b };
}

export function readRadius(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): RadiusValue | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind === "number") return val.value;
  if (val.kind === "radius") {
    return {
      top_left: val.top_left,
      top_right: val.top_right,
      bottom_right: val.bottom_right,
      bottom_left: val.bottom_left,
    };
  }
  throw new StaticEvalError(`<${tag}> prop "${key}" expected radius.`);
}

export function readLength(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): Extract<IrValue, { kind: "length" }> | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind !== "length") {
    throw new StaticEvalError(`<${tag}> prop "${key}" expected length.`);
  }
  return val;
}

export function readPadding(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): Extract<IrValue, { kind: "padding" }> | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind !== "padding") {
    throw new StaticEvalError(`<${tag}> prop "${key}" expected padding.`);
  }
  return val;
}

export function readShadow(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): Extract<IrValue, { kind: "shadow" }> | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind !== "shadow") {
    throw new StaticEvalError(`<${tag}> prop "${key}" expected shadow.`);
  }
  return val;
}

export function readGradient(
  props: Record<string, IrValue>,
  key: string,
  tag: PrimitiveTag,
): Extract<IrValue, { kind: "gradient" }> | undefined {
  const val = props[key];
  if (!val) return undefined;
  if (val.kind !== "gradient") {
    throw new StaticEvalError(`<${tag}> prop "${key}" expected gradient.`);
  }
  return val;
}

export function colorsEqual(a: RgbaColor, b: RgbaColor): boolean {
  return a.r === b.r && a.g === b.g && a.b === b.b && (a.a ?? 1) === (b.a ?? 1);
}

export function emitColor(c: RgbaColor): string {
  if (c.a === 0) return "iced::Color::TRANSPARENT";
  if (c.a !== undefined && c.a < 1) {
    return `iced::Color::from_rgba8(${c.r}, ${c.g}, ${c.b}, ${formatFloat(c.a)})`;
  }
  return `iced::Color::from_rgb8(${c.r}, ${c.g}, ${c.b})`;
}

export function emitRadius(r: RadiusValue): string {
  if (typeof r === "number") {
    return `${formatFloat(r)}.into()`;
  }
  if (
    r.top_left === r.top_right &&
    r.top_right === r.bottom_right &&
    r.bottom_right === r.bottom_left
  ) {
    return `${formatFloat(r.top_left)}.into()`;
  }
  return `iced::border::Radius { top_left: ${formatFloat(r.top_left)}, top_right: ${formatFloat(r.top_right)}, bottom_right: ${formatFloat(r.bottom_right)}, bottom_left: ${formatFloat(r.bottom_left)} }`;
}

export function emitGradient(grad: Extract<IrValue, { kind: "gradient" }>): string {
  const stops = grad.stops
    .map((s) => `.add_stop(${formatFloat(s.offset)}, ${emitColor(s)})`)
    .join("");
  return `iced::Background::Gradient(iced::Gradient::Linear(iced::gradient::Linear::new(iced::Degrees(${formatFloat(grad.angle_deg)}))${stops}))`;
}

export function emitBackgroundExpr(
  bg: RgbaColor | undefined,
  gradient: Extract<IrValue, { kind: "gradient" }> | undefined,
): string | null {
  if (gradient) return emitGradient(gradient);
  if (bg) return `${emitColor(bg)}.into()`;
  return null;
}

export function emitShadow(s: Extract<IrValue, { kind: "shadow" }>): string {
  if (s.a <= 0 || (s.blur_radius === 0 && s.offset_x === 0 && s.offset_y === 0)) {
    return "iced::Shadow::default()";
  }
  return `iced::Shadow { color: iced::Color::from_rgb8(${s.r}, ${s.g}, ${s.b}).scale_alpha(${formatFloat(s.a)}), offset: iced::Vector::new(${formatFloat(s.offset_x)}, ${formatFloat(s.offset_y)}), blur_radius: ${formatFloat(s.blur_radius)} }`;
}

export function emitLength(len: Extract<IrValue, { kind: "length" }>): string {
  if (len.mode === "fill") return "iced::Length::Fill";
  if (len.mode === "shrink") return "iced::Length::Shrink";
  if (len.mode === "portion") return `iced::Length::FillPortion(${len.value})`;
  return `iced::Length::Fixed(${formatFloat(len.value)})`;
}

export function emitPadding(pad: Extract<IrValue, { kind: "padding" }>): string {
  const { top: t, right: r, bottom: b, left: l } = pad;
  if (t === r && r === b && b === l) return formatIntOrFloat(t);
  if (t === b && l === r) return `[${formatFloat(t)}, ${formatFloat(l)}]`;
  return `iced::Padding { top: ${formatFloat(t)}, right: ${formatFloat(r)}, bottom: ${formatFloat(b)}, left: ${formatFloat(l)} }`;
}

export function emitBorder(
  color: RgbaColor | undefined,
  width: number | undefined,
  radius: RadiusValue | undefined,
  fallback = "Default::default()",
): string {
  const fields: string[] = [];
  if (color) fields.push(`color: ${emitColor(color)}`);
  if (width !== undefined) fields.push(`width: ${formatFloat(width)}`);
  if (radius !== undefined) fields.push(`radius: ${emitRadius(radius)}`);
  if (fields.length === 3) return `iced::Border { ${fields.join(", ")} }`;
  return `iced::Border { ${fields.join(", ")}, ..${fallback} }`;
}

export function emitFontWeight(weight: string, tag: PrimitiveTag): string {
  const map: Record<string, string> = {
    thin: "Thin",
    extralight: "ExtraLight",
    light: "Light",
    normal: "Normal",
    medium: "Medium",
    semibold: "Semibold",
    bold: "Bold",
    extrabold: "ExtraBold",
    black: "Black",
  };
  const variant = map[weight];
  if (!variant) throw new StaticEvalError(`Unknown font weight "${weight}" on <${tag}>.`);
  return `iced::font::Weight::${variant}`;
}

export function emitFontStruct(
  props: Record<string, IrValue>,
  tag: PrimitiveTag,
): string | null {
  const family = readString(props, "font_family", tag);
  const weight = readString(props, "weight", tag);
  const style = readString(props, "font_style", tag);

  const fields: string[] = [];
  if (family === "__monospace__") {
    fields.push("family: iced::font::Family::Monospace");
  } else if (family) {
    fields.push(`family: iced::font::Family::Name(${escapeRustString(family)})`);
  }
  if (weight) fields.push(`weight: ${emitFontWeight(weight, tag)}`);
  if (style) {
    fields.push(`style: iced::font::Style::${style === "italic" ? "Italic" : "Normal"}`);
  }
  if (fields.length === 0) return null;
  return `iced::Font { ${fields.join(", ")}, ..iced::Font::DEFAULT }`;
}

export function emitHorizontalAlign(align: string, tag: PrimitiveTag): string {
  if (align === "start") return "iced::alignment::Horizontal::Left";
  if (align === "center") return "iced::alignment::Horizontal::Center";
  if (align === "end") return "iced::alignment::Horizontal::Right";
  throw new StaticEvalError(`Unknown align_x "${align}" on <${tag}>.`);
}

export function emitVerticalAlign(align: string, tag: PrimitiveTag): string {
  if (align === "start") return "iced::alignment::Vertical::Top";
  if (align === "center") return "iced::alignment::Vertical::Center";
  if (align === "end") return "iced::alignment::Vertical::Bottom";
  throw new StaticEvalError(`Unknown align_y "${align}" on <${tag}>.`);
}

export function emitTextAlign(align: string, tag: PrimitiveTag): string {
  if (align === "start") return "iced::widget::text::Alignment::Left";
  if (align === "center") return "iced::widget::text::Alignment::Center";
  if (align === "end") return "iced::widget::text::Alignment::Right";
  throw new StaticEvalError(`Unknown text align_x "${align}" on <${tag}>.`);
}

export function emitTextWrapping(wrapping: string, tag: PrimitiveTag): string {
  if (wrapping === "none") return "iced::widget::text::Wrapping::None";
  if (wrapping === "word") return "iced::widget::text::Wrapping::Word";
  if (wrapping === "glyph") return "iced::widget::text::Wrapping::Glyph";
  if (wrapping === "word-or-glyph") return "iced::widget::text::Wrapping::WordOrGlyph";
  throw new StaticEvalError(`Unknown wrapping "${wrapping}" on <${tag}>.`);
}

export function isSameIrValue(a: IrValue | undefined, b: IrValue | undefined): boolean {
  if (!a || !b || a.kind !== b.kind) return false;
  return JSON.stringify(a) === JSON.stringify(b);
}

export function diffDarkProps(
  lightProps: Record<string, IrValue>,
  darkProps: Record<string, IrValue> | undefined,
): Record<string, IrValue> | undefined {
  if (!darkProps) return undefined;
  const out: Record<string, IrValue> = {};
  for (const [k, v] of Object.entries(darkProps)) {
    if (!isSameIrValue(lightProps[k], v)) out[k] = v;
  }
  return Object.keys(out).length > 0 ? out : undefined;
}
