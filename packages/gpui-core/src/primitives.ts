import {
  INTERACTIVE_STYLE_PROPS,
  definePrimitive,
  type AllowedStyleIrProps,
  type BaseStyleSugarProps,
  type BoolInput,
  type EventHandler,
  type NumInput,
  type StrInput,
} from "@draki/core";

const COMMON_SURFACE_PROPS = [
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
  "bg",
  "gradient",
  "color",
  "border_color",
  "border_width",
  "radius",
  "shadow",
  "clip",
  "truncate",
  "opacity",
  "transition",
  "duration",
  "ease",
] as const;

type GpuiSurfaceStyleIrProp = AllowedStyleIrProps<typeof COMMON_SURFACE_PROPS>;

export interface GpuiGlassProps extends BaseStyleSugarProps<GpuiSurfaceStyleIrProp, "align_x"> {
  /** Glass surface preset ("chrome" | "sidebar" | "capsule" | "sheet" | "elevated"). */
  variant?: "chrome" | "sidebar" | "capsule" | "sheet" | "elevated";
}

/** GPUI frosted Liquid Glass surface container with translucent tint, highlight rim, and soft elevation. */
export const GpuiGlass = definePrimitive<GpuiGlassProps>({
  tag: "GpuiGlass",
  allowedProps: new Set([...COMMON_SURFACE_PROPS, "variant"]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  crossAxisProp: "align_x",
});

export interface GpuiSurfaceProps extends BaseStyleSugarProps<GpuiSurfaceStyleIrProp, "align_x"> {
  variant?: "canvas" | "elevated" | "subtle" | "bordered";
}

/** Semantic GPUI surface container for content layers (Typora canvas, inspector cards, panels). */
export const GpuiSurface = definePrimitive<GpuiSurfaceProps>({
  tag: "GpuiSurface",
  allowedProps: new Set([...COMMON_SURFACE_PROPS, "variant"]),
  crossAxisProp: "align_x",
});

export interface GpuiSidebarProps extends BaseStyleSugarProps<GpuiSurfaceStyleIrProp, "align_x"> {
  side?: "left" | "right";
  collapsed?: BoolInput;
}

/** Native GPUI sidebar panel with glass vibrancy defaults and edge border. */
export const GpuiSidebar = definePrimitive<GpuiSidebarProps>({
  tag: "GpuiSidebar",
  allowedProps: new Set([...COMMON_SURFACE_PROPS, "side", "collapsed"]),
  crossAxisProp: "align_x",
});

export interface GpuiTabBarProps extends BaseStyleSugarProps<GpuiSurfaceStyleIrProp, "align_y"> {
  id?: string;
  variant?: "pill" | "segmented" | "underline" | "outline";
}

/** Native GPUI segmented / pill tab bar container. */
export const GpuiTabBar = definePrimitive<GpuiTabBarProps>({
  tag: "GpuiTabBar",
  allowedProps: new Set([...COMMON_SURFACE_PROPS, "id", "variant"]),
  crossAxisProp: "align_y",
});

const GPUI_TAB_ALLOWED_PROPS = [
  ...COMMON_SURFACE_PROPS,
  "label",
  "disabled",
  "on_press",
  "size",
  "weight",
  "font_family",
  "font_style",
  "underline",
  "strikethrough",
  "wrapping",
] as const;

export interface GpuiTabProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof GPUI_TAB_ALLOWED_PROPS>> {
  label?: StrInput;
  disabled?: BoolInput;
  onClick?: EventHandler;
}

/** Interactive tab item for `<GpuiTabBar>` with `data-[active]:` and hover styling. */
export const GpuiTab = definePrimitive<GpuiTabProps>({
  tag: "GpuiTab",
  allowedProps: new Set(GPUI_TAB_ALLOWED_PROPS),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
});

const GPUI_RESIZABLE_ALLOWED_PROPS = [
  "id",
  "axis",
  "ratio",
  "spacing",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
] as const;

export interface GpuiResizableProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof GPUI_RESIZABLE_ALLOWED_PROPS>> {
  id?: string;
  axis?: "horizontal" | "vertical";
  ratio?: number;
  spacing?: number;
}

/** Native `gpui_component::h_resizable` / `v_resizable` split panel group. */
export const GpuiResizable = definePrimitive<GpuiResizableProps>({
  tag: "GpuiResizable",
  allowedProps: new Set(GPUI_RESIZABLE_ALLOWED_PROPS),
  semanticProps: new Set(["spacing"]),
});

const GPUI_INPUT_ALLOWED_PROPS = [
  "id",
  "placeholder",
  "value",
  "on_change",
  "on_submit",
  "on_focus",
  "on_blur",
  "secure",
  "disabled",
  "appearance",
  "bordered",
  "cleanable",
  "padding",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "size",
  "bg",
  "color",
  "border_color",
  "border_width",
  "radius",
  "font_family",
  "font_style",
  "weight",
] as const;

export interface GpuiInputProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof GPUI_INPUT_ALLOWED_PROPS>> {
  id?: string;
  placeholder?: StrInput;
  value: StrInput;
  onChange?: EventHandler;
  onInput?: EventHandler;
  onSubmit?: EventHandler;
  onFocus?: EventHandler;
  onBlur?: EventHandler;
  secure?: BoolInput;
  disabled?: BoolInput;
  appearance?: boolean;
  bordered?: boolean;
  cleanable?: boolean;
}

/** Native `gpui_component::input::Input` single-line text field. */
export const GpuiInput = definePrimitive<GpuiInputProps>({
  tag: "GpuiInput",
  allowedProps: new Set(GPUI_INPUT_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const GPUI_BUTTON_ALLOWED_PROPS = [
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
  "underline",
  "strikethrough",
  "wrapping",
] as const;

export interface GpuiButtonProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof GPUI_BUTTON_ALLOWED_PROPS>> {
  id?: string;
  variant?: "primary" | "secondary" | "ghost" | "danger" | "glass" | "subtle";
  label?: StrInput;
  onClick?: EventHandler;
  onPress?: EventHandler;
  disabled?: BoolInput;
  compact?: boolean;
  outline?: boolean;
}

/** GPUI-native interactive button backed by `gpui_component::button::Button` or custom glass div. */
export const GpuiButton = definePrimitive<GpuiButtonProps>({
  tag: "GpuiButton",
  allowedProps: new Set(GPUI_BUTTON_ALLOWED_PROPS),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
});

const GPUI_BADGE_ALLOWED_PROPS = [
  ...COMMON_SURFACE_PROPS,
  "variant",
  "count",
  "dot",
  "size",
  "weight",
  "font_family",
  "font_style",
  "wrapping",
] as const;

export interface GpuiBadgeProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof GPUI_BADGE_ALLOWED_PROPS>> {
  variant?: "default" | "glass" | "accent" | "success" | "warning" | "destructive" | "outline";
  count?: NumInput;
  dot?: boolean;
}

/** Compact pill badge for status indicators, tags, and counters in GPUI. */
export const GpuiBadge = definePrimitive<GpuiBadgeProps>({
  tag: "GpuiBadge",
  allowedProps: new Set(GPUI_BADGE_ALLOWED_PROPS),
  allowStateChild: true,
});

const GPUI_SWITCH_ALLOWED_PROPS = [
  "id",
  "label",
  "checked",
  "on_toggle",
  "disabled",
  "bg",
  "color",
  "width",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
] as const;

export interface GpuiSwitchProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof GPUI_SWITCH_ALLOWED_PROPS>> {
  id?: string;
  label?: StrInput;
  checked: BoolInput;
  onToggle?: EventHandler;
  disabled?: BoolInput;
}

/** Native `gpui_component::switch::Switch` toggle control. */
export const GpuiSwitch = definePrimitive<GpuiSwitchProps>({
  tag: "GpuiSwitch",
  allowedProps: new Set(GPUI_SWITCH_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const GPUI_MARKDOWN_ALLOWED_PROPS = [
  "id",
  "source",
  "items",
  "selectable",
  "on_link_click",
  "size",
  "padding",
  "width",
  "height",
  "min_width",
  "min_height",
  "max_width",
  "flex",
  "flex_shrink",
  "bg",
  "color",
] as const;

export interface GpuiMarkdownProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof GPUI_MARKDOWN_ALLOWED_PROPS>> {
  id?: string;
  /** Static Markdown string OR dynamic Rust `state.*` / `expr` string binding! */
  source?: StrInput;
  /** Optional `useMarkdown()` state binding. */
  items?: unknown;
  selectable?: boolean;
  /** Optional handler receiving clicked link URI (`String`). */
  onLinkClick?: EventHandler;
}

/** Native `gpui_component::text::TextView::markdown` rich Markdown viewer. */
export const GpuiMarkdown = definePrimitive<GpuiMarkdownProps>({
  tag: "GpuiMarkdown",
  allowedProps: new Set(GPUI_MARKDOWN_ALLOWED_PROPS),
  allowWidgetChild: false,
});
