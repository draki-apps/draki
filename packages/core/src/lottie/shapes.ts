import type { CubicSeg, Subpath } from "./eval.ts";

export function buildEllipseSubpath(cx: number, cy: number, w: number, h: number): Subpath {
  const rx = w * 0.5;
  const ry = h * 0.5;
  const kx = rx * 0.5522847498;
  const ky = ry * 0.5522847498;
  return {
    closed: true,
    segs: [
      { x0: cx, y0: cy - ry, c1x: cx + kx, c1y: cy - ry, c2x: cx + rx, c2y: cy - ky, x1: cx + rx, y1: cy },
      { x0: cx + rx, y0: cy, c1x: cx + rx, c1y: cy + ky, c2x: cx + kx, c2y: cy + ry, x1: cx, y1: cy + ry },
      { x0: cx, y0: cy + ry, c1x: cx - kx, c1y: cy + ry, c2x: cx - rx, c2y: cy + ky, x1: cx - rx, y1: cy },
      { x0: cx - rx, y0: cy, c1x: cx - rx, c1y: cy - ky, c2x: cx - kx, c2y: cy - ry, x1: cx, y1: cy - ry },
    ],
  };
}

export function buildRectSubpath(cx: number, cy: number, w: number, h: number, radius: number): Subpath {
  const hw = w * 0.5;
  const hh = h * 0.5;
  const r = Math.max(0, Math.min(radius, hw, hh));
  const x0 = cx - hw;
  const x1 = cx + hw;
  const y0 = cy - hh;
  const y1 = cy + hh;
  const line = (ax: number, ay: number, bx: number, by: number): CubicSeg => ({
    x0: ax, y0: ay, c1x: ax, c1y: ay, c2x: bx, c2y: by, x1: bx, y1: by,
  });
  if (r <= 0.01) {
    return {
      closed: true,
      segs: [line(x0, y0, x1, y0), line(x1, y0, x1, y1), line(x1, y1, x0, y1), line(x0, y1, x0, y0)],
    };
  }
  const k = r * 0.5522847498;
  return {
    closed: true,
    segs: [
      line(x0 + r, y0, x1 - r, y0),
      { x0: x1 - r, y0, c1x: x1 - r + k, c1y: y0, c2x: x1, c2y: y0 + r - k, x1, y1: y0 + r },
      line(x1, y0 + r, x1, y1 - r),
      { x0: x1, y0: y1 - r, c1x: x1, c1y: y1 - r + k, c2x: x1 - r + k, c2y: y1, x1: x1 - r, y1 },
      line(x1 - r, y1, x0 + r, y1),
      { x0: x0 + r, y0: y1, c1x: x0 + r - k, c1y: y1, c2x: x0, c2y: y1 - r + k, x1: x0, y1: y1 - r },
      line(x0, y1 - r, x0, y0 + r),
      { x0, y0: y0 + r, c1x: x0, c1y: y0 + r - k, c2x: x0 + r - k, c2y: y0, x1: x0 + r, y1: y0 },
    ],
  };
}

export function buildPolystarSubpath(
  cx: number,
  cy: number,
  points: number,
  rotDeg: number,
  outerR: number,
  innerR: number,
  isStar: boolean,
): Subpath {
  const n = Math.max(3, Math.round(points));
  const verts: Array<[number, number]> = [];
  const baseRad = ((rotDeg - 90) * Math.PI) / 180;
  const total = isStar ? n * 2 : n;
  for (let i = 0; i < total; i++) {
    const a = baseRad + (i * Math.PI * 2) / total;
    const rad = isStar && i % 2 === 1 ? innerR : outerR;
    verts.push([cx + Math.cos(a) * rad, cy + Math.sin(a) * rad]);
  }
  const segs: CubicSeg[] = verts.map((v0, i) => {
    const v1 = verts[(i + 1) % verts.length]!;
    return { x0: v0[0], y0: v0[1], c1x: v0[0], c1y: v0[1], c2x: v1[0], c2y: v1[1], x1: v1[0], y1: v1[1] };
  });
  return { segs, closed: true };
}

function cubicLen(s: CubicSeg): number {
  let len = 0;
  let px = s.x0;
  let py = s.y0;
  for (let k = 1; k <= 8; k++) {
    const t = k / 8;
    const inv = 1 - t;
    const x = inv ** 3 * s.x0 + 3 * inv ** 2 * t * s.c1x + 3 * inv * t ** 2 * s.c2x + t ** 3 * s.x1;
    const y = inv ** 3 * s.y0 + 3 * inv ** 2 * t * s.c1y + 3 * inv * t ** 2 * s.c2y + t ** 3 * s.y1;
    len += Math.hypot(x - px, y - py);
    px = x;
    py = y;
  }
  return len;
}

function splitCubic(s: CubicSeg, t: number): [CubicSeg, CubicSeg] {
  const lerp = (a: number, b: number) => a + (b - a) * t;
  const ax = lerp(s.x0, s.c1x), ay = lerp(s.y0, s.c1y);
  const bx = lerp(s.c1x, s.c2x), by = lerp(s.c1y, s.c2y);
  const cx = lerp(s.c2x, s.x1), cy = lerp(s.c2y, s.y1);
  const dx = lerp(ax, bx), dy = lerp(ay, by);
  const ex = lerp(bx, cx), ey = lerp(by, cy);
  const fx = lerp(dx, ex), fy = lerp(dy, ey);
  return [
    { x0: s.x0, y0: s.y0, c1x: ax, c1y: ay, c2x: dx, c2y: dy, x1: fx, y1: fy },
    { x0: fx, y0: fy, c1x: ex, c1y: ey, c2x: cx, c2y: cy, x1: s.x1, y1: s.y1 },
  ];
}

function sliceSubpathInterval(sp: Subpath, f0: number, f1: number): Subpath | null {
  if (sp.segs.length === 0 || f1 <= f0 + 1e-4) return null;
  if (f0 <= 1e-4 && f1 >= 1 - 1e-4) return sp;
  const lens = sp.segs.map(cubicLen);
  const total = lens.reduce((a, b) => a + b, 0);
  if (total <= 1e-5) return null;
  const d0 = f0 * total;
  const d1 = f1 * total;
  const out: CubicSeg[] = [];
  let acc = 0;
  for (let i = 0; i < sp.segs.length; i++) {
    const seg = sp.segs[i]!;
    const sl = lens[i]!;
    const segEnd = acc + sl;
    if (segEnd > d0 && acc < d1 && sl > 1e-6) {
      const tStart = Math.max(0, (d0 - acc) / sl);
      const tEnd = Math.min(1, (d1 - acc) / sl);
      let piece = seg;
      if (tStart > 1e-4) piece = splitCubic(piece, tStart)[1];
      if (tEnd < 1 - 1e-4) {
        const rel = (tEnd - tStart) / Math.max(1e-6, 1 - tStart);
        piece = splitCubic(piece, Math.max(0, Math.min(1, rel)))[0];
      }
      out.push(piece);
    }
    acc = segEnd;
  }
  return out.length > 0 ? { segs: out, closed: false } : null;
}

/** Apply Bodymovin Trim Paths (`s`, `e`, `o`) to a list of subpaths at compile time. */
export function trimSubpaths(
  subpaths: Subpath[],
  startPct: number,
  endPct: number,
  offsetDeg: number,
): Subpath[] {
  const s = Math.max(0, Math.min(1, Math.min(startPct, endPct) / 100));
  const e = Math.max(0, Math.min(1, Math.max(startPct, endPct) / 100));
  if (e - s <= 1e-4) return [];
  if (e - s >= 1 - 1e-4) return subpaths;
  const off = (((offsetDeg / 360) % 1) + 1) % 1;
  const a = (s + off) % 1;
  const b = (e + off) % 1;
  const out: Subpath[] = [];
  for (const sp of subpaths) {
    if (a < b) {
      const p = sliceSubpathInterval(sp, a, b);
      if (p) out.push(p);
    } else {
      const p1 = sliceSubpathInterval(sp, a, 1);
      const p2 = sliceSubpathInterval(sp, 0, b);
      if (p1) out.push(p1);
      if (p2) out.push(p2);
    }
  }
  return out;
}
