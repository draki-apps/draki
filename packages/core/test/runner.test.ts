import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { PassThrough } from "node:stream";
import { describe, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { clearCompilerPluginCache } from "../src/plugin_loader.ts";
import {
  parseDrakiJson,
  runRunner,
  runRunnerDaemon,
  type RunnerDaemonResponse,
} from "../src/runner.ts";
import {
  clearStylePluginCache,
  getActiveStylePlugin,
  setActiveStylePlugin,
} from "../src/style/index.ts";
import { StaticEvalError } from "../src/types.ts";

const THIS_DIR = dirname(fileURLToPath(import.meta.url));
const RUNNER_ENTRY = resolve(THIS_DIR, "../src/runner.ts");
const REPO_ROOT = resolve(THIS_DIR, "../../..");

function resolveLocalTsxLoaderArgs(): string[] {
  const tsxLoader = resolve(REPO_ROOT, "node_modules/tsx/dist/loader.mjs");
  if (existsSync(tsxLoader)) {
    return ["--import", pathToFileURL(tsxLoader).href];
  }
  return ["--experimental-strip-types"];
}

function scaffoldTempIcedProject(dir: string, initialText: string): void {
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
  void coreJsxUrl;
  writeFileSync(
    join(dir, "app", "page.tsx"),
    [
      `import { Text } from ${JSON.stringify(coreIndexUrl)};`,
      "export default function Page() {",
      `  return <Text>${initialText}</Text>;`,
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
}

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
      scaffoldTempIcedProject(dir, "Native Root");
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

  test("parses boolean and object-form devtools config in draki.json and rejects invalid types", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-runner-devtools-cfg-"));
    try {
      const boolTrue = join(dir, "bool-true.json");
      writeFileSync(boolTrue, JSON.stringify({ engine: "gpui", devtools: true }));
      const parsedTrue = await parseDrakiJson(boolTrue);
      assert.equal(parsedTrue.devtools, true);

      const boolFalse = join(dir, "bool-false.json");
      writeFileSync(boolFalse, JSON.stringify({ engine: "iced", devtools: false }));
      const parsedFalse = await parseDrakiJson(boolFalse);
      assert.equal(parsedFalse.devtools, false);

      const objFull = join(dir, "obj-full.json");
      writeFileSync(
        objFull,
        JSON.stringify({
          engine: "gpui",
          devtools: { enabled: true, codemap: true, stripAbsPaths: true },
        }),
      );
      const parsedObjFull = await parseDrakiJson(objFull);
      assert.equal(parsedObjFull.devtools, true);
      assert.deepEqual(parsedObjFull.devtoolsOptions, {
        enabled: true,
        codemap: true,
        stripAbsPaths: true,
      });

      const objDefaultEnabled = join(dir, "obj-defaults.json");
      writeFileSync(
        objDefaultEnabled,
        JSON.stringify({ engine: "iced", devtools: { stripAbsPaths: false } }),
      );
      const parsedDefaults = await parseDrakiJson(objDefaultEnabled);
      assert.equal(parsedDefaults.devtools, true);
      assert.deepEqual(parsedDefaults.devtoolsOptions, {
        enabled: true,
        codemap: true,
        stripAbsPaths: false,
      });

      const objDisabled = join(dir, "obj-disabled.json");
      writeFileSync(
        objDisabled,
        JSON.stringify({ engine: "iced", devtools: { enabled: false } }),
      );
      const parsedDisabled = await parseDrakiJson(objDisabled);
      assert.equal(parsedDisabled.devtools, false);
      assert.deepEqual(parsedDisabled.devtoolsOptions, {
        enabled: false,
        codemap: false,
        stripAbsPaths: true,
      });

      for (const badVal of ["true", 1, null, []]) {
        const badPath = join(dir, "bad-top.json");
        writeFileSync(badPath, JSON.stringify({ engine: "iced", devtools: badVal }));
        await assert.rejects(
          () => parseDrakiJson(badPath),
          (err: unknown) =>
            err instanceof StaticEvalError &&
            err.message.includes('invalid "devtools"; expected boolean or object'),
        );
      }

      for (const [key, badVal] of [
        ["enabled", "yes"],
        ["codemap", 1],
        ["stripAbsPaths", null],
      ] as const) {
        const badSub = join(dir, `bad-${key}.json`);
        writeFileSync(
          badSub,
          JSON.stringify({ engine: "gpui", devtools: { [key]: badVal } }),
        );
        await assert.rejects(
          () => parseDrakiJson(badPathSafe(dir, key)),
          (err: unknown) =>
            err instanceof StaticEvalError &&
            err.message.includes(`invalid "devtools.${key}"; expected boolean`),
        );
      }
    } finally {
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

  test("runRunnerDaemon handles multi-request NDJSON rebuilds, error recovery, codemapOut, release mode, and clean EOF exit", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-runner-daemon-session-"));
    const prevStylePlugin = getActiveStylePlugin();
    const prevReleaseEnv = process.env.DRAKI_RELEASE;
    const prevIncludeAbsEnv = process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
    process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS = "1";
    try {
      scaffoldTempIcedProject(dir, "Warm Pass 1");
      const coreIndexUrl = pathToFileURL(resolve(THIS_DIR, "../src/index.ts")).href;
      const coreJsxUrl = pathToFileURL(resolve(THIS_DIR, "../src/jsx-runtime.ts")).href;

      const input = new PassThrough();
      const output = new PassThrough();
      const errorOutput = new PassThrough();

      let stderrText = "";
      errorOutput.setEncoding("utf8");
      errorOutput.on("data", (chunk: string) => {
        stderrText += chunk;
      });

      const responseQueue: RunnerDaemonResponse[] = [];
      let pendingWaiter: ((resp: RunnerDaemonResponse) => void) | null = null;
      let stdoutRemainder = "";
      output.setEncoding("utf8");
      output.on("data", (chunk: string) => {
        stdoutRemainder += chunk;
        let newlineIdx = stdoutRemainder.indexOf("\n");
        while (newlineIdx !== -1) {
          const line = stdoutRemainder.slice(0, newlineIdx);
          stdoutRemainder = stdoutRemainder.slice(newlineIdx + 1);
          const parsed = JSON.parse(line) as RunnerDaemonResponse;
          if (pendingWaiter) {
            const waiter = pendingWaiter;
            pendingWaiter = null;
            waiter(parsed);
          } else {
            responseQueue.push(parsed);
          }
          newlineIdx = stdoutRemainder.indexOf("\n");
        }
      });

      const nextResponse = (): Promise<RunnerDaemonResponse> => {
        if (responseQueue.length > 0) {
          return Promise.resolve(responseQueue.shift()!);
        }
        return new Promise<RunnerDaemonResponse>((res) => {
          pendingWaiter = res;
        });
      };

      const daemonPromise = runRunnerDaemon({ input, output, errorOutput });

      // 1. Initial build with `rootDir`, `devtools: true`, and custom `codemapOut`.
      input.write(
        `${JSON.stringify({
          id: 1,
          rootDir: dir,
          devtools: true,
          codemapOut: "./symbols/custom.draki-codemap.json",
        })}\n`,
      );
      const res1 = await nextResponse();
      assert.equal(res1.ok, true);
      if (res1.ok) {
        assert.equal(res1.id, 1);
        assert.deepEqual(res1.targets, ["iced"]);
        assert.ok(res1.files.some((f) => f.replace(/\\/g, "/") === "src/generated/mod.rs"));
        assert.ok(
          res1.files.some(
            (f) => f.replace(/\\/g, "/") === "symbols/custom.draki-codemap.json",
          ),
        );
      }
      const gen1 = readFileSync(join(dir, "src/generated/mod.rs"), "utf8");
      assert.ok(gen1.includes("Warm Pass 1"));
      const codemap1 = readFileSync(join(dir, "symbols/custom.draki-codemap.json"), "utf8");
      assert.ok(codemap1.includes("absFile"), "dev build should retain absFile in CodeMap");
      assert.ok(
        stderrText.includes("[draki:iced] generated"),
        "diagnostic generated logs must go to stderr stream, never stdout",
      );

      // 2. Malformed JSON line + invalid field type recover without crashing the daemon.
      input.write("   \n{bad-json\n");
      const badJsonRes = await nextResponse();
      assert.equal(badJsonRes.ok, false);
      if (!badJsonRes.ok) {
        assert.match(badJsonRes.error, /Invalid NDJSON build request/);
      }

      input.write(`${JSON.stringify({ id: 99, rootDir: dir, devtools: "yes" })}\n`);
      const badTypeRes = await nextResponse();
      assert.equal(badTypeRes.ok, false);
      if (!badTypeRes.ok) {
        assert.equal(badTypeRes.id, 99);
        assert.match(badTypeRes.error, /field "devtools" must be a boolean/);
      }

      // 3. Compile-time TSX error (`StaticEvalError`) returns `{ ok: false }` while keeping daemon alive.
      writeFileSync(
        join(dir, "app/page.tsx"),
        "export default function BrokenPage() { return 42; }\n",
      );
      input.write(`${JSON.stringify({ id: 2, rootDir: dir })}\n`);
      const res2 = await nextResponse();
      assert.equal(res2.ok, false);
      if (!res2.ok) {
        assert.equal(res2.id, 2);
        assert.equal(res2.kind, "StaticEvalError");
        assert.match(res2.error, /StaticEvalError/);
      }

      // 4. Subsequent fixed TSX rebuild succeeds on the same warm daemon and honors per-request `release: true`.
      void coreJsxUrl;
      writeFileSync(
        join(dir, "app/page.tsx"),
        [
          `import { Text } from ${JSON.stringify(coreIndexUrl)};`,
          "export default function Page() {",
          "  return <Text>Warm Pass 3 Recovered</Text>;",
          "}",
        ].join("\n"),
      );
      input.write(
        `${JSON.stringify({
          id: "req-3",
          rootDir: dir,
          devtools: true,
          release: true,
          codemapOut: "./symbols/release.draki-codemap.json",
        })}\n`,
      );
      const res3 = await nextResponse();
      assert.equal(res3.ok, true);
      if (res3.ok) {
        assert.equal(res3.id, "req-3");
      }
      const gen3 = readFileSync(join(dir, "src/generated/mod.rs"), "utf8");
      assert.ok(gen3.includes("Warm Pass 3 Recovered"));
      const releaseCodemap = readFileSync(join(dir, "symbols/release.draki-codemap.json"), "utf8");
      assert.ok(
        !releaseCodemap.includes("absFile"),
        "release: true request must strip absFile via scoped DRAKI_RELEASE=1",
      );
      assert.equal(
        process.env.DRAKI_RELEASE,
        prevReleaseEnv,
        "scoped DRAKI_RELEASE must restore ambient process.env.DRAKI_RELEASE",
      );

      // 5. EOF on stdin exits daemon loop cleanly with zero leftover bytes on stdout.
      input.end();
      await daemonPromise;
      assert.equal(stdoutRemainder, "");
    } finally {
      if (prevIncludeAbsEnv === undefined) {
        delete process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
      } else {
        process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS = prevIncludeAbsEnv;
      }
      if (prevReleaseEnv === undefined) {
        delete process.env.DRAKI_RELEASE;
      } else {
        process.env.DRAKI_RELEASE = prevReleaseEnv;
      }
      setActiveStylePlugin(prevStylePlugin);
      clearStylePluginCache();
      clearCompilerPluginCache();
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("spawned runner child in --daemon and DRAKI_RUNNER_DAEMON=1 modes keeps stdout pure NDJSON and exits 0 on stdin EOF", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-runner-daemon-child-"));
    try {
      scaffoldTempIcedProject(dir, "Subprocess Build 1");
      const coreIndexUrl = pathToFileURL(resolve(THIS_DIR, "../src/index.ts")).href;
      const coreJsxUrl = pathToFileURL(resolve(THIS_DIR, "../src/jsx-runtime.ts")).href;

      // Component intentionally calls `console.log`, `console.dir`, AND raw `process.stdout.write`
      // (without trailing newline!) during render to prove stdout stays 100% pure NDJSON!
      writeFileSync(
        join(dir, "app/page.tsx"),
        [
          `import { Text } from ${JSON.stringify(coreIndexUrl)};`,
          `import { jsx } from ${JSON.stringify(coreJsxUrl)};`,
          "export default function Page() {",
          '  console.log("USER_COMPONENT_CONSOLE_LOG_NOISE");',
          '  console.dir({ leakProbe: "CONSOLE_DIR_NOISE" });',
          '  process.stdout.write("RAW_STDOUT_PARTIAL_BYTES");',
          '  return jsx(Text, { children: "Pure NDJSON Output" });',
          "}",
        ].join("\n"),
      );

      for (const mode of ["flag", "env"] as const) {
        const loaderArgs = resolveLocalTsxLoaderArgs();
        const args =
          mode === "flag"
            ? [...loaderArgs, RUNNER_ENTRY, "--daemon"]
            : [...loaderArgs, RUNNER_ENTRY];
        const env =
          mode === "env"
            ? { ...process.env, DRAKI_RUNNER_DAEMON: "1" }
            : { ...process.env };

        const child = spawn(process.execPath, args, {
          cwd: dir,
          env,
          stdio: ["pipe", "pipe", "pipe"],
        });

        let stdoutText = "";
        let stderrText = "";
        child.stdout.setEncoding("utf8");
        child.stderr.setEncoding("utf8");
        child.stdout.on("data", (chunk: string) => {
          stdoutText += chunk;
        });
        child.stderr.on("data", (chunk: string) => {
          stderrText += chunk;
        });

        let exitCode: number | null = null;
        try {
          child.stdin.write(`${JSON.stringify({ id: 10, rootDir: dir })}\n`);
          child.stdin.write(`${JSON.stringify({ id: 11, config: join(dir, "missing.json") })}\n`);
          child.stdin.end();

          exitCode = await new Promise<number | null>((res, rej) => {
            const timer = setTimeout(() => {
              child.kill("SIGKILL");
              rej(new Error(`daemon subprocess (${mode}) hung after stdin EOF`));
            }, 15_000);
            child.once("error", (err) => {
              clearTimeout(timer);
              rej(err);
            });
            child.once("close", (code) => {
              clearTimeout(timer);
              res(code);
            });
          });
        } finally {
          if (child.exitCode === null && child.signalCode === null) {
            child.kill("SIGKILL");
          }
        }

        assert.equal(
          exitCode,
          0,
          `daemon subprocess (${mode}) exited with ${exitCode}; stderr:\n${stderrText}`,
        );

        const lines = stdoutText
          .split("\n")
          .map((l) => l.trim())
          .filter(Boolean);
        assert.equal(
          lines.length,
          2,
          `expected exactly 2 pure NDJSON lines on stdout (${mode}), got:\n${stdoutText}`,
        );
        const first = JSON.parse(lines[0]!) as RunnerDaemonResponse;
        const second = JSON.parse(lines[1]!) as RunnerDaemonResponse;
        assert.equal(first.ok, true);
        if (first.ok) assert.equal(first.id, 10);
        assert.equal(second.ok, false);
        if (!second.ok) assert.equal(second.id, 11);

        assert.ok(
          stderrText.includes("USER_COMPONENT_CONSOLE_LOG_NOISE") &&
            stderrText.includes("CONSOLE_DIR_NOISE") &&
            stderrText.includes("RAW_STDOUT_PARTIAL_BYTES"),
          "console.log, console.dir, and raw process.stdout.write must all route to stderr",
        );
        assert.ok(
          !stdoutText.includes("USER_COMPONENT_CONSOLE_LOG_NOISE") &&
            !stdoutText.includes("CONSOLE_DIR_NOISE") &&
            !stdoutText.includes("RAW_STDOUT_PARTIAL_BYTES"),
          "no console or raw process.stdout.write bytes may ever leak onto NDJSON stdout",
        );
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("runRunnerDaemon preserves top-level localFont, localLottie, and localImage across warm rebuilds, isolates ambient DRAKI_RELEASE, and honors custom --config inlineAssetMaxBytes", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-runner-daemon-assets-"));
    const prevStylePlugin = getActiveStylePlugin();
    const prevReleaseEnv = process.env.DRAKI_RELEASE;
    const prevIncludeAbsEnv = process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
    process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS = "1";
    // Simulate ambient DRAKI_RELEASE=1 in caller shell; non-release daemon requests must NOT inherit it!
    process.env.DRAKI_RELEASE = "1";
    try {
      scaffoldTempIcedProject(dir, "Asset Pass 1");
      const coreIndexUrl = pathToFileURL(resolve(THIS_DIR, "../src/index.ts")).href;
      mkdirSync(join(dir, "assets"), { recursive: true });

      const pngV1 = Buffer.alloc(4096, 0x21);
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(pngV1, 0);
      const pngV2 = Buffer.alloc(4096, 0x42);
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(pngV2, 0);
      const fontTtf = Buffer.alloc(3072, 0x33);
      Buffer.from([0x00, 0x01, 0x00, 0x00]).copy(fontTtf, 0);
      const lottieJson = {
        v: "5.7.4",
        fr: 30,
        ip: 0,
        op: 15,
        w: 64,
        h: 64,
        layers: [
          {
            ty: 1,
            ip: 0,
            op: 15,
            sw: 32,
            sh: 32,
            sc: "#ff5500",
            ks: {},
          },
        ],
      };

      writeFileSync(join(dir, "assets/hero.png"), pngV1);
      writeFileSync(join(dir, "assets/brand.ttf"), fontTtf);
      writeFileSync(join(dir, "assets/spin.json"), JSON.stringify(lottieJson));

      // Remove default draki.json and use a custom-named `draki.custom.json` with inlineAssetMaxBytes = 2048.
      rmSync(join(dir, "draki.json"), { force: true });
      const customCfg = join(dir, "draki.custom.json");
      writeFileSync(
        customCfg,
        JSON.stringify(
          {
            engine: "iced",
            appDir: "./app",
            outDir: "./src/generated",
            format: false,
            bundle: { inlineAssetMaxBytes: 2048 },
          },
          null,
          2,
        ),
      );

      // Declare localFont, localLottie, and localImage at TOP LEVEL of `app/page.tsx`!
      writeFileSync(
        join(dir, "app/page.tsx"),
        [
          `import { Column, Image, Lottie, Text, localFont, localImage, localLottie } from ${JSON.stringify(coreIndexUrl)};`,
          'const hero = localImage("../assets/hero.png");',
          'const brandFont = localFont({ family: "Daemon Brand", files: "../assets/brand.ttf" });',
          'const spinner = localLottie("../assets/spin.json");',
          "export default function Page() {",
          "  return (",
          "    <Column>",
          "      <Image src={hero} />",
          "      <Lottie src={spinner} />",
          '      <Text style={{ fontFamily: brandFont.family }}>Warm Assets</Text>',
          "    </Column>",
          "  );",
          "}",
        ].join("\n"),
      );

      const input = new PassThrough();
      const output = new PassThrough();
      const errorOutput = new PassThrough();
      const responses: RunnerDaemonResponse[] = [];
      let waiter: ((r: RunnerDaemonResponse) => void) | null = null;
      let rem = "";
      output.setEncoding("utf8");
      output.on("data", (chunk: string) => {
        rem += chunk;
        let idx = rem.indexOf("\n");
        while (idx !== -1) {
          const parsed = JSON.parse(rem.slice(0, idx)) as RunnerDaemonResponse;
          rem = rem.slice(idx + 1);
          if (waiter) {
            const w = waiter;
            waiter = null;
            w(parsed);
          } else {
            responses.push(parsed);
          }
          idx = rem.indexOf("\n");
        }
      });
      const next = (): Promise<RunnerDaemonResponse> =>
        responses.length > 0
          ? Promise.resolve(responses.shift()!)
          : new Promise((res) => {
              waiter = res;
            });

      const loop = runRunnerDaemon({ input, output, errorOutput });

      // Build #1: custom config externalizes > 2048 B assets AND retains absFile despite ambient DRAKI_RELEASE=1.
      input.write(
        `${JSON.stringify({
          id: 1,
          rootDir: dir,
          config: "draki.custom.json",
          devtools: true,
        })}\n`,
      );
      const r1 = await next();
      assert.equal(r1.ok, true, r1.ok ? "" : r1.error);
      const rs1 = readFileSync(join(dir, "src/generated/mod.rs"), "utf8");
      const heroMatch1 =
        /draki_runtime::resource_path\("(draki-assets\/images\/hero-[0-9a-f]{8}\.png)"\)/.exec(
          rs1,
        );
      assert.ok(heroMatch1, "custom --config inlineAssetMaxBytes must externalize hero.png");
      assert.match(rs1, /draki_runtime::resource_path\("draki-assets\/fonts\/brand\.ttf"\)/);
      assert.match(rs1, /LOTTIE_ASSET_0/);
      if (!r1.ok) throw new Error(r1.error);
      const codemapRel = r1.files.find((f) => f.endsWith(".draki-codemap.json"));
      assert.ok(codemapRel, `expected devtools codemap in r1.files, got: ${r1.files.join(", ")}`);
      const codemapDev = readFileSync(join(dir, codemapRel), "utf8");
      assert.ok(
        codemapDev.includes("absFile"),
        "ambient DRAKI_RELEASE=1 must not leak into daemon dev requests omitting release",
      );

      // Build #2: overwrite `assets/hero.png` on disk WITHOUT editing `app/page.tsx`!
      // Top-level localFont, localLottie, and updated localImage must all re-register cleanly,
      // and stale hero-<oldhash>.png in draki-assets/images/ must be pruned!
      writeFileSync(join(dir, "assets/hero.png"), pngV2);
      input.write(
        `${JSON.stringify({
          id: 2,
          rootDir: dir,
          config: "draki.custom.json",
          devtools: true,
        })}\n`,
      );
      const r2 = await next();
      assert.equal(r2.ok, true, r2.ok ? "" : r2.error);
      const rs2 = readFileSync(join(dir, "src/generated/mod.rs"), "utf8");
      const heroMatch2 =
        /draki_runtime::resource_path\("(draki-assets\/images\/hero-[0-9a-f]{8}\.png)"\)/.exec(
          rs2,
        );
      assert.ok(heroMatch2);
      assert.notEqual(
        heroMatch2[1],
        heroMatch1[1],
        "on-disk asset replacement must update content-hashed filename without editing page.tsx",
      );
      assert.ok(
        !existsSync(join(dir, "src/generated", heroMatch1[1]!)),
        "superseded externalized asset must be pruned from draki-assets/",
      );
      assert.deepEqual(readFileSync(join(dir, "src/generated", heroMatch2[1]!)), pngV2);
      assert.match(
        rs2,
        /draki_runtime::resource_path\("draki-assets\/fonts\/brand\.ttf"\)/,
        "top-level localFont must survive consecutive warm daemon rebuilds",
      );
      assert.match(rs2, /LOTTIE_ASSET_0/, "top-level localLottie must survive warm rebuilds");

      input.end();
      await loop;
      assert.equal(process.env.DRAKI_RELEASE, "1", "ambient DRAKI_RELEASE must be restored");
    } finally {
      if (prevIncludeAbsEnv === undefined) {
        delete process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
      } else {
        process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS = prevIncludeAbsEnv;
      }
      if (prevReleaseEnv === undefined) {
        delete process.env.DRAKI_RELEASE;
      } else {
        process.env.DRAKI_RELEASE = prevReleaseEnv;
      }
      setActiveStylePlugin(prevStylePlugin);
      clearStylePluginCache();
      clearCompilerPluginCache();
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

function badPathSafe(dir: string, key: string): string {
  return join(dir, `bad-${key}.json`);
}
