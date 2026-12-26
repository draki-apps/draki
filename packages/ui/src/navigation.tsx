/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  FiChevronRight } from "react-icons/fi";
import { Link,
  type BoolInput,
  type StrInput,
  type DrakiChild } from "@draki/core";
import {
  Button as CoreButton,
  Column,
  Container,
  Divider,
  Row,
  Spacer,
  Text,
  type EventHandler,
} from "@draki/core";
import { cn } from "./utils.ts";

export function Breadcrumb({
  className,
  children,
}: {
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <Row class={cn("gap-1 items-center flex-wrap", className)}>
      {children}
    </Row>
  );
}

export function BreadcrumbItem({
  href,
  current = false,
  className,
  children,
}: {
  href?: string;
  current?: boolean;
  className?: string;
  children?: DrakiChild;
}) {
  if (href) {
    return (
      <Link
        href={href}
        class={cn(
          "px-1.5 py-0.5 rounded text-xs font-medium bg-transparent hover:bg-zinc-100 text-zinc-500 dark:hover:bg-zinc-800 dark:text-zinc-400 transition-colors duration-200",
          className,
        )}
      >
        {children}
      </Link>
    );
  }
  return (
    <Text
      class={cn(
        current
          ? "text-xs font-semibold text-zinc-900 dark:text-zinc-100"
          : "text-xs font-medium text-zinc-500 dark:text-zinc-400",
        className,
      )}
    >
      {children}
    </Text>
  );
}

export function BreadcrumbSeparator() {
  return <FiChevronRight className="size-3 text-zinc-400 dark:text-zinc-600" />;
}

export function Tabs({
  className,
  children,
}: {
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <Container
      class={cn(
        "p-1 rounded-lg bg-zinc-100 border border-zinc-200 dark:bg-zinc-900 dark:border-zinc-800",
        className,
      )}
    >
      <Row class="gap-1 items-center">{children}</Row>
    </Container>
  );
}

export function TabTrigger({
  active = false,
  onClick,
  className,
  children,
  "data-testid": testId,
}: {
  active?: BoolInput;
  onClick?: EventHandler;
  className?: string;
  children?: DrakiChild;
  "data-testid"?: string;
}) {
  return (
    <CoreButton
      onClick={onClick}
      data-active={active}
      data-testid={testId}
      class={cn(
        "px-3 py-1 rounded-md text-xs font-medium transition-colors duration-200",
        "bg-transparent hover:bg-zinc-200/60 text-zinc-600 dark:hover:bg-zinc-800/60 dark:text-zinc-400",
        "data-[active]:bg-white data-[active]:text-zinc-950 data-[active]:shadow-sm dark:data-[active]:bg-zinc-800 dark:data-[active]:text-zinc-50",
        className,
      )}
    >
      {children}
    </CoreButton>
  );
}

export function Sidebar({
  className,
  children,
}: {
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <Row class="h-full">
      <Container
        class={cn(
          "w-64 h-full bg-zinc-50 dark:bg-zinc-950 transition-colors duration-200",
          className,
        )}
      >
        <Column class="w-full h-full">{children}</Column>
      </Container>
      <Divider orientation="vertical" />
    </Row>
  );
}

export function SidebarHeader({
  className,
  children,
}: {
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <Column class="w-full">
      <Container class={cn("w-full px-4 py-3", className)}>
        {children}
      </Container>
      <Divider />
    </Column>
  );
}

export function SidebarSection({
  title,
  action,
  className,
  children,
}: {
  title: StrInput;
  action?: DrakiChild;
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <Column class={cn("w-full px-3 py-2 gap-1", className)}>
      <Row class="w-full px-2 py-1 items-center">
        <Text class="text-xs font-semibold text-zinc-500 dark:text-zinc-400">
          {title}
        </Text>
        <Spacer />
        {action ? action : null}
      </Row>
      {children}
    </Column>
  );
}

export function SidebarItem({
  href,
  onClick,
  icon,
  trailing,
  active = false,
  className,
  children,
  "data-testid": testId,
}: {
  href?: string;
  onClick?: EventHandler;
  icon?: DrakiChild;
  trailing?: DrakiChild;
  active?: BoolInput;
  className?: string;
  children?: DrakiChild;
  "data-testid"?: string;
}) {
  const itemClass = cn(
    "w-full px-2 py-1.5 rounded-md text-xs font-medium transition-colors duration-200",
    "bg-transparent hover:bg-zinc-200/50 text-zinc-700 dark:hover:bg-zinc-900 dark:text-zinc-300",
    "data-[active]:bg-zinc-200/80 data-[active]:text-zinc-950 dark:data-[active]:bg-zinc-800 dark:data-[active]:text-zinc-50",
    className,
  );

  const inner = (
    <Row class="w-full gap-2 items-center">
      {icon ? icon : null}
      <Text data-active={active} class="text-xs font-medium">
        {children}
      </Text>
      <Spacer />
      {trailing ? trailing : null}
    </Row>
  );

  if (href) {
    return (
      <Link href={href} data-active={active} data-testid={testId} class={itemClass}>
        {inner}
      </Link>
    );
  }
  return (
    <CoreButton onClick={onClick} data-active={active} data-testid={testId} class={itemClass}>
      {inner}
    </CoreButton>
  );
}

export function SidebarFooter({
  className,
  children,
}: {
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <Column class="w-full">
      <Divider />
      <Container class={cn("w-full px-3 py-3", className)}>
        {children}
      </Container>
    </Column>
  );
}
