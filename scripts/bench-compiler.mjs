#!/usr/bin/env tsx
/**
 * Compile-time throughput & incremental rebuild benchmarks for Draki's
 * TypeScript pipeline (Tailwind, core guard/style transform, MDX/Shiki,
 * GPUI/Iced codegen, and incremental `buildProject`).
 *
 * Usage:
 *   tsx scripts/bench-compiler.mjs [--filter <substr>] [--json] [--quick]
 */
import { mkdtemp, readFile, rm, stat, writeFile, mkdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath } from "node:url";

import {
  Button,
  buildProject,
  clearRegisteredAssets,
  discoverAndEvaluateAppTree,
  prepareStylePluginForProject,
  resolveEngineCapabilities,
  setActiveStylePlugin,
  transformStylesToIr,
  withCompilerPluginsAsync,
  prepareCompilerPluginsForProject,
} from "../packages/core/src/index.ts";
import { assertNoDynamicStateBranching } from "../packages/core/src/guard.ts";
import { DRAKI_PRIMITIVE_SYMBOL } from "../packages/core/src/types/base.ts";
import { createStylePlugin } from "../packages/tailwind/src/index.ts";
import {
  clearCompiledMdxSources,
  disposeShiki,
  highlightCodeSync,
  prepareMdxProject,
} from "../packages/mdx/src/index.ts";
import { gpui } from "../packages/gpui-core/src/index.ts";
import { iced } from "../packages/iced-core/src/index.ts";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const BUTTON_SPEC = Button[DRAKI_PRIMITIVE_SYMBOL];

let _sink = 0;

function parseArgs(argv) {
  let filter = "";
  let json = false;
  let quick = false;

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--json") {
      json = true;
    } else if (arg === "--quick") {
      quick = true;
    } else if (arg === "--filter") {
      const next = argv[i + 1];
      if (next === undefined) {
        throw new Error("--filter requires a substring argument");
      }
      filter = next.toLowerCase();
      i += 1;
    } else if (arg.startsWith("--filter=")) {
      filter = arg.slice("--filter=".length).toLowerCase();
    } else if (arg === "-h" || arg === "--help") {
      console.log("Usage: tsx scripts/bench-compiler.mjs [--filter <substr>] [--json] [--quick]");
      process.exit(0);
    } else {
      throw new Error(`Unknown CLI argument: ${arg}`);
    }
  }

  return { filter, json, quick };
}

function round(value, digits = 3) {
  const factor = 10 ** digits;
  return Math.round(value * factor) / factor;
}

function percentile(sorted, p) {
  if (sorted.length === 0) return 0;
  if (sorted.length === 1) return sorted[0];
  const idx = (sorted.length - 1) * p;
  const lo = Math.floor(idx);
  const hi = Math.ceil(idx);
  if (lo === hi) return sorted[lo];
  const frac = idx - lo;
  return sorted[lo] * (1 - frac) + sorted[hi] * frac;
}

function summarize(name, rawSamples, { warmup, opsPerSample, unit, counters }) {
  const sorted = [...rawSamples].sort((a, b) => a - b);
  const medianMs = percentile(sorted, 0.5);
  const p95Ms = percentile(sorted, 0.95);
  const minMs = sorted[0] ?? 0;
  const maxMs = sorted[sorted.length - 1] ?? 0;
  const opsPerSec = medianMs > 0 ? (opsPerSample * 1000) / medianMs : 0;

  return {
    name,
    samples: sorted.length,
    warmup,
    opsPerSample,
    unit,
    medianMs: round(medianMs),
    p95Ms: round(p95Ms),
    minMs: round(minMs),
    maxMs: round(maxMs),
    opsPerSec: round(opsPerSec, 1),
    ...(counters ? { counters } : {}),
  };
}

function measureSync(name, opts) {
  const { warmup, samples, opsPerSample = 1, unit = "ops/s", run, beforeSample, afterSample } = opts;
  for (let i = 0; i < warmup; i += 1) {
    beforeSample?.();
    run();
    afterSample?.();
  }
  const timings = [];
  let counters;
  for (let i = 0; i < samples; i += 1) {
    beforeSample?.();
    const t0 = performance.now();
    const res = run();
    const t1 = performance.now();
    afterSample?.();
    timings.push(t1 - t0);
    if (i === samples - 1 && res && typeof res === "object" && "counters" in res) {
      counters = res.counters;
    }
  }
  return summarize(name, timings, { warmup, opsPerSample, unit, counters });
}

async function measureAsync(name, opts) {
  const { warmup, samples, opsPerSample = 1, unit = "ops/s", run, beforeSample, afterSample } = opts;
  for (let i = 0; i < warmup; i += 1) {
    await beforeSample?.();
    await run();
    await afterSample?.();
  }
  const timings = [];
  let counters;
  for (let i = 0; i < samples; i += 1) {
    await beforeSample?.();
    const t0 = performance.now();
    const res = await run();
    const t1 = performance.now();
    await afterSample?.();
    timings.push(t1 - t0);
    if (i === samples - 1 && res && typeof res === "object" && "counters" in res) {
      counters = res.counters;
    }
  }
  return summarize(name, timings, { warmup, opsPerSample, unit, counters });
}

function sleepMs(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

// ---------------------------------------------------------------------------
// Realistic Tailwind fixtures (all valid Draki-supported Tailwind v4 utilities)
// ---------------------------------------------------------------------------

const REUSED_CLASS_STRINGS = [
  "w-full p-6 rounded-xl bg-neutral-900 border border-neutral-800",
  "w-full px-4 py-2 rounded-lg bg-neutral-950 border border-neutral-800",
  "w-full px-3 py-1.5 text-neutral-100 hover:bg-neutral-800 rounded-md",
  "p-2 text-neutral-400 dark:text-neutral-500 bg-neutral-900 dark:bg-neutral-950",
  "rounded-md px-3 py-1.5 bg-blue-600 hover:bg-blue-500 text-white",
  "rounded-md px-3 py-1.5 border border-neutral-700 bg-neutral-900 hover:bg-neutral-800 text-neutral-100",
  "w-full h-10 px-3 rounded-lg border border-neutral-700 bg-neutral-950 text-neutral-100",
  "w-full p-4 rounded-lg bg-neutral-900 dark:bg-neutral-950 shadow-md",
  "p-4 rounded-xl bg-zinc-900 dark:bg-zinc-950 border border-zinc-800",
  "px-5 py-3 rounded-lg bg-slate-900 dark:bg-slate-950 text-slate-100",
  "px-2.5 py-1 rounded-full bg-emerald-950 text-emerald-300 border border-emerald-800",
  "px-2.5 py-1 rounded-full bg-amber-950 text-amber-300 border border-amber-800",
  "px-2.5 py-1 rounded-full bg-red-950 text-red-300 border border-red-800",
  "w-full h-full p-8 bg-neutral-950 text-neutral-100 overflow-hidden",
  "min-w-0 flex-1 p-3 rounded-md bg-neutral-900 border border-neutral-800",
  "shrink-0 w-64 h-full p-4 border-r border-neutral-800 bg-neutral-900",
  "w-full px-5 py-3 border-b border-neutral-800 bg-neutral-900",
  "p-3 rounded-md bg-neutral-800 hover:bg-neutral-700 active:bg-neutral-600 text-neutral-100",
  "w-full p-4 rounded-xl border border-neutral-700 bg-neutral-900 shadow-sm",
  "w-full pt-4 border-t border-neutral-800 bg-neutral-950 dark:bg-neutral-900",
];

function buildUniqueClassStrings(count) {
  const palette = ["slate", "gray", "zinc", "neutral", "stone", "red", "amber", "emerald", "sky", "indigo"];
  const list = [];
  for (let i = 0; i < count; i += 1) {
    const color = palette[i % palette.length];
    const shade = 200 + ((i % 7) * 100);
    const padPx = 4 + (i * 2);
    const widthPx = 120 + (i * 7);
    const radiusPx = 2 + (i % 18);
    list.push(
      `p-[${padPx}px] w-[${widthPx}px] rounded-[${radiusPx}px] bg-${color}-${shade} text-${color}-${shade >= 500 ? 100 : 900} border border-${color}-500 min-h-[${24 + i}px]`,
    );
  }
  return list;
}

function build500NodeTokenLists() {
  const uniqueStrings = buildUniqueClassStrings(50);
  const allStrings = [];
  // 450 nodes reuse 20 realistic strings; 50 nodes each carry a unique string.
  for (let i = 0; i < 450; i += 1) {
    allStrings.push(REUSED_CLASS_STRINGS[i % REUSED_CLASS_STRINGS.length]);
  }
  for (let i = 0; i < 50; i += 1) {
    allStrings.push(uniqueStrings[i]);
  }
  return allStrings.map((s) => s.split(/\s+/).filter(Boolean));
}

// ---------------------------------------------------------------------------
// Synthetic ~50KB TSX generators for source guard benchmarks
// ---------------------------------------------------------------------------

function buildStatic50kbTsx() {
  const header = [
    `import { Button, Column, Container, Row, Text } from "@draki/core";`,
    ``,
    `interface CardProps {`,
    `  title: string;`,
    `  subtitle: string;`,
    `  badge: string;`,
    `  highlighted?: boolean;`,
    `}`,
    ``,
    `function metricLabel(index: number, prefix: string): string {`,
    `  if (index === 0) return prefix + " Overview";`,
    `  if (index % 2 === 0) return prefix + " Even #" + String(index);`,
    `  return prefix + " Odd #" + String(index);`,
    `}`,
    ``,
  ].join("\n");

  const blocks = [header];
  let totalLen = header.length;
  let i = 0;
  while (totalLen < 50 * 1024) {
    const block = [
      `export function StaticSection${i}(props: CardProps) {`,
      `  const heading = metricLabel(${i}, props.title);`,
      `  const tone = props.highlighted ? "bg-indigo-950 border-indigo-500" : "bg-neutral-900 border-neutral-800";`,
      `  const spacing = ${i % 2 === 0} ? "gap-4 p-6" : "gap-2 p-4";`,
      `  return (`,
      `    <Container class={"rounded-xl border " + tone + " " + spacing}>`,
      `      <Column class="gap-3 w-full">`,
      `        <Row class="items-center justify-between gap-2">`,
      `          <Text class="text-lg font-semibold text-white">{heading}</Text>`,
      `          <Text class="text-xs font-medium text-emerald-400">{props.badge}</Text>`,
      `        </Row>`,
      `        <Text class="text-sm text-neutral-400">{props.subtitle}</Text>`,
      `        <Row class="gap-2 items-center">`,
      `          <Button class="px-3 py-1.5 rounded-md bg-blue-600 text-white text-sm">Inspect</Button>`,
      `          <Button class="px-3 py-1.5 rounded-md border border-neutral-700 text-neutral-200 text-sm">Dismiss</Button>`,
      `        </Row>`,
      `      </Column>`,
      `    </Container>`,
      `  );`,
      `}`,
      ``,
    ].join("\n");
    blocks.push(block);
    totalLen += block.length;
    i += 1;
  }

  return blocks.join("\n");
}

function buildDynamic50kbTsx() {
  const header = [
    `import { Button, Column, Container, For, Row, Show, Text, useUiState } from "@draki/core";`,
    `import { actions, model } from "./.draki/page.gen";`,
    ``,
    `export default function DynamicDashboard() {`,
    `  const [activeTab, setActiveTab] = useUiState("overview", "active_tab");`,
    `  const [searchQuery, setSearchQuery] = useUiState("", "search_query");`,
    `  const [showDetails, setShowDetails] = useUiState(true, "show_details");`,
    `  const [selectedCount, setSelectedCount] = useUiState(0, "selected_count");`,
    `  const state = model;`,
    ``,
    `  return (`,
    `    <Container class="w-full h-full p-6 bg-neutral-950">`,
    `      <Column class="gap-4 w-full">`,
  ].join("\n");

  const footer = [
    `      </Column>`,
    `    </Container>`,
    `  );`,
    `}`,
    ``,
  ].join("\n");

  const blocks = [header];
  let totalLen = header.length + footer.length;
  let i = 0;
  while (totalLen < 50 * 1024) {
    const block = [
      `        <Container class="p-4 rounded-xl bg-neutral-900 border border-neutral-800">`,
      `          <Column class="gap-2 w-full">`,
      `            <Row class="items-center justify-between gap-3">`,
      `              <Text class="text-sm font-semibold text-white">{state.items.len().eq(${i}).branch("Exact ${i}", "Group ${i}")}</Text>`,
      `              <Text class="text-xs text-neutral-400">{selectedCount.add(${i})}</Text>`,
      `              <Button onClick={setSelectedCount(selectedCount.add(1))}>Select ${i}</Button>`,
      `            </Row>`,
      `            <Show when={showDetails.and(activeTab.eq("overview"))}>`,
      `              <Text class="text-xs text-neutral-300">{searchQuery.branch("Filtered", "All items")} · {state.summary}</Text>`,
      `            </Show>`,
      `            <For each={state.rows} key={(item) => item.id}>`,
      `              {(item, idx) => (`,
      `                <Row class="items-center justify-between gap-2 px-3 py-1.5 rounded-md bg-neutral-950">`,
      `                  <Text class="text-xs text-neutral-200">{item.label}</Text>`,
      `                  <Text class="text-xs text-emerald-400">{idx.add(${i})}</Text>`,
      `                  <Button onClick={actions.toggleItem}>Toggle</Button>`,
      `                </Row>`,
      `              )}`,
      `            </For>`,
      `          </Column>`,
      `        </Container>`,
    ].join("\n");
    blocks.push(block);
    totalLen += block.length;
    i += 1;
  }
  blocks.push(footer);

  return blocks.join("\n");
}

// ---------------------------------------------------------------------------
// Synthetic MDX project generator (12 files, 24 repeated + unique code blocks)
// ---------------------------------------------------------------------------

const SHARED_SNIPPETS = [
  {
    lang: "typescript",
    code: [
      `import { Column, Container, Text, useUiState } from "@draki/core";`,
      ``,
      `export function CounterCard() {`,
      `  const [count, setCount] = useUiState(0, "count");`,
      `  return (`,
      `    <Container class="p-4 rounded-xl bg-neutral-900">`,
      `      <Column class="gap-2">`,
      `        <Text class="text-lg font-bold text-white">{count}</Text>`,
      `      </Column>`,
      `    </Container>`,
      `  );`,
      `}`,
    ].join("\n"),
  },
  {
    lang: "rust",
    code: [
      `use draki_contract::{draki_actions, draki_model};`,
      ``,
      `#[draki_model]`,
      `#[derive(Debug, Clone, Default)]`,
      `pub struct State {`,
      `    pub count: i32,`,
      `    pub label: String,`,
      `}`,
      ``,
      `#[draki_actions]`,
      `impl State {`,
      `    pub fn increment(&mut self) { self.count += 1; }`,
      `}`,
    ].join("\n"),
  },
  {
    lang: "typescript",
    code: [
      `export interface TableColumn<T> {`,
      `  id: string;`,
      `  header: string;`,
      `  width: number;`,
      `  align?: "left" | "right" | "center";`,
      `  accessor: (row: T) => string | number;`,
      `}`,
    ].join("\n"),
  },
  {
    lang: "rust",
    code: [
      `pub fn compute_total(values: &[f64]) -> f64 {`,
      `    values.iter().copied().fold(0.0, |acc, v| acc + v)`,
      `}`,
    ].join("\n"),
  },
  {
    lang: "typescript",
    code: [
      `export function formatDuration(ms: number): string {`,
      `  if (ms < 1) return \`\${(ms * 1000).toFixed(1)}us\`;`,
      `  if (ms < 1000) return \`\${ms.toFixed(2)}ms\`;`,
      `  return \`\${(ms / 1000).toFixed(2)}s\`;`,
      `}`,
    ].join("\n"),
  },
  {
    lang: "rust",
    code: [
      `#[derive(Debug, Clone, PartialEq, Eq)]`,
      `pub enum ThemeMode {`,
      `    Light,`,
      `    Dark,`,
      `    System,`,
      `}`,
    ].join("\n"),
  },
];

function makeUniqueSnippet(index) {
  if (index % 2 === 0) {
    return {
      lang: "typescript",
      code: [
        `// Unique TypeScript example #${index}`,
        `export interface MetricSample${index} {`,
        `  name: string;`,
        `  medianMs: number;`,
        `  p95Ms: number;`,
        `  iterations: number;`,
        `}`,
        ``,
        `export function summarize${index}(samples: MetricSample${index}[]): number {`,
        `  return samples.reduce((sum, s) => sum + s.medianMs * ${index + 1}, 0);`,
        `}`,
      ].join("\n"),
    };
  }
  return {
    lang: "rust",
    code: [
      `// Unique Rust example #${index}`,
      `#[derive(Debug, Clone)]`,
      `pub struct WidgetNode${index} {`,
      `    pub id: u64,`,
      `    pub width: f32,`,
      `    pub height: f32,`,
      `    pub visible: bool,`,
      `}`,
      ``,
      `impl WidgetNode${index} {`,
      `    pub fn area(&self) -> f32 {`,
      `        if self.visible { self.width * self.height + ${index}.0 } else { 0.0 }`,
      `    }`,
      `}`,
    ].join("\n"),
  };
}

async function createSyntheticMdxDir() {
  const dir = await mkdtemp(path.join(tmpdir(), "draki-bench-mdx-"));
  const blocks = [];

  for (let i = 0; i < 12; i += 1) {
    const shared = SHARED_SNIPPETS[i % SHARED_SNIPPETS.length];
    const unique = makeUniqueSnippet(i);
    blocks.push({ ...shared, duplicate: i >= SHARED_SNIPPETS.length });
    blocks.push({ ...unique, duplicate: false });

    const mdx = [
      `---`,
      `title: "Guide Chapter ${i + 1}"`,
      `order: ${i + 1}`,
      `---`,
      ``,
      `# Guide Chapter ${i + 1}`,
      ``,
      `This document covers compile-time layout lowering, state contracts, and incremental caching for module ${i + 1}.`,
      ``,
      `| Metric | Target | Notes |`,
      `| --- | --- | --- |`,
      `| Cold compile | < 50ms | Includes Shiki grammar preload |`,
      `| Warm rebuild | < 5ms | Reuses cached artifacts |`,
      ``,
      `## Shared Pattern`,
      ``,
      `\`\`\`${shared.lang}`,
      shared.code,
      `\`\`\``,
      ``,
      `## Chapter-Specific Example`,
      ``,
      `\`\`\`${unique.lang}`,
      unique.code,
      `\`\`\``,
      ``,
    ].join("\n");

    await writeFile(path.join(dir, `chapter-${String(i + 1).padStart(2, "0")}.mdx`), mdx, "utf8");
  }

  return { dir, blocks };
}

// ---------------------------------------------------------------------------
// Benchmarks
// ---------------------------------------------------------------------------

async function runTailwindCold(quick) {
  return measureAsync("tailwind.createStylePlugin.cold", {
    warmup: 0,
    samples: quick ? 3 : 5,
    opsPerSample: 1,
    unit: "init/s",
    async run() {
      const plugin = await createStylePlugin({ projectDir: REPO_ROOT });
      const res = plugin.resolveTokens(["p-4", "bg-neutral-900", "text-white"]);
      _sink += res.rules.length;
      return {
        counters: {
          themeVars: res.themeVars.size,
          smokeRules: res.rules.length,
        },
      };
    },
  });
}

async function runTailwindResolve500(quick) {
  const tokenLists = build500NodeTokenLists();
  const totalTokens = tokenLists.reduce((acc, list) => acc + list.length, 0);
  const uniqueTokenSet = new Set(tokenLists.flat());
  let plugin;

  return measureAsync("tailwind.resolveTokens.500nodes", {
    warmup: 1,
    samples: quick ? 3 : 5,
    opsPerSample: tokenLists.length,
    unit: "nodes/s",
    async beforeSample() {
      plugin = await createStylePlugin({ projectDir: REPO_ROOT });
    },
    run() {
      let totalRules = 0;
      let unknownTokens = 0;
      for (const tokens of tokenLists) {
        const res = plugin.resolveTokens(tokens);
        totalRules += res.rules.length;
        unknownTokens += res.unknownTokens.length;
      }
      _sink += totalRules;
      if (unknownTokens > 0) {
        throw new Error(`tailwind.resolveTokens.500nodes hit ${unknownTokens} unknown tokens`);
      }
      return {
        counters: {
          nodes: tokenLists.length,
          reusedTemplates: REUSED_CLASS_STRINGS.length,
          uniqueTemplates: 50,
          totalTokens,
          uniqueTokens: uniqueTokenSet.size,
          totalRules,
          unknownTokens,
        },
      };
    },
  });
}

function runSourceGuardStatic(quick) {
  const source = buildStatic50kbTsx();
  const bytes = Buffer.byteLength(source, "utf8");
  return measureSync("core.sourceGuard.static50kb", {
    warmup: 3,
    samples: quick ? 10 : 25,
    opsPerSample: 1,
    unit: "files/s",
    run() {
      assertNoDynamicStateBranching(source, "synthetic-static-50kb.tsx");
      _sink += 1;
      return {
        counters: {
          bytes,
          kb: round(bytes / 1024, 1),
        },
      };
    },
  });
}

function runSourceGuardDynamic(quick) {
  const source = buildDynamic50kbTsx();
  const bytes = Buffer.byteLength(source, "utf8");
  return measureSync("core.sourceGuard.dynamic50kb", {
    warmup: 3,
    samples: quick ? 10 : 25,
    opsPerSample: 1,
    unit: "files/s",
    run() {
      assertNoDynamicStateBranching(source, "synthetic-dynamic-50kb.tsx");
      _sink += 1;
      return {
        counters: {
          bytes,
          kb: round(bytes / 1024, 1),
        },
      };
    },
  });
}

async function runStyleTransform500(quick) {
  const plugin = await createStylePlugin({ projectDir: REPO_ROOT });
  const tokenLists = build500NodeTokenLists();
  const resolvedList = tokenLists.map((tokens) => plugin.resolveTokens(tokens));

  const calcWidths = [
    "calc(10rem + 24px)",
    "calc((400px - 32px) / 2)",
    "calc(1 / 2 * 100%)",
    "calc(2 / 3 * 100%)",
  ];

  const inlineDeclSets = resolvedList.map((_, i) => [
    { property: "--card-pad", value: `${8 + (i % 6) * 2}px` },
    { property: "--card-radius", value: `${4 + (i % 5) * 2}px` },
    { property: "--card-bg", value: i % 2 === 0 ? "#171717" : "#0f172a" },
    { property: "padding", value: "var(--card-pad)" },
    { property: "border-radius", value: "var(--card-radius)" },
    { property: "background-color", value: "var(--card-bg)" },
    { property: "width", value: calcWidths[i % calcWidths.length] },
  ]);

  const hoverDeclSets = resolvedList.map((_, i) => [
    { property: "background-color", value: i % 2 === 0 ? "#262626" : "#1e293b" },
  ]);

  return measureSync("core.styleTransform.500nodes", {
    warmup: 2,
    samples: quick ? 7 : 15,
    opsPerSample: resolvedList.length,
    unit: "nodes/s",
    run() {
      let propsCount = 0;
      let statesCount = 0;
      let darkPropsCount = 0;
      let dataRulesCount = 0;
      for (let i = 0; i < resolvedList.length; i += 1) {
        const res = transformStylesToIr({
          tag: "Button",
          spec: BUTTON_SPEC,
          classStyles: resolvedList[i],
          inlineDeclarations: inlineDeclSets[i],
          inlineHoverDeclarations: hoverDeclSets[i],
        });
        propsCount += Object.keys(res.props).length;
        statesCount += Object.keys(res.states).length;
        darkPropsCount += Object.keys(res.darkProps).length;
        dataRulesCount += res.dataRules.length;
      }
      _sink += propsCount;
      return {
        counters: {
          nodes: resolvedList.length,
          propsCount,
          statesCount,
          darkPropsCount,
          dataRulesCount,
        },
      };
    },
  });
}

async function runMdxBenchmarks(quick, wanted) {
  const results = [];
  const runCold = wanted("mdx.prepareAndHighlight.12files.coldPrepare");
  const runWarm = wanted("mdx.prepareAndHighlight.12files.warmPrepare");
  const runHighlight = wanted("mdx.prepareAndHighlight.12files.highlight24");
  if (!runCold && !runWarm && !runHighlight) return results;

  const { dir, blocks } = await createSyntheticMdxDir();
  const mdxConfig = {
    shiki: { light: "github-light", dark: "github-dark" },
  };

  try {
    if (runCold) {
      results.push(
        await measureAsync("mdx.prepareAndHighlight.12files.coldPrepare", {
          warmup: 0,
          samples: quick ? 2 : 3,
          opsPerSample: 12,
          unit: "files/s",
          beforeSample() {
            clearCompiledMdxSources();
            disposeShiki();
          },
          async run() {
            const prepared = await prepareMdxProject(dir, mdxConfig);
            _sink += prepared.files.length;
            return {
              counters: {
                files: prepared.files.length,
                languages: prepared.languages.length,
              },
            };
          },
        }),
      );
    }

    // Ensure Shiki and compiled sources are warm for warmPrepare & highlight24.
    if (runWarm || runHighlight) {
      await prepareMdxProject(dir, mdxConfig);
    }

    if (runWarm) {
      results.push(
        await measureAsync("mdx.prepareAndHighlight.12files.warmPrepare", {
          warmup: 1,
          samples: quick ? 3 : 5,
          opsPerSample: 12,
          unit: "files/s",
          async run() {
            const prepared = await prepareMdxProject(dir, mdxConfig);
            _sink += prepared.files.length;
            return {
              counters: {
                files: prepared.files.length,
                languages: prepared.languages.length,
              },
            };
          },
        }),
      );
    }

    if (runHighlight) {
      const duplicateBlocks = blocks.filter((b) => b.duplicate).length;
      const uniqueBlocks = blocks.length - duplicateBlocks;
      results.push(
        measureSync("mdx.prepareAndHighlight.12files.highlight24", {
          warmup: 2,
          samples: quick ? 5 : 11,
          opsPerSample: blocks.length,
          unit: "blocks/s",
          run() {
            let totalLines = 0;
            let totalTokens = 0;
            for (const block of blocks) {
              const highlighted = highlightCodeSync(block.code, block.lang);
              if (!highlighted) {
                throw new Error(`highlightCodeSync returned null for lang="${block.lang}"`);
              }
              totalLines += highlighted.lines.length;
              for (const line of highlighted.lines) {
                totalTokens += line.length;
              }
            }
            _sink += totalTokens;
            return {
              counters: {
                blocks: blocks.length,
                uniqueBlocks,
                duplicateBlocks,
                totalLines,
                totalTokens,
              },
            };
          },
        }),
      );
    }
  } finally {
    clearCompiledMdxSources();
    disposeShiki();
    await rm(dir, { recursive: true, force: true });
  }

  return results;
}

async function runShowcaseCodegen(engine, exampleRelDir, quick) {
  const projectDir = path.join(REPO_ROOT, exampleRelDir);
  const config = JSON.parse(await readFile(path.join(projectDir, "draki.json"), "utf8"));
  const appDir = path.resolve(projectDir, config.appDir ?? "./app");
  const capabilities = resolveEngineCapabilities(engine);

  const targetFormatted =
    engine === "gpui"
      ? gpui({
          outDir: config.outDir ?? "./src/generated",
          defaultTheme: config.defaultTheme ?? "light",
          window: config.window,
          format: true,
        })
      : iced({
          outDir: config.outDir ?? "./src/generated",
          defaultTheme: config.defaultTheme ?? "light",
          window: config.window,
          format: true,
        });

  const targetRaw =
    engine === "gpui"
      ? gpui({
          outDir: config.outDir ?? "./src/generated",
          defaultTheme: config.defaultTheme ?? "light",
          window: config.window,
          format: false,
        })
      : iced({
          outDir: config.outDir ?? "./src/generated",
          defaultTheme: config.defaultTheme ?? "light",
          window: config.window,
          format: false,
        });

  const emitCtx = { projectDir, devtools: false };

  try {
    clearRegisteredAssets();
    await prepareMdxProject(projectDir, config.mdx);
    await prepareStylePluginForProject(projectDir, {
      ...(config.css ? { cssPath: config.css } : {}),
    });

    const evalStart = performance.now();
    const tree = await withCompilerPluginsAsync([], async () => {
      await prepareCompilerPluginsForProject(projectDir, {
        ...(config.plugins ? { plugins: config.plugins } : {}),
        engine,
        engines: [engine],
        capabilities,
      });
      return discoverAndEvaluateAppTree(appDir, { engine, capabilities });
    });
    const evalMs = performance.now() - evalStart;

    const noFmtStart = performance.now();
    const rawFiles = targetRaw.emitAppRouter(tree, emitCtx);
    const emitNoFormatMs = performance.now() - noFmtStart;

    const coldTimings = [];
    const warmTimings = [];
    const samples = quick ? 2 : 3;
    let outputBytes = 0;
    let fileCount = 0;

    for (let i = 0; i < samples; i += 1) {
      const c0 = performance.now();
      const coldFiles = targetFormatted.emitAppRouter(tree, emitCtx);
      coldTimings.push(performance.now() - c0);

      const w0 = performance.now();
      const warmFiles = targetFormatted.emitAppRouter(tree, emitCtx);
      warmTimings.push(performance.now() - w0);

      fileCount = warmFiles.length;
      outputBytes = coldFiles.reduce(
        (sum, f) => sum + (typeof f.content === "string" ? Buffer.byteLength(f.content, "utf8") : f.content.byteLength),
        0,
      );
      _sink += outputBytes + rawFiles.length;
    }

    const coldStats = summarize(`codegen.emitShowcase.${engine}`, coldTimings, {
      warmup: 0,
      opsPerSample: 1,
      unit: "emits/s",
    });
    const warmMedianMs = percentile([...warmTimings].sort((a, b) => a - b), 0.5);

    return {
      ...coldStats,
      counters: {
        evalMs: round(evalMs),
        emitColdMs: coldStats.medianMs,
        emitWarmMs: round(warmMedianMs),
        emitNoFormatMs: round(emitNoFormatMs),
        warmToColdRatio: coldStats.medianMs > 0 ? round(warmMedianMs / coldStats.medianMs, 2) : 0,
        fileCount,
        outputBytes,
        pages: tree.pages.length,
        layouts: tree.layouts.length,
        parallelSlots: tree.parallelSlots?.length ?? 0,
      },
    };
  } finally {
    clearCompiledMdxSources();
    disposeShiki();
    clearRegisteredAssets();
    setActiveStylePlugin(null);
  }
}

async function runBuildIncrementalMtime() {
  const dir = await mkdtemp(path.join(tmpdir(), "draki-bench-incr-"));
  const appDir = path.join(dir, "app");
  await mkdir(appDir, { recursive: true });

  const pageTsx = [
    `import { Column, Container, Text, useUiState } from "@draki/core";`,
    ``,
    `export default function HomePage() {`,
    `  const [active, setActive] = useUiState(false, "active");`,
    `  return (`,
    `    <Container style={{ width: "100%", height: "100%", padding: 24, backgroundColor: "#0a0a0a" }}>`,
    `      <Column style={{ gap: 12 }}>`,
    `        <Text style={{ fontSize: 20, fontWeight: "bold", color: "#ffffff" }}>Incremental Mtime Bench</Text>`,
    `        {active.branch(`,
    `          <Text style={{ fontSize: 14, color: "#34d399" }}>Active</Text>,`,
    `          <Text style={{ fontSize: 14, color: "#a3a3a3" }}>Idle</Text>,`,
    `        )}`,
    `      </Column>`,
    `    </Container>`,
    `  );`,
    `}`,
    ``,
  ].join("\n");

  await writeFile(path.join(appDir, "page.tsx"), pageTsx, "utf8");

  const config = {
    appDir: "./app",
    target: gpui({ outDir: "./src/generated", format: true }),
  };

  try {
    const t0 = performance.now();
    const res1 = await buildProject(config, dir);
    const firstBuildMs = performance.now() - t0;

    const modRsPath = path.join(dir, "src", "generated", "mod.rs");
    const statBefore = await stat(modRsPath, { bigint: true });

    // Sleep briefly so coarse filesystem timestamp granularities advance on rewrite.
    await sleepMs(30);

    const t1 = performance.now();
    const res2 = await buildProject(config, dir);
    const secondBuildMs = performance.now() - t1;

    const statAfter = await stat(modRsPath, { bigint: true });
    const mtimeDeltaMs = Number(statAfter.mtimeNs - statBefore.mtimeNs) / 1e6;
    const modRsRewritten = statAfter.mtimeNs !== statBefore.mtimeNs;

    _sink += res1.files.length + res2.files.length;

    return {
      name: "build.incrementalMtime",
      samples: 1,
      warmup: 0,
      opsPerSample: 1,
      unit: "builds/s",
      medianMs: round(secondBuildMs),
      p95Ms: round(secondBuildMs),
      minMs: round(secondBuildMs),
      maxMs: round(secondBuildMs),
      opsPerSec: secondBuildMs > 0 ? round(1000 / secondBuildMs, 1) : 0,
      counters: {
        firstBuildMs: round(firstBuildMs),
        secondBuildMs: round(secondBuildMs),
        modRsRewritten,
        modRsRewrittenLabel: modRsRewritten ? "yes" : "no",
        mtimeDeltaMs: round(mtimeDeltaMs, 3),
        modRsBytes: Number(statAfter.size),
        filesWritten: res2.files.length,
      },
    };
  } finally {
    clearCompiledMdxSources();
    disposeShiki();
    clearRegisteredAssets();
    setActiveStylePlugin(null);
    await rm(dir, { recursive: true, force: true });
  }
}

// ---------------------------------------------------------------------------
// Reporting
// ---------------------------------------------------------------------------

function formatCounters(counters) {
  if (!counters) return "";
  const parts = [];
  for (const [k, v] of Object.entries(counters)) {
    if (k === "modRsRewritten") continue;
    if (k === "modRsRewrittenLabel") {
      parts.push(`rewritten=${v}`);
    } else if (typeof v === "number") {
      parts.push(`${k}=${Number.isInteger(v) ? v : round(v, 2)}`);
    } else {
      parts.push(`${k}=${String(v)}`);
    }
  }
  return parts.join(", ");
}

function printHumanReport(results, meta) {
  console.log(
    `Draki Compiler Benchmark (${meta.quick ? "quick" : "standard"} mode, node ${meta.nodeVersion}, ${meta.platform}/${meta.arch})`,
  );
  console.log("");

  const nameWidth = Math.max(36, ...results.map((r) => r.name.length));
  const header = [
    "Benchmark".padEnd(nameWidth),
    "Median".padStart(10),
    "P95".padStart(10),
    "Rate".padStart(16),
    "  Details",
  ].join(" ");
  console.log(header);
  console.log("-".repeat(header.length + 24));

  for (const r of results) {
    const line = [
      r.name.padEnd(nameWidth),
      `${r.medianMs.toFixed(2)} ms`.padStart(10),
      `${r.p95Ms.toFixed(2)} ms`.padStart(10),
      `${r.opsPerSec.toFixed(1)} ${r.unit}`.padStart(16),
      `  ${formatCounters(r.counters)}`,
    ].join(" ");
    console.log(line);
  }
  console.log("");
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const wanted = (name) => !opts.filter || name.toLowerCase().includes(opts.filter);

  const results = [];

  if (wanted("tailwind.createStylePlugin.cold")) {
    results.push(await runTailwindCold(opts.quick));
  }
  if (wanted("tailwind.resolveTokens.500nodes")) {
    results.push(await runTailwindResolve500(opts.quick));
  }
  if (wanted("core.sourceGuard.static50kb")) {
    results.push(runSourceGuardStatic(opts.quick));
  }
  if (wanted("core.sourceGuard.dynamic50kb")) {
    results.push(runSourceGuardDynamic(opts.quick));
  }
  if (wanted("core.styleTransform.500nodes")) {
    results.push(await runStyleTransform500(opts.quick));
  }

  results.push(...(await runMdxBenchmarks(opts.quick, wanted)));

  if (wanted("codegen.emitShowcase.gpui")) {
    results.push(await runShowcaseCodegen("gpui", "examples/showcase-gpui", opts.quick));
  }
  if (wanted("codegen.emitShowcase.iced")) {
    results.push(await runShowcaseCodegen("iced", "examples/showcase-iced", opts.quick));
  }
  if (wanted("build.incrementalMtime")) {
    results.push(await runBuildIncrementalMtime());
  }

  if (results.length === 0) {
    console.error(`No benchmarks matched --filter "${opts.filter}"`);
    process.exit(1);
  }

  const report = {
    meta: {
      timestamp: new Date().toISOString(),
      quick: opts.quick,
      filter: opts.filter || null,
      nodeVersion: process.version,
      platform: process.platform,
      arch: process.arch,
      sink: _sink,
    },
    results,
  };

  if (opts.json) {
    process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  } else {
    printHumanReport(results, report.meta);
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
