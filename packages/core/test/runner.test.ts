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

describe("draki runner draki.json parsing & native engine codegen", () => {
  test("parses supported engines and rejects removed web engine", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-runner-cfg-"));
    try {
      const cfg1 = join(dir, "draki-iced.json");
      writeFileSync(cfg1, JSON.stringify({ engine: "iced" }));
      const parsed1 = await parseDrakiJson(cfg1);
      assert.equal(parsed1.engine, "iced");

      const cfg2 = join(dir, "draki-gpui.json");
      writeFileSync(cfg2, JSON.stringify({ engine: "gpui", defaultTheme: "light" }));
      const parsed2 = await parseDrakiJson(cfg2);
      assert.equal(parsed2.engine, "gpui");
      assert.equal(parsed2.defaultTheme, "light");

      const badWeb = join(dir, "draki-web.json");
      writeFileSync(badWeb, JSON.stringify({ engine: "web" }));
      await assert.rejects(
        () => parseDrakiJson(badWeb),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('must specify "engine" as "iced" or "gpui"'),
      );
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("runRunner build emits Rust router module via @draki/iced-core", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-runner-iced-build-"));
    const prevStylePlugin = getActiveStylePlugin();
    try {
      const coreIndexUrl = pathToFileURL(resolve(THIS_DIR, "../src/index.ts")).href;
      const coreJsxUrl = pathToFileURL(resolve(THIS_DIR, "../src/jsx-runtime.ts")).href;
      const icedCoreIndexUrl = pathToFileURL(resolve(THIS_DIR, "../../iced-core/src/index.ts")).href;

      mkdirSync(join(dir, "app"), { recursive: true });
      mkdirSync(join(dir, "node_modules/@draki/iced-core"), { recursive: true });
      writeFileSync(
        join(dir, "node_modules/@draki/iced-core/package.json"),
        JSON.stringify({ name: "@draki/iced-core", type: "module", main: "./index.mjs" }),
      );
      writeFileSync(
        join(dir, "node_modules/@draki/iced-core/index.mjs"),
        `export * from ${JSON.stringify(icedCoreIndexUrl)};\n`,
      );
      writeFileSync(
        join(dir, "app", "page.tsx"),
        [
          `import { Text } from ${JSON.stringify(coreIndexUrl)};`,
          `import { jsx } from ${JSON.stringify(coreJsxUrl)};`,
          "export default function Page() {",
          '  return jsx(Text, { children: "Native Root" });',
          "}",
        ].join("\n"),
      );
      writeFileSync(
        join(dir, "draki.json"),
        JSON.stringify(
          {
            engine: "iced",
            appDir: "./app",
            outDir: "./src/generated",
            format: false,
          },
          null,
          2,
        ),
      );

      await runRunner(["build", "--config", join(dir, "draki.json")]);
      const generated = readFileSync(join(dir, "src", "generated", "mod.rs"), "utf8");
      assert.ok(generated.includes("Native Root"));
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
