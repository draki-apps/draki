/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Modal,
  Row,
  ScrollArea,
  Spacer,
  Text,
  TextEditor,
  type BoolInput,
  type DrakiChild,
  type EventHandler,
  type NumInput,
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
import { cn } from "./utils.ts";

export interface KitCardProps {
  className?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Elevated opaque content surface card with hairline border and subtle depth. */
export function KitCard({ className, children, ...rest }: KitCardProps) {
  return (
    <GpuiSurface
      {...rest}
      variant="elevated"
      class={cn(
        "rounded-2xl bg-white border border-[#151618]/7 shadow-sm dark:bg-[#18191b] dark:border-white/8",
        className,
      )}
    >
      <Column class="w-full">{children}</Column>
    </GpuiSurface>
  );
}

export function KitCardHeader({ className, children }: KitCardProps) {
  return <Column class={cn("w-full p-5 gap-1", className)}>{children}</Column>;
}

export function KitCardTitle({ className, children }: KitCardProps) {
  return (
    <Text class={cn("text-base font-semibold text-[#0d0e10] dark:text-[#f2f3f5]", className)}>
      {children}
    </Text>
  );
}

export function KitCardDescription({ className, children }: KitCardProps) {
  return (
    <Text class={cn("text-xs text-[#5a5c60] dark:text-[#97989b]", className)}>
      {children}
    </Text>
  );
}

export function KitCardContent({ className, children }: KitCardProps) {
  return <Column class={cn("w-full px-5 pb-5 gap-3", className)}>{children}</Column>;
}

export function KitCardFooter({ className, children }: KitCardProps) {
  return <Row class={cn("w-full px-5 pb-5 gap-2 items-center", className)}>{children}</Row>;
}

export interface KitChartCardProps {
  title: StrInput;
  description?: StrInput;
  badge?: DrakiChild;
  footer?: DrakiChild;
  className?: string;
  children?: DrakiChild;
}

/** Elevated Liquid Glass Card wrapper structured for `@draki/chart` visualizations in GPUI apps. */
export function KitChartCard({
  title,
  description,
  badge,
  footer,
  className,
  children,
}: KitChartCardProps) {
  return (
    <KitCard className={cn("w-full", className)}>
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

export interface KitDialogProps {
  open: BoolInput;
  onClose?: EventHandler;
  title: StrInput;
  description?: StrInput;
  footer?: DrakiChild;
  className?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Frosted iOS 26 Liquid Glass modal sheet (place inside a `<Stack>`). */
export function KitDialog({
  open,
  onClose,
  title,
  description,
  footer,
  className,
  children,
  ...rest
}: KitDialogProps) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      backdropClass="w-full h-full bg-[#0d0e10]/40 dark:bg-black/62 justify-center content-center p-6"
      cardClass="w-full max-w-md"
    >
      <Motion
        initial={{ y: 10, scale: 0.97, opacity: 0 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.modal}
      >
        <GpuiGlass
          variant="sheet"
          class={cn(
            "w-full p-6 rounded-2xl bg-white/88 border border-[#151618]/8 shadow-2xl dark:bg-[#18191b]/90 dark:border-white/10",
            className,
          )}
        >
          <Column {...rest} class="w-full gap-4">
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

export type KitMarkdownEditorProps = Omit<TextEditorProps, "class" | "className"> & {
  className?: string;
};

/** Typora-inspired distraction-free Markdown editor surface backed by `gpui-component` Textarea. */
export function KitMarkdownEditor({ className, ...rest }: KitMarkdownEditorProps) {
  return (
    <GpuiSurface
      variant="canvas"
      class={cn(
        "w-full h-full p-8 bg-white dark:bg-[#121315] text-[#0d0e10] dark:text-[#f2f3f5]",
        className,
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
};

/** Typora-inspired Markdown reading canvas backed by `gpui_component::text::TextView::markdown`. */
export function KitMarkdownView({
  className,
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
  className?: string;
  children?: DrakiChild;
}

/** Native draggable split-pane layout backed by `gpui_component::h_resizable` / `v_resizable`. */
export function KitResizableSplit({
  id,
  axis = "horizontal",
  className,
  children,
}: KitResizableSplitProps) {
  return (
    <GpuiResizable id={id} axis={axis} class={cn("w-full h-full", className)}>
      {children}
    </GpuiResizable>
  );
}
