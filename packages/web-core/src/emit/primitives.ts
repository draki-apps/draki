import {
  StaticEvalError,
  toSnakeCase,
  type IrValue,
  type LocalStateDecl,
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
      out += `\\u{${code.toString(16).padStart(4, "0")}}`;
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

function formatRustFloat(n: number, suffix: "f32" | "f64"): string {
  if (Number.isNaN(n)) return `${suffix}::NAN`;
  if (n === Infinity) return `${suffix}::INFINITY`;
  if (n === -Infinity) return `${suffix}::NEG_INFINITY`;
  if (Object.is(n, -0)) return `0.0_${suffix}`;
  const s = String(n);
  if (s.includes(".") || s.includes("e") || s.includes("E")) {
    return `${s}_${suffix}`;
  }
  return `${s}.0_${suffix}`;
}

export function formatFloat(n: number): string {
  return formatRustFloat(n, "f32");
}

export function formatF64(n: number): string {
  return formatRustFloat(n, "f64");
}

export function lookupScopedStateDecl(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
): LocalStateDecl | undefined {
  if (!indexVar || source === "data" || path.length !== 1 || !ctx.autoMessages) {
    return undefined;
  }
  const decl = ctx.autoMessages.decls.find((d) => d.id === path[0]);
  return decl && "scoped_by_index" in decl && decl.scoped_by_index ? decl : undefined;
}

export function statePathExpr(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
): string {
  const segments = path.map((seg) => assertIdent(toSnakeCase(seg), "field"));
  const recv =
    source === "data"
      ? (ctx.dataReceiver ?? "state")
      : source === "ui"
        ? (ctx.uiReceiver ?? "state")
        : "state";
  const basePath = `${recv}.${segments.join(".")}`;
  const scopedDecl = lookupScopedStateDecl(path, ctx, source, indexVar);
  if (scopedDecl && indexVar) {
    const idx = assertIdent(indexVar, "loop index");
    switch (scopedDecl.kind) {
      case "bool":
        return `${basePath}.get(&${idx}).copied().unwrap_or(${scopedDecl.initial})`;
      case "int":
        return `${basePath}.get(&${idx}).copied().unwrap_or(${Math.round(scopedDecl.initial)}i32)`;
      case "float":
        return `${basePath}.get(&${idx}).copied().unwrap_or(${formatFloat(scopedDecl.initial)})`;
      case "string":
        return `${basePath}.get(&${idx}).map(|s| s.as_str()).unwrap_or(${escapeRustString(scopedDecl.initial)})`;
      case "string_list": {
        if (scopedDecl.initial.length === 0) {
          return `${basePath}.get(&${idx}).map(|v| v.as_slice()).unwrap_or(&[])`;
        }
        const items = scopedDecl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
        return `${basePath}.get(&${idx}).cloned().unwrap_or_else(|| vec![${items}])`;
      }
    }
  }
  return basePath;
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

export function emitWebColor(c: RgbaColor): string {
  const r = Math.max(0, Math.min(255, Math.round(c.r)));
  const g = Math.max(0, Math.min(255, Math.round(c.g)));
  const b = Math.max(0, Math.min(255, Math.round(c.b)));
  if (c.a !== undefined && c.a < 0.999) {
    return `draki_web_core::WebColor::rgba(${r}, ${g}, ${b}, ${formatFloat(c.a)})`;
  }
  return `draki_web_core::WebColor::rgb(${r}, ${g}, ${b})`;
}

export function colorToCssLiteral(c: RgbaColor): string {
  const r = Math.max(0, Math.min(255, Math.round(c.r)));
  const g = Math.max(0, Math.min(255, Math.round(c.g)));
  const b = Math.max(0, Math.min(255, Math.round(c.b)));
  if (c.a !== undefined && c.a < 0.999) {
    return `rgba(${r}, ${g}, ${b}, ${Number(c.a.toFixed(3))})`;
  }
  const hex = (n: number) => n.toString(16).padStart(2, "0");
  return `#${hex(r)}${hex(g)}${hex(b)}`;
}

export function emitWebGradientCss(grad: Extract<IrValue, { kind: "gradient" }>): string {
  const stops = grad.stops
    .map((s) => `${colorToCssLiteral(s)} ${Math.round(s.offset * 100)}%`)
    .join(", ");
  return `linear-gradient(${Number(grad.angle_deg.toFixed(1))}deg, ${stops})`;
}

export function emitWebShadow(s: Extract<IrValue, { kind: "shadow" }>): string {
  return `draki_web_core::WebShadow { offset_x: ${formatFloat(s.offset_x)}, offset_y: ${formatFloat(s.offset_y)}, blur: ${formatFloat(s.blur_radius)}, spread: 0.0_f32, color: ${emitWebColor({ r: s.r, g: s.g, b: s.b, a: s.a })} }`;
}

export function mapFontWeight(weight: string, tag: PrimitiveTag): number {
  const map: Record<string, number> = {
    thin: 100,
    extralight: 200,
    light: 300,
    normal: 400,
    medium: 500,
    semibold: 600,
    bold: 700,
    extrabold: 800,
    black: 900,
  };
  const num = map[weight];
  if (num === undefined) {
    throw new StaticEvalError(`Unknown font weight "${weight}" on <${tag}>.`);
  }
  return num;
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
