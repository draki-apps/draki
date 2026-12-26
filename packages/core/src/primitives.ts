import { type FontRef } from "./fonts.ts";
import { MOTION_PRIMITIVE_SPEC } from "./motion.ts";
import type { BoolInput, ListInput, NumInput, StrInput } from "./ops.ts";
import { SVG_PRIMITIVE_SPEC } from "./svg.ts";
import {
  DRAKI_PRIMITIVE_SYMBOL,
  type AnimationKind,
  type EasingKind,
  type FontStyle,
  type FontWeight,
  type GradientInput,
  type InteractiveStyleProps,
  type LengthInput,
  type MotionKeyframePose,
  type MotionPose,
  type MotionTransition,
  type PaddingInput,
  type PrimitiveSpec,
  type RadiusInput,
  type RawFragment,
  type RawHNode,
  type ShadowInput,
  type TransitionKind,
  type DrakiChild,
} from "./types.ts";

export interface BaseStyleSugarProps {
  class?: string;
  className?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

export const INTERACTIVE_STYLE_PROPS: ReadonlySet<string> = new Set([
  "bg",
  "gradient",
  "color",
  "border_color",
  "border_width",
  "radius",
  "shadow",
]);

export function definePrimitive<TProps>(spec: PrimitiveSpec) {
  const component = ((_props: TProps): RawHNode => {
    throw new Error(
      `Primitive <${spec.tag}> should be constructed via the @draki/core JSX runtime.`,
    );
  }) as ((props: TProps) => RawHNode) & { [DRAKI_PRIMITIVE_SYMBOL]: PrimitiveSpec };
  component[DRAKI_PRIMITIVE_SYMBOL] = spec;
  return component;
}

export interface ShowProps {
  when: BoolInput;
  fallback?: RawHNode | RawFragment;
  children?: DrakiChild;
}

export interface LinkProps extends BaseStyleSugarProps {
  href?: string;
  replace?: boolean;
  back?: boolean;
  forward?: boolean;
  padding?: PaddingInput;
  width?: LengthInput;
  height?: LengthInput;
  bg?: string;
  gradient?: GradientInput;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  shadow?: ShadowInput;
  size?: number;
  weight?: FontWeight;
  font?: FontRef | string;
  fontFamily?: FontRef | string;
  fontStyle?: FontStyle;
  clip?: boolean;
  animate?: AnimationKind;
  transition?: TransitionKind;
  duration?: number;
  ease?: EasingKind;
  hover?: InteractiveStyleProps;
  active?: InteractiveStyleProps;
  disabledStyle?: InteractiveStyleProps;
}

export interface SvgProps extends BaseStyleSugarProps {
  content: string;
  width?: LengthInput;
  height?: LengthInput;
  color?: string;
  textColor?: string;
  opacity?: number;
  animate?: AnimationKind;
  transition?: TransitionKind;
  duration?: number;
  ease?: EasingKind;
}

/** Target-agnostic inline vector icon / SVG primitive. */
export const Svg = definePrimitive<SvgProps>(SVG_PRIMITIVE_SPEC);

export interface MotionProps {
  initial?: MotionPose;
  animate?: MotionKeyframePose;
  whileHover?: MotionPose;
  whileTap?: MotionPose;
  when?: BoolInput;
  transition?: MotionTransition;
  children?: DrakiChild;
}

/** Target-agnostic declarative motion wrapper primitive (inspired by Motion / Framer Motion). */
export const Motion = definePrimitive<MotionProps>(MOTION_PRIMITIVE_SPEC);

export interface ForProps<T = unknown> {
  each: ListInput<T>;
  children: (item: T, index: number) => RawHNode | RawFragment;
}

/** Target-agnostic compile-time list rendering primitive (`<For each={state.items}>{(item) => ...}</For>`). */
export const For = definePrimitive<ForProps<any>>({
  tag: "For",
  allowedProps: new Set(["each"]),
}) as <T>(props: ForProps<T>) => RawHNode;

/** Target-agnostic conditional rendering primitive. */
export const Show = definePrimitive<ShowProps>({
  tag: "Show",
  allowedProps: new Set(["when", "fallback"]),
});

/** Target-agnostic App Router navigation primitive. */
export const Link = definePrimitive<LinkProps>({
  tag: "Link",
  allowedProps: new Set([
    "href",
    "replace",
    "back",
    "forward",
    "padding",
    "width",
    "height",
    "bg",
    "gradient",
    "color",
    "border_color",
    "border_width",
    "radius",
    "shadow",
    "size",
    "weight",
    "font_family",
    "font_style",
    "clip",
    "animate",
    "transition",
    "duration",
    "ease",
  ]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
});
