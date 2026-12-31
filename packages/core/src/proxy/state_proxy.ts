import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type IrExpr,
  type LoopIndexBinding,
  type LoopItemBinding,
  type StateBinding,
  type StateSource,
  type DrakiBinding,
} from "../types.ts";

export function extractBinding(value: unknown): DrakiBinding | null {
  if ((typeof value !== "object" && typeof value !== "function") || value === null) {
    return null;
  }
  const binding = (value as Record<symbol, unknown>)[DRAKI_BINDING_SYMBOL];
  if (binding && typeof binding === "object") {
    return binding as DrakiBinding;
  }
  return null;
}

function formatStatePath(path: string[]): string {
  return path.length === 0 ? "state" : `state.${path.join(".")}`;
}

function loopProxyTraps(label: string): Pick<ProxyHandler<object>, "set" | "has"> {
  return {
    set() {
      throw new StaticEvalError(
        `Cannot mutate symbolic ${label} during compile-time evaluation.`,
      );
    },
    has() {
      throw new StaticEvalError(
        `Cannot use 'in' on symbolic ${label} during compile-time evaluation.`,
      );
    },
  };
}

export function createLoopIndexProxy(varName = "index"): number {
  const binding: LoopIndexBinding = { kind: "loop_index", varName };
  return new Proxy(Object.create(null), {
    ...loopProxyTraps(`loop index "${varName}"`),
    get(_target, prop) {
      if (prop === DRAKI_BINDING_SYMBOL) return binding;
      if (prop === Symbol.toPrimitive || prop === "valueOf" || prop === "toString") {
        return () => {
          throw new StaticEvalError(
            `Forbidden implicit JS coercion on symbolic loop index "${varName}". Pass it directly into <Text> or setList.removeAt(${varName}).`,
          );
        };
      }
      if (prop === Symbol.iterator) {
        throw new StaticEvalError(
          `Cannot iterate symbolic loop index "${varName}" during compile-time evaluation.`,
        );
      }
      if (prop === "then") return undefined;
      if (typeof prop === "symbol") return undefined;
      throw new StaticEvalError(
        `Cannot access property "${String(prop)}" on symbolic loop index "${varName}".`,
      );
    },
  }) as unknown as number;
}

export function createLoopItemProxy<T = Record<string, unknown>>(
  varName = "item",
  path: string[] = [],
): T {
  const binding: LoopItemBinding = { kind: "loop_item", varName, path };
  const expr = path.length > 0 ? `${varName}.${path.join(".")}` : varName;
  return new Proxy(Object.create(null), {
    ...loopProxyTraps(`loop item "${expr}"`),
    get(_target, prop) {
      if (prop === DRAKI_BINDING_SYMBOL) return binding;
      if (prop === Symbol.toPrimitive || prop === "valueOf" || prop === "toString") {
        return () => {
          throw new StaticEvalError(
            `Forbidden implicit JS coercion on symbolic loop item "${expr}". ` +
              `Pass loop items directly as JSX children or props (e.g. <Text>{${expr}}</Text>).`,
          );
        };
      }
      if (prop === Symbol.iterator) {
        throw new StaticEvalError(
          `Cannot iterate symbolic loop item "${expr}" during compile-time evaluation. Use <For> instead.`,
        );
      }
      if (prop === "then" || typeof prop === "symbol") return undefined;
      return createLoopItemProxy(varName, [...path, String(prop)]);
    },
  }) as T;
}

export function createStateProxy<T = Record<string, unknown>>(
  path: string[] = [],
  options?: { source?: StateSource; index_var?: string; key_expr?: IrExpr },
): T {
  const source = options?.source;
  const indexVar = options?.index_var;
  const keyExpr = options?.key_expr;
  const binding: StateBinding = {
    kind: "state",
    path,
    ...(source ? { source } : {}),
    ...(indexVar ? { index_var: indexVar } : {}),
    ...(keyExpr ? { key_expr: keyExpr } : {}),
  };

  return new Proxy(Object.create(null), {
    get(_target, prop) {
      if (prop === DRAKI_BINDING_SYMBOL) return binding;
      if (prop === Symbol.toPrimitive || prop === "valueOf" || prop === "toString") {
        return () => {
          throw new StaticEvalError(
            `Illegal compile-time operation on symbolic state "${formatStatePath(path)}". ` +
              `Use fluent draki_ops methods (.eq(), .and(), .branch(), .each()) or pass directly to JSX.`,
          );
        };
      }
      if (prop === Symbol.iterator) {
        throw new StaticEvalError(
          `Cannot iterate symbolic state "${formatStatePath(path)}" in JS during compile-time evaluation. ` +
            `Use list.each(...) or <For> instead.`,
        );
      }
      if (prop === "then" || typeof prop === "symbol") return undefined;
      return createStateProxy(
        [...path, prop],
        source || indexVar || keyExpr
          ? {
              ...(source ? { source } : {}),
              ...(indexVar ? { index_var: indexVar } : {}),
              ...(keyExpr ? { key_expr: keyExpr } : {}),
            }
          : undefined,
      );
    },
    set(_target, prop) {
      throw new StaticEvalError(
        `Cannot mutate symbolic state "${formatStatePath([...path, String(prop)])}" during view evaluation.`,
      );
    },
    has() {
      throw new StaticEvalError(
        `Cannot use 'in' operator on symbolic state "${formatStatePath(path)}" during compile-time evaluation.`,
      );
    },
  }) as T;
}
