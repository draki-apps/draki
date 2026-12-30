import {
  StaticEvalError,
  definePrimitive,
  type BaseStyleSugarProps,
  type DrakiChild,
  type EventHandler,
  type IrValue,
  type ListInput,
  type NumInput,
  type PrimitiveLowerContext,
  type RawHNode,
} from "@draki/core";

export const VIRTUAL_PLUGIN_NAME = "@draki/virtual";
export const VIRTUAL_SPEC_PLUGIN = "virtual";

export type VirtualSpecType = "virtual_list" | "virtual_grid" | "virtual_table";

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
}

const VIRTUAL_BOX_STYLE_PROPS: readonly string[] = [
  "width",
  "height",
  "max_width",
  "max_height",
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
];

const VIRTUAL_LIST_ALLOWED_PROPS = new Set<string>([
  "id",
  "virtual_spec",
  "items",
  "scroll_offset",
  "on_scroll",
  ...VIRTUAL_BOX_STYLE_PROPS,
]);

const VIRTUAL_TABLE_ALLOWED_PROPS = new Set<string>([
  "id",
  "virtual_spec",
  "items",
  "scroll_offset",
  "on_scroll",
  "header",
  ...VIRTUAL_BOX_STYLE_PROPS,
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
  };
}

function lowerVirtualHostProps(
  specType: VirtualSpecType,
  allowHeader: boolean,
  rawProps: Record<string, unknown>,
  props: Record<string, IrValue>,
  ctx: PrimitiveLowerContext,
): Set<string> {
  const consumed = new Set<string>(["id", "virtualSpec", "items", "scrollOffset", "onScroll"]);
  if (allowHeader) {
    consumed.add("header");
  }

  const spec = validateVirtualSpec(ctx.tag, rawProps.virtualSpec);
  const rawId = rawProps.id !== undefined ? rawProps.id : spec.id;
  if (typeof rawId === "string" && rawId.trim().length === 0) {
    throw new StaticEvalError(`<${ctx.tag} id={...}> cannot be empty.`, {
      tag: ctx.tag,
      prop: "id",
    });
  }
  props.id = ctx.lowerValue("id", rawId);

  props.virtual_spec = {
    kind: "plugin_data",
    plugin: VIRTUAL_SPEC_PLUGIN,
    type: specType,
    data: spec,
  };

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

  if (allowHeader && rawProps.header !== undefined && rawProps.header !== null) {
    props.header = { kind: "node", node: ctx.lowerChildNode(rawProps.header) };
  }

  return consumed;
}

export interface VirtualHostPrimitiveProps<T = unknown> extends BaseStyleSugarProps {
  id: string;
  virtualSpec: VirtualSpecData;
  items: ListInput<T>;
  scrollOffset?: NumInput;
  onScroll?: EventHandler;
  children?: DrakiChild;
}

export interface VirtualTableHostPrimitiveProps<T = unknown> extends VirtualHostPrimitiveProps<T> {
  header?: RawHNode;
}

/** Compiler-plugin primitive lowering dynamic `<VirtualList>` into windowed runtime codegen. */
export const VirtualListPrimitive = definePrimitive<VirtualHostPrimitiveProps<any>>({
  tag: "VirtualList",
  allowedProps: VIRTUAL_LIST_ALLOWED_PROPS,
  lowerProps(rawProps, props, ctx) {
    return lowerVirtualHostProps("virtual_list", false, rawProps, props, ctx);
  },
});

/** Compiler-plugin primitive lowering dynamic `<VirtualGrid>` into windowed runtime codegen. */
export const VirtualGridPrimitive = definePrimitive<VirtualHostPrimitiveProps<any>>({
  tag: "VirtualGrid",
  allowedProps: VIRTUAL_LIST_ALLOWED_PROPS,
  lowerProps(rawProps, props, ctx) {
    return lowerVirtualHostProps("virtual_grid", false, rawProps, props, ctx);
  },
});

/** Compiler-plugin primitive lowering dynamic `<VirtualTable>` into windowed runtime codegen. */
export const VirtualTablePrimitive = definePrimitive<VirtualTableHostPrimitiveProps<any>>({
  tag: "VirtualTable",
  allowedProps: VIRTUAL_TABLE_ALLOWED_PROPS,
  lowerProps(rawProps, props, ctx) {
    return lowerVirtualHostProps("virtual_table", true, rawProps, props, ctx);
  },
});
