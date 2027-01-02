/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import { cva, type VariantProps } from "class-variance-authority";
import {
  Column,
  Container,
  Modal,
  Row,
  ScrollArea,
  Show,
  Spacer,
  StaticEvalError,
  Text,
  Tooltip,
  type BatchableAction,
  type BoolInput,
  type BoolSetter,
  type DrakiChild,
  type EventHandler,
  type ModalProps,
  type NumInput,
  type StrInput,
  type TooltipProps,
} from "@draki/core";
import { Motion, springs } from "@draki/motion";
import { Button } from "./button.tsx";
import {
  batchUnitActions,
  cn,
  hasCallerTextColorClass,
  tryUseBoolState,
  tryUseShortcut,
  type ExtraHtmlAttrs,
} from "./utils.ts";

const DEFAULT_BACKDROP_CLASS =
  "w-full h-full bg-black/60 dark:bg-black/75 justify-center content-center p-6";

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

function resolveOpenState(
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

export interface UiModalProps extends Omit<ModalProps, "open">, ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  /** Dismiss modal when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  role?: StrInput;
}

/** Shadcn-styled `<Modal>` wrapper with automatic `Escape` key dismissal, ARIA dialog semantics, and dark backdrop support. */
export function UiModal({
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
}: UiModalProps) {
  const { resolvedOpen, resolvedClose } = resolveOpenState(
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
      backdropClass={cn(DEFAULT_BACKDROP_CLASS, backdropClass)}
      cardClass={cn(
        "w-full max-w-md p-6 rounded-xl bg-white dark:bg-zinc-950 border border-zinc-200 dark:border-zinc-800 shadow-2xl",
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

export interface DialogProps extends ExtraHtmlAttrs {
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

/** Shadcn-style native Modal Dialog with smooth entrance Motion animation and Escape key dismissal. */
export function Dialog({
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
}: DialogProps) {
  const { resolvedOpen, resolvedClose } = resolveOpenState(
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
      backdropClass={cn(DEFAULT_BACKDROP_CLASS, backdropClassName)}
      cardClass={cn("w-full max-w-md", outerSizing, cardClassName)}
    >
      <Motion
        initial={{ y: 8, scale: 0.97, opacity: 0.01 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.modal}
      >
        <Container
          class={cn(
            "w-full p-6 rounded-xl bg-white border border-zinc-200 shadow-2xl dark:bg-zinc-950 dark:border-zinc-800",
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
                  !callerText.light && "text-zinc-950",
                  !callerText.dark && "dark:text-zinc-50",
                )}
              >
                {title}
              </Text>
              {description ? (
                <Text class="text-xs text-zinc-600 dark:text-zinc-400">
                  {description}
                </Text>
              ) : null}
            </Column>
            <Column class="w-full gap-3">{children}</Column>
            {footer ? (
              <Row class="w-full gap-2 items-center">{footer}</Row>
            ) : null}
          </Column>
        </Container>
      </Motion>
    </Modal>
  );
}

export interface AlertDialogProps extends ExtraHtmlAttrs {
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

/** Shadcn-style confirmation AlertDialog with `role="alertdialog"`, Escape dismissal, and semantic actions. */
export function AlertDialog({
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
}: AlertDialogProps) {
  const { resolvedOpen, resolvedClose } = resolveOpenState(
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
          <Button variant="outline" size="sm" onClick={resolvedClose}>
            {cancelLabel}
          </Button>
        ) : null}
        {onConfirm ? (
          <Button
            variant={destructive ? "destructive" : "default"}
            size="sm"
            disabled={confirmDisabled}
            onClick={onConfirm}
          >
            {confirmLabel}
          </Button>
        ) : null}
      </>
    ) : undefined;

  return (
    <Modal
      open={resolvedOpen}
      onClose={closeOnBackdropClick ? resolvedClose : undefined}
      backdropClass={cn(DEFAULT_BACKDROP_CLASS, backdropClassName)}
      cardClass={cn("w-full max-w-md", outerSizing, cardClassName)}
    >
      <Motion
        initial={{ y: 8, scale: 0.97, opacity: 0.01 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.modal}
      >
        <Container
          class={cn(
            "w-full p-6 rounded-xl bg-white border border-zinc-200 shadow-2xl dark:bg-zinc-950 dark:border-zinc-800",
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
              <Text class="text-base font-semibold text-zinc-950 dark:text-zinc-50">
                {title}
              </Text>
              {description ? (
                <Text class="text-xs text-zinc-600 dark:text-zinc-400">
                  {description}
                </Text>
              ) : null}
            </Column>
            {children ? <Column class="w-full gap-3">{children}</Column> : null}
            {resolvedFooter ? (
              <Row class="w-full gap-2 items-center">{resolvedFooter}</Row>
            ) : null}
          </Column>
        </Container>
      </Motion>
    </Modal>
  );
}

export type SheetSide = "right" | "left" | "top" | "bottom";

const VALID_SHEET_SIDES = new Set<string>(["right", "left", "top", "bottom"]);

export interface SheetProps extends ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onClose?: EventHandler;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  /** Dismiss sheet when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  /** Viewport edge from which the sheet slides in (default: `"right"`). */
  side?: SheetSide;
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

/** Shadcn-style edge-docked Sheet drawer overlay with spring motion and Escape dismissal. */
export function Sheet({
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
}: SheetProps) {
  if (!VALID_SHEET_SIDES.has(side)) {
    throw new StaticEvalError(
      `<Sheet side="${String(side)}"> must be "right", "left", "top", or "bottom".`,
      { tag: "Sheet", prop: "side" },
    );
  }
  const { resolvedOpen, resolvedClose } = resolveOpenState(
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
    side === "right"
      ? "w-full h-full p-6 bg-white border-l border-zinc-200 shadow-2xl dark:bg-zinc-950 dark:border-zinc-800"
      : side === "left"
        ? "w-full h-full p-6 bg-white border-r border-zinc-200 shadow-2xl dark:bg-zinc-950 dark:border-zinc-800"
        : side === "top"
          ? "w-full p-6 bg-white border-b border-zinc-200 shadow-2xl dark:bg-zinc-950 dark:border-zinc-800"
          : "w-full p-6 bg-white border-t border-zinc-200 shadow-2xl dark:bg-zinc-950 dark:border-zinc-800";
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
        "w-full h-full bg-black/60 dark:bg-black/75",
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
        <Container class={cn(defaultInnerSurface, className, klass)}>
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
                  <Text class="text-base font-semibold text-zinc-950 dark:text-zinc-50">
                    {title}
                  </Text>
                ) : null}
                {description ? (
                  <Text class="text-xs text-zinc-600 dark:text-zinc-400">
                    {description}
                  </Text>
                ) : null}
              </Column>
            ) : null}
            <Column class="w-full gap-3">{children}</Column>
            {footer ? (
              <Row class="w-full gap-2 items-center">{footer}</Row>
            ) : null}
          </Column>
        </Container>
      </Motion>
    </Modal>
  );
}

export type PopoverSide = "bottom" | "top" | "left" | "right";

const VALID_POPOVER_SIDES = new Set<string>(["bottom", "top", "left", "right"]);

export interface PopoverProps extends ExtraHtmlAttrs {
  open?: BoolInput;
  defaultOpen?: boolean;
  onOpenChange?: BoolSetter | ((open: boolean) => BatchableAction);
  onClose?: EventHandler;
  closeOnEscape?: boolean;
  side?: PopoverSide;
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

/** Accessible Popover with controlled/uncontrolled open state, Escape dismissal, and dark-mode contrast tokens. */
export function Popover({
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
}: PopoverProps) {
  if (!VALID_POPOVER_SIDES.has(side)) {
    throw new StaticEvalError(
      `<Popover side="${String(side)}"> must be "bottom", "top", "left", or "right".`,
      { tag: "Popover", prop: "side" },
    );
  }
  const isStaticDisabled = disabled === true;
  const { resolvedOpen, resolvedClose, resolvedToggle } = resolveOpenState(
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
        <Container
          {...rest}
          role={role}
          data-side={side}
          {...(ariaLabel !== undefined ? { "aria-label": ariaLabel } : {})}
          class={cn(
            "w-full max-w-sm p-4 rounded-xl bg-white border border-zinc-200 text-zinc-950 shadow-lg dark:bg-zinc-900 dark:border-zinc-800 dark:text-zinc-50",
            contentClassName,
            className,
            klass,
          )}
        >
          <Column class="w-full gap-2">
            {title || description ? (
              <Column class="w-full gap-1">
                {title ? (
                  <Text class="text-sm font-semibold text-zinc-950 dark:text-zinc-50">
                    {title}
                  </Text>
                ) : null}
                {description ? (
                  <Text class="text-xs text-zinc-600 dark:text-zinc-400">
                    {description}
                  </Text>
                ) : null}
              </Column>
            ) : null}
            {children}
          </Column>
        </Container>
      </Motion>
    </Show>
  );

  const triggerNode =
    trigger !== undefined ? (
      trigger
    ) : triggerLabel !== undefined ? (
      <Button
        variant="outline"
        size="sm"
        disabled={disabled}
        focused={focused}
        aria-haspopup="dialog"
        aria-expanded={effectiveOpen}
        onClick={isStaticDisabled ? undefined : resolvedToggle}
      >
        {triggerLabel}
      </Button>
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

export const toastVariants = cva(
  "w-full max-w-sm p-4 rounded-xl border shadow-lg transition-colors duration-200",
  {
    variants: {
      variant: {
        default:
          "bg-white border-zinc-200 text-zinc-950 dark:bg-zinc-900 dark:border-zinc-800 dark:text-zinc-50",
        success:
          "bg-emerald-50 border-emerald-200 text-emerald-950 dark:bg-emerald-950 dark:border-emerald-800 dark:text-emerald-50",
        warning:
          "bg-amber-50 border-amber-200 text-amber-950 dark:bg-amber-950 dark:border-amber-800 dark:text-amber-50",
        destructive:
          "bg-red-50 border-red-200 text-red-950 dark:bg-red-950 dark:border-red-800 dark:text-red-50",
        info:
          "bg-blue-50 border-blue-200 text-blue-950 dark:bg-blue-950 dark:border-blue-800 dark:text-blue-50",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface ToastProps
  extends VariantProps<typeof toastVariants>,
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

/** Accessible Toast notification surface with semantic `status`/`alert` live region roles and Escape dismissal. */
export function Toast({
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
}: ToastProps) {
  const { resolvedOpen, resolvedClose } = resolveOpenState(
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
        <Container
          {...rest}
          role={resolvedRole}
          aria-live={ariaLive}
          aria-atomic={rest["aria-atomic"] ?? true}
          class={cn(toastVariants({ variant }), className, klass)}
        >
          <Row class="w-full gap-3 items-start">
            <Column class="w-full gap-1">
              {title ? (
                <Text
                  class={cn(
                    "text-sm font-semibold",
                    !callerText.light && "text-zinc-950",
                    !callerText.dark && "dark:text-zinc-50",
                  )}
                >
                  {title}
                </Text>
              ) : null}
              {description ? (
                <Text class="text-xs text-zinc-700 dark:text-zinc-300">
                  {description}
                </Text>
              ) : null}
              {children}
            </Column>
            {action ? action : null}
            {resolvedClose ? (
              <Spacer />
            ) : null}
            {resolvedClose ? (
              <Button
                variant="ghost"
                size="sm"
                aria-label={typeof dismissLabel === "string" ? dismissLabel : "Dismiss notification"}
                onClick={resolvedClose}
              >
                {dismissLabel}
              </Button>
            ) : null}
          </Row>
        </Container>
      </Motion>
    </Show>
  );
}

export interface ToastViewportProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Accessible live notification region for stacking Toast notifications. */
export function ToastViewport({
  role = "region",
  className,
  class: klass,
  children,
  ...rest
}: ToastViewportProps) {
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

export function UiTooltip({
  position = "top",
  gap = 6,
  ...rest
}: TooltipProps) {
  return <Tooltip position={position} gap={gap} {...rest} />;
}

export interface EmptyStateProps extends ExtraHtmlAttrs {
  icon?: DrakiChild;
  title: StrInput;
  description?: StrInput;
  action?: DrakiChild;
  role?: StrInput;
  className?: string;
  class?: string;
}

export function EmptyState({
  icon,
  title,
  description,
  action,
  role = "status",
  className,
  class: klass,
  ...rest
}: EmptyStateProps) {
  return (
    <Container
      {...rest}
      role={role}
      class={cn(
        "w-full p-8 rounded-xl border border-zinc-200 bg-zinc-50/70 dark:border-zinc-800 dark:bg-zinc-900/50",
        className,
        klass,
      )}
    >
      <Column class="w-full gap-3 items-center">
        {icon ? icon : null}
        <Text class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
          {title}
        </Text>
        {description ? (
          <Text class="text-xs text-zinc-600 dark:text-zinc-400">
            {description}
          </Text>
        ) : null}
        {action ? action : null}
      </Column>
    </Container>
  );
}

export interface ScrollPanelProps extends ExtraHtmlAttrs {
  id?: string;
  disabled?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

export function ScrollPanel({
  id,
  disabled,
  role,
  className,
  class: klass,
  children,
  ...rest
}: ScrollPanelProps) {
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
