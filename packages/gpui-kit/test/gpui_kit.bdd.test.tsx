/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Chart } from "@draki/chart";
import {
  Column,
  Row,
  Spacer,
  Stack,
  Text,
  clearStylePluginCache,
  createContractAction,
  createContractModelProxy,
  getActiveStylePlugin,
  runWithEvalContext,
  setActiveStylePlugin,
  useMarkdown,
  useTextEditor,
  useTheme,
  useUiState,
  validateAndLowerNode,
  type IrNode,
  type StylePlugin,
} from "@draki/core";
import { generateGpuiAppRs } from "@draki/gpui-core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import {
  GlassCapsule,
  GlassSidebar,
  GlassStatusBar,
  GlassToolbar,
  KitBadge,
  KitBreadcrumb,
  KitBreadcrumbItem,
  KitBreadcrumbSeparator,
  KitButton,
  KitCard,
  KitCardContent,
  KitCardDescription,
  KitCardFooter,
  KitCardHeader,
  KitCardTitle,
  KitChartCard,
  KitDialog,
  KitDivider,
  KitInput,
  KitMarkdownEditor,
  KitMarkdownView,
  KitResizableSplit,
  KitSidebarItem,
  KitSwitch,
  KitTabTrigger,
  KitTabs,
} from "../src/index.tsx";

const GPUI_KIT_BDD_DIR = join(tmpdir(), "gpui-kit-bdd");

interface GpuiKitWorld {
  savedStylePlugin: StylePlugin | null;
  generatedRust?: string;
  dataIr?: IrNode;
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
  "../../../tests/bdd/specs/core_tailwind_mdx_and_kits.feature",
);

defineFeatureSuite<GpuiKitWorld>(
  featurePath,
  () => ({ savedStylePlugin: getActiveStylePlugin() }),
  async (world: GpuiKitWorld, step: BddStep) => {
    switch (step.text) {
      case "the Tailwind style plugin is active for @draki/gpui-kit tests": {
        await registerTailwindStylePlugin();
        break;
      }
      case "a GPUI workspace lowers GlassCapsule, GlassSidebar, GlassStatusBar, GlassToolbar, KitButton, KitBadge, KitTabs, KitCard, KitChartCard, KitDialog, KitMarkdownEditor, KitMarkdownView, and KitResizableSplit": {
        const pageIr = runWithEvalContext({}, (ctx) => {
          const [sidebarCollapsed, setSidebarCollapsed] = useUiState(false, "sidebarCollapsed");
          const [query, setQuery] = useUiState("", "query");
          const [dialogOpen, setDialogOpen] = useUiState(false, "dialogOpen");
          const [autoSave, setAutoSave] = useUiState(true, "autoSave");
          const [mode, setMode] = useUiState("split", "mode");
          const editor = useTextEditor("# Typora GPUI", "editor");
          const preview = useMarkdown("# Typora GPUI", "preview");
          const theme = useTheme();

          const root = validateAndLowerNode(
            <Stack class="w-full h-full">
              <Column class="w-full h-full">
                <GlassToolbar>
                  <KitButton variant="ghost" size="icon" onClick={setSidebarCollapsed.toggle}>
                    Sidebar
                  </KitButton>
                  <KitBreadcrumb>
                    <KitBreadcrumbItem>Workspace</KitBreadcrumbItem>
                    <KitBreadcrumbSeparator />
                    <KitBreadcrumbItem current>README.md</KitBreadcrumbItem>
                  </KitBreadcrumb>
                  <Spacer />
                  <GlassCapsule>
                    <KitTabs>
                      <KitTabTrigger active={mode.eq("write")} onClick={setMode("write")}>
                        Write
                      </KitTabTrigger>
                      <KitTabTrigger active={mode.eq("split")} onClick={setMode("split")}>
                        Split
                      </KitTabTrigger>
                    </KitTabs>
                  </GlassCapsule>
                  <KitButton variant="primary" size="sm" onClick={setDialogOpen(true)}>
                    New File
                  </KitButton>
                  <KitButton variant="glass" size="sm" onClick={theme.toggle}>
                    {theme.current}
                  </KitButton>
                </GlassToolbar>

                <Row class="w-full h-full">
                  <GlassSidebar collapsed={sidebarCollapsed}>
                    <Column class="w-full p-3 gap-2">
                      <KitInput value={query} onChange={setQuery} placeholder="Filter docs..." />
                      <KitDivider />
                      <KitSidebarItem active onClick={setMode("split")}>
                        README.md
                      </KitSidebarItem>
                      <KitSwitch label="Auto Save" checked={autoSave} onToggle={setAutoSave} />
                    </Column>
                  </GlassSidebar>

                  <Column class="w-full h-full gap-3">
                    <KitChartCard
                      title="Writing Cadence"
                      description="Words written per day"
                      badge={<KitBadge variant="accent">Live</KitBadge>}
                      footer={<Text class="text-xs">7d window</Text>}
                    >
                      <Chart
                        chartType="line"
                        labels={["Mon", "Tue", "Wed"]}
                        series={[{ label: "Words", values: [420, 680, 910], color: "#3b82f6" }]}
                      />
                    </KitChartCard>

                    <KitResizableSplit id="editor-preview-split" axis="horizontal">
                      <KitMarkdownEditor content={editor} syncPreview={preview} />
                      <KitMarkdownView items={preview} />
                    </KitResizableSplit>
                  </Column>
                </Row>

                <GlassStatusBar>
                  <KitBadge variant="success">Saved</KitBadge>
                  <Spacer />
                  <Text class="text-xs text-zinc-500">GPUI 0.3</Text>
                </GlassStatusBar>
              </Column>

              <KitDialog
                open={dialogOpen}
                onClose={setDialogOpen(false)}
                title="Create Note"
                description="Start a new Markdown document."
              >
                <KitCard>
                  <KitCardHeader>
                    <KitCardTitle>Document Name</KitCardTitle>
                    <KitCardDescription>UTF-8 Markdown</KitCardDescription>
                  </KitCardHeader>
                  <KitCardContent>
                    <KitInput value={query} onChange={setQuery} placeholder="untitled.md" />
                  </KitCardContent>
                  <KitCardFooter>
                    <KitBadge variant="glass">UTF-8</KitBadge>
                  </KitCardFooter>
                </KitCard>
              </KitDialog>
            </Stack>,
          );

          return {
            version: 1 as const,
            kind: "page" as const,
            source: "app/page.tsx",
            local_states: ctx.localStates.decls,
            root,
          };
        });

        world.generatedRust = generateGpuiAppRs(
          {
            appDir: join(GPUI_KIT_BDD_DIR, "app"),
            layouts: [],
            parallelSlots: [],
            pages: [
              {
                segments: [],
                tsxPath: join(GPUI_KIT_BDD_DIR, "app", "page.tsx"),
                variantName: "Home",
                moduleName: "page_home",
                appMsgVariant: "PageHome",
                viewFnName: "view_page_home",
                params: [],
                layoutIndices: [],
                ir: pageIr,
              },
            ],
          },
          join(GPUI_KIT_BDD_DIR, "src", "generated"),
        );
        break;
      }
      case "the lowered IR emits valid GPUI Rust via generateGpuiAppRs including resizable panes, inputs, markdown, chart card, and glass surfaces": {
        const rust = world.generatedRust!;
        assert.ok(rust.includes('gpui_component::h_resizable("editor-preview-split")'));
        assert.ok(rust.includes("gpui_component::input::Input::new"));
        assert.ok(rust.includes("gpui_component::input::Textarea::new"));
        assert.ok(rust.includes("gpui_component::switch::Switch::new"));
        assert.ok(rust.includes("draki_gpui_core::render_markdown"));
        assert.ok(rust.includes("draki_gpui_core::rgba_f32("));
        assert.ok(rust.includes('"Writing Cadence"'));
        assert.ok(rust.includes('"Create Note"'));
        assert.ok(rust.includes('"Document Name"'));
        break;
      }
      case "the emitted GPUI Kit Rust code passes rustfmt --edition 2024 validation": {
        assertValidRustSyntax(world.generatedRust!);
        break;
      }
      case "KitTabTrigger, KitSidebarItem, KitButton, and KitBadge use dynamic data-* classes and KitSidebarItem and KitBreadcrumbItem use href links": {
        const model = createContractModelProxy<{
          dirty: boolean;
          is_split(): boolean;
        }>({ getters: { is_split: {} } });
        const setMode = createContractAction<[string]>("SetMode");

        world.dataIr = validateAndLowerNode(
          <Column class="gap-2">
            <KitTabs>
              <KitTabTrigger active={model.is_split()} onClick={setMode("split")}>
                Split
              </KitTabTrigger>
            </KitTabs>
            <KitSidebarItem active={model.is_split()} onClick={setMode("split")}>
              README.md
            </KitSidebarItem>
            <KitButton
              variant="glass"
              data-active={model.dirty}
              className="data-[active]:bg-blue-600 data-[active]:text-white"
              onClick={setMode("split")}
            >
              Save
            </KitButton>
            <KitBadge
              variant="glass"
              data-dirty={model.dirty}
              className="data-[dirty]:bg-amber-500/20 data-[dirty]:text-amber-700"
            >
              Status
            </KitBadge>
            <GlassSidebar side="right">
              <KitSidebarItem href="/settings">Settings</KitSidebarItem>
            </GlassSidebar>
            <KitBreadcrumb>
              <KitBreadcrumbItem href="/settings">Settings</KitBreadcrumbItem>
            </KitBreadcrumb>
            <KitDivider orientation="vertical" thickness={2} />
          </Column>,
        );
        break;
      }
      case "dynamic data_styles rules are preserved on GpuiTab, SidebarItem, Button, and Badge": {
        const ir = world.dataIr!;
        const tabs = ir.children[0];
        assert.equal(tabs?.kind, "node");
        if (tabs?.kind === "node") {
          const trigger = tabs.node.children[0];
          assert.equal(trigger?.kind, "node");
          if (trigger?.kind === "node") {
            assert.equal(trigger.node.tag, "GpuiTab");
            assert.ok(trigger.node.data_styles?.some((r) => r.attr === "active"));
          }
        }
        const sidebarItem = ir.children[1];
        assert.equal(sidebarItem?.kind, "node");
        if (sidebarItem?.kind === "node") {
          assert.ok(sidebarItem.node.data_styles?.some((r) => r.attr === "active"));
        }
        const btn = ir.children[2];
        assert.equal(btn?.kind, "node");
        if (btn?.kind === "node") {
          assert.ok(btn.node.data_styles?.some((r) => r.attr === "active"));
        }
        const badge = ir.children[3];
        assert.equal(badge?.kind, "node");
        if (badge?.kind === "node") {
          assert.ok(badge.node.data_styles?.some((r) => r.attr === "dirty"));
        }
        break;
      }
      case "href items lower into Link navigation nodes alongside right-aligned GlassSidebar and vertical KitDivider": {
        const ir = world.dataIr!;
        const rightSidebar = ir.children[4];
        assert.equal(rightSidebar?.kind, "node");
        if (rightSidebar?.kind === "node") {
          assert.deepEqual(rightSidebar.node.props.side, { kind: "string", value: "right" });
          const col = rightSidebar.node.children[0];
          assert.equal(col?.kind, "node");
          if (col?.kind === "node") {
            const link = col.node.children[0];
            assert.equal(link?.kind, "node");
            if (link?.kind === "node") assert.equal(link.node.tag, "Link");
          }
        }
        const crumb = ir.children[5];
        assert.equal(crumb?.kind, "node");
        if (crumb?.kind === "node") {
          const link = crumb.node.children[0];
          assert.equal(link?.kind, "node");
          if (link?.kind === "node") assert.equal(link.node.tag, "Link");
        }
        const divider = ir.children[6];
        assert.equal(divider?.kind, "node");
        if (divider?.kind === "node") {
          assert.deepEqual(divider.node.props.orientation, { kind: "string", value: "vertical" });
          assert.deepEqual(divider.node.props.thickness, { kind: "number", value: 2 });
        }
        break;
      }
      default:
        throw new Error(`Unrecognized @gpui-kit BDD step (line ${step.line}): ${step.text}`);
    }
  },
  (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
  },
  { tag: "@gpui-kit" },
);
