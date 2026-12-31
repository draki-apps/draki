/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  FiChevronDown,
  FiChevronRight,
} from "react-icons/fi";
import {
  Button as CoreButton,
  Column,
  Container,
  DRAKI_COMPONENT_SYMBOL,
  Divider,
  Link,
  Row,
  Show,
  Spacer,
  StaticEvalError,
  Text,
  batch,
  createContext,
  useContext,
  useUiState,
  type BatchableAction,
  type BoolInput,
  type DrakiChild,
  type EventHandler,
  type NumInput,
  type RawComponentNode,
  type StrExpr,
  type StrInput,
  type StringSetter,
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

interface TabsContextValue {
  readonly active: StrExpr;
  readonly setActive?: StringSetter | ((value: string) => BatchableAction);
}

const TabsContext = createContext<TabsContextValue | null>(null);

function isComponentOf(node: unknown, target: unknown): node is RawComponentNode {
  return (
    typeof node === "object" &&
    node !== null &&
    (node as Record<symbol, unknown>)[DRAKI_COMPONENT_SYMBOL] === true &&
    (node as RawComponentNode).type === target
  );
}

function flattenChildList(children: DrakiChild, out: unknown[] = []): unknown[] {
  if (children === null || children === undefined || typeof children === "boolean") return out;
  if (Array.isArray(children)) {
    for (const c of children) flattenChildList(c, out);
    return out;
  }
  out.push(children);
  return out;
}

export function TabsList({
  className,
  children,
}: {
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <Container
      role="tablist"
      class={cn(
        "p-1 rounded-lg bg-zinc-100 border border-zinc-200 dark:bg-zinc-900 dark:border-zinc-800",
        className,
      )}
    >
      <Row class="gap-1 items-center">{children}</Row>
    </Container>
  );
}

export function Tabs({
  defaultValue,
  value,
  onValueChange,
  className,
  children,
}: {
  defaultValue?: string;
  value?: StrExpr;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  className?: string;
  children?: DrakiChild;
}) {
  if (defaultValue === undefined && value === undefined) {
    return (
      <Container
        role="tablist"
        class={cn(
          "p-1 rounded-lg bg-zinc-100 border border-zinc-200 dark:bg-zinc-900 dark:border-zinc-800",
          className,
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
        <Column class={cn("w-full gap-2", className)}>{children}</Column>
      </TabsContext.Provider>
    );
  }

  if (hasTabContent) {
    const triggers = flat.filter((c) => isComponentOf(c, TabTrigger)) as DrakiChild[];
    const rest = flat.filter((c) => !isComponentOf(c, TabTrigger)) as DrakiChild[];
    return (
      <TabsContext.Provider value={{ active, setActive }}>
        <Column class={cn("w-full gap-2", className)}>
          {triggers.length > 0 ? <TabsList>{triggers}</TabsList> : null}
          {rest}
        </Column>
      </TabsContext.Provider>
    );
  }

  return (
    <TabsContext.Provider value={{ active, setActive }}>
      <TabsList className={className}>{children}</TabsList>
    </TabsContext.Provider>
  );
}

export function TabTrigger({
  value,
  active,
  onClick,
  className,
  children,
  ...rest
}: {
  value?: string;
  active?: BoolInput;
  onClick?: EventHandler;
  className?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}) {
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
      onClick={resolvedOnClick}
      data-active={resolvedActive}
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

export function TabContent({
  value,
  className,
  children,
  "data-testid": testId,
}: {
  value: string;
  className?: string;
  children?: DrakiChild;
  "data-testid"?: string;
}) {
  const tabsCtx = useContext(TabsContext);
  if (!tabsCtx) {
    throw new StaticEvalError(
      `<TabContent value="${value}"> must be rendered inside <Tabs defaultValue="..." /> or <Tabs value={...} />.`,
      { tag: "TabContent" },
    );
  }
  return (
    <Show when={tabsCtx.active.eq(value)}>
      <Container role="tabpanel" class={cn("w-full", className)} data-testid={testId}>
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

export function Accordion({
  type = "multiple",
  defaultValue,
  value,
  onValueChange,
  className,
  children,
}: {
  type?: "single" | "multiple";
  defaultValue?: string;
  value?: StrExpr;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  className?: string;
  children?: DrakiChild;
}) {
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
        <Column class={cn("w-full gap-2", className)}>{children}</Column>
      </AccordionContext.Provider>
    );
  }

  return <Column class={cn("w-full gap-2", className)}>{children}</Column>;
}

export function AccordionItem({
  value,
  title,
  defaultOpen = false,
  className,
  children,
  "data-testid": testId,
}: {
  value?: string;
  title: StrInput;
  defaultOpen?: boolean;
  className?: string;
  children?: DrakiChild;
  "data-testid"?: string;
}) {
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
      data-open={isOpen}
      data-testid={testId}
      class={cn(
        "w-full rounded-lg border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-950",
        className,
      )}
    >
      <Column class="w-full">
        <CoreButton
          onClick={onToggle}
          aria-expanded={isOpen}
          data-open={isOpen}
          class="w-full px-3 py-2.5 rounded-lg bg-transparent hover:bg-zinc-100 text-zinc-900 dark:hover:bg-zinc-900 dark:text-zinc-100 text-xs font-semibold transition-colors duration-200"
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
