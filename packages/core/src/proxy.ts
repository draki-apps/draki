import { makeBoolExpr, type StrInput } from "./ops.ts";
import {
  createLoopIndexProxy,
  createLoopItemProxy,
  createStateProxy,
  extractBinding,
} from "./proxy/state_proxy.ts";
import {
  RUST_ROUTE_KEYWORDS,
  isValidRouteParamIdent,
  validateStaticRouteHref,
} from "./router/url.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type ParamBinding,
  type RouteActionBinding,
  type RouteExprBinding,
  type RouterActionBinding,
  type SymbolicRoute,
  type SymbolicSearchParams,
  type SymbolicTheme,
  type ThemeActionBinding,
  type ThemeExprBinding,
} from "./types.ts";

export {
  createLoopIndexProxy,
  createLoopItemProxy,
  createStateProxy,
  extractBinding,
};

const RAW_PARAM_PROP_RE = /^[A-Za-z_][A-Za-z0-9_-]*$/;

function toSnakeSegment(input: string): string {
  return input
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/-/g, "_")
    .toLowerCase();
}

function createParamValueProxy(name: string): string {
  const binding: ParamBinding = { kind: "param", name };

  return new Proxy(Object.create(null), {
    get(_target, prop) {
      if (prop === DRAKI_BINDING_SYMBOL) return binding;
      if (prop === Symbol.toPrimitive || prop === "valueOf" || prop === "toString") {
        return () => {
          throw new StaticEvalError(
            `Illegal compile-time operation on symbolic route param "params.${name}". ` +
              `Pass params.${name} directly inside <Text> (e.g. <Text>Session: {params.${name}}</Text>).`,
          );
        };
      }
      if (prop === Symbol.iterator) {
        throw new StaticEvalError(
          `Cannot iterate symbolic route param "params.${name}" during compile-time evaluation.`,
        );
      }
      if (prop === "then" || typeof prop === "symbol") return undefined;
      throw new StaticEvalError(
        `Cannot access property "${String(prop)}" on symbolic route param "params.${name}". Route params are flat strings.`,
      );
    },
    set() {
      throw new StaticEvalError(`Cannot mutate symbolic route param "params.${name}".`);
    },
  }) as unknown as string;
}

export function createParamsProxy<
  TParams extends Record<string, string> = Record<string, string>,
>(allowedParams?: readonly string[]): TParams {
  const allowedSet = allowedParams ? new Set(allowedParams) : null;

  return new Proxy(Object.create(null), {
    get(_target, prop) {
      if (prop === DRAKI_BINDING_SYMBOL) {
        throw new StaticEvalError(
          `Cannot bind root "params" object directly. Access a dynamic segment such as "params.session".`,
        );
      }
      if (prop === Symbol.toPrimitive || prop === "valueOf" || prop === "toString") {
        return () => {
          throw new StaticEvalError(`Illegal compile-time coercion on root "params" proxy.`);
        };
      }
      if (prop === "then" || typeof prop === "symbol") return undefined;

      const rawProp = String(prop);
      const canonical = toSnakeSegment(rawProp);
      if (
        rawProp.length === 0 ||
        rawProp.startsWith("-") ||
        rawProp.endsWith("-") ||
        !RAW_PARAM_PROP_RE.test(rawProp) ||
        !isValidRouteParamIdent(canonical)
      ) {
        const kwHint =
          canonical === "_" || RUST_ROUTE_KEYWORDS.has(canonical)
            ? `: "${canonical}" is "_" or a reserved Rust keyword`
            : "";
        throw new StaticEvalError(
          `Invalid dynamic route parameter identifier "params.${rawProp}"${kwHint}.`,
        );
      }

      if (allowedSet && !allowedSet.has(canonical)) {
        const available =
          allowedParams && allowedParams.length > 0
            ? allowedParams.map((p) => `[${p}]`).join(", ")
            : "(none)";
        throw new StaticEvalError(
          `Unknown dynamic route parameter "params.${rawProp}". Available dynamic segments on this route: ${available}.`,
        );
      }
      return createParamValueProxy(canonical);
    },
    set() {
      throw new StaticEvalError(`Cannot mutate symbolic "params" proxy.`);
    },
  }) as TParams;
}

function createRouteValueProxy<T>(
  binding: RouteExprBinding | ThemeExprBinding,
  label: string,
): T {
  return new Proxy(Object.create(null), {
    get(_target, prop) {
      if (prop === DRAKI_BINDING_SYMBOL) return binding;
      if (prop === Symbol.toPrimitive || prop === "valueOf" || prop === "toString") {
        return () => {
          throw new StaticEvalError(
            `Illegal compile-time coercion/operation on symbolic route value "${label}". ` +
              `Pass it directly into <Text> or <Show when={...}> instead of performing JS operations.`,
          );
        };
      }
      if (prop === Symbol.iterator) {
        throw new StaticEvalError(
          `Cannot iterate symbolic route value "${label}" during compile-time evaluation.`,
        );
      }
      if (prop === "then" || typeof prop === "symbol") return undefined;
      throw new StaticEvalError(
        `Cannot access property "${String(prop)}" on symbolic route value "${label}".`,
      );
    },
    set() {
      throw new StaticEvalError(`Cannot mutate symbolic route value "${label}".`);
    },
  }) as unknown as T;
}

declare module "./types/ir.ts" {
  interface SymbolicSearchParams {
    get(key: string, fallback?: StrInput): string;
  }
}

export function createSearchParamsProxy(): SymbolicSearchParams {
  return {
    get(key: string, fallback?: StrInput): string {
      if (typeof key !== "string" || key.length === 0) {
        throw new StaticEvalError(`useSearchParams().get(key) requires a non-empty static string key.`);
      }
      const queryVal = createRouteValueProxy<string>(
        { kind: "route_query", key },
        `searchParams.get("${key}")`,
      );
      if (fallback === undefined) {
        return queryVal;
      }
      if (typeof fallback !== "string" && !extractBinding(fallback)) {
        throw new StaticEvalError(
          `useSearchParams().get(key, fallback) requires a string literal or symbolic string expression fallback.`,
        );
      }
      return makeBoolExpr({ kind: "route_query_has", key }).select(
        queryVal,
        fallback,
      ) as unknown as string;
    },
    has(key: string): boolean {
      if (typeof key !== "string" || key.length === 0) {
        throw new StaticEvalError(`useSearchParams().has(key) requires a non-empty static string key.`);
      }
      return createRouteValueProxy<boolean>({ kind: "route_query_has", key }, `searchParams.has("${key}")`);
    },
  };
}

export function createRouteProxy(): SymbolicRoute {
  return {
    get pathname(): string {
      return createRouteValueProxy<string>({ kind: "route_pathname" }, "route.pathname");
    },
    get hash(): string {
      return createRouteValueProxy<string>({ kind: "route_hash" }, "route.hash");
    },
    get canGoBack(): boolean {
      return createRouteValueProxy<boolean>({ kind: "route_can_go_back" }, "route.canGoBack");
    },
    get canGoForward(): boolean {
      return createRouteValueProxy<boolean>({ kind: "route_can_go_forward" }, "route.canGoForward");
    },
    get isLoading(): boolean {
      return createRouteValueProxy<boolean>({ kind: "route_is_loading" }, "route.isLoading");
    },
    get hasError(): boolean {
      return createRouteValueProxy<boolean>({ kind: "route_has_error" }, "route.hasError");
    },
    get errorMessage(): string {
      return createRouteValueProxy<string>({ kind: "route_error_message" }, "route.errorMessage");
    },
    get clearError(): RouterActionBinding {
      return createRouteValueProxy<RouterActionBinding>(
        { kind: "router_action", action: "clear_error" },
        "route.clearError",
      );
    },
    setLoading(loading: boolean): RouterActionBinding {
      if (typeof loading !== "boolean") {
        throw new StaticEvalError(`route.setLoading(loading) requires a static boolean literal.`);
      }
      return createRouteValueProxy<RouterActionBinding>(
        { kind: "router_action", action: "set_loading", value: loading },
        `route.setLoading(${loading})`,
      );
    },
    setError(message: string | null): RouterActionBinding {
      if (message !== null && typeof message !== "string") {
        throw new StaticEvalError(`route.setError(message) requires a static string or null.`);
      }
      return createRouteValueProxy<RouterActionBinding>(
        { kind: "router_action", action: "set_error", message },
        `route.setError(${JSON.stringify(message)})`,
      );
    },
    get goBack(): RouteActionBinding {
      return createRouteValueProxy<RouteActionBinding>(
        { kind: "route_action", action: "back" },
        "route.goBack",
      );
    },
    get goForward(): RouteActionBinding {
      return createRouteValueProxy<RouteActionBinding>(
        { kind: "route_action", action: "forward" },
        "route.goForward",
      );
    },
    is(href: string): boolean {
      validateStaticRouteHref(
        href,
        `route.is(href) requires a static route string starting with "/".`,
        "route.is(href)",
      );
      return createRouteValueProxy<boolean>({ kind: "route_is", href }, `route.is("${href}")`);
    },
    startsWith(prefix: string): boolean {
      validateStaticRouteHref(
        prefix,
        `route.startsWith(prefix) requires a static route prefix starting with "/".`,
        "route.startsWith(prefix)",
      );
      return createRouteValueProxy<boolean>(
        { kind: "route_starts_with", prefix },
        `route.startsWith("${prefix}")`,
      );
    },
    push(href: string): RouteActionBinding {
      validateStaticRouteHref(
        href,
        `route.push(href) requires a static route string starting with "/".`,
        "route.push(href)",
      );
      return createRouteValueProxy<RouteActionBinding>(
        { kind: "route_action", action: "push", href },
        `route.push("${href}")`,
      );
    },
    replace(href: string): RouteActionBinding {
      validateStaticRouteHref(
        href,
        `route.replace(href) requires a static route string starting with "/".`,
        "route.replace(href)",
      );
      return createRouteValueProxy<RouteActionBinding>(
        { kind: "route_action", action: "replace", href },
        `route.replace("${href}")`,
      );
    },
  };
}

export function createThemeProxy(): SymbolicTheme {
  return {
    get isDark(): boolean {
      return createRouteValueProxy<boolean>({ kind: "theme_is_dark" }, "theme.isDark");
    },
    get isLight(): boolean {
      return createRouteValueProxy<boolean>({ kind: "theme_is_light" }, "theme.isLight");
    },
    get isSystem(): boolean {
      return createRouteValueProxy<boolean>({ kind: "theme_is_system" }, "theme.isSystem");
    },
    get current(): string {
      return createRouteValueProxy<string>({ kind: "theme_name" }, "theme.current");
    },
    get toggle(): ThemeActionBinding {
      return createRouteValueProxy<ThemeActionBinding>({ kind: "theme_action", action: "toggle" }, "theme.toggle");
    },
    get setLight(): ThemeActionBinding {
      return createRouteValueProxy<ThemeActionBinding>({ kind: "theme_action", action: "set_light" }, "theme.setLight");
    },
    get setDark(): ThemeActionBinding {
      return createRouteValueProxy<ThemeActionBinding>({ kind: "theme_action", action: "set_dark" }, "theme.setDark");
    },
    get setSystem(): ThemeActionBinding {
      return createRouteValueProxy<ThemeActionBinding>({ kind: "theme_action", action: "set_system" }, "theme.setSystem");
    },
    set(mode: "light" | "dark" | "system"): ThemeActionBinding {
      if (mode !== "light" && mode !== "dark" && mode !== "system") {
        throw new StaticEvalError(
          `theme.set(mode) requires "light", "dark", or "system", got "${String(mode)}".`,
        );
      }
      const action =
        mode === "dark" ? "set_dark" : mode === "system" ? "set_system" : "set_light";
      return createRouteValueProxy<ThemeActionBinding>(
        { kind: "theme_action", action },
        `theme.set("${mode}")`,
      );
    },
  };
}
