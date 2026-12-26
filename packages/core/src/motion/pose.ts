import {
  StaticEvalError,
  type MotionPose,
  type ResolvedMotionPose,
} from "../types.ts";

const ALLOWED_POSE_KEYS = new Set([
  "x",
  "y",
  "scale",
  "scaleX",
  "scaleY",
  "rotate",
  "opacity",
  "width",
  "height",
]);

function readScaleX(pose: ResolvedMotionPose): number {
  return pose.scale_x ?? pose.scale;
}

function readScaleY(pose: ResolvedMotionPose): number {
  return pose.scale_y ?? pose.scale;
}

export function buildResolvedPose(fields: {
  x: number;
  y: number;
  scaleX: number;
  scaleY: number;
  rotate: number;
  opacity: number;
  width?: number;
  height?: number;
}): ResolvedMotionPose {
  const uniformScale = Number(((fields.scaleX + fields.scaleY) * 0.5).toFixed(5));
  const nonUniform = Math.abs(fields.scaleX - fields.scaleY) > 1e-5;
  return {
    x: fields.x,
    y: fields.y,
    scale: nonUniform ? uniformScale : fields.scaleX,
    ...(nonUniform ? { scale_x: fields.scaleX, scale_y: fields.scaleY } : {}),
    ...(Math.abs(fields.rotate) > 1e-5 ? { rotate: fields.rotate } : {}),
    ...(Math.abs(fields.opacity - 1) > 1e-5 ? { opacity: fields.opacity } : {}),
    ...(fields.width !== undefined ? { width: fields.width } : {}),
    ...(fields.height !== undefined ? { height: fields.height } : {}),
  };
}

export function normalizePose(
  raw: unknown,
  propName: string,
  fallback: ResolvedMotionPose,
): ResolvedMotionPose {
  if (raw === undefined) return { ...fallback };
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    throw new StaticEvalError(
      `<Motion ${propName}={...}> must be a plain pose object (e.g. { x, y, scale, rotate, opacity, width, height }).`,
      { tag: "Motion", prop: propName },
    );
  }
  const obj = raw as Record<string, unknown>;
  for (const key of Object.keys(obj)) {
    if (!ALLOWED_POSE_KEYS.has(key)) {
      throw new StaticEvalError(
        `Unsupported pose channel "${key}" in <Motion ${propName}={...}>. Supported channels: x, y, scale, scaleX, scaleY, rotate, opacity, width, height.`,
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

  const readOptionalNonNeg = (
    key: "width" | "height",
    def: number | undefined,
  ): number | undefined => {
    const v = obj[key];
    if (v === undefined) return def;
    if (typeof v !== "number" || !Number.isFinite(v) || v < 0) {
      throw new StaticEvalError(
        `<Motion ${propName}.${key}> must be a non-negative finite number.`,
        { tag: "Motion", prop: propName },
      );
    }
    return v;
  };

  const uniformScale = obj.scale !== undefined ? readFinite("scale", fallback.scale) : undefined;
  const scaleX = readFinite("scaleX", uniformScale ?? readScaleX(fallback));
  const scaleY = readFinite("scaleY", uniformScale ?? readScaleY(fallback));
  const rawOpacity = readFinite("opacity", fallback.opacity ?? 1);
  if (rawOpacity < 0 || rawOpacity > 1) {
    throw new StaticEvalError(`<Motion ${propName}.opacity> must be between 0 and 1.`, {
      tag: "Motion",
      prop: propName,
    });
  }

  return buildResolvedPose({
    x: readFinite("x", fallback.x),
    y: readFinite("y", fallback.y),
    scaleX,
    scaleY,
    rotate: readFinite("rotate", fallback.rotate ?? 0),
    opacity: rawOpacity,
    width: readOptionalNonNeg("width", fallback.width),
    height: readOptionalNonNeg("height", fallback.height),
  });
}

export interface ParsedKeyframeChannels {
  x?: number[];
  y?: number[];
  scaleX?: number[];
  scaleY?: number[];
  rotate?: number[];
  opacity?: number[];
  width?: number[];
  height?: number[];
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
      `<Motion animate={...}> must be a plain pose object (e.g. { x, y, scale, rotate, opacity, width, height }).`,
      { tag: "Motion", prop: "animate" },
    );
  }
  const obj = raw as Record<string, unknown>;
  for (const key of Object.keys(obj)) {
    if (!ALLOWED_POSE_KEYS.has(key)) {
      throw new StaticEvalError(
        `Unsupported pose channel "${key}" in <Motion animate={...}>. Supported channels: x, y, scale, scaleX, scaleY, rotate, opacity, width, height.`,
        { tag: "Motion", prop: "animate" },
      );
    }
  }

  let hasArray = false;
  const parseChannel = (
    key: keyof MotionPose,
    def: number,
    validate?: (n: number) => void,
  ): { arr?: number[]; start: number; end: number } => {
    const v = obj[key];
    if (v === undefined) return { start: def, end: def };
    if (typeof v === "number" && Number.isFinite(v)) {
      validate?.(v);
      return { start: def, end: v };
    }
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
        validate?.(item);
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

  const parseOptionalSize = (
    key: "width" | "height",
    def: number | undefined,
  ): { arr?: number[]; start?: number; end?: number } => {
    const v = obj[key];
    if (v === undefined) return { start: def, end: def };
    const checkNonNeg = (n: number) => {
      if (n < 0) {
        throw new StaticEvalError(
          `<Motion animate.${key}> values must be non-negative numbers.`,
          { tag: "Motion", prop: "animate" },
        );
      }
    };
    if (typeof v === "number" && Number.isFinite(v)) {
      checkNonNeg(v);
      return { start: def ?? v, end: v };
    }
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
        checkNonNeg(item);
        nums.push(item);
      }
      hasArray = true;
      return { arr: nums, start: nums[0]!, end: nums[nums.length - 1]! };
    }
    throw new StaticEvalError(
      `<Motion animate.${key}> must be a non-negative finite number or keyframe array.`,
      { tag: "Motion", prop: "animate" },
    );
  };

  const cx = parseChannel("x", fallbackStart.x);
  const cy = parseChannel("y", fallbackStart.y);
  const cScale = parseChannel("scale", fallbackStart.scale);
  const cScaleX =
    obj.scaleX !== undefined ? parseChannel("scaleX", readScaleX(fallbackStart)) : cScale;
  const cScaleY =
    obj.scaleY !== undefined ? parseChannel("scaleY", readScaleY(fallbackStart)) : cScale;
  const cRotate = parseChannel("rotate", fallbackStart.rotate ?? 0);
  const cOpacity = parseChannel("opacity", fallbackStart.opacity ?? 1, (n) => {
    if (n < 0 || n > 1) {
      throw new StaticEvalError(`<Motion animate.opacity> must be between 0 and 1.`, {
        tag: "Motion",
        prop: "animate",
      });
    }
  });
  const cWidth = parseOptionalSize("width", fallbackStart.width);
  const cHeight = parseOptionalSize("height", fallbackStart.height);

  return {
    ...(cx.arr ? { x: cx.arr } : {}),
    ...(cy.arr ? { y: cy.arr } : {}),
    ...(cScaleX.arr ? { scaleX: cScaleX.arr } : {}),
    ...(cScaleY.arr ? { scaleY: cScaleY.arr } : {}),
    ...(cRotate.arr ? { rotate: cRotate.arr } : {}),
    ...(cOpacity.arr ? { opacity: cOpacity.arr } : {}),
    ...(cWidth.arr ? { width: cWidth.arr } : {}),
    ...(cHeight.arr ? { height: cHeight.arr } : {}),
    hasArray,
    startPose: buildResolvedPose({
      x: cx.start,
      y: cy.start,
      scaleX: cScaleX.start,
      scaleY: cScaleY.start,
      rotate: cRotate.start,
      opacity: cOpacity.start,
      width: cWidth.start,
      height: cHeight.start,
    }),
    endPose: buildResolvedPose({
      x: cx.end,
      y: cy.end,
      scaleX: cScaleX.end,
      scaleY: cScaleY.end,
      rotate: cRotate.end,
      opacity: cOpacity.end,
      width: cWidth.end,
      height: cHeight.end,
    }),
  };
}
