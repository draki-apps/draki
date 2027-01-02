import { StaticEvalError, type Alignment, type FontWeight, type IrGradientStop, type IrValue } from "../types.ts";
import { parseCssColor, splitTopLevelCommas } from "./color.ts";

const ROOT_FONT_SIZE_PX = 16;
const VALUE_CACHE_MAX = 2048;
const EMPTY_CSS_VARS: ReadonlyMap<string, string> = new Map();

const CSS_VAR_REF_RE = /var\(\s*(--[a-zA-Z0-9_-]+)/g;
const CALC_NUM_STICKY_RE = /[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?/iy;
const CALC_UNIT_STICKY_RE = /(px|rem|em|%|vmin|vmax|[sld]?v[whib])(?![a-zA-Z_])/iy;
const LINEAR_GRADIENT_RE = /^linear-gradient\((.*)\)$/i;
const GRADIENT_COLOR_SPACE_RE =
  /\bin\s+[a-z0-9-]+(?:\s+(?:shorter|longer|increasing|decreasing)\s+hue)?/gi;
const GRADIENT_ANGLE_RE = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:deg|rad|turn|grad)$/i;

function isAsciiWs(code: number): boolean {
  return code === 32 || code === 9 || code === 10 || code === 13 || code === 12;
}

const CSS_FONT_WEIGHT_MAP: Record<string, FontWeight> = {
  "100": "thin",
  thin: "thin",
  "200": "extralight",
  extralight: "extralight",
  "300": "light",
  light: "light",
  "400": "normal",
  normal: "normal",
  "500": "medium",
  medium: "medium",
  "600": "semibold",
  semibold: "semibold",
  "700": "bold",
  bold: "bold",
  "800": "extrabold",
  extrabold: "extrabold",
  "900": "black",
  black: "black",
};

const GRADIENT_DIR_ANGLES: Record<string, number> = {
  "to top": 0,
  "to top right": 45,
  "to right top": 45,
  "to right": 90,
  "to bottom right": 135,
  "to right bottom": 135,
  "to bottom": 180,
  "to bottom left": 225,
  "to left bottom": 225,
  "to left": 270,
  "to top left": 315,
  "to left top": 315,
};

function findMatchingParen(s: string, openIdx: number): number {
  let depth = 0;
  for (let i = openIdx; i < s.length; i++) {
    if (s[i] === "(") depth++;
    else if (s[i] === ")") {
      depth--;
      if (depth === 0) return i;
    }
  }
  return -1;
}

interface CachedThemeVarResolution {
  readonly resolved: string;
  readonly deps: ReadonlySet<string>;
}

interface ThemeVarCacheBucket {
  themeSize: number;
  entries: Map<string, CachedThemeVarResolution>;
}

const THEME_VAR_CACHE = new WeakMap<ReadonlyMap<string, string>, ThemeVarCacheBucket>();
const EMPTY_THEME_VAR_ENTRIES = new Map<string, CachedThemeVarResolution>();

function resolveCssVarsInner(
  raw: string,
  localVars: ReadonlyMap<string, string>,
  themeVars: ReadonlyMap<string, string>,
  depth: number,
  deps?: Set<string>,
): string {
  if (depth > 16 || !raw.includes("var(")) return raw;

  let out = "";
  let i = 0;
  while (i < raw.length) {
    const idx = raw.indexOf("var(", i);
    if (idx === -1) {
      out += raw.slice(i);
      break;
    }
    out += raw.slice(i, idx);
    const closeIdx = findMatchingParen(raw, idx + 3);
    if (closeIdx === -1) {
      out += raw.slice(idx);
      break;
    }

    const inner = raw.slice(idx + 4, closeIdx);
    const commaParts = splitTopLevelCommas(inner);
    const varName = commaParts[0]?.trim() ?? "";
    if (deps && varName.length > 0) deps.add(varName);
    const fallback = commaParts.length > 1 ? commaParts.slice(1).join(", ").trim() : undefined;

    const lookedUp = localVars.get(varName) ?? themeVars.get(varName);
    const resolvedVal =
      lookedUp !== undefined && lookedUp.trim() !== "" && lookedUp.trim() !== "initial"
        ? resolveCssVarsInner(lookedUp, localVars, themeVars, depth + 1, deps)
        : fallback !== undefined
          ? resolveCssVarsInner(fallback, localVars, themeVars, depth + 1, deps)
          : "";

    out += resolvedVal;
    i = closeIdx + 1;
  }

  return out;
}

function getThemeVarCacheMap(themeVars: ReadonlyMap<string, string>): Map<string, CachedThemeVarResolution> {
  if (themeVars.size === 0) return EMPTY_THEME_VAR_ENTRIES;
  let bucket = THEME_VAR_CACHE.get(themeVars);
  if (!bucket || bucket.themeSize !== themeVars.size) {
    bucket = { themeSize: themeVars.size, entries: new Map() };
    THEME_VAR_CACHE.set(themeVars, bucket);
  }
  return bucket.entries;
}

/**
 * Recursively resolves `var(--name)` and `var(--name, fallback)` against local and theme vars.
 * Treats the CSS guaranteed-invalid value `"initial"` as unset so fallbacks trigger correctly.
 */
export function resolveCssVars(
  raw: string,
  localVars: ReadonlyMap<string, string>,
  themeVars: ReadonlyMap<string, string>,
  depth = 0,
): string {
  if (depth > 16 || !raw.includes("var(")) return raw;
  if (depth > 0) {
    return resolveCssVarsInner(raw, localVars, themeVars, depth);
  }

  const cacheMap = getThemeVarCacheMap(themeVars);
  let cached = cacheMap.get(raw);
  if (!cached) {
    const deps = new Set<string>();
    const resolved = resolveCssVarsInner(raw, EMPTY_CSS_VARS, themeVars, 0, deps);
    cached = { resolved, deps };
    if (cacheMap.size >= VALUE_CACHE_MAX) cacheMap.clear();
    cacheMap.set(raw, cached);
  }

  if (localVars.size === 0) {
    return cached.resolved;
  }
  for (const localKey of localVars.keys()) {
    if (cached.deps.has(localKey)) {
      return resolveCssVarsInner(raw, localVars, themeVars, 0);
    }
  }
  return cached.resolved;
}

/** Collects all `--custom-prop` names directly referenced via `var(--...)` in `raw`. */
export function collectReferencedCssVars(raw: string): Set<string> {
  const vars = new Set<string>();
  if (!raw.includes("var(")) return vars;
  CSS_VAR_REF_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = CSS_VAR_REF_RE.exec(raw)) !== null) {
    vars.add(m[1]!);
  }
  return vars;
}

export interface CalcValue {
  value: number;
  unit: "none" | "px" | "%" | "viewport";
}

function evalCalcExpr(expr: string): CalcValue | null {
  let pos = 0;
  const s = expr.trim();

  const skipWs = () => {
    while (pos < s.length && isAsciiWs(s.charCodeAt(pos))) pos++;
  };

  const parseAtom = (): CalcValue | null => {
    skipWs();
    if (pos >= s.length) return null;
    if (s[pos] === "+" || s[pos] === "-") {
      const next = s[pos + 1];
      const unary =
        next === "(" ||
        next === "+" ||
        next === "-" ||
        (next !== undefined && isAsciiWs(s.charCodeAt(pos + 1)));
      if (unary) {
        const sign = s[pos] === "-" ? -1 : 1;
        pos++;
        const inner = parseAtom();
        if (!inner) return null;
        return { value: sign * inner.value, unit: inner.unit };
      }
    }
    if (s[pos] === "(") {
      pos++;
      const inner = parseAddSub();
      skipWs();
      if (s[pos] !== ")") return null;
      pos++;
      return inner;
    }
    if (s.startsWith("infinity", pos)) {
      pos += 8;
      return { value: 9999, unit: "none" };
    }
    CALC_NUM_STICKY_RE.lastIndex = pos;
    const numMatch = CALC_NUM_STICKY_RE.exec(s);
    if (!numMatch) return null;
    const num = Number(numMatch[0]);
    if (!Number.isFinite(num)) return null;
    pos += numMatch[0].length;

    CALC_UNIT_STICKY_RE.lastIndex = pos;
    const unitMatch = CALC_UNIT_STICKY_RE.exec(s);
    if (!unitMatch) return { value: num, unit: "none" };
    const u = unitMatch[1]!.toLowerCase();
    pos += u.length;
    if (u === "px") return { value: num, unit: "px" };
    if (u === "rem" || u === "em") return { value: num * ROOT_FONT_SIZE_PX, unit: "px" };
    if (u === "%") return { value: num, unit: "%" };
    return { value: num, unit: "viewport" };
  };

  const parseMulDiv = (): CalcValue | null => {
    let left = parseAtom();
    if (!left) return null;
    while (true) {
      skipWs();
      const op = s[pos];
      if (op !== "*" && op !== "/") break;
      pos++;
      const right = parseAtom();
      if (!right) return null;
      if (op === "*") {
        const unit: CalcValue["unit"] = left.unit !== "none" ? left.unit : right.unit;
        left = { value: left.value * right.value, unit };
      } else {
        if (right.value === 0) return null;
        const unit: CalcValue["unit"] = left.unit === right.unit ? "none" : left.unit;
        left = { value: left.value / right.value, unit };
      }
    }
    return left;
  };

  const parseAddSub = (): CalcValue | null => {
    let left = parseMulDiv();
    if (!left) return null;
    while (true) {
      skipWs();
      const op = s[pos];
      if (op !== "+" && op !== "-") break;
      pos++;
      const right = parseMulDiv();
      if (!right) return null;
      if (left.unit !== "none" && right.unit !== "none" && left.unit !== right.unit) {
        throw new StaticEvalError(
          `Mixed-unit calc() ${op === "+" ? "addition" : "subtraction"} is not supported (${left.unit} ${op} ${right.unit}). Convert both sides to the same unit.`,
        );
      }
      const unit: CalcValue["unit"] = left.unit !== "none" ? left.unit : right.unit;
      left = { value: op === "+" ? left.value + right.value : left.value - right.value, unit };
    }
    return left;
  };

  const res = parseAddSub();
  skipWs();
  if (!res || pos !== s.length) return null;
  return res;
}

const NUMERIC_PARSE_CACHE = new Map<string, CalcValue | null>();

/** Evaluates a CSS numeric expression (including `calc(...)`, `rem`, `px`, `%`, viewport units, `infinity`). */
export function evaluateCssNumeric(raw: string): CalcValue | null {
  const trimmed = raw.trim();
  if (trimmed.length === 0) return null;
  const cached = NUMERIC_PARSE_CACHE.get(trimmed);
  if (cached !== undefined) return cached;

  const expr =
    trimmed.startsWith("calc(") && findMatchingParen(trimmed, 4) === trimmed.length - 1
      ? trimmed.slice(5, -1)
      : trimmed;
  const evaluated = evalCalcExpr(expr);
  const frozen = evaluated ? Object.freeze(evaluated) : null;
  if (NUMERIC_PARSE_CACHE.size >= VALUE_CACHE_MAX) NUMERIC_PARSE_CACHE.clear();
  NUMERIC_PARSE_CACHE.set(trimmed, frozen);
  return frozen;
}

/** Parses a CSS pixel/rem/calc dimension into a finite logical pixel number. */
export function parseCssPx(raw: string): number | null {
  const res = evaluateCssNumeric(raw);
  if (!res) return null;
  if (res.unit === "%" || res.unit === "viewport") return null;
  if (res.value >= 9999) return 9999;
  return Number(res.value.toFixed(4));
}

/**
 * Parses a CSS border-radius dimension (`px`, `rem`, `calc(...)`, `infinity`, or `0%` / `50%..100%` pill/circle).
 * Rejects negative radii and unsupported partial percentages that require runtime box geometry.
 */
export function parseCssRadiusPx(raw: string): number | null {
  const res = evaluateCssNumeric(raw);
  if (!res || !Number.isFinite(res.value) || res.value < 0 || res.unit === "viewport") {
    return null;
  }
  if (res.unit === "%") {
    if (res.value === 0) return 0;
    if (res.value >= 50 && res.value <= 100) return 9999;
    return null;
  }
  if (res.value >= 9999) return 9999;
  return Number(res.value.toFixed(4));
}

export interface ParsedCssLineHeight {
  /** Unitless relative line-height multiplier (e.g. `1.5` for `24px` at `16px` font size). */
  multiplier: number;
  /** Present when the CSS value was an absolute length (`px`, `rem`, `em`), enabling recomputation if `font-size` changes later in the same rule bucket. */
  absPx?: number;
}

/**
 * Parses a CSS `line-height` value (`normal`, unitless multiplier, `%`, or `px`/`rem`/`em`/`calc(...)`)
 * into a normalized unitless relative multiplier so both GPUI (`gpui::relative(...)`) and
 * Iced (`iced::widget::text::LineHeight::Relative(...)`) render identical line heights.
 */
export function parseCssLineHeight(
  raw: string,
  baseFontSizePx = ROOT_FONT_SIZE_PX,
): ParsedCssLineHeight | null {
  const s = raw.trim().toLowerCase();
  if (s.length === 0) return null;
  if (s === "normal") {
    return { multiplier: 1.2 };
  }
  const evald = evaluateCssNumeric(s);
  if (!evald || !Number.isFinite(evald.value) || evald.value < 0 || evald.unit === "viewport") {
    return null;
  }
  if (evald.unit === "%") {
    return { multiplier: Number((evald.value / 100).toFixed(4)) };
  }
  if (evald.unit === "px") {
    const effectiveFontPx = baseFontSizePx > 0 ? baseFontSizePx : ROOT_FONT_SIZE_PX;
    return {
      multiplier: Number((evald.value / effectiveFontPx).toFixed(4)),
      absPx: evald.value,
    };
  }
  return { multiplier: Number(evald.value.toFixed(4)) };
}

const PORTION_SCALE = 1000;
const LENGTH_SHRINK = Object.freeze({ kind: "length", mode: "shrink" } as const);
const LENGTH_FILL = Object.freeze({ kind: "length", mode: "fill" } as const);
const LENGTH_ZERO = Object.freeze({ kind: "length", mode: "fixed", value: 0 } as const);
const LENGTH_PARSE_CACHE = new Map<string, Extract<IrValue, { kind: "length" }> | null>();

function parseCssLengthUncached(s: string): Extract<IrValue, { kind: "length" }> | null {
  if (s === "auto" || s === "fit-content" || s === "max-content" || s === "min-content") {
    return LENGTH_SHRINK;
  }

  const evald = evaluateCssNumeric(s);
  if (!evald || !Number.isFinite(evald.value)) return null;
  if (evald.unit === "%" || evald.unit === "viewport") {
    if (evald.value < 0) return null;
    if (evald.value === 0) return LENGTH_ZERO;
    if (Math.abs(evald.value - 100) < 0.01) return LENGTH_FILL;
    // Preserve full numerator/denominator ratio on a fixed 1000-unit scale so
    // `w-1/2` (500), `w-1/3` (333), `w-1/4` (250), `w-1/12` (83), `50%` (500), and `50vw` (500)
    // share identical proportional semantics in Iced FillPortion(u16) and GPUI flex_grow.
    const portion = Math.max(
      1,
      Math.min(65535, Math.round((evald.value / 100) * PORTION_SCALE)),
    );
    return Object.freeze({ kind: "length", mode: "portion", value: portion });
  }
  return Object.freeze({ kind: "length", mode: "fixed", value: Number(evald.value.toFixed(4)) });
}

/** Parses a CSS length value into Draki canonical `length` IR. */
export function parseCssLength(raw: string): Extract<IrValue, { kind: "length" }> | null {
  const s = raw.trim().toLowerCase();
  if (s.length === 0) return null;
  const cached = LENGTH_PARSE_CACHE.get(s);
  if (cached !== undefined) return cached;
  const parsed = parseCssLengthUncached(s);
  if (LENGTH_PARSE_CACHE.size >= VALUE_CACHE_MAX) LENGTH_PARSE_CACHE.clear();
  LENGTH_PARSE_CACHE.set(s, parsed);
  return parsed;
}

export function parseCssDurationMs(raw: string): number | null {
  const s = raw.trim().toLowerCase();
  if (s.length === 0) return null;
  if (s.endsWith("ms")) {
    const body = s.slice(0, -2).trim();
    if (body.length === 0) return null;
    const n = Number(body);
    return Number.isFinite(n) && n >= 0 ? n : null;
  }
  if (s.endsWith("s")) {
    const body = s.slice(0, -1).trim();
    if (body.length === 0) return null;
    const n = Number(body);
    return Number.isFinite(n) && n >= 0 ? Math.round(n * 1000) : null;
  }
  const n = Number(s);
  return Number.isFinite(n) && n >= 0 ? n : null;
}

export function parseCssOpacity(raw: string): number | null {
  const s = raw.trim();
  if (s.length === 0) return null;
  const evald = evaluateCssNumeric(s);
  if (!evald || !Number.isFinite(evald.value)) return null;
  if (evald.unit === "%") {
    return evald.value >= 0 && evald.value <= 100
      ? Number((evald.value / 100).toFixed(4))
      : null;
  }
  if (evald.unit === "none") {
    return evald.value >= 0 && evald.value <= 1 ? Number(evald.value.toFixed(4)) : null;
  }
  return null;
}

export function parseCssFontWeight(raw: string): FontWeight | null {
  const key = raw.trim().toLowerCase();
  return CSS_FONT_WEIGHT_MAP[key] ?? null;
}

export function parseCssAlignment(raw: string): Alignment | null {
  const s = raw.trim().toLowerCase();
  if (s === "start" || s === "flex-start" || s === "left" || s === "top") return "start";
  if (s === "center") return "center";
  if (s === "end" || s === "flex-end" || s === "right" || s === "bottom") return "end";
  return null;
}

export function parseCssTransitionTiming(raw: string): "linear" | "in" | "out" | "in-out" | null {
  const s = raw.trim().toLowerCase().replace(/\s+/g, "");
  if (s === "linear") return "linear";
  if (s === "ease-in" || s === "cubic-bezier(0.4,0,1,1)" || s === "cubic-bezier(.4,0,1,1)") return "in";
  if (s === "ease-out" || s === "cubic-bezier(0,0,0.2,1)" || s === "cubic-bezier(0,0,.2,1)") return "out";
  if (
    s === "ease" ||
    s === "ease-in-out" ||
    s === "cubic-bezier(0.4,0,0.2,1)" ||
    s === "cubic-bezier(.4,0,.2,1)"
  ) {
    return "in-out";
  }
  return null;
}

export function parseCssAnimationKind(raw: string): "none" | "spin" | "pulse" | "bounce" | null {
  const s = raw.trim().toLowerCase();
  if (s === "none") return "none";
  const first = s.split(/\s+/)[0];
  if (first === "spin" || first === "pulse" || first === "bounce") return first;
  return null;
}

function splitTopLevelTokens(input: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let start = -1;
  for (let i = 0; i < input.length; i++) {
    const ch = input[i]!;
    if (ch === "(") {
      if (start === -1) start = i;
      depth++;
    } else if (ch === ")") {
      depth = Math.max(0, depth - 1);
    } else if (depth === 0 && /\s/.test(ch)) {
      if (start !== -1) {
        out.push(input.slice(start, i));
        start = -1;
      }
    } else if (start === -1) {
      start = i;
    }
  }
  if (start !== -1) out.push(input.slice(start));
  return out;
}

const SHADOW_NONE = Object.freeze({
  kind: "shadow",
  r: 0,
  g: 0,
  b: 0,
  a: 0,
  offset_x: 0,
  offset_y: 0,
  blur_radius: 0,
} as const);
const SHADOW_PARSE_CACHE = new Map<string, Extract<IrValue, { kind: "shadow" }> | null>();

function parseCssShadowUncached(trimmed: string): Extract<IrValue, { kind: "shadow" }> | null {
  if (trimmed.toLowerCase() === "none") {
    return SHADOW_NONE;
  }

  const layers = splitTopLevelCommas(trimmed);
  let best: Extract<IrValue, { kind: "shadow" }> | null = null;
  let sawExplicitZeroOrInsetLayer = false;

  for (const layer of layers) {
    const tokens = splitTopLevelTokens(layer);
    if (tokens.length === 0) return null;

    const lengths: number[] = [];
    let color: { r: number; g: number; b: number; a?: number } | null = null;
    let isInset = false;
    let lengthRunEnded = false;

    for (const tok of tokens) {
      if (tok.toLowerCase() === "inset") {
        if (isInset) return null;
        isInset = true;
        if (lengths.length > 0) lengthRunEnded = true;
        continue;
      }
      const parsedColor = parseCssColor(tok);
      if (parsedColor) {
        if (color !== null) return null;
        color = parsedColor;
        if (lengths.length > 0) lengthRunEnded = true;
        continue;
      }
      const px = parseCssPx(tok);
      if (px !== null) {
        if (lengthRunEnded) return null;
        lengths.push(px);
        continue;
      }
      return null;
    }

    if (lengths.length < 2 || lengths.length > 4) return null;
    const rawBlur = lengths[2] ?? 0;
    if (rawBlur < 0) return null;

    if (isInset) {
      sawExplicitZeroOrInsetLayer = true;
      continue;
    }

    const offsetX = lengths[0]!;
    const offsetY = lengths[1]!;
    const spread = lengths[3] ?? 0;
    const blur = rawBlur > 0 ? rawBlur : Math.max(0, spread);
    const col = color ?? { r: 0, g: 0, b: 0, a: 0.15 };
    const a = col.a ?? 1;

    // Skip Tailwind's placeholder zero layers (`0 0 #0000`).
    if (offsetX === 0 && offsetY === 0 && blur === 0 && a === 0) {
      sawExplicitZeroOrInsetLayer = true;
      continue;
    }

    const candidate: Extract<IrValue, { kind: "shadow" }> = {
      kind: "shadow",
      r: col.r,
      g: col.g,
      b: col.b,
      a,
      offset_x: offsetX,
      offset_y: offsetY,
      blur_radius: blur,
    };

    // Pick the primary (largest blur/offset) outer shadow layer.
    if (
      !best ||
      candidate.blur_radius > best.blur_radius ||
      (candidate.blur_radius === best.blur_radius && Math.abs(candidate.offset_y) > Math.abs(best.offset_y))
    ) {
      best = candidate;
    }
  }

  if (best) return Object.freeze(best);
  if (sawExplicitZeroOrInsetLayer) {
    return SHADOW_NONE;
  }
  return null;
}

/**
 * Parses a CSS `box-shadow` value (including multi-layer Tailwind v4 shadows)
 * into a single canonical Draki `shadow` IR value (choosing the primary outer shadow).
 */
export function parseCssShadow(raw: string): Extract<IrValue, { kind: "shadow" }> | null {
  const trimmed = raw.trim();
  if (trimmed.length === 0) return null;
  const cached = SHADOW_PARSE_CACHE.get(trimmed);
  if (cached !== undefined) return cached;
  const parsed = parseCssShadowUncached(trimmed);
  if (SHADOW_PARSE_CACHE.size >= VALUE_CACHE_MAX) SHADOW_PARSE_CACHE.clear();
  SHADOW_PARSE_CACHE.set(trimmed, parsed);
  return parsed;
}

const GRADIENT_PARSE_CACHE = new Map<string, Extract<IrValue, { kind: "gradient" }> | null>();

function parseCssLinearGradientUncached(s: string): Extract<IrValue, { kind: "gradient" }> | null {
  const match = LINEAR_GRADIENT_RE.exec(s);
  if (!match) return null;

  const parts = splitTopLevelCommas(match[1]!).filter((p) => p.length > 0);
  if (parts.length < 2) return null;

  let angleDeg = 180; // CSS default for linear-gradient without direction is `to bottom` (180deg).
  let stopStartIdx = 0;

  const firstRaw = parts[0]!.trim();
  // Strip optional CSS Color 4 interpolation clause (`in oklab`, `in srgb`, etc.)
  const firstNoSpace = firstRaw.replace(GRADIENT_COLOR_SPACE_RE, "").trim();

  const lowerDir = firstNoSpace.toLowerCase();
  if (lowerDir === "") {
    stopStartIdx = 1;
  } else if (lowerDir in GRADIENT_DIR_ANGLES) {
    angleDeg = GRADIENT_DIR_ANGLES[lowerDir]!;
    stopStartIdx = 1;
  } else if (GRADIENT_ANGLE_RE.test(lowerDir)) {
    const val = Number.parseFloat(lowerDir);
    if (lowerDir.endsWith("deg")) angleDeg = val;
    else if (lowerDir.endsWith("rad")) angleDeg = (val * 180) / Math.PI;
    else if (lowerDir.endsWith("turn")) angleDeg = val * 360;
    else if (lowerDir.endsWith("grad")) angleDeg = val * 0.9;
    stopStartIdx = 1;
  }

  const rawStops = parts.slice(stopStartIdx);
  const parsedStops: Array<{ r: number; g: number; b: number; a?: number; offset?: number }> = [];

  for (const stopSpec of rawStops) {
    const tokens = splitTopLevelTokens(stopSpec);
    if (tokens.length === 0) continue;
    const color = parseCssColor(tokens[0]!);
    if (!color) continue;
    let offset: number | undefined;
    if (tokens.length >= 2 && tokens[1]!.endsWith("%")) {
      const pct = Number(tokens[1]!.slice(0, -1));
      if (Number.isFinite(pct)) offset = Math.max(0, Math.min(1, pct / 100));
    }
    parsedStops.push({ ...color, ...(offset !== undefined ? { offset } : {}) });
  }

  // Filter out Tailwind's default transparent placeholder stops if real stops exist.
  const validStops = parsedStops.filter((st, idx) => {
    const isUnsetPlaceholder =
      st.r === 0 && st.g === 0 && st.b === 0 && st.a === 0 && parsedStops.length >= 2;
    if (!isUnsetPlaceholder) return true;
    // Keep transparent only if all stops are transparent or it was explicitly paired with a single stop.
    return parsedStops.every((other) => other.r === 0 && other.g === 0 && other.b === 0 && other.a === 0) || idx === parsedStops.length - 1;
  });

  const finalRaw = validStops.length >= 2 ? validStops : parsedStops;
  if (finalRaw.length < 2) return null;

  const stops: IrGradientStop[] = finalRaw.map((st, idx) =>
    Object.freeze({
      offset: st.offset ?? (finalRaw.length === 1 ? 0 : idx / (finalRaw.length - 1)),
      r: st.r,
      g: st.g,
      b: st.b,
      ...(st.a !== undefined ? { a: st.a } : {}),
    }),
  );
  Object.freeze(stops);

  return Object.freeze({ kind: "gradient", angle_deg: Number(angleDeg.toFixed(2)), stops });
}

/**
 * Parses a CSS `linear-gradient(...)` value (including Tailwind v4's `in oklab`
 * color-space modifier) into canonical Draki `gradient` IR.
 */
export function parseCssLinearGradient(raw: string): Extract<IrValue, { kind: "gradient" }> | null {
  const s = raw.trim();
  if (s.length === 0) return null;
  const cached = GRADIENT_PARSE_CACHE.get(s);
  if (cached !== undefined) return cached;
  const parsed = parseCssLinearGradientUncached(s);
  if (GRADIENT_PARSE_CACHE.size >= VALUE_CACHE_MAX) GRADIENT_PARSE_CACHE.clear();
  GRADIENT_PARSE_CACHE.set(s, parsed);
  return parsed;
}
