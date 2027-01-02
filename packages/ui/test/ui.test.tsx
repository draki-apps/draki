import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { FiFileText } from "react-icons/fi";
import {
  Column,
  Stack,
  StaticEvalError,
  Text,
  createContractAction,
  createContractModelProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type IrNode,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import {
  Accordion,
  AccordionItem,
  Alert,
  AlertDialog,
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
  Sheet,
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
  UiModal,
  UiProgress,
  UiSelect,
  UiSlider,
  UiSwitch,
  UiTooltip,
  cn,
} from "../src/index.tsx";

function findTag(node: IrNode, tag: string): IrNode | undefined {
  if (node.tag === tag) return node;
  for (const ch of node.children) {
    if (ch.kind === "node") {
      const found = findTag(ch.node, tag);
      if (found) return found;
    }
  }
  return undefined;
}

function collectTags(node: IrNode, tag: string, out: IrNode[] = []): IrNode[] {
  if (node.tag === tag) out.push(node);
  for (const ch of node.children) {
    if (ch.kind === "node") collectTags(ch.node, tag, out);
  }
  return out;
}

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
        assert.ok(luminance(sw.node.props.bg) > luminance(sw.node.dark.props.bg));
      }
      assert.equal(sw.node.props.color?.kind, "color");
      assert.equal(sw.node.dark?.props?.color?.kind, "color");
      if (sw.node.props.color?.kind === "color" && sw.node.dark?.props?.color?.kind === "color") {
        assert.notDeepEqual(sw.node.props.color, sw.node.dark.props.color);
        assert.ok(luminance(sw.node.props.color) < luminance(sw.node.dark.props.color));
      }
    }

    const cb = ir.children[1];
    assert.equal(cb?.kind, "node");
    if (cb?.kind === "node") {
      assert.equal(cb.node.tag, "Checkbox");
      assert.deepEqual(cb.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(cb.node.props.radius, { kind: "number", value: 4 });
      assert.deepEqual(cb.node.props.border_width, { kind: "number", value: 1 });
      assert.equal(cb.node.props.color?.kind, "color");
      if (cb.node.props.color?.kind === "color") {
        assert.ok(luminance(cb.node.props.color) < 120);
      }
      assert.equal(cb.node.props.bg?.kind, "color");
      assert.equal(cb.node.dark?.props?.bg?.kind, "color");
      if (cb.node.props.bg?.kind === "color" && cb.node.dark?.props?.bg?.kind === "color") {
        assert.notDeepEqual(cb.node.props.bg, cb.node.dark.props.bg);
        assert.ok(luminance(cb.node.props.bg) < luminance(cb.node.dark.props.bg));
      }
    }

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

    const slider = ir.children[3];
    assert.equal(slider?.kind, "node");
    if (slider?.kind === "node") {
      assert.equal(slider.node.tag, "Slider");
      assert.deepEqual(slider.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(slider.node.props.height, { kind: "length", mode: "fixed", value: 24 });
    }

    const progress = ir.children[4];
    assert.equal(progress?.kind, "node");
    if (progress?.kind === "node") {
      assert.equal(progress.node.tag, "Progress");
      assert.deepEqual(progress.node.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(progress.node.props.radius, { kind: "number", value: 9999 });
    }

    const lbl = ir.children[5];
    assert.equal(lbl?.kind, "node");
    if (lbl?.kind === "node") {
      assert.equal(lbl.node.tag, "Text");
      assert.deepEqual(lbl.node.props.size, { kind: "number", value: 14 });
      assert.deepEqual(lbl.node.props.weight, { kind: "string", value: "semibold" });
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
    assert.equal(decls.length, 5);
    const ids = new Set(decls.map((d) => d.id));
    assert.equal(ids.size, 5, "all component-scoped state fields must be unique");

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
  });

  test("wires Escape dismissal and clean backdrop/card sizing on Dialog, AlertDialog, Sheet, and UiModal (P0-04)", async () => {
    const { ir, shortcuts, decls } = runWithEvalContext({}, (ctx) => {
      const [dialogOpen, setDialogOpen] = useUiState(true, "dialogOpen");
      const [alertOpen, setAlertOpen] = useUiState(true, "alertOpen");
      const [sheetOpen, setSheetOpen] = useUiState(true, "sheetOpen");
      const [modalOpen, setModalOpen] = useUiState(true, "modalOpen");
      const [confirmed, setConfirmed] = useUiState(false, "confirmed");

      const root = validateAndLowerNode(
        <Stack class="w-full h-full">
          <Dialog
            open={dialogOpen}
            onClose={setDialogOpen(false)}
            title="Wide Dialog"
            className="max-w-2xl"
            data-testid="wide-dialog"
          >
            <Text>Body</Text>
          </Dialog>

          <AlertDialog
            open={alertOpen}
            onCancel={setAlertOpen(false)}
            onConfirm={setConfirmed(true)}
            destructive
            title="Delete Workspace"
            description="This action cannot be undone."
          />

          <Sheet
            open={sheetOpen}
            onClose={setSheetOpen(false)}
            side="right"
            title="Inspector"
            description="Edge-docked drawer"
          >
            <Text>Drawer content</Text>
          </Sheet>

          <UiModal open={modalOpen} onClose={setModalOpen(false)}>
            <Text>Raw modal</Text>
          </UiModal>

          {/* Closed or closeOnEscape={false} overlays must not emit extra shortcuts */}
          <Dialog open={false} onClose={setDialogOpen(false)} title="Closed" />
          <Dialog
            open={dialogOpen}
            onClose={setDialogOpen(false)}
            closeOnEscape={false}
            title="Pinned"
          />
        </Stack>,
      );

      return {
        ir: root,
        shortcuts: ctx.localStates.shortcuts,
        decls: ctx.localStates.decls,
      };
    });

    // Exactly 4 Escape shortcuts registered (Dialog, AlertDialog, Sheet, UiModal)
    assert.equal(shortcuts.length, 4);
    for (const sc of shortcuts) {
      assert.equal(sc.keys.key, "Escape");
      assert.equal(sc.allow_in_input, true);
      assert.equal(sc.when?.kind, "state");
    }

    // Verify Dialog backdrop is w-full h-full with dark variant, and outer card max-w-2xl (672px) is NOT clamped to 448px
    const dialogShow = ir.children[0]?.kind === "node" ? ir.children[0].node : undefined;
    assert.ok(dialogShow);
    const dialogContainers = collectTags(dialogShow, "Container");
    const backdropContainer = dialogContainers[0]!;
    const outerCardWrapper = dialogContainers[1]!;
    const innerDialogCard = dialogContainers[2]!;
    assert.deepEqual(backdropContainer.props.width, { kind: "length", mode: "fill" });
    assert.deepEqual(backdropContainer.props.height, { kind: "length", mode: "fill" });
    assert.equal(backdropContainer.dark?.props?.bg?.kind, "color");
    assert.deepEqual(outerCardWrapper.props.width, { kind: "length", mode: "fill" });
    assert.deepEqual(outerCardWrapper.props.max_width, { kind: "number", value: 672 });
    assert.deepEqual(innerDialogCard.props.width, { kind: "length", mode: "fill" });

    // AlertDialog carries role="alertdialog" and renders destructive confirm button
    const alertShow = ir.children[1]?.kind === "node" ? ir.children[1].node : undefined;
    assert.ok(alertShow);
    const alertCols = collectTags(alertShow, "Column");
    assert.ok(
      alertCols.some(
        (c) => c.attrs?.role?.kind === "string" && c.attrs.role.value === "alertdialog",
      ),
    );
    const alertButtons = collectTags(alertShow, "Button");
    assert.equal(alertButtons.length, 2);

    // Sheet supports left/top/bottom sides and rejects invalid side
    for (const side of ["left", "top", "bottom"] as const) {
      const sheetIr = validateAndLowerNode(
        <Sheet open={true} side={side} title={`Sheet ${side}`}>
          <Text>Panel</Text>
        </Sheet>,
      );
      assert.equal(sheetIr.tag, "Show");
    }
    assert.throws(
      () => validateAndLowerNode(<Sheet open={true} side={"center" as "right"} />),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "Sheet" && err.prop === "side",
    );

    // Verify Iced and GPUI both compile the overlay Escape shortcuts cleanly
    const [{ iced }, { gpui }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
    ]);
    const tree = {
      appDir: "/virtual/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1 as const,
            kind: "page" as const,
            source: "app/page.tsx",
            local_states: decls,
            shortcuts,
            root: ir,
          },
        },
      ],
    };
    const icedFiles = await iced({ outDir: "out", format: false }).emitAppRouter(tree, {
      projectDir: "/virtual",
    });
    const gpuiFiles = await gpui({ outDir: "out", format: false }).emitAppRouter(tree, {
      projectDir: "/virtual",
    });
    assert.ok(String(icedFiles[0]!.content).includes("KeyCode::Escape"));
    assert.ok(String(gpuiFiles[0]!.content).includes("KeyCode::Escape"));
  });

  test("cn utility, dark/active variants, Badge/Alert variants, and data-*/aria-* forwarding parity", () => {
    // 1. cn supports nested arrays and static boolean object maps, and rejects reactive state proxies in object maps
    assert.equal(
      cn("px-2 py-1", ["px-4", false, null, undefined], { "bg-red-500": true, "bg-blue-500": false }),
      "py-1 px-4 bg-red-500",
    );
    runWithEvalContext({}, () => {
      const [reactiveFlag] = useUiState(true, "reactiveFlag");
      assert.throws(
        () => cn("p-2", { "bg-red-500": reactiveFlag as unknown as boolean }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("data-[attr]:*"),
      );
    });

    // 2. Button destructive/outline/ghost/link all populate pressed and dark.states.pressed styles
    for (const variant of ["default", "secondary", "destructive", "outline", "ghost", "link"] as const) {
      const btnIr = validateAndLowerNode(<Button variant={variant}>Action</Button>);
      assert.ok(btnIr.states?.pressed?.bg, `Button variant="${variant}" missing light active bg`);
      assert.ok(
        btnIr.dark?.states?.pressed?.bg,
        `Button variant="${variant}" missing dark active bg`,
      );
    }

    // 3. Badge & Alert warning/info variants + Card*/Tabs/TabTrigger/Breadcrumb/UiTooltip forwarding
    const tree = validateAndLowerNode(
      <Column>
        <Badge variant="warning" class="px-3">Warn</Badge>
        <Badge variant="info">Info</Badge>
        <Alert variant="warning" title="Quota" data-testid="warn-alert" aria-live="polite">
          <Text>80% used</Text>
        </Alert>
        <Card data-testid="card-root">
          <CardHeader data-testid="card-header">
            <CardTitle data-testid="card-title">Title</CardTitle>
            <CardDescription data-testid="card-desc">Desc</CardDescription>
          </CardHeader>
          <CardContent data-testid="card-content">
            <Kbd data-testid="kbd-chip">Esc</Kbd>
          </CardContent>
          <CardFooter data-testid="card-footer">
            <UiTooltip content="Helpful tip">
              <Button size="sm">Hover</Button>
            </UiTooltip>
          </CardFooter>
        </Card>
        <Tabs data-manual="true">
          <TabTrigger disabled data-tab="disabled">Disabled Tab</TabTrigger>
        </Tabs>
        <Breadcrumb data-testid="crumb-nav">
          <BreadcrumbItem current>Active Page</BreadcrumbItem>
        </Breadcrumb>
      </Column>,
    );

    const warnBadge = tree.children[0]?.kind === "node" ? tree.children[0].node : undefined;
    assert.ok(warnBadge?.props.bg && warnBadge?.dark?.props?.bg);
    const infoBadge = tree.children[1]?.kind === "node" ? tree.children[1].node : undefined;
    assert.ok(infoBadge?.props.bg && infoBadge?.dark?.props?.bg);

    const warnAlert = tree.children[2]?.kind === "node" ? tree.children[2].node : undefined;
    assert.deepEqual(warnAlert?.attrs?.role, { kind: "string", value: "alert" });
    assert.deepEqual(warnAlert?.attrs?.["data-testid"], { kind: "string", value: "warn-alert" });
    assert.ok(warnAlert?.props.bg && warnAlert?.dark?.props?.bg);

    const testIds = new Set<string>();
    const walkAttrs = (n: IrNode) => {
      const tid = n.attrs?.["data-testid"];
      if (tid?.kind === "string") testIds.add(tid.value);
      for (const ch of n.children) {
        if (ch.kind === "node") walkAttrs(ch.node);
      }
    };
    walkAttrs(tree);
    for (const expectedId of [
      "warn-alert",
      "card-root",
      "card-header",
      "card-title",
      "card-desc",
      "card-content",
      "kbd-chip",
      "card-footer",
      "crumb-nav",
    ]) {
      assert.ok(testIds.has(expectedId), `expected forwarded data-testid="${expectedId}"`);
    }

    const manualTabs = tree.children[4]?.kind === "node" ? tree.children[4].node : undefined;
    assert.deepEqual(manualTabs?.attrs?.["data-manual"], { kind: "string", value: "true" });
    const disabledTabBtn = findTag(manualTabs!, "Button");
    assert.deepEqual(disabledTabBtn?.props.disabled, { kind: "boolean", value: true });

    const crumbRow = tree.children[5]?.kind === "node" ? tree.children[5].node : undefined;
    const activeCrumb = crumbRow?.children[0]?.kind === "node" ? crumbRow.children[0].node : undefined;
    assert.deepEqual(activeCrumb?.attrs?.["aria-current"], { kind: "string", value: "page" });
  });
});
