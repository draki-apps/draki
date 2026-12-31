/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  type BoolInput,
  type DrakiChild,
  type NumInput,
  type StrInput } from "@draki/core";
import {
  Checkbox,
  Input,
  Progress,
  Select,
  Slider,
  Switch,
  Text,
  type CheckboxProps,
  type InputProps,
  type ProgressProps,
  type SelectProps,
  type SliderProps,
  type SwitchProps,
} from "@draki/core";
import { cn } from "./utils.ts";

export function Label({
  className,
  class: klass,
  children,
}: {
  className?: string;
  class?: string;
  children?: DrakiChild;
}) {
  return (
    <Text class={cn("text-xs font-medium text-zinc-700 dark:text-zinc-300", className, klass)}>
      {children}
    </Text>
  );
}

export function UiInput({
  className,
  class: klass,
  ...rest
}: Omit<InputProps, "class" | "className"> & {
  className?: string;
  class?: string;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}) {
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

export function UiSwitch({
  className,
  class: klass,
  size = 18,
  spacing = 8,
  ...rest
}: Omit<SwitchProps, "class" | "className"> & { className?: string; class?: string }) {
  return (
    <Switch
      size={size}
      spacing={spacing}
      class={cn("bg-zinc-300 dark:bg-zinc-700 text-zinc-900 dark:text-zinc-100", className, klass)}
      {...rest}
    />
  );
}

export function UiCheckbox({
  className,
  class: klass,
  size = 16,
  spacing = 8,
  ...rest
}: Omit<CheckboxProps, "class" | "className"> & { className?: string; class?: string }) {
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

export function UiSelect({
  className,
  class: klass,
  ...rest
}: Omit<SelectProps, "class" | "className"> & { className?: string; class?: string }) {
  return (
    <Select
      class={cn("px-3 py-2", className, klass)}
      {...rest}
    />
  );
}

export function UiSlider({
  className,
  class: klass,
  ...rest
}: Omit<SliderProps, "class" | "className"> & { className?: string; class?: string }) {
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

export function UiProgress({
  className,
  class: klass,
  girth = 6,
  ...rest
}: Omit<ProgressProps, "class" | "className"> & { className?: string; class?: string }) {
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
