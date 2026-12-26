import {
  definePrimitive,
  type BaseStyleSugarProps,
  type EventHandler,
  type LengthInput,
  type NumInput,
} from "@draki/core";

export interface PinProps extends BaseStyleSugarProps {
  x?: number;
  y?: number;
  width?: LengthInput;
  height?: LengthInput;
}

/** Iced-specific `iced::widget::pin`: positions a child at explicit `(x, y)` coordinates. */
export const Pin = definePrimitive<PinProps>({
  tag: "Pin",
  allowedProps: new Set(["x", "y", "width", "height"]),
});

export interface FloatProps extends BaseStyleSugarProps {
  scale?: number;
  translateX?: number;
  translateY?: number;
}

/** Iced-specific `iced::widget::float`: renders content in a floating layer with optional scale/translation. */
export const Float = definePrimitive<FloatProps>({
  tag: "Float",
  allowedProps: new Set(["scale", "translate_x", "translate_y"]),
});

export interface VerticalSliderProps extends BaseStyleSugarProps {
  min?: number;
  max?: number;
  step?: number;
  value: NumInput;
  onChange?: EventHandler;
  width?: LengthInput;
  height?: LengthInput;
  bg?: string;
  color?: string;
  borderColor?: string;
  borderWidth?: number;
}

/** Iced-specific `iced::widget::vertical_slider` range input. */
export const VerticalSlider = definePrimitive<VerticalSliderProps>({
  tag: "VerticalSlider",
  allowedProps: new Set([
    "min",
    "max",
    "step",
    "value",
    "on_change",
    "width",
    "height",
    "bg",
    "color",
    "border_color",
    "border_width",
  ]),
  allowWidgetChild: false,
});
