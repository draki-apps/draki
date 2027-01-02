import {
  StaticEvalError,
  makeBoolExpr,
  useShortcut,
  type BoolExpr,
  type BoolInput,
  type ShortcutAction,
  type StrInput,
} from "@draki/core";
import { a11y } from "./effects.ts";
import {
  a11yProps,
  type A11yCheckedInput,
  type A11yDataAttributes,
  type A11yRole,
} from "./props.ts";

export type KeyboardNavOrientation = "horizontal" | "vertical" | "both";

export interface FocusTrapShortcutsOptions {
  /** Reactive or static condition enabling the focus trap shortcuts (default: `true`). */
  when?: BoolInput;
  /** Reactive or static disabled flag suspending trap shortcuts without tearing down the trap. */
  disabled?: BoolInput;
  /** Optional Escape key dismissal action. */
  onEscape?: ShortcutAction;
  /** Whether to bind `Tab` and `Shift+Tab` focus cycling (default: `true`). */
  trapTab?: boolean;
  /** Custom action for `Tab` (defaults to `a11y.cycleFocusNext()`). */
  onNext?: ShortcutAction;
  /** Custom action for `Shift+Tab` (defaults to `a11y.cycleFocusPrevious()`). */
  onPrevious?: ShortcutAction;
  /** Allow `Tab`/`Shift+Tab` shortcuts to fire while an input/editor is focused (default: `true`). */
  allowInInput?: boolean;
  /** Override whether `Escape` fires while an input/editor is focused (defaults to `allowInInput`). */
  escapeAllowInInput?: boolean;
}

export interface RovingKeyboardNavOptions {
  /** Composite widget axis: `"vertical"` (Up/Down), `"horizontal"` (Left/Right), or `"both"` (default: `"vertical"`). */
  orientation?: KeyboardNavOrientation;
  /** Optional static group size; when `0` (empty group), arrow/Home/End/Select bindings are skipped while `Escape` dismissal remains active. */
  itemCount?: number;
  /** Action invoked on next-item arrow key (`ArrowDown` / `ArrowRight`). */
  onNext?: ShortcutAction;
  /** Action invoked on previous-item arrow key (`ArrowUp` / `ArrowLeft`). */
  onPrevious?: ShortcutAction;
  /** Optional action invoked on `Home`. */
  onFirst?: ShortcutAction;
  /** Optional action invoked on `End`. */
  onLast?: ShortcutAction;
  /** Optional activation action invoked on `Enter` and `Space`. */
  onSelect?: ShortcutAction;
  /** Optional dismissal action invoked on `Escape`. */
  onDismiss?: ShortcutAction;
  /** Reactive or static guard condition enabling these bindings (default: `true`). */
  when?: BoolInput;
  /** Reactive or static disabled toggle suspending roving bindings dynamically. */
  disabled?: BoolInput;
  /** Allow navigation keys while an `<Input>` or `<TextEditor>` is focused (default: `false`). */
  allowInInput?: boolean;
  /** Allow `Escape` (`onDismiss`) while an `<Input>` or `<TextEditor>` is focused (default: `true`). */
  escapeAllowInInput?: boolean;
  /** Allow key-repeat while arrow keys are held down (default: `false`). */
  repeat?: boolean;
}

export type RovingStepDirection = "current" | "next" | "previous" | "first" | "last";

export interface RovingItemDescriptor {
  readonly disabled?: boolean;
}

export interface ResolveRovingIndexOptions {
  /** Wrap around from the last enabled item to the first and vice versa (default: `true`). */
  readonly loop?: boolean;
}

export interface RovingItemPropsSpec {
  /** True iff this item currently holds the group's single roving focus stop (`tabIndex={0}`). */
  readonly active: boolean;
  /** Static or dynamic disabled state; statically disabled items are forced to `tabIndex={-1}`. */
  readonly disabled?: BoolInput;
  readonly role?: A11yRole | (string & {});
  readonly label?: StrInput;
  readonly description?: StrInput;
  readonly selected?: BoolInput;
  readonly checked?: A11yCheckedInput;
  readonly expanded?: BoolInput;
}

function assertOptionalBool(value: unknown, label: string): void {
  if (value !== undefined && typeof value !== "boolean") {
    throw new StaticEvalError(`${label} must be a boolean.`);
  }
}

function asSymbolicBoolExpr(input: Exclude<BoolInput, boolean>): BoolExpr {
  if (typeof (input as { not?: unknown }).not === "function") {
    return input as BoolExpr;
  }
  return makeBoolExpr(input as unknown as Parameters<typeof makeBoolExpr>[0]);
}

/**
 * Combines an active `when` guard with an optional static or symbolic `disabled` flag
 * (`when && !disabled`) without losing reactive evaluation across GPUI and Iced.
 */
export function combineActiveGuard(
  when: BoolInput | undefined,
  disabled: BoolInput | undefined,
): BoolInput {
  if (when === false || disabled === true) {
    return false;
  }
  const effectiveWhen: BoolInput = when ?? true;
  if (disabled === undefined || disabled === false) {
    return effectiveWhen;
  }
  const notDisabled = asSymbolicBoolExpr(disabled).not();
  if (effectiveWhen === true) {
    return notDisabled;
  }
  return asSymbolicBoolExpr(effectiveWhen).and(notDisabled);
}

export function registerOptionalShortcut(
  keys: string | readonly string[],
  action: ShortcutAction,
  options: {
    when?: BoolInput;
    allowInInput?: boolean;
    repeat?: boolean;
    description?: string;
  },
): void {
  if (options.when === false) {
    return;
  }
  try {
    useShortcut(keys, action, options);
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

/**
 * Registers cross-engine `Escape`, `Tab`, and `Shift+Tab` shortcuts for a modal or inline focus trap.
 * Compiles to native keyboard handlers on both Iced and GPUI.
 */
export function useFocusTrapShortcuts({
  when = true,
  disabled,
  onEscape,
  trapTab = true,
  onNext,
  onPrevious,
  allowInInput = true,
  escapeAllowInInput,
}: FocusTrapShortcutsOptions = {}): void {
  assertOptionalBool(trapTab, "useFocusTrapShortcuts({ trapTab })");
  assertOptionalBool(allowInInput, "useFocusTrapShortcuts({ allowInInput })");
  assertOptionalBool(escapeAllowInInput, "useFocusTrapShortcuts({ escapeAllowInInput })");

  const guard = combineActiveGuard(when, disabled);
  if (guard === false) {
    return;
  }

  const resolvedEscapeAllowInInput = escapeAllowInInput ?? allowInInput;
  if (onEscape !== undefined) {
    registerOptionalShortcut("Escape", onEscape, {
      when: guard,
      allowInInput: resolvedEscapeAllowInInput,
      description: "Dismiss active focus trap",
    });
  }
  if (trapTab) {
    registerOptionalShortcut("Tab", onNext ?? a11y.cycleFocusNext(), {
      when: guard,
      allowInInput,
      repeat: true,
      description: "Cycle focus forward within focus trap",
    });
    registerOptionalShortcut("Shift+Tab", onPrevious ?? a11y.cycleFocusPrevious(), {
      when: guard,
      allowInInput,
      repeat: true,
      description: "Cycle focus backward within focus trap",
    });
  }
}

const VALID_ORIENTATIONS = new Set<string>(["horizontal", "vertical", "both"]);

/**
 * Declarative WAI-ARIA roving-focus keyboard navigation hook for menus, tablists, listboxes, and toolbars.
 * Compiles directly into `@draki/core` `IrShortcutDecl` bindings supported by both Iced and GPUI.
 */
export function useRovingKeyboardNav({
  orientation = "vertical",
  itemCount,
  onNext,
  onPrevious,
  onFirst,
  onLast,
  onSelect,
  onDismiss,
  when = true,
  disabled,
  allowInInput = false,
  escapeAllowInInput = true,
  repeat = false,
}: RovingKeyboardNavOptions): void {
  if (!VALID_ORIENTATIONS.has(orientation)) {
    throw new StaticEvalError(
      `useRovingKeyboardNav({ orientation: "${String(orientation)}" }) must be "horizontal", "vertical", or "both".`,
    );
  }
  if (
    itemCount !== undefined &&
    (typeof itemCount !== "number" || !Number.isSafeInteger(itemCount) || itemCount < 0)
  ) {
    throw new StaticEvalError(
      `useRovingKeyboardNav({ itemCount }) must be a non-negative safe integer.`,
    );
  }
  assertOptionalBool(allowInInput, "useRovingKeyboardNav({ allowInInput })");
  assertOptionalBool(escapeAllowInInput, "useRovingKeyboardNav({ escapeAllowInInput })");
  assertOptionalBool(repeat, "useRovingKeyboardNav({ repeat })");

  if (
    onNext === undefined &&
    onPrevious === undefined &&
    onFirst === undefined &&
    onLast === undefined &&
    onSelect === undefined &&
    onDismiss === undefined
  ) {
    throw new StaticEvalError(
      `useRovingKeyboardNav() requires at least one key handler (onNext, onPrevious, onFirst, onLast, onSelect, or onDismiss).`,
    );
  }

  const guard = combineActiveGuard(when, disabled);
  if (guard === false) {
    return;
  }

  // Empty groups (itemCount === 0) suppress item movement/selection bindings while keeping Escape dismissal active.
  if (itemCount !== 0) {
    const nextKeys =
      orientation === "horizontal"
        ? "ArrowRight"
        : orientation === "vertical"
          ? "ArrowDown"
          : (["ArrowDown", "ArrowRight"] as const);
    const prevKeys =
      orientation === "horizontal"
        ? "ArrowLeft"
        : orientation === "vertical"
          ? "ArrowUp"
          : (["ArrowUp", "ArrowLeft"] as const);

    if (onNext !== undefined) {
      useShortcut(nextKeys, onNext, { when: guard, allowInInput, repeat });
    }
    if (onPrevious !== undefined) {
      useShortcut(prevKeys, onPrevious, { when: guard, allowInInput, repeat });
    }
    if (onFirst !== undefined) {
      useShortcut("Home", onFirst, { when: guard, allowInInput });
    }
    if (onLast !== undefined) {
      useShortcut("End", onLast, { when: guard, allowInInput });
    }
    if (onSelect !== undefined) {
      useShortcut(["Enter", "Space"], onSelect, { when: guard, allowInInput: false });
    }
  }

  if (onDismiss !== undefined) {
    useShortcut("Escape", onDismiss, { when: guard, allowInInput: escapeAllowInInput });
  }
}

function findFirstEnabledIndex(items: readonly RovingItemDescriptor[]): number {
  for (let i = 0; i < items.length; i += 1) {
    if (!items[i]?.disabled) return i;
  }
  return -1;
}

function findLastEnabledIndex(items: readonly RovingItemDescriptor[]): number {
  for (let i = items.length - 1; i >= 0; i -= 1) {
    if (!items[i]?.disabled) return i;
  }
  return -1;
}

/**
 * Deterministically resolves or advances the active roving-tabindex stop across `items`,
 * returning `-1` for empty or all-disabled groups and recovering cleanly when the active
 * item is dynamically disabled or out of bounds.
 */
export function resolveRovingFocusIndex(
  items: readonly RovingItemDescriptor[],
  activeIndex: number,
  step: RovingStepDirection = "current",
  options: ResolveRovingIndexOptions = {},
): number {
  if (!Array.isArray(items)) {
    throw new StaticEvalError("resolveRovingFocusIndex(items) expects an array of items.");
  }
  if (items.length === 0) {
    return -1;
  }
  const firstEnabled = findFirstEnabledIndex(items);
  if (firstEnabled === -1) {
    return -1;
  }

  const loop = options.loop ?? true;
  const normalizedIdx = Number.isInteger(activeIndex) ? activeIndex : -1;

  if (step === "first") {
    return firstEnabled;
  }
  if (step === "last") {
    return findLastEnabledIndex(items);
  }
  if (step === "current") {
    if (
      normalizedIdx >= 0 &&
      normalizedIdx < items.length &&
      !items[normalizedIdx]?.disabled
    ) {
      return normalizedIdx;
    }
    if (normalizedIdx >= 0) {
      const clampedStart = Math.min(normalizedIdx, items.length - 1);
      for (let i = clampedStart; i < items.length; i += 1) {
        if (!items[i]?.disabled) return i;
      }
      for (let i = clampedStart - 1; i >= 0; i -= 1) {
        if (!items[i]?.disabled) return i;
      }
    }
    return firstEnabled;
  }

  if (step === "next") {
    if (normalizedIdx < 0 || normalizedIdx >= items.length) {
      return firstEnabled;
    }
    for (let i = normalizedIdx + 1; i < items.length; i += 1) {
      if (!items[i]?.disabled) return i;
    }
    if (loop) {
      for (let i = 0; i <= normalizedIdx; i += 1) {
        if (!items[i]?.disabled) return i;
      }
      return -1;
    }
    if (!items[normalizedIdx]?.disabled) {
      return normalizedIdx;
    }
    for (let i = normalizedIdx - 1; i >= 0; i -= 1) {
      if (!items[i]?.disabled) return i;
    }
    return -1;
  }

  if (step === "previous") {
    if (normalizedIdx < 0 || normalizedIdx >= items.length) {
      return findLastEnabledIndex(items);
    }
    for (let i = normalizedIdx - 1; i >= 0; i -= 1) {
      if (!items[i]?.disabled) return i;
    }
    if (loop) {
      for (let i = items.length - 1; i >= normalizedIdx; i -= 1) {
        if (!items[i]?.disabled) return i;
      }
      return -1;
    }
    if (!items[normalizedIdx]?.disabled) {
      return normalizedIdx;
    }
    for (let i = normalizedIdx + 1; i < items.length; i += 1) {
      if (!items[i]?.disabled) return i;
    }
    return -1;
  }

  throw new StaticEvalError(`Unsupported roving step direction "${String(step)}".`);
}

/**
 * Emits WAI-ARIA roving-tabindex attributes for a composite widget item, guaranteeing
 * statically disabled or inactive items receive `data-a11y-tabindex="-1"`.
 */
export function rovingItemProps(spec: RovingItemPropsSpec): A11yDataAttributes {
  if (typeof spec.active !== "boolean") {
    throw new StaticEvalError("rovingItemProps({ active }) requires a boolean.");
  }
  const isStaticallyDisabled = spec.disabled === true;
  const tabIndex = spec.active && !isStaticallyDisabled ? 0 : -1;
  return a11yProps({
    ...(spec.role !== undefined ? { role: spec.role } : {}),
    ...(spec.label !== undefined ? { label: spec.label } : {}),
    ...(spec.description !== undefined ? { description: spec.description } : {}),
    ...(spec.selected !== undefined ? { selected: spec.selected } : {}),
    ...(spec.checked !== undefined ? { checked: spec.checked } : {}),
    ...(spec.expanded !== undefined ? { expanded: spec.expanded } : {}),
    ...(spec.disabled !== undefined ? { disabled: spec.disabled } : {}),
    tabIndex,
  });
}
