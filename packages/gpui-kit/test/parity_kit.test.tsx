/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import {
  Column,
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
  KitBadge,
  KitButton,
  KitCard,
  KitDialog,
  KitSidebarItem,
  KitTabContent,
  KitTabTrigger,
  KitTabs,
  KitTabsList,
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

describe("@draki/gpui-kit & @draki/ui parity (B-19, B-31)", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("KitTabs manual branch sets role='tablist' and KitTabTrigger/KitSidebarItem/SidebarItem forward data-* & aria-* props", () => {
    const { ir, uiSidebarIr, decls } = runWithEvalContext({}, (ctx) => {
      const [tab, setTab] = useUiState("general", "tab");
      const [open] = useUiState(true, "open");
      const lowered = validateAndLowerNode(
        <Column>
          <KitTabs value={tab} onValueChange={setTab}>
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
            <KitTabContent value="general">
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
          <KitBadge data-kind="status" aria-label="Ready Badge">
            Ready
          </KitBadge>
          <KitCard data-card="summary" aria-label="Summary Card">
            <Text>Body</Text>
          </KitCard>
          <KitDialog open={open} title="Confirm" data-modal="confirm" aria-label="Confirm Dialog">
            <Text>Sure?</Text>
          </KitDialog>
        </Column>,
      );

      const uiSidebarLowered = validateAndLowerNode(
        <SidebarItem active={true} data-nav="home" aria-label="Home Nav">
          Home
        </SidebarItem>,
      );

      return { ir: lowered, uiSidebarIr: uiSidebarLowered, decls: ctx.localStates.decls };
    });

    // KitTabs manual branch and KitTabsList both lower to GpuiTabBar with role="tablist"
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

    // Check forwarded data-* and aria-* on KitTabTrigger
    const gpuiTabs = collectTags(ir, "GpuiTab");
    assert.equal(gpuiTabs.length, 2);
    assert.equal(gpuiTabs[0].attrs?.["data-tab"]?.kind, "string");
    assert.equal(gpuiTabs[0].attrs?.["aria-label"]?.kind, "string");

    // Check forwarded data-* and aria-* on KitSidebarItem / KitButton & @draki/ui SidebarItem parity
    const gpuiButtons = collectTags(ir, "GpuiButton");
    assert.ok(gpuiButtons.some((b) => b.attrs?.["data-nav"]?.kind === "string"));
    assert.ok(gpuiButtons.some((b) => b.attrs?.["data-testid"]?.kind === "string"));

    // Check forwarded data-* and aria-* on KitBadge, KitCard, KitDialog
    const badges = collectTags(ir, "GpuiBadge");
    assert.equal(badges.length, 1);
    assert.equal(badges[0].attrs?.["data-kind"]?.kind, "string");
    assert.equal(badges[0].attrs?.["aria-label"]?.kind, "string");
    const surfaces = collectTags(ir, "GpuiSurface");
    assert.ok(surfaces.some((s) => s.attrs?.["data-card"]?.kind === "string" && s.attrs?.["aria-label"]?.kind === "string"));
    const cols = collectTags(ir, "Column");
    assert.ok(cols.some((c) => c.attrs?.["data-modal"]?.kind === "string" && c.attrs?.["aria-label"]?.kind === "string"));

    const uiNavBtn = findTag(uiSidebarIr, "Button");
    assert.ok(uiNavBtn);
    assert.equal(uiNavBtn.attrs?.["data-nav"]?.kind, "string");
    assert.equal(uiNavBtn.attrs?.["aria-label"]?.kind, "string");

    // Verify full GPUI Rust emission compiles syntactically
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
          },
        },
      ],
    };
    const code = formatRustCode(generateGpuiAppRs(tree, "/tmp/out"));
    assertValidRustSyntax(code);
  });
});
