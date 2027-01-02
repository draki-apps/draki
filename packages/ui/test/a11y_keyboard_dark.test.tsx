/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import { auditIrTree } from "../../a11y/src/index.ts";
import {
  Column,
  Container,
  Stack,
  Text,
  createContractAction,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type IrNode,
} from "@draki/core";
import { formatRustCode, generateGpuiAppRs } from "../../gpui-core/src/index.ts";
import { iced } from "../../iced-core/src/index.ts";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import {
  Accordion,
  AccordionItem,
  Alert,
  AlertDialog,
  Badge,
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
  Command,
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  DataTable,
  Dialog,
  Dropdown,
  DropdownMenu,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  EmptyState,
  FormField,
  Kbd,
  Label,
  NavButton,
  Popover,
  ScrollPanel,
  Separator,
  Sheet,
  Sidebar,
  SidebarFooter,
  SidebarHeader,
  SidebarItem,
  SidebarSection,
  TabContent,
  TabTrigger,
  Tabs,
  TabsList,
  Toast,
  ToastViewport,
  UiCheckbox,
  UiInput,
  UiModal,
  UiProgress,
  UiSelect,
  UiSlider,
  UiSwitch,
  UiTable,
} from "../src/index.tsx";

function collectAllNodes(node: IrNode, out: IrNode[] = []): IrNode[] {
  out.push(node);
  for (const child of node.children) {
    if (child.kind === "node") collectAllNodes(child.node, out);
  }
  return out;
}

function findByTestId(root: IrNode, testId: string): IrNode | undefined {
  return collectAllNodes(root).find(
    (n) => n.attrs?.["data-testid"]?.kind === "string" && n.attrs["data-testid"].value === testId,
  );
}

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
    return;
  }
  assert.equal(res.status, 0, `Generated Rust failed rustfmt:\n${res.stderr}`);
}

describe("@draki/ui accessibility, keyboard ergonomics, focus-ring & dark-mode polish", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("forwards aria-*, data-*, data-testid, and semantic WAI-ARIA roles across all interactive components", () => {
    const ir = runWithEvalContext({}, () => {
      const [open, setOpen] = useUiState(true, "open");
      const [query, setQuery] = useUiState("", "query");
      const [checked, setChecked] = useUiState(true, "checked");
      const [level, setLevel] = useUiState(60, "level");
      const [lang, setLang] = useUiState("Rust", "lang");
      const rows = [{ id: "1", name: "Draki" }];

      return validateAndLowerNode(
        <Stack class="w-full h-full">
          <Column class="w-full gap-3">
            <Breadcrumb data-testid="ui-breadcrumb" data-zone="top">
              <BreadcrumbItem href="/docs" data-testid="ui-crumb-link">
                Docs
              </BreadcrumbItem>
              <BreadcrumbSeparator data-testid="ui-crumb-sep" />
              <BreadcrumbItem current data-testid="ui-crumb-current">
                Components
              </BreadcrumbItem>
            </Breadcrumb>

            <Sidebar data-testid="ui-sidebar" aria-label="Primary Sidebar">
              <SidebarHeader data-testid="ui-sidebar-header">
                <Text>Header</Text>
              </SidebarHeader>
              <SidebarSection title="WORKSPACE" data-testid="ui-sidebar-section">
                <SidebarItem active data-testid="ui-sidebar-item" aria-label="Active Workspace">
                  Overview
                </SidebarItem>
              </SidebarSection>
              <SidebarFooter data-testid="ui-sidebar-footer">
                <Text>Footer</Text>
              </SidebarFooter>
            </Sidebar>

            <FormField
              label="Project Name"
              description="Unique workspace slug"
              error="Slug already exists"
              required
              htmlFor="project-slug"
              data-testid="ui-form-field"
            >
              <UiInput
                id="project-slug"
                value={query}
                onChange={setQuery}
                placeholder="draki-app"
                data-testid="ui-input"
                aria-describedby="slug-error"
              />
            </FormField>

            <UiSwitch
              label="Telemetry"
              checked={checked}
              onToggle={setChecked}
              data-testid="ui-switch"
            />
            <UiCheckbox
              label="Agree"
              checked={checked}
              onToggle={setChecked}
              data-testid="ui-checkbox"
            />
            <UiSelect
              options={["Rust", "TypeScript"]}
              value={lang}
              onChange={setLang}
              data-testid="ui-select"
              aria-label="Language"
            />
            <UiSlider
              min={0}
              max={100}
              value={level}
              onChange={setLevel}
              data-testid="ui-slider"
              aria-label="Volume"
            />
            <UiProgress min={0} max={100} value={level} data-testid="ui-progress" aria-label="Upload" />
            <Separator orientation="horizontal" data-testid="ui-separator" />

            <Badge variant="info" role="status" data-testid="ui-badge">
              Synced
            </Badge>
            <Kbd data-testid="ui-kbd">Cmd+K</Kbd>
            <Card role="region" aria-label="Stats" data-testid="ui-card">
              <CardHeader>
                <CardTitle role="heading" aria-level={2} data-testid="ui-card-title">
                  Performance
                </CardTitle>
                <CardDescription>Zero-JS native rendering</CardDescription>
              </CardHeader>
              <CardContent>
                <Text>99.9%</Text>
              </CardContent>
              <CardFooter>
                <Button data-testid="ui-btn" aria-label="Refresh Stats">
                  Refresh
                </Button>
              </CardFooter>
            </Card>

            <Popover
              open={open}
              onClose={setOpen(false)}
              triggerLabel="Filter"
              title="Filter Options"
              description="Refine visible entries"
              data-testid="ui-popover"
              data-surface="floating"
            >
              <Button size="sm">Apply</Button>
            </Popover>

            <DropdownMenu
              open={open}
              onClose={setOpen(false)}
              triggerLabel="Actions"
              data-testid="ui-dropdown"
            >
              <DropdownMenuLabel data-testid="ui-dropdown-label">File</DropdownMenuLabel>
              <DropdownMenuItem value="rename" shortcut="F2" data-testid="ui-dropdown-item">
                Rename
              </DropdownMenuItem>
              <DropdownMenuSeparator data-testid="ui-dropdown-sep" />
            </DropdownMenu>

            <Tabs defaultValue="code" data-testid="ui-tabs">
              <TabsList data-testid="ui-tabs-list">
                <TabTrigger value="code" data-testid="ui-tab-code">
                  Code
                </TabTrigger>
              </TabsList>
              <TabContent value="code" data-testid="ui-tab-panel">
                <Text>Source view</Text>
              </TabContent>
            </Tabs>

            <Accordion type="single" defaultValue="item-1" data-testid="ui-accordion">
              <AccordionItem value="item-1" title="Details" data-testid="ui-accordion-item">
                <Text>Expanded details</Text>
              </AccordionItem>
            </Accordion>

            <ToastViewport data-testid="ui-toast-viewport">
              <Toast
                variant="success"
                open={open}
                onClose={setOpen(false)}
                title="Saved"
                description="Changes written to disk."
                data-testid="ui-toast-success"
              />
              <Toast
                variant="destructive"
                open={open}
                title="Build Failed"
                data-testid="ui-toast-error"
              />
            </ToastViewport>

            <UiTable
              caption="Active Packages"
              rows={rows}
              columns={[
                { header: "ID", render: (row) => <Text>{row.id}</Text> },
                { header: "Name", render: (row) => <Text>{row.name}</Text> },
              ]}
              data-testid="ui-table"
            />

            <Command data-testid="ui-command">
              <CommandInput data-testid="ui-command-input" />
              <CommandList data-testid="ui-command-list">
                <CommandGroup heading="Navigation" data-testid="ui-command-group">
                  <CommandItem value="goto-docs" shortcut="G D" data-testid="ui-command-item">
                    Go to Docs
                  </CommandItem>
                </CommandGroup>
                <CommandSeparator data-testid="ui-command-sep" />
                <CommandEmpty data-testid="ui-command-empty" />
              </CommandList>
            </Command>

            <EmptyState title="Empty" data-testid="ui-empty-state" />
            <ScrollPanel id="main-scroll" role="region" aria-label="Scrollable log" data-testid="ui-scroll">
              <Text>Log entry</Text>
            </ScrollPanel>
          </Column>

          <Dialog open={open} onClose={setOpen(false)} title="Preferences" data-testid="ui-dialog">
            <Button size="sm" onClick={setOpen(false)}>
              Close
            </Button>
          </Dialog>
          <Sheet open={open} onClose={setOpen(false)} title="Drawer" data-testid="ui-sheet">
            <Button size="sm" onClick={setOpen(false)}>
              Close
            </Button>
          </Sheet>
          <UiModal open={open} onClose={setOpen(false)} aria-label="Custom Modal" data-testid="ui-modal">
            <Button size="sm" onClick={setOpen(false)}>
              Dismiss
            </Button>
          </UiModal>
        </Stack>,
      );
    });

    const expectedRoles: Array<[string, string]> = [
      ["ui-breadcrumb", "navigation"],
      ["ui-crumb-sep", "presentation"],
      ["ui-sidebar", "navigation"],
      ["ui-sidebar-section", "group"],
      ["ui-form-field", "group"],
      ["ui-input", "textbox"],
      ["ui-switch", "switch"],
      ["ui-checkbox", "checkbox"],
      ["ui-select", "combobox"],
      ["ui-slider", "slider"],
      ["ui-progress", "progressbar"],
      ["ui-separator", "separator"],
      ["ui-badge", "status"],
      ["ui-card", "region"],
      ["ui-card-title", "heading"],
      ["ui-popover", "dialog"],
      ["ui-dropdown", "menu"],
      ["ui-dropdown-item", "menuitem"],
      ["ui-dropdown-sep", "separator"],
      ["ui-tabs-list", "tablist"],
      ["ui-tab-code", "tab"],
      ["ui-tab-panel", "tabpanel"],
      ["ui-toast-viewport", "region"],
      ["ui-toast-success", "status"],
      ["ui-toast-error", "alert"],
      ["ui-table", "table"],
      ["ui-command", "region"],
      ["ui-command-input", "combobox"],
      ["ui-command-list", "listbox"],
      ["ui-command-group", "group"],
      ["ui-command-item", "option"],
      ["ui-command-sep", "separator"],
      ["ui-empty-state", "status"],
      ["ui-scroll", "region"],
      ["ui-dialog", "dialog"],
      ["ui-sheet", "dialog"],
      ["ui-modal", "dialog"],
    ];

    for (const [tid, role] of expectedRoles) {
      const node = findByTestId(ir, tid);
      assert.ok(node, `Missing node with data-testid="${tid}"`);
      assert.deepEqual(
        node.attrs?.role,
        { kind: "string", value: role },
        `Expected role="${role}" on ${tid}`,
      );
    }

    assert.deepEqual(findByTestId(ir, "ui-form-field")?.attrs?.["aria-invalid"], {
      kind: "boolean",
      value: true,
    });
    assert.deepEqual(findByTestId(ir, "ui-dialog")?.attrs?.["aria-label"], {
      kind: "string",
      value: "Preferences",
    });
    assert.deepEqual(findByTestId(ir, "ui-sheet")?.attrs?.["aria-label"], {
      kind: "string",
      value: "Drawer",
    });
    assert.deepEqual(findByTestId(ir, "ui-sidebar-item")?.attrs?.["aria-current"], {
      kind: "string",
      value: "page",
    });
    assert.deepEqual(findByTestId(ir, "ui-toast-error")?.attrs?.["aria-live"], {
      kind: "string",
      value: "assertive",
    });
  });

  test("passes WCAG AA light + dark auditIrTree contrast and preserves caller dark:* overrides without clobbering", () => {
    const auditedTree = runWithEvalContext({}, () => {
      const [open, setOpen] = useUiState(true, "open");
      const [q, setQ] = useUiState("", "q");
      const [flag, setFlag] = useUiState(true, "flag");
      const [num, setNum] = useUiState(50, "num");
      return validateAndLowerNode(
        <Stack class="w-full h-full">
          <Container class="w-full p-4 bg-white dark:bg-zinc-950">
            <Column class="w-full gap-3">
              <Button variant="default">Default</Button>
              <Button variant="secondary">Secondary</Button>
              <Button variant="destructive">Destructive</Button>
              <Button variant="outline">Outline</Button>
              <Button variant="ghost">Ghost</Button>
              <Button variant="link">Link</Button>
              <Badge variant="default">Default</Badge>
              <Badge variant="secondary">Secondary</Badge>
              <Badge variant="destructive">Destructive</Badge>
              <Badge variant="outline">Outline</Badge>
              <Badge variant="success">Success</Badge>
              <Badge variant="warning">Warning</Badge>
              <Badge variant="info">Info</Badge>
              <Kbd>Ctrl+P</Kbd>
              <Alert variant="default" title="Notice">
                <Text class="text-xs">Body</Text>
              </Alert>
              <Alert variant="warning" title="Warning">
                <Text class="text-xs">Quota</Text>
              </Alert>
              <Card>
                <CardHeader>
                  <CardTitle>Card Title</CardTitle>
                  <CardDescription>Readable description in light and dark modes</CardDescription>
                </CardHeader>
                <CardContent>
                  <FormField label="Email" description="Work email">
                    <UiInput value={q} onChange={setQ} placeholder="you@company.com" />
                  </FormField>
                  <UiSwitch label="Alerts" checked={flag} onToggle={setFlag} />
                  <UiCheckbox label="Terms" checked={flag} onToggle={setFlag} />
                  <UiSlider value={num} onChange={setNum} aria-label="Level" />
                </CardContent>
              </Card>
              <Toast variant="default" title="Updated" description="Saved cleanly." />
              <Toast variant="success" title="Published" description="Live now." />
              <Toast variant="warning" title="Caution" description="Approaching limit." />
              <Toast variant="destructive" title="Error" description="Connection dropped." />
              <Toast variant="info" title="Tip" description="Press Cmd+K." />
              <Popover open={open} onClose={setOpen(false)} title="Details">
                <Button size="sm" onClick={setOpen(false)}>
                  OK
                </Button>
              </Popover>
            </Column>
          </Container>
          <Dialog open={open} onClose={setOpen(false)} title="Settings" description="Adjust workspace">
            <Button size="sm" onClick={setOpen(false)}>
              Save
            </Button>
          </Dialog>
        </Stack>,
      );
    });

    const report = auditIrTree(auditedTree, { level: "AA", checkDarkMode: true });
    assert.equal(
      report.errorCount,
      0,
      `Expected zero WCAG AA errors across @draki/ui, found:\n${report.findings
        .map((f) => `${f.rule} [${f.theme ?? "any"}] ${f.path}: ${f.message}`)
        .join("\n")}`,
    );

    // Verify caller dark:* overrides are never clobbered by component defaults or child Text nodes
    const overridesTree = runWithEvalContext({}, () =>
      validateAndLowerNode(
        <Column>
          <Button data-testid="ov-btn" className="dark:bg-[#112233] dark:text-[#abcdef]">
            Custom Dark
          </Button>
          <Badge data-testid="ov-badge" variant="info" className="dark:bg-[#223344] dark:border-[#445566]">
            Tag
          </Badge>
          <Kbd data-testid="ov-kbd" className="dark:bg-[#102030] dark:text-[#fedcba]">
            Esc
          </Kbd>
          <Alert data-testid="ov-alert" title="Custom Alert" className="dark:bg-[#1a2b3c] dark:text-[#e0f0ff]">
            <Text>Alert body</Text>
          </Alert>
          <Card data-testid="ov-card" className="dark:bg-[#0f172a] dark:border-[#334155]">
            <CardContent>
              <UiInput data-testid="ov-input" defaultValue="hi" className="dark:bg-[#09111e] dark:border-[#38bdf8]" />
            </CardContent>
          </Card>
          <Toast data-testid="ov-toast" title="Toast" className="dark:bg-[#142434] dark:text-[#d0e8ff]" />
        </Column>,
      ),
    );

    const ovBtn = findByTestId(overridesTree, "ov-btn")!;
    assert.deepEqual(ovBtn.dark?.props?.bg, { kind: "color", r: 0x11, g: 0x22, b: 0x33 });
    assert.deepEqual(ovBtn.dark?.props?.color, { kind: "color", r: 0xab, g: 0xcd, b: 0xef });

    const ovBadge = findByTestId(overridesTree, "ov-badge")!;
    assert.deepEqual(ovBadge.dark?.props?.bg, { kind: "color", r: 0x22, g: 0x33, b: 0x44 });
    assert.deepEqual(ovBadge.dark?.props?.border_color, { kind: "color", r: 0x44, g: 0x55, b: 0x66 });

    const ovKbd = findByTestId(overridesTree, "ov-kbd")!;
    assert.deepEqual(ovKbd.dark?.props?.bg, { kind: "color", r: 0x10, g: 0x20, b: 0x30 });
    assert.deepEqual(ovKbd.dark?.props?.color, { kind: "color", r: 0xfe, g: 0xdc, b: 0xba });
    const kbdInnerText = ovKbd.children[0]?.kind === "node" ? ovKbd.children[0].node : undefined;
    assert.equal(kbdInnerText?.dark?.props?.color, undefined, "Kbd inner Text must not clobber caller dark:text-*");

    const ovAlert = findByTestId(overridesTree, "ov-alert")!;
    assert.deepEqual(ovAlert.dark?.props?.bg, { kind: "color", r: 0x1a, g: 0x2b, b: 0x3c });

    const ovCard = findByTestId(overridesTree, "ov-card")!;
    assert.deepEqual(ovCard.dark?.props?.bg, { kind: "color", r: 0x0f, g: 0x17, b: 0x2a });
    assert.deepEqual(ovCard.dark?.props?.border_color, { kind: "color", r: 0x33, g: 0x41, b: 0x55 });

    const ovInput = findByTestId(overridesTree, "ov-input")!;
    assert.deepEqual(ovInput.dark?.props?.bg, { kind: "color", r: 0x09, g: 0x11, b: 0x1e });
    assert.deepEqual(ovInput.dark?.props?.border_color, { kind: "color", r: 0x38, g: 0xbd, b: 0xf8 });

    const ovToast = findByTestId(overridesTree, "ov-toast")!;
    assert.deepEqual(ovToast.dark?.props?.bg, { kind: "color", r: 0x14, g: 0x24, b: 0x34 });
  });

  test("gates disabled visuals + interactions and emits zero-shift focus rings", () => {
    const fire = createContractAction<[]>("Fire");
    const ir = runWithEvalContext({}, () => {
      const [isFocused] = useUiState(false, "isFocused");
      const [q, setQ] = useUiState("readonly", "q");
      const [flag, setFlag] = useUiState(true, "flag");
      const [num, setNum] = useUiState(25, "num");
      const [sel, setSel] = useUiState("A", "sel");

      return validateAndLowerNode(
        <Column class="w-full gap-2">
          <Button disabled focused={isFocused} onClick={fire} data-testid="dis-btn">
            Disabled Action
          </Button>
          <NavButton href="/secret" disabled data-testid="dis-nav">
            Locked Route
          </NavButton>
          <SidebarItem href="/admin" disabled data-testid="dis-sidebar-href">
            Admin
          </SidebarItem>
          <BreadcrumbItem href="/root" disabled data-testid="dis-crumb-href">
            Root
          </BreadcrumbItem>
          <UiInput
            value={q}
            onChange={setQ}
            onSubmit={fire}
            disabled
            focused={isFocused}
            data-testid="dis-input"
          />
          <UiSwitch checked={flag} onToggle={setFlag} disabled data-testid="dis-switch" />
          <UiCheckbox checked={flag} onToggle={setFlag} disabled focused={isFocused} data-testid="dis-cb" />
          <UiSelect options={["A", "B"]} value={sel} onChange={setSel} disabled data-testid="dis-select" />
          <UiSlider value={num} onChange={setNum} disabled data-testid="dis-slider" />
          <Tabs defaultValue="one">
            <TabTrigger value="one" focused={isFocused} data-testid="foc-tab">
              One
            </TabTrigger>
            <TabTrigger value="two" disabled onClick={fire} data-testid="dis-tab">
              Two
            </TabTrigger>
          </Tabs>
          <Accordion type="single" defaultValue="s1">
            <AccordionItem value="s1" title="Locked Section" disabled data-testid="dis-acc">
              <Text>Hidden</Text>
            </AccordionItem>
          </Accordion>
        </Column>,
      );
    });

    const disBtn = findByTestId(ir, "dis-btn")!;
    assert.deepEqual(disBtn.props.disabled, { kind: "boolean", value: true });
    assert.equal(disBtn.props.on_press, undefined, "Static disabled Button must omit on_press");
    assert.ok(disBtn.states?.disabled?.bg && disBtn.dark?.states?.disabled?.bg);
    const btnFocusRule = disBtn.data_styles?.find((r) => r.attr === "focused");
    assert.ok(btnFocusRule?.props?.shadow && btnFocusRule?.dark_props?.shadow);
    assert.equal(btnFocusRule?.props?.border_width, undefined, "Focus ring must not shift border_width");

    // Disabled NavButton, SidebarItem(href), and BreadcrumbItem(href) must NOT lower to <Link>
    const disNav = findByTestId(ir, "dis-nav")!;
    assert.equal(disNav.tag, "Button");
    assert.deepEqual(disNav.props.disabled, { kind: "boolean", value: true });
    assert.equal(disNav.props.on_press, undefined);

    const disSidebarHref = findByTestId(ir, "dis-sidebar-href")!;
    assert.equal(disSidebarHref.tag, "Button");
    assert.deepEqual(disSidebarHref.props.disabled, { kind: "boolean", value: true });

    const disCrumbHref = findByTestId(ir, "dis-crumb-href")!;
    assert.equal(disCrumbHref.tag, "Text");
    assert.deepEqual(disCrumbHref.attrs?.["aria-disabled"], { kind: "boolean", value: true });

    const disInput = findByTestId(ir, "dis-input")!;
    assert.equal(disInput.props.on_change, undefined);
    assert.equal(disInput.props.on_submit, undefined);
    const inputFocusRule = disInput.data_styles?.find((r) => r.attr === "focused");
    assert.ok(inputFocusRule?.props?.border_color && inputFocusRule?.dark_props?.border_color);

    assert.equal(findByTestId(ir, "dis-switch")?.props.on_toggle, undefined);
    assert.equal(findByTestId(ir, "dis-cb")?.props.on_toggle, undefined);
    assert.equal(findByTestId(ir, "dis-select")?.props.on_change, undefined);
    assert.equal(findByTestId(ir, "dis-slider")?.props.on_change, undefined);
    assert.equal(findByTestId(ir, "dis-tab")?.props.on_press, undefined);
  });

  test("registers Escape/Arrow/Home/End/Enter keyboard navigation skipping disabled items and compiles across Iced and GPUI", async () => {
    const runBuild = createContractAction<[]>("RunBuild");
    const runRename = createContractAction<[]>("RunRename");

    const { ir, decls, shortcuts } = runWithEvalContext({}, (ctx) => {
      const [menuOpen, setMenuOpen] = useUiState(true, "menuOpen");
      const [cmdOpen, setCmdOpen] = useUiState(true, "cmdOpen");
      const [popOpen, setPopOpen] = useUiState(true, "popOpen");
      const [toastOpen, setToastOpen] = useUiState(true, "toastOpen");

      const root = validateAndLowerNode(
        <Stack class="w-full h-full">
          <Column class="w-full gap-3">
            <Tabs defaultValue="tab-a">
              <TabsList>
                <TabTrigger value="tab-a">A</TabTrigger>
                <TabTrigger value="tab-disabled" disabled>
                  Disabled
                </TabTrigger>
                <TabTrigger value="tab-c">C</TabTrigger>
              </TabsList>
              <TabContent value="tab-a">
                <Text>A</Text>
              </TabContent>
              <TabContent value="tab-c">
                <Text>C</Text>
              </TabContent>
            </Tabs>

            <Accordion type="single" defaultValue="acc-1">
              <AccordionItem value="acc-1" title="First">
                <Text>1</Text>
              </AccordionItem>
              <AccordionItem value="acc-skip" title="Skipped" disabled>
                <Text>Skip</Text>
              </AccordionItem>
              <AccordionItem value="acc-3" title="Third">
                <Text>3</Text>
              </AccordionItem>
            </Accordion>

            <Popover open={popOpen} onClose={setPopOpen(false)} triggerLabel="Pop">
              <Text>Popover body</Text>
            </Popover>

            <DropdownMenu open={menuOpen} onClose={setMenuOpen(false)} triggerLabel="Menu">
              <DropdownMenuItem value="rename" onSelect={runRename}>
                Rename
              </DropdownMenuItem>
              <DropdownMenuItem value="locked" disabled onSelect={runBuild}>
                Locked
              </DropdownMenuItem>
              <DropdownMenuItem value="archive">Archive</DropdownMenuItem>
            </DropdownMenu>

            <Toast open={toastOpen} onClose={setToastOpen(false)} title="Done" />
          </Column>

          <CommandDialog
            open={cmdOpen}
            onClose={setCmdOpen(false)}
            items={[
              { value: "build", label: "Build Workspace", shortcut: "Cmd+B", onSelect: runBuild },
              { value: "disabled-cmd", label: "Disabled", disabled: true },
              { value: "clean", label: "Clean Cache" },
            ]}
          />
        </Stack>,
      );

      return {
        ir: root,
        decls: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
      };
    });

    const keyCounts = new Map<string, number>();
    for (const sc of shortcuts) {
      keyCounts.set(sc.keys.key, (keyCounts.get(sc.keys.key) ?? 0) + 1);
    }

    assert.equal(keyCounts.get("ArrowRight"), 1, "Tabs must bind ArrowRight");
    assert.equal(keyCounts.get("ArrowLeft"), 1, "Tabs must bind ArrowLeft");
    assert.equal(keyCounts.get("ArrowDown"), 3, "Accordion, DropdownMenu, and CommandDialog bind ArrowDown");
    assert.equal(keyCounts.get("ArrowUp"), 3, "Accordion, DropdownMenu, and CommandDialog bind ArrowUp");
    assert.equal(keyCounts.get("Home"), 4, "Tabs, Accordion, DropdownMenu, and CommandDialog bind Home");
    assert.equal(keyCounts.get("End"), 4, "Tabs, Accordion, DropdownMenu, and CommandDialog bind End");
    assert.equal(keyCounts.get("Escape"), 4, "Popover, DropdownMenu, Toast, and CommandDialog bind Escape");
    assert.equal(
      keyCounts.get("Enter"),
      3,
      "DropdownMenu(rename, archive) and CommandDialog(build) bind Enter while skipping disabled items",
    );

    // Disabled values ("tab-disabled", "acc-skip", "locked", "disabled-cmd") must never appear in shortcut expressions
    const serializedShortcuts = JSON.stringify(shortcuts);
    assert.ok(!serializedShortcuts.includes("tab-disabled"));
    assert.ok(!serializedShortcuts.includes("acc-skip"));
    assert.ok(!serializedShortcuts.includes("locked"));
    assert.ok(!serializedShortcuts.includes("disabled-cmd"));

    const appTree: AppIrTree = {
      appDir: "/virtual/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "app/page.tsx",
            local_states: decls,
            shortcuts,
            root: ir,
          },
        },
      ],
    };

    const icedOut = await iced({ outDir: "out", format: false }).emitAppRouter(appTree, {
      projectDir: "/virtual",
    });
    assert.ok(String(icedOut[0]!.content).includes("KeyCode::ArrowRight"));
    assert.ok(String(icedOut[0]!.content).includes("KeyCode::Home"));
    assert.ok(String(icedOut[0]!.content).includes("KeyCode::End"));

    const gpuiRust = formatRustCode(generateGpuiAppRs(appTree, "/virtual/out"));
    assert.ok(gpuiRust.includes("KeyCode::ArrowRight"));
    assert.ok(gpuiRust.includes("KeyCode::Home"));
    assert.ok(gpuiRust.includes("KeyCode::End"));
    assertValidRustSyntax(gpuiRust);
  });

  test("handles empty lists and controlled vs uncontrolled state props cleanly without crashes", () => {
    const onTabNotify = createContractAction<[string]>("NotifyTab");
    const onAccNotify = createContractAction<[string]>("NotifyAccordion");

    const { ir, shortcuts } = runWithEvalContext({}, (ctx) => {
      const [reactiveRows] = useUiState([] as readonly string[], "reactiveRows");
      const root = validateAndLowerNode(
        <Column class="w-full gap-3">
          {/* Empty list edge cases */}
          <UiSelect options={[]} emptyPlaceholder="Nothing to pick" data-testid="empty-select" />
          <Tabs defaultValue="none" data-testid="empty-tabs" />
          <Accordion type="single" defaultValue="none" data-testid="empty-accordion" />
          <DropdownMenu defaultOpen items={[]} emptyText="Empty menu" data-testid="empty-dropdown" />
          <UiTable
            rows={[]}
            columns={[{ header: "Col", render: () => <Text>Cell</Text> }]}
            emptyText="Zero static rows"
            data-testid="empty-static-table"
          />
          <DataTable rows={[]} columns={[]} emptyText="No columns" data-testid="empty-cols-table" />
          <UiTable
            rows={reactiveRows}
            columns={[{ header: "Item", render: (r) => <Text>{r}</Text> }]}
            emptyText="Reactive empty"
            data-testid="reactive-table"
          />
          <Command items={[]} emptyText="No commands registered" data-testid="empty-command" />

          {/* Static string controlled Tabs & Accordion */}
          <Tabs value="beta" keyboardNavigation={false}>
            <TabTrigger value="alpha" data-testid="ctrl-tab-alpha">
              Alpha
            </TabTrigger>
            <TabTrigger value="beta" data-testid="ctrl-tab-beta">
              Beta
            </TabTrigger>
            <TabContent value="beta" data-testid="ctrl-panel-beta">
              <Text>Beta Panel</Text>
            </TabContent>
          </Tabs>

          {/* Uncontrolled Tabs + external onValueChange must batch both internal state and external callback */}
          <Tabs defaultValue="one" onValueChange={onTabNotify} keyboardNavigation={false}>
            <TabTrigger value="two" data-testid="unctrl-batch-tab">
              Two
            </TabTrigger>
          </Tabs>

          {/* Uncontrolled Accordion + external onValueChange + collapsible={false} */}
          <Accordion
            type="single"
            defaultValue="s1"
            collapsible={false}
            onValueChange={onAccNotify}
            keyboardNavigation={false}
          >
            <AccordionItem value="s1" title="Pinned Section" data-testid="unctrl-batch-acc">
              <Text>Pinned</Text>
            </AccordionItem>
          </Accordion>

          {/* Uncontrolled form & overlay wrappers */}
          <UiInput defaultValue="initial text" data-testid="unctrl-input" />
          <UiSwitch defaultChecked label="Uncontrolled Switch" data-testid="unctrl-switch" />
          <UiCheckbox defaultChecked label="Uncontrolled Checkbox" data-testid="unctrl-cb" />
          <UiSlider defaultValue={35} data-testid="unctrl-slider" />
          <UiSelect options={["X", "Y"]} defaultValue="Y" data-testid="unctrl-select" />
          <Popover defaultOpen title="Uncontrolled Popover" data-testid="unctrl-popover">
            <Text>Open by default</Text>
          </Popover>

          {/* Vertical Tabs + AlertDialog + Sheet side */}
          <Tabs defaultValue="v1" orientation="vertical">
            <TabsList data-testid="vert-tabs-list">
              <TabTrigger value="v1">V1</TabTrigger>
              <TabTrigger value="v2">V2</TabTrigger>
            </TabsList>
          </Tabs>
          <AlertDialog
            defaultOpen
            destructive
            title="Delete Workspace"
            description="Irreversible action."
            data-testid="unctrl-alert-dialog"
          />
          <Sheet defaultOpen side="left" title="Left Navigation" data-testid="unctrl-left-sheet">
            <Button size="sm">Done</Button>
          </Sheet>
        </Column>,
      );

      return { ir: root, shortcuts: ctx.localStates.shortcuts };
    });

    // Empty lists register zero shortcuts; only vertical Tabs (ArrowDown/ArrowUp/Home/End) and uncontrolled overlays (Escape) bind keys
    const navKeys = shortcuts.filter((s) => s.keys.key !== "Escape").map((s) => s.keys.key);
    assert.deepEqual(navKeys, ["ArrowDown", "ArrowUp", "Home", "End"]);
    assert.equal(shortcuts.filter((s) => s.keys.key === "Escape").length, 4);
    assert.deepEqual(findByTestId(ir, "vert-tabs-list")?.attrs?.["aria-orientation"], {
      kind: "string",
      value: "vertical",
    });
    assert.deepEqual(findByTestId(ir, "unctrl-alert-dialog")?.attrs?.role, {
      kind: "string",
      value: "alertdialog",
    });
    assert.deepEqual(findByTestId(ir, "unctrl-left-sheet")?.attrs?.role, {
      kind: "string",
      value: "dialog",
    });

    const emptySelect = findByTestId(ir, "empty-select")!;
    assert.deepEqual(emptySelect.attrs?.["data-empty"], { kind: "boolean", value: true });
    assert.deepEqual(emptySelect.props.placeholder, { kind: "string", value: "Nothing to pick" });

    assert.deepEqual(findByTestId(ir, "empty-dropdown")?.attrs?.["data-empty"], {
      kind: "boolean",
      value: true,
    });
    assert.deepEqual(findByTestId(ir, "empty-static-table")?.attrs?.["data-empty"], {
      kind: "boolean",
      value: true,
    });
    assert.deepEqual(findByTestId(ir, "empty-cols-table")?.attrs?.["data-empty"], {
      kind: "boolean",
      value: true,
    });
    assert.deepEqual(findByTestId(ir, "empty-command")?.attrs?.["data-empty"], {
      kind: "boolean",
      value: true,
    });

    // Static string controlled Tabs folds aria-selected statically
    assert.deepEqual(findByTestId(ir, "ctrl-tab-alpha")?.attrs?.["aria-selected"], {
      kind: "boolean",
      value: false,
    });
    assert.deepEqual(findByTestId(ir, "ctrl-tab-beta")?.attrs?.["aria-selected"], {
      kind: "boolean",
      value: true,
    });

    // Uncontrolled Tabs with onValueChange batches internal local_action + contract_action
    const batchTab = findByTestId(ir, "unctrl-batch-tab")!;
    assert.equal(batchTab.props.on_press?.kind, "combined_action");
    if (batchTab.props.on_press?.kind === "combined_action") {
      assert.equal(batchTab.props.on_press.actions.length, 2);
      assert.equal(batchTab.props.on_press.actions[0]?.kind, "local_action");
      assert.equal(batchTab.props.on_press.actions[1]?.kind, "contract_action");
    }

    const batchAcc = findByTestId(ir, "unctrl-batch-acc")!;
    const accHeaderBtn = collectAllNodes(batchAcc).find((n) => n.tag === "Button")!;
    assert.equal(accHeaderBtn.props.on_press?.kind, "combined_action");

    assert.equal(findByTestId(ir, "unctrl-input")?.props.value?.kind, "state");
    assert.equal(findByTestId(ir, "unctrl-switch")?.props.checked?.kind, "state");
    assert.equal(findByTestId(ir, "unctrl-cb")?.props.checked?.kind, "state");
    assert.equal(findByTestId(ir, "unctrl-slider")?.props.value?.kind, "state");
    assert.equal(findByTestId(ir, "unctrl-select")?.props.value?.kind, "state");
  });
});
