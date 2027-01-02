import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import {
  Row,
  Svg,
  buildProject,
  clearRegisteredAssets,
  defineConfig,
  runWithEvalContext,
  validateAndLowerNode,
  type AppIrTree,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { generateAppRouterRs, iced } from "../src/index.ts";

function makeMinimalIcedTree(renderRoot: () => unknown): AppIrTree {
  const raw = runWithEvalContext({ pathname: "/", engine: "iced" }, () => renderRoot());
  const root = validateAndLowerNode(raw);
  return {
    appDir: "/virtual/app",
    layouts: [],
    pages: [
      {
        segments: [],
        tsxPath: "/virtual/app/page.tsx",
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: [],
        ir: {
          version: 1,
          kind: "page",
          source: "app/page.tsx",
          root,
        },
      },
    ],
    parallelSlots: [],
  };
}

describe("Iced updater-plus friendly SVG pooling & bundle.inlineAssetMaxBytes", () => {
  test("adding or reordering <Svg> icons keeps existing SVG_ICON_<SHA256_8> LazyLock statics invariant and sorted", () => {
    const iconA = '<svg viewBox="0 0 16 16"><circle cx="5" cy="5" r="4"/></svg>';
    const iconB = '<svg viewBox="0 0 16 16"><rect x="2" y="2" width="12" height="12"/></svg>';
    const iconC = '<svg viewBox="0 0 16 16"><path d="M1 8h14"/></svg>';

    const identA = `SVG_ICON_${createHash("sha256").update(iconA, "utf8").digest("hex").slice(0, 8).toUpperCase()}`;
    const identB = `SVG_ICON_${createHash("sha256").update(iconB, "utf8").digest("hex").slice(0, 8).toUpperCase()}`;
    const identC = `SVG_ICON_${createHash("sha256").update(iconC, "utf8").digest("hex").slice(0, 8).toUpperCase()}`;

    const codeV1 = generateAppRouterRs(
      makeMinimalIcedTree(() =>
        jsxs(Row, {
          children: [jsx(Svg, { content: iconA }), jsx(Svg, { content: iconB })],
        }),
      ),
      "/virtual/out",
    );

    const codeV2 = generateAppRouterRs(
      makeMinimalIcedTree(() =>
        jsxs(Row, {
          children: [
            jsx(Svg, { content: iconC }),
            jsx(Svg, { content: iconB }),
            jsx(Svg, { content: iconA }),
          ],
        }),
      ),
      "/virtual/out",
    );

    const extractDecls = (rs: string): string[] =>
      [
        ...rs.matchAll(
          /static (SVG_ICON_[0-9A-F]{8}): std::sync::LazyLock<iced::widget::svg::Handle>/g,
        ),
      ].map((m) => m[1]!);

    assert.deepEqual(extractDecls(codeV1), [identA, identB].sort());
    assert.deepEqual(extractDecls(codeV2), [identA, identB, identC].sort());
    assert.ok(codeV1.includes(`iced::widget::svg(${identA}.clone())`));
    assert.ok(codeV2.includes(`iced::widget::svg(${identA}.clone())`));
  });

  test("draki.json bundle.inlineAssetMaxBytes externalizes oversized Iced assets while WASM targets stay 100% inlined", async () => {
    const tmp = mkdtempSync(join(tmpdir(), "draki-iced-ext-assets-"));
    try {
      const assetsDir = join(tmp, "assets");
      const appDir = join(tmp, "app");
      mkdirSync(assetsDir, { recursive: true });
      mkdirSync(appDir, { recursive: true });

      const smallPng = Buffer.alloc(16384, 0x44);
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(smallPng, 0);
      const largePng = Buffer.alloc(16385, 0x55);
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(largePng, 0);
      const largeTtf = Buffer.alloc(20480, 0x66);
      Buffer.from([0x00, 0x01, 0x00, 0x00]).copy(largeTtf, 0);

      writeFileSync(join(assetsDir, "mini.png"), smallPng);
      writeFileSync(join(assetsDir, "splash.png"), largePng);
      writeFileSync(join(assetsDir, "display.ttf"), largeTtf);

      writeFileSync(
        join(appDir, "page.tsx"),
        [
          'import { Column, Image, Text, localFont, localImage } from "@draki/core";',
          'const miniImg = localImage("../assets/mini.png");',
          'const splashImg = localImage("../assets/splash.png");',
          'const displayFont = localFont({ family: "Display Sans", files: "../assets/display.ttf" });',
          "export default function Page() {",
          "  return (",
          "    <Column>",
          "      <Image src={miniImg} />",
          "      <Image src={splashImg} />",
          '      <Text style={{ fontFamily: "Display Sans" }}>Title</Text>',
          "    </Column>",
          "  );",
          "}",
        ].join("\n"),
      );

      // 1. Desktop draki.json threshold = 16384 externalizes splash.png & display.ttf.
      writeFileSync(
        join(tmp, "draki.json"),
        JSON.stringify({
          engine: "iced",
          bundle: { inlineAssetMaxBytes: 16384 },
        }),
      );
      await buildProject(
        defineConfig({
          appDir: "./app",
          target: iced({ outDir: "./src/gen-desktop", format: false }),
        }),
        tmp,
      );
      const desktopRs = readFileSync(join(tmp, "src/gen-desktop/mod.rs"), "utf8");
      const miniMatch = /include_bytes!\("(images\/mini-[0-9a-f]{8}\.png)"\)/.exec(desktopRs);
      const splashMatch =
        /draki_runtime::resource_path\("(draki-assets\/images\/splash-[0-9a-f]{8}\.png)"\)/.exec(
          desktopRs,
        );
      assert.ok(miniMatch, "at-threshold 16384 B image must stay inlined");
      assert.ok(splashMatch, "over-threshold 16385 B image must externalize");
      assert.match(
        desktopRs,
        /draki_runtime::resource_path\("draki-assets\/fonts\/display\.ttf"\)/,
      );
      assert.deepEqual(readFileSync(join(tmp, "src/gen-desktop", miniMatch[1]!)), smallPng);
      assert.deepEqual(readFileSync(join(tmp, "src/gen-desktop", splashMatch[1]!)), largePng);
      assert.deepEqual(
        readFileSync(join(tmp, "src/gen-desktop/draki-assets/fonts/display.ttf")),
        largeTtf,
      );
      assert.equal(readdirSync(join(tmp, "src/gen-desktop/images")).length, 1);
      assert.equal(readdirSync(join(tmp, "src/gen-desktop/draki-assets/images")).length, 1);
      assert.ok(!existsSync(join(tmp, "src/gen-desktop/fonts/display.ttf")));

      // 2. WASM-only bundle.targets = ["wasm"] keeps 100% inline behavior, retains top-level
      //    `localFont` across consecutive builds, and prunes stale `draki-assets/` when re-emitting!
      writeFileSync(
        join(tmp, "draki.json"),
        JSON.stringify({
          engine: "iced",
          bundle: { targets: ["wasm"], inlineAssetMaxBytes: 16384 },
        }),
      );
      await buildProject(
        defineConfig({
          appDir: "./app",
          target: iced({ outDir: "./src/gen-desktop", format: false }),
        }),
        tmp,
      );
      const wasmRs = readFileSync(join(tmp, "src/gen-desktop/mod.rs"), "utf8");
      assert.ok(!wasmRs.includes("draki_runtime::resource_path"));
      assert.match(wasmRs, /include_bytes!\("fonts\/display\.ttf"\)/);
      assert.deepEqual(readFileSync(join(tmp, "src/gen-desktop/fonts/display.ttf")), largeTtf);
      assert.ok(
        !existsSync(join(tmp, "src/gen-desktop/draki-assets")),
        "stale draki-assets/ directory must be pruned when assets transition back to inline",
      );
    } finally {
      clearRegisteredAssets();
      rmSync(tmp, { recursive: true, force: true });
    }
  });
});
