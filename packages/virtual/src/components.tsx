/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Container,
  For,
  Row,
  ScrollArea,
  StaticEvalError,
  Text,
  useId,
  useUiState,
  type ColumnProps,
  type ContainerProps,
  type DrakiChild,
  type DrakiElement,
  type EventHandler,
  type ListInput,
  type NumInput,
  type RowProps,
  type ScrollAreaProps,
} from "@draki/core";
import type { UseVirtualizerHandle } from "./hook.ts";
import {
  DRAKI_BINDING_SYMBOL,
  VirtualGridPrimitive,
  VirtualListPrimitive,
  VirtualTablePrimitive,
  isDrakiBinding,
  normalizeStaticMeasuredSizes,
  type VirtualHostPrimitiveProps,
} from "./primitives.ts";
import {
  createVirtualizer,
  defaultRangeExtractor,
  stickyRangeExtractor,
  type ScrollAlignment,
  type VirtualItem,
} from "./virtualizer.ts";

const DRAKI_HNODE_SYMBOL = Symbol.for("draki.hnode");
const DRAKI_FRAGMENT_SYMBOL = Symbol.for("draki.fragment");
const VALID_VIRTUAL_ID = /^[a-zA-Z0-9_-]+$/;
const VALID_SCROLL_ALIGNMENTS = new Set<ScrollAlignment>(["auto", "start", "center", "end"]);

function sanitizeVirtualId(id: string): string {
  return id.replace(/-/g, "_h_");
}

function assertOptionalBool(tag: string, prop: string, value: unknown): void {
  if (value !== undefined && typeof value !== "boolean") {
    throw new StaticEvalError(`<${tag} ${prop}={...}> requires a boolean.`, {
      tag,
      prop,
    });
  }
}

function assertOptionalEventHandler(tag: string, prop: string, value: unknown): void {
  if (value !== undefined && !isDrakiBinding(value)) {
    throw new StaticEvalError(
      `<${tag} ${prop}={...}> must be a declarative Draki action or event handler.`,
      { tag, prop },
    );
  }
}

function assertOptionalScrollToIndex(tag: string, value: unknown): void {
  if (value === undefined) return;
  if (typeof value === "number") {
    if (!Number.isInteger(value) || !Number.isFinite(value)) {
      throw new StaticEvalError(
        `<${tag} scrollToIndex={...}> requires a finite integer index or symbolic numeric binding.`,
        { tag, prop: "scrollToIndex" },
      );
    }
    return;
  }
  if (!isDrakiBinding(value)) {
    throw new StaticEvalError(
      `<${tag} scrollToIndex={...}> requires a finite integer index or symbolic numeric binding.`,
      { tag, prop: "scrollToIndex" },
    );
  }
}

function assertOptionalScrollAlignment(
  tag: string,
  value: ScrollAlignment | undefined,
): void {
  if (value !== undefined && !VALID_SCROLL_ALIGNMENTS.has(value)) {
    throw new StaticEvalError(
      `<${tag} scrollToAlign={...}> must be "auto" | "start" | "center" | "end".`,
      { tag, prop: "scrollToAlign" },
    );
  }
}

function resolveStaticMeasuredSizesForArray(
  tag: string,
  raw: unknown,
): Record<string, number> | undefined {
  if (raw === undefined) return undefined;
  if (isDrakiBinding(raw)) {
    throw new StaticEvalError(
      `<${tag} measuredSizes={...}> cannot bind dynamic Rust state when "items" is a static array.`,
      { tag, prop: "measuredSizes" },
    );
  }
  return normalizeStaticMeasuredSizes(tag, raw, "measuredSizes");
}

function resolveAutoVirtualId(hint: string, fallback: string): string {
  try {
    return useId(hint);
  } catch (err) {
    if (err instanceof StaticEvalError && err.message.includes("compile-time component evaluation")) {
      return fallback;
    }
    throw err;
  }
}

function assertValidVirtualId(tag: string, rawId: string): string {
  const trimmed = rawId.trim();
  if (!trimmed || !VALID_VIRTUAL_ID.test(trimmed)) {
    throw new StaticEvalError(
      `<${tag}> requires a non-empty alphanumeric/hyphen/underscore "id".`,
      { tag, prop: "id" },
    );
  }
  return trimmed;
}

type RenderItemFn<T> = (
  item: T,
  index: number,
  meta?: VirtualItem,
) => DrakiElement;

function isRenderableNode(value: unknown): boolean {
  if (typeof value !== "object" || value === null) return false;
  const record = value as Record<symbol, unknown> & { $$typeof?: unknown };
  if (record[DRAKI_BINDING_SYMBOL] !== undefined) return false;
  return (
    record[DRAKI_HNODE_SYMBOL] === true ||
    record[DRAKI_FRAGMENT_SYMBOL] === true ||
    typeof record.$$typeof === "symbol"
  );
}

function normalizeCellChild(value: DrakiChild): DrakiChild {
  if (value === null || value === undefined || typeof value === "boolean") {
    return value;
  }
  if (isRenderableNode(value)) {
    return value;
  }
  return <Text>{value}</Text>;
}

function assertNonNegativeFinite(tag: string, prop: string, value: number): void {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
    throw new StaticEvalError(
      `<${tag} ${prop}={...}> requires a non-negative finite number.`,
      { tag, prop },
    );
  }
}

function assertNonNegativeInt(tag: string, prop: string, value: number): void {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
    throw new StaticEvalError(
      `<${tag} ${prop}={...}> requires a non-negative integer.`,
      { tag, prop },
    );
  }
}

function resolvePaddingStyle(
  horizontal: boolean,
  paddingStart: number,
  paddingEnd: number,
): NonNullable<ContainerProps["style"]> {
  const style: NonNullable<ContainerProps["style"]> = horizontal
    ? { height: "100%" }
    : { width: "100%" };
  if (paddingStart > 0) {
    if (horizontal) style.paddingLeft = paddingStart;
    else style.paddingTop = paddingStart;
  }
  if (paddingEnd > 0) {
    if (horizontal) style.paddingRight = paddingEnd;
    else style.paddingBottom = paddingEnd;
  }
  return style;
}

function resolveStaticViewport(
  viewportSize: number | undefined,
  horizontal: boolean,
  width: number | string | undefined,
  height: number | string | undefined,
): number {
  if (viewportSize !== undefined && viewportSize > 0) return viewportSize;
  const axisDim = horizontal ? width : height;
  if (typeof axisDim === "number" && Number.isFinite(axisDim) && axisDim > 0) {
    return axisDim;
  }
  return 0;
}

export interface VirtualListProps<T> {
  id?: string;
  virtualizer?: UseVirtualizerHandle;
  items: ListInput<T> | readonly T[];
  estimateSize?: number | ((index: number) => number);
  overscan?: number;
  horizontal?: boolean;
  gap?: number;
  paddingStart?: number;
  paddingEnd?: number;
  scrollMargin?: number;
  viewportSize?: number;
  initialOffset?: number;
  scrollToIndex?: NumInput;
  scrollToAlign?: ScrollAlignment;
  onEndReached?: EventHandler;
  endReachedThreshold?: number;
  empty?: DrakiElement;
  header?: DrakiElement;
  footer?: DrakiElement;
  stickyIndices?: readonly number[];
  measuredSizes?: Readonly<Record<number, number>> | unknown;
  throttleScroll?: boolean;
  /** Auto-measure rendered variable-height items at runtime. */
  measureItems?: boolean;
  /** Optional callback receiving `(index, size)` or `VirtualItemMeasurement` when an item's measured size changes. */
  onMeasureItem?: EventHandler;
  width?: number | string;
  height?: number | string;
  class?: string;
  className?: string;
  style?: ScrollAreaProps["style"];
  renderItem?: RenderItemFn<T>;
  children?: RenderItemFn<T>;
}

export function VirtualList<T>(props: VirtualListProps<T>): DrakiElement {
  const cfg = props.virtualizer?.config;
  const id = assertValidVirtualId(
    "VirtualList",
    props.id ?? cfg?.id ?? resolveAutoVirtualId("virtual_list", "virtual-list"),
  );

  const renderFn = props.renderItem ?? props.children;
  if (typeof renderFn !== "function") {
    throw new StaticEvalError(
      `<VirtualList> requires a renderItem prop or render function child: (item, index) => ...`,
      { tag: "VirtualList" },
    );
  }

  const horizontal = props.horizontal ?? cfg?.horizontal ?? false;
  const overscan = props.overscan ?? cfg?.overscan ?? 1;
  const gap = props.gap ?? cfg?.gap ?? 0;
  const paddingStart = props.paddingStart ?? cfg?.paddingStart ?? 0;
  const paddingEnd = props.paddingEnd ?? cfg?.paddingEnd ?? 0;
  const scrollMargin = props.scrollMargin ?? cfg?.scrollMargin ?? 0;
  const initialOffset = props.initialOffset ?? cfg?.initialOffset ?? 0;
  const stickyIndices = props.stickyIndices ?? cfg?.stickyIndices ?? [];
  const measuredSizes =
    props.measuredSizes !== undefined ? props.measuredSizes : cfg?.measuredSizes;
  const throttleScroll =
    props.throttleScroll !== undefined ? props.throttleScroll : cfg?.throttleScroll;
  const measureItems =
    props.measureItems !== undefined ? props.measureItems : cfg?.measureItems;
  const onMeasureItem =
    props.onMeasureItem !== undefined ? props.onMeasureItem : cfg?.onMeasureItem;
  const onEndReached =
    props.onEndReached !== undefined ? props.onEndReached : cfg?.onEndReached;
  const endReachedThreshold =
    props.endReachedThreshold !== undefined
      ? props.endReachedThreshold
      : cfg?.endReachedThreshold;

  const nominalSize =
    typeof props.estimateSize === "number" ? props.estimateSize : (cfg?.estimateSize ?? 40);
  const estimateFn: (index: number) => number =
    typeof props.estimateSize === "function" ? props.estimateSize : () => nominalSize;

  assertNonNegativeFinite("VirtualList", "estimateSize", nominalSize);
  assertNonNegativeInt("VirtualList", "overscan", overscan);
  assertNonNegativeFinite("VirtualList", "gap", gap);
  assertNonNegativeFinite("VirtualList", "paddingStart", paddingStart);
  assertNonNegativeFinite("VirtualList", "paddingEnd", paddingEnd);
  assertNonNegativeFinite("VirtualList", "scrollMargin", scrollMargin);
  assertNonNegativeFinite("VirtualList", "initialOffset", initialOffset);
  assertOptionalBool("VirtualList", "throttleScroll", throttleScroll);
  assertOptionalBool("VirtualList", "measureItems", measureItems);
  assertOptionalEventHandler("VirtualList", "onMeasureItem", onMeasureItem);
  assertOptionalEventHandler("VirtualList", "onEndReached", onEndReached);
  assertOptionalScrollToIndex("VirtualList", props.scrollToIndex);
  assertOptionalScrollAlignment("VirtualList", props.scrollToAlign);
  if (endReachedThreshold !== undefined) {
    assertNonNegativeInt("VirtualList", "endReachedThreshold", endReachedThreshold);
  }
  if (props.viewportSize !== undefined) {
    assertNonNegativeFinite("VirtualList", "viewportSize", props.viewportSize);
  }
  for (const idx of stickyIndices) {
    assertNonNegativeInt("VirtualList", "stickyIndices", idx);
  }

  const width = props.width ?? "100%";
  const height = props.height ?? "100%";
  const scrollStyle: NonNullable<ScrollAreaProps["style"]> = { width, height, ...props.style };
  const effectiveViewport = resolveStaticViewport(
    props.viewportSize ?? cfg?.viewportSize,
    horizontal,
    width,
    height,
  );

  if (!Array.isArray(props.items)) {
    const [scrollOffset, onScroll] = props.virtualizer
      ? [props.virtualizer.scrollOffset, props.virtualizer.scrollOffsetSetter]
      : useUiState(initialOffset);

    const responsiveViewport =
      effectiveViewport === 0
        ? useUiState(0.0, `__virtual_${sanitizeVirtualId(id)}_viewport_size`)
        : undefined;

    return (
      <VirtualListPrimitive
        id={id}
        virtualSpec={{
          id,
          estimateSize: nominalSize,
          overscan,
          horizontal,
          gap,
          paddingStart,
          paddingEnd,
          lanes: 1,
          viewportSize: effectiveViewport,
          stickyIndices: [...stickyIndices],
          ...(throttleScroll !== undefined ? { throttleScroll } : {}),
          ...(measureItems !== undefined ? { measureItems } : {}),
          ...(props.scrollToAlign !== undefined ? { scrollToAlign: props.scrollToAlign } : {}),
          ...(endReachedThreshold !== undefined ? { endReachedThreshold } : {}),
        }}
        items={props.items as ListInput<T>}
        scrollOffset={scrollOffset}
        onScroll={onScroll}
        {...(props.scrollToIndex !== undefined ? { scrollToIndex: props.scrollToIndex } : {})}
        {...(onEndReached !== undefined ? { onEndReached } : {})}
        {...(responsiveViewport
          ? {
              viewport_size: responsiveViewport[0],
              on_viewport_resize: responsiveViewport[1],
            }
          : {})}
        {...(measuredSizes !== undefined ? { measuredSizes } : {})}
        {...(onMeasureItem !== undefined ? { onMeasureItem } : {})}
        {...(props.header !== undefined ? { header: props.header } : {})}
        {...(props.footer !== undefined ? { footer: props.footer } : {})}
        {...(props.empty !== undefined ? { empty: props.empty } : {})}
        class={props.class}
        className={props.className}
        style={scrollStyle}
        data-virtual-id={id}
        data-virtual-kind="list"
        data-virtual-orientation={horizontal ? "horizontal" : "vertical"}
        data-virtual-estimate-size={nominalSize}
        data-virtual-overscan={overscan}
        data-virtual-gap={gap}
        data-virtual-padding-start={paddingStart}
        data-virtual-padding-end={paddingEnd}
        data-virtual-scroll-margin={scrollMargin}
        data-virtual-offset={scrollOffset}
      >
        <For each={props.items as ListInput<T>}>
          {(item, index) => (
            <Container
              style={horizontal ? { width: nominalSize } : { width: "100%" }}
              data-virtual-item={id}
            >
              {renderFn(item, index)}
            </Container>
          )}
        </For>
      </VirtualListPrimitive>
    );
  }

  const viewportStyle = resolvePaddingStyle(horizontal, paddingStart, paddingEnd);
  const trackStyle: NonNullable<RowProps["style"]> & NonNullable<ColumnProps["style"]> = {
    ...(horizontal ? { height: "100%" } : { width: "100%" }),
    ...(gap > 0 ? { gap } : {}),
  };

  const staticMeasured = resolveStaticMeasuredSizesForArray("VirtualList", measuredSizes);
  const effectiveEstimate = staticMeasured
    ? (index: number) => staticMeasured[String(index)] ?? estimateFn(index)
    : estimateFn;

  const arr = props.items as readonly T[];
  const staticCount = arr.length;
  const engine = createVirtualizer({
    count: arr.length,
    estimateSize: effectiveEstimate,
    overscan,
    horizontal,
    gap,
    paddingStart,
    paddingEnd,
    scrollMargin,
    initialOffset,
    enabled: cfg?.enabled ?? true,
    viewportSize: effectiveViewport > 0 ? effectiveViewport : Number.MAX_SAFE_INTEGER / 4,
    rangeExtractor:
      stickyIndices.length > 0 ? stickyRangeExtractor(stickyIndices) : defaultRangeExtractor,
  });
  if (typeof props.scrollToIndex === "number" && props.scrollToIndex >= 0 && arr.length > 0) {
    engine.scrollToIndex(Math.min(props.scrollToIndex, arr.length - 1), {
      align: props.scrollToAlign ?? "auto",
    });
  }
  const staticTotalSize = engine.getTotalSize();

  const visibleItems: VirtualItem[] = engine.getVirtualItems();

  const itemsContent: DrakiChild =
    arr.length === 0 && props.empty !== undefined
      ? props.empty
      : visibleItems.map((vi) => (
          <Container
            style={horizontal ? { width: vi.size } : { width: "100%" }}
            data-virtual-item={id}
            data-virtual-index={vi.index}
            data-virtual-start={vi.start}
            data-virtual-size={vi.size}
            data-virtual-lane={vi.lane}
          >
            {renderFn(arr[vi.index]!, vi.index, vi)}
          </Container>
        ));

  return (
    <ScrollArea
      id={id}
      class={props.class}
      className={props.className}
      style={scrollStyle}
      data-virtual-id={id}
      data-virtual-kind="list"
      data-virtual-orientation={horizontal ? "horizontal" : "vertical"}
      data-virtual-estimate-size={nominalSize}
      data-virtual-overscan={overscan}
      data-virtual-gap={gap}
      data-virtual-padding-start={paddingStart}
      data-virtual-padding-end={paddingEnd}
      data-virtual-scroll-margin={scrollMargin}
      data-virtual-total-size={staticTotalSize}
      data-virtual-count={staticCount}
      data-virtual-offset={props.virtualizer?.scrollOffset}
    >
      <Container style={viewportStyle} data-virtual-viewport={id}>
        {horizontal ? (
          <Row style={trackStyle} data-virtual-track={id}>
            {props.header}
            {itemsContent}
            {props.footer}
          </Row>
        ) : (
          <Column style={trackStyle} data-virtual-track={id}>
            {props.header}
            {itemsContent}
            {props.footer}
          </Column>
        )}
      </Container>
    </ScrollArea>
  );
}

export interface VirtualGridProps<T> {
  id?: string;
  virtualizer?: UseVirtualizerHandle;
  items: ListInput<T> | readonly T[];
  lanes?: number;
  columns?: number;
  estimateSize?: number | ((index: number) => number);
  overscan?: number;
  gap?: number;
  columnGap?: number;
  paddingStart?: number;
  paddingEnd?: number;
  scrollMargin?: number;
  viewportSize?: number;
  initialOffset?: number;
  scrollToIndex?: NumInput;
  scrollToAlign?: ScrollAlignment;
  onEndReached?: EventHandler;
  endReachedThreshold?: number;
  empty?: DrakiElement;
  measuredSizes?: Readonly<Record<number, number>> | unknown;
  throttleScroll?: boolean;
  /** Auto-measure rendered variable-height items at runtime. */
  measureItems?: boolean;
  /** Optional callback receiving `(index, size)` or `VirtualItemMeasurement` when an item's measured size changes. */
  onMeasureItem?: EventHandler;
  width?: number | string;
  height?: number | string;
  class?: string;
  className?: string;
  style?: ScrollAreaProps["style"];
  renderItem?: RenderItemFn<T>;
  children?: RenderItemFn<T>;
}

export function VirtualGrid<T>(props: VirtualGridProps<T>): DrakiElement {
  const cfg = props.virtualizer?.config;
  const id = assertValidVirtualId(
    "VirtualGrid",
    props.id ?? cfg?.id ?? resolveAutoVirtualId("virtual_grid", "virtual-grid"),
  );

  const renderFn = props.renderItem ?? props.children;
  if (typeof renderFn !== "function") {
    throw new StaticEvalError(
      `<VirtualGrid> requires a renderItem prop or render function child: (item, index) => ...`,
      { tag: "VirtualGrid" },
    );
  }

  const lanes = props.lanes ?? props.columns ?? (cfg && cfg.lanes > 1 ? cfg.lanes : 2);
  if (!Number.isInteger(lanes) || lanes < 1) {
    throw new StaticEvalError(`<VirtualGrid lanes={...}> requires an integer >= 1.`, {
      tag: "VirtualGrid",
      prop: "lanes",
    });
  }

  const overscan = props.overscan ?? cfg?.overscan ?? 1;
  const gap = props.gap ?? cfg?.gap ?? 0;
  const columnGap = props.columnGap ?? gap;
  const paddingStart = props.paddingStart ?? cfg?.paddingStart ?? 0;
  const paddingEnd = props.paddingEnd ?? cfg?.paddingEnd ?? 0;
  const scrollMargin = props.scrollMargin ?? cfg?.scrollMargin ?? 0;
  const initialOffset = props.initialOffset ?? cfg?.initialOffset ?? 0;
  const measuredSizes =
    props.measuredSizes !== undefined ? props.measuredSizes : cfg?.measuredSizes;
  const throttleScroll =
    props.throttleScroll !== undefined ? props.throttleScroll : cfg?.throttleScroll;
  const measureItems =
    props.measureItems !== undefined ? props.measureItems : cfg?.measureItems;
  const onMeasureItem =
    props.onMeasureItem !== undefined ? props.onMeasureItem : cfg?.onMeasureItem;
  const onEndReached =
    props.onEndReached !== undefined ? props.onEndReached : cfg?.onEndReached;
  const endReachedThreshold =
    props.endReachedThreshold !== undefined
      ? props.endReachedThreshold
      : cfg?.endReachedThreshold;
  const nominalSize =
    typeof props.estimateSize === "number" ? props.estimateSize : (cfg?.estimateSize ?? 120);
  const estimateFn: (index: number) => number =
    typeof props.estimateSize === "function" ? props.estimateSize : () => nominalSize;

  assertNonNegativeFinite("VirtualGrid", "estimateSize", nominalSize);
  assertNonNegativeInt("VirtualGrid", "overscan", overscan);
  assertNonNegativeFinite("VirtualGrid", "gap", gap);
  assertNonNegativeFinite("VirtualGrid", "columnGap", columnGap);
  assertNonNegativeFinite("VirtualGrid", "paddingStart", paddingStart);
  assertNonNegativeFinite("VirtualGrid", "paddingEnd", paddingEnd);
  assertNonNegativeFinite("VirtualGrid", "scrollMargin", scrollMargin);
  assertNonNegativeFinite("VirtualGrid", "initialOffset", initialOffset);
  assertOptionalBool("VirtualGrid", "throttleScroll", throttleScroll);
  assertOptionalBool("VirtualGrid", "measureItems", measureItems);
  assertOptionalEventHandler("VirtualGrid", "onMeasureItem", onMeasureItem);
  assertOptionalEventHandler("VirtualGrid", "onEndReached", onEndReached);
  assertOptionalScrollToIndex("VirtualGrid", props.scrollToIndex);
  assertOptionalScrollAlignment("VirtualGrid", props.scrollToAlign);
  if (endReachedThreshold !== undefined) {
    assertNonNegativeInt("VirtualGrid", "endReachedThreshold", endReachedThreshold);
  }
  if (props.viewportSize !== undefined) {
    assertNonNegativeFinite("VirtualGrid", "viewportSize", props.viewportSize);
  }

  const width = props.width ?? "100%";
  const height = props.height ?? "100%";
  const scrollStyle: NonNullable<ScrollAreaProps["style"]> = { width, height, ...props.style };
  const effectiveViewport = resolveStaticViewport(
    props.viewportSize ?? cfg?.viewportSize,
    false,
    width,
    height,
  );

  if (!Array.isArray(props.items)) {
    const [scrollOffset, onScroll] = props.virtualizer
      ? [props.virtualizer.scrollOffset, props.virtualizer.scrollOffsetSetter]
      : useUiState(initialOffset);

    const responsiveViewport =
      effectiveViewport === 0
        ? useUiState(0.0, `__virtual_${sanitizeVirtualId(id)}_viewport_size`)
        : undefined;

    return (
      <VirtualGridPrimitive
        id={id}
        virtualSpec={{
          id,
          estimateSize: nominalSize,
          overscan,
          horizontal: false,
          gap,
          paddingStart,
          paddingEnd,
          lanes,
          viewportSize: effectiveViewport,
          stickyIndices: cfg?.stickyIndices ? [...cfg.stickyIndices] : [],
          ...(throttleScroll !== undefined ? { throttleScroll } : {}),
          ...(measureItems !== undefined ? { measureItems } : {}),
          ...(props.scrollToAlign !== undefined ? { scrollToAlign: props.scrollToAlign } : {}),
          ...(endReachedThreshold !== undefined ? { endReachedThreshold } : {}),
        }}
        items={props.items as ListInput<T>}
        scrollOffset={scrollOffset}
        onScroll={onScroll}
        {...(props.scrollToIndex !== undefined ? { scrollToIndex: props.scrollToIndex } : {})}
        {...(onEndReached !== undefined ? { onEndReached } : {})}
        {...(responsiveViewport
          ? {
              viewport_size: responsiveViewport[0],
              on_viewport_resize: responsiveViewport[1],
            }
          : {})}
        {...(measuredSizes !== undefined ? { measuredSizes } : {})}
        {...(onMeasureItem !== undefined ? { onMeasureItem } : {})}
        {...(props.empty !== undefined ? { empty: props.empty } : {})}
        class={props.class}
        className={props.className}
        style={scrollStyle}
        data-virtual-id={id}
        data-virtual-kind="grid"
        data-virtual-lanes={lanes}
        data-virtual-estimate-size={nominalSize}
        data-virtual-overscan={overscan}
        data-virtual-gap={gap}
        data-virtual-padding-start={paddingStart}
        data-virtual-padding-end={paddingEnd}
        data-virtual-scroll-margin={scrollMargin}
        data-virtual-offset={scrollOffset}
      >
        <For each={props.items as ListInput<T>}>
          {(item, index) => (
            <Container style={{ width: "100%" }} data-virtual-item={id}>
              {renderFn(item, index)}
            </Container>
          )}
        </For>
      </VirtualGridPrimitive>
    );
  }

  const viewportStyle = resolvePaddingStyle(false, paddingStart, paddingEnd);

  const staticMeasured = resolveStaticMeasuredSizesForArray("VirtualGrid", measuredSizes);
  const effectiveEstimate = staticMeasured
    ? (index: number) => staticMeasured[String(index)] ?? estimateFn(index)
    : estimateFn;

  const arr = props.items as readonly T[];
  const staticCount = arr.length;
  const engine = createVirtualizer({
    count: arr.length,
    estimateSize: effectiveEstimate,
    lanes,
    overscan,
    gap,
    paddingStart,
    paddingEnd,
    scrollMargin,
    initialOffset,
    enabled: cfg?.enabled ?? true,
    viewportSize: effectiveViewport > 0 ? effectiveViewport : Number.MAX_SAFE_INTEGER / 4,
  });
  if (typeof props.scrollToIndex === "number" && props.scrollToIndex >= 0 && arr.length > 0) {
    engine.scrollToIndex(Math.min(props.scrollToIndex, arr.length - 1), {
      align: props.scrollToAlign ?? "auto",
    });
  }
  const staticTotalSize = engine.getTotalSize();

  const visibleItems = engine.getVirtualItems();
  const byLane: VirtualItem[][] = Array.from({ length: lanes }, () => []);
  for (const vi of visibleItems) {
    byLane[vi.lane]!.push(vi);
  }

  const track: DrakiElement =
    arr.length === 0 && props.empty !== undefined ? (
      props.empty
    ) : (
      <Row
        style={{ width: "100%", ...(columnGap > 0 ? { gap: columnGap } : {}) }}
        data-virtual-track={id}
        data-virtual-lanes={lanes}
      >
        {byLane.map((laneItems, laneIndex) => (
          <Column
            style={{ flex: 1, ...(gap > 0 ? { gap } : {}) }}
            data-virtual-lane={laneIndex}
          >
            {laneItems.map((vi) => (
              <Container
                style={{ width: "100%" }}
                data-virtual-item={id}
                data-virtual-index={vi.index}
                data-virtual-lane={vi.lane}
                data-virtual-start={vi.start}
                data-virtual-size={vi.size}
              >
                {renderFn(arr[vi.index]!, vi.index, vi)}
              </Container>
            ))}
          </Column>
        ))}
      </Row>
    );

  return (
    <ScrollArea
      id={id}
      class={props.class}
      className={props.className}
      style={scrollStyle}
      data-virtual-id={id}
      data-virtual-kind="grid"
      data-virtual-lanes={lanes}
      data-virtual-estimate-size={nominalSize}
      data-virtual-overscan={overscan}
      data-virtual-gap={gap}
      data-virtual-total-size={staticTotalSize}
      data-virtual-count={staticCount}
      data-virtual-offset={props.virtualizer?.scrollOffset}
    >
      <Container style={viewportStyle} data-virtual-viewport={id}>
        {track}
      </Container>
    </ScrollArea>
  );
}

export interface VirtualTableColumn<T> {
  id: string;
  header: string | DrakiElement;
  width?: number | string;
  cell: (item: T, index: number, meta?: VirtualItem) => DrakiChild;
}

export interface VirtualTableProps<T> {
  id?: string;
  virtualizer?: UseVirtualizerHandle;
  items: ListInput<T> | readonly T[];
  columns: readonly VirtualTableColumn<T>[];
  estimateRowHeight?: number;
  headerHeight?: number;
  stickyHeader?: boolean;
  overscan?: number;
  gap?: number;
  paddingStart?: number;
  paddingEnd?: number;
  viewportSize?: number;
  initialOffset?: number;
  scrollToIndex?: NumInput;
  scrollToAlign?: ScrollAlignment;
  onEndReached?: EventHandler;
  endReachedThreshold?: number;
  empty?: DrakiElement;
  measuredSizes?: Readonly<Record<number, number>> | unknown;
  throttleScroll?: boolean;
  /** Auto-measure rendered variable-height items at runtime. */
  measureItems?: boolean;
  /** Optional callback receiving `(index, size)` or `VirtualItemMeasurement` when an item's measured size changes. */
  onMeasureItem?: EventHandler;
  width?: number | string;
  height?: number | string;
  class?: string;
  className?: string;
  style?: VirtualHostPrimitiveProps["style"];
}

export function VirtualTable<T>(props: VirtualTableProps<T>): DrakiElement {
  const cfg = props.virtualizer?.config;
  const id = assertValidVirtualId(
    "VirtualTable",
    props.id ?? cfg?.id ?? resolveAutoVirtualId("virtual_table", "virtual-table"),
  );

  if (!Array.isArray(props.columns) || props.columns.length === 0) {
    throw new StaticEvalError(`<VirtualTable> requires at least one column definition.`, {
      tag: "VirtualTable",
      prop: "columns",
    });
  }

  const seenColumns = new Set<string>();
  for (const col of props.columns) {
    const clean = typeof col.id === "string" ? col.id.trim() : "";
    if (!clean) {
      throw new StaticEvalError(`<VirtualTable> column id must be a non-empty string.`, {
        tag: "VirtualTable",
        prop: "columns",
      });
    }
    if (seenColumns.has(clean)) {
      throw new StaticEvalError(`<VirtualTable> duplicate column id "${clean}".`, {
        tag: "VirtualTable",
        prop: "columns",
      });
    }
    seenColumns.add(clean);
  }

  const rowHeight = props.estimateRowHeight ?? cfg?.estimateSize ?? 40;
  const headerHeight = props.headerHeight ?? 40;
  const stickyHeader = props.stickyHeader ?? true;
  const overscan = props.overscan ?? cfg?.overscan ?? 2;
  const gap = props.gap ?? cfg?.gap ?? 0;
  const paddingStart = props.paddingStart ?? cfg?.paddingStart ?? 0;
  const paddingEnd = props.paddingEnd ?? cfg?.paddingEnd ?? 0;
  const initialOffset = props.initialOffset ?? cfg?.initialOffset ?? 0;
  const measuredSizes =
    props.measuredSizes !== undefined ? props.measuredSizes : cfg?.measuredSizes;
  const throttleScroll =
    props.throttleScroll !== undefined ? props.throttleScroll : cfg?.throttleScroll;
  const measureItems =
    props.measureItems !== undefined ? props.measureItems : cfg?.measureItems;
  const onMeasureItem =
    props.onMeasureItem !== undefined ? props.onMeasureItem : cfg?.onMeasureItem;
  const onEndReached =
    props.onEndReached !== undefined ? props.onEndReached : cfg?.onEndReached;
  const endReachedThreshold =
    props.endReachedThreshold !== undefined
      ? props.endReachedThreshold
      : cfg?.endReachedThreshold;

  assertNonNegativeFinite("VirtualTable", "estimateRowHeight", rowHeight);
  assertNonNegativeFinite("VirtualTable", "headerHeight", headerHeight);
  assertNonNegativeInt("VirtualTable", "overscan", overscan);
  assertNonNegativeFinite("VirtualTable", "gap", gap);
  assertNonNegativeFinite("VirtualTable", "paddingStart", paddingStart);
  assertNonNegativeFinite("VirtualTable", "paddingEnd", paddingEnd);
  assertNonNegativeFinite("VirtualTable", "initialOffset", initialOffset);
  assertOptionalBool("VirtualTable", "throttleScroll", throttleScroll);
  assertOptionalBool("VirtualTable", "measureItems", measureItems);
  assertOptionalEventHandler("VirtualTable", "onMeasureItem", onMeasureItem);
  assertOptionalEventHandler("VirtualTable", "onEndReached", onEndReached);
  assertOptionalScrollToIndex("VirtualTable", props.scrollToIndex);
  assertOptionalScrollAlignment("VirtualTable", props.scrollToAlign);
  if (endReachedThreshold !== undefined) {
    assertNonNegativeInt("VirtualTable", "endReachedThreshold", endReachedThreshold);
  }
  if (props.viewportSize !== undefined) {
    assertNonNegativeFinite("VirtualTable", "viewportSize", props.viewportSize);
  }

  const width = props.width ?? "100%";
  const height = props.height ?? "100%";
  const viewportStyle = resolvePaddingStyle(false, paddingStart, paddingEnd);

  const columnStyle = (col: VirtualTableColumn<T>): NonNullable<ContainerProps["style"]> =>
    col.width !== undefined ? { width: col.width } : { flex: 1 };

  const renderCells = (item: T, index: number, meta?: VirtualItem): DrakiElement[] =>
    props.columns.map((col) => (
      <Container style={columnStyle(col)} data-virtual-cell={col.id}>
        {normalizeCellChild(col.cell(item, index, meta))}
      </Container>
    ));

  const headerRow = (
    <Row
      style={{ width: "100%", height: headerHeight }}
      data-virtual-table-header={id}
      data-virtual-sticky={stickyHeader}
    >
      {props.columns.map((col) => (
        <Container style={columnStyle(col)} data-virtual-column={col.id}>
          {typeof col.header === "string" ? (
            <Text style={{ fontWeight: "bold" }}>{col.header}</Text>
          ) : (
            col.header
          )}
        </Container>
      ))}
    </Row>
  );

  const explicitBodyViewport =
    props.viewportSize ?? (cfg && cfg.viewportSize > 0 ? cfg.viewportSize : undefined);

  if (!Array.isArray(props.items)) {
    const [scrollOffset, onScroll] = props.virtualizer
      ? [props.virtualizer.scrollOffset, props.virtualizer.scrollOffsetSetter]
      : useUiState(initialOffset);

    let bodyViewport: number;
    if (explicitBodyViewport !== undefined) {
      bodyViewport = explicitBodyViewport;
    } else if (typeof height === "number" && Number.isFinite(height) && height > 0) {
      bodyViewport = stickyHeader ? Math.max(0, height - headerHeight) : height;
    } else {
      bodyViewport = 0;
    }

    const responsiveViewport =
      bodyViewport === 0
        ? useUiState(0.0, `__virtual_${sanitizeVirtualId(id)}_viewport_size`)
        : undefined;

    return (
      <VirtualTablePrimitive
        id={id}
        virtualSpec={{
          id,
          estimateSize: rowHeight,
          overscan,
          horizontal: false,
          gap,
          paddingStart,
          paddingEnd,
          lanes: 1,
          viewportSize: bodyViewport,
          stickyIndices: cfg?.stickyIndices ? [...cfg.stickyIndices] : [],
          stickyHeader,
          ...(throttleScroll !== undefined ? { throttleScroll } : {}),
          ...(measureItems !== undefined ? { measureItems } : {}),
          ...(props.scrollToAlign !== undefined ? { scrollToAlign: props.scrollToAlign } : {}),
          ...(endReachedThreshold !== undefined ? { endReachedThreshold } : {}),
        }}
        items={props.items as ListInput<T>}
        scrollOffset={scrollOffset}
        onScroll={onScroll}
        {...(props.scrollToIndex !== undefined ? { scrollToIndex: props.scrollToIndex } : {})}
        {...(onEndReached !== undefined ? { onEndReached } : {})}
        {...(responsiveViewport
          ? {
              viewport_size: responsiveViewport[0],
              on_viewport_resize: responsiveViewport[1],
            }
          : {})}
        {...(measuredSizes !== undefined ? { measuredSizes } : {})}
        {...(onMeasureItem !== undefined ? { onMeasureItem } : {})}
        {...(props.empty !== undefined ? { empty: props.empty } : {})}
        header={headerRow}
        class={props.class}
        className={props.className}
        style={{ width, height, ...props.style }}
        data-virtual-id={id}
        data-virtual-kind="table"
        data-virtual-sticky-header={stickyHeader}
        data-virtual-estimate-size={rowHeight}
        data-virtual-overscan={overscan}
        data-virtual-gap={gap}
        data-virtual-padding-start={paddingStart}
        data-virtual-padding-end={paddingEnd}
        data-virtual-offset={scrollOffset}
      >
        <For each={props.items as ListInput<T>}>
          {(item, index) => (
            <Row style={{ width: "100%", height: rowHeight }} data-virtual-row={id}>
              {renderCells(item, index)}
            </Row>
          )}
        </For>
      </VirtualTablePrimitive>
    );
  }

  const arr = props.items as readonly T[];
  const staticCount = arr.length;
  let bodyViewport: number;
  if (explicitBodyViewport !== undefined) {
    bodyViewport = explicitBodyViewport;
  } else if (typeof height === "number" && Number.isFinite(height) && height > 0) {
    bodyViewport = stickyHeader ? Math.max(0, height - headerHeight) : height;
  } else {
    bodyViewport = Number.MAX_SAFE_INTEGER / 4;
  }

  const staticMeasured = resolveStaticMeasuredSizesForArray("VirtualTable", measuredSizes);
  const effectiveEstimate = staticMeasured
    ? (index: number) => staticMeasured[String(index)] ?? rowHeight
    : () => rowHeight;

  const engine = createVirtualizer({
    count: arr.length,
    estimateSize: effectiveEstimate,
    overscan,
    gap,
    paddingStart,
    paddingEnd,
    initialOffset,
    enabled: cfg?.enabled ?? true,
    viewportSize: bodyViewport,
  });
  if (typeof props.scrollToIndex === "number" && props.scrollToIndex >= 0 && arr.length > 0) {
    engine.scrollToIndex(Math.min(props.scrollToIndex, arr.length - 1), {
      align: props.scrollToAlign ?? "auto",
    });
  }
  const staticTotalSize = engine.getTotalSize();

  const visibleRows: VirtualItem[] = engine.getVirtualItems();

  const rowsContent: DrakiChild =
    arr.length === 0 && props.empty !== undefined
      ? props.empty
      : visibleRows.map((vi) => (
          <Row
            style={{ width: "100%", height: vi.size }}
            data-virtual-row={id}
            data-virtual-index={vi.index}
            data-virtual-start={vi.start}
            data-virtual-size={vi.size}
          >
            {renderCells(arr[vi.index]!, vi.index, vi)}
          </Row>
        ));

  return (
    <Container
      class={props.class}
      className={props.className}
      style={{ width, height, ...props.style }}
      data-virtual-id={id}
      data-virtual-kind="table"
      data-virtual-sticky-header={stickyHeader}
      data-virtual-estimate-size={rowHeight}
      data-virtual-overscan={overscan}
      data-virtual-total-size={staticTotalSize}
      data-virtual-count={staticCount}
      data-virtual-offset={props.virtualizer?.scrollOffset}
    >
      {stickyHeader ? (
        <Column style={{ width: "100%", height: "100%" }}>
          {headerRow}
          <ScrollArea
            id={id}
            style={{ width: "100%", height: "100%" }}
            data-virtual-id={id}
            data-virtual-kind="table-body"
          >
            <Container style={viewportStyle} data-virtual-viewport={id}>
              <Column
                style={{ width: "100%", ...(gap > 0 ? { gap } : {}) }}
                data-virtual-track={id}
              >
                {rowsContent}
              </Column>
            </Container>
          </ScrollArea>
        </Column>
      ) : (
        <ScrollArea
          id={id}
          style={{ width: "100%", height: "100%" }}
          data-virtual-id={id}
          data-virtual-kind="table-body"
        >
          <Container style={viewportStyle} data-virtual-viewport={id}>
            <Column
              style={{ width: "100%", ...(gap > 0 ? { gap } : {}) }}
              data-virtual-track={id}
            >
              {headerRow}
              {rowsContent}
            </Column>
          </Container>
        </ScrollArea>
      )}
    </Container>
  );
}
