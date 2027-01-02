/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Modal,
  Row,
  ScrollArea,
  Spacer,
  StaticEvalError,
  Text,
  TextEditor,
  useShortcut,
  type BoolInput,
  type DrakiChild,
  type EventHandler,
  type ModalProps,
  type NumInput,
  type ShortcutAction,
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
import { cn } from "./utils.ts";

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

export interface KitCardProps {
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Elevated opaque content surface card with hairline border and subtle depth. */
export function KitCard({ className, class: klass, children, ...rest }: KitCardProps) {
  return (
    <GpuiSurface
      {...rest}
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

export function KitCardHeader({ className, class: klass, children, ...rest }: KitCardProps) {
  return (
    <Column {...rest} class={cn("w-full p-5 gap-1", className, klass)}>
      {children}
    </Column>
  );
}

export function KitCardTitle({ className, class: klass, children, ...rest }: KitCardProps) {
  return (
    <Text
      {...rest}
      class={cn("text-base font-semibold text-[#0d0e10] dark:text-[#f2f3f5]", className, klass)}
    >
      {children}
    </Text>
  );
}

export function KitCardDescription({ className, class: klass, children, ...rest }: KitCardProps) {
  return (
    <Text {...rest} class={cn("text-xs text-[#5a5c60] dark:text-[#97989b]", className, klass)}>
      {children}
    </Text>
  );
}

export function KitCardContent({ className, class: klass, children, ...rest }: KitCardProps) {
  return (
    <Column {...rest} class={cn("w-full px-5 pb-5 gap-3", className, klass)}>
      {children}
    </Column>
  );
}

export function KitCardFooter({ className, class: klass, children, ...rest }: KitCardProps) {
  return (
    <Row {...rest} class={cn("w-full px-5 pb-5 gap-2 items-center", className, klass)}>
      {children}
    </Row>
  );
}

export interface KitChartCardProps {
  title: StrInput;
  description?: StrInput;
  badge?: DrakiChild;
  footer?: DrakiChild;
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Elevated Liquid Glass Card wrapper structured for `@draki/chart` visualizations in GPUI apps. */
export function KitChartCard({
  title,
  description,
  badge,
  footer,
  className,
  class: klass,
  children,
  ...rest
}: KitChartCardProps) {
  return (
    <KitCard {...rest} className={cn("w-full", className, klass)}>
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

export interface KitModalProps extends ModalProps {
  /** Dismiss modal when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
}

/** Liquid Glass `<Modal>` wrapper with automatic `Escape` key dismissal and dark backdrop support. */
export function KitModal({
  open,
  onClose,
  closeOnEscape = true,
  backdropClass,
  cardClass,
  children,
  ...rest
}: KitModalProps) {
  registerOverlayEscapeShortcut(open, onClose, closeOnEscape, "Dismiss modal");
  return (
    <Modal
      open={open}
      onClose={onClose}
      backdropClass={cn(DEFAULT_KIT_BACKDROP_CLASS, backdropClass)}
      cardClass={cn(
        "w-full max-w-md p-6 rounded-2xl bg-white/88 border border-[#151618]/8 shadow-2xl dark:bg-[#18191b]/90 dark:border-white/10",
        cardClass,
      )}
      {...rest}
    >
      {children}
    </Modal>
  );
}

export interface KitDialogProps {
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

/** Frosted iOS 26 Liquid Glass modal sheet with spring entrance and Escape key dismissal (place inside a `<Stack>`). */
export function KitDialog({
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
}: KitDialogProps) {
  registerOverlayEscapeShortcut(open, onClose, closeOnEscape, "Dismiss dialog");
  const outerSizing = extractOverlaySizingClasses(false, className, klass);

  return (
    <Modal
      open={open}
      onClose={onClose}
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
          <Column role="dialog" aria-modal="true" {...rest} class="w-full gap-4">
            <Column class="w-full gap-1">
              <Text class="text-base font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
                {title}
              </Text>
              {description ? (
                <Text class="text-xs text-[#5a5c60] dark:text-[#97989b]">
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

export interface KitAlertDialogProps {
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

/** Frosted Liquid Glass confirmation AlertDialog with `role="alertdialog"`, Escape dismissal, and semantic actions. */
export function KitAlertDialog({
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
}: KitAlertDialogProps) {
  const dismissHandler = onCancel ?? onClose;
  registerOverlayEscapeShortcut(open, dismissHandler, closeOnEscape, "Dismiss alert dialog");
  const outerSizing = extractOverlaySizingClasses(false, className, klass);

  const resolvedFooter =
    footer !== undefined ? (
      footer
    ) : dismissHandler || onConfirm ? (
      <>
        {dismissHandler ? (
          <KitButton variant="subtle" size="sm" onClick={dismissHandler}>
            {cancelLabel}
          </KitButton>
        ) : null}
        {onConfirm ? (
          <KitButton
            variant={destructive ? "destructive" : "primary"}
            size="sm"
            onClick={onConfirm}
          >
            {confirmLabel}
          </KitButton>
        ) : null}
      </>
    ) : undefined;

  return (
    <Modal
      open={open}
      onClose={closeOnBackdropClick ? dismissHandler : undefined}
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
          <Column role="alertdialog" aria-modal="true" {...rest} class="w-full gap-4">
            <Column class="w-full gap-1">
              <Text class="text-base font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
                {title}
              </Text>
              {description ? (
                <Text class="text-xs text-[#5a5c60] dark:text-[#97989b]">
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

export interface KitSheetProps {
  open: BoolInput;
  onClose?: EventHandler;
  /** Dismiss sheet when pressing `Escape` while `open` is true (default: `true`). */
  closeOnEscape?: boolean;
  /** Viewport edge from which the sheet slides in (default: `"right"`). */
  side?: KitSheetSide;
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

/** Frosted Liquid Glass edge-docked Sheet drawer overlay with spring motion and Escape dismissal. */
export function KitSheet({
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
}: KitSheetProps) {
  if (!VALID_KIT_SHEET_SIDES.has(side)) {
    throw new StaticEvalError(
      `<KitSheet side="${String(side)}"> must be "right", "left", "top", or "bottom".`,
      { tag: "KitSheet", prop: "side" },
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

  return (
    <Modal
      open={open}
      onClose={onClose}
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
          <Column role="dialog" aria-modal="true" {...rest} class="w-full h-full gap-4">
            {title || description ? (
              <Column class="w-full gap-1">
                {title ? (
                  <Text class="text-base font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
                    {title}
                  </Text>
                ) : null}
                {description ? (
                  <Text class="text-xs text-[#5a5c60] dark:text-[#97989b]">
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

export type KitMarkdownEditorProps = Omit<TextEditorProps, "class" | "className"> & {
  className?: string;
  class?: string;
};

/** Typora-inspired distraction-free Markdown editor surface backed by `gpui-component` Textarea. */
export function KitMarkdownEditor({ className, class: klass, ...rest }: KitMarkdownEditorProps) {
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
        class="h-full text-[15px]"
        {...rest}
      />
    </GpuiSurface>
  );
}

export type KitMarkdownViewProps = Omit<GpuiMarkdownProps, "class" | "className"> & {
  className?: string;
  class?: string;
};

/** Typora-inspired Markdown reading canvas backed by `gpui_component::text::TextView::markdown`. */
export function KitMarkdownView({
  className,
  class: klass,
  selectable = true,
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
          selectable={selectable}
          class="w-full text-[15px] text-[#0d0e10] dark:text-[#f2f3f5]"
          {...rest}
        />
      </GpuiSurface>
    </ScrollArea>
  );
}

export interface KitResizableSplitProps {
  id?: string;
  axis?: "horizontal" | "vertical";
  ratio?: number;
  spacing?: number;
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Native draggable split-pane layout backed by `gpui_component::h_resizable` / `v_resizable`. */
export function KitResizableSplit({
  id,
  axis = "horizontal",
  ratio,
  spacing,
  className,
  class: klass,
  children,
  ...rest
}: KitResizableSplitProps) {
  return (
    <GpuiResizable
      {...rest}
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
