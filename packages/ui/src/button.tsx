/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import { cva, type VariantProps } from "class-variance-authority";
import {
  Button as CoreButton,
  Link,
  Show,
  type BoolExpr,
  type BoolInput,
  type ButtonProps as CoreButtonProps,
  type DrakiChild,
  type LinkProps,
  type NumInput,
  type StrInput,
} from "@draki/core";
import { UI_FOCUS_RING_SHADOW, cn } from "./utils.ts";

export const buttonVariants = cva(
  `rounded-md text-sm font-medium transition-colors duration-200 ${UI_FOCUS_RING_SHADOW}`,
  {
    variants: {
      variant: {
        default:
          "bg-zinc-900 hover:bg-zinc-800 active:bg-zinc-950 text-zinc-50 disabled:bg-zinc-200 disabled:text-zinc-500 dark:bg-zinc-100 dark:hover:bg-zinc-200 dark:active:bg-zinc-300 dark:text-zinc-900 dark:disabled:bg-zinc-800 dark:disabled:text-zinc-500",
        secondary:
          "bg-zinc-100 hover:bg-zinc-200 active:bg-zinc-300 text-zinc-900 disabled:bg-zinc-100 disabled:text-zinc-400 dark:bg-zinc-800 dark:hover:bg-zinc-700 dark:active:bg-zinc-600 dark:text-zinc-100 dark:disabled:bg-zinc-900 dark:disabled:text-zinc-600",
        destructive:
          "bg-red-600 hover:bg-red-700 active:bg-red-800 text-white disabled:bg-red-200 disabled:text-red-700 dark:bg-red-700 dark:hover:bg-red-600 dark:active:bg-red-800 dark:text-white dark:disabled:bg-red-950 dark:disabled:text-red-400",
        outline:
          "bg-white hover:bg-zinc-100 active:bg-zinc-200 text-zinc-900 border border-zinc-200 disabled:bg-zinc-50 disabled:text-zinc-400 disabled:border-zinc-200 dark:bg-zinc-950 dark:hover:bg-zinc-900 dark:active:bg-zinc-800 dark:text-zinc-100 dark:border-zinc-800 dark:disabled:bg-zinc-900 dark:disabled:text-zinc-600 dark:disabled:border-zinc-800",
        ghost:
          "bg-transparent hover:bg-zinc-100 active:bg-zinc-200 text-zinc-700 disabled:bg-transparent disabled:text-zinc-400 dark:hover:bg-zinc-800 dark:active:bg-zinc-700 dark:text-zinc-200 dark:disabled:bg-transparent dark:disabled:text-zinc-600",
        link:
          "bg-transparent hover:bg-zinc-100/60 active:bg-zinc-200/60 text-zinc-900 disabled:bg-transparent disabled:text-zinc-400 dark:hover:bg-zinc-800/60 dark:active:bg-zinc-700/60 dark:text-zinc-100 dark:disabled:bg-transparent dark:disabled:text-zinc-600",
      },
      size: {
        default: "px-4 py-2 text-sm",
        sm: "px-3 py-1 text-xs",
        lg: "px-6 py-3 text-base",
        icon: "p-2 text-sm",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
);

export type ButtonProps = Omit<CoreButtonProps, "class" | "className" | "size"> &
  VariantProps<typeof buttonVariants> & {
    focused?: BoolInput;
    className?: string;
    class?: string;
    children?: DrakiChild;
    [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
    [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
  };

/** Shadcn-style native Button primitive with CVA variants, disabled visual/interaction gating, focus ring, and dark/light support. */
export function Button({
  variant,
  size,
  disabled,
  focused,
  onClick,
  onPress,
  className,
  class: klass,
  children,
  ...rest
}: ButtonProps) {
  const isStaticDisabled = disabled === true;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <CoreButton
      {...rest}
      role={rest.role ?? "button"}
      disabled={disabled}
      onClick={isStaticDisabled ? undefined : onClick}
      onPress={isStaticDisabled ? undefined : onPress}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(buttonVariants({ variant, size }), className, klass)}
    >
      {children}
    </CoreButton>
  );
}

export type NavButtonProps = Omit<LinkProps, "class" | "className" | "size"> &
  VariantProps<typeof buttonVariants> & {
    disabled?: BoolInput;
    focused?: BoolInput;
    className?: string;
    class?: string;
    children?: DrakiChild;
    [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
    [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
  };

/** Shadcn-style navigation Link styled with buttonVariants and disabled navigation gating. */
export function NavButton({
  variant = "ghost",
  size = "sm",
  disabled,
  focused,
  href,
  replace,
  back,
  forward,
  className,
  class: klass,
  children,
  ...rest
}: NavButtonProps) {
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;
  const mergedClass = cn(buttonVariants({ variant, size }), className, klass);

  if (disabled === true) {
    return (
      <CoreButton
        {...rest}
        role={rest.role ?? "link"}
        disabled={true}
        aria-disabled={rest["aria-disabled"] ?? true}
        data-disabled={rest["data-disabled"] ?? true}
        {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
        class={mergedClass}
      >
        {children}
      </CoreButton>
    );
  }

  const linkNode = (
    <Link
      {...rest}
      href={href}
      replace={replace}
      back={back}
      forward={forward}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={mergedClass}
    >
      {children}
    </Link>
  );

  if (disabled !== undefined && disabled !== false) {
    return (
      <Show when={disabled as BoolExpr} fallback={linkNode}>
        <CoreButton
          {...rest}
          role={rest.role ?? "link"}
          disabled={true}
          aria-disabled={true}
          data-disabled={true}
          {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
          class={mergedClass}
        >
          {children}
        </CoreButton>
      </Show>
    );
  }

  return linkNode;
}
