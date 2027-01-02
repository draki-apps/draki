import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Column,
  Container,
  Link,
  Motion,
  Row,
  Show,
  Stack,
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
import { formatRustCode, generateGpuiAppRs } from "../src/index.ts";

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

function emitSingleGpuiPage(doc: IrDocument, devtools = false): string {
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
  const code = formatRustCode(generateGpuiAppRs(tree, "/tmp/out", "dark", { devtools }));
  assertValidRustSyntax(code);
  return code;
}

describe("@draki/gpui-core Wave 2 parity (P0-02, P0-07, P0-08, PERF-P1-1)", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("P0-02: emits gpui::relative ratios for sub-100% CSS fractions and propagates parentAxis into Motion .flex_grow", () => {
    const evalRes = runWithEvalContext({ engine: "gpui" }, (ctx) => {
      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full h-full gap-3",
          children: [
            // Cross-axis fraction inside Column (`w-1/2`) & main-axis fraction (`h-1/4`)
            jsx(Container, {
              class: "w-1/2 h-1/4 bg-zinc-800",
              children: jsx(Text, { children: "Half width quarter height" }),
            }),
            // Row containing a Motion with a `flex-1` child (non-animated width -> `.flex_grow(1.0)`)
            // and a Motion with animated width (suppresses `.flex_grow`)
            jsxs(Row, {
              class: "w-full gap-2",
              children: [
                jsx(Motion, {
                  initial: { opacity: 0 },
                  animate: { opacity: 1 },
                  children: jsx(Container, {
                    class: "flex-1 p-2 bg-blue-600",
                    children: jsx(Text, { children: "Row flex-1 Motion" }),
                  }),
                }),
                jsx(Motion, {
                  initial: { width: 48 },
                  animate: { width: 180 },
                  children: jsx(Container, {
                    class: "flex-1 p-2 bg-amber-600",
                    children: jsx(Text, { children: "Animated width Motion" }),
                  }),
                }),
              ],
            }),
            // Column containing a Motion with a `flex-[2]` child (non-animated height -> `.flex_grow(2.0)`)
            jsx(Motion, {
              initial: { opacity: 0 },
              animate: { opacity: 1 },
              children: jsx(Container, {
                style: { flex: 2 },
                class: "w-full p-2 bg-emerald-600",
                children: jsx(Text, { children: "Column flex-2 Motion" }),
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

    // CSS fractions emit `gpui::relative(...)` instead of `.flex_grow(500.0)`
    assert.match(code, /\.w\(gpui::relative\(0\.5(?:_f32)?\)\)/);
    assert.match(code, /\.h\(gpui::relative\(0\.25(?:_f32)?\)\)/);
    assert.doesNotMatch(code, /flex_grow\(500/);

    // Non-animated main-axis Motion children propagate `.flex_grow(1.0)` and `.flex_grow(2.0)`,
    // while animated-width Motion in a Row does NOT emit `.flex_grow` (bounded within each DrakiMotion::new call)
    assert.match(
      code,
      /"Row flex-1 Motion"(?:(?!DrakiMotion::new)[\s\S])*?\.flex_grow\(1(?:\.0(?:_f32)?)?\)\s*\.into_any_element\(\)/,
    );
    assert.match(
      code,
      /"Column flex-2 Motion"(?:(?!DrakiMotion::new)[\s\S])*?\.fill_width\(true\)\s*\.flex_grow\(2(?:\.0(?:_f32)?)?\)\s*\.into_any_element\(\)/,
    );
    assert.doesNotMatch(
      code,
      /"Animated width Motion"(?:(?!DrakiMotion::new)[\s\S])*?\.flex_grow\(/,
    );
  });

  test("P0-07: <Button> and <Link> default to horizontal flex_row and switch to flex_col when direction='column'", () => {
    const evalRes = runWithEvalContext({ engine: "gpui" }, (ctx) => {
      const [clicks, setClicks] = useUiState(0, "clicks");
      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full gap-2",
          children: [
            jsxs(Button, {
              class: "w-full px-3 py-2 bg-blue-600 text-white",
              onClick: setClicks.inc(),
              children: [
                jsx(Text, { children: "+" }),
                jsx(Text, { children: "Horizontal Action" }),
              ],
            }),
            jsxs(Link, {
              href: "/",
              class: "p-2",
              children: [
                jsx(Text, { children: "Nav Title" }),
                jsx(Text, { children: "Nav Arrow" }),
              ],
            }),
            jsx(Text, { children: clicks }),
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
    assert.match(code, /\.flex\(\)\s*\.flex_row\(\)[\s\S]*?"Horizontal Action"/);
    assert.match(code, /\.flex\(\)\s*\.flex_row\(\)[\s\S]*?"Nav Title"[\s\S]*?"Nav Arrow"/);

    const irColCode = emitSingleGpuiPage({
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
                direction: { kind: "string", value: "column" },
                spacing: { kind: "number", value: 4 },
              },
              children: [
                { kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Stacked Title" }] } },
                { kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Stacked Caption" }] } },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Link",
              props: {
                href: { kind: "string", value: "/" },
                direction: { kind: "string", value: "column" },
              },
              children: [
                { kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Col Link A" }] } },
                { kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Col Link B" }] } },
              ],
            },
          },
        ],
      },
    });
    assert.match(irColCode, /\.flex\(\)\s*\.flex_col\(\)[\s\S]*?"Stacked Title"[\s\S]*?"Stacked Caption"/);
    assert.match(irColCode, /\.flex\(\)\s*\.flex_col\(\)[\s\S]*?"Col Link A"[\s\S]*?"Col Link B"/);
  });

  test("P0-08 & PERF-P1-1: gates unmountOnExit Motion in Column, Stack overlay, and Show arms and outlines multi-arm Show chains", () => {
    const evalRes = runWithEvalContext({ engine: "gpui" }, (ctx) => {
      const [open] = useUiState(false, "open");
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
                    children: jsx(Text, { children: `GPUI Arm ${idx} Cell ${row}A` }),
                  }),
                  jsx(Motion, {
                    initial: { opacity: 0 },
                    animate: { opacity: 1 },
                    children: jsx(Container, {
                      class: "flex-1 p-2 bg-zinc-700",
                      children: jsx(Text, { children: `GPUI Arm ${idx} Cell ${row}B` }),
                    }),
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

      const makeHeavyRowMotionArm = (label: string, animateWidth: boolean) =>
        jsx(
          Motion,
          animateWidth
            ? {
                initial: { width: 48 },
                animate: { width: 180 },
                children: jsx(Container, {
                  class: "flex-1 p-2 bg-zinc-800",
                  children: jsxs(Column, {
                    class: "w-full gap-1",
                    children: [
                      jsx(Text, { children: label }),
                      ...Array.from({ length: 14 }, (_, i) =>
                        jsx(Container, {
                          class: "p-1 bg-zinc-700",
                          children: jsx(Text, { children: `${label} Row ${i}` }),
                        }),
                      ),
                    ],
                  }),
                }),
              }
            : {
                initial: { opacity: 0 },
                animate: { opacity: 1 },
                children: jsx(Container, {
                  class: "flex-1 p-2 bg-zinc-800",
                  children: jsxs(Column, {
                    class: "w-full gap-1",
                    children: [
                      jsx(Text, { children: label }),
                      ...Array.from({ length: 14 }, (_, i) =>
                        jsx(Container, {
                          class: "p-1 bg-zinc-700",
                          children: jsx(Text, { children: `${label} Row ${i}` }),
                        }),
                      ),
                    ],
                  }),
                }),
              },
        );

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full gap-3",
          children: [
            // `<Row>` OUTSIDE an outlined `<Show>` so `parentAxis = "row"` must cross `__draki_view_sub_*`
            jsx(Row, {
              class: "w-full gap-2",
              children: jsx(Show, {
                when: open,
                fallback: makeHeavyRowMotionArm("Outlined Row Animated Width Motion", true),
                children: makeHeavyRowMotionArm("Outlined Row Flex Motion", false),
              }),
            }),
            // Stack overlay with direct `unmountOnExit` Motion overlay child
            jsxs(Stack, {
              class: "w-full h-24",
              children: [
                jsx(Container, {
                  class: "w-full h-full bg-zinc-900",
                  children: jsx(Text, { children: "Stack Base" }),
                }),
                jsx(Motion, {
                  when: open,
                  unmountOnExit: true,
                  initial: { opacity: 0 },
                  animate: { opacity: 1 },
                  exit: { opacity: 0 },
                  children: jsx(Container, {
                    class: "w-full h-full bg-blue-600/30",
                    children: jsx(Text, { children: "Animated Stack Scrim" }),
                  }),
                }),
              ],
            }),
            // Show wrapping an `unmountOnExit` Motion inside a flex Column
            jsx(Show, {
              when: open,
              children: jsx(Motion, {
                when: open,
                unmountOnExit: true,
                initial: { opacity: 0, y: -6 },
                animate: { opacity: 1, y: 0 },
                exit: { opacity: 0, y: -6 },
                children: jsx(Text, { children: "Dismissible Toast" }),
              }),
            }),
            // skipInitialEnter Motion config for reduced-motion / no-initial-flash paths
            jsx(Motion, {
              when: open,
              skipInitialEnter: true,
              initial: { opacity: 0 },
              animate: { opacity: 1 },
              transition: { duration: 0.08 },
              children: jsx(Text, { children: "GPUI Instant Reduced Motion" }),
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

    const code = emitSingleGpuiPage(evalRes, true);

    // Both Stack overlay and Show arm use `should_mount_unmount_on_exit`
    const unmountChecks =
      code.match(/draki_gpui_core::motion::should_mount_unmount_on_exit\(/g) ?? [];
    assert.equal(unmountChecks.length, 2);
    assert.match(code, /\.absolute\(\)\s*\.inset_0\(\)\s*\.flex\(\)\s*\.flex_col\(\)\s*\.child\(__el\)/);

    assert.match(code, /skip_initial_enter:\s*true/);
    assert.match(code, /duration:\s*0\.08(?:_f32)?/);

    // Multi-arm Show chain outlines heavy arms AND preserves parentAxis ("row") across outlined Show helpers!
    const outlinedHelpers = code.match(/fn __draki_view_sub_[A-Za-z0-9_]+/g) ?? [];
    assert.ok(
      outlinedHelpers.length >= 6,
      `expected >= 6 outlined Show arm helpers, got ${outlinedHelpers.length}`,
    );
    assert.match(
      code,
      /"Outlined Row Flex Motion"(?:(?!DrakiMotion::new)[\s\S])*?\.flex_grow\(1(?:\.0(?:_f32)?)?\)\s*\.into_any_element\(\)/,
    );
    assert.doesNotMatch(
      code,
      /"Outlined Row Animated Width Motion"(?:(?!DrakiMotion::new)[\s\S])*?\.flex_grow\(/,
    );
  });
});
