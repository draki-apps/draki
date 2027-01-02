/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Checkbox,
  Input,
  Progress,
  Select,
  Slider,
  Switch,
  Text,
  type BoolInput,
  type CheckboxProps,
  type DrakiChild,
  type InputProps,
  type NumInput,
  type ProgressProps,
  type SelectProps,
  type SliderProps,
  type StrInput,
  type SwitchProps,
} from "@draki/core";
import { cn } from "./utils.ts";

type ExtraHtmlAttrs = {
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
};

export interface LabelProps extends ExtraHtmlAttrs {
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Label({
  className,
  class: klass,
  children,
  ...rest
}: LabelProps) {
  return (
    <Text
      {...rest}
      class={cn("text-xs font-medium text-zinc-700 dark:text-zinc-300", className, klass)}
    >
      {children}
    </Text>
  );
}

export type UiInputProps = Omit<InputProps, "class" | "className"> &
  ExtraHtmlAttrs & {
    className?: string;
    class?: string;
  };

export function UiInput({
  className,
  class: klass,
  ...rest
}: UiInputProps) {
  return (
    <Input
      class={cn(
        "w-full px-3 py-2 text-sm rounded-md bg-white border border-zinc-200 text-zinc-900 dark:bg-zinc-950 dark:border-zinc-800 dark:text-zinc-100",
        className,
        klass,
      )}
      {...rest}
    />
  );
}

export type UiSwitchProps = Omit<SwitchProps, "class" | "className"> &
  ExtraHtmlAttrs & {
    className?: string;
    class?: string;
  };

export function UiSwitch({
  className,
  class: klass,
  size = 18,
  spacing = 8,
  ...rest
}: UiSwitchProps) {
  return (
    <Switch
      size={size}
      spacing={spacing}
      class={cn("bg-zinc-300 dark:bg-zinc-700 text-zinc-900 dark:text-zinc-100", className, klass)}
      {...rest}
    />
  );
}

export type UiCheckboxProps = Omit<CheckboxProps, "class" | "className"> &
  ExtraHtmlAttrs & {
    className?: string;
    class?: string;
  };

export function UiCheckbox({
  className,
  class: klass,
  size = 16,
  spacing = 8,
  ...rest
}: UiCheckboxProps) {
  return (
    <Checkbox
      size={size}
      spacing={spacing}
      class={cn(
        "rounded bg-zinc-900 dark:bg-zinc-100 border border-zinc-300 dark:border-zinc-700",
        className,
        klass,
      )}
      {...rest}
    />
  );
}

export type UiSelectProps = Omit<SelectProps, "class" | "className"> &
  ExtraHtmlAttrs & {
    className?: string;
    class?: string;
  };

export function UiSelect({
  className,
  class: klass,
  ...rest
}: UiSelectProps) {
  return (
    <Select
      class={cn("px-3 py-2", className, klass)}
      {...rest}
    />
  );
}

export type UiSliderProps = Omit<SliderProps, "class" | "className"> &
  ExtraHtmlAttrs & {
    className?: string;
    class?: string;
  };

export function UiSlider({
  className,
  class: klass,
  ...rest
}: UiSliderProps) {
  return (
    <Slider
      class={cn(
        "w-full bg-zinc-200 dark:bg-zinc-800 text-zinc-900 dark:text-zinc-100",
        className,
        klass,
      )}
      {...rest}
    />
  );
}

export type UiProgressProps = Omit<ProgressProps, "class" | "className"> &
  ExtraHtmlAttrs & {
    className?: string;
    class?: string;
  };

export function UiProgress({
  className,
  class: klass,
  girth = 6,
  ...rest
}: UiProgressProps) {
  return (
    <Progress
      girth={girth}
      class={cn(
        "w-full rounded-full bg-zinc-200 dark:bg-zinc-800 text-zinc-900 dark:text-zinc-100",
        className,
        klass,
      )}
      {...rest}
    />
  );
}
