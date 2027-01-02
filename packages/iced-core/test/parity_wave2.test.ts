import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Checkbox,
  Column,
  ComboBox,
  Container,
  Input,
  Link,
  Motion,
  Radio,
  RichText,
  Row,
  Select,
  Show,
  Slider,
  Span,
  Svg,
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
import { VerticalSlider, formatRustCode, generateAppRouterRs } from "../src/index.ts";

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

function emitSinglePage(doc: IrDocument, devtools = false): string {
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
  const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out", "dark", { devtools }));
  assertValidRustSyntax(code);
  return code;
}

describe("@draki/iced-core Wave 2 parity (P0-02, P0-05, P0-07, P0-08, PERF-P1-1)", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("P0-02: maps flex-1/flex-[N] along parent main axis, wraps cross-axis CSS fractions in __draki_cross_frac, and appends partial main-axis remainder spacer", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full h-full",
          children: [
            // Cross-axis fraction inside Column (`w-1/2`) -> `__draki_cross_frac(..., Some(0.5_f32), None)`
            jsx(Container, {
              class: "w-1/2 p-2 bg-zinc-800",
              children: jsx(Text, { children: "Half width in Column" }),
            }),
            // `flex-1` inside Column -> height(Fill) without forcing width(Fill)
            jsx(Container, {
              class: "flex-1 p-2 bg-zinc-900",
              children: jsx(Text, { children: "Vertical flex-1" }),
            }),
            // Row with `flex-1`, `flex-[2]`, and cross-axis `h-1/2`
            jsxs(Row, {
              class: "w-full h-24",
              children: [
                jsx(Container, {
                  class: "flex-1 h-1/2 bg-blue-600",
                  children: jsx(Text, { children: "Row flex-1 half-h" }),
                }),
                jsx(Container, {
                  style: { flex: 2 },
                  class: "bg-emerald-600",
                  children: jsx(Text, { children: "Row flex-2" }),
                }),
              ],
            }),
            // Partial main-axis fraction without spacing (`w-1/2` alone in Row) -> appends 500 remainder spacer
            jsx(Row, {
              class: "w-full",
              children: jsx(Container, {
                class: "w-1/2 p-2 bg-amber-600",
                children: jsx(Text, { children: "Solitary 50% in Row" }),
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

    const code = emitSinglePage(evalRes);
    // Cross-axis `w-1/2` in Column & `h-1/2` in Row emit `__draki_cross_frac`, bound to each target widget
    assert.match(
      code,
      /__draki_cross_frac\(\s*iced::widget::container\((?:(?!__draki_cross_frac)[\s\S])*?"Half width in Column"(?:(?!__draki_cross_frac)[\s\S])*?Some\(0\.5(?:_f32)?\),\s*None,?\s*\)/,
    );
    assert.match(
      code,
      /__draki_cross_frac\(\s*iced::widget::container\((?:(?!__draki_cross_frac)[\s\S])*?"Row flex-1 half-h"(?:(?!__draki_cross_frac)[\s\S])*?None,\s*Some\(0\.5(?:_f32)?\),?\s*\)/,
    );

    // `flex-1` in Column sets `.height(iced::Length::Fill)` without `.width(iced::Length::Fill)`
    assert.match(
      code,
      /iced::widget::container\(iced::widget::text\("Vertical flex-1"\)(?:(?!\.width\()[\s\S])*?\.height\(iced::Length::Fill\)/,
    );

    // `flex: 2` in Row sets `.width(iced::Length::FillPortion(2))`
    assert.match(
      code,
      /iced::widget::container\(iced::widget::text\("Row flex-2"\)\)(?:(?!iced::widget::)[\s\S])*?\.width\(iced::Length::FillPortion\(2\)\)/,
    );

    // Main-axis `w-1/2` in Row emits `FillPortion(500)` directly (exact 2 `__draki_cross_frac(` call sites total) + `FillPortion(500)` remainder spacer
    assert.equal((code.match(/__draki_cross_frac\(/g) ?? []).length, 2);
    assert.match(
      code,
      /iced::widget::container\(iced::widget::text\("Solitary 50% in Row"\)\)(?:(?!iced::widget::)[\s\S])*?\.width\(iced::Length::FillPortion\(500\)\)/,
    );
    assert.match(
      code,
      /iced::widget::Space::new\(\)\.width\(iced::Length::FillPortion\(500\)\)/,
    );
  });

  test("P0-05: wraps disabled Iced form controls in __draki_disabled_guard, gates Input focus ID, and emits 50% visual dimming", () => {
    const evalRes = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const [locked] = useUiState(true, "locked");
      const [txt, setTxt] = useUiState("readonly", "txt");
      const [vol, setVol] = useUiState(40, "vol");
      const [choice, setChoice] = useUiState("Alpha", "choice");
      const [checked, setChecked] = useUiState(false, "checked");
      const [comboVal, setComboVal] = useUiState("Rust", "comboVal");

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "gap-2",
          children: [
            jsx(Input, {
              id: "dyn-disabled-input",
              value: txt,
              disabled: locked,
              class: "bg-zinc-900 border border-zinc-700",
              onChange: setTxt,
            }),
            jsx(Input, {
              id: "static-disabled-input",
              value: txt,
              disabled: true,
              onChange: setTxt,
            }),
            jsx(Slider, {
              value: vol,
              disabled: locked,
              class: "bg-zinc-800 border-zinc-600",
              onChange: setVol,
            }),
            jsx(VerticalSlider, {
              value: vol,
              disabled: locked,
              onChange: setVol,
            }),
            jsx(Select, {
              options: ["Alpha", "Beta"],
              value: choice,
              disabled: locked,
              onChange: setChoice,
            }),
            jsx(Radio, {
              label: "Alpha",
              value: "Alpha",
              selected: choice,
              disabled: locked,
              onSelect: setChoice,
            }),
            jsx(Checkbox, {
              checked,
              label: "Agree",
              disabled: locked,
              class: "bg-zinc-900 border-zinc-600",
              onToggle: setChecked,
            }),
            jsx(Switch, {
              checked,
              label: "Notify",
              disabled: locked,
              class: "bg-zinc-900",
              onToggle: setChecked,
            }),
            jsx(ComboBox, {
              options: ["Rust", "TypeScript"],
              value: comboVal,
              disabled: locked,
              onSelect: setComboVal,
            }),
            jsx(Button, {
              disabled: locked,
              class: "bg-blue-600 text-white",
              children: jsx(Text, { children: "Custom Styled Disabled" }),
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

    const code = emitSinglePage(evalRes, true);

    // `__draki_disabled_guard` skips `operate()` (Tab focus & focusable::count), blocks input, and hides overlays
    assert.match(code, /fn __draki_disabled_guard/);
    assert.match(code, /if self\.disabled \{\s*return;\s*\}/);
    assert.match(code, /if self\.disabled \{\s*return None;\s*\}/);
    const guardCalls = code.match(/__draki_disabled_guard\(/g) ?? [];
    // 2 Inputs + Slider + VerticalSlider + Select + Radio + ComboBox => 7 guarded call sites
    assert.equal(guardCalls.length, 7);

    // Dynamic disabled Input only attaches `.id(Id::new("dyn-disabled-input"))` when `!__draki_disabled`,
    // and static disabled Input never attaches `"static-disabled-input"` widget Id at all!
    assert.match(
      code,
      /if !__draki_disabled \{\s*__draki_in\.id\(iced::widget::Id::new\("dyn-disabled-input"\)\)\s*\} else \{\s*__draki_in\s*\}/,
    );
    assert.doesNotMatch(code, /Id::new\("static-disabled-input"\)/);

    // Verify per-widget 0.5_f32 dimming across Slider + VerticalSlider, Select, Radio, Input, Checkbox, and Switch
    assert.equal(
      (code.match(/style\.rail\.backgrounds\.0\.scale_alpha\(__op\)/g) ?? []).length,
      2,
    );
    assert.match(code, /style\.handle_color\s*=\s*style\.handle_color\.scale_alpha\(__op\)/);
    assert.match(code, /style\.dot_color\s*=\s*style\.dot_color\.scale_alpha\(__op\)/);
    assert.match(code, /iced::widget::text_input::Status::Disabled/);
    assert.match(
      code,
      /iced::widget::checkbox\((?:(?!iced::widget::toggler\()[\s\S])*?\.on_toggle_maybe\([\s\S]*?!state\.locked(?:(?!iced::widget::toggler\()[\s\S])*?iced::widget::checkbox::Status::Disabled\s*\{\s*\.\.\s*\}/,
    );
    assert.match(
      code,
      /iced::widget::toggler\((?:(?!iced::widget::combo_box\()[\s\S])*?\.on_toggle_maybe\([\s\S]*?!state\.locked(?:(?!iced::widget::combo_box\()[\s\S])*?iced::widget::toggler::Status::Disabled\s*\{\s*\.\.\s*\}/,
    );

    // Custom-styled Button with `disabled` automatically gets `Status::Disabled =>` 0.5 alpha dim arm
    assert.match(
      code,
      /iced::widget::button::Status::Disabled\s*=>\s*iced::widget::button::Style\s*\{\s*background:\s*base\.background\.map\(\|bg\|\s*bg\.scale_alpha\(0\.5_f32\)\)/,
    );

    // IR-level Slider with `states.hovered` + dynamic `disabled` guards hover behind `!__draki_disabled`
    // and IR-level TextEditor with `bg` + `on_action` + `disabled` gates `.on_action` and emits disabled dimming
    const irControlsCode = emitSinglePage({
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: [
        { id: "locked", kind: "bool", initial: true },
        { id: "vol", kind: "float", initial: 20 },
        { id: "notes", kind: "text_editor", initial: "draft" },
      ],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Slider",
              props: {
                value: { kind: "state", source: "local", path: ["vol"] },
                disabled: { kind: "state", source: "local", path: ["locked"] },
                on_change: { kind: "local_setter", field: "vol", valueKind: "number" },
              },
              states: {
                hovered: {
                  border_color: { kind: "color", r: 96, g: 165, b: 250, a: 1 },
                },
              },
              children: [],
            },
          },
          {
            kind: "node",
            node: {
              tag: "TextEditor",
              props: {
                content: { kind: "state", source: "local", path: ["notes"] },
                disabled: { kind: "state", source: "local", path: ["locked"] },
                on_action: { kind: "local_widget_action", field: "notes", widgetKind: "text_editor" },
                bg: { kind: "color", r: 24, g: 24, b: 27, a: 1 },
              },
              children: [],
            },
          },
        ],
      },
    });
    assert.match(
      irControlsCode,
      /!__draki_disabled\s*&&\s*\(matches!\(status,\s*iced::widget::slider::Status::Hovered\)\)/,
    );
    assert.match(irControlsCode, /if !__draki_disabled \{\s*__draki_ed\s*\.on_action\(/);
    assert.match(
      irControlsCode,
      /matches!\(status,\s*iced::widget::text_editor::Status::Disabled\)/,
    );
  });

  test("P0-07: multi-child <Button> and <Link> lay out horizontally by default, honor alignment on wide buttons, and switch to Column when direction='column'", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [count, setCount] = useUiState(0, "count");
      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full gap-3",
          children: [
            // Multi-child Button defaults to Row::new() with centered horizontal/vertical alignment inside w-full
            jsxs(Button, {
              class: "w-full px-3 py-2 bg-blue-600 text-white",
              onClick: setCount.inc(),
              children: [
                jsx(Text, { children: "+" }),
                jsx(Text, { children: "Create Project" }),
              ],
            }),
            // Multi-child Link also uses Row::new() horizontally
            jsxs(Link, {
              href: "/",
              class: "px-2 py-1",
              children: [
                jsx(Text, { children: "Home" }),
                jsx(Text, { children: "->" }),
              ],
            }),
            jsx(Text, { children: count }),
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

    const code = emitSinglePage(evalRes);

    // Multi-child horizontal Button wraps `Row::new()...align_y(Vertical::Center)` inside `container(...).width(Fill).align_x(Horizontal::Center)`
    assert.match(
      code,
      /iced::widget::button\(\s*iced::widget::container\(\s*iced::widget::Row::new\(\)[\s\S]*?"Create Project"[\s\S]*?\.align_y\(iced::alignment::Vertical::Center\),?\s*\)\s*\.width\(iced::Length::Fill\)\s*\.align_x\(iced::alignment::Horizontal::Center\)/,
    );

    // Multi-child Link uses `Row::new()`
    assert.match(
      code,
      /iced::widget::button\(\s*iced::widget::Row::new\(\)[\s\S]*?"Home"[\s\S]*?"->"/,
    );

    // IR-level Button `spacing`, `align_x: "left"`, and `direction: "column"`
    const irButtonCode = emitSinglePage({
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
              tag: "Button",
              props: {
                width: { kind: "length", mode: "fill" },
                spacing: { kind: "number", value: 8 },
                align_x: { kind: "string", value: "start" },
              },
              children: [
                { kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: ">" }] } },
                { kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Left Aligned Action" }] } },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                direction: { kind: "string", value: "column" },
                spacing: { kind: "number", value: 4 },
              },
              children: [
                { kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Top Label" }] } },
                { kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Subtitle" }] } },
              ],
            },
          },
        ],
      },
    });
    assert.match(
      irButtonCode,
      /"Left Aligned Action"[\s\S]*?\.spacing\(8\)\s*\.align_y\(iced::alignment::Vertical::Center\),?\s*\)\s*\.width\(iced::Length::Fill\)\s*\.align_x\(iced::alignment::Horizontal::Left\)/,
    );
    assert.match(
      irButtonCode,
      /iced::widget::button\(\s*iced::widget::Column::new\(\)[\s\S]*?"Top Label"[\s\S]*?"Subtitle"[\s\S]*?\.spacing\(4\)/,
    );
  });

  test("P0-08 & PERF-P1-1: gates unmountOnExit Motion in single-child Container/Column/Show and outlines multi-arm Show chains", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [toastOpen] = useUiState(false, "toastOpen");
      const [tab] = useUiState(0, "tab");

      const makeHeavyArm = (idx: number) =>
        jsx(Container, {
          class: "w-full p-3 bg-zinc-900",
          children: jsxs(Column, {
            class: "w-full gap-2",
            children: Array.from({ length: 8 }, (_, row) =>
              jsxs(Row, {
                class: "w-full gap-2 items-center",
                children: [
                  jsx(Container, {
                    class: "w-1/2 p-2 bg-zinc-800",
                    children: jsx(Text, { children: `Arm ${idx} Cell ${row}A` }),
                  }),
                  jsx(Container, {
                    class: "flex-1 p-2 bg-zinc-700",
                    children: jsx(Text, { children: `Arm ${idx} Cell ${row}B` }),
                  }),
                ],
              }),
            ),
          }),
        });

      let showChain = makeHeavyArm(5);
      for (let i = 4; i >= 0; i--) {
        showChain = jsx(Show, {
          when: tab.eq(i),
          fallback: showChain,
          children: makeHeavyArm(i),
        });
      }

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full gap-4",
          children: [
            // Single-child Container wrapping unmountOnExit Motion -> match Some/None Space fallback
            jsx(Container, {
              class: "w-full",
              children: jsx(Motion, {
                when: toastOpen,
                unmountOnExit: true,
                initial: { opacity: 0, y: -8 },
                animate: { opacity: 1, y: 0 },
                exit: { opacity: 0, y: -8 },
                children: jsx(Text, { children: "Single Container Toast" }),
              }),
            }),
            // Direct flex sibling unmountOnExit Motion -> `.extend(...)` omits when unmounted
            jsx(Motion, {
              when: toastOpen,
              unmountOnExit: true,
              initial: { opacity: 0 },
              animate: { opacity: 1 },
              exit: { opacity: 0 },
              children: jsx(Text, { children: "Flex Sibling Toast" }),
            }),
            // skipInitialEnter Motion config for reduced-motion / no-initial-flash paths
            jsx(Motion, {
              when: toastOpen,
              skipInitialEnter: true,
              initial: { opacity: 0 },
              animate: { opacity: 1 },
              transition: { duration: 0.08 },
              children: jsx(Text, { children: "Instant Reduced Motion" }),
            }),
            showChain,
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

    const code = emitSinglePage(evalRes);
    const unmountChecks =
      code.match(/draki_iced_core::motion::should_mount_unmount_on_exit\(/g) ?? [];
    assert.equal(unmountChecks.length, 2);
    assert.match(
      code,
      /match\s*\{\s*let __draki_mk =[\s\S]*?Some\(__draki_el\)\s*=>\s*__draki_el,\s*None\s*=>\s*iced::Element::from\(iced::widget::Space::new\(\)\)/,
    );

    assert.match(code, /skip_initial_enter:\s*true/);
    assert.match(code, /duration:\s*0\.08(?:_f32)?/);

    // Multi-arm Show chain outlines heavy arms into `#[inline(never)] fn __draki_view_sub_*` helpers
    const outlinedHelpers = code.match(/fn __draki_view_sub_[A-Za-z0-9_]+/g) ?? [];
    assert.ok(
      outlinedHelpers.length >= 4,
      `expected >= 4 outlined Show arm helpers, got ${outlinedHelpers.length}`,
    );
  });

  test("separates consecutive `if` statements across lines in raw unformatted style closures to satisfy clippy::possible_missing_else", () => {
    const doc = runWithEvalContext({}, (ctx) => {
      const [txt, setTxt] = useUiState("hello", "txt");
      const [locked] = useUiState(false, "locked");
      const [flagA] = useUiState(true, "flagA");
      const [flagB] = useUiState(false, "flagB");
      const [dynHex] = useUiState("#2563eb", "dynHex");
      const [dynTextHex] = useUiState("#f8fafc", "dynTextHex");

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "gap-2",
          children: [
            jsx(Input, {
              id: "clippy-safe-input",
              value: txt,
              disabled: locked,
              "data-a": flagA,
              "data-b": flagB,
              class:
                "bg-white dark:bg-zinc-900 border border-zinc-300 dark:border-zinc-700 data-[a=true]:bg-zinc-50 data-[b=true]:border-emerald-500",
              style: { backgroundColor: dynHex, color: dynTextHex },
              hoverStyle: { borderColor: dynHex },
              darkStyle: { backgroundColor: dynHex, color: dynTextHex },
              onChange: setTxt,
            }),
            jsx(Container, {
              "data-a": flagA,
              "data-b": flagB,
              class:
                "p-3 bg-white dark:bg-zinc-900 transition-colors data-[a=true]:bg-zinc-100 data-[b=true]:border-blue-500",
              style: { backgroundColor: dynHex, borderColor: dynTextHex },
              darkStyle: { backgroundColor: dynHex, borderColor: dynTextHex },
              children: jsx(Text, {
                "data-a": flagA,
                "data-b": flagB,
                class:
                  "text-zinc-900 dark:text-zinc-100 data-[a=true]:text-lg data-[b=true]:text-xl data-[a=true]:font-semibold data-[b=true]:font-bold data-[a=true]:text-blue-600 data-[b=true]:text-emerald-600",
                style: { color: dynTextHex },
                darkStyle: { color: dynHex },
                children: "Styled text",
              }),
            }),
            jsx(Container, {
              "data-a": flagA,
              "data-b": flagB,
              class:
                "p-2 bg-white dark:bg-zinc-900 data-[a=true]:bg-zinc-100 data-[b=true]:border-blue-500",
              style: { backgroundColor: dynHex },
              darkStyle: { backgroundColor: dynTextHex },
              children: jsx(Container, {
                "data-a": flagA,
                "data-b": flagB,
                class:
                  "p-2 bg-zinc-50 dark:bg-zinc-800 data-[a=true]:bg-zinc-100 data-[b=true]:border-blue-500",
                style: { backgroundColor: dynHex },
                darkStyle: { backgroundColor: dynTextHex },
                hoverStyle: { backgroundColor: dynHex, borderColor: dynTextHex },
                children: jsx(Text, { children: "Hover box" }),
              }),
            }),
            jsx(Slider, {
              value: 50,
              disabled: locked,
              "data-a": flagA,
              "data-b": flagB,
              class:
                "bg-zinc-200 dark:bg-zinc-800 data-[a=true]:bg-zinc-300 data-[b=true]:border-emerald-500",
              style: { backgroundColor: dynHex, color: dynTextHex },
              hoverStyle: { borderColor: dynHex },
              darkStyle: { backgroundColor: dynHex, color: dynTextHex },
            }),
            jsx(Button, {
              disabled: locked,
              "data-a": flagA,
              "data-b": flagB,
              class:
                "px-3 py-1 bg-blue-600 dark:bg-blue-500 hover:bg-blue-700 data-[a=true]:bg-indigo-600 data-[b=true]:bg-violet-600",
              style: { backgroundColor: dynHex, color: dynTextHex },
              darkStyle: { backgroundColor: dynHex, color: dynTextHex },
              hoverStyle: { backgroundColor: dynHex, color: dynTextHex },
              children: jsx(Text, { children: "Action" }),
            }),
            jsx(Svg, {
              content: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>',
              "data-a": flagA,
              "data-b": flagB,
              class:
                "w-4 h-4 text-zinc-700 dark:text-zinc-200 data-[a=true]:text-blue-500 data-[b=true]:text-emerald-500 data-[a=true]:opacity-50 data-[b=true]:opacity-75",
              style: { color: dynTextHex },
              darkStyle: { color: dynHex },
              hoverStyle: { color: dynHex },
            }),
            jsxs(RichText, {
              "data-a": flagA,
              "data-b": flagB,
              class: "text-zinc-900 dark:text-zinc-100 data-[a=true]:text-blue-600 data-[b=true]:text-emerald-600",
              style: { color: dynTextHex },
              darkStyle: { color: dynHex },
              children: [jsx(Span, { children: "Rich" }), " text"],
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

    const rawUnformatted = generateAppRouterRs(tree, "/tmp/out", "dark", { devtools: true });
    assert.doesNotMatch(
      rawUnformatted,
      /;\s*\}+[ \t]*if\b/,
      "raw unformatted Rust must never place consecutive `if` blocks on the same line (`...; } if ...`)",
    );
    assertValidRustSyntax(rawUnformatted);
    const multiLineIfPairs = rawUnformatted.match(/;\s*\}+\n[ \t]*if\b/g) ?? [];
    assert.ok(
      multiLineIfPairs.length >= 8,
      `expected >= 8 newline-separated consecutive if pairs in raw output, got ${multiLineIfPairs.length}`,
    );
    for (const marker of [
      "iced::widget::text_input(",
      "iced::widget::container(",
      "iced::widget::button(",
      "iced::widget::slider(",
      "iced::widget::svg(",
      "iced::widget::rich_text",
    ]) {
      assert.ok(rawUnformatted.includes(marker), `expected raw output to contain ${marker}`);
    }
  });
});
