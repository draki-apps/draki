import type { FontRef } from "../fonts.ts";
import type { NumExpr, NumInput, StrInput } from "../ops.ts";

export const CSS_STYLE_IR_PROP_NAMES = [
  "bg",
  "gradient",
  "color",
  "border_color",
  "border_width",
  "border_left",
  "border_right",
  "border_top",
  "border_bottom",
  "radius",
  "shadow",
  "opacity",
  "padding",
  "width",
  "height",
  "min_width",
  "min_height",
  "max_width",
  "max_height",
  "flex",
  "flex_shrink",
  "spacing",
  "align_x",
  "align_y",
  "clip",
  "wrap",
  "cursor",
  "size",
  "line_height",
  "wrapping",
  "truncate",
  "weight",
  "font_family",
  "font_style",
  "underline",
  "strikethrough",
  "animate",
  "transition",
  "duration",
  "ease",
] as const;

/** Canonical IR style attribute keys owned by `@draki/core`'s CSS Attribute Transform. */
export type CssStyleIrProp = (typeof CSS_STYLE_IR_PROP_NAMES)[number];

export const DARK_VISUAL_PROP_NAMES = [
  "bg",
  "gradient",
  "color",
  "border_color",
  "border_width",
  "border_left",
  "border_right",
  "border_top",
  "border_bottom",
  "radius",
  "opacity",
  "shadow",
] as const;

/** Visual IR style keys permitted in static `hoverStyle` and `darkStyle` overrides. */
export type DarkVisualIrProp = (typeof DARK_VISUAL_PROP_NAMES)[number];

/** Non-layout typography IR style keys additionally permitted in `data-[...]:` state variants. */
export const DATA_TYPOGRAPHY_PROP_NAMES = [
  "weight",
  "font_style",
  "underline",
  "strikethrough",
  "size",
] as const;

export type DataTypographyIrProp = (typeof DATA_TYPOGRAPHY_PROP_NAMES)[number];

/** All IR style keys permitted inside `data-[...]:` state variants (visual + non-layout typography). */
export const DATA_VARIANT_PROP_NAMES = [
  ...DARK_VISUAL_PROP_NAMES,
  ...DATA_TYPOGRAPHY_PROP_NAMES,
] as const;

export type DataVariantIrProp = (typeof DATA_VARIANT_PROP_NAMES)[number];

/** Canonical alignment IR key targeted by CSS `align-items` on a primitive. */
export type CrossAxisIrProp = "align_x" | "align_y";

/** Layout, sizing, padding, flex, alignment, overflow, and cursor CSS properties. */
export interface DrakiLayoutStyle {
  width?: NumInput | string;
  height?: NumInput | string;
  minWidth?: NumInput | string;
  maxWidth?: NumInput | string;
  minHeight?: NumInput | string;
  maxHeight?: NumInput | string;
  padding?: NumInput | string;
  paddingTop?: number | string;
  paddingRight?: number | string;
  paddingBottom?: number | string;
  paddingLeft?: number | string;
  paddingInline?: number | string;
  paddingBlock?: number | string;
  gap?: NumInput | string;
  flex?: number | string;
  flexGrow?: number | string;
  flexShrink?: number | string;
  flexWrap?: "nowrap" | "wrap";
  alignItems?: "flex-start" | "start" | "center" | "flex-end" | "end";
  justifyContent?: "flex-start" | "start" | "center" | "flex-end" | "end";
  alignContent?: "flex-start" | "start" | "center" | "flex-end" | "end";
  overflow?: "visible" | "hidden" | "clip";
  cursor?: string;
  zIndex?: number | string;
}

/** Surface visual CSS properties (background, color, border, radius, shadow, opacity). */
export interface DrakiVisualStyle {
  backgroundColor?: StrInput;
  backgroundImage?: string;
  color?: StrInput;
  border?: string;
  borderWidth?: NumInput | string;
  borderTopWidth?: number | string;
  borderRightWidth?: number | string;
  borderBottomWidth?: number | string;
  borderLeftWidth?: number | string;
  borderColor?: StrInput;
  borderRadius?: NumInput | string;
  borderTopLeftRadius?: number | string;
  borderTopRightRadius?: number | string;
  borderBottomRightRadius?: number | string;
  borderBottomLeftRadius?: number | string;
  boxShadow?: string;
  opacity?: NumInput | string;
}

/** Typography CSS properties lowered onto text-capable primitives. */
export interface DrakiTextStyle {
  fontSize?: NumInput | string;
  lineHeight?: number | string;
  fontWeight?: number | string;
  fontFamily?: string | FontRef;
  fontStyle?: "normal" | "italic";
  textAlign?: "left" | "start" | "center" | "right" | "end";
  textDecoration?: string;
  textDecorationLine?: string;
  textOverflow?: "ellipsis" | "clip";
  whiteSpace?: "normal" | "nowrap";
  wordBreak?: "normal" | "break-all" | "break-word";
  overflowWrap?: "normal" | "break-word" | "anywhere";
}

/** CSS animation and transition properties. */
export interface DrakiMotionStyle {
  animation?: string;
  transition?: string;
  transitionProperty?: string;
  transitionDuration?: number | string;
  transitionTimingFunction?: string;
}

/** 2D transform properties lowered into `dynamic_styles` on any styled primitive. */
export interface DrakiTransformStyle {
  scale?: NumInput;
  scaleX?: NumInput;
  scaleY?: NumInput;
  rotate?: NumInput;
  translateX?: NumInput;
  translateY?: NumInput;
  transform?: StrInput;
}

/** CSS custom properties (`--*`) stored in variable buckets during style lowering. */
export interface DrakiCssVarsStyle {
  [customProp: `--${string}`]: string | number | undefined;
}

/** Full React-like inline CSS style object union supported across Draki primitives. */
export interface DrakiStyleObject
  extends DrakiLayoutStyle,
    DrakiVisualStyle,
    DrakiTextStyle,
    DrakiMotionStyle,
    DrakiTransformStyle,
    DrakiCssVarsStyle {}

interface IrPropToStyleKeyMap {
  width: "width";
  height: "height";
  min_width: "minWidth";
  min_height: "minHeight";
  max_width: "maxWidth";
  max_height: "maxHeight";
  flex: "flex" | "flexGrow";
  flex_shrink: "flexShrink";
  padding:
    | "padding"
    | "paddingTop"
    | "paddingRight"
    | "paddingBottom"
    | "paddingLeft"
    | "paddingInline"
    | "paddingBlock";
  spacing: "gap";
  wrap: "flexWrap";
  align_x: "justifyContent" | "textAlign";
  align_y: "alignContent";
  clip: "overflow";
  cursor: "cursor";
  bg: "backgroundColor";
  gradient: "backgroundImage";
  color: "color";
  border_color: "borderColor";
  border_width: "borderWidth";
  border_top: "borderTopWidth";
  border_right: "borderRightWidth";
  border_bottom: "borderBottomWidth";
  border_left: "borderLeftWidth";
  radius:
    | "borderRadius"
    | "borderTopLeftRadius"
    | "borderTopRightRadius"
    | "borderBottomRightRadius"
    | "borderBottomLeftRadius";
  shadow: "boxShadow";
  opacity: "opacity";
  size: "fontSize";
  line_height: "lineHeight";
  weight: "fontWeight";
  font_family: "fontFamily";
  font_style: "fontStyle";
  underline: "textDecoration" | "textDecorationLine";
  strikethrough: "textDecoration" | "textDecorationLine";
  wrapping: "whiteSpace" | "wordBreak" | "overflowWrap";
  truncate: "textOverflow";
  animate: "animation";
  transition: "transition" | "transitionProperty";
  duration: "transition" | "transitionDuration";
  ease: "transition" | "transitionTimingFunction";
}

/** Maps a primitive's allowed canonical IR style props to its accepted `DrakiStyleObject` keys. */
export type StyleKeysForIrProps<
  TAllowed extends CssStyleIrProp,
  TCrossAxis extends CrossAxisIrProp = "align_x",
> =
  | ([TAllowed] extends [never] ? never : IrPropToStyleKeyMap[TAllowed])
  | ([TCrossAxis] extends [TAllowed] ? "alignItems" : never)
  | (["border_width" | "border_color"] extends [TAllowed] ? "border" : never);

type DynamicOpacityStyleFor<TAllowed extends CssStyleIrProp> = "opacity" extends TAllowed
  ? {}
  : Extract<TAllowed, "bg" | "color" | "border_color"> extends never
    ? {}
    : { opacity?: NumExpr };

type DynamicOnlyStyleFor<TAllowed extends CssStyleIrProp> =
  ("min_width" extends TAllowed
    ? {}
    : "max_width" extends TAllowed
      ? { minWidth?: NumExpr }
      : {}) &
    ("min_height" extends TAllowed
      ? {}
      : "max_height" extends TAllowed
        ? { minHeight?: NumExpr }
        : {}) &
    DynamicOpacityStyleFor<TAllowed>;

/**
 * Extracts canonical `CssStyleIrProp` keys from a primitive's `allowedProps` tuple
 * so TS style types and runtime validation share a single source of truth.
 */
export type AllowedStyleIrProps<T extends readonly string[]> = Extract<T[number], CssStyleIrProp>;

/**
 * Inline `style={{ ... }}` type accepted by a primitive whose `allowedProps` contains `TAllowed`.
 */
export type DrakiStyleFor<
  TAllowed extends CssStyleIrProp = CssStyleIrProp,
  TCrossAxis extends CrossAxisIrProp = "align_x",
> = Pick<DrakiStyleObject, StyleKeysForIrProps<TAllowed, TCrossAxis>> &
  DynamicOnlyStyleFor<TAllowed> &
  DrakiTransformStyle &
  DrakiCssVarsStyle;

/**
 * Inline `hoverStyle={{ ... }}` / `darkStyle={{ ... }}` type accepted by a primitive.
 * Static overrides are limited to visual IR props (`DarkVisualIrProp`) supported by the primitive.
 */
export type DrakiStateStyleFor<TAllowed extends CssStyleIrProp = CssStyleIrProp> = Pick<
  DrakiVisualStyle,
  Extract<StyleKeysForIrProps<Extract<TAllowed, DarkVisualIrProp>, "align_x">, keyof DrakiVisualStyle>
> &
  DynamicOpacityStyleFor<TAllowed> &
  DrakiTransformStyle &
  DrakiCssVarsStyle;
