export interface RgbaColor {
  r: number;
  g: number;
  b: number;
  a?: number;
}

function clampByte(n: number): number {
  return Math.max(0, Math.min(255, Math.round(n)));
}

function clamp01(n: number): number {
  return Math.max(0, Math.min(1, n));
}

function roundAlpha(a: number): number | undefined {
  const clamped = clamp01(a);
  if (clamped >= 0.9999) return undefined;
  return Number(clamped.toFixed(4));
}

function linearToSrgbByte(c: number): number {
  const clamped = clamp01(c);
  const s = clamped <= 0.0031308 ? 12.92 * clamped : 1.055 * Math.pow(clamped, 1 / 2.4) - 0.055;
  return clampByte(s * 255);
}

function srgbByteToLinear(b: number): number {
  const s = clamp01(b / 255);
  return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

function parseAlphaToken(token: string): number | null {
  const t = token.trim();
  if (t.endsWith("%")) {
    const n = Number(t.slice(0, -1));
    return Number.isFinite(n) ? clamp01(n / 100) : null;
  }
  const n = Number(t);
  return Number.isFinite(n) ? clamp01(n) : null;
}

function parseAngleDeg(token: string): number | null {
  const t = token.trim().toLowerCase();
  if (t === "none") return 0;
  if (t.endsWith("deg")) {
    const n = Number(t.slice(0, -3));
    return Number.isFinite(n) ? n : null;
  }
  if (t.endsWith("rad")) {
    const n = Number(t.slice(0, -3));
    return Number.isFinite(n) ? (n * 180) / Math.PI : null;
  }
  if (t.endsWith("turn")) {
    const n = Number(t.slice(0, -4));
    return Number.isFinite(n) ? n * 360 : null;
  }
  if (t.endsWith("grad")) {
    const n = Number(t.slice(0, -4));
    return Number.isFinite(n) ? n * 0.9 : null;
  }
  const n = Number(t);
  return Number.isFinite(n) ? n : null;
}

/** Splits a CSS function argument list on top-level commas (respecting nested parens). */
export function splitTopLevelCommas(input: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < input.length; i++) {
    const ch = input[i];
    if (ch === "(") depth++;
    else if (ch === ")") depth = Math.max(0, depth - 1);
    else if (ch === "," && depth === 0) {
      out.push(input.slice(start, i).trim());
      start = i + 1;
    }
  }
  const tail = input.slice(start).trim();
  if (tail.length > 0) out.push(tail);
  return out;
}

function splitTopLevelSpaces(input: string): string[] {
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

/** Parse `#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa`. */
export function parseHexColor(hex: string): RgbaColor | null {
  const trimmed = hex.trim();
  const shortMatch = /^#([0-9a-fA-F]{3})([0-9a-fA-F])?$/.exec(trimmed);
  if (shortMatch) {
    const d = shortMatch[1]!;
    const aHex = shortMatch[2];
    const rgb: RgbaColor = {
      r: Number.parseInt(d[0]! + d[0]!, 16),
      g: Number.parseInt(d[1]! + d[1]!, 16),
      b: Number.parseInt(d[2]! + d[2]!, 16),
    };
    if (aHex) {
      const a = roundAlpha(Number.parseInt(aHex + aHex, 16) / 255);
      if (a !== undefined) rgb.a = a;
    }
    return rgb;
  }
  const match = /^#([0-9a-fA-F]{6})([0-9a-fA-F]{2})?$/.exec(trimmed);
  if (!match) return null;
  const digits = match[1]!;
  const alphaHex = match[2];
  const rgb: RgbaColor = {
    r: Number.parseInt(digits.slice(0, 2), 16),
    g: Number.parseInt(digits.slice(2, 4), 16),
    b: Number.parseInt(digits.slice(4, 6), 16),
  };
  if (alphaHex) {
    const a = roundAlpha(Number.parseInt(alphaHex, 16) / 255);
    if (a !== undefined) rgb.a = a;
  }
  return rgb;
}

function oklabToRgba(L: number, a: number, b: number, alpha: number): RgbaColor {
  const l_ = L + 0.3963377774 * a + 0.2158037573 * b;
  const m_ = L - 0.1055613458 * a - 0.0638541728 * b;
  const s_ = L - 0.0894841775 * a - 1.2914855480 * b;

  const l = l_ * l_ * l_;
  const m = m_ * m_ * m_;
  const s = s_ * s_ * s_;

  const rLin = +4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
  const gLin = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
  const bLin = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;

  const aOut = roundAlpha(alpha);
  return {
    r: linearToSrgbByte(rLin),
    g: linearToSrgbByte(gLin),
    b: linearToSrgbByte(bLin),
    ...(aOut !== undefined ? { a: aOut } : {}),
  };
}

function rgbaToOklab(c: RgbaColor): [number, number, number] {
  const r = srgbByteToLinear(c.r);
  const g = srgbByteToLinear(c.g);
  const b = srgbByteToLinear(c.b);

  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);

  return [
    0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
  ];
}

function parseRgbFunc(inner: string): RgbaColor | null {
  let body = inner.trim();
  let alpha = 1;
  const slashIdx = body.indexOf("/");
  if (slashIdx !== -1) {
    const a = parseAlphaToken(body.slice(slashIdx + 1));
    if (a === null) return null;
    alpha = a;
    body = body.slice(0, slashIdx).trim();
  }
  const parts = body.includes(",")
    ? body.split(",").map((s) => s.trim()).filter(Boolean)
    : body.split(/\s+/).filter(Boolean);
  if (parts.length !== 3 && parts.length !== 4) return null;

  const parseChannel = (tok: string): number | null => {
    if (tok.endsWith("%")) {
      const n = Number(tok.slice(0, -1));
      return Number.isFinite(n) ? (n / 100) * 255 : null;
    }
    const n = Number(tok);
    return Number.isFinite(n) ? n : null;
  };

  const r = parseChannel(parts[0]!);
  const g = parseChannel(parts[1]!);
  const b = parseChannel(parts[2]!);
  if (r === null || g === null || b === null) return null;
  if (parts.length === 4) {
    const a = parseAlphaToken(parts[3]!);
    if (a === null) return null;
    alpha = a;
  }
  const aOut = roundAlpha(alpha);
  return {
    r: clampByte(r),
    g: clampByte(g),
    b: clampByte(b),
    ...(aOut !== undefined ? { a: aOut } : {}),
  };
}

function parseHslFunc(inner: string): RgbaColor | null {
  let body = inner.trim();
  let alpha = 1;
  const slashIdx = body.indexOf("/");
  if (slashIdx !== -1) {
    const a = parseAlphaToken(body.slice(slashIdx + 1));
    if (a === null) return null;
    alpha = a;
    body = body.slice(0, slashIdx).trim();
  }
  const parts = body.includes(",")
    ? body.split(",").map((s) => s.trim()).filter(Boolean)
    : body.split(/\s+/).filter(Boolean);
  if (parts.length !== 3 && parts.length !== 4) return null;

  const h = parseAngleDeg(parts[0]!);
  const s = parts[1]!.endsWith("%") ? Number(parts[1]!.slice(0, -1)) / 100 : Number(parts[1]!);
  const l = parts[2]!.endsWith("%") ? Number(parts[2]!.slice(0, -1)) / 100 : Number(parts[2]!);
  if (h === null || !Number.isFinite(s) || !Number.isFinite(l)) return null;
  if (parts.length === 4) {
    const a = parseAlphaToken(parts[3]!);
    if (a === null) return null;
    alpha = a;
  }

  const hue = ((h % 360) + 360) % 360;
  const sat = clamp01(s);
  const lig = clamp01(l);
  const c = (1 - Math.abs(2 * lig - 1)) * sat;
  const x = c * (1 - Math.abs(((hue / 60) % 2) - 1));
  const m = lig - c / 2;
  let r = 0, g = 0, b = 0;
  if (hue < 60) [r, g, b] = [c, x, 0];
  else if (hue < 120) [r, g, b] = [x, c, 0];
  else if (hue < 180) [r, g, b] = [0, c, x];
  else if (hue < 240) [r, g, b] = [0, x, c];
  else if (hue < 300) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];

  const aOut = roundAlpha(alpha);
  return {
    r: clampByte((r + m) * 255),
    g: clampByte((g + m) * 255),
    b: clampByte((b + m) * 255),
    ...(aOut !== undefined ? { a: aOut } : {}),
  };
}

function parseOklabOrOklch(kind: "oklab" | "oklch", inner: string): RgbaColor | null {
  let body = inner.trim();
  let alpha = 1;
  const slashIdx = body.indexOf("/");
  if (slashIdx !== -1) {
    const a = parseAlphaToken(body.slice(slashIdx + 1));
    if (a === null) return null;
    alpha = a;
    body = body.slice(0, slashIdx).trim();
  }
  const parts = body.split(/\s+/).filter(Boolean);
  if (parts.length !== 3) return null;

  const lRaw = parts[0]!;
  const L = lRaw === "none" ? 0 : lRaw.endsWith("%") ? Number(lRaw.slice(0, -1)) / 100 : Number(lRaw);
  if (!Number.isFinite(L)) return null;

  if (kind === "oklab") {
    const parseAB = (tok: string): number | null => {
      if (tok === "none") return 0;
      if (tok.endsWith("%")) {
        const n = Number(tok.slice(0, -1));
        return Number.isFinite(n) ? (n / 100) * 0.4 : null;
      }
      const n = Number(tok);
      return Number.isFinite(n) ? n : null;
    };
    const a = parseAB(parts[1]!);
    const b = parseAB(parts[2]!);
    if (a === null || b === null) return null;
    return oklabToRgba(L, a, b, alpha);
  }

  const cRaw = parts[1]!;
  const C = cRaw === "none" ? 0 : cRaw.endsWith("%") ? (Number(cRaw.slice(0, -1)) / 100) * 0.4 : Number(cRaw);
  const H = parseAngleDeg(parts[2]!);
  if (!Number.isFinite(C) || H === null) return null;
  const rad = (H * Math.PI) / 180;
  return oklabToRgba(L, C * Math.cos(rad), C * Math.sin(rad), alpha);
}

function parseColorMixArg(arg: string): { color: RgbaColor; pct?: number } | null {
  const parts = splitTopLevelSpaces(arg.trim());
  if (parts.length === 0 || parts.length > 2) return null;
  if (parts.length === 1) {
    const color = parseCssColor(parts[0]!);
    return color ? { color } : null;
  }
  // CSS allows either `<color> <percentage>` or `<percentage> <color>`.
  const firstPct = parts[0]!.endsWith("%") ? Number(parts[0]!.slice(0, -1)) : NaN;
  const secondPct = parts[1]!.endsWith("%") ? Number(parts[1]!.slice(0, -1)) : NaN;
  if (Number.isFinite(secondPct)) {
    const color = parseCssColor(parts[0]!);
    return color ? { color, pct: secondPct } : null;
  }
  if (Number.isFinite(firstPct)) {
    const color = parseCssColor(parts[1]!);
    return color ? { color, pct: firstPct } : null;
  }
  return null;
}

function parseColorMix(inner: string): RgbaColor | null {
  const args = splitTopLevelCommas(inner);
  if (args.length !== 3) return null;
  const spaceSpec = args[0]!.trim().toLowerCase();
  const isOklab = spaceSpec.includes("oklab") || spaceSpec.includes("oklch");
  const c1 = parseColorMixArg(args[1]!);
  const c2 = parseColorMixArg(args[2]!);
  if (!c1 || !c2) return null;

  let p1: number;
  let p2: number;
  if (c1.pct === undefined && c2.pct === undefined) {
    p1 = 50;
    p2 = 50;
  } else if (c1.pct === undefined) {
    p2 = c2.pct!;
    p1 = 100 - p2;
  } else if (c2.pct === undefined) {
    p1 = c1.pct;
    p2 = 100 - p1;
  } else {
    p1 = c1.pct;
    p2 = c2.pct;
  }

  let alphaMultiplier = 1;
  const sum = p1 + p2;
  if (sum <= 0) return { r: 0, g: 0, b: 0, a: 0 };
  if (sum < 100) {
    alphaMultiplier = sum / 100;
  }
  const w1 = p1 / sum;
  const w2 = p2 / sum;

  const a1 = c1.color.a ?? 1;
  const a2 = c2.color.a ?? 1;
  const premulA = w1 * a1 + w2 * a2;
  const finalAlpha = premulA * alphaMultiplier;
  if (premulA <= 1e-6) return { r: 0, g: 0, b: 0, a: 0 };

  // Fast path when mixing a color with transparent: preserves exact RGB without precision loss.
  if (a2 <= 1e-6) {
    const aOut = roundAlpha(finalAlpha);
    return { r: c1.color.r, g: c1.color.g, b: c1.color.b, ...(aOut !== undefined ? { a: aOut } : {}) };
  }
  if (a1 <= 1e-6) {
    const aOut = roundAlpha(finalAlpha);
    return { r: c2.color.r, g: c2.color.g, b: c2.color.b, ...(aOut !== undefined ? { a: aOut } : {}) };
  }

  if (isOklab) {
    const [l1, oa1, ob1] = rgbaToOklab(c1.color);
    const [l2, oa2, ob2] = rgbaToOklab(c2.color);
    const L = (l1 * a1 * w1 + l2 * a2 * w2) / premulA;
    const oa = (oa1 * a1 * w1 + oa2 * a2 * w2) / premulA;
    const ob = (ob1 * a1 * w1 + ob2 * a2 * w2) / premulA;
    return oklabToRgba(L, oa, ob, finalAlpha);
  }

  const r = (c1.color.r * a1 * w1 + c2.color.r * a2 * w2) / premulA;
  const g = (c1.color.g * a1 * w1 + c2.color.g * a2 * w2) / premulA;
  const b = (c1.color.b * a1 * w1 + c2.color.b * a2 * w2) / premulA;
  const aOut = roundAlpha(finalAlpha);
  return { r: clampByte(r), g: clampByte(g), b: clampByte(b), ...(aOut !== undefined ? { a: aOut } : {}) };
}

const COLOR_CACHE_MAX = 2048;
const COLOR_PARSE_CACHE = new Map<string, RgbaColor | null>();

function parseCssColorUncached(s: string): RgbaColor | null {
  const lower = s.toLowerCase();
  if (lower === "transparent") return { r: 0, g: 0, b: 0, a: 0 };
  if (lower === "white") return { r: 255, g: 255, b: 255 };
  if (lower === "black") return { r: 0, g: 0, b: 0 };
  if (s.startsWith("#")) return parseHexColor(s);

  const fnMatch = /^([a-z-]+)\((.*)\)$/i.exec(s);
  if (!fnMatch) return null;
  const fnName = fnMatch[1]!.toLowerCase();
  const inner = fnMatch[2]!;

  if (fnName === "rgb" || fnName === "rgba") return parseRgbFunc(inner);
  if (fnName === "hsl" || fnName === "hsla") return parseHslFunc(inner);
  if (fnName === "oklab") return parseOklabOrOklch("oklab", inner);
  if (fnName === "oklch") return parseOklabOrOklch("oklch", inner);
  if (fnName === "color-mix") return parseColorMix(inner);
  return null;
}

/**
 * Parse any standard CSS Color Level 4 color value into sRGB `RgbaColor`.
 * Supports `#hex`, `transparent`, `rgb()`, `rgba()`, `hsl()`, `hsla()`, `oklab()`, `oklch()`,
 * and `color-mix()`. Does NOT hardcode any Tailwind palette names.
 */
export function parseCssColor(raw: string): RgbaColor | null {
  const s = raw.trim();
  if (s.length === 0) return null;
  const cached = COLOR_PARSE_CACHE.get(s);
  if (cached !== undefined) return cached;

  const parsed = parseCssColorUncached(s);
  const frozen = parsed ? Object.freeze(parsed) : null;
  if (COLOR_PARSE_CACHE.size >= COLOR_CACHE_MAX) {
    COLOR_PARSE_CACHE.clear();
  }
  COLOR_PARSE_CACHE.set(s, frozen);
  return frozen;
}
