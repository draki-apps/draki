import {
  evaluateReactComponentWrapper,
  isReactComponentWrapper,
  isReactElementLike,
  tryLowerReactIconElement,
} from "./svg.ts";
import {
  StaticEvalError,
  DRAKI_FRAGMENT_SYMBOL,
  DRAKI_HNODE_SYMBOL,
  DRAKI_PRIMITIVE_SYMBOL,
  type PrimitiveSpec,
  type RawFragment,
  type RawHNode,
} from "./types.ts";

export const Fragment = Symbol.for("draki.Fragment");

type ComponentFn = ((props: Record<string, unknown>) => unknown) & {
  [DRAKI_PRIMITIVE_SYMBOL]?: PrimitiveSpec;
};

function normalizeChildrenProp(children: unknown): unknown[] {
  if (children === undefined || children === null) {
    return [];
  }
  return Array.isArray(children) ? children : [children];
}

export function jsx(
  type: ComponentFn | typeof Fragment | string | Record<string, unknown>,
  props: Record<string, unknown> | null,
  _key?: unknown,
): RawHNode | RawFragment | unknown {
  const safeProps = props ?? {};

  if (type === Fragment) {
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
    const evaluated = evaluateReactComponentWrapper(
      type as Record<string, unknown>,
      safeProps,
    );
    const loweredSvg = tryLowerReactIconElement(evaluated);
    if (loweredSvg) {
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
      return {
        [DRAKI_HNODE_SYMBOL]: true,
        tag: spec.tag,
        spec,
        rawProps: restProps,
        rawChildren: normalizeChildrenProp(children),
      } satisfies RawHNode;
    }

    // Compile-time partial evaluation: execute user function components eagerly
    // so cva / twMerge / props destructuring collapse down to pure primitives.
    const evaluated = type(safeProps);
    if (
      evaluated &&
      typeof evaluated === "object" &&
      typeof (evaluated as { then?: unknown }).then === "function"
    ) {
      throw new StaticEvalError(
        `Component <${type.name || "Anonymous"}> returned a Promise. Async components are forbidden in compile-time TSX evaluation.`,
        { tag: type.name || "Anonymous" },
      );
    }
    if (isReactElementLike(evaluated)) {
      const loweredSvg = tryLowerReactIconElement(evaluated);
      if (loweredSvg) {
        return loweredSvg;
      }
      throw new StaticEvalError(
        `Component <${type.name || "Anonymous"}> returned a non-SVG React element. Only static SVG icon libraries (e.g. react-icons, lucide-react) can be lowered to native primitives.`,
        { tag: type.name || "Anonymous" },
      );
    }
    return evaluated;
  }

  throw new StaticEvalError(`Unsupported JSX element type: ${String(type)}.`);
}

export const jsxs = jsx;
export const jsxDEV = jsx;

export namespace JSX {
  export type Element = RawHNode | RawFragment;
  export interface ElementChildrenAttribute {
    children: {};
  }
  export interface IntrinsicElements {}
}
