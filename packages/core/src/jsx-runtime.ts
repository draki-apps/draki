import { isAbsolute, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { extractBinding } from "./proxy.ts";
import { getActiveEvalSourceBaseDir, getEvalSession } from "./session.ts";
import {
  evaluateReactComponentWrapper,
  isReactComponentWrapper,
  isReactElementLike,
  tryLowerReactIconElement,
} from "./svg.ts";
import {
  StaticEvalError,
  DRAKI_COMPONENT_SYMBOL,
  DRAKI_CONTEXT_PROVIDER_SYMBOL,
  DRAKI_FRAGMENT_SYMBOL,
  DRAKI_HNODE_SYMBOL,
  DRAKI_PRIMITIVE_SYMBOL,
  type DrakiElement,
  type IrDebugMeta,
  type IrSourceLocation,
  type PrimitiveSpec,
  type RawComponentNode,
  type RawFragment,
  type RawHNode,
} from "./types.ts";

export const Fragment = Symbol.for("draki.Fragment");

export interface JsxDevSource {
  fileName?: string;
  lineNumber?: number;
  columnNumber?: number;
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type ComponentFn = ((props: any) => unknown) & {
  [DRAKI_PRIMITIVE_SYMBOL]?: PrimitiveSpec;
  [DRAKI_CONTEXT_PROVIDER_SYMBOL]?: unknown;
  displayName?: string;
};

/**
 * `@draki/mdx` marks prose components and compiled `_createMdxContent` with this
 * symbol. User components that happen to share those names stay lazy.
 */
const DRAKI_MDX_EAGER_SYMBOL = Symbol.for("draki.mdx.eager");

const SELF_RUNTIME_PATHS = (() => {
  const paths = new Set<string>();
  try {
    if (typeof import.meta.url === "string" && import.meta.url.startsWith("file://")) {
      const normalized = fileURLToPath(import.meta.url).replace(/\\/g, "/");
      paths.add(normalized);
      paths.add(normalized.replace(/jsx-runtime\.([jt]s)$/, "jsx-dev-runtime.$1"));
    }
  } catch {
    // Fall back to suffix matching when import.meta.url is unavailable.
  }
  return paths;
})();

export function getComponentStackSnapshot(): string[] {
  const stack = getEvalSession().componentEvalStack;
  return stack.length === 0 ? [] : [...stack];
}

export function withComponentFrame<T>(name: string, fn: () => T): T {
  const stack = getEvalSession().componentEvalStack;
  stack.push(name);
  try {
    return fn();
  } finally {
    stack.pop();
  }
}

export function withComponentStack<T>(
  frames: readonly string[] | undefined,
  fn: () => T,
): T {
  if (!frames || frames.length === 0) return fn();
  const stack = getEvalSession().componentEvalStack;
  const saved = stack.splice(0, stack.length, ...frames);
  try {
    return fn();
  } finally {
    stack.splice(0, stack.length, ...saved);
  }
}

function normalizeFilePath(raw: string): string {
  const qIdx = raw.indexOf("?");
  const withoutQuery = qIdx === -1 ? raw : raw.slice(0, qIdx);
  if (withoutQuery.startsWith("file://")) {
    try {
      return fileURLToPath(withoutQuery);
    } catch {
      return withoutQuery;
    }
  }
  return withoutQuery;
}

function normalizeJsxSource(devSource?: JsxDevSource): IrSourceLocation | undefined {
  if (!devSource || typeof devSource.fileName !== "string" || devSource.fileName.length === 0) {
    return undefined;
  }
  const line =
    typeof devSource.lineNumber === "number" && Number.isFinite(devSource.lineNumber)
      ? devSource.lineNumber
      : undefined;
  if (line === undefined || line <= 0) return undefined;

  const rawFile = normalizeFilePath(devSource.fileName);
  const baseDir = !isAbsolute(rawFile) ? getActiveEvalSourceBaseDir() : undefined;
  const file = baseDir ? resolve(baseDir, rawFile) : rawFile;
  const col =
    typeof devSource.columnNumber === "number" &&
    Number.isFinite(devSource.columnNumber) &&
    devSource.columnNumber >= 0
      ? devSource.columnNumber
      : undefined;
  return col !== undefined ? { file, line, col } : { file, line };
}

function isInternalRuntimeFrame(filePath: string): boolean {
  const normalized = filePath.replace(/\\/g, "/");
  if (normalized.startsWith("node:")) return true;
  if (SELF_RUNTIME_PATHS.has(normalized)) return true;
  return (
    normalized.endsWith("/packages/core/src/jsx-runtime.ts") ||
    normalized.endsWith("/packages/core/src/jsx-dev-runtime.ts") ||
    normalized.endsWith("/packages/core/dist/jsx-runtime.js") ||
    normalized.endsWith("/packages/core/dist/jsx-dev-runtime.js") ||
    normalized.endsWith("/@draki/core/src/jsx-runtime.ts") ||
    normalized.endsWith("/@draki/core/src/jsx-dev-runtime.ts") ||
    normalized.endsWith("/@draki/core/dist/jsx-runtime.js") ||
    normalized.endsWith("/@draki/core/dist/jsx-dev-runtime.js")
  );
}

function parseV8StackLine(line: string): IrSourceLocation | undefined {
  const trimmed = line.trim();
  if (!trimmed.startsWith("at ")) return undefined;

  let locPart: string;
  if (trimmed.endsWith(")")) {
    const openIdx = trimmed.indexOf(" (");
    if (openIdx === -1) return undefined;
    locPart = trimmed.slice(openIdx + 2, -1);
  } else {
    locPart = trimmed.replace(/^at\s+(?:async\s+)?/, "");
  }

  const match = /^(.*):(\d+):(\d+)$/.exec(locPart);
  if (!match) return undefined;

  const file = normalizeFilePath(match[1]!);
  if (isInternalRuntimeFrame(file)) return undefined;
  if (!/\.(?:tsx?|mdx)$/i.test(file)) return undefined;

  const lineNum = Number(match[2]);
  const colNum = Number(match[3]);
  if (!Number.isFinite(lineNum) || lineNum <= 0) return undefined;

  return Number.isFinite(colNum) && colNum > 0
    ? { file, line: lineNum, col: colNum }
    : { file, line: lineNum };
}

function captureCallerSource(): IrSourceLocation | undefined {
  try {
    const stack = new Error().stack;
    if (!stack) return undefined;
    const lines = stack.split("\n");
    for (let i = 1; i < lines.length; i++) {
      const loc = parseV8StackLine(lines[i]!);
      if (loc) return loc;
    }
    return undefined;
  } catch {
    return undefined;
  }
}

function buildDebugMeta(
  devSource?: JsxDevSource,
  extraComponent?: string,
): IrDebugMeta | undefined {
  const source = normalizeJsxSource(devSource) ?? captureCallerSource();
  const currentStack = getEvalSession().componentEvalStack;
  const hasStack = currentStack.length > 0 || extraComponent !== undefined;
  if (!hasStack && !source) return undefined;
  const stack = extraComponent
    ? [...currentStack, extraComponent]
    : currentStack.length > 0
      ? [...currentStack]
      : undefined;
  return {
    ...(stack ? { componentStack: stack } : {}),
    ...(source ? { source } : {}),
  };
}

function normalizeChildrenProp(children: unknown): unknown[] {
  if (children === undefined || children === null) {
    return [];
  }
  return Array.isArray(children) ? children : [children];
}

function assertNotMisplacedSymbolicKey(key: unknown, elemLabel: string): void {
  if (key !== undefined && extractBinding(key) !== null) {
    throw new StaticEvalError(
      `Reactive/symbolic JSX "key" prop cannot be placed on <${elemLabel}>; move key={(item) => ...} onto the enclosing <For each={...} key={(item) => ...}> (or list.each(render, { key: (item) => ... })) instead.`,
      { tag: elemLabel, prop: "key" },
    );
  }
}

function createElementInternal(
  type: ComponentFn | typeof Fragment | string | Record<string, unknown>,
  props: Record<string, unknown> | null,
  _key?: unknown,
  devSource?: JsxDevSource,
): RawHNode | RawFragment | RawComponentNode | unknown {
  const safeProps = props ?? {};

  if (type === Fragment) {
    assertNotMisplacedSymbolicKey(_key, "Fragment");
    return {
      [DRAKI_FRAGMENT_SYMBOL]: true,
      children: normalizeChildrenProp(safeProps.children),
    } satisfies RawFragment;
  }

  if (typeof type === "string") {
    throw new StaticEvalError(
      `Intrinsic HTML element <${type}> is not supported by draki. ` +
        `Import UI primitives and control flow from "@draki/core" (or backend-specific primitives from "@draki/iced-core").`,
      { tag: type },
    );
  }

  if (isReactComponentWrapper(type)) {
    const wrapperName =
      typeof type.displayName === "string" && type.displayName.length > 0
        ? type.displayName
        : undefined;
    assertNotMisplacedSymbolicKey(_key, wrapperName ?? "Icon");
    const evaluated = evaluateReactComponentWrapper(
      type as Record<string, unknown>,
      safeProps,
    );
    const loweredSvg = tryLowerReactIconElement(evaluated);
    if (loweredSvg) {
      const debug = buildDebugMeta(devSource, wrapperName);
      if (debug) loweredSvg.debug = debug;
      return loweredSvg;
    }
    throw new StaticEvalError(
      `Unsupported React component wrapper in draki. Only static SVG icon components (e.g. react-icons, lucide-react) are supported.`,
    );
  }

  if (typeof type === "function") {
    const spec = type[DRAKI_PRIMITIVE_SYMBOL];
    if (spec) {
      const { children, ...restProps } = safeProps;
      if (spec.tag === "For") {
        if (_key !== undefined && !("key" in restProps)) {
          restProps.key = _key;
        }
      } else {
        assertNotMisplacedSymbolicKey(_key, spec.tag);
      }
      const debug = buildDebugMeta(devSource);
      return {
        [DRAKI_HNODE_SYMBOL]: true,
        tag: spec.tag,
        spec,
        rawProps: restProps,
        rawChildren: normalizeChildrenProp(children),
        ...(debug ? { debug } : {}),
      } satisfies RawHNode;
    }

    const componentName = type.displayName || type.name || "Anonymous";
    assertNotMisplacedSymbolicKey(_key, componentName);

    const eagerMarked = (type as { [DRAKI_MDX_EAGER_SYMBOL]?: boolean })[DRAKI_MDX_EAGER_SYMBOL] === true;
    if (type[DRAKI_CONTEXT_PROVIDER_SYMBOL] === undefined && eagerMarked) {
      let evaluated: unknown;
      const evalStack = getEvalSession().componentEvalStack;
      evalStack.push(componentName);
      try {
        evaluated = type(safeProps);
      } finally {
        evalStack.pop();
      }
      if (
        evaluated &&
        typeof evaluated === "object" &&
        typeof (evaluated as { then?: unknown }).then === "function"
      ) {
        throw new StaticEvalError(
          `Component <${componentName}> returned a Promise. Async components are forbidden in compile-time TSX evaluation.`,
          { tag: componentName },
        );
      }
      if (isReactElementLike(evaluated)) {
        const loweredSvg = tryLowerReactIconElement(evaluated);
        if (loweredSvg) {
          const debug = buildDebugMeta(devSource, componentName);
          if (debug) loweredSvg.debug = debug;
          return loweredSvg;
        }
        throw new StaticEvalError(
          `Component <${componentName}> returned a non-SVG React element. Only static SVG icon libraries (e.g. react-icons, lucide-react) can be lowered to native primitives.`,
          { tag: componentName },
        );
      }
      return evaluated;
    }

    // Lazy top-down component node: expanded by `guard.ts` so `Context.Provider`,
    // component-scoped `useUiState`, and loop-scoped per-item `useUiState` run in
    // true parent-before-child order.
    const debug = buildDebugMeta(devSource);
    return {
      [DRAKI_COMPONENT_SYMBOL]: true,
      $$typeof: DRAKI_COMPONENT_SYMBOL,
      type,
      props: safeProps,
      name: componentName,
      ...(debug ? { debug } : {}),
    } satisfies RawComponentNode;
  }

  throw new StaticEvalError(`Unsupported JSX element type: ${String(type)}.`);
}

export function jsx(
  type: ComponentFn | typeof Fragment | string | Record<string, unknown>,
  props: Record<string, unknown> | null,
  key?: unknown,
): RawHNode | RawFragment | RawComponentNode | unknown {
  return createElementInternal(type, props, key, undefined);
}

export function jsxs(
  type: ComponentFn | typeof Fragment | string | Record<string, unknown>,
  props: Record<string, unknown> | null,
  key?: unknown,
): RawHNode | RawFragment | RawComponentNode | unknown {
  return createElementInternal(type, props, key, undefined);
}

export function jsxDEV(
  type: ComponentFn | typeof Fragment | string | Record<string, unknown>,
  props: Record<string, unknown> | null,
  key?: unknown,
  _isStaticChildren?: boolean,
  source?: JsxDevSource,
  _self?: unknown,
): RawHNode | RawFragment | RawComponentNode | unknown {
  return createElementInternal(type, props, key, source);
}

export namespace JSX {
  export type Element = DrakiElement;
  // Supports Draki primitives/components plus compile-time lowered SVG icon
  // libraries (e.g. react-icons returning ReactNode, lucide-react forwardRef).
  export type ElementType =
    | keyof IntrinsicElements
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    | ((props: any) => any)
    | { $$typeof: symbol };
  export interface IntrinsicAttributes {
    key?: unknown;
  }
  export interface ElementChildrenAttribute {
    children: {};
  }
  export interface IntrinsicElements {}
}
