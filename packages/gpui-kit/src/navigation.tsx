/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Container,
  Link,
  Row,
  Show,
  Spacer,
  StaticEvalError,
  Text,
  batch,
  createContext,
  flattenChildList,
  isComponentOf,
  useContext,
  useId,
  useUiState,
  type BatchableAction,
  type BoolInput,
  type DrakiChild,
  type EventHandler,
  type NumInput,
  type StrExpr,
  type StrInput,
  type StringSetter,
} from "@draki/core";
import { GpuiButton, GpuiTab, GpuiTabBar } from "@draki/gpui-core";
import { cn } from "./utils.ts";

type ExtraHtmlAttrs = {
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
};

interface KitTabsContextValue {
  readonly active: StrExpr;
  readonly setActive?: StringSetter | ((value: string) => BatchableAction);
}

const KitTabsContext = createContext<KitTabsContextValue | null>(null);

export interface KitTabsProps extends ExtraHtmlAttrs {
  id?: string;
  variant?: "pill" | "segmented" | "underline" | "outline";
  defaultValue?: string;
  value?: StrExpr;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export interface KitTabsListProps extends ExtraHtmlAttrs {
  id?: string;
  variant?: "pill" | "segmented" | "underline" | "outline";
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitTabsList({
  id,
  variant = "segmented",
  className,
  class: klass,
  children,
  ...rest
}: KitTabsListProps) {
  return (
    <GpuiTabBar
      {...rest}
      id={id}
      variant={variant}
      role="tablist"
      class={cn(
        "p-0.5 gap-0.5 rounded-full bg-[#101213]/7 border border-[#151618]/6 dark:bg-white/11 dark:border-white/10",
        className,
        klass,
      )}
    >
      {children}
    </GpuiTabBar>
  );
}

function resolveOptionalTabsId(id: string | undefined): string | undefined {
  if (id !== undefined) return id;
  try {
    return useId("tabs");
  } catch (err) {
    if (
      err instanceof StaticEvalError &&
      err.message.includes("compile-time component evaluation")
    ) {
      return undefined;
    }
    throw err;
  }
}

/** Recessed iOS 26 Liquid Glass pill track for segmented mode controls. */
export function KitTabs({
  id,
  variant = "segmented",
  defaultValue,
  value,
  onValueChange,
  className,
  class: klass,
  children,
  ...rest
}: KitTabsProps) {
  const resolvedId = resolveOptionalTabsId(id);
  const mergedClass = cn(className, klass) || undefined;
  if (defaultValue === undefined && value === undefined) {
    return (
      <GpuiTabBar
        {...rest}
        id={resolvedId}
        variant={variant}
        role="tablist"
        class={cn(
          "p-0.5 gap-0.5 rounded-full bg-[#101213]/7 border border-[#151618]/6 dark:bg-white/11 dark:border-white/10",
          mergedClass,
        )}
      >
        {children}
      </GpuiTabBar>
    );
  }

  let active: StrExpr;
  let setActive: KitTabsContextValue["setActive"];
  if (value !== undefined) {
    active = value;
    setActive = onValueChange;
  } else {
    const [tabState, setTabState] = useUiState(defaultValue!, "tab");
    active = tabState;
    setActive = onValueChange ?? setTabState;
  }

  const flat = flattenChildList(children);
  const hasList = flat.some((c) => isComponentOf(c, KitTabsList));
  const hasContent = flat.some((c) => isComponentOf(c, KitTabContent));

  if (hasList) {
    return (
      <KitTabsContext.Provider value={{ active, setActive }}>
        <Column {...rest} class={cn("w-full gap-2", mergedClass)}>
          {children}
        </Column>
      </KitTabsContext.Provider>
    );
  }

  if (hasContent) {
    const triggers = flat.filter((c) => isComponentOf(c, KitTabTrigger)) as DrakiChild[];
    const others = flat.filter((c) => !isComponentOf(c, KitTabTrigger)) as DrakiChild[];
    return (
      <KitTabsContext.Provider value={{ active, setActive }}>
        <Column {...rest} class={cn("w-full gap-2", mergedClass)}>
          {triggers.length > 0 ? (
            <KitTabsList id={resolvedId} variant={variant}>
              {triggers}
            </KitTabsList>
          ) : null}
          {others}
        </Column>
      </KitTabsContext.Provider>
    );
  }

  const allTriggers =
    flat.length > 0 && flat.every((c) => isComponentOf(c, KitTabTrigger));
  if (allTriggers) {
    return (
      <KitTabsContext.Provider value={{ active, setActive }}>
        <KitTabsList
          {...rest}
          id={resolvedId}
          variant={variant}
          className={mergedClass}
        >
          {children}
        </KitTabsList>
      </KitTabsContext.Provider>
    );
  }

  return (
    <KitTabsContext.Provider value={{ active, setActive }}>
      <Column {...rest} class={cn("w-full gap-2", mergedClass)}>
        {children}
      </Column>
    </KitTabsContext.Provider>
  );
}

export interface KitTabTriggerProps extends ExtraHtmlAttrs {
  value?: string;
  active?: BoolInput;
  disabled?: BoolInput;
  onClick?: EventHandler;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Interactive tab trigger with lifted monochrome Liquid Glass lens active state. */
export function KitTabTrigger({
  value,
  active,
  disabled,
  onClick,
  className,
  class: klass,
  children,
  ...rest
}: KitTabTriggerProps) {
  const tabsCtx = useContext(KitTabsContext);
  const resolvedActive: BoolInput =
    active !== undefined
      ? active
      : tabsCtx && value !== undefined
        ? tabsCtx.active.eq(value)
        : false;
  const selectAction =
    tabsCtx?.setActive && value !== undefined ? tabsCtx.setActive(value) : undefined;
  const resolvedOnClick: EventHandler | undefined =
    selectAction && onClick
      ? batch(selectAction, onClick as BatchableAction)
      : ((selectAction ?? onClick) as EventHandler | undefined);

  return (
    <GpuiTab
      {...rest}
      role="tab"
      aria-selected={resolvedActive}
      disabled={disabled}
      onClick={resolvedOnClick}
      data-active={resolvedActive}
      class={cn(
        "px-3.5 py-1 rounded-full text-xs font-medium transition-colors duration-200",
        "bg-transparent hover:bg-white/45 active:bg-white/65 text-[#5a5c60] dark:hover:bg-white/8 dark:active:bg-white/12 dark:text-[#97989b]",
        "data-[active]:bg-white data-[active]:text-[#0d0e10] data-[active]:shadow-sm dark:data-[active]:bg-white/16 dark:data-[active]:text-[#f2f3f5]",
        className,
        klass,
      )}
    >
      {children}
    </GpuiTab>
  );
}

export interface KitTabContentProps extends ExtraHtmlAttrs {
  value: string;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitTabContent({
  value,
  className,
  class: klass,
  children,
  ...rest
}: KitTabContentProps) {
  const tabsCtx = useContext(KitTabsContext);
  if (!tabsCtx) {
    throw new StaticEvalError(
      `<KitTabContent value="${value}"> must be rendered inside <KitTabs defaultValue="..." /> or <KitTabs value={...} />.`,
      { tag: "KitTabContent" },
    );
  }
  return (
    <Show when={tabsCtx.active.eq(value)}>
      <Container {...rest} role="tabpanel" class={cn("w-full", className, klass)}>
        {children}
      </Container>
    </Show>
  );
}

export interface KitSidebarItemProps extends ExtraHtmlAttrs {
  href?: string;
  onClick?: EventHandler;
  icon?: DrakiChild;
  trailing?: DrakiChild;
  active?: BoolInput;
  disabled?: BoolInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Rounded-full iOS 26 sidebar navigation row with translucent accent pill on active selection. */
export function KitSidebarItem({
  href,
  onClick,
  icon,
  trailing,
  active = false,
  disabled,
  className,
  class: klass,
  children,
  ...rest
}: KitSidebarItemProps) {
  const itemClass = cn(
    "w-full px-3 py-2 rounded-full text-[13px] font-medium transition-colors duration-200",
    "bg-transparent hover:bg-[#101213]/5 active:bg-[#101213]/10 text-[#101213] dark:hover:bg-white/8 dark:active:bg-white/14 dark:text-[#f2f3f5]",
    "data-[active]:bg-[#006cec]/12 data-[active]:text-[#005cd4] dark:data-[active]:bg-[#1e89fd]/20 dark:data-[active]:text-[#66b1ff]",
    className,
    klass,
  );

  const inner = (
    <Row class="w-full gap-2.5 items-center">
      {icon ? icon : null}
      <Text data-active={active} class="text-[13px] font-medium whitespace-nowrap">
        {children}
      </Text>
      <Spacer />
      {trailing ? trailing : null}
    </Row>
  );

  if (href) {
    return (
      <Link {...rest} href={href} data-active={active} class={itemClass}>
        {inner}
      </Link>
    );
  }
  return (
    <GpuiButton
      {...rest}
      variant="ghost"
      disabled={disabled}
      onClick={onClick}
      data-active={active}
      class={itemClass}
    >
      {inner}
    </GpuiButton>
  );
}

export interface KitBreadcrumbProps extends ExtraHtmlAttrs {
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Breadcrumb trail container. */
export function KitBreadcrumb({
  className,
  class: klass,
  children,
  ...rest
}: KitBreadcrumbProps) {
  return (
    <Row {...rest} class={cn("gap-1.5 items-center flex-wrap", className, klass)}>
      {children}
    </Row>
  );
}

export interface KitBreadcrumbItemProps extends ExtraHtmlAttrs {
  href?: string;
  current?: boolean;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Breadcrumb item (renders a router `<Link>` when `href` is given, or styled `<Text>`). */
export function KitBreadcrumbItem({
  href,
  current = false,
  className,
  class: klass,
  children,
  ...rest
}: KitBreadcrumbItemProps) {
  const ariaCurrent =
    rest["aria-current"] !== undefined
      ? rest["aria-current"]
      : current
        ? "page"
        : undefined;
  if (href) {
    return (
      <Link
        {...rest}
        {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
        href={href}
        class={cn(
          "px-1.5 py-0.5 rounded-full text-[13px] font-medium bg-transparent hover:bg-[#101213]/6 active:bg-[#101213]/10 text-[#5a5c60] dark:hover:bg-white/10 dark:active:bg-white/15 dark:text-[#97989b]",
          className,
          klass,
        )}
      >
        {children}
      </Link>
    );
  }
  return (
    <Text
      {...rest}
      {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
      class={cn(
        current
          ? "text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
          : "text-[13px] font-medium text-[#5a5c60] dark:text-[#97989b]",
        className,
        klass,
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
