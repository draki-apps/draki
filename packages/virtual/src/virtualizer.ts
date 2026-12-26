export type ScrollAlignment = "auto" | "start" | "center" | "end";
export type ScrollBehavior = "auto" | "smooth";
export type ScrollDirection = "forward" | "backward";

export interface ScrollToOptions {
  align?: ScrollAlignment;
  behavior?: ScrollBehavior;
}

export interface ScrollTarget {
  offset: number;
  align: ScrollAlignment;
  behavior: ScrollBehavior;
}

export interface ScrollAdjustment {
  index: number;
  delta: number;
  sizeDelta: number;
  previousOffset: number;
  newOffset: number;
}

export interface Range {
  startIndex: number;
  endIndex: number;
  overscan: number;
  count: number;
}

export type RangeExtractor = (range: Range) => number[];

export interface VirtualItem {
  index: number;
  key: string;
  start: number;
  end: number;
  size: number;
  lane: number;
}

export type ShouldAdjustScrollPositionFn = (
  item: VirtualItem,
  delta: number,
  instance: Virtualizer,
) => boolean;

export interface VirtualizerOptions {
  count: number;
  estimateSize: (index: number) => number;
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
  getItemKey?: (index: number) => string | number;
  rangeExtractor?: RangeExtractor;
  shouldAdjustScrollPositionOnItemSizeChange?: boolean | ShouldAdjustScrollPositionFn;
  onChange?: (instance: Virtualizer, sync: boolean) => void;
}

interface CachedMeasurement {
  start: number;
  end: number;
  size: number;
  lane: number;
  prefixMaxEnd: number;
}

interface ResolvedOptions {
  count: number;
  estimateSize: (index: number) => number;
  overscan: number;
  horizontal: boolean;
  paddingStart: number;
  paddingEnd: number;
  scrollMargin: number;
  gap: number;
  lanes: number;
  initialOffset: number;
  viewportSize: number;
  enabled: boolean;
  getItemKey: (index: number) => string | number;
  rangeExtractor: RangeExtractor;
  shouldAdjustScrollPositionOnItemSizeChange: boolean | ShouldAdjustScrollPositionFn;
  onChange?: (instance: Virtualizer, sync: boolean) => void;
}

export function defaultRangeExtractor(range: Range): number[] {
  if (range.count <= 0) return [];
  const maxIndex = range.count - 1;
  const start = Math.max(Math.min(range.startIndex, maxIndex) - range.overscan, 0);
  const end = Math.min(range.endIndex + range.overscan, maxIndex);
  if (start > end) return [];

  const result: number[] = [];
  for (let i = start; i <= end; i++) {
    result.push(i);
  }
  return result;
}

export interface StickyRangeExtractorOptions {
  activeOnly?: boolean;
}

const stickyIndexProvider = new WeakMap<RangeExtractor, (range: Range) => number[]>();

export function stickyRangeExtractor(
  stickyIndices: readonly number[],
  options: StickyRangeExtractorOptions = {},
): RangeExtractor {
  const activeOnly = options.activeOnly ?? false;
  const normalized = Array.from(
    new Set(stickyIndices.filter((idx) => Number.isInteger(idx) && idx >= 0)),
  ).sort((a, b) => a - b);

  const resolveSticky = (range: Range): number[] => {
    if (range.count <= 0) return [];
    if (activeOnly) {
      for (let i = normalized.length - 1; i >= 0; i--) {
        const idx = normalized[i]!;
        if (idx <= range.startIndex && idx < range.count) {
          return [idx];
        }
      }
      return [];
    }
    return normalized.filter((idx) => idx < range.count);
  };

  const extractor: RangeExtractor = (range: Range): number[] => {
    if (range.count <= 0) return [];
    const base = defaultRangeExtractor(range);
    const merged = new Set<number>(base);
    for (const idx of resolveSticky(range)) {
      merged.add(idx);
    }
    return Array.from(merged).sort((a, b) => a - b);
  };

  stickyIndexProvider.set(extractor, resolveSticky);
  return extractor;
}

function assertNonNegativeFinite(field: string, value: number): void {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
    throw new RangeError(
      `Invalid virtualizer option "${field}": ${String(value)} (must be finite and non-negative).`,
    );
  }
}

function assertNonNegativeInteger(field: string, value: number): void {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
    throw new RangeError(
      `Invalid virtualizer option "${field}": ${String(value)} (must be a non-negative integer).`,
    );
  }
}

function validateResolvedOptions(opts: ResolvedOptions): void {
  assertNonNegativeInteger("count", opts.count);
  assertNonNegativeInteger("overscan", opts.overscan);
  if (!Number.isInteger(opts.lanes) || opts.lanes < 1) {
    throw new RangeError(
      `Invalid virtualizer option "lanes": ${String(opts.lanes)} (must be an integer >= 1).`,
    );
  }
  assertNonNegativeFinite("paddingStart", opts.paddingStart);
  assertNonNegativeFinite("paddingEnd", opts.paddingEnd);
  assertNonNegativeFinite("scrollMargin", opts.scrollMargin);
  assertNonNegativeFinite("gap", opts.gap);
  assertNonNegativeFinite("initialOffset", opts.initialOffset);
  assertNonNegativeFinite("viewportSize", opts.viewportSize);
  if (typeof opts.estimateSize !== "function") {
    throw new TypeError(`Virtualizer option "estimateSize" must be a function.`);
  }
}

function resolveOptions(raw: VirtualizerOptions): ResolvedOptions {
  const resolved: ResolvedOptions = {
    count: raw.count,
    estimateSize: raw.estimateSize,
    overscan: raw.overscan ?? 1,
    horizontal: raw.horizontal ?? false,
    paddingStart: raw.paddingStart ?? 0,
    paddingEnd: raw.paddingEnd ?? 0,
    scrollMargin: raw.scrollMargin ?? 0,
    gap: raw.gap ?? 0,
    lanes: raw.lanes ?? 1,
    initialOffset: raw.initialOffset ?? 0,
    viewportSize: raw.viewportSize ?? 0,
    enabled: raw.enabled ?? true,
    getItemKey: raw.getItemKey ?? ((index) => String(index)),
    rangeExtractor: raw.rangeExtractor ?? defaultRangeExtractor,
    shouldAdjustScrollPositionOnItemSizeChange:
      raw.shouldAdjustScrollPositionOnItemSizeChange ?? true,
    onChange: raw.onChange,
  };
  validateResolvedOptions(resolved);
  return resolved;
}

function clamp(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

export class Virtualizer {
  private opts: ResolvedOptions;
  private readonly measuredSizes = new Map<number, number>();
  private readonly measurements: CachedMeasurement[] = [];
  private laneItems: number[][] = [];
  private dirtyFrom = 0;
  private scrollOffset: number;
  private viewportSize: number;
  private scrolling = false;
  private scrollDirection: ScrollDirection | null = null;

  constructor(options: VirtualizerOptions) {
    this.opts = resolveOptions(options);
    this.scrollOffset = this.opts.initialOffset;
    this.viewportSize = this.opts.viewportSize;
    this.laneItems = Array.from({ length: this.opts.lanes }, () => []);
    if (this.scrollOffset > 0) {
      this.clampScrollOffset();
    }
  }

  public get options(): Readonly<ResolvedOptions> {
    return this.opts;
  }

  public getScrollOffset(): number {
    return this.scrollOffset;
  }

  public getViewportSize(): number {
    return this.viewportSize;
  }

  public isScrolling(): boolean {
    return this.scrolling;
  }

  public getScrollDirection(): ScrollDirection | null {
    return this.scrollDirection;
  }

  public setOptions(partial: Partial<VirtualizerOptions>): void {
    const prev = this.opts;
    const next = resolveOptions({ ...prev, ...partial });
    const layoutChanged =
      prev.lanes !== next.lanes ||
      prev.paddingStart !== next.paddingStart ||
      prev.scrollMargin !== next.scrollMargin ||
      prev.gap !== next.gap ||
      prev.estimateSize !== next.estimateSize;

    if (partial.viewportSize !== undefined) {
      this.viewportSize = next.viewportSize;
    }
    this.opts = next;

    if (next.count < prev.count) {
      for (const idx of this.measuredSizes.keys()) {
        if (idx >= next.count) this.measuredSizes.delete(idx);
      }
      this.measurements.length = Math.min(this.measurements.length, next.count);
      for (const laneVec of this.laneItems) {
        laneVec.length = Virtualizer.partitionPoint(laneVec, (idx) => idx < next.count);
      }
      this.dirtyFrom = Math.min(this.dirtyFrom, next.count);
    }

    if (layoutChanged) {
      this.dirtyFrom = 0;
    } else if (next.count > prev.count) {
      this.dirtyFrom = Math.min(this.dirtyFrom, prev.count);
    }

    this.clampScrollOffset();
    this.opts.onChange?.(this, false);
  }

  public setViewportSize(size: number): void {
    assertNonNegativeFinite("viewportSize", size);
    if (size === this.viewportSize) return;
    this.viewportSize = size;
    this.opts.viewportSize = size;
    this.clampScrollOffset();
    this.opts.onChange?.(this, false);
  }

  public setScrollOffset(offset: number, options?: { isScrolling?: boolean }): void {
    if (typeof offset !== "number" || !Number.isFinite(offset)) {
      throw new RangeError(`Invalid scroll offset: ${String(offset)} (must be finite).`);
    }
    const prevScrolling = this.scrolling;
    if (options?.isScrolling !== undefined) {
      this.scrolling = options.isScrolling;
    }
    const clamped = clamp(offset, 0, this.maxScrollOffset());
    if (clamped > this.scrollOffset) {
      this.scrollDirection = "forward";
    } else if (clamped < this.scrollOffset) {
      this.scrollDirection = "backward";
    }
    const changed = clamped !== this.scrollOffset || this.scrolling !== prevScrolling;
    this.scrollOffset = clamped;
    if (changed) {
      this.opts.onChange?.(this, this.scrolling);
    }
  }

  public setIsScrolling(isScrolling: boolean): void {
    this.scrolling = isScrolling;
  }

  public measure(): void {
    this.measuredSizes.clear();
    this.measurements.length = 0;
    for (const lane of this.laneItems) {
      lane.length = 0;
    }
    this.dirtyFrom = 0;
    this.clampScrollOffset();
    this.opts.onChange?.(this, false);
  }

  public getTotalSize(): number {
    if (this.opts.count === 0) {
      return Math.max(this.opts.paddingStart + this.opts.paddingEnd, 0);
    }
    this.ensureMeasurements();
    const end = this.measurements[this.opts.count - 1]!.prefixMaxEnd;
    return Math.max(end - this.opts.scrollMargin + this.opts.paddingEnd, 0);
  }

  public calculateRange(): Range | null {
    const count = this.opts.count;
    if (!this.opts.enabled || count === 0 || this.viewportSize <= 0) {
      return null;
    }
    this.ensureMeasurements();
    const scrollStart = this.scrollOffset;
    const scrollEnd = this.scrollOffset + this.viewportSize;

    if (this.opts.lanes > 1) {
      const bounds = this.calculateMultiLaneBounds(scrollStart, scrollEnd);
      if (!bounds) return null;
      return {
        startIndex: bounds[0],
        endIndex: bounds[1],
        overscan: this.opts.overscan,
        count,
      };
    }

    const startIndex = Virtualizer.partitionPoint(
      this.measurements,
      (m) => m.prefixMaxEnd < scrollStart || (m.prefixMaxEnd === scrollStart && m.start < scrollStart),
    );
    const endExclusive = Virtualizer.partitionPoint(
      this.measurements,
      (m) => m.start < scrollEnd,
    );
    if (endExclusive === 0 || startIndex >= endExclusive) {
      return null;
    }

    return {
      startIndex,
      endIndex: endExclusive - 1,
      overscan: this.opts.overscan,
      count,
    };
  }

  public getVirtualIndexes(): number[] {
    const range = this.calculateRange();
    if (!range) return [];

    if (this.opts.lanes > 1) {
      return this.collectMultiLaneIndexes(range);
    }

    return this.opts
      .rangeExtractor(range)
      .filter((idx) => Number.isInteger(idx) && idx >= 0 && idx < this.opts.count);
  }

  public getVirtualItems(): VirtualItem[] {
    const indexes = this.getVirtualIndexes();
    if (indexes.length === 0) return [];
    this.ensureMeasurements();
    return indexes.map((idx) => this.buildVirtualItem(idx));
  }

  public measureElement(index: number, size: number): ScrollAdjustment | null {
    const count = this.opts.count;
    if (!Number.isInteger(index) || index < 0 || index >= count) {
      throw new RangeError(`Virtualizer index ${index} out of bounds for count ${count}.`);
    }
    if (typeof size !== "number" || !Number.isFinite(size) || size < 0) {
      throw new RangeError(`Invalid item size: ${String(size)} (must be finite and non-negative).`);
    }

    this.ensureMeasurements();
    const previous = this.buildVirtualItem(index);
    const sizeDelta = size - previous.size;
    if (sizeDelta === 0) {
      this.measuredSizes.set(index, size);
      return null;
    }

    this.measuredSizes.set(index, size);
    this.dirtyFrom = Math.min(this.dirtyFrom, index);

    const adjustPolicy = this.opts.shouldAdjustScrollPositionOnItemSizeChange;
    const shouldAdjust =
      typeof adjustPolicy === "function"
        ? adjustPolicy(previous, sizeDelta, this)
        : adjustPolicy && previous.start < this.scrollOffset;

    if (!shouldAdjust) {
      this.clampScrollOffset();
      this.opts.onChange?.(this, false);
      return null;
    }

    const previousOffset = this.scrollOffset;
    const newOffset = clamp(previousOffset + sizeDelta, 0, this.maxScrollOffset());
    this.scrollOffset = newOffset;
    this.opts.onChange?.(this, false);

    return {
      index,
      delta: newOffset - previousOffset,
      sizeDelta,
      previousOffset,
      newOffset,
    };
  }

  public getOffsetForIndex(
    index: number,
    align: ScrollAlignment = "auto",
  ): [number, ScrollAlignment] {
    const count = this.opts.count;
    if (!Number.isInteger(index) || index < 0 || index >= count) {
      throw new RangeError(`Virtualizer index ${index} out of bounds for count ${count}.`);
    }
    this.ensureMeasurements();
    const item = this.measurements[index]!;
    const viewport = this.viewportSize;
    const current = this.scrollOffset;

    let resolved: "start" | "center" | "end";
    if (align === "auto") {
      const startsBefore = item.start < current;
      const endsAfter = item.end > current + viewport;
      if ((startsBefore && endsAfter) || (!startsBefore && !endsAfter)) {
        return [current, "auto"];
      }
      resolved = startsBefore ? "start" : "end";
    } else {
      resolved = align;
    }

    let rawOffset: number;
    if (resolved === "start") {
      rawOffset = item.start - this.opts.paddingStart;
    } else if (resolved === "center") {
      rawOffset = item.start + item.size * 0.5 - viewport * 0.5;
    } else {
      rawOffset = item.end - viewport + this.opts.paddingEnd;
    }

    return [clamp(rawOffset, 0, this.maxScrollOffset()), resolved];
  }

  public scrollToIndex(index: number, options: ScrollToOptions = {}): ScrollTarget {
    const align = options.align ?? "auto";
    const behavior = options.behavior ?? "auto";
    const [offset, resolvedAlign] = this.getOffsetForIndex(index, align);
    this.applyClampedOffset(offset);
    return { offset, align: resolvedAlign, behavior };
  }

  public scrollToOffset(offset: number, options: ScrollToOptions = {}): ScrollTarget {
    const align = options.align ?? "start";
    const behavior = options.behavior ?? "auto";
    const maxOffset = this.maxScrollOffset();
    const viewport = this.viewportSize;

    let aligned: number;
    if (Number.isNaN(offset)) {
      aligned = 0;
    } else if (align === "center") {
      aligned = offset - viewport * 0.5;
    } else if (align === "end") {
      aligned = offset - viewport;
    } else {
      aligned = offset;
    }

    const clamped = clamp(aligned, 0, maxOffset);
    this.applyClampedOffset(clamped);
    return { offset: clamped, align, behavior };
  }

  private maxScrollOffset(): number {
    return Math.max(this.getTotalSize() + this.opts.scrollMargin - this.viewportSize, 0);
  }

  private clampScrollOffset(): void {
    const maxOffset = this.maxScrollOffset();
    if (this.scrollOffset > maxOffset) {
      this.scrollOffset = maxOffset;
    }
  }

  private static partitionPoint<T>(items: readonly T[], pred: (item: T) => boolean): number {
    let lo = 0;
    let hi = items.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (pred(items[mid]!)) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return lo;
  }

  private laneVisibleSlice(
    laneIndexes: readonly number[],
    scrollStart: number,
    scrollEnd: number,
  ): [number, number] | null {
    if (laneIndexes.length === 0) return null;
    const startPos = Virtualizer.partitionPoint(laneIndexes, (idx) => {
      const m = this.measurements[idx]!;
      return m.end < scrollStart || (m.end === scrollStart && m.start < scrollStart);
    });
    const endExclusive = Virtualizer.partitionPoint(
      laneIndexes,
      (idx) => this.measurements[idx]!.start < scrollEnd,
    );
    if (endExclusive === 0 || startPos >= endExclusive) return null;
    return [startPos, endExclusive - 1];
  }

  private calculateMultiLaneBounds(
    scrollStart: number,
    scrollEnd: number,
  ): [number, number] | null {
    let minIdx = Number.POSITIVE_INFINITY;
    let maxIdx = -1;
    for (const laneIndexes of this.laneItems) {
      const slice = this.laneVisibleSlice(laneIndexes, scrollStart, scrollEnd);
      if (slice) {
        minIdx = Math.min(minIdx, laneIndexes[slice[0]]!);
        maxIdx = Math.max(maxIdx, laneIndexes[slice[1]]!);
      }
    }
    return maxIdx >= 0 ? [minIdx, maxIdx] : null;
  }

  private collectMultiLaneIndexes(range: Range): number[] {
    const scrollStart = this.scrollOffset;
    const scrollEnd = this.scrollOffset + this.viewportSize;
    const overscan = this.opts.overscan;
    const selected = new Set<number>();

    for (const laneIndexes of this.laneItems) {
      const slice = this.laneVisibleSlice(laneIndexes, scrollStart, scrollEnd);
      if (!slice) continue;
      const lo = Math.max(slice[0] - overscan, 0);
      const hi = Math.min(slice[1] + overscan, laneIndexes.length - 1);
      for (let pos = lo; pos <= hi; pos++) {
        selected.add(laneIndexes[pos]!);
      }
    }

    const extractor = this.opts.rangeExtractor;
    if (extractor !== defaultRangeExtractor) {
      const stickyOnly = stickyIndexProvider.get(extractor);
      if (stickyOnly) {
        for (const idx of stickyOnly(range)) {
          if (Number.isInteger(idx) && idx >= 0 && idx < this.opts.count) {
            selected.add(idx);
          }
        }
      } else {
        const defaultSet = new Set(defaultRangeExtractor(range));
        const extractedSet = new Set(
          extractor(range).filter(
            (idx) => Number.isInteger(idx) && idx >= 0 && idx < this.opts.count,
          ),
        );
        for (const idx of defaultSet) {
          if (!extractedSet.has(idx)) {
            selected.delete(idx);
          }
        }
        for (const idx of extractedSet) {
          if (!defaultSet.has(idx)) {
            selected.add(idx);
          }
        }
      }
    }

    return Array.from(selected).sort((a, b) => a - b);
  }

  private applyClampedOffset(clamped: number): void {
    if (clamped > this.scrollOffset) {
      this.scrollDirection = "forward";
    } else if (clamped < this.scrollOffset) {
      this.scrollDirection = "backward";
    }
    const changed = clamped !== this.scrollOffset;
    this.scrollOffset = clamped;
    if (changed) {
      this.opts.onChange?.(this, false);
    }
  }

  private ensureMeasurements(): void {
    const selectShortestLane = (
      laneEnds: readonly number[],
      laneHasItem: readonly boolean[],
      gap: number,
    ): [number, number] => {
      let bestLane = 0;
      let bestStart = laneHasItem[0] ? laneEnds[0]! + gap : laneEnds[0]!;
      for (let lane = 1; lane < laneEnds.length; lane++) {
        const candidate = laneHasItem[lane] ? laneEnds[lane]! + gap : laneEnds[lane]!;
        if (candidate < bestStart) {
          bestStart = candidate;
          bestLane = lane;
        }
      }
      return [bestLane, bestStart];
    };

    const count = this.opts.count;
    const lanes = this.opts.lanes;
    if (count === 0) {
      this.measurements.length = 0;
      this.laneItems = Array.from({ length: lanes }, () => []);
      this.dirtyFrom = 0;
      return;
    }
    if (
      this.dirtyFrom >= count &&
      this.measurements.length === count &&
      this.laneItems.length === lanes
    ) {
      return;
    }

    const startIdx = Math.min(this.dirtyFrom, this.measurements.length);
    this.measurements.length = startIdx;

    if (this.laneItems.length !== lanes || startIdx === 0) {
      this.laneItems = Array.from({ length: lanes }, () => []);
      for (let i = 0; i < this.measurements.length; i++) {
        this.laneItems[this.measurements[i]!.lane]!.push(i);
      }
    } else if (lanes > 1) {
      for (const laneVec of this.laneItems) {
        laneVec.length = Virtualizer.partitionPoint(laneVec, (idx) => idx < startIdx);
      }
    }

    const gap = this.opts.gap;
    const base = this.opts.paddingStart + this.opts.scrollMargin;
    const laneEnds = new Array<number>(lanes).fill(base);
    const laneHasItem = new Array<boolean>(lanes).fill(false);

    if (startIdx > 0) {
      let remaining = lanes;
      for (let i = startIdx - 1; i >= 0 && remaining > 0; i--) {
        const m = this.measurements[i]!;
        if (!laneHasItem[m.lane]) {
          laneHasItem[m.lane] = true;
          laneEnds[m.lane] = m.end;
          remaining--;
        }
      }
    }

    let runningMaxEnd = startIdx > 0 ? this.measurements[startIdx - 1]!.prefixMaxEnd : base;

    for (let idx = startIdx; idx < count; idx++) {
      const [lane, start] = selectShortestLane(laneEnds, laneHasItem, gap);
      let size = this.measuredSizes.get(idx);
      if (size === undefined) {
        const est = this.opts.estimateSize(idx);
        size = Number.isFinite(est) && est >= 0 ? est : 0;
      }
      const end = start + size;
      laneEnds[lane] = end;
      laneHasItem[lane] = true;
      if (end > runningMaxEnd) {
        runningMaxEnd = end;
      }
      this.measurements.push({ start, end, size, lane, prefixMaxEnd: runningMaxEnd });
      if (lanes > 1) {
        this.laneItems[lane]!.push(idx);
      }
    }

    this.dirtyFrom = count;
  }

  private buildVirtualItem(index: number): VirtualItem {
    const m = this.measurements[index]!;
    return {
      index,
      key: String(this.opts.getItemKey(index)),
      start: m.start,
      end: m.end,
      size: m.size,
      lane: m.lane,
    };
  }
}

export function createVirtualizer(options: VirtualizerOptions): Virtualizer {
  return new Virtualizer(options);
}
