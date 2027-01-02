import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import {
  Button,
  Column,
  Container,
  For,
  Row,
  StaticEvalError,
  Text,
  batch,
  createContractModelProxy,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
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
  createFileDropFilter,
  defaultSensors,
  dnd,
  filterDroppedFiles,
  keyboardSensor,
  matchesFileDropFilter,
  pointerSensor,
  pointerThenClosestCorners,
  pointerWithin,
  registerDndPlugin,
} from "../src/index.ts";

const TEST_APP_DIR = join(tmpdir(), "draki-dnd-unit", "app");
const TEST_OUT_DIR = join(tmpdir(), "draki-dnd-unit", "out");

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(`rustfmt failed to execute: ${res.error.message}`);
  }
  assert.equal(
    res.status,
    0,
    `Generated Rust failed rustfmt syntax check:\n${res.stderr}\n--- CODE ---\n${code}`,
  );
}

function compileDualEngines(
  doc: IrDocument,
  contract?: RustContractSpec,
): { gpui: string; iced: string } {
  registerDndPlugin();
  const tree: AppIrTree = {
    appDir: TEST_APP_DIR,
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
  const gpui = formatRustCode(generateGpuiAppRs(tree, TEST_OUT_DIR));
  const iced = formatRustCode(generateAppRouterRs(tree, TEST_OUT_DIR));
  assertValidRustSyntax(gpui);
  assertValidRustSyntax(iced);
  return { gpui, iced };
}

test("nested drop zones lower cleanly and compile across GPUI and Iced with pointerWithin collision", () => {
  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const [lastZone, setLastZone] = useUiState("", "lastZone");
    const [lastPair, setLastPair] = useUiState<string[]>([], "lastPair");
    const root = validateAndLowerNode(
      <DndContext
        id="nested-arena"
        collisionDetection={pointerThenClosestCorners}
        onDragEnd={setLastPair.set}
      >
        <Droppable
          id="workspace-outer"
          accepts={["card", "section"]}
          onDrop={setLastZone}
          style={{ padding: 16 }}
        >
          <Column style={{ gap: 12 }}>
            <Droppable id="lane-active" accepts={["card", "card"]} onDrop={setLastZone}>
              <Column style={{ gap: 8 }}>
                <Draggable id="nested-card-1" data={{ group: "card", container: "lane-active" }}>
                  <Text>Nested Card 1</Text>
                </Draggable>
              </Column>
            </Droppable>
            <Droppable id="lane-archived" accepts={["card"]} disabled onDrop={setLastZone}>
              <Text>Archived ({lastZone})</Text>
            </Droppable>
            <For each={lastPair}>{(entry) => <Text>{entry}</Text>}</For>
          </Column>
        </Droppable>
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
  const { gpui, iced } = compileDualEngines(doc);

  for (const code of [gpui, iced]) {
    assert.ok(code.includes("BuiltinCollision::PointerThenClosestCorners"), code);
    assert.ok(code.includes('"workspace-outer"'), code);
    assert.ok(code.includes('"lane-active"'), code);
    assert.ok(code.includes('"lane-archived"'), code);
    // Duplicate "card" in accepts={["card", "card"]} is deduplicated at compile time.
    assert.ok(!code.includes('vec!["card".to_string(), "card".to_string()]'), code);
  }
});

test("disabled draggables, handles, droppables, and dynamic handleOnly maintain GPUI/Iced parity", () => {
  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const [locked] = useUiState(false, "locked");
    const [strictHandle] = useUiState(true, "strictHandle");
    const root = validateAndLowerNode(
      <DndContext id="disabled-matrix" collisionDetection={pointerWithin}>
        <Column style={{ gap: 8 }}>
          <Draggable id="static-disabled" disabled handleOnly>
            <Row>
              <DragHandle disabled>
                <Text>Grip</Text>
              </DragHandle>
              <Text>Static Disabled</Text>
            </Row>
          </Draggable>
          <Draggable id="dynamic-disabled" disabled={locked} handleOnly={strictHandle}>
            <Row>
              <DragHandle disabled={locked}>
                <Text>Dynamic Grip</Text>
              </DragHandle>
              <Text>Dynamic Item</Text>
            </Row>
          </Draggable>
          <SortableContext id="sort-disabled" items={["s-1", "s-2"]}>
            <Column>
              <SortableItem id="s-1" disabled handleOnly={strictHandle}>
                <Text>Sortable 1</Text>
              </SortableItem>
              <SortableItem id="s-2" disabled={locked} handleOnly={false}>
                <Text>Sortable 2</Text>
              </SortableItem>
            </Column>
          </SortableContext>
          <Droppable id="drop-disabled" disabled={locked}>
            <Text>Drop Zone</Text>
          </Droppable>
        </Column>
      </DndContext>,
    );
    return { ir: root, localStates: ctx.localStates.decls };
  });

  const { gpui, iced } = compileDualEngines({
    version: 1,
    kind: "page",
    source: "app/page.tsx",
    local_states: localStates,
    root: ir,
  });

  for (const code of [gpui, iced]) {
    assert.ok(code.includes(".disabled(true)"), code);
    assert.ok(code.includes(".handle_only(true)"), code);
    assert.ok(code.includes("locked"), code);
    assert.ok(code.includes("strict_handle") || code.includes("strictHandle"), code);
  }

  // SortableContext rejects empty or duplicate static items.
  assert.throws(
    () =>
      validateAndLowerNode(
        <SortableContext items={["dup", "dup"]}>
          <Text>Dup</Text>
        </SortableContext>,
      ),
    (err: unknown) =>
      err instanceof StaticEvalError &&
      err.tag === "SortableContext" &&
      err.prop === "items" &&
      err.message.includes("duplicate"),
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <SortableContext items={["ok", "   "]}>
          <Text>Blank</Text>
        </SortableContext>,
      ),
    (err: unknown) =>
      err instanceof StaticEvalError && err.tag === "SortableContext" && err.prop === "items",
  );
});

test("empty drag payloads and open accepts={[]} compile cleanly while blank group names throw", () => {
  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const root = validateAndLowerNode(
      <DndContext id="empty-payloads">
        <Column>
          <Draggable id="no-data">
            <Text>No Data</Text>
          </Draggable>
          <Draggable id="empty-object" data={{}}>
            <Text>Empty Object</Text>
          </Draggable>
          <Draggable id="empty-attrs" data={{ attrs: {} }}>
            <Text>Empty Attrs</Text>
          </Draggable>
          <Droppable id="accept-any" accepts={[]} data={{}}>
            <Text>Accept Any</Text>
          </Droppable>
        </Column>
      </DndContext>,
    );
    return { ir: root, localStates: ctx.localStates.decls };
  });

  const { gpui, iced } = compileDualEngines({
    version: 1,
    kind: "page",
    source: "app/page.tsx",
    local_states: localStates,
    root: ir,
  });

  for (const code of [gpui, iced]) {
    assert.ok(code.includes(".data(draki_plugin_dnd::DragData::new())"), code);
    assert.ok(code.includes(".accepts(Vec::<String>::new())") || code.includes(".accepts(vec![])"), code);
  }

  assert.throws(
    () =>
      validateAndLowerNode(
        <Droppable id="bad-accepts" accepts={["card", "   "]}>
          <Text>Bad</Text>
        </Droppable>,
      ),
    (err: unknown) =>
      err instanceof StaticEvalError && err.tag === "Droppable" && err.prop === "accepts",
  );

  assert.throws(
    () =>
      validateAndLowerNode(
        <Draggable id="bad-group" data={{ group: "   " }}>
          <Text>Bad Group</Text>
        </Draggable>,
      ),
    (err: unknown) =>
      err instanceof StaticEvalError && err.tag === "Draggable" && err.prop === "data",
  );
});

test("file-drop filters enforce extensions, compound suffixes, MIME wildcards, anti-spoofing, and size/count limits", () => {
  const filter = createFileDropFilter({
    extensions: ["PNG", ".jpg", " .TAR.GZ ", ".png"],
    mimeTypes: ["IMAGE/*", "application/gzip; charset=binary", "application/pdf"],
    maxFiles: 2,
    maxSizeBytes: 1024,
  });

  assert.deepEqual(filter.extensions, [".jpg", ".png", ".tar.gz"]);
  assert.deepEqual(filter.mimeTypes, ["application/gzip", "application/pdf", "image/*"]);
  assert.equal(filter.maxFiles, 2);
  assert.equal(filter.maxSizeBytes, 1024);
  assert.ok(Object.isFrozen(filter));
  assert.ok(Object.isFrozen(filter.extensions));

  // Valid extension + MIME combinations
  assert.equal(
    matchesFileDropFilter({ name: "/tmp/Hero.PNG", mimeType: "image/png", sizeBytes: 1024 }, filter),
    true,
  );
  assert.equal(
    matchesFileDropFilter(
      { name: "C:\\backups\\bundle.TAR.GZ", mimeType: "application/gzip", sizeBytes: 512 },
      filter,
    ),
    true,
  );
  // Name-only match when OS drag event omits MIME type
  assert.equal(matchesFileDropFilter({ name: "photo.jpg", sizeBytes: 100 }, filter), true);

  // Unix dotfile without a stem must NOT match `.png`
  assert.equal(matchesFileDropFilter({ name: ".png", mimeType: "image/png" }, filter), false);
  assert.equal(matchesFileDropFilter({ name: "/dir/.png" }, filter), false);

  // Anti-spoofing: matching extension + mismatched MIME is rejected
  assert.equal(
    matchesFileDropFilter({ name: "payload.png", mimeType: "application/x-msdownload" }, filter),
    false,
  );
  // Matching MIME + mismatched extension is rejected when both rules exist
  assert.equal(
    matchesFileDropFilter({ name: "document.pdf", mimeType: "image/png" }, filter),
    false,
  );
  // Size limit exceeded or invalid negative size
  assert.equal(
    matchesFileDropFilter({ name: "big.png", mimeType: "image/png", sizeBytes: 1025 }, filter),
    false,
  );
  assert.equal(
    matchesFileDropFilter({ name: "neg.png", mimeType: "image/png", sizeBytes: -1 }, filter),
    false,
  );

  // filterDroppedFiles truncates to maxFiles
  const candidates = [
    { name: "skip.exe", mimeType: "application/octet-stream", sizeBytes: 50 },
    { name: "one.png", mimeType: "image/png", sizeBytes: 200 },
    { name: "two.jpg", mimeType: "image/jpeg", sizeBytes: 300 },
    { name: "three.png", mimeType: "image/png", sizeBytes: 400 },
  ];
  const accepted = filterDroppedFiles(candidates, filter);
  assert.deepEqual(
    accepted.map((c) => c.name),
    ["one.png", "two.jpg"],
  );

  // Invalid filter configurations throw StaticEvalError
  assert.throws(() => createFileDropFilter({ extensions: [""] }), StaticEvalError);
  assert.throws(() => createFileDropFilter({ extensions: [".."] }), StaticEvalError);
  assert.throws(() => createFileDropFilter({ extensions: ["*.png"] }), StaticEvalError);
  assert.throws(() => createFileDropFilter({ mimeTypes: ["not-a-mime"] }), StaticEvalError);
  assert.throws(() => createFileDropFilter({ maxFiles: 0 }), StaticEvalError);
  assert.throws(() => createFileDropFilter({ maxSizeBytes: -10 }), StaticEvalError);
  assert.throws(
    // @ts-expect-error intentional unknown option check
    () => createFileDropFilter({ allowExecutable: true }),
    StaticEvalError,
  );

  // <Droppable fileDrop={...}> lowers default accepts={["file"]} and deterministic dnd.file_* attrs
  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const root = validateAndLowerNode(
      <DndContext id="uploads">
        <Droppable
          id="drop-files"
          fileDrop={{
            extensions: ["png", ".tar.gz"],
            mimeTypes: ["image/*", "application/gzip"],
            maxFiles: 4,
            maxSizeBytes: 2048,
          }}
        >
          <Text>Drop files here</Text>
        </Droppable>
      </DndContext>,
    );
    return { ir: root, localStates: ctx.localStates.decls };
  });
  const { gpui, iced } = compileDualEngines({
    version: 1,
    kind: "page",
    source: "app/page.tsx",
    local_states: localStates,
    root: ir,
  });
  for (const code of [gpui, iced]) {
    assert.ok(code.includes('"file"'), code);
    assert.ok(code.includes('.with_attr("dnd.file_drop", "true")'), code);
    assert.ok(code.includes('.with_attr("dnd.file_extensions", ".png,.tar.gz")'), code);
    assert.ok(code.includes('.with_attr("dnd.file_mimes", "application/gzip,image/*")'), code);
    assert.ok(code.includes('.with_attr("dnd.max_files", "4")'), code);
    assert.ok(code.includes('.with_attr("dnd.max_size_bytes", "2048")'), code);
  }
});

test("keyboard drag fallback, sensor validation, and arrayMove edge cases behave deterministically", () => {
  const defaults = defaultSensors();
  assert.equal(defaults.length, 2);
  assert.deepEqual(defaults[0], { type: "pointer", constraint: { kind: "distance", distance: 0 } });
  assert.deepEqual(defaults[1], { type: "keyboard", stepPx: 24 });

  const keyboardOnly = defaultSensors({ pointer: false, keyboard: { stepPx: 16 } });
  assert.deepEqual(keyboardOnly, [{ type: "keyboard", stepPx: 16 }]);

  assert.throws(() => defaultSensors({ pointer: false, keyboard: false }), StaticEvalError);
  assert.throws(() => pointerSensor({ tolerance: 4 }), /requires "delay"/);
  assert.throws(() => keyboardSensor({ stepPx: 0 }), StaticEvalError);
  assert.throws(() => keyboardSensor({ stepPx: Number.NaN }), StaticEvalError);
  assert.throws(
    // @ts-expect-error intentional unsupported key test
    () => keyboardSensor({ diagonal: true }),
    StaticEvalError,
  );

  // arrayMove handles non-integer, negative, out-of-range, and empty lists safely without mutating input
  const src = Object.freeze(["a", "b", "c"]);
  assert.deepEqual(arrayMove(src, 0, 2), ["b", "c", "a"]);
  assert.deepEqual(arrayMove(src, -1, 2), ["a", "b", "c"]);
  assert.deepEqual(arrayMove(src, 0, 99), ["a", "b", "c"]);
  assert.deepEqual(arrayMove(src, 1.5, 0), ["a", "b", "c"]);
  assert.deepEqual(arrayMove(src, Number.NaN, 0), ["a", "b", "c"]);
  assert.deepEqual(arrayMove([], 0, 0), []);
});

test("cancel/reset state cleanup effects validate context IDs and lower identically across GPUI and Iced", () => {
  assert.throws(() => dnd.cancel(""), StaticEvalError);
  assert.throws(() => dnd.cancel("  board  "), StaticEvalError);
  assert.throws(() => dnd.reset("board\n2"), StaticEvalError);
  assert.throws(() => dnd.reset('{"contextId":"x"}'), StaticEvalError);

  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const [activeArena, setActiveArena] = useUiState("board-main", "activeArena");
    const root = validateAndLowerNode(
      <Column style={{ gap: 8 }}>
        <Button onClick={batch(dnd.cancel("board-main"), setActiveArena.clear)}>
          <Text>Cancel Board</Text>
        </Button>
        <Button onClick={batch(dnd.reset(), dnd.cancel(activeArena), dnd.queryState())}>
          <Text>Reset All ({activeArena})</Text>
        </Button>
      </Column>,
    );
    return { ir: root, localStates: ctx.localStates.decls };
  });

  const { gpui, iced } = compileDualEngines({
    version: 1,
    kind: "page",
    source: "app/page.tsx",
    local_states: localStates,
    root: ir,
  });

  for (const code of [gpui, iced]) {
    assert.ok(code.includes('"dnd"'), code);
    assert.ok(code.includes('"cancel"'), code);
    assert.ok(code.includes('"reset"'), code);
    assert.ok(code.includes('"query_state"'), code);
    assert.ok(code.includes('"board-main"'), code);
  }
});

test("data-*, aria-*, role, darkStyle, and loop_item accepts/items maintain GPUI and Iced parity", () => {
  const contract: RustContractSpec = {
    rsPath: "app/page.rs",
    genTsPath: "app/.draki/page.gen.ts",
    structName: "State",
    messageName: "Message",
    enums: [],
    fields: [
      {
        name: "lanes",
        rustType: "Vec<Vec<String>>",
        tsType: "readonly (readonly string[])[]",
        autoSet: false,
        autoToggle: false,
      },
    ],
    methods: [],
  };

  const { ir, localStates } = runWithEvalContext({}, (ctx) => {
    const model = createContractModelProxy<{ readonly lanes: any }>({
      fields: { lanes: "list_any" },
    });
    const [grabbed] = useUiState("false", "grabbed");

    const root = validateAndLowerNode(
      <DndContext
        id="a11y-dnd"
        sensors={defaultSensors({ pointer: { distance: 4 }, keyboard: { stepPx: 20 } })}
        style={{ backgroundColor: "#ffffff", borderColor: "#e2e8f0", borderWidth: 1 }}
        darkStyle={{ backgroundColor: "#0f172a", borderColor: "#334155", borderWidth: 2 }}
      >
        <Column style={{ gap: 8 }}>
          <Draggable
            id="task-1"
            role="listitem"
            aria-label="Draggable Task 1"
            aria-grabbed={grabbed}
            data-testid="drag-task-1"
            data-priority="high"
            data={{ group: "task", attrs: { "data-priority": "explicit-override" } }}
            darkStyle={{ backgroundColor: "#1e293b", color: "#f8fafc" }}
          >
            <Text>Task 1</Text>
          </Draggable>
          <Droppable
            id="inbox-zone"
            role="region"
            aria-label="Inbox Drop Zone"
            aria-dropeffect="move"
            data-zone="inbox"
            accepts={["task"]}
          >
            <Text>Inbox</Text>
          </Droppable>
          <For each={model.lanes}>
            {(laneItems: any, idx) => (
              <SortableContext id="lane-sort" items={laneItems}>
                <Droppable id="lane-drop" accepts={laneItems} data-lane-index={idx}>
                  <Text>Lane</Text>
                </Droppable>
              </SortableContext>
            )}
          </For>
          <DragOverlay darkStyle={{ backgroundColor: "#111827" }}>
            <Container style={{ padding: 6 }}>
              <Text>Preview</Text>
            </Container>
          </DragOverlay>
        </Column>
      </DndContext>,
    );
    return { ir: root, localStates: ctx.localStates.decls };
  });

  const { gpui, iced } = compileDualEngines(
    {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: localStates,
      root: ir,
    },
    contract,
  );

  for (const code of [gpui, iced]) {
    // Explicit data.attrs overrides colliding node attr `data-priority` without duplicating keys.
    assert.ok(code.includes('.with_attr("data-priority", "explicit-override")'), code);
    assert.ok(!code.includes('.with_attr("data-priority", "high")'), code);
    // Forwarded static and dynamic data-*, aria-*, and role attributes appear in both engines.
    assert.ok(code.includes('.with_attr("aria-label", "Draggable Task 1")'), code);
    assert.ok(code.includes('.with_attr("aria-grabbed",'), code);
    assert.ok(code.includes('.with_attr("data-testid", "drag-task-1")'), code);
    assert.ok(code.includes('.with_attr("role", "listitem")'), code);
    assert.ok(code.includes('.with_attr("aria-dropeffect", "move")'), code);
    assert.ok(code.includes('.with_attr("data-zone", "inbox")'), code);
    assert.ok(code.includes('.with_attr("data-lane-index",'), code);
    // Dark mode tokens are preserved in both GPUI and Iced wrappers.
    assert.ok(code.includes("is_dark"), code);
  }
});
