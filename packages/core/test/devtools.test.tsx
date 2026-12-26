import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { describe, test } from "node:test";
import { createSlotNode } from "../src/eval.ts";
import {
  Button,
  Chart,
  Column,
  Container,
  For,
  Lottie,
  Motion,
  Row,
  Show,
  StaticEvalError,
  Svg,
  Text,
  assignDebugNodeIds,
  collectDevToolsManifest,
  createStateProxy,
  localLottie,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type DrakiChild,
} from "../src/index.ts";
import { jsxDEV } from "../src/jsx-dev-runtime.ts";
import { parseDrakiJson, runRunner } from "../src/runner.ts";

const SAMPLE_LOTTIE_JSON = {
  v: "5.7.4",
  fr: 30,
  ip: 0,
  op: 30,
  w: 120,
  h: 80,
  layers: [
    {
      ind: 1,
      ty: 4,
      ks: {
        o: { a: 0, k: 100 },
        r: { a: 0, k: 0 },
        p: { a: 0, k: [60, 40, 0] },
        a: { a: 0, k: [0, 0, 0] },
        s: { a: 0, k: [100, 100, 100] },
      },
      shapes: [
        {
          ty: "gr",
          it: [
            { ty: "el", p: { a: 0, k: [0, 0] }, s: { a: 0, k: [40, 40] } },
            {
              ty: "tm",
              s: { a: 0, k: 0 },
              e: {
                a: 1,
                k: [
                  { t: 0, s: [0], e: [100] },
                  { t: 10, s: [100] },
                ],
              },
              o: { a: 0, k: 0 },
            },
            {
              ty: "st",
              c: { a: 0, k: [0.2, 0.6, 1, 1] },
              o: { a: 0, k: 100 },
              w: { a: 0, k: 4 },
              lc: 2,
              lj: 2,
            },
            {
              ty: "tr",
              p: { a: 0, k: [0, 0] },
              a: { a: 0, k: [0, 0] },
              s: { a: 0, k: [100, 100] },
              r: { a: 0, k: 0 },
              o: { a: 0, k: 100 },
            },
          ],
        },
      ],
      ip: 0,
      op: 30,
    },
  ],
};

describe("@draki/core DevTools metadata & manifest collector", () => {
  test("captures nested component stacks, displayName, and unwinds stack on throw", () => {
    function InnerBadge({ label }: { label: string }) {
      return <Text class="text-xs">{label}</Text>;
    }

    const CardFrame = ({ children }: { children?: DrakiChild }) => (
      <Container class="p-4">
        <InnerBadge label="Nested" />
        {children}
      </Container>
    );
    (CardFrame as { displayName?: string }).displayName = "CustomCardFrame";

    function BrokenComponent(): never {
      throw new Error("boom");
    }

    function RootView() {
      const state = createStateProxy<{ items: string[] }>();
      return (
        <Column class="gap-2">
          <CardFrame>
            <For each={state.items}>{(item) => <Text>{item}</Text>}</For>
          </CardFrame>
        </Column>
      );
    }

    assert.throws(() => <BrokenComponent />, /boom/);

    const ir = validateAndLowerNode(<RootView />);
    assert.deepEqual(ir.debug?.componentStack, ["RootView"]);

    const cardNode = ir.children[0];
    assert.equal(cardNode?.kind, "node");
    if (cardNode?.kind === "node") {
      assert.deepEqual(cardNode.node.debug?.componentStack, ["RootView", "CustomCardFrame"]);

      const badgeNode = cardNode.node.children[0];
      assert.equal(badgeNode?.kind, "node");
      if (badgeNode?.kind === "node") {
        assert.deepEqual(badgeNode.node.debug?.componentStack, [
          "RootView",
          "CustomCardFrame",
          "InnerBadge",
        ]);
      }

      const forNode = cardNode.node.children[1];
      assert.equal(forNode?.kind, "node");
      if (forNode?.kind === "node") {
        assert.equal(forNode.node.tag, "For");
        assert.deepEqual(forNode.node.debug?.componentStack, ["RootView"]);
        const loopText = forNode.node.children[0];
        assert.equal(loopText?.kind, "node");
        if (loopText?.kind === "node") {
          assert.deepEqual(loopText.node.debug?.componentStack, ["RootView"]);
        }
      }
    }
  });

  test("captures TSX source location from both jsxDEV explicit source and fallback stack frames", () => {
    // 1. Explicit jsxDEV 5th-argument source (including file:// URL + cache-busting query)
    const devRaw = jsxDEV(
      Container,
      { class: "p-3", children: "ignored" },
      undefined,
      false,
      {
        fileName: "file:///workspace/app/hero/page.tsx?t=1700000000",
        lineNumber: 42,
        columnNumber: 9,
      },
      undefined,
    );
    const devIr = validateAndLowerNode(devRaw);
    assert.deepEqual(devIr.debug?.source, {
      file: "/workspace/app/hero/page.tsx",
      line: 42,
      col: 9,
    });

    // 2. Fallback stack capture under standard react-jsx runtime (no explicit source arg)
    const fallbackRaw = <Container class="p-2" />;
    const fallbackIr = validateAndLowerNode(fallbackRaw);
    assert.ok(fallbackIr.debug?.source, "expected fallback source location");
    assert.match(fallbackIr.debug.source.file, /packages\/core\/test\/devtools\.test\.tsx$/);
    assert.ok(fallbackIr.debug.source.line > 100);
    assert.ok((fallbackIr.debug.source.col ?? 0) > 0);
  });

  test("preserves className, data-* attributes, and debug metadata on standard, For, and Slot nodes", () => {
    const state = createStateProxy<{ active: boolean; mode: string; items: string[] }>();

    const slot = createSlotNode("children");
    slot.debug = {
      componentStack: ["AppLayout"],
      source: { file: "/proj/app/layout.tsx", line: 15, col: 7 },
    };

    const raw = (
      <Container
        class="p-4 bg-white dark:bg-neutral-900"
        className="w-full"
        data-active={state.active}
        data-mode={state.mode}
      >
        <Column class="gap-3">
          <Button
            class="bg-blue-600 hover:bg-blue-500 data-[active]:bg-emerald-600"
            data-active={state.active}
          >
            Action
          </Button>
          <For each={state.items}>{(item) => <Text>{item}</Text>}</For>
          {slot}
        </Column>
      </Container>
    );

    const ir = validateAndLowerNode(raw, { allowSlot: true, expectedSlots: ["children"] });
    assert.equal(ir.debug?.className, "p-4 bg-white dark:bg-neutral-900 w-full");
    assert.deepEqual(ir.debug?.dataAttrs, ["active", "mode"]);

    const colChild = ir.children[0];
    assert.equal(colChild?.kind, "node");
    if (colChild?.kind === "node") {
      const forChild = colChild.node.children[1];
      assert.equal(forChild?.kind, "node");
      if (forChild?.kind === "node") {
        assert.ok(forChild.node.debug?.source?.file.endsWith("devtools.test.tsx"));
      }

      const slotChild = colChild.node.children[2];
      assert.equal(slotChild?.kind, "node");
      if (slotChild?.kind === "node") {
        assert.equal(slotChild.node.tag, "Slot");
        assert.deepEqual(slotChild.node.debug, {
          componentStack: ["AppLayout"],
          source: { file: "/proj/app/layout.tsx", line: 15, col: 7 },
        });
      }
    }
  });

  test("assignDebugNodeIds and collectDevToolsManifest extract routes, layouts, slots, elements, motions, lotties, charts, and CSS animations", () => {
    const projectDir = resolve("/tmp/draki-devtools-demo");
    const lottieRef = localLottie(SAMPLE_LOTTIE_JSON);

    function HeroCard({ children }: { children?: DrakiChild }) {
      return (
        <Container class="p-4 bg-white dark:bg-neutral-900" data-featured={true}>
          {children}
        </Container>
      );
    }

    const layoutIr = runWithEvalContext({}, () =>
      validateAndLowerNode(
        <Row class="w-full h-full">
          {createSlotNode("children")}
          {createSlotNode("inspector")}
        </Row>,
        { allowSlot: true, expectedSlots: ["children", "inspector"] },
      ),
    );

    const homeIr = runWithEvalContext({}, () => {
      const [playing] = useUiState(true, "playing");
      const [open] = useUiState(true, "open");
      return validateAndLowerNode(
        <Column class="gap-4 p-6">
          <HeroCard>
            <Motion
              initial={{ y: 16, scale: 0.95 }}
              animate={{ y: [16, -4, 0], scale: [0.95, 1.02, 1] }}
              whileHover={{ scale: 1.04 }}
              whileTap={{ scale: 0.98 }}
              transition={{ duration: 0.6, delay: 0.1, repeat: Infinity, repeatType: "reverse", ease: "easeOut" }}
            >
              <Button class="bg-blue-600 hover:bg-blue-500 transition-all duration-200">
                Launch
              </Button>
            </Motion>
            <Lottie src={lottieRef} speed={1.5} loop={false} playing={playing} />
            <Chart
              chartType="bar"
              labels={["Q1", "Q2", "Q3"]}
              series={[
                {
                  label: "Revenue",
                  color: "#4f46e5",
                  strokeWidth: 2,
                  values: [12, 24, 36],
                },
                {
                  label: "Margin",
                  color: "sky-500/50",
                  area: true,
                  values: [4, 8, 12],
                },
              ]}
              barRadius={6}
              grid={true}
              axes={true}
              legend={true}
              tooltip={true}
              animate={true}
            />
            <Svg
              content='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/></svg>'
              class="size-4 animate-spin transition-colors duration-300"
            />
            <Show when={open} fallback={<Text>Closed</Text>}>
              <Text>Open</Text>
            </Show>
          </HeroCard>
        </Column>,
      );
    });

    const settingsIr = validateAndLowerNode(
      <Container class="p-4">
        <Text>Settings</Text>
      </Container>,
    );

    const inspectorPageIr = validateAndLowerNode(
      <Container class="p-3">
        <Text>Inspector Page</Text>
      </Container>,
    );

    const inspectorFallbackIr = validateAndLowerNode(
      <Container class="p-3">
        <Text>Inspector Fallback</Text>
      </Container>,
    );

    // Override a known absolute source under projectDir to verify relative + absFile normalization
    homeIr.debug = {
      ...(homeIr.debug ?? {}),
      source: { file: join(projectDir, "app/page.tsx"), line: 10, col: 5 },
    };

    const tree: AppIrTree = {
      appDir: join(projectDir, "app"),
      layouts: [
        {
          segments: [],
          tsxPath: join(projectDir, "app/layout.tsx"),
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["inspector"],
          parallelSlotIndices: [0],
          ir: { version: 1, kind: "layout", source: "app/layout.tsx", root: layoutIr },
        },
      ],
      pages: [
        {
          segments: [],
          tsxPath: join(projectDir, "app/page.tsx"),
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: { version: 1, kind: "page", source: "app/page.tsx", root: homeIr },
        },
        {
          segments: [
            { kind: "static", name: "settings" },
            { kind: "dynamic", name: "section" },
          ],
          tsxPath: join(projectDir, "app/settings/[section]/page.tsx"),
          variantName: "SettingsSection",
          moduleName: "page_settings_section",
          appMsgVariant: "PageSettingsSection",
          viewFnName: "view_page_settings_section",
          params: ["section"],
          layoutIndices: [0],
          ir: { version: 1, kind: "page", source: "app/settings/[section]/page.tsx", root: settingsIr },
        },
      ],
      parallelSlots: [
        {
          name: "inspector",
          layoutIndex: 0,
          baseSegments: [],
          pascalId: "RootInspector",
          fieldName: "root_inspector",
          pages: [
            {
              segments: [],
              tsxPath: join(projectDir, "app/@inspector/page.tsx"),
              variantName: "Home",
              moduleName: "slot_root_inspector_home",
              appMsgVariant: "SlotRootInspectorHome",
              viewFnName: "view_slot_root_inspector_home",
              params: [],
              ir: { version: 1, kind: "page", source: "app/@inspector/page.tsx", root: inspectorPageIr },
            },
          ],
          fallback: {
            tsxPath: join(projectDir, "app/@inspector/default.tsx"),
            moduleName: "slot_root_inspector_default",
            appMsgVariant: "SlotRootInspectorDefault",
            viewFnName: "view_slot_root_inspector_default",
            ir: { version: 1, kind: "page", source: "app/@inspector/default.tsx", root: inspectorFallbackIr },
          },
        },
      ],
    };

    // Determinism: calling assignDebugNodeIds twice produces identical IDs
    assignDebugNodeIds(tree);
    const firstRootLayoutId = tree.layouts[0]!.ir.root.debug?.id;
    const firstHomeId = tree.pages[0]!.ir.root.debug?.id;
    const firstSlotId = tree.parallelSlots[0]!.pages[0]!.ir.root.debug?.id;
    assignDebugNodeIds(tree);

    assert.equal(firstRootLayoutId, "layout:Root#0");
    assert.equal(tree.layouts[0]!.ir.root.debug?.id, "layout:Root#0");
    assert.equal(firstHomeId, "page:Home#0");
    assert.equal(tree.pages[0]!.ir.root.debug?.id, "page:Home#0");
    assert.equal(firstSlotId, "slot:inspector#0");
    assert.equal(tree.parallelSlots[0]!.pages[0]!.ir.root.debug?.id, "slot:inspector#0");
    // Fallback shares unique incrementing counter within slot:inspector
    assert.equal(tree.parallelSlots[0]!.fallback!.ir.root.debug?.id, "slot:inspector#2");

    const manifest = collectDevToolsManifest(tree, { engine: "gpui", projectDir });

    // Strict JSON round-trip check
    const roundTripped = JSON.parse(JSON.stringify(manifest));
    assert.deepEqual(roundTripped, manifest);

    assert.equal(manifest.version, 1);
    assert.equal(manifest.engine, "gpui");

    // Layouts
    assert.deepEqual(manifest.layouts, [
      { id: "Root", source: "app/layout.tsx", params: [], slots: ["inspector"] },
    ]);

    // Routes
    assert.deepEqual(manifest.routes, [
      {
        variant: "Home",
        pattern: "/",
        params: [],
        source: "app/page.tsx",
        layoutIds: ["Root"],
        slots: ["inspector"],
      },
      {
        variant: "SettingsSection",
        pattern: "/settings/[section]",
        params: ["section"],
        source: "app/settings/[section]/page.tsx",
        layoutIds: ["Root"],
        slots: ["inspector"],
      },
    ]);

    // Parallel slots
    assert.deepEqual(manifest.parallelSlots, [
      {
        name: "inspector",
        pages: [{ pattern: "/", source: "app/@inspector/page.tsx" }],
        hasFallback: true,
      },
    ]);

    // Elements tree
    assert.equal(manifest.elements.length, 5); // 1 layout + 2 pages + 1 slot page + 1 slot fallback
    const homeEl = manifest.elements[1]!;
    assert.equal(homeEl.id, "page:Home#0");
    assert.equal(homeEl.scope, "page:Home");
    assert.equal(homeEl.tag, "Column");
    assert.deepEqual(homeEl.source, {
      file: "app/page.tsx",
      absFile: join(projectDir, "app/page.tsx"),
      line: 10,
      col: 5,
    });
    assert.equal(homeEl.className, "gap-4 p-6");

    const heroEl = homeEl.children[0]!;
    assert.equal(heroEl.tag, "Container");
    assert.deepEqual(heroEl.componentStack, ["HeroCard"]);
    assert.equal(heroEl.hasDark, true);
    assert.equal(heroEl.hasHover, false);
    assert.deepEqual(heroEl.dataAttrs, ["featured"]);

    const motionEl = heroEl.children[0]!;
    const btnEl = motionEl.children[0]!;
    assert.equal(btnEl.tag, "Button");
    assert.equal(btnEl.hasHover, true);

    // Show fallback node is included in elements children with unique ID
    const showEl = heroEl.children[4]!;
    assert.equal(showEl.tag, "Show");
    assert.equal(showEl.children.length, 2); // then Text + fallback Text
    assert.notEqual(showEl.children[0]!.id, showEl.children[1]!.id);

    // Motions
    assert.equal(manifest.motions.length, 1);
    const m = manifest.motions[0]!;
    assert.equal(m.nodeId, motionEl.id);
    assert.equal(m.scope, "page:Home");
    assert.deepEqual(m.initial, { x: 0, y: 16, scale: 0.95 });
    assert.deepEqual(m.animate, { x: 0, y: 0, scale: 1 });
    assert.deepEqual(m.whileHover, { x: 0, y: 0, scale: 1.04 });
    assert.deepEqual(m.whileTap, { x: 0, y: 0, scale: 0.98 });
    assert.equal(m.duration, 0.6);
    assert.equal(m.delay, 0.1);
    assert.equal(m.repeat, -1);
    assert.equal(m.repeatType, "reverse");
    assert.equal(m.curve.length, 65);
    assert.equal(m.hasKeyframes, true);

    // Lotties
    assert.equal(manifest.lotties.length, 1);
    const l = manifest.lotties[0]!;
    assert.equal(l.scope, "page:Home");
    assert.equal(l.assetId, lottieRef.assetId);
    assert.equal(l.width, 120);
    assert.equal(l.height, 80);
    assert.equal(l.fps, 30);
    assert.equal(l.totalFrames, lottieRef.asset.timeline.length);
    assert.equal(l.uniqueFrames, lottieRef.asset.frames.length);
    assert.equal(l.shapeCount, lottieRef.asset.shapes.length);
    assert.equal(l.opCount, lottieRef.asset.ops.length);
    assert.equal(l.speed, 1.5);
    assert.equal(l.looping, false);
    assert.equal(l.playing, "ui.playing");

    // Charts
    assert.equal(manifest.charts.length, 1);
    const c = manifest.charts[0]!;
    assert.equal(c.scope, "page:Home");
    assert.equal(c.chartType, "bar");
    assert.deepEqual(c.labels, ["Q1", "Q2", "Q3"]);
    assert.equal(c.series.length, 2);
    assert.deepEqual(c.series[0], {
      label: "Revenue",
      color: "#4f46e5",
      strokeWidth: 2,
      fillArea: false,
      staticValues: [12, 24, 36],
    });
    assert.deepEqual(c.series[1], {
      label: "Margin",
      color: "rgba(14, 165, 233, 0.5)",
      fillArea: true,
      staticValues: [4, 8, 12],
    });
    assert.equal(c.barRadius, 6);
    assert.equal(c.showGrid, true);
    assert.equal(c.showAxes, true);
    assert.equal(c.showLegend, true);
    assert.equal(c.showTooltip, true);
    assert.equal(c.animate, true);

    // CSS animations (Button transition-all + Svg animate-spin + transition-colors)
    assert.equal(manifest.cssAnimations.length, 2);
    const btnAnim = manifest.cssAnimations.find((a) => a.tag === "Button");
    assert.ok(btnAnim);
    assert.equal(btnAnim.transition, "all");
    assert.equal(btnAnim.durationMs, 200);
    assert.equal(btnAnim.animate, undefined);

    const svgAnim = manifest.cssAnimations.find((a) => a.tag === "Svg");
    assert.ok(svgAnim);
    assert.equal(svgAnim.animate, "spin");
    assert.equal(svgAnim.transition, "colors");
    assert.equal(svgAnim.durationMs, 300);
  });

  test("runner parses devtools in draki.json and honors --devtools CLI flag", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-devtools-runner-"));
    try {
      const defaultCfg = join(dir, "default.json");
      await writeFile(defaultCfg, JSON.stringify({ engine: "gpui" }), "utf8");
      const parsedDefault = await parseDrakiJson(defaultCfg);
      assert.equal(parsedDefault.devtools, false);

      const enabledCfg = join(dir, "enabled.json");
      await writeFile(enabledCfg, JSON.stringify({ engine: "iced", devtools: true }), "utf8");
      const parsedEnabled = await parseDrakiJson(enabledCfg);
      assert.equal(parsedEnabled.devtools, true);

      const badCfg = join(dir, "bad.json");
      await writeFile(badCfg, JSON.stringify({ engine: "gpui", devtools: "yes" }), "utf8");
      await assert.rejects(() => parseDrakiJson(badCfg), StaticEvalError);

      // Verify --devtools forces devtools=true on EmitContext via draki.config.ts
      await mkdir(join(dir, "app"), { recursive: true });
      const coreIndexPath = resolve(import.meta.dirname, "../src/index.ts");
      const coreJsxPath = resolve(import.meta.dirname, "../src/jsx-runtime.ts");
      await writeFile(
        join(dir, "app", "page.tsx"),
        `import { Container, Text } from ${JSON.stringify(coreIndexPath)};
import { jsx } from ${JSON.stringify(coreJsxPath)};
export default function DemoPage() {
  return jsx(Container, { class: "p-2", children: jsx(Text, { children: "Hi" }) });
}
`,
        "utf8",
      );

      const outMarker = join(dir, "emit-ctx.json");
      const cfgTsPath = join(dir, "draki.config.ts");
      await writeFile(
        cfgTsPath,
        `import { defineConfig } from ${JSON.stringify(resolve(import.meta.dirname, "../src/index.ts"))};
export default defineConfig({
  appDir: "./app",
  devtools: false,
  target: {
    name: "probe",
    emitAppRouter(tree, ctx) {
      return [{
        path: ${JSON.stringify(outMarker)},
        content: JSON.stringify({
          devtools: Boolean(ctx.devtools),
          rootComponentStack: tree.pages[0]?.ir.root.debug?.componentStack ?? [],
        }),
      }];
    },
  },
});
`,
        "utf8",
      );

      await runRunner(["build", "--config", cfgTsPath, "--devtools"]);
      const { readFile } = await import("node:fs/promises");
      const emitted = JSON.parse(await readFile(outMarker, "utf8")) as {
        devtools: boolean;
        rootComponentStack: string[];
      };
      assert.equal(emitted.devtools, true);
      assert.deepEqual(emitted.rootComponentStack, ["DemoPage"]);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
});
