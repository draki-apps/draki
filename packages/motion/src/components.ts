import {
  Motion as CoreMotion,
  Show,
  StaticEvalError,
  createContext,
  useContext,
  type BoolInput,
  type DrakiChild,
  type DrakiElement,
  type MotionKeyframePose,
  type MotionPose,
  type MotionProps as CoreMotionProps,
  type MotionTransition,
  type MotionVariants,
  type RawHNode,
} from "@draki/core";
import { jsx } from "@draki/core/jsx-runtime";
import { springs } from "./presets.ts";

const BINDING_SYMBOL = Symbol.for("draki.binding");

/**
 * Controls reduced-motion lowering across `<MotionConfig>`, `<Motion>`,
 * `<AnimatePresence>`, `<Collapsible>`, and `<MotionGroup>`:
 * - `false` / `"never"`: full physics & spatial transforms enabled.
 * - `true` / `"always"`: spatial transforms (`x`, `y`, `scale*`, `rotate`, FLIP `layout`, stagger) stripped and settled instantaneously while preserving opacity & layout sizing.
 * - symbolic `BoolExpr` (e.g. `useUiState(false)`): lowers to a reactive dual-engine `<Show>` branch switching between reduced and full motion at runtime.
 */
export type ReducedMotionInput = BoolInput | "always" | "never";

const REDUCED_MOTION_SETTLE_TRANSITION: MotionTransition = Object.freeze({
  type: "tween",
  duration: 0.001,
  ease: "linear",
  delay: 0,
  repeat: 0,
});

interface MotionConfigContextValue {
  readonly reducedMotion: BoolInput;
  readonly transition?: MotionTransition;
}

const MotionConfigContext = createContext<MotionConfigContextValue>(
  Object.freeze({ reducedMotion: false }),
);

const SPATIAL_TRANSFORM_KEYS = new Set([
  "x",
  "y",
  "scale",
  "scaleX",
  "scaleY",
  "rotate",
]);

function isSymbolicBinding(val: unknown): boolean {
  return (
    (typeof val === "object" || typeof val === "function") &&
    val !== null &&
    BINDING_SYMBOL in (val as object)
  );
}

function assertRequiredBoolInput(
  val: unknown,
  tag: string,
  prop: string,
): asserts val is BoolInput {
  if (typeof val === "boolean" || isSymbolicBinding(val)) {
    return;
  }
  throw new StaticEvalError(
    `<${tag} ${prop}={...}> requires a boolean or symbolic BoolExpr, got ${JSON.stringify(val)}.`,
    { tag, prop },
  );
}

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

function assertOptionalLayoutId(
  val: unknown,
  tag: string,
): void {
  if (val !== undefined && (typeof val !== "string" || val.trim().length === 0)) {
    throw new StaticEvalError(
      `<${tag} layoutId={...}> must be a non-empty string.`,
      { tag, prop: "layoutId" },
    );
  }
}

function normalizeReducedMotionOption(
  raw: ReducedMotionInput | undefined,
  tag: string,
): BoolInput | undefined {
  if (raw === undefined) return undefined;
  if (raw === "always") return true;
  if (raw === "never") return false;
  if (typeof raw === "boolean" || isSymbolicBinding(raw)) {
    return raw;
  }
  throw new StaticEvalError(
    `<${tag} reducedMotion={...}> must be a boolean, "always", "never", or symbolic BoolExpr.`,
    { tag, prop: "reducedMotion" },
  );
}

function readMotionConfig(): MotionConfigContextValue {
  return useContext(MotionConfigContext);
}

function resolveEffectiveReducedMotion(
  ownProp: ReducedMotionInput | undefined,
  tag: string,
): BoolInput {
  const normalizedOwn = normalizeReducedMotionOption(ownProp, tag);
  if (normalizedOwn !== undefined) {
    return normalizedOwn;
  }
  return readMotionConfig().reducedMotion;
}

function stripSpatialTransformsFromPose(
  pose: MotionPose | MotionKeyframePose | undefined,
): MotionPose | undefined {
  if (pose === undefined) return undefined;
  if (typeof pose !== "object" || pose === null || Array.isArray(pose)) {
    // Preserve invalid values untouched so CoreMotion throws the canonical StaticEvalError.
    return pose as MotionPose;
  }
  const clean: Record<string, unknown> = {};
  for (const [key, val] of Object.entries(pose as Record<string, unknown>)) {
    if (SPATIAL_TRANSFORM_KEYS.has(key) || val === undefined) {
      continue;
    }
    if (Array.isArray(val)) {
      if (val.length > 0) {
        clean[key] = val[val.length - 1];
      }
    } else {
      clean[key] = val;
    }
  }
  return clean as MotionPose;
}

function stripSpatialTransformsFromVariants(
  variants: MotionVariants | undefined,
): MotionVariants | undefined {
  if (!variants || typeof variants !== "object" || Array.isArray(variants)) {
    return variants;
  }
  const out: Record<string, MotionPose> = {};
  for (const [name, pose] of Object.entries(variants)) {
    out[name] = stripSpatialTransformsFromPose(pose) ?? {};
  }
  return out;
}

function wrapWithReducedMotionContext(
  reducedValue: boolean,
  inheritedTransition: MotionTransition | undefined,
  node: DrakiChild,
): DrakiElement {
  return jsx(MotionConfigContext.Provider, {
    value: {
      reducedMotion: reducedValue,
      ...(inheritedTransition ? { transition: inheritedTransition } : {}),
    },
    children: node,
  }) as DrakiElement;
}

export interface MotionConfigProps {
  /** Ambient reduced-motion policy propagated to all descendant `@draki/motion` primitives. */
  reducedMotion?: ReducedMotionInput;
  /** Default transition inherited by descendant `<Motion>` nodes that omit `transition`. */
  transition?: MotionTransition;
  children?: DrakiChild;
}

/**
 * Context provider propagating `reducedMotion` and default `transition` policies
 * down to descendant `<Motion>`, `<AnimatePresence>`, `<Collapsible>`, and `<MotionGroup>` trees.
 */
export function MotionConfig({
  reducedMotion,
  transition,
  children,
}: MotionConfigProps): DrakiElement {
  const parent = readMotionConfig();
  const normalizedReduced =
    normalizeReducedMotionOption(reducedMotion, "MotionConfig") ?? parent.reducedMotion;
  if (
    transition !== undefined &&
    (typeof transition !== "object" || transition === null || Array.isArray(transition))
  ) {
    throw new StaticEvalError(
      `<MotionConfig transition={...}> must be a transition object.`,
      { tag: "MotionConfig", prop: "transition" },
    );
  }
  const resolvedTransition = transition ?? parent.transition;

  return jsx(MotionConfigContext.Provider, {
    value: {
      reducedMotion: normalizedReduced,
      ...(resolvedTransition !== undefined ? { transition: resolvedTransition } : {}),
    },
    children,
  }) as DrakiElement;
}

export interface MotionProps extends CoreMotionProps {
  /** Optional reduced-motion override (`boolean` | `"always"` | `"never"` | `BoolExpr`). */
  reducedMotion?: ReducedMotionInput;
}

function buildCoreMotionNode(
  props: Omit<MotionProps, "reducedMotion">,
  isReduced: boolean,
  fallbackTransition: MotionTransition | undefined,
): RawHNode {
  if (!isReduced) {
    const resolvedTransition = props.transition ?? fallbackTransition;
    return jsx(CoreMotion, {
      ...props,
      ...(resolvedTransition !== undefined ? { transition: resolvedTransition } : {}),
    }) as RawHNode;
  }

  const reducedVariants = stripSpatialTransformsFromVariants(props.variants);
  const reducedInitial =
    typeof props.initial === "string"
      ? props.initial
      : stripSpatialTransformsFromPose(props.initial);
  const reducedAnimate =
    typeof props.animate === "string"
      ? props.animate
      : stripSpatialTransformsFromPose(props.animate);
  const reducedExit =
    typeof props.exit === "string"
      ? props.exit
      : stripSpatialTransformsFromPose(props.exit);

  return jsx(CoreMotion, {
    ...(reducedVariants !== undefined ? { variants: reducedVariants } : {}),
    ...(reducedInitial !== undefined ? { initial: reducedInitial } : {}),
    ...(reducedAnimate !== undefined ? { animate: reducedAnimate } : {}),
    ...(reducedExit !== undefined ? { exit: reducedExit } : {}),
    ...(props.when !== undefined ? { when: props.when } : {}),
    ...(props.clip !== undefined ? { clip: props.clip } : {}),
    ...(props.unmountOnExit !== undefined ? { unmountOnExit: props.unmountOnExit } : {}),
    ...(props.skipInitialEnter !== undefined ? { skipInitialEnter: props.skipInitialEnter } : {}),
    ...(props.layoutId !== undefined ? { layoutId: props.layoutId } : {}),
    layout: false,
    transition: REDUCED_MOTION_SETTLE_TRANSITION,
    children: props.children,
  }) as RawHNode;
}

/**
 * Declarative spring, tween, keyframe, and FLIP `<Motion>` primitive with automatic
 * `<MotionConfig>` and `reducedMotion` propagation across GPUI and Iced.
 */
export function Motion({
  reducedMotion,
  ...coreProps
}: MotionProps): DrakiElement {
  const ctx = readMotionConfig();
  const effectiveReduced = resolveEffectiveReducedMotion(reducedMotion, "Motion");

  if (typeof effectiveReduced === "boolean") {
    return buildCoreMotionNode(coreProps, effectiveReduced, ctx.transition);
  }

  const reducedNode = wrapWithReducedMotionContext(
    true,
    ctx.transition,
    buildCoreMotionNode(coreProps, true, ctx.transition),
  );
  const normalNode = wrapWithReducedMotionContext(
    false,
    ctx.transition,
    buildCoreMotionNode(coreProps, false, ctx.transition),
  );
  return jsx(Show, {
    when: effectiveReduced,
    fallback: normalNode,
    children: reducedNode,
  }) as DrakiElement;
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
  reducedMotion?: ReducedMotionInput;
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
  transition,
  unmountOnExit = true,
  skipInitialEnter,
  clip,
  layout,
  layoutId,
  reducedMotion,
  children,
}: AnimatePresenceProps): DrakiElement {
  assertRequiredBoolInput(when, "AnimatePresence", "when");
  assertOptionalBoolean(unmountOnExit, "AnimatePresence", "unmountOnExit");
  assertOptionalBoolean(skipInitialEnter, "AnimatePresence", "skipInitialEnter");
  assertOptionalBoolean(clip, "AnimatePresence", "clip");
  assertOptionalBoolean(layout, "AnimatePresence", "layout");
  assertOptionalLayoutId(layoutId, "AnimatePresence");

  const ctx = readMotionConfig();
  const resolvedTransition = transition ?? ctx.transition ?? springs.smooth;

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
    ...(reducedMotion !== undefined ? { reducedMotion } : {}),
    transition: resolvedTransition,
    children,
  }) as DrakiElement;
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
  /** Fade opacity during collapse/expand (defaults to `true` when `closedSize === 0` and `openSize > 0`). */
  fade?: boolean;
  /** Unmount/collapse completely after exit finishes (defaults to `closedSize === 0`). */
  unmountOnExit?: boolean;
  /** Start settled when initially mounted open, while animating subsequent toggles (default: `true`). */
  skipInitialEnter?: boolean;
  transition?: MotionTransition;
  reducedMotion?: ReducedMotionInput;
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
  transition,
  reducedMotion,
  children,
}: CollapsibleProps): DrakiElement {
  assertRequiredBoolInput(open, "Collapsible", "open");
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

  const ctx = readMotionConfig();
  const shouldFade = fade ?? (closedSize === 0 && openSize > 0);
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
  const resolvedTransition = transition ?? ctx.transition ?? springs.sidebar;

  return jsx(Motion, {
    when: open,
    initial: closedPose,
    animate: openPose,
    exit: closedPose,
    clip: true,
    unmountOnExit: shouldUnmount,
    skipInitialEnter,
    ...(reducedMotion !== undefined ? { reducedMotion } : {}),
    transition: resolvedTransition,
    children,
  }) as DrakiElement;
}

export interface MotionGroupProps {
  /** Stagger interval in seconds applied between immediate descendant `<Motion>` nodes. */
  stagger?: number;
  /** Initial delay before the first staggered child begins. */
  delayChildren?: number;
  /** Stagger direction (`1` = forward, `-1` = reverse). */
  direction?: 1 | -1;
  reducedMotion?: ReducedMotionInput;
  children?: DrakiChild;
}

/** Pure compile-time stagger orchestrator grouping sibling `<Motion>` nodes with zero runtime wrapper overhead. */
export function MotionGroup({
  stagger = 0.06,
  delayChildren = 0,
  direction = 1,
  reducedMotion,
  children,
}: MotionGroupProps): DrakiElement {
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

  const ctx = readMotionConfig();
  const effectiveReduced = resolveEffectiveReducedMotion(reducedMotion, "MotionGroup");

  const buildOrchestrator = (isReduced: boolean): RawHNode =>
    jsx(CoreMotion, {
      transition: {
        staggerChildren: isReduced ? 0 : stagger,
        delayChildren: isReduced ? 0 : delayChildren,
        staggerDirection: direction,
      },
      children,
    }) as RawHNode;

  if (typeof effectiveReduced === "boolean") {
    if (!effectiveReduced && reducedMotion === undefined) {
      return buildOrchestrator(false);
    }
    return wrapWithReducedMotionContext(
      effectiveReduced,
      ctx.transition,
      buildOrchestrator(effectiveReduced),
    );
  }

  return jsx(Show, {
    when: effectiveReduced,
    fallback: wrapWithReducedMotionContext(false, ctx.transition, buildOrchestrator(false)),
    children: wrapWithReducedMotionContext(true, ctx.transition, buildOrchestrator(true)),
  }) as DrakiElement;
}
