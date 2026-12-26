import { decodeFontClassName } from "../fonts.ts";
import {
  StaticEvalError,
  type Alignment,
  type FontWeight,
  type IrGradientStop,
  type IrValue,
  type PrimitiveTag,
} from "../types.ts";
import {
  FONT_WEIGHTS,
  GRADIENT_DIRECTIONS,
  LINE_HEIGHT_PRESETS,
  MAX_WIDTH_PRESETS,
  RADII,
  SHADOW_PRESETS,
  TEXT_SIZES,
} from "./normalize.ts";
import { parseColorSpec, type RgbaColor } from "./palette.ts";

export interface GradientAcc {
  angle?: number;
  from?: RgbaColor;
  via?: RgbaColor;
  to?: RgbaColor;
}

export interface CornerRadiusAcc {
  top_left: number;
  top_right: number;
  bottom_right: number;
  bottom_left: number;
}

export interface BucketAccumulators {
  pad: { top: number; right: number; bottom: number; left: number } | null;
  grad?: GradientAcc;
  corners: CornerRadiusAcc | null;
}

export function createBucketAcc(): BucketAccumulators {
  return { pad: null, corners: null };
}

function parseArbitraryPx(spec: string): number | null {
  if (!spec.startsWith("[") || !spec.endsWith("]")) return null;
  const inner = spec.slice(1, -1);
  const raw = inner.endsWith("px") ? inner.slice(0, -2) : inner;
  const num = Number(raw);
  return Number.isFinite(num) ? num : null;
}

function parseSpacingScale(spec: string, token: string, tag: PrimitiveTag): number {
  const arb = parseArbitraryPx(spec);
  if (arb !== null) return arb;
  if (spec === "px") return 1;
  const units = Number(spec);
  if (spec.length > 0 && Number.isFinite(units)) return units * 4;
  throw new StaticEvalError(`Invalid spacing value in Tailwind class "${token}" on <${tag}>.`, {
    tag,
    prop: "class",
  });
}

function parseTailwindLength(spec: string, token: string, tag: PrimitiveTag): IrValue {
  if (spec === "full" || spec === "screen") return { kind: "length", mode: "fill" };
  if (spec === "auto" || spec === "fit") return { kind: "length", mode: "shrink" };
  const fracMatch = /^(\d+)\/(\d+)$/.exec(spec);
  if (fracMatch) {
    const num = Number(fracMatch[1]);
    if (num >= 1 && num <= 65535) {
      return { kind: "length", mode: "portion", value: num };
    }
  }
  return { kind: "length", mode: "fixed", value: parseSpacingScale(spec, token, tag) };
}

function parseRadiusValue(spec: string): number | null {
  if (spec === "") return 4;
  const preset = RADII[spec];
  if (preset !== undefined) return preset;
  return parseArbitraryPx(spec);
}

export function finalizeGradient(
  acc: GradientAcc | undefined,
  fallback: GradientAcc | undefined,
  tag: PrimitiveTag,
): Extract<IrValue, { kind: "gradient" }> | null {
  if (!acc) return null;
  const angle = acc.angle ?? fallback?.angle ?? 90;
  const from = acc.from ?? fallback?.from;
  const via = acc.via ?? (acc.from || acc.to ? undefined : fallback?.via);
  const to = acc.to ?? fallback?.to;
  if (!from && !to) {
    throw new StaticEvalError(
      `Tailwind gradient direction on <${tag}> requires "from-<color>" and "to-<color>" stops.`,
      { tag, prop: "class" },
    );
  }
  const start = from ?? to!;
  const end = to ?? from!;
  const stops: IrGradientStop[] = [{ offset: 0, ...start }];
  if (via) stops.push({ offset: 0.5, ...via });
  stops.push({ offset: 1, ...end });
  return { kind: "gradient", angle_deg: angle, stops };
}

export function applyUtilityToken(
  token: string,
  tag: PrimitiveTag,
  crossAxisProp: "align_x" | "align_y",
  out: Record<string, IrValue>,
  acc: BucketAccumulators,
  fullToken: string,
): void {
  const ensurePad = () => (acc.pad ??= { top: 0, right: 0, bottom: 0, left: 0 });
  const ensureCorners = () => {
    if (!acc.corners) {
      const base = out.radius?.kind === "number" ? out.radius.value : 0;
      acc.corners = { top_left: base, top_right: base, bottom_right: base, bottom_left: base };
    }
    return acc.corners;
  };

  // Padding
  if (token.startsWith("p-")) {
    const px = parseSpacingScale(token.slice(2), fullToken, tag);
    acc.pad = { top: px, right: px, bottom: px, left: px };
    return;
  }
  if (token.startsWith("px-")) {
    const px = parseSpacingScale(token.slice(3), fullToken, tag);
    const p = ensurePad();
    p.left = px;
    p.right = px;
    return;
  }
  if (token.startsWith("py-")) {
    const px = parseSpacingScale(token.slice(3), fullToken, tag);
    const p = ensurePad();
    p.top = px;
    p.bottom = px;
    return;
  }
  if (token.startsWith("pt-")) { ensurePad().top = parseSpacingScale(token.slice(3), fullToken, tag); return; }
  if (token.startsWith("pr-")) { ensurePad().right = parseSpacingScale(token.slice(3), fullToken, tag); return; }
  if (token.startsWith("pb-")) { ensurePad().bottom = parseSpacingScale(token.slice(3), fullToken, tag); return; }
  if (token.startsWith("pl-")) { ensurePad().left = parseSpacingScale(token.slice(3), fullToken, tag); return; }

  // Spacing & Flex
  if (token.startsWith("gap-")) {
    out.spacing = { kind: "number", value: parseSpacingScale(token.slice(4), fullToken, tag) };
    return;
  }
  if (token === "flex-1" || token === "grow") {
    out.width = { kind: "length", mode: "fill" };
    return;
  }
  if (token === "flex-wrap") {
    out.wrap = { kind: "boolean", value: true };
    return;
  }

  // Sizing & Max Constraints
  if (token.startsWith("w-")) { out.width = parseTailwindLength(token.slice(2), fullToken, tag); return; }
  if (token.startsWith("h-")) { out.height = parseTailwindLength(token.slice(2), fullToken, tag); return; }
  if (token.startsWith("size-")) {
    const len = parseTailwindLength(token.slice(5), fullToken, tag);
    out.width = len;
    out.height = len;
    return;
  }
  if (token.startsWith("max-w-")) {
    const rest = token.slice(6);
    const px = MAX_WIDTH_PRESETS[rest] ?? parseArbitraryPx(rest);
    if (px !== null && px !== undefined) {
      out.max_width = { kind: "number", value: px };
      return;
    }
  }
  if (token.startsWith("max-h-")) {
    const px = parseArbitraryPx(token.slice(6));
    if (px !== null) {
      out.max_height = { kind: "number", value: px };
      return;
    }
  }

  // Border Radius (uniform & per-corner: rounded-t-*, rounded-tl-*, etc.)
  if (token === "rounded") {
    acc.corners = null;
    out.radius = { kind: "number", value: 4 };
    return;
  }
  if (token.startsWith("rounded-")) {
    const rest = token.slice(8);
    const cornerMatch = /^(tl|tr|br|bl|t|b|l|r)(?:-(.+))?$/.exec(rest);
    if (cornerMatch) {
      const val = parseRadiusValue(cornerMatch[2] ?? "");
      if (val !== null) {
        const c = ensureCorners();
        const side = cornerMatch[1]!;
        if (side === "tl" || side === "t" || side === "l") c.top_left = val;
        if (side === "tr" || side === "t" || side === "r") c.top_right = val;
        if (side === "br" || side === "b" || side === "r") c.bottom_right = val;
        if (side === "bl" || side === "b" || side === "l") c.bottom_left = val;
        out.radius = { kind: "radius", ...c };
        return;
      }
    }
    const uniform = parseRadiusValue(rest);
    if (uniform !== null) {
      acc.corners = null;
      out.radius = { kind: "number", value: uniform };
      return;
    }
  }

  // Border width & color
  if (token === "border") { out.border_width = { kind: "number", value: 1 }; return; }
  if (token.startsWith("border-")) {
    const rest = token.slice(7);
    if (rest === "0" || rest === "2" || rest === "4" || rest === "8") {
      out.border_width = { kind: "number", value: Number(rest) };
      return;
    }
    const rgba = parseColorSpec(rest);
    if (rgba) { out.border_color = { kind: "color", ...rgba }; return; }
  }

  // Gradients & Background color
  if (token.startsWith("bg-gradient-to-")) {
    const deg = GRADIENT_DIRECTIONS[token.slice(15)];
    if (deg !== undefined) { acc.grad = { ...(acc.grad ?? {}), angle: deg }; return; }
  }
  if (token.startsWith("from-")) {
    const c = parseColorSpec(token.slice(5));
    if (c) { acc.grad = { ...(acc.grad ?? {}), from: c }; return; }
  }
  if (token.startsWith("via-")) {
    const c = parseColorSpec(token.slice(4));
    if (c) { acc.grad = { ...(acc.grad ?? {}), via: c }; return; }
  }
  if (token.startsWith("to-")) {
    const c = parseColorSpec(token.slice(3));
    if (c) { acc.grad = { ...(acc.grad ?? {}), to: c }; return; }
  }
  if (token.startsWith("bg-")) {
    const rgba = parseColorSpec(token.slice(3));
    if (rgba) { out.bg = { kind: "color", ...rgba }; return; }
  }

  // Typography
  if (token.startsWith("text-")) {
    const rest = token.slice(5);
    if (rest in TEXT_SIZES) { out.size = { kind: "number", value: TEXT_SIZES[rest]! }; return; }
    if (rest === "left") { out.align_x = { kind: "string", value: "start" }; return; }
    if (rest === "center") { out.align_x = { kind: "string", value: "center" }; return; }
    if (rest === "right") { out.align_x = { kind: "string", value: "end" }; return; }
    const arbSize = parseArbitraryPx(rest);
    if (arbSize !== null) { out.size = { kind: "number", value: arbSize }; return; }
    const rgba = parseColorSpec(rest);
    if (rgba) { out.color = { kind: "color", ...rgba }; return; }
  }
  if (token.startsWith("leading-")) {
    const rest = token.slice(8);
    if (rest in LINE_HEIGHT_PRESETS) {
      out.line_height = { kind: "number", value: LINE_HEIGHT_PRESETS[rest]! };
      return;
    }
  }
  if (token === "whitespace-nowrap") { out.wrapping = { kind: "string", value: "none" }; return; }
  if (token === "break-all") { out.wrapping = { kind: "string", value: "glyph" }; return; }
  if (token === "break-words") { out.wrapping = { kind: "string", value: "word-or-glyph" }; return; }
  if (token.startsWith("font-")) {
    const rest = token.slice(5);
    if (FONT_WEIGHTS.has(rest as FontWeight)) { out.weight = { kind: "string", value: rest }; return; }
  }
  if (token === "italic") { out.font_style = { kind: "string", value: "italic" }; return; }
  if (token === "not-italic") { out.font_style = { kind: "string", value: "normal" }; return; }
  const decodedFont = decodeFontClassName(token);
  if (decodedFont !== null) { out.font_family = { kind: "string", value: decodedFont }; return; }

  // Alignment, Clipping, Cursor
  if (token === "items-start" || token === "items-center" || token === "items-end") {
    out[crossAxisProp] = { kind: "string", value: token.slice(6) as Alignment };
    return;
  }
  if (token === "justify-start" || token === "justify-center" || token === "justify-end") {
    out.align_x = { kind: "string", value: token.slice(8) as Alignment };
    return;
  }
  if (token === "content-start" || token === "content-center" || token === "content-end") {
    out.align_y = { kind: "string", value: token.slice(8) as Alignment };
    return;
  }
  if (token === "overflow-hidden") { out.clip = { kind: "boolean", value: true }; return; }
  if (token.startsWith("cursor-")) {
    const c = token.slice(7);
    if (
      c === "pointer" || c === "grab" || c === "grabbing" || c === "text" ||
      c === "crosshair" || c === "not-allowed" || c === "zoom-in" || c === "zoom-out"
    ) {
      out.cursor = { kind: "string", value: c };
      return;
    }
  }

  // Shadow
  if (token === "shadow" || token.startsWith("shadow-")) {
    const rest = token === "shadow" ? "default" : token.slice(7);
    const preset = SHADOW_PRESETS[rest];
    if (preset) {
      const prev = out.shadow?.kind === "shadow" ? out.shadow : undefined;
      out.shadow = { kind: "shadow", r: prev?.r ?? 0, g: prev?.g ?? 0, b: prev?.b ?? 0, ...preset };
      return;
    }
    const rgba = parseColorSpec(rest);
    if (rgba) {
      const base = out.shadow?.kind === "shadow" ? out.shadow : SHADOW_PRESETS.md!;
      out.shadow = {
        kind: "shadow",
        r: rgba.r,
        g: rgba.g,
        b: rgba.b,
        a: rgba.a ?? base.a,
        offset_x: base.offset_x,
        offset_y: base.offset_y,
        blur_radius: base.blur_radius,
      };
      return;
    }
  }

  // Opacity, Animation, Transitions
  if (token.startsWith("opacity-")) {
    const rest = token.slice(8);
    if (/^\d{1,3}$/.test(rest) && Number(rest) <= 100) {
      out.opacity = { kind: "number", value: Number(rest) / 100 };
      return;
    }
  }
  if (token === "animate-none" || token === "animate-spin" || token === "animate-pulse" || token === "animate-bounce") {
    out.animate = { kind: "string", value: token.slice(8) };
    return;
  }
  if (token === "transition" || token === "transition-colors") { out.transition = { kind: "string", value: "colors" }; return; }
  if (token === "transition-all") { out.transition = { kind: "string", value: "all" }; return; }
  if (token === "transition-none") { out.transition = { kind: "string", value: "none" }; return; }
  if (token.startsWith("duration-")) {
    const rest = token.slice(9);
    if (/^\d+$/.test(rest)) { out.duration = { kind: "number", value: Number(rest) }; return; }
    const arbMs = /^\[(\d+)ms\]$/.exec(rest);
    if (arbMs) { out.duration = { kind: "number", value: Number(arbMs[1]) }; return; }
  }
  if (token === "ease-linear" || token === "ease-in" || token === "ease-out" || token === "ease-in-out") {
    out.ease = { kind: "string", value: token.slice(5) };
    return;
  }

  throw new StaticEvalError(`Unsupported Tailwind class "${fullToken}" on <${tag}>.`, {
    tag,
    prop: "class",
  });
}
