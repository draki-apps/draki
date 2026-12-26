/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import {
  Column,
  StaticEvalError,
  Text,
  createContractAction,
  createStateProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import {
  GpuiBadge,
  GpuiButton,
  GpuiGlass,
  GpuiInput,
  GpuiMarkdown,
  GpuiResizable,
  GpuiSidebar,
  GpuiSurface,
  GpuiSwitch,
  GpuiTab,
  GpuiTabBar,
  emitGpuiNode,
  generateGpuiAppRs,
} from "../src/index.ts";
import { ViewIdCounter } from "../src/emit.ts";

describe("@draki/gpui-core GPUI-specific primitives", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("validates, lowers, and emits all GPUI primitives into valid GPUI 0.3 / gpui-component 1.1 Rust", () => {
    const state = createStateProxy<{
      query: string;
      markdown: string;
      darkGlass: boolean;
      collapsed: boolean;
      activeTab: string;
    }>();
    const onQuery = createContractAction<[string]>("SetQuery", { payload: true });
    const onToggle = createContractAction<[boolean]>("SetDarkGlass", { payload: true });
    const onTab = createContractAction<[string]>("SetTab");
    const onSave = createContractAction("Save");

    const raw = (
      <GpuiSurface variant="canvas" class="w-full h-full">
        <GpuiResizable axis="horizontal" id="workspace-split">
          <GpuiSidebar collapsed={state.collapsed} class="w-64 p-3">
            <GpuiInput
              id="search-box"
              value={state.query}
              onChange={onQuery}
              placeholder="Filter notes..."
              cleanable
            />
            <GpuiSwitch
              id="glass-toggle"
              label="Frosted Chrome"
              checked={state.darkGlass}
              onToggle={onToggle}
            />
          </GpuiSidebar>

          <GpuiGlass variant="chrome" class="w-full p-4 rounded-2xl">
            <GpuiTabBar variant="segmented" class="p-1 gap-1 rounded-full">
              <GpuiTab
                data-active={state.activeTab}
                class="px-3 py-1 rounded-full data-[active=write]:bg-white"
                onClick={onTab("write")}
              >
                Write
              </GpuiTab>
              <GpuiTab onClick={onTab("preview")}>Preview</GpuiTab>
            </GpuiTabBar>

            <GpuiBadge variant="accent" class="px-2 py-0.5 text-xs">
              Synced
            </GpuiBadge>

            <GpuiButton variant="primary" compact onClick={onSave}>
              Save
            </GpuiButton>

            <GpuiMarkdown id="doc-preview" source={state.markdown} selectable />
          </GpuiGlass>
        </GpuiResizable>
      </GpuiSurface>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "GpuiSurface");

    const rust = emitGpuiNode(ir, {
      mode: {
        kind: "routed_page",
        pages: [{ segments: [], variantName: "Home" }],
        msgPath: "page_home_msg::Message",
        appMsgVariant: "PageHome",
      },
      idCounter: new ViewIdCounter(),
    });

    assert.ok(rust.includes("draki_gpui_core::rgb_u8(20, 21, 26)"));
    assert.ok(rust.includes('gpui_component::h_resizable("workspace-split")'));
    assert.ok(rust.includes("gpui_component::resizable_panel()"));
    assert.ok(rust.includes("if state.collapsed { gpui::div().into_any_element() }"));
    assert.ok(rust.includes(".border_r(gpui::px(1.0_f32))"));
    assert.ok(rust.includes('inputs.ensure_input("search-box"'));
    assert.ok(rust.includes(".cleanable(true)"));
    assert.ok(rust.includes("page_home_msg::Message::SetQuery(val)"));
    assert.ok(
      rust.includes(
        'gpui_component::switch::Switch::new("glass-toggle").checked(state.dark_glass).label("Frosted Chrome")',
      ),
    );
    assert.ok(rust.includes("page_home_msg::Message::SetDarkGlass(*checked)"));
    assert.ok(rust.includes("draki_gpui_core::rgba_f32(28, 30, 36, 0.72_f32)"));
    assert.ok(rust.includes('AsRef::<str>::as_ref(&state.active_tab) == "write"'));
    assert.ok(rust.includes('page_home_msg::Message::SetTab("write".to_string())'));
    assert.ok(rust.includes('.rounded_full().child("Synced")'));
    assert.ok(rust.includes("gpui_component::button::Button::new("));
    assert.ok(rust.includes(".primary().compact()"));
    assert.ok(rust.includes('.label("Save")'));
    assert.ok(rust.includes("page_home_msg::Message::Save"));
    assert.ok(rust.includes('draki_gpui_core::render_markdown("doc-preview"'));
    assert.ok(rust.includes(".selectable(true)"));
  });

  test("rejects widget children inside leaf GPUI primitives", () => {
    const state = createStateProxy<{ query: string; checked: boolean }>();

    const cases: Array<[string, () => unknown]> = [
      [
        "GpuiInput",
        () =>
          validateAndLowerNode(
            <GpuiInput value={state.query}>
              <Text>Invalid child</Text>
            </GpuiInput>,
          ),
      ],
      [
        "GpuiSwitch",
        () =>
          validateAndLowerNode(
            <GpuiSwitch checked={state.checked}>
              <Text>Invalid child</Text>
            </GpuiSwitch>,
          ),
      ],
      [
        "GpuiMarkdown",
        () =>
          validateAndLowerNode(
            <GpuiMarkdown source="# Hello">
              <Text>Invalid child</Text>
            </GpuiMarkdown>,
          ),
      ],
    ];

    for (const [tag, run] of cases) {
      assert.throws(
        run,
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === tag &&
          /cannot contain nested widget node/.test(err.message),
        `expected leaf child rejection for <${tag}>`,
      );
    }
  });

  test("lowers and emits useUiState bindings across GPUI input, switch, and markdown", () => {
    const pageIr = runWithEvalContext({}, (ctx) => {
      const [md, setMd] = useUiState("# Hello GPUI", "md");
      const [enabled, setEnabled] = useUiState(true, "enabled");
      const root = validateAndLowerNode(
        <Column class="gap-3">
          <GpuiInput value={md} onChange={setMd} placeholder="Title" />
          <GpuiSwitch checked={enabled} onToggle={setEnabled} label="Live" />
          <GpuiMarkdown source={md} />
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

    const rust = generateGpuiAppRs(
      {
        appDir: "/tmp/gpui-prim/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/gpui-prim/app/page.tsx",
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
      "/tmp/gpui-prim/src/generated",
    );

    assert.ok(rust.includes("pub md: String,"));
    assert.ok(rust.includes("pub enabled: bool,"));
    assert.ok(rust.includes("SetMd(String)"));
    assert.ok(rust.includes("SetEnabled(bool)"));
    assert.ok(rust.includes("draki_gpui_core::render_markdown("));
  });

  test("emits glass/disabled GpuiButton div fallback, vertical resizable, right sidebar, and rejects unknown tags", () => {
    const onSave = createContractAction("Save");
    const ir = validateAndLowerNode(
      <GpuiResizable axis="vertical" id="v-split">
        <GpuiSidebar side="right">
          <GpuiButton variant="glass" disabled={true} onClick={onSave}>
            Locked
          </GpuiButton>
        </GpuiSidebar>
      </GpuiResizable>,
    );
    const rust = emitGpuiNode(ir, {
      mode: {
        kind: "routed_page",
        pages: [{ segments: [], variantName: "Home" }],
        msgPath: "page_home_msg::Message",
        appMsgVariant: "PageHome",
      },
      idCounter: new ViewIdCounter(),
    });

    assert.ok(rust.includes('gpui_component::v_resizable("v-split")'));
    assert.ok(rust.includes(".border_l(gpui::px(1.0_f32))"));
    assert.ok(!rust.includes("gpui_component::button::Button::new"));
    assert.ok(!rust.includes(".on_click("));

    assert.throws(
      () =>
        emitGpuiNode(
          { tag: "UnknownWidget", props: {}, children: [] },
          { mode: { kind: "routed_page", pages: [] } },
        ),
      (err) => err instanceof StaticEvalError && err.tag === "UnknownWidget",
    );
  });
});
