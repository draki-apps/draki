/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import { cva, type VariantProps } from "class-variance-authority";
import {
  Checkbox,
  Column,
  Container,
  Divider,
  Progress,
  Row,
  Select,
  Slider,
  Text,
  Tooltip,
  type BoolInput,
  type CheckboxProps,
  type DividerProps,
  type DrakiChild,
  type EventHandler,
  type ListInput,
  type NumInput,
  type ProgressProps,
  type SelectProps,
  type SliderProps,
  type StrInput,
  type TooltipProps,
} from "@draki/core";
import {
  GpuiBadge,
  GpuiButton,
  GpuiGlass,
  GpuiInput,
  GpuiSwitch,
  type GpuiBadgeProps,
  type GpuiButtonProps,
  type GpuiInputProps,
  type GpuiSwitchProps,
} from "@draki/gpui-core";
import {
  KIT_FOCUS_RING_BORDER,
  KIT_FOCUS_RING_SHADOW,
  batchUnitActions,
  cn,
  hasCallerTextColorClass,
  tryUseBoolState,
  tryUseNumState,
  tryUseStrState,
  type ExtraHtmlAttrs,
} from "./utils.ts";

export const kitButtonVariants = cva(
  `rounded-full text-[13px] font-medium transition-colors duration-200 ${KIT_FOCUS_RING_SHADOW}`,
  {
    variants: {
      variant: {
        primary:
          "bg-[#0062d6] hover:bg-[#0052b5] active:bg-[#004499] text-[#fbfcfd] shadow-sm disabled:bg-[#d8dce2] disabled:text-[#686b70] dark:bg-[#0b66d4] dark:hover:bg-[#1674e6] dark:active:bg-[#0856b5] dark:text-[#fbfcfd] dark:disabled:bg-[#24262a] dark:disabled:text-[#696c72]",
        glass:
          "bg-white/84 hover:bg-white/95 active:bg-white/72 text-[#0d0e10] border border-[#151618]/10 shadow-sm disabled:bg-[#f0f1f3]/70 disabled:text-[#8a8d93] disabled:border-[#151618]/6 dark:bg-[#1e1f21]/82 dark:hover:bg-[#2a2b2d]/90 dark:active:bg-[#18191b]/85 dark:text-[#f2f3f5] dark:border-white/12 dark:disabled:bg-[#18191b]/60 dark:disabled:text-[#686b70] dark:disabled:border-white/6",
        secondary:
          "bg-[#e8eaeb]/92 hover:bg-[#dcdfe4]/96 active:bg-[#d1d5db] text-[#0d0e10] disabled:bg-[#f0f1f3] disabled:text-[#8a8d93] dark:bg-[#26282a]/92 dark:hover:bg-[#34363b]/96 dark:active:bg-[#3f4147] dark:text-[#f2f3f5] dark:disabled:bg-[#1d1f22] dark:disabled:text-[#686b70]",
        outline:
          "bg-transparent hover:bg-[#101213]/6 active:bg-[#101213]/12 text-[#0d0e10] border border-[#151618]/16 disabled:bg-transparent disabled:text-[#8a8d93] disabled:border-[#151618]/8 dark:hover:bg-white/8 dark:active:bg-white/14 dark:text-[#f2f3f5] dark:border-white/18 dark:disabled:bg-transparent dark:disabled:text-[#686b70] dark:disabled:border-white/8",
        ghost:
          "bg-transparent hover:bg-[#101213]/6 active:bg-[#101213]/10 text-[#4a4c50] disabled:bg-transparent disabled:text-[#8a8d93] dark:hover:bg-white/10 dark:active:bg-white/15 dark:text-[#b4b6ba] dark:disabled:bg-transparent dark:disabled:text-[#686b70]",
        subtle:
          "bg-[#e8eaeb]/84 hover:bg-[#dcdfe4]/88 active:bg-[#d1d5db]/90 text-[#0d0e10] disabled:bg-[#f0f1f3]/75 disabled:text-[#8a8d93] dark:bg-[#26282a]/88 dark:hover:bg-[#34363b]/90 dark:active:bg-[#3f4147]/90 dark:text-[#f2f3f5] dark:disabled:bg-[#1d1f22]/75 dark:disabled:text-[#686b70]",
        destructive:
          "bg-[#d41f2c] hover:bg-[#b81924] active:bg-[#9e141e] text-white shadow-sm disabled:bg-[#f5d0d3] disabled:text-[#8c1d24] dark:bg-[#cf232b] dark:hover:bg-[#de2f37] dark:active:bg-[#b31b22] dark:text-white dark:disabled:bg-[#3d171a] dark:disabled:text-[#a86468]",
      },
      size: {
        sm: "px-3 py-1 text-xs rounded-full",
        default: "px-4 py-1.5 text-[13px] rounded-full",
        lg: "px-5 py-2.5 text-sm rounded-full",
        icon: "p-2 text-[13px] rounded-full",
      },
    },
    defaultVariants: {
      variant: "glass",
      size: "default",
    },
  },
);

export type KitButtonProps = Omit<GpuiButtonProps, "class" | "className" | "size" | "variant"> &
  VariantProps<typeof kitButtonVariants> & {
    focused?: BoolInput;
    className?: string;
    class?: string;
    children?: DrakiChild;
    [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
    [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
  };

function mapGpuiButtonVariant(
  variant: KitButtonProps["variant"],
): NonNullable<GpuiButtonProps["variant"]> {
  switch (variant) {
    case "destructive":
      return "danger";
    case "outline":
      return "glass";
    case "primary":
    case "secondary":
    case "ghost":
    case "subtle":
    case "glass":
      return variant;
    default:
      return "glass";
  }
}

/** Tactile iOS 26 GPUI Kit button with Liquid Glass, primary, secondary, outline, ghost, subtle, and destructive variants. */
export function KitButton({
  variant = "glass",
  size = "default",
  outline,
  disabled,
  focused,
  onClick,
  onPress,
  className,
  class: klass,
  children,
  ...rest
}: KitButtonProps) {
  const isStaticDisabled = disabled === true;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <GpuiButton
      {...rest}
      role={rest.role ?? "button"}
      variant={mapGpuiButtonVariant(variant)}
      outline={outline ?? (variant === "outline" ? true : undefined)}
      disabled={disabled}
      onClick={isStaticDisabled ? undefined : onClick}
      onPress={isStaticDisabled ? undefined : onPress}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(kitButtonVariants({ variant, size }), className, klass)}
    >
      {children}
    </GpuiButton>
  );
}

export interface KitLabelProps extends ExtraHtmlAttrs {
  htmlFor?: string;
  disabled?: BoolInput;
  required?: boolean;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitLabel({
  htmlFor,
  disabled,
  required = false,
  role,
  className,
  class: klass,
  children,
  ...rest
}: KitLabelProps) {
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  return (
    <Text
      {...rest}
      {...(role !== undefined ? { role } : {})}
      {...(htmlFor !== undefined ? { "data-for": htmlFor } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      class={cn(
        "text-xs font-medium text-[#3b3d42] dark:text-[#d4d6da] data-[disabled]:text-[#8e9196] dark:data-[disabled]:text-[#686b70]",
        className,
        klass,
      )}
    >
      {children}
      {required ? " *" : null}
    </Text>
  );
}

export interface KitFormFieldProps extends ExtraHtmlAttrs {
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

/** Accessible Liquid Glass form field wrapper pairing a KitLabel, control slot, helper text, and error alert. */
export function KitFormField({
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
}: KitFormFieldProps) {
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
          <KitLabel htmlFor={htmlFor} disabled={disabled} required={required}>
            {label}
          </KitLabel>
        </Row>
      ) : null}
      {children}
      {description !== undefined ? (
        <Text class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">{description}</Text>
      ) : null}
      {hasError ? (
        <Text role="alert" class="text-xs font-medium text-[#a81822] dark:text-[#ff8f93]">
          {error}
        </Text>
      ) : null}
    </Column>
  );
}

export type KitInputProps = Omit<GpuiInputProps, "class" | "className" | "value"> &
  ExtraHtmlAttrs & {
    value?: StrInput;
    defaultValue?: string;
    focused?: BoolInput;
    className?: string;
    class?: string;
  };

/** Translucent single-line input field backed by native `gpui_component::input::Input`. */
export function KitInput({
  value,
  defaultValue = "",
  focused,
  disabled,
  onChange,
  onInput,
  onSubmit,
  className,
  class: klass,
  appearance = false,
  bordered = false,
  ...rest
}: KitInputProps) {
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
    <GpuiInput
      {...rest}
      role={rest.role ?? "textbox"}
      value={resolvedValue}
      disabled={disabled}
      onChange={isStaticDisabled ? undefined : resolvedOnChange}
      onInput={isStaticDisabled ? undefined : onInput}
      onSubmit={isStaticDisabled ? undefined : onSubmit}
      appearance={appearance}
      bordered={bordered}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(
        "w-full px-3.5 py-1.5 text-[13px] rounded-full bg-[#f0f1f2]/65 border border-[#151618]/10 text-[#0d0e10] dark:bg-[#18191b]/80 dark:border-white/12 dark:text-[#f2f3f5]",
        "data-[disabled]:bg-[#f2f3f5]/60 data-[disabled]:text-[#8e9196] dark:data-[disabled]:bg-[#161719]/60 dark:data-[disabled]:text-[#686b70]",
        KIT_FOCUS_RING_BORDER,
        className,
        klass,
      )}
    />
  );
}

export const kitBadgeVariants = cva(
  "px-2.5 py-0.5 rounded-full text-xs font-medium border",
  {
    variants: {
      variant: {
        default:
          "bg-[#0d0e10] border-[#0d0e10] text-[#fbfcfd] dark:bg-[#f2f3f5] dark:border-[#f2f3f5] dark:text-[#0d0e10]",
        glass:
          "bg-white/84 border-[#151618]/10 text-[#4a4c50] dark:bg-white/12 dark:border-white/14 dark:text-[#f2f3f5]",
        secondary:
          "bg-[#e8eaeb]/88 border-[#151618]/10 text-[#0d0e10] dark:bg-[#26282a]/88 dark:border-white/12 dark:text-[#f2f3f5]",
        accent:
          "bg-[#006cec]/12 border-[#006cec]/20 text-[#0052bf] dark:bg-[#1e89fd]/20 dark:border-[#1e89fd]/28 dark:text-[#7abaff]",
        info:
          "bg-[#006cec]/12 border-[#006cec]/20 text-[#0052bf] dark:bg-[#1e89fd]/20 dark:border-[#1e89fd]/28 dark:text-[#7abaff]",
        success:
          "bg-[#27a453]/12 border-[#27a453]/22 text-[#166832] dark:bg-[#45b164]/20 dark:border-[#45b164]/30 dark:text-[#74d98e]",
        warning:
          "bg-[#ed8100]/12 border-[#ed8100]/24 text-[#8a4800] dark:bg-[#f08a2a]/20 dark:border-[#f08a2a]/30 dark:text-[#f6b26b]",
        destructive:
          "bg-[#e12330]/12 border-[#e12330]/24 text-[#a81822] dark:bg-[#f14348]/20 dark:border-[#f14348]/30 dark:text-[#ff8f93]",
        outline:
          "bg-transparent border-[#151618]/16 text-[#4a4c50] dark:border-white/16 dark:text-[#b4b6ba]",
      },
    },
    defaultVariants: {
      variant: "glass",
    },
  },
);

export interface KitBadgeProps extends VariantProps<typeof kitBadgeVariants>, ExtraHtmlAttrs {
  count?: NumInput;
  dot?: boolean;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

function mapGpuiBadgeVariant(
  variant: KitBadgeProps["variant"],
): NonNullable<GpuiBadgeProps["variant"]> {
  switch (variant) {
    case "secondary":
      return "glass";
    case "info":
      return "accent";
    case "default":
    case "glass":
    case "accent":
    case "success":
    case "warning":
    case "destructive":
    case "outline":
      return variant;
    default:
      return "glass";
  }
}

/** Compact pill badge with frosted glass and WCAG AA semantic status variants. */
export function KitBadge({
  variant = "glass",
  count,
  dot,
  role,
  className,
  class: klass,
  children,
  ...rest
}: KitBadgeProps) {
  return (
    <GpuiBadge
      {...rest}
      {...(role !== undefined ? { role } : {})}
      variant={mapGpuiBadgeVariant(variant)}
      count={count}
      dot={dot}
      class={cn(kitBadgeVariants({ variant }), className, klass)}
    >
      {children}
    </GpuiBadge>
  );
}

export interface KitKbdProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  textClassName?: string;
  children?: DrakiChild;
}

/** Frosted Liquid Glass keyboard keycap badge. */
export function KitKbd({
  role,
  className,
  class: klass,
  textClassName,
  children,
  ...rest
}: KitKbdProps) {
  const callerText = hasCallerTextColorClass(className, klass);
  const innerColorDefaults = cn(
    !callerText.light && "text-[#4a4c50]",
    !callerText.dark && "dark:text-[#d4d6da]",
  );
  return (
    <Container
      {...rest}
      {...(role !== undefined ? { role } : {})}
      class={cn(
        "px-1.5 py-0.5 rounded-md bg-white/84 border border-[#151618]/12 text-[#4a4c50] dark:bg-white/10 dark:border-white/14 dark:text-[#d4d6da]",
        className,
        klass,
      )}
    >
      <Text class={cn("text-xs font-medium", innerColorDefaults, textClassName)}>
        {children}
      </Text>
    </Container>
  );
}

export const kitAlertVariants = cva(
  "w-full p-4 rounded-2xl border transition-colors duration-200",
  {
    variants: {
      variant: {
        default:
          "bg-white/86 border-[#151618]/10 text-[#0d0e10] dark:bg-[#18191b]/90 dark:border-white/12 dark:text-[#f2f3f5]",
        destructive:
          "bg-[#e12330]/10 border-[#e12330]/24 text-[#8c131c] dark:bg-[#f14348]/16 dark:border-[#f14348]/30 dark:text-[#ffb4b6]",
        info:
          "bg-[#006cec]/10 border-[#006cec]/22 text-[#00479e] dark:bg-[#1e89fd]/16 dark:border-[#1e89fd]/30 dark:text-[#9ecbff]",
        success:
          "bg-[#27a453]/10 border-[#27a453]/22 text-[#166230] dark:bg-[#45b164]/16 dark:border-[#45b164]/30 dark:text-[#9ee0b0]",
        warning:
          "bg-[#ed8100]/10 border-[#ed8100]/24 text-[#854600] dark:bg-[#f08a2a]/16 dark:border-[#f08a2a]/30 dark:text-[#f8c48b]",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface KitAlertProps extends VariantProps<typeof kitAlertVariants>, ExtraHtmlAttrs {
  title?: DrakiChild;
  titleClassName?: string;
  icon?: DrakiChild;
  role?: "alert" | "status";
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Frosted Liquid Glass inline status callout alert with light and dark semantic variants. */
export function KitAlert({
  variant = "default",
  title,
  titleClassName,
  icon,
  role = "alert",
  className,
  class: klass,
  children,
  ...rest
}: KitAlertProps) {
  const callerText = hasCallerTextColorClass(className, klass);
  const defaultTitleColor = cn(
    !callerText.light && "text-[#0d0e10]",
    !callerText.dark && "dark:text-[#f2f3f5]",
  );
  return (
    <GpuiGlass
      {...rest}
      role={role}
      variant="elevated"
      class={cn(kitAlertVariants({ variant }), className, klass)}
    >
      <Row class="gap-3 items-start w-full">
        {icon ? icon : null}
        <Column class="gap-1 w-full">
          {title ? (
            <Text class={cn("text-[13px] font-semibold", defaultTitleColor, titleClassName)}>
              {title}
            </Text>
          ) : null}
          {children}
        </Column>
      </Row>
    </GpuiGlass>
  );
}

/** Hover tooltip wrapper with consistent `@draki/ui` `UiTooltip` prop defaults. */
export function KitTooltip({
  position = "top",
  gap = 6,
  ...rest
}: TooltipProps) {
  return <Tooltip position={position} gap={gap} {...rest} />;
}

export type KitSwitchProps = Omit<GpuiSwitchProps, "class" | "className" | "checked"> &
  ExtraHtmlAttrs & {
    checked?: BoolInput;
    defaultChecked?: boolean;
    focused?: BoolInput;
    className?: string;
    class?: string;
  };

/** Native GPUI-component toggle switch with light and dark surface polarity defaults. */
export function KitSwitch({
  checked,
  defaultChecked = false,
  focused,
  disabled,
  onToggle,
  className,
  class: klass,
  ...rest
}: KitSwitchProps) {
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
    <GpuiSwitch
      {...rest}
      role={rest.role ?? "switch"}
      checked={resolvedChecked}
      disabled={disabled}
      onToggle={isStaticDisabled ? undefined : resolvedOnToggle}
      aria-checked={ariaChecked}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(
        "bg-[#e1e3e6] dark:bg-[#2c2e33] text-[#0d0e10] dark:text-[#f2f3f5]",
        "data-[disabled]:bg-[#eceef0] data-[disabled]:text-[#8e9196] dark:data-[disabled]:bg-[#1e2023] dark:data-[disabled]:text-[#686b70]",
        "data-[focused]:bg-[#0062d6]/20 dark:data-[focused]:bg-[#66b1ff]/25",
        className,
        klass,
      )}
    />
  );
}

export type KitCheckboxProps = Omit<CheckboxProps, "class" | "className" | "checked"> &
  ExtraHtmlAttrs & {
    checked?: BoolInput;
    defaultChecked?: boolean;
    focused?: BoolInput;
    className?: string;
    class?: string;
  };

export function KitCheckbox({
  checked,
  defaultChecked = false,
  focused,
  disabled,
  onToggle,
  size = 16,
  spacing = 8,
  className,
  class: klass,
  ...rest
}: KitCheckboxProps) {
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
        "rounded-md bg-[#0062d6] dark:bg-[#1e89fd] border border-[#151618]/16 dark:border-white/18",
        "data-[disabled]:bg-[#d8dce2] dark:data-[disabled]:bg-[#26282a]",
        KIT_FOCUS_RING_BORDER,
        className,
        klass,
      )}
    />
  );
}

export type KitSelectProps = Omit<SelectProps, "class" | "className" | "options"> &
  ExtraHtmlAttrs & {
    options?: ListInput<string>;
    defaultValue?: string;
    emptyPlaceholder?: StrInput;
    className?: string;
    class?: string;
  };

export function KitSelect({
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
}: KitSelectProps) {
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
      class={cn("px-3.5 py-1.5", className, klass)}
    />
  );
}

export type KitSliderProps = Omit<SliderProps, "class" | "className" | "value"> &
  ExtraHtmlAttrs & {
    value?: NumInput;
    defaultValue?: number;
    focused?: BoolInput;
    className?: string;
    class?: string;
  };

export function KitSlider({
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
}: KitSliderProps) {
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
        "w-full bg-[#e1e3e6] dark:bg-[#2c2e33] text-[#0062d6] dark:text-[#66b1ff]",
        "data-[disabled]:bg-[#eceef0] dark:data-[disabled]:bg-[#1e2023]",
        KIT_FOCUS_RING_BORDER,
        className,
        klass,
      )}
    />
  );
}

export type KitProgressProps = Omit<ProgressProps, "class" | "className" | "value"> &
  ExtraHtmlAttrs & {
    value?: NumInput;
    className?: string;
    class?: string;
  };

export function KitProgress({
  value = 0,
  min = 0,
  max = 100,
  girth = 6,
  className,
  class: klass,
  ...rest
}: KitProgressProps) {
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
        "w-full rounded-full bg-[#e1e3e6] dark:bg-[#2c2e33] text-[#0062d6] dark:text-[#66b1ff]",
        className,
        klass,
      )}
    />
  );
}

export type KitDividerProps = Omit<DividerProps, "class" | "className" | "style"> &
  ExtraHtmlAttrs & {
    decorative?: boolean;
  };

/** Hairline horizontal or vertical divider. */
export function KitDivider({
  orientation = "horizontal",
  thickness = 1,
  decorative = false,
  role,
  ...rest
}: KitDividerProps) {
  const resolvedRole = role ?? (decorative ? "none" : "separator");
  const ariaOrientation =
    rest["aria-orientation"] !== undefined
      ? rest["aria-orientation"]
      : resolvedRole === "separator"
        ? orientation
        : undefined;
  return (
    <Divider
      {...rest}
      role={resolvedRole}
      {...(ariaOrientation !== undefined ? { "aria-orientation": ariaOrientation } : {})}
      orientation={orientation}
      thickness={thickness}
    />
  );
}
