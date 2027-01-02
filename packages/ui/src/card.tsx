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
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

export function Card({ role, className, class: klass, children, ...rest }: CardProps) {
  return (
    <Container
      {...rest}
      {...(role !== undefined ? { role } : {})}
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

export function CardHeader({ role, className, class: klass, children, ...rest }: CardProps) {
  return (
    <Column
      {...rest}
      {...(role !== undefined ? { role } : {})}
      class={cn("w-full p-5 gap-1", className, klass)}
    >
      {children}
    </Column>
  );
}

export function CardTitle({ role, className, class: klass, children, ...rest }: CardProps) {
  return (
    <Text
      {...rest}
      {...(role !== undefined ? { role } : {})}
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

export function CardDescription({ role, className, class: klass, children, ...rest }: CardProps) {
  return (
    <Text
      {...rest}
      {...(role !== undefined ? { role } : {})}
      class={cn("text-xs text-zinc-600 dark:text-zinc-400", className, klass)}
    >
      {children}
    </Text>
  );
}

export function CardContent({ role, className, class: klass, children, ...rest }: CardProps) {
  return (
    <Column
      {...rest}
      {...(role !== undefined ? { role } : {})}
      class={cn("w-full px-5 pb-5 gap-3", className, klass)}
    >
      {children}
    </Column>
  );
}

export function CardFooter({ role, className, class: klass, children, ...rest }: CardProps) {
  return (
    <Row
      {...rest}
      {...(role !== undefined ? { role } : {})}
      class={cn("w-full px-5 pb-5 gap-2 items-center", className, klass)}
    >
      {children}
    </Row>
  );
}
