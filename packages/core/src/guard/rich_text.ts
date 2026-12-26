import {
  StaticEvalError,
  type IrChild,
  type IrNode,
  type IrValue,
} from "../types.ts";

const INHERITED_SPAN_PROPS = [
  "size",
  "weight",
  "font_family",
  "font_style",
  "color",
  "bg",
  "padding",
  "radius",
  "border_color",
  "border_width",
  "underline",
  "strikethrough",
  "href",
  "on_press",
] as const;

function mergeSpanProps(
  parentProps: Record<string, IrValue>,
  childProps: Record<string, IrValue>,
): Record<string, IrValue> {
  const merged: Record<string, IrValue> = {};
  for (const key of INHERITED_SPAN_PROPS) {
    if (key in parentProps) merged[key] = parentProps[key]!;
  }
  for (const [k, v] of Object.entries(childProps)) {
    merged[k] = v;
  }
  return merged;
}

function mergeDarkProps(
  parentDark: Record<string, IrValue> | undefined,
  childDark: Record<string, IrValue> | undefined,
): Record<string, IrValue> | undefined {
  if (!parentDark && !childDark) return undefined;
  return { ...(parentDark ?? {}), ...(childDark ?? {}) };
}

function flattenSpanChild(
  spanNode: IrNode,
  inheritedProps: Record<string, IrValue>,
  inheritedDark: Record<string, IrValue> | undefined,
  out: IrChild[],
): void {
  const mergedProps = mergeSpanProps(inheritedProps, spanNode.props);
  const mergedDark = mergeDarkProps(inheritedDark, spanNode.dark?.props);

  let textBuf: IrChild[] = [];
  const flushBuf = () => {
    if (textBuf.length === 0) return;
    const leaf: IrNode = {
      tag: "Span",
      props: { ...mergedProps },
      children: textBuf,
      ...(mergedDark && Object.keys(mergedDark).length > 0
        ? { dark: { props: { ...mergedDark } } }
        : {}),
      ...(spanNode.debug ? { debug: spanNode.debug } : {}),
    };
    out.push({ kind: "node", node: leaf });
    textBuf = [];
  };

  for (const child of spanNode.children) {
    if (child.kind === "node") {
      if (child.node.tag !== "Span") {
        throw new StaticEvalError(
          `<RichText> / <Span> can only contain text, state bindings, or nested <Span> nodes (got <${child.node.tag}>).`,
          { tag: "Span" },
        );
      }
      flushBuf();
      flattenSpanChild(child.node, mergedProps, mergedDark, out);
    } else {
      textBuf.push(child);
    }
  }
  flushBuf();
}

/**
 * Validates `<RichText>` children and flattens arbitrarily nested `<Span>` trees
 * (e.g. bold + italic + link + inline code) into a flat sequence of plain text/binding
 * children and leaf `<Span>` nodes with merged inherited styles.
 */
export function flattenRichTextChildren(children: IrChild[]): IrChild[] {
  const out: IrChild[] = [];
  for (const child of children) {
    if (child.kind === "node") {
      if (child.node.tag !== "Span") {
        throw new StaticEvalError(
          `<RichText> can only contain text, state bindings, or <Span> children (got <${child.node.tag}>).`,
          { tag: "RichText" },
        );
      }
      flattenSpanChild(child.node, {}, undefined, out);
    } else {
      out.push(child);
    }
  }
  return out;
}
