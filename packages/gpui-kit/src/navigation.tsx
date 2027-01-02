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
import { GpuiButton, GpuiGlass, GpuiTab, GpuiTabBar } from "@draki/gpui-core";
import {
  KIT_FOCUS_RING_SHADOW,
  batchUnitActions,
  buildCyclicValueExpr,
  cn,
  combineStringSetters,
  hasCallerTextColorClass,
  invokeStringSetter,
  strEquals,
  tryUseId,
  tryUseShortcut,
  type ExtraHtmlAttrs,
  type StringValueChangeHandler,
} from "./utils.ts";

interface KitTabsContextValue {
  readonly active: StrInput;
  readonly setActive?: (next: StrInput) => EventHandler | undefined;
  readonly orientation: "horizontal" | "vertical";
}

const KitTabsContext = createContext<KitTabsContextValue | null>(null);

export interface KitTabsProps extends ExtraHtmlAttrs {
  id?: string;
  variant?: "pill" | "segmented" | "underline" | "outline";
  defaultValue?: string;
  value?: StrInput;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  orientation?: "horizontal" | "vertical";
  keyboardNavigation?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export interface KitTabsListProps extends ExtraHtmlAttrs {
  id?: string;
  variant?: "pill" | "segmented" | "underline" | "outline";
  orientation?: "horizontal" | "vertical";
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitTabsList({
  id,
  variant = "segmented",
  orientation,
  role = "tablist",
  className,
  class: klass,
  children,
  ...rest
}: KitTabsListProps) {
  const tabsCtx = useContext(KitTabsContext);
  const resolvedOrientation = orientation ?? tabsCtx?.orientation ?? "horizontal";
  const ariaOrientation =
    rest["aria-orientation"] !== undefined
      ? rest["aria-orientation"]
      : resolvedOrientation;
  return (
    <GpuiTabBar
      {...rest}
      id={id}
      variant={variant}
      role={role}
      aria-orientation={ariaOrientation}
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

function collectEnabledKitTabValues(children: DrakiChild): string[] {
  const values: string[] = [];
  const visit = (nodes: readonly unknown[]) => {
    for (const item of nodes) {
      if (isComponentOf(item, KitTabTrigger)) {
        const props = (item as RawComponentNode).props as KitTabTriggerProps;
        if (
          typeof props.value === "string" &&
          props.value.length > 0 &&
          props.disabled !== true
        ) {
          values.push(props.value);
        }
      } else if (isComponentOf(item, KitTabsList)) {
        const listProps = (item as RawComponentNode).props as KitTabsListProps;
        visit(flattenChildList(listProps.children));
      }
    }
  };
  visit(flattenChildList(children));
  return values;
}

/** Recessed iOS 26 Liquid Glass pill track for segmented mode controls. */
export function KitTabs({
  id,
  variant = "segmented",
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
}: KitTabsProps) {
  const mergedClass = cn(className, klass) || undefined;
  const resolvedId = id ?? tryUseId("tabs");
  if (defaultValue === undefined && value === undefined) {
    return (
      <GpuiTabBar
        {...rest}
        id={resolvedId}
        variant={variant}
        role={role ?? "tablist"}
        aria-orientation={rest["aria-orientation"] ?? orientation}
        class={cn(
          "p-0.5 gap-0.5 rounded-full bg-[#101213]/7 border border-[#151618]/6 dark:bg-white/11 dark:border-white/10",
          mergedClass,
        )}
      >
        {children}
      </GpuiTabBar>
    );
  }

  let active: StrInput;
  let setActive: KitTabsContextValue["setActive"];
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

  const enabledValues = collectEnabledKitTabValues(children);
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
  const hasList = flat.some((c) => isComponentOf(c, KitTabsList));
  const hasContent = flat.some((c) => isComponentOf(c, KitTabContent));
  const ctxValue: KitTabsContextValue = { active, setActive, orientation };

  if (hasList) {
    return (
      <KitTabsContext.Provider value={ctxValue}>
        <Column
          {...rest}
          {...(role !== undefined ? { role } : {})}
          class={cn("w-full gap-2", mergedClass)}
        >
          {children}
        </Column>
      </KitTabsContext.Provider>
    );
  }

  if (hasContent) {
    const triggers = flat.filter((c) => isComponentOf(c, KitTabTrigger)) as DrakiChild[];
    const remaining = flat.filter((c) => !isComponentOf(c, KitTabTrigger)) as DrakiChild[];
    return (
      <KitTabsContext.Provider value={ctxValue}>
        <Column
          {...rest}
          {...(role !== undefined ? { role } : {})}
          class={cn("w-full gap-2", mergedClass)}
        >
          {triggers.length > 0 ? (
            <KitTabsList id={resolvedId} variant={variant} orientation={orientation}>
              {triggers}
            </KitTabsList>
          ) : null}
          {remaining}
        </Column>
      </KitTabsContext.Provider>
    );
  }

  const allTriggers =
    flat.length > 0 && flat.every((c) => isComponentOf(c, KitTabTrigger));
  if (allTriggers) {
    return (
      <KitTabsContext.Provider value={ctxValue}>
        <KitTabsList
          {...rest}
          {...(role !== undefined ? { role } : {})}
          id={resolvedId}
          variant={variant}
          orientation={orientation}
          className={mergedClass}
        >
          {children}
        </KitTabsList>
      </KitTabsContext.Provider>
    );
  }

  return (
    <KitTabsContext.Provider value={ctxValue}>
      <Column
        {...rest}
        {...(role !== undefined ? { role } : {})}
        class={cn("w-full gap-2", mergedClass)}
      >
        {children}
      </Column>
    </KitTabsContext.Provider>
  );
}

export interface KitTabTriggerProps extends ExtraHtmlAttrs {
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

/** Interactive tab trigger with lifted monochrome Liquid Glass lens active state. */
export function KitTabTrigger({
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
}: KitTabTriggerProps) {
  const tabsCtx = useContext(KitTabsContext);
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
    <GpuiTab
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
        "px-3.5 py-1 rounded-full text-xs font-medium transition-colors duration-200",
        "bg-transparent hover:bg-white/45 active:bg-white/65 text-[#4a4c50] disabled:bg-transparent disabled:text-[#8e9196] dark:hover:bg-white/8 dark:active:bg-white/12 dark:text-[#b4b6ba] dark:disabled:bg-transparent dark:disabled:text-[#686b70]",
        "data-[active]:bg-white data-[active]:text-[#0d0e10] data-[active]:shadow-sm dark:data-[active]:bg-[#2c2e33] dark:data-[active]:text-[#f2f3f5]",
        KIT_FOCUS_RING_SHADOW,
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
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitTabContent({
  value,
  role = "tabpanel",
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
    <Show when={strEquals(tabsCtx.active, value)}>
      <Container {...rest} role={role} class={cn("w-full", className, klass)}>
        {children}
      </Container>
    </Show>
  );
}

interface KitAccordionContextValue {
  readonly active: StrInput;
  readonly setActive?: (next: StrInput) => EventHandler | undefined;
  readonly collapsible: boolean;
}

const KitAccordionContext = createContext<KitAccordionContextValue | null>(null);

function collectEnabledKitAccordionValues(children: DrakiChild): string[] {
  const values: string[] = [];
  for (const item of flattenChildList(children)) {
    if (isComponentOf(item, KitAccordionItem)) {
      const props = (item as RawComponentNode).props as unknown as KitAccordionItemProps;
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

export interface KitAccordionProps extends ExtraHtmlAttrs {
  type?: "single" | "multiple";
  defaultValue?: string;
  value?: StrInput;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  collapsible?: boolean;
  keyboardNavigation?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Liquid Glass Accordion with controlled/uncontrolled state and Arrow/Home/End keyboard navigation. */
export function KitAccordion({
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
}: KitAccordionProps) {
  if (type === "single" || defaultValue !== undefined || value !== undefined) {
    let active: StrInput;
    let setActive: KitAccordionContextValue["setActive"];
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

    const enabledValues = collectEnabledKitAccordionValues(children);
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
      <KitAccordionContext.Provider value={{ active, setActive, collapsible }}>
        <Column
          {...rest}
          {...(role !== undefined ? { role } : {})}
          class={cn("w-full gap-2", className, klass)}
        >
          {children}
        </Column>
      </KitAccordionContext.Provider>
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

export interface KitAccordionItemProps extends ExtraHtmlAttrs {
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

export function KitAccordionItem({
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
}: KitAccordionItemProps) {
  const accCtx = useContext(KitAccordionContext);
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
    !callerText.light && "text-[#0d0e10]",
    !callerText.dark && "dark:text-[#f2f3f5]",
  );
  const regionLabel =
    typeof title === "string" && title.trim().length > 0 ? title : undefined;

  return (
    <GpuiGlass
      {...rest}
      {...(role !== undefined ? { role } : {})}
      variant="elevated"
      data-open={isOpen}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      class={cn(
        "w-full rounded-2xl border border-[#151618]/8 bg-white/86 dark:border-white/10 dark:bg-[#18191b]/88",
        className,
        klass,
      )}
    >
      <Column class="w-full">
        <GpuiButton
          role="button"
          variant="ghost"
          disabled={disabled}
          onClick={onToggle}
          aria-expanded={isOpen}
          data-open={isOpen}
          {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
          {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
          {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
          class={cn(
            "w-full px-4 py-3 rounded-2xl bg-transparent hover:bg-[#101213]/5 active:bg-[#101213]/10 text-[#0d0e10] disabled:bg-transparent disabled:text-[#8e9196] dark:hover:bg-white/8 dark:active:bg-white/12 dark:text-[#f2f3f5] dark:disabled:bg-transparent dark:disabled:text-[#686b70] text-[13px] font-semibold transition-colors duration-200",
            KIT_FOCUS_RING_SHADOW,
          )}
        >
          <Row class="w-full items-center gap-2">
            <Text
              {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
              class={cn(
                "text-[13px] font-semibold data-[disabled]:text-[#8e9196] dark:data-[disabled]:text-[#686b70]",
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
                <Text aria-hidden={true} class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">
                  +
                </Text>
              }
            >
              <Text aria-hidden={true} class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">
                -
              </Text>
            </Show>
          </Row>
        </GpuiButton>
        <Show when={isOpen}>
          <Container
            role="region"
            {...(regionLabel !== undefined ? { "aria-label": regionLabel } : {})}
            class="w-full px-4 pb-3.5 pt-1"
          >
            {children}
          </Container>
        </Show>
      </Column>
    </GpuiGlass>
  );
}

export interface KitSidebarItemProps extends ExtraHtmlAttrs {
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

/** Rounded-full iOS 26 sidebar navigation row with translucent accent pill on active selection. */
export function KitSidebarItem({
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
}: KitSidebarItemProps) {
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
    "w-full px-3 py-2 rounded-full text-[13px] font-medium transition-colors duration-200",
    "bg-transparent hover:bg-[#101213]/5 active:bg-[#101213]/10 text-[#101213] disabled:bg-transparent disabled:text-[#8e9196] dark:hover:bg-white/8 dark:active:bg-white/14 dark:text-[#f2f3f5] dark:disabled:bg-transparent dark:disabled:text-[#686b70]",
    "data-[active]:bg-[#006cec]/12 data-[active]:text-[#0052bf] dark:data-[active]:bg-[#1e89fd]/22 dark:data-[active]:text-[#7abaff]",
    KIT_FOCUS_RING_SHADOW,
    className,
    klass,
  );

  const inner = (
    <Row class="w-full gap-2.5 items-center">
      {icon ? icon : null}
      <Text
        data-active={active}
        {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
        class="text-[13px] font-medium whitespace-nowrap"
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
          <GpuiButton
            {...rest}
            role={role ?? "link"}
            variant="ghost"
            disabled={true}
            aria-disabled={true}
            data-disabled={true}
            data-active={active}
            {...(ariaCurrent !== undefined ? { "aria-current": ariaCurrent } : {})}
            {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
            class={itemClass}
          >
            {inner}
          </GpuiButton>
        </Show>
      );
    }
    return linkNode;
  }

  return (
    <GpuiButton
      {...rest}
      role={role ?? (href ? "link" : "button")}
      variant="ghost"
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
    </GpuiButton>
  );
}

export interface KitBreadcrumbProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Breadcrumb trail container. */
export function KitBreadcrumb({
  role = "navigation",
  className,
  class: klass,
  children,
  ...rest
}: KitBreadcrumbProps) {
  const ariaLabel =
    rest["aria-label"] !== undefined ? rest["aria-label"] : "Breadcrumb";
  return (
    <Row
      {...rest}
      role={role}
      aria-label={ariaLabel}
      class={cn("gap-1.5 items-center flex-wrap", className, klass)}
    >
      {children}
    </Row>
  );
}

export interface KitBreadcrumbItemProps extends ExtraHtmlAttrs {
  href?: string;
  current?: boolean;
  disabled?: BoolInput;
  focused?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Breadcrumb item (renders a router `<Link>` when `href` is given, or styled `<Text>`). */
export function KitBreadcrumbItem({
  href,
  current = false,
  disabled,
  focused,
  role,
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
          "px-1.5 py-0.5 rounded-full text-[13px] font-medium bg-transparent hover:bg-[#101213]/6 active:bg-[#101213]/10 text-[#4a4c50] dark:hover:bg-white/10 dark:active:bg-white/15 dark:text-[#b4b6ba]",
          KIT_FOCUS_RING_SHADOW,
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
            <Text class="text-[13px] font-medium text-[#8e9196] dark:text-[#686b70]">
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
          ? "text-[13px] font-medium text-[#8e9196] dark:text-[#686b70]"
          : current
            ? "text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
            : "text-[13px] font-medium text-[#4a4c50] dark:text-[#b4b6ba]",
        className,
        klass,
      )}
    >
      {children}
    </Text>
  );
}

export interface KitBreadcrumbSeparatorProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
}

/** Subtle breadcrumb slash separator. */
export function KitBreadcrumbSeparator({
  role = "presentation",
  className,
  class: klass,
  ...rest
}: KitBreadcrumbSeparatorProps = {}) {
  return (
    <Text
      {...rest}
      role={role}
      aria-hidden={rest["aria-hidden"] ?? "true"}
      class={cn("text-[13px] text-[#5a5c60]/55 dark:text-[#97989b]/55", className, klass)}
    >
      /
    </Text>
  );
}
