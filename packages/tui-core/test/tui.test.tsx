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
  generateTuiAppRs,
  tui,
  tuiTarget,
} from "../src/index.ts";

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
});
