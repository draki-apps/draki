/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  type BoolInput,
  type NumInput,
  type StrInput,
  type DrakiChild,
} from "@draki/core";
import { Motion, springs } from "@draki/motion";
import {
  Column,
  Container,
  Modal,
  Row,
  ScrollArea,
  Text,
  Tooltip,
  type EventHandler,
  type TooltipProps,
} from "@draki/core";
import { cn } from "./utils.ts";

export interface DialogProps {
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

/** Shadcn-style native Modal Dialog with smooth entrance Motion animation. */
export function Dialog({
  open,
  onClose,
  title,
  description,
  footer,
  className,
  children,
  ...rest
}: DialogProps) {
  return (
    <Modal open={open} onClose={onClose} cardClass="w-full max-w-md">
      <Motion
        initial={{ y: 8, scale: 0.97, opacity: 0.01 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.modal}
      >
        <Container
          class={cn(
            "w-full p-6 rounded-xl bg-white border border-zinc-200 shadow-2xl dark:bg-zinc-950 dark:border-zinc-800",
            className,
          )}
        >
          <Column {...rest} class="w-full gap-4">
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

export function UiTooltip({
  position = "top",
  gap = 6,
  ...rest
}: TooltipProps) {
  return <Tooltip position={position} gap={gap} {...rest} />;
}

export function EmptyState({
  icon,
  title,
  description,
  action,
  className,
}: {
  icon?: DrakiChild;
  title: StrInput;
  description?: StrInput;
  action?: DrakiChild;
  className?: string;
}) {
  return (
    <Container
      class={cn(
        "w-full p-8 rounded-xl border border-zinc-200 bg-zinc-50/70 dark:border-zinc-800 dark:bg-zinc-900/50",
        className,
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

export function ScrollPanel({
  id,
  className,
  children,
}: {
  id?: string;
  className?: string;
  children?: DrakiChild;
}) {
  return (
    <ScrollArea id={id} class={cn("w-full h-full", className)}>
      {children}
    </ScrollArea>
  );
}
