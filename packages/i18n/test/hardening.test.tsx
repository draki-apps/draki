import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import {
  Button,
  Column,
  StaticEvalError,
  Text,
  clearCompilerPluginCache,
  createContractAction,
  createContractModelProxy,
  runWithEvalContext,
  validateAndLowerNode,
  type EventHandler,
  type IrChild,
  type IrExpr,
  type IrNode,
  type IrValue,
  type StrExpr,
} from "@draki/core";
import {
  I18nProvider,
  RTL_LANGUAGES,
  RTL_SCRIPTS,
  Trans,
  buildExtendedLookupChain,
  buildFallbackChain,
  createCompilerPlugin,
  defineCatalog,
  defineI18n,
  diagnoseCatalogs,
  emitI18nTypes,
  emitRustCatalogBootstrap,
  escapeTsStringLiteral,
  getDefaultDirection,
  loadLocalesDir,
  negotiateLocale,
  normalizePosixLocaleTag,
  parseCatalogContent,
  parseJsonCatalog,
  parseLocale,
  parseTomlCatalog,
  parseYamlCatalog,
  readProjectI18nConfig,
  resolveCatalogDirection,
  stripUtf8Bom,
  useI18n,
  validateCatalogs,
} from "../src/index.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const require = createRequire(resolve(__dirname, "../../core/package.json"));
const ts = require("typescript") as typeof import("typescript");

function withTempDir(prefix: string, fn: (dir: string) => void): void {
  const dir = mkdtempSync(join(tmpdir(), `draki-i18n-harden-${prefix}-`));
  try {
    fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function writeText(baseDir: string, relPath: string, content: string): string {
  const full = join(baseDir, relPath);
  mkdirSync(dirname(full), { recursive: true });
  writeFileSync(full, content, "utf8");
  return full;
}

function assertValidRustSyntax(code: string, label: string): void {
  const res = spawnSync("rustfmt", ["--check", "--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    throw new Error(`${label} failed to invoke rustfmt: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `${label} failed rustfmt:\n${res.stderr}\n---\n${code}`);
}

function assertValidTypeScriptDeclaration(dtsSource: string, label: string): void {
  withTempDir("dts-check", (dir) => {
    const i18nStubPath = writeText(
      dir,
      "i18n-stub.d.ts",
      "export type I18nParamValue = string | number | boolean;\nexport interface DrakiI18nRegistry {}\n",
    );
    const rewritten = dtsSource.replaceAll('"@draki/i18n"', '"./i18n-stub.d.ts"');
    const genPath = writeText(dir, "i18n.gen.d.ts", rewritten);
    const program = ts.createProgram([i18nStubPath, genPath], {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      strict: true,
      noEmit: true,
      skipLibCheck: false,
      types: [],
    });
    const diags = ts
      .getPreEmitDiagnostics(program)
      .filter((d) => d.category === ts.DiagnosticCategory.Error);
    if (diags.length > 0) {
      const msg = diags.map((d) => ts.flattenDiagnosticMessageText(d.messageText, "\n")).join("\n");
      assert.fail(`${label} emitted invalid TypeScript declarations:\n${msg}\n---\n${dtsSource}`);
    }
  });
}

function evalIr(expr: IrExpr, env: Record<string, string | number | boolean>): unknown {
  switch (expr.kind) {
    case "literal_string":
    case "literal_number":
    case "literal_bool":
      return expr.value;
    case "state": {
      const key = expr.path.join(".");
      return env[key];
    }
    case "op_call": {
      const args = expr.args.map((a) => evalIr(a, env));
      switch (expr.op) {
        case "str_eq":
          return args[0] === args[1];
        case "str_contains":
          return String(args[0]).includes(String(args[1]));
        case "str_concat":
          return `${String(args[0])}${String(args[1])}`;
        case "str_fmt":
          return `${String(args[0])}${String(args[1])}${String(args[2])}`;
        case "num_eq":
          return Number(args[0]) === Number(args[1]);
        case "num_gt":
          return Number(args[0]) > Number(args[1]);
        case "num_lt":
          return Number(args[0]) < Number(args[1]);
        case "not":
          return !Boolean(args[0]);
        case "and":
          return Boolean(args[0]) && Boolean(args[1]);
        case "or":
          return Boolean(args[0]) || Boolean(args[1]);
        case "select_str":
          return Boolean(args[0]) ? String(args[1]) : String(args[2]);
        default:
          throw new Error(`Unsupported op "${expr.op}" in test evaluator`);
      }
    }
    default:
      throw new Error(`Unsupported expr kind "${expr.kind}"`);
  }
}

function evalIrVal(val: IrValue | undefined, env: Record<string, string | number | boolean>): unknown {
  if (!val) return undefined;
  if (val.kind === "static") return val.value;
  if (val.kind === "state") return env[val.path.join(".")];
  if (val.kind === "expr") return evalIr(val.expr, env);
  return undefined;
}

function evalTextNode(node: IrNode, env: Record<string, string | number | boolean>): unknown {
  const first = node.children[0];
  if (!first) return evalIrVal(node.props.value, env);
  if (first.kind === "text") return first.value;
  if (first.kind === "expr") return evalIr(first.expr, env);
  return undefined;
}

function countSelectStrOps(expr: IrExpr): number {
  if (expr.kind !== "op_call") return 0;
  let total = expr.op === "select_str" ? 1 : 0;
  for (const arg of expr.args) {
    total += countSelectStrOps(arg);
  }
  return total;
}

function childNodes(children: readonly IrChild[]): IrNode[] {
  return children.filter((c): c is Extract<IrChild, { kind: "node" }> => c.kind === "node").map((c) => c.node);
}

describe("@draki/i18n validation, performance & edge-case hardening", () => {
  it("catches exact, prefix-vs-leaf, duplicate-JSON, and cross-file flattened key collisions with file+key diagnostics", () => {
    // 1. Duplicate literal JSON keys (including unicode escape equivalents) with 1-based line numbers
    assert.throws(
      () =>
        parseJsonCatalog(
          '{\n  "nav": {\n    "home": "A",\n    "home": "B"\n  }\n}',
          "locales/en.json",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes("locales/en.json:4") &&
        err.message.includes('duplicate key "nav.home"'),
    );
    assert.throws(
      () => parseJsonCatalog('{"a": "1", "\\u0061": "2"}', "locales/en.json"),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes('duplicate key "a"'),
    );

    // 2. Exact flat vs nested collisions in both orders
    withTempDir("flat-vs-nested", (dir) => {
      writeText(dir, "locales/en.json", '{"a.b": "flat", "a": {"b": "nested"}}');
      assert.throws(
        () => loadLocalesDir(join(dir, "locales"), { projectDir: dir }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('Duplicate flattened i18n key "a.b"') &&
          err.message.includes("locales/en.json"),
      );
    });
    withTempDir("nested-vs-flat", (dir) => {
      writeText(dir, "locales/en.yml", 'a:\n  b: nested\n"a.b": flat\n');
      assert.throws(
        () => loadLocalesDir(join(dir, "locales"), { projectDir: dir }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('Duplicate flattened i18n key "a.b"') &&
          err.message.includes("locales/en.yml"),
      );
    });

    // 3. Prefix-vs-leaf collisions (`"a"` string vs `"a.b"` nested string) in both orders
    withTempDir("leaf-then-nested", (dir) => {
      writeText(dir, "locales/en.json", '{"a": "leaf", "a.b": "nested"}');
      assert.throws(
        () => loadLocalesDir(join(dir, "locales"), { projectDir: dir }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("Flattened i18n key collision") &&
          err.message.includes('"a.b"') &&
          err.message.includes('"a"') &&
          err.message.includes("locales/en.json"),
      );
    });
    withTempDir("nested-then-leaf", (dir) => {
      writeText(dir, "locales/en.json", '{"a": {"b": "nested"}, "a": "leaf"}');
      assert.throws(
        () => loadLocalesDir(join(dir, "locales"), { projectDir: dir }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes('duplicate key "a"'),
      );
    });
    assert.throws(
      () => defineCatalog({ en: { "a.b": "nested", a: "leaf" } }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes("Flattened i18n key collision") &&
        err.message.includes('leaf key "a"') &&
        err.message.includes('nested key "a.b"'),
    );

    // 4. Cross-file namespace collisions (`en/index.json` + `en/settings.yml`)
    withTempDir("cross-file-collision", (dir) => {
      writeText(dir, "locales/en/index.json", '{"settings": "Leaf Settings"}');
      writeText(dir, "locales/en/settings.yml", "theme: Dark\n");
      assert.throws(
        () => defineI18n({ projectDir: dir }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("Flattened i18n key collision") &&
          err.message.includes("locales/en/settings.yml") &&
          err.message.includes("locales/en/index.json") &&
          err.message.includes("settings.theme"),
      );
    });

    // 5. rust-i18n `_version: 2` flattened key & prefix-vs-leaf collisions
    assert.throws(
      () =>
        parseCatalogContent(
          '_version: 2\n"nav.home":\n  en: Home\nnav:\n  home:\n    en: Home 2\n',
          "yaml",
          "locales/shared.yml",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('flattened key collision on "nav.home"') &&
        err.message.includes("locales/shared.yml"),
    );
    assert.throws(
      () =>
        parseCatalogContent(
          '_version: 2\nnav:\n  en: Nav Leaf\n"nav.home":\n  en: Home\n',
          "yaml",
          "locales/shared.yml",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.toLowerCase().includes("flattened key collision") &&
        err.message.includes('"nav.home"') &&
        err.message.includes('"nav"'),
    );
  });

  it("reports exact locale:key and file diagnostics on placeholder parity mismatches", () => {
    withTempDir("placeholder-parity", (dir) => {
      writeText(
        dir,
        "locales/en.json",
        JSON.stringify({
          items: { count: "{count} items", summary: "{user} owns {count} files" },
        }),
      );
      writeText(
        dir,
        "locales/zh-CN.json",
        JSON.stringify({
          items: { count: "{cnt} 个项目", summary: "{owner} 拥有 {count} 个文件" },
        }),
      );

      const unchecked = defineI18n({
        projectDir: dir,
        defaultLocale: "en",
        validate: false,
      });
      const diag = diagnoseCatalogs(unchecked);
      assert.equal(diag.placeholderMismatches.length, 2);
      assert.deepEqual(
        diag.placeholderMismatches.map((m) => ({
          diagnostic: m.diagnostic,
          expected: m.expected,
          actual: m.actual,
          expectedFile: m.expectedFile,
          actualFile: m.actualFile,
        })),
        [
          {
            diagnostic: "zh-CN:items.count",
            expected: ["count"],
            actual: ["cnt"],
            expectedFile: "locales/en.json",
            actualFile: "locales/zh-CN.json",
          },
          {
            diagnostic: "zh-CN:items.summary",
            expected: ["count", "user"],
            actual: ["count", "owner"],
            expectedFile: "locales/en.json",
            actualFile: "locales/zh-CN.json",
          },
        ],
      );

      assert.throws(
        () => validateCatalogs(unchecked, { allowPartialLocales: true }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("[zh-CN:items.count") &&
          err.message.includes("[zh-CN:items.summary") &&
          err.message.includes('file "locales/zh-CN.json"') &&
          err.message.includes("{count}") &&
          err.message.includes("{cnt}"),
      );

      assert.throws(
        () => defineI18n({ projectDir: dir, defaultLocale: "en", validate: true }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('[zh-CN:items.count, file "locales/zh-CN.json"]'),
      );
    });
  });

  it("hardens UTF-8 BOM stripping, duplicate locale normalization, and empty files/directories", () => {
    assert.equal(stripUtf8Bom("\uFEFFhello"), "hello");
    assert.equal(stripUtf8Bom("hello"), "hello");

    // BOM-prefixed JSON, YAML, TOML, and draki.json
    withTempDir("bom-and-empty", (dir) => {
      writeText(
        dir,
        "draki.json",
        '\uFEFF{"i18n":{"localesDir":"locales","defaultLocale":"en"}}',
      );
      writeText(dir, "locales/en.json", '\uFEFF{"hello":"Hello {name}"}');
      writeText(dir, "locales/zh-CN.yml", '\uFEFFhello: "你好 {name}"\n');
      writeText(dir, "locales/ja.toml", '\uFEFFhello = "こんにちは {name}"\n');
      // Empty non-locale helper subdirectory is ignored without failing locale parsing.
      mkdirSync(join(dir, "locales/__empty_notes__"), { recursive: true });

      const cfg = readProjectI18nConfig(dir);
      assert.equal(cfg?.defaultLocale, "en");
      const cat = defineI18n({ projectDir: dir });
      assert.deepEqual(cat.locales, ["en", "ja", "zh-CN"]);
      assert.equal(cat.messages["zh-CN"].hello, "你好 {name}");
      assert.equal(cat.messages.ja.hello, "こんにちは {name}");
    });

    // Empty JSON throws crisp error; empty YAML/TOML return empty object tree
    assert.throws(
      () => parseJsonCatalog("\uFEFF   \n ", "locales/empty.json"),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes("file is empty"),
    );
    assert.deepEqual(parseYamlCatalog("\uFEFF# comment only\n", "empty.yml").tree, {});
    assert.deepEqual(parseTomlCatalog("\uFEFF# comment only\n", "empty.toml").tree, {});

    // Empty `locales/` directory: `createCompilerPlugin` skips cleanly without crashing builds,
    // while explicit `defineI18n` reports an actionable error.
    withTempDir("empty-locales-dir", (dir) => {
      mkdirSync(join(dir, "locales"), { recursive: true });
      clearCompilerPluginCache();
      const plugin = createCompilerPlugin({ projectDir: dir });
      assert.equal(plugin.name, "@draki/i18n");

      assert.throws(
        () => defineI18n({ projectDir: dir }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("No locale catalog files"),
      );
    });

    // Duplicate locale normalization across files, directories, file+dir, _version:2, and directionOverrides
    withTempDir("dup-file-norm", (dir) => {
      writeText(dir, "locales/zh_CN.json", '{"a":"1"}');
      writeText(dir, "locales/zh-CN.json", '{"a":"1"}');
      assert.throws(
        () => defineI18n({ projectDir: dir }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("Duplicate locale catalog files") &&
          err.message.includes("zh-CN"),
      );
    });

    withTempDir("dup-dir-norm", (dir) => {
      writeText(dir, "locales/zh_CN/common.json", '{"a":"1"}');
      writeText(dir, "locales/zh-CN/settings.json", '{"b":"2"}');
      assert.throws(
        () => defineI18n({ projectDir: dir, allowPartialLocales: true }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("Duplicate locale catalog directories") &&
          err.message.includes("zh-CN"),
      );
    });

    withTempDir("dup-file-and-dir-norm", (dir) => {
      writeText(dir, "locales/zh_CN.json", '{"a":"1"}');
      writeText(dir, "locales/zh-CN/settings.json", '{"b":"2"}');
      assert.throws(
        () => defineI18n({ projectDir: dir, allowPartialLocales: true }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("Duplicate locale catalog sources") &&
          err.message.includes("zh-CN"),
      );
    });

    assert.throws(
      () =>
        parseCatalogContent(
          '_version: 2\ngreet:\n  zh_CN: 你好\n  zh-CN: 您好\n',
          "yaml",
          "shared.yml",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('both canonicalize to "zh-CN"'),
    );

    assert.throws(
      () =>
        defineCatalog(
          { en: { k: "1" } },
          { directionOverrides: { zh_CN: "ltr", "zh-CN": "rtl" } },
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes("Duplicate direction override locale"),
    );
  });

  it("emits deterministic OS-invariant .d.ts and Rust artifacts with safe escaping of quotes and backslashes", () => {
    const escaped = escapeTsStringLiteral('quote " backslash \\ line\nsep\u2028bidi\u202E');
    assert.equal(escaped, '"quote \\" backslash \\\\ line\\nsep\\u2028bidi\\u202e"');

    // Catalog A and Catalog B have reversed locale & key insertion orders -> byte-identical .d.ts
    const catA = defineCatalog(
      {
        "zh-CN": {
          'ns.quote"key': '值 "quoted" \\ {arg_b} {arg_a}',
          "alpha.first": "甲",
        },
        en: {
          "alpha.first": "First",
          'ns.quote"key': 'Value "quoted" \\ r#"raw"# {arg_a} {arg_b}',
        },
      },
      { defaultLocale: "en" },
    );
    const catB = defineCatalog(
      {
        en: {
          'ns.quote"key': 'Value "quoted" \\ r#"raw"# {arg_b} {arg_a}',
          "alpha.first": "First",
        },
        "zh-CN": {
          "alpha.first": "甲",
          'ns.quote"key': '值 "quoted" \\ {arg_a} {arg_b}',
        },
      },
      { defaultLocale: "en" },
    );

    const dtsA = emitI18nTypes(catA);
    const dtsB = emitI18nTypes(catB);
    assert.equal(
      dtsA,
      dtsB,
      "emitI18nTypes must be 100% deterministic regardless of insertion order",
    );
    assertValidTypeScriptDeclaration(dtsA, "emitI18nTypes escaping test");

    const rustInline = emitRustCatalogBootstrap(catA);
    assertValidRustSyntax(rustInline, "emitRustCatalogBootstrap inline escaping");

    withTempDir("rust-include-escape", (dir) => {
      writeText(dir, "locales/en/ns.json", '{"k":"Quote \\" and \\\\ slash"}');
      const fileCat = defineI18n({ projectDir: dir, defaultLocale: "en" });
      const rustInclude = emitRustCatalogBootstrap(fileCat, {
        fromDir: join(dir, "src-tauri/src"),
        embedMode: "include_str",
      });
      assert.match(rustInclude, /include_str!\("\.\.\/\.\.\/locales\/en\/ns\.json"\)/);
      assertValidRustSyntax(rustInclude, "emitRustCatalogBootstrap include_str");
    });

    assert.throws(
      () => emitI18nTypes(catA, { localeTypeName: "class" }),
      (err: unknown) => err instanceof StaticEvalError && /Invalid TypeScript/.test(err.message),
    );
    assert.throws(
      () => emitI18nTypes(catA, { keyTypeName: "Bad-Ident" }),
      (err: unknown) => err instanceof StaticEvalError && /Invalid TypeScript/.test(err.message),
    );
  });

  it("hardens RTL script/language precedence, BCP-47/POSIX fallback negotiation, and useI18n with external locales + Rust #[draki_model]", () => {
    // Public buildFallbackChain contract remains stable while buildExtendedLookupChain bridges script+region -> lang-region
    assert.deepEqual(buildFallbackChain("zh_hant_tw", "en"), [
      "zh-Hant-TW",
      "zh-Hant",
      "zh",
      "en",
    ]);
    assert.deepEqual(buildExtendedLookupChain(parseLocale("zh-Hans-CN"), "en"), [
      "zh-Hans-CN",
      "zh-Hans",
      "zh-CN",
      "zh",
      "en",
    ]);

    // RTL languages, scripts, and explicit LTR script override (`ar-Latn` -> LTR)
    for (const rtl of [
      "ar",
      "ar-SA",
      "he",
      "fa",
      "ur",
      "ckb",
      "iw",
      "ji",
      "ku-Arab",
      "az-Arab",
    ]) {
      assert.equal(getDefaultDirection(rtl), "rtl", `${rtl} should be RTL`);
    }
    for (const ltr of ["en", "en-AR", "zh-CN", "ar-Latn", "he-Latn", "ug-Latn"]) {
      assert.equal(getDefaultDirection(ltr), "ltr", `${ltr} should be LTR`);
    }
    assert.ok(RTL_LANGUAGES.includes("ar") && RTL_LANGUAGES.includes("ur"));
    assert.ok(RTL_SCRIPTS.includes("Arab") && RTL_SCRIPTS.includes("Hebr"));

    // POSIX normalization & negotiateLocale edge cases
    assert.equal(normalizePosixLocaleTag("en_US.UTF-8"), "en-US");
    assert.equal(normalizePosixLocaleTag("zh_CN.UTF-8@cjknarrow"), "zh-CN");
    assert.equal(normalizePosixLocaleTag("c.utf-8"), undefined);
    assert.equal(normalizePosixLocaleTag("posix"), undefined);

    assert.equal(negotiateLocale("zh-Hans-CN", ["en", "zh-TW", "zh-CN"], "en"), "zh-CN");
    assert.equal(negotiateLocale("zh-Hant", ["en", "zh-CN", "zh-TW"], "en"), "zh-TW");
    assert.equal(negotiateLocale("zh_HK.UTF-8", ["en", "zh-CN", "zh-Hant"], "en"), "zh-Hant");
    assert.equal(negotiateLocale("en_US.UTF-8", ["en", "fr"], "en"), "en");
    assert.equal(
      negotiateLocale(["system", "auto", "C.UTF-8", "fr_CA.UTF-8"], ["en", "fr"], "en"),
      "fr",
    );

    // External `locales/` catalog + Rust `#[draki_model]` reactive locale binding + dead-branch pruning
    withTempDir("external-model-usei18n", (dir) => {
      writeText(
        dir,
        "locales/en.json",
        JSON.stringify({
          title: "Draki Studio",
          shared: "Universal Brand",
          welcome: "Welcome, {user}!",
        }),
      );
      writeText(
        dir,
        "locales/zh-CN.yml",
        'title: "Draki 工作台"\nwelcome: "欢迎，{user}！"\n',
      );
      writeText(dir, "locales/zh-Hans-CN.toml", 'welcome = "欢迎回来，{user}！"\n');
      writeText(
        dir,
        "locales/ar.json",
        JSON.stringify({
          title: "استوديو دراكي",
          welcome: "مرحباً، {user}!",
        }),
      );

      const catalog = defineI18n({
        projectDir: dir,
        defaultLocale: "en",
        allowPartialLocales: true,
        directionOverrides: { "ar-x-ltr": "ltr" },
      });

      assert.equal(resolveCatalogDirection(catalog, "ar-EG"), "rtl");
      assert.equal(resolveCatalogDirection(catalog, "ar-x-ltr"), "ltr");

      const model = createContractModelProxy<{
        readonly locale: StrExpr;
        readonly nextLocale: StrExpr;
        readonly user: StrExpr;
      }>({
        fields: {
          locale: "str",
          nextLocale: "str",
          user: "str",
        },
      });
      const setRustLocale = createContractAction<[locale: string | StrExpr]>("SetLocale", {
        payload: true,
      });

      const lowered = runWithEvalContext({ sourceBaseDir: dir }, () => {
        const i18n = useI18n(catalog, {
          locale: model.locale,
          onSetLocale: (loc) => setRustLocale(loc) as unknown as EventHandler,
        });

        // `"shared"` falls back to `"Universal Brand"` in every locale -> pruned to a single literal_string!
        const sharedNode = validateAndLowerNode(<Text>{i18n.t("shared")}</Text>);
        assert.deepEqual(sharedNode.children[0], {
          kind: "expr",
          expr: { kind: "literal_string", value: "Universal Brand" },
        });

        return validateAndLowerNode(
          <Column data-dir={i18n.dir}>
            <Text>{i18n.t("title")}</Text>
            <Trans i18n={i18n} id="welcome" values={{ user: model.user }} />
            <Text>{i18n.dir}</Text>
            <Button onClick={i18n.setLocale("zh_cn")}>Switch Static</Button>
            <Button onClick={i18n.setLocale(model.nextLocale)}>Switch Dynamic</Button>
          </Column>,
        );
      });

      const children = childNodes(lowered.children);
      const titleNode = children[0]!;
      const welcomeNode = children[1]!;
      const dirNode = children[2]!;

      // `zh-Hans-CN` resolves `"title"` via `buildExtendedLookupChain` (`zh-Hans-CN -> zh-Hans -> zh-CN`)!
      assert.equal(
        evalTextNode(titleNode, { locale: "zh-Hans-CN", user: "Ada" }),
        "Draki 工作台",
      );
      assert.equal(evalTextNode(titleNode, { locale: "zh-CN", user: "Ada" }), "Draki 工作台");
      assert.equal(evalTextNode(titleNode, { locale: "ar", user: "Ada" }), "استوديو دراكي");
      assert.equal(evalTextNode(titleNode, { locale: "en", user: "Ada" }), "Draki Studio");

      assert.equal(
        evalTextNode(welcomeNode, { locale: "zh-Hans-CN", user: "Ada" }),
        "欢迎回来，Ada！",
      );
      assert.equal(evalTextNode(welcomeNode, { locale: "zh-CN", user: "Ada" }), "欢迎，Ada！");

      // RTL detection in lowered `i18n.dir` IR expression handles RTL languages, explicit LTR scripts, and overrides!
      assert.equal(evalTextNode(dirNode, { locale: "ar" }), "rtl");
      assert.equal(evalTextNode(dirNode, { locale: "ar-SA" }), "rtl");
      assert.equal(evalTextNode(dirNode, { locale: "he" }), "rtl");
      assert.equal(evalTextNode(dirNode, { locale: "fa" }), "rtl");
      assert.equal(evalTextNode(dirNode, { locale: "ur" }), "rtl");
      assert.equal(evalTextNode(dirNode, { locale: "ku-Arab" }), "rtl");
      assert.equal(evalTextNode(dirNode, { locale: "ar-Latn" }), "ltr");
      assert.equal(evalTextNode(dirNode, { locale: "ar-x-ltr" }), "ltr");
      assert.equal(evalTextNode(dirNode, { locale: "en-AR" }), "ltr");

      // Dead-branch pruning check when only 1 of 4 locales differs from defaultLocale
      const sparseCat = defineCatalog(
        {
          en: { label: "Same" },
          ar: {},
          fr: { label: "Différent" },
          "zh-CN": {},
        },
        { defaultLocale: "en", allowPartialLocales: true },
      );
      runWithEvalContext({ sourceBaseDir: dir }, () => {
        const sparseI18n = useI18n(sparseCat, { locale: model.locale });
        const node = validateAndLowerNode(<Text>{sparseI18n.t("label")}</Text>);
        const firstChild = node.children[0];
        assert.equal(firstChild?.kind, "expr");
        if (firstChild?.kind === "expr") {
          assert.equal(
            countSelectStrOps(firstChild.expr),
            1,
            "unchanged partial locales before and after changed locales must all be pruned",
          );
        }
      });

      // I18nProvider works seamlessly with external catalog + model.locale
      const providerTree = runWithEvalContext({ sourceBaseDir: dir }, () =>
        validateAndLowerNode(
          <I18nProvider catalog={catalog} locale={model.locale}>
            <Trans id="title" />
          </I18nProvider>,
        ),
      );
      assert.equal(evalTextNode(providerTree, { locale: "zh-CN" }), "Draki 工作台");
    });
  });
});
