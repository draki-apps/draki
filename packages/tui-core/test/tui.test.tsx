/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Chart,
  Checkbox,
  Column,
  Container,
  Divider,
  For,
  Grid,
  Input,
  Link,
  Markdown,
  Modal,
  Motion,
  MouseArea,
  PaneGrid,
  Progress,
  QrCode,
  Radio,
  RichText,
  Row,
  ScrollArea,
  Select,
  Show,
  Slider,
  Spacer,
  Span,
  Stack,
  StaticEvalError,
  Switch,
  Table,
  Text,
  TextEditor,
  Tooltip,
  batch,
  clipboard,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  dialog,
  notify,
  pluginEffect,
  runWithEvalContext,
  setActiveStylePlugin,
  useMarkdown,
  useParams,
  usePathname,
  useRoute,
  useSearchParams,
  useTextEditor,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  windows,
  type AppIrTree,
  type RustContractSpec,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import {
  TuiBox,
  TuiGauge,
  TuiList,
  TuiSparkline,
  TuiStatusBar,
  ViewIdCounter,
  emitTuiNode,
  formatRustCode,
  generateTuiAppRs,
  tui,
  tuiTarget,
} from "../src/index.ts";
import { allocWidgetIdExpr } from "../src/emit/context.ts";
import { emitAppMessageExpr } from "../src/emit/actions.ts";
import { emitIrBoolExpr, emitIrExpr } from "../src/emit/expr.ts";
import { createViewHoistPool } from "../src/emit/hoist.ts";
import { emitAsStrExpr, emitBoolExpr, emitFloatValueExpr } from "../src/emit/messages.ts";
import { assertIdent, escapeRustString, formatF64, formatFloat } from "../src/emit/primitives.ts";
import { AutoMessageCollector, emitAutoStateModule } from "../src/state_emit.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(
      `rustfmt failed to spawn (${res.error.message}); install rustfmt to run syntax checks`,
    );
  }
  assert.equal(
    res.status,
    0,
    `Generated Rust failed rustfmt syntax check:\n${res.stderr}`,
  );
}

/**
 * Compiles and executes a generated TUI Rust module in a fully isolated temp crate
 * (never polluting the workspace `target/` directory) with `#![deny(warnings)]`.
 */
function runIsolatedCargoProbe(opts: {
  probeName: string;
  generatedRs: string;
  extraFiles?: Record<string, string>;
  testBodyRs: string;
}): void {
  const repoRoot = resolve(import.meta.dirname, "../../..");
  const tuiCratePath = join(repoRoot, "plugins/draki-tui-core");
  const opsCratePath = join(repoRoot, "crates/draki-ops");
  const lockfile = join(repoRoot, "Cargo.lock");

  const scratch = mkdtempSync(join(tmpdir(), `draki-tui-${opts.probeName}-`));
  try {
    mkdirSync(join(scratch, "src/generated"), { recursive: true });
    if (existsSync(lockfile)) {
      copyFileSync(lockfile, join(scratch, "Cargo.lock"));
    }
    writeFileSync(
      join(scratch, "Cargo.toml"),
      [
        "[package]",
        `name = ${JSON.stringify(`draki-tui-${opts.probeName}`)}`,
        'version = "0.1.0"',
        'edition = "2024"',
        "",
        "[dependencies]",
        `draki-tui-core = { path = ${JSON.stringify(tuiCratePath)} }`,
        `draki-ops = { path = ${JSON.stringify(opsCratePath)} }`,
        "",
      ].join("\n"),
    );
    writeFileSync(join(scratch, "src/generated/mod.rs"), opts.generatedRs);
    if (opts.extraFiles) {
      for (const [relPath, content] of Object.entries(opts.extraFiles)) {
        const abs = join(scratch, relPath);
        mkdirSync(resolve(abs, ".."), { recursive: true });
        writeFileSync(abs, content);
      }
    }
    writeFileSync(
      join(scratch, "src/lib.rs"),
      `#![deny(warnings)]\npub mod generated;\n\n${opts.testBodyRs}\n`,
    );

    const cargoArgs = existsSync(lockfile)
      ? ["test", "--offline", "--quiet"]
      : ["test", "--quiet"];
    const cargoRes = spawnSync("cargo", cargoArgs, {
      cwd: scratch,
      env: {
        ...process.env,
        CARGO_TARGET_DIR: join(scratch, "target"),
      },
      encoding: "utf8",
    });
    if (cargoRes.error) {
      assert.fail(`Failed to spawn cargo: ${cargoRes.error.message}`);
    }
    assert.equal(
      cargoRes.status,
      0,
      `Generated TUI Rust probe (${opts.probeName}) failed cargo test:\nSTDOUT:\n${cargoRes.stdout}\nSTDERR:\n${cargoRes.stderr}`,
    );
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

describe("@draki/tui-core TUI primitives and codegen", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("validates, lowers, and emits all 5 TUI-specific primitives, edge variants, and rejects invalid usage", () => {
    const state = createStateProxy<{
      items: string[];
      selected: string;
      progress: number;
      metrics: number[];
      status: string;
    }>();
    const onSelect = createContractAction<[string]>("SelectItem", { payload: true });

    const raw = (
      <TuiBox title="Dashboard" borderType="rounded" class="w-full h-full p-2">
        <TuiGauge value={state.progress} min={0} max={100} label="Build" title="Progress" />
        <TuiGauge ratio={0.42} />
        <TuiGauge value={75} />
        <TuiSparkline title="Throughput" data={state.metrics} max={100} />
        <TuiSparkline title="Static" values="-5, 2.6, 8, 3, 9" />
        <TuiList
          title="Services"
          options={state.items}
          selected={state.selected}
          highlightSymbol="> "
          onSelect={onSelect}
        />
        <TuiStatusBar left="NORMAL" center={state.status} right="q: quit" />
        <TuiStatusBar label="READY" />
        <TuiStatusBar>
          <Text>LeftOnly</Text>
        </TuiStatusBar>
        <TuiStatusBar>
          <Text>Left</Text>
          <Text>Right</Text>
        </TuiStatusBar>
      </TuiBox>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "TuiBox");

    const rust = emitTuiNode(ir, {
      mode: {
        kind: "routed_page",
        pages: [{ segments: [], variantName: "Home" }],
        msgPath: "page_home_msg::Message",
        appMsgVariant: "PageHome",
      },
      idCounter: new ViewIdCounter(),
    });
    assertValidRustSyntax(`fn _check() { let _ = ${rust}; }`);

    assert.ok(rust.includes('draki_tui_core::tui_box(Some(("Dashboard").to_string()), draki_tui_core::TuiBorder::Rounded'));
    assert.ok(rust.includes(".width(draki_tui_core::TuiLength::Fill).height(draki_tui_core::TuiLength::Fill)"));
    assert.ok(rust.includes(".padding(draki_tui_core::TuiPadding::new(1u16, 1u16, 1u16, 1u16))"));
    assert.ok(rust.includes('draki_tui_core::tui_gauge(draki_tui_core::normalized_ratio((state.progress) as f32, 0.0_f32, 100.0_f32), Some(("Build").to_string())).title("Progress")'));
    assert.ok(rust.includes("draki_tui_core::tui_gauge(0.42_f64, None)"));
    assert.ok(rust.includes("draki_tui_core::tui_gauge(0.75_f64, None)"));
    assert.ok(rust.includes("state.metrics.iter()"));
    assert.ok(rust.includes(".max_value(100u64)"));
    assert.ok(rust.includes("vec![0u64, 3u64, 8u64, 3u64, 9u64]"));
    assert.ok(rust.includes("state.items.iter()"));
    assert.ok(rust.includes(".selected_value(AsRef::<str>::as_ref(&state.selected).to_string())"));
    assert.ok(rust.includes('.title("Services")'));
    assert.ok(rust.includes('.highlight_symbol("> ")'));
    assert.ok(rust.includes("page_home_msg::Message::SelectItem(__v)"));
    assert.ok(rust.includes('draki_tui_core::tui_status_bar("NORMAL", AsRef::<str>::as_ref(&state.status).to_string(), "q: quit")'));
    assert.ok(rust.includes('draki_tui_core::tui_status_bar("READY", "", "")'));

    // Numeric index selection path on TuiList
    const idxIr = runWithEvalContext({}, (ctx) => {
      const [idx, setIdx] = useUiState(0, "idx");
      const root = validateAndLowerNode(
        <TuiList options={["one", "two"]} selected={idx} onSelect={setIdx} />,
      );
      return { root, decls: ctx.localStates.decls };
    });
    const idxRust = generateTuiAppRs(
      {
        appDir: "/tmp/idx/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/idx/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: { version: 1, kind: "page", source: "app/page.tsx", local_states: idxIr.decls, root: idxIr.root },
          },
        ],
      },
      "/tmp/idx/src/generated",
    );
    assertValidRustSyntax(idxRust);
    assert.ok(idxRust.includes(".on_select_index(move |__idx: usize|"));

    // Leaf widget child rejection (verifying both tag and error reason)
    assert.throws(
      () =>
        validateAndLowerNode(
          <TuiGauge value={0.5}>
            <Text>Invalid</Text>
          </TuiGauge>,
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "TuiGauge" &&
        /cannot contain nested widget node/i.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          <TuiSparkline values="1,2,3">
            <Text>Invalid</Text>
          </TuiSparkline>,
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "TuiSparkline" &&
        /cannot contain nested widget node/i.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          <TuiList options={["a"]}>
            <Text>Invalid</Text>
          </TuiList>,
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "TuiList" &&
        /cannot contain nested widget node/i.test(err.message),
    );
    assert.throws(
      () =>
        emitTuiNode(validateAndLowerNode(<TuiSparkline values="1, bad, 3" />), {
          mode: { kind: "routed_page", pages: [] },
        }),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "TuiSparkline" &&
        /finite number/i.test(err.message),
    );
    assert.throws(
      () =>
        emitTuiNode(
          { tag: "UnknownWidget", props: {}, children: [] },
          { mode: { kind: "routed_page", pages: [] } },
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "UnknownWidget" &&
        /not supported by @draki\/tui-core/i.test(err.message),
    );
  });

  test("emits AND compiles contract + combined state + CSE hoisting + layouts + parallel slots + pluginEffect", () => {
    const projectDir = "/tmp/draki-tui-contract-probe";
    const contract: RustContractSpec = {
      rsPath: `${projectDir}/app/items/[id]/page.rs`,
      structName: "ItemModel",
      messageName: "Message",
      hasNewConstructor: true,
      enums: [
        {
          name: "FilterKind",
          variants: [
            { name: "All", value: "all" },
            { name: "Open", value: "open" },
          ],
        },
      ],
      fields: [
        { name: "title", rustType: "String", tsType: "string", autoSet: true, autoToggle: false },
        { name: "archived", rustType: "bool", tsType: "boolean", autoSet: false, autoToggle: true },
        { name: "filter", rustType: "FilterKind", tsType: "string", autoSet: true, autoToggle: false },
      ],
      methods: [
        { name: "summary", kind: "getter", params: [], returnTsType: "string", onMount: false },
        { name: "reload", kind: "action", params: [], onMount: true },
        {
          name: "fetch_remote",
          kind: "async_action",
          params: [],
          thenMethod: "on_remote_loaded",
          thenPayloadRustType: "String",
          onMount: false,
        },
        {
          name: "on_remote_loaded",
          kind: "action",
          params: [{ name: "payload", rustType: "String", tsType: "string" }],
          onMount: false,
        },
      ],
    };

    const itemPageIr = runWithEvalContext({}, (ctx) => {
      const params = useParams<{ id: string }>();
      const search = useSearchParams();
      const pathname = usePathname();
      const model = createContractModelProxy<any>({
        fields: { title: "str", archived: "bool", filter: "str" },
        getters: { summary: { kind: "str" } },
      });
      const toggleArchived = createContractAction("ToggleArchived");
      const setFilter = createContractAction<[string]>("SetFilter", { enumType: "FilterKind" });
      const fetchRemote = createContractAction("FetchRemote");
      const [picked, setPicked] = useUiState("", "picked");
      const [showHelp, setShowHelp] = useUiState(false, "showHelp");

      const root = validateAndLowerNode(
        <Column class="w-full h-full gap-2">
          <Text>
            Item #{params.id} ({search.get("tab")}) @ {pathname}: {model.summary()} / {model.summary()}
          </Text>
          <Button onClick={batch(toggleArchived, setShowHelp.toggle)}>Toggle</Button>
          <Button onClick={setFilter("open")}>Open Only</Button>
          <Button onClick={fetchRemote}>Fetch</Button>
          <Button onClick={dialog.openFile(setPicked)}>Pick</Button>
          <Button onClick={notify("Saved", params.id)}>Notify</Button>
          <Button onClick={pluginEffect("custom", "ping", ["ok"])}>Ping</Button>
          <Show when={showHelp}>
            <Text>Picked: {picked}</Text>
          </Show>
        </Column>,
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/items/[id]/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const sidebarDefaultIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/@sidebar/default.tsx",
      local_states: [],
      root: validateAndLowerNode(<Text>Default Sidebar</Text>),
    }));

    const homeIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: [],
      root: validateAndLowerNode(
        <Column>
          <Link href="/items/42?tab=info">Go to item 42</Link>
          <Link back>Back</Link>
          <Link forward>Forward</Link>
        </Column>,
      ),
    }));

    const properLayoutIr = {
      version: 1 as const,
      kind: "layout" as const,
      source: "app/layout.tsx",
      local_states: [],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node" as const,
            node: {
              tag: "Row",
              props: {},
              children: [
                {
                  kind: "node" as const,
                  node: { tag: "Slot", props: { name: { kind: "string" as const, value: "sidebar" } }, children: [] },
                },
                {
                  kind: "node" as const,
                  node: { tag: "Slot", props: { name: { kind: "string" as const, value: "children" } }, children: [] },
                },
              ],
            },
          },
        ],
      },
    };

    const tree: AppIrTree = {
      appDir: `${projectDir}/app`,
      layouts: [
        {
          segments: [],
          tsxPath: `${projectDir}/app/layout.tsx`,
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["sidebar"],
          parallelSlotIndices: [0],
          ir: properLayoutIr,
        },
      ],
      parallelSlots: [
        {
          name: "sidebar",
          layoutIndex: 0,
          baseSegments: [],
          pascalId: "RootSidebar",
          fieldName: "root_sidebar",
          pages: [],
          fallback: {
            tsxPath: `${projectDir}/app/@sidebar/default.tsx`,
            moduleName: "slot_root_sidebar_default",
            appMsgVariant: "SlotRootSidebarDefault",
            viewFnName: "view_slot_root_sidebar_default",
            ir: sidebarDefaultIr,
          },
        },
      ],
      pages: [
        {
          segments: [],
          tsxPath: `${projectDir}/app/page.tsx`,
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: homeIr,
        },
        {
          segments: [
            { kind: "static", name: "items" },
            { kind: "dynamic", name: "id" },
          ],
          tsxPath: `${projectDir}/app/items/[id]/page.tsx`,
          rsPath: contract.rsPath,
          contract,
          variantName: "ItemsId",
          moduleName: "page_items_id",
          appMsgVariant: "PageItemsId",
          viewFnName: "view_page_items_id",
          params: ["id"],
          layoutIndices: [0],
          ir: itemPageIr,
        },
      ],
    };

    const target = tui({ outDir: "./src/generated", format: true });
    assert.equal(target.name, "tui");
    assert.equal(tuiTarget, tui);

    const files = target.emitAppRouter(tree, { projectDir });
    assert.equal(files.length, 1);
    const code = String(files[0]!.content);
    assertValidRustSyntax(code);

    const hoistMatch = code.match(/let (__draki_c\d+) = state\.data\.summary\(\);/);
    assert.ok(hoistMatch, "expected CSE hoisting for repeated state.data.summary() call");
    const hoistedIdent = hoistMatch[1]!;
    assert.ok(
      code.split(hoistedIdent).length - 1 >= 3,
      "expected hoisted binding to be declared once and referenced twice",
    );
    assert.match(code, /PluginEvent::new\(\s*"dialog",\s*"pick_file"/);
    assert.match(code, /PluginEvent::new\(\s*"notification",\s*"send"/);
    assert.match(code, /PluginEvent::new\(\s*"custom",\s*"ping"/);
    assert.ok(code.includes("on_remote_loaded"));
    assert.ok(code.includes("reload"));
    assert.ok(code.includes("FilterKind::Open"));
    assert.ok(code.includes("pub enum RootSidebarSlotState"));
    assert.ok(code.includes('router.query("tab")'));

    // Compile AND run the contract + combined-state + layout + parallel-slot module!
    runIsolatedCargoProbe({
      probeName: "contract-router",
      generatedRs: code,
      extraFiles: {
        "app/items/[id]/page.rs": [
          "#[derive(Debug, Clone, PartialEq, Eq, Default)]",
          "pub enum FilterKind { #[default] All, Open }",
          "",
          "#[derive(Debug, Default)]",
          "pub struct ItemModel {",
          "    pub id: String,",
          "    pub title: String,",
          "    pub archived: bool,",
          "    pub filter: FilterKind,",
          "    pub reload_count: usize,",
          "}",
          "",
          "impl ItemModel {",
          "    pub fn new(id: String) -> Self {",
          "        Self { id: id.clone(), title: format!(\"Item-{id}\"), ..Self::default() }",
          "    }",
          "    pub fn summary(&self) -> String {",
          "        format!(\"{}:{}:{}\", self.title, self.archived, self.reload_count)",
          "    }",
          "    pub fn reload(&mut self) { self.reload_count += 1; }",
          "    pub fn fetch_remote(&self) -> impl std::future::Future<Output = String> + Send + 'static {",
          '        async { "remote-ok".to_string() }',
          "    }",
          "    pub fn on_remote_loaded(&mut self, payload: String) { self.title = payload; }",
          "}",
        ].join("\n"),
      },
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use draki_tui_core::crossterm::event::{KeyCode, KeyModifiers};",
        "    use crate::generated::App;",
        "",
        "    #[test]",
        "    fn contract_combined_state_layout_and_parallel_slot_execute_cleanly() {",
        "        let mut driver = App::test_driver();",
        "        driver.render(100, 24).unwrap();",
        '        assert!(driver.buffer_text().contains("Default Sidebar"));',
        "        // Activate Link /items/42?tab=info -> mounts ItemModel::new(\"42\") + on_mount reload()",
        "        driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();",
        "        driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();",
        '        let item_buf = driver.buffer_text();',
        '        assert!(item_buf.contains("Item #42 (info) @ /items/42: Item-42:false:1 / Item-42:false:1"), "buf:\\n{item_buf}");',
        "        // Activate Toggle button -> combined batch(ToggleArchived + showHelp.toggle)",
        "        driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();",
        "        driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();",
        '        let toggled_buf = driver.buffer_text();',
        '        assert!(toggled_buf.contains("Item-42:true:1"), "buf:\\n{toggled_buf}");',
        '        assert!(toggled_buf.contains("Picked:"));',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("generated full-featured TUI Rust application compiles cleanly and executes headless TestBackend flows", () => {
    const homeEval = runWithEvalContext({}, (ctx) => {
      const [count, setCount] = useUiState(0, "count");
      const [query, setQuery] = useUiState("", "query");
      const [items, setItems] = useUiState(["alpha.md", "beta.md"], "items");
      const [showModal, setShowModal] = useUiState(false, "showModal");
      const [selectedSvc, setSelectedSvc] = useUiState("api", "selectedSvc");
      const [level] = useUiState(40, "level");
      const theme = useTheme();
      const route = useRoute();
      useWindowTitle("Draki TUI — ", count);

      const filtered = items.filter((item) => item.containsCi(query));

      const raw = (
        <Stack class="w-full h-full">
          <Container class="w-full h-full p-2 bg-white dark:bg-zinc-950">
            <Column class="w-full h-full gap-2">
              <Row class="w-full items-center gap-2">
                <Text class="font-bold text-zinc-900 dark:text-zinc-50">
                  Notes ({filtered.len()}) Count={count}
                </Text>
                <Spacer />
                <Button
                  onClick={batch(setCount.inc(1), setItems.push(query), setQuery.clear)}
                  class="bg-blue-600 text-white"
                >
                  Add
                </Button>
                <Button
                  onClick={theme.toggle}
                  data-dark={theme.isDark}
                  class="bg-zinc-200 dark:bg-zinc-800 data-[dark]:text-white"
                >
                  {theme.current}
                </Button>
                <Button onClick={setShowModal(true)}>Modal</Button>
                <Link href="/settings" data-active={route.is("/settings")}>
                  Settings
                </Link>
              </Row>

              <Input id="search" value={query} onChange={setQuery} placeholder="Search..." />
              <Divider />

              <TuiBox title="Metrics" borderType="rounded">
                <TuiGauge value={level} min={0} max={100} label="Load" />
                <TuiSparkline title="CPU" values="2,5,8,4,9" max={10} />
                <TuiList
                  title="Services"
                  options={["api", "worker", "cron"]}
                  selected={selectedSvc}
                  onSelect={setSelectedSvc}
                />
              </TuiBox>

              <RichText>
                Status: <Span class="font-bold text-emerald-500">Live</Span>
              </RichText>

              <Motion initial={{ opacity: 0 }} animate={{ opacity: 1 }}>
                <ScrollArea class="w-full h-full">
                  <Show
                    when={filtered.len().gt(0)}
                    fallback={<Text>No matching notes</Text>}
                  >
                    <For each={filtered}>
                      {(item, idx) => (
                        <Row class="w-full gap-2">
                          <Text>
                            {idx}: {item}
                          </Text>
                          <Button onClick={setItems.removeAt(idx)}>Del</Button>
                        </Row>
                      )}
                    </For>
                  </Show>
                </ScrollArea>
              </Motion>

              <TuiStatusBar>
                <Text>TUI</Text>
                <Text>{route.pathname}</Text>
                <Text>{theme.current}</Text>
              </TuiStatusBar>
            </Column>
          </Container>

          <Modal open={showModal} onClose={setShowModal(false)}>
            <Column class="gap-1">
              <Text class="font-bold">Confirm Action</Text>
              <Button onClick={setShowModal(false)}>Dismiss</Button>
            </Column>
          </Modal>
        </Stack>
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        window_title: ctx.localStates.windowTitle,
        root: validateAndLowerNode(raw),
      };
    });

    const settingsEval = runWithEvalContext({}, (ctx) => {
      const [checked, setChecked] = useUiState(false, "checked");
      const [enabled, setEnabled] = useUiState(true, "enabled");
      const [level, setLevel] = useUiState(40, "level");
      const [mode, setMode] = useUiState("Paper", "mode");
      const [tableRows] = useUiState(["RowAlpha", "RowBeta"], "tableRows");
      const editor = useTextEditor("draft", "editor");
      const preview = useMarkdown("# Settings Preview", "preview");

      const raw = (
        <Column class="w-full h-full gap-1">
          <Row class="gap-2">
            <Link back>Back</Link>
            <Link forward>Forward</Link>
          </Row>
          <Checkbox label="Confirm" checked={checked} onToggle={setChecked} />
          <Switch label="Autosave" checked={enabled} onToggle={setEnabled} />
          <Slider min={0} max={100} step={10} value={level} onChange={setLevel} />
          <Progress min={0} max={100} value={level} />
          <Select options={["Paper", "Obsidian"]} value={mode} onChange={setMode} />
          <Radio label="Obsidian" value="Obsidian" selected={mode} onSelect={setMode} />
          <Tooltip content="Hover tip">
            <MouseArea onClick={setEnabled.toggle}>
              <Text>Interactive Area</Text>
            </MouseArea>
          </Tooltip>
          <Chart
            chartType="bar"
            labels={["A", "B"]}
            series={[{ label: "Hits", values: [10, 25] }]}
          />
          <Table
            rows={tableRows}
            columns={[{ header: "Item", render: (r) => <Text>{r}</Text> }]}
          />
          <Grid columns={2}>
            <TextEditor content={editor} syncPreview={preview} />
            <Markdown items={preview} />
          </Grid>
          <PaneGrid
            axis="vertical"
            panes={[
              { title: "Left", content: <Text>Pane L</Text> },
              { title: "Right", content: <Text>Pane R</Text> },
            ]}
          />
          <QrCode value="https://draki.dev" />
        </Column>
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/settings/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(raw),
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/draki-tui-e2e/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/draki-tui-e2e/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: homeEval,
        },
        {
          segments: [{ kind: "static", name: "settings" }],
          tsxPath: "/tmp/draki-tui-e2e/app/settings/page.tsx",
          variantName: "Settings",
          moduleName: "page_settings",
          appMsgVariant: "PageSettings",
          viewFnName: "view_page_settings",
          params: [],
          layoutIndices: [],
          ir: settingsEval,
        },
      ],
    };

    const generatedRs = generateTuiAppRs(tree, "/tmp/draki-tui-e2e/src/generated", {
      defaultTheme: "dark",
    });
    assertValidRustSyntax(generatedRs);
    assert.ok(/let __draki_c\d+ = draki_ops::filter\(/.test(generatedRs));

    runIsolatedCargoProbe({
      probeName: "full-e2e",
      generatedRs,
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use draki_tui_core::crossterm::event::{KeyCode, KeyModifiers};",
        "    use draki_tui_core::TuiApplication;",
        "    use crate::generated::{App, ThemeMode};",
        "",
        "    #[test]",
        "    fn generated_tui_app_runs_end_to_end_on_test_backend() {",
        "        let mut driver = App::test_driver();",
        "        driver.render(100, 44).unwrap();",
        '        assert_eq!(driver.app().title(), "Draki TUI — 0");',
        "        let frame0 = driver.buffer_text();",
        '        assert!(frame0.contains("Notes (2) Count=0"), "frame0:\\n{frame0}");',
        '        assert!(frame0.contains("Metrics") && frame0.contains("Load") && frame0.contains("Services"));',
        "",
        "        // Focus Input (index 4), type \"gamma.md\" -> live CSE filter shows fallback \"No matching notes\"",
        "        let input_rect = driver.focusable_rect(4).unwrap();",
        "        driver.click(input_rect.x, input_rect.y).unwrap();",
        '        driver.send_text("gamma.md").unwrap();',
        '        assert!(driver.buffer_text().contains("No matching notes"));',
        "",
        "        // Click Add button (index 0) -> batch(count+=1, push query, clear query) => Notes (3) Count=1",
        "        let add_rect = driver.focusable_rect(0).unwrap();",
        "        driver.click(add_rect.x + 1, add_rect.y).unwrap();",
        '        assert_eq!(driver.app().title(), "Draki TUI — 1");',
        "        let after_add = driver.buffer_text();",
        '        assert!(after_add.contains("Notes (3) Count=1"), "after_add:\\n{after_add}");',
        '        assert!(after_add.contains("gamma.md"));',
        "",
        "        // Click Del on first For item (index 6) -> removeAt(0) removes alpha.md => Notes (2)",
        "        let del_rect = driver.focusable_rect(6).unwrap();",
        "        driver.click(del_rect.x + 1, del_rect.y).unwrap();",
        "        let after_del = driver.buffer_text();",
        '        assert!(after_del.contains("Notes (2) Count=1"), "after_del:\\n{after_del}");',
        '        assert!(!after_del.contains("alpha.md"));',
        "",
        "        // Click Theme toggle (index 1) -> switches dark -> light",
        "        let theme_rect = driver.focusable_rect(1).unwrap();",
        "        driver.click(theme_rect.x + 1, theme_rect.y).unwrap();",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Light);",
        "",
        "        // Click Modal button (index 2) -> opens Modal, inside-card click stays open, backdrop click dismisses",
        "        let modal_rect = driver.focusable_rect(2).unwrap();",
        "        driver.click(modal_rect.x + 1, modal_rect.y).unwrap();",
        "        let modal_buf = driver.buffer_text();",
        '        assert!(modal_buf.contains("Confirm Action"));',
        '        assert!(modal_buf.contains("Notes (2) Count=1"), "translucent backdrop must preserve background");',
        "        // Focus is trapped inside modal (only Close button focusable).",
        "        assert_eq!(driver.focusable_count(), 1);",
        "        let close_rect = driver.focusable_rect(0).unwrap();",
        "        driver.click(close_rect.x, close_rect.y.saturating_sub(1)).unwrap();",
        '        assert!(driver.buffer_text().contains("Confirm Action"), "clicking inside modal card must not dismiss");',
        "        driver.click(0, 0).unwrap();",
        '        assert!(!driver.buffer_text().contains("Confirm Action"));',
        "",
        "        // Click Settings Link (index 3) -> navigates to /settings and exercises controls + TextEditor syncPreview",
        "        let settings_rect = driver.focusable_rect(3).unwrap();",
        "        driver.click(settings_rect.x + 1, settings_rect.y).unwrap();",
        '        assert_eq!(driver.app().state.router.pathname(), "/settings");',
        "        // Focus indices on /settings: 0=Back, 1=Forward, 2=Checkbox, 3=Switch, 4=Slider, 5=Select, 6=Radio, 7=TextEditor",
        "        let cb_rect = driver.focusable_rect(2).unwrap();",
        "        driver.click(cb_rect.x, cb_rect.y).unwrap();",
        "        let sw_rect = driver.focusable_rect(3).unwrap();",
        "        driver.click(sw_rect.x, sw_rect.y).unwrap();",
        "        let sl_rect = driver.focusable_rect(4).unwrap();",
        "        driver.click(sl_rect.x, sl_rect.y).unwrap();",
        "        driver.send_key(KeyCode::Right, KeyModifiers::NONE).unwrap();",
        "        let ed_rect = driver.focusable_rect(7).unwrap();",
        "        driver.click(ed_rect.x, ed_rect.y).unwrap();",
        '        driver.send_text("!").unwrap();',
        "        let settings_buf = driver.buffer_text();",
        '        assert!(settings_buf.contains("[x] Confirm"), "settings_buf:\\n{settings_buf}");',
        '        assert!(settings_buf.contains("[OFF] Autosave"), "settings_buf:\\n{settings_buf}");',
        '        assert!(settings_buf.contains("50"), "slider should step to 50:\\n{settings_buf}");',
        '        assert!(settings_buf.contains("draft!"), "TextEditor + syncPreview should update:\\n{settings_buf}");',
        '        assert!(settings_buf.contains("RowAlpha") && settings_buf.contains("RowBeta"), "reactive <Table> rows must render:\\n{settings_buf}");',
        "",
        "        // Click Back Link (index 0) -> returns to /",
        "        let back_rect = driver.focusable_rect(0).unwrap();",
        "        driver.click(back_rect.x + 1, back_rect.y).unwrap();",
        '        assert_eq!(driver.app().state.router.pathname(), "/");',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("honors tui() target options and rejects invalid router/contract inputs", () => {
    const simplePage = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: [],
      root: validateAndLowerNode(<Text>Hello</Text>),
    }));

    const baseTree: AppIrTree = {
      appDir: "/tmp/opts/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/opts/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: simplePage,
        },
      ],
    };

    const customFiles = tui({
      outDir: "./custom",
      fileName: "tui_app.rs",
      format: false,
      defaultTheme: "light",
      mouseCapture: false,
      quitOnQ: false,
      tickRateMs: 25,
      window: { title: "Custom TUI" },
    }).emitAppRouter(baseTree, { projectDir: "/tmp/opts" });

    assert.equal(customFiles.length, 1);
    assert.ok(customFiles[0]!.path.endsWith("/custom/tui_app.rs"));
    const rs = String(customFiles[0]!.content);
    assertValidRustSyntax(rs);
    assert.ok(rs.includes("ThemeMode::Light"));
    assert.ok(rs.includes(".mouse_capture(false)"));
    assert.ok(rs.includes(".quit_on_q(false)"));
    assert.ok(rs.includes("from_millis(25)"));
    assert.ok(rs.includes('"Custom TUI"'));

    // Rejects empty pages tree with StaticEvalError
    assert.throws(
      () =>
        generateTuiAppRs(
          { ...baseTree, pages: [] },
          "/tmp/opts/src/generated",
        ),
      (err) => err instanceof StaticEvalError && /no pages/i.test(err.message),
    );

    // Rejects rsPath without #[draki_model] contract
    assert.throws(
      () =>
        generateTuiAppRs(
          {
            ...baseTree,
            pages: [{ ...baseTree.pages[0]!, rsPath: "/tmp/opts/app/page.rs" }],
          },
          "/tmp/opts/src/generated",
        ),
      (err) => err instanceof StaticEvalError && /#\[draki_model\]/.test(err.message),
    );

    // Rejects <Link href="/missing"> pointing to non-existent route
    const badLinkNode = validateAndLowerNode(<Link href="/missing">Broken</Link>);
    assert.throws(
      () =>
        emitTuiNode(badLinkNode, {
          mode: { kind: "routed_page", pages: [{ segments: [], variantName: "Home" }] },
        }),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "Link" &&
        /does not match any route/i.test(err.message),
    );

    // Rejects <Slot> emitted outside layout.tsx
    assert.throws(
      () =>
        emitTuiNode(
          { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] },
          { mode: { kind: "routed_page", pages: [] } },
        ),
      (err) => err instanceof StaticEvalError && /layout\.tsx/.test(err.message),
    );
  });

  test("hardens escapeRustString, assertIdent (52 Rust 2024 keywords), allocWidgetIdExpr, and state_emit ident validation", () => {
    // Control chars use Rust \u{..} syntax (never JSON \u00xx), lone surrogates -> \u{fffd}, valid emoji preserved
    assert.equal(escapeRustString('a\\b"c\n\r\t\0'), '"a\\\\b\\"c\\n\\r\\t\\0"');
    assert.equal(escapeRustString("\x01\x07\x1b\x7f"), '"\\u{01}\\u{07}\\u{1b}\\u{7f}"');
    assert.equal(escapeRustString("\uD800"), '"\\u{fffd}"');
    assert.equal(escapeRustString("\uDC00"), '"\\u{fffd}"');
    assert.equal(escapeRustString("🚀"), '"🚀"');

    // All 9 BiDi override/isolate codepoints are escaped
    const bidi = "\u202A\u202B\u202C\u202D\u202E\u2066\u2067\u2068\u2069";
    assert.equal(
      escapeRustString(bidi),
      '"\\u{202a}\\u{202b}\\u{202c}\\u{202d}\\u{202e}\\u{2066}\\u{2067}\\u{2068}\\u{2069}"',
    );
    assertValidRustSyntax(
      `fn _s() { let _ = (${escapeRustString("\x01\x1b\uD800\uDC00" + bidi)}, ${escapeRustString("🚀")}); }`,
    );

    // allocWidgetIdExpr uses escapeRustString and escapes braces inside loop format strings
    assert.equal(
      allocWidgetIdExpr("input", "id\x1b\u202E", { mode: { kind: "routed_page", pages: [] } }),
      '"id\\u{1b}\\u{202e}"',
    );
    const loopWidgetId = allocWidgetIdExpr("input", "row{x}\x1b", {
      mode: { kind: "routed_page", pages: [] },
      loopIndexVars: ["index"],
    });
    assert.equal(loopWidgetId, 'format!("row{{x}}\\u{1b}_{}", index)');
    assertValidRustSyntax(`fn _id(index: usize) { let _ = ${loopWidgetId}; }`);

    // assertIdent rejects "_", invalid patterns, and all 52 Rust 2024 keywords
    const rust2024Keywords = [
      "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
      "extern", "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod",
      "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
      "true", "type", "unsafe", "use", "where", "while", "abstract", "become", "box", "do",
      "final", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
    ];
    assert.equal(rust2024Keywords.length, 52);
    for (const kw of rust2024Keywords) {
      assert.throws(
        () => assertIdent(kw, "field"),
        (err) => err instanceof StaticEvalError && /reserved Rust 2024 keyword/.test(err.message),
        `expected keyword "${kw}" to be rejected`,
      );
    }
    for (const bad of ["", "_", "1foo", "a-b", "a b", "foo;bar"]) {
      assert.throws(() => assertIdent(bad), StaticEvalError);
    }
    assert.equal(assertIdent("valid_field_1"), "valid_field_1");

    // state_emit validates moduleName, stateType, messageType, decl.id, op.field, op.source_field, targetField, arg.name
    const isKeywordErr = (err: unknown) =>
      err instanceof StaticEvalError && /reserved Rust 2024 keyword/.test(err.message);
    const makeCollector = () =>
      new AutoMessageCollector([{ id: "name", kind: "string", initial: "" }]);

    assert.throws(
      () => new AutoMessageCollector([{ id: "match", kind: "bool", initial: false }]),
      isKeywordErr,
    );
    assert.throws(() => new AutoMessageCollector([], "Self"), isKeywordErr);
    assert.throws(
      () => emitAutoStateModule("async", "State", "Message", makeCollector()),
      isKeywordErr,
    );
    assert.throws(
      () => emitAutoStateModule("page_ok", "struct", "Message", makeCollector()),
      isKeywordErr,
    );
    assert.throws(
      () => emitAutoStateModule("page_ok", "State", "type", makeCollector()),
      isKeywordErr,
    );
    assert.throws(
      () => makeCollector().registerAction([{ op: "set_bool", field: "gen", value: true }]),
      isKeywordErr,
    );
    assert.throws(
      () =>
        makeCollector().registerAction([
          { op: "push_from", field: "name", source_field: "ref", trim: false, skip_empty: false },
        ]),
      isKeywordErr,
    );
    assert.throws(
      () =>
        makeCollector().registerAction([{ op: "clipboard_read", target_field: "loop" }]),
      isKeywordErr,
    );
    assert.throws(
      () =>
        makeCollector().registerAction([
          { op: "clipboard_write", value: { kind: "param", name: "yield" } },
        ]),
      isKeywordErr,
    );

    // formatFloat / formatF64 handle NaN, ±Infinity, -0, scientific notation, and normal floats
    assert.equal(formatFloat(NaN), "f32::NAN");
    assert.equal(formatFloat(Infinity), "f32::INFINITY");
    assert.equal(formatFloat(-Infinity), "f32::NEG_INFINITY");
    assert.equal(formatFloat(-0), "0.0_f32");
    assert.equal(formatFloat(1e21), "1e+21_f32");
    assert.equal(formatFloat(2.5), "2.5_f32");
    assert.equal(formatFloat(5), "5.0_f32");
    assert.equal(formatF64(NaN), "f64::NAN");
    assert.equal(formatF64(Infinity), "f64::INFINITY");
    assert.equal(formatF64(-Infinity), "f64::NEG_INFINITY");
    assert.equal(formatF64(-0), "0.0_f64");
    assert.equal(formatF64(1e21), "1e+21_f64");
    assertValidRustSyntax(
      `fn _f() { let _ = (${formatFloat(NaN)}, ${formatFloat(Infinity)}, ${formatFloat(-Infinity)}, ${formatFloat(-0)}, ${formatFloat(1e21)}, ${formatF64(1e21)}); }`,
    );

    // emitChartValuesU64 sanitizes non-finite, negative, and overflowing values into valid u64 literals
    const chartRust = emitTuiNode(
      {
        tag: "Chart",
        props: {
          chart_spec: {
            kind: "chart_spec",
            chart_type: "bar",
            labels: ["a", "b", "c", "d", "e", "f", "g"],
            series: [{ label: "S", values: [NaN, Infinity, -Infinity, -5, 1e21, 12.6, null] }],
          },
        },
        children: [],
      },
      { mode: { kind: "routed_page", pages: [] } },
    );
    assertValidRustSyntax(`fn _chart() { let _ = ${chartRust}; }`);
    assert.ok(
      chartRust.includes("vec![0u64, 0u64, 0u64, 0u64, 9007199254740991u64, 13u64, 0u64]"),
      `unexpected chart values:\n${chartRust}`,
    );
  });

  test("emits router_action bindings (clear_error, set_loading, set_error) including payload callback passthrough", () => {
    const evalDoc = runWithEvalContext({}, (ctx) => {
      const route = useRoute();
      const [val] = useUiState("", "val");
      const [checked] = useUiState(false, "checked");

      const root = validateAndLowerNode(
        <Column>
          <Button onClick={route.clearError}>Clear</Button>
          <Button onClick={route.setLoading(true)}>Start Loading</Button>
          <Button onClick={route.setLoading(false)}>Stop Loading</Button>
          <Button onClick={route.setError("network\x1b[31m fail")}>Fail</Button>
          <Button onClick={route.setError(null)}>Reset Err</Button>
          <Input value={val} onChange={route.clearError} />
          <Checkbox label="Toggle" checked={checked} onToggle={route.setLoading(true)} />
          <Select options={["a", "b"]} value={val} onChange={route.setError("picked")} />
          <RichText onLinkClick={route.clearError}>
            <Span href="/target">Go</Span>
          </RichText>
        </Column>,
      );
      return { root, decls: ctx.localStates.decls };
    });

    const rust = generateTuiAppRs(
      {
        appDir: "/tmp/router-act/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/router-act/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: {
              version: 1,
              kind: "page",
              source: "app/page.tsx",
              local_states: evalDoc.decls,
              root: evalDoc.root,
            },
          },
        ],
      },
      "/tmp/router-act/src/generated",
    );
    assertValidRustSyntax(rust);
    assert.ok(rust.includes("AppMessage::Router(RouterMessage::ClearError)"));
    assert.ok(rust.includes("AppMessage::Router(RouterMessage::SetLoading(true))"));
    assert.ok(rust.includes("AppMessage::Router(RouterMessage::SetLoading(false))"));
    assert.ok(
      rust.includes('AppMessage::Router(RouterMessage::SetError(Some("network\\u{1b}[31m fail".to_string())))'),
    );
    assert.ok(rust.includes("AppMessage::Router(RouterMessage::SetError(None))"));
    // Verify exact payload callback passthrough for Input, Checkbox, Select, and RichText onLinkClick
    assert.ok(
      rust.includes(
        "Some({ let __msg = AppMessage::Router(RouterMessage::ClearError); std::sync::Arc::new(move |_val: String| __msg.clone()) })",
      ),
    );
    assert.ok(
      rust.includes(
        "Some({ let __msg = AppMessage::Router(RouterMessage::SetLoading(true)); std::sync::Arc::new(move |_val: bool| __msg.clone()) })",
      ),
    );
    assert.ok(
      rust.includes(
        'Some({ let __msg = AppMessage::Router(RouterMessage::SetError(Some("picked".to_string()))); std::sync::Arc::new(move |_val: String| __msg.clone()) })',
      ),
    );
    assert.ok(
      rust.includes('draki_tui_core::TuiSpan::new("Go").on_press(AppMessage::Router(RouterMessage::ClearError))'),
    );

    // Contract action args convert &str route/param/theme expressions to owned String via .to_string()
    const contractCtx = {
      mode: {
        kind: "routed_page" as const,
        pages: [],
        msgPath: "page_home_msg::Message",
        appMsgVariant: "PageHome",
      },
    };
    assert.equal(
      emitAppMessageExpr(
        {
          kind: "contract_action",
          variant: "LogMeta",
          args: [
            { kind: "param", name: "id" },
            { kind: "route_pathname" },
            { kind: "route_hash" },
            { kind: "route_query", key: "q" },
            { kind: "route_error_message" },
            { kind: "theme_name" },
          ],
        },
        "Button",
        "onClick",
        contractCtx,
      ),
      'AppMessage::PageHome(page_home_msg::Message::LogMeta(params.id.to_string(), router.pathname().to_string(), router.hash().unwrap_or("").to_string(), router.query("q").unwrap_or("").to_string(), router.error().unwrap_or("").to_string(), theme_mode.as_str().to_string()))',
    );
    // emitAsStrExpr supports route_error_message
    assert.equal(
      emitAsStrExpr({ kind: "route_error_message" }, contractCtx),
      'router.error().unwrap_or("")',
    );
  });

  test("dereferences borrowed Vec<bool>, numeric scalars, is_list/route bools, and hoisted Copy op_calls cleanly", () => {
    const collector = new AutoMessageCollector([
      { id: "combo", kind: "combo_box", options: ["a"] },
      { id: "md", kind: "markdown_items", source: "# hi" },
      { id: "qr", kind: "qr_data", payload: "data" },
      { id: "split", kind: "pane_grid", ratio: 0.5 },
    ]);
    const baseCtx = {
      autoMessages: collector,
      mode: { kind: "routed_page" as const, pages: [] },
    };

    // Borrowed loop_item (&bool) vs owned loop_item (bool)
    assert.equal(
      emitBoolExpr({ kind: "loop_item", var_name: "item", path: [] }, baseCtx, "checked"),
      "*item",
    );
    assert.equal(
      emitBoolExpr(
        { kind: "loop_item", var_name: "item", path: [] },
        { ...baseCtx, loopItemOwned: true },
        "checked",
      ),
      "item",
    );
    assert.equal(
      emitBoolExpr({ kind: "loop_item", var_name: "item", path: ["active"] }, baseCtx, "checked"),
      "item.active",
    );
    // op_var (&bool) inside filter/any/all predicate
    assert.equal(
      emitBoolExpr({ kind: "expr", expr: { kind: "op_var", name: "flag" } }, baseCtx, "when"),
      "*flag",
    );
    assert.equal(
      emitBoolExpr(
        { kind: "expr", expr: { kind: "op_var", name: "item", path: ["done"] } },
        baseCtx,
        "when",
      ),
      "item.done",
    );

    // State kinds & string-returning route/theme/param expressions & is_list op_call/method_call in emitIrBoolExpr
    assert.equal(emitIrBoolExpr({ kind: "state", path: ["combo"] }, baseCtx), "!state.combo.is_empty()");
    assert.equal(emitIrBoolExpr({ kind: "state", path: ["md"] }, baseCtx), "!state.md.is_empty()");
    assert.equal(emitIrBoolExpr({ kind: "state", path: ["qr"] }, baseCtx), "!state.qr.is_empty()");
    assert.equal(emitIrBoolExpr({ kind: "state", path: ["split"] }, baseCtx), "state.split != 0.0_f32");
    assert.equal(emitIrBoolExpr({ kind: "param", name: "slug" }, baseCtx), "!params.slug.is_empty()");
    assert.equal(emitIrBoolExpr({ kind: "route_pathname" }, baseCtx), "!router.pathname().is_empty()");
    assert.equal(emitIrBoolExpr({ kind: "route_hash" }, baseCtx), '!router.hash().unwrap_or("").is_empty()');
    assert.equal(emitIrBoolExpr({ kind: "route_query", key: "k" }, baseCtx), '!router.query("k").unwrap_or("").is_empty()');
    assert.equal(emitIrBoolExpr({ kind: "route_error_message" }, baseCtx), '!router.error().unwrap_or("").is_empty()');
    assert.equal(emitIrBoolExpr({ kind: "theme_name" }, baseCtx), "!theme_mode.as_str().is_empty()");
    assert.equal(
      emitIrBoolExpr(
        { kind: "op_call", op: "filter", args: [{ kind: "state", path: ["items"] }, { kind: "op_lambda", params: ["x"], body: { kind: "literal_bool", value: true } }], is_list: true },
        baseCtx,
      ),
      "!draki_ops::filter(&state.items, |x| true).is_empty()",
    );
    assert.equal(
      emitIrBoolExpr(
        { kind: "method_call", method: "visible_rows", args: [], is_list: true },
        baseCtx,
      ),
      "!state.visible_rows().is_empty()",
    );

    // emitCallArg passes hoisted COPY_RETURN_OPS by value and non-Copy String ops by '&' ref
    const lenExpr = { kind: "op_call" as const, op: "len", args: [{ kind: "state" as const, path: ["items"] }] };
    const trimExpr = { kind: "op_call" as const, op: "str_trim", args: [{ kind: "state" as const, path: ["title"] }] };
    const callWithHoisted = {
      tag: "Column" as const,
      props: {},
      children: [
        { kind: "node" as const, node: { tag: "Text" as const, props: {}, children: [{ kind: "expr" as const, expr: lenExpr }] } },
        { kind: "node" as const, node: { tag: "Text" as const, props: {}, children: [{ kind: "expr" as const, expr: trimExpr }] } },
        { kind: "node" as const, node: { tag: "Text" as const, props: {}, children: [{ kind: "expr" as const, expr: { kind: "method_call" as const, method: "describe", args: [lenExpr, trimExpr] } }] } },
      ],
    };
    const hoistPool = createViewHoistPool(callWithHoisted);
    const hoistCtx = { ...baseCtx, hoistPool };
    const hoistedLen = emitIrExpr(lenExpr, hoistCtx);
    const hoistedTrim = emitIrExpr(trimExpr, hoistCtx);
    assert.equal(hoistedLen, "__draki_c0");
    assert.equal(hoistedTrim, "__draki_c1");
    const callCode = emitIrExpr(
      { kind: "method_call", method: "describe", args: [lenExpr, trimExpr] },
      hoistCtx,
    );
    assert.equal(callCode, "state.describe(__draki_c0, &__draki_c1)");

    // Borrowed numeric scalars in emitFloatValueExpr
    assert.equal(
      emitFloatValueExpr({ kind: "loop_item", var_name: "item", path: [] }, baseCtx),
      "(*item) as f32",
    );
    assert.equal(
      emitFloatValueExpr(
        { kind: "loop_item", var_name: "item", path: [] },
        { ...baseCtx, loopItemOwned: true },
      ),
      "(item) as f32",
    );
    assert.equal(
      emitFloatValueExpr({ kind: "expr", expr: { kind: "op_var", name: "n" } }, baseCtx),
      "(*n) as f32",
    );
    assert.equal(
      emitFloatValueExpr({ kind: "loop_item", var_name: "item", path: ["score"] }, baseCtx),
      "(item.score) as f32",
    );

    // End-to-end JSX emission with Vec<bool> & Vec<i32>
    const state = createStateProxy<{ flags: boolean[]; scores: number[] }>();
    const node = validateAndLowerNode(
      <Column>
        <For each={state.flags}>
          {(flag) => <Checkbox label="Flag" checked={flag} />}
        </For>
        <For each={state.scores}>
          {(score) => <Progress value={score} min={0} max={100} />}
        </For>
      </Column>,
    );
    const rust = emitTuiNode(node, baseCtx);
    assertValidRustSyntax(`fn _check(state: &S) { let _ = ${rust}; }`);
    assert.ok(rust.includes('draki_tui_core::checkbox("Flag", *item, None)'));
    assert.ok(rust.includes("draki_tui_core::progress((*item) as f32, 0.0_f32, 100.0_f32)"));
  });

  test("honors spec.rows_state_source and camelCase rows_state fallback on <Table> in combined pages", () => {
    const collector = new AutoMessageCollector([
      { id: "rows", kind: "string_list", initial: ["ui_row"] },
      { id: "table_rows", kind: "string_list", initial: ["camel_ui_row"] },
    ]);
    const combinedCtx = {
      dataReceiver: "state.data",
      uiReceiver: "state.ui",
      autoMessages: collector,
      mode: { kind: "routed_page" as const, pages: [] },
    };

    const dataTableNode = {
      tag: "Table" as const,
      props: {
        table_spec: {
          kind: "table_spec" as const,
          rows_state: ["rows"],
          rows_state_source: "data" as const,
          columns: [
            {
              header_text: "Name",
              cell: {
                tag: "Text" as const,
                props: {},
                children: [{ kind: "loop_item" as const, var_name: "row", path: [] }],
              },
            },
          ],
        },
      },
      children: [],
    };
    const uiTableNode = {
      ...dataTableNode,
      props: {
        table_spec: {
          ...dataTableNode.props.table_spec,
          rows_state_source: "ui" as const,
        },
      },
    };
    const camelFallbackNode = {
      ...dataTableNode,
      props: {
        table_spec: {
          kind: "table_spec" as const,
          rows_state: ["tableRows"],
          columns: dataTableNode.props.table_spec.columns,
        },
      },
    };

    const dataRust = emitTuiNode(dataTableNode, combinedCtx);
    const uiRust = emitTuiNode(uiTableNode, combinedCtx);
    const camelRust = emitTuiNode(camelFallbackNode, combinedCtx);
    assert.ok(dataRust.includes("state.data.rows.iter()"), `expected state.data.rows.iter(), got:\n${dataRust}`);
    assert.ok(!dataRust.includes("state.ui.rows.iter()"));
    assert.ok(uiRust.includes("state.ui.rows.iter()"), `expected state.ui.rows.iter(), got:\n${uiRust}`);
    assert.ok(
      camelRust.includes("state.ui.table_rows.iter()"),
      `expected camelCase rows_state fallback to resolve ui table_rows, got:\n${camelRust}`,
    );
  });

  test("extracts catch-all parallel slot params without segments[-1], prevents param shadowing, and rejects keyword route params", () => {
    const slotCatchAllIr = runWithEvalContext({}, (ctx) => {
      const [open] = useUiState(true, "open");
      const params = useParams<{ slug: string }>();
      const root = validateAndLowerNode(
        <Show when={open}>
          <Text>Slug: {params.slug}</Text>
        </Show>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/@drawer/docs/[...slug]/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const slotOptCatchAllIr = runWithEvalContext({}, (ctx) => {
      const [flag] = useUiState(false, "flag");
      const params = useParams<{ segments: string; router: string }>();
      const root = validateAndLowerNode(
        <Text>
          {params.segments}/{params.router}/{flag}
        </Text>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/@drawer/[segments]/[[...router]]/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const slotRootCatchAllIr = runWithEvalContext({}, (ctx) => {
      const [ready] = useUiState(true, "ready");
      const params = useParams<{ path: string }>();
      const root = validateAndLowerNode(
        <Show when={ready}>
          <Text>RootCatchAll: {params.path}</Text>
        </Show>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/@drawer/[...path]/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const layoutIr = {
      version: 1 as const,
      kind: "layout" as const,
      source: "app/layout.tsx",
      local_states: [],
      root: {
        tag: "Row" as const,
        props: {},
        children: [
          { kind: "node" as const, node: { tag: "Slot" as const, props: { name: { kind: "string" as const, value: "drawer" } }, children: [] } },
          { kind: "node" as const, node: { tag: "Slot" as const, props: { name: { kind: "string" as const, value: "children" } }, children: [] } },
        ],
      },
    };
    const homeIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: [],
      root: validateAndLowerNode(<Text>Home</Text>),
    }));
    const scoped404Ir = runWithEvalContext({}, () => {
      const params = useParams<{ segments: string; router: string }>();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/[segments]/[router]/not-found.tsx",
        local_states: [],
        root: validateAndLowerNode(<Text>Missing {params.segments}/{params.router}</Text>),
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/slot-catchall/app",
      layouts: [
        {
          segments: [],
          tsxPath: "/tmp/slot-catchall/app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["drawer"],
          parallelSlotIndices: [0],
          ir: layoutIr,
        },
      ],
      parallelSlots: [
        {
          name: "drawer",
          layoutIndex: 0,
          baseSegments: [],
          pascalId: "RootDrawer",
          fieldName: "root_drawer",
          pages: [
            {
              segments: [{ kind: "catch_all", name: "path" }],
              tsxPath: "/tmp/slot-catchall/app/@drawer/[...path]/page.tsx",
              variantName: "RootPath",
              moduleName: "slot_root_path",
              appMsgVariant: "SlotRootPath",
              viewFnName: "view_slot_root_path",
              params: ["path"],
              ir: slotRootCatchAllIr,
            },
            {
              segments: [
                { kind: "dynamic", name: "segments" },
                { kind: "optional_catch_all", name: "router" },
              ],
              tsxPath: "/tmp/slot-catchall/app/@drawer/[segments]/[[...router]]/page.tsx",
              variantName: "SegmentsRouter",
              moduleName: "slot_segments_router",
              appMsgVariant: "SlotSegmentsRouter",
              viewFnName: "view_slot_segments_router",
              params: ["segments", "router"],
              ir: slotOptCatchAllIr,
            },
            {
              segments: [
                { kind: "static", name: "docs" },
                { kind: "catch_all", name: "slug" },
              ],
              tsxPath: "/tmp/slot-catchall/app/@drawer/docs/[...slug]/page.tsx",
              variantName: "DocsSlug",
              moduleName: "slot_docs_slug",
              appMsgVariant: "SlotDocsSlug",
              viewFnName: "view_slot_docs_slug",
              params: ["slug"],
              ir: slotCatchAllIr,
            },
          ],
        },
      ],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [
            { kind: "dynamic", name: "segments" },
            { kind: "dynamic", name: "router" },
          ],
          tsxPath: "/tmp/slot-catchall/app/[segments]/[router]/not-found.tsx",
          moduleName: "nf_segments_router",
          fieldName: "nf_segments_router",
          appMsgVariant: "NfSegmentsRouter",
          viewFnName: "view_nf_segments_router",
          params: ["segments", "router"],
          layoutIndices: [0],
          ir: scoped404Ir,
        },
      ],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/slot-catchall/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: homeIr,
        },
      ],
    };

    const rust = generateTuiAppRs(tree, "/tmp/slot-catchall/src/generated", {
      window: { title: "Title\x1b\u202E" },
    });
    assertValidRustSyntax(rust);
    assert.ok(!rust.includes("segments[-1]"), "must never emit invalid segments[-1]");

    // Slice from_pathname body strictly inside RootDrawerSlotState to verify specificity order & guards
    const slotImplStart = rust.indexOf("impl RootDrawerSlotState");
    assert.notEqual(slotImplStart, -1, "missing impl RootDrawerSlotState");
    const fromPathStart = rust.indexOf("pub fn from_pathname", slotImplStart);
    assert.ok(fromPathStart > slotImplStart, "missing pub fn from_pathname");
    const onMountStart = rust.indexOf("pub fn on_mount", fromPathStart);
    assert.ok(onMountStart > fromPathStart, "missing pub fn on_mount");
    const fromPathBody = rust.slice(fromPathStart, onMountStart);
    assert.ok(fromPathBody.includes('segments.len() > 1 && segments[0] == "docs"'));
    assert.ok(fromPathBody.includes('let __draki_p_slug = segments[1..].join("/");'));
    assert.ok(fromPathBody.includes("!segments.is_empty()"));
    assert.ok(
      fromPathBody.includes(
        'let __draki_p_segments = segments[0].to_string(); let __draki_p_router = segments[1..].join("/");',
      ),
      `expected hygiene-prefixed param bindings to prevent shadowing segments/router:\n${fromPathBody}`,
    );
    assert.ok(
      fromPathBody.includes('let __draki_p_path = segments.join("/");'),
      `expected root catch-all slot extraction segments.join("/"):\n${fromPathBody}`,
    );
    const docsIdx = fromPathBody.indexOf("Self::DocsSlug");
    const segRouterIdx = fromPathBody.indexOf("Self::SegmentsRouter");
    const rootPathIdx = fromPathBody.indexOf("Self::RootPath");
    assert.ok(
      docsIdx >= 0 && segRouterIdx >= 0 && rootPathIdx >= 0 && docsIdx < segRouterIdx && segRouterIdx < rootPathIdx,
      "expected specificity order DocsSlug < SegmentsRouter < RootPath in from_pathname",
    );
    // Scoped not-found also uses hygiene-prefixed bindings so router/segments aren't shadowed
    assert.ok(rust.includes("let __draki_p_segments = segments[0];"));
    assert.ok(rust.includes("let __draki_p_router = segments[1];"));
    // Window title uses hardened escapeRustString
    assert.ok(rust.includes('"Title\\u{1b}\\u{202e}"'));

    // Rejects Rust keyword route param (e.g. "type") with StaticEvalError
    const badKeywordTree: AppIrTree = {
      appDir: "/tmp/bad-param/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [{ kind: "dynamic", name: "type" }],
          tsxPath: "/tmp/bad-param/app/[type]/page.tsx",
          variantName: "TypePage",
          moduleName: "page_type",
          appMsgVariant: "PageType",
          viewFnName: "view_page_type",
          params: ["type"],
          layoutIndices: [],
          ir: homeIr,
        },
      ],
    };
    assert.throws(
      () => generateTuiAppRs(badKeywordTree, "/tmp/bad-param/src/generated"),
      (err) => err instanceof StaticEvalError && /reserved Rust 2024 keyword/.test(err.message),
    );
  });

  test("hardens clipboard_write string coercion, formatSetterTemplate brace escaping, multi-window & i18n JSON payloads, and formatRustCode stderr reporting", (t) => {
    const evalDoc = runWithEvalContext({}, (ctx) => {
      const [count] = useUiState(42, "count");
      const [enabled] = useUiState(true, "enabled");
      const [ratio] = useUiState(1.5, "ratio");
      const [tags] = useUiState(["a", "b"], "tags");
      const [note] = useUiState("line1\nline2", "note");
      const [out, setOut] = useUiState("", "out");

      const root = validateAndLowerNode(
        <Column>
          <Button onClick={clipboard.write(count as unknown as string)}>ClipNum</Button>
          <Button onClick={clipboard.write(enabled as unknown as string)}>ClipBool</Button>
          <Button onClick={clipboard.write(tags as unknown as string)}>ClipList</Button>
          <Button onClick={windows.open({ label: "prefs", route: "/prefs", title: "Prefs", width: 800, height: 600 }, setOut)}>WinOpen</Button>
          <Button onClick={windows.navigate("prefs", "/next")}>WinNav</Button>
          <Button onClick={windows.setTitle("prefs", "New Title")}>WinTitle</Button>
          <Button onClick={windows.setSize("prefs", 640, 480)}>WinSize</Button>
          <Button onClick={pluginEffect("multi-window", "set_position", ["prefs", 100, 200])}>WinPos</Button>
          <Button onClick={pluginEffect("multi-window", "set_visible", ["prefs", true])}>WinVis</Button>
          <Button onClick={pluginEffect("multi-window", "set_always_on_top", ["prefs", false])}>WinTop</Button>
          <Button onClick={windows.broadcast("sync", note)}>WinBroadcast</Button>
          <Button onClick={windows.send("prefs", "msg", note)}>WinSend</Button>
          <Button onClick={pluginEffect("i18n", "set_locale", ["fr"])}>I18nSetLocale</Button>
          <Button onClick={pluginEffect("i18n", "clear_overrides", [])}>I18nClearAll</Button>
          <Button onClick={pluginEffect("i18n", "clear_overrides", ["fr"])}>I18nClearOne</Button>
          <Button onClick={pluginEffect("i18n", "load_json", ["en", note])}>I18nLoadJson</Button>
          <Button onClick={pluginEffect("i18n", "load_file", ["en", "/tmp/en.json"])}>I18nLoadFile</Button>
          <Button onClick={pluginEffect("i18n", "set_override", ["en", "k", note])}>I18nSetOverride</Button>
          <Button onClick={pluginEffect("i18n", "remove_override", ["en", "k"])}>I18nRemoveOverride</Button>
          <Button onClick={pluginEffect("i18n", "resolve", ["simple.key"], setOut)}>I18nResolveZero</Button>
          <Button
            onClick={pluginEffect(
              "i18n",
              "resolve",
              [
                "greeting",
                "name:str", note,
                "count:num", count,
                "active:bool", enabled,
                "rate:num", ratio,
                "big:int", 3_000_000_000,
                "frac:float", 2.5,
                "negzero:num", -0,
              ],
              setOut,
            )}
          >
            I18nResolveTyped
          </Button>
          <Button
            onClick={pluginEffect("i18n", "resolve", ["mismatch", "count:num", note], setOut)}
          >
            I18nResolveMismatchHint
          </Button>
          <Button
            onClick={pluginEffect("i18n", "resolve", ["dup", "x:str", "a", "x:str", "b"], setOut)}
          >
            I18nResolveDupKey
          </Button>
          <Text>{out}</Text>
        </Column>,
      );
      return { root, decls: ctx.localStates.decls };
    });

    // Test formatSetterTemplate brace escaping, empty template vs raw setter, and direct IR NaN/dynamic-key i18n resolve
    const collector = new AutoMessageCollector([
      { id: "status", kind: "string", initial: "" },
      { id: "dyn_key", kind: "string", initial: "k" },
    ]);
    const rawVariant = collector.registerSetter("status");
    const emptyTplVariant = collector.registerSetter("status", "");
    const bracedTplVariant = collector.registerSetter("status", "{prefix}: {} [done]");
    assert.notEqual(rawVariant, emptyTplVariant, "empty formatTemplate must not collide with raw setter");
    assert.notEqual(bracedTplVariant, rawVariant);
    assert.notEqual(bracedTplVariant, emptyTplVariant);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "resolve",
        args: [
          { kind: "string", value: "edge" },
          { kind: "string", value: "bad:num" },
          { kind: "number", value: NaN },
        ],
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "resolve",
        args: [
          { kind: "string", value: "dyn" },
          { kind: "state", field: "dyn_key" },
          { kind: "number", value: 7 },
        ],
      },
    ]);
    const autoMod = emitAutoStateModule("page_fmt", "State", "Message", collector);
    assertValidRustSyntax(autoMod.code);
    assert.ok(autoMod.code.includes('self.status = format!("{{prefix}}: {v} [done]");'));
    assert.ok(autoMod.code.includes('self.status = "".to_string();'));
    assert.ok(autoMod.code.includes("self.status = v;"));
    assert.ok(
      autoMod.code.includes(
        'format!("{{\\"key\\":{},\\"args\\":{{\\"bad\\":{}}}}}", super::__draki_json_string("edge"), super::__draki_json_string("NaN"))',
      ),
    );
    assert.ok(
      autoMod.code.includes(
        'format!("{{\\"key\\":{},\\"args\\":[[{},{}]]}}", super::__draki_json_string("dyn"), super::__draki_json_string(&self.dyn_key), 7)',
      ),
    );

    const rust = generateTuiAppRs(
      {
        appDir: "/tmp/effects-json/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/effects-json/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: {
              version: 1,
              kind: "page",
              source: "app/page.tsx",
              local_states: evalDoc.decls,
              root: evalDoc.root,
            },
          },
        ],
      },
      "/tmp/effects-json/src/generated",
    );
    assertValidRustSyntax(rust);

    // ClipboardWrite converts non-string state fields to String
    assert.ok(rust.includes("TuiEffect::ClipboardWrite(self.count.to_string())"));
    assert.ok(rust.includes("TuiEffect::ClipboardWrite(self.enabled.to_string())"));
    assert.ok(rust.includes('TuiEffect::ClipboardWrite(self.tags.join(","))'));

    // multi-window JSON payloads verified with full JSON object boundaries
    assert.ok(
      rust.includes(
        'format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}"',
      ),
    );
    assert.ok(rust.includes('format!("{{\\"label\\":{},\\"route\\":{}}}"'));
    assert.ok(rust.includes('format!("{{\\"label\\":{},\\"title\\":{}}}"'));
    assert.ok(rust.includes('format!("{{\\"label\\":{},\\"width\\":{},\\"height\\":{}}}"'));
    assert.ok(rust.includes('format!("{{\\"label\\":{},\\"x\\":{},\\"y\\":{}}}"'));
    assert.ok(
      rust.includes(
        'PluginEvent::new("multi-window", "set_visible", format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string("prefs"), true))',
      ),
    );
    assert.ok(
      rust.includes(
        'PluginEvent::new("multi-window", "set_always_on_top", format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string("prefs"), false))',
      ),
    );
    assert.ok(
      rust.includes(
        'PluginEvent::new("multi-window", "broadcast", format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string("main"), super::__draki_json_string("sync"), super::__draki_json_string(&self.note)))',
      ),
    );
    assert.ok(
      rust.includes(
        'PluginEvent::new("multi-window", "send_message", format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string("main"), super::__draki_json_string("prefs"), super::__draki_json_string("msg"), super::__draki_json_string(&self.note)))',
      ),
    );

    // i18n JSON payloads verified with full object/array boundaries and escaped arguments
    assert.ok(
      rust.includes(
        'PluginEvent::new("i18n", "set_locale", format!("{{\\"locale\\":{}}}", super::__draki_json_string("fr")))',
      ),
    );
    assert.ok(rust.includes('PluginEvent::new("i18n", "clear_overrides", "{}".to_string())'));
    assert.ok(
      rust.includes(
        'PluginEvent::new("i18n", "clear_overrides", format!("{{\\"locale\\":{}}}", super::__draki_json_string("fr")))',
      ),
    );
    assert.ok(
      rust.includes(
        'PluginEvent::new("i18n", "load_json", format!("{{\\"locale\\":{},\\"json\\":{}}}", super::__draki_json_string("en"), super::__draki_json_string(&self.note)))',
      ),
    );
    assert.ok(
      rust.includes(
        'PluginEvent::new("i18n", "load_file", format!("{{\\"locale\\":{},\\"path\\":{}}}", super::__draki_json_string("en"), super::__draki_json_string("/tmp/en.json")))',
      ),
    );
    assert.ok(
      rust.includes(
        'PluginEvent::new("i18n", "set_override", format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", super::__draki_json_string("en"), super::__draki_json_string("k"), super::__draki_json_string(&self.note)))',
      ),
    );
    assert.ok(
      rust.includes(
        'PluginEvent::new("i18n", "remove_override", format!("{{\\"locale\\":{},\\"key\\":{}}}", super::__draki_json_string("en"), super::__draki_json_string("k")))',
      ),
    );
    assert.ok(rust.includes('format!("{{\\"key\\":{}}}", super::__draki_json_string("simple.key"))'));
    // Typed object resolve includes safe i64, f64, -0 -> 0, and finite float check
    assert.ok(rust.includes("3000000000_i64, 2.5_f64, 0)"));
    assert.ok(rust.includes("self.ratio.is_finite()"));
    assert.ok(
      rust.includes(
        '\\"name\\":{},\\"count\\":{},\\"active\\":{},\\"rate\\":{},\\"big\\":{},\\"frac\\":{},\\"negzero\\":{}}}',
      ),
    );
    // Mismatched hint and duplicate key both fall back to JSON [[key, val], ...] pair array
    assert.ok(
      rust.includes(
        'format!("{{\\"key\\":{},\\"args\\":[[{},{}]]}}", super::__draki_json_string("mismatch"), super::__draki_json_string("count:num"), super::__draki_json_string(&self.note))',
      ),
    );
    assert.ok(
      rust.includes(
        'format!("{{\\"key\\":{},\\"args\\":[[{},{}],[{},{}]]}}", super::__draki_json_string("dup"), super::__draki_json_string("x:str"), super::__draki_json_string("a"), super::__draki_json_string("x:str"), super::__draki_json_string("b"))',
      ),
    );
    assert.ok(
      !rust.includes("{}\\n{}"),
      "i18n/multi-window payloads must never fall back to newline-delimited format",
    );

    // formatRustCode reformats valid code and reports rustfmt syntax failures to stderr
    const unformatted = "fn main(){let x=1;}";
    const formatted = formatRustCode(unformatted);
    assert.notEqual(formatted, unformatted);
    assert.ok(formatted.includes("let x = 1;"));

    let capturedStderr = "";
    const stderrMock = t.mock.method(
      process.stderr,
      "write",
      (chunk: string | Uint8Array) => {
        capturedStderr += typeof chunk === "string" ? chunk : Buffer.from(chunk).toString("utf8");
        return true;
      },
    );
    try {
      const broken = "fn broken( {{{";
      const fallback = formatRustCode(broken);
      assert.equal(fallback, broken);
    } finally {
      stderrMock.mock.restore();
    }
    assert.match(capturedStderr, /\[draki\] rustfmt failed/);
  });
});
