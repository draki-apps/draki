/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { describe, test, type TestContext } from "node:test";
import { fileURLToPath } from "node:url";
import {
  Button,
  Column,
  For,
  StaticEvalError,
  Text,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  getCompilerPlugins,
  renderIrToXml,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  withCompilerPlugins,
  type AppIrTree,
  type EngineEmitHelpers,
  type IrDocument,
  type IrNode,
  type RustContractSpec,
} from "@draki/core";
import {
  VIRTUAL_PLUGIN_NAME,
  VirtualGrid,
  VirtualList,
  VirtualTable,
  createCompilerPlugin,
  createVirtualizer,
  defaultRangeExtractor,
  emitGpuiVirtualNode,
  emitIcedVirtualNode,
  emitWebVirtualNode,
  registerVirtualPlugin,
  stickyRangeExtractor,
  useVirtualizer,
  virtualCompilerPlugin,
} from "../src/index.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));

const expectRangeError =
  (pattern: RegExp) =>
  (err: unknown): boolean =>
    err instanceof RangeError && pattern.test(err.message);

describe("@draki/virtual headless TanStack-style virtualizer", () => {
  test("windows 100,000 items with cached binary search, exact overscan, and incremental dirty rebuild", () => {
    const v = createVirtualizer({
      count: 100_000,
      estimateSize: () => 40,
      viewportSize: 400,
      overscan: 2,
    });

    assert.equal(v.getTotalSize(), 4_000_000);
    v.setScrollOffset(2_000_000);
    assert.equal(v.getScrollDirection(), "forward");

    assert.deepEqual(v.calculateRange(), {
      startIndex: 50_000,
      endIndex: 50_009,
      overscan: 2,
      count: 100_000,
    });

    const items = v.getVirtualItems();
    assert.equal(items.length, 14);
    assert.deepEqual(
      items.map((i) => i.index),
      Array.from({ length: 14 }, (_, k) => 49_998 + k),
    );
    assert.equal(items[0]!.start, 49_998 * 40);
    assert.equal(items[0]!.end, 49_999 * 40);
    assert.equal(items[0]!.key, "49998");
    assert.equal(items[0]!.lane, 0);

    // Dynamic estimator deterministically verifies cache reuse across 50 scroll queries + incremental dirty rebuild.
    let estimatorCalls = 0;
    const variable = createVirtualizer({
      count: 100_000,
      estimateSize: (idx) => {
        estimatorCalls++;
        return idx % 2 === 0 ? 30 : 50;
      },
      viewportSize: 400,
      overscan: 1,
      getItemKey: (idx) => `item-${idx}`,
    });
    assert.equal(variable.getTotalSize(), 4_000_000);
    assert.equal(estimatorCalls, 100_000);

    for (let step = 0; step < 50; step++) {
      variable.setScrollOffset(2_000_000 + step * 80);
      assert.deepEqual(variable.calculateRange(), {
        startIndex: 50_000 + step * 2,
        endIndex: 50_009 + step * 2,
        overscan: 1,
        count: 100_000,
      });
    }
    assert.equal(estimatorCalls, 100_000);

    variable.setScrollOffset(2_000_000);
    const varItems = variable.getVirtualItems();
    assert.deepEqual(
      varItems.map((i) => [i.index, i.key, i.size]),
      Array.from({ length: 12 }, (_, k) => {
        const idx = 49_999 + k;
        return [idx, `item-${idx}`, idx % 2 === 0 ? 30 : 50];
      }),
    );
    assert.equal(varItems[1]!.start, 2_000_000);

    // Resizing index 99_990 (from 30 -> 60) recomputes ONLY 99_991..99_999 (9 estimator calls).
    variable.measureElement(99_990, 60);
    assert.equal(variable.getTotalSize(), 4_000_030);
    assert.equal(estimatorCalls, 100_009);
  });

  test("stabilizes scroll anchor on dynamic measureElement, handles policies, and resets on measure()", () => {
    const v = createVirtualizer({
      count: 100,
      estimateSize: () => 50,
      viewportSize: 300,
      overscan: 0,
      initialOffset: 500,
    });

    const beforeFirst = v.getVirtualItems()[0]!;
    assert.equal(beforeFirst.index, 10);
    const screenOffsetBefore = beforeFirst.start - v.getScrollOffset();

    // Identical size is a no-op
    assert.equal(v.measureElement(3, 50), null);
    assert.equal(v.getScrollOffset(), 500);

    // Item 3 before viewport grows from 50 -> 110 (+60)
    const adj = v.measureElement(3, 110);
    assert.deepEqual(adj, {
      index: 3,
      delta: 60,
      sizeDelta: 60,
      previousOffset: 500,
      newOffset: 560,
    });
    assert.equal(v.getScrollOffset(), 560);
    assert.equal(v.getTotalSize(), 5_060);

    const afterFirst = v.getVirtualItems()[0]!;
    assert.equal(afterFirst.index, 10);
    assert.equal(afterFirst.start - v.getScrollOffset(), screenOffsetBefore);

    // Boundary: item starting exactly at scrollOffset (index 10, start 560) does NOT adjust scroll
    assert.equal(v.measureElement(10, 80), null);
    assert.equal(v.getScrollOffset(), 560);
    assert.equal(v.getTotalSize(), 5_090);

    // Item 20 after viewport does not adjust scroll offset
    assert.equal(v.measureElement(20, 90), null);
    assert.equal(v.getScrollOffset(), 560);
    assert.equal(v.getTotalSize(), 5_130);

    // Shrink near top clamps scroll offset cleanly at 0
    v.setScrollOffset(20);
    const shrink = v.measureElement(0, 10);
    assert.deepEqual(shrink, {
      index: 0,
      delta: -20,
      sizeDelta: -40,
      previousOffset: 20,
      newOffset: 0,
    });
    assert.equal(v.getScrollOffset(), 0);

    // Full cache reset restores estimated total size
    v.measure();
    assert.equal(v.getTotalSize(), 5_000);

    // Boolean false suppresses scroll adjustment even for items before scrollOffset
    const noAdjust = createVirtualizer({
      count: 20,
      estimateSize: () => 50,
      viewportSize: 200,
      initialOffset: 300,
      shouldAdjustScrollPositionOnItemSizeChange: false,
    });
    assert.equal(noAdjust.measureElement(1, 120), null);
    assert.equal(noAdjust.getScrollOffset(), 300);
    assert.equal(noAdjust.getTotalSize(), 1_070);

    // Custom callback policy receives exact item, delta, and instance
    const callbackArgs: Array<{ index: number; delta: number; offset: number }> = [];
    const custom = createVirtualizer({
      count: 20,
      estimateSize: () => 50,
      viewportSize: 200,
      initialOffset: 300,
      shouldAdjustScrollPositionOnItemSizeChange: (item, delta, instance) => {
        callbackArgs.push({ index: item.index, delta, offset: instance.getScrollOffset() });
        return delta > 100;
      },
    });
    assert.equal(custom.measureElement(1, 100), null);
    assert.equal(custom.getScrollOffset(), 300);
    const bigAdj = custom.measureElement(2, 200);
    assert.equal(bigAdj?.delta, 150);
    assert.equal(custom.getScrollOffset(), 450);
    assert.deepEqual(callbackArgs, [
      { index: 1, delta: 50, offset: 300 },
      { index: 2, delta: 150, offset: 300 },
    ]);
  });

  test("scrollToIndex, getOffsetForIndex, and scrollToOffset honor alignment, padding, gap, scrollMargin, and tall items", () => {
    const notifications: Array<[number, boolean]> = [];
    const v = createVirtualizer({
      count: 100,
      estimateSize: () => 50,
      gap: 10,
      paddingStart: 20,
      paddingEnd: 30,
      scrollMargin: 100,
      viewportSize: 300,
      onChange: (inst, sync) => notifications.push([inst.getScrollOffset(), sync]),
    });

    assert.equal(v.getTotalSize(), 6_040);

    // Pure query does not mutate offset or emit onChange
    assert.deepEqual(v.getOffsetForIndex(20, "start"), [1_300, "start"]);
    assert.equal(v.getScrollOffset(), 0);
    assert.equal(notifications.length, 0);

    assert.deepEqual(v.scrollToIndex(20, { align: "start", behavior: "smooth" }), {
      offset: 1_300,
      align: "start",
      behavior: "smooth",
    });
    assert.deepEqual(v.scrollToIndex(20, { align: "center" }), {
      offset: 1_195,
      align: "center",
      behavior: "auto",
    });
    assert.deepEqual(v.scrollToIndex(20, { align: "end" }), {
      offset: 1_100,
      align: "end",
      behavior: "auto",
    });

    // Item 20 is [1320, 1370] inside [1100, 1400] -> auto stays at 1100
    assert.deepEqual(v.scrollToIndex(20, { align: "auto" }), {
      offset: 1_100,
      align: "auto",
      behavior: "auto",
    });
    // Item 5 is above viewport -> resolves to start (420 - 20 = 400)
    assert.deepEqual(v.scrollToIndex(5, { align: "auto" }), {
      offset: 400,
      align: "start",
      behavior: "auto",
    });
    // Item 99 is below viewport -> resolves to end, clamped to max_offset (5840)
    assert.deepEqual(v.scrollToIndex(99, { align: "auto" }), {
      offset: 5_840,
      align: "end",
      behavior: "auto",
    });

    assert.equal(v.scrollToOffset(-500).offset, 0);
    assert.equal(v.scrollToOffset(99_999).offset, 5_840);
    assert.equal(v.scrollToOffset(1_000, { align: "center" }).offset, 850);
    assert.equal(v.scrollToOffset(1_000, { align: "end" }).offset, 700);
    assert.equal(v.scrollToOffset(Number.NaN).offset, 0);
    assert.deepEqual(notifications.slice(0, 3), [
      [1_300, false],
      [1_195, false],
      [1_100, false],
    ]);

    // Item taller than viewport already spanning viewport stays fixed under "auto"
    const tall = createVirtualizer({
      count: 3,
      estimateSize: (i) => (i === 0 ? 500 : 40),
      viewportSize: 200,
    });
    tall.setScrollOffset(100, { isScrolling: true });
    assert.deepEqual(tall.scrollToIndex(0, { align: "auto" }), {
      offset: 100,
      align: "auto",
      behavior: "auto",
    });
  });

  test("multi-lane masonry places items into shortest lane, excludes offscreen items, and reflows on resize", () => {
    const heights = [220, 60, 80, 50, 70, 90, 100, 100];
    const v = createVirtualizer({
      count: heights.length,
      estimateSize: (i) => heights[i]!,
      lanes: 3,
      gap: 10,
      paddingStart: 12,
      paddingEnd: 16,
      viewportSize: 400,
      overscan: 0,
    });

    const items = v.getVirtualItems();
    assert.deepEqual(
      items.map((i) => [i.index, i.lane, i.start, i.end]),
      [
        [0, 0, 12, 232],
        [1, 1, 12, 72],
        [2, 2, 12, 92],
        [3, 1, 82, 132],
        [4, 2, 102, 172],
        [5, 1, 142, 232],
        [6, 2, 182, 282],
        [7, 0, 242, 342],
      ],
    );
    assert.equal(v.getTotalSize(), 358);

    // Viewport [120, 240]: tall item 0 [12, 232] stays visible; offscreen items 1 [12, 72],
    // 2 [12, 92], and 7 [242, 342] are excluded by per-lane binary search.
    v.setViewportSize(120);
    v.setScrollOffset(120);
    assert.deepEqual(v.getVirtualIndexes(), [0, 3, 4, 5, 6]);

    // Viewport [235, 355]: once past item 0's end (232), items 0..=5 are excluded.
    v.setScrollOffset(235);
    assert.deepEqual(v.getVirtualIndexes(), [6, 7]);

    // Shrinking item 0 reflows item 3 into lane 0
    v.setScrollOffset(0);
    v.setViewportSize(400);
    v.measureElement(0, 40);
    const reflowed = v.getVirtualItems();
    assert.equal(reflowed[3]!.lane, 0);
    assert.equal(reflowed[3]!.start, 62);
    assert.equal(reflowed[4]!.lane, 1);
    assert.equal(reflowed[5]!.lane, 2);
    assert.equal(reflowed[6]!.lane, 0);
    assert.equal(reflowed[7]!.lane, 1);
    assert.equal(v.getTotalSize(), 278);
  });

  test("stickyRangeExtractor pins headers, filters invalid indices, and supports activeOnly mode", () => {
    const v = createVirtualizer({
      count: 200,
      estimateSize: () => 40,
      viewportSize: 200,
      overscan: 1,
      rangeExtractor: stickyRangeExtractor([50, -3, 1.5, 0, 50, 999]),
    });

    v.setScrollOffset(4_000);
    assert.deepEqual(v.getVirtualIndexes(), [0, 50, 99, 100, 101, 102, 103, 104, 105]);

    // Deduplicates sticky index when already within overscan range
    v.setScrollOffset(2_000);
    assert.deepEqual(v.getVirtualIndexes(), [0, 49, 50, 51, 52, 53, 54, 55]);

    // Active-only mode before first sticky index (10) returns default range only
    v.setOptions({
      rangeExtractor: stickyRangeExtractor([10, 50, 120], { activeOnly: true }),
    });
    v.setScrollOffset(0);
    assert.deepEqual(v.getVirtualIndexes(), [0, 1, 2, 3, 4, 5]);
    v.setScrollOffset(2_800);
    assert.deepEqual(v.getVirtualIndexes(), [50, 69, 70, 71, 72, 73, 74, 75]);
    v.setScrollOffset(5_600);
    assert.deepEqual(v.getVirtualIndexes(), [120, 139, 140, 141, 142, 143, 144, 145]);
    assert.deepEqual(
      defaultRangeExtractor({ startIndex: 0, endIndex: 0, overscan: 2, count: 0 }),
      [],
    );
  });

  test("handles non-aligned offsets, gaps, horizontal direction, setOptions shrink, boundaries, and exact errors", () => {
    // Stride = 50 (size 40 + gap 10): [0,40], [50,90], [100,140]
    const gapped = createVirtualizer({
      count: 20,
      estimateSize: () => 40,
      gap: 10,
      viewportSize: 100,
      overscan: 0,
    });
    gapped.setScrollOffset(15);
    assert.deepEqual(gapped.getVirtualIndexes(), [0, 1, 2]);
    gapped.setScrollOffset(45);
    assert.deepEqual(gapped.getVirtualIndexes(), [1, 2]);
    gapped.setViewportSize(4);
    gapped.setScrollOffset(42);
    assert.equal(gapped.calculateRange(), null);

    // setOptions shrinking count clamps scroll offset and rejects invalid updates without corrupting state
    gapped.setViewportSize(100);
    gapped.setScrollOffset(500);
    assert.throws(() => gapped.setOptions({ lanes: 0 }), expectRangeError(/"lanes": 0/));
    assert.equal(gapped.options.count, 20);
    gapped.setOptions({ count: 3, estimateSize: () => 30, gap: 0 });
    assert.equal(gapped.getTotalSize(), 90);
    assert.equal(gapped.getScrollOffset(), 0);

    // Horizontal mode tracks direction and scrolling flag
    const horiz = createVirtualizer({
      count: 500,
      estimateSize: () => 120,
      horizontal: true,
      gap: 8,
      viewportSize: 600,
      overscan: 1,
    });
    horiz.setScrollOffset(1_280, { isScrolling: true });
    assert.equal(horiz.isScrolling(), true);
    assert.equal(horiz.getScrollDirection(), "forward");
    assert.equal(horiz.getVirtualItems()[1]!.index, 10);
    assert.equal(horiz.getVirtualItems()[1]!.start, 1_280);

    horiz.setScrollOffset(640, { isScrolling: false });
    assert.equal(horiz.isScrolling(), false);
    assert.equal(horiz.getScrollDirection(), "backward");

    // 0 items and 1 item
    const empty = createVirtualizer({
      count: 0,
      estimateSize: () => 40,
      paddingStart: 10,
      paddingEnd: 15,
      viewportSize: 300,
    });
    assert.equal(empty.getTotalSize(), 25);
    assert.equal(empty.calculateRange(), null);
    assert.deepEqual(empty.getVirtualItems(), []);
    assert.throws(
      () => empty.scrollToIndex(0),
      expectRangeError(/index 0 out of bounds for count 0/i),
    );
    assert.throws(
      () => empty.measureElement(0, 40),
      expectRangeError(/index 0 out of bounds for count 0/i),
    );

    const single = createVirtualizer({
      count: 1,
      estimateSize: () => 64,
      viewportSize: 300,
      overscan: 5,
    });
    assert.equal(single.getVirtualItems().length, 1);
    assert.throws(
      () => single.scrollToIndex(1),
      expectRangeError(/index 1 out of bounds for count 1/i),
    );
    assert.throws(
      () => single.measureElement(0, -1),
      expectRangeError(/Invalid item size: -1/),
    );
    assert.throws(
      () => single.measureElement(0, Number.NaN),
      expectRangeError(/Invalid item size: NaN/),
    );
    assert.throws(
      () => single.setScrollOffset(Number.POSITIVE_INFINITY),
      expectRangeError(/Invalid scroll offset: Infinity/),
    );
    assert.throws(
      () => single.setViewportSize(-5),
      expectRangeError(/"viewportSize": -5/),
    );

    assert.throws(
      () => createVirtualizer({ count: 10, estimateSize: () => 40, lanes: 0 }),
      expectRangeError(/"lanes": 0/),
    );
    assert.throws(
      () => createVirtualizer({ count: -1, estimateSize: () => 40 }),
      expectRangeError(/"count": -1/),
    );
    assert.throws(
      () => createVirtualizer({ count: 10, estimateSize: () => 40, gap: Number.NaN }),
      expectRangeError(/"gap": NaN/),
    );
    assert.throws(
      () => createVirtualizer({ count: 10, estimateSize: null as never }),
      (err: unknown) => err instanceof TypeError && /"estimateSize"/.test(err.message),
    );
  });

  test("multi-lane setOptions shrink and shrink-then-grow preserve valid laneItems and accurate offsets", () => {
    const estimateSize = (i: number) => 40 + (i % 5) * 20;
    const v = createVirtualizer({
      count: 100,
      estimateSize,
      lanes: 3,
      gap: 8,
      paddingStart: 10,
      paddingEnd: 12,
      viewportSize: 300,
      overscan: 1,
    });

    // Measure item 15 before shrinking and verify the 250px override is active before eviction.
    v.measureElement(15, 250);
    v.setScrollOffset(400);
    assert.equal(v.getVirtualItems().find((i) => i.index === 15)?.size, 250);
    v.setScrollOffset(900);
    assert.equal(v.getScrollOffset(), 900);

    // Shrink 100 -> 10 must truncate laneItems cleanly without TypeError and clamp scrollOffset to 46.
    v.setOptions({ count: 10 });
    assert.equal(v.getTotalSize(), 346);
    assert.equal(v.getScrollOffset(), 46);
    const shrunkItems = v.getVirtualItems();
    assert.equal(shrunkItems.length, 10);
    for (const item of shrunkItems) {
      assert.ok(item.index >= 0 && item.index < 10);
    }
    const fresh10 = createVirtualizer({
      count: 10,
      estimateSize,
      lanes: 3,
      gap: 8,
      paddingStart: 10,
      paddingEnd: 12,
      viewportSize: 300,
      overscan: 1,
      initialOffset: 46,
    });
    assert.equal(v.getTotalSize(), fresh10.getTotalSize());
    assert.deepEqual(shrunkItems, fresh10.getVirtualItems());

    // Shrink 10 -> grow 20 must evict stale measurement on item 15, reconstruct accurate laneEnds,
    // and match a fresh 20-item virtualizer identically.
    v.setOptions({ count: 20 });
    v.setScrollOffset(0);
    v.setViewportSize(2_000);
    const grownItems = v.getVirtualItems();
    const fresh20 = createVirtualizer({
      count: 20,
      estimateSize,
      lanes: 3,
      gap: 8,
      paddingStart: 10,
      paddingEnd: 12,
      viewportSize: 2_000,
      overscan: 1,
    });
    assert.equal(v.getTotalSize(), fresh20.getTotalSize());
    assert.deepEqual(grownItems, fresh20.getVirtualItems());
    assert.equal(grownItems[15]!.size, estimateSize(15));

    // Shrink to 0 then grow back to 5 also works cleanly.
    v.setOptions({ count: 0 });
    assert.deepEqual(v.getVirtualItems(), []);
    assert.equal(v.getScrollOffset(), 0);
    v.setOptions({ count: 5 });
    const fresh5 = createVirtualizer({
      count: 5,
      estimateSize,
      lanes: 3,
      gap: 8,
      paddingStart: 10,
      paddingEnd: 12,
      viewportSize: 2_000,
      overscan: 1,
    });
    assert.equal(v.getTotalSize(), fresh5.getTotalSize());
    assert.deepEqual(v.getVirtualItems(), fresh5.getVirtualItems());
  });

  test("constructor clamps excessive initialOffset including count: 0 and viewportSize > 0", () => {
    const emptyClamped = createVirtualizer({
      count: 0,
      estimateSize: () => 40,
      viewportSize: 300,
      initialOffset: 500,
    });
    assert.equal(emptyClamped.getScrollOffset(), 0);

    const emptyPaddedZeroViewport = createVirtualizer({
      count: 0,
      estimateSize: () => 40,
      paddingStart: 10,
      paddingEnd: 15,
      viewportSize: 0,
      initialOffset: 500,
    });
    assert.equal(emptyPaddedZeroViewport.getScrollOffset(), 25);

    const oversized = createVirtualizer({
      count: 10,
      estimateSize: () => 40,
      viewportSize: 200,
      overscan: 0,
      initialOffset: 9_999,
    });
    // totalSize = 400, viewportSize = 200 -> maxScrollOffset = 200
    assert.equal(oversized.getScrollOffset(), 200);
    assert.deepEqual(oversized.getVirtualIndexes(), [5, 6, 7, 8, 9]);

    const shortList = createVirtualizer({
      count: 2,
      estimateSize: () => 40,
      viewportSize: 300,
      initialOffset: 100,
    });
    // totalSize = 80 < viewportSize = 300 -> maxScrollOffset = 0
    assert.equal(shortList.getScrollOffset(), 0);
    assert.deepEqual(shortList.getVirtualIndexes(), [0, 1]);
  });

  test("multi-lane masonry preserves stickyRangeExtractor and diffs custom rangeExtractor without re-injecting offscreen items", () => {
    // Lane 0: tall item 0 [0, 1000].
    // Lane 1: items 1..12 of height 50 each: [0, 50], [50, 100], ..., [550, 600].
    // At viewport [500, 600], visible per-lane items are {0, 11, 12}, so range is [0, 12].
    // Sticky index 5 falls inside [defaultLo=0, defaultHi=12] and must NOT be dropped,
    // while offscreen items 1..4 and 6..10 stay excluded.
    const estimateSize = (i: number) => (i === 0 ? 1_000 : 50);
    const v = createVirtualizer({
      count: 13,
      estimateSize,
      lanes: 2,
      gap: 0,
      viewportSize: 100,
      overscan: 0,
      rangeExtractor: stickyRangeExtractor([5]),
    });

    v.setScrollOffset(500);
    assert.deepEqual(v.calculateRange(), {
      startIndex: 0,
      endIndex: 12,
      overscan: 0,
      count: 13,
    });
    assert.deepEqual(v.getVirtualIndexes(), [0, 5, 11, 12]);

    // stickyRangeExtractor with activeOnly: true and overscan > 0 keeps per-lane overscan and pins active sticky index.
    // Lane 0: 0:[0,300], 7:[300,350], ..., 13:[450,500], 15:[500,550], 17:[550,600], 19:[600,650], ...
    // Lane 1: 1..6:[0,300], 8:[300,350], ..., 14:[450,500], 16:[500,550], 18:[550,600], 20:[600,650], ...
    const activeSticky = createVirtualizer({
      count: 25,
      estimateSize: (i) => (i === 0 ? 300 : 50),
      lanes: 2,
      gap: 0,
      viewportSize: 100,
      overscan: 1,
      rangeExtractor: stickyRangeExtractor([0, 5, 23], { activeOnly: true }),
    });
    activeSticky.setScrollOffset(500);
    assert.deepEqual(activeSticky.calculateRange(), {
      startIndex: 15,
      endIndex: 18,
      overscan: 1,
      count: 25,
    });
    assert.deepEqual(activeSticky.getVirtualIndexes(), [5, 13, 14, 15, 16, 17, 18, 19, 20]);

    // Custom rangeExtractor wrapping defaultRangeExtractor:
    // Lane 0: tall item 0 [0, 1000], item 21 [1000, 1050].
    // Lane 1: items 1..20 [0, 50]..[950, 1000].
    // At viewport [900, 1000], overscan 0 -> per-lane visible = {0, 19, 20}, range = [0, 20].
    // Custom extractor removes 19 and appends 21 (plus invalid -1 / 999); offscreen 1..18 must NOT be re-injected!
    const custom = createVirtualizer({
      count: 22,
      estimateSize: (i) => (i === 0 ? 1_000 : 50),
      lanes: 2,
      gap: 0,
      viewportSize: 100,
      overscan: 0,
      rangeExtractor: (range) => [
        ...defaultRangeExtractor(range).filter((idx) => idx !== 19),
        21,
        -1,
        999,
      ],
    });
    custom.setScrollOffset(900);
    assert.deepEqual(custom.calculateRange(), {
      startIndex: 0,
      endIndex: 20,
      overscan: 0,
      count: 22,
    });
    assert.deepEqual(custom.getVirtualIndexes(), [0, 20, 21]);
  });
});

describe("@draki/virtual Draki hooks and declarative TSX components", () => {
  test("useVirtualizer allocates useUiState and lowers pluginEffect actions for static and symbolic args", () => {
    const result = runWithEvalContext({}, (ctx) => {
      const [jumpIdx] = useUiState(42, "jumpIdx");
      const [dynOffset] = useUiState(100, "dynOffset");
      const v = useVirtualizer({
        id: "messages",
        count: 10_000,
        estimateSize: 48,
        overscan: 3,
        gap: 4,
      });
      const anon = useVirtualizer({ count: 10, estimateSize: 30 });

      const ir = validateAndLowerNode(
        <Column style={{ width: "100%", gap: 8 }}>
          <Button onClick={v.setScrollOffset(640)}>Set Static Offset</Button>
          <Button onClick={v.setScrollOffset(dynOffset)}>Set Symbolic Offset</Button>
          <Button onClick={v.scrollToIndex(jumpIdx, { align: "center", behavior: "smooth" })}>
            Jump
          </Button>
          <Button onClick={v.scrollToOffset(1200, { align: "start" })}>To Offset</Button>
          <Button onClick={v.measureItem(3, 96)}>Measure</Button>
          <Button onClick={v.setCount(500)}>Resize Count</Button>
          <Button onClick={v.setViewportSize(600)}>Viewport</Button>
          <Button onClick={v.resetMeasurements()}>Reset</Button>
        </Column>,
      );

      return { ir, decls: ctx.localStates.decls, config: v.config, anonId: anon.id };
    });

    assert.equal(Object.isFrozen(result.config), true);
    assert.match(result.anonId, /^virtualizer_\d+_virtual_\d+$/);
    assert.ok(result.decls.some((d) => d.id === "virtual_messages_scroll_offset" && d.kind === "int"));

    const buttons = result.ir.children.map((c) => {
      assert.equal(c.kind, "node");
      return c.node;
    });

    assert.deepEqual(buttons[0]!.props.on_press, {
      kind: "local_action",
      ops: [
        { op: "set_number", field: "virtual_messages_scroll_offset", value: 640 },
        {
          op: "plugin_effect",
          plugin: "virtual",
          command: "set_offset",
          args: [
            { kind: "string", value: "messages" },
            { kind: "number", value: 640 },
          ],
        },
      ],
    });

    assert.deepEqual(buttons[1]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "virtual",
          command: "set_offset",
          args: [
            { kind: "string", value: "messages" },
            { kind: "state", field: "dyn_offset" },
          ],
        },
      ],
    });

    assert.deepEqual(buttons[2]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "virtual",
          command: "scroll_to_index",
          args: [
            { kind: "string", value: "messages" },
            { kind: "state", field: "jump_idx" },
            { kind: "string", value: "center" },
            { kind: "string", value: "smooth" },
          ],
        },
      ],
    });

    assert.deepEqual(buttons[3]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "virtual",
          command: "scroll_to_offset",
          args: [
            { kind: "string", value: "messages" },
            { kind: "number", value: 1200 },
            { kind: "string", value: "start" },
            { kind: "string", value: "auto" },
          ],
        },
      ],
    });

    assert.deepEqual(buttons[4]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "virtual",
          command: "measure_item",
          args: [
            { kind: "string", value: "messages" },
            { kind: "number", value: 3 },
            { kind: "number", value: 96 },
          ],
        },
      ],
    });

    assert.deepEqual(buttons[5]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "virtual",
          command: "set_count",
          args: [
            { kind: "string", value: "messages" },
            { kind: "number", value: 500 },
          ],
        },
      ],
    });

    assert.deepEqual(buttons[6]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "virtual",
          command: "set_viewport",
          args: [
            { kind: "string", value: "messages" },
            { kind: "number", value: 600 },
          ],
        },
      ],
    });

    assert.deepEqual(buttons[7]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "virtual",
          command: "reset_measurements",
          args: [{ kind: "string", value: "messages" }],
        },
      ],
    });
  });

  test("lowers VirtualList, VirtualGrid, and VirtualTable with symbolic lists, windowed static arrays, and styling", () => {
    interface RowData {
      id: string;
      name: string;
      role: string;
    }
    const state = createStateProxy<{ rows: RowData[]; cards: string[] }>();

    const ir = runWithEvalContext({}, () => {
      const listVirt = useVirtualizer({
        id: "rows-list",
        count: 500,
        estimateSize: 44,
        overscan: 2,
        gap: 6,
      });

      const largeStatic = Array.from({ length: 100_000 }, (_, i) => `Row #${i}`);
      const masonryCards = [
        { title: "A", h: 120 },
        { title: "B", h: 80 },
        { title: "C", h: 100 },
        { title: "D", h: 60 },
      ];

      return validateAndLowerNode(
        <Column style={{ width: "100%", gap: 16 }}>
          <VirtualList
            virtualizer={listVirt}
            items={state.rows}
            height={400}
            paddingStart={8}
            paddingEnd={12}
            renderItem={(row) => <Text>{row.name}</Text>}
          />

          <VirtualList
            id="windowed-static"
            items={largeStatic}
            estimateSize={40}
            height={400}
            overscan={1}
            initialOffset={2_000_000}
            stickyIndices={[0]}
          >
            {(label) => <Text>{label}</Text>}
          </VirtualList>

          <VirtualList
            id="horizontal-strip"
            items={state.cards}
            horizontal
            estimateSize={140}
            gap={8}
            height={120}
          >
            {(card) => <Text>{card}</Text>}
          </VirtualList>

          <VirtualGrid
            id="masonry-grid"
            items={masonryCards}
            columns={2}
            columnGap={14}
            estimateSize={(i) => masonryCards[i]!.h}
            gap={10}
            height={400}
          >
            {(card) => <Text>{card.title}</Text>}
          </VirtualGrid>

          <VirtualTable
            id="users-table"
            items={state.rows}
            estimateRowHeight={36}
            headerHeight={40}
            stickyHeader={false}
            height={360}
            style={{ backgroundColor: "#111827", borderRadius: 8 }}
            columns={[
              { id: "name", header: "Name", width: 200, cell: (r) => r.name },
              {
                id: "role",
                header: <Text style={{ fontWeight: "semibold" }}>Role</Text>,
                cell: (r) => <Text>{r.role}</Text>,
              },
              { id: "empty", header: "Note", width: 80, cell: () => null },
            ]}
          />

          <VirtualGrid
            id="symbolic-grid"
            items={state.cards}
            lanes={3}
            gap={8}
            height={300}
          >
            {(card) => <Text>{card}</Text>}
          </VirtualGrid>

          <VirtualTable
            id="static-table"
            items={Array.from({ length: 1_000 }, (_, i) => ({ id: i, label: `Item ${i}` }))}
            estimateRowHeight={40}
            headerHeight={40}
            height={240}
            overscan={1}
            initialOffset={4_000}
            columns={[
              { id: "label", header: "Label", cell: (r) => r.label },
            ]}
          />

          <VirtualList
            id="empty-static"
            items={[] as string[]}
            estimateSize={40}
            height="100%"
          >
            {(label) => <Text>{label}</Text>}
          </VirtualList>
        </Column>,
      );
    });

    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 8);

    const getChildNode = (parent: IrNode, idx: number): IrNode => {
      const c = parent.children[idx];
      assert.equal(c?.kind, "node");
      return c.node;
    };

    // 0: Symbolic VirtualList lowers to plugin-owned VirtualList IR node with virtual_spec + <For>
    const symList = getChildNode(ir, 0);
    assert.equal(symList.tag, "VirtualList");
    assert.deepEqual(symList.props.id, { kind: "string", value: "rows-list" });
    assert.deepEqual(symList.props.virtual_spec, {
      kind: "plugin_data",
      plugin: "virtual",
      type: "virtual_list",
      data: {
        id: "rows-list",
        estimateSize: 44,
        overscan: 2,
        horizontal: false,
        gap: 6,
        paddingStart: 8,
        paddingEnd: 12,
        lanes: 1,
        viewportSize: 400,
        stickyIndices: [],
      },
    });
    assert.deepEqual(symList.props.items, { kind: "state", path: ["rows"] });
    assert.deepEqual(symList.props.scroll_offset, {
      kind: "state",
      path: ["virtual_rows_h_list_scroll_offset"],
      source: "ui",
    });
    assert.deepEqual(symList.props.on_scroll, {
      kind: "local_setter",
      field: "virtual_rows_h_list_scroll_offset",
      valueKind: "number",
    });
    assert.ok(symList.debug?.dataAttrs?.includes("virtual-id"));
    assert.ok(symList.debug?.dataAttrs?.includes("virtual-kind"));
    assert.ok(symList.debug?.dataAttrs?.includes("virtual-overscan"));
    assert.deepEqual(symList.attrs?.["data-virtual-id"], { kind: "string", value: "rows-list" });
    assert.equal(getChildNode(symList, 0).tag, "For");

    // 1: 100,000-item static VirtualList windows to sticky[0] + exact 49_999..=50_010
    const staticList = getChildNode(ir, 1);
    assert.equal(staticList.tag, "ScrollArea");
    const staticTrack = getChildNode(getChildNode(staticList, 0), 0);
    const staticLabels = staticTrack.children.map((c) => {
      assert.equal(c.kind, "node");
      const text = getChildNode(c.node, 0);
      assert.equal(text.children[0]?.kind, "text");
      return text.children[0].value;
    });
    assert.deepEqual(staticLabels, [
      "Row #0",
      ...Array.from({ length: 12 }, (_, k) => `Row #${49_999 + k}`),
    ]);

    // 2: Horizontal symbolic VirtualList lowers to VirtualList with horizontal: true and auto-allocated scroll state
    const horizList = getChildNode(ir, 2);
    assert.equal(horizList.tag, "VirtualList");
    assert.equal(horizList.props.virtual_spec?.kind, "plugin_data");
    assert.equal((horizList.props.virtual_spec.data as { horizontal: boolean }).horizontal, true);
    assert.equal(horizList.props.scroll_offset?.kind, "state");
    assert.equal(horizList.props.on_scroll?.kind, "local_setter");
    assert.equal(getChildNode(horizList, 0).tag, "For");

    // 3: Static VirtualGrid verifies exact shortest-lane item distribution (["A", "D"] vs ["B", "C"])
    const grid = getChildNode(ir, 3);
    assert.equal(grid.tag, "ScrollArea");
    const gridTrack = getChildNode(getChildNode(grid, 0), 0);
    assert.equal(gridTrack.tag, "Row");
    assert.deepEqual(gridTrack.props.spacing, { kind: "number", value: 14 });
    const extractLaneTexts = (lane: IrNode): string[] =>
      lane.children.map((child) => {
        assert.equal(child.kind, "node");
        const textNode = getChildNode(child.node, 0);
        const first = textNode.children[0];
        assert.equal(first?.kind, "text");
        return first.value;
      });
    assert.deepEqual(extractLaneTexts(getChildNode(gridTrack, 0)), ["A", "D"]);
    assert.deepEqual(extractLaneTexts(getChildNode(gridTrack, 1)), ["B", "C"]);

    // 4: Symbolic VirtualTable with stickyHeader={false} lowers to VirtualTable with header prop + <For>
    const tableWrapper = getChildNode(ir, 4);
    assert.equal(tableWrapper.tag, "VirtualTable");
    assert.deepEqual(tableWrapper.props.radius, { kind: "number", value: 8 });
    assert.deepEqual(tableWrapper.props.virtual_spec, {
      kind: "plugin_data",
      plugin: "virtual",
      type: "virtual_table",
      data: {
        id: "users-table",
        estimateSize: 36,
        overscan: 2,
        horizontal: false,
        gap: 0,
        paddingStart: 0,
        paddingEnd: 0,
        lanes: 1,
        viewportSize: 360,
        stickyIndices: [],
        stickyHeader: false,
      },
    });
    assert.ok(tableWrapper.props.header && tableWrapper.props.header.kind === "node");
    const headerRow = tableWrapper.props.header.node;
    assert.equal(headerRow.tag, "Row");
    assert.equal(headerRow.children.length, 3);
    assert.deepEqual(getChildNode(headerRow, 0).props.width, {
      kind: "length",
      mode: "fixed",
      value: 200,
    });
    assert.deepEqual(getChildNode(headerRow, 1).props.width, {
      kind: "length",
      mode: "fill",
    });
    const bodyFor = getChildNode(tableWrapper, 0);
    assert.equal(bodyFor.tag, "For");
    // Verify cell[0] auto-wrapped bare binding in <Text>, cell[1] did NOT double-wrap <Text>, cell[2] null is empty
    const bodyRowTemplate = getChildNode(bodyFor, 0);
    assert.equal(getChildNode(getChildNode(bodyRowTemplate, 0), 0).tag, "Text");
    assert.equal(getChildNode(getChildNode(bodyRowTemplate, 1), 0).tag, "Text");
    assert.equal(getChildNode(bodyRowTemplate, 2).children.length, 0);

    // 5: Symbolic VirtualGrid lowers to VirtualGrid with lanes: 3 + <For>
    const symGrid = getChildNode(ir, 5);
    assert.equal(symGrid.tag, "VirtualGrid");
    assert.deepEqual(symGrid.props.virtual_spec, {
      kind: "plugin_data",
      plugin: "virtual",
      type: "virtual_grid",
      data: {
        id: "symbolic-grid",
        estimateSize: 120,
        overscan: 1,
        horizontal: false,
        gap: 8,
        paddingStart: 0,
        paddingEnd: 0,
        lanes: 3,
        viewportSize: 300,
        stickyIndices: [],
      },
    });
    assert.equal(getChildNode(symGrid, 0).tag, "For");

    // 6: Static 1000-row VirtualTable windows to exact rows Item 99..=Item 105
    const staticTable = getChildNode(ir, 6);
    const staticTableTrack = getChildNode(
      getChildNode(getChildNode(getChildNode(staticTable, 0), 1), 0),
      0,
    );
    const staticRowLabels = staticTableTrack.children.map((c) => {
      assert.equal(c.kind, "node");
      const text = getChildNode(getChildNode(c.node, 0), 0);
      assert.equal(text.children[0]?.kind, "text");
      return text.children[0].value;
    });
    assert.deepEqual(
      staticRowLabels,
      Array.from({ length: 7 }, (_, k) => `Item ${99 + k}`),
    );

    // 7: Empty static VirtualList produces empty track
    const emptyList = getChildNode(ir, 7);
    assert.equal(getChildNode(getChildNode(emptyList, 0), 0).children.length, 0);

    // Canonical XML serialization succeeds cleanly across all lowered virtual components
    const xml = renderIrToXml(ir);
    assert.match(xml, /<VirtualList[^>]*id="rows-list"/);
    assert.match(xml, /<VirtualGrid[^>]*id="symbolic-grid"/);
    assert.match(xml, /<VirtualTable[^>]*id="users-table"/);
    assert.match(xml, /<For each="self\.rows"/);
    assert.match(xml, /<Text bind="item\.name" \/>/);
  });

  test("rejects invalid useVirtualizer and component props with StaticEvalError", () => {
    runWithEvalContext({}, () => {
      assert.throws(
        () => useVirtualizer({ id: "   ", count: 10, estimateSize: 40 }),
        (err: unknown) => err instanceof StaticEvalError && /option "id"/.test(err.message),
      );
      assert.throws(
        () => useVirtualizer({ id: "bad id!", count: 10, estimateSize: 40 }),
        (err: unknown) => err instanceof StaticEvalError && /alphanumeric/.test(err.message),
      );
      assert.throws(
        () => useVirtualizer({ id: "bad-lanes", count: 10, estimateSize: 40, lanes: 0 }),
        (err: unknown) => err instanceof StaticEvalError && /lanes/.test(err.message),
      );
      assert.throws(
        () => useVirtualizer({ id: "bad-size", count: 10, estimateSize: -10 }),
        (err: unknown) => err instanceof StaticEvalError && /estimateSize/.test(err.message),
      );

      const handle = useVirtualizer({ id: "valid", count: 10, estimateSize: 40 });
      assert.throws(
        () => handle.scrollToIndex(-1),
        (err: unknown) => err instanceof StaticEvalError && /non-negative integer/.test(err.message),
      );
      assert.throws(
        () => handle.scrollToIndex(0, { align: "invalid" as never }),
        (err: unknown) => err instanceof StaticEvalError && /alignment/.test(err.message),
      );
      assert.throws(
        () => handle.scrollToOffset(10, { behavior: "instant" as never }),
        (err: unknown) => err instanceof StaticEvalError && /behavior/.test(err.message),
      );
      assert.throws(
        () => handle.measureItem(0, Number.NaN),
        (err: unknown) => err instanceof StaticEvalError && /non-negative finite/.test(err.message),
      );

      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualGrid items={["a"]} lanes={0}>
              {(x) => <Text>{x}</Text>}
            </VirtualGrid>,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "lanes",
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualTable
              items={["a"]}
              columns={[
                { id: "dup", header: "A", cell: (x) => x },
                { id: "dup", header: "B", cell: (x) => x },
              ]}
            />,
          ),
        (err: unknown) => err instanceof StaticEvalError && /duplicate column id/.test(err.message),
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualTable
              items={["a"]}
              columns={[{ id: "   ", header: "A", cell: (x) => x }]}
            />,
          ),
        (err: unknown) => err instanceof StaticEvalError && /column id/.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<VirtualTable items={["a"]} columns={[]} />),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "columns",
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList id="bad id!" items={["a"]} renderItem={(x) => <Text>{x}</Text>} />,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "id",
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList items={["a"]} viewportSize={-10} renderItem={(x) => <Text>{x}</Text>} />,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "viewportSize",
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList items={["a"]} stickyIndices={[-1]} renderItem={(x) => <Text>{x}</Text>} />,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "stickyIndices",
      );

      // Leading-digit IDs and enabled: false work cleanly without colliding or crashing.
      const digitVirt = useVirtualizer({
        id: "2026-feed",
        count: 50,
        estimateSize: 40,
        viewportSize: 200,
        enabled: false,
      });
      const disabledIr = validateAndLowerNode(
        <VirtualList virtualizer={digitVirt} items={["a", "b", "c"]}>
          {(item) => <Text>{item}</Text>}
        </VirtualList>,
      );
      const disabledTrack = disabledIr.children[0]?.kind === "node" &&
        disabledIr.children[0].node.children[0]?.kind === "node"
        ? disabledIr.children[0].node.children[0].node
        : undefined;
      assert.equal(disabledTrack?.children.length, 0);

      // VirtualTable with height <= headerHeight yields 0 visible body rows instead of falling back to raw height.
      const collapsedTable = validateAndLowerNode(
        <VirtualTable
          id="collapsed-tbl"
          items={["a", "b", "c"]}
          headerHeight={40}
          height={40}
          columns={[{ id: "c", header: "Col", cell: (x) => x }]}
        />,
      );
      const collapsedScroll = collapsedTable.children[0]?.kind === "node" &&
        collapsedTable.children[0].node.children[1]?.kind === "node"
        ? collapsedTable.children[0].node.children[1].node
        : undefined;
      const collapsedRows = collapsedScroll?.children[0]?.kind === "node" &&
        collapsedScroll.children[0].node.children[0]?.kind === "node"
        ? collapsedScroll.children[0].node.children[0].node.children
        : undefined;
      assert.equal(collapsedRows?.length, 0);
    });
  });

  test("emits valid Iced and GPUI Rust code for pages using useVirtualizer and VirtualList", async (t: TestContext) => {
    const [{ iced }, { gpui }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
    ]);
    const doc = runWithEvalContext({}, (ctx) => {
      const virt = useVirtualizer({
        id: "2026-feed",
        count: 500,
        estimateSize: 40,
        viewportSize: 200,
      });
      const root = validateAndLowerNode(
        <Column>
          <Button onClick={virt.scrollToIndex(25, { align: "center", behavior: "smooth" })}>
            <Text>Jump</Text>
          </Button>
          <Button onClick={virt.setScrollOffset(120)}>
            <Text>Scroll</Text>
          </Button>
          <VirtualList virtualizer={virt} items={["Row 0", "Row 1", "Row 2"]}>
            {(item) => <Text>{item}</Text>}
          </VirtualList>
        </Column>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const tree = {
      appDir: "/virtual/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          ir: doc,
        },
      ],
    };

    const assertRustfmtValid = (code: string, label: string) => {
      const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
        input: code,
        encoding: "utf8",
      });
      if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
        t.skip(`rustfmt not installed; skipped syntax validation for ${label}`);
        return;
      }
      assert.equal(res.status, 0, `${label} failed rustfmt:\n${res.stderr ?? ""}`);
    };

    const icedFiles = await iced({ outDir: "out", format: false }).emitAppRouter(tree, {
      projectDir: "/virtual",
    });
    const icedRust = String(icedFiles[0]!.content);
    assertRustfmtValid(icedRust, "Iced virtual page");
    assert.ok(icedRust.includes("pub virtual_2026_h_feed_scroll_offset: i32,"));
    assert.ok(icedRust.includes("self.virtual_2026_h_feed_scroll_offset = 120;"));
    assert.ok(
      icedRust.includes(
        'draki_runtime::PluginEvent::new("virtual", "scroll_to_index", format!("{}\\n{}\\n{}\\n{}", "2026-feed", "25", "center", "smooth"))',
      ),
      icedRust,
    );
    assert.ok(
      icedRust.includes(
        'draki_runtime::PluginEvent::new("virtual", "set_offset", format!("{}\\n{}", "2026-feed", "120"))',
      ),
      icedRust,
    );
    for (const row of ['"Row 0"', '"Row 1"', '"Row 2"']) {
      assert.ok(icedRust.includes(row), `Iced output missing ${row}`);
    }

    const gpuiFiles = await gpui({ outDir: "out", format: false }).emitAppRouter(tree, {
      projectDir: "/virtual",
    });
    const gpuiRust = String(gpuiFiles[0]!.content);
    assertRustfmtValid(gpuiRust, "GPUI virtual page");
    assert.ok(gpuiRust.includes("pub virtual_2026_h_feed_scroll_offset: i32,"));
    assert.ok(gpuiRust.includes("self.virtual_2026_h_feed_scroll_offset = 120;"));
    assert.ok(
      gpuiRust.includes(
        'draki_gpui_core::PluginEvent::new("virtual", "scroll_to_index", format!("{}\\n{}\\n{}\\n{}", "2026-feed".to_string(), "25".to_string(), "center".to_string(), "smooth".to_string()))',
      ),
      gpuiRust,
    );
    assert.ok(
      gpuiRust.includes(
        'draki_gpui_core::PluginEvent::new("virtual", "set_offset", format!("{}\\n{}", "2026-feed".to_string(), "120".to_string()))',
      ),
      gpuiRust,
    );
    for (const row of ['"Row 0"', '"Row 1"', '"Row 2"']) {
      assert.ok(gpuiRust.includes(row), `GPUI output missing ${row}`);
    }
  });

  test("registers @draki/virtual compiler plugin and emits runtime-virtualized Rust for Iced, GPUI, and Web", async (t: TestContext) => {
    // 1. Verify package manifest declares compilerPlugin and engineCrates for iced, gpui, and web.
    const pkg = JSON.parse(readFileSync(join(__dirname, "..", "package.json"), "utf8")) as {
      version: string;
      draki: {
        engines: string[];
        compilerPlugin: boolean | string;
        crates: Record<string, string>;
        engineCrates: Record<string, Record<string, { version: string; features: string[] }>>;
      };
    };
    const expectedMajorMinor = pkg.version.split(".").slice(0, 2).join(".");
    assert.equal(pkg.draki.compilerPlugin, true);
    assert.deepEqual(pkg.draki.engines, ["iced", "gpui", "web"]);
    assert.equal(pkg.draki.crates["draki-plugin-virtual"], expectedMajorMinor);
    assert.deepEqual(pkg.draki.engineCrates.iced?.["draki-plugin-virtual"]?.features, ["iced"]);
    assert.deepEqual(pkg.draki.engineCrates.gpui?.["draki-plugin-virtual"]?.features, ["gpui"]);
    assert.deepEqual(pkg.draki.engineCrates.web?.["draki-plugin-virtual"]?.features, ["web"]);

    // 2. Verify auto-registration and createCompilerPlugin contract.
    assert.ok(getCompilerPlugins().some((p) => p.name === VIRTUAL_PLUGIN_NAME));
    const freshPlugin = createCompilerPlugin();
    assert.equal(freshPlugin.name, "@draki/virtual");
    assert.deepEqual(freshPlugin.supportedEngines, ["iced", "gpui", "web"]);
    const unregister = registerVirtualPlugin();
    try {
      unregister();
      assert.equal(
        getCompilerPlugins().some((p) => p.name === VIRTUAL_PLUGIN_NAME),
        false,
      );
    } finally {
      registerVirtualPlugin();
    }
    assert.equal(
      getCompilerPlugins().some((p) => p.name === VIRTUAL_PLUGIN_NAME),
      true,
    );

    // Unknown tags return undefined cleanly on all 3 emitters.
    const unknownNode: IrNode = { tag: "UnrelatedWidget", props: {}, children: [] };
    assert.equal(emitIcedVirtualNode(unknownNode, {} as EngineEmitHelpers), undefined);
    assert.equal(emitGpuiVirtualNode(unknownNode, {} as EngineEmitHelpers), undefined);
    assert.equal(emitWebVirtualNode(unknownNode, {} as EngineEmitHelpers), undefined);

    // 3. Emit full runtime-virtualized Rust across Iced, GPUI, and Web for VirtualList (vertical + horizontal),
    //    VirtualGrid, VirtualTable (sticky & non-sticky), and both int & float scroll offset states.
    const [{ iced }, { gpui }, { generateWebAppRs }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
      import("../../web-core/src/index.ts"),
    ]);

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [
        { name: "rows", rustType: "Vec<RowItem>", tsType: "readonly { name: string; role: string }[]" },
        { name: "cards", rustType: "Vec<String>", tsType: "readonly string[]" },
      ],
      methods: [],
    };

    interface RowItem {
      name: string;
      role: string;
    }

    const doc: IrDocument = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<{ rows: readonly RowItem[]; cards: readonly string[] }>(
        contract,
      );
      const feedVirt = useVirtualizer({
        id: "feed-list",
        count: 100_000,
        estimateSize: 44,
        overscan: 3,
        gap: 6,
        paddingStart: 8,
        paddingEnd: 12,
        stickyIndices: [0, 50],
      });
      const floatVirt = useVirtualizer({
        id: "float-strip",
        count: 500,
        estimateSize: 120,
        horizontal: true,
        initialOffset: 0.5,
      });

      const root = validateAndLowerNode(
        <Column style={{ width: "100%", height: "100%", gap: 12 }}>
          <VirtualList
            virtualizer={feedVirt}
            items={model.rows}
            height={420}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualList
            virtualizer={floatVirt}
            items={model.cards}
            width={640}
            height={140}
            renderItem={(card) => <Text>{card}</Text>}
          />
          <VirtualGrid
            id="cards-grid"
            items={model.cards}
            lanes={3}
            estimateSize={110}
            gap={10}
            overscan={2}
            height={360}
          >
            {(card) => <Text>{card}</Text>}
          </VirtualGrid>
          <VirtualTable
            id="sticky-table"
            items={model.rows}
            estimateRowHeight={38}
            headerHeight={42}
            stickyHeader={true}
            height={400}
            style={{ backgroundColor: "#111827", borderRadius: 8 }}
            columns={[
              { id: "name", header: "Name", width: 200, cell: (r) => r.name },
              { id: "role", header: "Role", cell: (r) => <Text>{r.role}</Text> },
            ]}
          />
          <VirtualTable
            id="plain-table"
            items={model.rows}
            estimateRowHeight={36}
            headerHeight={36}
            stickyHeader={false}
            columns={[
              { id: "name", header: "Name", cell: (r) => r.name },
            ]}
          />
        </Column>,
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const tree: AppIrTree = {
      appDir: "/virtual-runtime/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual-runtime/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          contract,
          ir: doc,
        },
      ],
    };

    const assertRustfmtValid = (code: string, label: string) => {
      const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
        input: code,
        encoding: "utf8",
      });
      if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
        t.skip(`rustfmt not installed; skipped syntax validation for ${label}`);
        return;
      }
      assert.equal(res.status, 0, `${label} failed rustfmt:\n${res.stderr ?? ""}\n--- CODE ---\n${code}`);
    };

    // --- ICED ---
    const icedFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      iced({ outDir: "out", format: false }).emitAppRouter(tree, { projectDir: "/virtual-runtime" }),
    );
    const icedRust = String(icedFiles[0]!.content);
    assertRustfmtValid(icedRust, "Iced runtime virtual page");
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_list(Some("feed-list"), &state.data.rows,'), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_list(Some("float-strip"), &state.data.cards,'), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_grid(Some("cards-grid"), &state.data.cards,'), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_table(Some("sticky-table"), Some(iced::Element::from('), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_table_measured(Some("plain-table"), None,'), icedRust);
    assert.ok(icedRust.includes(".with_viewport_size(420.0_f32)"), icedRust);
    assert.ok(icedRust.includes(".with_overscan(3)"), icedRust);
    assert.ok(icedRust.includes(".with_gap(6.0_f32)"), icedRust);
    assert.ok(icedRust.includes(".with_padding(8.0_f32, 12.0_f32)"), icedRust);
    assert.ok(icedRust.includes(".with_sticky_indices(vec![0, 50])"), icedRust);
    assert.ok(icedRust.includes(".with_horizontal(true)"), icedRust);
    assert.ok(icedRust.includes(".with_lanes(3)"), icedRust);
    assert.ok(icedRust.includes("f32::round(__scroll_offset) as i32"), icedRust);
    assert.ok(icedRust.includes("SetVirtualFloatHStripScrollOffset(__scroll_offset)"), icedRust);

    // --- GPUI ---
    const gpuiFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      gpui({ outDir: "out", format: false }).emitAppRouter(tree, { projectDir: "/virtual-runtime" }),
    );
    const gpuiRust = String(gpuiFiles[0]!.content);
    assertRustfmtValid(gpuiRust, "GPUI runtime virtual page");
    assert.ok(gpuiRust.includes('inputs.ensure_scroll_handle("page_home_feed-list", Some("feed-list"))'), gpuiRust);
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_list("feed-list", &__draki_vscroll, &(state.data.rows)[..],'), gpuiRust);
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_list("float-strip", &__draki_vscroll, &(state.data.cards)[..],'), gpuiRust);
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_grid("cards-grid", &__draki_vscroll, &(state.data.cards)[..],'), gpuiRust);
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_table("sticky-table", &__draki_vscroll, Some('), gpuiRust);
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_table("plain-table", &__draki_vscroll, None,'), gpuiRust);
    assert.ok(gpuiRust.includes(".with_sticky_indices(vec![0, 50])"), gpuiRust);
    assert.ok(gpuiRust.includes(".with_lanes(3)"), gpuiRust);
    assert.ok(gpuiRust.includes(".with_horizontal(true)"), gpuiRust);

    // --- WEB ---
    const webRust = withCompilerPlugins([virtualCompilerPlugin], () =>
      generateWebAppRs(tree, "/virtual-runtime/out"),
    );
    assertRustfmtValid(webRust, "Web runtime virtual page");
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_list("feed-list", &state.data.rows,'), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_list("float-strip", &state.data.cards,'), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_grid("cards-grid", &state.data.cards,'), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_table("sticky-table", Some('), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_table_measured("plain-table", None,'), webRust);
    assert.ok(webRust.includes(".with_viewport_size(358.0_f32)"), webRust);
    assert.ok(
      webRust.includes(".with_viewport_size((state.ui.virtual_plain_h_table_viewport_size) as f32)"),
      webRust,
    );
    assert.ok(webRust.includes("move |__scroll_offset: f32|"), webRust);
    assert.ok(webRust.includes("f32::round(__scroll_offset) as i32"), webRust);
    assert.ok(webRust.includes("SetVirtualFloatHStripScrollOffset(__scroll_offset)"), webRust);
  });

  test("uses upgraded Wave-2 EngineEmitHelpers hooks and nested <For> loop variable names when provided", () => {
    const state = createStateProxy<{ groups: { items: string[] }[] }>();
    const ir = runWithEvalContext({}, () =>
      validateAndLowerNode(
        <For each={state.groups}>
          {(group) => (
            <VirtualList id="nested-list" items={group.items} estimateSize={32} height={240}>
              {(entry) => <Text>{entry}</Text>}
            </VirtualList>
          )}
        </For>,
      ),
    );

    const nestedListNode = ir.children[0]?.kind === "node" ? ir.children[0].node : undefined;
    assert.ok(nestedListNode && nestedListNode.tag === "VirtualList");

    const calls: string[] = [];
    const mockHelpers: EngineEmitHelpers = {
      engine: "gpui",
      isRoutedPage: true,
      devtools: false,
      emitChild: () => "CHILD_FALLBACK",
      emitLoopChild: (_node, opts) => {
        calls.push(
          `emitLoopChild:${opts.itemVar}:${opts.indexVar}:${opts.itemOwned}:${opts.itemLocalBorrow}`,
        );
        return "LOOP_BODY";
      },
      emitSingleChild: () => "SINGLE",
      emitStringRefExpr: () => '""',
      emitOwnedStringExpr: () => '"".to_string()',
      emitBoolExpr: () => "false",
      emitFloatExpr: () => "CUSTOM_OFFSET_F32",
      emitStringListExpr: () => "Vec::new()",
      emitItemsSliceExpr: () => "&item.items",
      emitExpr: () => "EXPR",
      emitLength: () => undefined,
      isUnitAction: () => false,
      getLocalSetterDecl: () => ({ id: "s0", kind: "float", initial: 0 }),
      emitUnitAction: () => "MSG",
      emitEventCallback: ({ eventParam, payloadExpr }) => `move |${eventParam}: f32| Msg(${payloadExpr})`,
      allocElementId: (_prefix, explicitId) => `("${explicitId}", index)`,
      allocScrollHandleKey: (explicitId) => `&format!("page_{}_{}", "${explicitId}", index)`,
    };

    const gpuiExpr = emitGpuiVirtualNode(nestedListNode, mockHelpers);
    assert.ok(gpuiExpr);
    assert.ok(gpuiExpr.includes('inputs.ensure_scroll_handle(&format!("page_{}_{}", "nested-list", index), Some("nested-list"))'), gpuiExpr);
    assert.ok(gpuiExpr.includes('draki_plugin_virtual::gpui::virtual_list(("nested-list", index), &__draki_vscroll, &item.items,'), gpuiExpr);
    assert.ok(gpuiExpr.includes(".with_scroll_offset(CUSTOM_OFFSET_F32)"), gpuiExpr);
    assert.ok(gpuiExpr.includes("|item_1, index_1| LOOP_BODY"), gpuiExpr);
    assert.deepEqual(calls, ["emitLoopChild:item_1:index_1:false:true"]);

    calls.length = 0;
    const icedExpr = emitIcedVirtualNode(nestedListNode, { ...mockHelpers, engine: "iced" });
    assert.ok(icedExpr?.includes('draki_plugin_virtual::iced::virtual_list(Some("nested-list"), &item.items,'));
    assert.ok(icedExpr?.includes(".with_scroll_offset(CUSTOM_OFFSET_F32)"));
    assert.ok(icedExpr?.includes("|item_1, index_1| iced::Element::from(LOOP_BODY)"));
    assert.ok(icedExpr?.includes("move |__scroll_offset: f32| Msg(__scroll_offset)"));
    assert.deepEqual(calls, ["emitLoopChild:item_1:index_1:false:true"]);

    calls.length = 0;
    const webExpr = emitWebVirtualNode(nestedListNode, { ...mockHelpers, engine: "web" });
    assert.ok(webExpr?.includes('draki_plugin_virtual::web::virtual_list("nested-list", &item.items,'));
    assert.ok(webExpr?.includes(".with_scroll_offset(CUSTOM_OFFSET_F32)"));
    assert.ok(webExpr?.includes("|item_1, index_1| LOOP_BODY"));
    assert.ok(webExpr?.includes("move |__scroll_offset: f32| Msg(__scroll_offset)"));
    assert.deepEqual(calls, ["emitLoopChild:item_1:index_1:false:true"]);
  });

  test("emits valid Iced, GPUI, and Web Rust for standalone useUiState string[] virtual lists with auto-allocated scroll state", async (t: TestContext) => {
    const [{ iced }, { gpui }, { generateWebAppRs }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
      import("../../web-core/src/index.ts"),
    ]);

    const doc: IrDocument = runWithEvalContext({}, (ctx) => {
      const [items] = useUiState(["Alpha", "Beta", "Gamma"], "items");
      const root = validateAndLowerNode(
        <VirtualList id="ui-only-list" items={items} estimateSize={36} height={280}>
          {(label) => <Text>{label}</Text>}
        </VirtualList>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const tree: AppIrTree = {
      appDir: "/virtual-ui-only/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual-ui-only/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          ir: doc,
        },
      ],
    };

    const assertRustfmtValid = (code: string, label: string) => {
      const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
        input: code,
        encoding: "utf8",
      });
      if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
        t.skip(`rustfmt not installed; skipped syntax validation for ${label}`);
        return;
      }
      assert.equal(res.status, 0, `${label} failed rustfmt:\n${res.stderr ?? ""}\n--- CODE ---\n${code}`);
    };

    const icedFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      iced({ outDir: "out", format: false }).emitAppRouter(tree, { projectDir: "/virtual-ui-only" }),
    );
    const icedRust = String(icedFiles[0]!.content);
    assertRustfmtValid(icedRust, "Iced ui-only virtual list");
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_list(Some("ui-only-list"), &state.items,'), icedRust);
    assert.ok(icedRust.includes(".with_scroll_offset((state.s0) as f32)"), icedRust);

    const gpuiFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      gpui({ outDir: "out", format: false }).emitAppRouter(tree, { projectDir: "/virtual-ui-only" }),
    );
    const gpuiRust = String(gpuiFiles[0]!.content);
    assertRustfmtValid(gpuiRust, "GPUI ui-only virtual list");
    assert.ok(gpuiRust.includes('inputs.ensure_scroll_handle("page_home_ui-only-list", Some("ui-only-list"))'), gpuiRust);
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_list("ui-only-list", &__draki_vscroll, &(state.items)[..],'), gpuiRust);

    const webRust = withCompilerPlugins([virtualCompilerPlugin], () =>
      generateWebAppRs(tree, "/virtual-ui-only/out"),
    );
    assertRustfmtValid(webRust, "Web ui-only virtual list");
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_list("ui-only-list", &state.items,'), webRust);
    assert.ok(webRust.includes(".with_scroll_offset((state.s0) as f32)"), webRust);
  });

  test("emits responsive virtual_*_measured with throttling on Iced and resize callbacks on Web while preserving fixed-height emission", async (t: TestContext) => {
    const [{ iced }, { gpui }, { generateWebAppRs }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
      import("../../web-core/src/index.ts"),
    ]);

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [
        { name: "rows", rustType: "Vec<RowItem>", tsType: "readonly { name: string }[]" },
        { name: "cards", rustType: "Vec<String>", tsType: "readonly string[]" },
      ],
      methods: [],
    };

    interface RowItem {
      name: string;
    }

    const doc: IrDocument = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<{
        rows: readonly RowItem[];
        cards: readonly string[];
      }>(contract);

      const root = validateAndLowerNode(
        <Column style={{ width: "100%", height: "100%" }}>
          <VirtualList
            id="resp-list"
            items={model.rows}
            estimateSize={44}
            height="100%"
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualList
            id="resp-horiz"
            items={model.cards}
            horizontal
            estimateSize={120}
            height={140}
            renderItem={(card) => <Text>{card}</Text>}
          />
          <VirtualGrid id="resp-grid" items={model.cards} lanes={3} estimateSize={100}>
            {(card) => <Text>{card}</Text>}
          </VirtualGrid>
          <VirtualTable
            id="resp-table"
            items={model.rows}
            estimateRowHeight={38}
            headerHeight={40}
            height="100%"
            columns={[{ id: "name", header: "Name", cell: (r) => r.name }]}
          />
          <VirtualList
            id="fixed-list"
            items={model.rows}
            estimateSize={40}
            height={420}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualList
            id="unthrottled-resp"
            items={model.rows}
            estimateSize={40}
            height="100%"
            throttleScroll={false}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualList
            id="throttled-fixed"
            items={model.rows}
            estimateSize={40}
            height={420}
            throttleScroll={true}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualList
            id="throttled-resp"
            items={model.rows}
            estimateSize={40}
            height="100%"
            throttleScroll={true}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
        </Column>,
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    // Verify lowered IR attaches companion viewport state ONLY on responsive (viewportSize === 0) nodes.
    const rootChildren = doc.root.children.map((c) => {
      assert.equal(c.kind, "node");
      return c.node;
    });
    for (const idx of [0, 1, 2, 3, 5, 7]) {
      assert.equal(rootChildren[idx]!.props.viewport_size?.kind, "state");
      assert.equal(rootChildren[idx]!.props.on_viewport_resize?.kind, "local_setter");
    }
    for (const idx of [4, 6]) {
      assert.equal(rootChildren[idx]!.props.viewport_size, undefined);
      assert.equal(rootChildren[idx]!.props.on_viewport_resize, undefined);
    }

    const tree: AppIrTree = {
      appDir: "/virtual-responsive/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual-responsive/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          contract,
          ir: doc,
        },
      ],
    };

    const assertRustfmtValid = (code: string, label: string) => {
      const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
        input: code,
        encoding: "utf8",
      });
      if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
        t.skip(`rustfmt not installed; skipped syntax validation for ${label}`);
        return;
      }
      assert.equal(res.status, 0, `${label} failed rustfmt:\n${res.stderr ?? ""}\n--- CODE ---\n${code}`);
    };

    // --- ICED ---
    const icedFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      iced({ outDir: "out", format: false }).emitAppRouter(tree, { projectDir: "/virtual-responsive" }),
    );
    const icedRust = String(icedFiles[0]!.content);
    assertRustfmtValid(icedRust, "Iced responsive virtual page");
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_list_measured(Some("resp-list"),'), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_list_measured(Some("resp-horiz"),'), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_grid_measured(Some("resp-grid"),'), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_table_measured(Some("resp-table"), Some(iced::Element::from('), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_list(Some("fixed-list"), &state.data.rows,'), icedRust);
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_list_measured(Some("unthrottled-resp"), &state.data.rows,'), icedRust);
    assert.match(
      icedRust,
      /virtual_list_measured\(Some\("unthrottled-resp"\),(?:(?!should_update_virtual_window)[\s\S])*?RouteEvent::Batch\(vec!\[__draki_on_scroll\(__m\.offset\), __draki_on_vp\(__m\.viewport\)\]\)/,
    );
    assert.ok(icedRust.includes('draki_plugin_virtual::iced::virtual_list(Some("throttled-fixed"), __draki_vitems, __draki_vcfg,'), icedRust);
    assert.ok(icedRust.includes("draki_plugin_virtual::VirtualScrollMetrics"), icedRust);
    assert.ok(icedRust.includes("draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check,"), icedRust);
    assert.ok(icedRust.includes("__draki_vcfg.count = __draki_vitems.len();"), icedRust);
    assert.ok(icedRust.includes("RouteEvent::Batch(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)])"), icedRust);
    assert.ok(icedRust.includes("RouteEvent::Noop"), icedRust);
    assert.ok(icedRust.includes(".with_viewport_size((state.ui.virtual_resp_h_list_viewport_size) as f32)"), icedRust);
    assert.ok(icedRust.includes("SetVirtualRespHListViewportSize(f32::round(__viewport_size) as i32)"), icedRust);

    // Non-routed Iced mode (real layout emission through iced().emitAppRouter + rustfmt check)
    const layoutDoc: IrDocument = runWithEvalContext({}, (ctx) => {
      const [navItems] = useUiState(["Home", "Settings"], "navItems");
      const root = validateAndLowerNode(
        <Column style={{ width: "100%", height: "100%" }}>
          <VirtualList id="layout-nav" items={navItems} estimateSize={36} height="100%">
            {(label) => <Text>{label}</Text>}
          </VirtualList>
          {
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            } as unknown as JSX.Element
          }
        </Column>,
        { allowSlot: true },
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });
    const layoutTree: AppIrTree = {
      ...tree,
      layouts: [
        {
          segments: [],
          tsxPath: "/virtual-responsive/app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: [],
          parallelSlotIndices: [],
          ir: layoutDoc,
        },
      ],
      pages: [{ ...tree.pages[0]!, layoutIndices: [0] }],
    };
    const icedLayoutRust = String(
      (
        await withCompilerPlugins([virtualCompilerPlugin], () =>
          iced({ outDir: "out", format: false }).emitAppRouter(layoutTree, {
            projectDir: "/virtual-responsive",
          }),
        )
      )[0]!.content,
    );
    assertRustfmtValid(icedLayoutRust, "Iced responsive virtual layout");
    const layoutViewSection = icedLayoutRust.slice(icedLayoutRust.indexOf("fn view_layout_root"));
    assert.ok(layoutViewSection.includes('virtual_list_measured(Some("layout-nav"),'), layoutViewSection);
    assert.ok(
      layoutViewSection.includes("AppMessage::Batch(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)])"),
      layoutViewSection,
    );
    assert.ok(layoutViewSection.includes("AppMessage::Noop"), layoutViewSection);

    // --- GPUI ---
    const gpuiFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      gpui({ outDir: "out", format: false }).emitAppRouter(tree, { projectDir: "/virtual-responsive" }),
    );
    const gpuiRust = String(gpuiFiles[0]!.content);
    assertRustfmtValid(gpuiRust, "GPUI responsive virtual page");
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_list("resp-list", &__draki_vscroll, &(state.data.rows)[..],'), gpuiRust);
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_grid("resp-grid", &__draki_vscroll, &(state.data.cards)[..],'), gpuiRust);
    assert.ok(gpuiRust.includes('draki_plugin_virtual::gpui::virtual_table("resp-table", &__draki_vscroll, Some('), gpuiRust);
    assert.ok(!gpuiRust.includes("_measured("), gpuiRust);

    // --- WEB ---
    const webRust = withCompilerPlugins([virtualCompilerPlugin], () =>
      generateWebAppRs(tree, "/virtual-responsive/out"),
    );
    assertRustfmtValid(webRust, "Web responsive virtual page");
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_list_measured("resp-list", &state.data.rows,'), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_list_measured("resp-horiz", &state.data.cards,'), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_grid_measured("resp-grid", &state.data.cards,'), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_table_measured("resp-table", Some('), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_list("fixed-list", &state.data.rows,'), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_list("throttled-fixed", __draki_vitems, __draki_vcfg,'), webRust);
    assert.ok(webRust.includes('draki_plugin_virtual::web::virtual_list_measured("throttled-resp", __draki_vitems, __draki_vcfg,'), webRust);
    assert.ok(webRust.includes("move |__viewport_size: f32|"), webRust);
    assert.ok(webRust.includes("SetVirtualRespHListViewportSize(f32::round(__viewport_size) as i32)"), webRust);
    assert.ok(webRust.includes("AppMessage::Noop"), webRust);
  });

  test("emits static and dynamic BTreeMap measuredSizes across Iced, GPUI, and Web and validates inputs", async (t: TestContext) => {
    const [{ iced }, { gpui }, { generateWebAppRs }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
      import("../../web-core/src/index.ts"),
    ]);

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [
        { name: "rows", rustType: "Vec<RowItem>", tsType: "readonly { name: string }[]" },
        { name: "cards", rustType: "Vec<String>", tsType: "readonly string[]" },
        { name: "row_heights", rustType: "std::collections::BTreeMap<usize, f32>", tsType: "Readonly<Record<number, number>>" },
      ],
      methods: [],
    };

    interface RowItem {
      name: string;
    }

    const doc: IrDocument = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<{
        rows: readonly RowItem[];
        cards: readonly string[];
        rowHeights: Readonly<Record<number, number>>;
      }>(contract);

      const staticVirt = useVirtualizer({
        id: "hook-measured",
        count: 500,
        estimateSize: 40,
        measuredSizes: { 5: 120, 0: 88 },
      });
      const dynVirt = useVirtualizer({
        id: "hook-dyn-measured",
        count: 500,
        estimateSize: 40,
        measuredSizes: model.rowHeights,
      });

      const root = validateAndLowerNode(
        <Column style={{ width: "100%", height: "100%" }}>
          <VirtualList
            virtualizer={staticVirt}
            items={model.rows}
            height={400}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualGrid
            id="static-measured-grid"
            items={model.cards}
            lanes={2}
            height={360}
            measuredSizes={{ 0: 140, 3: 95.5 }}
          >
            {(card) => <Text>{card}</Text>}
          </VirtualGrid>
          <VirtualTable
            id="dyn-measured-table"
            items={model.rows}
            height={420}
            measuredSizes={model.rowHeights}
            columns={[{ id: "name", header: "Name", cell: (r) => r.name }]}
          />
          <VirtualList
            virtualizer={dynVirt}
            items={model.rows}
            height={400}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualList
            id="static-arr-measured"
            items={["A", "B", "C", "D"]}
            estimateSize={40}
            height={300}
            measuredSizes={{ 0: 120, 1: 80 }}
          >
            {(label) => <Text>{label}</Text>}
          </VirtualList>
        </Column>,
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    // Verify static-array measuredSizes applied exact sizes and total size (120 + 80 + 40 + 40 = 280).
    const staticArrNode = doc.root.children[4];
    assert.equal(staticArrNode?.kind, "node");
    assert.deepEqual(staticArrNode.node.attrs?.["data-virtual-total-size"], {
      kind: "number",
      value: 280,
    });

    const tree: AppIrTree = {
      appDir: "/virtual-measured/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual-measured/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          contract,
          ir: doc,
        },
      ],
    };

    const assertRustfmtValid = (code: string, label: string) => {
      const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
        input: code,
        encoding: "utf8",
      });
      if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
        t.skip(`rustfmt not installed; skipped syntax validation for ${label}`);
        return;
      }
      assert.equal(res.status, 0, `${label} failed rustfmt:\n${res.stderr ?? ""}\n--- CODE ---\n${code}`);
    };

    const icedFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      iced({ outDir: "out", format: false }).emitAppRouter(tree, { projectDir: "/virtual-measured" }),
    );
    const gpuiFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      gpui({ outDir: "out", format: false }).emitAppRouter(tree, { projectDir: "/virtual-measured" }),
    );
    const webRust = withCompilerPlugins([virtualCompilerPlugin], () =>
      generateWebAppRs(tree, "/virtual-measured/out"),
    );

    const targets: Array<[string, string]> = [
      ["Iced measuredSizes", String(icedFiles[0]!.content)],
      ["GPUI measuredSizes", String(gpuiFiles[0]!.content)],
      ["Web measuredSizes", webRust],
    ];
    for (const [label, rust] of targets) {
      assertRustfmtValid(rust, label);
      assert.ok(
        rust.includes(".with_measured_size(0, 88.0_f32).with_measured_size(5, 120.0_f32)"),
        `${label} missing sorted static list measuredSizes`,
      );
      assert.ok(
        rust.includes(".with_measured_size(0, 140.0_f32).with_measured_size(3, 95.5_f32)"),
        `${label} missing static grid measuredSizes`,
      );
      const dynMatches =
        rust.match(/\.with_measured_sizes\(state\.data\.row_heights\.clone\(\)\)/g) ?? [];
      assert.equal(
        dynMatches.length,
        2,
        `${label} must emit dynamic BTreeMap measuredSizes on BOTH VirtualTable and useVirtualizer VirtualList`,
      );
    }

    // Validation rejects invalid keys, non-positive / non-finite sizes, non-plain objects, and symbolic on static array.
    const state = createStateProxy<{ rows: string[]; heights: Record<number, number> }>();
    runWithEvalContext({}, () => {
      const badMaps: unknown[] = [
        { "-1": 40 },
        { "1.5": 40 },
        { abc: 40 },
        { 0: 0 },
        { 0: -12 },
        { 0: Number.NaN },
        { 0: Number.POSITIVE_INFINITY },
        [40, 80],
        42,
        null,
      ];
      for (const bad of badMaps) {
        assert.throws(
          () =>
            validateAndLowerNode(
              <VirtualList id="bad-ms" items={state.rows} height={300} measuredSizes={bad}>
                {(x) => <Text>{x}</Text>}
              </VirtualList>,
            ),
          (err: unknown) => err instanceof StaticEvalError && err.prop === "measuredSizes",
        );
      }
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList id="dyn-on-static" items={["a", "b"]} height={300} measuredSizes={state.heights}>
              {(x) => <Text>{x}</Text>}
            </VirtualList>,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "measuredSizes",
      );
      assert.throws(
        () =>
          useVirtualizer({
            id: "bad-hook-ms",
            count: 10,
            estimateSize: 40,
            measuredSizes: { 0: -1 },
          }),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "measuredSizes",
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList
              id="bad-throttle"
              items={state.rows}
              height={300}
              throttleScroll={"yes" as never}
            >
              {(x) => <Text>{x}</Text>}
            </VirtualList>,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "throttleScroll",
      );
    });
  });

  test("emits auto-measured virtual_list/grid/table Rust across GPUI, Web, and Iced for measureItems and onMeasureItem", async (t: TestContext) => {
    const [{ iced }, { gpui }, { generateWebAppRs }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
      import("../../web-core/src/index.ts"),
    ]);

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [
        { name: "rows", rustType: "Vec<RowItem>", tsType: "readonly { name: string }[]" },
        { name: "cards", rustType: "Vec<String>", tsType: "readonly string[]" },
        {
          name: "row_heights",
          rustType: "std::collections::BTreeMap<usize, f32>",
          tsType: "Readonly<Record<number, number>>",
        },
      ],
      methods: [
        {
          name: "item_measured",
          kind: "action",
          params: [{ name: "measurement", rustType: "(usize, f32)", tsType: "unknown" }],
        },
        {
          name: "ping_measured",
          kind: "action",
          params: [],
        },
      ],
    };

    interface RowItem {
      name: string;
    }

    const onItemMeasured = createContractAction<[measurement: unknown]>("ItemMeasured", {
      payload: true,
    });
    const onPingMeasured = createContractAction<[]>("PingMeasured");

    const doc: IrDocument = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<{
        rows: readonly RowItem[];
        cards: readonly string[];
        rowHeights: Readonly<Record<number, number>>;
      }>(contract);
      const [, setLastSizeFloat] = useUiState(0.5, "lastSizeFloat");
      const [, setLastSizeInt] = useUiState(0, "lastSizeInt");
      const [, setLastSizeStr] = useUiState("", "lastSizeStr");
      const [, setHasMeasured] = useUiState(false, "hasMeasured");

      const hookCacheVirt = useVirtualizer({
        id: "hook-auto-list",
        count: 500,
        estimateSize: 48,
        measureItems: true,
      });
      const hookCbVirt = useVirtualizer({
        id: "hook-cb-list",
        count: 500,
        estimateSize: 44,
        measureItems: true,
        onMeasureItem: onItemMeasured,
        measuredSizes: model.rowHeights,
      });

      const root = validateAndLowerNode(
        <Column style={{ width: "100%", height: "100%" }}>
          {/* 0: measureItems without onMeasureItem (fixed height, via hook) */}
          <VirtualList
            virtualizer={hookCacheVirt}
            items={model.rows}
            height={400}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 1: measureItems without onMeasureItem (responsive + throttled) */}
          <VirtualList
            id="cache-resp-list"
            items={model.rows}
            estimateSize={52}
            height="100%"
            measureItems={true}
            throttleScroll={true}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 2: measureItems + onMeasureItem contract action (responsive, via hook) */}
          <VirtualList
            virtualizer={hookCbVirt}
            items={model.rows}
            height="100%"
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 3: onMeasureItem without explicit measureItems (fixed height, local float setter) */}
          <VirtualList
            id="setter-float-list"
            items={model.rows}
            estimateSize={40}
            height={320}
            onMeasureItem={setLastSizeFloat}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 4: onMeasureItem local int setter + throttleScroll */}
          <VirtualList
            id="setter-int-list"
            items={model.rows}
            estimateSize={40}
            height={320}
            throttleScroll={true}
            onMeasureItem={setLastSizeInt}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 5: onMeasureItem local string setter projection */}
          <VirtualList
            id="setter-str-list"
            items={model.rows}
            estimateSize={40}
            height={320}
            onMeasureItem={setLastSizeStr}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 6: onMeasureItem local bool setter projection */}
          <VirtualList
            id="setter-bool-list"
            items={model.rows}
            estimateSize={40}
            height={320}
            onMeasureItem={setHasMeasured}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 7: VirtualGrid cache-backed (measureItems only) */}
          <VirtualGrid
            id="auto-cache-grid"
            items={model.cards}
            lanes={3}
            estimateSize={110}
            height={360}
            measureItems={true}
          >
            {(card) => <Text>{card}</Text>}
          </VirtualGrid>
          {/* 8: VirtualGrid callback-backed (measureItems + onMeasureItem) */}
          <VirtualGrid
            id="auto-cb-grid"
            items={model.cards}
            lanes={2}
            estimateSize={90}
            height="100%"
            measureItems={true}
            onMeasureItem={onItemMeasured}
          >
            {(card) => <Text>{card}</Text>}
          </VirtualGrid>
          {/* 9: VirtualTable sticky header cache-backed */}
          <VirtualTable
            id="auto-cache-table"
            items={model.rows}
            estimateRowHeight={42}
            headerHeight={40}
            height={420}
            measureItems={true}
            columns={[{ id: "name", header: "Name", cell: (r) => r.name }]}
          />
          {/* 10: VirtualTable non-sticky header callback-backed + unit action */}
          <VirtualTable
            id="auto-cb-table"
            items={model.rows}
            estimateRowHeight={38}
            headerHeight={36}
            stickyHeader={false}
            height="100%"
            measureItems={true}
            onMeasureItem={onPingMeasured}
            columns={[{ id: "name", header: "Name", cell: (r) => r.name }]}
          />
          {/* 11: Explicit measureItems={false} without onMeasureItem stays non-auto */}
          <VirtualList
            id="opt-out-list"
            items={model.rows}
            estimateSize={40}
            height={300}
            measureItems={false}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 12: Explicit measureItems={false} overrides hook-inherited onMeasureItem */}
          <VirtualList
            virtualizer={hookCbVirt}
            id="opt-out-hook-list"
            items={model.rows}
            height={300}
            measureItems={false}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          {/* 13: Explicit measureItems={false} overrides direct onMeasureItem on responsive list */}
          <VirtualList
            id="opt-out-direct-resp"
            items={model.rows}
            estimateSize={40}
            height="100%"
            measureItems={false}
            onMeasureItem={onItemMeasured}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
        </Column>,
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const tree: AppIrTree = {
      appDir: "/virtual-auto-measure/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual-auto-measure/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          contract,
          ir: doc,
        },
      ],
    };

    const assertRustfmtValid = (code: string, label: string) => {
      const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
        input: code,
        encoding: "utf8",
      });
      if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
        t.skip(`rustfmt not installed; skipped syntax validation for ${label}`);
        return;
      }
      assert.equal(res.status, 0, `${label} failed rustfmt:\n${res.stderr ?? ""}\n--- CODE ---\n${code}`);
    };

    const sliceVirtualCall = (rust: string, id: string): string => {
      const escapedId = id.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const callRe = new RegExp(
        `draki_plugin_virtual::(?:gpui|web|iced)::virtual_[a-z_]+\\((?:Some\\()?"${escapedId}"`,
      );
      const match = callRe.exec(rust);
      assert.ok(match, `Missing virtual_* call for widget id "${id}"`);
      const openParenIdx = rust.indexOf("(", match.index);
      let depth = 0;
      let inStr = false;
      let escape = false;
      for (let i = openParenIdx; i < rust.length; i++) {
        const ch = rust[i]!;
        if (inStr) {
          if (escape) {
            escape = false;
          } else if (ch === "\\") {
            escape = true;
          } else if (ch === '"') {
            inStr = false;
          }
          continue;
        }
        if (ch === '"') {
          inStr = true;
        } else if (ch === "(") {
          depth++;
        } else if (ch === ")") {
          depth--;
          if (depth === 0) {
            return rust.slice(match.index, i + 1);
          }
        }
      }
      assert.fail(`Unbalanced parentheses in virtual_* call for widget id "${id}"`);
    };

    // --- GPUI ---
    const gpuiFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      gpui({ outDir: "out", format: false }).emitAppRouter(tree, {
        projectDir: "/virtual-auto-measure",
      }),
    );
    const gpuiRust = String(gpuiFiles[0]!.content);
    assertRustfmtValid(gpuiRust, "GPUI auto-measured virtual page");
    assert.ok(
      sliceVirtualCall(gpuiRust, "hook-auto-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list_auto_measured("hook-auto-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "cache-resp-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list_auto_measured("cache-resp-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "hook-cb-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list_auto_measured("hook-cb-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "setter-float-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list_auto_measured("setter-float-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "setter-int-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list_auto_measured("setter-int-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "setter-str-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list_auto_measured("setter-str-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "setter-bool-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list_auto_measured("setter-bool-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "auto-cache-grid").startsWith(
        'draki_plugin_virtual::gpui::virtual_grid_auto_measured("auto-cache-grid", &__draki_vscroll, &(state.data.cards)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "auto-cb-grid").startsWith(
        'draki_plugin_virtual::gpui::virtual_grid_auto_measured("auto-cb-grid", &__draki_vscroll, &(state.data.cards)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "auto-cache-table").startsWith(
        'draki_plugin_virtual::gpui::virtual_table_auto_measured("auto-cache-table", &__draki_vscroll, Some(',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "auto-cb-table").startsWith(
        'draki_plugin_virtual::gpui::virtual_table_auto_measured("auto-cb-table", &__draki_vscroll, None,',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "opt-out-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list("opt-out-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "opt-out-hook-list").startsWith(
        'draki_plugin_virtual::gpui::virtual_list("opt-out-hook-list", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );
    assert.ok(
      sliceVirtualCall(gpuiRust, "opt-out-direct-resp").startsWith(
        'draki_plugin_virtual::gpui::virtual_list("opt-out-direct-resp", &__draki_vscroll, &(state.data.rows)[..],',
      ),
    );

    // --- WEB ---
    const webRust = withCompilerPlugins([virtualCompilerPlugin], () =>
      generateWebAppRs(tree, "/virtual-auto-measure/out"),
    );
    assertRustfmtValid(webRust, "Web auto-measured virtual page");
    // Exactly 4 cache-backed widgets declare thread-local VirtualItemSizeCache
    assert.equal(
      webRust.match(
        /std::thread_local! \{ static __DRAKI_VMEASURE_CACHE: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<std::cell::RefCell<draki_plugin_virtual::VirtualItemSizeCache>>>>/g,
      )?.length,
      4,
    );

    const webHookAuto = sliceVirtualCall(webRust, "hook-auto-list");
    assert.ok(
      webHookAuto.startsWith(
        'draki_plugin_virtual::web::virtual_list_with_cache("hook-auto-list", &state.data.rows,',
      ),
      webHookAuto,
    );
    assert.ok(webHookAuto.includes("__draki_vcache,"), webHookAuto);
    assert.ok(webHookAuto.includes("|_: f32| AppMessage::Noop"), webHookAuto);
    assert.ok(webHookAuto.includes("|| AppMessage::Noop,"), webHookAuto);
    assert.ok(!webHookAuto.includes("should_update_virtual_window"), webHookAuto);

    const webCacheResp = sliceVirtualCall(webRust, "cache-resp-list");
    assert.ok(
      webCacheResp.startsWith(
        'draki_plugin_virtual::web::virtual_list_with_cache("cache-resp-list", __draki_vitems, __draki_vcfg, __draki_vcache,',
      ),
      webCacheResp,
    );
    assert.ok(
      webCacheResp.includes("draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check,"),
      webCacheResp,
    );
    assert.ok(webCacheResp.includes("SetVirtualCacheHRespHListViewportSize"), webCacheResp);
    assert.ok(webCacheResp.includes("|| AppMessage::Noop,"), webCacheResp);

    const webHookCb = sliceVirtualCall(webRust, "hook-cb-list");
    assert.ok(
      webHookCb.startsWith(
        'draki_plugin_virtual::web::virtual_list_auto_measured("hook-cb-list", &state.data.rows,',
      ),
      webHookCb,
    );
    assert.ok(
      webHookCb.includes("move |__idx: usize, __size: f32| __draki_on_measure((__idx, __size))"),
      webHookCb,
    );
    assert.ok(webHookCb.includes("ItemMeasured(__measurement)"), webHookCb);
    assert.ok(webHookCb.includes("SetVirtualHookHCbHListViewportSize"), webHookCb);
    assert.ok(!webHookCb.includes("__draki_vcache"), webHookCb);

    const webSetterFloat = sliceVirtualCall(webRust, "setter-float-list");
    assert.ok(
      webSetterFloat.startsWith(
        'draki_plugin_virtual::web::virtual_list_auto_measured("setter-float-list", &state.data.rows,',
      ),
      webSetterFloat,
    );
    assert.ok(webSetterFloat.includes("SetLastSizeFloat(__measurement.1)"), webSetterFloat);
    assert.ok(webSetterFloat.includes("|_: f32| AppMessage::Noop"), webSetterFloat);
    assert.ok(!webSetterFloat.includes("should_update_virtual_window"), webSetterFloat);

    const webSetterInt = sliceVirtualCall(webRust, "setter-int-list");
    assert.ok(
      webSetterInt.startsWith(
        'draki_plugin_virtual::web::virtual_list_auto_measured("setter-int-list", __draki_vitems, __draki_vcfg,',
      ),
      webSetterInt,
    );
    assert.ok(
      webSetterInt.includes("draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check,"),
      webSetterInt,
    );
    assert.ok(webSetterInt.includes("SetLastSizeInt(f32::round(__measurement.1) as i32)"), webSetterInt);
    assert.ok(webSetterInt.includes("|_: f32| AppMessage::Noop"), webSetterInt);

    const webSetterStr = sliceVirtualCall(webRust, "setter-str-list");
    assert.ok(
      webSetterStr.startsWith(
        'draki_plugin_virtual::web::virtual_list_auto_measured("setter-str-list", &state.data.rows,',
      ),
      webSetterStr,
    );
    assert.ok(
      webSetterStr.includes('SetLastSizeStr(format!("{}:{}", __measurement.0, __measurement.1))'),
      webSetterStr,
    );

    const webSetterBool = sliceVirtualCall(webRust, "setter-bool-list");
    assert.ok(
      webSetterBool.startsWith(
        'draki_plugin_virtual::web::virtual_list_auto_measured("setter-bool-list", &state.data.rows,',
      ),
      webSetterBool,
    );
    assert.ok(webSetterBool.includes("SetHasMeasured(true)"), webSetterBool);

    const webAutoCacheGrid = sliceVirtualCall(webRust, "auto-cache-grid");
    assert.ok(
      webAutoCacheGrid.startsWith(
        'draki_plugin_virtual::web::virtual_grid_with_cache("auto-cache-grid", &state.data.cards,',
      ),
      webAutoCacheGrid,
    );
    assert.ok(webAutoCacheGrid.includes("__draki_vcache,"), webAutoCacheGrid);
    assert.ok(webAutoCacheGrid.includes("|| AppMessage::Noop,"), webAutoCacheGrid);

    const webAutoCbGrid = sliceVirtualCall(webRust, "auto-cb-grid");
    assert.ok(
      webAutoCbGrid.startsWith(
        'draki_plugin_virtual::web::virtual_grid_auto_measured("auto-cb-grid", &state.data.cards,',
      ),
      webAutoCbGrid,
    );
    assert.ok(webAutoCbGrid.includes("ItemMeasured(__measurement)"), webAutoCbGrid);
    assert.ok(webAutoCbGrid.includes("SetVirtualAutoHCbHGridViewportSize"), webAutoCbGrid);

    const webAutoCacheTable = sliceVirtualCall(webRust, "auto-cache-table");
    assert.ok(
      webAutoCacheTable.startsWith(
        'draki_plugin_virtual::web::virtual_table_with_cache("auto-cache-table", Some(',
      ),
      webAutoCacheTable,
    );
    assert.ok(webAutoCacheTable.includes("__draki_vcache,"), webAutoCacheTable);
    assert.ok(webAutoCacheTable.includes("|| AppMessage::Noop,"), webAutoCacheTable);

    const webAutoCbTable = sliceVirtualCall(webRust, "auto-cb-table");
    assert.ok(
      webAutoCbTable.startsWith(
        'draki_plugin_virtual::web::virtual_table_auto_measured("auto-cb-table", None,',
      ),
      webAutoCbTable,
    );
    assert.ok(webAutoCbTable.includes("PingMeasured"), webAutoCbTable);
    assert.ok(!webAutoCbTable.includes("ItemMeasured"), webAutoCbTable);

    const webOptOut = sliceVirtualCall(webRust, "opt-out-list");
    assert.ok(
      webOptOut.startsWith('draki_plugin_virtual::web::virtual_list("opt-out-list", &state.data.rows,'),
      webOptOut,
    );
    assert.ok(!webOptOut.includes("__draki_vcache"), webOptOut);

    const webOptOutHook = sliceVirtualCall(webRust, "opt-out-hook-list");
    assert.ok(
      webOptOutHook.startsWith(
        'draki_plugin_virtual::web::virtual_list("opt-out-hook-list", &state.data.rows,',
      ),
      webOptOutHook,
    );
    assert.ok(!webOptOutHook.includes("ItemMeasured"), webOptOutHook);
    assert.ok(!webOptOutHook.includes("__draki_vcache"), webOptOutHook);

    const webOptOutDirectResp = sliceVirtualCall(webRust, "opt-out-direct-resp");
    assert.ok(
      webOptOutDirectResp.startsWith(
        'draki_plugin_virtual::web::virtual_list_measured("opt-out-direct-resp", &state.data.rows,',
      ),
      webOptOutDirectResp,
    );
    assert.ok(!webOptOutDirectResp.includes("ItemMeasured"), webOptOutDirectResp);
    assert.ok(!webOptOutDirectResp.includes("__draki_vcache"), webOptOutDirectResp);

    // --- ICED ---
    const icedFiles = await withCompilerPlugins([virtualCompilerPlugin], () =>
      iced({ outDir: "out", format: false }).emitAppRouter(tree, {
        projectDir: "/virtual-auto-measure",
      }),
    );
    const icedRust = String(icedFiles[0]!.content);
    assertRustfmtValid(icedRust, "Iced auto-measured virtual page");
    // Exactly 4 cache-backed widgets declare thread-local VirtualItemSizeCache
    assert.equal(
      icedRust.match(
        /std::thread_local! \{ static __DRAKI_VMEASURE_CACHE: std::rc::Rc<std::cell::RefCell<draki_plugin_virtual::VirtualItemSizeCache>>/g,
      )?.length,
      4,
    );

    const icedHookAuto = sliceVirtualCall(icedRust, "hook-auto-list");
    assert.ok(
      icedHookAuto.startsWith(
        'draki_plugin_virtual::iced::virtual_list_auto_measured(Some("hook-auto-list"), __draki_vitems, __draki_vcfg,',
      ),
      icedHookAuto,
    );
    assert.ok(
      icedHookAuto.includes(
        "move |__m: draki_plugin_virtual::VirtualItemMeasurement| { if let Ok(mut __draki_c) = __draki_vcache.try_borrow_mut() { __draki_c.record(__m.index, __m.size); } RouteEvent::Noop }",
      ),
      icedHookAuto,
    );
    assert.ok(!icedHookAuto.includes("should_update_virtual_window"), icedHookAuto);

    const icedCacheResp = sliceVirtualCall(icedRust, "cache-resp-list");
    assert.ok(
      icedCacheResp.startsWith(
        'draki_plugin_virtual::iced::virtual_list_auto_measured(Some("cache-resp-list"), __draki_vitems, __draki_vcfg,',
      ),
      icedCacheResp,
    );
    assert.ok(
      icedCacheResp.includes("draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check,"),
      icedCacheResp,
    );
    assert.ok(
      icedCacheResp.includes("RouteEvent::Batch(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)])"),
      icedCacheResp,
    );
    assert.ok(icedCacheResp.includes("__draki_c.record(__m.index, __m.size); } RouteEvent::Noop"), icedCacheResp);

    const icedHookCb = sliceVirtualCall(icedRust, "hook-cb-list");
    assert.ok(
      icedHookCb.startsWith(
        'draki_plugin_virtual::iced::virtual_list_auto_measured(Some("hook-cb-list"), __draki_vitems, __draki_vcfg,',
      ),
      icedHookCb,
    );
    assert.ok(
      icedHookCb.includes("draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check,"),
      icedHookCb,
    );
    assert.ok(icedHookCb.includes("ItemMeasured(__measurement)"), icedHookCb);
    assert.ok(!icedHookCb.includes("__draki_vcache"), icedHookCb);

    const icedSetterFloat = sliceVirtualCall(icedRust, "setter-float-list");
    assert.ok(
      icedSetterFloat.startsWith(
        'draki_plugin_virtual::iced::virtual_list_auto_measured(Some("setter-float-list"), &state.data.rows,',
      ),
      icedSetterFloat,
    );
    assert.ok(icedSetterFloat.includes("SetLastSizeFloat(__measurement.size)"), icedSetterFloat);
    assert.ok(!icedSetterFloat.includes("should_update_virtual_window"), icedSetterFloat);

    const icedSetterInt = sliceVirtualCall(icedRust, "setter-int-list");
    assert.ok(
      icedSetterInt.startsWith(
        'draki_plugin_virtual::iced::virtual_list_auto_measured(Some("setter-int-list"), __draki_vitems, __draki_vcfg,',
      ),
      icedSetterInt,
    );
    assert.ok(
      icedSetterInt.includes("draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check,"),
      icedSetterInt,
    );
    assert.ok(
      icedSetterInt.includes("SetLastSizeInt(f32::round(__measurement.size) as i32)"),
      icedSetterInt,
    );

    const icedSetterStr = sliceVirtualCall(icedRust, "setter-str-list");
    assert.ok(
      icedSetterStr.startsWith(
        'draki_plugin_virtual::iced::virtual_list_auto_measured(Some("setter-str-list"), &state.data.rows,',
      ),
      icedSetterStr,
    );
    assert.ok(
      icedSetterStr.includes('SetLastSizeStr(format!("{}:{}", __measurement.index, __measurement.size))'),
      icedSetterStr,
    );

    const icedSetterBool = sliceVirtualCall(icedRust, "setter-bool-list");
    assert.ok(
      icedSetterBool.startsWith(
        'draki_plugin_virtual::iced::virtual_list_auto_measured(Some("setter-bool-list"), &state.data.rows,',
      ),
      icedSetterBool,
    );
    assert.ok(icedSetterBool.includes("SetHasMeasured(true)"), icedSetterBool);

    const icedAutoCacheGrid = sliceVirtualCall(icedRust, "auto-cache-grid");
    assert.ok(
      icedAutoCacheGrid.startsWith(
        'draki_plugin_virtual::iced::virtual_grid_auto_measured(Some("auto-cache-grid"), __draki_vitems, __draki_vcfg,',
      ),
      icedAutoCacheGrid,
    );
    assert.ok(icedAutoCacheGrid.includes("__draki_c.record(__m.index, __m.size); } RouteEvent::Noop"), icedAutoCacheGrid);

    const icedAutoCbGrid = sliceVirtualCall(icedRust, "auto-cb-grid");
    assert.ok(
      icedAutoCbGrid.startsWith(
        'draki_plugin_virtual::iced::virtual_grid_auto_measured(Some("auto-cb-grid"), __draki_vitems, __draki_vcfg,',
      ),
      icedAutoCbGrid,
    );
    assert.ok(icedAutoCbGrid.includes("ItemMeasured(__measurement)"), icedAutoCbGrid);

    const icedAutoCacheTable = sliceVirtualCall(icedRust, "auto-cache-table");
    assert.ok(
      icedAutoCacheTable.startsWith(
        'draki_plugin_virtual::iced::virtual_table_auto_measured(Some("auto-cache-table"), Some(iced::Element::from(',
      ),
      icedAutoCacheTable,
    );
    assert.ok(icedAutoCacheTable.includes("__draki_c.record(__m.index, __m.size); } RouteEvent::Noop"), icedAutoCacheTable);

    const icedAutoCbTable = sliceVirtualCall(icedRust, "auto-cb-table");
    assert.ok(
      icedAutoCbTable.startsWith(
        'draki_plugin_virtual::iced::virtual_table_auto_measured(Some("auto-cb-table"), None,',
      ),
      icedAutoCbTable,
    );
    assert.ok(icedAutoCbTable.includes("PingMeasured"), icedAutoCbTable);
    assert.ok(!icedAutoCbTable.includes("ItemMeasured"), icedAutoCbTable);

    const icedOptOut = sliceVirtualCall(icedRust, "opt-out-list");
    assert.ok(
      icedOptOut.startsWith(
        'draki_plugin_virtual::iced::virtual_list(Some("opt-out-list"), &state.data.rows,',
      ),
      icedOptOut,
    );

    const icedOptOutHook = sliceVirtualCall(icedRust, "opt-out-hook-list");
    assert.ok(
      icedOptOutHook.startsWith(
        'draki_plugin_virtual::iced::virtual_list(Some("opt-out-hook-list"), &state.data.rows,',
      ),
      icedOptOutHook,
    );
    assert.ok(!icedOptOutHook.includes("ItemMeasured"), icedOptOutHook);
    assert.ok(!icedOptOutHook.includes("__draki_vcache"), icedOptOutHook);

    const icedOptOutDirectResp = sliceVirtualCall(icedRust, "opt-out-direct-resp");
    assert.ok(
      icedOptOutDirectResp.startsWith(
        'draki_plugin_virtual::iced::virtual_list_measured(Some("opt-out-direct-resp"), __draki_vitems, __draki_vcfg,',
      ),
      icedOptOutDirectResp,
    );
    assert.ok(!icedOptOutDirectResp.includes("ItemMeasured"), icedOptOutDirectResp);
    assert.ok(!icedOptOutDirectResp.includes("__draki_vcache"), icedOptOutDirectResp);

    // Non-routed Iced layout with measureItems: true uses AppMessage::Noop / AppMessage::Batch
    const layoutDoc: IrDocument = runWithEvalContext({}, (ctx) => {
      const [navItems] = useUiState(["Home", "Docs"], "navItems");
      const root = validateAndLowerNode(
        <Column style={{ width: "100%", height: "100%" }}>
          <VirtualList id="layout-auto" items={navItems} estimateSize={36} height="100%" measureItems={true}>
            {(label) => <Text>{label}</Text>}
          </VirtualList>
          {
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            } as unknown as JSX.Element
          }
        </Column>,
        { allowSlot: true },
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });
    const layoutTree: AppIrTree = {
      ...tree,
      layouts: [
        {
          segments: [],
          tsxPath: "/virtual-auto-measure/app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: [],
          parallelSlotIndices: [],
          ir: layoutDoc,
        },
      ],
      pages: [{ ...tree.pages[0]!, layoutIndices: [0] }],
    };
    const icedLayoutRust = String(
      (
        await withCompilerPlugins([virtualCompilerPlugin], () =>
          iced({ outDir: "out", format: false }).emitAppRouter(layoutTree, {
            projectDir: "/virtual-auto-measure",
          }),
        )
      )[0]!.content,
    );
    assertRustfmtValid(icedLayoutRust, "Iced auto-measured virtual layout");
    const layoutViewSection = icedLayoutRust.slice(icedLayoutRust.indexOf("fn view_layout_root"));
    assert.ok(
      layoutViewSection.includes('virtual_list_auto_measured(Some("layout-auto"),'),
      layoutViewSection,
    );
    assert.ok(
      layoutViewSection.includes("__draki_c.record(__m.index, __m.size); } AppMessage::Noop"),
      layoutViewSection,
    );
    assert.ok(
      layoutViewSection.includes(
        "AppMessage::Batch(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)])",
      ),
      layoutViewSection,
    );
  });
});
