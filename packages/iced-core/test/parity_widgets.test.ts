import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import {
  Checkbox,
  Column,
  Container,
  Input,
  Motion,
  Progress,
  Radio,
  RichText,
  ScrollArea,
  Select,
  Show,
  Slider,
  Span,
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
import { formatRustCode, generateAppRouterRs } from "../src/index.ts";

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

function emitSinglePage(doc: IrDocument): string {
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
  const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
  assertValidRustSyntax(code);
  return code;
}

describe("@draki/iced-core widget & motion parity (B-14, B-17, B-18, B-19, B-20)", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("B-14: Input gates onSubmit on !disabled, keeps active without onChange, and emits focus/blur wrapper", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [locked] = useUiState(false, "locked");
      const [query, setQuery] = useUiState("", "query");
      const [focused, setFocused] = useUiState(false, "focused");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            // Without onChange but enabled, must still emit .on_input so selection/onSubmit work.
            jsx(Input, {
              value: query,
              placeholder: "Search...",
              onSubmit: setQuery("submitted"),
            }),
            // Disabled + onSubmit + onFocus + onBlur: gates submission and wraps focus transitions.
            jsx(Input, {
              value: query,
              disabled: locked,
              onChange: setQuery,
              onSubmit: setFocused(false),
              onFocus: setFocused(true),
              onBlur: setFocused(false),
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
    assert.match(code, /\.on_input\(\|_\| RouteEvent::Noop\)/);
    assert.match(code, /\.on_submit_maybe\(/);
    assert.match(code, /fn __draki_input_focus_wrap/);
    assert.match(code, /struct __DrakiFocusWrap/);
    assert.match(code, /__draki_input_focus_wrap\(/);
  });

  test("B-17: Select maps '' (absent from options) to None, Slider rounds int values, Radio supports dynamic value", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [country, setCountry] = useUiState("", "country");
      const [opt] = useUiState("alpha", "opt");
      const [choice, setChoice] = useUiState("alpha", "choice");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Select, {
              value: country,
              options: ["JP", "CA"],
              placeholder: "Pick country",
              onChange: setCountry,
            }),
            jsx(Slider, {
              value: 25,
              min: 0,
              max: 100,
            }),
            jsx(Radio, {
              label: "Dynamic",
              value: opt,
              selected: choice,
              onSelect: setChoice,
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
    assert.match(code, /\.is_empty\(\)/);
    assert.match(code, /iced::widget::radio\(\s*"Dynamic",\s*AsRef::<str>::as_ref\(&state\.opt\),/);

    // Int-backed Slider local_setter rounds f32 to i32 identically to GPUI
    const intSliderCode = emitSinglePage({
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: [{ id: "steps", kind: "int", initial: 10 }],
      root: {
        kind: "element",
        tag: "Slider",
        props: {
          value: { kind: "state", source: "local", path: ["steps"] },
          min: { kind: "number", value: 0 },
          max: { kind: "number", value: 100 },
          on_change: { kind: "local_setter", field: "steps", valueKind: "number" },
        },
        children: [],
      },
    });
    assert.match(intSliderCode, /\.round\(\) as i32/);
  });

  test("B-18: ScrollArea rounds onScroll to i32, applies padding/spacing, and guards wheel events when disabled", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [locked] = useUiState(true, "locked");
      const [scrollY, setScrollY] = useUiState(0, "scrollY");
      const root = validateAndLowerNode(
        jsx(ScrollArea, {
          disabled: locked,
          padding: 12,
          spacing: 8,
          onScroll: setScrollY,
          children: jsx(Text, { children: "Item" }),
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
    assert.match(code, /\.round\(\) as i32/);
    assert.match(code, /\.padding\(12\)/);
    assert.match(code, /\.spacing\(8\)/);
    assert.match(code, /struct __DrakiScrollGuard/);
    assert.match(code, /__draki_scroll_guard\(/);
  });

  test("B-19: data-* reflection wires colors, opacity, and typography on form controls, ScrollArea, Text, and RichText", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [active] = useUiState(true, "active");
      const [checked] = useUiState(true, "checked");
      const [textVal] = useUiState("hi", "textVal");
      const [choice] = useUiState("a", "choice");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Input, {
              value: textVal,
              "data-active": active,
              class: "data-[active]:bg-blue-600 data-[active]:border-blue-500",
            }),
            jsx(Checkbox, {
              checked,
              label: "Check",
              "data-active": active,
              class: "data-[active]:bg-blue-600 data-[active]:border-blue-500",
            }),
            jsx(Switch, {
              checked,
              label: "Toggle",
              "data-active": active,
              class: "data-[active]:bg-blue-600",
            }),
            jsx(Slider, {
              value: 40,
              "data-active": active,
              class: "data-[active]:bg-blue-600",
            }),
            jsx(Progress, {
              value: 0.5,
              "data-active": active,
              class: "data-[active]:bg-blue-600",
            }),
            jsx(Container, {
              "data-active": active,
              class: "data-[active]:bg-blue-600/50",
              children: jsx(Text, { children: "Opacity" }),
            }),
            jsx(ScrollArea, {
              "data-active": active,
              class: "data-[active]:bg-zinc-900",
              children: jsx(Text, {
                "data-active": active,
                class: "data-[active]:font-bold data-[active]:text-red-500",
                children: "Styled",
              }),
            }),
            jsx(RichText, {
              "data-active": active,
              class: "data-[active]:font-semibold data-[active]:text-blue-600",
              children: jsx(Span, { children: "Rich" }),
            }),
          ],
        }),
      );
      // Verify Select & Radio style emitters consume `data_styles` (including opacity/bg/color/border)
      root.children.push(
        {
          kind: "node",
          node: {
            tag: "Select",
            props: {
              value: { kind: "state", source: "local", path: ["choice"] },
              options: { kind: "static", value: ["a", "b"] },
            },
            data_styles: [
              {
                attr: "active",
                cond: { kind: "state", source: "local", path: ["active"] },
                props: {
                  bg: { kind: "color", value: { r: 37, g: 99, b: 235 } },
                  opacity: { kind: "number", value: 0.5 },
                },
              },
            ],
            children: [],
          },
        },
        {
          kind: "node",
          node: {
            tag: "Radio",
            props: {
              label: { kind: "string", value: "Radio A" },
              value: { kind: "string", value: "a" },
              selected: { kind: "state", source: "local", path: ["choice"] },
            },
            data_styles: [
              {
                attr: "active",
                cond: { kind: "state", source: "local", path: ["active"] },
                props: {
                  color: { kind: "color", value: { r: 37, g: 99, b: 235 } },
                  opacity: { kind: "number", value: 0.6 },
                },
              },
            ],
            children: [],
          },
        },
      );
      void choice;
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        root,
        local_states: ctx.localStates.decls,
      } satisfies IrDocument;
    });

    const code = emitSinglePage(evalRes);
    assert.match(code, /state\.active/);
    assert.match(code, /scale_alpha/);
    assert.match(code, /iced::widget::pick_list/);
    assert.match(code, /iced::widget::radio/);
  });

  test("B-20: Motion unmountOnExit mirrors GPUI should_mount_unmount_on_exit to avoid phantom flex gap", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [open] = useUiState(false, "open");
      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "gap-4",
          children: [
            jsx(Text, { children: "Before" }),
            jsx(Motion, {
              when: open,
              unmountOnExit: true,
              initial: { opacity: 0 },
              animate: { opacity: 1 },
              exit: { opacity: 0 },
              children: jsx(Text, { children: "Panel" }),
            }),
            jsx(Show, {
              when: open,
              children: jsx(Motion, {
                unmountOnExit: true,
                initial: { opacity: 0 },
                animate: { opacity: 1 },
                exit: { opacity: 0 },
                children: jsx(Text, { children: "Conditional" }),
              }),
            }),
            jsx(Text, { children: "After" }),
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
    const matches = code.match(/draki_iced_core::motion::should_mount_unmount_on_exit\(/g) ?? [];
    assert.equal(matches.length, 2);
    assert.match(code, /\.with_unmount_key\(/);
  });
});
