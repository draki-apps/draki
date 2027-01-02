import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import * as CoreModule from "@draki/core";
import type { StrExpr } from "@draki/core";
import * as CoreEvalModule from "@draki/core/eval";
import * as CoreJsxDevModule from "@draki/core/jsx-dev-runtime";
import * as CoreJsxModule from "@draki/core/jsx-runtime";
import * as CoreRunnerModule from "@draki/core/runner";
import * as I18nModule from "@draki/i18n";
import * as UmbrellaEvalModule from "../src/eval.ts";
import * as UmbrellaI18nModule from "../src/i18n.ts";
import * as UmbrellaRootModule from "../src/index.ts";
import * as UmbrellaJsxDevModule from "../src/jsx-dev-runtime.ts";
import * as UmbrellaJsxModule from "../src/jsx-runtime.ts";
import * as UmbrellaRunnerModule from "../src/runner.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const PKG_DIR = resolve(__dirname, "..");

describe("draki umbrella package export parity (@draki/core + @draki/i18n)", () => {
  it("re-exports 100% of @draki/core and @draki/i18n runtime symbols across root and subpaths", () => {
    const coreKeys = Object.keys(CoreModule).sort();
    const i18nKeys = Object.keys(I18nModule).sort();
    const umbrellaKeys = new Set(Object.keys(UmbrellaRootModule));

    // Zero symbol collisions between @draki/core and @draki/i18n
    const overlap = coreKeys.filter((k) => i18nKeys.includes(k));
    assert.deepEqual(overlap, [], `unexpected symbol collision: ${overlap.join(", ")}`);

    for (const key of coreKeys) {
      assert.ok(umbrellaKeys.has(key), `draki root missing @draki/core export "${key}"`);
      assert.equal(
        (UmbrellaRootModule as Record<string, unknown>)[key],
        (CoreModule as Record<string, unknown>)[key],
        `draki root mismatch on @draki/core symbol "${key}"`,
      );
    }

    for (const key of i18nKeys) {
      // Top-level umbrella aliases `@draki/i18n`'s `createCompilerPlugin` to `createI18nCompilerPlugin`
      // so `draki` is never misidentified as a compiler plugin module, while `draki/i18n` exports it verbatim.
      const rootKey = key === "createCompilerPlugin" ? "createI18nCompilerPlugin" : key;
      assert.ok(umbrellaKeys.has(rootKey), `draki root missing @draki/i18n export "${rootKey}"`);
      assert.equal(
        (UmbrellaRootModule as Record<string, unknown>)[rootKey],
        (I18nModule as Record<string, unknown>)[key],
        `draki root mismatch on @draki/i18n symbol "${key}"`,
      );
      assert.equal(
        (UmbrellaI18nModule as Record<string, unknown>)[key],
        (I18nModule as Record<string, unknown>)[key],
        `draki/i18n subpath mismatch on "${key}"`,
      );
    }
    assert.equal(
      "createCompilerPlugin" in UmbrellaRootModule,
      false,
      "umbrella root must not export raw createCompilerPlugin",
    );

    // Explicit check of v0.3.0+ DevTools & external-file i18n symbols
    for (const requiredSymbol of [
      "defineI18n",
      "loadLocalesDir",
      "loadCatalogFile",
      "negotiateLocale",
      "normalizePosixLocaleTag",
      "emitI18nTypes",
      "writeI18nTypes",
      "emitRustCatalogBootstrap",
      "writeRustCatalogBootstrap",
      "useI18n",
      "I18nProvider",
      "Trans",
      "collectDevToolsCodeMap",
      "collectDevToolsManifest",
      "computeCodeMapBuildId",
    ]) {
      assert.equal(
        typeof (UmbrellaRootModule as Record<string, unknown>)[requiredSymbol],
        "function",
        `expected function export "${requiredSymbol}" on draki`,
      );
    }

    // Subpath parity: jsx-runtime, jsx-dev-runtime, eval, runner
    assert.deepEqual(Object.keys(UmbrellaJsxModule).sort(), Object.keys(CoreJsxModule).sort());
    assert.deepEqual(
      Object.keys(UmbrellaJsxDevModule).sort(),
      Object.keys(CoreJsxDevModule).sort(),
    );
    assert.deepEqual(Object.keys(UmbrellaEvalModule).sort(), Object.keys(CoreEvalModule).sort());
    assert.deepEqual(
      Object.keys(UmbrellaRunnerModule).sort(),
      Object.keys(CoreRunnerModule).sort(),
    );

    // package.json exports & publishConfig.exports parity
    const pkgJson = JSON.parse(readFileSync(join(PKG_DIR, "package.json"), "utf8")) as {
      exports: Record<string, string>;
      publishConfig: { exports: Record<string, { types: string; import: string }> };
      dependencies: Record<string, string>;
    };
    const expectedSubpaths = [
      ".",
      "./eval",
      "./i18n",
      "./jsx-dev-runtime",
      "./jsx-runtime",
      "./runner",
    ];
    assert.deepEqual(Object.keys(pkgJson.exports).sort(), expectedSubpaths);
    assert.deepEqual(Object.keys(pkgJson.publishConfig.exports).sort(), expectedSubpaths);
    assert.equal(pkgJson.dependencies["@draki/core"], "workspace:*");
    assert.equal(pkgJson.dependencies["@draki/i18n"], "workspace:*");

    // If `dist/` has been built, verify every published `.js` and `.d.ts` file exists on disk
    if (existsSync(join(PKG_DIR, "dist/index.js"))) {
      for (const [subpath, target] of Object.entries(pkgJson.publishConfig.exports)) {
        assert.ok(
          existsSync(join(PKG_DIR, target.import)),
          `missing built JS entrypoint ${target.import} for ${subpath}`,
        );
        assert.ok(
          existsSync(join(PKG_DIR, target.types)),
          `missing built .d.ts entrypoint ${target.types} for ${subpath}`,
        );
      }
    }
  });

  it("evaluates external locale files end-to-end using imports solely from the draki umbrella package", () => {
    const tmp = mkdtempSync(join(tmpdir(), "draki-umbrella-i18n-"));
    try {
      const localesDir = join(tmp, "locales");
      mkdirSync(localesDir, { recursive: true });
      writeFileSync(
        join(localesDir, "en.json"),
        JSON.stringify({ header: "Hello {name}", rtlHint: "LTR" }),
        "utf8",
      );
      writeFileSync(
        join(localesDir, "zh-CN.yml"),
        'header: "你好 {name}"\nrtlHint: "从左到右"\n',
        "utf8",
      );
      writeFileSync(
        join(localesDir, "ar.toml"),
        'header = "مرحباً {name}"\nrtlHint = "من اليمين"\n',
        "utf8",
      );

      const {
        Column,
        I18nProvider,
        Trans,
        createContractModelProxy,
        defineI18n,
        negotiateLocale,
        renderIrToXml,
        runWithEvalContext,
        useI18n,
        validateAndLowerNode,
      } = UmbrellaRootModule;

      const catalog = defineI18n({ projectDir: tmp, defaultLocale: "en" });
      assert.equal(
        negotiateLocale("zh_Hans_CN.UTF-8", catalog.locales, catalog.defaultLocale),
        "zh-CN",
      );

      const model = createContractModelProxy<{
        readonly locale: StrExpr;
        readonly name: StrExpr;
      }>({
        fields: {
          locale: "str",
          name: "str",
        },
      });
      const irNode = runWithEvalContext({ sourceBaseDir: tmp }, () => {
        const i18n = useI18n(catalog, { locale: model.locale });
        return validateAndLowerNode(
          <I18nProvider i18n={i18n}>
            <Column data-dir={i18n.dir}>
              <Trans id="header" values={{ name: model.name }} />
            </Column>
          </I18nProvider>,
        );
      });

      const xml = renderIrToXml(irNode);
      assert.equal(
        xml,
        '<Column data-dir="expr(op_call)">\n  <Text>\n    <Expr kind="op_call" />\n  </Text>\n</Column>',
      );
      const serializedIr = JSON.stringify(irNode);
      assert.match(serializedIr, /"locale"/);
      assert.match(serializedIr, /你好 /);
      assert.match(serializedIr, /مرحباً /);
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }
  });
});
