/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, it } from "node:test";
import {
  Container,
  DEFAULT_ENGINE_CAPABILITIES,
  QrCode,
  Svg,
  Text,
  buildProject,
  clearCompilerPluginCache,
  definePrimitive,
  evaluatePageFile,
  pluginSupportsEngine,
  prepareCompilerPluginsForProject,
  resolveEngineCapabilities,
  resolvePluginNodeEmitter,
  runWithEvalContext,
  unregisterCompilerPlugin,
  useEngine,
  useTarget,
  validateAndLowerNode,
  withCompilerPlugins,
  type CompilerPlugin,
  type DrakiTarget,
  type EngineEmitHelpers,
} from "../src/index.ts";

describe("compile-time target engine & capability propagation", () => {
  it("exposes useEngine() / useTarget() so components can specialize native widgets or fall back cleanly", () => {
    function SmartQr({ value }: { value: string }) {
      const target = useEngine();
      const alias = useTarget();
      assert.equal(alias.engine, target.engine);

      if (target.capabilities.nativeQrCode) {
        return <QrCode value={value} />;
      }
      return (
        <Svg
          content={`<svg xmlns="http://www.w3.org/2000/svg"><title>${value}</title></svg>`}
        />
      );
    }

    const gpuiTree = runWithEvalContext({ engine: "gpui" }, () =>
      validateAndLowerNode(<SmartQr value="https://draki.dev" />),
    );
    assert.equal(gpuiTree.tag, "QrCode");

    const customFallbackTree = runWithEvalContext(
      { engine: "minimal-canvas", capabilities: { nativeQrCode: false } },
      () => validateAndLowerNode(<SmartQr value="https://draki.dev" />),
    );
    assert.equal(customFallbackTree.tag, "Svg");
    assert.equal(
      customFallbackTree.props.content?.kind === "string"
        ? customFallbackTree.props.content.value
        : "",
      '<svg xmlns="http://www.w3.org/2000/svg"><title>https://draki.dev</title></svg>',
    );
  });

  it("passes engine & capabilities into PrimitiveLowerContext inside lowerProps", () => {
    const AdaptiveWidget = definePrimitive<{ payload: string }>({
      tag: "AdaptiveWidget",
      allowedProps: new Set(["payload", "mode", "engine_tag"]),
      lowerProps(rawProps, props, ctx) {
        props.engine_tag = { kind: "string", value: ctx.engine };
        props.mode = {
          kind: "string",
          value: ctx.capabilities.nativeBlur ? "glass-native" : "solid-fallback",
        };
        props.payload = ctx.lowerValue("payload", rawProps.payload);
        return new Set(["payload"]);
      },
    });

    const icedIr = runWithEvalContext({ engine: "iced" }, () =>
      validateAndLowerNode(<AdaptiveWidget payload="hello" />),
    );
    assert.deepEqual(icedIr.props.engine_tag, { kind: "string", value: "iced" });
    assert.deepEqual(icedIr.props.mode, { kind: "string", value: "solid-fallback" });

    const gpuiIr = runWithEvalContext({ engine: "gpui" }, () =>
      validateAndLowerNode(<AdaptiveWidget payload="hello" />),
    );
    assert.deepEqual(gpuiIr.props.engine_tag, { kind: "string", value: "gpui" });
    assert.deepEqual(gpuiIr.props.mode, { kind: "string", value: "glass-native" });
  });

  it("supports CompilerPlugin.fallbackEmitter for multi-engine plugins with partial specialization", () => {
    const plugin: CompilerPlugin = {
      name: "multi-engine-qr",
      emitters: {
        iced: () => "iced::widget::qr_code(&state.qr)",
      },
      fallbackEmitter: (node, helpers) =>
        `fallback_svg(${JSON.stringify(helpers.engine)}, ${JSON.stringify(node.tag)})`,
    };

    assert.equal(pluginSupportsEngine(plugin, "iced"), true);
    assert.equal(pluginSupportsEngine(plugin, "gpui"), true);
    assert.equal(pluginSupportsEngine(plugin, "custom-engine"), true);

    const fakeHelpers = {
      engine: "custom-engine",
      capabilities: resolveEngineCapabilities("custom-engine"),
      isRoutedPage: true,
      devtools: false,
      emitChild: () => "",
      emitSingleChild: () => "",
      emitStringRefExpr: () => '""',
      emitOwnedStringExpr: () => 'String::new()',
      emitBoolExpr: () => "false",
      emitStringListExpr: () => "Vec::new()",
      emitExpr: () => "",
      emitLength: () => undefined,
      isUnitAction: () => true,
      getLocalSetterDecl: () => undefined,
      emitUnitAction: () => "",
      emitEventCallback: () => "",
      allocElementId: () => '"id"',
    } satisfies EngineEmitHelpers;

    const fakeNode = { tag: "SmartQr", props: {}, children: [] };

    withCompilerPlugins([plugin], () => {
      assert.equal(
        resolvePluginNodeEmitter("iced", fakeNode, { ...fakeHelpers, engine: "iced" }),
        "iced::widget::qr_code(&state.qr)",
      );
      assert.equal(
        resolvePluginNodeEmitter("custom-engine", fakeNode, fakeHelpers),
        'fallback_svg("custom-engine", "SmartQr")',
      );
    });
  });

  it("injects __DRAKI_ENGINE__ define for dead-branch pruning & evaluates per target in buildProject + plugin init", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-target-ctx-"));
    clearCompilerPluginCache();
    try {
      await mkdir(join(dir, "app"), { recursive: true });
      await mkdir(join(dir, "node_modules", "draki-test-multi"), { recursive: true });

      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({
          name: "target-ctx-app",
          dependencies: { "draki-test-multi": "0.1.0" },
        }),
      );

      await writeFile(
        join(dir, "node_modules", "draki-test-multi", "package.json"),
        JSON.stringify({
          name: "draki-test-multi",
          type: "module",
          draki: {
            compilerPlugin: "./index.mjs",
          },
        }),
      );

      await writeFile(
        join(dir, "node_modules", "draki-test-multi", "index.mjs"),
        `
        export function createCompilerPlugin(opts) {
          globalThis.__drakiCapturedPluginOpts = globalThis.__drakiCapturedPluginOpts || [];
          globalThis.__drakiCapturedPluginOpts.push(opts);
          return {
            name: "draki-test-multi",
            fallbackEmitter: () => "// fallback",
          };
        }
        `,
      );

      await writeFile(
        join(dir, "app", "page.tsx"),
        `
        import { Container, QrCode, Svg, Text, useEngine } from "@draki/core";
        declare const __DRAKI_ENGINE__: string;

        export default function Page() {
          const { engine, capabilities } = useEngine();
          const prunedTag = __DRAKI_ENGINE__ === "gpui" ? "pruned-gpui" : "pruned-other";
          return (
            <Container>
              <Text>{engine}:{prunedTag}</Text>
              {capabilities.nativeQrCode ? (
                <QrCode value="https://draki.dev" />
              ) : (
                <Svg content="<svg/>" />
              )}
            </Container>
          );
        }
        `,
      );

      // Direct evaluatePageFile test with __DRAKI_ENGINE__ define
      const directDoc = await evaluatePageFile({
        entry: join(dir, "app", "page.tsx"),
        engine: "gpui",
      });
      assert.equal(directDoc.root.tag, "Container");
      const firstChild = directDoc.root.children[0];
      assert.equal(firstChild?.kind, "node");
      assert.deepEqual(
        firstChild.node.children.map((c) => (c.kind === "text" ? c.value : "")).join(""),
        "gpui:pruned-gpui",
      );

      // Multi-target buildProject test: one engine supports nativeQrCode, one falls back to Svg
      (globalThis as Record<string, unknown>).__drakiCapturedPluginOpts = [];
      const seenTagsByEngine = new Map<string, string>();
      const makeTarget = (name: string, nativeQrCode: boolean): DrakiTarget => ({
        name,
        capabilities: { nativeQrCode },
        emitAppRouter(tree) {
          const secondChild = tree.pages[0]!.ir.root.children[1];
          assert.equal(secondChild?.kind, "node");
          seenTagsByEngine.set(name, secondChild.node.tag);
          return [
            {
              path: join(dir, "out", `${name}.txt`),
              content: `${name}:${secondChild.node.tag}`,
            },
          ];
        },
      });

      const res = await buildProject(
        {
          appDir: "./app",
          target: [makeTarget("gpui", true), makeTarget("plain-canvas", false)],
        },
        dir,
      );

      assert.deepEqual(res.targets, ["gpui", "plain-canvas"]);
      assert.equal(seenTagsByEngine.get("gpui"), "QrCode");
      assert.equal(seenTagsByEngine.get("plain-canvas"), "Svg");

      const captured = (globalThis as Record<string, unknown>)
        .__drakiCapturedPluginOpts as Array<{
        engine?: string;
        capabilities?: Record<string, boolean | undefined>;
      }>;
      assert.equal(captured.length, 2);
      assert.equal(captured[0]?.engine, "gpui");
      assert.equal(captured[0]?.capabilities?.nativeQrCode, true);
      assert.equal(captured[0]?.capabilities?.nativeBlur, DEFAULT_ENGINE_CAPABILITIES.gpui?.nativeBlur);
      assert.equal(captured[1]?.engine, "plain-canvas");
      assert.equal(captured[1]?.capabilities?.nativeQrCode, false);

      // Also verify prepareCompilerPluginsForProject standalone with engine + capabilities
      const loaded = await prepareCompilerPluginsForProject(dir, {
        engine: "iced",
      });
      assert.equal(loaded.length, 1);
      assert.equal(loaded[0]?.name, "draki-test-multi");
      assert.equal(captured.length, 3);
      assert.equal(captured[2]?.engine, "iced");
      assert.equal(
        captured[2]?.capabilities?.nativeBlur,
        DEFAULT_ENGINE_CAPABILITIES.iced?.nativeBlur,
      );
      assert.equal(captured[2]?.capabilities?.nativeQrCode, true);
    } finally {
      unregisterCompilerPlugin("draki-test-multi");
      clearCompilerPluginCache();
      delete (globalThis as Record<string, unknown>).__drakiCapturedPluginOpts;
      await rm(dir, { recursive: true, force: true });
    }
  });
});
