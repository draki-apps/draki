import {
  StaticEvalError,
  DRAKI_HNODE_SYMBOL,
  type PrimitiveSpec,
  type RawHNode,
} from "./types.ts";

export const SVG_ALLOWED_PROPS = [
  "content",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "color",
  "opacity",
  "animate",
  "transition",
  "duration",
  "ease",
] as const;

export const SVG_PRIMITIVE_SPEC: PrimitiveSpec = {
  tag: "Svg",
  allowedProps: new Set(SVG_ALLOWED_PROPS),
  allowStateChild: false,
  allowWidgetChild: false,
};

const REACT_ELEMENT_SYMBOLS = new Set<symbol>([
  Symbol.for("react.element"),
  Symbol.for("react.transitional.element"),
]);
const REACT_FRAGMENT_SYMBOL = Symbol.for("react.fragment");
const REACT_FORWARD_REF_SYMBOL = Symbol.for("react.forward_ref");
const REACT_MEMO_SYMBOL = Symbol.for("react.memo");
const REACT_CONSUMER_SYMBOL = Symbol.for("react.consumer");
const REACT_CONTEXT_SYMBOL = Symbol.for("react.context");

const ALLOWED_SVG_TAGS = new Set([
  "svg",
  "g",
  "path",
  "circle",
  "ellipse",
  "line",
  "rect",
  "polygon",
  "polyline",
  "defs",
  "clipPath",
  "linearGradient",
  "radialGradient",
  "stop",
  "title",
  "mask",
  "use",
]);

const SVG_ATTR_MAP: Record<string, string> = {
  strokeWidth: "stroke-width",
  strokeLinecap: "stroke-linecap",
  strokeLinejoin: "stroke-linejoin",
  strokeMiterlimit: "stroke-miterlimit",
  strokeDasharray: "stroke-dasharray",
  strokeDashoffset: "stroke-dashoffset",
  strokeOpacity: "stroke-opacity",
  fillRule: "fill-rule",
  fillOpacity: "fill-opacity",
  clipRule: "clip-rule",
  clipPath: "clip-path",
  stopColor: "stop-color",
  stopOpacity: "stop-opacity",
  xlinkHref: "xlink:href",
  xmlSpace: "xml:space",
  xmlnsXlink: "xmlns:xlink",
};

const SKIPPED_SVG_ATTRS = new Set([
  "children",
  "key",
  "ref",
  "class",
  "className",
  "style",
  "aria-hidden",
  "aria-label",
  "role",
  "focusable",
  "data-testid",
]);

export interface ReactElementLike {
  $$typeof: symbol;
  type: unknown;
  props?: Record<string, unknown>;
}

export function isReactElementLike(value: unknown): value is ReactElementLike {
  return (
    typeof value === "object" &&
    value !== null &&
    REACT_ELEMENT_SYMBOLS.has((value as { $$typeof?: symbol }).$$typeof as symbol)
  );
}

export function isReactComponentWrapper(type: unknown): boolean {
  if (typeof type !== "object" || type === null) return false;
  const sym = (type as { $$typeof?: symbol }).$$typeof;
  return sym === REACT_FORWARD_REF_SYMBOL || sym === REACT_MEMO_SYMBOL;
}

export function evaluateReactComponentWrapper(
  type: Record<string, unknown>,
  props: Record<string, unknown>,
): unknown {
  const sym = type.$$typeof;
  if (sym === REACT_FORWARD_REF_SYMBOL && typeof type.render === "function") {
    return (type.render as (p: Record<string, unknown>, ref: null) => unknown)(
      props,
      null,
    );
  }
  if (sym === REACT_MEMO_SYMBOL) {
    const inner = type.type;
    if (typeof inner === "function") {
      return (inner as (p: Record<string, unknown>) => unknown)(props);
    }
    if (isReactComponentWrapper(inner)) {
      return evaluateReactComponentWrapper(inner as Record<string, unknown>, props);
    }
  }
  return null;
}

function escapeXmlAttr(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/"/g, "&quot;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function escapeXmlText(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function resolveReactSvgTree(value: unknown, depth = 0): ReactElementLike | null {
  if (depth > 32) {
    throw new StaticEvalError(
      `Exceeded max recursion depth while evaluating React SVG icon component.`,
    );
  }
  if (!isReactElementLike(value)) {
    return null;
  }

  const { type, props = {} } = value;

  if (type === "svg") {
    return value;
  }

  if (typeof type === "function") {
    const next = (type as (p: Record<string, unknown>) => unknown)(props);
    return resolveReactSvgTree(next, depth + 1);
  }

  if (typeof type === "object" && type !== null) {
    const rec = type as Record<string, unknown>;
    const sym = rec.$$typeof;

    // React 18/19 Context.Consumer (used by react-icons IconBase)
    if (sym === REACT_CONSUMER_SYMBOL || sym === REACT_CONTEXT_SYMBOL) {
      const ctxObj = (rec._context as Record<string, unknown> | undefined) ?? rec;
      const currentValue = ctxObj._currentValue ?? {};
      const renderChild = props.children;
      if (typeof renderChild === "function") {
        const next = (renderChild as (ctx: unknown) => unknown)(currentValue);
        return resolveReactSvgTree(next, depth + 1);
      }
      return null;
    }

    if (isReactComponentWrapper(rec)) {
      const next = evaluateReactComponentWrapper(rec, props);
      return resolveReactSvgTree(next, depth + 1);
    }
  }

  return null;
}

function normalizeSvgAttrValue(attrName: string, rawVal: unknown): string | null {
  if (rawVal === undefined || rawVal === null || typeof rawVal === "boolean") {
    return null;
  }
  let str = String(rawVal);
  // usvg/resvg renders `currentColor` as static black unless normalized;
  // normalize to #ffffff so Iced `svg::Style { color }` can tint it cleanly.
  if (
    (attrName === "stroke" || attrName === "fill") &&
    str.trim().toLowerCase() === "currentcolor"
  ) {
    str = "#ffffff";
  }
  return str;
}

function serializeSvgChild(node: unknown, depth = 0): string {
  if (depth > 48) {
    throw new StaticEvalError(`SVG icon nesting is too deep.`);
  }
  if (node === null || node === undefined || typeof node === "boolean") {
    return "";
  }
  if (typeof node === "string" || typeof node === "number") {
    return escapeXmlText(String(node));
  }
  if (Array.isArray(node)) {
    return node.map((item) => serializeSvgChild(item, depth + 1)).join("");
  }
  if (!isReactElementLike(node)) {
    return "";
  }

  const { type, props = {} } = node;

  if (type === REACT_FRAGMENT_SYMBOL) {
    return serializeSvgChild(props.children, depth + 1);
  }

  if (typeof type === "function") {
    return serializeSvgChild(
      (type as (p: Record<string, unknown>) => unknown)(props),
      depth + 1,
    );
  }

  if (typeof type !== "string") {
    return "";
  }

  if (!ALLOWED_SVG_TAGS.has(type)) {
    throw new StaticEvalError(
      `Unsupported element <${type}> inside React SVG icon component.`,
      { tag: "Svg" },
    );
  }

  const attrs: string[] = [];
  for (const [rawKey, rawVal] of Object.entries(props)) {
    if (SKIPPED_SVG_ATTRS.has(rawKey) || rawKey.startsWith("aria-") || rawKey.startsWith("data-")) {
      continue;
    }
    const attrName = SVG_ATTR_MAP[rawKey] ?? rawKey;
    const val = normalizeSvgAttrValue(attrName, rawVal);
    if (val === null) continue;
    attrs.push(`${attrName}="${escapeXmlAttr(val)}"`);
  }

  const inner = serializeSvgChild(props.children, depth + 1);
  const attrStr = attrs.length > 0 ? ` ${attrs.join(" ")}` : "";
  if (inner.length === 0) {
    return `<${type}${attrStr} />`;
  }
  return `<${type}${attrStr}>${inner}</${type}>`;
}

function parseSvgDimensionPx(val: unknown): number | undefined {
  if (typeof val === "number" && Number.isFinite(val) && val > 0) {
    return val;
  }
  if (typeof val === "string") {
    const trimmed = val.trim();
    if (trimmed === "1em" || trimmed === "") return undefined;
    const match = /^(\d+(?:\.\d+)?)(?:px)?$/.exec(trimmed);
    if (match) {
      const n = Number(match[1]);
      if (Number.isFinite(n) && n > 0) return n;
    }
  }
  return undefined;
}

/**
 * If `value` is a React Element produced by an icon library (e.g. `react-icons`,
 * `lucide-react`, `@heroicons/react`), evaluate it statically into a Draki `<Svg>` RawHNode.
 */
export function tryLowerReactIconElement(value: unknown): RawHNode | null {
  const svgEl = resolveReactSvgTree(value);
  if (!svgEl) return null;

  const props = svgEl.props ?? {};

  // Build root <svg> XML string with guaranteed xmlns and clean viewBox/attributes.
  const rootAttrs: Record<string, string> = {
    xmlns: "http://www.w3.org/2000/svg",
  };
  for (const [rawKey, rawVal] of Object.entries(props)) {
    if (
      SKIPPED_SVG_ATTRS.has(rawKey) ||
      rawKey === "width" ||
      rawKey === "height" ||
      rawKey === "color" ||
      rawKey.startsWith("aria-") ||
      rawKey.startsWith("data-")
    ) {
      continue;
    }
    const attrName = SVG_ATTR_MAP[rawKey] ?? rawKey;
    const val = normalizeSvgAttrValue(attrName, rawVal);
    if (val !== null) {
      rootAttrs[attrName] = val;
    }
  }

  const rootAttrStr = Object.entries(rootAttrs)
    .map(([k, v]) => `${k}="${escapeXmlAttr(v)}"`)
    .join(" ");
  const childrenXml = serializeSvgChild(props.children);
  const svgXml = `<svg ${rootAttrStr}>${childrenXml}</svg>`;

  const rawProps: Record<string, unknown> = {
    content: svgXml,
  };

  // Forward `data-*` props (excluding `data-testid`) so Tailwind `data-[...]:...` works on icons.
  for (const [rawKey, rawVal] of Object.entries(props)) {
    if (rawKey.startsWith("data-") && rawKey !== "data-testid" && rawVal !== undefined) {
      rawProps[rawKey] = rawVal;
    }
  }

  // Forward Tailwind class / className so w-4 h-4, size-4, text-*, dark:text-*, animate-spin work seamlessly.
  const classParts: string[] = [];
  if (typeof props.class === "string" && props.class.trim()) {
    classParts.push(props.class.trim());
  }
  if (typeof props.className === "string" && props.className.trim()) {
    classParts.push(props.className.trim());
  }
  const combinedClass = classParts.join(" ");
  if (combinedClass) {
    rawProps.class = combinedClass;
  }

  // Only set explicit width/height in style from `<FiSun size={20} />` when class didn't specify width/height/size.
  const hasTwWidth = /(?:^|\s)(?:w-|size-)/.test(combinedClass);
  const hasTwHeight = /(?:^|\s)(?:h-|size-)/.test(combinedClass);
  const parsedW = parseSvgDimensionPx(props.width);
  const parsedH = parseSvgDimensionPx(props.height);

  const inlineStyle: Record<string, unknown> = {};
  if (typeof props.style === "object" && props.style !== null && !Array.isArray(props.style)) {
    Object.assign(inlineStyle, props.style as Record<string, unknown>);
  }

  if (!hasTwWidth && inlineStyle.width === undefined) {
    inlineStyle.width = parsedW ?? 16;
  }
  if (!hasTwHeight && inlineStyle.height === undefined) {
    inlineStyle.height = parsedH ?? 16;
  }

  // Forward explicit `color="#..."` or `style={{ color: "#..." }}` if provided and not "currentColor".
  const rawColor =
    typeof props.color === "string"
      ? props.color
      : typeof inlineStyle.color === "string"
        ? inlineStyle.color
        : undefined;
  if (rawColor && rawColor.trim().toLowerCase() !== "currentcolor") {
    inlineStyle.color = rawColor.trim();
  } else if (
    typeof inlineStyle.color === "string" &&
    inlineStyle.color.trim().toLowerCase() === "currentcolor"
  ) {
    delete inlineStyle.color;
  }

  if (Object.keys(inlineStyle).length > 0) {
    rawProps.style = inlineStyle;
  }

  return {
    [DRAKI_HNODE_SYMBOL]: true,
    tag: "Svg",
    spec: SVG_PRIMITIVE_SPEC,
    rawProps,
    rawChildren: [],
  };
}
