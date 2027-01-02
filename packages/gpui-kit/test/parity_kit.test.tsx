/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import {
  Column,
  Stack,
  StaticEvalError,
  Text,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type IrNode,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { formatRustCode, generateGpuiAppRs } from "@draki/gpui-core";
import { SidebarItem } from "../../ui/src/navigation.tsx";
import {
  GlassSidebar,
  GlassToolbar,
  KitAlert,
  KitAlertDialog,
  KitBadge,
  KitBreadcrumb,
  KitBreadcrumbItem,
  KitButton,
  KitCard,
  KitCardContent,
  KitCardDescription,
  KitCardFooter,
  KitCardHeader,
  KitCardTitle,
  KitDialog,
  KitInput,
  KitKbd,
  KitModal,
  KitResizableSplit,
  KitSheet,
  KitSidebarItem,
  KitSwitch,
  KitTabContent,
  KitTabTrigger,
  KitTabs,
  KitTabsList,
  KitTooltip,
  cn,
} from "../src/index.tsx";

function findTag(node: IrNode, tag: string): IrNode | undefined {
  if (node.tag === tag) return node;
  for (const child of node.children ?? []) {
    if (child.kind === "node") {
      const found = findTag(child.node, tag);
      if (found) return found;
    }
  }
  return undefined;
}

function collectTags(node: IrNode, tag: string, out: IrNode[] = []): IrNode[] {
  if (node.tag === tag) out.push(node);
  for (const child of node.children ?? []) {
    if (child.kind === "node") collectTags(child.node, tag, out);
  }
  return out;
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

describe("@draki/gpui-kit & @draki/ui parity (B-19, B-31, P0-04)", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("KitTabs manual branch sets role='tablist' and forwards data-*/aria-* props across all kit components", () => {
    const { ir, uiSidebarIr, decls, shortcuts } = runWithEvalContext({}, (ctx) => {
      const [tab, setTab] = useUiState("general", "tab");
      const [open, setOpen] = useUiState(true, "open");
      const lowered = validateAndLowerNode(
        <Column>
          <GlassToolbar windowDrag data-chrome="top">
            <Text>Titlebar</Text>
          </GlassToolbar>
          <KitTabs value={tab} onValueChange={setTab} data-tabs-root="settings">
            <KitTabsList data-testid="kit-tablist">
              <KitTabTrigger
                value="general"
                data-active={true}
                data-tab="general"
                aria-label="General Settings"
              >
                General
              </KitTabTrigger>
            </KitTabsList>
            <KitTabContent value="general" data-panel="general" aria-label="General Panel">
              <Text>General Content</Text>
            </KitTabContent>
          </KitTabs>
          <KitTabs data-manual="true">
            <KitTabTrigger value="manual" aria-label="Manual Tab">
              Manual
            </KitTabTrigger>
          </KitTabs>
          <KitSidebarItem active={true} data-nav="home" aria-label="Home Nav">
            Home
          </KitSidebarItem>
          <KitButton data-testid="save-btn" aria-label="Save">
            Save
          </KitButton>
          <KitBadge count={3} dot data-kind="status" aria-label="Ready Badge">
            Ready
          </KitBadge>
          <KitCard class="w-full" data-card="summary" aria-label="Summary Card">
            <KitCardHeader data-section="header">
              <Text>Header</Text>
            </KitCardHeader>
            <KitCardContent data-section="body">
              <Text>Body</Text>
            </KitCardContent>
          </KitCard>
          <KitResizableSplit id="split-v03" axis="horizontal" ratio={0.4} spacing={4} data-split="main">
            <Text>Left</Text>
            <Text>Right</Text>
          </KitResizableSplit>
          <KitDialog
            open={open}
            onClose={setOpen(false)}
            title="Confirm"
            data-modal="confirm"
            aria-label="Confirm Dialog"
          >
            <Text>Sure?</Text>
          </KitDialog>
        </Column>,
      );

      const uiSidebarLowered = validateAndLowerNode(
        <SidebarItem active={true} data-nav="home" aria-label="Home Nav">
          Home
        </SidebarItem>,
      );

      return {
        ir: lowered,
        uiSidebarIr: uiSidebarLowered,
        decls: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
      };
    });

    // KitTabs manual branch and KitTabsList both lower to GpuiTabBar with role="tablist" AND preserve data-manual!
    const tabBars = collectTags(ir, "GpuiTabBar");
    assert.equal(tabBars.length, 2);
    assert.ok(
      tabBars.every(
        (tb) => tb.attrs?.role?.kind === "string" && tb.attrs.role.value === "tablist",
      ),
    );
    assert.ok(
      tabBars.some(
        (tb) =>
          tb.attrs?.["data-testid"]?.kind === "string" &&
          tb.attrs["data-testid"].value === "kit-tablist",
      ),
    );
    assert.ok(
      tabBars.some(
        (tb) =>
          tb.attrs?.["data-manual"]?.kind === "string" &&
          tb.attrs["data-manual"].value === "true",
      ),
      "KitTabs manual branch must forward data-manual onto GpuiTabBar",
    );

    // Check forwarded data-* and aria-* on KitTabContent, KitCardHeader, KitCardContent, GlassToolbar, KitResizableSplit
    const containers = collectTags(ir, "Container");
    assert.ok(
      containers.some(
        (c) =>
          c.attrs?.["data-panel"]?.kind === "string" &&
          c.attrs?.["aria-label"]?.kind === "string",
      ),
      "KitTabContent must forward arbitrary data-* and aria-* onto Container",
    );

    const glassNodes = collectTags(ir, "GpuiGlass");
    assert.ok(
      glassNodes.some(
        (g) => g.attrs?.["data-chrome"]?.kind === "string" && g.attrs["data-chrome"].value === "top",
      ),
    );
    const rows = collectTags(ir, "Row");
    assert.ok(
      rows.some(
        (r) =>
          r.props.window_control_area?.kind === "string" &&
          r.props.window_control_area.value === "drag",
      ),
      "GlassToolbar windowDrag must lower to window_control_area='drag' on inner Row",
    );

    const splits = collectTags(ir, "GpuiResizable");
    assert.equal(splits.length, 1);
    assert.deepEqual(splits[0]!.props.ratio, { kind: "number", value: 0.4 });
    assert.deepEqual(splits[0]!.props.spacing, { kind: "number", value: 4 });
    assert.equal(splits[0]!.attrs?.["data-split"]?.kind, "string");

    // Check forwarded data-* and aria-* on KitTabTrigger
    const gpuiTabs = collectTags(ir, "GpuiTab");
    assert.equal(gpuiTabs.length, 2);
    assert.equal(gpuiTabs[0]!.attrs?.["data-tab"]?.kind, "string");
    assert.equal(gpuiTabs[0]!.attrs?.["aria-label"]?.kind, "string");

    // Check forwarded data-* and aria-* on KitSidebarItem / KitButton & @draki/ui SidebarItem parity
    const gpuiButtons = collectTags(ir, "GpuiButton");
    assert.ok(gpuiButtons.some((b) => b.attrs?.["data-nav"]?.kind === "string"));
    assert.ok(gpuiButtons.some((b) => b.attrs?.["data-testid"]?.kind === "string"));

    // Check forwarded data-* and aria-* on KitBadge (with count & dot), KitCard, KitCardHeader, KitDialog
    const badges = collectTags(ir, "GpuiBadge");
    assert.equal(badges.length, 1);
    assert.deepEqual(badges[0]!.props.count, { kind: "number", value: 3 });
    assert.deepEqual(badges[0]!.props.dot, { kind: "boolean", value: true });
    assert.equal(badges[0]!.attrs?.["data-kind"]?.kind, "string");
    assert.equal(badges[0]!.attrs?.["aria-label"]?.kind, "string");
    const surfaces = collectTags(ir, "GpuiSurface");
    assert.ok(
      surfaces.some(
        (s) =>
          s.attrs?.["data-card"]?.kind === "string" &&
          s.attrs?.["aria-label"]?.kind === "string",
      ),
    );
    const cols = collectTags(ir, "Column");
    assert.ok(cols.some((c) => c.attrs?.["data-tabs-root"]?.kind === "string"));
    assert.ok(cols.some((c) => c.attrs?.["data-section"]?.kind === "string"));
    assert.ok(
      cols.some(
        (c) =>
          c.attrs?.["data-modal"]?.kind === "string" &&
          c.attrs?.["aria-label"]?.kind === "string",
      ),
    );

    const uiNavBtn = findTag(uiSidebarIr, "Button");
    assert.ok(uiNavBtn);
    assert.equal(uiNavBtn.attrs?.["data-nav"]?.kind, "string");
    assert.equal(uiNavBtn.attrs?.["aria-label"]?.kind, "string");

    // Verify full GPUI Rust emission (including Escape shortcut) compiles syntactically
    const tree: AppIrTree = {
      appDir: "/tmp/app",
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
            root: ir,
            local_states: decls,
            shortcuts,
          },
        },
      ],
    };
    const code = formatRustCode(generateGpuiAppRs(tree, "/tmp/out"));
    assert.ok(code.includes("KeyCode::Escape"));
    assertValidRustSyntax(code);
  });

  test("wires Escape dismissal, non-collapsed Motion opacity, and width forwarding on KitDialog, KitAlertDialog, KitSheet, and KitModal (P0-04)", () => {
    const { ir, shortcuts, decls } = runWithEvalContext({}, (ctx) => {
      const [dlgOpen, setDlgOpen] = useUiState(true, "dlgOpen");
      const [alertOpen, setAlertOpen] = useUiState(true, "alertOpen");
      const [sheetOpen, setSheetOpen] = useUiState(true, "sheetOpen");
      const [modalOpen, setModalOpen] = useUiState(true, "modalOpen");
      const [done, setDone] = useUiState(false, "done");

      const root = validateAndLowerNode(
        <Stack class="w-full h-full">
          <KitDialog
            open={dlgOpen}
            onClose={setDlgOpen(false)}
            title="Export Project"
            className="max-w-2xl"
          >
            <Text>Export options</Text>
          </KitDialog>

          <KitAlertDialog
            open={alertOpen}
            onCancel={setAlertOpen(false)}
            onConfirm={setDone(true)}
            destructive
            title="Delete Note"
            description="Cannot be undone."
          />

          <KitSheet
            open={sheetOpen}
            onClose={setSheetOpen(false)}
            side="left"
            title="Outline"
            description="Document headings"
          >
            <Text>H1 Intro</Text>
          </KitSheet>

          <KitModal open={modalOpen} onClose={setModalOpen(false)}>
            <Text>Modal body</Text>
          </KitModal>

          <KitDialog open={false} onClose={setDlgOpen(false)} title="Closed" />
          <KitDialog
            open={dlgOpen}
            onClose={setDlgOpen(false)}
            closeOnEscape={false}
            title="Locked"
          />
        </Stack>,
      );

      return {
        ir: root,
        shortcuts: ctx.localStates.shortcuts,
        decls: ctx.localStates.decls,
      };
    });

    assert.equal(shortcuts.length, 4);
    for (const sc of shortcuts) {
      assert.equal(sc.keys.key, "Escape");
      assert.equal(sc.allow_in_input, true);
    }

    // KitDialog: non-collapsed initial opacity 0.01, w-full h-full backdrop, outer card max-w-2xl (672px)
    const dlgShow = ir.children[0]?.kind === "node" ? ir.children[0].node : undefined;
    assert.ok(dlgShow);
    const dlgMotion = findTag(dlgShow, "Motion");
    assert.ok(dlgMotion && dlgMotion.props.motion?.kind === "motion");
    assert.equal(dlgMotion.props.motion.initial.opacity, 0.01);

    const dlgContainers = collectTags(dlgShow, "Container");
    const backdrop = dlgContainers[0]!;
    const outerWrapper = dlgContainers[1]!;
    assert.deepEqual(backdrop.props.width, { kind: "length", mode: "fill" });
    assert.deepEqual(backdrop.props.height, { kind: "length", mode: "fill" });
    assert.equal(backdrop.dark?.props?.bg?.kind, "color");
    assert.deepEqual(outerWrapper.props.width, { kind: "length", mode: "fill" });
    assert.deepEqual(outerWrapper.props.max_width, { kind: "number", value: 672 });

    for (const side of ["right", "top", "bottom"] as const) {
      const sheetIr = validateAndLowerNode(
        <KitSheet open={true} side={side} title="Panel">
          <Text>Body</Text>
        </KitSheet>,
      );
      assert.equal(sheetIr.tag, "Show");
    }
    assert.throws(
      () => validateAndLowerNode(<KitSheet open={true} side={"middle" as "right"} />),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "KitSheet",
    );

    const tree: AppIrTree = {
      appDir: "/tmp/app",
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
            root: ir,
            local_states: decls,
            shortcuts,
          },
        },
      ],
    };
    const rust = formatRustCode(generateGpuiAppRs(tree, "/tmp/out"));
    assert.ok(rust.includes("KeyCode::Escape"));
    assertValidRustSyntax(rust);
  });

  test("cn, GlassSidebar border width, dark:active: variants, KitAlert/KitKbd/KitTooltip/KitSwitch, and KitCard* forwarding", () => {
    assert.equal(
      cn("px-2 py-1", ["px-4", false, null], { "bg-black": true, "bg-white": false }),
      "py-1 px-4 bg-black",
    );
    runWithEvalContext({}, () => {
      const [dynFlag] = useUiState(true, "dynFlag");
      assert.throws(
        () => cn("p-2", { "bg-black": dynFlag as unknown as boolean }),
        (err: unknown) => err instanceof StaticEvalError && err.message.includes("data-[attr]:*"),
      );
    });

    // GlassSidebar emits explicit border_width: 1 alongside light & dark border_color
    const sbIr = validateAndLowerNode(<GlassSidebar data-testid="glass-sb">Nav</GlassSidebar>);
    assert.deepEqual(sbIr.props.border_width, { kind: "number", value: 1 });
    assert.equal(sbIr.props.border_color?.kind, "color");
    assert.equal(sbIr.dark?.props?.border_color?.kind, "color");
    assert.deepEqual(sbIr.attrs?.["data-testid"], { kind: "string", value: "glass-sb" });

    // KitButton variants populate both light pressed and dark pressed styles
    for (const variant of [
      "primary",
      "glass",
      "secondary",
      "outline",
      "ghost",
      "subtle",
      "destructive",
    ] as const) {
      const btnIr = validateAndLowerNode(<KitButton variant={variant}>Tap</KitButton>);
      assert.ok(
        btnIr.states?.pressed?.bg,
        `KitButton variant="${variant}" missing light active bg`,
      );
      assert.ok(
        btnIr.dark?.states?.pressed?.bg,
        `KitButton variant="${variant}" missing dark active bg`,
      );
    }

    // KitBadge secondary/info, KitAlert variants, KitKbd, KitTooltip, KitSwitch defaults & KitCard* forwarding
    const ir = runWithEvalContext({}, () => {
      const [query, setQuery] = useUiState("", "query");
      const [flag, setFlag] = useUiState(true, "flag");
      return validateAndLowerNode(
        <Column>
          <KitBadge variant="secondary" class="px-3">Secondary</KitBadge>
          <KitBadge variant="info">Info</KitBadge>
          <KitAlert variant="warning" title="Sync Warning" data-testid="kit-alert">
            <Text>Offline cache active</Text>
          </KitAlert>
          <KitSwitch
            label="Sync"
            checked={flag}
            onToggle={setFlag}
            class="w-full"
            data-testid="kit-switch"
          />
          <KitInput
            value={query}
            onChange={setQuery}
            data-testid="kit-input"
            aria-label="Search"
          />
          <KitCard data-testid="kit-card">
            <KitCardHeader data-testid="kit-card-header">
              <KitCardTitle data-testid="kit-card-title">Title</KitCardTitle>
              <KitCardDescription data-testid="kit-card-desc">Desc</KitCardDescription>
            </KitCardHeader>
            <KitCardContent data-testid="kit-card-content">
              <KitKbd data-testid="kit-kbd">Cmd+K</KitKbd>
            </KitCardContent>
            <KitCardFooter data-testid="kit-card-footer">
              <KitTooltip content="Quick Command">
                <KitButton size="sm">Run</KitButton>
              </KitTooltip>
            </KitCardFooter>
          </KitCard>
          <KitBreadcrumb data-testid="kit-crumb">
            <KitBreadcrumbItem current>README.md</KitBreadcrumbItem>
          </KitBreadcrumb>
        </Column>,
      );
    });

    const swNode = ir.children[3]?.kind === "node" ? ir.children[3].node : undefined;
    assert.equal(swNode?.tag, "GpuiSwitch");
    assert.equal(swNode?.props.bg?.kind, "color");
    assert.equal(swNode?.dark?.props?.bg?.kind, "color");
    assert.deepEqual(swNode?.props.width, { kind: "length", mode: "fill" });
    assert.deepEqual(swNode?.attrs?.["data-testid"], { kind: "string", value: "kit-switch" });

    const seenTestIds = new Set<string>();
    const walkTestIds = (n: IrNode) => {
      const tid = n.attrs?.["data-testid"];
      if (tid?.kind === "string") seenTestIds.add(tid.value);
      for (const ch of n.children) {
        if (ch.kind === "node") walkTestIds(ch.node);
      }
    };
    walkTestIds(ir);
    for (const expected of [
      "kit-alert",
      "kit-switch",
      "kit-input",
      "kit-card",
      "kit-card-header",
      "kit-card-title",
      "kit-card-desc",
      "kit-card-content",
      "kit-kbd",
      "kit-card-footer",
      "kit-crumb",
    ]) {
      assert.ok(seenTestIds.has(expected), `expected forwarded data-testid="${expected}"`);
    }

    const crumbRow = ir.children[6]?.kind === "node" ? ir.children[6].node : undefined;
    const activeCrumb = crumbRow?.children[0]?.kind === "node" ? crumbRow.children[0].node : undefined;
    assert.deepEqual(activeCrumb?.attrs?.["aria-current"], { kind: "string", value: "page" });
  });
});
