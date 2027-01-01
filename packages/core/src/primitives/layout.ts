import {
  INTERACTIVE_STYLE_PROPS,
  definePrimitive,
  type BaseStyleSugarProps,
} from "../primitives.ts";
import type { BoolInput, NumInput } from "../ops.ts";
import type { BoolSetter, NumberSetter, StringSetter } from "../state.ts";
import type { AllowedStyleIrProps } from "../style/plugin.ts";
import type {
  CombinedActionBinding,
  ContractActionBinding,
  LocalActionBinding,
  LocalSetterBinding,
  RouteActionBinding,
  RouterActionBinding,
  ThemeActionBinding,
} from "../types.ts";

export type EventHandler =
  | RouterActionBinding
  | ThemeActionBinding
  | RouteActionBinding
  | LocalActionBinding
  | LocalSetterBinding
  | ContractActionBinding
  | CombinedActionBinding
  | ((...args: any[]) => ContractActionBinding)
  | BoolSetter
  | NumberSetter
  | StringSetter;

const CONTAINER_ALLOWED_PROPS = [
  "window_control_area",
  "window_drag",
  "padding",
  "width",
  "height",
  "min_width",
  "min_height",
  "max_width",
  "max_height",
  "flex",
  "flex_shrink",
  "align_x",
  "align_y",
  "bg",
  "gradient",
  "color",
  "font_family",
  "border_color",
  "border_width",
  "border_left",
  "border_right",
  "border_top",
  "border_bottom",
  "radius",
  "shadow",
  "clip",
  "truncate",
  "animate",
  "transition",
  "duration",
  "ease",
] as const;

const COLUMN_ALLOWED_PROPS = [
  "window_control_area",
  "window_drag",
  "spacing",
  "padding",
  "width",
  "height",
  "min_width",
  "min_height",
  "max_width",
  "flex",
  "flex_shrink",
  "align_x",
  "font_family",
  "clip",
  "animate",
] as const;

const ROW_ALLOWED_PROPS = [
  "window_control_area",
  "window_drag",
  "spacing",
  "padding",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "align_y",
  "font_family",
  "clip",
  "wrap",
  "animate",
] as const;

const TEXT_ALLOWED_PROPS = [
  "size",
  "line_height",
  "wrapping",
  "truncate",
  "clip",
  "weight",
  "font_family",
  "font_style",
  "underline",
  "strikethrough",
  "color",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "align_x",
  "align_y",
  "animate",
  "transition",
  "duration",
  "ease",
] as const;

const BUTTON_ALLOWED_PROPS = [
  "on_press",
  "disabled",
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
  "font_family",
  "border_color",
  "border_width",
  "border_left",
  "border_right",
  "border_top",
  "border_bottom",
  "radius",
  "shadow",
  "size",
  "weight",
  "font_family",
  "font_style",
  "underline",
  "strikethrough",
  "wrapping",
  "truncate",
  "clip",
  "animate",
  "transition",
  "duration",
  "ease",
] as const;

const SCROLL_AREA_ALLOWED_PROPS = [
  "id",
  "on_scroll",
  "scroll_to_index",
  "disabled",
  "width",
  "height",
  "padding",
  "spacing",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "clip",
  "bg",
  "border_color",
  "border_width",
  "border_left",
  "border_right",
  "border_top",
  "border_bottom",
  "radius",
] as const;

const SPACER_ALLOWED_PROPS = [
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
] as const;

const DIVIDER_ALLOWED_PROPS = ["orientation", "thickness"] as const;

const STACK_ALLOWED_PROPS = [
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "clip",
] as const;

const GRID_ALLOWED_PROPS = [
  "columns",
  "fluid",
  "spacing",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
] as const;

const OPAQUE_ALLOWED_PROPS = [] as const;

export type WindowControlArea = "drag" | "close" | "max" | "min";

export interface WindowControlRegionProps {
  /** Native CSD window control hit-test region (e.g. `"drag"` for borderless titlebars). */
  windowControlArea?: WindowControlArea;
  /** Shorthand for `windowControlArea="drag"` on native CSD windows. */
  windowDrag?: boolean;
  /** HTML/Tauri-style data attribute shorthand for `windowControlArea="drag"`. */
  "data-window-drag"?: boolean | "" | "true" | "false" | "drag";
}

export interface ContainerProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof CONTAINER_ALLOWED_PROPS>, "align_x">,
    WindowControlRegionProps {}

export interface ColumnProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof COLUMN_ALLOWED_PROPS>, "align_x">,
    WindowControlRegionProps {}

export interface RowProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof ROW_ALLOWED_PROPS>, "align_y">,
    WindowControlRegionProps {}

export interface TextProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof TEXT_ALLOWED_PROPS>> {}

export interface ButtonProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof BUTTON_ALLOWED_PROPS>> {
  onClick?: EventHandler;
  onPress?: EventHandler;
  disabled?: BoolInput;
}

export const Container = definePrimitive<ContainerProps>({
  tag: "Container",
  allowedProps: new Set(CONTAINER_ALLOWED_PROPS),
  crossAxisProp: "align_x",
});

export const Column = definePrimitive<ColumnProps>({
  tag: "Column",
  allowedProps: new Set(COLUMN_ALLOWED_PROPS),
  crossAxisProp: "align_x",
});

export const Row = definePrimitive<RowProps>({
  tag: "Row",
  allowedProps: new Set(ROW_ALLOWED_PROPS),
  crossAxisProp: "align_y",
});

export const Text = definePrimitive<TextProps>({
  tag: "Text",
  allowedProps: new Set(TEXT_ALLOWED_PROPS),
  allowStateChild: true,
  allowWidgetChild: false,
});

export const Button = definePrimitive<ButtonProps>({
  tag: "Button",
  allowedProps: new Set(BUTTON_ALLOWED_PROPS),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
});

export interface ScrollAreaProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof SCROLL_AREA_ALLOWED_PROPS>> {
  id?: string;
  onScroll?: EventHandler;
  /** Declaratively scroll to child index when the value changes (without fighting manual wheel scrolling on unrelated re-renders). */
  scrollToIndex?: NumInput;
  /** Locks mouse wheel scrolling on this scroll area while preserving layout and scroll offset. */
  disabled?: BoolInput;
}

export const ScrollArea = definePrimitive<ScrollAreaProps>({
  tag: "ScrollArea",
  allowedProps: new Set(SCROLL_AREA_ALLOWED_PROPS),
  semanticProps: new Set(["padding", "spacing"]),
});

export interface SpacerProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof SPACER_ALLOWED_PROPS>> {}

export const Spacer = definePrimitive<SpacerProps>({
  tag: "Spacer",
  allowedProps: new Set(SPACER_ALLOWED_PROPS),
  allowWidgetChild: false,
});

export interface DividerProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof DIVIDER_ALLOWED_PROPS>> {
  orientation?: "horizontal" | "vertical";
  thickness?: number;
}

export const Divider = definePrimitive<DividerProps>({
  tag: "Divider",
  allowedProps: new Set(DIVIDER_ALLOWED_PROPS),
  allowWidgetChild: false,
});

export interface StackProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof STACK_ALLOWED_PROPS>> {}

export const Stack = definePrimitive<StackProps>({
  tag: "Stack",
  allowedProps: new Set(STACK_ALLOWED_PROPS),
});

export interface GridProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof GRID_ALLOWED_PROPS>> {
  /** Fixed number of columns (default: 3). Mutually exclusive with `fluid`. */
  columns?: number;
  /** Responsive max cell width in px (auto-computes column count). */
  fluid?: number;
}

export const Grid = definePrimitive<GridProps>({
  tag: "Grid",
  allowedProps: new Set(GRID_ALLOWED_PROPS),
});

export interface OpaqueProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof OPAQUE_ALLOWED_PROPS>> {}

/**
 * Hit-test barrier inside `<Stack>` overlays/modals: captures mouse presses
 * inside its bounds so events do not pass through to lower layers.
 */
export const Opaque = definePrimitive<OpaqueProps>({
  tag: "Opaque",
  allowedProps: new Set(OPAQUE_ALLOWED_PROPS),
});
