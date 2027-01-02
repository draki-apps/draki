import {
  StaticEvalError,
  batch,
  makeStrExpr,
  useId,
  useShortcut,
  useUiState,
  type BatchableAction,
  type BoolExpr,
  type BoolInput,
  type BoolSetter,
  type EventHandler,
  type NumInput,
  type NumberSetter,
  type ShortcutAction,
  type ShortcutOptions,
  type StrExpr,
  type StrInput,
  type StringSetter,
} from "@draki/core";
import { twMerge } from "tailwind-merge";

export type ClassValue =
  | string
  | false
  | null
  | undefined
  | readonly ClassValue[]
  | Readonly<Record<string, boolean | null | undefined>>;

export type ExtraHtmlAttrs = {
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
};

/** Zero-layout-shift accessible Liquid Glass focus ring shadow tokens (light & dark mode). */
export const KIT_FOCUS_RING_SHADOW =
  "data-[focused]:shadow-[0_0_0_2px_rgba(0,108,236,0.48)] dark:data-[focused]:shadow-[0_0_0_2px_rgba(102,177,255,0.62)]";

/** Border-only accessible focus ring tokens for primitives without box-shadow support (e.g. GpuiInput). */
export const KIT_FOCUS_RING_BORDER =
  "data-[focused]:border-[#0062d6] dark:data-[focused]:border-[#66b1ff]";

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

/** Merge conditional Tailwind class strings at compile time. */
export function cn(...inputs: ClassValue[]): string {
  const parts: string[] = [];
  for (const input of inputs) {
    collectClassTokens(input, parts);
  }
  return parts.length > 0 ? twMerge(parts.join(" ")) : "";
}

function isOutsideEvalContextError(err: unknown): boolean {
  return (
    err instanceof StaticEvalError &&
    err.message.includes("compile-time component evaluation")
  );
}

export function tryUseId(hint?: string): string | undefined {
  try {
    return useId(hint);
  } catch (err) {
    if (isOutsideEvalContextError(err)) return undefined;
    throw err;
  }
}

export function tryUseBoolState(
  initial: boolean,
  name: string,
): [BoolInput, BoolSetter | undefined] {
  try {
    return useUiState(initial, name);
  } catch (err) {
    if (isOutsideEvalContextError(err)) return [initial, undefined];
    throw err;
  }
}

export function tryUseStrState(
  initial: string,
  name: string,
): [StrInput, StringSetter | undefined] {
  try {
    return useUiState(initial, name);
  } catch (err) {
    if (isOutsideEvalContextError(err)) return [initial, undefined];
    throw err;
  }
}

export function tryUseNumState(
  initial: number,
  name: string,
): [NumInput, NumberSetter | undefined] {
  try {
    return useUiState(initial, name);
  } catch (err) {
    if (isOutsideEvalContextError(err)) return [initial, undefined];
    throw err;
  }
}

export function tryUseShortcut(
  keys: string | readonly string[],
  action: EventHandler | ShortcutAction | undefined,
  options?: ShortcutOptions,
): void {
  if (action === undefined || options?.when === false) {
    return;
  }
  try {
    useShortcut(keys, action as ShortcutAction, options);
  } catch (err) {
    if (isOutsideEvalContextError(err)) return;
    throw err;
  }
}

export function strEquals(active: StrInput, target: string): BoolInput {
  return typeof active === "string" ? active === target : active.eq(target);
}

export function toStrExpr(value: StrInput): StrExpr {
  if (typeof value !== "string") return value;
  return makeStrExpr({ kind: "expr", expr: { kind: "literal_string", value } });
}

export function andBool(a: BoolInput | undefined, b: BoolInput | undefined): BoolInput {
  const left = a ?? true;
  const right = b ?? true;
  if (left === false || right === false) return false;
  if (left === true) return right;
  if (right === true) return left;
  return (left as BoolExpr).and(right);
}

export function batchUnitActions(
  first?: EventHandler,
  second?: EventHandler,
): EventHandler | undefined {
  if (first && second) {
    return batch(first as BatchableAction, second as BatchableAction);
  }
  return first ?? second;
}

export type StringValueChangeHandler =
  | StringSetter
  | ((value: StrInput) => BatchableAction)
  | ((value: string) => BatchableAction);

export function invokeStringSetter(
  setter: StringValueChangeHandler | undefined,
  next: StrInput,
): EventHandler | undefined {
  if (!setter) return undefined;
  return (setter as (val: StrInput) => EventHandler)(next);
}

export function combineStringSetters(
  internalSetter: StringSetter | undefined,
  externalSetter: StringValueChangeHandler | undefined,
): ((next: StrInput) => EventHandler | undefined) | undefined {
  if (!internalSetter && !externalSetter) return undefined;
  return (next: StrInput) =>
    batchUnitActions(
      internalSetter ? internalSetter(next) : undefined,
      invokeStringSetter(externalSetter, next),
    );
}

export function buildCyclicValueExpr(
  values: readonly string[],
  active: StrInput,
  step: 1 | -1,
): StrInput | undefined {
  if (values.length === 0) return undefined;
  if (values.length === 1) return values[0]!;

  if (typeof active === "string") {
    const idx = values.indexOf(active);
    if (idx === -1) {
      return step === 1 ? values[0]! : values[values.length - 1]!;
    }
    const nextIdx = (idx + step + values.length) % values.length;
    return values[nextIdx]!;
  }

  let acc: StrInput = step === 1 ? values[0]! : values[values.length - 1]!;
  for (let i = values.length - 1; i >= 0; i--) {
    const curr = values[i]!;
    const target = values[(i + step + values.length) % values.length]!;
    acc = active.eq(curr).select(target, acc);
  }
  return acc;
}

const TEXT_COLOR_CLASS_RE = /^(?:dark:)?text-(?!(?:xs|sm|base|lg|xl|[2-9]xl|left|center|right|justify|start|end|wrap|nowrap|balance|pretty|clip|ellipsis|\[\d+(?:\.\d+)?(?:px|rem|em)\])\b)/;

export function hasCallerTextColorClass(
  ...inputs: ReadonlyArray<string | undefined>
): { light: boolean; dark: boolean } {
  let light = false;
  let dark = false;
  for (const input of inputs) {
    if (typeof input !== "string") continue;
    for (const tok of input.trim().split(/\s+/)) {
      if (!tok || !TEXT_COLOR_CLASS_RE.test(tok)) continue;
      if (tok.startsWith("dark:")) dark = true;
      else light = true;
    }
  }
  return { light, dark };
}
