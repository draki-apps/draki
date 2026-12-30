import type { BoolInput, ListInput, NumInput, StrInput } from "../ops.ts";
import { definePrimitive, type BaseStyleSugarProps } from "../primitives.ts";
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
  /** Native checkbox indicator box size in logical pixels. */
  size?: number;
  /** Spacing between the checkbox indicator and its label in logical pixels. */
  spacing?: number;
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
  semanticProps: new Set(["size", "spacing"]),
  allowWidgetChild: false,
});

export interface SwitchProps extends BaseStyleSugarProps {
  label?: StrInput;
  checked: BoolInput;
  onToggle?: EventHandler;
  disabled?: BoolInput;
  /** Native toggle track height in logical pixels. */
  size?: number;
  /** Spacing between the switch track and its label in logical pixels. */
  spacing?: number;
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
  semanticProps: new Set(["size", "spacing"]),
  allowWidgetChild: false,
});

export interface SliderProps extends BaseStyleSugarProps {
  min?: number;
  max?: number;
  step?: number;
  value: NumInput;
  disabled?: BoolInput;
  onChange?: EventHandler;
}

export const Slider = definePrimitive<SliderProps>({
  tag: "Slider",
  allowedProps: new Set([
    "min",
    "max",
    "step",
    "value",
    "disabled",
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
  girth?: number;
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
  disabled?: BoolInput;
  onChange?: EventHandler;
  onSelect?: EventHandler;
}

export const Select = definePrimitive<SelectProps>({
  tag: "Select",
  allowedProps: new Set([
    "options",
    "value",
    "placeholder",
    "disabled",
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
  disabled?: BoolInput;
  onSelect?: EventHandler;
  onChange?: EventHandler;
  /** Native radio circle diameter in logical pixels. */
  size?: number;
  /** Spacing between the radio indicator and its label in logical pixels. */
  spacing?: number;
}

export const Radio = definePrimitive<RadioProps>({
  tag: "Radio",
  allowedProps: new Set([
    "label",
    "value",
    "selected",
    "disabled",
    "on_select",
    "on_change",
    "size",
    "spacing",
    "width",
  ]),
  semanticProps: new Set(["size", "spacing"]),
  allowWidgetChild: false,
});
