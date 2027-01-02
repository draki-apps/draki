import {
  StaticEvalError,
  useShortcut,
  type BoolInput,
  type ShortcutAction,
} from "@draki/core";
import { a11y } from "./effects.ts";

export type KeyboardNavOrientation = "horizontal" | "vertical" | "both";

export interface FocusTrapShortcutsOptions {
  /** Reactive or static condition enabling the focus trap shortcuts (default: `true`). */
  when?: BoolInput;
  /** Optional Escape key dismissal action. */
  onEscape?: ShortcutAction;
  /** Whether to bind `Tab` and `Shift+Tab` focus cycling (default: `true`). */
  trapTab?: boolean;
  /** Custom action for `Tab` (defaults to `a11y.cycleFocusNext()`). */
  onNext?: ShortcutAction;
  /** Custom action for `Shift+Tab` (defaults to `a11y.cycleFocusPrevious()`). */
  onPrevious?: ShortcutAction;
  /** Allow shortcuts to fire while an input/editor is focused (default: `true`). */
  allowInInput?: boolean;
}

export interface RovingKeyboardNavOptions {
  /** Composite widget axis: `"vertical"` (Up/Down), `"horizontal"` (Left/Right), or `"both"` (default: `"vertical"`). */
  orientation?: KeyboardNavOrientation;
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
  /** Allow navigation keys while an `<Input>` or `<TextEditor>` is focused (default: `false`). */
  allowInInput?: boolean;
  /** Allow key-repeat while arrow keys are held down (default: `false`). */
  repeat?: boolean;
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
  onEscape,
  trapTab = true,
  onNext,
  onPrevious,
  allowInInput = true,
}: FocusTrapShortcutsOptions = {}): void {
  if (when === false) {
    return;
  }
  if (onEscape !== undefined) {
    useShortcut("Escape", onEscape, {
      when,
      allowInInput,
      description: "Dismiss active focus trap",
    });
  }
  if (trapTab) {
    useShortcut("Tab", onNext ?? a11y.cycleFocusNext(), {
      when,
      allowInInput,
      repeat: true,
      description: "Cycle focus forward within focus trap",
    });
    useShortcut("Shift+Tab", onPrevious ?? a11y.cycleFocusPrevious(), {
      when,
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
  onNext,
  onPrevious,
  onFirst,
  onLast,
  onSelect,
  onDismiss,
  when = true,
  allowInInput = false,
  repeat = false,
}: RovingKeyboardNavOptions): void {
  if (!VALID_ORIENTATIONS.has(orientation)) {
    throw new StaticEvalError(
      `useRovingKeyboardNav({ orientation: "${String(orientation)}" }) must be "horizontal", "vertical", or "both".`,
    );
  }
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

  if (when === false) {
    return;
  }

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
    useShortcut(nextKeys, onNext, { when, allowInInput, repeat });
  }
  if (onPrevious !== undefined) {
    useShortcut(prevKeys, onPrevious, { when, allowInInput, repeat });
  }
  if (onFirst !== undefined) {
    useShortcut("Home", onFirst, { when, allowInInput });
  }
  if (onLast !== undefined) {
    useShortcut("End", onLast, { when, allowInInput });
  }
  if (onSelect !== undefined) {
    useShortcut(["Enter", "Space"], onSelect, { when, allowInInput: false });
  }
  if (onDismiss !== undefined) {
    useShortcut("Escape", onDismiss, { when, allowInInput: true });
  }
}
