import { MOTION_PRIMITIVE_SPEC } from "./motion.ts";
import type { BoolInput, ListInput, NumExpr, NumInput, StrInput } from "./ops.ts";
import type {
  AllowedStyleIrProps,
  CrossAxisIrProp,
  CssStyleIrProp,
  DrakiStateStyleFor,
  DrakiStyleFor,
} from "./style/plugin.ts";
import { SVG_ALLOWED_PROPS, SVG_PRIMITIVE_SPEC } from "./svg.ts";
import {
  DRAKI_PRIMITIVE_SYMBOL,
  type DrakiChild,
  type MotionKeyframePose,
  type MotionPose,
  type MotionTransition,
  type MotionVariants,
  type PrimitiveSpec,
  type RawComponentNode,
  type RawFragment,
  type RawHNode,
} from "./types.ts";

export interface BaseStyleSugarProps<
  TAllowed extends CssStyleIrProp = CssStyleIrProp,
  TCrossAxis extends CrossAxisIrProp = "align_x",
> {
  class?: string;
  className?: string;
  /** Standard React-like inline CSS properties lowered by `@draki/core`'s built-in Attribute Transform. */
  style?: DrakiStyleFor<TAllowed, TCrossAxis>;
  /** Hover-state inline styles; static entries lower to `states.hovered`, symbolic entries to `dynamic_states.hovered`. */
  hoverStyle?: DrakiStateStyleFor<TAllowed>;
  /** Dark-mode inline styles; static entries lower to `dark.props`, symbolic entries to `dynamic_dark_styles`. */
  darkStyle?: DrakiStateStyleFor<TAllowed>;
  role?: StrInput;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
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
  fallback?: RawHNode | RawFragment | RawComponentNode;
  children?: DrakiChild;
}

const LINK_ALLOWED_PROPS = [
  "href",
  "replace",
  "back",
  "forward",
  "padding",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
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
  "wrapping",
  "truncate",
  "clip",
  "animate",
  "transition",
  "duration",
  "ease",
] as const;

export interface LinkProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof LINK_ALLOWED_PROPS>> {
  href?: string;
  replace?: boolean;
  back?: boolean;
  forward?: boolean;
}

export interface SvgProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof SVG_ALLOWED_PROPS>> {
  content: string;
}

/** Target-agnostic inline vector icon / SVG primitive. */
export const Svg = definePrimitive<SvgProps>(SVG_PRIMITIVE_SPEC);

export interface MotionProps {
  initial?: MotionPose | string;
  animate?: MotionKeyframePose | string;
  exit?: MotionPose | string;
  whileHover?: MotionPose | string;
  whileTap?: MotionPose | string;
  variants?: MotionVariants;
  when?: BoolInput;
  clip?: boolean;
  unmountOnExit?: boolean;
  skipInitialEnter?: boolean;
  layout?: boolean;
  layoutId?: string;
  transition?: MotionTransition;
  children?: DrakiChild;
}

/** Target-agnostic declarative motion wrapper primitive (inspired by Motion / Framer Motion). */
export const Motion = definePrimitive<MotionProps>(MOTION_PRIMITIVE_SPEC);

export interface ForProps<T = unknown> {
  each: ListInput<T>;
  key?: (item: T, index: NumExpr) => StrInput | NumInput;
  children: (item: T, index: number) => RawHNode | RawFragment | RawComponentNode;
}

/** Target-agnostic compile-time list rendering primitive (`<For each={state.items}>{(item) => ...}</For>`). */
export const For = definePrimitive<ForProps<any>>({
  tag: "For",
  allowedProps: new Set(["each", "key"]),
}) as <T>(props: ForProps<T>) => RawHNode;

/** Target-agnostic conditional rendering primitive. */
export const Show = definePrimitive<ShowProps>({
  tag: "Show",
  allowedProps: new Set(["when", "fallback"]),
});

/** Target-agnostic App Router navigation primitive. */
export const Link = definePrimitive<LinkProps>({
  tag: "Link",
  allowedProps: new Set(LINK_ALLOWED_PROPS),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
});
