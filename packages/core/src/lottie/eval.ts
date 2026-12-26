import { evaluateCubicBezier } from "../motion/curves.ts";

/** 2D affine matrix `[a, b, c, d, tx, ty]`: x' = a*x + c*y + tx, y' = b*x + d*y + ty. */
export type Mat2D = [number, number, number, number, number, number];

export interface CubicSeg {
  x0: number;
  y0: number;
  c1x: number;
  c1y: number;
  c2x: number;
  c2y: number;
  x1: number;
  y1: number;
}

export interface Subpath {
  segs: CubicSeg[];
  closed: boolean;
}

export function matIdentity(): Mat2D {
  return [1, 0, 0, 1, 0, 0];
}

export function matMul(m1: Mat2D, m2: Mat2D): Mat2D {
  return [
    m1[0] * m2[0] + m1[2] * m2[1],
    m1[1] * m2[0] + m1[3] * m2[1],
    m1[0] * m2[2] + m1[2] * m2[3],
    m1[1] * m2[2] + m1[3] * m2[3],
    m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
    m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
  ];
}

export function matApply(m: Mat2D, x: number, y: number): [number, number] {
  return [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
}

export function matScaleFactor(m: Mat2D): number {
  const sx = Math.hypot(m[0], m[1]);
  const sy = Math.hypot(m[2], m[3]);
  return (sx + sy) * 0.5;
}

export function matFromTransform(
  anchor: number[],
  pos: number[],
  scalePct: number[],
  rotDeg: number,
): Mat2D {
  const rad = (rotDeg * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const sx = (scalePct[0] ?? 100) / 100;
  const sy = (scalePct[1] ?? 100) / 100;
  const ax = anchor[0] ?? 0;
  const ay = anchor[1] ?? 0;
  const px = pos[0] ?? 0;
  const py = pos[1] ?? 0;

  const tPos: Mat2D = [1, 0, 0, 1, px, py];
  const tRot: Mat2D = [cos, sin, -sin, cos, 0, 0];
  const tScale: Mat2D = [sx, 0, 0, sy, 0, 0];
  const tAnc: Mat2D = [1, 0, 0, 1, -ax, -ay];
  return matMul(matMul(matMul(tPos, tRot), tScale), tAnc);
}

function asNumArray(v: unknown, fallback: number[]): number[] {
  if (typeof v === "number") return [v];
  if (Array.isArray(v)) return v.map((x) => (typeof x === "number" ? x : 0));
  return fallback;
}

function readAxis(pt: unknown, idx: number, def: number): number {
  if (typeof pt === "number") return pt;
  if (Array.isArray(pt) && typeof pt[idx] === "number") return pt[idx]!;
  if (Array.isArray(pt) && typeof pt[0] === "number") return pt[0]!;
  return def;
}

/** Evaluate a Lottie scalar or multi-dimensional property (`k`) at `frame`. */
export function evalProp(prop: unknown, frame: number, fallback: number[]): number[] {
  if (!prop || typeof prop !== "object") return fallback;
  const p = prop as Record<string, unknown>;
  if (p.a !== 1 || !Array.isArray(p.k)) {
    return asNumArray(p.k, fallback);
  }
  const kfs = p.k as Array<Record<string, unknown>>;
  if (kfs.length === 0) return fallback;
  if (typeof kfs[0]?.t !== "number") return asNumArray(p.k, fallback);

  const first = kfs[0]!;
  if (frame <= (first.t as number)) return asNumArray(first.s, fallback);

  for (let i = 0; i < kfs.length - 1; i++) {
    const k0 = kfs[i]!;
    const k1 = kfs[i + 1]!;
    const t0 = Number(k0.t ?? 0);
    const t1 = Number(k1.t ?? t0);
    if (frame < t1) {
      const s = asNumArray(k0.s, fallback);
      if (k0.h === 1 || t1 <= t0) return s;
      const e = k0.e !== undefined ? asNumArray(k0.e, s) : asNumArray(k1.s, s);
      const rawT = Math.max(0, Math.min(1, (frame - t0) / (t1 - t0)));
      const o = k0.o as { x?: unknown; y?: unknown } | undefined;
      const inp = k0.i as { x?: unknown; y?: unknown } | undefined;

      // Support spatial cubic-bezier path tangents (`to` / `ti`) for 2D position.
      if (
        s.length >= 2 &&
        Array.isArray(k0.to) &&
        Array.isArray(k0.ti) &&
        (k0.to[0] !== 0 || k0.to[1] !== 0 || k0.ti[0] !== 0 || k0.ti[1] !== 0)
      ) {
        const ox = Math.max(0, Math.min(1, readAxis(o?.x, 0, 0)));
        const oy = readAxis(o?.y, 0, 0);
        const ix = Math.max(0, Math.min(1, readAxis(inp?.x, 0, 1)));
        const iy = readAxis(inp?.y, 0, 1);
        const u = o && inp ? evaluateCubicBezier(ox, oy, ix, iy, rawT) : rawT;
        const p0x = s[0]!;
        const p0y = s[1]!;
        const p3x = e[0] ?? p0x;
        const p3y = e[1] ?? p0y;
        const p1x = p0x + Number(k0.to[0] ?? 0);
        const p1y = p0y + Number(k0.to[1] ?? 0);
        const p2x = p3x + Number(k0.ti[0] ?? 0);
        const p2y = p3y + Number(k0.ti[1] ?? 0);
        const inv = 1 - u;
        return [
          inv ** 3 * p0x + 3 * inv ** 2 * u * p1x + 3 * inv * u ** 2 * p2x + u ** 3 * p3x,
          inv ** 3 * p0y + 3 * inv ** 2 * u * p1y + 3 * inv * u ** 2 * p2y + u ** 3 * p3y,
        ];
      }

      const len = Math.max(s.length, e.length);
      const out: number[] = [];
      for (let d = 0; d < len; d++) {
        const ox = Math.max(0, Math.min(1, readAxis(o?.x, d, 0)));
        const oy = readAxis(o?.y, d, 0);
        const ix = Math.max(0, Math.min(1, readAxis(inp?.x, d, 1)));
        const iy = readAxis(inp?.y, d, 1);
        const u = o && inp ? evaluateCubicBezier(ox, oy, ix, iy, rawT) : rawT;
        const sv = s[d] ?? 0;
        const ev = e[d] ?? sv;
        out.push(sv + (ev - sv) * u);
      }
      return out;
    }
  }
  const last = kfs[kfs.length - 1]!;
  if (last.s !== undefined) return asNumArray(last.s, fallback);
  const prev = kfs[kfs.length - 2];
  return prev?.e !== undefined ? asNumArray(prev.e, fallback) : fallback;
}

export function evalScalar(prop: unknown, frame: number, fallback: number): number {
  return evalProp(prop, frame, [fallback])[0] ?? fallback;
}

interface RawLottiePath {
  v: Array<[number, number]>;
  i: Array<[number, number]>;
  o: Array<[number, number]>;
  c?: boolean;
}

function asRawPath(v: unknown): RawLottiePath | null {
  const obj = Array.isArray(v) ? v[0] : v;
  if (!obj || typeof obj !== "object") return null;
  const r = obj as Record<string, unknown>;
  if (!Array.isArray(r.v)) return null;
  return {
    v: r.v as Array<[number, number]>,
    i: (Array.isArray(r.i) ? r.i : []) as Array<[number, number]>,
    o: (Array.isArray(r.o) ? r.o : []) as Array<[number, number]>,
    c: Boolean(r.c),
  };
}

function rawPathToSubpath(p: RawLottiePath): Subpath {
  const n = p.v.length;
  const segs: CubicSeg[] = [];
  if (n < 2) return { segs, closed: Boolean(p.c) };
  const count = p.c ? n : n - 1;
  for (let idx = 0; idx < count; idx++) {
    const next = (idx + 1) % n;
    const v0 = p.v[idx]!;
    const v1 = p.v[next]!;
    const o0 = p.o[idx] ?? [0, 0];
    const i1 = p.i[next] ?? [0, 0];
    segs.push({
      x0: v0[0],
      y0: v0[1],
      c1x: v0[0] + o0[0],
      c1y: v0[1] + o0[1],
      c2x: v1[0] + i1[0],
      c2y: v1[1] + i1[1],
      x1: v1[0],
      y1: v1[1],
    });
  }
  return { segs, closed: Boolean(p.c) };
}

/** Evaluate a Lottie Bezier shape property (`ks`) including keyframed path morphing. */
export function evalShapeProp(ks: unknown, frame: number): Subpath | null {
  if (!ks || typeof ks !== "object") return null;
  const p = ks as Record<string, unknown>;
  if (p.a !== 1 || !Array.isArray(p.k)) {
    const raw = asRawPath(p.k);
    return raw ? rawPathToSubpath(raw) : null;
  }
  const kfs = p.k as Array<Record<string, unknown>>;
  if (kfs.length === 0) return null;
  if (frame <= Number(kfs[0]!.t ?? 0)) {
    const raw = asRawPath(kfs[0]!.s);
    return raw ? rawPathToSubpath(raw) : null;
  }
  for (let i = 0; i < kfs.length - 1; i++) {
    const k0 = kfs[i]!;
    const k1 = kfs[i + 1]!;
    const t0 = Number(k0.t ?? 0);
    const t1 = Number(k1.t ?? t0);
    if (frame < t1) {
      const sPath = asRawPath(k0.s);
      if (!sPath) return null;
      const ePath = asRawPath(k0.e ?? k1.s);
      if (!ePath || k0.h === 1 || t1 <= t0 || sPath.v.length !== ePath.v.length) {
        return rawPathToSubpath(sPath);
      }
      const rawT = Math.max(0, Math.min(1, (frame - t0) / (t1 - t0)));
      const o = k0.o as { x?: unknown; y?: unknown } | undefined;
      const inp = k0.i as { x?: unknown; y?: unknown } | undefined;
      const u =
        o && inp
          ? evaluateCubicBezier(
              Math.max(0, Math.min(1, readAxis(o.x, 0, 0))),
              readAxis(o.y, 0, 0),
              Math.max(0, Math.min(1, readAxis(inp.x, 0, 1))),
              readAxis(inp.y, 0, 1),
              rawT,
            )
          : rawT;
      const lerp2 = (a: [number, number] | undefined, b: [number, number] | undefined): [number, number] => [
        (a?.[0] ?? 0) + ((b?.[0] ?? 0) - (a?.[0] ?? 0)) * u,
        (a?.[1] ?? 0) + ((b?.[1] ?? 0) - (a?.[1] ?? 0)) * u,
      ];
      return rawPathToSubpath({
        v: sPath.v.map((pt, idx) => lerp2(pt, ePath.v[idx])),
        i: sPath.v.map((_, idx) => lerp2(sPath.i[idx], ePath.i[idx])),
        o: sPath.v.map((_, idx) => lerp2(sPath.o[idx], ePath.o[idx])),
        c: sPath.c,
      });
    }
  }
  const last = kfs[kfs.length - 1]!;
  const raw = asRawPath(last.s ?? kfs[kfs.length - 2]?.e);
  return raw ? rawPathToSubpath(raw) : null;
}
