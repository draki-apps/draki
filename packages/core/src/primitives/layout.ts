import {
  INTERACTIVE_STYLE_PROPS,
  definePrimitive,
  type BaseStyleSugarProps,
} from "../primitives.ts";
import type { BoolInput } from "../ops.ts";
import type { BoolSetter, NumberSetter, StringSetter } from "../state.ts";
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

export interface ContainerProps extends BaseStyleSugarProps {}

export interface ColumnProps extends BaseStyleSugarProps {}

export interface RowProps extends BaseStyleSugarProps {}

export interface TextProps extends BaseStyleSugarProps {}

export interface ButtonProps extends BaseStyleSugarProps {
  onClick?: EventHandler;
  onPress?: EventHandler;
  disabled?: BoolInput;
}

export const Container = definePrimitive<ContainerProps>({
  tag: "Container",
  allowedProps: new Set([
    "padding",
    "width",
    "height",
    "max_width",
    "max_height",
    "align_x",
    "align_y",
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
    "clip",
    "animate",
    "transition",
    "duration",
    "ease",
  ]),
  crossAxisProp: "align_x",
});

export const Column = definePrimitive<ColumnProps>({
  tag: "Column",
  allowedProps: new Set([
    "spacing",
    "padding",
    "width",
    "height",
    "max_width",
    "align_x",
    "clip",
    "animate",
  ]),
  crossAxisProp: "align_x",
});

export const Row = definePrimitive<RowProps>({
  tag: "Row",
  allowedProps: new Set([
    "spacing",
    "padding",
    "width",
    "height",
    "align_y",
    "clip",
    "wrap",
    "animate",
  ]),
  crossAxisProp: "align_y",
});

export const Text = definePrimitive<TextProps>({
  tag: "Text",
  allowedProps: new Set([
    "size",
    "line_height",
    "wrapping",
    "weight",
    "font_family",
    "font_style",
    "underline",
    "strikethrough",
    "color",
    "width",
    "height",
    "align_x",
    "align_y",
    "animate",
    "transition",
    "duration",
    "ease",
  ]),
  allowStateChild: true,
  allowWidgetChild: false,
});

export const Button = definePrimitive<ButtonProps>({
  tag: "Button",
  allowedProps: new Set([
    "on_press",
    "disabled",
    "padding",
    "width",
    "height",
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

export interface ScrollAreaProps extends BaseStyleSugarProps {
  id?: string;
  onScroll?: EventHandler;
}

export const ScrollArea = definePrimitive<ScrollAreaProps>({
  tag: "ScrollArea",
  allowedProps: new Set([
    "id",
    "on_scroll",
    "width",
    "height",
    "bg",
    "border_color",
    "border_width",
    "border_left",
    "border_right",
    "border_top",
    "border_bottom",
    "radius",
  ]),
});

export interface SpacerProps extends BaseStyleSugarProps {}

export const Spacer = definePrimitive<SpacerProps>({
  tag: "Spacer",
  allowedProps: new Set(["width", "height"]),
  allowWidgetChild: false,
});

export interface DividerProps extends BaseStyleSugarProps {
  orientation?: "horizontal" | "vertical";
  thickness?: number;
}

export const Divider = definePrimitive<DividerProps>({
  tag: "Divider",
  allowedProps: new Set(["orientation", "thickness"]),
  allowWidgetChild: false,
});

export interface StackProps extends BaseStyleSugarProps {}

export const Stack = definePrimitive<StackProps>({
  tag: "Stack",
  allowedProps: new Set(["width", "height", "clip"]),
});

export interface GridProps extends BaseStyleSugarProps {
  /** Fixed number of columns (default: 3). Mutually exclusive with `fluid`. */
  columns?: number;
  /** Responsive max cell width in px (auto-computes column count). */
  fluid?: number;
}

export const Grid = definePrimitive<GridProps>({
  tag: "Grid",
  allowedProps: new Set(["columns", "fluid", "spacing", "width", "height"]),
});

export interface OpaqueProps extends BaseStyleSugarProps {}

/**
 * Hit-test barrier inside `<Stack>` overlays/modals: captures mouse presses
 * inside its bounds so events do not pass through to lower layers.
 */
export const Opaque = definePrimitive<OpaqueProps>({
  tag: "Opaque",
  allowedProps: new Set([]),
});
