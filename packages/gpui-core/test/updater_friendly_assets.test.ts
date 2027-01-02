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
  Column,
  Image,
  Row,
  Svg,
  Text,
  buildProject,
  clearRegisteredAssets,
  defineConfig,
  localFont,
  localImage,
  runWithEvalContext,
  validateAndLowerNode,
  type AppIrTree,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { generateGpuiAppRs, gpui } from "../src/index.ts";

function makeMinimalAppTree(renderRoot: () => unknown): AppIrTree {
  const raw = runWithEvalContext({ pathname: "/", engine: "gpui" }, () => renderRoot());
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

describe("GPUI updater-plus friendly SVG pooling & bundle.inlineAssetMaxBytes", () => {
  test("adding or reordering <Svg> icons keeps existing SVG_ICON_<SHA256_8> symbols and cache keys invariant", () => {
    const iconSearch = '<svg viewBox="0 0 16 16"><circle cx="7" cy="7" r="5"/></svg>';
    const iconGear = '<svg viewBox="0 0 16 16"><rect x="3" y="3" width="10" height="10"/></svg>';
    const iconPlus = '<svg viewBox="0 0 16 16"><path d="M8 2v12M2 8h12"/></svg>';

    const searchHex = createHash("sha256").update(iconSearch, "utf8").digest("hex").slice(0, 8);
    const gearHex = createHash("sha256").update(iconGear, "utf8").digest("hex").slice(0, 8);
    const plusHex = createHash("sha256").update(iconPlus, "utf8").digest("hex").slice(0, 8);

    const codeV1 = generateGpuiAppRs(
      makeMinimalAppTree(() =>
        jsxs(Row, {
          children: [
            jsx(Svg, { content: iconSearch }),
            jsx(Svg, { content: iconGear }),
          ],
        }),
      ),
      "/virtual/out",
    );

    const codeV2 = generateGpuiAppRs(
      makeMinimalAppTree(() =>
        jsxs(Row, {
          children: [
            jsx(Svg, { content: iconPlus }),
            jsx(Svg, { content: iconGear }),
            jsx(Svg, { content: iconSearch }),
          ],
        }),
      ),
      "/virtual/out",
    );

    const extractDecls = (rs: string): string[] =>
      [...rs.matchAll(/const (SVG_ICON_[0-9A-F]{8}): &\[u8\] = /g)].map((m) => m[1]!);

    const v1Decls = extractDecls(codeV1);
    const v2Decls = extractDecls(codeV2);
    assert.deepEqual(
      v1Decls,
      [`SVG_ICON_${searchHex.toUpperCase()}`, `SVG_ICON_${gearHex.toUpperCase()}`].sort(),
    );
    assert.deepEqual(
      v2Decls,
      [
        `SVG_ICON_${searchHex.toUpperCase()}`,
        `SVG_ICON_${gearHex.toUpperCase()}`,
        `SVG_ICON_${plusHex.toUpperCase()}`,
      ].sort(),
    );

    // Existing static_svg cache keys and constant identifiers are 100% unchanged in v2!
    assert.ok(
      codeV1.includes(`("__draki_svg_${searchHex}"), SVG_ICON_${searchHex.toUpperCase()}`),
    );
    assert.ok(
      codeV2.includes(`("__draki_svg_${searchHex}"), SVG_ICON_${searchHex.toUpperCase()}`),
    );
    assert.ok(codeV1.includes(`("__draki_svg_${gearHex}"), SVG_ICON_${gearHex.toUpperCase()}`));
    assert.ok(codeV2.includes(`("__draki_svg_${gearHex}"), SVG_ICON_${gearHex.toUpperCase()}`));
  });

  test("draki.json bundle.inlineAssetMaxBytes externalizes assets > threshold via draki_runtime::resource_path while preserving small assets & defaults", async () => {
    const tmp = mkdtempSync(join(tmpdir(), "draki-gpui-ext-assets-"));
    try {
      const assetsDir = join(tmp, "assets");
      const appDir = join(tmp, "app");
      mkdirSync(assetsDir, { recursive: true });
      mkdirSync(appDir, { recursive: true });

      // Exact boundary: 16384 B (<= 16384) stays inlined vs 16385 B (> 16384) externalizes
      const smallPng = Buffer.alloc(16384, 0x11);
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(smallPng, 0);
      const largePng = Buffer.alloc(16385, 0x22);
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(largePng, 0);

      // 24 KiB TTF font (> 16384)
      const largeTtf = Buffer.alloc(24576, 0x33);
      Buffer.from([0x00, 0x01, 0x00, 0x00]).copy(largeTtf, 0);

      writeFileSync(join(assetsDir, "small.png"), smallPng);
      writeFileSync(join(assetsDir, "hero.png"), largePng);
      writeFileSync(join(assetsDir, "brand.ttf"), largeTtf);

      writeFileSync(
        join(appDir, "page.tsx"),
        [
          'import { Column, Image, Text, localFont, localImage } from "@draki/core";',
          "export default function Page() {",
          '  const smallImg = localImage("../assets/small.png");',
          '  const heroImg = localImage("../assets/hero.png");',
          '  localFont({ family: "Brand Sans", files: "../assets/brand.ttf" });',
          "  return (",
          "    <Column>",
          "      <Image src={smallImg} />",
          "      <Image src={heroImg} />",
          '      <Text style={{ fontFamily: "Brand Sans" }}>Hello</Text>',
          "    </Column>",
          "  );",
          "}",
        ].join("\n"),
      );

      // 1. Default (unconfigured): all assets stay inlined under `images/` and `fonts/`.
      await buildProject(
        defineConfig({
          appDir: "./app",
          target: gpui({ outDir: "./src/gen-default", format: false }),
        }),
        tmp,
      );
      const defaultRs = readFileSync(join(tmp, "src/gen-default/mod.rs"), "utf8");
      assert.ok(!defaultRs.includes("draki_runtime::resource_path"));
      assert.ok(existsSync(join(tmp, "src/gen-default/images")));
      assert.ok(!existsSync(join(tmp, "src/gen-default/draki-assets")));

      // 2. Configured via `draki.json` (`bundle.inlineAssetMaxBytes = 16384`):
      //    small.png (2 KiB) stays inlined; hero.png (20 KiB) & brand.ttf (24 KiB) externalize!
      writeFileSync(
        join(tmp, "draki.json"),
        JSON.stringify({
          engine: "gpui",
          bundle: { inlineAssetMaxBytes: 16384 },
        }),
      );
      await buildProject(
        defineConfig({
          appDir: "./app",
          target: gpui({ outDir: "./src/gen-threshold", format: false }),
        }),
        tmp,
      );
      const thresholdRs = readFileSync(join(tmp, "src/gen-threshold/mod.rs"), "utf8");
      const smallMatch = /include_bytes!\("(images\/small-[0-9a-f]{8}\.png)"\)/.exec(thresholdRs);
      const heroMatch =
        /draki_runtime::resource_path\("(draki-assets\/images\/hero-[0-9a-f]{8}\.png)"\)/.exec(
          thresholdRs,
        );
      assert.ok(smallMatch, "at-threshold 16384 B image must stay inlined");
      assert.ok(heroMatch, "over-threshold 16385 B image must externalize");
      assert.match(
        thresholdRs,
        /draki_runtime::resource_path\("draki-assets\/fonts\/brand\.ttf"\)/,
      );
      assert.deepEqual(readFileSync(join(tmp, "src/gen-threshold", smallMatch[1]!)), smallPng);
      assert.deepEqual(readFileSync(join(tmp, "src/gen-threshold", heroMatch[1]!)), largePng);
      assert.deepEqual(
        readFileSync(join(tmp, "src/gen-threshold/draki-assets/fonts/brand.ttf")),
        largeTtf,
      );
      assert.equal(readdirSync(join(tmp, "src/gen-threshold/images")).length, 1);
      assert.equal(readdirSync(join(tmp, "src/gen-threshold/draki-assets/images")).length, 1);
      assert.ok(!existsSync(join(tmp, "src/gen-threshold/fonts/brand.ttf")));
    } finally {
      clearRegisteredAssets();
      rmSync(tmp, { recursive: true, force: true });
    }
  });
});
