/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test, type TestContext } from "node:test";
import {
  Button,
  Column,
  StaticEvalError,
  Text,
  createStateProxy,
  renderIrToXml,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  type IrNode,
} from "@draki/core";
import {
  VirtualGrid,
  VirtualList,
  VirtualTable,
  createVirtualizer,
  defaultRangeExtractor,
  stickyRangeExtractor,
  useVirtualizer,
} from "../src/index.ts";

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
    assert.equal(result.anonId, "virtual");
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

    // 0: Symbolic VirtualList lowers to ScrollArea -> Container -> Column -> For
    const symList = getChildNode(ir, 0);
    assert.equal(symList.tag, "ScrollArea");
    assert.deepEqual(symList.props.id, { kind: "string", value: "rows-list" });
    assert.ok(symList.debug?.dataAttrs?.includes("virtual-id"));
    assert.ok(symList.debug?.dataAttrs?.includes("virtual-kind"));
    assert.ok(symList.debug?.dataAttrs?.includes("virtual-overscan"));
    const symViewport = getChildNode(symList, 0);
    assert.equal(symViewport.tag, "Container");
    const symTrack = getChildNode(symViewport, 0);
    assert.equal(symTrack.tag, "Column");
    assert.deepEqual(symTrack.props.spacing, { kind: "number", value: 6 });
    assert.equal(getChildNode(symTrack, 0).tag, "For");

    // 1: 100,000-item static VirtualList windows to sticky[0] + exact 49_999..=50_010
    const staticList = getChildNode(ir, 1);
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

    // 2: Horizontal VirtualList uses Row track
    const horizList = getChildNode(ir, 2);
    assert.equal(getChildNode(getChildNode(horizList, 0), 0).tag, "Row");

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

    // 4: VirtualTable with stickyHeader={false} places header inside ScrollArea track above <For>
    const tableWrapper = getChildNode(ir, 4);
    assert.equal(tableWrapper.tag, "Container");
    assert.deepEqual(tableWrapper.props.radius, { kind: "number", value: 8 });
    const bodyScroll = getChildNode(tableWrapper, 0);
    assert.equal(bodyScroll.tag, "ScrollArea");
    const bodyTrack = getChildNode(getChildNode(bodyScroll, 0), 0);
    assert.equal(bodyTrack.tag, "Column");
    const headerRow = getChildNode(bodyTrack, 0);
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
    const bodyFor = getChildNode(bodyTrack, 1);
    assert.equal(bodyFor.tag, "For");
    // Verify cell[0] auto-wrapped bare binding in <Text>, cell[1] did NOT double-wrap <Text>, cell[2] null is empty
    const bodyRowTemplate = getChildNode(bodyFor, 0);
    assert.equal(getChildNode(getChildNode(bodyRowTemplate, 0), 0).tag, "Text");
    assert.equal(getChildNode(getChildNode(bodyRowTemplate, 1), 0).tag, "Text");
    assert.equal(getChildNode(bodyRowTemplate, 2).children.length, 0);

    // 5: Symbolic VirtualGrid lowers to wrapped Row -> For
    const symGrid = getChildNode(ir, 5);
    const symGridTrack = getChildNode(getChildNode(symGrid, 0), 0);
    assert.equal(symGridTrack.tag, "Row");
    assert.deepEqual(symGridTrack.props.wrap, { kind: "boolean", value: true });
    assert.equal(getChildNode(symGridTrack, 0).tag, "For");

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
    assert.match(xml, /<ScrollArea[^>]*id="rows-list"/);
    assert.match(xml, /<ScrollArea[^>]*id="users-table"/);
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
        'draki_runtime::PluginEvent::new("virtual", "scroll_to_index", format!("{}\\n{}\\n{}\\n{}", "2026-feed".to_string(), "25".to_string(), "center".to_string(), "smooth".to_string()))',
      ),
      icedRust,
    );
    assert.ok(
      icedRust.includes(
        'draki_runtime::PluginEvent::new("virtual", "set_offset", format!("{}\\n{}", "2026-feed".to_string(), "120".to_string()))',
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
});
