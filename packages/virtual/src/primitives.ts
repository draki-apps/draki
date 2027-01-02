import {
  StaticEvalError,
  definePrimitive,
  type AllowedStyleIrProps,
  type BaseStyleSugarProps,
  type DrakiChild,
  type DrakiElement,
  type EventHandler,
  type IrValue,
  type ListInput,
  type NumInput,
  type PrimitiveLowerContext,
} from "@draki/core";
import type { ScrollAlignment } from "./virtualizer.ts";

export const VIRTUAL_PLUGIN_NAME = "@draki/virtual";
export const VIRTUAL_SPEC_PLUGIN = "virtual";
export const DRAKI_BINDING_SYMBOL = Symbol.for("draki.binding");

export type VirtualSpecType = "virtual_list" | "virtual_grid" | "virtual_table";

const VALID_SCROLL_ALIGNMENTS = new Set<ScrollAlignment>(["auto", "start", "center", "end"]);

export interface VirtualSpecData {
  readonly id: string;
  readonly estimateSize: number;
  readonly overscan: number;
  readonly horizontal: boolean;
  readonly gap: number;
  readonly paddingStart: number;
  readonly paddingEnd: number;
  readonly lanes: number;
  readonly viewportSize: number;
  readonly stickyIndices: readonly number[];
  readonly stickyHeader?: boolean;
  readonly measuredSizes?: Readonly<Record<string, number>>;
  readonly throttleScroll?: boolean;
  readonly measureItems?: boolean;
  readonly scrollToAlign?: ScrollAlignment;
  readonly endReachedThreshold?: number;
}

const CANONICAL_NON_NEG_INT_KEY = /^(0|[1-9]\d*)$/;

/** Returns `true` when `value` carries a compile-time Draki symbolic binding. */
export function isDrakiBinding(value: unknown): boolean {
  return (
    (typeof value === "object" || typeof value === "function") &&
    value !== null &&
    (value as Record<symbol, unknown>)[DRAKI_BINDING_SYMBOL] !== undefined
  );
}

/**
 * Validates and normalizes a static `Record<number, number>` of per-index measured item sizes.
 * Keys must be non-negative integers and values must be positive finite numbers.
 * Returns `undefined` when the map is empty so the fast O(1) fixed-size path is preserved.
 */
export function normalizeStaticMeasuredSizes(
  tag: string,
  raw: unknown,
  prop = "measuredSizes",
): Record<string, number> | undefined {
  if (
    typeof raw !== "object" ||
    raw === null ||
    Array.isArray(raw) ||
    isDrakiBinding(raw)
  ) {
    throw new StaticEvalError(
      `<${tag} ${prop}={...}> expects a plain object Record<number, number> or a symbolic BTreeMap<usize, f32> state binding.`,
      { tag, prop },
    );
  }
  const entries = Object.entries(raw as Record<string, unknown>);
  if (entries.length === 0) return undefined;

  const sorted: Array<[number, string, number]> = [];
  for (const [key, val] of entries) {
    const idx = Number(key);
    if (!CANONICAL_NON_NEG_INT_KEY.test(key) || !Number.isSafeInteger(idx) || idx < 0) {
      throw new StaticEvalError(
        `<${tag} ${prop}> keys must be non-negative integers, got "${key}".`,
        { tag, prop },
      );
    }
    if (typeof val !== "number" || !Number.isFinite(val) || val <= 0) {
      throw new StaticEvalError(
        `<${tag} ${prop}[${key}]> must be a positive finite number.`,
        { tag, prop },
      );
    }
    sorted.push([idx, key, val]);
  }
  sorted.sort((a, b) => a[0] - b[0]);

  const normalized: Record<string, number> = {};
  for (const [, key, val] of sorted) {
    normalized[key] = val;
  }
  return normalized;
}

const VIRTUAL_BOX_STYLE_PROPS = [
  "width",
  "height",
  "min_width",
  "min_height",
  "max_width",
  "max_height",
  "flex",
  "flex_shrink",
  "padding",
  "bg",
  "gradient",
  "color",
  "border_color",
  "border_width",
  "border_left",
  "border_right",
  "border_top",
  "border_bottom",
  "radius",
  "shadow",
  "clip",
] as const;

export type VirtualBoxStyleIrProp = AllowedStyleIrProps<typeof VIRTUAL_BOX_STYLE_PROPS>;

const VIRTUAL_SHARED_HOST_PROPS = [
  "id",
  "virtual_spec",
  "items",
  "scroll_offset",
  "on_scroll",
  "scroll_to_index",
  "on_end_reached",
  "viewport_size",
  "on_viewport_resize",
  "measured_sizes",
  "on_measure_item",
  "empty",
  ...VIRTUAL_BOX_STYLE_PROPS,
] as const;

const VIRTUAL_LIST_ALLOWED_PROPS = new Set<string>([
  ...VIRTUAL_SHARED_HOST_PROPS,
  "header",
  "footer",
]);

const VIRTUAL_GRID_ALLOWED_PROPS = new Set<string>([...VIRTUAL_SHARED_HOST_PROPS]);

const VIRTUAL_TABLE_ALLOWED_PROPS = new Set<string>([
  ...VIRTUAL_SHARED_HOST_PROPS,
  "header",
]);

function validateVirtualSpec(tag: string, raw: unknown): VirtualSpecData {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new StaticEvalError(`<${tag}> requires a valid virtualSpec object.`, {
      tag,
      prop: "virtualSpec",
    });
  }
  const obj = raw as Record<string, unknown>;
  if (typeof obj.id !== "string" || obj.id.trim().length === 0) {
    throw new StaticEvalError(`<${tag}> virtualSpec.id must be a non-empty string.`, {
      tag,
      prop: "virtualSpec",
    });
  }
  const numericFields = [
    "estimateSize",
    "overscan",
    "gap",
    "paddingStart",
    "paddingEnd",
    "lanes",
    "viewportSize",
  ] as const;
  for (const field of numericFields) {
    const val = obj[field];
    if (typeof val !== "number" || !Number.isFinite(val) || val < 0) {
      throw new StaticEvalError(
        `<${tag}> virtualSpec.${field} must be a non-negative finite number.`,
        { tag, prop: "virtualSpec" },
      );
    }
  }
  if (!Number.isInteger(obj.lanes) || (obj.lanes as number) < 1) {
    throw new StaticEvalError(`<${tag}> virtualSpec.lanes must be an integer >= 1.`, {
      tag,
      prop: "virtualSpec",
    });
  }
  if (typeof obj.horizontal !== "boolean") {
    throw new StaticEvalError(`<${tag}> virtualSpec.horizontal must be a boolean.`, {
      tag,
      prop: "virtualSpec",
    });
  }
  const rawSticky = obj.stickyIndices;
  if (
    !Array.isArray(rawSticky) ||
    !rawSticky.every((idx) => typeof idx === "number" && Number.isInteger(idx) && idx >= 0)
  ) {
    throw new StaticEvalError(
      `<${tag}> virtualSpec.stickyIndices must be an array of non-negative integers.`,
      { tag, prop: "virtualSpec" },
    );
  }
  if (obj.stickyHeader !== undefined && typeof obj.stickyHeader !== "boolean") {
    throw new StaticEvalError(`<${tag}> virtualSpec.stickyHeader must be a boolean.`, {
      tag,
      prop: "virtualSpec",
    });
  }
  if (obj.throttleScroll !== undefined && typeof obj.throttleScroll !== "boolean") {
    throw new StaticEvalError(`<${tag}> virtualSpec.throttleScroll must be a boolean.`, {
      tag,
      prop: "virtualSpec",
    });
  }
  if (obj.measureItems !== undefined && typeof obj.measureItems !== "boolean") {
    throw new StaticEvalError(`<${tag}> virtualSpec.measureItems must be a boolean.`, {
      tag,
      prop: "virtualSpec",
    });
  }
  if (
    obj.scrollToAlign !== undefined &&
    (typeof obj.scrollToAlign !== "string" ||
      !VALID_SCROLL_ALIGNMENTS.has(obj.scrollToAlign as ScrollAlignment))
  ) {
    throw new StaticEvalError(
      `<${tag}> virtualSpec.scrollToAlign must be "auto" | "start" | "center" | "end".`,
      { tag, prop: "virtualSpec" },
    );
  }
  if (
    obj.endReachedThreshold !== undefined &&
    (typeof obj.endReachedThreshold !== "number" ||
      !Number.isInteger(obj.endReachedThreshold) ||
      obj.endReachedThreshold < 0)
  ) {
    throw new StaticEvalError(
      `<${tag}> virtualSpec.endReachedThreshold must be a non-negative integer.`,
      { tag, prop: "virtualSpec" },
    );
  }
  const measuredSizes =
    obj.measuredSizes !== undefined
      ? normalizeStaticMeasuredSizes(tag, obj.measuredSizes, "virtualSpec.measuredSizes")
      : undefined;
  return {
    id: obj.id.trim(),
    estimateSize: obj.estimateSize as number,
    overscan: obj.overscan as number,
    horizontal: obj.horizontal as boolean,
    gap: obj.gap as number,
    paddingStart: obj.paddingStart as number,
    paddingEnd: obj.paddingEnd as number,
    lanes: obj.lanes as number,
    viewportSize: obj.viewportSize as number,
    stickyIndices: [...(rawSticky as number[])],
    ...(obj.stickyHeader !== undefined ? { stickyHeader: obj.stickyHeader as boolean } : {}),
    ...(measuredSizes !== undefined ? { measuredSizes } : {}),
    ...(obj.throttleScroll !== undefined ? { throttleScroll: obj.throttleScroll as boolean } : {}),
    ...(obj.measureItems !== undefined ? { measureItems: obj.measureItems as boolean } : {}),
    ...(obj.scrollToAlign !== undefined
      ? { scrollToAlign: obj.scrollToAlign as ScrollAlignment }
      : {}),
    ...(obj.endReachedThreshold !== undefined
      ? { endReachedThreshold: obj.endReachedThreshold as number }
      : {}),
  };
}

function lowerVirtualHostProps(
  specType: VirtualSpecType,
  options: { allowHeader: boolean; allowFooter: boolean },
  rawProps: Record<string, unknown>,
  props: Record<string, IrValue>,
  ctx: PrimitiveLowerContext,
): Set<string> {
  const consumed = new Set<string>([
    "id",
    "virtualSpec",
    "items",
    "scrollOffset",
    "onScroll",
    "scrollToIndex",
    "scroll_to_index",
    "onEndReached",
    "on_end_reached",
    "viewportSize",
    "viewport_size",
    "onViewportResize",
    "on_viewport_resize",
    "measuredSizes",
    "measured_sizes",
    "onMeasureItem",
    "on_measure_item",
    "empty",
  ]);
  if (options.allowHeader) {
    consumed.add("header");
  }
  if (options.allowFooter) {
    consumed.add("footer");
  }

  let spec = validateVirtualSpec(ctx.tag, rawProps.virtualSpec);
  const rawId = rawProps.id !== undefined ? rawProps.id : spec.id;
  if (typeof rawId === "string" && rawId.trim().length === 0) {
    throw new StaticEvalError(`<${ctx.tag} id={...}> cannot be empty.`, {
      tag: ctx.tag,
      prop: "id",
    });
  }
  props.id = ctx.lowerValue("id", rawId);

  if (rawProps.items === undefined) {
    throw new StaticEvalError(`<${ctx.tag}> requires an "items" prop.`, {
      tag: ctx.tag,
      prop: "items",
    });
  }
  const loweredItems = ctx.lowerValue("items", rawProps.items);
  if (
    loweredItems.kind !== "state" &&
    loweredItems.kind !== "expr" &&
    loweredItems.kind !== "loop_item" &&
    loweredItems.kind !== "string_list"
  ) {
    throw new StaticEvalError(
      `<${ctx.tag} items={...}> expects a symbolic list binding (model state, useUiState([]), loop item, or list expression).`,
      { tag: ctx.tag, prop: "items" },
    );
  }
  props.items = loweredItems;

  if (rawProps.scrollOffset !== undefined) {
    props.scroll_offset = ctx.lowerValue("scrollOffset", rawProps.scrollOffset);
  }

  if (rawProps.onScroll !== undefined) {
    props.on_scroll = ctx.lowerEventHandler("onScroll", rawProps.onScroll);
  }

  const rawScrollToIndex =
    rawProps.scroll_to_index !== undefined ? rawProps.scroll_to_index : rawProps.scrollToIndex;
  if (rawScrollToIndex !== undefined) {
    props.scroll_to_index = ctx.lowerValue("scrollToIndex", rawScrollToIndex);
  }

  const rawOnEndReached =
    rawProps.on_end_reached !== undefined ? rawProps.on_end_reached : rawProps.onEndReached;
  if (rawOnEndReached !== undefined) {
    props.on_end_reached = ctx.lowerEventHandler("onEndReached", rawOnEndReached);
  }

  const rawViewportSize =
    rawProps.viewport_size !== undefined ? rawProps.viewport_size : rawProps.viewportSize;
  if (rawViewportSize !== undefined) {
    props.viewport_size = ctx.lowerValue("viewportSize", rawViewportSize);
  }

  const rawOnViewportResize =
    rawProps.on_viewport_resize !== undefined
      ? rawProps.on_viewport_resize
      : rawProps.onViewportResize;
  if (rawOnViewportResize !== undefined) {
    props.on_viewport_resize = ctx.lowerEventHandler("onViewportResize", rawOnViewportResize);
  }

  const rawMeasuredSizes =
    rawProps.measured_sizes !== undefined ? rawProps.measured_sizes : rawProps.measuredSizes;
  if (rawMeasuredSizes !== undefined) {
    if (isDrakiBinding(rawMeasuredSizes)) {
      const loweredMeasured = ctx.lowerValue("measuredSizes", rawMeasuredSizes);
      if (
        loweredMeasured.kind !== "state" &&
        loweredMeasured.kind !== "expr" &&
        loweredMeasured.kind !== "loop_item"
      ) {
        throw new StaticEvalError(
          `<${ctx.tag} measuredSizes={...}> symbolic binding must reference state, loop item, or expression of type BTreeMap<usize, f32>.`,
          { tag: ctx.tag, prop: "measuredSizes" },
        );
      }
      props.measured_sizes = loweredMeasured;
    } else {
      const staticMeasured = normalizeStaticMeasuredSizes(
        ctx.tag,
        rawMeasuredSizes,
        "measuredSizes",
      );
      if (staticMeasured !== undefined) {
        spec = { ...spec, measuredSizes: staticMeasured };
      }
    }
  }

  const rawOnMeasureItem =
    rawProps.on_measure_item !== undefined
      ? rawProps.on_measure_item
      : rawProps.onMeasureItem;
  if (rawOnMeasureItem !== undefined) {
    props.on_measure_item = ctx.lowerEventHandler("onMeasureItem", rawOnMeasureItem);
  }

  props.virtual_spec = {
    kind: "plugin_data",
    plugin: VIRTUAL_SPEC_PLUGIN,
    type: specType,
    data: spec,
  };

  if (options.allowHeader && rawProps.header !== undefined && rawProps.header !== null) {
    props.header = { kind: "node", node: ctx.lowerChildNode(rawProps.header) };
  }
  if (options.allowFooter && rawProps.footer !== undefined && rawProps.footer !== null) {
    props.footer = { kind: "node", node: ctx.lowerChildNode(rawProps.footer) };
  }
  if (rawProps.empty !== undefined && rawProps.empty !== null) {
    props.empty = { kind: "node", node: ctx.lowerChildNode(rawProps.empty) };
  }

  return consumed;
}

export interface VirtualHostPrimitiveProps<T = unknown>
  extends BaseStyleSugarProps<VirtualBoxStyleIrProp> {
  id: string;
  virtualSpec: VirtualSpecData;
  items: ListInput<T>;
  scrollOffset?: NumInput;
  onScroll?: EventHandler;
  scrollToIndex?: NumInput;
  scroll_to_index?: NumInput;
  onEndReached?: EventHandler;
  on_end_reached?: EventHandler;
  viewportSize?: NumInput;
  viewport_size?: NumInput;
  onViewportResize?: EventHandler;
  on_viewport_resize?: EventHandler;
  measuredSizes?: Readonly<Record<number, number>> | unknown;
  measured_sizes?: Readonly<Record<number, number>> | unknown;
  onMeasureItem?: EventHandler;
  on_measure_item?: EventHandler;
  empty?: DrakiElement;
  children?: DrakiChild;
}

export interface VirtualListHostPrimitiveProps<T = unknown> extends VirtualHostPrimitiveProps<T> {
  header?: DrakiElement;
  footer?: DrakiElement;
}

export interface VirtualTableHostPrimitiveProps<T = unknown> extends VirtualHostPrimitiveProps<T> {
  header?: DrakiElement;
}

/** Compiler-plugin primitive lowering dynamic `<VirtualList>` into windowed runtime codegen. */
export const VirtualListPrimitive = definePrimitive<VirtualListHostPrimitiveProps<any>>({
  tag: "VirtualList",
  allowedProps: VIRTUAL_LIST_ALLOWED_PROPS,
  lowerProps(rawProps, props, ctx) {
    return lowerVirtualHostProps(
      "virtual_list",
      { allowHeader: true, allowFooter: true },
      rawProps,
      props,
      ctx,
    );
  },
});

/** Compiler-plugin primitive lowering dynamic `<VirtualGrid>` into windowed runtime codegen. */
export const VirtualGridPrimitive = definePrimitive<VirtualHostPrimitiveProps<any>>({
  tag: "VirtualGrid",
  allowedProps: VIRTUAL_GRID_ALLOWED_PROPS,
  lowerProps(rawProps, props, ctx) {
    return lowerVirtualHostProps(
      "virtual_grid",
      { allowHeader: false, allowFooter: false },
      rawProps,
      props,
      ctx,
    );
  },
});

/** Compiler-plugin primitive lowering dynamic `<VirtualTable>` into windowed runtime codegen. */
export const VirtualTablePrimitive = definePrimitive<VirtualTableHostPrimitiveProps<any>>({
  tag: "VirtualTable",
  allowedProps: VIRTUAL_TABLE_ALLOWED_PROPS,
  lowerProps(rawProps, props, ctx) {
    return lowerVirtualHostProps(
      "virtual_table",
      { allowHeader: true, allowFooter: false },
      rawProps,
      props,
      ctx,
    );
  },
});
