import {
  StaticEvalError,
  definePrimitive,
  type BaseStyleSugarProps,
  type BoolInput,
  type DrakiChild,
  type EventHandler,
  type IrValue,
  type ListInput,
  type PrimitiveLowerContext,
  type StrInput,
} from "@draki/core";
import { withDndBoxProps, type DndBoxStyleIrProp } from "./box_props.ts";
import {
  createFileDropFilter,
  type AutoScrollOptions,
  type DndCollisionName,
  type DndCollisionSpec,
  type DndModifierSpec,
  type DndSensorSpec,
  type DndSortingStrategy,
  type DndSortingStrategyName,
  type DragDataInput,
  type FileDropFilterInput,
  type ResolvedAutoScrollSpec,
  type ResolvedFileDropFilter,
} from "./config.ts";

export const DND_PLUGIN_NAME = "@draki/dnd";

const VALID_COLLISIONS = new Set<DndCollisionName>([
  "rect_intersection",
  "closest_center",
  "closest_corners",
  "pointer_within",
  "pointer_then_closest_corners",
]);

const VALID_MODIFIERS = new Set<DndModifierSpec["kind"]>([
  "restrict_to_vertical_axis",
  "restrict_to_horizontal_axis",
  "restrict_to_parent_element",
  "restrict_to_window_edges",
  "snap_center_to_cursor",
  "snap_to_grid",
]);

const VALID_STRATEGIES = new Set<DndSortingStrategyName>([
  "vertical_list",
  "horizontal_list",
  "rect_sorting",
  "grid_sorting",
]);

const VALID_DRAG_DATA_KEYS = new Set(["group", "container", "index", "attrs"]);
const MAX_DND_INDEX = 0xffff_ffff;

function validateSensor(raw: unknown): DndSensorSpec {
  if (!raw || typeof raw !== "object") {
    throw new StaticEvalError(
      `Invalid sensor entry in <DndContext sensors={...}>; use pointerSensor() or keyboardSensor().`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  const obj = raw as Record<string, unknown>;
  if (obj.type === "pointer") {
    const c = obj.constraint as Record<string, unknown> | undefined;
    if (c?.kind === "distance") {
      if (typeof c.distance !== "number" || !Number.isFinite(c.distance) || c.distance < 0) {
        throw new StaticEvalError(
          `Pointer sensor distance must be a non-negative finite number.`,
          { tag: "DndContext", prop: "sensors" },
        );
      }
      return { type: "pointer", constraint: { kind: "distance", distance: c.distance } };
    }
    if (c?.kind === "delay") {
      if (typeof c.delayMs !== "number" || !Number.isFinite(c.delayMs) || c.delayMs < 0) {
        throw new StaticEvalError(
          `Pointer sensor delayMs must be a non-negative finite number.`,
          { tag: "DndContext", prop: "sensors" },
        );
      }
      if (typeof c.tolerance !== "number" || !Number.isFinite(c.tolerance) || c.tolerance < 0) {
        throw new StaticEvalError(
          `Pointer sensor tolerance must be a non-negative finite number.`,
          { tag: "DndContext", prop: "sensors" },
        );
      }
      return {
        type: "pointer",
        constraint: {
          kind: "delay",
          delayMs: Math.round(c.delayMs),
          tolerance: c.tolerance,
        },
      };
    }
  }
  if (obj.type === "keyboard") {
    if (typeof obj.stepPx !== "number" || !Number.isFinite(obj.stepPx) || obj.stepPx <= 0) {
      throw new StaticEvalError(
        `Keyboard sensor stepPx must be a positive finite number.`,
        { tag: "DndContext", prop: "sensors" },
      );
    }
    return { type: "keyboard", stepPx: obj.stepPx };
  }
  throw new StaticEvalError(
    `Unsupported sensor in <DndContext sensors={...}>; use pointerSensor() or keyboardSensor().`,
    { tag: "DndContext", prop: "sensors" },
  );
}

function validateCollision(raw: unknown): DndCollisionName {
  if (typeof raw === "string" && VALID_COLLISIONS.has(raw as DndCollisionName)) {
    return raw as DndCollisionName;
  }
  if (raw && typeof raw === "object") {
    const kind = (raw as { kind?: unknown }).kind;
    if (typeof kind === "string" && VALID_COLLISIONS.has(kind as DndCollisionName)) {
      return kind as DndCollisionName;
    }
  }
  throw new StaticEvalError(
    `Invalid collisionDetection on <DndContext>. Use rectIntersection, closestCenter, closestCorners, pointerWithin, or pointerThenClosestCorners.`,
    { tag: "DndContext", prop: "collisionDetection" },
  );
}

function validateModifier(raw: unknown): DndModifierSpec {
  if (!raw || typeof raw !== "object") {
    throw new StaticEvalError(
      `Invalid modifier in <DndContext modifiers={...}>.`,
      { tag: "DndContext", prop: "modifiers" },
    );
  }
  const obj = raw as Record<string, unknown>;
  const kind = obj.kind;
  if (typeof kind !== "string" || !VALID_MODIFIERS.has(kind as DndModifierSpec["kind"])) {
    throw new StaticEvalError(
      `Unsupported modifier "${String(kind)}" in <DndContext modifiers={...}>.`,
      { tag: "DndContext", prop: "modifiers" },
    );
  }
  if (kind === "snap_to_grid") {
    if (typeof obj.gridSize !== "number" || !Number.isFinite(obj.gridSize) || obj.gridSize <= 0) {
      throw new StaticEvalError(
        `snap_to_grid modifier requires a positive finite gridSize.`,
        { tag: "DndContext", prop: "modifiers" },
      );
    }
    return { kind: "snap_to_grid", gridSize: obj.gridSize };
  }
  return { kind } as DndModifierSpec;
}

function validateAutoScroll(raw: unknown): ResolvedAutoScrollSpec {
  if (typeof raw === "boolean") {
    return { enabled: raw, thresholdPx: 40, maxSpeedPxPerSec: 480 };
  }
  if (raw && typeof raw === "object" && !Array.isArray(raw)) {
    const obj = raw as AutoScrollOptions;
    const enabled = obj.enabled ?? true;
    const thresholdPx = obj.thresholdPx ?? 40;
    const maxSpeedPxPerSec = obj.maxSpeedPxPerSec ?? 480;
    if (typeof enabled !== "boolean") {
      throw new StaticEvalError(`autoScroll.enabled must be a boolean.`, {
        tag: "DndContext",
        prop: "autoScroll",
      });
    }
    if (typeof thresholdPx !== "number" || !Number.isFinite(thresholdPx) || thresholdPx <= 0) {
      throw new StaticEvalError(`autoScroll.thresholdPx must be a positive finite number.`, {
        tag: "DndContext",
        prop: "autoScroll",
      });
    }
    if (
      typeof maxSpeedPxPerSec !== "number" ||
      !Number.isFinite(maxSpeedPxPerSec) ||
      maxSpeedPxPerSec <= 0
    ) {
      throw new StaticEvalError(
        `autoScroll.maxSpeedPxPerSec must be a positive finite number.`,
        { tag: "DndContext", prop: "autoScroll" },
      );
    }
    return { enabled, thresholdPx, maxSpeedPxPerSec };
  }
  throw new StaticEvalError(
    `<DndContext autoScroll={...}> expects a boolean or { enabled?, thresholdPx?, maxSpeedPxPerSec? }.`,
    { tag: "DndContext", prop: "autoScroll" },
  );
}

function validateDragData(tag: string, raw: unknown): DragDataInput {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new StaticEvalError(`<${tag} data={...}> expects a static object.`, {
      tag,
      prop: "data",
    });
  }
  const obj = raw as Record<string, unknown>;
  for (const key of Object.keys(obj)) {
    if (!VALID_DRAG_DATA_KEYS.has(key)) {
      throw new StaticEvalError(
        `<${tag} data.${key}> is not supported; allowed keys are group, container, index, and attrs.`,
        { tag, prop: "data" },
      );
    }
  }
  const out: DragDataInput = {};
  if (obj.group !== undefined) {
    if (typeof obj.group !== "string" || obj.group.trim().length === 0) {
      throw new StaticEvalError(`<${tag} data.group> must be a non-empty string.`, {
        tag,
        prop: "data",
      });
    }
    out.group = obj.group.trim();
  }
  if (obj.container !== undefined) {
    if (typeof obj.container !== "string" || obj.container.trim().length === 0) {
      throw new StaticEvalError(`<${tag} data.container> must be a non-empty string.`, {
        tag,
        prop: "data",
      });
    }
    out.container = obj.container.trim();
  }
  if (obj.index !== undefined) {
    if (
      typeof obj.index !== "number" ||
      !Number.isSafeInteger(obj.index) ||
      obj.index < 0 ||
      obj.index > MAX_DND_INDEX
    ) {
      throw new StaticEvalError(
        `<${tag} data.index> must be a non-negative 32-bit safe integer.`,
        { tag, prop: "data" },
      );
    }
    out.index = obj.index;
  }
  if (obj.attrs !== undefined) {
    if (!obj.attrs || typeof obj.attrs !== "object" || Array.isArray(obj.attrs)) {
      throw new StaticEvalError(`<${tag} data.attrs> must be a Record<string, string>.`, {
        tag,
        prop: "data",
      });
    }
    const cleanAttrs: Record<string, string> = {};
    for (const [k, v] of Object.entries(obj.attrs as Record<string, unknown>)) {
      const cleanKey = k.trim();
      if (cleanKey.length === 0) {
        throw new StaticEvalError(`<${tag} data.attrs> keys must not be empty.`, {
          tag,
          prop: "data",
        });
      }
      if (typeof v !== "string") {
        throw new StaticEvalError(`<${tag} data.attrs["${k}"]> must be a string.`, {
          tag,
          prop: "data",
        });
      }
      cleanAttrs[cleanKey] = v;
    }
    if (Object.keys(cleanAttrs).length > 0) {
      out.attrs = cleanAttrs;
    }
  }
  return out;
}

function lowerRequiredId(
  rawProps: Record<string, unknown>,
  props: Record<string, IrValue>,
  ctx: PrimitiveLowerContext,
): void {
  const rawId = rawProps.id;
  if (rawId === undefined) {
    throw new StaticEvalError(`<${ctx.tag}> requires an "id" prop.`, {
      tag: ctx.tag,
      prop: "id",
    });
  }
  if (typeof rawId === "string" && rawId.trim().length === 0) {
    throw new StaticEvalError(`<${ctx.tag} id={...}> cannot be an empty string.`, {
      tag: ctx.tag,
      prop: "id",
    });
  }
  props.id = ctx.lowerValue("id", rawId);
}

function lowerDraggableSharedProps(
  rawProps: Record<string, unknown>,
  props: Record<string, IrValue>,
  ctx: PrimitiveLowerContext,
): Set<string> {
  const consumed = new Set<string>(["id", "disabled", "handleOnly", "draggingOpacity", "data"]);
  lowerRequiredId(rawProps, props, ctx);
  if (rawProps.disabled !== undefined) {
    props.disabled = ctx.lowerBool("disabled", rawProps.disabled);
  }
  if (rawProps.handleOnly !== undefined) {
    props.handle_only = ctx.lowerBool("handleOnly", rawProps.handleOnly);
  }
  if (rawProps.draggingOpacity !== undefined) {
    const op = rawProps.draggingOpacity;
    if (typeof op !== "number" || !Number.isFinite(op) || op < 0 || op > 1) {
      throw new StaticEvalError(
        `<${ctx.tag} draggingOpacity={...}> must be a number in [0, 1].`,
        { tag: ctx.tag, prop: "draggingOpacity" },
      );
    }
    props.dragging_opacity = { kind: "number", value: op };
  }
  if (rawProps.data !== undefined) {
    props.dnd_data = {
      kind: "plugin_data",
      plugin: DND_PLUGIN_NAME,
      type: "drag_data",
      data: validateDragData(ctx.tag, rawProps.data),
    };
  }
  return consumed;
}

export interface DndContextProps extends BaseStyleSugarProps<DndBoxStyleIrProp> {
  /** Optional unique arena identifier (defaults to `"default"`). */
  id?: StrInput;
  /** Activation sensors (defaults to `[pointerSensor(), keyboardSensor()]`). */
  sensors?: readonly DndSensorSpec[];
  /** Collision detection algorithm (defaults to `rectIntersection`). */
  collisionDetection?: DndCollisionSpec | DndCollisionName;
  /** Ordered coordinate-transform modifiers applied on every drag frame. */
  modifiers?: readonly DndModifierSpec[];
  /** Edge-proximity auto-scroll configuration. */
  autoScroll?: boolean | AutoScrollOptions;
  onDragStart?: EventHandler;
  onDragMove?: EventHandler;
  onDragOver?: EventHandler;
  onDragEnd?: EventHandler;
  onDragCancel?: EventHandler;
  children?: DrakiChild;
}

/** Headless drag-and-drop arena primitive coordinating sensors, collisions, modifiers, and lifecycle events. */
export const DndContext = definePrimitive<DndContextProps>({
  tag: "DndContext",
  semanticProps: new Set(["bg", "padding", "radius"]),
  allowedProps: withDndBoxProps([
    "id",
    "dnd_config",
    "on_drag_start",
    "on_drag_move",
    "on_drag_over",
    "on_drag_end",
    "on_drag_cancel",
  ]),
  lowerProps(rawProps, props, ctx) {
    const consumed = new Set<string>([
      "id",
      "sensors",
      "collisionDetection",
      "modifiers",
      "autoScroll",
      "onDragStart",
      "onDragMove",
      "onDragOver",
      "onDragEnd",
      "onDragCancel",
    ]);

    if (rawProps.id !== undefined) {
      if (typeof rawProps.id === "string" && rawProps.id.trim().length === 0) {
        throw new StaticEvalError(`<DndContext id={...}> cannot be empty.`, {
          tag: "DndContext",
          prop: "id",
        });
      }
      props.id = ctx.lowerValue("id", rawProps.id);
    }

    let sensors: DndSensorSpec[] | undefined;
    if (rawProps.sensors !== undefined) {
      if (!Array.isArray(rawProps.sensors) || rawProps.sensors.length === 0) {
        throw new StaticEvalError(
          `<DndContext sensors={...}> expects a non-empty array of sensors.`,
          { tag: "DndContext", prop: "sensors" },
        );
      }
      sensors = rawProps.sensors.map(validateSensor);
    }

    const collision =
      rawProps.collisionDetection !== undefined
        ? validateCollision(rawProps.collisionDetection)
        : "rect_intersection";

    let modifiers: DndModifierSpec[] = [];
    if (rawProps.modifiers !== undefined) {
      if (!Array.isArray(rawProps.modifiers)) {
        throw new StaticEvalError(`<DndContext modifiers={...}> expects an array of modifiers.`, {
          tag: "DndContext",
          prop: "modifiers",
        });
      }
      modifiers = rawProps.modifiers.map(validateModifier);
    }

    const autoScroll =
      rawProps.autoScroll !== undefined ? validateAutoScroll(rawProps.autoScroll) : undefined;

    props.dnd_config = {
      kind: "plugin_data",
      plugin: DND_PLUGIN_NAME,
      type: "dnd_context_config",
      data: {
        ...(sensors ? { sensors } : {}),
        collision,
        modifiers,
        ...(autoScroll ? { autoScroll } : {}),
      },
    };

    const eventMap: Array<[string, string]> = [
      ["onDragStart", "on_drag_start"],
      ["onDragMove", "on_drag_move"],
      ["onDragOver", "on_drag_over"],
      ["onDragEnd", "on_drag_end"],
      ["onDragCancel", "on_drag_cancel"],
    ];
    for (const [rawKey, irKey] of eventMap) {
      if (rawProps[rawKey] !== undefined) {
        props[irKey] = ctx.lowerEventHandler(rawKey, rawProps[rawKey]);
      }
    }

    return consumed;
  },
});

export interface DraggableProps extends BaseStyleSugarProps<DndBoxStyleIrProp> {
  /** Unique draggable identifier (static string, state binding, loop item, or expression). */
  id: StrInput;
  disabled?: BoolInput;
  /** When true, only nested `<DragHandle>` regions initiate dragging. */
  handleOnly?: BoolInput;
  /** Placeholder opacity in `[0, 1]` while a `<DragOverlay>` is active (default: `0.35`). */
  draggingOpacity?: number;
  /** Optional static metadata (`group`, `container`, `index`, `attrs`). */
  data?: DragDataInput;
  children?: DrakiChild;
}

/** Headless draggable primitive turning any child subtree into a drag source. */
export const Draggable = definePrimitive<DraggableProps>({
  tag: "Draggable",
  semanticProps: new Set(["bg", "padding", "radius"]),
  allowedProps: withDndBoxProps(["id", "disabled", "handle_only", "dragging_opacity", "dnd_data"]),
  lowerProps: lowerDraggableSharedProps,
});

export interface DragHandleProps extends BaseStyleSugarProps<DndBoxStyleIrProp> {
  disabled?: BoolInput;
  children?: DrakiChild;
}

/** Headless activator primitive designating a drag handle region inside `<Draggable>` or `<SortableItem>`. */
export const DragHandle = definePrimitive<DragHandleProps>({
  tag: "DragHandle",
  semanticProps: new Set(["bg", "padding", "radius"]),
  allowedProps: withDndBoxProps(["disabled"]),
  lowerProps(rawProps, props, ctx) {
    const consumed = new Set<string>(["disabled"]);
    if (rawProps.disabled !== undefined) {
      props.disabled = ctx.lowerBool("disabled", rawProps.disabled);
    }
    return consumed;
  },
});

export interface DroppableProps extends BaseStyleSugarProps<DndBoxStyleIrProp> {
  /** Unique droppable target identifier. */
  id: StrInput;
  disabled?: BoolInput;
  /** Optional whitelist of draggable `data.group` values accepted by this target. */
  accepts?: ListInput<string>;
  /** Optional declarative file-drop filter (`true` or `{ extensions, mimeTypes, maxFiles, maxSizeBytes }`). */
  fileDrop?: boolean | FileDropFilterInput | ResolvedFileDropFilter;
  /** Optional static metadata attached to this drop zone. */
  data?: DragDataInput;
  /** Optional convenience handler invoked only when an item drops onto this specific target. */
  onDrop?: EventHandler;
  children?: DrakiChild;
}

function encodeFileDropAttrs(filter: ResolvedFileDropFilter): Record<string, string> {
  const attrs: Record<string, string> = {
    "dnd.file_drop": "true",
  };
  if (filter.extensions.length > 0) {
    attrs["dnd.file_extensions"] = filter.extensions.join(",");
  }
  if (filter.mimeTypes.length > 0) {
    attrs["dnd.file_mimes"] = filter.mimeTypes.join(",");
  }
  if (filter.maxFiles !== undefined) {
    attrs["dnd.max_files"] = String(filter.maxFiles);
  }
  if (filter.maxSizeBytes !== undefined) {
    attrs["dnd.max_size_bytes"] = String(filter.maxSizeBytes);
  }
  return attrs;
}

/** Headless droppable primitive turning any child subtree into a collision & drop target. */
export const Droppable = definePrimitive<DroppableProps>({
  tag: "Droppable",
  semanticProps: new Set(["bg", "padding", "radius"]),
  allowedProps: withDndBoxProps(["id", "disabled", "accepts", "dnd_data", "on_drop"]),
  lowerProps(rawProps, props, ctx) {
    const consumed = new Set<string>(["id", "disabled", "accepts", "fileDrop", "data", "onDrop"]);
    lowerRequiredId(rawProps, props, ctx);
    if (rawProps.disabled !== undefined) {
      props.disabled = ctx.lowerBool("disabled", rawProps.disabled);
    }

    let resolvedFileFilter: ResolvedFileDropFilter | undefined;
    if (rawProps.fileDrop !== undefined) {
      if (typeof rawProps.fileDrop === "boolean") {
        if (rawProps.fileDrop) {
          resolvedFileFilter = createFileDropFilter({});
        }
      } else {
        resolvedFileFilter = createFileDropFilter(rawProps.fileDrop as FileDropFilterInput);
      }
    }

    if (rawProps.accepts !== undefined) {
      const lowered = ctx.lowerValue("accepts", rawProps.accepts);
      if (
        lowered.kind !== "string_list" &&
        lowered.kind !== "state" &&
        lowered.kind !== "loop_item" &&
        lowered.kind !== "expr"
      ) {
        throw new StaticEvalError(
          `<Droppable accepts={...}> expects a string[] literal or symbolic string list.`,
          { tag: "Droppable", prop: "accepts" },
        );
      }
      if (lowered.kind === "string_list") {
        const cleaned: string[] = [];
        const seen = new Set<string>();
        for (const entry of lowered.values) {
          const trimmed = entry.trim();
          if (trimmed.length === 0) {
            throw new StaticEvalError(
              `<Droppable accepts={...}> entries must be non-empty group strings.`,
              { tag: "Droppable", prop: "accepts" },
            );
          }
          if (!seen.has(trimmed)) {
            seen.add(trimmed);
            cleaned.push(trimmed);
          }
        }
        props.accepts = { kind: "string_list", values: cleaned };
      } else {
        props.accepts = lowered;
      }
    } else if (resolvedFileFilter) {
      props.accepts = { kind: "string_list", values: ["file"] };
    }

    const baseData = rawProps.data !== undefined ? validateDragData("Droppable", rawProps.data) : undefined;
    if (baseData || resolvedFileFilter) {
      const mergedAttrs: Record<string, string> = {
        ...(resolvedFileFilter ? encodeFileDropAttrs(resolvedFileFilter) : {}),
        ...(baseData?.attrs ?? {}),
      };
      const mergedData: DragDataInput = {
        ...(baseData ?? {}),
        ...(Object.keys(mergedAttrs).length > 0 ? { attrs: mergedAttrs } : {}),
      };
      props.dnd_data = {
        kind: "plugin_data",
        plugin: DND_PLUGIN_NAME,
        type: "drag_data",
        data: mergedData,
      };
    }

    if (rawProps.onDrop !== undefined) {
      props.on_drop = ctx.lowerEventHandler("onDrop", rawProps.onDrop);
    }
    return consumed;
  },
});

export interface SortableContextProps extends BaseStyleSugarProps<DndBoxStyleIrProp> {
  /** Optional sortable container id (defaults to `"sortable"`). */
  id?: StrInput;
  /** Ordered list of item ids participating in this sortable container. */
  items: ListInput<string>;
  /** Displacement strategy (defaults to `verticalListSortingStrategy`). */
  strategy?: DndSortingStrategy | DndSortingStrategyName;
  children?: DrakiChild;
}

/** Headless sortable coordinator registering item order & displacement strategy inside `<DndContext>`. */
export const SortableContext = definePrimitive<SortableContextProps>({
  tag: "SortableContext",
  semanticProps: new Set(["bg", "padding", "radius"]),
  allowedProps: withDndBoxProps(["id", "items", "dnd_strategy"]),
  lowerProps(rawProps, props, ctx) {
    const consumed = new Set<string>(["id", "items", "strategy"]);
    if (rawProps.id !== undefined) {
      if (typeof rawProps.id === "string" && rawProps.id.trim().length === 0) {
        throw new StaticEvalError(`<SortableContext id={...}> cannot be empty.`, {
          tag: "SortableContext",
          prop: "id",
        });
      }
      props.id = ctx.lowerValue("id", rawProps.id);
    }
    if (rawProps.items === undefined) {
      throw new StaticEvalError(`<SortableContext> requires an "items" prop.`, {
        tag: "SortableContext",
        prop: "items",
      });
    }
    const loweredItems = ctx.lowerValue("items", rawProps.items);
    if (
      loweredItems.kind !== "string_list" &&
      loweredItems.kind !== "state" &&
      loweredItems.kind !== "loop_item" &&
      loweredItems.kind !== "expr"
    ) {
      throw new StaticEvalError(
        `<SortableContext items={...}> expects a string[] literal, useUiState([]), or ListExpr<string>.`,
        { tag: "SortableContext", prop: "items" },
      );
    }
    if (loweredItems.kind === "string_list") {
      if (loweredItems.values.length === 0) {
        throw new StaticEvalError(
          `<SortableContext items={[]}> cannot be an empty static array.`,
          { tag: "SortableContext", prop: "items" },
        );
      }
      const seen = new Set<string>();
      for (const itemId of loweredItems.values) {
        if (itemId.trim().length === 0) {
          throw new StaticEvalError(
            `<SortableContext items={...}> cannot contain empty item ids.`,
            { tag: "SortableContext", prop: "items" },
          );
        }
        if (seen.has(itemId)) {
          throw new StaticEvalError(
            `<SortableContext items={...}> contains duplicate static item id "${itemId}".`,
            { tag: "SortableContext", prop: "items" },
          );
        }
        seen.add(itemId);
      }
    }
    props.items = loweredItems;

    let strategy: DndSortingStrategyName = "vertical_list";
    if (rawProps.strategy !== undefined) {
      const rawStrat = rawProps.strategy;
      const resolved =
        typeof rawStrat === "string"
          ? rawStrat
          : rawStrat && typeof rawStrat === "object"
            ? (rawStrat as { kind?: unknown }).kind
            : undefined;
      if (typeof resolved !== "string" || !VALID_STRATEGIES.has(resolved as DndSortingStrategyName)) {
        throw new StaticEvalError(
          `Invalid strategy on <SortableContext>. Use verticalListSortingStrategy, horizontalListSortingStrategy, rectSortingStrategy, or gridSortingStrategy.`,
          { tag: "SortableContext", prop: "strategy" },
        );
      }
      strategy = resolved as DndSortingStrategyName;
    }
    props.dnd_strategy = {
      kind: "plugin_data",
      plugin: DND_PLUGIN_NAME,
      type: "sorting_strategy",
      data: strategy,
    };

    return consumed;
  },
});

export interface SortableItemProps extends DraggableProps {}

/** Headless sortable item primitive combining `<Draggable>` + `<Droppable>` with live displacement. */
export const SortableItem = definePrimitive<SortableItemProps>({
  tag: "SortableItem",
  semanticProps: new Set(["bg", "padding", "radius"]),
  allowedProps: withDndBoxProps(["id", "disabled", "handle_only", "dragging_opacity", "dnd_data"]),
  lowerProps: lowerDraggableSharedProps,
});

export interface DragOverlayProps extends BaseStyleSugarProps<DndBoxStyleIrProp> {
  children?: DrakiChild;
}

/** Floating portal overlay rendering a dragged preview above sibling & scrollable containers. */
export const DragOverlay = definePrimitive<DragOverlayProps>({
  tag: "DragOverlay",
  semanticProps: new Set(["bg", "padding", "radius"]),
  allowedProps: withDndBoxProps([]),
});
