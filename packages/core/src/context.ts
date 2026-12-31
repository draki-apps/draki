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
  assertNoLoopScopedIrExpr,
  type ShortcutAction,
  type ShortcutOptions,
} from "./shortcut.ts";
import {
  LocalStateCollector,
  type BoolSetter,
  type InferStructFromSchema,
  type LocalStructConstraint,
  type LocalStructSchemaDef,
  type NumberSetter,
  type StateSetter,
  type StringListSetter,
  type StringSetter,
  type StructListSetter,
  type StructSetter,
  type StructStateProxy,
  type UiStateExpr,
  type UiStateInitial,
  type UiStateOptions,
} from "./state.ts";
import {
  createTargetInfo,
  type DrakiTargetInfo,
  type EngineCapabilities,
} from "./target.ts";
import {
  StaticEvalError,
  DRAKI_CONTEXT_PROVIDER_SYMBOL,
  type DrakiChild,
  type IrChild,
  type IrExpr,
  type RawComponentNode,
  type SymbolicParams,
  type SymbolicRoute,
  type SymbolicSearchParams,
  type SymbolicTheme,
} from "./types.ts";

export interface ComponentScopeFrame {
  readonly prefix: string;
  readonly localUsedNames: Set<string>;
}

export interface EvalAmbientContext {
  params: Record<string, string>;
  route: SymbolicRoute;
  searchParams: SymbolicSearchParams;
  theme: SymbolicTheme;
  target: DrakiTargetInfo;
  localStates: LocalStateCollector;
  componentScopeStack: ComponentScopeFrame[];
  loopIndexVarStack: string[];
  activeLoopIndexVar?: string;
  loopKeyExprStack: (IrExpr | undefined)[];
  activeLoopKeyExpr?: IrExpr;
}

export interface DrakiContextProviderProps<T> {
  value: T;
  children?: DrakiChild;
}

export interface DrakiContext<T> {
  readonly defaultValue: T;
  readonly Provider: ((props: DrakiContextProviderProps<T>) => RawComponentNode) & {
    readonly [DRAKI_CONTEXT_PROVIDER_SYMBOL]: DrakiContext<T>;
    displayName?: string;
  };
  displayName?: string;
}

const EVAL_CONTEXT_STACK_KEY = Symbol.for("draki.evalContextStack");
const CONTEXT_VALUES_MAP_KEY = Symbol.for("draki.contextValueStacks");
const evalGlobalStore = globalThis as Record<
  symbol,
  EvalAmbientContext[] | Map<DrakiContext<unknown>, unknown[]> | undefined
>;
const contextStack: EvalAmbientContext[] = ((evalGlobalStore[EVAL_CONTEXT_STACK_KEY] as
  | EvalAmbientContext[]
  | undefined) ??= []);
const contextValueStacks: Map<DrakiContext<unknown>, unknown[]> = ((evalGlobalStore[
  CONTEXT_VALUES_MAP_KEY
] as Map<DrakiContext<unknown>, unknown[]> | undefined) ??= new Map());

/**
 * Creates a compile-time Draki context whose `<Ctx.Provider value={...}>` flows
 * values top-down to descendant components calling `useContext(Ctx)` with zero runtime overhead.
 */
export function createContext<T>(defaultValue: T): DrakiContext<T> {
  const ctx = {
    defaultValue,
    Provider: undefined as unknown as DrakiContext<T>["Provider"],
  } as {
    defaultValue: T;
    Provider: DrakiContext<T>["Provider"];
    displayName?: string;
  };

  const Provider = ((_props: DrakiContextProviderProps<T>): RawComponentNode => {
    throw new StaticEvalError(
      `<Context.Provider> must be rendered via JSX and lowered by @draki/core.`,
    );
  }) as unknown as DrakiContext<T>["Provider"];
  Object.defineProperty(Provider, DRAKI_CONTEXT_PROVIDER_SYMBOL, {
    value: ctx,
    enumerable: false,
    configurable: false,
  });
  Provider.displayName = "Context.Provider";
  ctx.Provider = Provider;
  return ctx;
}

/** Reads the nearest enclosing `<Ctx.Provider value={...}>` value, or `ctx.defaultValue`. */
export function useContext<T>(ctx: DrakiContext<T>): T {
  const stack = contextValueStacks.get(ctx as DrakiContext<unknown>);
  if (stack && stack.length > 0) {
    return stack[stack.length - 1] as T;
  }
  return ctx.defaultValue;
}

export function withContextValue<T, R>(ctx: DrakiContext<T>, value: T, fn: () => R): R {
  const key = ctx as DrakiContext<unknown>;
  let stack = contextValueStacks.get(key);
  if (!stack) {
    stack = [];
    contextValueStacks.set(key, stack);
  }
  stack.push(value);
  try {
    return fn();
  } finally {
    stack.pop();
    if (stack.length === 0) {
      contextValueStacks.delete(key);
    }
  }
}

export function runWithEvalContext<T>(
  options: {
    allowedParams?: readonly string[];
    engine?: string;
    capabilities?: Readonly<Partial<EngineCapabilities>>;
  },
  fn: (ctx: EvalAmbientContext) => T,
): T {
  const ctx: EvalAmbientContext = {
    params: createParamsProxy(options.allowedParams),
    route: createRouteProxy(),
    searchParams: createSearchParamsProxy(),
    theme: createThemeProxy(),
    target: createTargetInfo(options.engine, options.capabilities),
    localStates: new LocalStateCollector(),
    componentScopeStack: [],
    loopIndexVarStack: [],
    loopKeyExprStack: [],
  };
  contextStack.push(ctx);
  try {
    return fn(ctx);
  } finally {
    contextStack.pop();
  }
}

export function getActiveEvalContext(): EvalAmbientContext | undefined {
  return contextStack[contextStack.length - 1];
}

const DEFAULT_FALLBACK_TARGET = createTargetInfo("unknown");

/** Returns the active compile-time target engine & capabilities (or `"unknown"` outside eval). */
export function getActiveTargetInfo(): DrakiTargetInfo {
  return contextStack[contextStack.length - 1]?.target ?? DEFAULT_FALLBACK_TARGET;
}

export function getActiveLocalStateCollector(): LocalStateCollector | undefined {
  return contextStack[contextStack.length - 1]?.localStates;
}

export function getActiveLoopIndexVar(): string | undefined {
  return contextStack[contextStack.length - 1]?.activeLoopIndexVar;
}

export function getActiveLoopKeyExpr(): IrExpr | undefined {
  return contextStack[contextStack.length - 1]?.activeLoopKeyExpr;
}

const LOOP_SCOPE_SEPARATOR = "\u001f";

const STRING_KEY_OPS = new Set([
  "str_concat",
  "str_fmt",
  "num_fmt",
  "str_to_lower",
  "str_to_upper",
  "str_trim",
  "select_str",
  "unwrap_or_str",
]);

function stringKeyPart(indexVar: string, keyExpr: IrExpr | undefined): IrExpr {
  const value: IrExpr = keyExpr ?? { kind: "loop_index", var_name: indexVar };
  if (value.kind === "literal_string") return value;
  if (value.kind === "op_call" && STRING_KEY_OPS.has(value.op)) return value;
  return {
    kind: "op_call",
    op: "str_fmt",
    args: [
      { kind: "literal_string", value: "" },
      value,
      { kind: "literal_string", value: "" },
    ],
  };
}

function concatKeys(left: IrExpr, right: IrExpr): IrExpr {
  return {
    kind: "op_call",
    op: "str_concat",
    args: [
      {
        kind: "op_call",
        op: "str_concat",
        args: [left, { kind: "literal_string", value: LOOP_SCOPE_SEPARATOR }],
      },
      right,
    ],
  };
}

/**
 * Single-level `<For>` keeps today's `index_var` or `key_expr`.
 * Nested loops compose every active index/key so outer iterations cannot collide.
 */
export function resolveActiveLoopScope(ctx: EvalAmbientContext): {
  loopIndexVar?: string;
  loopKeyExpr?: IrExpr;
} {
  const depth = ctx.loopIndexVarStack.length;
  if (depth === 0) return {};
  const hasKey = ctx.loopKeyExprStack.slice(0, depth).some((key) => key !== undefined);
  // Index-only loops, including nested ones, stay on the innermost index so
  // existing HashMap<usize, _> codegen keeps working. A key anywhere in the
  // stack makes outer iterations distinguishable, so compose every frame.
  if (!hasKey) {
    const indexVar = ctx.loopIndexVarStack[depth - 1];
    return indexVar ? { loopIndexVar: indexVar } : {};
  }
  if (depth === 1) {
    const keyExpr = ctx.loopKeyExprStack[0];
    return keyExpr ? { loopKeyExpr: keyExpr } : {};
  }
  let acc: IrExpr | undefined;
  for (let i = 0; i < depth; i++) {
    const indexVar = ctx.loopIndexVarStack[i];
    if (!indexVar) continue;
    const part = stringKeyPart(indexVar, ctx.loopKeyExprStack[i]);
    acc = acc ? concatKeys(acc, part) : part;
  }
  return acc ? { loopKeyExpr: acc } : {};
}

export function withLoopIndexVar<T>(
  indexVar: string,
  fn: () => T,
  keyExpr?: IrExpr,
): T {
  const top = contextStack[contextStack.length - 1];
  if (!top) return fn();
  top.loopIndexVarStack.push(indexVar);
  top.loopKeyExprStack.push(keyExpr);
  top.activeLoopIndexVar = indexVar;
  top.activeLoopKeyExpr = keyExpr;
  try {
    return fn();
  } finally {
    top.loopIndexVarStack.pop();
    top.loopKeyExprStack.pop();
    top.activeLoopIndexVar =
      top.loopIndexVarStack.length > 0
        ? top.loopIndexVarStack[top.loopIndexVarStack.length - 1]
        : undefined;
    top.activeLoopKeyExpr =
      top.loopKeyExprStack.length > 0
        ? top.loopKeyExprStack[top.loopKeyExprStack.length - 1]
        : undefined;
  }
}

export function withComponentScope<T>(componentName: string, fn: () => T): T {
  const top = contextStack[contextStack.length - 1];
  if (!top) return fn();
  const prefix = top.localStates.allocateComponentScopePrefix(componentName);
  const frame: ComponentScopeFrame = {
    prefix,
    localUsedNames: new Set(),
  };
  top.componentScopeStack.push(frame);
  try {
    return fn();
  } finally {
    top.componentScopeStack.pop();
  }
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
export function useUiState<const S extends LocalStructSchemaDef>(
  initial: readonly InferStructFromSchema<S>[],
  options: { readonly name?: string; readonly schema: S },
): [
  ListExpr<StructStateProxy<InferStructFromSchema<S>>>,
  StructListSetter<InferStructFromSchema<S>>,
];
export function useUiState<const S extends LocalStructSchemaDef>(
  initial: InferStructFromSchema<S>,
  options: { readonly name?: string; readonly schema: S },
): [
  StructStateProxy<InferStructFromSchema<S>>,
  StructSetter<InferStructFromSchema<S>>,
];
export function useUiState(
  initial: boolean,
  nameOrOptions?: string | { readonly name?: string },
): [BoolExpr, BoolSetter];
export function useUiState(
  initial: number,
  nameOrOptions?: string | { readonly name?: string },
): [NumExpr, NumberSetter];
export function useUiState(
  initial: string,
  nameOrOptions?: string | { readonly name?: string },
): [StrExpr, StringSetter];
export function useUiState(
  initial: readonly string[],
  nameOrOptions?: string | { readonly name?: string },
): [ListExpr<string>, StringListSetter];
export function useUiState<Item extends LocalStructConstraint<Item>>(
  initial: readonly Item[],
  nameOrOptions?: string | { readonly name?: string },
): [ListExpr<StructStateProxy<Item>>, StructListSetter<Item>];
export function useUiState<T extends LocalStructConstraint<T>>(
  initial: T,
  nameOrOptions?: string | { readonly name?: string },
): [StructStateProxy<T>, StructSetter<T>];
export function useUiState<T extends UiStateInitial>(
  initial: T,
  nameOrOptions?: string | UiStateOptions,
): [UiStateExpr<T>, StateSetter<T>];
export function useUiState(
  initial: UiStateInitial,
  nameOrOptions?: string | UiStateOptions,
): [unknown, unknown] {
  const ctx = currentEvalContext("useUiState");
  const scope =
    ctx.componentScopeStack.length > 0
      ? ctx.componentScopeStack[ctx.componentScopeStack.length - 1]
      : undefined;
  const loopScope = resolveActiveLoopScope(ctx);
  return ctx.localStates.addUiState(initial, nameOrOptions, {
    ...(scope ? { scope } : {}),
    ...(loopScope.loopKeyExpr
      ? { loopKeyExpr: loopScope.loopKeyExpr }
      : loopScope.loopIndexVar
        ? { loopIndexVar: loopScope.loopIndexVar }
        : {}),
  });
}

/** Allocate a controlled `iced::widget::text_editor::Content` state field. */
export function useTextEditor(initial = "", name?: string): string {
  const ctx = currentEvalContext("useTextEditor");
  if (ctx.activeLoopIndexVar) {
    throw new StaticEvalError(
      `useTextEditor() cannot be called inside a <For> loop (loop index "${ctx.activeLoopIndexVar}"). Hoist editor state outside <For> or bind an explicit model field.`,
    );
  }
  const scope =
    ctx.componentScopeStack.length > 0
      ? ctx.componentScopeStack[ctx.componentScopeStack.length - 1]
      : undefined;
  return ctx.localStates.addTextEditor(initial, name, scope);
}

/** Allocate a controlled `Vec<iced::widget::markdown::Item>` state field. */
export function useMarkdown(initial = "", name?: string): unknown {
  const ctx = currentEvalContext("useMarkdown");
  if (ctx.activeLoopIndexVar) {
    throw new StaticEvalError(
      `useMarkdown() cannot be called inside a <For> loop (loop index "${ctx.activeLoopIndexVar}"). Hoist markdown state outside <For> or bind an explicit model field.`,
    );
  }
  const scope =
    ctx.componentScopeStack.length > 0
      ? ctx.componentScopeStack[ctx.componentScopeStack.length - 1]
      : undefined;
  return ctx.localStates.addMarkdown(initial, name, scope);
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
 * Compile-time target engine & capability reader.
 * Enables multi-engine components and plugins to specialize for native widgets
 * on engines that support them and fall back cleanly on other engines with zero runtime cost.
 */
export function useEngine(): DrakiTargetInfo {
  return currentEvalContext("useEngine").target;
}

/** Alias for {@link useEngine}. */
export function useTarget(): DrakiTargetInfo {
  return currentEvalContext("useTarget").target;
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
      if (binding.index_var || binding.key_expr) {
        throw new StaticEvalError(
          `useWindowTitle() cannot reference loop-scoped useUiState("${binding.path.join(".")}") inside <For>.`,
        );
      }
      lowered.push({
        kind: "state",
        path: binding.path,
        ...(binding.source ? { source: binding.source } : {}),
      });
    } else if (binding?.kind === "expr") {
      assertNoLoopScopedIrExpr(binding.expr, "useWindowTitle()");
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
