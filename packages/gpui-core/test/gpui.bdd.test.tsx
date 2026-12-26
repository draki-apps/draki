/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  Button,
  Column,
  Container,
  Link,
  Row,
  Text,
  batch,
  clearStylePluginCache,
  clipboard,
  createContractAction,
  createStateProxy,
  getActiveStylePlugin,
  navigate,
  pluginEffect,
  runWithEvalContext,
  setActiveStylePlugin,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type AppIrTree,
  type StylePlugin,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import { ViewIdCounter } from "../src/emit.ts";
import {
  GpuiBadge,
  GpuiButton,
  GpuiGlass,
  GpuiInput,
  GpuiMarkdown,
  GpuiResizable,
  GpuiSidebar,
  GpuiSurface,
  GpuiSwitch,
  GpuiTab,
  GpuiTabBar,
  emitGpuiNode,
  gpui,
} from "../src/index.ts";

const GPUI_BDD_PROJECT_DIR = join(tmpdir(), "gpui-bdd");

interface GpuiTsWorld {
  savedStylePlugin: StylePlugin | null;
  primitivesRust?: string;
  generatedRust?: string;
}

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(`rustfmt failed to spawn: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `Generated Rust failed rustfmt:\n${res.stderr}`);
}

const featurePath = resolve(
  import.meta.dirname,
  "../../../tests/bdd/specs/core_engines_iced_gpui_web.feature",
);

defineFeatureSuite<GpuiTsWorld>(
  featurePath,
  () => ({ savedStylePlugin: getActiveStylePlugin() }),
  async (world: GpuiTsWorld, step: BddStep) => {
    switch (step.text) {
      case "the Tailwind style plugin is active for GPUI tests": {
        await registerTailwindStylePlugin();
        break;
      }
      case "all 11 GPUI primitives are lowered and emitted via emitGpuiNode": {
        const state = createStateProxy<{
          query: string;
          markdown: string;
          darkGlass: boolean;
          collapsed: boolean;
          activeTab: string;
        }>();
        const onQuery = createContractAction<[string]>("SetQuery", { payload: true });
        const onToggle = createContractAction<[boolean]>("SetDarkGlass", { payload: true });
        const onTab = createContractAction<[string]>("SetTab");
        const onSave = createContractAction("Save");

        const ir = validateAndLowerNode(
          <GpuiSurface variant="canvas" class="w-full h-full">
            <GpuiResizable axis="horizontal" id="bdd-split">
              <GpuiSidebar collapsed={state.collapsed} class="w-64 p-3">
                <GpuiInput
                  id="bdd-search"
                  value={state.query}
                  onChange={onQuery}
                  placeholder="Filter notes..."
                  cleanable
                />
                <GpuiSwitch
                  id="bdd-switch"
                  label="Frosted"
                  checked={state.darkGlass}
                  onToggle={onToggle}
                />
              </GpuiSidebar>

              <GpuiGlass variant="chrome" class="w-full p-4 rounded-2xl">
                <GpuiTabBar variant="segmented" class="p-1 gap-1 rounded-full">
                  <GpuiTab
                    data-active={state.activeTab}
                    class="px-3 py-1 rounded-full data-[active=write]:bg-white"
                    onClick={onTab("write")}
                  >
                    Write
                  </GpuiTab>
                  <GpuiTab onClick={onTab("preview")}>Preview</GpuiTab>
                </GpuiTabBar>

                <GpuiBadge variant="accent" class="px-2 py-0.5 text-xs">
                  Synced
                </GpuiBadge>

                <GpuiButton variant="primary" compact onClick={onSave}>
                  Save
                </GpuiButton>

                <GpuiMarkdown id="bdd-md" source={state.markdown} selectable />
              </GpuiGlass>
            </GpuiResizable>
          </GpuiSurface>,
        );

        assert.equal(ir.tag, "GpuiSurface");
        world.primitivesRust = emitGpuiNode(ir, {
          mode: {
            kind: "routed_page",
            pages: [{ segments: [], variantName: "Home" }],
            msgPath: "page_home_msg::Message",
            appMsgVariant: "PageHome",
          },
          idCounter: new ViewIdCounter(),
        });
        break;
      }
      case "the emitted GPUI Rust includes GpuiGlass, GpuiSurface, GpuiSidebar, GpuiTabBar, GpuiTab, GpuiResizable, GpuiInput, GpuiButton, GpuiBadge, GpuiSwitch, and GpuiMarkdown bindings": {
        const rust = world.primitivesRust!;
        assert.ok(rust.includes('gpui_component::h_resizable("bdd-split")'));
        assert.ok(rust.includes("if state.collapsed { gpui::div().into_any_element() }"));
        assert.ok(rust.includes('inputs.ensure_input("bdd-search"'));
        assert.ok(rust.includes(".cleanable(true)"));
        assert.ok(rust.includes('gpui_component::switch::Switch::new("bdd-switch")'));
        assert.ok(rust.includes("draki_gpui_core::render_markdown"));
        assert.ok(rust.includes('"Write"'));
        assert.ok(rust.includes('"Preview"'));
        assert.ok(rust.includes('"Synced"'));
        assert.ok(rust.includes('"Save"'));
        break;
      }
      case "the gpui() target emits a multi-route app with local state, batch, theme, ops, plugins, and window config": {
        const homeEval = runWithEvalContext({}, (ctx) => {
          const [count, setCount] = useUiState(0, "count");
          const theme = useTheme();
          useWindowTitle("GPUI BDD — ", count);

          const root = validateAndLowerNode(
            <Container class="w-full h-full p-6 bg-white dark:bg-zinc-950">
              <Column class="gap-3">
                <Text class="text-lg font-semibold text-zinc-900 dark:text-zinc-50">
                  Count: {count}
                </Text>
                <Row class="gap-2">
                  <Button
                    class="px-3 py-2 rounded-lg bg-blue-600 hover:bg-blue-500 text-white"
                    onClick={batch(
                      setCount.inc(1),
                      clipboard.write("gpui-copied"),
                      pluginEffect("opener", "open_url", ["https://draki.dev"]),
                    )}
                  >
                    Increment
                  </Button>
                  <Button onClick={theme.toggle}>Theme</Button>
                  <Button onClick={navigate("/notes")}>Notes</Button>
                </Row>
                <Link href="/notes">Go to Notes</Link>
              </Column>
            </Container>,
          );

          return {
            version: 1 as const,
            kind: "page" as const,
            source: "app/page.tsx",
            local_states: ctx.localStates.decls,
            title_parts: ctx.titleParts,
            root,
          };
        });

        const notesEval = runWithEvalContext({}, () => ({
          version: 1 as const,
          kind: "page" as const,
          source: "app/notes/page.tsx",
          root: validateAndLowerNode(
            <Container class="w-full h-full p-6">
              <Text>Notes Route</Text>
            </Container>,
          ),
        }));

        const tree: AppIrTree = {
          appDir: join(GPUI_BDD_PROJECT_DIR, "app"),
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: join(GPUI_BDD_PROJECT_DIR, "app", "page.tsx"),
              variantName: "Home",
              moduleName: "page_home",
              appMsgVariant: "PageHome",
              viewFnName: "view_page_home",
              params: [],
              layoutIndices: [],
              ir: homeEval,
            },
            {
              segments: [{ kind: "static", name: "notes" }],
              tsxPath: join(GPUI_BDD_PROJECT_DIR, "app", "notes", "page.tsx"),
              variantName: "Notes",
              moduleName: "page_notes",
              appMsgVariant: "PageNotes",
              viewFnName: "view_page_notes",
              params: [],
              layoutIndices: [],
              ir: notesEval,
            },
          ],
        };

        const target = gpui({
          outDir: "./src/generated",
          defaultTheme: "dark",
          format: false,
          window: {
            title: "GPUI BDD",
            width: 1200,
            height: 800,
            transparentTitlebar: true,
          },
        });
        const files = target.emitAppRouter(tree, { projectDir: GPUI_BDD_PROJECT_DIR });
        assert.ok(files.length >= 1);
        world.generatedRust = files[0]!.content as string;
        break;
      }
      case "the generated GPUI Rust code contains route enum variants, window config, state handlers, and theme wiring": {
        const rust = world.generatedRust!;
        assert.ok(rust.includes("pub enum Route"));
        assert.ok(rust.includes("Route::Home") && rust.includes("Route::Notes"));
        assert.ok(rust.includes("pub struct App"));
        assert.ok(rust.includes("pub enum AppMessage"));
        assert.ok(rust.includes("WindowConfig"));
        assert.match(rust, /pub count:\s*i32/);
        assert.match(rust, /self\.count\s*\+=\s*1/);
        assert.ok(rust.includes("Message::BatchCount"));
        assert.ok(rust.includes("ThemeMessage::Toggle"));
        assert.ok(rust.includes("GpuiEffect::ClipboardWrite"));
        assert.ok(rust.includes("GpuiEffect::PluginEffect"));
        assert.ok(rust.includes('"opener"'));
        break;
      }
      case "the generated GPUI Rust code passes rustfmt --edition 2024 validation": {
        assertValidRustSyntax(world.generatedRust!);
        break;
      }
      default:
        throw new Error(`Unrecognized @gpui-ts BDD step (line ${step.line}): ${step.text}`);
    }
  },
  (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
  },
  { tag: "@gpui-ts" },
);
