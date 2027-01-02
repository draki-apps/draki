import {
  definePrimitive,
  type AllowedStyleIrProps,
  type BaseStyleSugarProps,
  type BoolInput,
  type EventHandler,
  type NumInput,
} from "@draki/core";

const PIN_ALLOWED_PROPS = [
  "x",
  "y",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
] as const;

export interface PinProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof PIN_ALLOWED_PROPS>> {
  x?: number;
  y?: number;
}

/** Iced-specific `iced::widget::pin`: positions a child at explicit `(x, y)` coordinates. */
export const Pin = definePrimitive<PinProps>({
  tag: "Pin",
  allowedProps: new Set(PIN_ALLOWED_PROPS),
});

const FLOAT_ALLOWED_PROPS = ["scale", "translate_x", "translate_y"] as const;

export interface FloatProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof FLOAT_ALLOWED_PROPS>> {
  scale?: number;
  translateX?: number;
  translateY?: number;
}

/** Iced-specific `iced::widget::float`: renders content in a floating layer with optional scale/translation. */
export const Float = definePrimitive<FloatProps>({
  tag: "Float",
  allowedProps: new Set(FLOAT_ALLOWED_PROPS),
});

const VERTICAL_SLIDER_ALLOWED_PROPS = [
  "min",
  "max",
  "step",
  "value",
  "disabled",
  "on_change",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "bg",
  "color",
  "border_color",
  "border_width",
] as const;

export interface VerticalSliderProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof VERTICAL_SLIDER_ALLOWED_PROPS>> {
  min?: number;
  max?: number;
  step?: number;
  value: NumInput;
  disabled?: BoolInput;
  onChange?: EventHandler;
}

/** Iced-specific `iced::widget::vertical_slider` range input. */
export const VerticalSlider = definePrimitive<VerticalSliderProps>({
  tag: "VerticalSlider",
  allowedProps: new Set(VERTICAL_SLIDER_ALLOWED_PROPS),
  allowWidgetChild: false,
});
