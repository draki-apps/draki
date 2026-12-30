/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  Button,
  Column,
  Text,
  createStateProxy,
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
  stickyRangeExtractor,
  useVirtualizer,
  type ScrollAdjustment,
  type ScrollDirection,
  type ScrollTarget,
  type VirtualItem,
  type Virtualizer,
} from "../src/index.ts";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const FEATURE_PATH = resolve(__dirname, "../../../tests/bdd/features/10_virtual_list.feature");

interface VirtualBddWorld {
  virtualizer?: Virtualizer;
  anchorScreenPos?: number;
  lastAdjustment?: ScrollAdjustment | null;
  lastScrollTarget?: ScrollTarget;
  offsetBeforeAuto?: number;
  computedItems?: VirtualItem[];
  masonryHeights?: number[];
  directionAfterForward?: ScrollDirection | null;
  directionAfterBackward?: ScrollDirection | null;
  componentFactory?: () => IrNode;
  loweredIr?: IrNode;
}

function getChildNode(parent: IrNode, idx: number): IrNode {
  const child = parent.children[idx];
  assert.ok(child && child.kind === "node", `expected child ${idx} of <${parent.tag}> to be an IrNode`);
  return child.node;
}

function executeStep(world: VirtualBddWorld, step: BddStep): void {
  switch (step.text) {
    case "a virtualizer configured with 100000 items of estimated size 40, viewport size 400, and overscan 2": {
      world.virtualizer = createVirtualizer({
        count: 100_000,
        estimateSize: () => 40,
        viewportSize: 400,
        overscan: 2,
      });
      return;
    }

    case "the scroll offset is set to 2000000": {
      world.virtualizer!.setScrollOffset(2_000_000);
      return;
    }

    case "the total scrollable size is 4000000": {
      assert.equal(world.virtualizer!.getTotalSize(), 4_000_000);
      return;
    }

    case "the visible range spans indices 50000 through 50009": {
      assert.deepEqual(world.virtualizer!.calculateRange(), {
        startIndex: 50_000,
        endIndex: 50_009,
        overscan: 2,
        count: 100_000,
      });
      return;
    }

    case "get_virtual_items returns exactly 14 items covering indices 49998 through 50011": {
      const items = world.virtualizer!.getVirtualItems();
      assert.equal(items.length, 14);
      assert.deepEqual(
        items.map((i) => i.index),
        Array.from({ length: 14 }, (_, k) => 49_998 + k),
      );
      assert.equal(items[0]!.start, 49_998 * 40);
      assert.equal(items[13]!.end, 50_012 * 40);
      return;
    }

    case "a virtualizer with 100 items of estimated size 50, viewport size 300, and scroll offset 500": {
      const v = createVirtualizer({
        count: 100,
        estimateSize: () => 50,
        viewportSize: 300,
        overscan: 0,
        initialOffset: 500,
      });
      const first = v.getVirtualItems()[0]!;
      assert.equal(first.index, 10);
      world.anchorScreenPos = first.start - v.getScrollOffset();
      world.virtualizer = v;
      return;
    }

    case "item 3 before the viewport is measured at size 110": {
      world.lastAdjustment = world.virtualizer!.measureElement(3, 110);
      return;
    }

    case "downstream item offsets shift forward by 60": {
      const v = world.virtualizer!;
      assert.equal(v.getTotalSize(), 5_060);
      const first = v.getVirtualItems()[0]!;
      assert.equal(first.index, 10);
      assert.equal(first.start, 560);
      return;
    }

    case "measure_element returns a scroll adjustment of +60 moving scroll offset from 500 to 560": {
      assert.deepEqual(world.lastAdjustment, {
        index: 3,
        delta: 60,
        sizeDelta: 60,
        previousOffset: 500,
        newOffset: 560,
      });
      assert.equal(world.virtualizer!.getScrollOffset(), 560);
      return;
    }

    case "visible items preserve their exact screen position relative to scroll offset": {
      const v = world.virtualizer!;
      const first = v.getVirtualItems()[0]!;
      assert.equal(first.index, 10);
      assert.equal(first.start - v.getScrollOffset(), world.anchorScreenPos);
      return;
    }

    case "item 20 after the viewport is measured at size 90": {
      world.lastAdjustment = world.virtualizer!.measureElement(20, 90);
      return;
    }

    case "measure_element returns no scroll adjustment and scroll offset remains 560": {
      assert.equal(world.lastAdjustment, null);
      assert.equal(world.virtualizer!.getScrollOffset(), 560);
      return;
    }

    case "measure resets all measurements": {
      world.virtualizer!.measure();
      return;
    }

    case "total scrollable size returns to 5000": {
      assert.equal(world.virtualizer!.getTotalSize(), 5_000);
      return;
    }

    case "a virtualizer with 100 items of size 50, gap 10, padding start 20, padding end 30, and viewport size 300": {
      world.virtualizer = createVirtualizer({
        count: 100,
        estimateSize: () => 50,
        gap: 10,
        paddingStart: 20,
        paddingEnd: 30,
        viewportSize: 300,
      });
      return;
    }

    case 'scrollToIndex is invoked for index 20 with alignment "start"': {
      world.lastScrollTarget = world.virtualizer!.scrollToIndex(20, { align: "start" });
      return;
    }

    case "the resolved scroll target offset places item 20 at padding start": {
      // Item 20 start = 20 + 20 * 60 = 1220; offset = 1220 - 20 = 1200.
      assert.equal(world.lastScrollTarget?.align, "start");
      assert.equal(world.lastScrollTarget?.offset, 1_200);
      return;
    }

    case 'scrollToIndex is invoked for index 20 with alignment "center"': {
      world.lastScrollTarget = world.virtualizer!.scrollToIndex(20, { align: "center" });
      return;
    }

    case "the resolved scroll target offset centers item 20 inside the 300px viewport": {
      // Item 20 is [1220, 1270], center = 1245; viewport half = 150 -> 1095.
      assert.equal(world.lastScrollTarget?.align, "center");
      assert.equal(world.lastScrollTarget?.offset, 1_095);
      return;
    }

    case 'scrollToIndex is invoked for index 20 with alignment "end"': {
      world.lastScrollTarget = world.virtualizer!.scrollToIndex(20, { align: "end" });
      return;
    }

    case "the resolved scroll target offset aligns item 20 bottom with padding end": {
      // Item 20 end = 1270; offset = 1270 + 30 - 300 = 1000.
      assert.equal(world.lastScrollTarget?.align, "end");
      assert.equal(world.lastScrollTarget?.offset, 1_000);
      return;
    }

    case 'scrollToIndex is invoked with alignment "auto" for an item already fully visible': {
      world.offsetBeforeAuto = world.virtualizer!.getScrollOffset();
      world.lastScrollTarget = world.virtualizer!.scrollToIndex(20, { align: "auto" });
      return;
    }

    case "the scroll offset remains unchanged": {
      assert.equal(world.lastScrollTarget?.offset, world.offsetBeforeAuto);
      assert.equal(world.virtualizer!.getScrollOffset(), world.offsetBeforeAuto);
      return;
    }

    case "a virtualizer configured with 3 lanes, gap 8, viewport size 400, and variable item heights": {
      const heights = [220, 60, 80, 50, 70, 90, 100, 100];
      world.masonryHeights = heights;
      world.virtualizer = createVirtualizer({
        count: heights.length,
        estimateSize: (idx) => heights[idx]!,
        lanes: 3,
        gap: 8,
        viewportSize: 400,
        overscan: 0,
      });
      return;
    }

    case "virtual items are computed": {
      world.computedItems = world.virtualizer!.getVirtualItems();
      return;
    }

    case "each item is placed into the shortest available lane": {
      const items = world.computedItems!;
      assert.equal(items.length, world.masonryHeights!.length);
      const laneEnds = [0, 0, 0];
      const laneCounts = [0, 0, 0];
      for (const item of items) {
        let expectedLane = 0;
        for (let lane = 1; lane < 3; lane++) {
          if (laneEnds[lane]! < laneEnds[expectedLane]!) {
            expectedLane = lane;
          }
        }
        const expectedStart = laneCounts[expectedLane] === 0 ? 0 : laneEnds[expectedLane]! + 8;
        assert.equal(item.lane, expectedLane, `item ${item.index} lane`);
        assert.equal(item.start, expectedStart, `item ${item.index} start`);
        laneEnds[expectedLane] = item.end;
        laneCounts[expectedLane] = laneCounts[expectedLane]! + 1;
      }
      return;
    }

    case "tall items from earlier indices remain visible while their end exceeds scroll offset": {
      const v = world.virtualizer!;
      v.setViewportSize(120);
      v.setScrollOffset(120);
      const indexes = v.getVirtualIndexes();
      assert.ok(indexes.includes(0), `tall item 0 [0, 220] must stay visible, got ${indexes}`);
      assert.ok(!indexes.includes(1) && !indexes.includes(2));
      return;
    }

    case "measuring an earlier item incrementally reflows downstream lane assignments": {
      const v = world.virtualizer!;
      v.setScrollOffset(0);
      v.setViewportSize(400);
      assert.equal(v.getVirtualItems()[3]!.lane, 1);
      v.measureElement(0, 40);
      const reflowed = v.getVirtualItems();
      assert.equal(reflowed[3]!.lane, 0);
      assert.equal(reflowed[3]!.start, 48);
      return;
    }

    case "a virtualizer with 200 items of size 40, viewport size 200, overscan 1, and StickyRangeExtractor pinning indices 0 and 50": {
      world.virtualizer = createVirtualizer({
        count: 200,
        estimateSize: () => 40,
        viewportSize: 200,
        overscan: 1,
        rangeExtractor: stickyRangeExtractor([50, 0, 50]),
      });
      return;
    }

    case "the scroll offset is set to 4000": {
      world.virtualizer!.setScrollOffset(4_000);
      return;
    }

    case "get_virtual_items includes pinned sticky indices 0 and 50 alongside the overscanned window": {
      const indexes = world.virtualizer!.getVirtualItems().map((i) => i.index);
      assert.deepEqual(indexes, [0, 50, 99, 100, 101, 102, 103, 104, 105]);
      return;
    }

    case "returned indices are strictly sorted and deduplicated": {
      const indexes = world.virtualizer!.getVirtualIndexes();
      for (let i = 1; i < indexes.length; i++) {
        assert.ok(indexes[i - 1]! < indexes[i]!);
      }
      world.virtualizer!.setScrollOffset(2_000);
      const dedup = world.virtualizer!.getVirtualIndexes();
      assert.deepEqual(dedup, [0, 49, 50, 51, 52, 53, 54, 55]);
      return;
    }

    case "a horizontal virtualizer with 500 items of size 120, gap 8, and viewport size 600": {
      world.virtualizer = createVirtualizer({
        count: 500,
        estimateSize: () => 120,
        horizontal: true,
        gap: 8,
        viewportSize: 600,
        overscan: 1,
      });
      return;
    }

    case "the scroll offset advances from 0 to 1280 and then returns to 640": {
      const v = world.virtualizer!;
      v.setScrollOffset(1_280);
      world.directionAfterForward = v.getScrollDirection();
      v.setScrollOffset(640);
      world.directionAfterBackward = v.getScrollDirection();
      world.computedItems = v.getVirtualItems();
      return;
    }

    case "scroll direction updates to forward and then backward": {
      assert.equal(world.directionAfterForward, "forward");
      assert.equal(world.directionAfterBackward, "backward");
      return;
    }

    case "virtual items reflect horizontal coordinates along the x-axis": {
      assert.equal(world.virtualizer!.options.horizontal, true);
      const item5 = world.computedItems!.find((i) => i.index === 5);
      assert.ok(item5, "item 5 must be visible at x=640");
      assert.equal(item5.start, 640);
      assert.equal(item5.end, 760);
      assert.equal(item5.size, 120);
      return;
    }

    case "a Draki component calling useVirtualizer and rendering VirtualList, VirtualGrid, and VirtualTable": {
      interface RowData {
        name: string;
        role: string;
      }
      const state = createStateProxy<{ rows: RowData[]; cards: string[] }>();
      world.componentFactory = () =>
        runWithEvalContext({}, () => {
          const [jumpIdx] = useUiState(40, "jumpIdx");
          const v = useVirtualizer({
            id: "feed",
            count: 1_000,
            estimateSize: 50,
            overscan: 1,
            gap: 4,
          });
          return validateAndLowerNode(
            <Column>
              <VirtualList
                virtualizer={v}
                items={state.rows}
                height={300}
                renderItem={(row) => <Text>{row.name}</Text>}
              />
              <VirtualGrid id="cards-grid" items={state.cards} lanes={3} gap={8} height={300}>
                {(card) => <Text>{card}</Text>}
              </VirtualGrid>
              <VirtualTable
                id="users-table"
                items={state.rows}
                estimateRowHeight={36}
                headerHeight={40}
                height={360}
                columns={[
                  { id: "name", header: "Name", width: 160, cell: (r) => r.name },
                  { id: "role", header: "Role", cell: (r) => <Text>{r.role}</Text> },
                ]}
              />
              <Button onClick={v.scrollToIndex(jumpIdx, { align: "start", behavior: "smooth" })}>
                Scroll Index
              </Button>
              <Button onClick={v.scrollToOffset(500, { align: "start" })}>Scroll Offset</Button>
              <Button onClick={v.setScrollOffset(1000)}>Set Offset</Button>
              <Button onClick={v.setViewportSize(500)}>Set Viewport</Button>
              <Button onClick={v.setCount(100)}>Set Count</Button>
              <Button onClick={v.measureItem(5, 110)}>Measure</Button>
              <Button onClick={v.resetMeasurements()}>Reset</Button>
            </Column>,
          );
        });
      return;
    }

    case "the component is evaluated and lowered via @draki/core": {
      assert.ok(world.componentFactory);
      world.loweredIr = world.componentFactory();
      return;
    }

    case "VirtualList, VirtualGrid, and VirtualTable lower to canonical ScrollArea, Container, Column, Row, and For IR nodes with data-virtual-* metadata": {
      const root = world.loweredIr!;
      assert.equal(root.tag, "Column");

      // 0: Dynamic VirtualList lowers to plugin-owned VirtualList IR node with virtual_spec, scroll state, and <For> child
      const listNode = getChildNode(root, 0);
      assert.equal(listNode.tag, "VirtualList");
      assert.deepEqual(listNode.props.id, { kind: "string", value: "feed" });
      assert.deepEqual(listNode.props.virtual_spec, {
        kind: "plugin_data",
        plugin: "virtual",
        type: "virtual_list",
        data: {
          id: "feed",
          estimateSize: 50,
          overscan: 1,
          horizontal: false,
          gap: 4,
          paddingStart: 0,
          paddingEnd: 0,
          lanes: 1,
          viewportSize: 300,
          stickyIndices: [],
        },
      });
      assert.deepEqual(listNode.props.items, { kind: "state", path: ["rows"] });
      assert.deepEqual(listNode.props.scroll_offset, {
        kind: "state",
        path: ["virtual_feed_scroll_offset"],
        source: "ui",
      });
      assert.deepEqual(listNode.props.on_scroll, {
        kind: "local_setter",
        field: "virtual_feed_scroll_offset",
        valueKind: "number",
      });
      assert.ok(listNode.debug?.dataAttrs?.includes("virtual-id"));
      assert.ok(listNode.debug?.dataAttrs?.includes("virtual-kind"));
      assert.deepEqual(listNode.attrs?.["data-virtual-id"], { kind: "string", value: "feed" });
      assert.equal(getChildNode(listNode, 0).tag, "For");

      // 1: Dynamic VirtualGrid lowers to plugin-owned VirtualGrid IR node with lanes + virtual-* metadata + <For>
      const gridNode = getChildNode(root, 1);
      assert.equal(gridNode.tag, "VirtualGrid");
      assert.deepEqual(gridNode.props.virtual_spec, {
        kind: "plugin_data",
        plugin: "virtual",
        type: "virtual_grid",
        data: {
          id: "cards-grid",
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
      assert.ok(gridNode.debug?.dataAttrs?.includes("virtual-id"));
      assert.ok(gridNode.debug?.dataAttrs?.includes("virtual-lanes"));
      assert.equal(getChildNode(gridNode, 0).tag, "For");

      // 2: Dynamic VirtualTable lowers to plugin-owned VirtualTable IR node with Row header + virtual-* metadata + <For>
      const tableNode = getChildNode(root, 2);
      assert.equal(tableNode.tag, "VirtualTable");
      assert.deepEqual(tableNode.props.virtual_spec, {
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
          viewportSize: 320,
          stickyIndices: [],
          stickyHeader: true,
        },
      });
      assert.ok(tableNode.debug?.dataAttrs?.includes("virtual-id"));
      assert.ok(tableNode.debug?.dataAttrs?.includes("virtual-kind"));
      assert.ok(tableNode.props.header && tableNode.props.header.kind === "node");
      assert.equal(tableNode.props.header.node.tag, "Row");
      assert.equal(getChildNode(tableNode, 0).tag, "For");
      return;
    }

    case 'useVirtualizer actions emit plugin_effect operations targeting plugin "virtual"': {
      const root = world.loweredIr!;
      const expectedCommands = [
        "scroll_to_index",
        "scroll_to_offset",
        "set_offset",
        "set_viewport",
        "set_count",
        "measure_item",
        "reset_measurements",
      ];
      for (let i = 0; i < expectedCommands.length; i++) {
        const btn = getChildNode(root, 3 + i);
        assert.equal(btn.tag, "Button");
        const onPress = btn.props.on_press;
        assert.ok(onPress && onPress.kind === "local_action");
        const effect = onPress.ops.find((op) => op.op === "plugin_effect");
        assert.ok(effect && effect.op === "plugin_effect");
        assert.equal(effect.plugin, "virtual");
        assert.equal(effect.command, expectedCommands[i]);
      }
      return;
    }

    case "VirtualPlugin processes scroll_to_index, scroll_to_offset, set_offset, set_viewport, set_count, measure_item, and reset_measurements events on AppLifecycle": {
      // Verify exact argument wire contracts emitted by TS for all 7 VirtualPlugin commands.
      const root = world.loweredIr!;
      const getEffect = (btnIdx: number) => {
        const onPress = getChildNode(root, btnIdx).props.on_press;
        assert.ok(onPress && onPress.kind === "local_action");
        const op = onPress.ops.find((entry) => entry.op === "plugin_effect");
        assert.ok(op && op.op === "plugin_effect");
        return op;
      };
      assert.deepEqual(getEffect(3).args, [
        { kind: "string", value: "feed" },
        { kind: "state", field: "jump_idx" },
        { kind: "string", value: "start" },
        { kind: "string", value: "smooth" },
      ]);
      assert.deepEqual(getEffect(4).args, [
        { kind: "string", value: "feed" },
        { kind: "number", value: 500 },
        { kind: "string", value: "start" },
        { kind: "string", value: "auto" },
      ]);
      assert.deepEqual(getEffect(5).args, [
        { kind: "string", value: "feed" },
        { kind: "number", value: 1000 },
      ]);
      assert.deepEqual(getEffect(6).args, [
        { kind: "string", value: "feed" },
        { kind: "number", value: 500 },
      ]);
      assert.deepEqual(getEffect(7).args, [
        { kind: "string", value: "feed" },
        { kind: "number", value: 100 },
      ]);
      assert.deepEqual(getEffect(8).args, [
        { kind: "string", value: "feed" },
        { kind: "number", value: 5 },
        { kind: "number", value: 110 },
      ]);
      assert.deepEqual(getEffect(9).args, [{ kind: "string", value: "feed" }]);
      return;
    }

    default:
      throw new Error(`Unmatched TypeScript BDD step on line ${step.line}: ${step.text}`);
  }
}

defineFeatureSuite<VirtualBddWorld>(FEATURE_PATH, () => ({}), executeStep, undefined, {
  tag: "ts",
});
