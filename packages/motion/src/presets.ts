import {
  StaticEvalError,
  springParamsFromBounce,
  type CubicBezierTuple,
  type MotionEase,
  type MotionTransition,
  type MotionVariants,
} from "@draki/core";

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
  return {
    type: "spring",
    stiffness,
    damping,
    mass,
  };
}

/** Curated real-time physics spring presets tuned for desktop & Liquid Glass interfaces. */
export const springs = {
  /** Critically damped spring for sidebars & split panes — silky deceleration, zero jitter. */
  sidebar: { type: "spring", stiffness: 380, damping: 36, mass: 1 } as const satisfies MotionTransition,
  /** Smooth drawer / collapsible panel transition. */
  drawer: { type: "spring", stiffness: 360, damping: 35, mass: 1 } as const satisfies MotionTransition,
  /** Crisp interactive spring for buttons, hover lifts, and toggles. */
  snappy: { type: "spring", stiffness: 440, damping: 32, mass: 1 } as const satisfies MotionTransition,
  /** Balanced default spring for content reveals and cards. */
  smooth: { type: "spring", stiffness: 300, damping: 30, mass: 1 } as const satisfies MotionTransition,
  /** Elevated modal sheet & dialog spring. */
  modal: { type: "spring", stiffness: 380, damping: 30, mass: 1 } as const satisfies MotionTransition,
  /** Tight spring for popovers, menus, and tooltips. */
  popover: { type: "spring", stiffness: 460, damping: 32, mass: 1 } as const satisfies MotionTransition,
  /** Soft editorial spring for large surfaces. */
  gentle: { type: "spring", stiffness: 210, damping: 26, mass: 1 } as const satisfies MotionTransition,
  /** Playful spring with controlled overshoot for badges & micro-interactions. */
  bouncy: { type: "spring", stiffness: 340, damping: 18, mass: 1 } as const satisfies MotionTransition,
} as const;

/** Standard cubic-bezier and named easing presets. */
export const easings = {
  apple: [0.22, 1, 0.36, 1] as const satisfies CubicBezierTuple,
  smooth: [0.4, 0, 0.2, 1] as const satisfies CubicBezierTuple,
  snappy: [0.16, 1, 0.3, 1] as const satisfies CubicBezierTuple,
  easeOut: "easeOut" as const satisfies MotionEase,
  easeInOut: "easeInOut" as const satisfies MotionEase,
  anticipate: "anticipate" as const satisfies MotionEase,
} as const;

/** Identity type helper for authoring strongly-typed `<Motion variants={...}>` dictionaries. */
export function defineVariants<T extends MotionVariants>(variants: T): T {
  if (typeof variants !== "object" || variants === null || Array.isArray(variants)) {
    throw new StaticEvalError(
      `defineVariants expects a non-null plain object dictionary of named poses, got ${JSON.stringify(variants)}.`,
      { tag: "Motion", prop: "variants" },
    );
  }
  return variants;
}
