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
  type NumExpr,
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

/** Zero-layout-shift accessible focus ring shadow tokens (light & dark mode). */
export const UI_FOCUS_RING_SHADOW =
  "data-[focused]:shadow-[0_0_0_2px_rgba(37,99,235,0.48)] dark:data-[focused]:shadow-[0_0_0_2px_rgba(96,165,250,0.62)]";

/** Border-only accessible focus ring tokens for primitives that do not accept box-shadow (e.g. Input). */
export const UI_FOCUS_RING_BORDER =
  "data-[focused]:border-blue-600 dark:data-[focused]:border-blue-400";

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

function isOutsideEvalContextError(err: unknown): boolean {
  return (
    err instanceof StaticEvalError &&
    err.message.includes("compile-time component evaluation")
  );
}

/** Allocates a component-scoped `useId(hint)` when inside an eval context, or `undefined` in bare static lowering. */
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

/** Registers a keyboard shortcut when inside an eval context and `action` is defined. */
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

/** Compares a static string or symbolic `StrExpr` against a static string target. */
export function strEquals(active: StrInput, target: string): BoolInput {
  return typeof active === "string" ? active === target : active.eq(target);
}

/** Normalizes a static string or `StrExpr` into a `StrExpr`. */
export function toStrExpr(value: StrInput): StrExpr {
  if (typeof value !== "string") return value;
  return makeStrExpr({ kind: "expr", expr: { kind: "literal_string", value } });
}

/** Conjoins two static/reactive `BoolInput` conditions without unnecessary expression nodes. */
export function andBool(a: BoolInput | undefined, b: BoolInput | undefined): BoolInput {
  const left = a ?? true;
  const right = b ?? true;
  if (left === false || right === false) return false;
  if (left === true) return right;
  if (right === true) return left;
  return (left as BoolExpr).and(right);
}

/** Batches two optional unit actions cleanly when both are present. */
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

/** Invokes a `StringSetter` or `(val) => BatchableAction` callback with a static or symbolic string. */
export function invokeStringSetter(
  setter: StringValueChangeHandler | undefined,
  next: StrInput,
): EventHandler | undefined {
  if (!setter) return undefined;
  return (setter as (val: StrInput) => EventHandler)(next);
}

/** Combines an uncontrolled internal `StringSetter` with an optional external `onValueChange` callback. */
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

/**
 * Builds a compile-time cyclic next/previous string expression across `values`
 * so `ArrowLeft`/`ArrowRight`/`ArrowUp`/`ArrowDown` cycle natively in Rust without runtime JS.
 */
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

/** Extracts `data-*` and `aria-*` props from a rest object. */
export function pickDataAndAriaProps(
  rest: Readonly<Record<string, unknown>>,
): Record<string, BoolInput | StrInput | NumInput> {
  const out: Record<string, BoolInput | StrInput | NumInput> = {};
  for (const [k, v] of Object.entries(rest)) {
    if (v === undefined) continue;
    if (k.startsWith("data-") || k.startsWith("aria-")) {
      out[k] = v as BoolInput | StrInput | NumInput;
    }
  }
  return out;
}

const TEXT_COLOR_CLASS_RE = /^(?:dark:)?text-(?!(?:xs|sm|base|lg|xl|[2-9]xl|left|center|right|justify|start|end|wrap|nowrap|balance|pretty|clip|ellipsis)\b)/;

/** Checks whether caller `className`/`class` explicitly specifies a light or dark text color utility. */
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
