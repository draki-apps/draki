import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test, type TestContext } from "node:test";
import {
  Button,
  Column,
  Container,
  Row,
  Show,
  StaticEvalError,
  Text,
  createContractModelProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type AppIrTree,
  type IrDocument,
  type IrNode,
  type NumExpr,
  type RustContractSpec,
  type StrExpr,
} from "@draki/core";
import { formatRustCode as formatGpuiRust, generateGpuiAppRs } from "../../gpui-core/src/index.ts";
import { formatRustCode as formatIcedRust, generateAppRouterRs } from "../../iced-core/src/index.ts";
import { createStylePlugin } from "../../tailwind/src/index.ts";
import { escapeRustStringLiteral } from "../src/catalog.ts";
import {
  I18nProvider,
  Trans,
  buildFallbackChain,
  canonicalizeLocale,
  cldrPluralCategory,
  defineCatalog,
  emitRustCatalogBootstrap,
  extractPlaceholders,
  formatIcuStatic,
  getDefaultDirection,
  resolveCatalogDirection,
  useI18n,
  useI18nContext,
  validateCatalogs,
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

function buildSinglePageTree(doc: IrDocument, contract?: RustContractSpec): AppIrTree {
  return {
    appDir: "/tmp/i18n-app/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: doc.source,
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: [],
        ...(contract ? { contract } : {}),
        ir: doc,
      },
    ],
  };
}

function collectNodesByTag(node: IrNode, tag: string, out: IrNode[] = []): IrNode[] {
  if (node.tag === tag) out.push(node);
  for (const child of node.children) {
    if (child.kind === "node") collectNodesByTag(child.node, tag, out);
  }
  return out;
}

function extractBindingIr(expr: unknown): import("@draki/core").IrExpr {
  const binding = (expr as Record<symbol, unknown>)[Symbol.for("draki.binding")] as
    | { kind?: string; expr?: import("@draki/core").IrExpr }
    | undefined;
  assert.equal(binding?.kind, "expr");
  assert.ok(binding?.expr);
  return binding.expr;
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
          throw new Error(`Unhandled op ${expr.op}`);
      }
    }
    default:
      throw new Error(`Unhandled expr kind ${expr.kind}`);
  }
}

const APP_CATALOG = defineCatalog(
  {
    en: {
      app: { title: "Draki Studio" },
      nav: { home: "Home", settings: "Settings" },
      greeting: "Hello, {name}!",
      files:
        "{count, plural, zero {No files for {name}} one {# file for {name}} other {# files for {name}}}",
      roleLabel: "{role, select, admin {Administrator} editor {Editor} other {Guest}}",
      escaped: "Use {{key}} syntax",
    },
    "zh-Hans": {
      app: { title: "Draki 工作台" },
      nav: { home: "首页", settings: "设置" },
      greeting: "你好，{name}！",
      files: "{name} 有 {count} 个文件",
      roleLabel: "{role, select, admin {管理员} editor {编辑} other {访客}}",
      escaped: "使用 {{key}} 语法",
    },
    ar: {
      app: { title: "استوديو دراكي" },
      nav: { home: "الرئيسية", settings: "الإعدادات" },
      greeting: "مرحباً، {name}!",
      files:
        "{count, plural, zero {لا ملفات لـ {name}} one {ملف واحد لـ {name}} two {ملفان لـ {name}} other {# ملف لـ {name}}}",
      roleLabel: "{role, select, admin {مدير} editor {محرر} other {ضيف}}",
      escaped: "استخدم صيغة {{key}}",
    },
  },
  { defaultLocale: "en" },
);

describe("@draki/i18n compile-time catalog, BCP-47, ICU, and validation", () => {
  test("canonicalizes BCP-47 locales, fallback chains, RTL detection, CLDR plurals, and ICU formatting", () => {
    assert.equal(canonicalizeLocale("zh_hant_tw"), "zh-Hant-TW");
    assert.equal(canonicalizeLocale("en_US"), "en-US");
    assert.equal(canonicalizeLocale("ES_419"), "es-419");

    assert.deepEqual(buildFallbackChain("zh_hant_tw", "en"), [
      "zh-Hant-TW",
      "zh-Hant",
      "zh",
      "en",
    ]);
    assert.deepEqual(buildFallbackChain("en-x-custom"), ["en-x-custom", "en"]);
    assert.equal(canonicalizeLocale("en-x-1"), "en-x-1");
    assert.deepEqual(buildFallbackChain("en-x-a-b"), ["en-x-a-b", "en-x-a", "en"]);
    for (const badTag of ["en-u-x-foo", "en-a-b-c", "en-x"]) {
      assert.throws(
        () => canonicalizeLocale(badTag),
        (err: unknown) => err instanceof StaticEvalError && err.message.includes("Invalid BCP-47"),
      );
    }

    assert.equal(getDefaultDirection("en-US"), "ltr");
    assert.equal(getDefaultDirection("zh-Hans"), "ltr");
    assert.equal(getDefaultDirection("ku-arab"), "rtl");
    for (const rtl of ["ar", "ar-SA", "he", "fa", "ur", "ps", "sd", "yi", "ug", "dv"]) {
      assert.equal(getDefaultDirection(rtl), "rtl", `${rtl} must be RTL`);
    }

    assert.equal(cldrPluralCategory("en", 0), "other");
    assert.equal(cldrPluralCategory("en", 1), "one");
    assert.equal(cldrPluralCategory("en", -1), "one");
    assert.equal(cldrPluralCategory("en", Number.NaN), "other");
    assert.equal(cldrPluralCategory("zh-Hans", 1), "other");
    assert.equal(cldrPluralCategory("ja", 2), "other");
    assert.equal(cldrPluralCategory("ko", 0), "other");
    assert.equal(cldrPluralCategory("fr", 0), "one");
    assert.equal(cldrPluralCategory("fr", 1), "one");
    assert.equal(cldrPluralCategory("fr", 2), "other");
    assert.equal(cldrPluralCategory("ru", 1), "one");
    assert.equal(cldrPluralCategory("ru", 3), "few");
    assert.equal(cldrPluralCategory("ru", 11), "many");
    assert.equal(cldrPluralCategory("ru", 21), "one");
    assert.equal(cldrPluralCategory("ru", 1.5), "other");
    assert.equal(cldrPluralCategory("pl", 1), "one");
    assert.equal(cldrPluralCategory("pl", 3), "few");
    assert.equal(cldrPluralCategory("pl", 21), "many");
    assert.equal(cldrPluralCategory("ar", 0), "zero");
    assert.equal(cldrPluralCategory("ar", 1), "one");
    assert.equal(cldrPluralCategory("ar", 2), "two");
    assert.equal(cldrPluralCategory("ar", 7), "few");
    assert.equal(cldrPluralCategory("ar", 25), "many");
    assert.equal(cldrPluralCategory("ar", 100), "other");
    assert.equal(cldrPluralCategory("ar", 103), "few");
    assert.equal(cldrPluralCategory("ar", 115), "many");

    // Static ICU formatting including offset, exact matches, escaped `\#`, missing & non-numeric args
    assert.equal(
      formatIcuStatic("en", APP_CATALOG.messages.en.files, { count: 0, name: "Ada" }),
      "No files for Ada",
    );
    assert.equal(
      formatIcuStatic("en", APP_CATALOG.messages.en.files, { count: 1, name: "Ada" }),
      "1 file for Ada",
    );
    assert.equal(
      formatIcuStatic("en", APP_CATALOG.messages.en.files, { count: 4, name: "Ada" }),
      "4 files for Ada",
    );
    assert.equal(
      formatIcuStatic("en", APP_CATALOG.messages.en.files, { count: "bad" }),
      "# files for {name}",
    );
    assert.equal(
      formatIcuStatic(
        "en",
        "{count, plural, offset:1 =0 {None} =1 {{name} only} one {{name} + \\# # other} other {{name} + # others}}",
        { count: 2, name: "Ada" },
      ),
      "Ada + # 1 other",
    );
    assert.equal(
      formatIcuStatic("ar", APP_CATALOG.messages.ar.files, { count: 2, name: "أدا" }),
      "ملفان لـ أدا",
    );
    assert.equal(
      formatIcuStatic("en", APP_CATALOG.messages.en.roleLabel, { role: "editor" }),
      "Editor",
    );
    assert.equal(
      formatIcuStatic("en", APP_CATALOG.messages.en.roleLabel, { role: "unknown" }),
      "Guest",
    );
    assert.equal(formatIcuStatic("en", APP_CATALOG.messages.en.escaped), "Use {key} syntax");
    assert.equal(
      formatIcuStatic("en", "{role, select, other {open {{}}", { role: "x" }),
      "open {",
    );
    assert.equal(
      formatIcuStatic("en", "{role, select, other {close }} here}}", { role: "x" }),
      "close } here",
    );
    assert.equal(
      formatIcuStatic("en", "{role, select, a {close }} here} other {x}}", { role: "a" }),
      "close } here",
    );
    assert.equal(
      formatIcuStatic("en", "{count, plural, other {path\\\\#}}", { count: 7 }),
      "path\\7",
    );
    // Escaped braces wrapping ICU blocks and inside nested plural/select branches (parity with Rust).
    assert.equal(
      formatIcuStatic("en", "{{ {a, select, x {hi} other {lo}} }}", { a: "x" }),
      "{ hi }",
    );
    assert.equal(
      formatIcuStatic("en", "{{ {a, select, x {hi} other {lo}} }}", { a: "y" }),
      "{ lo }",
    );
    assert.equal(
      formatIcuStatic("en", "{{ {a, select, x {hi} other {lo}}}}", { a: "x" }),
      "{ hi}",
    );
    assert.equal(
      formatIcuStatic("en", "{{ {a, select, x {hi} other {lo}}}}", { a: "y" }),
      "{ lo}",
    );
    assert.equal(
      formatIcuStatic("en", "{{ {n, plural, one {# item} other {# items}} }}", { n: 1 }),
      "{ 1 item }",
    );
    assert.equal(
      formatIcuStatic("en", "{{ {n, plural, one {# item} other {# items}}}}", { n: 3 }),
      "{ 3 items}",
    );
    assert.equal(
      formatIcuStatic(
        "en",
        "{n, plural, one {{{ {r, select, a {A #} other {B #}} }}} other {{{ # }}}}",
        { n: 1, r: "a" },
      ),
      "{ A 1 }",
    );
    assert.equal(
      formatIcuStatic(
        "en",
        "{n, plural, one {{{ {r, select, a {A #} other {B #}} }}} other {{{ # }}}}",
        { n: 5, r: "a" },
      ),
      "{ 5 }",
    );
    assert.equal(
      formatIcuStatic(
        "en",
        "{{ {n, plural, one {{{ {r, select, a {A #} other {B #}} }}} other {{{ # }}}} }}",
        { n: 1, r: "b" },
      ),
      "{ { B 1 } }",
    );
    assert.equal(
      formatIcuStatic(
        "en",
        "{{ {n, plural, one {{{ {r, select, a {A #} other {B #}} }}} other {{{ # }}}} }}",
        { n: 4, r: "b" },
      ),
      "{ { 4 } }",
    );
    assert.equal(
      formatIcuStatic("en", "{{foo}} {role, select, other {close }} here}}", { role: "x" }),
      "{foo} close } here",
    );
    assert.equal(
      formatIcuStatic("en", "{{{{ {a, select, x {hi} other {lo}} }}}}", { a: "x" }),
      "{{ hi }}",
    );
    assert.equal(
      formatIcuStatic(
        "en",
        "{{ {a, select, x {hi} other {lo}} }} {{ {b, select, y {1} other {2}} }}",
        { a: "x", b: "z" },
      ),
      "{ hi } { 2 }",
    );
    // Lookahead separates local `{{` from enclosing `{{` across sibling branches.
    assert.equal(formatIcuStatic("en", "{{ {n, plural, one {a}}} other {b}}", { n: 1 }), "{ a}");
    assert.equal(formatIcuStatic("en", "{{ {n, plural, one {a}}} other {b}}", { n: 2 }), "{ b");
    assert.equal(
      formatIcuStatic("en", "{{ {n, plural, one {a}}} other {open {{}} }}", { n: 1 }),
      "{ a} }",
    );
    assert.equal(
      formatIcuStatic("en", "{{ {n, plural, one {a}}} other {open {{}} }}", { n: 2 }),
      "{ open { }",
    );
    assert.equal(
      formatIcuStatic("en", "{{ {role, select, a {x}} } other {y}}", { role: "a" }),
      "{ x} ",
    );
    assert.equal(
      formatIcuStatic("en", "{{ {role, select, a {x}} } other {y}}", { role: "other" }),
      "{ y",
    );
    assert.deepEqual([...extractPlaceholders(APP_CATALOG.messages.en.files)].sort(), [
      "count",
      "name",
    ]);
  });

  test("flattens nested dictionaries and throws exact StaticEvalError diagnostics on invalid catalogs", () => {
    assert.deepEqual(APP_CATALOG.locales, ["en", "zh-Hans", "ar"]);
    assert.equal(APP_CATALOG.defaultLocale, "en");
    assert.ok(APP_CATALOG.keys.includes("nav.home"));
    assert.ok(APP_CATALOG.keys.includes("app.title"));
    assert.equal(APP_CATALOG.messages["zh-Hans"]["nav.home"], "首页");

    // Re-validating a CatalogDefinition succeeds, and direction overrides inherit across BCP-47 fallback chains.
    validateCatalogs(APP_CATALOG);
    assert.equal(resolveCatalogDirection(APP_CATALOG, "ar"), "rtl");
    assert.equal(resolveCatalogDirection(APP_CATALOG, "ar-SA"), "rtl");
    assert.equal(resolveCatalogDirection(APP_CATALOG, "ar", { ar: "ltr" }), "ltr");
    assert.equal(resolveCatalogDirection(APP_CATALOG, "ar-SA", { ar: "ltr" }), "ltr");
    assert.equal(
      resolveCatalogDirection(APP_CATALOG, "ar-SA", { ar: "ltr", "ar-SA": "rtl" }),
      "rtl",
    );

    // Empty catalogs
    assert.throws(
      () => defineCatalog({}),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes("at least one locale"),
    );

    // Missing key across locales
    assert.throws(
      () =>
        validateCatalogs({
          en: { nav: { home: "Home", about: "About" } },
          fr: { nav: { home: "Accueil" } },
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('Locale "fr"') &&
        err.message.includes("nav.about"),
    );

    // Duplicate flattened key collision
    assert.throws(
      () =>
        defineCatalog({
          en: { "a.b": "flat", a: { b: "nested" } },
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('Duplicate flattened i18n key "a.b"'),
    );

    // Non-string leaf value
    assert.throws(
      () => defineCatalog({ en: { bad: 123 as unknown as string } }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('Invalid message value for key "bad"'),
    );

    // Invalid BCP-47 locale tag
    assert.throws(
      () => defineCatalog({ "en--bad": { hello: "Hello" } }),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes("Invalid BCP-47 locale"),
    );

    // Duplicate locale after canonicalization
    assert.throws(
      () => defineCatalog({ en_US: { hello: "Hello" }, "en-US": { hello: "Hi" } }),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes('canonicalizes to "en-US"'),
    );

    // Unknown defaultLocale & invalid directionOverrides
    assert.throws(
      () => defineCatalog({ en: { ok: "OK" } }, { defaultLocale: "fr" as never }),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes('Default locale "fr"'),
    );
    assert.throws(
      () => defineCatalog({ en: { ok: "OK" } }, { directionOverrides: { en: "ttb" as never } }),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes('Invalid direction override "ttb"'),
    );

    // Placeholder mismatch between locales
    assert.throws(
      () =>
        defineCatalog({
          en: { welcome: "Hello, {name}!" },
          "zh-Hans": { welcome: "你好，{user}！" },
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('Placeholder mismatch for key "welcome"') &&
        err.message.includes("{name}") &&
        err.message.includes("{user}"),
    );

    // C1 control character (\u0085) in key segment is rejected (parity with Rust char::is_control).
    assert.throws(
      () => defineCatalog({ en: { "bad\u0085key": "value" } }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('Invalid message key segment "bad\u0085key"'),
    );

    // Malformed ICU templates
    const hugeDigits = `1${"0".repeat(349)}`;
    for (const [badTpl, expectedFragment] of [
      ["{count, plural, one {# item}}", 'must contain an "other" branch'],
      ["{role, select, admin {A}}", 'must contain an "other" branch'],
      ["Hello {unclosed", 'expected "}" or ","'],
      ["Stray } brace", 'unmatched closing brace "}"'],
      ["{{ {a, select, x {hi} other {lo}} }", 'unmatched closing brace "}"'],
      ["{x, number, currency}", 'unsupported ICU formatter kind "number"'],
      [`{count, plural, =${hugeDigits} {huge} other {#}}`, "invalid numeric literal"],
      [`{count, plural, offset:${hugeDigits} other {#}}`, "invalid numeric literal"],
    ] as const) {
      assert.throws(
        () => defineCatalog({ en: { bad: badTpl } }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes(expectedFragment),
      );
    }
  });

  test("emits rustfmt-valid Rust catalog bootstrap handling quotes, raw delimiters, control chars, and direction overrides", (t) => {
    const customCatalog = defineCatalog(
      {
        en: {
          title: 'Quoted "Draki" Studio "#\b\f\x1b',
          greeting: "Hello, {name}!",
        },
        ar: {
          title: "استوديو دراكي",
          greeting: "مرحباً، {name}!",
        },
      },
      { defaultLocale: "en", directionOverrides: { ar: "rtl", en: "ltr" } },
    );

    const rustCode = emitRustCatalogBootstrap(customCatalog, {
      registerFnName: "register_app_i18n",
      pluginFnName: "build_app_i18n_plugin",
    });
    assertValidRustSyntax(rustCode, "emitRustCatalogBootstrap", t);
    assert.match(rustCode, /pub fn register_app_i18n\(/);
    assert.match(rustCode, /engine\.load_catalog_json\("en",/);
    assert.match(rustCode, /engine\.load_catalog_json\("ar",/);
    assert.match(
      rustCode,
      /engine\.set_direction_override\("ar", draki_plugin_i18n::TextDirection::Rtl\)/,
    );
    assert.match(
      rustCode,
      /engine\.set_direction_override\("en", draki_plugin_i18n::TextDirection::Ltr\)/,
    );
    assert.match(rustCode, /pub fn build_app_i18n_plugin\(\)/);
    assert.match(rustCode, /I18nEngine::new\("en"\)/);
    // Ensure control chars did not emit invalid Rust `\b` / `\f` escapes (JSON escaped them as \\u0008 / \\u000c).
    assert.ok(!rustCode.includes("\\x1b"));

    // Escape all 9 rustc-denied BiDi control characters and lone UTF-16 surrogates cleanly.
    const bidi = "\u202a\u202b\u202c\u202d\u202e\u2066\u2067\u2068\u2069";
    assert.equal(
      escapeRustStringLiteral(bidi),
      '"\\u{202a}\\u{202b}\\u{202c}\\u{202d}\\u{202e}\\u{2066}\\u{2067}\\u{2068}\\u{2069}"',
    );
    assert.equal(escapeRustStringLiteral("\uD800"), '"\\u{fffd}"');
    assert.equal(escapeRustStringLiteral("\uD800a"), '"\\u{fffd}a"');
    assert.equal(escapeRustStringLiteral("\uDC00"), '"\\u{fffd}"');
    assert.equal(escapeRustStringLiteral("🚀"), '"🚀"');
    assert.equal(escapeRustStringLiteral("\uD800🚀"), '"\\u{fffd}🚀"');
    assert.equal(escapeRustStringLiteral("\x01\x7f"), '"\\u{01}\\u{7f}"');

    const bidiCatalog = defineCatalog({
      ar: { dirLabel: `prefix${bidi}suffix` },
    });
    const bidiRust = emitRustCatalogBootstrap(bidiCatalog);
    assertValidRustSyntax(bidiRust, "emitRustCatalogBootstrap BiDi", t);
    assert.ok(
      bidiRust.includes(
        "\\u{202a}\\u{202b}\\u{202c}\\u{202d}\\u{202e}\\u{2066}\\u{2067}\\u{2068}\\u{2069}",
      ),
    );
    assert.ok(!/[\u202a-\u202e\u2066-\u2069]/.test(bidiRust));

    assert.throws(
      () => emitRustCatalogBootstrap(customCatalog, { registerFnName: "Bad-Ident!" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('Invalid Rust function identifier "Bad-Ident!"'),
    );
    assert.throws(
      () => emitRustCatalogBootstrap(customCatalog, { pluginFnName: "1bad" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('Invalid Rust function identifier "1bad"'),
    );
    for (const kw of ["_", "match", "type", "fn"]) {
      assert.throws(
        () => emitRustCatalogBootstrap(customCatalog, { registerFnName: kw }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes(`Invalid Rust function identifier "${kw}"`),
      );
    }
  });

  test("handles partial catalogs, single-locale catalogs, directionOverrides, dynamic plural guards, and fluent StrExpr chaining", (t) => {
    const partialCatalog = defineCatalog(
      {
        en: {
          nav: { home: "Home", settings: "Settings" },
          offsetMsg: "{count, plural, offset:1 =0 {Zero} one {# other} other {# others}}",
        },
        "zh-Hant": { nav: { home: "首頁" } },
        "zh-Hant-TW": { nav: { home: "工作區首頁" } },
      },
      {
        defaultLocale: "en",
        allowPartialLocales: true,
        directionOverrides: { en: "rtl" },
      },
    );

    const singleCatalog = defineCatalog({
      en: { label: "Only English", raw: 'Contains "# raw quote' },
    });
    const singleBootstrap = emitRustCatalogBootstrap(singleCatalog);
    assertValidRustSyntax(singleBootstrap, "singleCatalog bootstrap", t);
    assert.match(singleBootstrap, /engine\.load_catalog_json\("en",/);
    assert.ok(singleBootstrap.includes('Contains \\\\\\"# raw quote'));

    const doc: IrDocument = runWithEvalContext({}, (ctx) => {
      const i18n = useI18n(partialCatalog, { stateName: "lang" });
      const single = useI18n(singleCatalog, { stateName: "singleLang" });
      const [count] = useUiState(2, "count");
      const [flag] = useUiState(true, "flag");
      const [, setOut] = useUiState("", "out");

      // Illegal JS coercion on symbolic translation fails with exact coercion diagnostic.
      const homeExpr = i18n.t("nav.home");
      assert.throws(
        () => `${homeExpr}`,
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("Illegal compile-time JS coercion"),
      );

      // Invalid inputs fail with specific messages.
      assert.throws(
        () => i18n.t("" as never),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("requires a non-empty static translation key"),
      );
      assert.throws(
        () => i18n.setLocale("bad--tag"),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('Invalid BCP-47 locale "bad--tag"'),
      );
      assert.throws(
        () => i18n.cycleLocale([]),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("requires at least one locale"),
      );
      assert.throws(
        () => i18n.tDynamic("k", setOut, { "bad:name": count }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('Invalid i18n.tDynamic() parameter name "bad:name"'),
      );
      // Dynamic NumExpr + non-zero offset + `#` fails fast instead of emitting unsubtracted `#`.
      assert.throws(
        () => i18n.t("offsetMsg", { count }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("offset:1") &&
          err.message.includes("i18n.tDynamic"),
      );
      // Static number with offset folds accurately at compile time.
      const foldedOffset = i18n.t("offsetMsg", { count: 3 });

      // Invalid directionOverrides in useI18n and multiline static tDynamic args fail fast.
      assert.throws(
        () => useI18n(partialCatalog, { directionOverrides: { en: "ttb" as never } }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes('Invalid direction override "ttb"'),
      );
      assert.throws(
        () => i18n.tDynamic("dyn", setOut, { note: "line1\nline2" }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("multiline static values"),
      );

      // Modulo-dependent dynamic plural locales (`ar` few/many, `ru`, `pl`) fail fast with guidance to tDynamic,
      // while static numbers fold accurately; StrExpr in plural fails fast; BoolExpr in select wraps with str_fmt;
      // zero branch takes priority over French `one` at 0; blank/boolean static plural args fall back to `other`.
      const moduloCatalog = defineCatalog(
        {
          en: {
            items: "{count, plural, zero {None} one {# item} other {# items}}",
            flagSelect: "{flag, select, true {Enabled} other {Disabled}}",
            nested:
              "{a, plural, offset:1 one {{b, plural, one {# inner} other {# inners}}} other {many}}",
          },
          fr: {
            items: "{count, plural, one {# article} zero {Aucun} other {# articles}}",
            flagSelect: "{flag, select, true {Actif} other {Inactif}}",
            nested:
              "{a, plural, offset:1 one {{b, plural, one {#} other {#}}} other {plusieurs}}",
          },
          ru: {
            items: "{count, plural, one {# файл} few {# файла} many {# файлов} other {#}}",
            flagSelect: "{flag, select, true {Вкл} other {Выкл}}",
            nested: "{a, plural, other {{b, plural, other {#}}}}",
          },
        },
        { defaultLocale: "en" },
      );
      const modI18n = useI18n(moduloCatalog, { stateName: "modLocale" });
      const [strVal] = useUiState("hello", "strVal");
      assert.throws(
        () => modI18n.t("items", { count }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("requires modulo CLDR rules") &&
          err.message.includes("i18n.tDynamic"),
      );
      assert.throws(
        () => i18n.t("offsetMsg", { count: strVal as unknown as NumExpr }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("requires a numeric parameter"),
      );
      // Static folding of modulo rules and non-numeric boolean/blank static coercion.
      assert.equal(
        evalIr(extractBindingIr(modI18n.t("items", { count: 21 })), { mod_locale: "ru" }),
        "21 файл",
      );
      assert.equal(
        evalIr(extractBindingIr(modI18n.t("items", { count: 22 })), { mod_locale: "ru" }),
        "22 файла",
      );
      assert.equal(
        evalIr(extractBindingIr(modI18n.t("items", { count: 25 })), { mod_locale: "ru" }),
        "25 файлов",
      );
      assert.equal(
        evalIr(extractBindingIr(modI18n.t("items", { count: 0 })), { mod_locale: "fr" }),
        "Aucun",
      );
      assert.equal(
        evalIr(extractBindingIr(modI18n.t("items", { count: 1 })), { mod_locale: "fr" }),
        "1 article",
      );
      assert.equal(
        evalIr(extractBindingIr(modI18n.t("items", { count: true })), { mod_locale: "en" }),
        "# items",
      );
      assert.equal(
        evalIr(extractBindingIr(modI18n.t("items", { count: "   " })), { mod_locale: "en" }),
        "# items",
      );
      // Nested plural `#` belongs to inner `b`, not outer `a` with offset:1.
      const nestedExpr = modI18n.t("nested", { a: count, b: 1 });
      const boolSelectExpr = modI18n.t("flagSelect", { flag });

      const raw = (
        <Column>
          <Text>{i18n.t("nav.settings")}</Text>
          <Text>{homeExpr.toUpper()}</Text>
          <Text>{single.t("label").concat("!")}</Text>
          <Text>{foldedOffset}</Text>
          <Text>{boolSelectExpr}</Text>
          <Text>{nestedExpr}</Text>
          {i18n.isRtl.branch(<Text>RTL Override Active</Text>, <Text>LTR</Text>)}
          <Button onClick={i18n.removeOverride("en", "nav.home")}>Remove Override</Button>
          <Button onClick={i18n.clearOverrides()}>Clear All Overrides</Button>
          <Button onClick={i18n.tDynamic("dyn", setOut, { enabled: flag })}>Resolve Bool</Button>
        </Column>
      );
      return {
        version: 1,
        kind: "page",
        source: "app/partial/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(raw),
      };
    });

    // Verify canonical IR directly: nav.settings fallback, folded offset, isRtl override, clearOverrides([])
    const textNodes = collectNodesByTag(doc.root, "Text");
    const settingsJson = JSON.stringify(textNodes[0]?.children[0]);
    assert.ok(
      settingsJson.includes('"Settings"'),
      "partial locale fallback for nav.settings must resolve to default Settings",
    );
    const upperChild = textNodes[1]?.children[0];
    assert.equal(upperChild?.kind, "expr");
    assert.equal(upperChild.expr.kind, "op_call");
    assert.equal(upperChild.expr.op, "str_to_upper");

    const singleConcatChild = textNodes[2]?.children[0];
    assert.equal(singleConcatChild?.kind, "expr");
    assert.deepEqual(singleConcatChild.expr, {
      kind: "op_call",
      op: "str_concat",
      args: [
        { kind: "literal_string", value: "Only English" },
        { kind: "literal_string", value: "!" },
      ],
    });

    const offsetJson = JSON.stringify(textNodes[3]?.children[0]);
    assert.ok(offsetJson.includes('"2 others"'), "static offset:1 count=3 must fold to '2 others'");

    const showNodes = collectNodesByTag(doc.root, "Show");
    assert.equal(showNodes.length, 1);
    const partialShowWhen = showNodes[0]?.props.when;
    assert.equal(partialShowWhen?.kind, "expr");
    assert.equal(evalIr(partialShowWhen.expr, { lang: "en" }), true);
    assert.equal(evalIr(partialShowWhen.expr, { lang: "en-US" }), true);
    assert.equal(evalIr(partialShowWhen.expr, { lang: "ar-SA" }), true);
    assert.equal(evalIr(partialShowWhen.expr, { lang: "zh-Hant" }), false);
    assert.equal(evalIr(partialShowWhen.expr, { lang: "fr" }), false);

    // BoolExpr passed to select must wrap through str_fmt and evaluate accurately across locales.
    const boolSelectChild = textNodes[4]?.children[0];
    assert.equal(boolSelectChild?.kind, "expr");
    assert.ok(
      JSON.stringify(boolSelectChild.expr).includes('"str_fmt"') &&
        JSON.stringify(boolSelectChild.expr).includes('"str_eq"'),
    );
    assert.equal(evalIr(boolSelectChild.expr, { mod_locale: "en", flag: true }), "Enabled");
    assert.equal(evalIr(boolSelectChild.expr, { mod_locale: "en", flag: false }), "Disabled");
    assert.equal(evalIr(boolSelectChild.expr, { mod_locale: "fr", flag: true }), "Actif");
    assert.equal(evalIr(boolSelectChild.expr, { mod_locale: "fr", flag: false }), "Inactif");
    assert.equal(evalIr(boolSelectChild.expr, { mod_locale: "ru", flag: true }), "Вкл");
    assert.equal(evalIr(boolSelectChild.expr, { mod_locale: "ru", flag: false }), "Выкл");

    // Nested plural `#` belongs to inner `b`, not outer `a` with offset:1.
    const nestedChild = textNodes[5]?.children[0];
    assert.equal(nestedChild?.kind, "expr");
    assert.equal(evalIr(nestedChild.expr, { mod_locale: "en", count: 2 }), "1 inner");
    assert.equal(evalIr(nestedChild.expr, { mod_locale: "en", count: 5 }), "many");
    assert.equal(evalIr(nestedChild.expr, { mod_locale: "fr", count: 2 }), "1");
    assert.equal(evalIr(nestedChild.expr, { mod_locale: "fr", count: 5 }), "plusieurs");
    assert.equal(evalIr(nestedChild.expr, { mod_locale: "ru", count: 2 }), "1");

    const buttons = collectNodesByTag(doc.root, "Button");
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "remove_override",
          args: [
            { kind: "string", value: "en" },
            { kind: "string", value: "nav.home" },
          ],
        },
      ],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "clear_overrides",
          args: [],
        },
      ],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "resolve",
          args: [
            { kind: "string", value: "dyn" },
            { kind: "string", value: "enabled:bool" },
            { kind: "state", field: "flag" },
          ],
          target_field: "out",
        },
      ],
    });

    const tree = buildSinglePageTree(doc);
    const icedRust = formatIcedRust(generateAppRouterRs(tree, "/tmp/i18n-partial/iced"));
    const gpuiRust = formatGpuiRust(generateGpuiAppRs(tree, "/tmp/i18n-partial/gpui"));
    assertValidRustSyntax(icedRust, "partial/single iced Rust", t);
    assertValidRustSyntax(gpuiRust, "partial/single gpui Rust", t);
    for (const [label, rs] of [
      ["iced", icedRust],
      ["gpui", gpuiRust],
    ] as const) {
      assert.ok(rs.includes("draki_ops::str_to_upper"), `${label} emits str_to_upper`);
      assert.ok(rs.includes("draki_ops::str_concat"), `${label} emits str_concat`);
      assert.ok(rs.includes('"remove_override"'), `${label} emits remove_override`);
      assert.ok(rs.includes('"clear_overrides"'), `${label} emits clear_overrides`);
      assert.ok(rs.includes("RTL Override Active"), `${label} emits isRtl.branch true child`);
    }
  });
});

describe("@draki/i18n TSX evaluation and Iced + GPUI Rust codegen", () => {
  test("evaluates useI18n, <Trans>, dynamic params, data-dir, setLocale/cycleLocale, and dynamic pluginEffects into canonical IR and compiles cleanly through Iced and GPUI", async (t) => {
    const tailwindPlugin = await createStylePlugin();
    setActiveStylePlugin(tailwindPlugin);
    t.after(() => setActiveStylePlugin(null));

    interface DemoModel {
      readonly username: StrExpr;
      readonly unreadCount: NumExpr;
    }
    const model = createContractModelProxy<DemoModel>({
      fields: {
        username: "str",
        unreadCount: "num",
      },
    });
    const contract: RustContractSpec = {
      rsPath: "/tmp/i18n-app/app/page.rs",
      genTsPath: "/tmp/i18n-app/app/.draki/page.gen.ts",
      structName: "DashboardState",
      messageName: "DashboardMsg",
      enums: [],
      fields: [
        { name: "username", rustType: "String", tsType: "string", autoSet: false, autoToggle: false },
        {
          name: "unread_count",
          rustType: "i32",
          tsType: "number",
          autoSet: false,
          autoToggle: false,
        },
      ],
      methods: [{ name: "refresh", kind: "action", params: [] }],
    };

    const doc: IrDocument = runWithEvalContext({}, (ctx) => {
      const i18n = useI18n(APP_CATALOG, { defaultLocale: "en", stateName: "locale" });
      const [role] = useUiState("admin", "role");
      const [dynamicBanner, setDynamicBanner] = useUiState("", "dynamicBanner");

      useWindowTitle(i18n.t("app.title"));

      assert.throws(
        () => i18n.t("missing.key" as never),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("i18n.tDynamic"),
      );

      const rawTree = (
        <Container
          data-dir={i18n.dir}
          className="w-full p-4 bg-white data-[dir=rtl]:bg-zinc-900"
        >
          <Column className="gap-2">
            <Text>{i18n.t("nav.home")}</Text>
            <Text>{i18n.t("greeting", { name: model.username })}</Text>
            <Trans
              i18n={i18n}
              id="files"
              values={{ count: model.unreadCount, name: model.username }}
              className="text-sm"
            />
            <Text>{i18n.t("roleLabel", { role })}</Text>
            <Text>{i18n.t("greeting", { name: "StaticUser" })}</Text>
            <Show when={i18n.isRtl}>
              <Text>RTL Active</Text>
            </Show>
            <Text>{dynamicBanner}</Text>
            <Row style={{ gap: 6 }}>
              <Button onClick={i18n.setLocale("zh-Hans")}>中文</Button>
              <Button onClick={i18n.setLocale("ar")}>العربية</Button>
              <Button onClick={i18n.cycleLocale()}>Cycle</Button>
              <Button
                onClick={i18n.loadCatalogJson(
                  "ja",
                  JSON.stringify({ banner: "こんにちは、{name}！" }),
                )}
              >
                Load JA
              </Button>
              <Button onClick={i18n.loadCatalogFile("fr", "./locales/fr.json")}>
                Load FR File
              </Button>
              <Button onClick={i18n.setOverride("en", "nav.home", "Workspace Home")}>
                OTA Patch
              </Button>
              <Button onClick={i18n.clearOverrides("en")}>Clear Patch</Button>
              <Button
                onClick={i18n.tDynamic("banner", setDynamicBanner, {
                  name: role,
                  count: 3,
                })}
              >
                Resolve Dynamic
              </Button>
            </Row>
          </Column>
        </Container>
      );

      const root = validateAndLowerNode(rawTree);
      return {
        version: 1,
        kind: "page",
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        window_title: ctx.localStates.windowTitle,
        root,
      };
    });

    // 1. Verify window_title lowers to reactive locale-selected title IR
    assert.equal(doc.window_title?.length, 1);
    const titleChild = doc.window_title?.[0];
    assert.equal(titleChild?.kind, "expr");
    assert.equal(titleChild.expr.kind, "op_call");
    assert.equal(titleChild.expr.op, "select_str");
    assert.ok(JSON.stringify(titleChild.expr).includes("Draki 工作台"));

    // 2. Semantic evaluation over lowered IrExpr validating regional RTL, plural, and select behavior.
    assert.equal(doc.root.tag, "Container");
    assert.equal(doc.root.data_styles?.length, 1);
    const dirRule = doc.root.data_styles?.[0];
    assert.equal(dirRule?.attr, "dir");
    assert.equal(dirRule?.value, "rtl");
    assert.equal(dirRule?.cond.kind, "expr");
    // Regional & script RTL locales must evaluate to "rtl" while LTR locales evaluate to "ltr".
    assert.equal(evalIr(dirRule.cond.expr, { locale: "ar" }), "rtl");
    assert.equal(evalIr(dirRule.cond.expr, { locale: "ar-EG" }), "rtl");
    assert.equal(evalIr(dirRule.cond.expr, { locale: "he-IL" }), "rtl");
    assert.equal(evalIr(dirRule.cond.expr, { locale: "ku-Arab" }), "rtl");
    assert.equal(evalIr(dirRule.cond.expr, { locale: "en" }), "ltr");
    assert.equal(evalIr(dirRule.cond.expr, { locale: "en-AR" }), "ltr");
    assert.equal(evalIr(dirRule.cond.expr, { locale: "zh-Hans" }), "ltr");

    // 3. Verify <Show when={i18n.isRtl}>
    const showNodes = collectNodesByTag(doc.root, "Show");
    assert.equal(showNodes.length, 1);
    const showWhen = showNodes[0]?.props.when;
    assert.ok(showWhen && showWhen.kind === "expr");
    assert.equal(evalIr(showWhen.expr, { locale: "ar-SA" }), true);
    assert.equal(evalIr(showWhen.expr, { locale: "en-US" }), false);

    // 4. Semantically evaluate <Text> / <Trans> IR across locales, plurals, and selects
    const textNodes = collectNodesByTag(doc.root, "Text");
    const greetingChild = textNodes[1]?.children[0];
    assert.ok(greetingChild && greetingChild.kind === "expr");
    assert.equal(
      evalIr(greetingChild.expr, { locale: "en", username: "Ada" }),
      "Hello, Ada!",
    );
    assert.equal(
      evalIr(greetingChild.expr, { locale: "zh-Hans", username: "Ada" }),
      "你好，Ada！",
    );

    const pluralChild = textNodes[2]?.children[0];
    assert.ok(pluralChild && pluralChild.kind === "expr");
    assert.equal(
      evalIr(pluralChild.expr, { locale: "en", unreadCount: 0, username: "Ada" }),
      "No files for Ada",
    );
    assert.equal(
      evalIr(pluralChild.expr, { locale: "en", unreadCount: 1, username: "Ada" }),
      "1 file for Ada",
    );
    assert.equal(
      evalIr(pluralChild.expr, { locale: "en", unreadCount: 5, username: "Ada" }),
      "5 files for Ada",
    );
    assert.equal(
      evalIr(pluralChild.expr, { locale: "ar", unreadCount: 2, username: "أدا" }),
      "ملفان لـ أدا",
    );
    assert.equal(
      evalIr(pluralChild.expr, { locale: "zh-Hans", unreadCount: 3, username: "Ada" }),
      "Ada 有 3 个文件",
    );

    const selectChild = textNodes[3]?.children[0];
    assert.ok(selectChild && selectChild.kind === "expr");
    assert.equal(evalIr(selectChild.expr, { locale: "en", role: "admin" }), "Administrator");
    assert.equal(evalIr(selectChild.expr, { locale: "zh-Hans", role: "editor" }), "编辑");
    assert.equal(evalIr(selectChild.expr, { locale: "ar", role: "other" }), "ضيف");

    const staticFoldIr = JSON.stringify(textNodes[4]?.children[0]);
    assert.ok(staticFoldIr.includes("Hello, StaticUser!") && !staticFoldIr.includes('"str_fmt"'));

    // 5. Verify local state declaration and all 8 action buttons' IR payloads
    const localeDecl = doc.local_states?.find((d) => d.id === "locale");
    assert.deepEqual(localeDecl, { id: "locale", kind: "string", initial: "en" });

    const buttons = collectNodesByTag(doc.root, "Button");
    assert.equal(buttons.length, 8);

    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [
        { op: "set_string", field: "locale", value: "zh-Hans" },
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "set_locale",
          args: [{ kind: "string", value: "zh-Hans" }],
        },
      ],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [
        { op: "set_string", field: "locale", value: "ar" },
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "set_locale",
          args: [{ kind: "string", value: "ar" }],
        },
      ],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_action",
      ops: [
        { op: "cycle_string", field: "locale", options: ["en", "zh-Hans", "ar"] },
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "set_locale",
          args: [{ kind: "state", field: "locale" }],
        },
      ],
    });
    assert.deepEqual(buttons[3]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "load_json",
          args: [
            { kind: "string", value: "ja" },
            { kind: "string", value: JSON.stringify({ banner: "こんにちは、{name}！" }) },
          ],
        },
      ],
    });
    assert.deepEqual(buttons[4]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "load_file",
          args: [
            { kind: "string", value: "fr" },
            { kind: "string", value: "./locales/fr.json" },
          ],
        },
      ],
    });
    assert.deepEqual(buttons[5]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "set_override",
          args: [
            { kind: "string", value: "en" },
            { kind: "string", value: "nav.home" },
            { kind: "string", value: "Workspace Home" },
          ],
        },
      ],
    });
    assert.deepEqual(buttons[6]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "clear_overrides",
          args: [{ kind: "string", value: "en" }],
        },
      ],
    });
    assert.deepEqual(buttons[7]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "i18n",
          command: "resolve",
          args: [
            { kind: "string", value: "banner" },
            { kind: "string", value: "name:str" },
            { kind: "state", field: "role" },
            { kind: "string", value: "count:num" },
            { kind: "number", value: 3 },
          ],
          target_field: "dynamic_banner",
        },
      ],
    });

    // 6. Verify clean compilation through BOTH @draki/iced-core AND @draki/gpui-core
    const tree = buildSinglePageTree(doc, contract);

    const icedRust = formatIcedRust(generateAppRouterRs(tree, "/tmp/i18n-app/out-iced"));
    const gpuiRust = formatGpuiRust(generateGpuiAppRs(tree, "/tmp/i18n-app/out-gpui"));
    assertValidRustSyntax(icedRust, "@draki/iced-core generated Rust", t);
    assertValidRustSyntax(gpuiRust, "@draki/gpui-core generated Rust", t);

    for (const [label, rs] of [
      ["iced", icedRust],
      ["gpui", gpuiRust],
    ] as const) {
      assert.ok(rs.includes("draki_ops::str_eq"), `${label} emits str_eq`);
      assert.ok(rs.includes("draki_ops::select_str"), `${label} emits select_str`);
      assert.ok(rs.includes("draki_ops::str_fmt"), `${label} emits str_fmt`);
      assert.ok(rs.includes("draki_ops::num_eq"), `${label} emits num_eq`);
      assert.ok(rs.includes("PluginResultDynamicBanner(Option<String>)"), `${label} wires tDynamic result`);
      assert.ok(rs.includes("Hello, StaticUser!"), `${label} folds static params`);
      assert.ok(rs.includes("RTL Active"), `${label} emits Show(isRtl) branch`);
      for (const cmd of [
        "set_locale",
        "load_json",
        "load_file",
        "set_override",
        "clear_overrides",
        "resolve",
      ]) {
        assert.match(
          rs,
          new RegExp(`PluginEvent::new\\(\\s*"i18n",\\s*"${cmd}"`),
          `${label} dispatches pluginEffect("i18n", "${cmd}")`,
        );
      }
      // Verify JSON transport via __draki_json_string prevents dynamic newline parameter smuggling.
      assert.match(
        rs,
        /PluginEvent::new\(\s*"i18n",\s*"resolve",\s*format!\(\s*"\{\{\\"key\\":\{\},\\"args\\":\{\{\\"name\\":\{\},\\"count\\":\{\}\}\}\}\}",\s*super::__draki_json_string\("banner"\),\s*super::__draki_json_string\(&self\.role\),\s*3,?\s*\),?\s*\)/,
        `${label} encodes i18n resolve args as JSON via __draki_json_string`,
      );
    }
  });

  test("I18nProvider and useI18nContext flow locale and translations into descendant <Trans> without prop drilling", () => {
    function LocaleControls() {
      const i18n = useI18nContext();
      return (
        <Row>
          <Button onClick={i18n.setLocale("zh-Hans")}>ZH</Button>
          <Text>{i18n.dir}</Text>
        </Row>
      );
    }

    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const root = validateAndLowerNode(
        <I18nProvider catalog={APP_CATALOG}>
          <Column>
            <Trans id="app.title" />
            <Trans id="greeting" values={{ name: "Ada" }} />
            <LocaleControls />
          </Column>
        </I18nProvider>,
      );
      return { ir: root, decls: localStates.decls };
    });

    assert.equal(decls.length, 1);
    assert.equal(decls[0]?.id, "locale");
    const texts = collectNodesByTag(ir, "Text");
    assert.equal(texts.length, 3);
    assert.equal(texts[0]!.children[0]?.kind, "expr");
    assert.equal(
      evalIr(
        (texts[1]!.children[0] as { kind: "expr"; expr: import("@draki/core").IrExpr }).expr,
        { locale: "zh-Hans" },
      ),
      "你好，Ada！",
    );

    // Explicit `i18n` handle prop on I18nProvider also works
    const explicitIr = runWithEvalContext({}, () => {
      const i18n = useI18n(APP_CATALOG, { defaultLocale: "en", stateName: "lang" });
      return validateAndLowerNode(
        <I18nProvider i18n={i18n}>
          <Trans id="nav.home" />
        </I18nProvider>,
      );
    });
    assert.equal(explicitIr.tag, "Text");

    // Missing provider throws StaticEvalError
    assert.throws(
      () => validateAndLowerNode(<Trans id="nav.home" />),
      (err: unknown) => err instanceof StaticEvalError && /I18nProvider/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<LocaleControls />),
      (err: unknown) => err instanceof StaticEvalError && /I18nProvider/.test(err.message),
    );
  });
});
