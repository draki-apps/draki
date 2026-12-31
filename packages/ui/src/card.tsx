/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  type BoolInput,
  type DrakiChild,
  type NumInput,
  type StrInput,
} from "@draki/core";
import { Column, Container, Row, Text } from "@draki/core";
import { cn } from "./utils.ts";

export interface CardProps {
  className?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

export function Card({ className, children, ...rest }: CardProps) {
  return (
    <Container
      {...rest}
      class={cn(
        "rounded-xl bg-white border border-zinc-200 shadow-sm dark:bg-zinc-900 dark:border-zinc-800 transition-colors duration-200",
        className,
      )}
    >
      <Column class="w-full">{children}</Column>
    </Container>
  );
}

export function CardHeader({ className, children }: CardProps) {
  return <Column class={cn("w-full p-5 gap-1", className)}>{children}</Column>;
}

export function CardTitle({ className, children }: CardProps) {
  return (
    <Text
      class={cn(
        "text-base font-semibold text-zinc-950 dark:text-zinc-50",
        className,
      )}
    >
      {children}
    </Text>
  );
}

export function CardDescription({ className, children }: CardProps) {
  return (
    <Text class={cn("text-xs text-zinc-500 dark:text-zinc-400", className)}>
      {children}
    </Text>
  );
}

export function CardContent({ className, children }: CardProps) {
  return <Column class={cn("w-full px-5 pb-5 gap-3", className)}>{children}</Column>;
}

export function CardFooter({ className, children }: CardProps) {
  return (
    <Row class={cn("w-full px-5 pb-5 gap-2 items-center", className)}>
      {children}
    </Row>
  );
}
