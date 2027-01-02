/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import { cva, type VariantProps } from "class-variance-authority";
import {
  Column,
  Container,
  Divider,
  Row,
  Text,
  Tooltip,
  type BoolInput,
  type DividerProps,
  type DrakiChild,
  type NumInput,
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
import { cn } from "./utils.ts";

export const kitButtonVariants = cva(
  "rounded-full text-[13px] font-medium transition-colors duration-200",
  {
    variants: {
      variant: {
        primary:
          "bg-[#006cec] hover:bg-[#005cd4] active:bg-[#004fb8] text-[#fbfcfd] shadow-sm dark:bg-[#1e89fd] dark:hover:bg-[#419cff] dark:active:bg-[#1474df]",
        glass:
          "bg-white/80 hover:bg-white/95 active:bg-white/70 text-[#0d0e10] border border-[#151618]/7 shadow-sm dark:bg-[#1e1f21]/76 dark:hover:bg-[#2a2b2d]/86 dark:active:bg-[#18191b]/80 dark:text-[#f2f3f5] dark:border-white/10",
        secondary:
          "bg-[#e8eaeb]/90 hover:bg-[#dcdfe4]/95 active:bg-[#d1d5db] text-[#0d0e10] dark:bg-[#26282a]/90 dark:hover:bg-[#34363b]/95 dark:active:bg-[#3f4147] dark:text-[#f2f3f5]",
        outline:
          "bg-transparent hover:bg-[#101213]/6 active:bg-[#101213]/12 text-[#0d0e10] border border-[#151618]/14 dark:hover:bg-white/8 dark:active:bg-white/14 dark:text-[#f2f3f5] dark:border-white/16",
        ghost:
          "bg-transparent hover:bg-[#101213]/6 active:bg-[#101213]/10 text-[#5a5c60] dark:hover:bg-white/10 dark:active:bg-white/15 dark:text-[#97989b]",
        subtle:
          "bg-[#e8eaeb]/80 hover:bg-[#dcdfe4]/85 active:bg-[#d1d5db]/85 text-[#0d0e10] dark:bg-[#26282a]/85 dark:hover:bg-[#34363b]/85 dark:active:bg-[#3f4147]/85 dark:text-[#f2f3f5]",
        destructive:
          "bg-[#e12330] hover:bg-[#c81e2a] active:bg-[#b01823] text-white shadow-sm dark:bg-[#f14348] dark:hover:bg-[#f45f64] dark:active:bg-[#d93238]",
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
  className,
  class: klass,
  children,
  ...rest
}: KitButtonProps) {
  return (
    <GpuiButton
      variant={mapGpuiButtonVariant(variant)}
      outline={outline ?? (variant === "outline" ? true : undefined)}
      class={cn(kitButtonVariants({ variant, size }), className, klass)}
      {...rest}
    >
      {children}
    </GpuiButton>
  );
}

export type KitInputProps = Omit<GpuiInputProps, "class" | "className"> & {
  className?: string;
  class?: string;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
};

/** Translucent single-line input field backed by native `gpui_component::input::Input`. */
export function KitInput({
  className,
  class: klass,
  appearance = false,
  bordered = false,
  ...rest
}: KitInputProps) {
  return (
    <GpuiInput
      appearance={appearance}
      bordered={bordered}
      class={cn(
        "w-full px-3.5 py-1.5 text-[13px] rounded-full bg-[#f0f1f2]/65 border border-[#151618]/8 text-[#0d0e10] dark:bg-[#18191b]/80 dark:border-white/10 dark:text-[#f2f3f5]",
        className,
        klass,
      )}
      {...rest}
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
          "bg-white/80 border-[#151618]/8 text-[#5a5c60] dark:bg-white/10 dark:border-white/12 dark:text-[#f2f3f5]",
        secondary:
          "bg-[#e8eaeb]/85 border-[#151618]/10 text-[#0d0e10] dark:bg-[#26282a]/85 dark:border-white/12 dark:text-[#f2f3f5]",
        accent:
          "bg-[#006cec]/12 border-[#006cec]/18 text-[#005cd4] dark:bg-[#1e89fd]/20 dark:border-[#1e89fd]/25 dark:text-[#66b1ff]",
        info:
          "bg-[#006cec]/12 border-[#006cec]/18 text-[#005cd4] dark:bg-[#1e89fd]/20 dark:border-[#1e89fd]/25 dark:text-[#66b1ff]",
        success:
          "bg-[#27a453]/12 border-[#27a453]/22 text-[#1e8241] dark:bg-[#45b164]/18 dark:border-[#45b164]/28 dark:text-[#67cc82]",
        warning:
          "bg-[#ed8100]/12 border-[#ed8100]/22 text-[#c46a00] dark:bg-[#f08a2a]/18 dark:border-[#f08a2a]/28 dark:text-[#f5a756]",
        destructive:
          "bg-[#e12330]/12 border-[#e12330]/22 text-[#c81e2a] dark:bg-[#f14348]/18 dark:border-[#f14348]/28 dark:text-[#ff7b7f]",
        outline:
          "bg-transparent border-[#151618]/12 text-[#5a5c60] dark:border-white/14 dark:text-[#97989b]",
      },
    },
    defaultVariants: {
      variant: "glass",
    },
  },
);

export interface KitBadgeProps extends VariantProps<typeof kitBadgeVariants> {
  count?: NumInput;
  dot?: boolean;
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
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

/** Compact pill badge with frosted glass and semantic status variants. */
export function KitBadge({
  variant = "glass",
  count,
  dot,
  className,
  class: klass,
  children,
  ...rest
}: KitBadgeProps) {
  return (
    <GpuiBadge
      variant={mapGpuiBadgeVariant(variant)}
      count={count}
      dot={dot}
      class={cn(kitBadgeVariants({ variant }), className, klass)}
      {...rest}
    >
      {children}
    </GpuiBadge>
  );
}

export interface KitKbdProps {
  className?: string;
  class?: string;
  textClassName?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Frosted Liquid Glass keyboard keycap badge. */
export function KitKbd({
  className,
  class: klass,
  textClassName,
  children,
  ...rest
}: KitKbdProps) {
  return (
    <Container
      {...rest}
      class={cn(
        "px-1.5 py-0.5 rounded-md bg-white/80 border border-[#151618]/12 dark:bg-white/10 dark:border-white/14",
        className,
        klass,
      )}
    >
      <Text class={cn("text-xs font-medium text-[#5a5c60] dark:text-[#d4d6da]", textClassName)}>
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
          "bg-white/84 border-[#151618]/8 text-[#0d0e10] dark:bg-[#18191b]/88 dark:border-white/10 dark:text-[#f2f3f5]",
        destructive:
          "bg-[#e12330]/10 border-[#e12330]/24 text-[#8c131c] dark:bg-[#f14348]/16 dark:border-[#f14348]/30 dark:text-[#ffb4b6]",
        info:
          "bg-[#006cec]/10 border-[#006cec]/22 text-[#00479e] dark:bg-[#1e89fd]/16 dark:border-[#1e89fd]/30 dark:text-[#9ecbff]",
        success:
          "bg-[#27a453]/10 border-[#27a453]/22 text-[#166230] dark:bg-[#45b164]/16 dark:border-[#45b164]/30 dark:text-[#9ee0b0]",
        warning:
          "bg-[#ed8100]/10 border-[#ed8100]/24 text-[#8f4c00] dark:bg-[#f08a2a]/16 dark:border-[#f08a2a]/30 dark:text-[#f8c48b]",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface KitAlertProps extends VariantProps<typeof kitAlertVariants> {
  title?: DrakiChild;
  icon?: DrakiChild;
  role?: "alert" | "status";
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Frosted Liquid Glass inline status callout alert with light and dark semantic variants. */
export function KitAlert({
  variant = "default",
  title,
  icon,
  role = "alert",
  className,
  class: klass,
  children,
  ...rest
}: KitAlertProps) {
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
            <Text class="text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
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

export type KitSwitchProps = Omit<GpuiSwitchProps, "class" | "className"> & {
  className?: string;
  class?: string;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
};

/** Native GPUI-component toggle switch with light and dark surface polarity defaults. */
export function KitSwitch({ className, class: klass, ...rest }: KitSwitchProps) {
  return (
    <GpuiSwitch
      class={cn(
        "bg-[#e1e3e6] dark:bg-[#2c2e33] text-[#0d0e10] dark:text-[#f2f3f5]",
        className,
        klass,
      )}
      {...rest}
    />
  );
}

export type KitDividerProps = Omit<DividerProps, "class" | "className" | "style">;

/** Hairline horizontal or vertical divider. */
export function KitDivider({
  orientation = "horizontal",
  thickness = 1,
  ...rest
}: KitDividerProps) {
  return <Divider {...rest} orientation={orientation} thickness={thickness} />;
}
