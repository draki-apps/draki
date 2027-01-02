import {
  Motion,
  StaticEvalError,
  type BoolInput,
  type DrakiChild,
  type MotionKeyframePose,
  type MotionPose,
  type MotionProps,
  type MotionTransition,
  type RawHNode,
} from "@draki/core";
import { jsx } from "@draki/core/jsx-runtime";
import { springs } from "./presets.ts";

export { Motion, type MotionProps };

function assertOptionalBoolean(
  val: unknown,
  tag: string,
  prop: string,
): void {
  if (val !== undefined && typeof val !== "boolean") {
    throw new StaticEvalError(
      `<${tag} ${prop}> must be a boolean, got ${JSON.stringify(val)}.`,
      { tag, prop },
    );
  }
}

export interface AnimatePresenceProps {
  /** Controls presence: animates to `animate` when true, plays `exit` and unmounts when false. */
  when: BoolInput;
  initial?: MotionPose;
  animate?: MotionKeyframePose;
  exit?: MotionPose;
  transition?: MotionTransition;
  /** Unmount/collapse completely after exit finishes (default: `true`). */
  unmountOnExit?: boolean;
  /** Start settled when initially mounted visible, while animating subsequent toggles (default: `false`). */
  skipInitialEnter?: boolean;
  clip?: boolean;
  layout?: boolean;
  layoutId?: string;
  children?: DrakiChild;
}

/**
 * Presence wrapper that keeps children mounted while playing their `exit` animation,
 * blocks pointer events during exit, and collapses/unmounts once settled.
 */
export function AnimatePresence({
  when,
  initial = { opacity: 0 },
  animate = { opacity: 1 },
  exit,
  transition = springs.smooth,
  unmountOnExit = true,
  skipInitialEnter,
  clip,
  layout,
  layoutId,
  children,
}: AnimatePresenceProps): RawHNode {
  assertOptionalBoolean(unmountOnExit, "AnimatePresence", "unmountOnExit");
  assertOptionalBoolean(skipInitialEnter, "AnimatePresence", "skipInitialEnter");
  assertOptionalBoolean(clip, "AnimatePresence", "clip");
  assertOptionalBoolean(layout, "AnimatePresence", "layout");
  return jsx(Motion, {
    when,
    initial,
    animate,
    exit: exit ?? initial,
    unmountOnExit,
    ...(skipInitialEnter !== undefined ? { skipInitialEnter } : {}),
    ...(clip !== undefined ? { clip } : {}),
    ...(layout !== undefined ? { layout } : {}),
    ...(layoutId !== undefined ? { layoutId } : {}),
    transition,
    children,
  }) as RawHNode;
}

export interface CollapsibleProps {
  /** Controls expanded (`true`) vs collapsed (`false`) state. */
  open: BoolInput;
  /** Layout axis to animate: `"x"` (sidebars/drawers) or `"y"` (accordions/toolbars). */
  axis?: "x" | "y";
  /** Expanded logical pixel size along `axis`. */
  openSize: number;
  /** Collapsed logical pixel size along `axis` (default: `0`). */
  closedSize?: number;
  /** Optional slide offset in px while collapsed (e.g. `-12` for left sidebar). */
  slideOffset?: number;
  /** Fade opacity during collapse/expand (defaults to `true` when `closedSize === 0`). */
  fade?: boolean;
  /** Unmount/collapse completely after exit finishes (defaults to `closedSize === 0`). */
  unmountOnExit?: boolean;
  /** Start settled when initially mounted open, while animating subsequent toggles (default: `true`). */
  skipInitialEnter?: boolean;
  transition?: MotionTransition;
  children?: DrakiChild;
}

/**
 * Physics-driven collapsible container animating real layout `width` or `height`
 * with overflow clipping and interruptible spring momentum (ideal for sidebars, drawers,
 * focus-mode panels, and expandable toolbars).
 */
export function Collapsible({
  open,
  axis = "x",
  openSize,
  closedSize = 0,
  slideOffset = 0,
  fade,
  unmountOnExit,
  skipInitialEnter = true,
  transition = springs.sidebar,
  children,
}: CollapsibleProps): RawHNode {
  if (axis !== "x" && axis !== "y") {
    throw new StaticEvalError(
      `<Collapsible axis> must be "x" or "y", got ${JSON.stringify(axis)}.`,
      { tag: "Collapsible", prop: "axis" },
    );
  }
  if (typeof openSize !== "number" || !Number.isFinite(openSize) || openSize < 0) {
    throw new StaticEvalError(
      `<Collapsible openSize> must be a non-negative finite number, got ${JSON.stringify(openSize)}.`,
      { tag: "Collapsible", prop: "openSize" },
    );
  }
  if (typeof closedSize !== "number" || !Number.isFinite(closedSize) || closedSize < 0) {
    throw new StaticEvalError(
      `<Collapsible closedSize> must be a non-negative finite number, got ${JSON.stringify(closedSize)}.`,
      { tag: "Collapsible", prop: "closedSize" },
    );
  }
  if (closedSize > openSize) {
    throw new StaticEvalError(
      `<Collapsible closedSize> (${closedSize}) cannot exceed <Collapsible openSize> (${openSize}).`,
      { tag: "Collapsible", prop: "closedSize" },
    );
  }
  if (typeof slideOffset !== "number" || !Number.isFinite(slideOffset)) {
    throw new StaticEvalError(
      `<Collapsible slideOffset> must be a finite number, got ${JSON.stringify(slideOffset)}.`,
      { tag: "Collapsible", prop: "slideOffset" },
    );
  }
  assertOptionalBoolean(fade, "Collapsible", "fade");
  assertOptionalBoolean(unmountOnExit, "Collapsible", "unmountOnExit");
  assertOptionalBoolean(skipInitialEnter, "Collapsible", "skipInitialEnter");

  const shouldFade = fade ?? closedSize === 0;
  const shouldUnmount = unmountOnExit ?? closedSize === 0;
  const sizeKey = axis === "x" ? "width" : "height";
  const offsetKey = axis === "x" ? "x" : "y";

  const closedPose: MotionPose = {
    [sizeKey]: closedSize,
    ...(slideOffset !== 0 ? { [offsetKey]: slideOffset } : {}),
    ...(shouldFade ? { opacity: 0 } : {}),
  };
  const openPose: MotionPose = {
    [sizeKey]: openSize,
    ...(slideOffset !== 0 ? { [offsetKey]: 0 } : {}),
    ...(shouldFade ? { opacity: 1 } : {}),
  };

  return jsx(Motion, {
    when: open,
    initial: closedPose,
    animate: openPose,
    exit: closedPose,
    clip: true,
    unmountOnExit: shouldUnmount,
    skipInitialEnter,
    transition,
    children,
  }) as RawHNode;
}

export interface MotionGroupProps {
  /** Stagger interval in seconds applied between immediate descendant `<Motion>` nodes. */
  stagger?: number;
  /** Initial delay before the first staggered child begins. */
  delayChildren?: number;
  /** Stagger direction (`1` = forward, `-1` = reverse). */
  direction?: 1 | -1;
  children?: DrakiChild;
}

/** Pure compile-time stagger orchestrator grouping sibling `<Motion>` nodes with zero runtime wrapper overhead. */
export function MotionGroup({
  stagger = 0.06,
  delayChildren = 0,
  direction = 1,
  children,
}: MotionGroupProps): RawHNode {
  if (typeof stagger !== "number" || !Number.isFinite(stagger) || stagger < 0) {
    throw new StaticEvalError(
      `<MotionGroup stagger> must be a non-negative finite number, got ${JSON.stringify(stagger)}.`,
      { tag: "MotionGroup", prop: "stagger" },
    );
  }
  if (
    typeof delayChildren !== "number" ||
    !Number.isFinite(delayChildren) ||
    delayChildren < 0
  ) {
    throw new StaticEvalError(
      `<MotionGroup delayChildren> must be a non-negative finite number, got ${JSON.stringify(delayChildren)}.`,
      { tag: "MotionGroup", prop: "delayChildren" },
    );
  }
  if (direction !== 1 && direction !== -1) {
    throw new StaticEvalError(
      `<MotionGroup direction> must be 1 or -1, got ${JSON.stringify(direction)}.`,
      { tag: "MotionGroup", prop: "direction" },
    );
  }
  return jsx(Motion, {
    transition: {
      staggerChildren: stagger,
      delayChildren,
      staggerDirection: direction,
    },
    children,
  }) as RawHNode;
}
