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
import { formatRustCode, generateGpuiAppRs } from "@draki/gpui-core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import {
  GlassCapsule,
  GlassSidebar,
  GlassStatusBar,
  GlassToolbar,
  KitAccordion,
  KitAccordionItem,
  KitAlert,
  KitAlertDialog,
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
  KitCheckbox,
  KitCommand,
  KitCommandDialog,
  KitCommandEmpty,
  KitCommandGroup,
  KitCommandInput,
  KitCommandItem,
  KitCommandList,
  KitCommandSeparator,
  KitDataTable,
  KitDialog,
  KitDivider,
  KitDropdownMenu,
  KitDropdownMenuItem,
  KitDropdownMenuLabel,
  KitDropdownMenuSeparator,
  KitEmptyState,
  KitFormField,
  KitInput,
  KitKbd,
  KitLabel,
  KitModal,
  KitPopover,
  KitProgress,
  KitScrollPanel,
  KitSelect,
  KitSheet,
  KitSidebarItem,
  KitSlider,
  KitSwitch,
  KitTabContent,
  KitTabTrigger,
  KitTable,
  KitTabs,
  KitTabsList,
  KitToast,
  KitToastViewport,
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

describe("@draki/gpui-kit accessibility, keyboard ergonomics, focus-ring & dark-mode polish", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("forwards aria-*, data-*, data-testid, and semantic WAI-ARIA roles across all GPUI Kit components", () => {
    const ir = runWithEvalContext({}, () => {
      const [open, setOpen] = useUiState(true, "open");
      const [query, setQuery] = useUiState("", "query");
      const [checked, setChecked] = useUiState(true, "checked");
      const [level, setLevel] = useUiState(75, "level");
      const [lang, setLang] = useUiState("GPUI", "lang");
      const rows = [{ id: "1", title: "Liquid Glass" }];

      return validateAndLowerNode(
        <Stack class="w-full h-full">
          <Column class="w-full gap-3">
            <GlassToolbar windowDrag data-testid="kit-toolbar">
              <GlassCapsule data-testid="kit-capsule">
                <KitButton size="sm" data-testid="kit-btn" aria-label="Sync">
                  Sync
                </KitButton>
              </GlassCapsule>
            </GlassToolbar>

            <GlassSidebar data-testid="kit-sidebar" aria-label="Document Navigation">
              <KitSidebarItem active data-testid="kit-sidebar-item">
                README.md
              </KitSidebarItem>
            </GlassSidebar>

            <GlassStatusBar data-testid="kit-statusbar">
              <KitBadge variant="success" role="status" data-testid="kit-badge">
                Online
              </KitBadge>
            </GlassStatusBar>

            <KitBreadcrumb data-testid="kit-breadcrumb">
              <KitBreadcrumbItem href="/notes" data-testid="kit-crumb-link">
                Notes
              </KitBreadcrumbItem>
              <KitBreadcrumbSeparator data-testid="kit-crumb-sep" />
              <KitBreadcrumbItem current>Today</KitBreadcrumbItem>
            </KitBreadcrumb>

            <KitFormField
              label="Workspace"
              description="Active directory"
              error="Name required"
              required
              htmlFor="kit-ws"
              data-testid="kit-form-field"
            >
              <KitInput id="kit-ws" value={query} onChange={setQuery} data-testid="kit-input" />
            </KitFormField>

            <KitSwitch label="Live Sync" checked={checked} onToggle={setChecked} data-testid="kit-switch" />
            <KitCheckbox label="Pin Window" checked={checked} onToggle={setChecked} data-testid="kit-checkbox" />
            <KitSelect options={["GPUI", "WASM"]} value={lang} onChange={setLang} data-testid="kit-select" />
            <KitSlider min={0} max={100} value={level} onChange={setLevel} data-testid="kit-slider" />
            <KitProgress min={0} max={100} value={level} data-testid="kit-progress" />
            <KitDivider data-testid="kit-divider" />

            <KitCard role="region" aria-label="Metrics" data-testid="kit-card">
              <KitCardHeader>
                <KitCardTitle role="heading" aria-level={2} data-testid="kit-card-title">
                  Frame Budget
                </KitCardTitle>
                <KitCardDescription>120Hz native GPUI</KitCardDescription>
              </KitCardHeader>
              <KitCardContent>
                <KitKbd data-testid="kit-kbd">Cmd+P</KitKbd>
              </KitCardContent>
              <KitCardFooter>
                <KitLabel data-testid="kit-label">Ready</KitLabel>
              </KitCardFooter>
            </KitCard>

            <KitPopover
              open={open}
              onClose={setOpen(false)}
              triggerLabel="Inspect"
              title="Inspector"
              data-testid="kit-popover"
            >
              <KitButton size="sm">Done</KitButton>
            </KitPopover>

            <KitDropdownMenu
              open={open}
              onClose={setOpen(false)}
              triggerLabel="More"
              data-testid="kit-dropdown"
            >
              <KitDropdownMenuLabel>Document</KitDropdownMenuLabel>
              <KitDropdownMenuItem value="export" shortcut="Cmd+E" data-testid="kit-dropdown-item">
                Export
              </KitDropdownMenuItem>
              <KitDropdownMenuSeparator data-testid="kit-dropdown-sep" />
            </KitDropdownMenu>

            <KitTabs defaultValue="edit" data-testid="kit-tabs">
              <KitTabsList data-testid="kit-tabs-list">
                <KitTabTrigger value="edit" data-testid="kit-tab-edit">
                  Edit
                </KitTabTrigger>
              </KitTabsList>
              <KitTabContent value="edit" data-testid="kit-tab-panel">
                <Text>Editor</Text>
              </KitTabContent>
            </KitTabs>

            <KitAccordion type="single" defaultValue="sec-a" data-testid="kit-accordion">
              <KitAccordionItem value="sec-a" title="Metadata" data-testid="kit-accordion-item">
                <Text>UTF-8</Text>
              </KitAccordionItem>
            </KitAccordion>

            <KitToastViewport data-testid="kit-toast-viewport">
              <KitToast variant="info" open={open} title="Synced" data-testid="kit-toast-info" />
              <KitToast variant="destructive" open={open} title="Error" data-testid="kit-toast-err" />
            </KitToastViewport>

            <KitTable
              caption="Documents"
              rows={rows}
              columns={[
                { header: "ID", render: (r) => <Text>{r.id}</Text> },
                { header: "Title", render: (r) => <Text>{r.title}</Text> },
              ]}
              data-testid="kit-table"
            />

            <KitCommand data-testid="kit-command">
              <KitCommandInput data-testid="kit-command-input" />
              <KitCommandList data-testid="kit-command-list">
                <KitCommandGroup heading="Quick Actions" data-testid="kit-command-group">
                  <KitCommandItem value="new-note" shortcut="Cmd+N" data-testid="kit-command-item">
                    New Note
                  </KitCommandItem>
                </KitCommandGroup>
                <KitCommandSeparator data-testid="kit-command-sep" />
                <KitCommandEmpty />
              </KitCommandList>
            </KitCommand>

            <KitEmptyState title="No Notes" data-testid="kit-empty-state" />
            <KitScrollPanel id="kit-scroll" role="region" data-testid="kit-scroll">
              <Text>Content</Text>
            </KitScrollPanel>
          </Column>

          <KitDialog open={open} onClose={setOpen(false)} title="Export" data-testid="kit-dialog">
            <KitButton size="sm" onClick={setOpen(false)}>
              Close
            </KitButton>
          </KitDialog>
          <KitSheet open={open} onClose={setOpen(false)} title="Outline" data-testid="kit-sheet">
            <KitButton size="sm" onClick={setOpen(false)}>
              Close
            </KitButton>
          </KitSheet>
          <KitModal open={open} onClose={setOpen(false)} aria-label="Glass Modal" data-testid="kit-modal">
            <KitButton size="sm" onClick={setOpen(false)}>
              Close
            </KitButton>
          </KitModal>
        </Stack>,
      );
    });

    const expectedRoles: Array<[string, string]> = [
      ["kit-toolbar", "toolbar"],
      ["kit-capsule", "group"],
      ["kit-sidebar", "navigation"],
      ["kit-statusbar", "status"],
      ["kit-breadcrumb", "navigation"],
      ["kit-crumb-sep", "presentation"],
      ["kit-form-field", "group"],
      ["kit-input", "textbox"],
      ["kit-switch", "switch"],
      ["kit-checkbox", "checkbox"],
      ["kit-select", "combobox"],
      ["kit-slider", "slider"],
      ["kit-progress", "progressbar"],
      ["kit-divider", "separator"],
      ["kit-badge", "status"],
      ["kit-card", "region"],
      ["kit-card-title", "heading"],
      ["kit-popover", "dialog"],
      ["kit-dropdown", "menu"],
      ["kit-dropdown-item", "menuitem"],
      ["kit-dropdown-sep", "separator"],
      ["kit-tabs-list", "tablist"],
      ["kit-tab-edit", "tab"],
      ["kit-tab-panel", "tabpanel"],
      ["kit-toast-viewport", "region"],
      ["kit-toast-info", "status"],
      ["kit-toast-err", "alert"],
      ["kit-table", "table"],
      ["kit-command", "region"],
      ["kit-command-input", "combobox"],
      ["kit-command-list", "listbox"],
      ["kit-command-group", "group"],
      ["kit-command-item", "option"],
      ["kit-command-sep", "separator"],
      ["kit-empty-state", "status"],
      ["kit-scroll", "region"],
      ["kit-dialog", "dialog"],
      ["kit-sheet", "dialog"],
      ["kit-modal", "dialog"],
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

    assert.deepEqual(findByTestId(ir, "kit-dialog")?.attrs?.["aria-label"], {
      kind: "string",
      value: "Export",
    });
    assert.deepEqual(findByTestId(ir, "kit-sheet")?.attrs?.["aria-label"], {
      kind: "string",
      value: "Outline",
    });
    assert.deepEqual(findByTestId(ir, "kit-sidebar-item")?.attrs?.["aria-current"], {
      kind: "string",
      value: "page",
    });
  });

  test("passes WCAG AA light + dark auditIrTree contrast across all Liquid Glass variants and preserves caller dark:* overrides", () => {
    const auditedTree = runWithEvalContext({}, () => {
      const [open, setOpen] = useUiState(true, "open");
      const [q, setQ] = useUiState("", "q");
      const [flag, setFlag] = useUiState(true, "flag");
      return validateAndLowerNode(
        <Stack class="w-full h-full">
          <Container class="w-full p-4 bg-white dark:bg-[#090a0b]">
            <Column class="w-full gap-3">
              <KitButton variant="primary">Primary</KitButton>
              <KitButton variant="glass">Glass</KitButton>
              <KitButton variant="secondary">Secondary</KitButton>
              <KitButton variant="outline">Outline</KitButton>
              <KitButton variant="ghost">Ghost</KitButton>
              <KitButton variant="subtle">Subtle</KitButton>
              <KitButton variant="destructive">Destructive</KitButton>

              <KitBadge variant="default">Default</KitBadge>
              <KitBadge variant="glass">Glass</KitBadge>
              <KitBadge variant="secondary">Secondary</KitBadge>
              <KitBadge variant="accent">Accent</KitBadge>
              <KitBadge variant="info">Info</KitBadge>
              <KitBadge variant="success">Success</KitBadge>
              <KitBadge variant="warning">Warning</KitBadge>
              <KitBadge variant="destructive">Destructive</KitBadge>
              <KitBadge variant="outline">Outline</KitBadge>

              <KitKbd>Cmd+Shift+P</KitKbd>
              <KitAlert variant="default" title="Ready">
                <Text class="text-xs">Liquid Glass</Text>
              </KitAlert>
              <KitAlert variant="warning" title="Offline">
                <Text class="text-xs">Local cache active</Text>
              </KitAlert>

              <KitCard>
                <KitCardHeader>
                  <KitCardTitle>Document Settings</KitCardTitle>
                  <KitCardDescription>Editorial typography and contrast</KitCardDescription>
                </KitCardHeader>
                <KitCardContent>
                  <KitFormField label="Title" description="Markdown H1">
                    <KitInput value={q} onChange={setQ} placeholder="Untitled" />
                  </KitFormField>
                  <KitSwitch label="Spellcheck" checked={flag} onToggle={setFlag} />
                </KitCardContent>
              </KitCard>

              <KitToast variant="default" title="Saved" description="All changes persisted." />
              <KitToast variant="success" title="Synced" description="Cloud up to date." />
              <KitToast variant="warning" title="Quota" description="90% storage used." />
              <KitToast variant="destructive" title="Conflict" description="Merge required." />
              <KitToast variant="info" title="Update" description="v0.3 ready." />
            </Column>
          </Container>

          <KitDialog open={open} onClose={setOpen(false)} title="Preferences" description="Theme & fonts">
            <KitButton size="sm" onClick={setOpen(false)}>
              Apply
            </KitButton>
          </KitDialog>
        </Stack>,
      );
    });

    const report = auditIrTree(auditedTree, { level: "AA", checkDarkMode: true });
    assert.equal(
      report.errorCount,
      0,
      `Expected zero WCAG AA errors across @draki/gpui-kit, found:\n${report.findings
        .map((f) => `${f.rule} [${f.theme ?? "any"}] ${f.path}: ${f.message}`)
        .join("\n")}`,
    );

    // Caller dark:* overrides must take precedence without clobbering
    const overrides = runWithEvalContext({}, () =>
      validateAndLowerNode(
        <Column>
          <KitButton data-testid="ov-kbtn" variant="primary" className="dark:bg-[#123456] dark:text-[#fedcba]">
            Custom
          </KitButton>
          <KitBadge data-testid="ov-kbadge" variant="warning" className="dark:bg-[#223344] dark:text-[#aabbcc]">
            Custom Badge
          </KitBadge>
          <KitKbd data-testid="ov-kkbd" className="dark:bg-[#101820] dark:text-[#ffeebb]">
            Tab
          </KitKbd>
          <KitCard data-testid="ov-kcard" className="dark:bg-[#0b1320] dark:border-[#1e293b]">
            <KitCardContent>
              <KitInput data-testid="ov-kinput" defaultValue="x" className="dark:bg-[#050a14] dark:border-[#38bdf8]" />
            </KitCardContent>
          </KitCard>
          <KitToast data-testid="ov-ktoast" title="Custom Toast" className="dark:bg-[#111927] dark:text-[#e2e8f0]" />
        </Column>,
      ),
    );

    const kbtn = findByTestId(overrides, "ov-kbtn")!;
    assert.deepEqual(kbtn.dark?.props?.bg, { kind: "color", r: 0x12, g: 0x34, b: 0x56 });
    assert.deepEqual(kbtn.dark?.props?.color, { kind: "color", r: 0xfe, g: 0xdc, b: 0xba });

    const kbadge = findByTestId(overrides, "ov-kbadge")!;
    assert.deepEqual(kbadge.dark?.props?.bg, { kind: "color", r: 0x22, g: 0x33, b: 0x44 });
    assert.deepEqual(kbadge.dark?.props?.color, { kind: "color", r: 0xaa, g: 0xbb, b: 0xcc });

    const kkbd = findByTestId(overrides, "ov-kkbd")!;
    assert.deepEqual(kkbd.dark?.props?.bg, { kind: "color", r: 0x10, g: 0x18, b: 0x20 });
    assert.deepEqual(kkbd.dark?.props?.color, { kind: "color", r: 0xff, g: 0xee, b: 0xbb });
    const kkbdText = kkbd.children[0]?.kind === "node" ? kkbd.children[0].node : undefined;
    assert.equal(kkbdText?.dark?.props?.color, undefined);

    const kcard = findByTestId(overrides, "ov-kcard")!;
    assert.deepEqual(kcard.dark?.props?.bg, { kind: "color", r: 0x0b, g: 0x13, b: 0x20 });
    assert.deepEqual(kcard.dark?.props?.border_color, { kind: "color", r: 0x1e, g: 0x29, b: 0x3b });

    const kinput = findByTestId(overrides, "ov-kinput")!;
    assert.deepEqual(kinput.dark?.props?.bg, { kind: "color", r: 0x05, g: 0x0a, b: 0x14 });
    assert.deepEqual(kinput.dark?.props?.border_color, { kind: "color", r: 0x38, g: 0xbd, b: 0xf8 });

    const ktoast = findByTestId(overrides, "ov-ktoast")!;
    assert.deepEqual(ktoast.dark?.props?.bg, { kind: "color", r: 0x11, g: 0x19, b: 0x27 });
  });

  test("gates disabled states, emits focus rings, wires Escape/Arrow/Home/End/Enter navigation, and handles empty/uncontrolled edge cases in GPUI Rust", () => {
    const triggerExport = createContractAction<[]>("TriggerExport");
    const notifyTab = createContractAction<[string]>("NotifyKitTab");

    const { ir, decls, shortcuts } = runWithEvalContext({}, (ctx) => {
      const [focused] = useUiState(false, "focused");
      const [menuOpen, setMenuOpen] = useUiState(true, "menuOpen");
      const [cmdOpen, setCmdOpen] = useUiState(true, "cmdOpen");
      const [popOpen, setPopOpen] = useUiState(true, "popOpen");
      const [toastOpen, setToastOpen] = useUiState(true, "toastOpen");
      const [emptyRows] = useUiState([] as readonly string[], "emptyRows");

      const root = validateAndLowerNode(
        <Stack class="w-full h-full">
          <Column class="w-full gap-3">
            {/* Disabled & focus-ring controls */}
            <KitButton disabled focused={focused} onClick={triggerExport} data-testid="dis-kbtn">
              Export
            </KitButton>
            <KitSidebarItem href="/locked" disabled data-testid="dis-ksidebar">
              Locked
            </KitSidebarItem>
            <KitBreadcrumbItem href="/locked" disabled data-testid="dis-kcrumb">
              Locked Crumb
            </KitBreadcrumbItem>
            <KitInput defaultValue="locked" disabled focused={focused} onSubmit={triggerExport} data-testid="dis-kinput" />
            <KitSwitch defaultChecked disabled focused={focused} data-testid="dis-kswitch" />
            <KitCheckbox defaultChecked disabled focused={focused} data-testid="dis-kcb" />
            <KitSelect options={[]} emptyPlaceholder="No themes" disabled data-testid="empty-kselect" />
            <KitSlider defaultValue={20} disabled data-testid="dis-kslider" />

            {/* Keyboard-navigable Tabs & Accordion with disabled item skipping */}
            <KitTabs defaultValue="write" onValueChange={notifyTab}>
              <KitTabsList>
                <KitTabTrigger value="write" focused={focused} data-testid="ktab-write">
                  Write
                </KitTabTrigger>
                <KitTabTrigger value="locked" disabled onClick={triggerExport} data-testid="ktab-locked">
                  Locked
                </KitTabTrigger>
                <KitTabTrigger value="preview" data-testid="ktab-preview">
                  Preview
                </KitTabTrigger>
              </KitTabsList>
              <KitTabContent value="write">
                <Text>Write mode</Text>
              </KitTabContent>
            </KitTabs>

            <KitAccordion type="single" defaultValue="a1">
              <KitAccordionItem value="a1" title="Outline">
                <Text>Section 1</Text>
              </KitAccordionItem>
              <KitAccordionItem value="a-skip" title="Disabled" disabled>
                <Text>Skipped</Text>
              </KitAccordionItem>
              <KitAccordionItem value="a3" title="Backlinks">
                <Text>Section 3</Text>
              </KitAccordionItem>
            </KitAccordion>

            {/* Popover, DropdownMenu, Toast, Empty Table & Empty Command */}
            <KitPopover open={popOpen} onClose={setPopOpen(false)} triggerLabel="Info">
              <Text>Popover details</Text>
            </KitPopover>

            <KitDropdownMenu open={menuOpen} onClose={setMenuOpen(false)} triggerLabel="File">
              <KitDropdownMenuItem value="export" onSelect={triggerExport}>
                Export PDF
              </KitDropdownMenuItem>
              <KitDropdownMenuItem value="disabled-item" disabled onSelect={triggerExport}>
                Disabled
              </KitDropdownMenuItem>
              <KitDropdownMenuItem value="close">Close</KitDropdownMenuItem>
            </KitDropdownMenu>

            <KitToast open={toastOpen} onClose={setToastOpen(false)} title="Exported" />

            <KitTable
              rows={[]}
              columns={[{ header: "Doc", render: () => <Text>-</Text> }]}
              emptyText="No docs"
              data-testid="empty-ktable"
            />
            <KitDataTable
              rows={emptyRows}
              columns={[{ header: "Row", render: (r) => <Text>{r}</Text> }]}
              emptyText="Reactive empty"
              data-testid="reactive-ktable"
            />
            <KitCommand items={[]} keyboardNavigation={false} data-testid="empty-kcmd" />
            <KitTabs defaultValue="kv1" orientation="vertical">
              <KitTabsList data-testid="kit-vert-tabs">
                <KitTabTrigger value="kv1">One</KitTabTrigger>
                <KitTabTrigger value="kv2">Two</KitTabTrigger>
              </KitTabsList>
            </KitTabs>
          </Column>

          <KitAlertDialog
            defaultOpen
            destructive
            title="Delete Document"
            description="Cannot be undone."
            data-testid="kit-alert-dialog"
          />
          <KitSheet defaultOpen side="left" title="Left Drawer" data-testid="kit-left-sheet">
            <KitButton size="sm">Done</KitButton>
          </KitSheet>

          <KitCommandDialog
            open={cmdOpen}
            onClose={setCmdOpen(false)}
            items={[
              { value: "export-md", label: "Export Markdown", onSelect: triggerExport },
              { value: "skip-me", label: "Disabled Command", disabled: true },
              { value: "toggle-zen", label: "Toggle Zen Mode" },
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

    const disBtn = findByTestId(ir, "dis-kbtn")!;
    assert.equal(disBtn.props.on_press, undefined);
    assert.ok(disBtn.states?.disabled?.bg && disBtn.dark?.states?.disabled?.bg);
    const btnFocus = disBtn.data_styles?.find((r) => r.attr === "focused");
    assert.ok(btnFocus?.props?.shadow && btnFocus?.dark_props?.shadow);

    assert.equal(findByTestId(ir, "dis-ksidebar")?.tag, "GpuiButton");
    assert.equal(findByTestId(ir, "dis-kcrumb")?.tag, "Text");
    assert.equal(findByTestId(ir, "dis-kinput")?.props.on_submit, undefined);
    assert.equal(findByTestId(ir, "dis-kswitch")?.props.on_toggle, undefined);
    assert.equal(findByTestId(ir, "dis-kcb")?.props.on_toggle, undefined);
    assert.equal(findByTestId(ir, "dis-kslider")?.props.on_change, undefined);
    assert.equal(findByTestId(ir, "ktab-locked")?.props.on_press, undefined);

    const emptySelect = findByTestId(ir, "empty-kselect")!;
    assert.deepEqual(emptySelect.attrs?.["data-empty"], { kind: "boolean", value: true });
    assert.deepEqual(emptySelect.props.placeholder, { kind: "string", value: "No themes" });
    assert.deepEqual(findByTestId(ir, "empty-ktable")?.attrs?.["data-empty"], {
      kind: "boolean",
      value: true,
    });
    assert.deepEqual(findByTestId(ir, "empty-kcmd")?.attrs?.["data-empty"], {
      kind: "boolean",
      value: true,
    });
    assert.deepEqual(findByTestId(ir, "kit-vert-tabs")?.attrs?.["aria-orientation"], {
      kind: "string",
      value: "vertical",
    });
    assert.deepEqual(findByTestId(ir, "kit-alert-dialog")?.attrs?.role, {
      kind: "string",
      value: "alertdialog",
    });
    assert.deepEqual(findByTestId(ir, "kit-left-sheet")?.attrs?.role, {
      kind: "string",
      value: "dialog",
    });

    // Uncontrolled KitTabs + external onValueChange batches internal setter + external callback
    const previewTab = findByTestId(ir, "ktab-preview")!;
    assert.equal(previewTab.props.on_press?.kind, "combined_action");

    // Disabled items must be excluded from keyboard cyclic navigation
    const serializedShortcuts = JSON.stringify(shortcuts);
    assert.ok(!serializedShortcuts.includes("a-skip"));
    assert.ok(!serializedShortcuts.includes("disabled-item"));
    assert.ok(!serializedShortcuts.includes("skip-me"));

    const tree: AppIrTree = {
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
          viewFnName: "view_page_home",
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

    const rust = formatRustCode(generateGpuiAppRs(tree, "/virtual/out"));
    assert.ok(rust.includes("KeyCode::Escape"));
    assert.ok(rust.includes("KeyCode::ArrowRight"));
    assert.ok(rust.includes("KeyCode::ArrowDown"));
    assert.ok(rust.includes("KeyCode::Home"));
    assert.ok(rust.includes("KeyCode::End"));
    assert.ok(rust.includes("KeyCode::Enter"));
    assertValidRustSyntax(rust);
  });
});
