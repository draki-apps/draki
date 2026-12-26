/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  Button,
  Chart,
  Column,
  Container,
  Link,
  Motion,
  Row,
  StaticEvalError,
  Text,
  clearStylePluginCache,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  getActiveStylePlugin,
  pluginEffect,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type AppIrTree,
  type IrNode,
  type RustContractSpec,
  type StylePlugin,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import { WebAnchor, WebCanvas, WebHtml, WebPortal, web } from "../src/index.ts";

const WEB_BDD_PROJECT_DIR = join(tmpdir(), "web-bdd");

interface WebTsWorld {
  savedStylePlugin: StylePlugin | null;
  primitivesIr?: IrNode;
  generatedRust?: string;
}

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(`rustfmt failed to spawn: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `Generated Rust failed rustfmt:\n${res.stderr}`);
}

const featurePath = resolve(
  import.meta.dirname,
  "../../../tests/bdd/specs/core_engines_iced_gpui_web.feature",
);

defineFeatureSuite<WebTsWorld>(
  featurePath,
  () => ({ savedStylePlugin: getActiveStylePlugin() }),
  async (world: WebTsWorld, step: BddStep) => {
    switch (step.text) {
      case "the Tailwind style plugin is active for Web tests": {
        await registerTailwindStylePlugin();
        break;
      }
      case "WebHtml, WebCanvas, WebAnchor, and WebPortal are lowered with ARIA, testId, tabIndex, and data-* attributes": {
        const state = createStateProxy<{ active: boolean; href: string }>();
        const onDown = createContractAction("PointerDown");
        const onKey = createContractAction("KeyDown", { payload: true });

        world.primitivesIr = validateAndLowerNode(
          <WebHtml
            tag="main"
            id="app-main"
            testId="main-region"
            role="main"
            ariaLabel="Primary Workspace"
            aria-live="polite"
            tabIndex={0}
            data-section="hero"
            data-active={state.active}
            class="w-full p-4"
          >
            <WebCanvas
              id="stage"
              testId="stage-canvas"
              width={640}
              height={360}
              onPointerDown={onDown}
              onKeyDown={onKey}
            />
            <WebAnchor
              href={state.href}
              target="_blank"
              rel="noopener noreferrer"
              ariaLabel="External Docs"
            >
              Docs
            </WebAnchor>
            <WebPortal target="#modal-root" testId="portal-root">
              <Text>Portal Content</Text>
            </WebPortal>
          </WebHtml>,
        );
        break;
      }
      case "all 4 primitives produce canonical IR with semantic attributes and event handlers": {
        const main = world.primitivesIr!;
        assert.equal(main.tag, "WebHtml");
        assert.deepEqual(main.props.html_tag, { kind: "string", value: "main" });
        assert.deepEqual(main.props.id, { kind: "string", value: "app-main" });
        assert.deepEqual(main.props.test_id, { kind: "string", value: "main-region" });
        assert.deepEqual(main.props.role, { kind: "string", value: "main" });
        assert.deepEqual(main.props["aria-label"], { kind: "string", value: "Primary Workspace" });
        assert.deepEqual(main.props["aria-live"], { kind: "string", value: "polite" });
        assert.deepEqual(main.props.tab_index, { kind: "number", value: 0 });
        assert.deepEqual(main.props["data-section"], { kind: "string", value: "hero" });

        const canvas = main.children[0];
        assert.equal(canvas?.kind, "node");
        if (canvas?.kind === "node") {
          assert.equal(canvas.node.tag, "WebCanvas");
          assert.deepEqual(canvas.node.props.canvas_width, { kind: "number", value: 640 });
          assert.deepEqual(canvas.node.props.canvas_height, { kind: "number", value: 360 });
          assert.equal(canvas.node.props.on_pointer_down?.kind, "contract_action");
          assert.equal(canvas.node.props.on_key_down?.kind, "contract_action");
        }

        const anchor = main.children[1];
        assert.equal(anchor?.kind, "node");
        if (anchor?.kind === "node") {
          assert.equal(anchor.node.tag, "WebAnchor");
          assert.deepEqual(anchor.node.props.href, { kind: "state", path: ["href"] });
          assert.deepEqual(anchor.node.props.target, { kind: "string", value: "_blank" });
          assert.deepEqual(anchor.node.props.rel, { kind: "string", value: "noopener noreferrer" });
        }

        const portal = main.children[2];
        assert.equal(portal?.kind, "node");
        if (portal?.kind === "node") {
          assert.equal(portal.node.tag, "WebPortal");
          assert.deepEqual(portal.node.props.target, { kind: "string", value: "#modal-root" });
          assert.equal(portal.node.children.length, 1);
        }
        break;
      }
      case "invalid WebHtml tag names, empty WebAnchor href, negative WebCanvas dimensions, and empty WebPortal targets throw StaticEvalError": {
        assert.throws(
          () => validateAndLowerNode(<WebHtml tag="123-bad!" />),
          (err) =>
            err instanceof StaticEvalError &&
            err.tag === "WebHtml" &&
            err.prop === "tag" &&
            /must be a valid HTML tag name/.test(err.message),
        );
        assert.throws(
          () => validateAndLowerNode(<WebAnchor href="   ">Bad</WebAnchor>),
          (err) =>
            err instanceof StaticEvalError &&
            err.tag === "WebAnchor" &&
            err.prop === "href" &&
            /must be a non-empty string/.test(err.message),
        );
        assert.throws(
          () => validateAndLowerNode(<WebCanvas width={-10} height={100} />),
          (err) =>
            err instanceof StaticEvalError &&
            err.tag === "WebCanvas" &&
            err.prop === "width" &&
            /must be a non-negative finite number/.test(err.message),
        );
        assert.throws(
          () => validateAndLowerNode(<WebPortal target="  " />),
          (err) =>
            err instanceof StaticEvalError &&
            err.tag === "WebPortal" &&
            err.prop === "target" &&
            /must be a non-empty CSS selector/.test(err.message),
        );
        break;
      }
      case "the web() target emits a multi-route app with contracts, motion, charts, Web primitives, and plugins": {
        const model = createContractModelProxy<{ count: number }>();
        const inc = createContractAction<[]>("Increment");

        const contract: RustContractSpec = {
          rsPath: "app/page.rs",
          genTsPath: "app/.draki/page.gen.ts",
          structName: "State",
          messageName: "Message",
          enums: [],
          fields: [{ name: "count", rustType: "u32", tsType: "number", kind: "int" }],
          methods: [{ name: "increment", kind: "action", params: [] }],
        };

        const homeEval = runWithEvalContext({}, (ctx) => {
          const [open, setOpen] = useUiState(true, "open");
          useWindowTitle("Web BDD");
          const root = validateAndLowerNode(
            <WebHtml tag="main" role="main" class="w-full p-6">
              <Column class="gap-4">
                <Text>Counter: {model.count}</Text>
                <Row class="gap-2">
                  <Button onClick={inc}>Inc</Button>
                  <Button onClick={setOpen.toggle}>Toggle</Button>
                  <Button onClick={pluginEffect("opener", "open_url", ["https://draki.dev"])}>
                    Open
                  </Button>
                </Row>
                <Motion
                  when={open}
                  initial={{ y: 12, opacity: 0 }}
                  animate={{ y: 0, opacity: 1 }}
                  exit={{ y: -8, opacity: 0 }}
                >
                  <Container class="p-3 rounded-lg bg-zinc-900">
                    <Text>Animated Card</Text>
                  </Container>
                </Motion>
                <Chart
                  chartType="line"
                  labels={["Jan", "Feb"]}
                  series={[{ label: "ARR", values: [10, 25], color: "#3b82f6" }]}
                />
                <WebAnchor href="https://draki.dev" target="_blank">
                  Draki Site
                </WebAnchor>
                <Link href="/about">About</Link>
              </Column>
            </WebHtml>,
          );

          return {
            version: 1 as const,
            kind: "page" as const,
            source: "app/page.tsx",
            local_states: ctx.localStates.decls,
            title_parts: ctx.titleParts,
            root,
          };
        });

        const aboutEval = runWithEvalContext({}, () => ({
          version: 1 as const,
          kind: "page" as const,
          source: "app/about/page.tsx",
          root: validateAndLowerNode(
            <Container class="p-4">
              <Text>About Draki Web</Text>
            </Container>,
          ),
        }));

        const tree: AppIrTree = {
          appDir: join(WEB_BDD_PROJECT_DIR, "app"),
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: join(WEB_BDD_PROJECT_DIR, "app", "page.tsx"),
              variantName: "Home",
              moduleName: "page_home",
              appMsgVariant: "PageHome",
              viewFnName: "view_page_home",
              params: [],
              layoutIndices: [],
              contract,
              ir: homeEval,
            },
            {
              segments: [{ kind: "static", name: "about" }],
              tsxPath: join(WEB_BDD_PROJECT_DIR, "app", "about", "page.tsx"),
              variantName: "About",
              moduleName: "page_about",
              appMsgVariant: "PageAbout",
              viewFnName: "view_page_about",
              params: [],
              layoutIndices: [],
              ir: aboutEval,
            },
          ],
        };

        const target = web({
          outDir: "./src/generated",
          defaultTheme: "dark",
          format: false,
          mountSelector: "#draki-app",
        });
        const files = target.emitAppRouter(tree, { projectDir: WEB_BDD_PROJECT_DIR });
        assert.ok(files.length >= 1);
        world.generatedRust = files[0]!.content as string;
        break;
      }
      case "the generated Web Rust code contains WebApplication impl, route handling, motion specs, chart rendering, and plugin calls": {
        const rust = world.generatedRust!;
        assert.ok(rust.includes("impl draki_web_core::WebApplication for App"));
        assert.ok(rust.includes("pub enum Route"));
        assert.ok(rust.includes("Route::Home") && rust.includes("Route::About"));
        assert.ok(rust.includes("pub struct App"));
        assert.ok(rust.includes("pub enum AppMessage"));
        assert.ok(rust.includes("WebMotionSpec"));
        assert.ok(rust.includes("draki_web_core::chart"));
        assert.ok(rust.includes("WebEffect::PluginEffect"));
        assert.ok(rust.includes("draki_web_core::web_html"));
        assert.ok(rust.includes("draki_web_core::web_anchor"));
        break;
      }
      case "the generated Web Rust code passes rustfmt --edition 2024 validation": {
        assertValidRustSyntax(world.generatedRust!);
        break;
      }
      default:
        throw new Error(`Unrecognized @web-ts BDD step (line ${step.line}): ${step.text}`);
    }
  },
  (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
  },
  { tag: "@web-ts" },
);
