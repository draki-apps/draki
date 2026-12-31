import {
  StaticEvalError,
  toSnakeCase,
  type IrValue,
  type LocalStructField,
  type LocalStructInitialValue,
  type PrimitiveTag,
} from "@draki/core";
import type { EmitViewContext } from "./context.ts";

export interface RgbaColor {
  r: number;
  g: number;
  b: number;
  a?: number;
}

export type RadiusValue =
  | number
  | { top_left: number; top_right: number; bottom_right: number; bottom_left: number };

export type StateSource = "data" | "ui";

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

export function resolveNestedStructField(
  fields: readonly LocalStructField[],
  pathSegments: readonly string[],
): LocalStructField | undefined {
  if (pathSegments.length === 0) return undefined;
  let currentFields: readonly LocalStructField[] = fields;
  let matched: LocalStructField | undefined;
  for (let i = 0; i < pathSegments.length; i++) {
    const raw = pathSegments[i]!;
    const snake = toSnakeCase(raw);
    const field = currentFields.find((f) => f.rust_name === snake || f.name === raw);
    if (!field) return undefined;
    if (i < pathSegments.length - 1) {
      if (field.kind !== "struct" || !field.struct_fields) return undefined;
      currentFields = field.struct_fields;
    } else {
      matched = field;
    }
  }
  return matched;
}

export function resolveNestedStructFieldAndInitial(
  fields: readonly LocalStructField[],
  initial: Record<string, LocalStructInitialValue>,
  pathSegments: readonly string[],
): { field: LocalStructField; initialValue: LocalStructInitialValue | undefined } | undefined {
  if (pathSegments.length === 0) return undefined;
  let currentFields: readonly LocalStructField[] = fields;
  let currentRecord: Record<string, LocalStructInitialValue> | undefined = initial;
  for (let i = 0; i < pathSegments.length; i++) {
    const raw = pathSegments[i]!;
    const snake = toSnakeCase(raw);
    const field = currentFields.find((f) => f.rust_name === snake || f.name === raw);
    if (!field) return undefined;
    const val: LocalStructInitialValue | undefined =
      currentRecord && Object.prototype.hasOwnProperty.call(currentRecord, field.rust_name)
        ? currentRecord[field.rust_name]
        : currentRecord?.[field.name];
    if (i < pathSegments.length - 1) {
      if (field.kind !== "struct" || !field.struct_fields) return undefined;
      currentFields = field.struct_fields;
      currentRecord =
        val && typeof val === "object" && !Array.isArray(val)
          ? (val as Record<string, LocalStructInitialValue>)
          : undefined;
    } else {
      return { field, initialValue: val };
    }
  }
  return undefined;
}

export function emitStructFieldRustType(
  field: LocalStructField,
  modPrefix?: string,
): string {
  switch (field.kind) {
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
      if (!field.struct_name) {
        throw new StaticEvalError(`Struct field "${field.rust_name}" is missing struct_name.`);
      }
      const structIdent = assertIdent(field.struct_name, "struct name");
      return modPrefix
        ? `${assertIdent(modPrefix, "state module")}::${structIdent}`
        : structIdent;
    }
    case "struct_list": {
      if (!field.struct_name) {
        throw new StaticEvalError(
          `Struct list field "${field.rust_name}" is missing struct_name.`,
        );
      }
      const structIdent = assertIdent(field.struct_name, "struct name");
      const typePath = modPrefix
        ? `${assertIdent(modPrefix, "state module")}::${structIdent}`
        : structIdent;
      return `Vec<${typePath}>`;
    }
  }
}

export function emitStructFieldInitialExpr(
  field: LocalStructField,
  value: LocalStructInitialValue,
  modPrefix?: string,
): string {
  switch (field.kind) {
    case "bool":
      return String(Boolean(value));
    case "int":
      return `${Math.round(Number(value))}`;
    case "float":
      return formatFloat(Number(value));
    case "string":
      return `${escapeRustString(String(value))}.to_string()`;
    case "string_list": {
      const arr = Array.isArray(value) ? value : [];
      if (arr.length === 0) return "Vec::new()";
      const items = arr.map((s) => `${escapeRustString(String(s))}.to_string()`).join(", ");
      return `vec![${items}]`;
    }
    case "struct": {
      if (!field.struct_name || !field.struct_fields) {
        throw new StaticEvalError(
          `Nested struct field "${field.rust_name}" is missing struct metadata.`,
        );
      }
      const rec =
        value && typeof value === "object" && !Array.isArray(value)
          ? (value as Record<string, LocalStructInitialValue>)
          : {};
      return emitStructLiteralExpr(field.struct_name, field.struct_fields, rec, modPrefix);
    }
    case "struct_list": {
      if (!field.struct_name || !field.struct_fields) {
        throw new StaticEvalError(
          `Nested struct_list field "${field.rust_name}" is missing struct metadata.`,
        );
      }
      const arr = Array.isArray(value)
        ? (value as Record<string, LocalStructInitialValue>[])
        : [];
      return emitStructListLiteralExpr(field.struct_name, field.struct_fields, arr, modPrefix);
    }
  }
}

export function emitStructLiteralExpr(
  structName: string,
  fields: readonly LocalStructField[],
  initial: Record<string, LocalStructInitialValue>,
  modPrefix?: string,
): string {
  const structIdent = assertIdent(structName, "struct name");
  const typePath = modPrefix
    ? `${assertIdent(modPrefix, "state module")}::${structIdent}`
    : structIdent;
  const assigns = fields.map((f) => {
    const fIdent = assertIdent(f.rust_name, "struct field");
    const rawVal = Object.prototype.hasOwnProperty.call(initial, f.rust_name)
      ? initial[f.rust_name]!
      : initial[f.name]!;
    return `${fIdent}: ${emitStructFieldInitialExpr(f, rawVal, modPrefix)}`;
  });
  return `${typePath} { ${assigns.join(", ")} }`;
}

export function emitStructListLiteralExpr(
  structName: string,
  fields: readonly LocalStructField[],
  initial: readonly Record<string, LocalStructInitialValue>[],
  modPrefix?: string,
): string {
  if (initial.length === 0) return "Vec::new()";
  const items = initial.map((row) =>
    emitStructLiteralExpr(structName, fields, row, modPrefix),
  );
  return `vec![${items.join(", ")}]`;
}

export function resolveUiStructModPrefix(ctx: EmitViewContext): string | undefined {
  if (ctx.uiStateModPath) return ctx.uiStateModPath;
  if (ctx.uiMsgPath?.includes("::")) {
    return ctx.uiMsgPath.slice(0, ctx.uiMsgPath.lastIndexOf("::"));
  }
  if (ctx.mode.msgPath?.includes("::")) {
    return ctx.mode.msgPath.slice(0, ctx.mode.msgPath.lastIndexOf("::"));
  }
  return undefined;
}

export function statePathExpr(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyStrExpr?: string,
): string {
  const segments = path.map((seg) => assertIdent(toSnakeCase(seg), "field"));
  const recv =
    source === "data"
      ? (ctx.dataReceiver ?? "state")
      : source === "ui"
        ? (ctx.uiReceiver ?? "state")
        : "state";
  const base = `${recv}.${segments.join(".")}`;
  if ((indexVar || keyStrExpr) && source !== "data" && path.length >= 1) {
    const decl = ctx.autoMessages?.decls.find((d) => d.id === segments[0]);
    const useKey = Boolean(
      keyStrExpr && decl && "scoped_by_key" in decl && decl.scoped_by_key,
    );
    const useIdx = Boolean(
      !useKey && indexVar && decl && "scoped_by_index" in decl && decl.scoped_by_index,
    );
    if (decl && (useKey || useIdx)) {
      const mapBase = `${recv}.${segments[0]!}`;
      const lookupArg = useKey
        ? `&${keyStrExpr!}`
        : `&${assertIdent(indexVar!, "loop index")}`;

      if (path.length === 1) {
        switch (decl.kind) {
          case "bool":
            return `${mapBase}.get(${lookupArg}).copied().unwrap_or(${decl.initial})`;
          case "int":
            return `${mapBase}.get(${lookupArg}).copied().unwrap_or(${Math.round(decl.initial)})`;
          case "float":
            return `${mapBase}.get(${lookupArg}).copied().unwrap_or(${formatFloat(decl.initial)})`;
          case "string":
            return `${mapBase}.get(${lookupArg}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)})`;
          case "string_list": {
            if (decl.initial.length === 0) {
              return `${mapBase}.get(${lookupArg}).map(|v| v.as_slice()).unwrap_or(&[])`;
            }
            const items = decl.initial
              .map((s) => `${escapeRustString(s)}.to_string()`)
              .join(", ");
            return `${mapBase}.get(${lookupArg}).cloned().unwrap_or_else(|| vec![${items}])`;
          }
          case "struct": {
            const initExpr = emitStructLiteralExpr(
              decl.struct_name,
              decl.fields,
              decl.initial,
              resolveUiStructModPrefix(ctx),
            );
            return `${mapBase}.get(${lookupArg}).cloned().unwrap_or_else(|| ${initExpr})`;
          }
          case "struct_list": {
            if (decl.initial.length === 0) {
              return `${mapBase}.get(${lookupArg}).map(|v| v.as_slice()).unwrap_or(&[])`;
            }
            const initExpr = emitStructListLiteralExpr(
              decl.struct_name,
              decl.fields,
              decl.initial,
              resolveUiStructModPrefix(ctx),
            );
            return `${mapBase}.get(${lookupArg}).cloned().unwrap_or_else(|| ${initExpr})`;
          }
        }
      } else if (path.length >= 2 && decl.kind === "struct") {
        const resolved = resolveNestedStructFieldAndInitial(
          decl.fields,
          decl.initial,
          segments.slice(1),
        );
        if (resolved) {
          const { field, initialValue: initVal } = resolved;
          const fieldAccess = segments.slice(1).join(".");
          switch (field.kind) {
            case "bool":
              return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}).unwrap_or(${Boolean(initVal)})`;
            case "int":
              return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}).unwrap_or(${Math.round(Number(initVal))})`;
            case "float":
              return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}).unwrap_or(${formatFloat(Number(initVal))})`;
            case "string":
              return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}.as_str()).unwrap_or(${escapeRustString(String(initVal))})`;
            case "string_list": {
              const arr = Array.isArray(initVal) ? initVal : [];
              if (arr.length === 0) {
                return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}.as_slice()).unwrap_or(&[])`;
              }
              const items = arr
                .map((s) => `${escapeRustString(String(s))}.to_string()`)
                .join(", ");
              return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}.clone()).unwrap_or_else(|| vec![${items}])`;
            }
            case "struct": {
              const initExpr = emitStructFieldInitialExpr(
                field,
                initVal ?? {},
                resolveUiStructModPrefix(ctx),
              );
              return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}.clone()).unwrap_or_else(|| ${initExpr})`;
            }
            case "struct_list": {
              const arr = Array.isArray(initVal)
                ? (initVal as Record<string, LocalStructInitialValue>[])
                : [];
              if (arr.length === 0) {
                return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}.as_slice()).unwrap_or(&[])`;
              }
              const initExpr = emitStructFieldInitialExpr(
                field,
                arr,
                resolveUiStructModPrefix(ctx),
              );
              return `${mapBase}.get(${lookupArg}).map(|s| s.${fieldAccess}.clone()).unwrap_or_else(|| ${initExpr})`;
            }
          }
        }
      }
    }
  }
  return base;
}

export function loopItemExpr(varName: string, path: string[]): string {
  const ident = assertIdent(varName, "loop variable");
  if (path.length === 0) return ident;
  const segments = path.map((seg) => assertIdent(toSnakeCase(seg), "field"));
  return `${ident}.${segments.join(".")}`;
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

export function emitGpuiColor(c: RgbaColor): string {
  if (c.a === 0) return "gpui::transparent_black()";
  if (c.a !== undefined && c.a < 1) {
    return `draki_gpui_core::rgba_f32(${c.r}, ${c.g}, ${c.b}, ${formatFloat(c.a)})`;
  }
  return `draki_gpui_core::rgb_u8(${c.r}, ${c.g}, ${c.b})`;
}

export function emitGpuiGradient(grad: Extract<IrValue, { kind: "gradient" }>): string {
  const first = grad.stops[0] ?? { offset: 0, r: 0, g: 0, b: 0, a: 1 };
  const last = grad.stops[grad.stops.length - 1] ?? first;
  return `gpui::linear_gradient(${formatFloat(grad.angle_deg)}, gpui::linear_color_stop(${emitGpuiColor(first)}, ${formatFloat(first.offset)}), gpui::linear_color_stop(${emitGpuiColor(last)}, ${formatFloat(last.offset)}))`;
}

export function emitGpuiShadow(s: Extract<IrValue, { kind: "shadow" }>): string {
  if (s.a <= 0 || (s.blur_radius === 0 && s.offset_x === 0 && s.offset_y === 0)) {
    return "Vec::new()";
  }
  return `vec![gpui::BoxShadow { color: draki_gpui_core::rgba_f32(${s.r}, ${s.g}, ${s.b}, ${formatFloat(s.a)}), offset: gpui::point(gpui::px(${formatFloat(s.offset_x)}), gpui::px(${formatFloat(s.offset_y)})), blur_radius: gpui::px(${formatFloat(s.blur_radius)}), spread_radius: gpui::px(0.0_f32), inset: false }]`;
}

export function emitGpuiFontWeight(weight: string, tag: PrimitiveTag): string {
  const map: Record<string, string> = {
    thin: "THIN",
    extralight: "EXTRA_LIGHT",
    light: "LIGHT",
    normal: "NORMAL",
    medium: "MEDIUM",
    semibold: "SEMIBOLD",
    bold: "BOLD",
    extrabold: "EXTRA_BOLD",
    black: "BLACK",
  };
  const variant = map[weight];
  if (!variant) throw new StaticEvalError(`Unknown font weight "${weight}" on <${tag}>.`);
  return `gpui::FontWeight::${variant}`;
}

export function colorsEqual(a: RgbaColor, b: RgbaColor): boolean {
  return a.r === b.r && a.g === b.g && a.b === b.b && (a.a ?? 1) === (b.a ?? 1);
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
