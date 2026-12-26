import {
  evalProp,
  evalScalar,
  evalShapeProp,
  matApply,
  matFromTransform,
  matIdentity,
  matMul,
  matScaleFactor,
  type Mat2D,
  type Subpath,
} from "./eval.ts";
import {
  buildEllipseSubpath,
  buildPolystarSubpath,
  buildRectSubpath,
  trimSubpaths,
} from "./shapes.ts";

export interface PaintItem {
  subpaths: Subpath[];
  matrix: Mat2D;
  fill?: [number, number, number, number];
  stroke?: [number, number, number, number];
  strokeWidth?: number;
  lineCap?: 0 | 1 | 2;
  lineJoin?: 0 | 1 | 2;
}

export function round2(n: number): number {
  return Math.round(n * 100) / 100;
}

function clampByte(n: number): number {
  return Math.max(0, Math.min(255, Math.round(n)));
}

export function parseSolidHexColor(hex: string): [number, number, number] {
  const clean = hex.replace(/^#/, "");
  if (clean.length === 6) {
    return [
      parseInt(clean.slice(0, 2), 16) || 0,
      parseInt(clean.slice(2, 4), 16) || 0,
      parseInt(clean.slice(4, 6), 16) || 0,
    ];
  }
  return [0, 0, 0];
}

function toRgba(c: number[], alpha: number): [number, number, number, number] {
  const mul = c.some((v) => v > 1.01) ? 1 : 255;
  const ca = c.length >= 4 && typeof c[3] === "number" ? (c[3]! > 1.01 ? c[3]! / 255 : c[3]!) : 1;
  return [
    clampByte((c[0] ?? 0) * mul),
    clampByte((c[1] ?? 0) * mul),
    clampByte((c[2] ?? 0) * mul),
    Math.round(Math.max(0, Math.min(1, alpha * ca)) * 1000) / 1000,
  ];
}

export function evalLayerTransform(
  ks: Record<string, unknown> | undefined,
  frame: number,
): { mat: Mat2D; opacity: number } {
  if (!ks) return { mat: matIdentity(), opacity: 1 };
  const anchor = evalProp(ks.a, frame, [0, 0]);
  const pos =
    ks.p && typeof ks.p === "object" && (ks.p as Record<string, unknown>).s === true
      ? [
          evalScalar((ks.p as Record<string, unknown>).x, frame, 0),
          evalScalar((ks.p as Record<string, unknown>).y, frame, 0),
        ]
      : evalProp(ks.p, frame, [0, 0]);
  const scale = evalProp(ks.s, frame, [100, 100]);
  const rot = evalScalar(ks.r, frame, 0);
  const opacity = Math.max(0, Math.min(1, evalScalar(ks.o, frame, 100) / 100));
  return { mat: matFromTransform(anchor, pos, scale, rot), opacity };
}

export function collectShapeGroup(
  items: Array<Record<string, unknown>>,
  parentMat: Mat2D,
  parentOpacity: number,
  frame: number,
  out: PaintItem[],
): void {
  let groupMat = parentMat;
  let groupOpacity = parentOpacity;
  const trims: Array<{ s: number; e: number; o: number }> = [];

  for (const item of items) {
    if (item.hd === true) continue;
    if (item.ty === "tr") {
      const tr = evalLayerTransform(item, frame);
      groupMat = matMul(parentMat, tr.mat);
      groupOpacity = parentOpacity * tr.opacity;
    } else if (item.ty === "tm") {
      trims.push({
        s: evalScalar(item.s, frame, 0),
        e: evalScalar(item.e, frame, 100),
        o: evalScalar(item.o, frame, 0),
      });
    }
  }

  const localPaths: Subpath[] = [];
  for (const item of items) {
    if (item.hd === true) continue;
    switch (item.ty) {
      case "sh": {
        const sp = evalShapeProp(item.ks, frame);
        if (sp) localPaths.push(sp);
        break;
      }
      case "el": {
        const pos = evalProp(item.p, frame, [0, 0]);
        const size = evalProp(item.s, frame, [0, 0]);
        localPaths.push(buildEllipseSubpath(pos[0]!, pos[1]!, size[0]!, size[1]!));
        break;
      }
      case "rc": {
        const pos = evalProp(item.p, frame, [0, 0]);
        const size = evalProp(item.s, frame, [0, 0]);
        const r = evalScalar(item.r, frame, 0);
        localPaths.push(buildRectSubpath(pos[0]!, pos[1]!, size[0]!, size[1]!, r));
        break;
      }
      case "sr": {
        const pos = evalProp(item.p, frame, [0, 0]);
        const pts = evalScalar(item.pt, frame, 5);
        const rot = evalScalar(item.r, frame, 0);
        const or = evalScalar(item.or, frame, 50);
        const ir = evalScalar(item.ir, frame, 25);
        localPaths.push(
          buildPolystarSubpath(pos[0]!, pos[1]!, pts, rot, or, ir, item.sy !== 2),
        );
        break;
      }
      case "gr": {
        if (Array.isArray(item.it)) {
          collectShapeGroup(
            item.it as Array<Record<string, unknown>>,
            groupMat,
            groupOpacity,
            frame,
            out,
          );
        }
        break;
      }
    }
  }

  if (localPaths.length === 0 || groupOpacity <= 0.001) return;
  let effectivePaths = localPaths;
  for (const tm of trims) {
    effectivePaths = trimSubpaths(effectivePaths, tm.s, tm.e, tm.o);
  }
  if (effectivePaths.length === 0) return;

  for (let i = items.length - 1; i >= 0; i--) {
    const item = items[i]!;
    if (item.hd === true) continue;
    if (item.ty === "fl") {
      const col = evalProp(item.c, frame, [0, 0, 0]);
      const op = (evalScalar(item.o, frame, 100) / 100) * groupOpacity;
      if (op > 0.001) {
        out.push({ subpaths: effectivePaths, matrix: groupMat, fill: toRgba(col, op) });
      }
    } else if (item.ty === "st") {
      const col = evalProp(item.c, frame, [0, 0, 0]);
      const op = (evalScalar(item.o, frame, 100) / 100) * groupOpacity;
      const sw = evalScalar(item.w, frame, 1) * matScaleFactor(groupMat);
      if (op > 0.001 && sw > 0.01) {
        const lc = item.lc === 2 ? 1 : item.lc === 3 ? 2 : 0;
        const lj = item.lj === 2 ? 1 : item.lj === 3 ? 2 : 0;
        out.push({
          subpaths: effectivePaths,
          matrix: groupMat,
          stroke: toRgba(col, op),
          strokeWidth: round2(sw),
          lineCap: lc,
          lineJoin: lj,
        });
      }
    }
  }
}

export function encodeSubpaths(
  subpaths: Subpath[],
  m: Mat2D,
): { ops: number[]; pts: number[] } {
  const ops: number[] = [];
  const pts: number[] = [];
  for (const sp of subpaths) {
    if (sp.segs.length === 0) continue;
    const first = sp.segs[0]!;
    const [sx, sy] = matApply(m, first.x0, first.y0);
    ops.push(0);
    pts.push(round2(sx), round2(sy));
    for (const seg of sp.segs) {
      const isLine =
        Math.abs(seg.c1x - seg.x0) < 1e-3 &&
        Math.abs(seg.c1y - seg.y0) < 1e-3 &&
        Math.abs(seg.c2x - seg.x1) < 1e-3 &&
        Math.abs(seg.c2y - seg.y1) < 1e-3;
      const [ex, ey] = matApply(m, seg.x1, seg.y1);
      if (isLine) {
        ops.push(1);
        pts.push(round2(ex), round2(ey));
      } else {
        const [c1x, c1y] = matApply(m, seg.c1x, seg.c1y);
        const [c2x, c2y] = matApply(m, seg.c2x, seg.c2y);
        ops.push(2);
        pts.push(round2(c1x), round2(c1y), round2(c2x), round2(c2y), round2(ex), round2(ey));
      }
    }
    if (sp.closed) ops.push(3);
  }
  return { ops, pts };
}
