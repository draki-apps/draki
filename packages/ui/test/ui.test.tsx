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
  Accordion,
  AccordionItem,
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
  TabContent,
  TabTrigger,
  Tabs,
  TabsList,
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
    const dialogShow = ir.children[1];
    assert.equal(dialogShow?.kind, "node");
    if (dialogShow?.kind === "node") {
      // Walk down to Motion inside Modal -> ensure outer Modal card wrapper has no opaque bg,
      // while Motion carries non-collapsed initial opacity (0.01) and owns the opaque card Container.
      const findTag = (n: typeof ir, tag: string): typeof ir | undefined => {
        if (n.tag === tag) return n;
        for (const ch of n.children) {
          if (ch.kind === "node") {
            const found = findTag(ch.node, tag);
            if (found) return found;
          }
        }
        return undefined;
      };
      const motionNode = findTag(dialogShow.node, "Motion");
      assert.ok(motionNode && motionNode.props.motion?.kind === "motion");
      assert.equal(motionNode.props.motion.initial.opacity, 0.01);
      const innerCard = motionNode.children[0];
      assert.ok(innerCard?.kind === "node" && innerCard.node.tag === "Container");
      assert.equal(innerCard.node.props.bg?.kind, "color");
      assert.deepEqual(innerCard.node.props.border_width, { kind: "number", value: 1 });
    }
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

  test("merges both class and className with default styles on Label, UiSwitch, UiCheckbox, UiSelect, UiSlider, and UiProgress", () => {
    const luminance = (c: { r: number; g: number; b: number }) => c.r + c.g + c.b;

    const ir = runWithEvalContext({}, () => {
      const [flag, setFlag] = useUiState(true, "flag");
      const [themeName, setThemeName] = useUiState("base16-ocean", "themeName");
      const [level, setLevel] = useUiState(42, "level");

      return validateAndLowerNode(
        <Column class="w-full gap-2">
          <UiSwitch
            label="Notifications"
            checked={flag}
            onToggle={setFlag}
            class="w-full"
            className="rounded-lg"
          />
          <UiCheckbox
            label="Accept"
            checked={flag}
            onToggle={setFlag}
            class="w-full"
            className="text-zinc-900"
          />
          <UiSelect
            options={["base16-ocean", "solarized-dark"]}
            value={themeName}
            onChange={setThemeName}
            className="px-4"
            class="px-6 w-full"
          />
          <UiSlider
            min={0}
            max={100}
            value={level}
            onChange={setLevel}
            class="border border-zinc-400"
            className="h-6"
          />
          <UiProgress
            min={0}
            max={100}
            value={level}
            class="border border-zinc-400"
            className="text-blue-500"
          />
          <Label className="font-semibold" class="text-sm">
            Settings
          </Label>
          <UiSwitch label="Class-only" checked={flag} onToggle={setFlag} class="w-full" />
          <UiCheckbox label="Class-only" checked={flag} onToggle={setFlag} class="w-full" />
          <UiSelect
            options={["base16-ocean", "solarized-dark"]}
            value={themeName}
            onChange={setThemeName}
            class="w-full"
          />
          <UiSlider min={0} max={100} value={level} onChange={setLevel} class="h-6" />
          <UiProgress min={0} max={100} value={level} class="text-blue-500" />
        </Column>,
      );
    });

    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 11);

    // UiSwitch: preserves default bg/color/dark polarity while merging class="w-full" & className="rounded-lg"
    const sw = ir.children[0];
    assert.equal(sw?.kind, "node");
    if (sw?.kind === "node") {
      assert.equal(sw.node.tag, "Switch");
      assert.deepEqual(sw.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(sw.node.props.radius, { kind: "number", value: 8 });
      assert.equal(sw.node.props.bg?.kind, "color");
      assert.equal(sw.node.dark?.props?.bg?.kind, "color");
      if (sw.node.props.bg?.kind === "color" && sw.node.dark?.props?.bg?.kind === "color") {
        assert.notDeepEqual(sw.node.props.bg, sw.node.dark.props.bg);
        assert.ok(
          luminance(sw.node.props.bg) > luminance(sw.node.dark.props.bg),
          "bg-zinc-300 must be brighter than dark:bg-zinc-700",
        );
      }
      assert.equal(sw.node.props.color?.kind, "color");
      assert.equal(sw.node.dark?.props?.color?.kind, "color");
      if (sw.node.props.color?.kind === "color" && sw.node.dark?.props?.color?.kind === "color") {
        assert.notDeepEqual(sw.node.props.color, sw.node.dark.props.color);
        assert.ok(
          luminance(sw.node.props.color) < luminance(sw.node.dark.props.color),
          "text-zinc-900 must be darker than dark:text-zinc-100",
        );
      }
    }

    // UiCheckbox: preserves default rounded (4px)/bg/border/dark polarity while merging class & className
    const cb = ir.children[1];
    assert.equal(cb?.kind, "node");
    if (cb?.kind === "node") {
      assert.equal(cb.node.tag, "Checkbox");
      assert.deepEqual(cb.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(cb.node.props.radius, { kind: "number", value: 4 });
      assert.deepEqual(cb.node.props.border_width, { kind: "number", value: 1 });
      assert.equal(cb.node.props.color?.kind, "color");
      if (cb.node.props.color?.kind === "color") {
        assert.ok(luminance(cb.node.props.color) < 120, "text-zinc-900 must be dark");
      }
      assert.equal(cb.node.props.bg?.kind, "color");
      assert.equal(cb.node.dark?.props?.bg?.kind, "color");
      if (cb.node.props.bg?.kind === "color" && cb.node.dark?.props?.bg?.kind === "color") {
        assert.notDeepEqual(cb.node.props.bg, cb.node.dark.props.bg);
        assert.ok(
          luminance(cb.node.props.bg) < luminance(cb.node.dark.props.bg),
          "bg-zinc-900 must be darker than dark:bg-zinc-100",
        );
      }
      assert.equal(cb.node.props.border_color?.kind, "color");
      assert.equal(cb.node.dark?.props?.border_color?.kind, "color");
      if (
        cb.node.props.border_color?.kind === "color" &&
        cb.node.dark?.props?.border_color?.kind === "color"
      ) {
        assert.notDeepEqual(cb.node.props.border_color, cb.node.dark.props.border_color);
        assert.ok(
          luminance(cb.node.props.border_color) > luminance(cb.node.dark.props.border_color),
          "border-zinc-300 must be brighter than dark:border-zinc-700",
        );
      }
    }

    // UiSelect: verifies default (px-3) < className (px-4) < class (px-6) precedence while preserving default py-2
    const sel = ir.children[2];
    assert.equal(sel?.kind, "node");
    if (sel?.kind === "node") {
      assert.equal(sel.node.tag, "Select");
      assert.deepEqual(sel.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(sel.node.props.padding, {
        kind: "padding",
        top: 8,
        right: 24,
        bottom: 8,
        left: 24,
      });
    }

    // UiSlider: preserves default w-full/bg/color/dark polarity while merging class & className
    const slider = ir.children[3];
    assert.equal(slider?.kind, "node");
    if (slider?.kind === "node") {
      assert.equal(slider.node.tag, "Slider");
      assert.deepEqual(slider.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(slider.node.props.height, { kind: "length", mode: "fixed", value: 24 });
      assert.deepEqual(slider.node.props.border_width, { kind: "number", value: 1 });
      assert.equal(slider.node.props.border_color?.kind, "color");
      assert.equal(slider.node.props.bg?.kind, "color");
      assert.equal(slider.node.dark?.props?.bg?.kind, "color");
      if (slider.node.props.bg?.kind === "color" && slider.node.dark?.props?.bg?.kind === "color") {
        assert.notDeepEqual(slider.node.props.bg, slider.node.dark.props.bg);
        assert.ok(
          luminance(slider.node.props.bg) > luminance(slider.node.dark.props.bg),
          "bg-zinc-200 must be brighter than dark:bg-zinc-800",
        );
      }
      assert.equal(slider.node.props.color?.kind, "color");
      assert.equal(slider.node.dark?.props?.color?.kind, "color");
      if (
        slider.node.props.color?.kind === "color" &&
        slider.node.dark?.props?.color?.kind === "color"
      ) {
        assert.ok(luminance(slider.node.props.color) < luminance(slider.node.dark.props.color));
      }
    }

    // UiProgress: preserves default w-full/rounded-full (9999)/bg/dark polarity while merging class & className
    const progress = ir.children[4];
    assert.equal(progress?.kind, "node");
    if (progress?.kind === "node") {
      assert.equal(progress.node.tag, "Progress");
      assert.deepEqual(progress.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(progress.node.props.radius, { kind: "number", value: 9999 });
      assert.deepEqual(progress.node.props.border_width, { kind: "number", value: 1 });
      assert.equal(progress.node.props.border_color?.kind, "color");
      assert.equal(progress.node.props.bg?.kind, "color");
      assert.equal(progress.node.dark?.props?.bg?.kind, "color");
      if (
        progress.node.props.bg?.kind === "color" &&
        progress.node.dark?.props?.bg?.kind === "color"
      ) {
        assert.notDeepEqual(progress.node.props.bg, progress.node.dark.props.bg);
        assert.ok(luminance(progress.node.props.bg) > luminance(progress.node.dark.props.bg));
      }
      assert.equal(progress.node.props.color?.kind, "color");
      if (progress.node.props.color?.kind === "color") {
        assert.ok(progress.node.props.color.b > progress.node.props.color.r, "text-blue-500 override applied");
      }
    }

    // Label: merges className & class while preserving default light/dark text colors
    const lbl = ir.children[5];
    assert.equal(lbl?.kind, "node");
    if (lbl?.kind === "node") {
      assert.equal(lbl.node.tag, "Text");
      assert.deepEqual(lbl.node.props.size, { kind: "number", value: 14 });
      assert.deepEqual(lbl.node.props.weight, { kind: "string", value: "semibold" });
      assert.equal(lbl.node.props.color?.kind, "color");
      assert.equal(lbl.node.dark?.props?.color?.kind, "color");
      if (lbl.node.props.color?.kind === "color" && lbl.node.dark?.props?.color?.kind === "color") {
        assert.notDeepEqual(lbl.node.props.color, lbl.node.dark.props.color);
        assert.ok(
          luminance(lbl.node.props.color) < luminance(lbl.node.dark.props.color),
          "text-zinc-700 must be darker than dark:text-zinc-300",
        );
      }
    }

    // Class-only overrides (no className passed) must still preserve defaults on all 5 controls.
    const swClassOnly = ir.children[6];
    assert.equal(swClassOnly?.kind, "node");
    if (swClassOnly?.kind === "node") {
      assert.deepEqual(swClassOnly.node.props.width, { kind: "length", mode: "fill" });
      assert.equal(swClassOnly.node.props.bg?.kind, "color");
      assert.equal(swClassOnly.node.dark?.props?.bg?.kind, "color");
    }

    const cbClassOnly = ir.children[7];
    assert.equal(cbClassOnly?.kind, "node");
    if (cbClassOnly?.kind === "node") {
      assert.deepEqual(cbClassOnly.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(cbClassOnly.node.props.radius, { kind: "number", value: 4 });
      assert.deepEqual(cbClassOnly.node.props.border_width, { kind: "number", value: 1 });
    }

    const selClassOnly = ir.children[8];
    assert.equal(selClassOnly?.kind, "node");
    if (selClassOnly?.kind === "node") {
      assert.deepEqual(selClassOnly.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(selClassOnly.node.props.padding, {
        kind: "padding",
        top: 8,
        right: 12,
        bottom: 8,
        left: 12,
      });
    }

    const sliderClassOnly = ir.children[9];
    assert.equal(sliderClassOnly?.kind, "node");
    if (sliderClassOnly?.kind === "node") {
      assert.deepEqual(sliderClassOnly.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(sliderClassOnly.node.props.height, { kind: "length", mode: "fixed", value: 24 });
      assert.equal(sliderClassOnly.node.props.bg?.kind, "color");
    }

    const progressClassOnly = ir.children[10];
    assert.equal(progressClassOnly?.kind, "node");
    if (progressClassOnly?.kind === "node") {
      assert.deepEqual(progressClassOnly.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(progressClassOnly.node.props.radius, { kind: "number", value: 9999 });
      assert.equal(progressClassOnly.node.props.color?.kind, "color");
      if (progressClassOnly.node.props.color?.kind === "color") {
        assert.ok(progressClassOnly.node.props.color.b > progressClassOnly.node.props.color.r);
      }
    }
  });

  test("supports Context-aware Tabs/TabTrigger/TabContent and scoped-state Accordion/AccordionItem", () => {
    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const root = validateAndLowerNode(
        <Column class="w-full gap-4">
          <Tabs defaultValue="overview">
            <TabsList>
              <TabTrigger value="overview" data-testid="tab-overview">
                Overview
              </TabTrigger>
              <TabTrigger value="settings" data-testid="tab-settings">
                Settings
              </TabTrigger>
            </TabsList>
            <TabContent value="overview" data-testid="panel-overview">
              <Text>Overview panel</Text>
            </TabContent>
            <TabContent value="settings" data-testid="panel-settings">
              <Text>Settings panel</Text>
            </TabContent>
          </Tabs>

          <Tabs defaultValue="a">
            <TabTrigger value="a">A</TabTrigger>
            <TabTrigger value="b">B</TabTrigger>
            <TabContent value="a">
              <Text>Flat Tab A</Text>
            </TabContent>
          </Tabs>

          <Accordion>
            <AccordionItem title="FAQ 1" defaultOpen>
              <Text>Answer 1</Text>
            </AccordionItem>
            <AccordionItem title="FAQ 2">
              <Text>Answer 2</Text>
            </AccordionItem>
          </Accordion>

          <Accordion type="single" defaultValue="sec1">
            <AccordionItem value="sec1" title="Section 1">
              <Text>Body 1</Text>
            </AccordionItem>
            <AccordionItem value="sec2" title="Section 2">
              <Text>Body 2</Text>
            </AccordionItem>
          </Accordion>
        </Column>,
      );
      return { ir: root, decls: localStates.decls };
    });

    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 4);
    // Two Tabs instances allocate two distinct tab fields, two independent AccordionItems allocate two distinct open fields, and single Accordion allocates one accordion field
    assert.equal(decls.length, 5);
    const ids = new Set(decls.map((d) => d.id));
    assert.equal(ids.size, 5, "all component-scoped state fields must be unique");

    // TabContent outside Tabs throws StaticEvalError
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <TabContent value="orphan">
              <Text>Orphan</Text>
            </TabContent>,
          ),
        ),
      /must be rendered inside <Tabs/,
    );

    // Wrapped TabTrigger / TabsList / TabContent inside custom reusable components render in a Column, not stuffed into a horizontal TabsList
    function CustomTabHeader() {
      return (
        <TabsList>
          <TabTrigger value="a">A</TabTrigger>
          <TabTrigger value="b">B</TabTrigger>
        </TabsList>
      );
    }
    function CustomTabPanels() {
      return (
        <Column>
          <TabContent value="a"><Text>Body A</Text></TabContent>
          <TabContent value="b"><Text>Body B</Text></TabContent>
        </Column>
      );
    }
    const wrapped = runWithEvalContext({}, ({ localStates }) => ({
      ir: validateAndLowerNode(
        <Tabs defaultValue="a">
          <CustomTabHeader />
          <CustomTabPanels />
        </Tabs>,
      ),
      decls: localStates.decls,
    }));
    assert.equal(wrapped.ir.tag, "Column");
    assert.equal(wrapped.ir.children.length, 2);
    const tabField = wrapped.decls[0]?.id;
    assert.ok(tabField, "Tabs must allocate a tab state field");
    const headerChild = wrapped.ir.children[0];
    assert.equal(headerChild?.kind, "node");
    if (headerChild?.kind === "node") {
      assert.deepEqual(headerChild.node.attrs?.role, { kind: "string", value: "tablist" });
      const row = headerChild.node.children[0];
      assert.equal(row?.kind, "node");
      if (row?.kind === "node") {
        assert.equal(row.node.children.length, 2);
        const btn0 = row.node.children[0];
        assert.equal(btn0?.kind, "node");
        if (btn0?.kind === "node") {
          assert.deepEqual(btn0.node.props.on_press, {
            kind: "local_action",
            ops: [{ op: "set_string", field: tabField, value: "a" }],
          });
        }
      }
    }
    const panelsChild = wrapped.ir.children[1];
    assert.equal(panelsChild?.kind, "node");
    if (panelsChild?.kind === "node") {
      assert.equal(panelsChild.node.tag, "Column");
      assert.equal(panelsChild.node.children.length, 2);
      for (const panel of panelsChild.node.children) {
        assert.equal(panel.kind, "node");
        if (panel.kind === "node") {
          assert.equal(panel.node.tag, "Show");
          assert.equal(panel.node.props.when?.kind, "expr");
        }
      }
    }
  });
});
