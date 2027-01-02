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
  createContext,
  flattenChildList,
  isComponentOf,
  useContext,
  useUiState,
  type BatchableAction,
  type BoolExpr,
  type BoolInput,
  type DrakiChild,
  type EventHandler,
  type RawComponentNode,
  type StrInput,
  type StringSetter,
} from "@draki/core";
import {
  UI_FOCUS_RING_SHADOW,
  batchUnitActions,
  buildCyclicValueExpr,
  cn,
  combineStringSetters,
  hasCallerTextColorClass,
  invokeStringSetter,
  strEquals,
  tryUseShortcut,
  type ExtraHtmlAttrs,
  type StringValueChangeHandler,
} from "./utils.ts";

export interface BreadcrumbProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Breadcrumb({
  role = "navigation",
  className,
  class: klass,
  children,
  ...rest
}: BreadcrumbProps) {
  const ariaLabel =
    rest["aria-label"] !== undefined ? rest["aria-label"] : "Breadcrumb";
  return (
    <Row
      {...rest}
      role={role}
      aria-label={ariaLabel}
      class={cn("gap-1 items-center flex-wrap", className, klass)}
    >
      {children}
    </Row>
  );
}

export interface BreadcrumbItemProps extends ExtraHtmlAttrs {
  href?: string;
  current?: boolean;
  disabled?: BoolInput;
  focused?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function BreadcrumbItem({
  href,
  current = false,
  disabled,
  focused,
  role,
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
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  if (href && disabled !== true) {
    const linkNode = (
      <Link
        {...rest}
        {...(role !== undefined ? { role } : {})}
        {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
        {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
        href={href}
        class={cn(
          "px-1.5 py-0.5 rounded text-xs font-medium bg-transparent hover:bg-zinc-100 text-zinc-600 dark:hover:bg-zinc-800 dark:text-zinc-400 transition-colors duration-200",
          UI_FOCUS_RING_SHADOW,
          className,
          klass,
        )}
      >
        {children}
      </Link>
    );
    if (disabled !== undefined && disabled !== false) {
      return (
        <Show when={disabled as BoolExpr} fallback={linkNode}>
          <Container
            {...rest}
            role={role ?? "link"}
            aria-disabled={true}
            data-disabled={true}
            {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
            class={cn("px-1.5 py-0.5", className, klass)}
          >
            <Text class="text-xs font-medium text-zinc-400 dark:text-zinc-600">
              {children}
            </Text>
          </Container>
        </Show>
      );
    }
    return linkNode;
  }

  return (
    <Text
      {...rest}
      {...(role !== undefined ? { role } : {})}
      {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      class={cn(
        disabled === true
          ? "text-xs font-medium text-zinc-400 dark:text-zinc-600"
          : current
            ? "text-xs font-semibold text-zinc-900 dark:text-zinc-100"
            : "text-xs font-medium text-zinc-600 dark:text-zinc-400",
        className,
        klass,
      )}
    >
      {children}
    </Text>
  );
}

export interface BreadcrumbSeparatorProps extends ExtraHtmlAttrs {
  className?: string;
  class?: string;
}

export function BreadcrumbSeparator({
  className,
  class: klass,
  ...rest
}: BreadcrumbSeparatorProps = {}) {
  return (
    <Container {...rest} role="presentation" aria-hidden={rest["aria-hidden"] ?? true}>
      <FiChevronRight className={cn("size-3 text-zinc-400 dark:text-zinc-500", className, klass)} />
    </Container>
  );
}

interface TabsContextValue {
  readonly active: StrInput;
  readonly setActive?: (next: StrInput) => EventHandler | undefined;
  readonly orientation: "horizontal" | "vertical";
}

const TabsContext = createContext<TabsContextValue | null>(null);

export interface TabsListProps extends ExtraHtmlAttrs {
  orientation?: "horizontal" | "vertical";
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function TabsList({
  orientation,
  role = "tablist",
  className,
  class: klass,
  children,
  ...rest
}: TabsListProps) {
  const tabsCtx = useContext(TabsContext);
  const resolvedOrientation = orientation ?? tabsCtx?.orientation ?? "horizontal";
  const ariaOrientation =
    rest["aria-orientation"] !== undefined
      ? rest["aria-orientation"]
      : resolvedOrientation;
  return (
    <Container
      {...rest}
      role={role}
      aria-orientation={ariaOrientation}
      class={cn(
        "p-1 rounded-lg bg-zinc-100 border border-zinc-200 dark:bg-zinc-900 dark:border-zinc-800",
        className,
        klass,
      )}
    >
      {resolvedOrientation === "vertical" ? (
        <Column class="gap-1 w-full">{children}</Column>
      ) : (
        <Row class="gap-1 items-center">{children}</Row>
      )}
    </Container>
  );
}

function collectEnabledTabValues(children: DrakiChild): string[] {
  const values: string[] = [];
  const visit = (nodes: readonly unknown[]) => {
    for (const item of nodes) {
      if (isComponentOf(item, TabTrigger)) {
        const props = (item as RawComponentNode).props as TabTriggerProps;
        if (
          typeof props.value === "string" &&
          props.value.length > 0 &&
          props.disabled !== true
        ) {
          values.push(props.value);
        }
      } else if (isComponentOf(item, TabsList)) {
        const listProps = (item as RawComponentNode).props as TabsListProps;
        visit(flattenChildList(listProps.children));
      }
    }
  };
  visit(flattenChildList(children));
  return values;
}

export interface TabsProps extends ExtraHtmlAttrs {
  defaultValue?: string;
  value?: StrInput;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  orientation?: "horizontal" | "vertical";
  /** Bind ArrowLeft/ArrowRight (or ArrowUp/ArrowDown), Home, and End across enabled TabTriggers (default: `true`). */
  keyboardNavigation?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Tabs({
  defaultValue,
  value,
  onValueChange,
  orientation = "horizontal",
  keyboardNavigation = true,
  role,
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
        role={role ?? "tablist"}
        aria-orientation={rest["aria-orientation"] ?? orientation}
        class={cn(
          "p-1 rounded-lg bg-zinc-100 border border-zinc-200 dark:bg-zinc-900 dark:border-zinc-800",
          mergedClass,
        )}
      >
        {orientation === "vertical" ? (
          <Column class="gap-1 w-full">{children}</Column>
        ) : (
          <Row class="gap-1 items-center">{children}</Row>
        )}
      </Container>
    );
  }

  let active: StrInput;
  let setActive: TabsContextValue["setActive"];
  if (value !== undefined) {
    active = value;
    setActive = onValueChange
      ? (next: StrInput) => invokeStringSetter(onValueChange as StringValueChangeHandler, next)
      : undefined;
  } else {
    const [tabState, setTabState] = useUiState(defaultValue!, "tab");
    active = tabState;
    setActive = combineStringSetters(
      setTabState,
      onValueChange as StringValueChangeHandler | undefined,
    );
  }

  const enabledValues = collectEnabledTabValues(children);
  if (keyboardNavigation !== false && setActive && enabledValues.length > 0) {
    const nextKey = orientation === "vertical" ? "ArrowDown" : "ArrowRight";
    const prevKey = orientation === "vertical" ? "ArrowUp" : "ArrowLeft";
    if (enabledValues.length >= 2) {
      const nextExpr = buildCyclicValueExpr(enabledValues, active, 1);
      const prevExpr = buildCyclicValueExpr(enabledValues, active, -1);
      if (nextExpr !== undefined) {
        tryUseShortcut(nextKey, setActive(nextExpr), {
          when: keyboardNavigation,
          allowInInput: false,
          description: "Activate next tab",
        });
      }
      if (prevExpr !== undefined) {
        tryUseShortcut(prevKey, setActive(prevExpr), {
          when: keyboardNavigation,
          allowInInput: false,
          description: "Activate previous tab",
        });
      }
    }
    tryUseShortcut("Home", setActive(enabledValues[0]!), {
      when: keyboardNavigation,
      allowInInput: false,
      description: "Activate first tab",
    });
    tryUseShortcut("End", setActive(enabledValues[enabledValues.length - 1]!), {
      when: keyboardNavigation,
      allowInInput: false,
      description: "Activate last tab",
    });
  }

  const flat = flattenChildList(children);
  const hasTabsList = flat.some((c) => isComponentOf(c, TabsList));
  const hasTabContent = flat.some((c) => isComponentOf(c, TabContent));
  const ctxValue: TabsContextValue = { active, setActive, orientation };

  if (hasTabsList) {
    return (
      <TabsContext.Provider value={ctxValue}>
        <Column
          {...rest}
          {...(role !== undefined ? { role } : {})}
          class={cn("w-full gap-2", mergedClass)}
        >
          {children}
        </Column>
      </TabsContext.Provider>
    );
  }

  if (hasTabContent) {
    const triggers = flat.filter((c) => isComponentOf(c, TabTrigger)) as DrakiChild[];
    const others = flat.filter((c) => !isComponentOf(c, TabTrigger)) as DrakiChild[];
    return (
      <TabsContext.Provider value={ctxValue}>
        <Column
          {...rest}
          {...(role !== undefined ? { role } : {})}
          class={cn("w-full gap-2", mergedClass)}
        >
          {triggers.length > 0 ? (
            <TabsList orientation={orientation}>{triggers}</TabsList>
          ) : null}
          {others}
        </Column>
      </TabsContext.Provider>
    );
  }

  const allTriggers =
    flat.length > 0 && flat.every((c) => isComponentOf(c, TabTrigger));
  if (allTriggers) {
    return (
      <TabsContext.Provider value={ctxValue}>
        <TabsList
          {...rest}
          {...(role !== undefined ? { role } : {})}
          orientation={orientation}
          className={mergedClass}
        >
          {children}
        </TabsList>
      </TabsContext.Provider>
    );
  }

  return (
    <TabsContext.Provider value={ctxValue}>
      <Column
        {...rest}
        {...(role !== undefined ? { role } : {})}
        class={cn("w-full gap-2", mergedClass)}
      >
        {children}
      </Column>
    </TabsContext.Provider>
  );
}

export interface TabTriggerProps extends ExtraHtmlAttrs {
  value?: string;
  active?: BoolInput;
  disabled?: BoolInput;
  focused?: BoolInput;
  role?: StrInput;
  onClick?: EventHandler;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function TabTrigger({
  value,
  active,
  disabled,
  focused,
  role = "tab",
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
        ? strEquals(tabsCtx.active, value)
        : false;
  const isStaticDisabled = disabled === true;
  const selectAction =
    !isStaticDisabled && tabsCtx?.setActive && value !== undefined
      ? tabsCtx.setActive(value)
      : undefined;
  const resolvedOnClick = isStaticDisabled
    ? undefined
    : batchUnitActions(selectAction, onClick);
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <CoreButton
      {...rest}
      role={role}
      aria-selected={resolvedActive}
      disabled={disabled}
      onClick={resolvedOnClick}
      data-active={resolvedActive}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(
        "px-3 py-1 rounded-md text-xs font-medium transition-colors duration-200",
        "bg-transparent hover:bg-zinc-200/60 active:bg-zinc-200/90 text-zinc-700 disabled:bg-transparent disabled:text-zinc-400 dark:hover:bg-zinc-800/60 dark:active:bg-zinc-800/90 dark:text-zinc-300 dark:disabled:bg-transparent dark:disabled:text-zinc-600",
        "data-[active]:bg-white data-[active]:text-zinc-950 data-[active]:shadow-sm dark:data-[active]:bg-zinc-800 dark:data-[active]:text-zinc-50",
        UI_FOCUS_RING_SHADOW,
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
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function TabContent({
  value,
  role = "tabpanel",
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
    <Show when={strEquals(tabsCtx.active, value)}>
      <Container {...rest} role={role} class={cn("w-full", className, klass)}>
        {children}
      </Container>
    </Show>
  );
}

interface AccordionContextValue {
  readonly active: StrInput;
  readonly setActive?: (next: StrInput) => EventHandler | undefined;
  readonly collapsible: boolean;
}

const AccordionContext = createContext<AccordionContextValue | null>(null);

function collectEnabledAccordionValues(children: DrakiChild): string[] {
  const values: string[] = [];
  for (const item of flattenChildList(children)) {
    if (isComponentOf(item, AccordionItem)) {
      const props = (item as RawComponentNode).props as unknown as AccordionItemProps;
      if (
        typeof props.value === "string" &&
        props.value.length > 0 &&
        props.disabled !== true
      ) {
        values.push(props.value);
      }
    }
  }
  return values;
}

export interface AccordionProps extends ExtraHtmlAttrs {
  type?: "single" | "multiple";
  defaultValue?: string;
  value?: StrInput;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  collapsible?: boolean;
  /** Bind ArrowDown/ArrowUp/Home/End across enabled single-mode AccordionItems (default: `true`). */
  keyboardNavigation?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Accordion({
  type = "multiple",
  defaultValue,
  value,
  onValueChange,
  collapsible = true,
  keyboardNavigation = true,
  role,
  className,
  class: klass,
  children,
  ...rest
}: AccordionProps) {
  if (type === "single" || defaultValue !== undefined || value !== undefined) {
    let active: StrInput;
    let setActive: AccordionContextValue["setActive"];
    if (value !== undefined) {
      active = value;
      setActive = onValueChange
        ? (next: StrInput) => invokeStringSetter(onValueChange as StringValueChangeHandler, next)
        : undefined;
    } else {
      const [accState, setAccState] = useUiState(defaultValue ?? "", "accordion");
      active = accState;
      setActive = combineStringSetters(
        setAccState,
        onValueChange as StringValueChangeHandler | undefined,
      );
    }

    const enabledValues = collectEnabledAccordionValues(children);
    if (keyboardNavigation !== false && setActive && enabledValues.length > 0) {
      if (enabledValues.length >= 2) {
        const nextExpr = buildCyclicValueExpr(enabledValues, active, 1);
        const prevExpr = buildCyclicValueExpr(enabledValues, active, -1);
        if (nextExpr !== undefined) {
          tryUseShortcut("ArrowDown", setActive(nextExpr), {
            when: keyboardNavigation,
            allowInInput: false,
            description: "Expand next accordion section",
          });
        }
        if (prevExpr !== undefined) {
          tryUseShortcut("ArrowUp", setActive(prevExpr), {
            when: keyboardNavigation,
            allowInInput: false,
            description: "Expand previous accordion section",
          });
        }
      }
      tryUseShortcut("Home", setActive(enabledValues[0]!), {
        when: keyboardNavigation,
        allowInInput: false,
        description: "Expand first accordion section",
      });
      tryUseShortcut("End", setActive(enabledValues[enabledValues.length - 1]!), {
        when: keyboardNavigation,
        allowInInput: false,
        description: "Expand last accordion section",
      });
    }

    return (
      <AccordionContext.Provider value={{ active, setActive, collapsible }}>
        <Column
          {...rest}
          {...(role !== undefined ? { role } : {})}
          class={cn("w-full gap-2", className, klass)}
        >
          {children}
        </Column>
      </AccordionContext.Provider>
    );
  }

  return (
    <Column
      {...rest}
      {...(role !== undefined ? { role } : {})}
      class={cn("w-full gap-2", className, klass)}
    >
      {children}
    </Column>
  );
}

export interface AccordionItemProps extends ExtraHtmlAttrs {
  value?: string;
  title: StrInput;
  titleClassName?: string;
  defaultOpen?: boolean;
  disabled?: BoolInput;
  focused?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function AccordionItem({
  value,
  title,
  titleClassName,
  defaultOpen = false,
  disabled,
  focused,
  role,
  className,
  class: klass,
  children,
  ...rest
}: AccordionItemProps) {
  const accCtx = useContext(AccordionContext);
  const isStaticDisabled = disabled === true;
  let isOpen: BoolInput;
  let onToggle: EventHandler | undefined;

  if (accCtx && value !== undefined) {
    isOpen = strEquals(accCtx.active, value);
    if (!isStaticDisabled && accCtx.setActive) {
      let nextValue: StrInput;
      if (!accCtx.collapsible) {
        nextValue = value;
      } else if (typeof accCtx.active === "string") {
        nextValue = accCtx.active === value ? "" : value;
      } else {
        nextValue = accCtx.active.eq(value).select("", value);
      }
      onToggle = accCtx.setActive(nextValue);
    }
  } else {
    const [open, setOpen] = useUiState(defaultOpen, "open");
    isOpen = open;
    onToggle = isStaticDisabled ? undefined : setOpen.toggle;
  }

  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;
  const callerText = hasCallerTextColorClass(className, klass);
  const defaultTitleColor = cn(
    !callerText.light && "text-zinc-900",
    !callerText.dark && "dark:text-zinc-100",
  );
  const regionLabel =
    typeof title === "string" && title.trim().length > 0 ? title : undefined;

  return (
    <Container
      {...rest}
      {...(role !== undefined ? { role } : {})}
      data-open={isOpen}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      class={cn(
        "w-full rounded-lg border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-950",
        className,
        klass,
      )}
    >
      <Column class="w-full">
        <CoreButton
          disabled={disabled}
          onClick={onToggle}
          aria-expanded={isOpen}
          data-open={isOpen}
          {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
          {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
          {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
          class={cn(
            "w-full px-3 py-2.5 rounded-lg bg-transparent hover:bg-zinc-100 active:bg-zinc-200/70 text-zinc-900 disabled:bg-transparent disabled:text-zinc-400 dark:hover:bg-zinc-900 dark:active:bg-zinc-800/80 dark:text-zinc-100 dark:disabled:bg-transparent dark:disabled:text-zinc-600 text-xs font-semibold transition-colors duration-200",
            UI_FOCUS_RING_SHADOW,
          )}
        >
          <Row class="w-full items-center gap-2">
            <Text
              {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
              class={cn(
                "text-xs font-semibold data-[disabled]:text-zinc-400 dark:data-[disabled]:text-zinc-600",
                defaultTitleColor,
                titleClassName,
              )}
            >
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
          <Container
            role="region"
            {...(regionLabel !== undefined ? { "aria-label": regionLabel } : {})}
            class="w-full px-3 pb-3 pt-1"
          >
            {children}
          </Container>
        </Show>
      </Column>
    </Container>
  );
}

export interface SidebarProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function Sidebar({
  role = "navigation",
  className,
  class: klass,
  children,
  ...rest
}: SidebarProps) {
  return (
    <Row class="h-full">
      <Container
        {...rest}
        role={role}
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
  role,
  className,
  class: klass,
  children,
  ...rest
}: SidebarProps) {
  return (
    <Column class="w-full">
      <Container
        {...rest}
        {...(role !== undefined ? { role } : {})}
        class={cn("w-full px-4 py-3", className, klass)}
      >
        {children}
      </Container>
      <Divider />
    </Column>
  );
}

export interface SidebarSectionProps extends ExtraHtmlAttrs {
  title: StrInput;
  action?: DrakiChild;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function SidebarSection({
  title,
  action,
  role = "group",
  className,
  class: klass,
  children,
  ...rest
}: SidebarSectionProps) {
  return (
    <Column
      {...rest}
      role={role}
      class={cn("w-full px-3 py-2 gap-1", className, klass)}
    >
      <Row class="w-full px-2 py-1 items-center">
        <Text class="text-xs font-semibold text-zinc-600 dark:text-zinc-400 whitespace-nowrap">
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
  focused?: BoolInput;
  role?: StrInput;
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
  focused,
  role,
  className,
  class: klass,
  children,
  ...rest
}: SidebarItemProps) {
  const isStaticDisabled = disabled === true;
  const ariaCurrent =
    rest["aria-current"] !== undefined
      ? rest["aria-current"]
      : active === true
        ? "page"
        : undefined;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  const itemClass = cn(
    "w-full px-2 py-1.5 rounded-md text-xs font-medium transition-colors duration-200",
    "bg-transparent hover:bg-zinc-200/50 active:bg-zinc-200/80 text-zinc-700 disabled:bg-transparent disabled:text-zinc-400 dark:hover:bg-zinc-900 dark:active:bg-zinc-800/80 dark:text-zinc-300 dark:disabled:bg-transparent dark:disabled:text-zinc-600",
    "data-[active]:bg-zinc-200/80 data-[active]:text-zinc-950 dark:data-[active]:bg-zinc-800 dark:data-[active]:text-zinc-50",
    UI_FOCUS_RING_SHADOW,
    className,
    klass,
  );

  const inner = (
    <Row class="w-full gap-2 items-center">
      {icon ? icon : null}
      <Text
        data-active={active}
        {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
        class="text-xs font-medium whitespace-nowrap"
      >
        {children}
      </Text>
      <Spacer />
      {trailing ? trailing : null}
    </Row>
  );

  if (href && !isStaticDisabled) {
    const linkNode = (
      <Link
        {...rest}
        {...(role !== undefined ? { role } : {})}
        {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
        {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
        href={href}
        data-active={active}
        class={itemClass}
      >
        {inner}
      </Link>
    );
    if (disabled !== undefined && disabled !== false) {
      return (
        <Show when={disabled as BoolExpr} fallback={linkNode}>
          <CoreButton
            {...rest}
            role={role ?? "link"}
            disabled={true}
            aria-disabled={true}
            data-disabled={true}
            data-active={active}
            {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
            {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
            class={itemClass}
          >
            {inner}
          </CoreButton>
        </Show>
      );
    }
    return linkNode;
  }

  return (
    <CoreButton
      {...rest}
      {...(role !== undefined ? { role } : {})}
      disabled={disabled}
      onClick={isStaticDisabled ? undefined : onClick}
      data-active={active}
      {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={itemClass}
    >
      {inner}
    </CoreButton>
  );
}

export function SidebarFooter({
  role,
  className,
  class: klass,
  children,
  ...rest
}: SidebarProps) {
  return (
    <Column class="w-full">
      <Divider />
      <Container
        {...rest}
        {...(role !== undefined ? { role } : {})}
        class={cn("w-full px-3 py-3", className, klass)}
      >
        {children}
      </Container>
    </Column>
  );
}
