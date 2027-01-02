/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import { cva, type VariantProps } from "class-variance-authority";
import {
  Button as CoreButton,
  Link,
  type BoolInput,
  type ButtonProps as CoreButtonProps,
  type DrakiChild,
  type LinkProps,
  type NumInput,
  type StrInput,
} from "@draki/core";
import { cn } from "./utils.ts";

export const buttonVariants = cva(
  "rounded-md text-sm font-medium transition-colors duration-200",
  {
    variants: {
      variant: {
        default:
          "bg-zinc-900 hover:bg-zinc-800 active:bg-zinc-950 text-zinc-50 dark:bg-zinc-100 dark:hover:bg-zinc-200 dark:active:bg-zinc-300 dark:text-zinc-900",
        secondary:
          "bg-zinc-100 hover:bg-zinc-200 active:bg-zinc-300 text-zinc-900 dark:bg-zinc-800 dark:hover:bg-zinc-700 dark:active:bg-zinc-600 dark:text-zinc-100",
        destructive:
          "bg-red-600 hover:bg-red-500 active:bg-red-700 text-white dark:bg-red-700 dark:hover:bg-red-600 dark:active:bg-red-800",
        outline:
          "bg-white hover:bg-zinc-100 active:bg-zinc-200 text-zinc-900 border border-zinc-200 dark:bg-zinc-950 dark:hover:bg-zinc-900 dark:active:bg-zinc-800 dark:text-zinc-100 dark:border-zinc-800",
        ghost:
          "bg-transparent hover:bg-zinc-100 active:bg-zinc-200 text-zinc-700 dark:hover:bg-zinc-800 dark:active:bg-zinc-700 dark:text-zinc-300",
        link:
          "bg-transparent hover:bg-zinc-100/60 active:bg-zinc-200/60 text-zinc-900 dark:hover:bg-zinc-800/60 dark:active:bg-zinc-700/60 dark:text-zinc-100",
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
    className?: string;
    class?: string;
    children?: DrakiChild;
    [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
    [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
  };

/** Shadcn-style native Button primitive with CVA variants & dark/light support. */
export function Button({
  variant,
  size,
  className,
  class: klass,
  children,
  ...rest
}: ButtonProps) {
  return (
    <CoreButton
      class={cn(buttonVariants({ variant, size }), className, klass)}
      {...rest}
    >
      {children}
    </CoreButton>
  );
}

export type NavButtonProps = Omit<LinkProps, "class" | "className" | "size"> &
  VariantProps<typeof buttonVariants> & {
    className?: string;
    class?: string;
    children?: DrakiChild;
    [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
    [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
  };

/** Shadcn-style navigation Link styled with buttonVariants. */
export function NavButton({
  variant = "ghost",
  size = "sm",
  className,
  class: klass,
  children,
  ...rest
}: NavButtonProps) {
  return (
    <Link
      class={cn(buttonVariants({ variant, size }), className, klass)}
      {...rest}
    >
      {children}
    </Link>
  );
}
