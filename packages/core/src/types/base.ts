import type { BoolExpr, NumExpr, OptionExpr, StrExpr } from "../ops.ts";

export const DRAKI_BINDING_SYMBOL = Symbol.for("draki.binding");
export const DRAKI_PRIMITIVE_SYMBOL = Symbol.for("draki.primitive");
export const DRAKI_HNODE_SYMBOL = Symbol.for("draki.hnode");
export const DRAKI_FRAGMENT_SYMBOL = Symbol.for("draki.fragment");
export const DRAKI_COMPONENT_SYMBOL = Symbol.for("draki.component");
export const DRAKI_CONTEXT_PROVIDER_SYMBOL = Symbol.for("draki.context.provider");

export type PrimitiveTag = string;

export interface PrimitiveLowerContext {
  readonly tag: string;
  /** Active target engine identifier during compile-time lowering (e.g. `"iced"`, `"gpui"`, or `"unknown"`). */
  readonly engine: string;
  /** Resolved compile-time capability flags for the active target engine. */
  readonly capabilities: Readonly<import("../target.ts").EngineCapabilities>;
  lowerValue(rawKey: string, value: unknown): import("./ir.ts").IrValue;
  lowerEventHandler(rawKey: string, value: unknown): import("./ir.ts").IrValue;
  lowerBool(rawKey: string, value: unknown): import("./ir.ts").IrValue;
  lowerChildNode(raw: unknown): import("./ir.ts").IrNode;
}

export interface PrimitiveSpec {
  tag: string;
  /** Canonical IR props allowed on this primitive (from semantic props or CSS Attribute Transform). */
  allowedProps: ReadonlySet<string>;
  /** Optional subset of style-named IR props accepted as explicit semantic widget props on this tag. */
  semanticProps?: ReadonlySet<string>;
  /** Subset of canonical props allowed inside hover:/active:/disabled: states. */
  interactiveStyleProps?: ReadonlySet<string>;
  /** Whether direct `{state.xxx}` / `{params.x}` / `{route.pathname}` children are allowed. */
  allowStateChild?: boolean;
  /** Whether nested widget nodes are allowed as children (default: true). */
  allowWidgetChild?: boolean;
  /** Which canonical alignment prop `items-*` / `align-items` maps to on this primitive (default: "align_x"). */
  crossAxisProp?: "align_x" | "align_y";
  /**
   * Optional compile-time prop lowerer for compiler-extension primitives (e.g. external plugins).
   * Populates `props` directly and returns the set of raw prop keys consumed.
   */
  lowerProps?: (
    rawProps: Record<string, unknown>,
    props: Record<string, import("./ir.ts").IrValue>,
    ctx: PrimitiveLowerContext,
  ) => ReadonlySet<string> | void;
}

export type FontWeight =
  | "thin"
  | "extralight"
  | "light"
  | "normal"
  | "medium"
  | "semibold"
  | "bold"
  | "extrabold"
  | "black";

export type Alignment = "start" | "center" | "end";
export type FontStyle = "normal" | "italic";
export type TextWrapping = "none" | "word" | "glyph" | "word-or-glyph";
export type AnimationKind = "none" | "spin" | "pulse" | "bounce";
export type TransitionKind = "none" | "colors" | "all";
export type EasingKind = "linear" | "in" | "out" | "in-out";

export interface MotionPose {
  x?: number;
  y?: number;
  scale?: number;
  scaleX?: number;
  scaleY?: number;
  rotate?: number;
  opacity?: number;
  width?: number;
  height?: number;
}

export interface MotionKeyframePose {
  x?: number | readonly number[];
  y?: number | readonly number[];
  scale?: number | readonly number[];
  scaleX?: number | readonly number[];
  scaleY?: number | readonly number[];
  rotate?: number | readonly number[];
  opacity?: number | readonly number[];
  width?: number | readonly number[];
  height?: number | readonly number[];
}

export type MotionVariants = Record<string, MotionPose | MotionKeyframePose>;

export type CubicBezierTuple = readonly [number, number, number, number];

export type MotionEase =
  | "linear"
  | "easeIn"
  | "easeOut"
  | "easeInOut"
  | "circIn"
  | "circOut"
  | "circInOut"
  | "backIn"
  | "backOut"
  | "backInOut"
  | "anticipate"
  | "apple"
  | CubicBezierTuple
  | ((t: number) => number);

export interface MotionSpringSpec {
  stiffness: number;
  damping: number;
  mass: number;
}

export interface MotionTransition {
  type?: "tween" | "spring";
  duration?: number;
  /** Perceptual Apple/SwiftUI spring duration in seconds (used with `bounce`). */
  visualDuration?: number;
  /** Perceptual Apple/SwiftUI spring bounce in `[-0.95, 0.95]` (`0` = critically damped). */
  bounce?: number;
  delay?: number;
  ease?: MotionEase;
  times?: readonly number[];
  repeat?: number;
  repeatType?: "loop" | "reverse" | "mirror";
  stiffness?: number;
  damping?: number;
  mass?: number;
  staggerChildren?: number;
  delayChildren?: number;
  staggerDirection?: 1 | -1;
}

export interface ResolvedMotionPose {
  x: number;
  y: number;
  scale: number;
  scale_x?: number;
  scale_y?: number;
  rotate?: number;
  opacity?: number;
  width?: number;
  height?: number;
}

export interface IrMotionSpec {
  kind: "motion";
  initial: ResolvedMotionPose;
  animate: ResolvedMotionPose;
  exit?: ResolvedMotionPose;
  while_hover?: ResolvedMotionPose;
  while_tap?: ResolvedMotionPose;
  duration: number;
  delay: number;
  repeat: number;
  repeat_type: "loop" | "reverse";
  curve: number[];
  /** Present when driven by a real-time velocity-preserving physics spring solver. */
  spring?: MotionSpringSpec;
  clip?: boolean;
  unmount_on_exit?: boolean;
  skip_initial_enter?: boolean;
  layout?: boolean;
  layout_id?: string;
  keyframes?: ResolvedMotionPose[];
  orchestrator_only?: boolean;
}

export type LengthInput = "fill" | "shrink" | number | { portion: number };

export type PaddingInput =
  | number
  | [number, number]
  | { top?: number; right?: number; bottom?: number; left?: number };

export type RadiusInput =
  | number
  | {
      topLeft?: number;
      topRight?: number;
      bottomRight?: number;
      bottomLeft?: number;
    };

export interface GradientInput {
  angle?: number;
  from: string;
  via?: string;
  to: string;
}

export interface IrGradientStop {
  offset: number;
  r: number;
  g: number;
  b: number;
  a?: number;
}

export type ShadowPreset = "none" | "sm" | "default" | "md" | "lg" | "xl" | "2xl";

export type ShadowInput =
  | ShadowPreset
  | {
      color?: string;
      opacity?: number;
      offset?: [number, number];
      blur?: number;
    };

export interface InteractiveStyleProps {
  bg?: string;
  gradient?: GradientInput;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  shadow?: ShadowInput;
}

export class StaticEvalError extends Error {
  public readonly tag?: string;
  public readonly prop?: string;

  constructor(message: string, details?: { tag?: string; prop?: string }) {
    super(message);
    this.name = "StaticEvalError";
    this.tag = details?.tag;
    this.prop = details?.prop;
  }
}

export interface IrSourceLocation {
  file: string;
  line: number;
  col?: number;
}

export interface IrDebugMeta {
  uid?: number;
  id?: string;
  testId?: string;
  componentStack?: string[];
  source?: IrSourceLocation;
  className?: string;
  dataAttrs?: string[];
}

export interface RawHNode {
  [DRAKI_HNODE_SYMBOL]: true;
  tag: PrimitiveTag;
  spec: PrimitiveSpec;
  rawProps: Record<string, unknown>;
  rawChildren: unknown[];
  debug?: IrDebugMeta;
}

export interface RawFragment {
  [DRAKI_FRAGMENT_SYMBOL]: true;
  children: unknown[];
}

export interface RawComponentNode {
  [DRAKI_COMPONENT_SYMBOL]: true;
  $$typeof: typeof DRAKI_COMPONENT_SYMBOL;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  type: ((props: any) => unknown) & {
    displayName?: string;
    [DRAKI_CONTEXT_PROVIDER_SYMBOL]?: unknown;
  };
  props: Record<string, unknown>;
  name: string;
  debug?: IrDebugMeta;
}

/** Any compile-time JSX element node produced by `@draki/core`'s automatic JSX runtime. */
export type DrakiElement = RawHNode | RawFragment | RawComponentNode;

export type DrakiChild =
  | DrakiElement
  | { $$typeof?: symbol }
  | BoolExpr
  | StrExpr<any>
  | NumExpr
  | OptionExpr<any>
  | string
  | number
  | boolean
  | null
  | undefined
  | DrakiChild[];
