import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { describe, test, type TestContext } from "node:test";
import {
  Button,
  Column,
  Container,
  Row,
  Show,
  StaticEvalError,
  Text,
  createContractAction,
  createContractModelProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  validateAndLowerNode,
  type AppIrTree,
  type EventHandler,
  type IrDocument,
  type IrNode,
  type NumExpr,
  type RustContractSpec,
  type StrExpr,
} from "@draki/core";
import { formatRustCode as formatGpuiRust, generateGpuiAppRs } from "../../gpui-core/src/index.ts";
import { formatRustCode as formatIcedRust, generateAppRouterRs } from "../../iced-core/src/index.ts";
import { createStylePlugin } from "../../tailwind/src/index.ts";
import {
  I18nProvider,
  Trans,
  createCompilerPlugin,
  defineCatalog,
  defineI18n,
  diagnoseCatalogs,
  emitI18nTypes,
  emitRustCatalogBootstrap,
  loadLocalesDir,
  negotiateLocale,
  normalizePosixLocaleTag,
  parseTomlCatalog,
  parseYamlCatalog,
  readProjectI18nConfig,
  refreshCatalogIfNeeded,
  useI18n,
  writeI18nTypes,
  writeRustCatalogBootstrap,
} from "../src/index.ts";

function assertValidRustSyntax(code: string, label: string, t?: TestContext): void {
  const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    if ((res.error as NodeJS.ErrnoException).code === "ENOENT" && t) {
      t.skip(`rustfmt not installed; skipped syntax validation for ${label}`);
      return;
    }
    throw new Error(`${label} failed to invoke rustfmt: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `${label} failed rustfmt syntax check:\n${res.stderr ?? ""}`);
}

function withTempProject(fn: (projectDir: string) => void | Promise<void>): () => Promise<void> {
  return async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-i18n-files-"));
    try {
      await fn(dir);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  };
}

function writeText(absPath: string, content: string): void {
  mkdirSync(dirname(absPath), { recursive: true });
  writeFileSync(absPath, content, "utf8");
}

function collectNodesByTag(node: IrNode, tag: string, out: IrNode[] = []): IrNode[] {
  if (node.tag === tag) out.push(node);
  for (const child of node.children) {
    if (child.kind === "node") collectNodesByTag(child.node, tag, out);
  }
  return out;
}

function evalIr(
  expr: import("@draki/core").IrExpr,
  env: Record<string, string | number | boolean>,
): string | number | boolean {
  switch (expr.kind) {
    case "literal_string":
    case "literal_number":
    case "literal_bool":
      return expr.value;
    case "state": {
      const key = expr.path.join(".");
      assert.ok(key in env, `evalIr missing state binding "${key}" in [${Object.keys(env).join(", ")}]`);
      return env[key]!;
    }
    case "op_call": {
      const args = expr.args.map((a) => evalIr(a, env));
      switch (expr.op) {
        case "str_eq":
          return String(args[0]) === String(args[1]);
        case "str_contains":
          return String(args[0]).includes(String(args[1]));
        case "str_concat":
          return String(args[0]) + String(args[1]);
        case "str_fmt":
          return `${String(args[0])}${String(args[1])}${String(args[2])}`;
        case "num_eq":
          return Number(args[0]) === Number(args[1]);
        case "not":
          return !Boolean(args[0]);
        case "and":
          return Boolean(args[0]) && Boolean(args[1]);
        case "or":
          return Boolean(args[0]) || Boolean(args[1]);
        case "select_str":
          return Boolean(args[0]) ? String(args[1]) : String(args[2]);
        default:
          throw new Error(`Unhandled op ${expr.op}`);
      }
    }
    default:
      throw new Error(`Unhandled expr kind ${expr.kind}`);
  }
}

function buildSinglePageTree(doc: IrDocument, contract?: RustContractSpec): AppIrTree {
  return {
    appDir: "/tmp/i18n-locale-files/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: doc.source,
        variantName: "Settings",
        moduleName: "page_settings",
        appMsgVariant: "PageSettings",
        viewFnName: "view_page_settings",
        params: [],
        layoutIndices: [],
        ...(contract ? { contract } : {}),
        ir: doc,
      },
    ],
  };
}

describe("@draki/i18n external locale files (JSON, YAML, TOML, namespaced, rust-i18n v2)", () => {
  test(
    "discovers and validates mixed .json, .yml, .yaml, and .toml locale files with ICU placeholders",
    withTempProject((projectDir) => {
      writeText(
        join(projectDir, "locales", "en.json"),
        JSON.stringify(
          {
            app: { brand: "Draki", tagline: "Native Desktop UI" },
            settings: {
              title: "Settings",
              appearance: "Appearance",
              notes: "Line 1\nLine 2",
              folded: "Alpha Beta\nGamma",
            },
            items: {
              count: "{count, plural, zero {No items} one {# item} other {# items}}",
            },
            greeting: "Hello, {name}!",
          },
          null,
          2,
        ),
      );

      writeText(
        join(projectDir, "locales", "zh_CN.yml"),
        [
          "---",
          "_version: 1",
          "# Simplified Chinese external catalog",
          "app:",
          "  brand: Draki",
          '  tagline: "原生桌面界面" # inline comment',
          "settings:",
          "  title: 设置",
          "  appearance: '外观'",
          "  notes: |-",
          "    第一行",
          "    第二行",
          "  folded: >-",
          "    甲",
          "    乙",
          "",
          "    丙",
          "items:",
          '  count: "共 {count} 项"',
          'greeting: "你好，{name}！"',
          "...",
        ].join("\n"),
      );

      writeText(
        join(projectDir, "locales", "ja.toml"),
        [
          '_version = 1',
          'greeting = "こんにちは、{name}！"',
          'items = { count = "{count, plural, other {# 件}}" }',
          "",
          "[app]",
          'brand = "Draki"',
          'tagline = """',
          "ネイティブ\\",
          ' デスクトップ UI"""',
          "",
          "[settings]",
          'title = "設定"',
          "appearance = '外観'",
          'notes = "1行目\\n2行目"',
          'folded = "A B\\nC"',
        ].join("\n"),
      );

      writeText(
        join(projectDir, "locales", "ar.yaml"),
        [
          'app: { brand: "Draki", tagline: "واجهة سطح مكتب أصلية" }',
          "settings:",
          "  title: الإعدادات",
          "  appearance: المظهر",
          '  notes: "سطر 1\\nسطر 2"',
          '  folded: "أ ب\\nج"',
          "items:",
          '  count: "{count, plural, zero {لا عناصر} one {عنصر واحد} two {عنصران} other {# عنصر}}"',
          'greeting: "مرحباً، {name}!"',
        ].join("\n"),
      );

      const catalog = defineI18n({
        projectDir,
        localesDir: "locales",
        defaultLocale: "en",
      });

      assert.deepEqual(catalog.locales, ["ar", "en", "ja", "zh-CN"]);
      assert.equal(catalog.defaultLocale, "en");
      assert.equal(catalog.messages["zh-CN"]["settings.appearance"], "外观");
      assert.equal(catalog.messages["zh-CN"]["settings.notes"], "第一行\n第二行");
      assert.equal(catalog.messages["zh-CN"]["settings.folded"], "甲 乙\n丙");
      assert.equal(catalog.messages.ja["app.tagline"], "ネイティブデスクトップ UI");
      assert.equal(catalog.messages.ar["settings.title"], "الإعدادات");
      assert.equal(catalog.sourceFiles?.length, 4);

      const diag = diagnoseCatalogs(catalog);
      assert.deepEqual(diag.missingKeys, {});
      assert.deepEqual(diag.extraKeys, {});
      assert.deepEqual(diag.placeholderMismatches, []);
    }),
  );

  test(
    "supports namespaced locales/<locale>/<ns>.* subdirectories and rust-i18n _version 2 shared files",
    withTempProject((projectDir) => {
      writeText(
        join(projectDir, "locales", "en", "index.json"),
        JSON.stringify({ welcome: "Welcome, {user}!" }),
      );
      writeText(
        join(projectDir, "locales", "en", "settings", "general.yml"),
        "language: Language\ntheme: Theme\n",
      );
      writeText(
        join(projectDir, "locales", "zh-CN", "index.toml"),
        'welcome = "欢迎，{user}！"\n',
      );
      writeText(
        join(projectDir, "locales", "zh-CN", "settings", "general.json"),
        JSON.stringify({ language: "界面语言", theme: "主题模式" }),
      );
      writeText(
        join(projectDir, "locales", "tray_shared.yml"),
        [
          "_version: 2",
          "tray:",
          "  open:",
          '    en: "Open Workspace"',
          '    zh-CN: "打开工作区"',
          "  quit:",
          '    en: "Quit"',
          '    zh-CN: "退出"',
        ].join("\n"),
      );

      const catalog = loadLocalesDir(join(projectDir, "locales"), {
        projectDir,
        defaultLocale: "en",
      });

      assert.deepEqual(catalog.locales, ["en", "zh-CN"]);
      assert.deepEqual(catalog.keys, [
        "settings.general.language",
        "settings.general.theme",
        "tray.open",
        "tray.quit",
        "welcome",
      ]);
      assert.equal(catalog.messages["zh-CN"]["settings.general.language"], "界面语言");
      assert.equal(catalog.messages["zh-CN"]["tray.open"], "打开工作区");
      assert.equal(catalog.messages.en.welcome, "Welcome, {user}!");
    }),
  );

  test(
    "reads draki.json i18n config, runs createCompilerPlugin, emits .d.ts types & include_str! Rust bootstrap, and supports zero-arg useI18n()",
    withTempProject((projectDir) => {
      writeText(
        join(projectDir, "draki.json"),
        JSON.stringify(
          {
            name: "external-i18n-demo",
            engine: "gpui",
            entry: "app/page.tsx",
            out_dir: "src/generated",
            i18n: {
              localesDir: "i18n/locales",
              defaultLocale: "en",
              typesOutFile: "src/generated/i18n.gen.d.ts",
              rustOutFile: "src/generated/i18n_catalogs.rs",
            },
          },
          null,
          2,
        ),
      );

      writeText(
        join(projectDir, "i18n", "locales", "en.json"),
        JSON.stringify({
          nav: { home: "Home" },
          status: { ready: "Ready ({ms} ms)" },
        }),
      );
      writeText(
        join(projectDir, "i18n", "locales", "zh-CN.yml"),
        'nav:\n  home: 首页\nstatus:\n  ready: "已就绪（{ms} 毫秒）"\n',
      );
      writeText(
        join(projectDir, "i18n", "locales", "ja", "nav.toml"),
        'home = "ホーム"\n',
      );
      writeText(
        join(projectDir, "i18n", "locales", "ja", "status.toml"),
        'ready = "準備完了 ({ms} ms)"\n',
      );

      const cfg = readProjectI18nConfig(projectDir);
      assert.equal(cfg?.localesDir, "i18n/locales");
      assert.equal(cfg?.defaultLocale, "en");

      const plugin = createCompilerPlugin({ projectDir });
      assert.equal(plugin.name, "@draki/i18n");

      const generatedDts = readFileSync(
        join(projectDir, "src", "generated", "i18n.gen.d.ts"),
        "utf8",
      );
      assert.match(generatedDts, /export type AppLocale = "en" \| "ja" \| "zh-CN";/);
      assert.match(generatedDts, /\| "nav\.home"/);
      assert.match(generatedDts, /\| "status\.ready"/);
      assert.match(generatedDts, /readonly "status\.ready": \{ readonly "ms": I18nParamValue \};/);
      assert.match(generatedDts, /interface DrakiI18nRegistry/);

      const generatedRs = readFileSync(
        join(projectDir, "src", "generated", "i18n_catalogs.rs"),
        "utf8",
      );
      assertValidRustSyntax(generatedRs, "include_str! generated i18n_catalogs.rs");
      assert.match(
        generatedRs,
        /engine\.load_catalog_json\("en", include_str!\("\.\.\/\.\.\/i18n\/locales\/en\.json"\)\)\?;/,
      );
      assert.match(
        generatedRs,
        /engine\.load_catalog_yaml\("zh-CN", include_str!\("\.\.\/\.\.\/i18n\/locales\/zh-CN\.yml"\)\)\?;/,
      );
      assert.match(
        generatedRs,
        /engine\.load_catalog_str_with_prefix\("ja", draki_plugin_i18n::CatalogFormat::Toml, "nav", include_str!\("\.\.\/\.\.\/i18n\/locales\/ja\/nav\.toml"\)\)\?;/,
      );

      // Zero-argument useI18n() and <I18nProvider> discover the active project catalog automatically.
      const zeroArgDoc = runWithEvalContext({ sourceBaseDir: projectDir }, (ctx) => {
        const i18n = useI18n();
        const root = validateAndLowerNode(
          <I18nProvider>
            <Column>
              <Text>{i18n.t("nav.home")}</Text>
              <Trans id="status.ready" values={{ ms: 12 }} />
            </Column>
          </I18nProvider>,
        );
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/page.tsx",
          local_states: ctx.localStates.decls,
          root,
        };
      });

      const texts = collectNodesByTag(zeroArgDoc.root, "Text");
      assert.equal(texts.length, 2);
      const firstChild = texts[0]!.children[0];
      assert.equal(firstChild?.kind, "expr");
      assert.equal(evalIr(firstChild.expr, { locale: "zh-CN" }), "首页");
      assert.equal(evalIr(firstChild.expr, { locale: "ja" }), "ホーム");
    }),
  );

  test(
    "binds useI18n directly to Rust #[draki_model] locale (no dead ui.locale), deduplicates identical branches, and compiles cleanly to both GPUI and Iced",
    async (t) => {
      const tailwindPlugin = await createStylePlugin();
      setActiveStylePlugin(tailwindPlugin);
      t.after(() => setActiveStylePlugin(null));

      await withTempProject((projectDir) => {
        writeText(
          join(projectDir, "locales", "en.json"),
          JSON.stringify({
            brand: "Draki",
            settings: {
              appearance: "Appearance",
              language: "Language",
            },
            results: "{count, plural, zero {No matches} one {# match} other {# matches}}",
          }),
        );
        writeText(
          join(projectDir, "locales", "zh-CN.json"),
          JSON.stringify({
            brand: "Draki",
            settings: {
              appearance: "外观",
              language: "语言",
            },
            results: "找到 {count} 个匹配项",
          }),
        );
        writeText(
          join(projectDir, "locales", "ar.json"),
          JSON.stringify({
            brand: "Draki",
            settings: {
              appearance: "المظهر",
              language: "اللغة",
            },
            results: "{count, plural, zero {لا نتائج} one {نتيجة واحدة} two {نتيجتان} other {# نتيجة}}",
          }),
        );

        const catalog = defineI18n({ projectDir, defaultLocale: "en" });

        interface SettingsModel {
          readonly effective_locale: StrExpr;
          readonly match_count: NumExpr;
        }
        const model = createContractModelProxy<SettingsModel>({
          fields: {
            effective_locale: "str",
            match_count: "num",
          },
        });
        const setLanguageAction = createContractAction<[lang: string | StrExpr]>("SetLanguage", {
          payload: true,
        });

        const contract: RustContractSpec = {
          rsPath: "/tmp/i18n-locale-files/app/settings/page.rs",
          genTsPath: "/tmp/i18n-locale-files/app/settings/.draki/page.gen.ts",
          structName: "SettingsState",
          messageName: "SettingsMsg",
          enums: [],
          fields: [
            {
              name: "effective_locale",
              rustType: "String",
              tsType: "string",
              autoSet: false,
              autoToggle: false,
            },
            {
              name: "match_count",
              rustType: "i32",
              tsType: "number",
              autoSet: false,
              autoToggle: false,
            },
          ],
          methods: [
            {
              name: "set_language",
              kind: "action",
              params: [{ name: "lang", rustType: "String", tsType: "string" }],
            },
          ],
        };

        const doc: IrDocument = runWithEvalContext({ sourceBaseDir: projectDir }, (ctx) => {
          const i18n = useI18n(catalog, {
            locale: model.effective_locale,
            onSetLocale: (loc) => setLanguageAction(loc) as unknown as EventHandler,
          });

          // cycleLocale() requires onSetLocale or UI-managed state; here onSetLocale is wired,
          // while cycleLocale without local state throws a clear diagnostic guiding to Rust model cycling.
          assert.throws(
            () => i18n.cycleLocale(),
            (err: unknown) =>
              err instanceof StaticEvalError &&
              err.message.includes("external contract model locale"),
          );

          const root = validateAndLowerNode(
            <Container
              data-dir={i18n.dir}
              className="w-full p-4 bg-white data-[dir=rtl]:bg-zinc-950"
            >
              <Column className="gap-3">
                <Text>{i18n.t("brand")}</Text>
                <Text>{i18n.t("settings.appearance")}</Text>
                <Trans
                  i18n={i18n}
                  id="results"
                  values={{ count: model.match_count }}
                />
                <Show when={i18n.isRtl}>
                  <Text>{i18n.t("settings.language")}</Text>
                </Show>
                <Row className="gap-2">
                  <Button onClick={i18n.setLocale("zh-CN")}>简体中文</Button>
                  <Button onClick={i18n.loadCatalogYaml("fr", "brand: Draki\n")}>Load YAML</Button>
                  <Button onClick={i18n.loadCatalogToml("de", 'brand = "Draki"\n')}>
                    Load TOML
                  </Button>
                  <Button onClick={i18n.loadLocalesDir("./locales")}>Reload Dir</Button>
                </Row>
              </Column>
            </Container>,
          );

          return {
            version: 1,
            kind: "page",
            source: "app/settings/page.tsx",
            local_states: ctx.localStates.decls,
            root,
          };
        });

        // External `locale: model.effective_locale` must NOT allocate a redundant local `locale` state.
        assert.equal(doc.local_states?.length ?? 0, 0);

        const texts = collectNodesByTag(doc.root, "Text");
        // Identical translation `"Draki"` across all 3 locales deduplicates to a single literal_string IrExpr!
        const brandChild = texts[0]!.children[0];
        assert.deepEqual(brandChild, {
          kind: "expr",
          expr: { kind: "literal_string", value: "Draki" },
        });

        // `settings.appearance` binds directly to `model.effective_locale`.
        const appearanceChild = texts[1]!.children[0];
        assert.equal(appearanceChild?.kind, "expr");
        assert.equal(
          evalIr(appearanceChild.expr, { effective_locale: "zh-CN" }),
          "外观",
        );
        assert.equal(
          evalIr(appearanceChild.expr, { effective_locale: "ar" }),
          "المظهر",
        );
        assert.equal(
          evalIr(appearanceChild.expr, { effective_locale: "en" }),
          "Appearance",
        );

        // Compile through BOTH @draki/iced-core and @draki/gpui-core and verify rustfmt-valid codegen.
        const tree = buildSinglePageTree(doc, contract);
        const icedRust = formatIcedRust(generateAppRouterRs(tree, "/tmp/i18n-locale-files/iced"));
        const gpuiRust = formatGpuiRust(generateGpuiAppRs(tree, "/tmp/i18n-locale-files/gpui"));

        assertValidRustSyntax(icedRust, "external locale model binding (Iced)", t);
        assertValidRustSyntax(gpuiRust, "external locale model binding (GPUI)", t);

        for (const [engineLabel, rs] of [
          ["iced", icedRust],
          ["gpui", gpuiRust],
        ] as const) {
          assert.ok(
            rs.includes("effective_locale"),
            `${engineLabel} reads model.effective_locale directly`,
          );
          assert.ok(
            rs.includes("SetLanguage"),
            `${engineLabel} dispatches contract action SetLanguage on setLocale`,
          );
          for (const cmd of ["set_locale", "load_yaml", "load_toml", "load_dir"]) {
            assert.match(
              rs,
              new RegExp(`PluginEvent::new\\(\\s*"i18n",\\s*"${cmd}"`),
              `${engineLabel} emits pluginEffect("i18n", "${cmd}")`,
            );
          }
          // Verify new load_yaml, load_toml, and load_dir commands use JSON transport via __draki_json_string.
          assert.ok(
            rs.includes('\\"yaml\\":') && rs.includes('\\"toml\\":') && rs.includes('\\"path\\":'),
            `${engineLabel} JSON-encodes load_yaml, load_toml, and load_dir payloads`,
          );
        }
      })();
    },
  );

  test(
    "reloads external locale files on mtime changes in warm daemon sessions and negotiates OS/POSIX locales",
    withTempProject((projectDir) => {
      const enPath = join(projectDir, "locales", "en.json");
      const zhPath = join(projectDir, "locales", "zh-CN.json");
      writeText(enPath, JSON.stringify({ title: "Initial Title" }));
      writeText(zhPath, JSON.stringify({ title: "初始标题" }));

      const catalog = defineI18n({ projectDir, defaultLocale: "en" });
      assert.equal(catalog.messages["zh-CN"].title, "初始标题");

      // Advance mtime on zh-CN.json and en.json to simulate developer editing locale files in `draki dev`.
      const future = new Date(Date.now() + 5_000);
      writeText(enPath, JSON.stringify({ title: "Updated Title" }));
      writeText(zhPath, JSON.stringify({ title: "热更新标题" }));
      utimesSync(enPath, future, future);
      utimesSync(zhPath, future, future);

      const refreshed = refreshCatalogIfNeeded(catalog);
      assert.equal(refreshed.messages.en.title, "Updated Title");
      assert.equal(refreshed.messages["zh-CN"].title, "热更新标题");

      // writeI18nTypes and writeRustCatalogBootstrap pick up refreshed catalog keys/files cleanly.
      const dtsPath = writeI18nTypes(catalog, join(projectDir, "out", "i18n.d.ts"));
      const rsPath = writeRustCatalogBootstrap(catalog, join(projectDir, "out", "i18n.rs"));
      assert.match(emitI18nTypes(refreshed), /"title"/);
      assert.ok(readFileSync(dtsPath, "utf8").includes('"title"'));
      assertValidRustSyntax(readFileSync(rsPath, "utf8"), "writeRustCatalogBootstrap");

      // POSIX & BCP-47 locale negotiation parity with Rust.
      assert.equal(normalizePosixLocaleTag("zh_CN.UTF-8"), "zh-CN");
      assert.equal(normalizePosixLocaleTag("en_US.UTF-8@euro"), "en-US");
      assert.equal(normalizePosixLocaleTag("C.UTF-8"), undefined);
      assert.equal(normalizePosixLocaleTag("POSIX"), undefined);

      assert.equal(negotiateLocale("zh_CN.UTF-8", ["en", "zh-CN"], "en"), "zh-CN");
      assert.equal(negotiateLocale("zh-Hans-CN", ["en", "zh-CN"], "en"), "zh-CN");
      assert.equal(negotiateLocale("en_US.UTF-8", ["en", "zh-CN"], "en"), "en");
      assert.equal(negotiateLocale("system", ["en", "zh-CN"], "en"), "en");
      assert.equal(negotiateLocale("fr-FR", ["en", "zh-CN"], "en"), "en");
    }),
  );

  test(
    "reports actionable compile-time diagnostics for missing keys, placeholder mismatches, duplicate locale files, and malformed YAML/TOML",
    withTempProject((projectDir) => {
      // 1. Missing key across external locale files
      const missingDir = join(projectDir, "missing");
      writeText(join(missingDir, "en.json"), JSON.stringify({ a: "A", b: "B" }));
      writeText(join(missingDir, "zh-CN.yml"), "a: 甲\n");
      assert.throws(
        () => defineI18n({ projectDir, localesDir: "missing", defaultLocale: "en" }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('Locale "zh-CN" is missing required translation key(s): b'),
      );

      // allowPartialLocales: true allows partial regional files while diagnoseCatalogs still reports missingKeys.
      const partial = defineI18n({
        projectDir,
        localesDir: "missing",
        defaultLocale: "en",
        allowPartialLocales: true,
      });
      const diag = diagnoseCatalogs(partial);
      assert.deepEqual(diag.missingKeys["zh-CN"], ["b"]);

      // 2. Placeholder mismatch across external locale files
      const mismatchDir = join(projectDir, "mismatch");
      writeText(join(mismatchDir, "en.json"), JSON.stringify({ greet: "Hi {name}!" }));
      writeText(join(mismatchDir, "zh-CN.toml"), 'greet = "你好 {username}！"\n');
      assert.throws(
        () => defineI18n({ projectDir, localesDir: "mismatch", defaultLocale: "en" }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('Placeholder mismatch for key "greet"'),
      );

      // 3. Duplicate top-level locale files (`en.json` and `en.yml`)
      const dupDir = join(projectDir, "dup");
      writeText(join(dupDir, "en.json"), JSON.stringify({ a: "A" }));
      writeText(join(dupDir, "en.yml"), "a: A\n");
      assert.throws(
        () => defineI18n({ projectDir, localesDir: "dup" }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("Duplicate locale catalog files"),
      );

      // 4. Duplicate namespaced files (`en/common.json` and `en/common.toml`)
      const dupNsDir = join(projectDir, "dup-ns");
      writeText(join(dupNsDir, "en", "common.json"), JSON.stringify({ a: "A" }));
      writeText(join(dupNsDir, "en", "common.toml"), 'a = "A"\n');
      assert.throws(
        () => defineI18n({ projectDir, localesDir: "dup-ns" }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("Duplicate locale namespace files"),
      );

      // 5. Malformed YAML & TOML diagnostics
      assert.throws(
        () => parseYamlCatalog("bad:\n\tindented: 'no tabs'", "locales/en.yml"),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("locales/en.yml:2") &&
          err.message.includes("tab"),
      );
      assert.throws(
        () => parseYamlCatalog("count: 42\n", "locales/en.yml"),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("non-string scalar"),
      );
      assert.throws(
        () => parseTomlCatalog("count = 42\n", "locales/en.toml"),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("non-string value"),
      );
      assert.throws(
        () => parseTomlCatalog("[a]\nx = '1'\n[a]\ny = '2'\n", "locales/en.toml"),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes('duplicate TOML table "[a]"'),
      );

      // 6. Opt-in deprecation warning on legacy inline defineCatalog keeps backward compatibility intact
      const warnings: string[] = [];
      const origWarn = console.warn;
      const prevEnv = process.env.DRAKI_WARN_INLINE_I18N;
      process.env.DRAKI_WARN_INLINE_I18N = "1";
      console.warn = (msg: unknown) => warnings.push(String(msg));
      try {
        const legacy = defineCatalog({ en: { legacyKey: "Legacy" } });
        assert.equal(legacy.messages.en.legacyKey, "Legacy");
        assert.equal(warnings.length, 1);
        assert.match(warnings[0]!, /Deprecated inline defineCatalog/);
      } finally {
        console.warn = origWarn;
        if (prevEnv === undefined) delete process.env.DRAKI_WARN_INLINE_I18N;
        else process.env.DRAKI_WARN_INLINE_I18N = prevEnv;
      }
    }),
  );
});
