import type { BoolInput, ListInput, NumInput, StrInput } from "../ops.ts";
import { definePrimitive, type BaseStyleSugarProps } from "../primitives.ts";
import type { AllowedStyleIrProps } from "../style/plugin.ts";
import type { EventHandler } from "./layout.ts";

const INPUT_ALLOWED_PROPS = [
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
] as const;

export interface InputProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof INPUT_ALLOWED_PROPS>> {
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
  allowedProps: new Set(INPUT_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const CHECKBOX_ALLOWED_PROPS = [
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
] as const;

export interface CheckboxProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof CHECKBOX_ALLOWED_PROPS>> {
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
  allowedProps: new Set(CHECKBOX_ALLOWED_PROPS),
  semanticProps: new Set(["size", "spacing"]),
  allowWidgetChild: false,
});

const SWITCH_ALLOWED_PROPS = [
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
] as const;

export interface SwitchProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof SWITCH_ALLOWED_PROPS>> {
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
  allowedProps: new Set(SWITCH_ALLOWED_PROPS),
  semanticProps: new Set(["size", "spacing"]),
  allowWidgetChild: false,
});

const SLIDER_ALLOWED_PROPS = [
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
] as const;

export interface SliderProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof SLIDER_ALLOWED_PROPS>> {
  min?: number;
  max?: number;
  step?: number;
  value: NumInput;
  disabled?: BoolInput;
  onChange?: EventHandler;
}

export const Slider = definePrimitive<SliderProps>({
  tag: "Slider",
  allowedProps: new Set(SLIDER_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const PROGRESS_ALLOWED_PROPS = [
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
] as const;

export interface ProgressProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof PROGRESS_ALLOWED_PROPS>> {
  min?: number;
  max?: number;
  value: NumInput;
  girth?: number;
}

export const Progress = definePrimitive<ProgressProps>({
  tag: "Progress",
  allowedProps: new Set(PROGRESS_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const SELECT_ALLOWED_PROPS = [
  "options",
  "value",
  "placeholder",
  "disabled",
  "on_change",
  "on_select",
  "width",
  "padding",
] as const;

export interface SelectProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof SELECT_ALLOWED_PROPS>> {
  options: ListInput<string>;
  value?: StrInput;
  placeholder?: StrInput;
  disabled?: BoolInput;
  onChange?: EventHandler;
  onSelect?: EventHandler;
}

export const Select = definePrimitive<SelectProps>({
  tag: "Select",
  allowedProps: new Set(SELECT_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const RADIO_ALLOWED_PROPS = [
  "label",
  "value",
  "selected",
  "disabled",
  "on_select",
  "on_change",
  "size",
  "spacing",
  "width",
] as const;

export interface RadioProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof RADIO_ALLOWED_PROPS>> {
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
  allowedProps: new Set(RADIO_ALLOWED_PROPS),
  semanticProps: new Set(["size", "spacing"]),
  allowWidgetChild: false,
});
