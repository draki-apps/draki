import {
  StaticEvalError,
  springParamsFromBounce,
  type CubicBezierTuple,
  type MotionEase,
  type MotionTransition,
  type MotionVariants,
} from "@draki/core";

export interface SpringPresetOptions {
  /** Spring stiffness (> 0, default: `300`). */
  readonly stiffness?: number;
  /** Spring damping (> 0, default: `30`). */
  readonly damping?: number;
  /** Spring mass (> 0, default: `1`). */
  readonly mass?: number;
  /** Optional start delay in seconds (>= 0). */
  readonly delay?: number;
}

const SPRING_OPTION_KEYS = new Set(["stiffness", "damping", "mass", "delay"]);
const VALID_POSE_CHANNELS = new Set([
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

function validatePoseChannelValue(
  variantKey: string,
  channel: string,
  value: number,
): void {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new StaticEvalError(
      `defineVariants variant "${variantKey}" channel "${channel}" must be a finite number, got ${JSON.stringify(value)}.`,
      { tag: "Motion", prop: "variants" },
    );
  }
  if (channel === "opacity" && (value < 0 || value > 1)) {
    throw new StaticEvalError(
      `defineVariants variant "${variantKey}" opacity must be in [0, 1], got ${value}.`,
      { tag: "Motion", prop: "variants" },
    );
  }
  if ((channel === "width" || channel === "height") && value < 0) {
    throw new StaticEvalError(
      `defineVariants variant "${variantKey}" ${channel} must be non-negative, got ${value}.`,
      { tag: "Motion", prop: "variants" },
    );
  }
  if (
    (channel === "scale" || channel === "scaleX" || channel === "scaleY") &&
    value < 0
  ) {
    throw new StaticEvalError(
      `defineVariants variant "${variantKey}" ${channel} must be non-negative, got ${value}.`,
      { tag: "Motion", prop: "variants" },
    );
  }
}

/**
 * Creates and validates a frozen physical spring transition (`stiffness`, `damping`, `mass`, optional `delay`).
 */
export function createSpring(options: SpringPresetOptions = {}): MotionTransition {
  if (typeof options !== "object" || options === null || Array.isArray(options)) {
    throw new StaticEvalError(
      `createSpring(options) expects a plain object, got ${JSON.stringify(options)}.`,
      { tag: "Motion", prop: "transition" },
    );
  }
  for (const key of Object.keys(options)) {
    if (!SPRING_OPTION_KEYS.has(key)) {
      throw new StaticEvalError(
        `createSpring() received unsupported option "${key}". Allowed keys: stiffness, damping, mass, delay.`,
        { tag: "Motion", prop: "transition" },
      );
    }
  }
  const stiffness = options.stiffness ?? 300;
  const damping = options.damping ?? 30;
  const mass = options.mass ?? 1;
  if (typeof stiffness !== "number" || !Number.isFinite(stiffness) || stiffness <= 0) {
    throw new StaticEvalError(
      `createSpring stiffness must be a positive finite number, got ${JSON.stringify(stiffness)}.`,
      { tag: "Motion", prop: "transition" },
    );
  }
  if (typeof damping !== "number" || !Number.isFinite(damping) || damping <= 0) {
    throw new StaticEvalError(
      `createSpring damping must be a positive finite number, got ${JSON.stringify(damping)}.`,
      { tag: "Motion", prop: "transition" },
    );
  }
  if (typeof mass !== "number" || !Number.isFinite(mass) || mass <= 0) {
    throw new StaticEvalError(
      `createSpring mass must be a positive finite number, got ${JSON.stringify(mass)}.`,
      { tag: "Motion", prop: "transition" },
    );
  }
  if (options.delay !== undefined) {
    if (typeof options.delay !== "number" || !Number.isFinite(options.delay) || options.delay < 0) {
      throw new StaticEvalError(
        `createSpring delay must be a non-negative finite number (seconds), got ${JSON.stringify(options.delay)}.`,
        { tag: "Motion", prop: "transition" },
      );
    }
  }
  return Object.freeze({
    type: "spring" as const,
    stiffness,
    damping,
    mass,
    ...(options.delay !== undefined ? { delay: options.delay } : {}),
  });
}

/**
 * Validates and freezes a CSS `[x1, y1, x2, y2]` cubic-bezier easing tuple (`x1, x2 in [0, 1]`).
 */
export function cubicBezier(
  x1: number,
  y1: number,
  x2: number,
  y2: number,
): CubicBezierTuple {
  const coords = [x1, y1, x2, y2];
  if (!coords.every((n) => typeof n === "number" && Number.isFinite(n))) {
    throw new StaticEvalError(
      `cubicBezier(x1, y1, x2, y2) requires 4 finite numbers, got [${coords.map((c) => JSON.stringify(c)).join(", ")}].`,
      { tag: "Motion", prop: "transition" },
    );
  }
  if (x1 < 0 || x1 > 1 || x2 < 0 || x2 > 1) {
    throw new StaticEvalError(
      `cubicBezier control points x1 and x2 must be in [0, 1], got [${coords.join(", ")}].`,
      { tag: "Motion", prop: "transition" },
    );
  }
  return Object.freeze([x1, y1, x2, y2] as const) as CubicBezierTuple;
}

/**
 * Converts Apple/SwiftUI perceptual spring parameters (`bounce` in `[-0.95, 0.95]`,
 * `visualDuration` in seconds) into a real-time velocity-preserving spring transition.
 */
export function springFromBounce(
  bounce = 0,
  visualDuration = 0.35,
): MotionTransition {
  if (
    typeof bounce !== "number" ||
    !Number.isFinite(bounce) ||
    bounce < -0.95 ||
    bounce > 0.95
  ) {
    throw new StaticEvalError(
      `springFromBounce bounce must be a finite number in [-0.95, 0.95], got ${JSON.stringify(bounce)}.`,
      { tag: "Motion", prop: "transition" },
    );
  }
  if (
    typeof visualDuration !== "number" ||
    !Number.isFinite(visualDuration) ||
    visualDuration <= 0
  ) {
    throw new StaticEvalError(
      `springFromBounce visualDuration must be a positive finite number (seconds), got ${JSON.stringify(visualDuration)}.`,
      { tag: "Motion", prop: "transition" },
    );
  }
  const { stiffness, damping, mass } = springParamsFromBounce(bounce, visualDuration);
  return Object.freeze({
    type: "spring" as const,
    stiffness,
    damping,
    mass,
  });
}

/** Curated real-time physics spring presets tuned for desktop & Liquid Glass interfaces. */
export const springs = Object.freeze({
  /** Critically damped spring for sidebars & split panes — silky deceleration, zero jitter. */
  sidebar: Object.freeze({ type: "spring", stiffness: 380, damping: 36, mass: 1 } as const) satisfies MotionTransition,
  /** Smooth drawer / collapsible panel transition. */
  drawer: Object.freeze({ type: "spring", stiffness: 360, damping: 35, mass: 1 } as const) satisfies MotionTransition,
  /** Crisp interactive spring for buttons, hover lifts, and toggles. */
  snappy: Object.freeze({ type: "spring", stiffness: 440, damping: 32, mass: 1 } as const) satisfies MotionTransition,
  /** Balanced default spring for content reveals and cards. */
  smooth: Object.freeze({ type: "spring", stiffness: 300, damping: 30, mass: 1 } as const) satisfies MotionTransition,
  /** Elevated modal sheet & dialog spring. */
  modal: Object.freeze({ type: "spring", stiffness: 380, damping: 30, mass: 1 } as const) satisfies MotionTransition,
  /** Tight spring for popovers, menus, and tooltips. */
  popover: Object.freeze({ type: "spring", stiffness: 460, damping: 32, mass: 1 } as const) satisfies MotionTransition,
  /** Soft editorial spring for large surfaces. */
  gentle: Object.freeze({ type: "spring", stiffness: 210, damping: 26, mass: 1 } as const) satisfies MotionTransition,
  /** Playful spring with controlled overshoot for badges & micro-interactions. */
  bouncy: Object.freeze({ type: "spring", stiffness: 340, damping: 18, mass: 1 } as const) satisfies MotionTransition,
});

/** Standard cubic-bezier and named easing presets. */
export const easings = Object.freeze({
  apple: Object.freeze([0.22, 1, 0.36, 1] as const) satisfies CubicBezierTuple,
  smooth: Object.freeze([0.4, 0, 0.2, 1] as const) satisfies CubicBezierTuple,
  snappy: Object.freeze([0.16, 1, 0.3, 1] as const) satisfies CubicBezierTuple,
  easeOut: "easeOut" as const satisfies MotionEase,
  easeInOut: "easeInOut" as const satisfies MotionEase,
  anticipate: "anticipate" as const satisfies MotionEase,
});

/** Validates and freezes a strongly-typed `<Motion variants={...}>` dictionary. */
export function defineVariants<T extends MotionVariants>(variants: T): T {
  if (typeof variants !== "object" || variants === null || Array.isArray(variants)) {
    throw new StaticEvalError(
      `defineVariants expects a non-null plain object dictionary of named poses, got ${JSON.stringify(variants)}.`,
      { tag: "Motion", prop: "variants" },
    );
  }
  const keys = Object.keys(variants);
  if (keys.length === 0) {
    throw new StaticEvalError(
      `defineVariants expects at least one named variant entry.`,
      { tag: "Motion", prop: "variants" },
    );
  }

  const frozenCopy: Record<string, unknown> = {};
  for (const key of keys) {
    if (key.trim().length === 0) {
      throw new StaticEvalError(
        `defineVariants variant names must be non-empty strings.`,
        { tag: "Motion", prop: "variants" },
      );
    }
    const pose = (variants as Record<string, unknown>)[key];
    if (typeof pose !== "object" || pose === null || Array.isArray(pose)) {
      throw new StaticEvalError(
        `defineVariants variant "${key}" must be a plain pose object, got ${JSON.stringify(pose)}.`,
        { tag: "Motion", prop: "variants" },
      );
    }
    const frozenPose: Record<string, unknown> = {};
    for (const [channel, rawVal] of Object.entries(pose as Record<string, unknown>)) {
      if (!VALID_POSE_CHANNELS.has(channel)) {
        throw new StaticEvalError(
          `defineVariants variant "${key}" contains unsupported pose channel "${channel}".`,
          { tag: "Motion", prop: "variants" },
        );
      }
      if (rawVal === undefined) continue;
      if (Array.isArray(rawVal)) {
        if (rawVal.length < 2) {
          throw new StaticEvalError(
            `defineVariants variant "${key}" keyframe channel "${channel}" requires at least 2 values.`,
            { tag: "Motion", prop: "variants" },
          );
        }
        for (const frameVal of rawVal) {
          validatePoseChannelValue(key, channel, frameVal as number);
        }
        frozenPose[channel] = Object.freeze([...rawVal]);
      } else {
        validatePoseChannelValue(key, channel, rawVal as number);
        frozenPose[channel] = rawVal;
      }
    }
    frozenCopy[key] = Object.freeze(frozenPose);
  }

  return Object.freeze(frozenCopy) as T;
}
