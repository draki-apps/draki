import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { describe, test } from "node:test";
import { clearCompilerPluginCache } from "../src/plugin_loader.ts";
import { parseDrakiJson, runRunner } from "../src/runner.ts";
import {
  clearStylePluginCache,
  getActiveStylePlugin,
  setActiveStylePlugin,
} from "../src/style/index.ts";
import { StaticEvalError } from "../src/types.ts";

const THIS_DIR = dirname(fileURLToPath(import.meta.url));

describe("draki runner draki.json parsing & bundle.wasm.mountId forwarding", () => {
  test("parses bundle.wasm.mountId into mountSelector, respects web.* precedence, and validates web config fields", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-runner-cfg-"));
    try {
      const cfg1 = join(dir, "draki-bundle.json");
      writeFileSync(
        cfg1,
        JSON.stringify({
          engine: "web",
          bundle: { wasm: { mountId: "app-root" } },
        }),
      );
      const parsed1 = await parseDrakiJson(cfg1);
      assert.equal(parsed1.engine, "web");
      assert.equal(parsed1.mountSelector, "#app-root");

      const cfg2 = join(dir, "draki-web-id.json");
      writeFileSync(
        cfg2,
        JSON.stringify({
          engine: "web",
          web: {
            mountId: "web-root",
            useHashRouting: true,
            syncBrowserHistory: false,
            syncSystemTheme: true,
          },
          bundle: { wasm: { mountId: "bundle-root" } },
        }),
      );
      const parsed2 = await parseDrakiJson(cfg2);
      assert.equal(parsed2.mountSelector, "#web-root");
      assert.equal(parsed2.web?.useHashRouting, true);
      assert.equal(parsed2.web?.syncBrowserHistory, false);
      assert.equal(parsed2.web?.syncSystemTheme, true);

      const cfg3 = join(dir, "draki-web-selector.json");
      writeFileSync(
        cfg3,
        JSON.stringify({
          engine: "web",
          web: { mountSelector: "  #explicit-root  ", mountId: "ignored-id" },
          bundle: { wasm: { mountId: "bundle-root" } },
        }),
      );
      const parsed3 = await parseDrakiJson(cfg3);
      assert.equal(parsed3.mountSelector, "#explicit-root");

      for (const badId of [
        "",
        "123-starts-with-digit",
        "bad} body{display:none",
        "bad'id",
        "has space",
      ]) {
        const badBundleCfg = join(dir, "draki-bad-bundle.json");
        writeFileSync(
          badBundleCfg,
          JSON.stringify({
            engine: "web",
            bundle: { wasm: { mountId: badId } },
          }),
        );
        await assert.rejects(
          () => parseDrakiJson(badBundleCfg),
          (err: unknown) =>
            err instanceof StaticEvalError && /bundle\.wasm\.mountId/.test(err.message),
        );

        const badWebCfg = join(dir, "draki-bad-web.json");
        writeFileSync(
          badWebCfg,
          JSON.stringify({
            engine: "web",
            web: { mountId: badId },
          }),
        );
        await assert.rejects(
          () => parseDrakiJson(badWebCfg),
          (err: unknown) => err instanceof StaticEvalError && /web\.mountId/.test(err.message),
        );
      }

      // Malformed `web` object & field types
      const invalidWebCases: Array<{ payload: Record<string, unknown>; expectedRe: RegExp }> = [
        { payload: { engine: "web", web: "invalid" }, expectedRe: /invalid "web"; expected object/i },
        { payload: { engine: "web", web: [] }, expectedRe: /invalid "web"; expected object/i },
        {
          payload: { engine: "web", web: { mountSelector: "   " } },
          expectedRe: /web\.mountSelector/i,
        },
        {
          payload: { engine: "web", web: { mountId: 123 } },
          expectedRe: /web\.mountId/i,
        },
        {
          payload: { engine: "web", web: { useHashRouting: "yes" } },
          expectedRe: /web\.useHashRouting/i,
        },
        {
          payload: { engine: "web", web: { syncBrowserHistory: 1 } },
          expectedRe: /web\.syncBrowserHistory/i,
        },
        {
          payload: { engine: "web", web: { syncSystemTheme: null } },
          expectedRe: /web\.syncSystemTheme/i,
        },
      ];
      for (const { payload, expectedRe } of invalidWebCases) {
        const badPath = join(dir, "draki-bad-web-shape.json");
        writeFileSync(badPath, JSON.stringify(payload));
        await assert.rejects(
          () => parseDrakiJson(badPath),
          (err: unknown) => err instanceof StaticEvalError && expectedRe.test(err.message),
        );
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("runRunner build forwards bundle.wasm.mountId and web.* options to @draki/web-core", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-runner-web-build-"));
    const prevStylePlugin = getActiveStylePlugin();
    try {
      const coreIndexUrl = pathToFileURL(resolve(THIS_DIR, "../src/index.ts")).href;
      const coreJsxUrl = pathToFileURL(resolve(THIS_DIR, "../src/jsx-runtime.ts")).href;
      const webCoreIndexUrl = pathToFileURL(resolve(THIS_DIR, "../../web-core/src/index.ts")).href;

      mkdirSync(join(dir, "app"), { recursive: true });
      mkdirSync(join(dir, "node_modules/@draki/web-core"), { recursive: true });
      writeFileSync(
        join(dir, "node_modules/@draki/web-core/package.json"),
        JSON.stringify({ name: "@draki/web-core", type: "module", main: "./index.mjs" }),
      );
      writeFileSync(
        join(dir, "node_modules/@draki/web-core/index.mjs"),
        `export * from ${JSON.stringify(webCoreIndexUrl)};\n`,
      );
      writeFileSync(
        join(dir, "app", "page.tsx"),
        [
          `import { Text } from ${JSON.stringify(coreIndexUrl)};`,
          `import { jsx } from ${JSON.stringify(coreJsxUrl)};`,
          "export default function Page() {",
          '  return jsx(Text, { children: "Mounted Custom Root" });',
          "}",
        ].join("\n"),
      );

      // 1. Forward bundle.wasm.mountId -> mount_selector
      writeFileSync(
        join(dir, "draki.json"),
        JSON.stringify(
          {
            engine: "web",
            appDir: "./app",
            outDir: "./src/generated",
            format: false,
            bundle: {
              wasm: {
                mountId: "custom-wasm-root",
              },
            },
          },
          null,
          2,
        ),
      );
      await runRunner(["build", "--config", join(dir, "draki.json")]);
      const generatedBundle = readFileSync(join(dir, "src", "generated", "mod.rs"), "utf8");
      assert.ok(
        generatedBundle.includes('mount_selector: "#custom-wasm-root".to_string()'),
        `Expected mount_selector "#custom-wasm-root" in generated mod.rs`,
      );

      // 2. Forward web.mountSelector, useHashRouting, syncBrowserHistory, syncSystemTheme
      writeFileSync(
        join(dir, "draki.json"),
        JSON.stringify(
          {
            engine: "web",
            appDir: "./app",
            outDir: "./src/generated",
            format: false,
            web: {
              mountSelector: "#explicit-web-root",
              useHashRouting: true,
              syncBrowserHistory: false,
              syncSystemTheme: false,
            },
            bundle: {
              wasm: {
                mountId: "ignored-bundle-root",
              },
            },
          },
          null,
          2,
        ),
      );
      await runRunner(["build", "--config", join(dir, "draki.json")]);
      const generatedWeb = readFileSync(join(dir, "src", "generated", "mod.rs"), "utf8");
      assert.ok(generatedWeb.includes('mount_selector: "#explicit-web-root".to_string()'));
      assert.ok(generatedWeb.includes("use_hash_routing: true"));
      assert.ok(generatedWeb.includes("sync_browser_history: false"));
      assert.ok(generatedWeb.includes("sync_system_theme: false"));
    } finally {
      setActiveStylePlugin(prevStylePlugin);
      clearStylePluginCache();
      clearCompilerPluginCache();
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("rejects unknown runner flags instead of ignoring them", async () => {
    await assert.rejects(
      () => runRunner(["build", "--not-a-flag"]),
      (err: unknown) => err instanceof StaticEvalError && /Unknown runner flag/.test(err.message),
    );
    await assert.rejects(
      () => runRunner(["eval", "--entry"]),
      (err: unknown) => err instanceof StaticEvalError && /requires a value/.test(err.message),
    );
  });
});
