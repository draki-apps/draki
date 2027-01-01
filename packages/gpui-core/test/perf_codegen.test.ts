import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Column,
  ComboBox,
  For,
  Radio,
  RichText,
  Row,
  Select,
  Show,
  Span,
  Svg,
  Text,
  Tooltip,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type IrNode,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { formatRustCode, generateGpuiAppRs } from "../src/index.ts";
import { resetRustfmtCache } from "../src/format.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
    return;
  }
  assert.equal(res.status, 0, `Generated Rust failed rustfmt syntax check:\n${res.stderr}`);
}

function countMatches(code: string, re: RegExp): number {
  return Array.from(code.matchAll(re)).length;
}

type PageIr = AppIrTree["pages"][number]["ir"];

function singlePageTree(ir: PageIr, layout?: { root: IrNode }): AppIrTree {
  return {
    appDir: "/tmp/draki-gpui-perf/app",
    layouts: layout
      ? [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-perf/app/layout.tsx",
            moduleName: "layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            viewFnName: "view_layout_root",
            params: [],
            slotNames: [],
            parallelSlotIndices: [],
            ir: { version: 1, kind: "layout", source: "app/layout.tsx", root: layout.root },
          },
        ]
      : [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: "/tmp/draki-gpui-perf/app/page.tsx",
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: layout ? [0] : [],
        ir,
      },
    ],
  } as AppIrTree;
}

function emitPage(build: () => unknown): string {
  const ir = runWithEvalContext({}, (ctx) => {
    const root = validateAndLowerNode(build() as Parameters<typeof validateAndLowerNode>[0]);
    return {
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: ctx.localStates.decls,
      root,
    };
  });
  return generateGpuiAppRs(singlePageTree(ir), "/tmp/draki-gpui-perf/src/generated");
}

/** A `<Show>` arm body with `1 + rows * 4` IR nodes. */
function bigArm(i: number, rows = 6): unknown {
  return jsx(Column, {
    class: "gap-2 p-4",
    children: Array.from({ length: rows }, (_, r) =>
      jsxs(Row, {
        class: "gap-1 items-center",
        children: [
          jsx(Text, { class: "text-sm font-bold", children: `Section ${i} row ${r}` }),
          jsx(Text, { class: "text-xs", children: `Body ${i}.${r}` }),
          jsx(Text, { class: "text-xs text-zinc-500", children: `Note ${i}.${r}` }),
        ],
      }),
    ),
  });
}

function showChain(cond: (i: number) => unknown, arms: number, arm: (i: number) => unknown): unknown {
  let node: unknown = jsx(Text, { children: "Unknown section" });
  for (let i = arms - 1; i >= 0; i -= 1) {
    node = jsx(Show, { when: cond(i), fallback: node, children: arm(i) });
  }
  return node;
}

describe("@draki/gpui-core deterministic perf codegen", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("formatRustCode memoizes identical input in a 64-entry LRU and invalidates when the rustfmt binary changes", (t) => {
    if (process.platform === "win32") {
      t.skip("POSIX /bin/sh shim test runs on Unix");
      return;
    }
    const tmpDir = mkdtempSync(join(tmpdir(), "draki-gpui-rustfmt-cache-"));
    const shimPath = join(tmpDir, "rustfmt");
    const counterPath = join(tmpDir, "calls.log");
    const origPath = process.env.PATH;
    const installShim = (output: string) => {
      rmSync(shimPath, { force: true });
      writeFileSync(
        shimPath,
        `#!/bin/sh\n/bin/cat > /dev/null\necho call >> "${counterPath}"\nprintf '%s\\n' '${output}'\n`,
        "utf8",
      );
      chmodSync(shimPath, 0o755);
    };
    const calls = () =>
      existsSync(counterPath)
        ? readFileSync(counterPath, "utf8").trim().split("\n").filter(Boolean).length
        : 0;
    try {
      resetRustfmtCache();
      process.env.PATH = tmpDir;
      // No rustfmt on PATH: returns input without spawning.
      assert.equal(formatRustCode("fn  a() {}\n"), "fn  a() {}\n");
      assert.equal(calls(), 0);

      installShim("formatted_v1");
      const input = "fn  cached_zero() {}\n";
      assert.equal(formatRustCode(input), "formatted_v1\n");
      assert.equal(calls(), 1);
      // Warm hit: identical input skips spawning rustfmt entirely.
      assert.equal(formatRustCode(input), "formatted_v1\n");
      assert.equal(formatRustCode(input), "formatted_v1\n");
      assert.equal(calls(), 1);

      // Fill the 64-entry LRU, touch `input` to refresh recency, then overflow by 1 entry:
      for (let i = 1; i < 64; i++) {
        assert.equal(formatRustCode(`fn entry_${i}() {}\n`), "formatted_v1\n");
      }
      assert.equal(calls(), 64);
      assert.equal(formatRustCode(input), "formatted_v1\n");
      assert.equal(calls(), 64);
      assert.equal(formatRustCode("fn entry_64() {}\n"), "formatted_v1\n");
      assert.equal(calls(), 65);
      // Recently touched `input` must stay cached; oldest `entry_1` must have been evicted.
      assert.equal(formatRustCode(input), "formatted_v1\n");
      assert.equal(calls(), 65);
      assert.equal(formatRustCode("fn entry_1() {}\n"), "formatted_v1\n");
      assert.equal(calls(), 66);

      // A replaced rustfmt binary (different identity) never serves stale output.
      installShim("formatted_version_2");
      assert.equal(formatRustCode(input), "formatted_version_2\n");
      assert.equal(calls(), 67);
    } finally {
      if (origPath === undefined) delete process.env.PATH;
      else process.env.PATH = origPath;
      resetRustfmtCache();
      rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  test("outlines a 45-arm <Show> chain into #[inline(never)] helpers sharing the view signature", () => {
    const code = emitPage(() => {
      const [section] = useUiState("s0", "section");
      return jsx(Column, {
        class: "w-full h-full",
        children: showChain((i) => section.eq(`s${i}`), 45, (i) => bigArm(i)),
      });
    });
    assertValidRustSyntax(code);

    const helperDefs = countMatches(
      code,
      /#\[inline\(never\)\]\n#\[allow\(unused_variables,[^\n]*clippy::too_many_arguments[^\n]*\]\nfn __draki_view_sub_page_home_\d+\(/g,
    );
    assert.ok(helperDefs >= 45, `expected >= 45 outlined helpers, got ${helperDefs}`);

    // Helper params mirror the enclosing view function exactly.
    const viewSig = /fn view_page_home\(\n([\s\S]*?)\) -> gpui::AnyElement \{/.exec(code);
    const helperSig = /fn __draki_view_sub_page_home_0\(\n([\s\S]*?)\) -> gpui::AnyElement \{/.exec(code);
    assert.ok(viewSig && helperSig);
    assert.equal(helperSig[1], viewSig[1]);
    assert.ok(helperSig[1]!.includes("state: &page_home::State,"));
    assert.ok(
      code.includes("__draki_view_sub_page_home_0(state, router, theme_mode, inputs, window, cx)"),
    );

    // The view function body itself only contains calls, not the 45 inlined arm trees.
    const viewBody = code.slice(code.indexOf("fn view_page_home("));
    const viewEnd = viewBody.indexOf("\n}\n");
    assert.ok(!viewBody.slice(0, viewEnd).includes("Section 7 row 3"));
  });

  test("keeps small chains inline, isolates <For>-scoped arms via __draki_outline, and prevents unbound parent CSE captures", () => {
    const small = emitPage(() => {
      const [section] = useUiState("a", "section");
      return jsx(Column, {
        children: showChain((i) => section.eq(`s${i}`), 2, (i) => jsx(Text, { children: `Small ${i}` })),
      });
    });
    assertValidRustSyntax(small);
    assert.ok(!small.includes("__draki_view_sub_"));

    const inLoop = emitPage(() => {
      const [items] = useUiState(["a", "b"], "items");
      const [section] = useUiState("s0", "section");
      return jsx(For, {
        each: items,
        children: () =>
          jsx(Column, { children: showChain((i) => section.eq(`s${i}`), 5, (i) => bigArm(i)) }),
      });
    });
    assertValidRustSyntax(inLoop);
    // The outer `<For>` itself may be outlined (at most 1 helper), but the 5 inner `<Show>` arms
    // inside the loop MUST use `__draki_outline` rather than lifting into top-level helpers.
    const inLoopTopHelpers = countMatches(inLoop, /fn __draki_view_sub_page_home_\d+\(/g);
    assert.ok(
      inLoopTopHelpers <= 1,
      `arms inside <For> must not lift into top-level helpers (got ${inLoopTopHelpers})`,
    );
    assert.ok(
      countMatches(inLoop, /__draki_outline\(\|\| -> gpui::AnyElement \{/g) >= 5,
      "heavy <Show> arms inside <For> isolate Debug stack via #[inline(never)] __draki_outline",
    );

    const hoisted = emitPage(() => {
      const [items] = useUiState(["alpha", "beta"], "items");
      const [query] = useUiState("", "query");
      const [section] = useUiState("s0", "section");
      const filtered = items.filter((item) => item.containsCi(query));
      return jsxs(Column, {
        children: [
          jsx(Text, { children: filtered.len() }),
          showChain(
            (i) => section.eq(`s${i}`),
            5,
            (i) => (i % 2 === 0 ? jsxs(Column, { children: [bigArm(i), jsx(Text, { children: filtered.len() })] }) : bigArm(i)),
          ),
        ],
      });
    });
    assertValidRustSyntax(hoisted);
    const outlined = Array.from(hoisted.matchAll(/fn __draki_view_sub_page_home_\d+\(/g)).length;
    assert.ok(outlined >= 5, `expected all 5 arms to outline with isolated hoist pools, got ${outlined}`);
    for (const m of hoisted.matchAll(/fn __draki_view_sub_page_home_\d+\([\s\S]*?\n\}\n/g)) {
      const refs = new Set(m[0].match(/\b__draki_c\d+\b/g) ?? []);
      for (const ident of refs) {
        assert.ok(
          m[0].includes(`let ${ident} =`),
          `outlined helper must never capture parent CSE binding ${ident}`,
        );
      }
    }
  });

  test("outlined helpers in layouts drop by-value AnyElement slot params and never outline {children}", () => {
    const layoutIr = runWithEvalContext({}, (ctx) => {
      const [tab] = useUiState("t0", "tab");
      const slot = {
        [Symbol.for("draki.hnode")]: true,
        tag: "Slot",
        spec: { tag: "Slot", allowedProps: new Set(["name"]) },
        rawProps: { name: "children" },
        rawChildren: [],
      };
      const root = validateAndLowerNode(
        jsx(Column, {
          children: showChain(
            (i) => tab.eq(`t${i}`),
            6,
            (i) => (i === 0 ? jsxs(Column, { children: [bigArm(0), slot] }) : bigArm(i)),
          ),
        }) as Parameters<typeof validateAndLowerNode>[0],
        { allowSlot: true, expectedSlots: ["children"] },
      );
      return { root, local_states: ctx.localStates.decls };
    });
    const pageIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "home" })),
    }));
    const tree = singlePageTree(pageIr, { root: layoutIr.root });
    tree.layouts[0]!.ir = {
      version: 1,
      kind: "layout",
      source: "app/layout.tsx",
      root: layoutIr.root,
      local_states: layoutIr.local_states,
    } as AppIrTree["layouts"][number]["ir"];
    const code = generateGpuiAppRs(tree, "/tmp/draki-gpui-perf/src/generated");
    assertValidRustSyntax(code);

    const helpers = countMatches(code, /fn __draki_view_sub_layout_root_\d+\(/g);
    assert.ok(helpers >= 5, `expected >= 5 non-slot outlined layout helpers, got ${helpers}`);
    const helperSig = /fn __draki_view_sub_layout_root_0\(\n([\s\S]*?)\) -> gpui::AnyElement \{/.exec(code);
    assert.ok(helperSig);
    assert.ok(!helperSig[1]!.includes("children: gpui::AnyElement"));
    assert.ok(/fn view_layout_root\([\s\S]*?children: gpui::AnyElement,/.test(code));
    // Verify `{children}` stays directly in `view_layout_root`, never moved into any outlined helper.
    const viewStart = code.indexOf("fn view_layout_root(");
    const viewEnd = code.indexOf("\n}\n", viewStart);
    assert.match(code.slice(viewStart, viewEnd), /\.child\(\s*children\s*\)/);
  });

  test("<For> pre-sizes its element Vec from the iterator size_hint", () => {
    const code = emitPage(() => {
      const [items] = useUiState(["a", "b"], "items");
      return jsx(For, { each: items, children: (item) => jsx(Text, { children: item }) });
    });
    assertValidRustSyntax(code);
    assert.ok(
      code.includes(
        "let __draki_iter = (state.items.iter()).enumerate(); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, item) in __draki_iter {",
      ),
    );
    assert.ok(!code.includes("let mut __draki_items: Vec<gpui::AnyElement> = Vec::new();"));
  });

  test("nested unkeyed <For> ElementIds pack both indices into a u64 with no format!", () => {
    const code = emitPage(() => {
      const [rows, setRows] = useUiState(["a", "b"], "rows");
      const [cols] = useUiState(["x", "y"], "cols");
      return jsx(For, {
        each: rows,
        children: () =>
          jsx(For, {
            each: cols,
            children: (col, j) =>
              jsx(Button, { onClick: setRows.removeAt(j), children: col }),
          }),
      });
    });
    assertValidRustSyntax(code);
    assert.match(
      code,
      /\("page_home_draki_[a-z_]+_\d+", \(\(index as u64\) << 32\) \| \(\(index_1 as u32\) as u64\)\)/,
    );
    assert.ok(!/SharedString::from\(format!\("page_home_draki_[a-z_]+_\d+_\{\}_\{\}"/.test(code));
  });

  test("keyed <For> binds a SharedString key, uses (key, site) ElementIds, and borrows scoped_by_key lookups", () => {
    const code = emitPage(() => {
      const [rows] = useUiState(
        [
          { id: "row-a", label: "Alpha" },
          { id: "row-b", label: "Beta" },
        ],
        "rows",
      );
      return jsx(For, {
        each: rows,
        key: (item: { id: unknown }) => item.id,
        children: (item: { label: unknown }) => {
          const [clicks, setClicks] = useUiState(0, "clicks");
          return jsxs(Row, {
            children: [
              jsx(Text, { children: [item.label, " ", clicks] }),
              jsx(Button, { onClick: setClicks.inc(1), children: "+" }),
            ],
          });
        },
      });
    });
    assertValidRustSyntax(code);
    assert.ok(code.includes("let __draki_key_0 = gpui::SharedString::new(&item.id);"));
    assert.match(code, /\(__draki_key_0\.clone\(\), \d+usize\)/);
    assert.ok(!code.includes("SharedString::from(format!("));
    assert.ok(code.includes(".get(AsRef::<str>::as_ref(&item.id))"));
    assert.ok(!code.includes(".get(&item.id.to_string())"));
  });

  test("static <Svg> emits draki_gpui_core::static_svg while rotated/animated <Svg> keeps gpui::svg().data()", () => {
    const iconXml = '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>';
    const h8 = createHash("sha256").update(iconXml, "utf8").digest("hex").slice(0, 8);
    const constIdent = `SVG_ICON_${h8.toUpperCase()}`;
    const code = emitPage(() =>
      jsxs(Row, {
        children: [
          jsx(Svg, { content: iconXml, class: "w-4 h-4" }),
          jsx(Svg, { content: iconXml, class: "w-4 h-4 animate-spin" }),
        ],
      }),
    );
    assertValidRustSyntax(code);
    assert.ok(
      code.includes(
        `draki_gpui_core::static_svg(gpui::SharedString::new_static("__draki_svg_${h8}"), ${constIdent})`,
      ),
    );
    assert.ok(code.includes(`gpui::svg().data(${constIdent})`));
  });

  test("<Select> and <ComboBox> borrow Vec<String> state options and LazyLock static options", () => {
    const code = emitPage(() => {
      const [theme, setTheme] = useUiState("Light", "theme");
      const [langs] = useUiState(["Rust", "TypeScript"], "langs");
      const [lang, setLang] = useUiState("Rust", "lang");
      return jsxs(Column, {
        children: [
          jsx(Select, {
            options: ["Light", "Dark"],
            value: theme,
            onChange: setTheme,
          }),
          jsx(ComboBox, {
            options: langs,
            value: lang,
            onSelect: setLang,
          }),
        ],
      });
    });
    assertValidRustSyntax(code);
    assert.ok(
      code.includes(
        'static __DRAKI_OPTS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec!["Light".to_string(), "Dark".to_string()]); let __draki_opts: &[String] = &__DRAKI_OPTS;',
      ),
    );
    assert.ok(code.includes("let __draki_opts: &[String] = &(state.langs)[..];"));
    assert.ok(code.includes("let __draki_selected_ref: &str = AsRef::<str>::as_ref(&state.theme);"));
  });

  test("emits SharedString zero-alloc paths, stack highlights, and pre-sized dynamic <RichText>", () => {
    const code = emitPage(() => {
      const [name] = useUiState("Ada", "name");
      const [count] = useUiState(3, "count");
      return jsxs(Column, {
        children: [
          jsx(Text, { children: name }),
          jsx(Radio, { selected: name, label: "Paper", value: "paper" }),
          jsx(Tooltip, { content: "Quick tip", children: jsx(Text, { children: "Hover" }) }),
          jsxs(RichText, {
            children: [
              "Hi ",
              jsx(Span, { class: "font-bold", children: "Static" }),
            ],
          }),
          jsxs(RichText, {
            children: [
              "User ",
              jsx(Span, { class: "underline", children: name }),
              ": ",
              jsx(Span, { class: "font-bold", children: count }),
            ],
          }),
        ],
      });
    });
    assertValidRustSyntax(code);
    assert.ok(code.includes("gpui::SharedString::new(AsRef::<str>::as_ref(&state.name))"));
    assert.ok(code.includes('.label(gpui::SharedString::new_static("Paper"))'));
    assert.ok(
      code.includes(
        'gpui_component::tooltip::Tooltip::new(gpui::SharedString::new_static("Quick tip")).build(window, cx)',
      ),
    );
    assert.ok(code.includes('gpui::StyledText::new("Hi Static").with_highlights([(3usize..9usize,'));
    assert.match(code, /let mut __draki_txt = String::with_capacity\(\d+usize\);/);
    assert.ok(code.includes("Vec::with_capacity(2usize);"));
  });

  test("guards conditional-only .hover(...) refinements so inactive branches skip hover registration", () => {
    const code = emitPage(() => {
      const [active] = useUiState(false, "active");
      return jsxs(Column, {
        children: [
          jsx(Button, { class: "dark:hover:bg-zinc-800", children: "Dark only" }),
          jsx(Button, {
            "data-active": active,
            class: "data-[active]:hover:bg-blue-500",
            children: "Data only",
          }),
          jsx(Button, { class: "hover:bg-zinc-100", children: "Always" }),
        ],
      });
    });
    assertValidRustSyntax(code);
    assert.ok(code.includes("if __draki_dark { __el = __el.hover("));
    assert.ok(code.includes("if __draki_d0 { __el = __el.hover("));
    // Total 3 hover registrations: 2 conditional-guarded + 1 unconditional ("Always").
    assert.equal(countMatches(code, /\.hover\(/g), 3);
    assert.equal(countMatches(code, /if __draki_(?:dark|d0) \{ __el = __el\.hover\(/g), 2);
  });
});
