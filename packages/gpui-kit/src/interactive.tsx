/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Container,
  Divider,
  Modal,
  Row,
  ScrollArea,
  Show,
  Spacer,
  Table,
  Text,
  createContext,
  flattenChildList,
  isComponentOf,
  useContext,
  type BatchableAction,
  type BoolExpr,
  type BoolInput,
  type BoolSetter,
  type DrakiChild,
  type EventHandler,
  type ListExpr,
  type ListInput,
  type RawComponentNode,
  type StrInput,
  type StringSetter,
  type TableColumnDef,
} from "@draki/core";
import { GpuiButton, GpuiGlass, GpuiInput, GpuiSurface } from "@draki/gpui-core";
import { Motion, springs } from "@draki/motion";
import { KitButton, KitKbd } from "./controls.tsx";
import {
  KIT_FOCUS_RING_BORDER,
  KIT_FOCUS_RING_SHADOW,
  andBool,
  batchUnitActions,
  buildCyclicValueExpr,
  cn,
  combineStringSetters,
  invokeStringSetter,
  strEquals,
  toStrExpr,
  tryUseBoolState,
  tryUseShortcut,
  tryUseStrState,
  type ExtraHtmlAttrs,
  type StringValueChangeHandler,
} from "./utils.ts";

/* -------------------------------------------------------------------------- */
/* KitDropdownMenu / KitDropdown                                              */
/* -------------------------------------------------------------------------- */

export interface KitDropdownItemDef {
  value: string;
  label: StrInput;
  shortcut?: StrInput;
  disabled?: BoolInput;
  destructive?: boolean;
  onSelect?: EventHandler;
}

interface KitDropdownContextValue {
  readonly highlighted: StrInput;
  readonly setHighlighted?: (next: StrInput) => EventHandler | undefined;
  readonly closeMenu?: EventHandler;
  readonly closeOnSelect: boolean;
}

const KitDropdownContext = createContext<KitDropdownContextValue | null>(null);

export interface KitDropdownMenuItemProps extends ExtraHtmlAttrs {
  value?: string;
  shortcut?: StrInput;
  disabled?: BoolInput;
  destructive?: boolean;
  focused?: BoolInput;
  role?: StrInput;
  onSelect?: EventHandler;
  onClick?: EventHandler;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitDropdownMenuItem({
  value,
  shortcut,
  disabled,
  destructive = false,
  focused,
  role = "menuitem",
  onSelect,
  onClick,
  className,
  class: klass,
  children,
  ...rest
}: KitDropdownMenuItemProps) {
  const menuCtx = useContext(KitDropdownContext);
  const isStaticDisabled = disabled === true;
  const isHighlighted: BoolInput =
    menuCtx && value !== undefined ? strEquals(menuCtx.highlighted, value) : false;

  const userAction = batchUnitActions(onSelect, onClick);
  const highlightAction =
    !isStaticDisabled && menuCtx?.setHighlighted && value !== undefined
      ? menuCtx.setHighlighted(value)
      : undefined;
  const closeAction =
    !isStaticDisabled && menuCtx?.closeOnSelect ? menuCtx.closeMenu : undefined;
  const resolvedClick = isStaticDisabled
    ? undefined
    : batchUnitActions(batchUnitActions(highlightAction, userAction), closeAction);

  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <GpuiButton
      {...rest}
      variant="ghost"
      role={role}
      disabled={disabled}
      onClick={resolvedClick}
      data-highlighted={isHighlighted}
      {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
      {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
      {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
      class={cn(
        "w-full px-3 py-1.5 rounded-xl text-[13px] font-medium transition-colors duration-150",
        destructive
          ? "bg-transparent hover:bg-[#e12330]/12 active:bg-[#e12330]/20 text-[#a81822] disabled:bg-transparent disabled:text-[#8e9196] dark:hover:bg-[#f14348]/20 dark:active:bg-[#f14348]/30 dark:text-[#ff8f93] dark:disabled:bg-transparent dark:disabled:text-[#686b70] data-[highlighted]:bg-[#e12330]/12 dark:data-[highlighted]:bg-[#f14348]/20"
          : "bg-transparent hover:bg-[#101213]/6 active:bg-[#101213]/12 text-[#0d0e10] disabled:bg-transparent disabled:text-[#8e9196] dark:hover:bg-white/10 dark:active:bg-white/16 dark:text-[#f2f3f5] dark:disabled:bg-transparent dark:disabled:text-[#686b70] data-[highlighted]:bg-[#101213]/6 dark:data-[highlighted]:bg-white/10",
        KIT_FOCUS_RING_SHADOW,
        className,
        klass,
      )}
    >
      <Row class="w-full gap-2 items-center">
        <Text class="text-[13px] font-medium">{children}</Text>
        <Spacer />
        {shortcut ? <KitKbd>{shortcut}</KitKbd> : null}
      </Row>
    </GpuiButton>
  );
}

export interface KitDropdownMenuLabelProps extends ExtraHtmlAttrs {
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitDropdownMenuLabel({
  className,
  class: klass,
  children,
  ...rest
}: KitDropdownMenuLabelProps) {
  return (
    <Container {...rest} class={cn("w-full px-3 py-1", className, klass)}>
      <Text class="text-xs font-semibold text-[#4a4c50] dark:text-[#b4b6ba]">
        {children}
      </Text>
    </Container>
  );
}

export function KitDropdownMenuSeparator(props: ExtraHtmlAttrs = {}) {
  return <Divider {...props} role="separator" />;
}

interface CollectedKitMenuAction {
  readonly value: string;
  readonly action?: EventHandler;
}

function collectKitDropdownEntries(
  items: readonly KitDropdownItemDef[] | undefined,
  children: DrakiChild,
): { totalItems: number; enabled: CollectedKitMenuAction[] } {
  let totalItems = 0;
  const enabled: CollectedKitMenuAction[] = [];

  if (items && items.length > 0) {
    for (const item of items) {
      totalItems++;
      if (item.disabled !== true && item.value.length > 0) {
        enabled.push({ value: item.value, action: item.onSelect });
      }
    }
  }

  for (const child of flattenChildList(children)) {
    if (isComponentOf(child, KitDropdownMenuItem)) {
      totalItems++;
      const props = (child as RawComponentNode).props as KitDropdownMenuItemProps;
      if (
        typeof props.value === "string" &&
        props.value.length > 0 &&
        props.disabled !== true
      ) {
        enabled.push({
          value: props.value,
          action: batchUnitActions(props.onSelect, props.onClick),
        });
      }
    }
  }

  return { totalItems, enabled };
}

export interface KitDropdownMenuProps extends ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  onClose?: EventHandler;
  highlightedValue?: StrInput;
  defaultHighlightedValue?: string;
  onHighlightChange?: StringSetter | ((value: string) => BatchableAction);
  closeOnEscape?: boolean;
  closeOnSelect?: boolean;
  keyboardNavigation?: BoolInput;
  trigger?: DrakiChild;
  triggerLabel?: StrInput;
  disabled?: BoolInput;
  focused?: BoolInput;
  items?: readonly KitDropdownItemDef[];
  emptyText?: StrInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Liquid Glass DropdownMenu with Escape/Arrow/Home/End/Enter keyboard navigation and empty-list fallback. */
export function KitDropdownMenu({
  open,
  defaultOpen = false,
  onOpenChange,
  onClose,
  highlightedValue,
  defaultHighlightedValue,
  onHighlightChange,
  closeOnEscape = true,
  closeOnSelect = true,
  keyboardNavigation = true,
  trigger,
  triggerLabel,
  disabled,
  focused,
  items,
  emptyText = "No items available",
  role = "menu",
  className,
  class: klass,
  children,
  ...rest
}: KitDropdownMenuProps) {
  const isStaticDisabled = disabled === true;
  const externalClose = onOpenChange
    ? batchUnitActions((onOpenChange as (next: boolean) => EventHandler)(false), onClose)
    : onClose;

  let resolvedOpen: BoolInput;
  let closeMenu: EventHandler | undefined;
  let toggleMenu: EventHandler | undefined;
  if (open !== undefined) {
    resolvedOpen = open;
    closeMenu = externalClose;
    const openMenu = onOpenChange
      ? (onOpenChange as (next: boolean) => EventHandler)(true)
      : undefined;
    toggleMenu =
      typeof open === "boolean"
        ? open
          ? externalClose
          : openMenu
        : onOpenChange && "toggle" in onOpenChange
          ? (onOpenChange as BoolSetter).toggle
          : externalClose;
  } else {
    const [innerOpen, setInnerOpen] = tryUseBoolState(defaultOpen, "dropdown_open");
    resolvedOpen = innerOpen;
    closeMenu = batchUnitActions(
      setInnerOpen ? setInnerOpen(false) : undefined,
      externalClose,
    );
    toggleMenu = setInnerOpen ? setInnerOpen.toggle : undefined;
  }

  const effectiveOpen: BoolInput = isStaticDisabled ? false : resolvedOpen;
  const { totalItems, enabled } = collectKitDropdownEntries(items, children);
  const initialHighlight = defaultHighlightedValue ?? enabled[0]?.value ?? "";

  let highlighted: StrInput;
  let setHighlighted: ((next: StrInput) => EventHandler | undefined) | undefined;
  if (highlightedValue !== undefined) {
    highlighted = highlightedValue;
    setHighlighted = onHighlightChange
      ? (next: StrInput) => invokeStringSetter(onHighlightChange as StringValueChangeHandler, next)
      : undefined;
  } else {
    const [innerHl, setInnerHl] = tryUseStrState(initialHighlight, "dropdown_highlight");
    highlighted = innerHl;
    setHighlighted = combineStringSetters(
      setInnerHl,
      onHighlightChange as StringValueChangeHandler | undefined,
    );
  }

  if (closeOnEscape && closeMenu && effectiveOpen !== false) {
    tryUseShortcut("Escape", closeMenu, {
      when: effectiveOpen,
      allowInInput: true,
      description: "Dismiss dropdown menu",
    });
  }

  const navGuard = andBool(effectiveOpen, keyboardNavigation);
  const enabledValues = enabled.map((e) => e.value);
  if (navGuard !== false && setHighlighted && enabledValues.length > 0) {
    if (enabledValues.length >= 2) {
      const nextExpr = buildCyclicValueExpr(enabledValues, highlighted, 1);
      const prevExpr = buildCyclicValueExpr(enabledValues, highlighted, -1);
      if (nextExpr !== undefined) {
        tryUseShortcut("ArrowDown", setHighlighted(nextExpr), {
          when: navGuard,
          allowInInput: false,
          description: "Highlight next dropdown item",
        });
      }
      if (prevExpr !== undefined) {
        tryUseShortcut("ArrowUp", setHighlighted(prevExpr), {
          when: navGuard,
          allowInInput: false,
          description: "Highlight previous dropdown item",
        });
      }
    }
    tryUseShortcut("Home", setHighlighted(enabledValues[0]!), {
      when: navGuard,
      allowInInput: false,
      description: "Highlight first dropdown item",
    });
    tryUseShortcut("End", setHighlighted(enabledValues[enabledValues.length - 1]!), {
      when: navGuard,
      allowInInput: false,
      description: "Highlight last dropdown item",
    });
  }

  if (navGuard !== false && enabled.length > 0) {
    for (const entry of enabled) {
      const activate = batchUnitActions(
        entry.action,
        closeOnSelect ? closeMenu : undefined,
      );
      if (activate) {
        tryUseShortcut("Enter", activate, {
          when: andBool(navGuard, strEquals(highlighted, entry.value)),
          allowInInput: false,
          description: `Select dropdown item "${entry.value}"`,
        });
      }
    }
  }

  const ariaLabel =
    rest["aria-label"] !== undefined ? rest["aria-label"] : triggerLabel;

  const menuSurface = (
    <Show when={effectiveOpen}>
      <Motion
        initial={{ y: 4, scale: 0.98, opacity: 0.01 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.modal}
      >
        <KitDropdownContext.Provider
          value={{ highlighted, setHighlighted, closeMenu, closeOnSelect }}
        >
          <GpuiGlass
            {...rest}
            variant="elevated"
            role={role}
            {...(totalItems === 0 ? { "data-empty": true } : {})}
            {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
            class={cn(
              "w-full min-w-44 p-1.5 rounded-2xl bg-white/92 border border-[#151618]/10 text-[#0d0e10] shadow-lg dark:bg-[#18191b]/94 dark:border-white/12 dark:text-[#f2f3f5]",
              className,
              klass,
            )}
          >
            <Column class="w-full gap-0.5">
              {items?.map((item) => (
                <KitDropdownMenuItem
                  value={item.value}
                  shortcut={item.shortcut}
                  disabled={item.disabled}
                  destructive={item.destructive}
                  onSelect={item.onSelect}
                >
                  {item.label}
                </KitDropdownMenuItem>
              ))}
              {children}
              {totalItems === 0 ? (
                <Container role="menuitem" aria-disabled={true} class="w-full px-3 py-2">
                  <Text class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">{emptyText}</Text>
                </Container>
              ) : null}
            </Column>
          </GpuiGlass>
        </KitDropdownContext.Provider>
      </Motion>
    </Show>
  );

  const triggerNode =
    trigger !== undefined ? (
      trigger
    ) : triggerLabel !== undefined ? (
      <KitButton
        variant="glass"
        size="sm"
        disabled={disabled}
        focused={focused}
        aria-haspopup="menu"
        aria-expanded={effectiveOpen}
        onClick={isStaticDisabled ? undefined : toggleMenu}
      >
        {triggerLabel}
      </KitButton>
    ) : null;

  if (!triggerNode) {
    return menuSurface;
  }

  return (
    <Column class="gap-1.5 items-start">
      {triggerNode}
      {menuSurface}
    </Column>
  );
}

/** Alias for `KitDropdownMenu`. */
export const KitDropdown = KitDropdownMenu;
export type KitDropdownProps = KitDropdownMenuProps;

/* -------------------------------------------------------------------------- */
/* KitTable / KitDataTable                                                    */
/* -------------------------------------------------------------------------- */

export interface KitTableProps<TRow = any> extends ExtraHtmlAttrs {
  rows?: ListInput<TRow>;
  columns?: readonly TableColumnDef<TRow>[];
  caption?: StrInput;
  emptyText?: StrInput;
  emptyState?: DrakiChild;
  paddingX?: number;
  paddingY?: number;
  separator?: number;
  separatorX?: number;
  separatorY?: number;
  role?: StrInput;
  className?: string;
  class?: string;
}

/** Liquid Glass data table surface wrapping `@draki/core`'s native `<Table>` with dark-mode tokens and empty-list handling. */
export function KitTable<TRow = any>({
  rows = [],
  columns = [],
  caption,
  emptyText = "No records found",
  emptyState,
  paddingX = 12,
  paddingY = 8,
  separator,
  separatorX,
  separatorY,
  role = "table",
  className,
  class: klass,
  ...rest
}: KitTableProps<TRow>) {
  const isStaticRows = Array.isArray(rows);
  const isStaticEmpty = columns.length === 0 || (isStaticRows && rows.length === 0);
  const hasReactiveIsEmpty =
    !isStaticRows &&
    typeof rows === "object" &&
    rows !== null &&
    typeof (rows as { isEmpty?: unknown }).isEmpty === "function";

  const ariaLabel =
    rest["aria-label"] !== undefined ? rest["aria-label"] : caption;

  const emptyPlaceholder =
    emptyState !== undefined ? (
      <Container role="status" data-empty={true} class="w-full p-6">
        <Column class="w-full items-center">{emptyState}</Column>
      </Container>
    ) : (
      <Container role="status" data-empty={true} class="w-full p-6">
        <Column class="w-full items-center">
          <Text class="text-xs font-medium text-[#4a4c50] dark:text-[#b4b6ba]">
            {emptyText}
          </Text>
        </Column>
      </Container>
    );

  return (
    <GpuiSurface
      {...rest}
      variant="elevated"
      role={role}
      {...(isStaticEmpty ? { "data-empty": true } : {})}
      {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
      class={cn(
        "w-full rounded-2xl bg-white border border-[#151618]/8 text-[#0d0e10] dark:bg-[#18191b] dark:border-white/10 dark:text-[#f2f3f5]",
        className,
        klass,
      )}
    >
      <Column class="w-full">
        {caption ? (
          <Container class="w-full px-4 py-2.5 border-b border-[#151618]/8 dark:border-white/10">
            <Text class="text-xs font-semibold text-[#3b3d42] dark:text-[#d4d6da]">
              {caption}
            </Text>
          </Container>
        ) : null}
        {columns.length === 0 ? (
          emptyPlaceholder
        ) : isStaticEmpty ? (
          <Column class="w-full">
            <Container class="w-full border-b border-[#151618]/8 dark:border-white/10">
              <Row class="w-full">
                {columns.map((col) => (
                  <Container class="flex-1 px-3 py-2">
                    {typeof col.header === "string" ? (
                      <Text class="text-xs font-semibold text-[#3b3d42] dark:text-[#d4d6da]">
                        {col.header}
                      </Text>
                    ) : (
                      col.header
                    )}
                  </Container>
                ))}
              </Row>
            </Container>
            {emptyPlaceholder}
          </Column>
        ) : (
          <Column class="w-full">
            <Table
              rows={rows}
              columns={columns}
              paddingX={paddingX}
              paddingY={paddingY}
              separator={separator}
              separatorX={separatorX}
              separatorY={separatorY}
              class="w-full"
            />
            {hasReactiveIsEmpty ? (
              <Show when={(rows as ListExpr<TRow>).isEmpty()}>{emptyPlaceholder}</Show>
            ) : null}
          </Column>
        )}
      </Column>
    </GpuiSurface>
  );
}

/** Alias for `KitTable`. */
export const KitDataTable = KitTable;
export type KitDataTableProps<TRow = any> = KitTableProps<TRow>;

/* -------------------------------------------------------------------------- */
/* KitCommand Palette                                                         */
/* -------------------------------------------------------------------------- */

export interface KitCommandItemDef {
  value: string;
  label: StrInput;
  keywords?: readonly string[];
  shortcut?: StrInput;
  disabled?: BoolInput;
  onSelect?: EventHandler;
}

interface KitCommandContextValue {
  readonly query: StrInput;
  readonly setQuery?: EventHandler;
  readonly active: StrInput;
  readonly setActive?: (next: StrInput) => EventHandler | undefined;
  readonly anyMatch: BoolInput;
  readonly hasItems: boolean;
}

const KitCommandContext = createContext<KitCommandContextValue | null>(null);

function extractPlainText(child: DrakiChild): string {
  const parts: string[] = [];
  for (const item of flattenChildList(child)) {
    if (typeof item === "string" || typeof item === "number") {
      parts.push(String(item));
    }
  }
  return parts.join(" ").trim();
}

function buildKitFilterMatch(query: StrInput, searchable: string): BoolInput {
  if (typeof query === "string") {
    const q = query.trim().toLowerCase();
    return q.length === 0 || searchable.toLowerCase().includes(q);
  }
  const trimmed = query.trim();
  const haystack = toStrExpr(searchable);
  return trimmed.isEmpty().or(haystack.containsCi(trimmed));
}

export interface KitCommandInputProps extends ExtraHtmlAttrs {
  id?: string;
  value?: StrInput;
  placeholder?: StrInput;
  disabled?: BoolInput;
  focused?: BoolInput;
  role?: StrInput;
  onChange?: EventHandler;
  className?: string;
  class?: string;
}

export function KitCommandInput({
  id,
  value,
  placeholder = "Type a command or search...",
  disabled,
  focused,
  role = "combobox",
  onChange,
  className,
  class: klass,
  ...rest
}: KitCommandInputProps) {
  const cmdCtx = useContext(KitCommandContext);
  const resolvedValue = value ?? cmdCtx?.query ?? "";
  const resolvedOnChange = onChange ?? cmdCtx?.setQuery;
  const isStaticDisabled = disabled === true;
  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <Container class="w-full p-2.5 border-b border-[#151618]/8 dark:border-white/10">
      <GpuiInput
        {...rest}
        id={id}
        appearance={false}
        bordered={false}
        role={role}
        aria-expanded={rest["aria-expanded"] ?? true}
        aria-autocomplete={rest["aria-autocomplete"] ?? "list"}
        value={resolvedValue}
        placeholder={placeholder}
        disabled={disabled}
        onChange={isStaticDisabled ? undefined : resolvedOnChange}
        {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
        {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
        {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
        class={cn(
          "w-full px-3.5 py-1.5 text-[13px] rounded-full bg-[#f0f1f2]/70 border border-[#151618]/10 text-[#0d0e10] dark:bg-[#121315]/85 dark:border-white/12 dark:text-[#f2f3f5]",
          "data-[disabled]:bg-[#f2f3f5]/60 data-[disabled]:text-[#8e9196] dark:data-[disabled]:bg-[#161719]/60 dark:data-[disabled]:text-[#686b70]",
          KIT_FOCUS_RING_BORDER,
          className,
          klass,
        )}
      />
    </Container>
  );
}

export interface KitCommandListProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitCommandList({
  role = "listbox",
  className,
  class: klass,
  children,
  ...rest
}: KitCommandListProps) {
  return (
    <Container class="w-full max-h-72">
      <ScrollArea class="w-full">
        <Column
          {...rest}
          role={role}
          class={cn("w-full p-1.5 gap-0.5", className, klass)}
        >
          {children}
        </Column>
      </ScrollArea>
    </Container>
  );
}

export interface KitCommandEmptyProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitCommandEmpty({
  role = "status",
  className,
  class: klass,
  children = "No results found.",
  ...rest
}: KitCommandEmptyProps) {
  const cmdCtx = useContext(KitCommandContext);
  const shouldShow: BoolInput = cmdCtx
    ? !cmdCtx.hasItems
      ? true
      : typeof cmdCtx.anyMatch === "boolean"
        ? !cmdCtx.anyMatch
        : cmdCtx.anyMatch.not()
    : true;

  return (
    <Show when={shouldShow}>
      <Container
        {...rest}
        role={role}
        data-empty={true}
        class={cn("w-full py-6 px-3", className, klass)}
      >
        <Column class="w-full items-center">
          <Text class="text-xs font-medium text-[#4a4c50] dark:text-[#b4b6ba]">
            {children}
          </Text>
        </Column>
      </Container>
    </Show>
  );
}

export interface KitCommandGroupProps extends ExtraHtmlAttrs {
  heading?: StrInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitCommandGroup({
  heading,
  role = "group",
  className,
  class: klass,
  children,
  ...rest
}: KitCommandGroupProps) {
  const ariaLabel =
    rest["aria-label"] !== undefined
      ? rest["aria-label"]
      : typeof heading === "string" && heading.trim().length > 0
        ? heading
        : undefined;
  return (
    <Column
      {...rest}
      role={role}
      {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
      class={cn("w-full gap-0.5 py-1", className, klass)}
    >
      {heading ? (
        <Container class="w-full px-3 py-1">
          <Text class="text-xs font-semibold text-[#4a4c50] dark:text-[#b4b6ba]">
            {heading}
          </Text>
        </Container>
      ) : null}
      {children}
    </Column>
  );
}

export function KitCommandSeparator(props: ExtraHtmlAttrs = {}) {
  return <Divider {...props} role="separator" />;
}

export interface KitCommandItemProps extends ExtraHtmlAttrs {
  value: string;
  keywords?: readonly string[];
  shortcut?: StrInput;
  disabled?: BoolInput;
  focused?: BoolInput;
  role?: StrInput;
  onSelect?: EventHandler;
  onClick?: EventHandler;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitCommandItem({
  value,
  keywords,
  shortcut,
  disabled,
  focused,
  role = "option",
  onSelect,
  onClick,
  className,
  class: klass,
  children,
  ...rest
}: KitCommandItemProps) {
  const cmdCtx = useContext(KitCommandContext);
  const isStaticDisabled = disabled === true;
  const isSelected: BoolInput = cmdCtx ? strEquals(cmdCtx.active, value) : false;

  const activateSelf = cmdCtx?.setActive && !isStaticDisabled ? cmdCtx.setActive(value) : undefined;
  const userAction = batchUnitActions(onSelect, onClick);
  const resolvedClick = isStaticDisabled
    ? undefined
    : batchUnitActions(activateSelf, userAction);

  const searchable = [value, extractPlainText(children), ...(keywords ?? [])]
    .filter(Boolean)
    .join(" ");
  const isVisible: BoolInput = cmdCtx ? buildKitFilterMatch(cmdCtx.query, searchable) : true;

  const ariaDisabled =
    rest["aria-disabled"] !== undefined ? rest["aria-disabled"] : disabled;
  const dataDisabled =
    rest["data-disabled"] !== undefined ? rest["data-disabled"] : disabled;
  const dataFocused =
    rest["data-focused"] !== undefined ? rest["data-focused"] : focused;

  return (
    <Show when={isVisible}>
      <GpuiButton
        {...rest}
        variant="ghost"
        role={role}
        aria-selected={isSelected}
        disabled={disabled}
        onClick={resolvedClick}
        data-active={isSelected}
        {...(ariaDisabled !== undefined ? { "aria-disabled": ariaDisabled } : {})}
        {...(dataDisabled !== undefined ? { "data-disabled": dataDisabled } : {})}
        {...(dataFocused !== undefined ? { "data-focused": dataFocused } : {})}
        class={cn(
          "w-full px-3 py-2 rounded-xl text-[13px] font-medium transition-colors duration-150",
          "bg-transparent hover:bg-[#101213]/6 active:bg-[#101213]/12 text-[#0d0e10] disabled:bg-transparent disabled:text-[#8e9196] dark:hover:bg-white/8 dark:active:bg-white/14 dark:text-[#f2f3f5] dark:disabled:bg-transparent dark:disabled:text-[#686b70]",
          "data-[active]:bg-[#006cec]/12 data-[active]:text-[#0052bf] dark:data-[active]:bg-[#1e89fd]/22 dark:data-[active]:text-[#7abaff]",
          KIT_FOCUS_RING_SHADOW,
          className,
          klass,
        )}
      >
        <Row class="w-full gap-2 items-center">
          <Text class="text-[13px] font-medium">{children}</Text>
          <Spacer />
          {shortcut ? <KitKbd>{shortcut}</KitKbd> : null}
        </Row>
      </GpuiButton>
    </Show>
  );
}

interface DiscoveredKitCommandEntry {
  readonly value: string;
  readonly searchable: string;
  readonly disabled: boolean;
  readonly action?: EventHandler;
}

function collectKitCommandEntries(
  items: readonly KitCommandItemDef[] | undefined,
  children: DrakiChild,
): DiscoveredKitCommandEntry[] {
  const entries: DiscoveredKitCommandEntry[] = [];
  if (items) {
    for (const item of items) {
      const labelText = typeof item.label === "string" ? item.label : "";
      entries.push({
        value: item.value,
        searchable: [item.value, labelText, ...(item.keywords ?? [])].filter(Boolean).join(" "),
        disabled: item.disabled === true,
        action: item.onSelect,
      });
    }
  }

  const walk = (nodes: readonly unknown[]) => {
    for (const node of nodes) {
      if (isComponentOf(node, KitCommandItem)) {
        const props = (node as RawComponentNode).props as unknown as KitCommandItemProps;
        if (typeof props.value === "string" && props.value.length > 0) {
          entries.push({
            value: props.value,
            searchable: [
              props.value,
              extractPlainText(props.children),
              ...(props.keywords ?? []),
            ]
              .filter(Boolean)
              .join(" "),
            disabled: props.disabled === true,
            action: batchUnitActions(props.onSelect, props.onClick),
          });
        }
      } else if (isComponentOf(node, KitCommandList) || isComponentOf(node, KitCommandGroup)) {
        const subProps = (node as RawComponentNode).props as { children?: DrakiChild };
        walk(flattenChildList(subProps.children));
      }
    }
  };
  walk(flattenChildList(children));
  return entries;
}

export interface KitCommandProps extends ExtraHtmlAttrs {
  query?: StrInput;
  defaultQuery?: string;
  onQueryChange?: EventHandler;
  value?: StrInput;
  defaultValue?: string;
  onValueChange?: StringSetter | ((value: string) => BatchableAction);
  onClose?: EventHandler;
  closeOnEscape?: boolean;
  keyboardNavigation?: BoolInput;
  placeholder?: StrInput;
  emptyText?: StrInput;
  items?: readonly KitCommandItemDef[];
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Liquid Glass Command Palette with live `draki_ops` filtering and Arrow/Home/End/Enter/Escape keyboard navigation. */
export function KitCommand({
  query,
  defaultQuery = "",
  onQueryChange,
  value,
  defaultValue,
  onValueChange,
  onClose,
  closeOnEscape = true,
  keyboardNavigation = true,
  placeholder,
  emptyText = "No matching commands.",
  items,
  role = "region",
  className,
  class: klass,
  children,
  ...rest
}: KitCommandProps) {
  let resolvedQuery: StrInput;
  let resolvedSetQuery: EventHandler | undefined = onQueryChange;
  if (query !== undefined) {
    resolvedQuery = query;
  } else {
    const [innerQuery, setInnerQuery] = tryUseStrState(defaultQuery, "command_query");
    resolvedQuery = innerQuery;
    resolvedSetQuery = onQueryChange ?? setInnerQuery;
  }

  const allEntries = collectKitCommandEntries(items, children);
  const matchingEntries = allEntries.filter((e) => {
    const m = buildKitFilterMatch(resolvedQuery, e.searchable);
    return m !== false;
  });
  const enabledMatching = matchingEntries.filter((e) => !e.disabled);
  const initialActive = defaultValue ?? enabledMatching[0]?.value ?? "";

  let active: StrInput;
  let setActive: ((next: StrInput) => EventHandler | undefined) | undefined;
  if (value !== undefined) {
    active = value;
    setActive = onValueChange
      ? (next: StrInput) => invokeStringSetter(onValueChange as StringValueChangeHandler, next)
      : undefined;
  } else {
    const [innerVal, setInnerVal] = tryUseStrState(initialActive, "command_value");
    active = innerVal;
    setActive = combineStringSetters(
      setInnerVal,
      onValueChange as StringValueChangeHandler | undefined,
    );
  }

  let anyMatch: BoolInput = false;
  for (const entry of allEntries) {
    const m = buildKitFilterMatch(resolvedQuery, entry.searchable);
    if (m === true) {
      anyMatch = true;
      break;
    }
    if (m !== false) {
      anyMatch = anyMatch === false ? m : (anyMatch as BoolExpr).or(m);
    }
  }

  if (closeOnEscape && onClose && keyboardNavigation !== false) {
    tryUseShortcut("Escape", onClose, {
      when: keyboardNavigation,
      allowInInput: true,
      description: "Dismiss command palette",
    });
  }

  const enabledValues = enabledMatching.map((e) => e.value);
  if (keyboardNavigation !== false && setActive && enabledValues.length > 0) {
    if (enabledValues.length >= 2) {
      const nextExpr = buildCyclicValueExpr(enabledValues, active, 1);
      const prevExpr = buildCyclicValueExpr(enabledValues, active, -1);
      if (nextExpr !== undefined) {
        tryUseShortcut("ArrowDown", setActive(nextExpr), {
          when: keyboardNavigation,
          allowInInput: true,
          description: "Select next command",
        });
      }
      if (prevExpr !== undefined) {
        tryUseShortcut("ArrowUp", setActive(prevExpr), {
          when: keyboardNavigation,
          allowInInput: true,
          description: "Select previous command",
        });
      }
    }
    tryUseShortcut("Home", setActive(enabledValues[0]!), {
      when: keyboardNavigation,
      allowInInput: true,
      description: "Select first command",
    });
    tryUseShortcut("End", setActive(enabledValues[enabledValues.length - 1]!), {
      when: keyboardNavigation,
      allowInInput: true,
      description: "Select last command",
    });
  }

  if (keyboardNavigation !== false && enabledMatching.length > 0) {
    for (const entry of enabledMatching) {
      if (entry.action) {
        const matchCond = buildKitFilterMatch(resolvedQuery, entry.searchable);
        const enterGuard = andBool(
          andBool(keyboardNavigation, matchCond),
          strEquals(active, entry.value),
        );
        tryUseShortcut("Enter", entry.action, {
          when: enterGuard,
          allowInInput: true,
          description: `Run command "${entry.value}"`,
        });
      }
    }
  }

  const hasCustomChildren = flattenChildList(children).length > 0;

  return (
    <KitCommandContext.Provider
      value={{
        query: resolvedQuery,
        setQuery: resolvedSetQuery,
        active,
        setActive,
        anyMatch,
        hasItems: allEntries.length > 0,
      }}
    >
      <GpuiGlass
        {...rest}
        variant="elevated"
        role={role}
        aria-label={rest["aria-label"] ?? "Command palette"}
        {...(allEntries.length === 0 ? { "data-empty": true } : {})}
        class={cn(
          "w-full rounded-2xl bg-white/92 border border-[#151618]/10 text-[#0d0e10] shadow-sm dark:bg-[#18191b]/94 dark:border-white/12 dark:text-[#f2f3f5]",
          className,
          klass,
        )}
      >
        <Column class="w-full">
          {hasCustomChildren ? (
            children
          ) : (
            <>
              <KitCommandInput placeholder={placeholder} />
              <KitCommandList>
                {items?.map((item) => (
                  <KitCommandItem
                    value={item.value}
                    keywords={item.keywords}
                    shortcut={item.shortcut}
                    disabled={item.disabled}
                    onSelect={item.onSelect}
                  >
                    {item.label}
                  </KitCommandItem>
                ))}
                <KitCommandEmpty>{emptyText}</KitCommandEmpty>
              </KitCommandList>
            </>
          )}
        </Column>
      </GpuiGlass>
    </KitCommandContext.Provider>
  );
}

export interface KitCommandDialogProps extends Omit<KitCommandProps, "keyboardNavigation"> {
  open?: BoolInput;
  defaultOpen?: boolean;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  title?: StrInput;
  backdropClassName?: string;
  cardClassName?: string;
}

/** Modal Liquid Glass Command Palette overlay with Escape dismissal and active-only keyboard navigation. */
export function KitCommandDialog({
  open,
  defaultOpen = false,
  onOpenChange,
  onClose,
  closeOnEscape = true,
  title = "Command Palette",
  backdropClassName,
  cardClassName,
  className,
  class: klass,
  ...commandProps
}: KitCommandDialogProps) {
  const externalClose = onOpenChange
    ? batchUnitActions((onOpenChange as (next: boolean) => EventHandler)(false), onClose)
    : onClose;
  let resolvedOpen: BoolInput;
  let resolvedClose: EventHandler | undefined;
  if (open !== undefined) {
    resolvedOpen = open;
    resolvedClose = externalClose;
  } else {
    const [innerOpen, setInnerOpen] = tryUseBoolState(defaultOpen, "command_dialog_open");
    resolvedOpen = innerOpen;
    resolvedClose = batchUnitActions(
      setInnerOpen ? setInnerOpen(false) : undefined,
      externalClose,
    );
  }

  return (
    <Modal
      open={resolvedOpen}
      onClose={resolvedClose}
      backdropClass={cn(
        "w-full h-full bg-[#0d0e10]/40 dark:bg-black/62 justify-center content-center p-6",
        backdropClassName,
      )}
      cardClass={cn("w-full max-w-lg", cardClassName)}
    >
      <Motion
        initial={{ y: 10, scale: 0.97, opacity: 0.01 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.modal}
      >
        <KitCommand
          {...commandProps}
          role="dialog"
          aria-modal={true}
          aria-label={commandProps["aria-label"] ?? title}
          onClose={resolvedClose}
          closeOnEscape={closeOnEscape}
          keyboardNavigation={resolvedOpen}
          className={cn("shadow-2xl", className, klass)}
        />
      </Motion>
    </Modal>
  );
}
