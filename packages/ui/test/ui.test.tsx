import assert from "node:assert/strict";
import {
  after,
  before,
  describe,
  test,
} from "node:test";
import { FiFileText } from "react-icons/fi";
import {
  createContractAction,
  createContractModelProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { Column,
  Stack,
  Text,
} from "@draki/core";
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

describe("@draki/ui shadcn component library", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("lowers Button, Card, Badge, Alert, Breadcrumb, Tabs, Sidebar, Form controls, and Dialog cleanly", () => {
    const ir = runWithEvalContext({}, () => {
      const [open, setOpen] = useUiState(false, "open");
      const [query, setQuery] = useUiState("", "query");
      const [flag, setFlag] = useUiState(true, "flag");
      const [size, setSize] = useUiState(14, "size");
      const [themeName, setThemeName] = useUiState("base16-ocean", "themeName");

      return validateAndLowerNode(
        <Stack class="w-full h-full">
          <Column class="w-full gap-4 p-4">
            <Breadcrumb>
              <BreadcrumbItem>DrakiMark</BreadcrumbItem>
              <BreadcrumbSeparator />
              <BreadcrumbItem current>README.md</BreadcrumbItem>
            </Breadcrumb>

            <Card>
              <CardHeader>
                <CardTitle>Workspace</CardTitle>
                <CardDescription>Shadcn-styled native card</CardDescription>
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
                  <Text class="text-xs">Native Iced rendering</Text>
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
              <TabTrigger onClick={setFlag(false)}>
                Preview
              </TabTrigger>
            </Tabs>

            <Sidebar>
              <SidebarHeader>
                <Text class="text-sm font-bold">DrakiMark</Text>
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
            description="Create a Markdown file in the active project."
          >
            <UiInput value={query} onChange={setQuery} placeholder="notes.md" />
          </Dialog>
        </Stack>,
      );
    });

    assert.equal(ir.tag, "Stack");
    assert.equal(ir.children.length, 2);
  });

  test("lowers shadcn ChartCard, LineChart, AreaChart, BarChart, DonutChart, and Sparkline", () => {
    const sample = [
      { day: "Mon", a: 12, b: 8 },
      { day: "Tue", a: 28, b: 15 },
    ];
    const ir = runWithEvalContext({}, () =>
      validateAndLowerNode(
        <Column class="w-full gap-4">
          <ChartCard title="Metrics" description="Shadcn native charts">
            <LineChart data={sample} labelKey="day" series={[{ dataKey: "a", label: "A", color: "#6366f1" }]} />
            <AreaChart data={sample} labelKey="day" series={[{ dataKey: "b", label: "B", color: "#10b981" }]} />
            <BarChart labels={["Mon", "Tue"]} series={[{ label: "Sales", values: [10, 25], color: "#f59e0b" }]} />
            <DonutChart labels={["Docs", "Code"]} series={[{ label: "Share", values: [60, 40] }]} />
            <Sparkline values={[4, 8, 6, 12]} color="#f43f5e" />
          </ChartCard>
        </Column>,
      ),
    );
    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 1);
  });

  test("supports dynamic data-* styling on TabTrigger, SidebarItem, Badge, and Button without duplicated JSX", () => {
    const model = createContractModelProxy<{
      dirty: boolean;
      is_split(): boolean;
    }>({ getters: { is_split: {} } });
    const setMode = createContractAction<[mode: string]>("SetMode");

    const ir = validateAndLowerNode(
      <Column class="w-full gap-2">
        <Tabs>
          <TabTrigger active={model.is_split()} onClick={setMode("split")}>
            Split
          </TabTrigger>
        </Tabs>
        <SidebarItem
          active={model.is_split()}
          onClick={setMode("split")}
          icon={<FiFileText data-active={model.is_split()} className="size-4 text-zinc-500 data-[active]:text-white" />}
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
      </Column>,
    );

    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 3);
    const tabsContainer = ir.children[0];
    assert.equal(tabsContainer?.kind, "node");
    const sidebarBtn = ir.children[1];
    assert.equal(sidebarBtn?.kind, "node");
    if (sidebarBtn?.kind === "node") {
      assert.ok((sidebarBtn.node.data_styles?.length ?? 0) >= 1);
    }
    const badgeContainer = ir.children[2];
    assert.equal(badgeContainer?.kind, "node");
    if (badgeContainer?.kind === "node") {
      assert.equal(badgeContainer.node.data_styles?.[0]?.attr, "dirty");
    }
  });
});
