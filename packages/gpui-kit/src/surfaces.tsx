/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import { cva, type VariantProps } from "class-variance-authority";
import {
  Column,
  Modal,
  Row,
  ScrollArea,
  Show,
  Spacer,
  StaticEvalError,
  Text,
  TextEditor,
  type BatchableAction,
  type BoolInput,
  type BoolSetter,
  type DrakiChild,
  type EventHandler,
  type ModalProps,
  type StrInput,
  type TextEditorProps,
} from "@draki/core";
import {
  GpuiGlass,
  GpuiMarkdown,
  GpuiResizable,
  GpuiSurface,
  type GpuiMarkdownProps,
} from "@draki/gpui-core";
import { Motion, springs } from "@draki/motion";
import { KitButton } from "./controls.tsx";
import {
  batchUnitActions,
  cn,
  hasCallerTextColorClass,
  tryUseBoolState,
  tryUseShortcut,
  type ExtraHtmlAttrs,
} from "./utils.ts";

const DEFAULT_KIT_BACKDROP_CLASS =
  "w-full h-full bg-[#0d0e10]/40 dark:bg-black/62 justify-center content-center p-6";

const OVERLAY_WIDTH_TOKEN_RE = /^(?:w|min-w|max-w)-/;
const OVERLAY_SIZE_TOKEN_RE = /^(?:w|min-w|max-w|h|min-h|max-h)-/;

function extractOverlaySizingClasses(
  includeHeight: boolean,
  ...inputs: ReadonlyArray<string | undefined>
): string {
  const matcher = includeHeight ? OVERLAY_SIZE_TOKEN_RE : OVERLAY_WIDTH_TOKEN_RE;
  const matched: string[] = [];
  for (const input of inputs) {
    if (typeof input !== "string") continue;
    for (const token of input.trim().split(/\s+/)) {
      if (token.length > 0 && matcher.test(token)) {
        matched.push(token);
      }
    }
  }
  return matched.join(" ");
}

function resolveKitOpenState(
  open: BoolInput | undefined,
  defaultOpen: boolean,
  onClose: EventHandler | undefined,
  onOpenChange: BoolSetter | ((next: boolean) => BatchableAction) | undefined,
  stateName: string,
): {
  resolvedOpen: BoolInput;
  resolvedClose: EventHandler | undefined;
  resolvedToggle: EventHandler | undefined;
} {
  const externalClose = onOpenChange
    ? batchUnitActions((onOpenChange as (next: boolean) => EventHandler)(false), onClose)
    : onClose;
  if (open !== undefined) {
    const externalOpen = onOpenChange
      ? (onOpenChange as (next: boolean) => EventHandler)(true)
      : undefined;
    const toggle =
      typeof open === "boolean"
        ? open
          ? externalClose
          : externalOpen
        : onOpenChange && "toggle" in onOpenChange
          ? (onOpenChange as BoolSetter).toggle
          : externalClose;
    return {
      resolvedOpen: open,
      resolvedClose: externalClose,
      resolvedToggle: toggle,
    };
  }
  const [innerOpen, setInnerOpen] = tryUseBoolState(defaultOpen, stateName);
  const closeAction = batchUnitActions(
    setInnerOpen ? setInnerOpen(false) : undefined,
    externalClose,
  );
  const toggleAction = setInnerOpen
    ? onOpenChange && "toggle" in onOpenChange
      ? batchUnitActions(setInnerOpen.toggle, (onOpenChange as BoolSetter).toggle)
      : setInnerOpen.toggle
    : undefined;
  return {
    resolvedOpen: innerOpen,
    resolvedClose: closeAction,
    resolvedToggle: toggleAction,
  };
}

function registerOverlayEscapeShortcut(
  open: BoolInput,
  onClose: EventHandler | undefined,
  closeOnEscape = true,
  description = "Dismiss active overlay",
): void {
  if (!closeOnEscape || onClose === undefined || open === false) {
    return;
  }
  tryUseShortcut("Escape", onClose, {
    when: open,
    allowInInput: true,
    description,
  });
}

export interface KitCardProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Elevated opaque content surface card with hairline border and subtle depth. */
export function KitCard({ role, className, class: klass, children, ...rest }: KitCardProps) {
  return (
    <GpuiSurface
      {...rest}
      {...(role !== undefined ? { role } : {})}
      variant="elevated"
      class={cn(
        "rounded-2xl bg-white border border-[#151618]/7 shadow-sm dark:bg-[#18191b] dark:border-white/8",
        className,
        klass,
      )}
    >
      <Column class="w-full">{children}</Column>
    </GpuiSurface>
  );
}

export function KitCardHeader({ role, className, class: klass, children, ...rest }: KitCardProps) {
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

export function KitCardTitle({ role, className, class: klass, children, ...rest }: KitCardProps) {
  return (
    <Text
      {...rest}
      {...(role !== undefined ? { role } : {})}
      class={cn("text-base font-semibold text-[#0d0e10] dark:text-[#f2f3f5]", className, klass)}
    >
      {children}
    </Text>
  );
}

export function KitCardDescription({
  role,
  className,
  class: klass,
  children,
  ...rest
}: KitCardProps) {
  return (
    <Text
      {...rest}
      {...(role !== undefined ? { role } : {})}
      class={cn("text-xs text-[#4a4c50] dark:text-[#b4b6ba]", className, klass)}
    >
      {children}
    </Text>
  );
}

export function KitCardContent({ role, className, class: klass, children, ...rest }: KitCardProps) {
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

export function KitCardFooter({ role, className, class: klass, children, ...rest }: KitCardProps) {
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

export interface KitChartCardProps extends ExtraHtmlAttrs {
  title: StrInput;
  description?: StrInput;
  badge?: DrakiChild;
  footer?: DrakiChild;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Elevated Liquid Glass Card wrapper structured for `@draki/chart` visualizations in GPUI apps. */
export function KitChartCard({
  title,
  description,
  badge,
  footer,
  role,
  className,
  class: klass,
  children,
  ...rest
}: KitChartCardProps) {
  return (
    <KitCard {...rest} role={role} className={cn("w-full", className, klass)}>
      <KitCardHeader>
        <Row class="w-full items-center gap-2">
          <KitCardTitle>{title}</KitCardTitle>
          <Spacer />
          {badge ? badge : null}
        </Row>
        {description ? <KitCardDescription>{description}</KitCardDescription> : null}
      </KitCardHeader>
      <KitCardContent>{children}</KitCardContent>
      {footer ? <KitCardFooter>{footer}</KitCardFooter> : null}
    </KitCard>
  );
}

export interface KitModalProps extends Omit<ModalProps, "open">, ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  /** Dismiss modal when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  role?: StrInput;
}

/** Liquid Glass `<Modal>` wrapper with automatic `Escape` key dismissal, ARIA dialog semantics, and dark backdrop support. */
export function KitModal({
  open,
  defaultOpen = false,
  onClose,
  onOpenChange,
  closeOnEscape = true,
  role = "dialog",
  backdropClass,
  cardClass,
  backdropStyle,
  cardStyle,
  children,
  ...rest
}: KitModalProps) {
  const { resolvedOpen, resolvedClose } = resolveKitOpenState(
    open,
    defaultOpen,
    onClose,
    onOpenChange,
    "modal_open",
  );
  registerOverlayEscapeShortcut(resolvedOpen, resolvedClose, closeOnEscape, "Dismiss modal");
  return (
    <Modal
      open={resolvedOpen}
      onClose={resolvedClose}
      backdropClass={cn(DEFAULT_KIT_BACKDROP_CLASS, backdropClass)}
      cardClass={cn(
        "w-full max-w-md p-6 rounded-2xl bg-white/88 border border-[#151618]/8 shadow-2xl dark:bg-[#18191b]/90 dark:border-white/10",
        cardClass,
      )}
      backdropStyle={backdropStyle}
      cardStyle={cardStyle}
    >
      <Column role={role} aria-modal={rest["aria-modal"] ?? true} {...rest} class="w-full">
        {children}
      </Column>
    </Modal>
  );
}

export interface KitDialogProps extends ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onClose?: EventHandler;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  /** Dismiss dialog when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  title: StrInput;
  description?: StrInput;
  footer?: DrakiChild;
  role?: StrInput;
  className?: string;
  class?: string;
  cardClassName?: string;
  backdropClassName?: string;
  children?: DrakiChild;
}

/** Frosted iOS 26 Liquid Glass modal sheet with spring entrance and Escape key dismissal (place inside a `<Stack>`). */
export function KitDialog({
  open,
  defaultOpen = false,
  onClose,
  onOpenChange,
  closeOnEscape = true,
  title,
  description,
  footer,
  role = "dialog",
  className,
  class: klass,
  cardClassName,
  backdropClassName,
  children,
  ...rest
}: KitDialogProps) {
  const { resolvedOpen, resolvedClose } = resolveKitOpenState(
    open,
    defaultOpen,
    onClose,
    onOpenChange,
    "dialog_open",
  );
  registerOverlayEscapeShortcut(resolvedOpen, resolvedClose, closeOnEscape, "Dismiss dialog");
  const outerSizing = extractOverlaySizingClasses(false, className, klass);
  const ariaLabel =
    rest["aria-label"] !== undefined
      ? rest["aria-label"]
      : rest["aria-labelledby"] === undefined
        ? title
        : undefined;
  const callerText = hasCallerTextColorClass(className, klass);

  return (
    <Modal
      open={resolvedOpen}
      onClose={resolvedClose}
      backdropClass={cn(DEFAULT_KIT_BACKDROP_CLASS, backdropClassName)}
      cardClass={cn("w-full max-w-md", outerSizing, cardClassName)}
    >
      <Motion
        initial={{ y: 10, scale: 0.97, opacity: 0.01 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.modal}
      >
        <GpuiGlass
          variant="sheet"
          class={cn(
            "w-full p-6 rounded-2xl bg-white/88 border border-[#151618]/8 shadow-2xl dark:bg-[#18191b]/90 dark:border-white/10",
            className,
            klass,
          )}
        >
          <Column
            role={role}
            aria-modal={rest["aria-modal"] ?? true}
            {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
            {...rest}
            class="w-full gap-4"
          >
            <Column class="w-full gap-1">
              <Text
                class={cn(
                  "text-base font-semibold",
                  !callerText.light && "text-[#0d0e10]",
                  !callerText.dark && "dark:text-[#f2f3f5]",
                )}
              >
                {title}
              </Text>
              {description ? (
                <Text class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">
                  {description}
                </Text>
              ) : null}
            </Column>
            <Column class="w-full gap-3">{children}</Column>
            {footer ? <Row class="w-full gap-2 items-center">{footer}</Row> : null}
          </Column>
        </GpuiGlass>
      </Motion>
    </Modal>
  );
}

export interface KitAlertDialogProps extends ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onClose?: EventHandler;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  onCancel?: EventHandler;
  onConfirm?: EventHandler;
  /** Dismiss alert dialog when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  /** Allow backdrop clicks to trigger `onCancel ?? onClose` (default: `false` for alert dialogs). */
  closeOnBackdropClick?: boolean;
  title: StrInput;
  description?: StrInput;
  confirmLabel?: StrInput;
  cancelLabel?: StrInput;
  confirmDisabled?: BoolInput;
  destructive?: boolean;
  footer?: DrakiChild;
  role?: StrInput;
  className?: string;
  class?: string;
  cardClassName?: string;
  backdropClassName?: string;
  children?: DrakiChild;
}

/** Frosted Liquid Glass confirmation AlertDialog with `role="alertdialog"`, Escape dismissal, and semantic actions. */
export function KitAlertDialog({
  open,
  defaultOpen = false,
  onClose,
  onOpenChange,
  onCancel,
  onConfirm,
  closeOnEscape = true,
  closeOnBackdropClick = false,
  title,
  description,
  confirmLabel = "Confirm",
  cancelLabel = "Cancel",
  confirmDisabled,
  destructive = false,
  footer,
  role = "alertdialog",
  className,
  class: klass,
  cardClassName,
  backdropClassName,
  children,
  ...rest
}: KitAlertDialogProps) {
  const { resolvedOpen, resolvedClose } = resolveKitOpenState(
    open,
    defaultOpen,
    onCancel ?? onClose,
    onOpenChange,
    "alert_dialog_open",
  );
  registerOverlayEscapeShortcut(
    resolvedOpen,
    resolvedClose,
    closeOnEscape,
    "Dismiss alert dialog",
  );
  const outerSizing = extractOverlaySizingClasses(false, className, klass);
  const ariaLabel =
    rest["aria-label"] !== undefined
      ? rest["aria-label"]
      : rest["aria-labelledby"] === undefined
        ? title
        : undefined;

  const resolvedFooter =
    footer !== undefined ? (
      footer
    ) : resolvedClose || onConfirm ? (
      <>
        {resolvedClose ? (
          <KitButton variant="subtle" size="sm" onClick={resolvedClose}>
            {cancelLabel}
          </KitButton>
        ) : null}
        {onConfirm ? (
          <KitButton
            variant={destructive ? "destructive" : "primary"}
            size="sm"
            disabled={confirmDisabled}
            onClick={onConfirm}
          >
            {confirmLabel}
          </KitButton>
        ) : null}
      </>
    ) : undefined;

  return (
    <Modal
      open={resolvedOpen}
      onClose={closeOnBackdropClick ? resolvedClose : undefined}
      backdropClass={cn(DEFAULT_KIT_BACKDROP_CLASS, backdropClassName)}
      cardClass={cn("w-full max-w-md", outerSizing, cardClassName)}
    >
      <Motion
        initial={{ y: 10, scale: 0.97, opacity: 0.01 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.modal}
      >
        <GpuiGlass
          variant="sheet"
          class={cn(
            "w-full p-6 rounded-2xl bg-white/88 border border-[#151618]/8 shadow-2xl dark:bg-[#18191b]/90 dark:border-white/10",
            className,
            klass,
          )}
        >
          <Column
            role={role}
            aria-modal={rest["aria-modal"] ?? true}
            {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
            {...rest}
            class="w-full gap-4"
          >
            <Column class="w-full gap-1">
              <Text class="text-base font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
                {title}
              </Text>
              {description ? (
                <Text class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">
                  {description}
                </Text>
              ) : null}
            </Column>
            {children ? <Column class="w-full gap-3">{children}</Column> : null}
            {resolvedFooter ? (
              <Row class="w-full gap-2 items-center">{resolvedFooter}</Row>
            ) : null}
          </Column>
        </GpuiGlass>
      </Motion>
    </Modal>
  );
}

export type KitSheetSide = "right" | "left" | "top" | "bottom";

const VALID_KIT_SHEET_SIDES = new Set<string>(["right", "left", "top", "bottom"]);

export interface KitSheetProps extends ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onClose?: EventHandler;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  /** Dismiss sheet when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  /** Viewport edge from which the sheet slides in (default: `"right"`). */
  side?: KitSheetSide;
  title?: StrInput;
  description?: StrInput;
  footer?: DrakiChild;
  role?: StrInput;
  className?: string;
  class?: string;
  cardClassName?: string;
  backdropClassName?: string;
  children?: DrakiChild;
}

/** Frosted Liquid Glass edge-docked Sheet drawer overlay with spring motion and Escape dismissal. */
export function KitSheet({
  open,
  defaultOpen = false,
  onClose,
  onOpenChange,
  closeOnEscape = true,
  side = "right",
  title,
  description,
  footer,
  role = "dialog",
  className,
  class: klass,
  cardClassName,
  backdropClassName,
  children,
  ...rest
}: KitSheetProps) {
  if (!VALID_KIT_SHEET_SIDES.has(side)) {
    throw new StaticEvalError(
      `<KitSheet side="${String(side)}"> must be "right", "left", "top", or "bottom".`,
      { tag: "KitSheet", prop: "side" },
    );
  }
  const { resolvedOpen, resolvedClose } = resolveKitOpenState(
    open,
    defaultOpen,
    onClose,
    onOpenChange,
    "sheet_open",
  );
  registerOverlayEscapeShortcut(resolvedOpen, resolvedClose, closeOnEscape, "Dismiss sheet");

  const outerSizing = extractOverlaySizingClasses(true, className, klass);
  const backdropAlign =
    side === "right"
      ? "justify-end content-start"
      : side === "left"
        ? "justify-start content-start"
        : side === "top"
          ? "justify-center content-start"
          : "justify-center content-end";
  const defaultOuterCard =
    side === "right" || side === "left" ? "w-full max-w-md h-full" : "w-full";
  const defaultInnerSurface =
    side === "right" || side === "left"
      ? "w-full h-full p-6 bg-white/88 border border-[#151618]/8 shadow-2xl dark:bg-[#18191b]/90 dark:border-white/10"
      : "w-full p-6 bg-white/88 border border-[#151618]/8 shadow-2xl dark:bg-[#18191b]/90 dark:border-white/10";
  const motionInitial =
    side === "right"
      ? { x: 24, opacity: 0.01 }
      : side === "left"
        ? { x: -24, opacity: 0.01 }
        : side === "top"
          ? { y: -24, opacity: 0.01 }
          : { y: 24, opacity: 0.01 };
  const motionAnimate =
    side === "right" || side === "left"
      ? { x: 0, opacity: 1 }
      : { y: 0, opacity: 1 };
  const ariaLabel =
    rest["aria-label"] !== undefined
      ? rest["aria-label"]
      : rest["aria-labelledby"] === undefined && title !== undefined
        ? title
        : undefined;

  return (
    <Modal
      open={resolvedOpen}
      onClose={resolvedClose}
      backdropClass={cn(
        "w-full h-full bg-[#0d0e10]/40 dark:bg-black/62",
        backdropAlign,
        backdropClassName,
      )}
      cardClass={cn(defaultOuterCard, outerSizing, cardClassName)}
    >
      <Motion
        initial={motionInitial}
        animate={motionAnimate}
        transition={springs.modal}
      >
        <GpuiGlass
          variant="sheet"
          class={cn(defaultInnerSurface, className, klass)}
        >
          <Column
            role={role}
            aria-modal={rest["aria-modal"] ?? true}
            {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
            {...rest}
            class="w-full h-full gap-4"
          >
            {title || description ? (
              <Column class="w-full gap-1">
                {title ? (
                  <Text class="text-base font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
                    {title}
                  </Text>
                ) : null}
                {description ? (
                  <Text class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">
                    {description}
                  </Text>
                ) : null}
              </Column>
            ) : null}
            <Column class="w-full gap-3">{children}</Column>
            {footer ? <Row class="w-full gap-2 items-center">{footer}</Row> : null}
          </Column>
        </GpuiGlass>
      </Motion>
    </Modal>
  );
}

export type KitPopoverSide = "bottom" | "top" | "left" | "right";

const VALID_KIT_POPOVER_SIDES = new Set<string>(["bottom", "top", "left", "right"]);

export interface KitPopoverProps extends ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  onClose?: EventHandler;
  closeOnEscape?: boolean;
  side?: KitPopoverSide;
  trigger?: DrakiChild;
  triggerLabel?: StrInput;
  disabled?: BoolInput;
  focused?: BoolInput;
  title?: StrInput;
  description?: StrInput;
  role?: StrInput;
  className?: string;
  class?: string;
  contentClassName?: string;
  children?: DrakiChild;
}

/** Frosted Liquid Glass Popover with controlled/uncontrolled state and Escape dismissal. */
export function KitPopover({
  open,
  defaultOpen = false,
  onOpenChange,
  onClose,
  closeOnEscape = true,
  side = "bottom",
  trigger,
  triggerLabel,
  disabled,
  focused,
  title,
  description,
  role = "dialog",
  className,
  class: klass,
  contentClassName,
  children,
  ...rest
}: KitPopoverProps) {
  if (!VALID_KIT_POPOVER_SIDES.has(side)) {
    throw new StaticEvalError(
      `<KitPopover side="${String(side)}"> must be "bottom", "top", "left", or "right".`,
      { tag: "KitPopover", prop: "side" },
    );
  }
  const isStaticDisabled = disabled === true;
  const { resolvedOpen, resolvedClose, resolvedToggle } = resolveKitOpenState(
    open,
    defaultOpen,
    onClose,
    onOpenChange,
    "popover_open",
  );
  const effectiveOpen: BoolInput = isStaticDisabled ? false : resolvedOpen;
  registerOverlayEscapeShortcut(effectiveOpen, resolvedClose, closeOnEscape, "Dismiss popover");

  const ariaLabel =
    rest["aria-label"] !== undefined
      ? rest["aria-label"]
      : title ?? triggerLabel;
  const motionInitial =
    side === "top"
      ? { y: -6, opacity: 0.01 }
      : side === "bottom"
        ? { y: 6, opacity: 0.01 }
        : side === "left"
          ? { x: -6, opacity: 0.01 }
          : { x: 6, opacity: 0.01 };

  const panelNode = (
    <Show when={effectiveOpen}>
      <Motion
        initial={motionInitial}
        animate={{ x: 0, y: 0, opacity: 1 }}
        transition={springs.modal}
      >
        <GpuiGlass
          {...rest}
          variant="elevated"
          role={role}
          data-side={side}
          {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
          class={cn(
            "w-full max-w-sm p-4 rounded-2xl bg-white/90 border border-[#151618]/10 text-[#0d0e10] shadow-lg dark:bg-[#18191b]/92 dark:border-white/12 dark:text-[#f2f3f5]",
            contentClassName,
            className,
            klass,
          )}
        >
          <Column class="w-full gap-2">
            {title || description ? (
              <Column class="w-full gap-1">
                {title ? (
                  <Text class="text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
                    {title}
                  </Text>
                ) : null}
                {description ? (
                  <Text class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">
                    {description}
                  </Text>
                ) : null}
              </Column>
            ) : null}
            {children}
          </Column>
        </GpuiGlass>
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
        aria-haspopup="dialog"
        aria-expanded={effectiveOpen}
        onClick={isStaticDisabled ? undefined : resolvedToggle}
      >
        {triggerLabel}
      </KitButton>
    ) : null;

  if (!triggerNode) {
    return panelNode;
  }

  return (
    <Column class="gap-1.5 items-start">
      {side === "top" ? panelNode : null}
      {triggerNode}
      {side !== "top" ? panelNode : null}
    </Column>
  );
}

export const kitToastVariants = cva(
  "w-full max-w-sm p-4 rounded-2xl border shadow-lg transition-colors duration-200",
  {
    variants: {
      variant: {
        default:
          "bg-white/92 border-[#151618]/10 text-[#0d0e10] dark:bg-[#18191b]/94 dark:border-white/12 dark:text-[#f2f3f5]",
        success:
          "bg-[#eefaf2] border-[#27a453]/26 text-[#145529] dark:bg-[#112418]/94 dark:border-[#45b164]/32 dark:text-[#c0f0cf]",
        warning:
          "bg-[#fef7ec] border-[#ed8100]/28 text-[#783f00] dark:bg-[#261a0e]/94 dark:border-[#f08a2a]/32 dark:text-[#fad6ae]",
        destructive:
          "bg-[#fef1f2] border-[#e12330]/28 text-[#7e1119] dark:bg-[#281215]/94 dark:border-[#f14348]/34 dark:text-[#ffc5c7]",
        info:
          "bg-[#eff6ff] border-[#006cec]/24 text-[#003f8c] dark:bg-[#101e30]/94 dark:border-[#1e89fd]/32 dark:text-[#bddbff]",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface KitToastProps
  extends VariantProps<typeof kitToastVariants>,
    ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onClose?: EventHandler;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  closeOnEscape?: boolean;
  title?: StrInput;
  description?: StrInput;
  action?: DrakiChild;
  dismissLabel?: StrInput;
  role?: "status" | "alert";
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Liquid Glass Toast notification with semantic `status`/`alert` live roles and Escape dismissal. */
export function KitToast({
  variant = "default",
  open,
  defaultOpen = true,
  onClose,
  onOpenChange,
  closeOnEscape = true,
  title,
  description,
  action,
  dismissLabel = "Dismiss",
  role,
  className,
  class: klass,
  children,
  ...rest
}: KitToastProps) {
  const { resolvedOpen, resolvedClose } = resolveKitOpenState(
    open,
    defaultOpen,
    onClose,
    onOpenChange,
    "toast_open",
  );
  registerOverlayEscapeShortcut(resolvedOpen, resolvedClose, closeOnEscape, "Dismiss toast");

  const resolvedRole = role ?? (variant === "destructive" ? "alert" : "status");
  const ariaLive =
    rest["aria-live"] !== undefined
      ? rest["aria-live"]
      : resolvedRole === "alert"
        ? "assertive"
        : "polite";
  const callerText = hasCallerTextColorClass(className, klass);

  return (
    <Show when={resolvedOpen}>
      <Motion
        initial={{ y: 8, opacity: 0.01 }}
        animate={{ y: 0, opacity: 1 }}
        transition={springs.modal}
      >
        <GpuiGlass
          {...rest}
          variant="elevated"
          role={resolvedRole}
          aria-live={ariaLive}
          aria-atomic={rest["aria-atomic"] ?? true}
          class={cn(kitToastVariants({ variant }), className, klass)}
        >
          <Row class="w-full gap-3 items-start">
            <Column class="w-full gap-1">
              {title ? (
                <Text
                  class={cn(
                    "text-[13px] font-semibold",
                    !callerText.light && "text-[#0d0e10]",
                    !callerText.dark && "dark:text-[#f2f3f5]",
                  )}
                >
                  {title}
                </Text>
              ) : null}
              {description ? (
                <Text class="text-xs text-[#4a4c50] dark:text-[#c4c6ca]">
                  {description}
                </Text>
              ) : null}
              {children}
            </Column>
            {action ? action : null}
            {resolvedClose ? <Spacer /> : null}
            {resolvedClose ? (
              <KitButton
                variant="ghost"
                size="sm"
                aria-label={typeof dismissLabel === "string" ? dismissLabel : "Dismiss notification"}
                onClick={resolvedClose}
              >
                {dismissLabel}
              </KitButton>
            ) : null}
          </Row>
        </GpuiGlass>
      </Motion>
    </Show>
  );
}

export interface KitToastViewportProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitToastViewport({
  role = "region",
  className,
  class: klass,
  children,
  ...rest
}: KitToastViewportProps) {
  return (
    <Column
      {...rest}
      role={role}
      aria-label={rest["aria-label"] ?? "Notifications"}
      aria-live={rest["aria-live"] ?? "polite"}
      class={cn("w-full max-w-sm gap-2 p-4", className, klass)}
    >
      {children}
    </Column>
  );
}

export interface KitEmptyStateProps extends ExtraHtmlAttrs {
  icon?: DrakiChild;
  title: StrInput;
  description?: StrInput;
  action?: DrakiChild;
  role?: StrInput;
  className?: string;
  class?: string;
}

export function KitEmptyState({
  icon,
  title,
  description,
  action,
  role = "status",
  className,
  class: klass,
  ...rest
}: KitEmptyStateProps) {
  return (
    <GpuiGlass
      {...rest}
      variant="elevated"
      role={role}
      class={cn(
        "w-full p-8 rounded-2xl border border-[#151618]/8 bg-white/84 dark:border-white/10 dark:bg-[#18191b]/86",
        className,
        klass,
      )}
    >
      <Column class="w-full gap-3 items-center">
        {icon ? icon : null}
        <Text class="text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
          {title}
        </Text>
        {description ? (
          <Text class="text-xs text-[#4a4c50] dark:text-[#b4b6ba]">
            {description}
          </Text>
        ) : null}
        {action ? action : null}
      </Column>
    </GpuiGlass>
  );
}

export interface KitScrollPanelProps extends ExtraHtmlAttrs {
  id?: string;
  disabled?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function KitScrollPanel({
  id,
  disabled,
  role,
  className,
  class: klass,
  children,
  ...rest
}: KitScrollPanelProps) {
  return (
    <ScrollArea
      {...rest}
      {...(role !== undefined ? { role } : {})}
      id={id}
      disabled={disabled}
      class={cn("w-full h-full", className, klass)}
    >
      {children}
    </ScrollArea>
  );
}

export type KitMarkdownEditorProps = Omit<TextEditorProps, "class" | "className"> &
  ExtraHtmlAttrs & {
    className?: string;
    class?: string;
  };

/** Typora-inspired distraction-free Markdown editor surface backed by `gpui-component` Textarea. */
export function KitMarkdownEditor({
  className,
  class: klass,
  role,
  ...rest
}: KitMarkdownEditorProps) {
  return (
    <GpuiSurface
      variant="canvas"
      class={cn(
        "w-full h-full p-8 bg-white dark:bg-[#121315] text-[#0d0e10] dark:text-[#f2f3f5]",
        className,
        klass,
      )}
    >
      <TextEditor
        role={role ?? "textbox"}
        class="h-full text-[15px]"
        {...rest}
      />
    </GpuiSurface>
  );
}

export type KitMarkdownViewProps = Omit<GpuiMarkdownProps, "class" | "className"> &
  ExtraHtmlAttrs & {
    className?: string;
    class?: string;
  };

/** Typora-inspired Markdown reading canvas backed by `gpui_component::text::TextView::markdown`. */
export function KitMarkdownView({
  className,
  class: klass,
  selectable = true,
  role,
  ...rest
}: KitMarkdownViewProps) {
  return (
    <ScrollArea class="w-full h-full bg-white dark:bg-[#121315]">
      <GpuiSurface
        variant="canvas"
        class={cn(
          "w-full max-w-3xl p-8 bg-white dark:bg-[#121315] text-[#0d0e10] dark:text-[#f2f3f5]",
          className,
          klass,
        )}
      >
        <GpuiMarkdown
          {...(role !== undefined ? { role } : {})}
          selectable={selectable}
          class="w-full text-[15px] text-[#0d0e10] dark:text-[#f2f3f5]"
          {...rest}
        />
      </GpuiSurface>
    </ScrollArea>
  );
}

export interface KitResizableSplitProps extends ExtraHtmlAttrs {
  id?: string;
  axis?: "horizontal" | "vertical";
  ratio?: number;
  spacing?: number;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Native draggable split-pane layout backed by `gpui_component::h_resizable` / `v_resizable`. */
export function KitResizableSplit({
  id,
  axis = "horizontal",
  ratio,
  spacing,
  role,
  className,
  class: klass,
  children,
  ...rest
}: KitResizableSplitProps) {
  return (
    <GpuiResizable
      {...rest}
      {...(role !== undefined ? { role } : {})}
      id={id}
      axis={axis}
      ratio={ratio}
      spacing={spacing}
      class={cn("w-full h-full", className, klass)}
    >
      {children}
    </GpuiResizable>
  );
}
