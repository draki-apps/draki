import { StaticEvalError } from "@draki/core";
import { twMerge } from "tailwind-merge";

export type ClassValue =
  | string
  | false
  | null
  | undefined
  | readonly ClassValue[]
  | Readonly<Record<string, boolean | null | undefined>>;

function collectClassTokens(input: ClassValue, out: string[]): void {
  if (!input) return;
  if (typeof input === "string") {
    const trimmed = input.trim();
    if (trimmed.length > 0) {
      out.push(trimmed);
    }
    return;
  }
  if (Array.isArray(input)) {
    for (const item of input) {
      collectClassTokens(item, out);
    }
    return;
  }
  if (typeof input === "object") {
    for (const [cls, cond] of Object.entries(input)) {
      if (cond === undefined || cond === null || cond === false) {
        continue;
      }
      if (cond !== true) {
        throw new StaticEvalError(
          `cn({ "${cls}": ... }) expects a static boolean condition; use data-[attr]:* utilities for reactive state styling.`,
        );
      }
      const trimmed = cls.trim();
      if (trimmed.length > 0) {
        out.push(trimmed);
      }
    }
  }
}

/** Merge conditional Tailwind class strings at compile time (shadcn/ui convention). */
export function cn(...inputs: ClassValue[]): string {
  const parts: string[] = [];
  for (const input of inputs) {
    collectClassTokens(input, parts);
  }
  return parts.length > 0 ? twMerge(parts.join(" ")) : "";
}
