import {
  INTERACTIVE_STYLE_PROPS,
  definePrimitive,
  type BaseStyleSugarProps,
  type EventHandler,
  type ListInput,
  type NumInput,
  type StrInput,
} from "@draki/core";

const COMMON_TUI_SURFACE_PROPS = [
  "padding",
  "width",
  "height",
  "max_width",
  "max_height",
  "spacing",
  "align_x",
  "align_y",
  "bg",
  "color",
  "border_color",
  "border_width",
  "border_left",
  "border_right",
  "border_top",
  "border_bottom",
  "radius",
  "clip",
  "opacity",
];

export type TuiBorderKind = "plain" | "rounded" | "double" | "thick" | "none";

export interface TuiBoxProps extends BaseStyleSugarProps {
  /** Optional border title displayed on the top edge of the box. */
  title?: StrInput;
  /** Ratatui border style ("plain" | "rounded" | "double" | "thick" | "none"). */
  borderType?: TuiBorderKind;
}

/** Bordered terminal container widget (`ratatui::widgets::Block`) with optional title and border style. */
export const TuiBox = definePrimitive<TuiBoxProps>({
  tag: "TuiBox",
  allowedProps: new Set([...COMMON_TUI_SURFACE_PROPS, "title", "borderType"]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
  crossAxisProp: "align_x",
});

export interface TuiListProps extends BaseStyleSugarProps {
  /** Static `string[]` literal or dynamic state/expr list of display items. */
  options?: ListInput<string>;
  /** Alternate symbolic Rust state field binding (`Vec<String>`). */
  items?: ListInput<string>;
  /** Currently selected item value (`string`) or zero-based index (`number`). */
  selected?: StrInput | NumInput;
  /** Optional bordered block title. */
  title?: StrInput;
  /** Prefix symbol rendered beside the selected item (defaults to `"▸ "`). */
  highlightSymbol?: string;
  /** Invoked when the user navigates or activates a list item. */
  onSelect?: EventHandler;
  /** Alias for `onSelect`. */
  onChange?: EventHandler;
}

/** Keyboard-navigable terminal list widget (`ratatui::widgets::List`). */
export const TuiList = definePrimitive<TuiListProps>({
  tag: "TuiList",
  allowedProps: new Set([
    ...COMMON_TUI_SURFACE_PROPS,
    "options",
    "items",
    "selected",
    "title",
    "highlightSymbol",
    "on_select",
    "on_change",
  ]),
  allowWidgetChild: false,
});

export interface TuiGaugeProps extends BaseStyleSugarProps {
  /** Numeric progress value (normalized by `[min, max]`, or `0.0..=1.0` ratio when `max` is omitted). */
  value?: NumInput;
  /** Static ratio literal in `[0, 1]`. */
  ratio?: number;
  /** Minimum value bound (default `0`). */
  min?: number;
  /** Maximum value bound (default `1` for normalized ratios, or `100` when configured). */
  max?: number;
  /** Custom centered gauge label text (defaults to percentage). */
  label?: StrInput;
  /** Optional bordered block title. */
  title?: StrInput;
}

/** Labeled terminal ratio gauge (`ratatui::widgets::Gauge`). */
export const TuiGauge = definePrimitive<TuiGaugeProps>({
  tag: "TuiGauge",
  allowedProps: new Set([
    ...COMMON_TUI_SURFACE_PROPS,
    "value",
    "ratio",
    "min",
    "max",
    "label",
    "title",
  ]),
  allowWidgetChild: false,
});

export interface TuiStatusBarProps extends BaseStyleSugarProps {
  /** Left-aligned status section. */
  left?: StrInput;
  /** Center-aligned status section. */
  center?: StrInput;
  /** Right-aligned status section. */
  right?: StrInput;
  /** Shorthand single-label status bar text. */
  label?: StrInput;
}

/** Single-row terminal status bar with left, center, and right aligned segments. */
export const TuiStatusBar = definePrimitive<TuiStatusBarProps>({
  tag: "TuiStatusBar",
  allowedProps: new Set([
    ...COMMON_TUI_SURFACE_PROPS,
    "left",
    "center",
    "right",
    "label",
    "weight",
    "font_style",
  ]),
  allowStateChild: true,
  allowWidgetChild: true,
});

export interface TuiSparklineProps extends BaseStyleSugarProps {
  /** Dynamic numeric slice/Vec state binding (`Vec<u64>` / `Vec<i32>` / `Vec<f32>`). */
  data?: ListInput<number>;
  /** Comma-separated static numeric samples (e.g. `"2,5,8,3,9"`) or dynamic state/expr binding. */
  values?: StrInput | ListInput<number>;
  /** Static stringified numeric sample list (e.g. `["2", "5", "8"]`). */
  options?: readonly string[];
  /** Optional bordered block title. */
  title?: StrInput;
  /** Optional explicit upper y-axis scale bound. */
  max?: number;
}

/** Block-character terminal sparkline (`ratatui::widgets::Sparkline`). */
export const TuiSparkline = definePrimitive<TuiSparklineProps>({
  tag: "TuiSparkline",
  allowedProps: new Set([
    ...COMMON_TUI_SURFACE_PROPS,
    "data",
    "values",
    "options",
    "title",
    "max",
  ]),
  allowWidgetChild: false,
});
