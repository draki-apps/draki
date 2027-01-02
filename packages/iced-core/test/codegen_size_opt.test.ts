import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Column,
  Container,
  Input,
  RichText,
  Row,
  Show,
  Span,
  Svg,
  Text,
  assignDebugNodeIds,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { formatRustCode, generateAppRouterRs, minifySvgXml } from "../src/index.ts";

function assertValidFormattedRust(code: string): string {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
    return code;
  }
  assert.equal(res.status, 0, `Generated Rust failed rustfmt:\n${res.stderr}`);
  return res.stdout;
}

function countMatches(code: string, re: RegExp): number {
  return Array.from(code.matchAll(re)).length;
}

function buildTree(
  buildPage: () => unknown,
  opts?: { devtools?: boolean },
): { code: string; formatted: string } {
  const ir = runWithEvalContext({}, (ctx) => {
    const root = validateAndLowerNode(buildPage() as Parameters<typeof validateAndLowerNode>[0]);
    return {
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: ctx.localStates.decls,
      root,
    };
  });
  const tree: AppIrTree = {
    appDir: "/tmp/draki-iced-size/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: "/tmp/draki-iced-size/app/page.tsx",
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: [],
        ir,
      },
    ],
  };
  if (opts?.devtools) {
    assignDebugNodeIds(tree);
  }
  const code = generateAppRouterRs(tree, "/tmp/draki-iced-size/src/generated", {
    devtools: Boolean(opts?.devtools),
  });
  return { code, formatted: formatRustCode(code) };
}

describe("@draki/iced-core codegen size & structure optimizations", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("minifySvgXml minifies verbose SVG literals and deduplicates formatted vs canonical icons into one LazyLock Handle", () => {
    const canonical = '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>';
    const pretty = `\uFEFF<?xml version="1.0" encoding="UTF-8"?>\n<!-- comment -->\n<svg\n  viewBox=" 0  0  16  16 "\n>\n  <circle  cx="8"  cy="8"  r="6" />\n</svg>\n`;
    assert.equal(minifySvgXml(pretty), canonical);

    assert.equal(minifySvgXml(""), "");
    assert.equal(minifySvgXml("\uFEFF  \n\t  "), "");

    const entitySvg =
      '<!DOCTYPE svg [ <!ENTITY dot "M0 0h1v1H0z"> ]>\n<svg viewBox="0 0 2 2" aria-label="A   B > C">\n  <path d=\'\n    &dot;\n  \'/>\n</svg>';
    assert.equal(
      minifySvgXml(entitySvg),
      '<!DOCTYPE svg [ <!ENTITY dot "M0 0h1v1H0z"> ]><svg viewBox="0 0 2 2" aria-label="A   B > C"><path d=\'&dot;\'/></svg>',
    );

    const textPreserved =
      '<svg viewBox="0 0 80 20">\n  <text x="2" y="12">Keep   spaces</text>\n  <g xml:space="preserve">  <g xml:space="default">\n    <rect width="1" height="1"/>\n  </g>  </g>\n</svg>';
    const minPreserved = minifySvgXml(textPreserved);
    assert.ok(minPreserved.includes('<text x="2" y="12">Keep   spaces</text>'));
    assert.ok(
      minPreserved.includes(
        '<g xml:space="preserve">  <g xml:space="default"><rect width="1" height="1"/></g>  </g>',
      ),
    );

    const expectedH8 = createHash("sha256").update(canonical, "utf8").digest("hex").slice(0, 8).toUpperCase();
    const { formatted } = buildTree(() =>
      jsxs(Row, {
        children: [
          jsx(Svg, { content: canonical, class: "w-4 h-4" }),
          jsx(Svg, { content: pretty, class: "w-5 h-5" }),
          jsx(Svg, { content: pretty, class: "w-6 h-6" }),
          jsx(Svg, { content: canonical, class: "w-7 h-7" }),
        ],
      }),
    );
    assertValidFormattedRust(formatted);
    const handles = Array.from(
      formatted.matchAll(/static (SVG_ICON_[0-9A-F]{8}): std::sync::LazyLock/g),
    ).map((m) => m[1]);
    assert.deepEqual(handles, [`SVG_ICON_${expectedH8}`]);
    // 4 default-tinted SVGs exceed MIN_NET_BYTE_SAVINGS and hoist into __draki_svg_st_0.
    assert.ok(formatted.includes("fn __draki_svg_st_0("));
    assert.equal(countMatches(formatted, /\.style\(__draki_svg_st_0\)/g), 4);
  });

  test("hoists repeated Iced fonts, text/container/button/input/branched-data style closures (>= 3x) while keeping < 3x inline", () => {
    const { formatted } = buildTree(() => {
      const [active, setActive] = useUiState(false, "active");
      const [val, setVal] = useUiState("", "val");

      const cards = Array.from({ length: 4 }, (_, i) =>
        jsxs(Container, {
          class:
            "w-full p-4 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900",
          children: [
            jsx(Text, {
              class: "text-base font-bold text-zinc-900 dark:text-zinc-100",
              children: `Card Title ${i}`,
            }),
            jsx(Button, {
              "data-active": active,
              class:
                "px-3 py-1.5 rounded-lg bg-zinc-200 dark:bg-zinc-800 data-[active=true]:bg-blue-600",
              onClick: setActive.toggle,
              children: `Toggle ${i}`,
            }),
            jsx(Input, {
              class: "px-3 py-2 rounded-lg border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-950",
              value: val,
              onChange: setVal,
            }),
          ],
        }),
      );

      // 2x infrequent container stays inline.
      const rareBoxes = Array.from({ length: 2 }, (_, i) =>
        jsx(Container, {
          class: "p-5 rounded-2xl bg-[#fef3c7] border border-amber-400",
          children: jsx(Text, { children: `Rare ${i}` }),
        }),
      );

      // RichText with >= 3 repeated token spans hoists local __sf0 / __sc0 bindings.
      const highlighted = jsxs(RichText, {
        children: [
          jsx(Span, { class: "font-bold text-purple-600", children: "pub" }),
          " ",
          jsx(Span, { class: "font-bold text-purple-600", children: "fn" }),
          " main() { ",
          jsx(Span, { class: "font-bold text-purple-600", children: "let" }),
          " y = 2; }",
        ],
      });

      return jsxs(Column, {
        class: "w-full gap-3 p-4",
        children: [...cards, ...rareBoxes, highlighted],
      });
    });
    assertValidFormattedRust(formatted);

    assert.ok(formatted.includes("const __DRAKI_FONT_0: iced::Font ="));
    assert.equal(countMatches(formatted, /fn __draki_box_st_\d+\(/g), 1);
    assert.equal(countMatches(formatted, /\.font\(__DRAKI_FONT_0\)/g), 4);
    assert.equal(countMatches(formatted, /\.style\(__draki_box_st_0\)/g), 4);
    assert.equal(countMatches(formatted, /\.style\(__draki_txt_st_0\)/g), 4);
    assert.equal(countMatches(formatted, /\.style\(__draki_btn_st_0\)/g), 4);
    assert.equal(countMatches(formatted, /\.style\(__draki_btn_st_1\)/g), 4);
    assert.equal(countMatches(formatted, /\.style\(__draki_inp_st_0\)/g), 4);
    // 2x rare box remains inline (#fef3c7 = 254, 243, 199).
    assert.equal(countMatches(formatted, /from_rgb8\(254, 243, 199\)/g), 2);
    // RichText span font/color hoisted locally and applied across all 3 spans.
    assert.match(formatted, /let __sf0 = iced::Font \{/);
    assert.match(formatted, /let __sc0 = iced::Color::from_rgb8\(/);
    assert.equal(countMatches(formatted, /\.font\(__sf0\)\s*\.color\(__sc0\)/g), 3);
  });

  test("bounds Iced generated bytes, lines, outlined fn count, and O(1) --devtools fn overhead on a 24-section MDX + 12-tab app", () => {
    const buildLargeView = () => {
      const [tab, setTab] = useUiState("t0", "tab");
      const [query, setQuery] = useUiState("", "query");
      const proseSections = Array.from({ length: 24 }, (_, i) =>
        jsxs(Container, {
          class:
            "w-full p-4 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900",
          children: [
            jsx(Text, {
              class: "text-base font-semibold text-zinc-900 dark:text-zinc-100",
              children: `Doc Section ${i}`,
            }),
            jsx(Text, {
              class: "text-xs text-zinc-600 dark:text-zinc-400",
              children: `Detailed technical prose paragraph ${i} with repeated Tailwind classes.`,
            }),
            jsx(Button, {
              class:
                "px-3 py-1.5 rounded-lg bg-blue-600 dark:bg-blue-500 text-white hover:bg-blue-700 dark:hover:bg-blue-400",
              onClick: setTab(`t${i % 12}`),
              children: `Open ${i}`,
            }),
          ],
        }),
      );

      let tabsChain: unknown = jsx(Text, { children: "Fallback tab" });
      for (let t = 11; t >= 0; t--) {
        tabsChain = jsx(Show, {
          when: tab.eq(`t${t}`),
          fallback: tabsChain,
          children: jsxs(Row, {
            class: "w-full gap-2 p-2 items-center",
            children: [
              jsx(Text, { class: "text-sm font-medium dark:text-white", children: `Active Tab ${t}` }),
              jsx(Text, { class: "text-xs text-zinc-500", children: `Status ${t}` }),
            ],
          }),
        });
      }

      return jsxs(Column, {
        class: "w-full h-full gap-4 p-6",
        children: [
          jsx(Input, { value: query, onChange: setQuery, placeholder: "Search docs..." }),
          tabsChain,
          ...proseSections,
        ],
      });
    };

    const prod = buildTree(buildLargeView, { devtools: false });
    const dt = buildTree(buildLargeView, { devtools: true });
    const prodFmt = assertValidFormattedRust(prod.formatted);
    const dtFmt = assertValidFormattedRust(dt.formatted);

    const prodBytes = Buffer.byteLength(prodFmt, "utf8");
    const dtBytes = Buffer.byteLength(dtFmt, "utf8");
    const prodLines = prodFmt.split("\n").length;
    const dtLines = dtFmt.split("\n").length;
    const prodSubFns = countMatches(prodFmt, /fn __draki_view_sub_/g);
    const dtSubFns = countMatches(dtFmt, /fn __draki_view_sub_/g);
    const prodTotalFns = countMatches(prodFmt, /\bfn [A-Za-z_][A-Za-z0-9_]*\b/g);
    const dtTotalFns = countMatches(dtFmt, /\bfn [A-Za-z_][A-Za-z0-9_]*\b/g);

    assert.ok(
      prodSubFns >= 2 && prodSubFns <= 12,
      `expected 2..12 coalesced outlined helpers, got ${prodSubFns}`,
    );
    assert.equal(dtSubFns, prodSubFns, "--devtools must not multiply outlined view helper count");

    assert.ok(
      dtTotalFns - prodTotalFns <= 20,
      `expected O(1) extra fns under --devtools (<= 20), got ${dtTotalFns - prodTotalFns} (${prodTotalFns} -> ${dtTotalFns})`,
    );
    assert.equal(
      countMatches(dtFmt, /\|\|\s*None\b/g),
      0,
      "compact DevTools must share __draki_dt_none instead of emitting per-node `|| None` closures",
    );

    assert.ok(prodBytes < 125_000, `expected prod generated bytes < 125 KB, got ${prodBytes}`);
    assert.ok(prodLines < 3_300, `expected prod generated lines < 3,300, got ${prodLines}`);
    assert.ok(dtBytes < 185_000, `expected devtools generated bytes < 185 KB, got ${dtBytes}`);
    assert.ok(dtLines < 4_800, `expected devtools generated lines < 4,800, got ${dtLines}`);
  });
});
