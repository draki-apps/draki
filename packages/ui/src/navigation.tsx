/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import { FiChevronDown, FiChevronRight } from "react-icons/fi";
import {
  Button as CoreButton,
  Column,
  Container,
  Divider,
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
import { cn } from "./utils.ts";

type ExtraHtmlAttrs = {
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
};

export interface BreadcrumbProps extends ExtraHtmlAttrs {
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Breadcrumb({
  className,
  class: klass,
  children,
  ...rest
}: BreadcrumbProps) {
  return (
    <Row {...rest} class={cn("gap-1 items-center flex-wrap", className, klass)}>
      {children}
    </Row>
  );
}

export interface BreadcrumbItemProps extends ExtraHtmlAttrs {
  href?: string;
  current?: boolean;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function BreadcrumbItem({
  href,
  current = false,
  className,
  class: klass,
  children,
  ...rest
}: BreadcrumbItemProps) {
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
          "px-1.5 py-0.5 rounded text-xs font-medium bg-transparent hover:bg-zinc-100 text-zinc-500 dark:hover:bg-zinc-800 dark:text-zinc-400 transition-colors duration-200",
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
          ? "text-xs font-semibold text-zinc-900 dark:text-zinc-100"
          : "text-xs font-medium text-zinc-500 dark:text-zinc-400",
        className,
        klass,
      )}
    >
      {children}
    </Text>
  );
}

export function BreadcrumbSeparator() {
  return <FiChevronRight className="size-3 text-zinc-400 dark:text-zinc-600" />;
}

interface TabsContextValue {
  readonly active: StrExpr;
  readonly setActive?: StringSetter | ((value: string) => BatchableAction);
}

const TabsContext = createContext<TabsContextValue | null>(null);

export interface TabsListProps extends ExtraHtmlAttrs {
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function TabsList({
  className,
  class: klass,
  children,
  ...rest
}: TabsListProps) {
  return (
    <Container
      {...rest}
      role="tablist"
      class={cn(
        "p-1 rounded-lg bg-zinc-100 border border-zinc-200 dark:bg-zinc-900 dark:border-zinc-800",
        className,
        klass,
      )}
    >
      <Row class="gap-1 items-center">{children}</Row>
    </Container>
  );
}

export interface TabsProps extends ExtraHtmlAttrs {
  defaultValue?: string;
  value?: StrExpr;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Tabs({
  defaultValue,
  value,
  onValueChange,
  className,
  class: klass,
  children,
  ...rest
}: TabsProps) {
  const mergedClass = cn(className, klass) || undefined;
  if (defaultValue === undefined && value === undefined) {
    return (
      <Container
        {...rest}
        role="tablist"
        class={cn(
          "p-1 rounded-lg bg-zinc-100 border border-zinc-200 dark:bg-zinc-900 dark:border-zinc-800",
          mergedClass,
        )}
      >
        <Row class="gap-1 items-center">{children}</Row>
      </Container>
    );
  }

  let active: StrExpr;
  let setActive: TabsContextValue["setActive"];
  if (value !== undefined) {
    active = value;
    setActive = onValueChange;
  } else {
    const [tabState, setTabState] = useUiState(defaultValue!, "tab");
    active = tabState;
    setActive = onValueChange ?? setTabState;
  }

  const flat = flattenChildList(children);
  const hasTabsList = flat.some((c) => isComponentOf(c, TabsList));
  const hasTabContent = flat.some((c) => isComponentOf(c, TabContent));

  if (hasTabsList) {
    return (
      <TabsContext.Provider value={{ active, setActive }}>
        <Column {...rest} class={cn("w-full gap-2", mergedClass)}>
          {children}
        </Column>
      </TabsContext.Provider>
    );
  }

  if (hasTabContent) {
    const triggers = flat.filter((c) => isComponentOf(c, TabTrigger)) as DrakiChild[];
    const others = flat.filter((c) => !isComponentOf(c, TabTrigger)) as DrakiChild[];
    return (
      <TabsContext.Provider value={{ active, setActive }}>
        <Column {...rest} class={cn("w-full gap-2", mergedClass)}>
          {triggers.length > 0 ? <TabsList>{triggers}</TabsList> : null}
          {others}
        </Column>
      </TabsContext.Provider>
    );
  }

  const allTriggers =
    flat.length > 0 && flat.every((c) => isComponentOf(c, TabTrigger));
  if (allTriggers) {
    return (
      <TabsContext.Provider value={{ active, setActive }}>
        <TabsList {...rest} className={mergedClass}>
          {children}
        </TabsList>
      </TabsContext.Provider>
    );
  }

  return (
    <TabsContext.Provider value={{ active, setActive }}>
      <Column {...rest} class={cn("w-full gap-2", mergedClass)}>
        {children}
      </Column>
    </TabsContext.Provider>
  );
}

export interface TabTriggerProps extends ExtraHtmlAttrs {
  value?: string;
  active?: BoolInput;
  disabled?: BoolInput;
  onClick?: EventHandler;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function TabTrigger({
  value,
  active,
  disabled,
  onClick,
  className,
  class: klass,
  children,
  ...rest
}: TabTriggerProps) {
  const tabsCtx = useContext(TabsContext);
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
    <CoreButton
      {...rest}
      role="tab"
      aria-selected={resolvedActive}
      disabled={disabled}
      onClick={resolvedOnClick}
      data-active={resolvedActive}
      class={cn(
        "px-3 py-1 rounded-md text-xs font-medium transition-colors duration-200",
        "bg-transparent hover:bg-zinc-200/60 active:bg-zinc-200/90 text-zinc-600 dark:hover:bg-zinc-800/60 dark:active:bg-zinc-800/90 dark:text-zinc-400",
        "data-[active]:bg-white data-[active]:text-zinc-950 data-[active]:shadow-sm dark:data-[active]:bg-zinc-800 dark:data-[active]:text-zinc-50",
        className,
        klass,
      )}
    >
      {children}
    </CoreButton>
  );
}

export interface TabContentProps extends ExtraHtmlAttrs {
  value: string;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function TabContent({
  value,
  className,
  class: klass,
  children,
  ...rest
}: TabContentProps) {
  const tabsCtx = useContext(TabsContext);
  if (!tabsCtx) {
    throw new StaticEvalError(
      `<TabContent value="${value}"> must be rendered inside <Tabs defaultValue="..." /> or <Tabs value={...} />.`,
      { tag: "TabContent" },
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

interface AccordionContextValue {
  readonly active: StrExpr;
  readonly setActive?: StringSetter | ((value: string) => BatchableAction);
}

const AccordionContext = createContext<AccordionContextValue | null>(null);

export interface AccordionProps extends ExtraHtmlAttrs {
  type?: "single" | "multiple";
  defaultValue?: string;
  value?: StrExpr;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Accordion({
  type = "multiple",
  defaultValue,
  value,
  onValueChange,
  className,
  class: klass,
  children,
  ...rest
}: AccordionProps) {
  if (type === "single" || defaultValue !== undefined || value !== undefined) {
    let active: StrExpr;
    let setActive: AccordionContextValue["setActive"];
    if (value !== undefined) {
      active = value;
      setActive = onValueChange;
    } else {
      const [accState, setAccState] = useUiState(defaultValue ?? "", "accordion");
      active = accState;
      setActive = onValueChange ?? setAccState;
    }
    return (
      <AccordionContext.Provider value={{ active, setActive }}>
        <Column {...rest} class={cn("w-full gap-2", className, klass)}>
          {children}
        </Column>
      </AccordionContext.Provider>
    );
  }

  return (
    <Column {...rest} class={cn("w-full gap-2", className, klass)}>
      {children}
    </Column>
  );
}

export interface AccordionItemProps extends ExtraHtmlAttrs {
  value?: string;
  title: StrInput;
  defaultOpen?: boolean;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function AccordionItem({
  value,
  title,
  defaultOpen = false,
  className,
  class: klass,
  children,
  ...rest
}: AccordionItemProps) {
  const accCtx = useContext(AccordionContext);
  let isOpen: BoolInput;
  let onToggle: EventHandler | undefined;

  if (accCtx && value !== undefined) {
    isOpen = accCtx.active.eq(value);
    if (accCtx.setActive) {
      const nextValue = accCtx.active.eq(value).select("", value);
      onToggle = (accCtx.setActive as (next: StrInput) => EventHandler)(nextValue);
    }
  } else {
    const [open, setOpen] = useUiState(defaultOpen, "open");
    isOpen = open;
    onToggle = setOpen.toggle;
  }

  return (
    <Container
      {...rest}
      data-open={isOpen}
      class={cn(
        "w-full rounded-lg border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-950",
        className,
        klass,
      )}
    >
      <Column class="w-full">
        <CoreButton
          onClick={onToggle}
          aria-expanded={isOpen}
          data-open={isOpen}
          class="w-full px-3 py-2.5 rounded-lg bg-transparent hover:bg-zinc-100 active:bg-zinc-200/70 text-zinc-900 dark:hover:bg-zinc-900 dark:active:bg-zinc-800/80 dark:text-zinc-100 text-xs font-semibold transition-colors duration-200"
        >
          <Row class="w-full items-center gap-2">
            <Text class="text-xs font-semibold text-zinc-900 dark:text-zinc-100">
              {title}
            </Text>
            <Spacer />
            <Show
              when={isOpen}
              fallback={
                <FiChevronRight className="size-3.5 text-zinc-500 dark:text-zinc-400" />
              }
            >
              <FiChevronDown className="size-3.5 text-zinc-500 dark:text-zinc-400" />
            </Show>
          </Row>
        </CoreButton>
        <Show when={isOpen}>
          <Container class="w-full px-3 pb-3 pt-1">{children}</Container>
        </Show>
      </Column>
    </Container>
  );
}

export interface SidebarProps extends ExtraHtmlAttrs {
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Sidebar({
  className,
  class: klass,
  children,
  ...rest
}: SidebarProps) {
  return (
    <Row class="h-full">
      <Container
        {...rest}
        class={cn(
          "w-64 h-full bg-zinc-50 dark:bg-zinc-950 transition-colors duration-200",
          className,
          klass,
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
  class: klass,
  children,
  ...rest
}: SidebarProps) {
  return (
    <Column class="w-full">
      <Container {...rest} class={cn("w-full px-4 py-3", className, klass)}>
        {children}
      </Container>
      <Divider />
    </Column>
  );
}

export interface SidebarSectionProps extends ExtraHtmlAttrs {
  title: StrInput;
  action?: DrakiChild;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function SidebarSection({
  title,
  action,
  className,
  class: klass,
  children,
  ...rest
}: SidebarSectionProps) {
  return (
    <Column {...rest} class={cn("w-full px-3 py-2 gap-1", className, klass)}>
      <Row class="w-full px-2 py-1 items-center">
        <Text class="text-xs font-semibold text-zinc-500 dark:text-zinc-400 whitespace-nowrap">
          {title}
        </Text>
        <Spacer />
        {action ? action : null}
      </Row>
      {children}
    </Column>
  );
}

export interface SidebarItemProps extends ExtraHtmlAttrs {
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

export function SidebarItem({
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
}: SidebarItemProps) {
  const itemClass = cn(
    "w-full px-2 py-1.5 rounded-md text-xs font-medium transition-colors duration-200",
    "bg-transparent hover:bg-zinc-200/50 active:bg-zinc-200/80 text-zinc-700 dark:hover:bg-zinc-900 dark:active:bg-zinc-800/80 dark:text-zinc-300",
    "data-[active]:bg-zinc-200/80 data-[active]:text-zinc-950 dark:data-[active]:bg-zinc-800 dark:data-[active]:text-zinc-50",
    className,
    klass,
  );

  const inner = (
    <Row class="w-full gap-2 items-center">
      {icon ? icon : null}
      <Text data-active={active} class="text-xs font-medium whitespace-nowrap">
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
    <CoreButton
      {...rest}
      disabled={disabled}
      onClick={onClick}
      data-active={active}
      class={itemClass}
    >
      {inner}
    </CoreButton>
  );
}

export function SidebarFooter({
  className,
  class: klass,
  children,
  ...rest
}: SidebarProps) {
  return (
    <Column class="w-full">
      <Divider />
      <Container {...rest} class={cn("w-full px-3 py-3", className, klass)}>
        {children}
      </Container>
    </Column>
  );
}
