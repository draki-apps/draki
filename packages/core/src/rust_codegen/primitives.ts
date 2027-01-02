import { StaticEvalError } from "../types/base.ts";

/** Strict and reserved keywords for Rust edition 2024. */
export const RUST_2024_KEYWORDS: ReadonlySet<string> = new Set([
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

/** Rust path/self keywords that are illegal even with `r#` raw-identifier syntax. */
export const RUST_NON_RAW_KEYWORDS: ReadonlySet<string> = new Set([
  "crate",
  "self",
  "Self",
  "super",
]);

const BARE_RUST_IDENT_RE = /^[A-Za-z_][A-Za-z0-9_]*$/;

/** Strips a leading `r#` raw-identifier prefix if present. */
export function stripRawIdent(name: string): string {
  return name.startsWith("r#") ? name.slice(2) : name;
}

/**
 * Validates a Rust identifier.
 * Rejects bare Rust 2024 keywords (preserving strict diagnostics for route params & UI state IDs),
 * while accepting valid `r#<ident>` raw identifiers (except `r#_` and `r#crate`/`r#self`/`r#Self`/`r#super`).
 */
export function assertIdent(name: string, label = "identifier"): string {
  if (name.startsWith("r#")) {
    const inner = name.slice(2);
    if (inner === "_" || !BARE_RUST_IDENT_RE.test(inner)) {
      throw new StaticEvalError(`Invalid Rust ${label} "${name}".`);
    }
    if (RUST_NON_RAW_KEYWORDS.has(inner)) {
      throw new StaticEvalError(
        `Invalid Rust ${label} "${name}": "${inner}" cannot be used as a raw Rust identifier.`,
      );
    }
    return name;
  }
  if (name === "_" || !BARE_RUST_IDENT_RE.test(name)) {
    throw new StaticEvalError(`Invalid Rust ${label} "${name}".`);
  }
  if (RUST_2024_KEYWORDS.has(name)) {
    throw new StaticEvalError(
      `Invalid Rust ${label} "${name}": "${name}" is a reserved Rust 2024 keyword.`,
    );
  }
  return name;
}

/**
 * Validates and escapes a Rust identifier for code emission:
 * - Converts bare Rust 2024 keywords (`type`, `match`, `ref`, `mod`, `in`, `move`, `async`, `await`, `dyn`, `try`, `gen`, etc.) into `r#<kw>`.
 * - Preserves valid `r#<ident>` raw identifiers (canonicalizing non-keyword `r#foo` as `r#foo`).
 * - Rejects `_`, `r#_`, invalid identifier syntax, and non-raw keywords (`crate`, `self`, `Self`, `super`).
 */
export function escapeRustIdent(name: string, label = "identifier"): string {
  if (name.startsWith("r#")) {
    return assertIdent(name, label);
  }
  if (name === "_" || !BARE_RUST_IDENT_RE.test(name)) {
    throw new StaticEvalError(`Invalid Rust ${label} "${name}".`);
  }
  if (RUST_NON_RAW_KEYWORDS.has(name)) {
    throw new StaticEvalError(
      `Invalid Rust ${label} "${name}": "${name}" cannot be used as a raw Rust identifier.`,
    );
  }
  if (RUST_2024_KEYWORDS.has(name)) {
    return `r#${name}`;
  }
  return name;
}

/** Emits a Rust string literal, including quotes. Control chars use `\u{..}` (never `\b` / `\f`). */
export function escapeRustString(str: string): string {
  let out = '"';
  let flushStart = 0;
  for (let i = 0; i < str.length; i++) {
    const code = str.charCodeAt(i);
    let esc: string | undefined;
    switch (code) {
      case 0x5c: // \
        esc = "\\\\";
        break;
      case 0x22: // "
        esc = '\\"';
        break;
      case 0x0a: // \n
        esc = "\\n";
        break;
      case 0x0d: // \r
        esc = "\\r";
        break;
      case 0x09: // \t
        esc = "\\t";
        break;
      case 0x00: // \0
        esc = "\\0";
        break;
      default:
        if (code < 0x20 || code === 0x7f) {
          esc = `\\u{${code.toString(16).padStart(2, "0")}}`;
        } else if (code >= 0xd800 && code <= 0xdbff) {
          const next = i + 1 < str.length ? str.charCodeAt(i + 1) : 0;
          if (next >= 0xdc00 && next <= 0xdfff) {
            i++;
          } else {
            esc = "\\u{fffd}";
          }
        } else if (code >= 0xdc00 && code <= 0xdfff) {
          esc = "\\u{fffd}";
        } else if (
          code === 0x061c ||
          code === 0x200e ||
          code === 0x200f ||
          (code >= 0x202a && code <= 0x202e) ||
          (code >= 0x2066 && code <= 0x2069)
        ) {
          esc = `\\u{${code.toString(16).padStart(4, "0")}}`;
        }
        break;
    }
    if (esc !== undefined) {
      if (i > flushStart) out += str.slice(flushStart, i);
      out += esc;
      flushStart = i + 1;
    }
  }
  if (flushStart === 0) return `"${str}"`;
  return flushStart < str.length ? `${out}${str.slice(flushStart)}"` : `${out}"`;
}

/** Doubles `{` / `}` so the text is literal inside `format!`. */
export function escapeFormatLiteral(raw: string): string {
  return raw.replace(/\{/g, "{{").replace(/\}/g, "}}");
}

/**
 * Formats a finite JS number as a Rust float literal.
 * `f32` rejects values that are not finite after `Math.fround`. Scientific notation is preserved.
 */
export function formatRustFloat(n: number, suffix: "f32" | "f64" = "f32"): string {
  if (Number.isNaN(n)) return `${suffix}::NAN`;
  if (n === Infinity) return `${suffix}::INFINITY`;
  if (n === -Infinity) return `${suffix}::NEG_INFINITY`;
  if (Object.is(n, -0)) return `0.0_${suffix}`;
  if (suffix === "f32" && !Number.isFinite(Math.fround(n))) {
    return n > 0 ? "f32::INFINITY" : "f32::NEG_INFINITY";
  }
  const text = String(n);
  if (text.includes(".") || text.includes("e") || text.includes("E")) return `${text}_${suffix}`;
  return `${text}.0_${suffix}`;
}

export function formatFloat(n: number): string {
  return formatRustFloat(n, "f32");
}

/** Iced spacing/size helpers: small non-negative integers stay unsuffixed. */
export function formatIntOrFloat(n: number): string {
  if (Number.isInteger(n) && n >= 0 && n <= 65535) return String(n);
  return formatFloat(n);
}

/** Turns an arbitrary label into a Rust enum variant seed (`[^A-Za-z0-9]+` → `_`). */
export function sanitizeVariantSeed(raw: string): string {
  return raw.replace(/[^A-Za-z0-9]+/g, "_");
}
