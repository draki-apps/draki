/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Checkbox,
  Column,
  Input,
  Progress,
  Row,
  Select,
  Slider,
  Switch,
  Text,
  type BoolInput,
  type CheckboxProps,
  type DrakiChild,
  type EventHandler,
  type InputProps,
  type ListInput,
  type NumInput,
  type ProgressProps,
  type SelectProps,
  type SliderProps,
  type StrInput,
  type SwitchProps,
} from "@draki/core";
import {
  UI_FOCUS_RING_BORDER,
  batchUnitActions,
  cn,
  tryUseBoolState,
  tryUseNumState,
  tryUseStrState,
  type ExtraHtmlAttrs,
} from "./utils.ts";

export interface LabelProps extends ExtraHtmlAttrs {
  htmlFor?: string;
  disabled?: BoolInput;
  required?: boolean;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Label({
  htmlFor,
  disabled,
  required = false,
  role,
  className,
  class: klass,
  children,
  ...rest
}: LabelProps) {
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  return (
    <Text
      {...rest}
      {...(role !== undefined ? { role } : {})}
      {...(htmlFor !== undefined ? { "data-for": htmlFor } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      class={cn(
        "text-xs font-medium text-zinc-700 dark:text-zinc-300 data-[disabled]:text-zinc-400 dark:data-[disabled]:text-zinc-600",
        className,
        klass,
      )}
    >
      {children}
      {required ? " *" : null}
    </Text>
  );
}

export interface FormFieldProps extends ExtraHtmlAttrs {
  label?: StrInput;
  description?: StrInput;
  error?: StrInput;
  htmlFor?: string;
  required?: boolean;
  disabled?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Accessible form field wrapper pairing a Label, control slot, helper text, and error alert. */
export function FormField({
  label,
  description,
  error,
  htmlFor,
  required = false,
  disabled,
  role = "group",
  className,
  class: klass,
  children,
  ...rest
}: FormFieldProps) {
  const hasError =
    error !== undefined && (typeof error !== "string" || error.trim().length > 0);
  const ariaInvalid =
    rest["aria-invalid"] !== undefined
      ? rest["aria-invalid"]
      : hasError
        ? true
        : undefined;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const ariaLabel =
    rest["aria-label"] !== undefined
      ? rest["aria-label"]
      : typeof label === "string" && label.trim().length > 0
        ? label
        : undefined;

  return (
    <Column
      {...rest}
      role={role}
      {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
      {...(ariaInvalid !== undefined ? { "aria-invalid": ariaInvalid } : {})}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(disabled !== undefined ? { "data-disabled": disabled } : {})}
      {...(hasError ? { "data-invalid": true } : {})}
      class={cn("w-full gap-1.5", className, klass)}
    >
      {label !== undefined ? (
        <Row class="w-full items-center gap-1">
          <Label htmlFor={htmlFor} disabled={disabled} required={required}>
            {label}
          </Label>
        </Row>
      ) : null}
      {children}
      {description !== undefined ? (
        <Text class="text-xs text-zinc-600 dark:text-zinc-400">{description}</Text>
      ) : null}
      {hasError ? (
        <Text role="alert" class="text-xs font-medium text-red-700 dark:text-red-300">
          {error}
        </Text>
      ) : null}
    </Column>
  );
}

export type UiInputProps = Omit<InputProps, "class" | "className" | "value"> &
  ExtraHtmlAttrs & {
    value?: StrInput;
    defaultValue?: string;
    focused?: BoolInput;
    className?: string;
    class?: string;
  };

export function UiInput({
  value,
  defaultValue = "",
  focused,
  disabled,
  onChange,
  onInput,
  onSubmit,
  className,
  class: klass,
  ...rest
}: UiInputProps) {
  let resolvedValue: StrInput;
  let resolvedOnChange: EventHandler | undefined = onChange;
  if (value !== undefined) {
    resolvedValue = value;
  } else {
    const [innerVal, setInnerVal] = tryUseStrState(defaultValue, "input");
    resolvedValue = innerVal;
    resolvedOnChange = onChange ?? setInnerVal;
  }

  const isStaticDisabled = disabled === true;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <Input
      {...rest}
      role={rest.role ?? "textbox"}
      value={resolvedValue}
      disabled={disabled}
      onChange={isStaticDisabled ? undefined : resolvedOnChange}
      onInput={isStaticDisabled ? undefined : onInput}
      onSubmit={isStaticDisabled ? undefined : onSubmit}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(
        "w-full px-3 py-2 text-sm rounded-md bg-white border border-zinc-200 text-zinc-900 dark:bg-zinc-950 dark:border-zinc-800 dark:text-zinc-100",
        "data-[disabled]:bg-zinc-100 data-[disabled]:text-zinc-400 dark:data-[disabled]:bg-zinc-900 dark:data-[disabled]:text-zinc-600",
        UI_FOCUS_RING_BORDER,
        className,
        klass,
      )}
    />
  );
}

export type UiSwitchProps = Omit<SwitchProps, "class" | "className" | "checked"> &
  ExtraHtmlAttrs & {
    checked?: BoolInput;
    defaultChecked?: boolean;
    focused?: BoolInput;
    className?: string;
    class?: string;
  };

export function UiSwitch({
  checked,
  defaultChecked = false,
  focused,
  disabled,
  onToggle,
  className,
  class: klass,
  size = 18,
  spacing = 8,
  ...rest
}: UiSwitchProps) {
  let resolvedChecked: BoolInput;
  let resolvedOnToggle: EventHandler | undefined = onToggle;
  if (checked !== undefined) {
    resolvedChecked = checked;
  } else {
    const [innerChecked, setInnerChecked] = tryUseBoolState(defaultChecked, "switch");
    resolvedChecked = innerChecked;
    if (onToggle && setInnerChecked && typeof onToggle !== "function") {
      resolvedOnToggle = batchUnitActions(setInnerChecked.toggle, onToggle);
    } else {
      resolvedOnToggle = onToggle ?? setInnerChecked;
    }
  }

  const isStaticDisabled = disabled === true;
  const ariaChecked =
    rest["aria-checked"] !== undefined ? rest["aria-checked"] : resolvedChecked;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <Switch
      {...rest}
      role={rest.role ?? "switch"}
      checked={resolvedChecked}
      disabled={disabled}
      onToggle={isStaticDisabled ? undefined : resolvedOnToggle}
      size={size}
      spacing={spacing}
      aria-checked={ariaChecked}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(
        "bg-zinc-300 dark:bg-zinc-700 text-zinc-900 dark:text-zinc-100",
        "data-[disabled]:bg-zinc-200 data-[disabled]:text-zinc-400 dark:data-[disabled]:bg-zinc-800 dark:data-[disabled]:text-zinc-600",
        UI_FOCUS_RING_BORDER,
        className,
        klass,
      )}
    />
  );
}

export type UiCheckboxProps = Omit<CheckboxProps, "class" | "className" | "checked"> &
  ExtraHtmlAttrs & {
    checked?: BoolInput;
    defaultChecked?: boolean;
    focused?: BoolInput;
    className?: string;
    class?: string;
  };

export function UiCheckbox({
  checked,
  defaultChecked = false,
  focused,
  disabled,
  onToggle,
  className,
  class: klass,
  size = 16,
  spacing = 8,
  ...rest
}: UiCheckboxProps) {
  let resolvedChecked: BoolInput;
  let resolvedOnToggle: EventHandler | undefined = onToggle;
  if (checked !== undefined) {
    resolvedChecked = checked;
  } else {
    const [innerChecked, setInnerChecked] = tryUseBoolState(defaultChecked, "checkbox");
    resolvedChecked = innerChecked;
    if (onToggle && setInnerChecked && typeof onToggle !== "function") {
      resolvedOnToggle = batchUnitActions(setInnerChecked.toggle, onToggle);
    } else {
      resolvedOnToggle = onToggle ?? setInnerChecked;
    }
  }

  const isStaticDisabled = disabled === true;
  const ariaChecked =
    rest["aria-checked"] !== undefined ? rest["aria-checked"] : resolvedChecked;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <Checkbox
      {...rest}
      role={rest.role ?? "checkbox"}
      checked={resolvedChecked}
      disabled={disabled}
      onToggle={isStaticDisabled ? undefined : resolvedOnToggle}
      size={size}
      spacing={spacing}
      aria-checked={ariaChecked}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(
        "rounded bg-zinc-900 dark:bg-zinc-100 border border-zinc-300 dark:border-zinc-700",
        "data-[disabled]:bg-zinc-300 dark:data-[disabled]:bg-zinc-800",
        UI_FOCUS_RING_BORDER,
        className,
        klass,
      )}
    />
  );
}

export type UiSelectProps = Omit<SelectProps, "class" | "className" | "options"> &
  ExtraHtmlAttrs & {
    options?: ListInput<string>;
    defaultValue?: string;
    emptyPlaceholder?: StrInput;
    className?: string;
    class?: string;
  };

export function UiSelect({
  options = [],
  value,
  defaultValue,
  placeholder,
  emptyPlaceholder = "No options available",
  disabled,
  onChange,
  onSelect,
  className,
  class: klass,
  ...rest
}: UiSelectProps) {
  const isStaticEmpty = Array.isArray(options) && options.length === 0;
  let resolvedValue: StrInput | undefined = value;
  let resolvedOnChange: EventHandler | undefined = onChange;
  if (value === undefined && defaultValue !== undefined) {
    const [innerVal, setInnerVal] = tryUseStrState(defaultValue, "select");
    resolvedValue = innerVal;
    resolvedOnChange = onChange ?? onSelect ?? setInnerVal;
  }

  const isStaticDisabled = disabled === true;
  const resolvedPlaceholder =
    placeholder !== undefined
      ? placeholder
      : isStaticEmpty
        ? emptyPlaceholder
        : undefined;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;

  return (
    <Select
      {...rest}
      role={rest.role ?? "combobox"}
      options={options}
      value={resolvedValue}
      placeholder={resolvedPlaceholder}
      disabled={disabled}
      onChange={isStaticDisabled ? undefined : resolvedOnChange}
      onSelect={isStaticDisabled ? undefined : onSelect}
      {...(isStaticEmpty ? { "data-empty": true } : {})}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      class={cn("px-3 py-2", className, klass)}
    />
  );
}

export type UiSliderProps = Omit<SliderProps, "class" | "className" | "value"> &
  ExtraHtmlAttrs & {
    value?: NumInput;
    defaultValue?: number;
    focused?: BoolInput;
    className?: string;
    class?: string;
  };

export function UiSlider({
  value,
  defaultValue,
  min = 0,
  max = 100,
  step,
  focused,
  disabled,
  onChange,
  className,
  class: klass,
  ...rest
}: UiSliderProps) {
  let resolvedValue: NumInput;
  let resolvedOnChange: EventHandler | undefined = onChange;
  if (value !== undefined) {
    resolvedValue = value;
  } else {
    const [innerVal, setInnerVal] = tryUseNumState(defaultValue ?? min, "slider");
    resolvedValue = innerVal;
    resolvedOnChange = onChange ?? setInnerVal;
  }

  const isStaticDisabled = disabled === true;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <Slider
      {...rest}
      role={rest.role ?? "slider"}
      min={min}
      max={max}
      step={step}
      value={resolvedValue}
      disabled={disabled}
      onChange={isStaticDisabled ? undefined : resolvedOnChange}
      aria-valuemin={rest["aria-valuemin"] ?? min}
      aria-valuemax={rest["aria-valuemax"] ?? max}
      aria-valuenow={rest["aria-valuenow"] ?? resolvedValue}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(
        "w-full bg-zinc-200 dark:bg-zinc-800 text-zinc-900 dark:text-zinc-100",
        "data-[disabled]:bg-zinc-100 dark:data-[disabled]:bg-zinc-900",
        UI_FOCUS_RING_BORDER,
        className,
        klass,
      )}
    />
  );
}

export type UiProgressProps = Omit<ProgressProps, "class" | "className" | "value"> &
  ExtraHtmlAttrs & {
    value?: NumInput;
    className?: string;
    class?: string;
  };

export function UiProgress({
  value = 0,
  min = 0,
  max = 100,
  className,
  class: klass,
  girth = 6,
  ...rest
}: UiProgressProps) {
  return (
    <Progress
      {...rest}
      role={rest.role ?? "progressbar"}
      min={min}
      max={max}
      value={value}
      girth={girth}
      aria-valuemin={rest["aria-valuemin"] ?? min}
      aria-valuemax={rest["aria-valuemax"] ?? max}
      aria-valuenow={rest["aria-valuenow"] ?? value}
      class={cn(
        "w-full rounded-full bg-zinc-200 dark:bg-zinc-800 text-zinc-900 dark:text-zinc-100",
        className,
        klass,
      )}
    />
  );
}
