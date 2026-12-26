import {
  StaticEvalError,
  type MotionPose,
  type ResolvedMotionPose,
} from "../types.ts";

export function normalizePose(
  raw: unknown,
  propName: string,
  fallback: { x: number; y: number; scale: number },
): { x: number; y: number; scale: number } {
  if (raw === undefined) return { ...fallback };
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    throw new StaticEvalError(
      `<Motion ${propName}={...}> must be a plain pose object (e.g. { x, y, scale }).`,
      { tag: "Motion", prop: propName },
    );
  }
  const obj = raw as Record<string, unknown>;
  const allowed = new Set(["x", "y", "scale"]);
  for (const key of Object.keys(obj)) {
    if (!allowed.has(key)) {
      throw new StaticEvalError(
        `Unsupported pose channel "${key}" in <Motion ${propName}={...}>. Supported channels: x, y, scale.`,
        { tag: "Motion", prop: propName },
      );
    }
  }

  const readFinite = (key: keyof MotionPose, def: number): number => {
    const v = obj[key];
    if (v === undefined) return def;
    if (typeof v !== "number" || !Number.isFinite(v)) {
      throw new StaticEvalError(`<Motion ${propName}.${key}> must be a finite number.`, {
        tag: "Motion",
        prop: propName,
      });
    }
    return v;
  };

  return {
    x: readFinite("x", fallback.x),
    y: readFinite("y", fallback.y),
    scale: readFinite("scale", fallback.scale),
  };
}

export interface ParsedKeyframeChannels {
  x?: number[];
  y?: number[];
  scale?: number[];
  hasArray: boolean;
  startPose: ResolvedMotionPose;
  endPose: ResolvedMotionPose;
}

export function parseAnimateChannels(
  raw: unknown,
  fallbackStart: ResolvedMotionPose,
): ParsedKeyframeChannels {
  if (raw === undefined) {
    return {
      hasArray: false,
      startPose: { ...fallbackStart },
      endPose: { ...fallbackStart },
    };
  }
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    throw new StaticEvalError(
      `<Motion animate={...}> must be a plain pose object (e.g. { x, y, scale }).`,
      { tag: "Motion", prop: "animate" },
    );
  }
  const obj = raw as Record<string, unknown>;
  const allowed = new Set(["x", "y", "scale"]);
  for (const key of Object.keys(obj)) {
    if (!allowed.has(key)) {
      throw new StaticEvalError(
        `Unsupported pose channel "${key}" in <Motion animate={...}>. Supported channels: x, y, scale.`,
        { tag: "Motion", prop: "animate" },
      );
    }
  }

  let hasArray = false;
  const parseChannel = (
    key: "x" | "y" | "scale",
    def: number,
  ): { arr?: number[]; start: number; end: number } => {
    const v = obj[key];
    if (v === undefined) return { start: def, end: def };
    if (typeof v === "number" && Number.isFinite(v)) return { start: def, end: v };
    if (Array.isArray(v)) {
      if (v.length < 2) {
        throw new StaticEvalError(
          `<Motion animate.${key}> keyframe array must contain at least 2 numeric keyframes.`,
          { tag: "Motion", prop: "animate" },
        );
      }
      const nums: number[] = [];
      for (const item of v) {
        if (typeof item !== "number" || !Number.isFinite(item)) {
          throw new StaticEvalError(
            `<Motion animate.${key}> keyframe array elements must be finite numbers.`,
            { tag: "Motion", prop: "animate" },
          );
        }
        nums.push(item);
      }
      hasArray = true;
      return { arr: nums, start: nums[0]!, end: nums[nums.length - 1]! };
    }
    throw new StaticEvalError(
      `<Motion animate.${key}> must be a finite number or an array of finite numbers.`,
      { tag: "Motion", prop: "animate" },
    );
  };

  const cx = parseChannel("x", fallbackStart.x);
  const cy = parseChannel("y", fallbackStart.y);
  const cs = parseChannel("scale", fallbackStart.scale);

  return {
    ...(cx.arr ? { x: cx.arr } : {}),
    ...(cy.arr ? { y: cy.arr } : {}),
    ...(cs.arr ? { scale: cs.arr } : {}),
    hasArray,
    startPose: { x: cx.start, y: cy.start, scale: cs.start },
    endPose: { x: cx.end, y: cy.end, scale: cs.end },
  };
}
