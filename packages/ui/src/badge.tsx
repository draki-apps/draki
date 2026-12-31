/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  cva,
  type VariantProps } from "class-variance-authority";
import { type BoolInput,
  type NumInput,
  type StrInput,
  type DrakiChild } from "@draki/core";
import { Column,
  Container,
  Divider,
  Row,
  Text,
} from "@draki/core";
import { cn } from "./utils.ts";

const badgeBoxVariants = cva(
  "px-2 py-0.5 rounded-full border transition-colors duration-200",
  {
    variants: {
      variant: {
        default:
          "bg-zinc-900 border-zinc-900 text-zinc-50 dark:bg-zinc-100 dark:border-zinc-100 dark:text-zinc-900",
        secondary:
          "bg-zinc-100 border-zinc-200 text-zinc-800 dark:bg-zinc-800 dark:border-zinc-700 dark:text-zinc-200",
        destructive:
          "bg-red-500/15 border-red-500/30 text-red-700 dark:bg-red-500/20 dark:border-red-500/40 dark:text-red-300",
        outline:
          "bg-transparent border-zinc-300 text-zinc-700 dark:border-zinc-700 dark:text-zinc-300",
        success:
          "bg-emerald-500/15 border-emerald-500/30 text-emerald-700 dark:bg-emerald-500/20 dark:border-emerald-500/40 dark:text-emerald-300",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface BadgeProps extends VariantProps<typeof badgeBoxVariants> {
  className?: string;
  textClassName?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

export function Badge({
  variant = "default",
  className,
  textClassName,
  children,
  ...rest
}: BadgeProps) {
  const outerDataProps: Record<`data-${string}`, BoolInput | StrInput | NumInput | undefined> = {};
  const innerDataProps: Record<`data-${string}`, BoolInput | StrInput | NumInput | undefined> = {};
  const ariaProps: Record<string, BoolInput | StrInput | NumInput | undefined> = {};
  for (const [k, v] of Object.entries(rest)) {
    if (v === undefined) continue;
    if (k.startsWith("aria-")) {
      ariaProps[k] = v as BoolInput | StrInput | NumInput;
      continue;
    }
    if (k.startsWith("data-")) {
      outerDataProps[k as `data-${string}`] = v as BoolInput | StrInput | NumInput;
      if (k !== "data-testid") {
        innerDataProps[k as `data-${string}`] = v as BoolInput | StrInput | NumInput;
      }
    }
  }
  return (
    <Container {...outerDataProps} {...ariaProps} class={cn(badgeBoxVariants({ variant }), className)}>
      <Text {...innerDataProps} class={cn("text-xs font-medium", textClassName)}>
        {children}
      </Text>
    </Container>
  );
}

export function Kbd({ className, children }: { className?: string; children?: DrakiChild }) {
  return (
    <Container
      class={cn(
        "px-1.5 py-0.5 rounded bg-zinc-100 border border-zinc-300 dark:bg-zinc-800 dark:border-zinc-700",
        className,
      )}
    >
      <Text class="text-xs font-medium text-zinc-600 dark:text-zinc-300">
        {children}
      </Text>
    </Container>
  );
}

export function Separator({
  orientation = "horizontal",
  thickness = 1,
}: {
  orientation?: "horizontal" | "vertical";
  thickness?: number;
}) {
  return <Divider orientation={orientation} thickness={thickness} />;
}

const alertVariants = cva(
  "w-full p-4 rounded-lg border transition-colors duration-200",
  {
    variants: {
      variant: {
        default:
          "bg-zinc-50 border-zinc-200 dark:bg-zinc-900 dark:border-zinc-800",
        destructive:
          "bg-red-500/10 border-red-500/30 dark:bg-red-950/50 dark:border-red-800",
        info:
          "bg-blue-500/10 border-blue-500/30 dark:bg-blue-950/50 dark:border-blue-800",
        success:
          "bg-emerald-500/10 border-emerald-500/30 dark:bg-emerald-950/50 dark:border-emerald-800",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface AlertProps extends VariantProps<typeof alertVariants> {
  title?: DrakiChild;
  icon?: DrakiChild;
  className?: string;
  children?: DrakiChild;
}

export function Alert({ variant, title, icon, className, children }: AlertProps) {
  return (
    <Container class={cn(alertVariants({ variant }), className)}>
      <Row class="gap-3 items-start w-full">
        {icon ? icon : null}
        <Column class="gap-1 w-full">
          {title ? (
            <Text class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
              {title}
            </Text>
          ) : null}
          {children}
        </Column>
      </Row>
    </Container>
  );
}
