/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import { createSlotNode } from "../src/eval.ts";
import {
  Button,
  Chart,
  Column,
  Container,
  Lottie,
  Motion,
  PaneGrid,
  Row,
  Show,
  StaticEvalError,
  Svg,
  Table,
  Text,
  assignDebugNodeIds,
  clearStylePluginCache,
  collectDevToolsManifest,
  createStateProxy,
  getActiveStylePlugin,
  localLottie,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type DevToolsManifest,
  type DrakiChild,
  type IrNode,
  type StylePlugin,
} from "../src/index.ts";
import { jsxDEV } from "../src/jsx-dev-runtime.ts";
import { clearRegisteredLotties } from "../src/lottie/bake.ts";
import { parseDrakiJson, runRunner } from "../src/runner.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

const THIS_FILE = fileURLToPath(import.meta.url);
const __dirname = dirname(THIS_FILE);
const featurePath = resolve(__dirname, "../../../tests/bdd/specs/core_devtools.feature");
const EXPLICIT_SOURCE_PATH = join(tmpdir(), "draki-workspace", "app", "hero", "page.tsx");
const ID_BDD_PROJECT_DIR = join(tmpdir(), "draki-id-bdd");
const MANIFEST_BDD_PROJECT_DIR = join(tmpdir(), "draki-manifest-bdd");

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

interface DevToolsTsWorld {
  savedStylePlugin: StylePlugin | null;
  tempDirs: string[];
  simpleTree?: AppIrTree;
  idSnap1?: Array<string | undefined>;
  idSnap2?: Array<string | undefined>;
  richTree?: AppIrTree;
  manifest?: DevToolsManifest;
  stackIr?: IrNode;
  explicitSrcIr?: IrNode;
  fallbackSrcA?: IrNode;
  fallbackSrcB?: IrNode;
  throwCaught: boolean;
  defaultDevtools?: boolean;
  falseDevtools?: boolean;
  trueDevtools?: boolean;
  badDevtoolsErrors: unknown[];
  runnerDisabledOut?: { devtools: boolean; rootComponentStack: string[]; rootSourceFile: string | null };
  runnerEnabledOut?: { devtools: boolean; rootComponentStack: string[] };
  runnerPagePath?: string;
}

defineFeatureSuite<DevToolsTsWorld>(
  featurePath,
  () => {
    const savedStylePlugin = getActiveStylePlugin();
    setActiveStylePlugin(mockStylePlugin);
    return {
      savedStylePlugin,
      tempDirs: [],
      throwCaught: false,
      badDevtoolsErrors: [],
    };
  },
  async (world: DevToolsTsWorld, step: BddStep) => {
    const text = step.text;

    switch (text) {
      case "an AppIrTree with root layout, home page, and parallel inspector slot with fallback": {
        const projectDir = ID_BDD_PROJECT_DIR;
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
        world.simpleTree = {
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
                  ir: {
                    version: 1,
                    kind: "page",
                    source: "app/@inspector/page.tsx",
                    root: slotPageIr,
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
                  root: slotFallbackIr,
                },
              },
            },
          ],
        };
        return;
      }
      case "assignDebugNodeIds runs twice on the tree": {
        const tree = world.simpleTree;
        assert.ok(tree);
        assignDebugNodeIds(tree);
        world.idSnap1 = [
          tree.layouts[0]!.ir.root.debug?.id,
          tree.pages[0]!.ir.root.debug?.id,
          tree.parallelSlots[0]!.pages[0]!.ir.root.debug?.id,
          tree.parallelSlots[0]!.fallback!.ir.root.debug?.id,
        ];
        assignDebugNodeIds(tree);
        world.idSnap2 = [
          tree.layouts[0]!.ir.root.debug?.id,
          tree.pages[0]!.ir.root.debug?.id,
          tree.parallelSlots[0]!.pages[0]!.ir.root.debug?.id,
          tree.parallelSlots[0]!.fallback!.ir.root.debug?.id,
        ];
        return;
      }
      case "deterministic IDs are assigned across all scopes and repeat execution leaves every ID unchanged": {
        assert.deepEqual(world.idSnap1, [
          "layout:Root#0",
          "page:Home#0",
          "slot:inspector#0",
          "slot:inspector#2",
        ]);
        assert.deepEqual(world.idSnap2, world.idSnap1);
        return;
      }

      case "an AppIrTree containing nested components, Motion, Lottie, Chart, Svg animations, Show branches, Table, PaneGrid, and duplicate slot names": {
        const projectDir = MANIFEST_BDD_PROJECT_DIR;
        const lottieRef = localLottie(SAMPLE_LOTTIE_JSON);
        const state = createStateProxy<{ scores: number[] }>();

        function HeroCard({ children }: { children?: DrakiChild }) {
          return (
            <Container class="p-4 bg-white dark:bg-neutral-900" data-featured={true}>
              {children}
            </Container>
          );
        }

        const homeIr = runWithEvalContext({}, () => {
          const [playing] = useUiState(true, "playing");
          const [open] = useUiState(true, "open");
          return validateAndLowerNode(
            <Column class="gap-4 p-6">
              <HeroCard>
                <Motion
                  initial={{ y: 12 }}
                  animate={{ y: 0 }}
                  transition={{ duration: 0.4, ease: "easeOut" }}
                >
                  <Button class="bg-blue-600 hover:bg-blue-500 transition-all duration-200">
                    Go
                  </Button>
                </Motion>
                <Lottie src={lottieRef} speed={1.5} loop={false} playing={playing} />
                <Chart
                  chartType="bar"
                  labels={["Q1", "Q2"]}
                  series={[{ label: "Rev", color: "#4f46e5", values: [10, 20] }]}
                />
                <Svg
                  content='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/></svg>'
                  class="size-4 animate-spin transition-colors duration-300"
                />
                <Show when={open} fallback={<Text>Off</Text>}>
                  <Text>On</Text>
                </Show>
                <Table
                  rows={[{ name: "Alice" }]}
                  columns={[
                    {
                      header: <Text>User</Text>,
                      render: (r) => <Text>{r.name}</Text>,
                    },
                  ]}
                />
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
                    { title: "Right", content: <Text>Right</Text> },
                  ]}
                />
              </HeroCard>
            </Column>,
          );
        });

        const layoutRootIr = validateAndLowerNode(
          <Row>
            {createSlotNode("children")}
            {createSlotNode("panel")}
          </Row>,
          { allowSlot: true, expectedSlots: ["children", "panel"] },
        );
        const layoutAdminIr = validateAndLowerNode(
          <Row>
            {createSlotNode("children")}
            {createSlotNode("panel")}
          </Row>,
          { allowSlot: true, expectedSlots: ["children", "panel"] },
        );

        world.richTree = {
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
              slotNames: ["panel"],
              parallelSlotIndices: [0],
              ir: { version: 1, kind: "layout", source: "app/layout.tsx", root: layoutRootIr },
            },
            {
              segments: [{ kind: "static", name: "admin" }],
              tsxPath: join(projectDir, "app/admin/layout.tsx"),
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
                source: "app/admin/layout.tsx",
                root: layoutAdminIr,
              },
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
              name: "panel",
              layoutIndex: 0,
              baseSegments: [],
              pascalId: "RootPanel",
              fieldName: "root_panel",
              pages: [
                {
                  segments: [],
                  tsxPath: join(projectDir, "app/@panel/page.tsx"),
                  variantName: "Home",
                  moduleName: "slot_root_panel_home",
                  appMsgVariant: "SlotRootPanelHome",
                  viewFnName: "view_slot_root_panel_home",
                  params: [],
                  ir: {
                    version: 1,
                    kind: "page",
                    source: "app/@panel/page.tsx",
                    root: validateAndLowerNode(<Text>Root Panel</Text>),
                  },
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
                  tsxPath: join(projectDir, "app/admin/@panel/page.tsx"),
                  variantName: "Admin",
                  moduleName: "slot_admin_panel_admin",
                  appMsgVariant: "SlotAdminPanelAdmin",
                  viewFnName: "view_slot_admin_panel_admin",
                  params: [],
                  ir: {
                    version: 1,
                    kind: "page",
                    source: "app/admin/@panel/page.tsx",
                    root: validateAndLowerNode(<Text>Admin Panel</Text>),
                  },
                },
              ],
            },
          ],
        };
        return;
      }
      case "collectDevToolsManifest runs on the tree": {
        assert.ok(world.richTree);
        world.manifest = collectDevToolsManifest(world.richTree, {
          engine: "gpui",
          projectDir: MANIFEST_BDD_PROJECT_DIR,
        });
        return;
      }
      case "the JSON-serializable manifest captures routes, layouts, disambiguated parallel slots, elements, motions, lotties, charts, and CSS animations accurately": {
        const m = world.manifest;
        assert.ok(m);
        assert.deepEqual(JSON.parse(JSON.stringify(m)), m);
        assert.equal(m.version, 1);
        assert.equal(m.engine, "gpui");
        assert.equal(m.layouts.length, 2);
        assert.equal(m.routes.length, 1);
        assert.equal(m.parallelSlots.length, 2);
        const slotEls = m.elements.filter((e) => e.scope.startsWith("slot:"));
        assert.deepEqual(
          slotEls.map((e) => e.id),
          ["slot:root_panel#0", "slot:admin_panel#0"],
        );
        assert.equal(m.motions.length, 1);
        assert.equal(m.lotties.length, 1);
        assert.equal(m.charts.length, 2);
        assert.ok(m.charts.some((c) => c.chartType === "bar"));
        assert.ok(m.charts.some((c) => c.chartType === "donut" && c.donutRatio === 0.7));
        assert.equal(m.cssAnimations.length, 2);
        return;
      }

      case "nested named, displayName-annotated, anonymous, and throwing JSX components plus explicit jsxDEV source locations": {
        return;
      }
      case "components are evaluated and lowered to IR": {
        function InnerBadge({ label }: { label: string }) {
          return <Text>{label}</Text>;
        }
        const CardFrame = ({ children }: { children?: DrakiChild }) => (
          <Container class="p-4">
            <InnerBadge label="Hi" />
            {children}
          </Container>
        );
        (CardFrame as { displayName?: string }).displayName = "CustomCardFrame";

        const Anon = (() => {
          const fn = () => <Text>Anon</Text>;
          Object.defineProperty(fn, "name", { value: "" });
          return fn;
        })();

        function Boom(): never {
          throw new Error("boom");
        }
        try {
          validateAndLowerNode(<Boom />);
        } catch {
          world.throwCaught = true;
        }

        function RootView() {
          return (
            <Column>
              <CardFrame>
                <Anon />
              </CardFrame>
            </Column>
          );
        }
        world.stackIr = validateAndLowerNode(<RootView />);
        world.explicitSrcIr = validateAndLowerNode(
          jsxDEV(
            Container,
            { class: "p-3" },
            undefined,
            false,
            {
              fileName: `${pathToFileURL(EXPLICIT_SOURCE_PATH).href}?t=1700000000`,
              lineNumber: 42,
              columnNumber: 9,
            },
            undefined,
          ),
        );
        world.fallbackSrcA = validateAndLowerNode(<Container class="p-2" />);
        world.fallbackSrcB = validateAndLowerNode(<Container class="p-4" />);
        return;
      }
      case "component stacks unwind cleanly after throws, record exact nesting with Anonymous fallback, and preserve explicit and stack-derived source locations": {
        assert.equal(world.throwCaught, true);
        assert.deepEqual(world.stackIr?.debug?.componentStack, ["RootView"]);
        const card = world.stackIr?.children[0];
        assert.equal(card?.kind, "node");
        if (card?.kind === "node") {
          assert.deepEqual(card.node.debug?.componentStack, ["RootView", "CustomCardFrame"]);
          const badge = card.node.children[0];
          const anon = card.node.children[1];
          assert.equal(badge?.kind, "node");
          assert.equal(anon?.kind, "node");
          if (badge?.kind === "node") {
            assert.deepEqual(badge.node.debug?.componentStack, [
              "RootView",
              "CustomCardFrame",
              "InnerBadge",
            ]);
          }
          if (anon?.kind === "node") {
            assert.deepEqual(anon.node.debug?.componentStack, ["RootView", "Anonymous"]);
          }
        }
        assert.deepEqual(world.explicitSrcIr?.debug?.source, {
          file: EXPLICIT_SOURCE_PATH,
          line: 42,
          col: 9,
        });
        assert.equal(world.fallbackSrcA?.debug?.source?.file, THIS_FILE);
        assert.equal(
          world.fallbackSrcB?.debug?.source?.line,
          (world.fallbackSrcA?.debug?.source?.line ?? 0) + 1,
        );
        return;
      }

      case "temporary draki.json configs and a probe build target": {
        const dir = await mkdtemp(join(tmpdir(), "draki-devtools-bdd-cfg-"));
        world.tempDirs.push(dir);
        return;
      }
      case "parseDrakiJson parses default, explicit false/true, and invalid devtools configs and runRunner executes with and without --devtools": {
        const dir = world.tempDirs[world.tempDirs.length - 1]!;
        const defPath = join(dir, "default.json");
        const falsePath = join(dir, "false.json");
        const truePath = join(dir, "true.json");
        await writeFile(defPath, JSON.stringify({ engine: "gpui" }), "utf8");
        await writeFile(falsePath, JSON.stringify({ engine: "gpui", devtools: false }), "utf8");
        await writeFile(truePath, JSON.stringify({ engine: "iced", devtools: true }), "utf8");

        world.defaultDevtools = (await parseDrakiJson(defPath)).devtools;
        world.falseDevtools = (await parseDrakiJson(falsePath)).devtools;
        world.trueDevtools = (await parseDrakiJson(truePath)).devtools;

        for (const badVal of ["yes", 1, null]) {
          const badPath = join(dir, `bad-${String(badVal)}.json`);
          await writeFile(badPath, JSON.stringify({ engine: "gpui", devtools: badVal }), "utf8");
          try {
            await parseDrakiJson(badPath);
            world.badDevtoolsErrors.push(undefined);
          } catch (err) {
            world.badDevtoolsErrors.push(err);
          }
        }

        const coreDir = resolve(__dirname, "..");
        const coreIndexUrl = pathToFileURL(join(coreDir, "src/index.ts")).href;
        const coreJsxUrl = pathToFileURL(join(coreDir, "src/jsx-runtime.ts")).href;
        await mkdir(join(dir, "app"), { recursive: true });
        const pagePath = join(dir, "app", "page.tsx");
        world.runnerPagePath = pagePath;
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

        const makeCfg = async (name: string, marker: string) => {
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
        path: ${JSON.stringify(marker)},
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

        const disabledMarker = join(dir, "disabled.json");
        const disabledCfg = await makeCfg("disabled.config.ts", disabledMarker);
        await runRunner(["build", "--config", disabledCfg]);
        world.runnerDisabledOut = JSON.parse(await readFile(disabledMarker, "utf8"));

        const enabledMarker = join(dir, "enabled.json");
        const enabledCfg = await makeCfg("enabled.config.ts", enabledMarker);
        await runRunner(["build", "--config", enabledCfg, "--devtools"]);
        world.runnerEnabledOut = JSON.parse(await readFile(enabledMarker, "utf8"));
        return;
      }
      case "default devtools is false, explicit booleans are preserved, non-boolean values throw StaticEvalError, and --devtools overrides devtools to true": {
        assert.equal(world.defaultDevtools, false);
        assert.equal(world.falseDevtools, false);
        assert.equal(world.trueDevtools, true);
        assert.equal(world.badDevtoolsErrors.length, 3);
        for (const err of world.badDevtoolsErrors) {
          assert.ok(err instanceof StaticEvalError);
          assert.match(err.message, /invalid "devtools"; expected boolean/i);
        }
        assert.equal(world.runnerDisabledOut?.devtools, false);
        assert.deepEqual(world.runnerDisabledOut?.rootComponentStack, ["DemoPage"]);
        assert.ok(world.runnerDisabledOut?.rootSourceFile && world.runnerPagePath);
        assert.equal(
          await realpath(world.runnerDisabledOut.rootSourceFile),
          await realpath(world.runnerPagePath),
        );
        assert.equal(world.runnerEnabledOut?.devtools, true);
        assert.deepEqual(world.runnerEnabledOut?.rootComponentStack, ["DemoPage"]);
        return;
      }

      default:
        throw new Error(`Unhandled BDD step on line ${step.line}: ${text}`);
    }
  },
  async (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
    clearRegisteredLotties();
    for (const dir of world.tempDirs) {
      await rm(dir, { recursive: true, force: true });
    }
  },
  { tag: "@devtools-ts" },
);
