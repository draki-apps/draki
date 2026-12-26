import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  Column,
  Container,
  Row,
  StaticEvalError,
  Text,
  createContractAction,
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
import { generateWebAppRs } from "@draki/web-core";
import {
  DndContext,
  DragHandle,
  DragOverlay,
  Draggable,
  Droppable,
  SortableContext,
  SortableItem,
  closestCorners,
  createSnapModifier,
  dndCompilerPlugin,
  emitWebDndNode,
  keyboardSensor,
  pointerSensor,
  restrictToVerticalAxis,
  verticalListSortingStrategy,
} from "../src/index.ts";
import {
  emitAutoScrollRust,
  emitDragDataRust,
  emitModifiersRust,
  emitSensorsRust,
  formatRustFloat,
  readPluginData,
} from "../src/emit_shared.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(
      `rustfmt is required to verify generated Rust syntax, but failed to execute: ${res.error.message}`,
    );
  }
  assert.equal(
    res.status,
    0,
    `Generated Rust failed rustfmt syntax check:\n${res.stderr}\n--- CODE ---\n${code}`,
  );
}

function buildSinglePageTree(doc: IrDocument, contract?: RustContractSpec): AppIrTree {
  return {
    appDir: "/tmp/draki-dnd-web-emit/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: doc.source,
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: [],
        ...(contract ? { contract } : {}),
        ir: doc,
      },
    ],
  };
}

describe("@draki/dnd emit_shared float, integer, and plugin_data formatting", () => {
  test("formatRustFloat handles integers, decimals, scientific notation, f32::MAX boundary, -0, NaN, and Infinity", () => {
    assert.equal(formatRustFloat(0), "0.0_f32");
    assert.equal(formatRustFloat(-0), "0.0_f32");
    assert.equal(formatRustFloat(42), "42.0_f32");
    assert.equal(formatRustFloat(0.35), "0.35_f32");
    assert.equal(formatRustFloat(-12.5), "-12.5_f32");
    assert.equal(formatRustFloat(1e21), "1e+21_f32");
    assert.equal(formatRustFloat(1e-7), "1e-7_f32");
    assert.equal(formatRustFloat(3.4028234e38), "3.4028234e+38_f32");
    assert.equal(formatRustFloat(3.4028236e38), "f32::INFINITY");
    assert.equal(formatRustFloat(-3.4028236e38), "f32::NEG_INFINITY");
    assert.equal(formatRustFloat(1e40), "f32::INFINITY");
    assert.equal(formatRustFloat(-1e40), "f32::NEG_INFINITY");
    assert.equal(formatRustFloat(Number.NaN), "f32::NAN");
    assert.equal(formatRustFloat(Number.POSITIVE_INFINITY), "f32::INFINITY");
    assert.equal(formatRustFloat(Number.NEGATIVE_INFINITY), "f32::NEG_INFINITY");

    const checkCode = [
      "fn check_floats() {",
      ...[
        0,
        -0,
        42,
        0.35,
        -12.5,
        1e21,
        1e-7,
        3.4028234e38,
        3.4028236e38,
        -3.4028236e38,
        1e40,
        -1e40,
        Number.NaN,
        Infinity,
        -Infinity,
      ].map((n, idx) => `    let _v${idx}: f32 = ${formatRustFloat(n)};`),
      "}",
    ].join("\n");
    assertValidRustSyntax(checkCode);
  });

  test("emitSensorsRust, emitModifiersRust, emitAutoScrollRust, and emitDragDataRust enforce u64/usize bounds and exact escapes", () => {
    const sensorsExpr = emitSensorsRust([
      { type: "pointer", constraint: { kind: "delay", delayMs: 1e21, tolerance: 1e21 } },
      { type: "pointer", constraint: { kind: "delay", delayMs: Number.NaN, tolerance: Number.NaN } },
      { type: "pointer", constraint: { kind: "delay", delayMs: -50, tolerance: 0 } },
      { type: "pointer", constraint: { kind: "delay", delayMs: Infinity, tolerance: 1 } },
      { type: "pointer", constraint: { kind: "delay", delayMs: 12.6, tolerance: 2 } },
      { type: "pointer", constraint: { kind: "delay", delayMs: 12.4, tolerance: 3 } },
      { type: "pointer", constraint: { kind: "distance", distance: Infinity } },
      { type: "pointer", constraint: { kind: "distance", distance: 0 } },
      { type: "keyboard", stepPx: 1e-7 },
    ]);
    assert.equal(
      sensorsExpr,
      [
        "vec![",
        `draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_delay(${Number.MAX_SAFE_INTEGER}, 1e+21_f32)), `,
        "draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_delay(0, f32::NAN)), ",
        "draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_delay(0, 0.0_f32)), ",
        "draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_delay(0, 1.0_f32)), ",
        "draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_delay(13, 2.0_f32)), ",
        "draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_delay(12, 3.0_f32)), ",
        "draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::with_distance(f32::INFINITY)), ",
        "draki_plugin_dnd::SensorConfig::Pointer(draki_plugin_dnd::PointerSensorConfig::immediate()), ",
        "draki_plugin_dnd::SensorConfig::Keyboard(draki_plugin_dnd::KeyboardSensorConfig::with_step(1e-7_f32))",
        "]",
      ].join(""),
    );

    const modifiersExpr = emitModifiersRust([{ kind: "snap_to_grid", gridSize: 1e21 }]);
    assert.equal(
      modifiersExpr,
      "vec![draki_plugin_dnd::BuiltinModifier::SnapToGrid { grid_size: 1e+21_f32 }]",
    );

    const autoScrollExpr = emitAutoScrollRust({
      enabled: true,
      thresholdPx: 1e21,
      maxSpeedPxPerSec: Infinity,
    });
    assert.equal(
      autoScrollExpr,
      "draki_plugin_dnd::AutoScrollConfig { enabled: true, threshold_px: 1e+21_f32, max_speed_px_per_sec: f32::INFINITY }",
    );

    // index clamps to u32::MAX (4294967295) so generated Rust usize literals never overflow on wasm32.
    assert.equal(emitDragDataRust({ index: -1 }), "draki_plugin_dnd::DragData::new().with_index(0)");
    assert.equal(
      emitDragDataRust({ index: Number.NaN }),
      "draki_plugin_dnd::DragData::new().with_index(0)",
    );
    assert.equal(
      emitDragDataRust({ index: Infinity }),
      "draki_plugin_dnd::DragData::new().with_index(0)",
    );
    assert.equal(emitDragDataRust({ index: 2.6 }), "draki_plugin_dnd::DragData::new().with_index(3)");
    assert.equal(
      emitDragDataRust({ index: 4294967294 }),
      "draki_plugin_dnd::DragData::new().with_index(4294967294)",
    );
    assert.equal(
      emitDragDataRust({ index: 4294967295 }),
      "draki_plugin_dnd::DragData::new().with_index(4294967295)",
    );
    assert.equal(
      emitDragDataRust({ index: 4294967296 }),
      "draki_plugin_dnd::DragData::new().with_index(4294967295)",
    );

    const dataExpr = emitDragDataRust({
      group: 'g"1\b\f\0\r\t\x7f',
      container: "c\u202e\n",
      index: 1e21,
      attrs: { "a\\k": "v\uD800\u2066\uDC00🚀", end: "x\uD800" },
    });
    assert.equal(
      dataExpr,
      "draki_plugin_dnd::DragData::new()" +
        '.with_group("g\\"1\\u{08}\\u{0c}\\0\\r\\t\\u{7f}")' +
        '.with_container("c\\u{202e}\\n")' +
        ".with_index(4294967295)" +
        '.with_attr("a\\\\k", "v\\u{fffd}\\u{2066}\\u{fffd}🚀")' +
        '.with_attr("end", "x\\u{fffd}")',
    );

    assertValidRustSyntax(`
      fn check_emitters() {
        let _s = ${sensorsExpr};
        let _m = ${modifiersExpr};
        let _a = ${autoScrollExpr};
        let _d = ${dataExpr};
      }
    `);
  });

  test("readPluginData handles absent prop and rejects wrong kind, plugin, or type with StaticEvalError", () => {
    const emptyNode: IrNode = { tag: "DndContext", props: {}, children: [] };
    assert.equal(readPluginData(emptyNode, "dnd_config", "dnd_context_config"), undefined);

    const cases: Array<{ label: string; node: IrNode }> = [
      {
        label: "wrong kind",
        node: {
          tag: "DndContext",
          props: { dnd_config: { kind: "string", value: "not-plugin-data" } },
          children: [],
        },
      },
      {
        label: "wrong plugin",
        node: {
          tag: "DndContext",
          props: {
            dnd_config: {
              kind: "plugin_data",
              plugin: "@other/plugin",
              type: "dnd_context_config",
              data: {},
            },
          },
          children: [],
        },
      },
      {
        label: "wrong type",
        node: {
          tag: "DndContext",
          props: {
            dnd_config: {
              kind: "plugin_data",
              plugin: "@draki/dnd",
              type: "drag_data",
              data: {},
            },
          },
          children: [],
        },
      },
    ];

    for (const { label, node } of cases) {
      assert.throws(
        () => readPluginData(node, "dnd_config", "dnd_context_config"),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "DndContext" &&
          err.prop === "dnd_config" &&
          err.message.includes('expected plugin_data "dnd_context_config"'),
        `readPluginData must reject ${label}`,
      );
    }
  });
});

describe("@draki/dnd emit_web escaping, callbacks, defaults, and feature config", () => {
  test("escapes special characters across all 7 web DnD widgets, emits anchored options/callbacks, and omits with_session", () => {
    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [
        {
          name: "on_drag_start",
          kind: "action",
          params: [{ name: "event", rustType: "draki_plugin_dnd::DragStartEvent", tsType: "unknown" }],
        },
        {
          name: "on_drag_move",
          kind: "action",
          params: [{ name: "event", rustType: "draki_plugin_dnd::DragMoveEvent", tsType: "unknown" }],
        },
        {
          name: "on_drag_over",
          kind: "action",
          params: [{ name: "event", rustType: "draki_plugin_dnd::DragOverEvent", tsType: "unknown" }],
        },
        {
          name: "on_drag_end",
          kind: "action",
          params: [{ name: "event", rustType: "draki_plugin_dnd::DragEndEvent", tsType: "unknown" }],
        },
        {
          name: "on_drag_cancel",
          kind: "action",
          params: [{ name: "event", rustType: "draki_plugin_dnd::DragCancelEvent", tsType: "unknown" }],
        },
        {
          name: "on_zone_drop",
          kind: "action",
          params: [{ name: "event", rustType: "draki_plugin_dnd::DragEndEvent", tsType: "unknown" }],
        },
      ],
    };

    const { ir, localStates } = runWithEvalContext({}, (ctx) => {
      const [disabled] = useUiState(false, "disabled");
      const onStart = createContractAction<[unknown]>("OnDragStart", { payload: true });
      const onMove = createContractAction<[unknown]>("OnDragMove", { payload: true });
      const onOver = createContractAction<[unknown]>("OnDragOver", { payload: true });
      const onEnd = createContractAction<[unknown]>("OnDragEnd", { payload: true });
      const onCancel = createContractAction<[unknown]>("OnDragCancel", { payload: true });
      const onDrop = createContractAction<[unknown]>("OnZoneDrop", { payload: true });

      const root = validateAndLowerNode(
        <DndContext
          id={'board-"1"\n\u202e'}
          sensors={[pointerSensor({ distance: 6 }), keyboardSensor({ stepPx: 16 })]}
          collisionDetection={closestCorners}
          modifiers={[restrictToVerticalAxis, createSnapModifier(8)]}
          autoScroll={{ enabled: true, thresholdPx: 32, maxSpeedPxPerSec: 320 }}
          onDragStart={onStart}
          onDragMove={onMove}
          onDragOver={onOver}
          onDragEnd={onEnd}
          onDragCancel={onCancel}
        >
          <Row style={{ gap: 12 }}>
            <SortableContext
              id={'lane\\"a"\b'}
              items={['item"1', "item\u202e2"]}
              strategy={verticalListSortingStrategy}
            >
              <Column style={{ gap: 8 }}>
                <SortableItem
                  id={'item"1'}
                  disabled={disabled}
                  handleOnly
                  draggingOpacity={0.5}
                  data={{
                    group: "card\b\fx",
                    container: "lane\u202e",
                    index: 0,
                    attrs: { 'k"1': "v\uD800🚀" },
                  }}
                >
                  <Row style={{ gap: 4 }}>
                    <DragHandle disabled={disabled}>
                      <Text>::</Text>
                    </DragHandle>
                    <Text>First</Text>
                  </Row>
                </SortableItem>
              </Column>
            </SortableContext>
            <Draggable
              id={'free\\card"'}
              disabled={disabled}
              handleOnly
              draggingOpacity={0.25}
              data={{ group: "card\b\fx" }}
            >
              <Text>Free</Text>
            </Draggable>
            <Droppable
              id={'drop"zone\u202e'}
              disabled={disabled}
              accepts={["card\b\fx"]}
              data={{ container: 'archive"1' }}
              onDrop={onDrop}
            >
              <Container style={{ padding: 8 }}>
                <Text>Drop</Text>
              </Container>
            </Droppable>
            <DragOverlay>
              <Text>Overlay</Text>
            </DragOverlay>
          </Row>
        </DndContext>,
      );

      return { ir: root, localStates: ctx.localStates.decls };
    });

    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: localStates,
      root: ir,
    };

    const rust = withCompilerPlugins([dndCompilerPlugin], () =>
      generateWebAppRs(buildSinglePageTree(doc, contract), "/tmp/out"),
    );

    assertValidRustSyntax(rust);
    assert.ok(!rust.includes(".with_session("));
    assert.ok(!rust.includes("\\b"));
    assert.ok(!rust.includes("\\f"));

    // Anchor DndContext config and every typed callback directly to its exact contract variant.
    assert.ok(
      rust.includes(
        'draki_plugin_dnd::web::DndContext::new("board-\\"1\\"\\n\\u{202e}".to_string()',
      ),
    );
    assert.ok(rust.includes("PointerSensorConfig::with_distance(6.0_f32)"));
    assert.ok(rust.includes("KeyboardSensorConfig::with_step(16.0_f32)"));
    assert.ok(rust.includes(".collision(draki_plugin_dnd::BuiltinCollision::ClosestCorners)"));
    assert.ok(rust.includes("BuiltinModifier::RestrictToVerticalAxis"));
    assert.ok(rust.includes("BuiltinModifier::SnapToGrid { grid_size: 8.0_f32 }"));
    assert.ok(
      rust.includes(
        ".auto_scroll(draki_plugin_dnd::AutoScrollConfig { enabled: true, threshold_px: 32.0_f32, max_speed_px_per_sec: 320.0_f32 })",
      ),
    );

    assert.match(
      rust,
      /\.on_drag_start\(move \|__dnd_ev: draki_plugin_dnd::DragStartEvent\| [A-Za-z0-9_:(]*::OnDragStart\(__dnd_ev\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /\.on_drag_move\(move \|__dnd_ev: draki_plugin_dnd::DragMoveEvent\| [A-Za-z0-9_:(]*::OnDragMove\(__dnd_ev\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /\.on_drag_over\(move \|__dnd_ev: draki_plugin_dnd::DragOverEvent\| [A-Za-z0-9_:(]*::OnDragOver\(__dnd_ev\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /\.on_drag_end\(move \|__dnd_ev: draki_plugin_dnd::DragEndEvent\| [A-Za-z0-9_:(]*::OnDragEnd\(__dnd_ev\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /\.on_drag_cancel\(move \|__dnd_ev: draki_plugin_dnd::DragCancelEvent\| [A-Za-z0-9_:(]*::OnDragCancel\(__dnd_ev\)\)+(?=\.)/,
    );

    // Anchor SortableContext, SortableItem (including disabled arg), DragHandle, Draggable, Droppable, and DragOverlay.
    assert.ok(
      rust.includes(
        'draki_plugin_dnd::web::SortableContext::new("lane\\\\\\"a\\"\\u{0008}".to_string(), vec!["item\\"1".to_string(), "item\\u{202e}2".to_string()]',
      ),
    );
    assert.ok(rust.includes(".strategy(draki_plugin_dnd::BuiltinSortingStrategy::VerticalList)"));
    assert.match(
      rust,
      /draki_plugin_dnd::web::SortableItem::with_options\("item\\"1"\.to_string\(\), [^,]+disabled, true, 0\.5_f32, draki_plugin_dnd::DragData::new\(\)\.with_group\("card\\u\{08\}\\u\{0c\}x"\)\.with_container\("lane\\u\{202e\}"\)\.with_index\(0\)\.with_attr\("k\\"1", "v\\u\{fffd\}🚀"\),/,
    );
    assert.match(
      rust,
      /draki_plugin_dnd::web::DragHandle::new\(draki_web_core::text\("::"\)\)\.disabled\([^)]*disabled\)\.into_web_node\(\)/,
    );
    assert.match(
      rust,
      /draki_plugin_dnd::web::Draggable::new\("free\\\\card\\""\.to_string\(\), draki_web_core::text\("Free"\)\)\.disabled\([^)]*disabled\)\.handle_only\(true\)\.dragging_opacity\(0\.25_f32\)\.data\(draki_plugin_dnd::DragData::new\(\)\.with_group\("card\\u\{08\}\\u\{0c\}x"\)\)\.into_web_node\(\)/,
    );
    assert.match(
      rust,
      /draki_plugin_dnd::web::Droppable::new\("drop\\"zone\\u\{202e\}"\.to_string\(\), (?:(?!\.into_web_node\(\))[\s\S])*\)\.disabled\([^)]*disabled\)\.accepts\(vec!\["card\\u\{0008\}\\u\{000c\}x"\.to_string\(\)\]\)\.data\(draki_plugin_dnd::DragData::new\(\)\.with_container\("archive\\"1"\)\)\.on_drop\(move \|__dnd_ev: draki_plugin_dnd::DragEndEvent\| [A-Za-z0-9_:(]*::OnZoneDrop\(__dnd_ev\)\)+\.into_web_node\(\)/,
    );
    assert.ok(rust.includes("draki_plugin_dnd::web::DragOverlay::new("));

    const pkg = JSON.parse(readFileSync(join(__dirname, "..", "package.json"), "utf8")) as {
      draki: {
        engineCrates: Record<string, Record<string, { features?: string[] }>>;
      };
    };
    assert.deepEqual(pkg.draki.engineCrates.web?.["draki-plugin-dnd"]?.features, ["web"]);
  });

  test("emit_web anchors default fallbacks, useUiState local_setter projections, and unknown tag handling", () => {
    const { ir, localStates } = runWithEvalContext({}, (ctx) => {
      const [summary, setSummary] = useUiState("", "summary");
      const [isDragging, setIsDragging] = useUiState(false, "isDragging");
      const [overIdx, setOverIdx] = useUiState(0, "overIdx");
      const [moveDeltaY, setMoveDeltaY] = useUiState(0.5, "moveDeltaY");

      const root = validateAndLowerNode(
        <DndContext
          onDragStart={setIsDragging}
          onDragMove={setMoveDeltaY}
          onDragOver={setOverIdx}
          onDragEnd={setSummary}
          onDragCancel={setIsDragging}
        >
          <Column style={{ gap: 8 }}>
            <SortableContext items={["a"]}>
              <SortableItem id="a">
                <Text>
                  {summary}/{isDragging}/{overIdx}/{moveDeltaY}
                </Text>
              </SortableItem>
            </SortableContext>
            <Droppable id="bin" onDrop={setSummary}>
              <Text>Bin</Text>
            </Droppable>
          </Column>
        </DndContext>,
      );

      return { ir: root, localStates: ctx.localStates.decls };
    });

    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: localStates,
      root: ir,
    };

    const rust = withCompilerPlugins([dndCompilerPlugin], () =>
      generateWebAppRs(buildSinglePageTree(doc), "/tmp/out"),
    );

    assertValidRustSyntax(rust);
    assert.ok(rust.includes('draki_plugin_dnd::web::DndContext::new("default".to_string(),'));
    assert.ok(rust.includes('draki_plugin_dnd::web::SortableContext::new("sortable".to_string(),'));
    assert.ok(
      rust.includes(
        'draki_plugin_dnd::web::SortableItem::with_options("a".to_string(), false, false, 0.35_f32, draki_plugin_dnd::DragData::default(),',
      ),
    );

    // Bind each callback method directly to its exact projected setter argument.
    assert.match(
      rust,
      /\.on_drag_start\(move \|__dnd_ev: draki_plugin_dnd::DragStartEvent\| [A-Za-z0-9_:(]*SetIsDragging\(true\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /\.on_drag_move\(move \|__dnd_ev: draki_plugin_dnd::DragMoveEvent\| [A-Za-z0-9_:(]*SetMoveDeltaY\(__dnd_ev\.delta\.y\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /\.on_drag_over\(move \|__dnd_ev: draki_plugin_dnd::DragOverEvent\| [A-Za-z0-9_:(]*SetOverIdx\(__dnd_ev\.over_index\.map\(\|i\| i as i32\)\.unwrap_or\(-1\)\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /\.on_drag_end\(move \|__dnd_ev: draki_plugin_dnd::DragEndEvent\| [A-Za-z0-9_:(]*SetSummary\(__dnd_ev\.summary\(\)\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /\.on_drag_cancel\(move \|__dnd_ev: draki_plugin_dnd::DragCancelEvent\| [A-Za-z0-9_:(]*SetIsDragging\(false\)\)+(?=\.)/,
    );
    assert.match(
      rust,
      /draki_plugin_dnd::web::Droppable::new\("bin"\.to_string\(\), draki_web_core::text\("Bin"\)\)\.on_drop\(move \|__dnd_ev: draki_plugin_dnd::DragEndEvent\| [A-Za-z0-9_:(]*SetSummary\(__dnd_ev\.active_id\.clone\(\)\)\)+\.into_web_node\(\)/,
    );

    // Unknown tag returns undefined cleanly so other emitters/core can handle it.
    const unknown: IrNode = { tag: "UnrelatedWidget", props: {}, children: [] };
    assert.equal(emitWebDndNode(unknown, {} as EngineEmitHelpers), undefined);
  });
});
