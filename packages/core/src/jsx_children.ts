import {
  DRAKI_COMPONENT_SYMBOL,
  type DrakiChild,
  type RawComponentNode,
} from "./types.ts";

export function isComponentOf(node: unknown, target: unknown): node is RawComponentNode {
  return (
    typeof node === "object" &&
    node !== null &&
    (node as Record<symbol, unknown>)[DRAKI_COMPONENT_SYMBOL] === true &&
    (node as RawComponentNode).type === target
  );
}

export function flattenChildList(children: DrakiChild, out: unknown[] = []): unknown[] {
  if (children === null || children === undefined || typeof children === "boolean") return out;
  if (Array.isArray(children)) {
    for (const c of children) flattenChildList(c, out);
    return out;
  }
  out.push(children);
  return out;
}
