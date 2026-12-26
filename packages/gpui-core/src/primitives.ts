import {
  INTERACTIVE_STYLE_PROPS,
  definePrimitive,
  type Alignment,
  type BaseStyleSugarProps,
  type BoolInput,
  type EventHandler,
  type FontStyle,
  type FontWeight,
  type GradientInput,
  type InteractiveStyleProps,
  type LengthInput,
  type NumInput,
  type PaddingInput,
  type RadiusInput,
  type ShadowInput,
  type StrInput,
} from "@draki/core";

const COMMON_SURFACE_PROPS = [
  "padding",
  "width",
  "height",
  "max_width",
  "max_height",
  "spacing",
  "align_x",
  "align_y",
  "bg",
  "gradient",
  "color",
  "border_color",
  "border_width",
  "radius",
  "shadow",
  "clip",
  "opacity",
  "transition",
  "duration",
  "ease",
];

export interface GpuiGlassProps extends BaseStyleSugarProps {
  /** Glass surface preset ("chrome" | "sidebar" | "capsule" | "sheet" | "elevated"). */
  variant?: "chrome" | "sidebar" | "capsule" | "sheet" | "elevated";
  padding?: PaddingInput;
  width?: LengthInput;
  height?: LengthInput;
  maxWidth?: number;
  maxHeight?: number;
  spacing?: number;
  alignX?: Alignment;
  alignY?: Alignment;
  bg?: string;
  gradient?: GradientInput;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  shadow?: ShadowInput;
  clip?: boolean;
  opacity?: number;
}

/** GPUI frosted Liquid Glass surface container with translucent tint, highlight rim, and soft elevation. */
export const GpuiGlass = definePrimitive<GpuiGlassProps>({
  tag: "GpuiGlass",
  allowedProps: new Set([...COMMON_SURFACE_PROPS, "variant"]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  crossAxisProp: "align_x",
});

export interface GpuiSurfaceProps extends BaseStyleSugarProps {
  variant?: "canvas" | "elevated" | "subtle" | "bordered";
  padding?: PaddingInput;
  width?: LengthInput;
  height?: LengthInput;
  maxWidth?: number;
  maxHeight?: number;
  spacing?: number;
  alignX?: Alignment;
  alignY?: Alignment;
  bg?: string;
  gradient?: GradientInput;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  shadow?: ShadowInput;
  clip?: boolean;
  opacity?: number;
}

/** Semantic GPUI surface container for content layers (Typora canvas, inspector cards, panels). */
export const GpuiSurface = definePrimitive<GpuiSurfaceProps>({
  tag: "GpuiSurface",
  allowedProps: new Set([...COMMON_SURFACE_PROPS, "variant"]),
  crossAxisProp: "align_x",
});

export interface GpuiSidebarProps extends BaseStyleSugarProps {
  side?: "left" | "right";
  collapsed?: BoolInput;
  padding?: PaddingInput;
  width?: LengthInput;
  height?: LengthInput;
  spacing?: number;
  bg?: string;
  color?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  shadow?: ShadowInput;
  clip?: boolean;
}

/** Native GPUI sidebar panel with glass vibrancy defaults and edge border. */
export const GpuiSidebar = definePrimitive<GpuiSidebarProps>({
  tag: "GpuiSidebar",
  allowedProps: new Set([...COMMON_SURFACE_PROPS, "side", "collapsed"]),
  crossAxisProp: "align_x",
});

export interface GpuiTabBarProps extends BaseStyleSugarProps {
  id?: string;
  variant?: "pill" | "segmented" | "underline" | "outline";
  padding?: PaddingInput;
  width?: LengthInput;
  height?: LengthInput;
  spacing?: number;
  bg?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  shadow?: ShadowInput;
}

/** Native GPUI segmented / pill tab bar container. */
export const GpuiTabBar = definePrimitive<GpuiTabBarProps>({
  tag: "GpuiTabBar",
  allowedProps: new Set([...COMMON_SURFACE_PROPS, "id", "variant"]),
  crossAxisProp: "align_y",
});

export interface GpuiTabProps extends BaseStyleSugarProps {
  label?: StrInput;
  disabled?: BoolInput;
  onClick?: EventHandler;
  padding?: PaddingInput;
  width?: LengthInput;
  height?: LengthInput;
  bg?: string;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  shadow?: ShadowInput;
  size?: number;
  weight?: FontWeight;
  hover?: InteractiveStyleProps;
  active?: InteractiveStyleProps;
}

/** Interactive tab item for `<GpuiTabBar>` with `data-[active]:` and hover styling. */
export const GpuiTab = definePrimitive<GpuiTabProps>({
  tag: "GpuiTab",
  allowedProps: new Set([
    ...COMMON_SURFACE_PROPS,
    "label",
    "disabled",
    "on_press",
    "size",
    "weight",
    "font_family",
    "font_style",
  ]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
});

export interface GpuiResizableProps extends BaseStyleSugarProps {
  id?: string;
  axis?: "horizontal" | "vertical";
  ratio?: number;
  spacing?: number;
  width?: LengthInput;
  height?: LengthInput;
}

/** Native `gpui_component::h_resizable` / `v_resizable` split panel group. */
export const GpuiResizable = definePrimitive<GpuiResizableProps>({
  tag: "GpuiResizable",
  allowedProps: new Set(["id", "axis", "ratio", "spacing", "width", "height"]),
});

export interface GpuiInputProps extends BaseStyleSugarProps {
  id?: string;
  placeholder?: StrInput;
  value: StrInput;
  onChange?: EventHandler;
  onInput?: EventHandler;
  onSubmit?: EventHandler;
  secure?: BoolInput;
  disabled?: BoolInput;
  appearance?: boolean;
  bordered?: boolean;
  cleanable?: boolean;
  padding?: PaddingInput;
  width?: LengthInput;
  height?: LengthInput;
  size?: number;
  bg?: string;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  fontFamily?: string;
  fontStyle?: FontStyle;
  weight?: FontWeight;
}

/** Native `gpui_component::input::Input` single-line text field. */
export const GpuiInput = definePrimitive<GpuiInputProps>({
  tag: "GpuiInput",
  allowedProps: new Set([
    "id",
    "placeholder",
    "value",
    "on_change",
    "on_submit",
    "secure",
    "disabled",
    "appearance",
    "bordered",
    "cleanable",
    "padding",
    "width",
    "height",
    "size",
    "bg",
    "color",
    "border_color",
    "border_width",
    "radius",
    "font_family",
    "font_style",
    "weight",
  ]),
  allowWidgetChild: false,
});

export interface GpuiButtonProps extends BaseStyleSugarProps {
  id?: string;
  variant?: "primary" | "secondary" | "ghost" | "danger" | "glass" | "subtle";
  label?: StrInput;
  onClick?: EventHandler;
  onPress?: EventHandler;
  disabled?: BoolInput;
  compact?: boolean;
  outline?: boolean;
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
  fontFamily?: string;
  fontStyle?: FontStyle;
  hover?: InteractiveStyleProps;
  active?: InteractiveStyleProps;
  disabledStyle?: InteractiveStyleProps;
}

/** GPUI-native interactive button backed by `gpui_component::button::Button` or custom glass div. */
export const GpuiButton = definePrimitive<GpuiButtonProps>({
  tag: "GpuiButton",
  allowedProps: new Set([
    ...COMMON_SURFACE_PROPS,
    "id",
    "variant",
    "label",
    "on_press",
    "disabled",
    "compact",
    "outline",
    "size",
    "weight",
    "font_family",
    "font_style",
  ]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
});

export interface GpuiBadgeProps extends BaseStyleSugarProps {
  variant?: "default" | "glass" | "accent" | "success" | "warning" | "destructive" | "outline";
  count?: NumInput;
  dot?: boolean;
  padding?: PaddingInput;
  bg?: string;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  size?: number;
  weight?: FontWeight;
}

/** Compact pill badge for status indicators, tags, and counters in GPUI. */
export const GpuiBadge = definePrimitive<GpuiBadgeProps>({
  tag: "GpuiBadge",
  allowedProps: new Set([
    ...COMMON_SURFACE_PROPS,
    "variant",
    "count",
    "dot",
    "size",
    "weight",
    "font_family",
    "font_style",
  ]),
  allowStateChild: true,
});

export interface GpuiSwitchProps extends BaseStyleSugarProps {
  id?: string;
  label?: StrInput;
  checked: BoolInput;
  onToggle?: EventHandler;
  disabled?: BoolInput;
  bg?: string;
  color?: string;
  width?: LengthInput;
}

/** Native `gpui_component::switch::Switch` toggle control. */
export const GpuiSwitch = definePrimitive<GpuiSwitchProps>({
  tag: "GpuiSwitch",
  allowedProps: new Set([
    "id",
    "label",
    "checked",
    "on_toggle",
    "disabled",
    "bg",
    "color",
    "width",
  ]),
  allowWidgetChild: false,
});

export interface GpuiMarkdownProps extends BaseStyleSugarProps {
  id?: string;
  /** Static Markdown string OR dynamic Rust `state.*` / `expr` string binding! */
  source?: StrInput;
  /** Optional `useMarkdown()` state binding. */
  items?: unknown;
  selectable?: boolean;
  size?: number;
  textSize?: number;
  padding?: PaddingInput;
  width?: LengthInput;
  height?: LengthInput;
  maxWidth?: number;
  bg?: string;
  color?: string;
  textColor?: string;
}

/** Native `gpui_component::text::TextView::markdown` rich Markdown viewer. */
export const GpuiMarkdown = definePrimitive<GpuiMarkdownProps>({
  tag: "GpuiMarkdown",
  allowedProps: new Set([
    "id",
    "source",
    "items",
    "selectable",
    "size",
    "padding",
    "width",
    "height",
    "max_width",
    "bg",
    "color",
  ]),
  allowWidgetChild: false,
});
