import type {
  BoolExpr,
  BoolInput,
  ListExpr,
  NumExpr,
  NumInput,
  StrExpr,
  StrInput,
} from "./ops.ts";
import {
  createParamsProxy,
  createRouteProxy,
  createSearchParamsProxy,
  createThemeProxy,
  extractBinding,
} from "./proxy.ts";
import {
  buildShortcutDecls,
  type ShortcutAction,
  type ShortcutOptions,
} from "./shortcut.ts";
import {
  LocalStateCollector,
  type BoolSetter,
  type NumberSetter,
  type StateSetter,
  type StringListSetter,
  type StringSetter,
  type UiStateExpr,
} from "./state.ts";
import {
  StaticEvalError,
  type IrChild,
  type SymbolicParams,
  type SymbolicRoute,
  type SymbolicSearchParams,
  type SymbolicTheme,
} from "./types.ts";

export interface EvalAmbientContext {
  params: Record<string, string>;
  route: SymbolicRoute;
  searchParams: SymbolicSearchParams;
  theme: SymbolicTheme;
  localStates: LocalStateCollector;
}

const EVAL_CONTEXT_STACK_KEY = Symbol.for("draki.evalContextStack");
const evalGlobalStore = globalThis as Record<symbol, EvalAmbientContext[] | undefined>;
const contextStack: EvalAmbientContext[] = (evalGlobalStore[EVAL_CONTEXT_STACK_KEY] ??= []);

export function runWithEvalContext<T>(
  options: { allowedParams?: readonly string[] },
  fn: (ctx: EvalAmbientContext) => T,
): T {
  const ctx: EvalAmbientContext = {
    params: createParamsProxy(options.allowedParams),
    route: createRouteProxy(),
    searchParams: createSearchParamsProxy(),
    theme: createThemeProxy(),
    localStates: new LocalStateCollector(),
  };
  contextStack.push(ctx);
  try {
    return fn(ctx);
  } finally {
    contextStack.pop();
  }
}

export function getActiveLocalStateCollector(): LocalStateCollector | undefined {
  return contextStack[contextStack.length - 1]?.localStates;
}

function currentEvalContext(hookName: string): EvalAmbientContext {
  const top = contextStack[contextStack.length - 1];
  if (!top) {
    throw new StaticEvalError(
      `${hookName}() can only be called during compile-time component evaluation.`,
    );
  }
  return top;
}

/**
 * Compile-time reactive UI state hook returning a Fluent `BoolExpr`/`StrExpr`/`NumExpr`/`ListExpr`
 * handle tagged with `source: "ui"` alongside its typed declarative setter.
 */
export function useUiState(initial: boolean, name?: string): [BoolExpr, BoolSetter];
export function useUiState(initial: number, name?: string): [NumExpr, NumberSetter];
export function useUiState(initial: string, name?: string): [StrExpr, StringSetter];
export function useUiState(
  initial: readonly string[],
  name?: string,
): [ListExpr<string>, StringListSetter];
export function useUiState<T extends boolean | number | string | readonly string[]>(
  initial: T,
  name?: string,
): [UiStateExpr<T>, StateSetter<T>];
export function useUiState<T extends boolean | number | string | readonly string[]>(
  initial: T,
  name?: string,
): [BoolExpr | NumExpr | StrExpr | ListExpr<string>, StateSetter<T>] {
  return currentEvalContext("useUiState").localStates.addUiState(initial, name);
}

/** Allocate a controlled `iced::widget::text_editor::Content` state field. */
export function useTextEditor(initial = "", name?: string): string {
  return currentEvalContext("useTextEditor").localStates.addTextEditor(initial, name);
}

/** Allocate a controlled `Vec<iced::widget::markdown::Item>` state field. */
export function useMarkdown(initial = "", name?: string): unknown {
  return currentEvalContext("useMarkdown").localStates.addMarkdown(initial, name);
}

/** Compile-time zero-overhead route reader (equivalent to Next.js navigation hooks). */
export function useRoute(): SymbolicRoute {
  return currentEvalContext("useRoute").route;
}

/** Compile-time zero-overhead current pathname reader (equivalent to Next.js `usePathname`). */
export function usePathname(): string {
  return currentEvalContext("usePathname").route.pathname;
}

/** Compile-time zero-overhead URL query reader (equivalent to Next.js `useSearchParams`). */
export function useSearchParams(): SymbolicSearchParams {
  return currentEvalContext("useSearchParams").searchParams;
}

/** Compile-time zero-overhead dynamic route params reader (equivalent to Next.js `useParams`). */
export function useParams<
  TParams extends Record<string, string> = Record<string, string>,
>(): SymbolicParams<TParams> {
  return currentEvalContext("useParams").params as SymbolicParams<TParams>;
}

/** Compile-time zero-overhead theme hook (modeled after `next-themes`). */
export function useTheme(): SymbolicTheme {
  return currentEvalContext("useTheme").theme;
}

/**
 * Declarative dynamic window title hook (compiled into `App::title(&self) -> String`).
 * Accepts static strings/numbers, `params.<name>`, `useUiState()` values, `route.pathname`, or `theme.current`.
 */
export function useWindowTitle(
  ...parts: readonly (StrInput | NumInput | BoolInput)[]
): void {
  const ctx = currentEvalContext("useWindowTitle");
  const lowered: IrChild[] = [];
  for (const part of parts) {
    if (typeof part === "string" || typeof part === "number" || typeof part === "boolean") {
      lowered.push({ kind: "text", value: String(part) });
      continue;
    }
    const binding = extractBinding(part);
    if (binding?.kind === "state" && binding.path.length > 0) {
      lowered.push({
        kind: "state",
        path: binding.path,
        ...(binding.source ? { source: binding.source } : {}),
      });
    } else if (binding?.kind === "expr") {
      lowered.push({ kind: "expr", expr: binding.expr });
    } else if (binding?.kind === "param") {
      lowered.push({ kind: "param", name: binding.name });
    } else if (
      binding?.kind === "route_pathname" ||
      binding?.kind === "route_hash" ||
      binding?.kind === "route_query" ||
      binding?.kind === "route_error_message" ||
      binding?.kind === "theme_name"
    ) {
      lowered.push(binding);
    } else {
      throw new StaticEvalError(
        `useWindowTitle() parts must be strings, numbers, useUiState() values, params.<name>, route, or theme strings.`,
      );
    }
  }
  ctx.localStates.windowTitle = lowered;
}

/**
 * Registers an in-app keyboard shortcut scoped to the current page, layout, or parallel slot.
 *
 * Accepts cross-platform shortcut strings (e.g. `"CmdOrCtrl+K"`, `"CmdOrCtrl+Shift+P"`, `"Escape"`, `"/"`)
 * and any declarative Draki unit action (`useUiState` action, `actions.*`, `batch(...)`, `theme.*`,
 * `route.push(...)`, `route.goBack`, `route.goForward`, or `navigate(...)`).
 */
export function useShortcut(
  keys: string | readonly string[],
  action: ShortcutAction,
  options?: ShortcutOptions,
): void {
  const ctx = currentEvalContext("useShortcut");
  const decls = buildShortcutDecls(keys, action, options);
  ctx.localStates.shortcuts.push(...decls);
}

/**
 * Registers multiple in-app keyboard shortcuts sharing optional common guard options.
 */
export function useShortcuts(
  bindings: Readonly<Record<string, ShortcutAction>>,
  options?: ShortcutOptions,
): void {
  const ctx = currentEvalContext("useShortcuts");
  const entries = Object.entries(bindings);
  if (entries.length === 0) {
    throw new StaticEvalError(`useShortcuts() requires at least one shortcut binding entry.`);
  }
  for (const [keys, action] of entries) {
    const decls = buildShortcutDecls(keys, action, options);
    ctx.localStates.shortcuts.push(...decls);
  }
}
