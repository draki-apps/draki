/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  Button,
  Column,
  Container,
  Link,
  Opaque,
  Row,
  Stack,
  StaticEvalError,
  Text,
  batch,
  clearStylePluginCache,
  clipboard,
  createContractAction,
  createStateProxy,
  getActiveStylePlugin,
  navigate,
  notify,
  pluginEffect,
  runWithEvalContext,
  setActiveStylePlugin,
  useRoute,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type AppIrTree,
  type IrNode,
  type StylePlugin,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import { Float, Pin, VerticalSlider, iced } from "../src/index.ts";

const ICED_BDD_PROJECT_DIR = join(tmpdir(), "iced-bdd");

interface IcedTsWorld {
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

defineFeatureSuite<IcedTsWorld>(
  featurePath,
  () => ({ savedStylePlugin: getActiveStylePlugin() }),
  async (world: IcedTsWorld, step: BddStep) => {
    switch (step.text) {
      case "the Tailwind style plugin is active for Iced tests": {
        await registerTailwindStylePlugin();
        break;
      }
      case "Pin, Float, and VerticalSlider are lowered into canonical IR": {
        const state = createStateProxy<{ level: number }>();
        const onLevel = createContractAction<[number]>("SetLevel", { payload: true });
        world.primitivesIr = validateAndLowerNode(
          <Column class="gap-3">
            <Stack style={{ width: 240, height: 120 }}>
              <Container class="w-full h-full bg-slate-800" />
              <Pin x={12} y={8}>
                <Text>Badge</Text>
              </Pin>
            </Stack>
            <Float scale={1.05} translateX={4} translateY={-2}>
              <Opaque>
                <Text>Floating</Text>
              </Opaque>
            </Float>
            <VerticalSlider
              min={0}
              max={100}
              value={state.level}
              onChange={onLevel}
              style={{ height: 120 }}
            />
          </Column>,
        );
        break;
      }
      case "Pin preserves x and y coordinates with its child node": {
        const ir = world.primitivesIr!;
        const stack = ir.children[0];
        assert.equal(stack?.kind, "node");
        if (stack?.kind === "node") {
          const pin = stack.node.children[1];
          assert.equal(pin?.kind, "node");
          if (pin?.kind === "node") {
            assert.equal(pin.node.tag, "Pin");
            assert.deepEqual(pin.node.props.x, { kind: "number", value: 12 });
            assert.deepEqual(pin.node.props.y, { kind: "number", value: 8 });
            assert.equal(pin.node.children.length, 1);
          }
        }
        break;
      }
      case "Float preserves scale, translate_x, and translate_y with its child node": {
        const flt = world.primitivesIr!.children[1];
        assert.equal(flt?.kind, "node");
        if (flt?.kind === "node") {
          assert.equal(flt.node.tag, "Float");
          assert.deepEqual(flt.node.props.scale, { kind: "number", value: 1.05 });
          assert.deepEqual(flt.node.props.translate_x, { kind: "number", value: 4 });
          assert.deepEqual(flt.node.props.translate_y, { kind: "number", value: -2 });
          assert.equal(flt.node.children.length, 1);
        }
        break;
      }
      case "VerticalSlider preserves min, max, value state binding, and on_change contract action": {
        const slider = world.primitivesIr!.children[2];
        assert.equal(slider?.kind, "node");
        if (slider?.kind === "node") {
          assert.equal(slider.node.tag, "VerticalSlider");
          assert.deepEqual(slider.node.props.min, { kind: "number", value: 0 });
          assert.deepEqual(slider.node.props.max, { kind: "number", value: 100 });
          assert.deepEqual(slider.node.props.value, { kind: "state", path: ["level"] });
          assert.deepEqual(slider.node.props.on_change, {
            kind: "contract_action",
            variant: "SetLevel",
            acceptsPayload: true,
          });
        }
        break;
      }
      case "integer useUiState bound to VerticalSlider is promoted to float": {
        const decls = runWithEvalContext({}, (ctx) => {
          const [level, setLevel] = useUiState(50, "level");
          validateAndLowerNode(<VerticalSlider min={0} max={100} value={level} onChange={setLevel} />);
          return ctx.localStates.decls;
        });
        assert.deepEqual(decls, [{ id: "level", kind: "float", initial: 50 }]);
        break;
      }
      case "invalid VerticalSlider children, negative Float scale, and disallowed Pin class props throw StaticEvalError": {
        const state = createStateProxy<{ level: number }>();
        assert.throws(
          () =>
            validateAndLowerNode(
              <VerticalSlider value={state.level}>
                <Text>Invalid</Text>
              </VerticalSlider>,
            ),
          (err) =>
            err instanceof StaticEvalError &&
            err.tag === "VerticalSlider" &&
            /cannot contain nested widget node <Text>/.test(err.message),
        );
        assert.throws(
          () =>
            validateAndLowerNode(
              <Float scale={-0.5}>
                <Text>Invalid</Text>
              </Float>,
            ),
          (err) =>
            err instanceof StaticEvalError &&
            err.tag === "Float" &&
            err.prop === "scale" &&
            /Expected non-negative finite number/.test(err.message),
        );
        assert.throws(
          () =>
            validateAndLowerNode(
              <Pin class="bg-red-500" x={0} y={0}>
                <Text>Invalid</Text>
              </Pin>,
            ),
          (err) =>
            err instanceof StaticEvalError &&
            err.tag === "Pin" &&
            err.prop === "class" &&
            /Unsupported style attribute "bg"/.test(err.message),
        );
        break;
      }
      case "the iced() target emits a multi-route app with local state, batch, ops, theme variants, and plugins": {
        const homeEval = runWithEvalContext({}, (ctx) => {
          const [count, setCount] = useUiState(0, "count");
          const theme = useTheme();
          const route = useRoute();
          useWindowTitle("Iced BDD — ", count);

          const root = validateAndLowerNode(
            <Container class="w-full h-full p-6 bg-white dark:bg-zinc-950">
              <Column class="gap-3">
                <Text class="text-xl font-bold text-zinc-900 dark:text-zinc-50">
                  Count: {count}
                </Text>
                <Row class="gap-2">
                  <Button
                    class="px-3 py-2 rounded-md bg-blue-600 hover:bg-blue-500 active:bg-blue-700 disabled:bg-zinc-700 text-white"
                    onClick={batch(
                      setCount.inc(1),
                      clipboard.write("copied-from-iced"),
                      notify("Saved", "Counter incremented"),
                      pluginEffect("opener", "open_url", ["https://draki.dev"]),
                    )}
                  >
                    Save
                  </Button>
                  <Button onClick={theme.toggle}>Toggle Theme</Button>
                  <Button onClick={navigate("/settings")}>Go Settings</Button>
                  <Button onClick={route.back}>Back</Button>
                </Row>
                <Link href="/settings">Settings Link</Link>
              </Column>
            </Container>,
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

        const settingsEval = runWithEvalContext({}, () => ({
          version: 1 as const,
          kind: "page" as const,
          source: "app/settings/page.tsx",
          root: validateAndLowerNode(
            <Container class="w-full h-full p-6">
              <Text>Settings</Text>
            </Container>,
          ),
        }));

        const tree: AppIrTree = {
          appDir: join(ICED_BDD_PROJECT_DIR, "app"),
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: join(ICED_BDD_PROJECT_DIR, "app", "page.tsx"),
              variantName: "Home",
              moduleName: "page_home",
              appMsgVariant: "PageHome",
              viewFnName: "view_page_home",
              params: [],
              layoutIndices: [],
              ir: homeEval,
            },
            {
              segments: [{ kind: "static", name: "settings" }],
              tsxPath: join(ICED_BDD_PROJECT_DIR, "app", "settings", "page.tsx"),
              variantName: "Settings",
              moduleName: "page_settings",
              appMsgVariant: "PageSettings",
              viewFnName: "view_page_settings",
              params: [],
              layoutIndices: [],
              ir: settingsEval,
            },
          ],
        };

        const target = iced({
          outDir: "./src/generated",
          defaultTheme: "dark",
          format: false,
          window: { title: "Iced BDD", width: 1024, height: 700 },
        });
        const files = target.emitAppRouter(tree, { projectDir: ICED_BDD_PROJECT_DIR });
        assert.ok(files.length >= 1);
        assert.equal(typeof files[0]!.content, "string");
        world.generatedRust = files[0]!.content as string;
        break;
      }
      case "the generated Iced Rust code contains route enum variants, state updates, clipboard and plugin ops, and dark theme branches": {
        const rust = world.generatedRust!;
        assert.ok(rust.includes("pub enum Route"));
        assert.ok(rust.includes("Route::Home") && rust.includes("Route::Settings"));
        assert.ok(rust.includes("pub struct App"));
        assert.ok(rust.includes("pub enum AppMessage"));
        assert.match(rust, /pub count:\s*i32/);
        assert.match(rust, /self\.count\s*\+=\s*1/);
        assert.ok(rust.includes("Message::BatchCount"));
        assert.ok(rust.includes("iced::clipboard::write"));
        assert.ok(rust.includes('"opener"'));
        assert.ok(rust.includes("theme.extended_palette().is_dark"));
        assert.ok(rust.includes("iced::widget::button::Status::Hovered"));
        break;
      }
      case "the generated Iced Rust code passes rustfmt --edition 2024 validation": {
        assertValidRustSyntax(world.generatedRust!);
        break;
      }
      default:
        throw new Error(`Unrecognized @iced-ts BDD step (line ${step.line}): ${step.text}`);
    }
  },
  (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
  },
  { tag: "@iced-ts" },
);
