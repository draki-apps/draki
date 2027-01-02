import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  Column,
  Container,
  For,
  Row,
  StaticEvalError,
  Text,
  batch,
  clearCompilerPluginCache,
  clearCompilerPlugins,
  createContractAction,
  createContractModelProxy,
  getCompilerPlugins,
  prepareCompilerPluginsForProject,
  registerCompilerPlugin,
  renderIrToXml,
  runWithEvalContext,
  unregisterCompilerPlugin,
  useUiState,
  validateAndLowerNode,
  withCompilerPlugins,
  type AppIrTree,
  type CompilerPlugin,
  type IrDocument,
  type RustContractSpec,
} from "@draki/core";
import { generateGpuiAppRs } from "@draki/gpui-core";
import { formatRustCode, generateAppRouterRs } from "@draki/iced-core";
import {
  DndContext,
  DragHandle,
  DragOverlay,
  Draggable,
  Droppable,
  SortableContext,
  SortableItem,
  arrayMove,
  closestCorners,
  createSnapModifier,
  dndCompilerPlugin,
  keyboardSensor,
  pointerSensor,
  registerDndPlugin,
  restrictToVerticalAxis,
  verticalListSortingStrategy,
} from "../src/index.ts";
import { emitDragDataRust, escapeRustString } from "../src/emit_shared.ts";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const DND_BDD_APP_DIR = join(tmpdir(), "draki-dnd-bdd", "app");
const DND_BDD_OUT_DIR = join(tmpdir(), "draki-dnd-bdd", "out");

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
    appDir: DND_BDD_APP_DIR,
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

function createKanbanContract(): RustContractSpec {
  return {
    rsPath: "app/page.rs",
    genTsPath: "app/.draki/page.gen.ts",
    structName: "State",
    messageName: "Message",
    enums: [],
    fields: [
      {
        name: "todo_items",
        rustType: "Vec<String>",
        tsType: "readonly string[]",
        autoSet: false,
        autoToggle: false,
      },
      {
        name: "done_items",
        rustType: "Vec<String>",
        tsType: "readonly string[]",
        autoSet: false,
        autoToggle: false,
      },
    ],
    methods: [
      {
        name: "on_drag_start",
        kind: "action",
        params: [{ name: "event", rustType: "draki_plugin_dnd::DragStartEvent", tsType: "unknown" }],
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
        name: "on_archive_drop",
        kind: "action",
        params: [{ name: "event", rustType: "draki_plugin_dnd::DragEndEvent", tsType: "unknown" }],
      },
    ],
  };
}

interface BddWorld {
  savedPlugins: readonly CompilerPlugin[];
  doc?: IrDocument;
  contract?: RustContractSpec;
  generatedRust?: string;
  caughtError?: unknown;
  tempDir?: string;
  originalList?: string[];
  reorderedList?: string[];
  manifest?: Record<string, unknown>;
}

function extractQuoted(text: string): string[] {
  const matches: string[] = [];
  const re = /"((?:[^"\\]|\\.)*)"/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text)) !== null) {
    matches.push(m[1]!.replace(/\\"/g, '"').replace(/\\\\/g, "\\"));
  }
  return matches;
}

function evaluateBasicDndDoc(): IrDocument {
  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const [active, setActive] = useUiState("", "active");
    const [lastDrop, setLastDrop] = useUiState("", "lastDrop");
    const root = validateAndLowerNode(
      <DndContext id="board" onDragStart={setActive} onDragEnd={setLastDrop}>
        <Column style={{ gap: 12 }}>
          <Draggable id="card-1" handleOnly data={{ group: "card" }}>
            <Row style={{ gap: 8 }}>
              <DragHandle>
                <Text>::</Text>
              </DragHandle>
              <Text>Card 1</Text>
            </Row>
          </Draggable>
          <Droppable id="zone-done" accepts={["card"]}>
            <Text>
              Done ({active} / {lastDrop})
            </Text>
          </Droppable>
          <DragOverlay>
            <Container style={{ padding: 8 }}>
              <Text>Dragging</Text>
            </Container>
          </DragOverlay>
        </Column>
      </DndContext>,
    );
    return { ir: root, localStates: ctx.localStates.decls };
  });

  return {
    version: 1,
    kind: "page",
    source: "app/page.tsx",
    local_states: localStates,
    root: ir,
  };
}

function evaluateKanbanDoc(): { doc: IrDocument; contract: RustContractSpec } {
  const contract = createKanbanContract();
  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const model = createContractModelProxy<{
      readonly todo_items: any;
      readonly done_items: any;
    }>({
      fields: { todo_items: "list_str", done_items: "list_str" },
    });
    const onDragStart = createContractAction<[unknown]>("OnDragStart");
    const onDragOver = createContractAction<[unknown]>("OnDragOver");
    const onDragEnd = createContractAction<[unknown]>("OnDragEnd");
    const onDragCancel = createContractAction<[unknown]>("OnDragCancel");
    const onArchiveDrop = createContractAction<[unknown]>("OnArchiveDrop");
    const [locked] = useUiState(false, "locked");

    const root = validateAndLowerNode(
      <DndContext
        id="kanban"
        sensors={[pointerSensor({ distance: 6 }), keyboardSensor({ stepPx: 24 })]}
        collisionDetection={closestCorners}
        modifiers={[restrictToVerticalAxis, createSnapModifier(8)]}
        autoScroll={{ enabled: true, thresholdPx: 48, maxSpeedPxPerSec: 360 }}
        onDragStart={onDragStart}
        onDragOver={onDragOver}
        onDragEnd={onDragEnd}
        onDragCancel={onDragCancel}
      >
        <Row style={{ gap: 16 }}>
          <SortableContext
            id="todo"
            items={model.todo_items}
            strategy={verticalListSortingStrategy}
          >
            <Column style={{ gap: 8 }}>
              <For each={model.todo_items}>
                {(item: any) => (
                  <SortableItem
                    id={item}
                    disabled={locked}
                    handleOnly
                    draggingOpacity={0.4}
                    data={{ group: "card", container: "todo" }}
                  >
                    <Row style={{ gap: 8 }}>
                      <DragHandle>
                        <Text>::</Text>
                      </DragHandle>
                      <Text>{item}</Text>
                    </Row>
                  </SortableItem>
                )}
              </For>
            </Column>
          </SortableContext>
          <Droppable id="archive" accepts={["card"]} onDrop={onArchiveDrop}>
            <Container style={{ padding: 12 }}>
              <Text>Archive</Text>
            </Container>
          </Droppable>
          <DragOverlay>
            <Container style={{ padding: 8 }}>
              <Text>Moving card...</Text>
            </Container>
          </DragOverlay>
        </Row>
      </DndContext>,
    );
    return { ir: root, localStates: ctx.localStates.decls };
  });

  return {
    contract,
    doc: {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: localStates,
      root: ir,
    },
  };
}

function evaluatePureTsxDndDoc(): IrDocument {
  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const [activeId, setActiveId] = useUiState("", "activeId");
    const [summary, setSummary] = useUiState("", "summary");
    const [isHoveringTarget, setIsHoveringTarget] = useUiState(false, "isHoveringTarget");
    const [moveDeltaY, setMoveDeltaY] = useUiState(0, "moveDeltaY");
    const [drops, setDrops] = useUiState(0, "drops");

    const root = validateAndLowerNode(
      <DndContext
        id="pure"
        sensors={[pointerSensor({ delay: 180, tolerance: 4 })]}
        onDragStart={setActiveId}
        onDragMove={setMoveDeltaY}
        onDragOver={setIsHoveringTarget}
        onDragEnd={setSummary}
        onDragCancel={batch(setActiveId.clear, setDrops.inc(1))}
      >
        <Column style={{ gap: 8 }}>
          <Draggable id="chip-a">
            <Text>Chip A</Text>
          </Draggable>
          <Droppable id="bin" onDrop={setActiveId}>
            <Text>
              {activeId} / {summary} / {isHoveringTarget} / {moveDeltaY} / {drops}
            </Text>
          </Droppable>
        </Column>
      </DndContext>,
    );
    return { ir: root, localStates: ctx.localStates.decls };
  });

  return {
    version: 1,
    kind: "page",
    source: "app/page.tsx",
    local_states: localStates,
    root: ir,
  };
}

function triggerInvalidCase(caseName: string): void {
  switch (caseName) {
    case "missing_draggable_id":
      validateAndLowerNode(
        // @ts-expect-error intentional invalid test case
        <Draggable>
          <Text>No ID</Text>
        </Draggable>,
      );
      return;
    case "missing_droppable_id":
      validateAndLowerNode(
        // @ts-expect-error intentional invalid test case
        <Droppable>
          <Text>No ID</Text>
        </Droppable>,
      );
      return;
    case "empty_sortable_items":
      validateAndLowerNode(
        <SortableContext items={[]}>
          <Text>Empty</Text>
        </SortableContext>,
      );
      return;
    case "empty_sensors_array":
      validateAndLowerNode(
        <DndContext sensors={[]}>
          <Text>No sensors</Text>
        </DndContext>,
      );
      return;
    case "invalid_collision":
      validateAndLowerNode(
        // @ts-expect-error intentional invalid test case
        <DndContext collisionDetection="unknown_algo">
          <Text>Bad collision</Text>
        </DndContext>,
      );
      return;
    case "invalid_strategy":
      validateAndLowerNode(
        // @ts-expect-error intentional invalid test case
        <SortableContext items={["a"]} strategy="spiral">
          <Text>Bad strategy</Text>
        </SortableContext>,
      );
      return;
    case "invalid_opacity":
      validateAndLowerNode(
        <Draggable id="a" draggingOpacity={1.5}>
          <Text>Bad opacity</Text>
        </Draggable>,
      );
      return;
    case "negative_opacity":
      validateAndLowerNode(
        <Draggable id="a" draggingOpacity={-0.1}>
          <Text>Negative opacity</Text>
        </Draggable>,
      );
      return;
    case "sensor_distance_and_delay":
      pointerSensor({ distance: 5, delay: 200 });
      return;
    case "negative_snap_grid":
      createSnapModifier(-10);
      return;
    case "invalid_event_handler":
      validateAndLowerNode(
        // @ts-expect-error intentional invalid test case
        <DndContext onDragEnd={() => {}}>
          <Text>JS closure</Text>
        </DndContext>,
      );
      return;
    default:
      throw new Error(`Unknown invalid case: ${caseName}`);
  }
}

async function executeStep(world: BddWorld, step: BddStep): Promise<void> {
  const { text } = step;
  const quoted = extractQuoted(text);

  if (text === 'the "@draki/dnd" compiler plugin is unregistered') {
    unregisterCompilerPlugin("@draki/dnd");
    clearCompilerPluginCache();
  } else if (text === 'the "@draki/dnd" compiler plugin is registered') {
    registerDndPlugin();
  } else if (
    text === "a TSX page containing <DndContext>, <Draggable>, and <Droppable> is evaluated into IR" ||
    text === "a TSX page with <DndContext>, <Draggable>, <DragHandle>, <Droppable>, and <DragOverlay> is lowered"
  ) {
    world.doc = evaluateBasicDndDoc();
  } else if (text === "Iced code generation is attempted without the plugin") {
    try {
      generateAppRouterRs(buildSinglePageTree(world.doc!), DND_BDD_OUT_DIR);
      world.caughtError = undefined;
    } catch (err) {
      world.caughtError = err;
    }
  } else if (text === "GPUI code generation is attempted without the plugin") {
    try {
      generateGpuiAppRs(buildSinglePageTree(world.doc!), DND_BDD_OUT_DIR);
      world.caughtError = undefined;
    } catch (err) {
      world.caughtError = err;
    }
  } else if (
    text.startsWith("code generation fails with StaticEvalError mentioning ") ||
    text.startsWith("evaluation fails with StaticEvalError mentioning ")
  ) {
    assert.ok(
      world.caughtError instanceof StaticEvalError,
      `Expected StaticEvalError, got: ${String(world.caughtError)}`,
    );
    const expectedSubstr = quoted[0]!;
    assert.ok(
      world.caughtError.message.includes(expectedSubstr),
      `Expected StaticEvalError message to include "${expectedSubstr}", got: "${world.caughtError.message}"`,
    );
    if (quoted[1]) {
      assert.equal(world.caughtError.tag, quoted[1]);
    }
    if (quoted[2]) {
      assert.equal(world.caughtError.prop, quoted[2]);
    }
  } else if (text.startsWith("the IR root tag should be ")) {
    assert.equal(world.doc?.root.tag, quoted[0]);
  } else if (text.startsWith("the IR XML snapshot should contain ")) {
    const xml = renderIrToXml(world.doc!.root);
    for (const needle of quoted) {
      assert.ok(xml.includes(needle), `Expected XML to include "${needle}", got:\n${xml}`);
    }
  } else if (
    text === "Iced code generation runs on the IR" ||
    text === "Iced code generation runs on the Kanban page" ||
    text === "Iced code generation runs on the pure-TSX page"
  ) {
    world.generatedRust = formatRustCode(
      generateAppRouterRs(buildSinglePageTree(world.doc!, world.contract), DND_BDD_OUT_DIR),
    );
  } else if (
    text === "GPUI code generation runs on the IR" ||
    text === "GPUI code generation runs on the Kanban page" ||
    text === "GPUI code generation runs on the pure-TSX page"
  ) {
    world.generatedRust = formatRustCode(
      generateGpuiAppRs(buildSinglePageTree(world.doc!, world.contract), DND_BDD_OUT_DIR),
    );

  } else if (text === "the generated Rust passes rustfmt syntax verification") {
    assert.ok(world.generatedRust && world.generatedRust.length > 0);
    assertValidRustSyntax(world.generatedRust);
  } else if (text.startsWith("the generated Rust contains ")) {
    assert.ok(
      world.generatedRust?.includes(quoted[0]!),
      `Expected generated Rust to contain "${quoted[0]!}"`,
    );
  } else if (text === 'a temporary Draki project with "@draki/dnd" linked in node_modules') {
    world.tempDir = await mkdtemp(join(tmpdir(), "draki-dnd-bdd-"));
    await mkdir(join(world.tempDir, "node_modules", "@draki"), { recursive: true });
    await symlink(
      join(__dirname, ".."),
      join(world.tempDir, "node_modules", "@draki", "dnd"),
      process.platform === "win32" ? "junction" : "dir",
    );
    await writeFile(
      join(world.tempDir, "package.json"),
      JSON.stringify({
        name: "tmp-dnd-app",
        dependencies: { "@draki/core": "0.1.0", "@draki/dnd": "0.1.0" },
      }),
      "utf8",
    );
  } else if (text === "prepareCompilerPluginsForProject runs for that project") {
    await prepareCompilerPluginsForProject(world.tempDir!);
  } else if (text.endsWith(" is registered in the active compiler plugins")) {
    const names = getCompilerPlugins().map((p) => p.name);
    assert.ok(names.includes(quoted[0]!), `Expected ${quoted[0]} in ${names.join(", ")}`);
  } else if (text.startsWith("the invalid primitive case ")) {
    try {
      triggerInvalidCase(quoted[0]!);
      world.caughtError = undefined;
    } catch (err) {
      world.caughtError = err;
    }
  } else if (text.startsWith("a static item list ")) {
    world.originalList = quoted[0]!.split(",");
  } else if (text.startsWith("arrayMove moves index ")) {
    const m = text.match(/index (-?\d+) to index (-?\d+)/);
    assert.ok(m);
    world.reorderedList = arrayMove(world.originalList!, Number(m[1]), Number(m[2]));
  } else if (text.startsWith("the reordered list should be ")) {
    assert.equal(world.reorderedList!.join(","), quoted[0]);
  } else if (text.startsWith("the original list should remain ")) {
    assert.equal(world.originalList!.join(","), quoted[0]);
  } else if (text === "a dual-engine sortable Kanban TSX page using #[draki_actions] and useUiState") {
    const res = evaluateKanbanDoc();
    world.doc = res.doc;
    world.contract = res.contract;
  } else if (
    text ===
    "a pure-TSX DnD page using string, bool, and numeric useUiState setters, delay sensor, and batch()"
  ) {
    world.doc = evaluatePureTsxDndDoc();
    world.contract = undefined;
  } else if (text === 'the "@draki/dnd" package.json manifest is inspected') {
    const pkgPath = join(__dirname, "..", "package.json");
    world.manifest = JSON.parse(readFileSync(pkgPath, "utf8")) as Record<string, unknown>;
  } else if (text === "draki.compilerPlugin should be true") {
    const draki = world.manifest!.draki as Record<string, unknown>;
    assert.equal(draki.compilerPlugin, true);
  } else if (text.startsWith("draki.compilerPlugin should be ")) {
    const draki = world.manifest!.draki as Record<string, unknown>;
    assert.equal(draki.compilerPlugin, quoted[0]);
  } else if (text.startsWith("draki.crates should include ")) {
    const draki = world.manifest!.draki as { crates: Record<string, unknown> };
    assert.ok(quoted[0]! in draki.crates);
  } else if (text.startsWith("draki.engineCrates.")) {
    const m = text.match(/^draki\.engineCrates\.(\w+) should enable feature "([^"]+)" on "([^"]+)"$/);
    assert.ok(m);
    const [, engine, feature, crate] = m;
    const draki = world.manifest!.draki as {
      engineCrates: Record<string, Record<string, { features?: string[] }>>;
    };
    const features = draki.engineCrates[engine!]?.[crate!]?.features ?? [];
    assert.ok(features.includes(feature!));
  } else {
    throw new Error(`Unmatched TypeScript BDD step on line ${step.line}: ${text}`);
  }
}

async function cleanupWorld(world: BddWorld): Promise<void> {
  clearCompilerPlugins();
  for (const plugin of world.savedPlugins) {
    registerCompilerPlugin(plugin);
  }
  clearCompilerPluginCache();
  if (world.tempDir) {
    await rm(world.tempDir, { recursive: true, force: true });
  }
}

defineFeatureSuite(
  join(__dirname, "features", "compiler_extension_and_primitives.feature"),
  () => ({ savedPlugins: getCompilerPlugins() }),
  executeStep,
  cleanupWorld,
);

defineFeatureSuite(
  join(__dirname, "features", "dual_engine_codegen.feature"),
  () => ({ savedPlugins: getCompilerPlugins() }),
  executeStep,
  cleanupWorld,
);


test("escapeRustString emits valid Rust escapes for control chars, lone surrogates, and all 9 BiDi overrides", () => {
  assert.equal(escapeRustString(""), '""');
  assert.equal(escapeRustString('a\\b"c\n\r\t\0'), '"a\\\\b\\"c\\n\\r\\t\\0"');

  // Control chars including \b (0x08) and \f (0x0c) which JSON.stringify emits as invalid Rust escapes.
  assert.equal(escapeRustString("\b\f\x01\x1f\x7f"), '"\\u{08}\\u{0c}\\u{01}\\u{1f}\\u{7f}"');

  // Lone UTF-16 surrogates map to U+FFFD while valid surrogate pairs are preserved.
  assert.equal(escapeRustString("\uD800"), '"\\u{fffd}"');
  assert.equal(escapeRustString("\uD800a"), '"\\u{fffd}a"');
  assert.equal(escapeRustString("\uDC00"), '"\\u{fffd}"');
  assert.equal(escapeRustString("🚀"), '"🚀"');
  assert.equal(escapeRustString("\uD800🚀"), '"\\u{fffd}🚀"');

  // All 9 BiDi directional control characters must be escaped.
  const bidi = "\u202a\u202b\u202c\u202d\u202e\u2066\u2067\u2068\u2069";
  assert.equal(
    escapeRustString(bidi),
    '"\\u{202a}\\u{202b}\\u{202c}\\u{202d}\\u{202e}\\u{2066}\\u{2067}\\u{2068}\\u{2069}"',
  );

  // emitDragDataRust uses escapeRustString for group, container, and attrs keys/values and produces valid Rust.
  const rustDataExpr = emitDragDataRust({
    group: "card\b\f",
    container: "lane\u202e",
    index: 2,
    attrs: {
      "k\uD800": "v\uDC00\u2066🚀",
    },
  });
  assert.ok(!rustDataExpr.includes("\\b"));
  assert.ok(!rustDataExpr.includes("\\f"));
  assert.ok(rustDataExpr.includes('.with_group("card\\u{08}\\u{0c}")'));
  assert.ok(rustDataExpr.includes('.with_container("lane\\u{202e}")'));
  assert.ok(rustDataExpr.includes('.with_attr("k\\u{fffd}", "v\\u{fffd}\\u{2066}🚀")'));
  assertValidRustSyntax(`fn check() { let _d = ${rustDataExpr}; }`);
});

test("wrapDndStyle preserves color, shrink, min_*, and flex* parity across Iced and GPUI", async () => {
  const { wrapDndStyle } = await import("../src/emit_style.ts");
  const styledNode = {
    tag: "Draggable",
    props: {
      width: { kind: "length" as const, mode: "shrink" as const },
      height: { kind: "length" as const, mode: "shrink" as const },
      min_width: { kind: "number" as const, value: 120 },
      min_height: { kind: "number" as const, value: 48 },
      flex: { kind: "number" as const, value: 2 },
      flex_shrink: { kind: "number" as const, value: 0 },
      color: { kind: "color" as const, r: 255, g: 128, b: 0 },
    },
    children: [],
  };
  const mockHelpers = {
    engine: "gpui" as const,
    isRoutedPage: true,
    devtools: false,
    emitChild: () => "CHILD",
    emitSingleChild: () => "CHILD",
    emitStringRefExpr: () => '""',
    emitOwnedStringExpr: () => '"".to_string()',
    emitBoolExpr: () => "false",
    emitStringListExpr: () => "Vec::new()",
    emitExpr: () => "EXPR",
    emitLength: () => undefined,
    isUnitAction: () => false,
    getLocalSetterDecl: () => undefined,
    emitUnitAction: () => "MSG",
    emitEventCallback: () => "CB",
    allocElementId: () => '"id"',
  };

  const gpuiCode = wrapDndStyle("inner", styledNode, "gpui", mockHelpers);
  assert.ok(gpuiCode.includes(".w_auto()"), gpuiCode);
  assert.ok(gpuiCode.includes(".h_auto()"), gpuiCode);
  assert.ok(gpuiCode.includes(".min_w(gpui::px(120.0_f32))"), gpuiCode);
  assert.ok(gpuiCode.includes(".min_h(gpui::px(48.0_f32))"), gpuiCode);
  assert.ok(gpuiCode.includes("flex_grow = Some(2.0_f32)"), gpuiCode);
  assert.ok(gpuiCode.includes(".flex_shrink_0()"), gpuiCode);
  assert.ok(gpuiCode.includes(".text_color(draki_gpui_core::rgb_u8(255, 128, 0))"), gpuiCode);
  assertValidRustSyntax(`fn check() { let _el = ${gpuiCode}; }`);

  const icedNode = {
    ...styledNode,
    props: {
      min_width: { kind: "number" as const, value: 120 },
      min_height: { kind: "number" as const, value: 48 },
      flex: { kind: "number" as const, value: 2 },
      color: { kind: "color" as const, r: 255, g: 128, b: 0 },
    },
  };
  const icedCode = wrapDndStyle("inner", icedNode, "iced", { ...mockHelpers, engine: "iced" });
  assert.ok(icedCode.includes("draki_plugin_dnd::iced::min_size("), icedCode);
  assert.ok(icedCode.includes("120.0_f32, 48.0_f32)"), icedCode);
  assert.ok(icedCode.includes(".width(iced::Length::FillPortion(2))"), icedCode);
  assert.ok(icedCode.includes("text_color: Some(iced::Color::from_rgb8(255, 128, 0))"), icedCode);
  assertValidRustSyntax(`fn check() { let _el = ${icedCode}; }`);

  // Negative box dimensions/padding/border/radius clamp identically across GPUI and Iced.
  const negativeStyleNode = {
    tag: "Draggable",
    props: {
      min_width: { kind: "number" as const, value: -20 },
      min_height: { kind: "number" as const, value: -10 },
      max_width: { kind: "number" as const, value: -50 },
      border_width: { kind: "number" as const, value: -2 },
      radius: { kind: "number" as const, value: -8 },
      padding: { kind: "padding" as const, top: -4, right: 6, bottom: -1, left: 0 },
    },
    children: [],
  };
  const clampedGpui = wrapDndStyle("inner", negativeStyleNode, "gpui", mockHelpers);
  assert.ok(clampedGpui.includes(".min_w_0()"), clampedGpui);
  assert.ok(clampedGpui.includes(".min_h_0()"), clampedGpui);
  assert.ok(clampedGpui.includes(".max_w(gpui::px(0.0_f32))"), clampedGpui);
  assert.ok(!clampedGpui.includes(".border("), clampedGpui);
  assert.ok(clampedGpui.includes(".rounded(gpui::px(0.0_f32))"), clampedGpui);
  assert.ok(clampedGpui.includes(".pr(gpui::px(6.0_f32))") && !clampedGpui.includes(".pt("), clampedGpui);
  assertValidRustSyntax(`fn check() { let _el = ${clampedGpui}; }`);

  const clampedIced = wrapDndStyle("inner", negativeStyleNode, "iced", { ...mockHelpers, engine: "iced" });
  assert.ok(!clampedIced.includes("min_size("), clampedIced);
  assert.ok(clampedIced.includes(".max_width(0.0_f32)"), clampedIced);
  assert.ok(!clampedIced.includes("width: -"), clampedIced);
  assert.ok(clampedIced.includes("radius: 0.0_f32.into()"), clampedIced);
  assertValidRustSyntax(`fn check() { let _el = ${clampedIced}; }`);
});

test("validateDragData rejects overflowing/unsafe index, empty attrs keys, and unknown keys", () => {
  assert.throws(
    () =>
      validateAndLowerNode(
        <Draggable id="c1" data={{ index: 1e25 }}>
          <Text>Overflow</Text>
        </Draggable>,
      ),
    /data\.index/,
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <Draggable id="c1" data={{ index: 0x1_0000_0000 }}>
          <Text>Over 32-bit</Text>
        </Draggable>,
      ),
    /data\.index/,
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <Draggable id="c1" data={{ attrs: { "   ": "val" } }}>
          <Text>Empty key</Text>
        </Draggable>,
      ),
    /data\.attrs/,
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        // @ts-expect-error intentional unknown key test
        <Droppable id="z1" data={{ unknownKey: "x" }}>
          <Text>Unknown key</Text>
        </Droppable>,
      ),
    /data\.unknownKey/,
  );
});
