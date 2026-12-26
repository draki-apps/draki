import { cva, type VariantProps } from "class-variance-authority";
import { twMerge } from "tailwind-merge";
import type { DrakiChild } from "@draki/core";
import { Column, Container } from "@draki/core";

const panelStyle = cva("p-4 rounded-md border transition-colors duration-200 ease-in-out", {
  variants: {
    tone: {
      neutral:
        "bg-white border-neutral-200 shadow-sm dark:bg-neutral-900 dark:border-neutral-800 dark:shadow-lg",
      elevated:
        "bg-slate-100 border-slate-300 shadow-md dark:bg-slate-900 dark:border-slate-700 dark:shadow-xl",
      accent:
        "bg-blue-50 border-blue-200 shadow-md shadow-blue-500 dark:bg-blue-950 dark:border-blue-800 dark:shadow-lg dark:shadow-blue-900",
    },
  },
  defaultVariants: { tone: "neutral" },
});

export interface PanelProps extends VariantProps<typeof panelStyle> {
  className?: string;
  children?: DrakiChild;
}

export function Panel({ tone, className, children }: PanelProps) {
  return (
    <Container class={twMerge(panelStyle({ tone }), className)}>
      <Column class="gap-3">{children}</Column>
    </Container>
  );
}
