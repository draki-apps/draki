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
import { formatRustCode, generateGpuiAppRs, minifySvgXml } from "../src/index.ts";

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
    appDir: "/tmp/draki-gpui-size/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: "/tmp/draki-gpui-size/app/page.tsx",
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
  const code = generateGpuiAppRs(tree, "/tmp/draki-gpui-size/src/generated", {
    devtools: Boolean(opts?.devtools),
  });
  return { code, formatted: formatRustCode(code) };
}

describe("@draki/gpui-core codegen size & structure optimizations", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("minifySvgXml strips XML prolog, comments, inter-tag whitespace, and multi-line path whitespace while preserving text/CDATA/hashes", () => {
    const prettySvg = `\uFEFF<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<!-- Heroicon sample -->
<svg
  xmlns="http://www.w3.org/2000/svg"
  viewBox="  0   0  24   24 "
  fill="none"
  stroke="currentColor"
>
  <!-- inner path comment -->
  <path
    stroke-linecap="round"
    d="M 12  2
       L 22  12
       L 12  22 Z"
  />
  <g   transform=" translate( 4 ,  8 ) ">
    <circle   cx="6"   cy="6"   r="4"  />
  </g>
</svg>
`;
    const min = minifySvgXml(prettySvg);
    assert.ok(!min.includes("<?xml"));
    assert.ok(!min.includes("<!DOCTYPE"));
    assert.ok(!min.includes("<!--"));
    assert.ok(!min.includes("\n"));
    assert.ok(min.includes('viewBox="0 0 24 24"'));
    assert.ok(min.includes('d="M 12 2 L 22 12 L 12 22 Z"'));
    assert.ok(min.includes("><path "));
    assert.ok(
      Buffer.byteLength(min, "utf8") < Buffer.byteLength(prettySvg, "utf8") * 0.55,
      `expected >45% SVG byte reduction, got ${min.length} vs ${prettySvg.length}`,
    );

    // Empty and BOM/whitespace-only inputs.
    assert.equal(minifySvgXml(""), "");
    assert.equal(minifySvgXml("\uFEFF  \n\t  "), "");

    // Preserves DOCTYPE internal entity subsets, quoted `>`, non-collapsing attribute spaces,
    // significant text/CDATA/xml:space="preserve", and nested xml:space="default" override.
    const entitySvg =
      '<!DOCTYPE svg [ <!ENTITY dot "M0 0h1v1H0z"> ]>\n<svg viewBox="0 0 2 2" aria-label="A   B > C">\n  <path d=\'\n    &dot;\n  \'/>\n</svg>';
    assert.equal(
      minifySvgXml(entitySvg),
      '<!DOCTYPE svg [ <!ENTITY dot "M0 0h1v1H0z"> ]><svg viewBox="0 0 2 2" aria-label="A   B > C"><path d=\'&dot;\'/></svg>',
    );

    const textSvg =
      '<svg viewBox="0 0 100 20">\n  <text x="0" y="15">Hello   World</text>\n  <tspan>  spaced  </tspan>\n  <style><![CDATA[ .a { fill: red; } ]]></style>\n  <g xml:space="preserve">  <g xml:space="default">\n    <rect width="1" height="1"/>\n  </g>  </g>\n</svg>';
    const minText = minifySvgXml(textSvg);
    assert.ok(minText.includes('<text x="0" y="15">Hello   World</text><tspan>  spaced  </tspan>'));
    assert.ok(minText.includes("<![CDATA[ .a { fill: red; } ]]>"));
    assert.ok(
      minText.includes(
        '<g xml:space="preserve">  <g xml:space="default"><rect width="1" height="1"/></g>  </g>',
      ),
    );

    // Already-minimal SVG remains byte-identical so content-addressed SHA-256 hashes never drift.
    const canonical = '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>';
    assert.equal(minifySvgXml(canonical), canonical);
    const expectedH8 = createHash("sha256").update(canonical, "utf8").digest("hex").slice(0, 8).toUpperCase();

    // Pretty-printed and pre-minified copies of the same SVG deduplicate into ONE SVG_ICON_<H8> constant.
    const prettyCanonical = `<?xml version="1.0"?>\n<!-- icon -->\n<svg  viewBox="0  0 16 16">\n  <circle cx="8" cy="8" r="6" />\n</svg>\n`;
    const { formatted } = buildTree(() =>
      jsxs(Row, {
        children: [
          jsx(Svg, { content: canonical, class: "w-4 h-4" }),
          jsx(Svg, { content: prettyCanonical, class: "w-5 h-5" }),
        ],
      }),
    );
    assertValidFormattedRust(formatted);
    const svgConsts = Array.from(formatted.matchAll(/const (SVG_ICON_[0-9A-F]{8}): &\[u8\]/g)).map(
      (m) => m[1],
    );
    assert.deepEqual(svgConsts, [`SVG_ICON_${expectedH8}`]);
  });

  test("hoists repeated Tailwind chains (>= 3x) before .child(...), leaves < 3x inline, merges light/dark fluently, and deduplicates RichText HighlightStyles", () => {
    const { formatted } = buildTree(() => {
      const proseCards = Array.from({ length: 6 }, (_, i) =>
        jsx(Container, {
          class:
            "w-full p-4 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900",
          children: jsxs(Column, {
            class: "w-full gap-2",
            children: [
              jsx(Text, {
                class: "text-base font-semibold text-zinc-900 dark:text-zinc-100",
                children: `Heading ${i}`,
              }),
              jsx(Text, {
                class: "text-sm leading-relaxed text-zinc-600 dark:text-zinc-400",
                children: `Paragraph body ${i}`,
              }),
            ],
          }),
        }),
      );
      // 3x pure-light chain exercises 1-arg `fn __draki_st_<K><E: gpui::Styled>(el: E)` (`usesDark = false`).
      const lightPills = Array.from({ length: 3 }, (_, i) =>
        jsx(Container, {
          class: "w-full px-4 py-2 rounded-lg bg-emerald-50 border border-emerald-300",
          children: jsx(Text, { children: `Light ${i}` }),
        }),
      );
      // 3x `font-mono` chain references `&**cx` and MUST NOT hoist into module-level `__draki_st_*`.
      const monoLabels = Array.from({ length: 3 }, (_, i) =>
        jsx(Text, {
          class: "font-mono text-sm text-zinc-700 dark:text-zinc-300",
          children: `mono_${i}`,
        }),
      );
      // Infrequent 2x style must remain inline without hoisting a helper.
      const rareBadges = Array.from({ length: 2 }, (_, i) =>
        jsx(Container, {
          class: "px-5 py-3 rounded-2xl bg-[#fef3c7] border border-amber-400",
          children: jsx(Text, { children: `Rare ${i}` }),
        }),
      );
      // RichText with >= 3 identical syntax-token spans hoists local HighlightStyle bindings.
      const codeBlock = jsxs(RichText, {
        children: [
          jsx(Span, { class: "text-purple-600 dark:text-purple-400 font-semibold", children: "fn" }),
          " main() { ",
          jsx(Span, { class: "text-purple-600 dark:text-purple-400 font-semibold", children: "let" }),
          " x = 1; ",
          jsx(Span, { class: "text-purple-600 dark:text-purple-400 font-semibold", children: "return" }),
          "; }",
        ],
      });
      return jsxs(Column, {
        class: "w-full gap-4 p-6",
        children: [...proseCards, ...lightPills, ...monoLabels, ...rareBadges, codeBlock],
      });
    });
    assertValidFormattedRust(formatted);

    // 4 hoisted style helpers (3 dark prose helpers + 1 pure-light pill helper), 0 for 2x rare badge or 3x cx-dependent font-mono.
    const stHelpers = countMatches(formatted, /fn __draki_st_\d+<E: gpui::Styled>/g);
    assert.equal(stHelpers, 4, `expected exactly 4 hoisted __draki_st_* helpers, got ${stHelpers}`);
    assert.equal(
      countMatches(formatted, /fn __draki_st_\d+<E: gpui::Styled>\(el: E\) -> E/g),
      1,
      "expected 1 pure-light __draki_st_* helper without __draki_dark param",
    );
    assert.equal(
      countMatches(formatted, /rgb_u8\(254, 243, 199\)/g),
      2,
      "2x amber-100 badge style must remain inline at both call sites",
    );
    assert.equal(
      countMatches(formatted, /mono_font_family/g),
      3,
      "3x cx-referencing font-mono chains must remain inline inside view scope",
    );
    // Hoisted helper wraps `gpui::div().flex().flex_col()` head BEFORE `.child(...)`.
    assert.match(
      formatted,
      /__draki_st_\d+\(gpui::div\(\)\.flex\(\)\.flex_col\(\),\s*__draki_dark\)\s*\.child\(/,
    );
    // Function-scoped `let __draki_dark = theme_mode.is_dark();` bound once, zero per-widget `{ let mut __el = ... }` dark blocks.
    assert.equal(
      countMatches(formatted, /let __draki_dark = theme_mode\.is_dark\(\);/g),
      1,
      "expected single function-scoped __draki_dark binding",
    );
    assert.equal(
      countMatches(formatted, /let mut __el =/g),
      0,
      "fluent light/dark merge must eliminate `{ let mut __el = ... }` blocks on paired visual props",
    );
    // RichText HighlightStyle hoisted into `let __hs0 = gpui::HighlightStyle { ... };`
    assert.match(formatted, /let __hs0 = gpui::HighlightStyle \{/);
    assert.ok(countMatches(formatted, /\b__hs0\b/g) >= 4);
  });

  test("bounds generated bytes, lines, outlined fn count, and O(1) --devtools fn overhead on a 24-section MDX + 12-tab app", () => {
    const buildLargeView = () => {
      const [tab, setTab] = useUiState("t0", "tab");
      const [query, setQuery] = useUiState("", "query");
      const proseSections = Array.from({ length: 24 }, (_, i) =>
        jsx(Container, {
          class:
            "w-full p-4 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900",
          children: jsxs(Column, {
            class: "w-full gap-2",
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
        }),
      );

      let tabsChain: unknown = jsx(Text, { children: "Fallback tab" });
      for (let t = 11; t >= 0; t--) {
        tabsChain = jsx(Show, {
          when: tab.eq(`t${t}`),
          fallback: tabsChain,
          children: jsx(Container, {
            class: "w-full p-2 bg-zinc-100 dark:bg-zinc-800 rounded-lg",
            children: jsxs(Row, {
              class: "w-full gap-2 items-center",
              children: [
                jsx(Text, { class: "text-sm font-medium dark:text-white", children: `Active Tab ${t}` }),
                jsx(Text, { class: "text-xs text-zinc-500", children: `Status ${t}` }),
              ],
            }),
          }),
        });
      }

      return jsx(Container, {
        class: "w-full h-full p-6 bg-zinc-50 dark:bg-zinc-950",
        children: jsxs(Column, {
          class: "w-full h-full gap-4",
          children: [
            jsx(Input, { value: query, onChange: setQuery, placeholder: "Search docs..." }),
            tabsChain,
            ...proseSections,
          ],
        }),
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

    // Outliner coalesces 24 sections + 12 small tab arms into a compact set of helpers (not 36+ micro-fns).
    assert.ok(
      prodSubFns >= 2 && prodSubFns <= 12,
      `expected 2..12 coalesced outlined helpers, got ${prodSubFns}`,
    );
    assert.equal(dtSubFns, prodSubFns, "--devtools must not multiply outlined view helper count");

    // --devtools adds only O(1) module-level helper fns (<= 16 including runtime sync/poller fns), NEVER O(N) per-widget fns or `|| None` closures.
    assert.ok(
      dtTotalFns - prodTotalFns <= 18,
      `expected O(1) extra fns under --devtools (<= 18), got ${dtTotalFns - prodTotalFns} (${prodTotalFns} -> ${dtTotalFns})`,
    );
    assert.equal(
      countMatches(dtFmt, /\|\|\s*None\b/g),
      0,
      "compact DevTools must share __draki_dt_none instead of emitting per-node `|| None` closures",
    );

    // Deterministic size & line budgets protecting against codegen bloat regressions.
    assert.ok(prodBytes < 95_000, `expected prod generated bytes < 95 KB, got ${prodBytes}`);
    assert.ok(prodLines < 2_200, `expected prod generated lines < 2,200, got ${prodLines}`);
    assert.ok(dtBytes < 150_000, `expected devtools generated bytes < 150 KB, got ${dtBytes}`);
    assert.ok(dtLines < 2_800, `expected devtools generated lines < 2,800, got ${dtLines}`);
  });
});
