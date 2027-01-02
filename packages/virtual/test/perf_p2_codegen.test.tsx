/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { describe, test, type TestContext } from "node:test";
import { fileURLToPath } from "node:url";
import {
  Column,
  StaticEvalError,
  Text,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  renderIrToXml,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  withCompilerPlugins,
  type AppIrTree,
  type EngineEmitHelpers,
  type IrDocument,
  type RustContractSpec,
} from "@draki/core";
import {
  VirtualGrid,
  VirtualList,
  VirtualTable,
  emitGpuiVirtualNode,
  emitIcedVirtualNode,
  useVirtualizer,
  virtualCompilerPlugin,
} from "../src/index.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));

describe("@draki/virtual PERF-P2-1 GPUI uniform_list fast-path & scroll-sync codegen", () => {
  test("emits scrollToIndex, scrollToAlign, onEndReached, header, footer, and lazy empty states across GPUI and Iced", async (t: TestContext) => {
    const [{ iced }, { gpui }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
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
      methods: [
        {
          name: "load_more",
          kind: "action",
          params: [{ name: "count", rustType: "usize", tsType: "number" }],
        },
      ],
    };

    const onLoadMore = createContractAction<[count: number]>("LoadMore", { payload: true });

    const doc: IrDocument = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<{
        rows: readonly { name: string }[];
        cards: readonly string[];
      }>(contract);
      const [jumpIdx] = useUiState(15, "jumpIdx");
      const [, setReachedFlag] = useUiState(false, "reachedFlag");

      const fastVirt = useVirtualizer({
        id: "fast-uniform-list",
        count: 100_000,
        estimateSize: 40,
        overscan: 2,
        initialOffset: 320,
        onEndReached: onLoadMore,
        endReachedThreshold: 3,
      });

      const root = validateAndLowerNode(
        <Column style={{ width: "100%", height: "100%" }}>
          <VirtualList
            virtualizer={fastVirt}
            items={model.rows}
            height={400}
            scrollToIndex={jumpIdx}
            scrollToAlign="center"
            empty={<Text>No rows yet</Text>}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualList
            id="extras-fallback-list"
            items={model.rows}
            estimateSize={44}
            height={360}
            header={<Text>Feed Header</Text>}
            footer={<Text>Feed Footer</Text>}
            empty={<Text>Empty Feed</Text>}
            onEndReached={setReachedFlag}
            renderItem={(row) => <Text>{row.name}</Text>}
          />
          <VirtualGrid
            id="empty-aware-grid"
            items={model.cards}
            lanes={2}
            height={300}
            scrollToIndex={4}
            scrollToAlign="end"
            empty={<Text>No cards</Text>}
          >
            {(card) => <Text>{card}</Text>}
          </VirtualGrid>
          <VirtualTable
            id="empty-aware-table"
            items={model.rows}
            estimateRowHeight={36}
            headerHeight={40}
            height={320}
            empty={<Text>No table rows</Text>}
            columns={[{ id: "name", header: "Name", cell: (r) => r.name }]}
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

    runWithEvalContext({}, () => {
      const staticEmpty = validateAndLowerNode(
        <VirtualList
          id="static-empty"
          items={[] as string[]}
          header={<Text>H</Text>}
          footer={<Text>F</Text>}
          empty={<Text>Nothing here</Text>}
        >
          {(item) => <Text>{item}</Text>}
        </VirtualList>,
      );
      const staticXml = renderIrToXml(staticEmpty);
      assert.ok(staticXml.includes("Nothing here"), staticXml);
      assert.ok(staticXml.includes("H") && staticXml.includes("F"), staticXml);

      const staticScrolled = validateAndLowerNode(
        <VirtualList
          id="static-scrolled"
          items={Array.from({ length: 50 }, (_, i) => `Item ${i}`)}
          estimateSize={40}
          height={120}
          overscan={0}
          scrollToIndex={20}
          scrollToAlign="start"
        >
          {(item) => <Text>{item}</Text>}
        </VirtualList>,
      );
      const scrolledXml = renderIrToXml(staticScrolled);
      assert.ok(scrolledXml.includes("Item 20"), scrolledXml);
      assert.ok(!scrolledXml.includes("Item 0"), scrolledXml);

      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList items={["a"]} scrollToIndex={1.5} renderItem={(x) => <Text>{x}</Text>} />,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "scrollToIndex",
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList
              items={["a"]}
              scrollToAlign={"middle" as never}
              renderItem={(x) => <Text>{x}</Text>}
            />,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "scrollToAlign",
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList
              items={["a"]}
              endReachedThreshold={-1}
              renderItem={(x) => <Text>{x}</Text>}
            />,
          ),
        (err: unknown) => err instanceof StaticEvalError && err.prop === "endReachedThreshold",
      );
    });

    const tree: AppIrTree = {
      appDir: "/virtual-perf-p2/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual-perf-p2/app/page.tsx",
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

    const [gpuiFiles, icedFiles] = await Promise.all([
      withCompilerPlugins([virtualCompilerPlugin], () =>
        gpui({ outDir: "out", format: false }).emitAppRouter(tree, {
          projectDir: "/virtual-perf-p2",
        }),
      ),
      withCompilerPlugins([virtualCompilerPlugin], () =>
        iced({ outDir: "out", format: false }).emitAppRouter(tree, {
          projectDir: "/virtual-perf-p2",
        }),
      ),
    ]);

    const gpuiRust = String(gpuiFiles[0]!.content);
    const icedRust = String(icedFiles[0]!.content);

    for (const [label, code] of [
      ["GPUI PERF-P2-1 page", gpuiRust],
      ["Iced PERF-P2-1 page", icedRust],
    ] as const) {
      const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
        input: code,
        encoding: "utf8",
      });
      if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
        t.skip(`rustfmt not installed; skipped syntax validation for ${label}`);
      } else {
        assert.equal(res.status, 0, `${label} failed rustfmt:\n${res.stderr ?? ""}`);
      }
      assert.ok(!code.includes("if true {") && !code.includes("if false {"), code);
      assert.ok(!code.includes("&(&"), code);
    }

    assert.ok(gpuiRust.includes('gpui_sync_scroll_offset("fast-uniform-list"'), gpuiRust);
    assert.ok(
      gpuiRust.includes('gpui_sync_scroll_to_index(__draki_vkey, "fast-uniform-list"'),
      gpuiRust,
    );
    assert.ok(gpuiRust.includes("draki_plugin_virtual::ScrollAlignment::Center"), gpuiRust);
    assert.ok(
      gpuiRust.includes(
        'gpui_check_end_reached(__draki_vkey, "fast-uniform-list", &__draki_vcfg, 3)',
      ),
      gpuiRust,
    );
    assert.ok(gpuiRust.includes('virtual_list_with_extras("fast-uniform-list"'), gpuiRust);
    assert.ok(gpuiRust.includes('virtual_list_with_extras("extras-fallback-list"'), gpuiRust);
    assert.ok(gpuiRust.includes('virtual_grid_with_empty("empty-aware-grid"'), gpuiRust);
    assert.ok(gpuiRust.includes('virtual_table_with_empty("empty-aware-table"'), gpuiRust);
    assert.ok(gpuiRust.includes("if <[_]>::is_empty(&(state.data.rows)[..]) {"), gpuiRust);

    assert.ok(icedRust.includes('iced_sync_scroll_to_index("fast-uniform-list"'), icedRust);
    assert.ok(
      icedRust.includes('iced_check_end_reached("fast-uniform-list", &__draki_end_cfg, 3)'),
      icedRust,
    );
    assert.ok(icedRust.includes('virtual_list_with_extras(Some("fast-uniform-list")'), icedRust);
    assert.ok(
      icedRust.includes('virtual_list_with_extras(Some("extras-fallback-list")'),
      icedRust,
    );
    assert.ok(icedRust.includes('virtual_grid_with_empty(Some("empty-aware-grid")'), icedRust);
    assert.ok(icedRust.includes('virtual_table_with_empty(Some("empty-aware-table")'), icedRust);
    assert.ok(icedRust.includes("if <[_]>::is_empty(__draki_vitems) {"), icedRust);
  });

  test("compiles generated GPUI and Iced virtual expressions cleanly under cargo clippy -D warnings", (t: TestContext) => {
    const state = createStateProxy<{
      rows: string[];
      jump_idx: number;
      heights: Record<number, number>;
    }>();
    const onEnd = createContractAction<[count: number]>("EndReached", { payload: true });
    const onMeasure = createContractAction<[m: unknown]>("Measured", { payload: true });

    const { ir, decls } = runWithEvalContext({}, (ctx) => {
      const lowered = validateAndLowerNode(
        <Column>
          <VirtualList
            id="clippy-fast"
            items={state.rows}
            estimateSize={40}
            overscan={2}
            initialOffset={160}
            height={360}
          >
            {(row) => <Text>{row}</Text>}
          </VirtualList>
          <VirtualList
            id="clippy-full"
            items={state.rows}
            estimateSize={44}
            height="100%"
            scrollToIndex={state.jump_idx}
            scrollToAlign="center"
            onEndReached={onEnd}
            endReachedThreshold={2}
            measuredSizes={state.heights}
            onMeasureItem={onMeasure}
            header={<Text>Header</Text>}
            footer={<Text>Footer</Text>}
            empty={<Text>Empty</Text>}
          >
            {(row) => <Text>{row}</Text>}
          </VirtualList>
          <VirtualGrid
            id="clippy-grid"
            items={state.rows}
            lanes={2}
            gap={8}
            height={300}
            scrollToIndex={3}
            onEndReached={onEnd}
            empty={<Text>Empty Grid</Text>}
          >
            {(row) => <Text>{row}</Text>}
          </VirtualGrid>
          <VirtualTable
            id="clippy-table"
            items={state.rows}
            estimateRowHeight={36}
            headerHeight={40}
            height={320}
            empty={<Text>Empty Table</Text>}
            columns={[{ id: "c", header: "Col", cell: (r) => <Text>{r}</Text> }]}
          />
        </Column>,
      );
      return { ir: lowered, decls: ctx.localStates.decls };
    });

    const nodes = ir.children.map((c) => {
      assert.equal(c.kind, "node");
      return c.node;
    });

    const makeHelpers = (engine: "gpui" | "iced"): EngineEmitHelpers => ({
      engine,
      isRoutedPage: true,
      devtools: false,
      emitChild: () =>
        engine === "gpui" ? "gpui::div().into_any_element()" : "iced::widget::Space::new()",
      emitLoopChild: (_node, opts) =>
        engine === "gpui"
          ? `{ let _ = (${opts.itemVar}, ${opts.indexVar}); gpui::div().into_any_element() }`
          : `{ let _ = (${opts.itemVar}, ${opts.indexVar}); iced::widget::Space::new() }`,
      emitSingleChild: () =>
        engine === "gpui" ? "gpui::div().into_any_element()" : "iced::widget::Space::new()",
      emitStringRefExpr: () => '""',
      emitOwnedStringExpr: () => '"".to_string()',
      emitBoolExpr: () => "false",
      emitStringListExpr: () => "Vec::new()",
      emitItemsSliceExpr: () => (engine === "gpui" ? "&(state.rows)[..]" : "&state.rows"),
      emitExpr: (e) => {
        if (e.kind === "state") {
          const prefix = e.source === "ui" ? "state.ui." : "state.";
          return `${prefix}${e.path.join(".")}`;
        }
        return "0";
      },
      emitLength: (val) => {
        if (!val || val.kind !== "length") return undefined;
        if (val.mode === "fixed") {
          return engine === "gpui"
            ? `gpui::px(${val.value}.0_f32)`
            : `iced::Length::Fixed(${val.value}.0_f32)`;
        }
        if (val.mode === "fill") {
          return engine === "iced" ? "iced::Length::Fill" : undefined;
        }
        return undefined;
      },
      isUnitAction: () => false,
      getLocalSetterDecl: (field) => decls.find((d) => d.id === field),
      emitUnitAction: () => "RouteEvent::Noop",
      emitEventCallback: ({ eventParam, eventType, payloadExpr }) => {
        if (engine === "gpui") {
          return `move |${eventParam}: ${eventType}, _window: &mut gpui::Window, _cx: &mut gpui::App| { let _ = ${payloadExpr}; }`;
        }
        return `move |${eventParam}| { let _ = ${payloadExpr}; RouteEvent::Dispatched }`;
      },
      allocElementId: (_prefix, explicitId) => `"${explicitId ?? "v"}"`,
      allocScrollHandleKey: (explicitId) => `"page_${explicitId ?? "v"}"`,
    });

    const gpuiExprs = nodes.map((n) => emitGpuiVirtualNode(n, makeHelpers("gpui"))!);
    const icedExprs = nodes.map((n) => emitIcedVirtualNode(n, makeHelpers("iced"))!);

    const probeCargo = spawnSync("cargo", ["--version"], { encoding: "utf8" });
    if (probeCargo.error && (probeCargo.error as NodeJS.ErrnoException).code === "ENOENT") {
      t.skip("cargo not installed; skipped cargo clippy verification of generated code");
      return;
    }

    const repoRoot = resolve(__dirname, "../../..");
    const pluginPath = resolve(repoRoot, "plugins/draki-plugin-virtual").replace(/\\/g, "/");
    const targetDir = process.env.CARGO_TARGET_DIR ?? resolve(repoRoot, "target");
    const scratchDir = mkdtempSync(join(tmpdir(), "draki-virtual-clippy-"));
    try {
      mkdirSync(join(scratchDir, "src"), { recursive: true });
      for (const workspaceMeta of ["rust-toolchain.toml", "Cargo.lock"]) {
        const srcMeta = join(repoRoot, workspaceMeta);
        if (existsSync(srcMeta)) {
          copyFileSync(srcMeta, join(scratchDir, workspaceMeta));
        }
      }
      writeFileSync(
        join(scratchDir, "Cargo.toml"),
        [
          "[package]",
          'name = "draki-virtual-codegen-clippy-check"',
          'version = "0.0.0"',
          'edition = "2024"',
          "",
          "[dependencies]",
          `draki-plugin-virtual = { path = "${pluginPath}", features = ["gpui", "iced"] }`,
          "",
        ].join("\n"),
        "utf8",
      );

      const uiFields = decls.map((d) => {
        const rustTy =
          d.kind === "float"
            ? "f32"
            : d.kind === "bool"
              ? "bool"
              : d.kind === "string"
                ? "String"
                : "i32";
        return `    pub ${d.id}: ${rustTy},`;
      });

      const libRs = [
        "#![deny(",
        "    warnings,",
        "    clippy::needless_borrow,",
        "    clippy::redundant_locals,",
        "    clippy::possible_missing_else",
        ")]",
        "use draki_plugin_virtual::gpui::__reexport_gpui as gpui;",
        "use draki_plugin_virtual::iced::__reexport_iced as iced;",
        "use gpui::prelude::*;",
        "",
        "#[allow(dead_code)]",
        "#[derive(Clone, Debug)]",
        "pub enum RouteEvent {",
        "    Noop,",
        "    Dispatched,",
        "    Batch(Vec<RouteEvent>),",
        "}",
        "",
        "#[allow(dead_code)]",
        "pub struct UiState {",
        ...uiFields,
        "}",
        "",
        "#[allow(dead_code)]",
        "pub struct State {",
        "    pub rows: Vec<String>,",
        "    pub jump_idx: i32,",
        "    pub heights: std::collections::BTreeMap<usize, f32>,",
        "    pub ui: UiState,",
        "}",
        "",
        "pub struct Inputs;",
        "impl Inputs {",
        "    pub fn ensure_scroll_handle(&self, _key: &str, _id: Option<&str>) -> gpui::ScrollHandle {",
        "        gpui::ScrollHandle::new()",
        "    }",
        "}",
        "",
        "fn into_iced_el<'a, M>(el: impl Into<iced::Element<'a, M>>) -> iced::Element<'a, M> {",
        "    el.into()",
        "}",
        "",
        "pub fn check_gpui(",
        "    state: &State,",
        "    inputs: &Inputs,",
        "    window: &mut gpui::Window,",
        "    cx: &mut gpui::App,",
        ") -> Vec<gpui::AnyElement> {",
        `    vec![${gpuiExprs.join(",\n")}]`,
        "}",
        "",
        "pub fn check_iced(state: &State) -> Vec<iced::Element<'_, RouteEvent>> {",
        `    vec![${icedExprs.map((e) => `into_iced_el(${e})`).join(",\n")}]`,
        "}",
        "",
      ].join("\n");

      writeFileSync(join(scratchDir, "src/lib.rs"), libRs, "utf8");
      const forceOffline =
        process.env.CARGO_NET_OFFLINE === "true" || process.env.CARGO_NET_OFFLINE === "1";
      const cargoEnv: NodeJS.ProcessEnv = {
        ...process.env,
        CARGO_TARGET_DIR: targetDir,
      };
      if (
        process.platform === "linux" &&
        !cargoEnv.RUST_FONTCONFIG_DLOPEN &&
        spawnSync("pkg-config", ["--exists", "fontconfig"]).status !== 0
      ) {
        cargoEnv.RUST_FONTCONFIG_DLOPEN = "1";
      }

      const isCargoOfflineCacheError = (stderr: string): boolean =>
        stderr.includes("offline mode (via `--offline`)") ||
        stderr.includes("--offline was specified") ||
        stderr.includes("can't make HTTP request in the offline mode");

      const runClippy = (offline: boolean) =>
        spawnSync(
          "cargo",
          [
            "clippy",
            ...(offline ? ["--offline"] : []),
            "--all-targets",
            "--",
            "-D",
            "warnings",
          ],
          {
            cwd: scratchDir,
            encoding: "utf8",
            env: cargoEnv,
          },
        );

      let clippyRes = runClippy(true);
      if (
        clippyRes.status !== 0 &&
        !forceOffline &&
        isCargoOfflineCacheError(clippyRes.stderr ?? "")
      ) {
        clippyRes = runClippy(false);
      }
      assert.equal(
        clippyRes.status,
        0,
        `Generated GPUI/Iced virtual code failed cargo clippy:\n${clippyRes.stderr ?? ""}\n--- LIB.RS ---\n${libRs}`,
      );
    } finally {
      rmSync(scratchDir, { recursive: true, force: true });
    }
  });
});
