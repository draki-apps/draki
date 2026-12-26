import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  StaticEvalError,
  type BakedLottieAsset,
  type IrLottieShape,
} from "../types.ts";
import { matMul, type Mat2D } from "./eval.ts";
import {
  collectShapeGroup,
  encodeSubpaths,
  evalLayerTransform,
  parseSolidHexColor,
  type PaintItem,
} from "./layers.ts";
import { buildRectSubpath } from "./shapes.ts";

export const DRAKI_LOTTIE_SYMBOL = Symbol.for("draki.lottie");

export interface LottieRef {
  readonly [DRAKI_LOTTIE_SYMBOL]: true;
  readonly assetId: string;
  readonly asset: BakedLottieAsset;
}

export interface LocalLottieOptions {
  /** Override baked sample rate in FPS (default: native `fr`, capped at 30fps). */
  sampleFps?: number;
  /** Optional base directory for resolving relative `.json` paths. */
  resolveFrom?: string;
}

const LOTTIE_REGISTRY = new Map<string, BakedLottieAsset>();

export function isLottieRef(value: unknown): value is LottieRef {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as Record<symbol, unknown>)[DRAKI_LOTTIE_SYMBOL] === true
  );
}

export function resolveRegisteredLottie(id: string): BakedLottieAsset | undefined {
  return LOTTIE_REGISTRY.get(id);
}

export function clearRegisteredLotties(): void {
  LOTTIE_REGISTRY.clear();
}

/** Bake a parsed Bodymovin/Lottie JSON object into a compact, deduplicated asset. */
export function bakeLottieJson(
  raw: Record<string, unknown>,
  options?: { sampleFps?: number },
): BakedLottieAsset {
  const width = Number(raw.w);
  const height = Number(raw.h);
  const fr = Number(raw.fr || 30);
  const ip = Number(raw.ip || 0);
  const op = Number(raw.op || 0);
  const layers = Array.isArray(raw.layers) ? (raw.layers as Array<Record<string, unknown>>) : [];

  if (!Number.isFinite(width) || width <= 0 || !Number.isFinite(height) || height <= 0) {
    throw new StaticEvalError(`Lottie JSON must define positive numeric "w" and "h" dimensions.`);
  }
  if (!Number.isFinite(fr) || fr <= 0 || op <= ip) {
    throw new StaticEvalError(`Lottie JSON must define valid "fr" (> 0) and "op" > "ip".`);
  }

  const targetFps = Math.max(1, Math.min(60, options?.sampleFps ?? Math.min(fr, 30)));
  const durationSec = (op - ip) / fr;
  const sampleCount = Math.max(1, Math.min(360, Math.round(durationSec * targetFps)));

  const layerByInd = new Map<number, Record<string, unknown>>();
  for (const l of layers) {
    if (typeof l.ind === "number") layerByInd.set(l.ind, l);
  }

  const resolveWorldMat = (
    layer: Record<string, unknown>,
    frame: number,
    depth = 0,
  ): { mat: Mat2D; opacity: number } => {
    const own = evalLayerTransform(layer.ks as Record<string, unknown> | undefined, frame);
    if (typeof layer.parent === "number" && depth < 16) {
      const parent = layerByInd.get(layer.parent);
      if (parent) {
        const p = resolveWorldMat(parent, frame, depth + 1);
        return { mat: matMul(p.mat, own.mat), opacity: own.opacity };
      }
    }
    return own;
  };

  const ops: number[] = [];
  const pts: number[] = [];
  const shapes: IrLottieShape[] = [];
  const frames: Array<[number, number]> = [];
  const timeline: number[] = [];
  const pathDedup = new Map<string, { op_start: number; op_len: number; pt_start: number }>();
  const frameDedup = new Map<string, number>();

  for (let tick = 0; tick < sampleCount; tick++) {
    const frame = ip + (tick / targetFps) * fr;
    const paintItems: PaintItem[] = [];

    for (let li = layers.length - 1; li >= 0; li--) {
      const layer = layers[li]!;
      if (layer.hd === true) continue;
      const lip = Number(layer.ip ?? ip);
      const lop = Number(layer.op ?? op);
      if (frame < lip || frame >= lop) continue;

      const { mat, opacity } = resolveWorldMat(layer, frame);
      if (opacity <= 0.001) continue;

      if (layer.ty === 4 && Array.isArray(layer.shapes)) {
        collectShapeGroup(
          layer.shapes as Array<Record<string, unknown>>,
          mat,
          opacity,
          frame,
          paintItems,
        );
      } else if (layer.ty === 1 && typeof layer.sc === "string") {
        const sw = Number(layer.sw ?? width);
        const sh = Number(layer.sh ?? height);
        const [r, g, b] = parseSolidHexColor(layer.sc);
        paintItems.push({
          subpaths: [buildRectSubpath(sw * 0.5, sh * 0.5, sw, sh, 0)],
          matrix: mat,
          fill: [r, g, b, Math.round(opacity * 1000) / 1000],
        });
      }
    }

    const frameShapes: IrLottieShape[] = [];
    for (const p of paintItems) {
      const enc = encodeSubpaths(p.subpaths, p.matrix);
      if (enc.ops.length === 0) continue;
      const pKey = `${enc.ops.join(",")}|${enc.pts.join(",")}`;
      let ref = pathDedup.get(pKey);
      if (!ref) {
        ref = { op_start: ops.length, op_len: enc.ops.length, pt_start: pts.length };
        ops.push(...enc.ops);
        pts.push(...enc.pts);
        pathDedup.set(pKey, ref);
      }
      frameShapes.push({
        ...ref,
        ...(p.fill ? { fill: p.fill } : {}),
        ...(p.stroke ? { stroke: p.stroke } : {}),
        ...(p.strokeWidth !== undefined ? { stroke_width: p.strokeWidth } : {}),
        ...(p.lineCap !== undefined ? { line_cap: p.lineCap } : {}),
        ...(p.lineJoin !== undefined ? { line_join: p.lineJoin } : {}),
      });
    }

    const fKey = JSON.stringify(frameShapes);
    let fIdx = frameDedup.get(fKey);
    if (fIdx === undefined) {
      fIdx = frames.length;
      frames.push([shapes.length, frameShapes.length]);
      shapes.push(...frameShapes);
      frameDedup.set(fKey, fIdx);
    }
    timeline.push(fIdx);
  }

  const hash = createHash("sha256")
    .update(JSON.stringify({ width, height, fps: targetFps, ops, pts, shapes, frames, timeline }))
    .digest("hex")
    .slice(0, 10);
  const id = `lottie-${hash}`;

  const asset: BakedLottieAsset = Object.freeze({
    id,
    width,
    height,
    fps: targetFps,
    ops,
    pts,
    shapes,
    frames,
    timeline,
  });
  LOTTIE_REGISTRY.set(id, asset);
  return asset;
}

function detectLottieCallerDir(): string | undefined {
  const stack = new Error().stack;
  if (!stack) return undefined;
  for (const line of stack.split("\n").slice(2)) {
    const match =
      /(?:file:\/\/)?(\/[^\s):?]+\.[cm]?[jt]sx?)(?:\?[^\s):]+)?:\d+:\d+/.exec(line) ??
      /\((file:\/\/[^\s):?]+)(?:\?[^\s):]+)?:\d+:\d+\)/.exec(line);
    if (!match) continue;
    let filePath = match[1]!;
    if (filePath.startsWith("file://")) {
      try {
        filePath = fileURLToPath(filePath);
      } catch {
        continue;
      }
    }
    if (
      filePath.includes("/packages/core/src/lottie/") ||
      filePath.includes("/packages/core/src/guard")
    ) {
      continue;
    }
    return dirname(filePath);
  }
  return undefined;
}

/**
 * Bake a local Lottie `.json` file (or inline Bodymovin JSON object) at compile
 * time into a zero-JSON-runtime vector animation asset for `<Lottie src={...} />`.
 */
export function localLottie(
  source: string | Record<string, unknown>,
  options?: LocalLottieOptions,
): LottieRef {
  let parsed: Record<string, unknown>;
  if (typeof source === "string") {
    const candidateDirs = [
      options?.resolveFrom,
      detectLottieCallerDir(),
      process.cwd(),
    ].filter((d): d is string => Boolean(d));
    let absPath: string | undefined;
    for (const dir of candidateDirs) {
      const candidate = resolve(dir, source);
      if (existsSync(candidate)) {
        absPath = candidate;
        break;
      }
    }
    if (!absPath) {
      throw new StaticEvalError(
        `Lottie file "${source}" not found (searched from ${candidateDirs.join(", ")}).`,
      );
    }
    try {
      parsed = JSON.parse(readFileSync(absPath, "utf8")) as Record<string, unknown>;
    } catch (err) {
      throw new StaticEvalError(
        `Failed to parse Lottie JSON "${source}": ${err instanceof Error ? err.message : String(err)}`,
      );
    }
  } else if (typeof source === "object" && source !== null && !Array.isArray(source)) {
    parsed = source;
  } else {
    throw new StaticEvalError(
      `localLottie() expects a .json file path string or inline Lottie JSON object.`,
    );
  }

  const asset = bakeLottieJson(parsed, options);
  return Object.freeze({
    [DRAKI_LOTTIE_SYMBOL]: true as const,
    assetId: asset.id,
    asset,
  });
}
