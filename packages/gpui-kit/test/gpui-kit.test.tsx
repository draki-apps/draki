/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import {
  Column,
  Row,
  Spacer,
  Stack,
  Text,
  createContractAction,
  createContractModelProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  useMarkdown,
  useTextEditor,
  useTheme,
  useUiState,
  validateAndLowerNode,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { formatRustCode, generateGpuiAppRs } from "@draki/gpui-core";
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
  KitDialog,
  KitDivider,
  KitInput,
  KitMarkdownEditor,
  KitMarkdownView,
  KitResizableSplit,
  KitSidebarItem,
  KitSwitch,
  KitTabContent,
  KitTabTrigger,
  KitTabs,
  KitTabsList,
} from "../src/index.tsx";

describe("@draki/gpui-kit Liquid Glass + Typora component kit", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("lowers and emits all GPUI Kit glass, navigation, control, surface, and markdown components", () => {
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
                  <KitTabTrigger active={mode.eq("preview")} onClick={setMode("preview")}>
                    Preview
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
                  <KitSidebarItem onClick={setMode("preview")}>
                    architecture.md
                  </KitSidebarItem>
                  <Spacer />
                  <KitSwitch label="Auto Save" checked={autoSave} onToggle={setAutoSave} />
                </Column>
              </GlassSidebar>

              <KitResizableSplit id="editor-preview-split" axis="horizontal">
                <KitMarkdownEditor content={editor} syncPreview={preview} />
                <KitMarkdownView items={preview} />
              </KitResizableSplit>
            </Row>

            <GlassStatusBar>
              <KitBadge variant="success">Saved</KitBadge>
              <KitBadge variant="glass">Markdown</KitBadge>
              <Spacer />
              <Text class="text-xs text-zinc-500">GPUI 0.3</Text>
            </GlassStatusBar>
          </Column>

          <KitDialog
            open={dialogOpen}
            onClose={setDialogOpen(false)}
            title="Create Note"
            description="Start a new Markdown document."
            footer={
              <Row class="gap-2">
                <KitButton variant="subtle" size="sm" onClick={setDialogOpen(false)}>
                  Cancel
                </KitButton>
                <KitButton variant="destructive" size="sm" onClick={setDialogOpen(false)}>
                  Discard
                </KitButton>
              </Row>
            }
          >
            <KitCard>
              <KitCardHeader>
                <KitCardTitle>Document Name</KitCardTitle>
                <KitCardDescription>Stored as UTF-8 Markdown</KitCardDescription>
              </KitCardHeader>
              <KitCardContent>
                <KitInput value={query} onChange={setQuery} placeholder="untitled.md" />
              </KitCardContent>
              <KitCardFooter>
                <KitBadge variant="accent">UTF-8</KitBadge>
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

    assert.equal(pageIr.root.tag, "Stack");
    assert.equal(pageIr.root.children.length, 2);

    const rust = generateGpuiAppRs(
      {
        appDir: "/tmp/gpui-kit-test/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/gpui-kit-test/app/page.tsx",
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
      "/tmp/gpui-kit-test/src/generated",
    );

    assert.ok(rust.includes('gpui_component::h_resizable("editor-preview-split")'));
    assert.ok(rust.includes("gpui_component::input::Input::new"));
    assert.ok(rust.includes("gpui_component::input::Textarea::new"));
    assert.ok(rust.includes("gpui_component::switch::Switch::new"));
    assert.ok(rust.includes("gpui_component::separator::Separator::horizontal()"));
    assert.ok(rust.includes("draki_gpui_core::render_markdown"));
    assert.ok(rust.includes("draki_gpui_core::rgba_f32("));
    assert.ok(rust.includes("if state.sidebar_collapsed { gpui::div().into_any_element() }"));
    assert.ok(rust.includes("if state.dialog_open {"));
    assert.ok(rust.includes('"Create Note"'));
    assert.ok(rust.includes('"Start a new Markdown document."'));
    assert.ok(rust.includes('"Document Name"'));
    assert.ok(rust.includes('"Workspace"'));
    assert.ok(rust.includes('"Saved"'));
  });

  test("preserves dynamic data-[active]: rules on KitTabTrigger, KitSidebarItem, KitButton, and KitBadge", () => {
    const model = createContractModelProxy<{
      dirty: boolean;
      is_split(): boolean;
    }>({ getters: { is_split: {} } });
    const setMode = createContractAction<[string]>("SetMode");

    const ir = validateAndLowerNode(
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
      </Column>,
    );

    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 4);

    const tabs = ir.children[0];
    assert.equal(tabs?.kind, "node");
    if (tabs?.kind === "node") {
      assert.equal(tabs.node.tag, "GpuiTabBar");
      const trigger = tabs.node.children[0];
      assert.equal(trigger?.kind, "node");
      if (trigger?.kind === "node") {
        assert.equal(trigger.node.tag, "GpuiTab");
        const rule = trigger.node.data_styles?.find((r) => r.attr === "active");
        assert.ok(rule, "KitTabTrigger must preserve data-[active] rule");
        assert.equal(rule.cond.kind, "expr");
        assert.ok(rule.props?.bg && rule.dark_props?.bg);
      }
    }

    const sidebar = ir.children[1];
    assert.equal(sidebar?.kind, "node");
    if (sidebar?.kind === "node") {
      const rule = sidebar.node.data_styles?.find((r) => r.attr === "active");
      assert.ok(rule, "KitSidebarItem must preserve data-[active] rule");
      assert.equal(rule.cond.kind, "expr");
      assert.ok(rule.props?.bg && rule.dark_props?.bg);
    }

    const button = ir.children[2];
    assert.equal(button?.kind, "node");
    if (button?.kind === "node") {
      const rule = button.node.data_styles?.find((r) => r.attr === "active");
      assert.ok(rule, "KitButton must preserve data-[active] rule");
      assert.deepEqual(rule.cond, { kind: "state", path: ["dirty"], source: "data" });
      assert.ok(rule.props?.bg && rule.props?.color);
    }

    const badge = ir.children[3];
    assert.equal(badge?.kind, "node");
    if (badge?.kind === "node") {
      const rule = badge.node.data_styles?.find((r) => r.attr === "dirty");
      assert.ok(rule, "KitBadge must preserve data-[dirty] rule");
      assert.deepEqual(rule.cond, { kind: "state", path: ["dirty"], source: "data" });
      assert.ok(rule.props?.bg && rule.props?.color);
    }
  });

  test("lowers router href branches, right sidebar, vertical divider, and minimal dialog", () => {
    const ir = validateAndLowerNode(
      <Column class="w-full h-full">
        <GlassSidebar side="right">
          <KitSidebarItem href="/settings">Settings</KitSidebarItem>
        </GlassSidebar>
        <KitBreadcrumb>
          <KitBreadcrumbItem href="/settings">Settings</KitBreadcrumbItem>
        </KitBreadcrumb>
        <KitDivider orientation="vertical" thickness={2} />
        <KitDialog open={false} title="Confirm">
          <Text>Body only</Text>
        </KitDialog>
      </Column>,
    );

    const sidebar = ir.children[0];
    assert.equal(sidebar?.kind, "node");
    if (sidebar?.kind === "node") {
      assert.deepEqual(sidebar.node.props.side, { kind: "string", value: "right" });
      const col = sidebar.node.children[0];
      assert.equal(col?.kind, "node");
      if (col?.kind === "node") {
        const link = col.node.children[0];
        assert.equal(link?.kind, "node");
        if (link?.kind === "node") assert.equal(link.node.tag, "Link");
      }
    }

    const crumbRow = ir.children[1];
    assert.equal(crumbRow?.kind, "node");
    if (crumbRow?.kind === "node") {
      const link = crumbRow.node.children[0];
      assert.equal(link?.kind, "node");
      if (link?.kind === "node") assert.equal(link.node.tag, "Link");
    }

    const divider = ir.children[2];
    assert.equal(divider?.kind, "node");
    if (divider?.kind === "node") {
      assert.deepEqual(divider.node.props.orientation, { kind: "string", value: "vertical" });
      assert.deepEqual(divider.node.props.thickness, { kind: "number", value: 2 });
    }
  });

  test("supports Context-aware KitTabs / KitTabTrigger / KitTabContent and emits valid GPUI Rust", () => {
    const pageIr = runWithEvalContext({}, (ctx) => {
      const root = validateAndLowerNode(
        <Column class="w-full gap-4">
          <KitTabs defaultValue="write">
            <KitTabsList>
              <KitTabTrigger value="write" data-testid="kit-write">
                Write
              </KitTabTrigger>
              <KitTabTrigger value="preview" data-testid="kit-preview">
                Preview
              </KitTabTrigger>
            </KitTabsList>
            <KitTabContent value="write">
              <Text>Editor Pane</Text>
            </KitTabContent>
            <KitTabContent value="preview">
              <Text>Preview Pane</Text>
            </KitTabContent>
          </KitTabs>

          <KitTabs defaultValue="a">
            <KitTabTrigger value="a">A</KitTabTrigger>
            <KitTabTrigger value="b">B</KitTabTrigger>
            <KitTabContent value="a">
              <Text>Tab A Body</Text>
            </KitTabContent>
          </KitTabs>
        </Column>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    assert.equal(pageIr.local_states.length, 2);
    assert.notEqual(pageIr.local_states[0]!.id, pageIr.local_states[1]!.id);

    const rust = formatRustCode(
      generateGpuiAppRs(
        {
          appDir: "/tmp/gpui-kit-ctx/app",
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: "/tmp/gpui-kit-ctx/app/page.tsx",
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
        "/tmp/gpui-kit-ctx/src/generated",
      ),
    );
    assert.ok(rust.includes('"Editor Pane"'));
    assert.ok(rust.includes('"Preview Pane"'));
    assert.ok(rust.includes('"Tab A Body"'));

    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <KitTabContent value="orphan">
              <Text>Orphan</Text>
            </KitTabContent>,
          ),
        ),
      /must be rendered inside <KitTabs/,
    );

    // Multiple KitTabs instances receive distinct auto-generated IDs via useId()
    const multiTabsIr = runWithEvalContext({}, () =>
      validateAndLowerNode(
        <Column>
          <KitTabs defaultValue="a">
            <KitTabTrigger value="a">A</KitTabTrigger>
          </KitTabs>
          <KitTabs defaultValue="x">
            <KitTabTrigger value="x">X</KitTabTrigger>
          </KitTabs>
        </Column>,
      ),
    );
    const barIds = multiTabsIr.children
      .map((c) => (c.kind === "node" && c.node.props.id?.kind === "string" ? c.node.props.id.value : ""))
      .filter(Boolean);
    assert.equal(barIds.length, 2);
    assert.notEqual(barIds[0], barIds[1]);
  });

  test("forwards onFocus and onBlur on KitInput through GpuiInput into ensure_input_with_events", () => {
    const pageIr = runWithEvalContext({}, (ctx) => {
      const [query, setQuery] = useUiState("", "query");
      const [_focused, setFocused] = useUiState(false, "focused");
      const root = validateAndLowerNode(
        <Column class="w-full p-2">
          <KitInput
            id="kit-search"
            value={query}
            onChange={setQuery}
            onFocus={setFocused(true)}
            onBlur={setFocused(false)}
            placeholder="Search..."
          />
        </Column>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const inputNode = pageIr.root.children[0];
    assert.equal(inputNode?.kind, "node");
    if (inputNode?.kind === "node") {
      assert.equal(inputNode.node.tag, "GpuiInput");
      assert.equal(inputNode.node.props.on_focus?.kind, "local_action");
      assert.equal(inputNode.node.props.on_blur?.kind, "local_action");
    }

    const rust = generateGpuiAppRs(
      {
        appDir: "/tmp/gpui-kit-focus/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/gpui-kit-focus/app/page.tsx",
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
      "/tmp/gpui-kit-focus/src/generated",
    );
    assert.ok(
      rust.includes('inputs.ensure_input_with_events("page_home_kit-search", Some("kit-search")'),
    );
  });
});
