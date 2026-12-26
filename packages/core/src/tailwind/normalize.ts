import {
  StaticEvalError,
  type Alignment,
  type FontWeight,
  type GradientInput,
  type IrGradientStop,
  type IrValue,
  type PrimitiveTag,
  type RadiusInput,
  type ShadowInput,
} from "../types.ts";
import { parseColorSpec, type RgbaColor } from "./palette.ts";

export const TEXT_SIZES: Record<string, number> = {
  xs: 12,
  sm: 14,
  base: 16,
  lg: 18,
  xl: 20,
  "2xl": 24,
  "3xl": 30,
  "4xl": 36,
  "5xl": 48,
};

export const FONT_WEIGHTS = new Set<FontWeight>([
  "thin",
  "extralight",
  "light",
  "normal",
  "medium",
  "semibold",
  "bold",
  "extrabold",
  "black",
]);

export const RADII: Record<string, number> = {
  none: 0,
  sm: 2,
  md: 6,
  lg: 8,
  xl: 12,
  "2xl": 16,
  "3xl": 24,
  full: 9999,
};

export const SHADOW_PRESETS: Record<
  string,
  { a: number; offset_x: number; offset_y: number; blur_radius: number }
> = {
  none: { a: 0, offset_x: 0, offset_y: 0, blur_radius: 0 },
  sm: { a: 0.08, offset_x: 0, offset_y: 1, blur_radius: 2 },
  default: { a: 0.14, offset_x: 0, offset_y: 2, blur_radius: 4 },
  md: { a: 0.18, offset_x: 0, offset_y: 4, blur_radius: 8 },
  lg: { a: 0.24, offset_x: 0, offset_y: 8, blur_radius: 16 },
  xl: { a: 0.3, offset_x: 0, offset_y: 12, blur_radius: 24 },
  "2xl": { a: 0.4, offset_x: 0, offset_y: 18, blur_radius: 36 },
};

export const MAX_WIDTH_PRESETS: Record<string, number> = {
  xs: 320,
  sm: 384,
  md: 448,
  lg: 512,
  xl: 576,
  "2xl": 672,
  "3xl": 768,
  "4xl": 896,
  "5xl": 1024,
  "6xl": 1152,
  "7xl": 1280,
};

export const LINE_HEIGHT_PRESETS: Record<string, number> = {
  none: 1.0,
  tight: 1.25,
  snug: 1.375,
  normal: 1.5,
  relaxed: 1.625,
  loose: 2.0,
};

export const GRADIENT_DIRECTIONS: Record<string, number> = {
  t: 0,
  tr: 45,
  r: 90,
  br: 135,
  b: 180,
  bl: 225,
  l: 270,
  tl: 315,
};

export function normalizeExplicitLength(
  value: unknown,
  tag: PrimitiveTag,
  prop: string,
): IrValue {
  if (value === "fill") return { kind: "length", mode: "fill" };
  if (value === "shrink" || value === "auto") return { kind: "length", mode: "shrink" };
  if (typeof value === "number" && Number.isFinite(value)) {
    return { kind: "length", mode: "fixed", value };
  }
  if (
    typeof value === "object" &&
    value !== null &&
    "portion" in value &&
    typeof (value as { portion: unknown }).portion === "number"
  ) {
    const p = (value as { portion: number }).portion;
    if (Number.isInteger(p) && p >= 1 && p <= 65535) {
      return { kind: "length", mode: "portion", value: p };
    }
  }
  throw new StaticEvalError(
    `Invalid length value for <${tag} ${prop}={...}>; expected "fill" | "shrink" | number | { portion }.`,
    { tag, prop },
  );
}

export function normalizeExplicitPadding(
  value: unknown,
  tag: PrimitiveTag,
  prop: string,
): IrValue {
  if (typeof value === "number" && Number.isFinite(value)) {
    return { kind: "padding", top: value, right: value, bottom: value, left: value };
  }
  if (
    Array.isArray(value) &&
    value.length === 2 &&
    typeof value[0] === "number" &&
    typeof value[1] === "number" &&
    Number.isFinite(value[0]) &&
    Number.isFinite(value[1])
  ) {
    return { kind: "padding", top: value[0], bottom: value[0], right: value[1], left: value[1] };
  }
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    const obj = value as Record<string, unknown>;
    const allowedKeys = new Set(["top", "right", "bottom", "left"]);
    for (const key of Object.keys(obj)) {
      if (!allowedKeys.has(key)) {
        throw new StaticEvalError(`Unknown padding side "${key}" in <${tag} ${prop}={...}>.`, {
          tag,
          prop,
        });
      }
    }
    const readSide = (side: string): number => {
      const v = obj[side];
      if (v === undefined) return 0;
      if (typeof v === "number" && Number.isFinite(v)) return v;
      throw new StaticEvalError(`Invalid padding.${side} in <${tag} ${prop}={...}>.`, {
        tag,
        prop,
      });
    };
    return {
      kind: "padding",
      top: readSide("top"),
      right: readSide("right"),
      bottom: readSide("bottom"),
      left: readSide("left"),
    };
  }
  throw new StaticEvalError(
    `Invalid padding value for <${tag} ${prop}={...}>; expected number, [v, h], or { top, right, bottom, left }.`,
    { tag, prop },
  );
}

export function normalizeExplicitRadius(
  value: unknown,
  tag: PrimitiveTag,
  prop: string,
): IrValue {
  if (typeof value === "number" && Number.isFinite(value) && value >= 0) {
    return { kind: "number", value };
  }
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    const obj = value as Extract<RadiusInput, object>;
    const readCorner = (v: unknown, name: string): number => {
      if (v === undefined) return 0;
      if (typeof v === "number" && Number.isFinite(v) && v >= 0) return v;
      throw new StaticEvalError(`Invalid radius.${name} on <${tag}>.`, { tag, prop });
    };
    return {
      kind: "radius",
      top_left: readCorner(obj.topLeft, "topLeft"),
      top_right: readCorner(obj.topRight, "topRight"),
      bottom_right: readCorner(obj.bottomRight, "bottomRight"),
      bottom_left: readCorner(obj.bottomLeft, "bottomLeft"),
    };
  }
  throw new StaticEvalError(
    `Invalid radius value for <${tag} ${prop}={...}>; expected number or { topLeft, topRight, bottomRight, bottomLeft }.`,
    { tag, prop },
  );
}

export function normalizeExplicitColor(
  value: unknown,
  tag: PrimitiveTag,
  prop: string,
): IrValue {
  if (typeof value === "string") {
    const rgba = parseColorSpec(value);
    if (rgba) return { kind: "color", ...rgba };
  }
  throw new StaticEvalError(
    `Invalid color value for <${tag} ${prop}={...}>; expected "#rrggbb", "transparent", or Tailwind color token (e.g. "neutral-900" or "blue-500/20").`,
    { tag, prop },
  );
}

export function normalizeExplicitGradient(
  value: unknown,
  tag: PrimitiveTag,
  prop: string,
): IrValue {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new StaticEvalError(
      `Invalid gradient value on <${tag} ${prop}={...}>; expected { angle?, from, via?, to }.`,
      { tag, prop },
    );
  }
  const obj = value as GradientInput;
  const angle = obj.angle ?? 90;
  if (typeof angle !== "number" || !Number.isFinite(angle)) {
    throw new StaticEvalError(`Expected finite number for <${tag} ${prop}.angle>.`, { tag, prop });
  }
  const fromRgba = typeof obj.from === "string" ? parseColorSpec(obj.from) : null;
  const toRgba = typeof obj.to === "string" ? parseColorSpec(obj.to) : null;
  if (!fromRgba || !toRgba) {
    throw new StaticEvalError(`Invalid gradient.from or gradient.to color on <${tag}>.`, {
      tag,
      prop,
    });
  }
  const stops: IrGradientStop[] = [{ offset: 0, ...fromRgba }];
  if (obj.via !== undefined) {
    const viaRgba = typeof obj.via === "string" ? parseColorSpec(obj.via) : null;
    if (!viaRgba) {
      throw new StaticEvalError(`Invalid gradient.via color on <${tag}>.`, { tag, prop });
    }
    stops.push({ offset: 0.5, ...viaRgba });
  }
  stops.push({ offset: 1, ...toRgba });
  return { kind: "gradient", angle_deg: angle, stops };
}

export function normalizeExplicitShadow(
  value: unknown,
  tag: PrimitiveTag,
  prop: string,
): IrValue {
  if (typeof value === "string") {
    const preset = SHADOW_PRESETS[value];
    if (!preset) {
      throw new StaticEvalError(
        `Unknown shadow preset "${value}" on <${tag}>. Supported: ${Object.keys(SHADOW_PRESETS).join(", ")}.`,
        { tag, prop },
      );
    }
    return { kind: "shadow", r: 0, g: 0, b: 0, ...preset };
  }
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    const obj = value as Extract<ShadowInput, object>;
    let rgb: RgbaColor = { r: 0, g: 0, b: 0 };
    if (obj.color !== undefined) {
      const parsed = typeof obj.color === "string" ? parseColorSpec(obj.color) : null;
      if (!parsed) {
        throw new StaticEvalError(`Invalid shadow color "${String(obj.color)}" on <${tag}>.`, {
          tag,
          prop,
        });
      }
      rgb = parsed;
    }
    const a = obj.opacity ?? rgb.a ?? 0.2;
    const offset = obj.offset ?? [0, 4];
    const blur = obj.blur ?? 8;
    if (
      typeof a !== "number" || !Number.isFinite(a) || a < 0 || a > 1 ||
      !Array.isArray(offset) || offset.length !== 2 ||
      typeof blur !== "number" || !Number.isFinite(blur) || blur < 0
    ) {
      throw new StaticEvalError(`Invalid shadow fields on <${tag}>.`, { tag, prop });
    }
    return {
      kind: "shadow",
      r: rgb.r,
      g: rgb.g,
      b: rgb.b,
      a,
      offset_x: offset[0],
      offset_y: offset[1],
      blur_radius: blur,
    };
  }
  throw new StaticEvalError(
    `Invalid shadow value on <${tag}>; expected preset string or { color, opacity, offset, blur }.`,
    { tag, prop },
  );
}

export function normalizeExplicitWeight(
  value: unknown,
  tag: PrimitiveTag,
  prop: string,
): IrValue {
  if (typeof value === "string" && FONT_WEIGHTS.has(value as FontWeight)) {
    return { kind: "string", value };
  }
  throw new StaticEvalError(`Invalid font weight for <${tag} ${prop}={...}>.`, { tag, prop });
}

export function normalizeExplicitAlignment(
  value: unknown,
  tag: PrimitiveTag,
  prop: string,
): IrValue {
  if (value === "start" || value === "left" || value === "top") {
    return { kind: "string", value: "start" satisfies Alignment };
  }
  if (value === "center") return { kind: "string", value: "center" satisfies Alignment };
  if (value === "end" || value === "right" || value === "bottom") {
    return { kind: "string", value: "end" satisfies Alignment };
  }
  throw new StaticEvalError(
    `Invalid alignment value for <${tag} ${prop}={...}>; expected "start" | "center" | "end".`,
    { tag, prop },
  );
}
