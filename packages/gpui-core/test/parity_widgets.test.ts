import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Checkbox,
  Column,
  ComboBox,
  Container,
  MouseArea,
  Opaque,
  Show,
  Slider,
  Stack,
  Switch,
  Text,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type IrDocument,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { GpuiTab, GpuiTabBar, formatRustCode, generateGpuiAppRs } from "../src/index.ts";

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

function emitSingleGpuiPage(doc: IrDocument): string {
  const tree: AppIrTree = {
    appDir: "/tmp/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: doc.source,
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: [],
        ir: doc,
      },
    ],
  };
  const code = formatRustCode(generateGpuiAppRs(tree, "/tmp/out"));
  assertValidRustSyntax(code);
  return code;
}

describe("@draki/gpui-core widget, chart & interaction parity (B-15..B-19, B-33, B-37)", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("B-15: Opaque occludes hover and stops Left/Right/Middle mouse down & scroll propagation", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const root = validateAndLowerNode(
        jsx(Opaque, {
          children: jsx(Text, { children: "Modal Backdrop" }),
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        root,
        local_states: ctx.localStates.decls,
      } satisfies IrDocument;
    });

    const code = emitSingleGpuiPage(evalRes);
    assert.match(code, /\.occlude\(\)/);
    assert.match(code, /\.on_mouse_down\(gpui::MouseButton::Left, \|_, _, cx\| cx\.stop_propagation\(\)\)/);
    assert.match(code, /\.on_mouse_down\(gpui::MouseButton::Right, \|_, _, cx\| cx\.stop_propagation\(\)\)/);
    assert.match(code, /\.on_mouse_down\(gpui::MouseButton::Middle, \|_, _, cx\| cx\.stop_propagation\(\)\)/);
    assert.match(code, /\.on_scroll\(\|_, _, cx\| cx\.stop_propagation\(\)\)/);
  });

  test("B-16: MouseArea wires onRelease, double-click (click_count >= 2), and right/middle stop_propagation", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [clicks, setClicks] = useUiState(0, "clicks");
      const [released, setReleased] = useUiState(false, "released");
      const [dbl, setDbl] = useUiState(false, "dbl");
      const [right, setRight] = useUiState(false, "right");
      const [mid, setMid] = useUiState(false, "mid");
      const root = validateAndLowerNode(
        jsx(MouseArea, {
          onPress: setClicks(clicks),
          onRelease: setReleased(true),
          onDoubleClick: setDbl(true),
          onRightPress: setRight(true),
          onMiddlePress: setMid(true),
          children: jsx(Text, { children: "Target" }),
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        root,
        local_states: ctx.localStates.decls,
      } satisfies IrDocument;
    });

    const code = emitSingleGpuiPage(evalRes);
    assert.match(code, /\.on_mouse_down\(\s*gpui::MouseButton::Left,/);
    assert.match(code, /if ev\.click_count >= 2/);
    assert.match(code, /\.on_mouse_up\(\s*gpui::MouseButton::Left,/);
    assert.match(
      code,
      /\.on_mouse_down\(\s*gpui::MouseButton::Right,[\s\S]*?cx\.stop_propagation\(\);/,
    );
    assert.match(
      code,
      /\.on_mouse_down\(\s*gpui::MouseButton::Middle,[\s\S]*?cx\.stop_propagation\(\);/,
    );
  });

  test("B-17 & B-29: Slider wraps DrakiSlider and ComboBox wires ensure_select_with_query", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [vol, setVol] = useUiState(40, "vol");
      const [locked] = useUiState(false, "locked");
      const [choice, setChoice] = useUiState("", "choice");
      const [query, setQuery] = useUiState("", "query");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Slider, {
              value: vol,
              disabled: locked,
              min: 0,
              max: 100,
              step: 5,
              onChange: setVol,
            }),
            jsx(ComboBox, {
              value: choice,
              options: ["Japan", "Canada"],
              onSelect: setChoice,
              onQueryChange: setQuery,
            }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        root,
        local_states: ctx.localStates.decls,
      } satisfies IrDocument;
    });

    const code = emitSingleGpuiPage(evalRes);
    assert.match(code, /draki_gpui_core::widgets::DrakiSlider::new\(/);
    assert.match(code, /ensure_select_with_query\(/);
  });

  test("B-18 & B-33: Stack keeps Show fallback / .branch(a, b) chains and Markdown supports dynamic content & omitted onLinkClick", () => {
    const stackEval = runWithEvalContext({}, (ctx) => {
      const [open] = useUiState(false, "open");
      const [secondary] = useUiState(true, "secondary");
      const root = validateAndLowerNode(
        jsxs(Stack, {
          children: [
            jsx(Container, { class: "w-40 h-20" }),
            jsx(Show, {
              when: open,
              fallback: jsx(Text, { children: "Overlay Fallback" }),
              children: jsx(Text, { children: "Overlay Active" }),
            }),
            open.branch(
              jsx(Text, { children: "Branch Primary" }),
              secondary.branch(
                jsx(Text, { children: "Branch Secondary" }),
                jsx(Text, { children: "Branch Else" }),
              ),
            ),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        root,
        local_states: ctx.localStates.decls,
      } satisfies IrDocument;
    });

    const stackCode = emitSingleGpuiPage(stackEval);
    assert.match(stackCode, /"Overlay Fallback"/);
    assert.match(stackCode, /"Overlay Active"/);
    assert.match(stackCode, /"Branch Primary"/);
    assert.match(stackCode, /"Branch Secondary"/);
    assert.match(stackCode, /"Branch Else"/);
    assert.match(
      stackCode,
      /else\s*\{\s*gpui::div\(\)\s*\.absolute\(\)\s*\.inset_0\(\)\s*\.flex\(\)\s*\.flex_col\(\)/,
    );

    // Dynamic `Markdown.content` via `state` expression + omitted `onLinkClick`
    const mdDoc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: [{ id: "doc", kind: "string", initial: "# Dynamic" }],
      root: {
        kind: "element",
        tag: "Markdown",
        props: {
          content: { kind: "state", source: "local", path: ["doc"] },
        },
        children: [],
      },
    };
    const mdCode = emitSingleGpuiPage(mdDoc);
    assert.match(
      mdCode,
      /render_markdown\([\s\S]*?gpui::SharedString::new\(AsRef::<str>::as_ref\(&state\.doc\)\)/,
    );
    assert.match(mdCode, /\.on_link_click\(\|_url, _ev, _window, _cx\| \{\}\)/);
  });

  test("B-19: Checkbox/Switch apply data-* & spacing, and disabled Button/GpuiTab gate hover/active/cursor", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [active] = useUiState(true, "active");
      const [disabled] = useUiState(true, "disabled");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Checkbox, {
              checked: active,
              label: "Opt",
              spacing: 10,
              "data-active": active,
              class: "data-[active]:bg-blue-600 data-[active]:border-blue-500",
            }),
            jsx(Switch, {
              checked: active,
              label: "Sw",
              spacing: 12,
              "data-active": active,
              class: "data-[active]:bg-blue-600",
            }),
            jsx(Button, {
              disabled,
              class: "hover:bg-blue-700 active:bg-blue-900",
              children: jsx(Text, { children: "Save" }),
            }),
            jsx(GpuiTabBar, {
              children: jsx(GpuiTab, {
                disabled: true,
                class: "hover:bg-slate-200",
                children: jsx(Text, { children: "Locked Tab" }),
              }),
            }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        root,
        local_states: ctx.localStates.decls,
      } satisfies IrDocument;
    });

    const code = emitSingleGpuiPage(evalRes);
    assert.match(code, /\.gap\(gpui::px\(10(?:\.0(?:_f32)?)?\)\)/);
    assert.match(code, /\.gap\(gpui::px\(12(?:\.0(?:_f32)?)?\)\)/);
    assert.match(code, /if !\(state\.disabled\) \{/);
    assert.match(code, /\.when\(!\(state\.disabled\),\s*\|d\| d\.cursor_pointer\(\)\)/);
  });

  test("B-37: Chart emits fill, shrink, and portion axis sizing instead of falling back to hardcoded px", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: [],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Chart",
              props: {
                width: { kind: "length", mode: "fill" },
                height: { kind: "length", mode: "shrink" },
                chart_spec: {
                  kind: "chart_spec",
                  chart_type: "bar",
                  labels: ["A", "B"],
                  series: [{ label: "S", values: [1, 2], color: { r: 59, g: 130, b: 246 } }],
                },
              },
              children: [],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Chart",
              props: {
                width: { kind: "length", mode: "portion", value: 2 },
                height: { kind: "length", mode: "portion", value: 3 },
                chart_spec: {
                  kind: "chart_spec",
                  chart_type: "line",
                  labels: ["A", "B"],
                  series: [{ label: "S", values: [1, 2], color: { r: 16, g: 185, b: 129 } }],
                },
              },
              children: [],
            },
          },
        ],
      },
    };

    const code = emitSingleGpuiPage(doc);
    assert.match(code, /\.width_fill\(\)/);
    assert.match(code, /\.height_shrink\(\)/);
    assert.match(code, /\.width_portion\(2(?:\.0(?:_f32)?)?\)/);
    assert.match(code, /\.height_portion\(3(?:\.0(?:_f32)?)?\)/);
  });
});
