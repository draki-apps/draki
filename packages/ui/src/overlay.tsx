/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Container,
  Modal,
  Row,
  ScrollArea,
  StaticEvalError,
  Text,
  Tooltip,
  useShortcut,
  type BoolInput,
  type DrakiChild,
  type EventHandler,
  type ModalProps,
  type NumInput,
  type ShortcutAction,
  type StrInput,
  type TooltipProps,
} from "@draki/core";
import { Motion, springs } from "@draki/motion";
import { Button } from "./button.tsx";
import { cn } from "./utils.ts";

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

function registerOverlayEscapeShortcut(
  open: BoolInput,
  onClose: EventHandler | undefined,
  closeOnEscape = true,
  description = "Dismiss active overlay",
): void {
  if (!closeOnEscape || onClose === undefined || open === false) {
    return;
  }
  try {
    useShortcut("Escape", onClose as ShortcutAction, {
      when: open,
      allowInInput: true,
      description,
    });
  } catch (err) {
    if (
      err instanceof StaticEvalError &&
      err.message.includes("compile-time component evaluation")
    ) {
      return;
    }
    throw err;
  }
}

export interface UiModalProps extends ModalProps {
  /** Dismiss modal when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
}

/** Shadcn-styled `<Modal>` wrapper with automatic `Escape` key dismissal and dark backdrop support. */
export function UiModal({
  open,
  onClose,
  closeOnEscape = true,
  backdropClass,
  cardClass,
  children,
  ...rest
}: UiModalProps) {
  registerOverlayEscapeShortcut(open, onClose, closeOnEscape, "Dismiss modal");
  return (
    <Modal
      open={open}
      onClose={onClose}
      backdropClass={cn(DEFAULT_BACKDROP_CLASS, backdropClass)}
      cardClass={cn(
        "w-full max-w-md p-6 rounded-xl bg-white dark:bg-zinc-950 border border-zinc-200 dark:border-zinc-800 shadow-2xl",
        cardClass,
      )}
      {...rest}
    >
      {children}
    </Modal>
  );
}

export interface DialogProps {
  open: BoolInput;
  onClose?: EventHandler;
  /** Dismiss dialog when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  title: StrInput;
  description?: StrInput;
  footer?: DrakiChild;
  className?: string;
  class?: string;
  cardClassName?: string;
  backdropClassName?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Shadcn-style native Modal Dialog with smooth entrance Motion animation and Escape key dismissal. */
export function Dialog({
  open,
  onClose,
  closeOnEscape = true,
  title,
  description,
  footer,
  className,
  class: klass,
  cardClassName,
  backdropClassName,
  children,
  ...rest
}: DialogProps) {
  registerOverlayEscapeShortcut(open, onClose, closeOnEscape, "Dismiss dialog");
  const outerSizing = extractOverlaySizingClasses(false, className, klass);

  return (
    <Modal
      open={open}
      onClose={onClose}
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
          <Column role="dialog" aria-modal="true" {...rest} class="w-full gap-4">
            <Column class="w-full gap-1">
              <Text class="text-base font-semibold text-zinc-950 dark:text-zinc-50">
                {title}
              </Text>
              {description ? (
                <Text class="text-xs text-zinc-500 dark:text-zinc-400">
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

export interface AlertDialogProps {
  open: BoolInput;
  onClose?: EventHandler;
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
  destructive?: boolean;
  footer?: DrakiChild;
  className?: string;
  class?: string;
  cardClassName?: string;
  backdropClassName?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Shadcn-style confirmation AlertDialog with `role="alertdialog"`, Escape dismissal, and semantic actions. */
export function AlertDialog({
  open,
  onClose,
  onCancel,
  onConfirm,
  closeOnEscape = true,
  closeOnBackdropClick = false,
  title,
  description,
  confirmLabel = "Confirm",
  cancelLabel = "Cancel",
  destructive = false,
  footer,
  className,
  class: klass,
  cardClassName,
  backdropClassName,
  children,
  ...rest
}: AlertDialogProps) {
  const dismissHandler = onCancel ?? onClose;
  registerOverlayEscapeShortcut(open, dismissHandler, closeOnEscape, "Dismiss alert dialog");
  const outerSizing = extractOverlaySizingClasses(false, className, klass);

  const resolvedFooter =
    footer !== undefined ? (
      footer
    ) : dismissHandler || onConfirm ? (
      <>
        {dismissHandler ? (
          <Button variant="outline" size="sm" onClick={dismissHandler}>
            {cancelLabel}
          </Button>
        ) : null}
        {onConfirm ? (
          <Button
            variant={destructive ? "destructive" : "default"}
            size="sm"
            onClick={onConfirm}
          >
            {confirmLabel}
          </Button>
        ) : null}
      </>
    ) : undefined;

  return (
    <Modal
      open={open}
      onClose={closeOnBackdropClick ? dismissHandler : undefined}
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
          <Column role="alertdialog" aria-modal="true" {...rest} class="w-full gap-4">
            <Column class="w-full gap-1">
              <Text class="text-base font-semibold text-zinc-950 dark:text-zinc-50">
                {title}
              </Text>
              {description ? (
                <Text class="text-xs text-zinc-500 dark:text-zinc-400">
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

export interface SheetProps {
  open: BoolInput;
  onClose?: EventHandler;
  /** Dismiss sheet when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  /** Viewport edge from which the sheet slides in (default: `"right"`). */
  side?: SheetSide;
  title?: StrInput;
  description?: StrInput;
  footer?: DrakiChild;
  className?: string;
  class?: string;
  cardClassName?: string;
  backdropClassName?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Shadcn-style edge-docked Sheet drawer overlay with spring motion and Escape dismissal. */
export function Sheet({
  open,
  onClose,
  closeOnEscape = true,
  side = "right",
  title,
  description,
  footer,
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
  registerOverlayEscapeShortcut(open, onClose, closeOnEscape, "Dismiss sheet");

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

  return (
    <Modal
      open={open}
      onClose={onClose}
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
          <Column role="dialog" aria-modal="true" {...rest} class="w-full h-full gap-4">
            {title || description ? (
              <Column class="w-full gap-1">
                {title ? (
                  <Text class="text-base font-semibold text-zinc-950 dark:text-zinc-50">
                    {title}
                  </Text>
                ) : null}
                {description ? (
                  <Text class="text-xs text-zinc-500 dark:text-zinc-400">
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

export function UiTooltip({
  position = "top",
  gap = 6,
  ...rest
}: TooltipProps) {
  return <Tooltip position={position} gap={gap} {...rest} />;
}

export interface EmptyStateProps {
  icon?: DrakiChild;
  title: StrInput;
  description?: StrInput;
  action?: DrakiChild;
  className?: string;
  class?: string;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

export function EmptyState({
  icon,
  title,
  description,
  action,
  className,
  class: klass,
  ...rest
}: EmptyStateProps) {
  return (
    <Container
      {...rest}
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
          <Text class="text-xs text-zinc-500 dark:text-zinc-400">
            {description}
          </Text>
        ) : null}
        {action ? action : null}
      </Column>
    </Container>
  );
}

export interface ScrollPanelProps {
  id?: string;
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

export function ScrollPanel({
  id,
  className,
  class: klass,
  children,
  ...rest
}: ScrollPanelProps) {
  return (
    <ScrollArea {...rest} id={id} class={cn("w-full h-full", className, klass)}>
      {children}
    </ScrollArea>
  );
}
