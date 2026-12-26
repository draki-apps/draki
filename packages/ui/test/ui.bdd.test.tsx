/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { FiFileText } from "react-icons/fi";
import {
  Column,
  Stack,
  Text,
  clearStylePluginCache,
  createContractAction,
  createContractModelProxy,
  getActiveStylePlugin,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type IrNode,
  type StylePlugin,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import {
  Alert,
  AreaChart,
  Badge,
  BarChart,
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbSeparator,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
  ChartCard,
  Dialog,
  DonutChart,
  EmptyState,
  Kbd,
  Label,
  LineChart,
  Separator,
  Sidebar,
  SidebarFooter,
  SidebarHeader,
  SidebarItem,
  SidebarSection,
  Sparkline,
  TabTrigger,
  Tabs,
  UiCheckbox,
  UiInput,
  UiProgress,
  UiSelect,
  UiSlider,
  UiSwitch,
} from "../src/index.tsx";

function collectNodes(node: IrNode, tag: string, out: IrNode[] = []): IrNode[] {
  if (node.tag === tag) out.push(node);
  for (const child of node.children) {
    if (child.kind === "node") collectNodes(child.node, tag, out);
  }
  return out;
}

interface UiWorld {
  savedStylePlugin: StylePlugin | null;
  ir?: IrNode;
}

const featurePath = resolve(
  import.meta.dirname,
  "../../../tests/bdd/specs/core_tailwind_mdx_and_kits.feature",
);

defineFeatureSuite<UiWorld>(
  featurePath,
  () => ({ savedStylePlugin: getActiveStylePlugin() }),
  async (world: UiWorld, step: BddStep) => {
    switch (step.text) {
      case "the Tailwind style plugin is active for @draki/ui tests": {
        await registerTailwindStylePlugin();
        break;
      }
      case "Button, Card, Badge, Alert, Breadcrumb, Tabs, Sidebar, form controls, EmptyState, and Dialog are lowered together": {
        world.ir = runWithEvalContext({}, () => {
          const [open, setOpen] = useUiState(false, "open");
          const [query, setQuery] = useUiState("", "query");
          const [flag, setFlag] = useUiState(true, "flag");
          const [size, setSize] = useUiState(14, "size");
          const [themeName, setThemeName] = useUiState("base16-ocean", "themeName");

          return validateAndLowerNode(
            <Stack class="w-full h-full">
              <Column class="w-full gap-4 p-4">
                <Breadcrumb>
                  <BreadcrumbItem>Draki</BreadcrumbItem>
                  <BreadcrumbSeparator />
                  <BreadcrumbItem current>README.md</BreadcrumbItem>
                </Breadcrumb>

                <Card>
                  <CardHeader>
                    <CardTitle>Workspace</CardTitle>
                    <CardDescription>Cross-engine shadcn card</CardDescription>
                  </CardHeader>
                  <CardContent>
                    <Label>Search</Label>
                    <UiInput value={query} onChange={setQuery} placeholder="Filter..." />
                    <UiSwitch label="Auto save" checked={flag} onToggle={setFlag} />
                    <UiCheckbox label="Word wrap" checked={flag} onToggle={setFlag} />
                    <UiSelect
                      options={["base16-ocean", "solarized-dark"]}
                      value={themeName}
                      onChange={setThemeName}
                    />
                    <UiSlider min={10} max={24} value={size} onChange={setSize} />
                    <UiProgress min={0} max={100} value={size} />
                    <Badge variant="success">Saved</Badge>
                    <Kbd>Ctrl+S</Kbd>
                    <Separator />
                    <Alert variant="info" title="Heads up">
                      <Text class="text-xs">Native rendering</Text>
                    </Alert>
                  </CardContent>
                  <CardFooter>
                    <Button variant="default" size="sm" onClick={setOpen(true)}>
                      Open Dialog
                    </Button>
                    <Button variant="outline" size="sm" onClick={setOpen(false)}>
                      Cancel
                    </Button>
                  </CardFooter>
                </Card>

                <Tabs>
                  <TabTrigger active onClick={setFlag(true)}>
                    Editor
                  </TabTrigger>
                  <TabTrigger onClick={setFlag(false)}>Preview</TabTrigger>
                </Tabs>

                <Sidebar>
                  <SidebarHeader>
                    <Text class="text-sm font-bold">Draki</Text>
                  </SidebarHeader>
                  <SidebarSection title="FILES">
                    <SidebarItem
                      active
                      icon={<FiFileText className="size-3.5" />}
                      onClick={setFlag.toggle}
                    >
                      README.md
                    </SidebarItem>
                  </SidebarSection>
                  <SidebarFooter>
                    <Text class="text-xs">v0.1</Text>
                  </SidebarFooter>
                </Sidebar>

                <EmptyState
                  title="No documents"
                  description="Create a markdown note to get started."
                />
              </Column>

              <Dialog
                open={open}
                onClose={setOpen(false)}
                title="New File"
                description="Create a document."
              >
                <UiInput value={query} onChange={setQuery} placeholder="notes.md" />
              </Dialog>
            </Stack>,
          );
        });
        break;
      }
      case "the root Stack lowers cleanly with both workspace layout and Dialog modal layers": {
        assert.equal(world.ir!.tag, "Stack");
        assert.equal(world.ir!.children.length, 2);
        const modalLayer = world.ir!.children[1];
        assert.equal(modalLayer?.kind, "node");
        if (modalLayer?.kind === "node") {
          assert.equal(modalLayer.node.tag, "Show");
          assert.equal(collectNodes(modalLayer.node, "Motion").length, 1);
        }
        break;
      }
      case "Card, Breadcrumb, Tabs, Sidebar, Alert, Badge, and form widgets are present in the lowered IR tree": {
        const ir = world.ir!;
        assert.ok(collectNodes(ir, "Input").length >= 2);
        assert.equal(collectNodes(ir, "Switch").length, 1);
        assert.equal(collectNodes(ir, "Checkbox").length, 1);
        assert.equal(collectNodes(ir, "Select").length, 1);
        assert.equal(collectNodes(ir, "Slider").length, 1);
        assert.equal(collectNodes(ir, "Progress").length, 1);
        assert.ok(collectNodes(ir, "Button").length >= 4);
        break;
      }
      case "ChartCard wraps LineChart, AreaChart, BarChart, DonutChart, and Sparkline": {
        const sample = [
          { day: "Mon", a: 12, b: 8 },
          { day: "Tue", a: 28, b: 15 },
        ];
        world.ir = runWithEvalContext({}, () =>
          validateAndLowerNode(
            <Column class="w-full gap-4">
              <ChartCard title="Metrics" description="Cross-engine charts">
                <LineChart
                  data={sample}
                  labelKey="day"
                  series={[{ dataKey: "a", label: "A", color: "#6366f1" }]}
                />
                <AreaChart
                  data={sample}
                  labelKey="day"
                  series={[{ dataKey: "b", label: "B", color: "#10b981" }]}
                />
                <BarChart
                  labels={["Mon", "Tue"]}
                  series={[{ label: "Sales", values: [10, 25], color: "#f59e0b" }]}
                />
                <DonutChart
                  labels={["Docs", "Code"]}
                  series={[{ label: "Share", values: [60, 40] }]}
                />
                <Sparkline values={[4, 8, 6, 12]} color="#f43f5e" />
              </ChartCard>
            </Column>,
          ),
        );
        break;
      }
      case "the lowered IR contains the ChartCard heading and 5 Chart widget nodes": {
        const ir = world.ir!;
        const charts = collectNodes(ir, "Chart");
        assert.equal(charts.length, 5);
        const texts = collectNodes(ir, "Text");
        assert.ok(
          texts.some((t) =>
            t.children.some((c) => c.kind === "text" && c.value === "Metrics"),
          ),
        );
        break;
      }
      case "TabTrigger, SidebarItem, Badge, and Button use reactive contract bindings with data-[...]: classes": {
        const model = createContractModelProxy<{
          dirty: boolean;
          is_split(): boolean;
        }>({ getters: { is_split: {} } });
        const setMode = createContractAction<[mode: string]>("SetMode");

        world.ir = validateAndLowerNode(
          <Column class="w-full gap-2">
            <Tabs>
              <TabTrigger active={model.is_split()} onClick={setMode("split")}>
                Split
              </TabTrigger>
            </Tabs>
            <SidebarItem
              active={model.is_split()}
              onClick={setMode("split")}
              icon={
                <FiFileText
                  data-active={model.is_split()}
                  className="size-4 text-zinc-500 data-[active]:text-white"
                />
              }
            >
              Editor
            </SidebarItem>
            <Badge
              variant="success"
              data-dirty={model.dirty}
              className="data-[dirty]:bg-red-500/15 data-[dirty]:text-red-700"
            >
              Status
            </Badge>
            <Button
              variant="outline"
              data-dirty={model.dirty}
              className="data-[dirty]:bg-blue-600 data-[dirty]:text-white"
              onClick={setMode("split")}
            >
              Save
            </Button>
          </Column>,
        );
        break;
      }
      case "each lowered node preserves dynamic data_styles rules without duplicating JSX branches": {
        const ir = world.ir!;
        assert.equal(ir.children.length, 4);

        const sidebarBtn = ir.children[1];
        assert.equal(sidebarBtn?.kind, "node");
        if (sidebarBtn?.kind === "node") {
          assert.ok((sidebarBtn.node.data_styles?.length ?? 0) >= 1);
        }

        const badge = ir.children[2];
        assert.equal(badge?.kind, "node");
        if (badge?.kind === "node") {
          assert.equal(badge.node.data_styles?.[0]?.attr, "dirty");
        }

        const btn = ir.children[3];
        assert.equal(btn?.kind, "node");
        if (btn?.kind === "node") {
          assert.equal(btn.node.data_styles?.[0]?.attr, "dirty");
        }
        break;
      }
      default:
        throw new Error(`Unrecognized @ui BDD step (line ${step.line}): ${step.text}`);
    }
  },
  (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
  },
  { tag: "@ui" },
);
