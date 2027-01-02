import {
  makeStrExpr,
  type BoolExpr,
  type BoolInput,
  type ListExpr,
  type NumExpr,
  type NumInput,
  type StrExpr,
  type StrInput,
} from "./ops.ts";
import {
  createParamsProxy,
  createRouteProxy,
  createSearchParamsProxy,
  createThemeProxy,
  extractBinding,
} from "./proxy.ts";
import {
  getActiveEvalSession,
  getEvalSession,
  runInEvalSession,
} from "./session.ts";
import {
  assertNoLoopScopedIrExpr,
  assertNoShortcutCollision,
  buildShortcutDecls,
  formatCanonicalShortcut,
  parseShortcutString,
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
  type IrShortcutDecl,
  type RawComponentNode,
  type SymbolicParams,
  type SymbolicRoute,
  type SymbolicSearchParams,
  type SymbolicTheme,
} from "./types.ts";

export interface ComponentScopeFrame {
  readonly prefix: string;
  readonly localUsedNames: Set<string>;
  readonly localShortcuts: IrShortcutDecl[];
}

export interface EvalAmbientContext {
  params: Record<string, string>;
  route: SymbolicRoute;
  searchParams: SymbolicSearchParams;
  theme: SymbolicTheme;
  target: DrakiTargetInfo;
  localStates: LocalStateCollector;
  rootShortcuts: IrShortcutDecl[];
  componentScopeStack: ComponentScopeFrame[];
  loopIndexVarStack: string[];
  activeLoopIndexVar?: string;
  loopKeyExprStack: (IrExpr | undefined)[];
  activeLoopKeyExpr?: IrExpr;
  idCounter: number;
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

function getContextStack(): EvalAmbientContext[] {
  return getEvalSession().evalContextStack as EvalAmbientContext[];
}

function getContextValueStacks(): Map<DrakiContext<unknown>, unknown[]> {
  return getEvalSession().contextValueStacks as Map<DrakiContext<unknown>, unknown[]>;
}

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
  const stack = getContextValueStacks().get(ctx as DrakiContext<unknown>);
  if (stack && stack.length > 0) {
    return stack[stack.length - 1] as T;
  }
  return ctx.defaultValue;
}

export function withContextValue<T, R>(ctx: DrakiContext<T>, value: T, fn: () => R): R {
  const valueStacks = getContextValueStacks();
  const key = ctx as DrakiContext<unknown>;
  let stack = valueStacks.get(key);
  if (!stack) {
    stack = [];
    valueStacks.set(key, stack);
  }
  stack.push(value);
  try {
    return fn();
  } finally {
    stack.pop();
    if (stack.length === 0) {
      valueStacks.delete(key);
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
  const execute = (): T => {
    const ctx: EvalAmbientContext = {
      params: createParamsProxy(options.allowedParams),
      route: createRouteProxy(),
      searchParams: createSearchParamsProxy(),
      theme: createThemeProxy(),
      target: createTargetInfo(options.engine, options.capabilities),
      localStates: new LocalStateCollector(),
      rootShortcuts: [],
      componentScopeStack: [],
      loopIndexVarStack: [],
      loopKeyExprStack: [],
      idCounter: 0,
    };
    const stack = getContextStack();
    stack.push(ctx);
    try {
      return fn(ctx);
    } finally {
      stack.pop();
    }
  };

  // Isolate top-level `runWithEvalContext` calls in their own `EvalSession`
  // while letting nested calls inside `evaluatePageFile` / `runInEvalSession`
  // share the active session's stacks.
  if (getActiveEvalSession() === undefined) {
    return runInEvalSession(execute);
  }
  return execute();
}

export function getActiveEvalContext(): EvalAmbientContext | undefined {
  const stack = getContextStack();
  return stack[stack.length - 1];
}

const DEFAULT_FALLBACK_TARGET = createTargetInfo("unknown");

/** Returns the active compile-time target engine & capabilities (or `"unknown"` outside eval). */
export function getActiveTargetInfo(): DrakiTargetInfo {
  const stack = getContextStack();
  return stack[stack.length - 1]?.target ?? DEFAULT_FALLBACK_TARGET;
}

export function getActiveLocalStateCollector(): LocalStateCollector | undefined {
  const stack = getContextStack();
  return stack[stack.length - 1]?.localStates;
}

export function getActiveLoopIndexVar(): string | undefined {
  const stack = getContextStack();
  return stack[stack.length - 1]?.activeLoopIndexVar;
}

export function getActiveLoopKeyExpr(): IrExpr | undefined {
  const stack = getContextStack();
  return stack[stack.length - 1]?.activeLoopKeyExpr;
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
 * Nested loops — keyed or index-only — compose every active frame so
 * `useUiState` inside an inner `<For>` cannot collide across outer rows.
 */
export function resolveActiveLoopScope(ctx: EvalAmbientContext): {
  loopIndexVar?: string;
  loopKeyExpr?: IrExpr;
} {
  const depth = ctx.loopIndexVarStack.length;
  if (depth === 0) return {};
  if (depth === 1) {
    const keyExpr = ctx.loopKeyExprStack[0];
    if (keyExpr) return { loopKeyExpr: keyExpr };
    const indexVar = ctx.loopIndexVarStack[0];
    return indexVar ? { loopIndexVar: indexVar } : {};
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
  const stack = getContextStack();
  const top = stack[stack.length - 1];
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
  const stack = getContextStack();
  const top = stack[stack.length - 1];
  if (!top) return fn();
  const prefix = top.localStates.allocateComponentScopePrefix(componentName);
  const frame: ComponentScopeFrame = {
    prefix,
    localUsedNames: new Set(),
    localShortcuts: [],
  };
  top.componentScopeStack.push(frame);
  try {
    return fn();
  } finally {
    top.componentScopeStack.pop();
  }
}

/**
 * Isolates a reusable custom hook invocation in its own component-like state scope,
 * allowing the same hook (calling named `useUiState`, `useId`, etc.) to be invoked
 * multiple times inside the same component without field-name collisions.
 */
export function withHookScope<T>(hookName: string, fn: () => T): T {
  return withComponentScope(hookName, fn);
}

/**
 * Wraps a reusable custom hook so every call automatically runs inside its own
 * isolated `withHookScope(name, ...)` frame.
 */
export function defineHook<TArgs extends readonly unknown[], TReturn>(
  hookName: string,
  hook: (...args: TArgs) => TReturn,
): (...args: TArgs) => TReturn {
  const wrapped = (...args: TArgs): TReturn => withHookScope(hookName, () => hook(...args));
  Object.defineProperty(wrapped, "name", { value: hookName, configurable: true });
  return wrapped;
}

function currentEvalContext(hookName: string): EvalAmbientContext {
  const stack = getContextStack();
  const top = stack[stack.length - 1];
  if (!top) {
    throw new StaticEvalError(
      `${hookName}() can only be called during compile-time component evaluation.`,
    );
  }
  return top;
}

function sanitizeIdSegment(raw: string): string {
  const cleaned = raw
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/[^A-Za-z0-9_]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .toLowerCase();
  return cleaned && /^[a-z]/.test(cleaned) ? cleaned : cleaned ? `id_${cleaned}` : "id";
}

function allocateStaticScopedId(ctx: EvalAmbientContext, hint?: string): string {
  const seq = ctx.idCounter++;
  const scope =
    ctx.componentScopeStack.length > 0
      ? ctx.componentScopeStack[ctx.componentScopeStack.length - 1]
      : undefined;
  const suffix = hint !== undefined && hint.trim().length > 0 ? sanitizeIdSegment(hint) : "id";
  return scope ? `${scope.prefix}_${suffix}_${seq}` : `${suffix}_${seq}`;
}

/**
 * Allocates a deterministic, unique, component-scoped static widget/element identifier
 * safe for `<Input id>`, `<ScrollArea id>`, `focus(id)`, `snapToEnd(id)`, `<Motion layoutId>`,
 * `<FocusTrap id>`, `<VirtualList id>`, and DnD primitives.
 *
 * Cannot be called inside `<For>` (where static strings would collide across runtime items);
 * use `useScopedId(hint)` inside `<For>` for a dynamic per-item `StrExpr` identifier.
 */
export function useId(hint?: string): string {
  const ctx = currentEvalContext("useId");
  if (ctx.loopIndexVarStack.length > 0) {
    throw new StaticEvalError(
      `useId() produces a static compile-time ID and cannot generate distinct per-item IDs inside a <For> loop. ` +
        `Use useScopedId(${hint ? JSON.stringify(hint) : ""}) for a dynamic per-item StrExpr ID, or call useId() outside <For>.`,
    );
  }
  return allocateStaticScopedId(ctx, hint);
}

/**
 * Allocates a unique `StrExpr` identifier scoped to both the active component instance
 * and any enclosing `<For>` loops (keyed or indexed).
 */
export function useScopedId(hint?: string): StrExpr {
  const ctx = currentEvalContext("useScopedId");
  const prefix = allocateStaticScopedId(ctx, hint);
  const loopScope = resolveActiveLoopScope(ctx);
  if (!loopScope.loopKeyExpr && !loopScope.loopIndexVar) {
    return makeStrExpr({ kind: "expr", expr: { kind: "literal_string", value: prefix } });
  }
  const suffixExpr = stringKeyPart(
    loopScope.loopIndexVar ?? "index",
    loopScope.loopKeyExpr,
  );
  return makeStrExpr({
    kind: "expr",
    expr: {
      kind: "op_call",
      op: "str_concat",
      args: [{ kind: "literal_string", value: `${prefix}_` }, suffixExpr],
    },
  });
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
    if (typeof part === "number" && !Number.isFinite(part)) {
      throw new StaticEvalError(
        `useWindowTitle() received non-finite number (${String(part)}); expected a finite number.`,
      );
    }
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
function getActiveScopeShortcuts(ctx: EvalAmbientContext): IrShortcutDecl[] {
  return ctx.componentScopeStack.length > 0
    ? ctx.componentScopeStack[ctx.componentScopeStack.length - 1]!.localShortcuts
    : ctx.rootShortcuts;
}

export function useShortcut(
  keys: string | readonly string[],
  action: ShortcutAction,
  options?: ShortcutOptions,
): void {
  const ctx = currentEvalContext("useShortcut");
  const decls = buildShortcutDecls(keys, action, options);
  const scopeShortcuts = getActiveScopeShortcuts(ctx);
  for (const decl of decls) {
    assertNoShortcutCollision(scopeShortcuts, decl, "useShortcut");
    scopeShortcuts.push(decl);
    ctx.localStates.shortcuts.push(decl);
  }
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
  const seenInBatch = new Map<string, string>();
  for (const [rawKey] of entries) {
    const spec = parseShortcutString(rawKey);
    const canonical = formatCanonicalShortcut(spec);
    const prevRaw = seenInBatch.get(canonical);
    if (prevRaw !== undefined) {
      throw new StaticEvalError(
        `Duplicate shortcut "${spec.raw}" in useShortcuts(): collides with "${prevRaw}" (both canonicalize to "${canonical}").`,
      );
    }
    seenInBatch.set(canonical, spec.raw);
  }
  const scopeShortcuts = getActiveScopeShortcuts(ctx);
  for (const [keys, action] of entries) {
    const decls = buildShortcutDecls(keys, action, options);
    for (const decl of decls) {
      assertNoShortcutCollision(scopeShortcuts, decl, "useShortcuts");
      scopeShortcuts.push(decl);
      ctx.localStates.shortcuts.push(decl);
    }
  }
}
