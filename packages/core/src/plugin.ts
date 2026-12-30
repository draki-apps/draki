import type { EngineCapabilities } from "./target.ts";
import type { IrChild, IrExpr, IrNode, IrValue, LocalStateDecl } from "./types.ts";

/** Canonical rendering engines supported by Draki. */
export type DrakiEngine = "iced" | "gpui" | "web";

/** Ordered list of all official Draki rendering engines. */
export const ALL_DRAKI_ENGINES: readonly DrakiEngine[] = ["iced", "gpui", "web"];

/**
 * Engine-provided emit facade passed to compiler plugin node emitters.
 * Allows external plugins to emit target-engine code without embedding into
 * `@draki/core`, `@draki/iced-core`, or `@draki/gpui-core`.
 */
export interface EngineEmitHelpers {
  readonly engine: string;
  readonly capabilities?: Readonly<EngineCapabilities>;
  readonly isRoutedPage: boolean;
  readonly devtools: boolean;

  emitChild(node: IrNode): string;
  /** Emits `node` inside a loop/virtualizer closure with loop index disambiguation and item borrow mode. */
  emitLoopChild?(
    node: IrNode,
    options: {
      indexVar: string;
      itemVar?: string;
      itemOwned?: boolean;
      itemLocalBorrow?: boolean;
    },
  ): string;
  emitSingleChild(children: readonly IrChild[], tag: string): string;
  emitStringRefExpr(val: IrValue | undefined, fallback?: string): string;
  emitOwnedStringExpr(val: IrValue | undefined, fallback?: string): string;
  emitBoolExpr(val: IrValue | undefined, fallback?: string): string;
  emitFloatExpr?(val: IrValue | undefined, fallback?: string): string;
  emitStringListExpr(val: IrValue | undefined): string;
  /** Emits a Rust slice expression (`&[T]`) for a symbolic list state/expr/loop_item binding. */
  emitItemsSliceExpr?(val: IrValue): string;
  emitExpr(expr: IrExpr): string;
  emitLength(val: IrValue | undefined): string | undefined;

  isUnitAction(val: IrValue): boolean;
  getLocalSetterDecl(field: string): LocalStateDecl | undefined;
  emitUnitAction(val: IrValue, tag: string, propName: string): string;
  /**
   * Emits a target-engine event callback closure bound to `val`.
   * - For unit actions (no payload needed), ignores the event parameter and dispatches the action.
   * - For payload-accepting actions/setters, passes `payloadExpr` computed from `eventParam`.
   */
  emitEventCallback(options: {
    val: IrValue;
    tag: string;
    propName: string;
    eventParam: string;
    eventType: string;
    payloadExpr: string;
  }): string;

  /** Allocates a loop-safe element identifier expression (primarily used by GPUI). */
  allocElementId(prefix: string, explicitId?: string, debugNodeId?: string): string;
  /** Allocates a scoped `InputHost` / scroll-handle key expression (primarily used by GPUI). */
  allocScrollHandleKey?(explicitId?: string): string;
}

/** Emits target Rust code for a plugin-owned `IrNode`, or returns `undefined` if unhandled. */
export type EngineNodeEmitter = (
  node: IrNode,
  helpers: EngineEmitHelpers,
) => string | undefined;

export interface CompilerPluginInitOptions {
  projectDir: string;
  /** Active target engine name when building for a specific target (e.g. `"iced"`, `"gpui"`, `"web"`). */
  engine?: string;
  /** Active target engine list for the current build. */
  engines?: readonly string[];
  /** Resolved compile-time capability flags for the active target engine. */
  capabilities?: Readonly<EngineCapabilities>;
}

/**
 * Pluggable compile-time extension contributing engine node emitters
 * without modifying core packages.
 */
export interface CompilerPlugin {
  readonly name: string;
  /**
   * Optional explicit list of engines supported by this plugin (e.g. `["iced", "gpui", "web"]`).
   * When omitted, engine compatibility is inferred from `emitters` keys (or unrestricted when
   * `fallbackEmitter` is supplied or `emitters` is empty).
   */
  readonly supportedEngines?: readonly string[];
  /** Per-engine node emitters keyed by target engine name (e.g. `"iced"`, `"gpui"`, `"web"`). */
  readonly emitters?: Readonly<Record<string, EngineNodeEmitter>>;
  /** Optional fallback node emitter used when an engine has no dedicated entry in `emitters`. */
  readonly fallbackEmitter?: EngineNodeEmitter;
}

/** Returns `true` when `plugin` declares compatibility with `engine`. */
export function pluginSupportsEngine(
  plugin: Pick<CompilerPlugin, "supportedEngines" | "emitters" | "fallbackEmitter">,
  engine: string,
): boolean {
  if (plugin.supportedEngines && plugin.supportedEngines.length > 0) {
    return plugin.supportedEngines.includes(engine);
  }
  if (plugin.fallbackEmitter) {
    return true;
  }
  if (plugin.emitters) {
    return Object.prototype.hasOwnProperty.call(plugin.emitters, engine);
  }
  return true;
}

/** Module contract exported by a package declaring `"draki": { "compilerPlugin": "..." }`. */
export interface CompilerPluginModule {
  createCompilerPlugin(
    options?: CompilerPluginInitOptions,
  ): Promise<CompilerPlugin> | CompilerPlugin;
}

const COMPILER_PLUGINS_KEY = Symbol.for("draki.compiler.plugins");

interface GlobalCompilerPluginSlot {
  plugins: Map<string, CompilerPlugin>;
}

function getSlot(): GlobalCompilerPluginSlot {
  const g = globalThis as Record<symbol, GlobalCompilerPluginSlot | undefined>;
  let slot = g[COMPILER_PLUGINS_KEY];
  if (!slot) {
    slot = { plugins: new Map() };
    g[COMPILER_PLUGINS_KEY] = slot;
  }
  return slot;
}

/** Registers (or replaces by `plugin.name`) a compiler plugin and returns an unregister callback. */
export function registerCompilerPlugin(plugin: CompilerPlugin): () => void {
  const slot = getSlot();
  slot.plugins.set(plugin.name, plugin);
  return () => {
    if (slot.plugins.get(plugin.name) === plugin) {
      slot.plugins.delete(plugin.name);
    }
  };
}

export function unregisterCompilerPlugin(name: string): boolean {
  return getSlot().plugins.delete(name);
}

export function getCompilerPlugins(): readonly CompilerPlugin[] {
  return Array.from(getSlot().plugins.values());
}

export function clearCompilerPlugins(): void {
  getSlot().plugins.clear();
}

/** Runs `fn` with an isolated set of active compiler plugins, restoring the prior registry afterward. */
export function withCompilerPlugins<T>(
  plugins: readonly CompilerPlugin[],
  fn: () => T,
): T {
  const slot = getSlot();
  const prev = new Map(slot.plugins);
  slot.plugins.clear();
  for (const plugin of plugins) {
    slot.plugins.set(plugin.name, plugin);
  }
  try {
    return fn();
  } finally {
    slot.plugins.clear();
    for (const [k, v] of prev.entries()) {
      slot.plugins.set(k, v);
    }
  }
}

/** Async counterpart to {@link withCompilerPlugins} that restores the prior registry after `fn` settles. */
export async function withCompilerPluginsAsync<T>(
  plugins: readonly CompilerPlugin[],
  fn: () => Promise<T>,
): Promise<T> {
  const slot = getSlot();
  const prev = new Map(slot.plugins);
  slot.plugins.clear();
  for (const plugin of plugins) {
    slot.plugins.set(plugin.name, plugin);
  }
  try {
    return await fn();
  } finally {
    slot.plugins.clear();
    for (const [k, v] of prev.entries()) {
      slot.plugins.set(k, v);
    }
  }
}

/** Resolves the first registered compiler plugin that emits `node` for `engine`. */
export function resolvePluginNodeEmitter(
  engine: string,
  node: IrNode,
  helpers: EngineEmitHelpers,
): string | undefined {
  for (const plugin of getSlot().plugins.values()) {
    if (!pluginSupportsEngine(plugin, engine)) continue;
    const emitter = plugin.emitters?.[engine] ?? plugin.fallbackEmitter;
    if (!emitter) continue;
    const emitted = emitter(node, helpers);
    if (emitted !== undefined) {
      return emitted;
    }
  }
  return undefined;
}
