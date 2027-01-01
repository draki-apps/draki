import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { after, before, describe, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createSlotNode, evaluatePageFile } from "../src/eval.ts";
import {
  Button,
  Chart,
  Column,
  Container,
  For,
  Lottie,
  Motion,
  PaneGrid,
  Row,
  ScrollArea,
  Show,
  StaticEvalError,
  Svg,
  Table,
  Text,
  assignDebugNodeIds,
  clearCompilerPluginCache,
  collectDevToolsCodeMap,
  collectDevToolsManifest,
  computeCodeMapBuildId,
  createStateProxy,
  formatRustBuildIdLiteral,
  localLottie,
  nodeClipsChildren,
  pluginSupportsEngine,
  prepareCompilerPluginsForProject,
  resolveCodeMapFileName,
  resolvePluginNodeEmitter,
  runWithEvalContext,
  setActiveStylePlugin,
  stringifyDevToolsCodeMap,
  useUiState,
  validateAndLowerNode,
  withCompilerPlugins,
  type AppIrTree,
  type CompilerPlugin,
  type DrakiChild,
  type EngineEmitHelpers,
} from "../src/index.ts";
import { jsxDEV } from "../src/jsx-dev-runtime.ts";
import { clearRegisteredLotties } from "../src/lottie/bake.ts";
import { parseDrakiJson, runRunner } from "../src/runner.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

const THIS_FILE = fileURLToPath(import.meta.url);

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

function makeSimpleTree(projectDir: string): AppIrTree {
  const layoutIr = validateAndLowerNode(
    <Row class="w-full h-full">
      {createSlotNode("children")}
      {createSlotNode("inspector")}
    </Row>,
    { allowSlot: true, expectedSlots: ["children", "inspector"] },
  );
  const homeIr = validateAndLowerNode(
    <Column class="p-4">
      <Text>Home</Text>
    </Column>,
  );
  const slotPageIr = validateAndLowerNode(
    <Container class="p-2">
      <Text>Inspector</Text>
    </Container>,
  );
  const slotFallbackIr = validateAndLowerNode(
    <Container class="p-2">
      <Text>Fallback</Text>
    </Container>,
  );

  return {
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
            ir: { version: 1, kind: "page", source: "app/@inspector/page.tsx", root: slotPageIr },
          },
        ],
        fallback: {
          tsxPath: join(projectDir, "app/@inspector/default.tsx"),
          moduleName: "slot_root_inspector_default",
          appMsgVariant: "SlotRootInspectorDefault",
          viewFnName: "view_slot_root_inspector_default",
          ir: { version: 1, kind: "page", source: "app/@inspector/default.tsx", root: slotFallbackIr },
        },
      },
    ],
  };
}

describe("@draki/core DevTools metadata & manifest collector", () => {
  before(() => {
    setActiveStylePlugin(mockStylePlugin);
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("captures nested component stacks, displayName, anonymous fallback, and unwinds stack on throw", () => {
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

    const AnonymousWrap = (() => {
      const fn = () => <Text>Anon</Text>;
      Object.defineProperty(fn, "name", { value: "" });
      return fn;
    })();

    function BrokenComponent(): never {
      throw new Error("boom");
    }

    function RootView() {
      const state = createStateProxy<{ items: string[] }>();
      return (
        <Column class="gap-2">
          <CardFrame>
            <For each={state.items}>{(item) => <Text>{item}</Text>}</For>
            <AnonymousWrap />
          </CardFrame>
        </Column>
      );
    }

    assert.throws(() => validateAndLowerNode(<BrokenComponent />), /boom/);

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

      const anonNode = cardNode.node.children[2];
      assert.equal(anonNode?.kind, "node");
      if (anonNode?.kind === "node") {
        assert.deepEqual(anonNode.node.debug?.componentStack, ["RootView", "Anonymous"]);
      }
    }
  });

  test("captures TSX source location from jsxDEV explicit source, invalid-source fallback, and react-jsx stack frames", () => {
    const devRaw = jsxDEV(
      Container,
      { class: "p-3" },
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

    // columnNumber: 0 is preserved; invalid lineNumber: 0 falls back to caller stack frame
    const colZeroIr = validateAndLowerNode(
      jsxDEV(Container, {}, undefined, false, { fileName: "/app/a.tsx", lineNumber: 7, columnNumber: 0 }),
    );
    assert.deepEqual(colZeroIr.debug?.source, { file: "/app/a.tsx", line: 7, col: 0 });

    const invalidSrcIr = validateAndLowerNode(
      jsxDEV(Container, {}, undefined, false, { fileName: "/app/bad.tsx", lineNumber: 0 }),
    );
    assert.equal(invalidSrcIr.debug?.source?.file, THIS_FILE);

    // Consecutive JSX calls under standard react-jsx runtime must resolve to adjacent source lines
    const firstFallback = validateAndLowerNode(<Container class="p-2" />);
    const secondFallback = validateAndLowerNode(<Container class="p-4" />);
    const firstSrc = firstFallback.debug?.source;
    const secondSrc = secondFallback.debug?.source;
    assert.ok(firstSrc && secondSrc, "expected fallback source locations");
    if (firstSrc && secondSrc) {
      assert.equal(firstSrc.file, THIS_FILE);
      assert.equal(secondSrc.file, THIS_FILE);
      assert.equal(secondSrc.line, firstSrc.line + 1);
      assert.ok((firstSrc.col ?? 0) > 0);
    }
  });

  test("preserves className, data-* attributes, and debug metadata on standard, For, and Slot nodes", () => {
    const state = createStateProxy<{ active: boolean; mode: string; items: string[] }>();

    const annotatedSlot = createSlotNode("children");
    annotatedSlot.debug = {
      componentStack: ["AppLayout"],
      source: { file: "/proj/app/layout.tsx", line: 15, col: 7 },
    };
    const bareSlot = createSlotNode("aside");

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
          {annotatedSlot}
          {bareSlot}
          <Container class="   " />
        </Column>
      </Container>
    );

    const ir = validateAndLowerNode(raw, {
      allowSlot: true,
      expectedSlots: ["children", "aside"],
    });
    assert.equal(ir.debug?.className, "p-4 bg-white dark:bg-neutral-900 w-full");
    assert.deepEqual(ir.debug?.dataAttrs, ["active", "mode"]);

    const colChild = ir.children[0];
    assert.equal(colChild?.kind, "node");
    if (colChild?.kind === "node") {
      assert.equal(colChild.node.debug?.className, "gap-3");

      const btnChild = colChild.node.children[0];
      assert.equal(btnChild?.kind, "node");
      if (btnChild?.kind === "node") {
        assert.equal(btnChild.node.tag, "Button");
        assert.equal(
          btnChild.node.debug?.className,
          "bg-blue-600 hover:bg-blue-500 data-[active]:bg-emerald-600",
        );
        assert.deepEqual(btnChild.node.debug?.dataAttrs, ["active"]);
        assert.equal(btnChild.node.data_styles?.[0]?.attr, "active");
      }

      const forChild = colChild.node.children[1];
      assert.equal(forChild?.kind, "node");
      if (forChild?.kind === "node") {
        assert.equal(forChild.node.tag, "For");
        assert.equal(forChild.node.debug?.source?.file, THIS_FILE);
        assert.ok((forChild.node.debug?.source?.line ?? 0) > 0);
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

      const bareSlotChild = colChild.node.children[3];
      assert.equal(bareSlotChild?.kind, "node");
      if (bareSlotChild?.kind === "node") {
        assert.equal(bareSlotChild.node.tag, "Slot");
        assert.equal(bareSlotChild.node.debug, undefined);
      }

      const blankClassChild = colChild.node.children[4];
      assert.equal(blankClassChild?.kind, "node");
      if (blankClassChild?.kind === "node") {
        assert.equal(blankClassChild.node.debug?.className, undefined);
      }
    }
  });

  test("assignDebugNodeIds assigns deterministic IDs across layouts, pages, slots, and remains stable on repeat runs", () => {
    const tree = makeSimpleTree(resolve("/tmp/draki-id-test"));

    assert.equal(tree.layouts[0]!.ir.root.debug?.id, undefined);
    assert.equal(tree.pages[0]!.ir.root.debug?.id, undefined);
    assert.equal(tree.parallelSlots[0]!.pages[0]!.ir.root.debug?.id, undefined);

    assignDebugNodeIds(tree);
    const snapshot1 = [
      tree.layouts[0]!.ir.root.debug?.id,
      tree.pages[0]!.ir.root.debug?.id,
      tree.parallelSlots[0]!.pages[0]!.ir.root.debug?.id,
      tree.parallelSlots[0]!.fallback!.ir.root.debug?.id,
    ];

    assignDebugNodeIds(tree);
    const snapshot2 = [
      tree.layouts[0]!.ir.root.debug?.id,
      tree.pages[0]!.ir.root.debug?.id,
      tree.parallelSlots[0]!.pages[0]!.ir.root.debug?.id,
      tree.parallelSlots[0]!.fallback!.ir.root.debug?.id,
    ];

    assert.deepEqual(snapshot1, [
      "layout:Root#0",
      "page:Home#0",
      "slot:inspector#0",
      "slot:inspector#2",
    ]);
    assert.deepEqual(snapshot2, snapshot1);
  });

  test("collectDevToolsManifest assigns IDs on a fresh tree and extracts routes, layouts, slots, elements, motions, lotties, charts, and CSS animations", () => {
    const projectDir = resolve("/tmp/draki-devtools-demo");
    try {
      const lottieRef = localLottie(SAMPLE_LOTTIE_JSON);
      const longSvgContent =
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><path d="M2 12h20M12 2v20M4 4l16 16"/></svg>';
      assert.ok(longSvgContent.length > 120);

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
                transition={{
                  duration: 0.6,
                  delay: 0.1,
                  repeat: Infinity,
                  repeatType: "reverse",
                  ease: "easeOut",
                }}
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
                    color: "rgba(14, 165, 233, 0.5)",
                    area: true,
                    values: [4, 8, 12],
                  },
                ]}
                barRadius={6}
                grid={false}
                axes={true}
                legend={true}
                tooltip={false}
                animate={false}
              />
              <Svg
                content={longSvgContent}
                class="size-4 animate-spin transition-colors duration-300"
              />
              <Show when={open} fallback={<Text>Closed</Text>}>
                <Text>Open</Text>
              </Show>
              <Button class="bg-neutral-800 active:bg-neutral-900 transition-none">
                Static
              </Button>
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
            ir: {
              version: 1,
              kind: "page",
              source: "app/settings/[section]/page.tsx",
              root: settingsIr,
            },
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
                ir: {
                  version: 1,
                  kind: "page",
                  source: "app/@inspector/page.tsx",
                  root: inspectorPageIr,
                },
              },
            ],
            fallback: {
              tsxPath: join(projectDir, "app/@inspector/default.tsx"),
              moduleName: "slot_root_inspector_default",
              appMsgVariant: "SlotRootInspectorDefault",
              viewFnName: "view_slot_root_inspector_default",
              ir: {
                version: 1,
                kind: "page",
                source: "app/@inspector/default.tsx",
                root: inspectorFallbackIr,
              },
            },
          },
        ],
      };

      // Tree starts with NO pre-assigned IDs; collectDevToolsManifest must assign them itself.
      assert.equal(tree.pages[0]!.ir.root.debug?.id, undefined);
      const manifest = collectDevToolsManifest(tree, { engine: "gpui", projectDir });

      assert.deepEqual(JSON.parse(JSON.stringify(manifest)), manifest);
      assert.equal(manifest.version, 1);
      assert.equal(manifest.engine, "gpui");

      assert.deepEqual(manifest.layouts, [
        { id: "Root", source: "app/layout.tsx", params: [], slots: ["inspector"] },
      ]);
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
      assert.deepEqual(manifest.parallelSlots, [
        {
          name: "inspector",
          pages: [{ pattern: "/", source: "app/@inspector/page.tsx" }],
          hasFallback: true,
        },
      ]);

      assert.deepEqual(
        manifest.elements.map((e) => e.id),
        [
          "layout:Root#0",
          "page:Home#0",
          "page:SettingsSection#0",
          "slot:inspector#0",
          "slot:inspector#2",
        ],
      );

      const homeEl = manifest.elements[1]!;
      assert.equal(homeEl.scope, "page:Home");
      assert.equal(homeEl.tag, "Column");
      assert.equal(homeEl.props.spacing, "16");
      assert.equal(homeEl.props.padding, "24");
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
      const lottieEl = heroEl.children[1]!;
      const chartEl = heroEl.children[2]!;
      const svgEl = heroEl.children[3]!;
      const showEl = heroEl.children[4]!;
      const staticBtnEl = heroEl.children[5]!;

      assert.equal(btnEl.tag, "Button");
      assert.equal(btnEl.hasHover, true);
      // active: alone must not set hasHover
      assert.equal(staticBtnEl.hasHover, false);
      // Long Svg content is truncated cleanly in props summary
      assert.ok((svgEl.props.content ?? "").endsWith("..."));
      assert.equal(svgEl.props.content?.length, 120);

      assert.equal(showEl.tag, "Show");
      assert.equal(showEl.children.length, 2);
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
      assert.equal(m.curve[0], 0);
      assert.equal(m.curve[64], 1);
      assert.equal(m.hasKeyframes, true);

      // Lotties
      assert.equal(manifest.lotties.length, 1);
      const l = manifest.lotties[0]!;
      assert.equal(l.nodeId, lottieEl.id);
      assert.equal(l.scope, "page:Home");
      assert.equal(l.assetId, lottieRef.assetId);
      assert.equal(l.width, 120);
      assert.equal(l.height, 80);
      assert.equal(l.fps, 30);
      assert.equal(l.totalFrames, 30);
      assert.ok(l.uniqueFrames > 1 && l.uniqueFrames < 30);
      assert.ok(l.shapeCount > 0);
      assert.ok(l.opCount > 0);
      assert.equal(l.uniqueFrames, lottieRef.asset.frames.length);
      assert.equal(l.shapeCount, lottieRef.asset.shapes.length);
      assert.equal(l.opCount, lottieRef.asset.ops.length);
      assert.equal(l.speed, 1.5);
      assert.equal(l.looping, false);
      assert.equal(l.playing, "ui.playing");

      // Charts (including non-default boolean overrides & smooth=false for bar)
      assert.equal(manifest.charts.length, 1);
      const c = manifest.charts[0]!;
      assert.equal(c.nodeId, chartEl.id);
      assert.equal(c.scope, "page:Home");
      assert.equal(c.chartType, "bar");
      assert.deepEqual(c.labels, ["Q1", "Q2", "Q3"]);
      assert.deepEqual(c.series, [
        {
          label: "Revenue",
          color: "#4f46e5",
          strokeWidth: 2,
          fillArea: false,
          staticValues: [12, 24, 36],
        },
        {
          label: "Margin",
          color: "rgba(14, 165, 233, 0.5)",
          fillArea: true,
          staticValues: [4, 8, 12],
        },
      ]);
      assert.equal(c.smooth, false);
      assert.equal(c.barRadius, 6);
      assert.equal(c.showGrid, false);
      assert.equal(c.showAxes, true);
      assert.equal(c.showLegend, true);
      assert.equal(c.showTooltip, false);
      assert.equal(c.animate, false);

      // CSS animations: transition-none button excluded; Button + Svg included with exact nodeId/scope
      assert.equal(manifest.cssAnimations.length, 2);
      const btnAnim = manifest.cssAnimations.find((a) => a.tag === "Button");
      assert.ok(btnAnim);
      if (btnAnim) {
        assert.equal(btnAnim.nodeId, btnEl.id);
        assert.equal(btnAnim.scope, "page:Home");
        assert.equal(btnAnim.transition, "all");
        assert.equal(btnAnim.durationMs, 200);
        assert.equal(btnAnim.animate, undefined);
      }

      const svgAnim = manifest.cssAnimations.find((a) => a.tag === "Svg");
      assert.ok(svgAnim);
      if (svgAnim) {
        assert.equal(svgAnim.nodeId, svgEl.id);
        assert.equal(svgAnim.scope, "page:Home");
        assert.equal(svgAnim.animate, "spin");
        assert.equal(svgAnim.transition, "colors");
        assert.equal(svgAnim.durationMs, 300);
      }
    } finally {
      clearRegisteredLotties();
    }
  });

  test("handles Table/PaneGrid nested traversal, duplicate parallel slot disambiguation, donut chart, and default Lottie/Motion variants", () => {
    const state = createStateProxy<{ scores: number[] }>();

    function ComplexView() {
      return (
        <Column class="gap-3">
          <Motion transition={{ staggerChildren: 0.05 }}>
            <Table
              rows={[{ name: "Alice" }]}
              columns={[
                {
                  header: <Text class="font-bold">User</Text>,
                  render: (r) => <Text>{r.name}</Text>,
                },
              ]}
            />
          </Motion>
          <PaneGrid
            axis="vertical"
            ratio={0.5}
            panes={[
              {
                title: "Left",
                content: (
                  <Chart
                    chartType="donut"
                    donutRatio={0.7}
                    series={[{ label: "Live", values: state.scores }]}
                  />
                ),
              },
              {
                title: "Right",
                content: <Text>Secondary</Text>,
              },
            ]}
          />
        </Column>
      );
    }

    const pageIr = runWithEvalContext({}, () => validateAndLowerNode(<ComplexView />));
    const slotA = validateAndLowerNode(<Text>Slot A</Text>);
    const slotB = validateAndLowerNode(<Text>Slot B</Text>);

    const tree: AppIrTree = {
      appDir: "/app",
      layouts: [
        {
          segments: [],
          tsxPath: "/app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["panel"],
          parallelSlotIndices: [0],
          ir: {
            version: 1,
            kind: "layout",
            source: "/app/layout.tsx",
            root: validateAndLowerNode(
              <Row>
                {createSlotNode("children")}
                {createSlotNode("panel")}
              </Row>,
              { allowSlot: true, expectedSlots: ["children", "panel"] },
            ),
          },
        },
        {
          segments: [{ kind: "static", name: "admin" }],
          tsxPath: "/app/admin/layout.tsx",
          moduleName: "layout_admin",
          fieldName: "admin",
          appMsgVariant: "LayoutAdmin",
          viewFnName: "view_layout_admin",
          params: [],
          slotNames: ["panel"],
          parallelSlotIndices: [1],
          ir: {
            version: 1,
            kind: "layout",
            source: "/app/admin/layout.tsx",
            root: validateAndLowerNode(
              <Row>
                {createSlotNode("children")}
                {createSlotNode("panel")}
              </Row>,
              { allowSlot: true, expectedSlots: ["children", "panel"] },
            ),
          },
        },
      ],
      pages: [
        {
          segments: [{ kind: "static", name: "admin" }],
          tsxPath: "/app/admin/page.tsx",
          variantName: "Admin",
          moduleName: "page_admin",
          appMsgVariant: "PageAdmin",
          viewFnName: "view_page_admin",
          params: [],
          layoutIndices: [0, 1],
          ir: { version: 1, kind: "page", source: "/app/admin/page.tsx", root: pageIr },
        },
      ],
      parallelSlots: [
        {
          name: "panel",
          layoutIndex: 0,
          baseSegments: [],
          pascalId: "RootPanel",
          fieldName: "root_panel",
          pages: [
            {
              segments: [],
              tsxPath: "/app/@panel/page.tsx",
              variantName: "Home",
              moduleName: "slot_root_panel_home",
              appMsgVariant: "SlotRootPanelHome",
              viewFnName: "view_slot_root_panel_home",
              params: [],
              ir: { version: 1, kind: "page", source: "/app/@panel/page.tsx", root: slotA },
            },
          ],
        },
        {
          name: "panel",
          layoutIndex: 1,
          baseSegments: [{ kind: "static", name: "admin" }],
          pascalId: "AdminPanel",
          fieldName: "admin_panel",
          pages: [
            {
              segments: [{ kind: "static", name: "admin" }],
              tsxPath: "/app/admin/@panel/page.tsx",
              variantName: "Admin",
              moduleName: "slot_admin_panel_admin",
              appMsgVariant: "SlotAdminPanelAdmin",
              viewFnName: "view_slot_admin_panel_admin",
              params: [],
              ir: { version: 1, kind: "page", source: "/app/admin/@panel/page.tsx", root: slotB },
            },
          ],
        },
      ],
    };

    const manifest = collectDevToolsManifest(tree, { engine: "iced" });
    assert.equal(manifest.engine, "iced");
    assert.deepEqual(manifest.routes[0]?.layoutIds, ["Root", "Admin"]);
    assert.equal(manifest.parallelSlots[0]?.hasFallback, false);

    // Duplicate slot names across layouts disambiguate via fieldName
    const slotElements = manifest.elements.filter((e) => e.scope.startsWith("slot:"));
    assert.deepEqual(
      slotElements.map((e) => e.id),
      ["slot:root_panel#0", "slot:admin_panel#0"],
    );

    // Table header_node and static_cells inherit owning componentStack & get deterministic IDs
    const adminEl = manifest.elements.find((e) => e.scope === "page:Admin")!;
    const tableEl = adminEl.children[0]!.children[0]!;
    assert.equal(tableEl.tag, "Table");
    assert.equal(tableEl.children.length, 2); // header_node + static cell
    assert.deepEqual(tableEl.children[1]!.componentStack, ["ComplexView"]);

    // Orchestrator-only Motion spec captured
    assert.equal(manifest.motions[0]?.orchestratorOnly, true);
    assert.equal(manifest.motions[0]?.hasKeyframes, false);

    // Donut chart inside PaneGrid pane body discovered and extracted cleanly
    assert.equal(manifest.charts.length, 1);
    assert.equal(manifest.charts[0]?.chartType, "donut");
    assert.equal(manifest.charts[0]?.donutRatio, 0.7);
    assert.deepEqual(manifest.charts[0]?.labels, []);
    assert.equal(manifest.charts[0]?.series[0]?.staticValues, undefined);
  });

  test("runner parses devtools in draki.json and honors --devtools CLI flag (with negative control)", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-devtools-runner-"));
    try {
      const defaultCfg = join(dir, "default.json");
      await writeFile(defaultCfg, JSON.stringify({ engine: "gpui" }), "utf8");
      assert.equal((await parseDrakiJson(defaultCfg)).devtools, false);

      const explicitFalseCfg = join(dir, "false.json");
      await writeFile(explicitFalseCfg, JSON.stringify({ engine: "gpui", devtools: false }), "utf8");
      assert.equal((await parseDrakiJson(explicitFalseCfg)).devtools, false);

      const enabledCfg = join(dir, "enabled.json");
      await writeFile(enabledCfg, JSON.stringify({ engine: "iced", devtools: true }), "utf8");
      assert.equal((await parseDrakiJson(enabledCfg)).devtools, true);

      for (const badVal of ["yes", 1, null]) {
        const badCfg = join(dir, `bad-${String(badVal)}.json`);
        await writeFile(badCfg, JSON.stringify({ engine: "gpui", devtools: badVal }), "utf8");
        await assert.rejects(
          () => parseDrakiJson(badCfg),
          (err: unknown) =>
            err instanceof StaticEvalError &&
            /invalid "devtools"; expected boolean/i.test(err.message),
        );
      }

      const coreDir = resolve(dirname(THIS_FILE), "..");
      const coreIndexUrl = pathToFileURL(join(coreDir, "src/index.ts")).href;
      const coreJsxUrl = pathToFileURL(join(coreDir, "src/jsx-runtime.ts")).href;

      await mkdir(join(dir, "app"), { recursive: true });
      const pagePath = join(dir, "app", "page.tsx");
      await writeFile(
        pagePath,
        `import { Container, Text } from ${JSON.stringify(coreIndexUrl)};
import { jsx } from ${JSON.stringify(coreJsxUrl)};
export default function DemoPage() {
  return jsx(Container, { style: { padding: 8 }, children: jsx(Text, { children: "Hi" }) });
}
`,
        "utf8",
      );

      const makeProbeConfig = async (name: string, markerPath: string) => {
        const cfgPath = join(dir, name);
        await writeFile(
          cfgPath,
          `import { defineConfig } from ${JSON.stringify(coreIndexUrl)};
export default defineConfig({
  appDir: "./app",
  devtools: false,
  target: {
    name: "probe",
    emitAppRouter(tree, ctx) {
      return [{
        path: ${JSON.stringify(markerPath)},
        content: JSON.stringify({
          devtools: Boolean(ctx.devtools),
          rootComponentStack: tree.pages[0]?.ir.root.debug?.componentStack ?? [],
          rootSourceFile: tree.pages[0]?.ir.root.debug?.source?.file ?? null,
        }),
      }];
    },
  },
});
`,
          "utf8",
        );
        return cfgPath;
      };

      // Negative control: without --devtools, EmitContext.devtools remains false
      const disabledMarker = join(dir, "emit-disabled.json");
      const disabledCfg = await makeProbeConfig("disabled.config.ts", disabledMarker);
      await runRunner(["build", "--config", disabledCfg]);
      const disabledOut = JSON.parse(await readFile(disabledMarker, "utf8")) as {
        devtools: boolean;
        rootComponentStack: string[];
        rootSourceFile: string | null;
      };
      assert.equal(disabledOut.devtools, false);
      assert.deepEqual(disabledOut.rootComponentStack, ["DemoPage"]);
      // Verify ?t=<timestamp> cache-buster query from eval.ts was stripped cleanly
      assert.ok(disabledOut.rootSourceFile);
      if (disabledOut.rootSourceFile) {
        assert.ok(!disabledOut.rootSourceFile.includes("?"));
        assert.equal(await realpath(disabledOut.rootSourceFile), await realpath(pagePath));
      }

      // Positive override: --devtools forces EmitContext.devtools = true
      const enabledMarker = join(dir, "emit-enabled.json");
      const overrideCfg = await makeProbeConfig("enabled.config.ts", enabledMarker);
      await runRunner(["build", "--config", overrideCfg, "--devtools"]);
      const enabledOut = JSON.parse(await readFile(enabledMarker, "utf8")) as {
        devtools: boolean;
        rootComponentStack: string[];
      };
      assert.equal(enabledOut.devtools, true);
      assert.deepEqual(enabledOut.rootComponentStack, ["DemoPage"]);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("runner rejects removed web engine and plugin metadata validates supportedEngines", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-engine-meta-"));
    try {
      const gpuiCfg = join(dir, "gpui.json");
      await writeFile(gpuiCfg, JSON.stringify({ engine: "gpui" }), "utf8");
      const parsed = await parseDrakiJson(gpuiCfg);
      assert.equal(parsed.engine, "gpui");

      for (const unsupported of ["web", "tui"]) {
        const badCfg = join(dir, `${unsupported}.json`);
        await writeFile(badCfg, JSON.stringify({ engine: unsupported }), "utf8");
        await assert.rejects(
          () => parseDrakiJson(badCfg),
          (err: unknown) =>
            err instanceof StaticEvalError &&
            err.message.includes('must specify "engine" as "iced" or "gpui"'),
        );
      }

      const icedOnlyPlugin: CompilerPlugin = {
        name: "@acme/draki-custom",
        supportedEngines: ["iced"],
        emitters: {
          iced: () => "iced_widget()",
          gpui: () => "should_not_run()",
        },
      };
      assert.equal(pluginSupportsEngine(icedOnlyPlugin, "iced"), true);
      assert.equal(pluginSupportsEngine(icedOnlyPlugin, "gpui"), false);
      assert.equal(pluginSupportsEngine(icedOnlyPlugin, "custom"), false);

      // Emitters-inferred and unrestricted fallback branches
      assert.equal(pluginSupportsEngine({ emitters: { iced: () => "" } }, "iced"), true);
      assert.equal(pluginSupportsEngine({ emitters: { iced: () => "" } }, "gpui"), false);
      assert.equal(pluginSupportsEngine({}, "iced"), true);

      const dummyNode = { tag: "CustomWidget", props: {}, children: [] } as never;
      const dummyHelpers = { engine: "iced" } as EngineEmitHelpers;
      withCompilerPlugins([icedOnlyPlugin], () => {
        assert.equal(resolvePluginNodeEmitter("iced", dummyNode, dummyHelpers), "iced_widget()");
        assert.equal(resolvePluginNodeEmitter("gpui", dummyNode, dummyHelpers), undefined);
      });

      // Loader enforces manifest & plugin engine compatibility: skips implicit, rejects explicit
      const pluginDir = join(dir, "node_modules", "@acme", "draki-gpui-only");
      await mkdir(pluginDir, { recursive: true });
      await writeFile(
        join(pluginDir, "package.json"),
        JSON.stringify({
          name: "@acme/draki-gpui-only",
          draki: {
            engines: ["gpui"],
            compilerPlugin: "./index.mjs",
          },
        }),
        "utf8",
      );
      await writeFile(
        join(pluginDir, "index.mjs"),
        `export function createCompilerPlugin() { return { name: "@acme/draki-gpui-only", emitters: { gpui: () => "gpui()" } }; }\n`,
        "utf8",
      );
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({
          name: "iced-project",
          dependencies: { "@acme/draki-gpui-only": "0.1.0" },
        }),
        "utf8",
      );

      clearCompilerPluginCache();
      const implicitLoaded = await prepareCompilerPluginsForProject(dir, { engines: ["iced"] });
      assert.equal(implicitLoaded.length, 0);

      await assert.rejects(
        () =>
          prepareCompilerPluginsForProject(dir, {
            engines: ["iced"],
            plugins: ["@acme/draki-gpui-only"],
          }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('does not support engine "iced"'),
      );

      const gpuiLoaded = await prepareCompilerPluginsForProject(dir, { engines: ["gpui"] });
      assert.equal(gpuiLoaded.length, 1);
      assert.equal(gpuiLoaded[0]?.name, "@acme/draki-gpui-only");
      clearCompilerPluginCache();
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("esbuild jsxDev captures exact TSX file, line, and column and collectDevToolsCodeMap produces deterministic buildId and uids", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-codemap-jsxdev-"));
    try {
      const appDir = join(dir, "app");
      await mkdir(appDir, { recursive: true });
      await writeFile(
        join(dir, "Cargo.toml"),
        '[package]\nname = "studio_app"\nversion = "0.1.0"\n',
        "utf8",
      );
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({ name: "@acme/ignored-by-cargo" }),
        "utf8",
      );

      const pagePath = join(appDir, "page.tsx");
      const pageSource = [
        'import { Button, Column, Container, ScrollArea, Text } from "@draki/core";',
        "",
        "function ActionCard() {",
        "  return (",
        '    <Container style={{ overflow: "hidden" }} data-testid="card-box">',
        '      <Button data-testid="save-btn">Save</Button>',
        "    </Container>",
        "  );",
        "}",
        "",
        "export default function HomePage() {",
        "  return (",
        "    <Column style={{ padding: 16 }}>",
        '      <Text data-testid="title-txt">Hello</Text>',
        "      <ScrollArea>",
        "        <ActionCard />",
        "      </ScrollArea>",
        "    </Column>",
        "  );",
        "}",
        "",
      ].join("\n");
      await writeFile(pagePath, pageSource, "utf8");

      const doc = await evaluatePageFile({ entry: pagePath, engine: "gpui" });
      const tree: AppIrTree = {
        appDir,
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: pagePath,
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

      const codeMap1 = collectDevToolsCodeMap(tree, { engine: "gpui", projectDir: dir });
      const codeMap2 = collectDevToolsCodeMap(tree, { engine: "gpui", projectDir: dir });

      assert.equal(codeMap1.version, 1);
      assert.equal(codeMap1.engine, "gpui");
      assert.match(codeMap1.buildId, /^[0-9a-f]{16}$/);
      assert.equal(codeMap1.buildId, codeMap2.buildId);
      assert.equal(formatRustBuildIdLiteral(codeMap1.buildId), `0x${codeMap1.buildId}_u64`);
      assert.throws(() => formatRustBuildIdLiteral("not-hex!"), /Invalid CodeMap buildId/);

      // Every node gets a unique 1-based contiguous u32 uid.
      assert.deepEqual(
        codeMap1.nodes.map((n) => n.uid),
        codeMap1.nodes.map((_, idx) => idx + 1),
      );

      const titleNode = codeMap1.nodes.find((n) => n.testId === "title-txt");
      assert.ok(titleNode, "expected title-txt node in CodeMap");
      assert.equal(titleNode.source?.file, "app/page.tsx");
      assert.equal(titleNode.source?.line, 14);
      assert.equal(titleNode.source?.col, 7);
      assert.deepEqual(titleNode.componentStack, ["HomePage"]);

      const cardNode = codeMap1.nodes.find((n) => n.testId === "card-box");
      assert.ok(cardNode, "expected card-box node in CodeMap");
      assert.equal(cardNode.source?.file, "app/page.tsx");
      assert.equal(cardNode.source?.line, 5);
      assert.equal(cardNode.source?.col, 5);
      assert.deepEqual(cardNode.componentStack, ["HomePage", "ActionCard"]);
      assert.equal(cardNode.clipChildren, true);

      const scrollNode = codeMap1.nodes.find((n) => n.tag === "ScrollArea");
      assert.ok(scrollNode, "expected ScrollArea node in CodeMap");
      assert.equal(scrollNode.clipChildren, true);
      assert.equal(cardNode.parentUid, scrollNode.uid);

      const saveNode = codeMap1.nodes.find((n) => n.testId === "save-btn");
      assert.ok(saveNode, "expected save-btn node in CodeMap");
      assert.equal(saveNode.source?.line, 6);
      assert.equal(saveNode.source?.col, 7);
      assert.equal(saveNode.parentUid, cardNode.uid);
      assert.equal(saveNode.clipChildren, false);

      // Default serialization strips local absFile paths so sidecar JSON never leaks host paths.
      const prevIncludeAbs = process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
      const prevNodeEnv = process.env.NODE_ENV;
      const prevDrakiRelease = process.env.DRAKI_RELEASE;
      delete process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
      delete process.env.DRAKI_RELEASE;
      try {
        const serialized = stringifyDevToolsCodeMap(codeMap1);
        assert.ok(!serialized.includes('"absFile"'));
        assert.ok(!serialized.includes(dir));
        assert.equal(JSON.parse(serialized).buildId, codeMap1.buildId);

        process.env.NODE_ENV = "development";
        const withAbs = stringifyDevToolsCodeMap(codeMap1, {
          includeAbsPaths: true,
          pretty: false,
        });
        assert.ok(withAbs.includes('"absFile"'));
        assert.ok(!withAbs.includes("\n"));

        // Release / production guards MUST strip absFile even if DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS=1
        // or includeAbsPaths: true is accidentally set in a CI shell.
        process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS = "1";
        process.env.DRAKI_RELEASE = "1";
        const releaseSerialized = stringifyDevToolsCodeMap(codeMap1, {
          includeAbsPaths: true,
        });
        assert.ok(!releaseSerialized.includes('"absFile"'));
        assert.ok(!releaseSerialized.includes(dir));

        delete process.env.DRAKI_RELEASE;
        process.env.NODE_ENV = "production";
        const prodSerialized = stringifyDevToolsCodeMap(codeMap1, {
          includeAbsPaths: true,
        });
        assert.ok(!prodSerialized.includes('"absFile"'));
        assert.ok(!prodSerialized.includes(dir));
      } finally {
        if (prevIncludeAbs !== undefined) {
          process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS = prevIncludeAbs;
        } else {
          delete process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
        }
        if (prevNodeEnv !== undefined) {
          process.env.NODE_ENV = prevNodeEnv;
        } else {
          delete process.env.NODE_ENV;
        }
        if (prevDrakiRelease !== undefined) {
          process.env.DRAKI_RELEASE = prevDrakiRelease;
        } else {
          delete process.env.DRAKI_RELEASE;
        }
      }

      // Machine-independence: different host absFile paths produce the exact same buildId.
      const { buildId: _b1, ...body1 } = codeMap1;
      const bodyOtherHost = {
        ...body1,
        nodes: body1.nodes.map((n) =>
          n.source ? { ...n, source: { ...n.source, absFile: `/ci/runner/${n.source.file}` } } : n,
        ),
      };
      assert.equal(computeCodeMapBuildId(bodyOtherHost), codeMap1.buildId);

      // Changing any node metadata produces a different deterministic buildId.
      const mutated = {
        ...codeMap1,
        nodes: codeMap1.nodes.map((n, idx) => (idx === 0 ? { ...n, tag: "Mutated" } : n)),
      };
      const { buildId: _ignored, ...mutatedBody } = mutated;
      assert.notEqual(computeCodeMapBuildId(mutatedBody), codeMap1.buildId);

      // Sidecar filename resolution: Cargo.toml > package.json (scope stripped) > dir basename.
      assert.equal(resolveCodeMapFileName(dir), "studio_app.draki-codemap.json");
      await rm(join(dir, "Cargo.toml"));
      assert.equal(resolveCodeMapFileName(dir), "ignored-by-cargo.draki-codemap.json");
      await rm(join(dir, "package.json"));
      const namedSubdir = join(dir, "My Cool.App!");
      await mkdir(namedSubdir, { recursive: true });
      assert.equal(resolveCodeMapFileName(namedSubdir), "My-Cool-App.draki-codemap.json");
      assert.equal(resolveCodeMapFileName(undefined), "app.draki-codemap.json");

      // Direct nodeClipsChildren checks (positive & negative controls).
      const clipMotion = validateAndLowerNode(
        <Motion initial={{ x: 0 }} animate={{ x: 10 }} clip={true}>
          <Text>Clipped</Text>
        </Motion>,
      );
      assert.equal(nodeClipsChildren(clipMotion), true);
      const unclippedMotion = validateAndLowerNode(
        <Motion initial={{ x: 0 }} animate={{ x: 10 }} clip={false}>
          <Text>NotClipped</Text>
        </Motion>,
      );
      assert.equal(nodeClipsChildren(unclippedMotion), false);
      const plainScroll = validateAndLowerNode(
        <ScrollArea>
          <Text>Scroll</Text>
        </ScrollArea>,
      );
      assert.equal(nodeClipsChildren(plainScroll), true);
      const plainContainer = validateAndLowerNode(
        <Container>
          <Text>Open</Text>
        </Container>,
      );
      assert.equal(nodeClipsChildren(plainContainer), false);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
});
