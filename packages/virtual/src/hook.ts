import {
  StaticEvalError,
  batch,
  pluginEffect,
  useId,
  useUiState,
  withHookScope,
  type EventHandler,
  type LocalActionBinding,
  type NumExpr,
  type NumInput,
  type NumberSetter,
} from "@draki/core";
import { isDrakiBinding, normalizeStaticMeasuredSizes } from "./primitives.ts";
import type { ScrollAlignment, ScrollBehavior, ScrollToOptions } from "./virtualizer.ts";

const VALID_ID = /^[a-zA-Z0-9_-]+$/;
const VALID_ALIGNMENTS = new Set<ScrollAlignment>(["auto", "start", "center", "end"]);
const VALID_BEHAVIORS = new Set<ScrollBehavior>(["auto", "smooth"]);

export interface VirtualItemMeasurement {
  readonly index: number;
  readonly size: number;
}

export interface UseVirtualizerOptions {
  id?: string;
  count: NumInput;
  estimateSize: number;
  overscan?: number;
  horizontal?: boolean;
  paddingStart?: number;
  paddingEnd?: number;
  scrollMargin?: number;
  gap?: number;
  lanes?: number;
  initialOffset?: number;
  viewportSize?: number;
  enabled?: boolean;
  stickyIndices?: readonly number[];
  measuredSizes?: Readonly<Record<number, number>> | unknown;
  throttleScroll?: boolean;
  /** Auto-measure rendered variable-height items at runtime. */
  measureItems?: boolean;
  /** Optional callback receiving `(index, size)` or `VirtualItemMeasurement` when a rendered item's measured size changes. */
  onMeasureItem?: EventHandler;
  /** Optional callback invoked when the visible window reaches within `endReachedThreshold` items of `count`. */
  onEndReached?: EventHandler;
  /** Remaining item threshold triggering `onEndReached` (default `1`). */
  endReachedThreshold?: number;
}

export interface VirtualizerConfig {
  readonly id: string;
  readonly count: NumInput;
  readonly estimateSize: number;
  readonly overscan: number;
  readonly horizontal: boolean;
  readonly paddingStart: number;
  readonly paddingEnd: number;
  readonly scrollMargin: number;
  readonly gap: number;
  readonly lanes: number;
  readonly initialOffset: number;
  readonly viewportSize: number;
  readonly enabled: boolean;
  readonly stickyIndices: readonly number[];
  readonly measuredSizes?: Readonly<Record<number, number>> | unknown;
  readonly throttleScroll?: boolean;
  readonly measureItems?: boolean;
  readonly onMeasureItem?: EventHandler;
  readonly onEndReached?: EventHandler;
  readonly endReachedThreshold?: number;
}

export interface UseVirtualizerHandle {
  readonly id: string;
  readonly scrollOffset: NumExpr;
  /** Internal reactive `useUiState` setter bound directly to virtual scroll containers' `onScroll`. */
  readonly scrollOffsetSetter: NumberSetter;
  readonly setScrollOffset: (offset: NumInput) => LocalActionBinding;
  readonly scrollToIndex: (index: NumInput, opts?: ScrollToOptions) => LocalActionBinding;
  readonly scrollToOffset: (offset: NumInput, opts?: ScrollToOptions) => LocalActionBinding;
  readonly measureItem: (index: NumInput, size: NumInput) => LocalActionBinding;
  readonly setCount: (count: NumInput) => LocalActionBinding;
  readonly setViewportSize: (size: NumInput) => LocalActionBinding;
  readonly resetMeasurements: () => LocalActionBinding;
  readonly config: VirtualizerConfig;
}

function validateNonNegative(field: string, value: number): void {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
    throw new StaticEvalError(
      `useVirtualizer() option "${field}" must be a non-negative finite number.`,
    );
  }
}

function validateNonNegativeInt(field: string, value: number): void {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
    throw new StaticEvalError(
      `useVirtualizer() option "${field}" must be a non-negative integer.`,
    );
  }
}

function validateScrollOptions(
  opts: ScrollToOptions | undefined,
  defaultAlign: ScrollAlignment,
): [ScrollAlignment, ScrollBehavior] {
  const align = opts?.align ?? defaultAlign;
  const behavior = opts?.behavior ?? "auto";
  if (!VALID_ALIGNMENTS.has(align)) {
    throw new StaticEvalError(
      `Invalid scroll alignment "${String(align)}". Expected "auto" | "start" | "center" | "end".`,
    );
  }
  if (!VALID_BEHAVIORS.has(behavior)) {
    throw new StaticEvalError(
      `Invalid scroll behavior "${String(behavior)}". Expected "auto" | "smooth".`,
    );
  }
  return [align, behavior];
}

export function useVirtualizer(options: UseVirtualizerOptions): UseVirtualizerHandle {
  return withHookScope("virtualizer", () => {
    const rawId = options.id === undefined ? useId("virtual") : options.id.trim();
    if (!rawId || !VALID_ID.test(rawId)) {
      throw new StaticEvalError(
        `useVirtualizer() option "id" must be a non-empty alphanumeric/hyphen/underscore string.`,
      );
    }

    if (typeof options.count === "number") {
      validateNonNegativeInt("count", options.count);
    }

    const estimateSize = options.estimateSize;
    const overscan = options.overscan ?? 1;
    const horizontal = options.horizontal ?? false;
    const paddingStart = options.paddingStart ?? 0;
    const paddingEnd = options.paddingEnd ?? 0;
    const scrollMargin = options.scrollMargin ?? 0;
    const gap = options.gap ?? 0;
    const lanes = options.lanes ?? 1;
    const initialOffset = options.initialOffset ?? 0;
    const viewportSize = options.viewportSize ?? 0;
    const enabled = options.enabled ?? true;
    const stickyIndices = options.stickyIndices ? [...options.stickyIndices] : [];

    validateNonNegative("estimateSize", estimateSize);
    validateNonNegativeInt("overscan", overscan);
    if (!Number.isInteger(lanes) || lanes < 1) {
      throw new StaticEvalError(`useVirtualizer() option "lanes" must be an integer >= 1.`);
    }
    validateNonNegative("paddingStart", paddingStart);
    validateNonNegative("paddingEnd", paddingEnd);
    validateNonNegative("scrollMargin", scrollMargin);
    validateNonNegative("gap", gap);
    validateNonNegative("initialOffset", initialOffset);
    validateNonNegative("viewportSize", viewportSize);
    for (const idx of stickyIndices) {
      validateNonNegativeInt("stickyIndices[]", idx);
    }
    if (options.throttleScroll !== undefined && typeof options.throttleScroll !== "boolean") {
      throw new StaticEvalError(`useVirtualizer() option "throttleScroll" must be a boolean.`);
    }
    if (options.measureItems !== undefined && typeof options.measureItems !== "boolean") {
      throw new StaticEvalError(`useVirtualizer() option "measureItems" must be a boolean.`);
    }
    if (options.onMeasureItem !== undefined && !isDrakiBinding(options.onMeasureItem)) {
      throw new StaticEvalError(
        `useVirtualizer() option "onMeasureItem" must be a declarative Draki action or event handler.`,
      );
    }
    if (options.onEndReached !== undefined && !isDrakiBinding(options.onEndReached)) {
      throw new StaticEvalError(
        `useVirtualizer() option "onEndReached" must be a declarative Draki action or event handler.`,
      );
    }
    if (options.endReachedThreshold !== undefined) {
      validateNonNegativeInt("endReachedThreshold", options.endReachedThreshold);
    }
    let resolvedMeasuredSizes: Readonly<Record<number, number>> | unknown;
    if (options.measuredSizes !== undefined) {
      if (isDrakiBinding(options.measuredSizes)) {
        resolvedMeasuredSizes = options.measuredSizes;
      } else {
        const normalized = normalizeStaticMeasuredSizes(
          "useVirtualizer",
          options.measuredSizes,
          "measuredSizes",
        );
        if (normalized !== undefined) {
          resolvedMeasuredSizes = Object.freeze(normalized);
        }
      }
    }

    const fieldName =
      options.id !== undefined
        ? `virtual_${rawId.replace(/-/g, "_h_")}_scroll_offset`
        : undefined;
    const [scrollOffset, setScrollOffsetState] = useUiState(initialOffset, fieldName);
    const offsetIsInt = Number.isInteger(initialOffset);

    const config: VirtualizerConfig = Object.freeze({
      id: rawId,
      count: options.count,
      estimateSize,
      overscan,
      horizontal,
      paddingStart,
      paddingEnd,
      scrollMargin,
      gap,
      lanes,
      initialOffset,
      viewportSize,
      enabled,
      stickyIndices: Object.freeze(stickyIndices),
      ...(resolvedMeasuredSizes !== undefined ? { measuredSizes: resolvedMeasuredSizes } : {}),
      ...(options.throttleScroll !== undefined ? { throttleScroll: options.throttleScroll } : {}),
      ...(options.measureItems !== undefined ? { measureItems: options.measureItems } : {}),
      ...(options.onMeasureItem !== undefined ? { onMeasureItem: options.onMeasureItem } : {}),
      ...(options.onEndReached !== undefined ? { onEndReached: options.onEndReached } : {}),
      ...(options.endReachedThreshold !== undefined
        ? { endReachedThreshold: options.endReachedThreshold }
        : {}),
    });

    return {
      id: rawId,
      scrollOffset,
      scrollOffsetSetter: setScrollOffsetState,
      config,
      setScrollOffset(offset: NumInput): LocalActionBinding {
        if (typeof offset === "number") {
          if (!Number.isFinite(offset)) {
            throw new StaticEvalError(`setScrollOffset(offset) requires a finite number.`);
          }
          const clamped = Math.max(0, offset);
          const uiValue = offsetIsInt ? Math.round(clamped) : clamped;
          return batch(
            setScrollOffsetState(uiValue),
            pluginEffect("virtual", "set_offset", [rawId, clamped]),
          );
        }
        return pluginEffect("virtual", "set_offset", [rawId, offset]);
      },
      scrollToIndex(index: NumInput, opts?: ScrollToOptions): LocalActionBinding {
        if (typeof index === "number" && (!Number.isInteger(index) || index < 0)) {
          throw new StaticEvalError(`scrollToIndex(index) requires a non-negative integer index.`);
        }
        const [align, behavior] = validateScrollOptions(opts, "auto");
        return pluginEffect("virtual", "scroll_to_index", [rawId, index, align, behavior]);
      },
      scrollToOffset(offset: NumInput, opts?: ScrollToOptions): LocalActionBinding {
        if (typeof offset === "number" && !Number.isFinite(offset)) {
          throw new StaticEvalError(`scrollToOffset(offset) requires a finite number.`);
        }
        const [align, behavior] = validateScrollOptions(opts, "start");
        return pluginEffect("virtual", "scroll_to_offset", [rawId, offset, align, behavior]);
      },
      measureItem(index: NumInput, size: NumInput): LocalActionBinding {
        if (typeof index === "number" && (!Number.isInteger(index) || index < 0)) {
          throw new StaticEvalError(`measureItem(index, size) requires a non-negative integer index.`);
        }
        if (typeof size === "number" && (!Number.isFinite(size) || size < 0)) {
          throw new StaticEvalError(`measureItem(index, size) requires a non-negative finite size.`);
        }
        return pluginEffect("virtual", "measure_item", [rawId, index, size]);
      },
      setCount(count: NumInput): LocalActionBinding {
        if (typeof count === "number" && (!Number.isInteger(count) || count < 0)) {
          throw new StaticEvalError(`setCount(count) requires a non-negative integer count.`);
        }
        return pluginEffect("virtual", "set_count", [rawId, count]);
      },
      setViewportSize(size: NumInput): LocalActionBinding {
        if (typeof size === "number" && (!Number.isFinite(size) || size < 0)) {
          throw new StaticEvalError(`setViewportSize(size) requires a non-negative finite size.`);
        }
        return pluginEffect("virtual", "set_viewport", [rawId, size]);
      },
      resetMeasurements(): LocalActionBinding {
        return pluginEffect("virtual", "reset_measurements", [rawId]);
      },
    };
  });
}
