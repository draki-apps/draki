/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Link,
  Row,
  Spacer,
  Text,
  type BoolInput,
  type DrakiChild,
  type EventHandler,
} from "@draki/core";
import { GpuiButton, GpuiTab, GpuiTabBar } from "@draki/gpui-core";
import { cn } from "./utils.ts";

export interface KitTabsProps {
  id?: string;
  variant?: "pill" | "segmented" | "underline" | "outline";
  className?: string;
  children?: DrakiChild;
}

/** Recessed iOS 26 Liquid Glass pill track for segmented mode controls. */
export function KitTabs({
  id,
  variant = "segmented",
  className,
  children,
}: KitTabsProps) {
  return (
    <GpuiTabBar
      id={id}
      variant={variant}
      class={cn(
        "p-0.5 gap-0.5 rounded-full bg-[#101213]/7 border border-[#151618]/6 dark:bg-white/11 dark:border-white/10",
        className,
      )}
    >
      {children}
    </GpuiTabBar>
  );
}

export interface KitTabTriggerProps {
  active?: BoolInput;
  disabled?: BoolInput;
  onClick?: EventHandler;
  className?: string;
  children?: DrakiChild;
  "data-testid"?: string;
}

/** Interactive tab trigger with lifted monochrome Liquid Glass lens active state. */
export function KitTabTrigger({
  active = false,
  disabled,
  onClick,
  className,
  children,
  "data-testid": testId,
}: KitTabTriggerProps) {
  return (
    <GpuiTab
      disabled={disabled}
      onClick={onClick}
      data-active={active}
      data-testid={testId}
      class={cn(
        "px-3.5 py-1 rounded-full text-xs font-medium transition-colors duration-200",
        "bg-transparent hover:bg-white/45 text-[#5a5c60] dark:hover:bg-white/8 dark:text-[#97989b]",
        "data-[active]:bg-white data-[active]:text-[#0d0e10] data-[active]:shadow-sm dark:data-[active]:bg-white/16 dark:data-[active]:text-[#f2f3f5]",
        className,
      )}
    >
      {children}
    </GpuiTab>
  );
}

export interface KitSidebarItemProps {
  href?: string;
  onClick?: EventHandler;
  icon?: DrakiChild;
  trailing?: DrakiChild;
  active?: BoolInput;
  className?: string;
  children?: DrakiChild;
  "data-testid"?: string;
}

/** Rounded-full iOS 26 sidebar navigation row with translucent accent pill on active selection. */
export function KitSidebarItem({
  href,
  onClick,
  icon,
  trailing,
  active = false,
  className,
  children,
  "data-testid": testId,
}: KitSidebarItemProps) {
  const itemClass = cn(
    "w-full px-3 py-2 rounded-full text-[13px] font-medium transition-colors duration-200",
    "bg-transparent hover:bg-[#101213]/5 text-[#101213] dark:hover:bg-white/8 dark:text-[#f2f3f5]",
    "data-[active]:bg-[#006cec]/12 data-[active]:text-[#005cd4] dark:data-[active]:bg-[#1e89fd]/20 dark:data-[active]:text-[#66b1ff]",
    className,
  );

  const inner = (
    <Row class="w-full gap-2.5 items-center">
      {icon ? icon : null}
      <Text data-active={active} class="text-[13px] font-medium">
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
    <GpuiButton variant="ghost" onClick={onClick} data-active={active} data-testid={testId} class={itemClass}>
      {inner}
    </GpuiButton>
  );
}

/** Breadcrumb trail container. */
export function KitBreadcrumb({
  className,
  children,
}: {
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <Row class={cn("gap-1.5 items-center flex-wrap", className)}>
      {children}
    </Row>
  );
}

/** Breadcrumb item (renders a router `<Link>` when `href` is given, or styled `<Text>`). */
export function KitBreadcrumbItem({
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
          "px-1.5 py-0.5 rounded-full text-[13px] font-medium bg-transparent hover:bg-[#101213]/6 text-[#5a5c60] dark:hover:bg-white/10 dark:text-[#97989b]",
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
          ? "text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
          : "text-[13px] font-medium text-[#5a5c60] dark:text-[#97989b]",
        className,
      )}
    >
      {children}
    </Text>
  );
}

/** Subtle breadcrumb slash separator. */
export function KitBreadcrumbSeparator() {
  return <Text class="text-[13px] text-[#5a5c60]/45 dark:text-[#97989b]/45">/</Text>;
}
