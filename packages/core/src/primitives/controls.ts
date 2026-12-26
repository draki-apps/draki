import type { FontRef } from "../fonts.ts";
import type { BoolInput, ListInput, NumInput, StrInput } from "../ops.ts";
import { definePrimitive, type BaseStyleSugarProps } from "../primitives.ts";
import type {
  FontStyle,
  FontWeight,
  GradientInput,
  LengthInput,
  PaddingInput,
  RadiusInput,
} from "../types.ts";
import type { EventHandler } from "./layout.ts";

export interface InputProps extends BaseStyleSugarProps {
  id?: string;
  placeholder?: StrInput;
  value: StrInput;
  onChange?: EventHandler;
  onInput?: EventHandler;
  onSubmit?: EventHandler;
  secure?: BoolInput;
  disabled?: BoolInput;
  padding?: PaddingInput;
  width?: LengthInput;
  size?: number;
  bg?: string;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
  font?: FontRef | string;
  fontFamily?: FontRef | string;
  fontStyle?: FontStyle;
  weight?: FontWeight;
}

export const Input = definePrimitive<InputProps>({
  tag: "Input",
  allowedProps: new Set([
    "id",
    "placeholder",
    "value",
    "on_change",
    "on_submit",
    "secure",
    "disabled",
    "padding",
    "width",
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

export interface CheckboxProps extends BaseStyleSugarProps {
  label?: StrInput;
  checked: BoolInput;
  onToggle?: EventHandler;
  disabled?: BoolInput;
  size?: number;
  spacing?: number;
  width?: LengthInput;
  bg?: string;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
}

export const Checkbox = definePrimitive<CheckboxProps>({
  tag: "Checkbox",
  allowedProps: new Set([
    "label",
    "checked",
    "on_toggle",
    "disabled",
    "size",
    "spacing",
    "width",
    "bg",
    "color",
    "border_color",
    "border_width",
    "radius",
  ]),
  allowWidgetChild: false,
});

export interface SwitchProps extends BaseStyleSugarProps {
  label?: StrInput;
  checked: BoolInput;
  onToggle?: EventHandler;
  disabled?: BoolInput;
  size?: number;
  spacing?: number;
  width?: LengthInput;
  bg?: string;
  color?: string;
  textColor?: string;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
}

export const Switch = definePrimitive<SwitchProps>({
  tag: "Switch",
  allowedProps: new Set([
    "label",
    "checked",
    "on_toggle",
    "disabled",
    "size",
    "spacing",
    "width",
    "bg",
    "color",
    "border_color",
    "border_width",
    "radius",
  ]),
  allowWidgetChild: false,
});

export interface SliderProps extends BaseStyleSugarProps {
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

export const Slider = definePrimitive<SliderProps>({
  tag: "Slider",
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

export interface ProgressProps extends BaseStyleSugarProps {
  min?: number;
  max?: number;
  value: NumInput;
  width?: LengthInput;
  girth?: number;
  bg?: string;
  color?: string;
  gradient?: GradientInput;
  borderColor?: string;
  borderWidth?: number;
  radius?: RadiusInput;
}

export const Progress = definePrimitive<ProgressProps>({
  tag: "Progress",
  allowedProps: new Set([
    "min",
    "max",
    "value",
    "width",
    "girth",
    "bg",
    "color",
    "gradient",
    "border_color",
    "border_width",
    "radius",
  ]),
  allowWidgetChild: false,
});

export interface SelectProps extends BaseStyleSugarProps {
  options: ListInput<string>;
  value?: StrInput;
  placeholder?: StrInput;
  onChange?: EventHandler;
  onSelect?: EventHandler;
  width?: LengthInput;
  padding?: PaddingInput;
}

export const Select = definePrimitive<SelectProps>({
  tag: "Select",
  allowedProps: new Set([
    "options",
    "value",
    "placeholder",
    "on_change",
    "on_select",
    "width",
    "padding",
  ]),
  allowWidgetChild: false,
});

export interface RadioProps extends BaseStyleSugarProps {
  label: StrInput;
  value: StrInput;
  selected?: StrInput;
  onSelect?: EventHandler;
  onChange?: EventHandler;
  size?: number;
  spacing?: number;
  width?: LengthInput;
}

export const Radio = definePrimitive<RadioProps>({
  tag: "Radio",
  allowedProps: new Set([
    "label",
    "value",
    "selected",
    "on_select",
    "on_change",
    "size",
    "spacing",
    "width",
  ]),
  allowWidgetChild: false,
});
