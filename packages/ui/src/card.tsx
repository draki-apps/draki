/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Container,
  Row,
  Text,
  type BoolInput,
  type DrakiChild,
  type NumInput,
  type StrInput,
} from "@draki/core";
import { cn } from "./utils.ts";

export interface CardProps {
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

export function Card({ className, class: klass, children, ...rest }: CardProps) {
  return (
    <Container
      {...rest}
      class={cn(
        "rounded-xl bg-white border border-zinc-200 shadow-sm dark:bg-zinc-900 dark:border-zinc-800 transition-colors duration-200",
        className,
        klass,
      )}
    >
      <Column class="w-full">{children}</Column>
    </Container>
  );
}

export function CardHeader({ className, class: klass, children, ...rest }: CardProps) {
  return (
    <Column {...rest} class={cn("w-full p-5 gap-1", className, klass)}>
      {children}
    </Column>
  );
}

export function CardTitle({ className, class: klass, children, ...rest }: CardProps) {
  return (
    <Text
      {...rest}
      class={cn(
        "text-base font-semibold text-zinc-950 dark:text-zinc-50",
        className,
        klass,
      )}
    >
      {children}
    </Text>
  );
}

export function CardDescription({ className, class: klass, children, ...rest }: CardProps) {
  return (
    <Text
      {...rest}
      class={cn("text-xs text-zinc-500 dark:text-zinc-400", className, klass)}
    >
      {children}
    </Text>
  );
}

export function CardContent({ className, class: klass, children, ...rest }: CardProps) {
  return (
    <Column {...rest} class={cn("w-full px-5 pb-5 gap-3", className, klass)}>
      {children}
    </Column>
  );
}

export function CardFooter({ className, class: klass, children, ...rest }: CardProps) {
  return (
    <Row {...rest} class={cn("w-full px-5 pb-5 gap-2 items-center", className, klass)}>
      {children}
    </Row>
  );
}
