/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  type DrakiChild } from "@draki/core";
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

export function Label({ className, children }: { className?: string; children?: DrakiChild }) {
  return (
    <Text class={cn("text-xs font-medium text-zinc-700 dark:text-zinc-300", className)}>
      {children}
    </Text>
  );
}

export function UiInput({
  className,
  class: klass,
  ...rest
}: Omit<InputProps, "class" | "className"> & { className?: string; class?: string }) {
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
  size = 18,
  spacing = 8,
  ...rest
}: SwitchProps & { className?: string }) {
  return (
    <Switch
      size={size}
      spacing={spacing}
      class={cn("bg-zinc-300 dark:bg-zinc-700 text-zinc-900 dark:text-zinc-100", className)}
      {...rest}
    />
  );
}

export function UiCheckbox({
  className,
  size = 16,
  spacing = 8,
  ...rest
}: CheckboxProps & { className?: string }) {
  return (
    <Checkbox
      size={size}
      spacing={spacing}
      class={cn(
        "rounded bg-zinc-900 dark:bg-zinc-100 border border-zinc-300 dark:border-zinc-700",
        className,
      )}
      {...rest}
    />
  );
}

export function UiSelect({
  className,
  ...rest
}: SelectProps & { className?: string }) {
  return (
    <Select
      class={cn("px-3 py-2", className)}
      {...rest}
    />
  );
}

export function UiSlider({
  className,
  ...rest
}: SliderProps & { className?: string }) {
  return (
    <Slider
      class={cn("w-full bg-zinc-200 dark:bg-zinc-800 text-zinc-900 dark:text-zinc-100", className)}
      {...rest}
    />
  );
}

export function UiProgress({
  className,
  girth = 6,
  ...rest
}: ProgressProps & { className?: string }) {
  return (
    <Progress
      girth={girth}
      class={cn(
        "w-full rounded-full bg-zinc-200 dark:bg-zinc-800 text-zinc-900 dark:text-zinc-100",
        className,
      )}
      {...rest}
    />
  );
}
