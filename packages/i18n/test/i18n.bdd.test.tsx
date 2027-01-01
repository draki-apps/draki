/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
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
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type IrDocument,
  type IrExpr,
  type IrNode,
  type NumExpr,
  type RustContractSpec,
  type StrExpr,
} from "@draki/core";
import { formatRustCode as formatGpuiRust, generateGpuiAppRs } from "../../gpui-core/src/index.ts";
import { formatRustCode as formatIcedRust, generateAppRouterRs } from "../../iced-core/src/index.ts";
import {
  Trans,
  buildFallbackChain,
  canonicalizeLocale,
  cldrPluralCategory,
  defineCatalog,
  emitRustCatalogBootstrap,
  formatIcuStatic,
  resolveCatalogDirection,
  useI18n,
  validateCatalogs,
  type CatalogDefinition,
} from "../src/index.ts";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const FEATURE_PATH = resolve(__dirname, "../../../tests/bdd/features/11_i18n_dynamic.feature");
const I18N_BDD_DIR = join(tmpdir(), "i18n-bdd");

function assertValidRustSyntax(code: string, label: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(`rustfmt failed to execute for ${label}: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `${label} failed rustfmt syntax check:\n${res.stderr ?? ""}`);
}

function buildSinglePageTree(doc: IrDocument, contract?: RustContractSpec): AppIrTree {
  return {
    appDir: join(I18N_BDD_DIR, "app"),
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

function evalIr(expr: IrExpr, env: Record<string, string | number | boolean>): string | number | boolean {
  switch (expr.kind) {
    case "literal_string":
    case "literal_number":
    case "literal_bool":
      return expr.value;
    case "state":
      return env[expr.path.join(".")]!;
    case "op_call": {
      const args = expr.args.map((a) => evalIr(a, env));
      switch (expr.op) {
        case "str_eq":
          return args[0] === args[1];
        case "str_contains":
          return String(args[0]).includes(String(args[1]));
        case "str_contains_ci":
          return String(args[0]).toLowerCase().includes(String(args[1]).toLowerCase());
        case "str_starts_with":
          return String(args[0]).startsWith(String(args[1]));
        case "str_matches":
          return new RegExp(String(args[1])).test(String(args[0]));
        case "str_concat":
          return args.map(String).join("");
        case "str_fmt":
          return String(args[0]);
        case "or":
        case "bool_or":
          return Boolean(args[0]) || Boolean(args[1]);
        case "and":
        case "bool_and":
          return Boolean(args[0]) && Boolean(args[1]);
        case "not":
        case "bool_not":
          return !Boolean(args[0]);
        case "select_str":
          return Boolean(args[0]) ? String(args[1]) : String(args[2]);
        case "num_eq":
          return Number(args[0]) === Number(args[1]);
        default:
          throw new Error(`Unsupported op_call in evalIr: ${expr.op}`);
      }
    }
    default:
      throw new Error(`Unsupported IrExpr kind in evalIr: ${expr.kind}`);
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
    },
    "zh-Hans": {
      app: { title: "Draki 工作台" },
      nav: { home: "首页", settings: "设置" },
      greeting: "你好，{name}！",
      files: "{name} 有 {count} 个文件",
      roleLabel: "{role, select, admin {管理员} editor {编辑} other {访客}}",
    },
    ar: {
      app: { title: "استوديو دراكي" },
      nav: { home: "الرئيسية", settings: "الإعدادات" },
      greeting: "مرحباً، {name}!",
      files:
        "{count, plural, zero {لا ملفات لـ {name}} one {ملف واحد لـ {name}} two {ملفان لـ {name}} other {# ملف لـ {name}}}",
      roleLabel: "{role, select, admin {مدير} editor {محرر} other {ضيف}}",
    },
  },
  { defaultLocale: "en" },
);

interface I18nBddWorld {
  rawCatalogInput?: Record<string, Record<string, unknown>>;
  catalog?: CatalogDefinition<string, string>;
  doc?: IrDocument;
  contract?: RustContractSpec;
  pluralTemplate?: string;
  selectTemplate?: string;
  icuSampleOutput?: string;
  partialCatalog?: CatalogDefinition<string, string>;
  canonicalizedLocale?: string;
  activeLocale?: string;
  overrideDoc?: IrDocument;
}

function executeStep(world: I18nBddWorld, step: BddStep): void {
  switch (step.text) {
    case "a multi-locale catalog defined with flat and nested message dictionaries": {
      world.rawCatalogInput = {
        en: {
          greeting: "Hello, {name}!",
          nav: { home: "Home", settings: "Settings" },
        },
        "zh-Hans": {
          greeting: "你好，{name}！",
          nav: { home: "首页", settings: "设置" },
        },
      };
      return;
    }

    case "the catalog is validated via defineCatalog and validateCatalogs": {
      assert.ok(world.rawCatalogInput);
      const defined = defineCatalog(world.rawCatalogInput as never, { defaultLocale: "en" });
      validateCatalogs(defined);
      world.catalog = defined;
      return;
    }

    case 'nested entries like "nav.home" and "nav.settings" are flattened to dot-keys': {
      const cat = world.catalog!;
      assert.ok(cat.keys.includes("nav.home"));
      assert.ok(cat.keys.includes("nav.settings"));
      assert.equal(cat.messages.en?.["nav.home"], "Home");
      assert.equal(cat.messages["zh-Hans"]?.["nav.settings"], "设置");
      return;
    }

    case "missing translation keys across locales raise StaticEvalError": {
      assert.throws(
        () =>
          validateCatalogs({
            en: { nav: { home: "Home", settings: "Settings" } },
            fr: { nav: { home: "Accueil" } },
          }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes('Locale "fr"') &&
          err.message.includes("nav.settings"),
      );
      return;
    }

    case "invalid BCP-47 locale tags and duplicate canonicalized locales raise StaticEvalError": {
      assert.throws(
        () => defineCatalog({ "en--bad": { ok: "OK" } }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("Invalid BCP-47 locale"),
      );
      assert.throws(
        () => defineCatalog({ en_US: { ok: "OK" }, "en-US": { ok: "Okay" } }),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes('canonicalizes to "en-US"'),
      );
      return;
    }

    case "placeholder mismatches between locales raise StaticEvalError": {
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
      return;
    }

    case 'a TSX page using useI18n with "en", "zh-Hans", and "ar" catalogs': {
      world.catalog = APP_CATALOG;
      return;
    }

    case "a root container bound to data-dir={i18n.dir}": {
      world.doc = runWithEvalContext({}, (ctx) => {
        const i18n = useI18n(APP_CATALOG, { defaultLocale: "en", stateName: "locale" });
        const root = validateAndLowerNode(
          <Container data-dir={i18n.dir}>
            <Column>
              <Text>{i18n.t("nav.home")}</Text>
              <Text>{i18n.dir}</Text>
              <Show when={i18n.isRtl}>
                <Text>RTL Active</Text>
              </Show>
              <Row>
                <Button onClick={i18n.setLocale("zh-Hans")}>中文</Button>
                <Button onClick={i18n.setLocale("ar")}>العربية</Button>
                <Button onClick={i18n.cycleLocale()}>Cycle</Button>
              </Row>
            </Column>
          </Container>,
        );
        return {
          version: 1,
          kind: "page",
          source: "app/page.tsx",
          local_states: ctx.localStates.decls,
          root,
        };
      });
      return;
    }

    case 'the user triggers i18n.setLocale("zh-Hans"), i18n.setLocale("ar"), or i18n.cycleLocale()': {
      const buttons = collectNodesByTag(world.doc!.root, "Button");
      assert.equal(buttons.length, 3);
      return;
    }

    case 'each action atomically updates UI locale state and dispatches pluginEffect("i18n", "set_locale", ...)': {
      const buttons = collectNodesByTag(world.doc!.root, "Button");
      // Button 0: setLocale("zh-Hans")
      assert.deepEqual(buttons[0]!.props.on_press, {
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
      // Button 1: setLocale("ar")
      assert.deepEqual(buttons[1]!.props.on_press, {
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
      // Button 2: cycleLocale() updates locale state and dispatches pluginEffect("i18n", "set_locale", [state])
      const cyclePress = buttons[2]!.props.on_press;
      assert.ok(cyclePress && cyclePress.kind === "local_action");
      assert.ok(
        cyclePress.ops.some(
          (op) =>
            "field" in op &&
            op.field === "locale" &&
            (op.op === "cycle_string" || op.op === "set_string" || op.op === "set_string_expr"),
        ),
        `expected locale state mutation op in ${JSON.stringify(cyclePress.ops)}`,
      );
      assert.ok(
        cyclePress.ops.some(
          (op) => op.op === "plugin_effect" && op.plugin === "i18n" && op.command === "set_locale",
        ),
      );
      return;
    }

    case 'i18n.isRtl evaluates to true and i18n.dir resolves to "rtl" for "ar"': {
      const texts = collectNodesByTag(world.doc!.root, "Text");
      const dirChild = texts[1]!.children[0];
      assert.equal(dirChild?.kind, "expr");
      assert.equal(evalIr(dirChild.expr, { locale: "en" }), "ltr");
      assert.equal(evalIr(dirChild.expr, { locale: "zh-Hans" }), "ltr");
      assert.equal(evalIr(dirChild.expr, { locale: "ar" }), "rtl");

      const shows = collectNodesByTag(world.doc!.root, "Show");
      assert.equal(shows.length, 1);
      const whenProp = shows[0]!.props.when;
      assert.ok(whenProp && whenProp.kind === "expr");
      assert.equal(evalIr(whenProp.expr, { locale: "en" }), false);
      assert.equal(evalIr(whenProp.expr, { locale: "ar" }), true);
      return;
    }

    case "the page evaluates to canonical IR and compiles cleanly for both Iced and GPUI targets": {
      const tree = buildSinglePageTree(world.doc!);
      const icedRs = formatIcedRust(generateAppRouterRs(tree, join(I18N_BDD_DIR, "iced")));
      const gpuiRs = formatGpuiRust(generateGpuiAppRs(tree, join(I18N_BDD_DIR, "gpui")));
      assertValidRustSyntax(icedRs, "i18n iced target");
      assertValidRustSyntax(gpuiRs, "i18n gpui target");
      // Static-string `select()` lowers to either zero-alloc `if ... { "a" } else { "b" }`
      // or `draki_ops::select_str(...)`.
      assert.ok(
        icedRs.includes("draki_ops::select_str") ||
          (icedRs.includes('"rtl"') && icedRs.includes('"ltr"')),
        "expected Iced codegen to emit reactive RTL/LTR selection",
      );
      assert.ok(
        gpuiRs.includes("draki_ops::select_str") ||
          (gpuiRs.includes('"rtl"') && gpuiRs.includes('"ltr"')),
        "expected GPUI codegen to emit reactive RTL/LTR selection",
      );
      return;
    }

    case "a TSX page with useUiState variables and a contract model proxy": {
      world.contract = {
        rsPath: join(I18N_BDD_DIR, "app", "page.rs"),
        genTsPath: join(I18N_BDD_DIR, "app", ".draki", "page.gen.ts"),
        structName: "DashboardState",
        messageName: "DashboardMsg",
        enums: [],
        fields: [
          { name: "username", rustType: "String", tsType: "string", autoSet: false, autoToggle: false },
          { name: "unread_count", rustType: "i32", tsType: "number", autoSet: false, autoToggle: false },
        ],
        methods: [],
      };
      return;
    }

    case 'translations use i18n.t("greeting", { name }) and <Trans i18n={i18n} id="files" values={{ count, name }} />': {
      interface Model {
        readonly username: StrExpr;
        readonly unreadCount: NumExpr;
      }
      const model = createContractModelProxy<Model>({
        fields: { username: "str", unreadCount: "num" },
      });
      world.doc = runWithEvalContext({}, (ctx) => {
        const i18n = useI18n(APP_CATALOG, { defaultLocale: "en", stateName: "locale" });
        const [name] = useUiState("Ada", "name");
        const root = validateAndLowerNode(
          <Column>
            <Text>{i18n.t("greeting", { name: "StaticUser" })}</Text>
            <Text>{i18n.t("greeting", { name })}</Text>
            <Trans
              i18n={i18n}
              id="files"
              values={{ count: model.unreadCount, name: model.username }}
            />
          </Column>,
        );
        return {
          version: 1,
          kind: "page",
          source: "app/page.tsx",
          local_states: ctx.localStates.decls,
          root,
        };
      });
      return;
    }

    case "static parameters fold at compile time without runtime formatting overhead": {
      const texts = collectNodesByTag(world.doc!.root, "Text");
      const staticJson = JSON.stringify(texts[0]!.children[0]);
      assert.ok(staticJson.includes("Hello, StaticUser!"));
      assert.ok(staticJson.includes("你好，StaticUser！"));
      assert.ok(!staticJson.includes("str_concat"));
      assert.ok(!staticJson.includes("str_fmt"));
      return;
    }

    case "dynamic StrExpr, NumExpr, and model bindings compile to draki_ops str_fmt, str_concat, and select_str expressions": {
      const tree = buildSinglePageTree(world.doc!, world.contract);
      const icedRs = formatIcedRust(generateAppRouterRs(tree, join(I18N_BDD_DIR, "iced")));
      const gpuiRs = formatGpuiRust(generateGpuiAppRs(tree, join(I18N_BDD_DIR, "gpui")));
      assertValidRustSyntax(icedRs, "dynamic i18n iced");
      assertValidRustSyntax(gpuiRs, "dynamic i18n gpui");
      for (const rs of [icedRs, gpuiRs]) {
        assert.ok(rs.includes("draki_ops::str_fmt"), "expected draki_ops::str_fmt");
        assert.ok(rs.includes("draki_ops::str_concat"), "expected draki_ops::str_concat");
        assert.ok(rs.includes("draki_ops::select_str"), "expected draki_ops::select_str");
      }
      return;
    }

    case "an I18nEngine formatting ICU plural and select templates": {
      world.pluralTemplate =
        "{count, plural, =0 {Exact zero} =1 {Exact one} zero {Zero branch} one {# item} other {# items}}";
      world.selectTemplate =
        "{role, select, admin {Administrator ({name})} editor {Editor {{literal}}} other {Guest}}";
      return;
    }

    case "cardinal plural and select templates are evaluated across language families": {
      world.icuSampleOutput = formatIcuStatic("en", world.pluralTemplate!, { count: 2 });
      return;
    }

    case "English and German match 1 as one and 0 or 2+ as other while honoring explicit zero and =0/=1 exact matches": {
      assert.equal(world.icuSampleOutput, "2 items");
      for (const loc of ["en", "de"]) {
        assert.equal(cldrPluralCategory(loc, 1), "one");
        assert.equal(cldrPluralCategory(loc, 0), "other");
        assert.equal(cldrPluralCategory(loc, 2), "other");
        assert.equal(cldrPluralCategory(loc, 5), "other");
      }
      assert.equal(formatIcuStatic("en", world.pluralTemplate!, { count: 0 }), "Exact zero");
      assert.equal(formatIcuStatic("en", world.pluralTemplate!, { count: 1 }), "Exact one");
      assert.equal(
        formatIcuStatic("en", "{count, plural, zero {No items} one {# item} other {# items}}", {
          count: 0,
        }),
        "No items",
      );
      return;
    }

    case "East Asian locales zh, ja, and ko always resolve to other": {
      for (const loc of ["zh", "zh-Hans", "ja", "ko"]) {
        for (const n of [0, 1, 2, 5, 42]) {
          assert.equal(cldrPluralCategory(loc, n), "other");
        }
      }
      return;
    }

    case "French treats 0 and 1 as one and 2+ as other": {
      assert.equal(cldrPluralCategory("fr", 0), "one");
      assert.equal(cldrPluralCategory("fr", 1), "one");
      assert.equal(cldrPluralCategory("fr", 2), "other");
      assert.equal(cldrPluralCategory("fr", 10), "other");
      return;
    }

    case "Russian resolves one (1, 21), few (2-4, 22-24), many (0, 5-20, 11-14), and other (non-integers)": {
      for (const n of [1, 21]) assert.equal(cldrPluralCategory("ru", n), "one");
      for (const n of [2, 3, 4, 22, 23, 24]) assert.equal(cldrPluralCategory("ru", n), "few");
      for (const n of [0, 5, 11, 12, 14, 20]) assert.equal(cldrPluralCategory("ru", n), "many");
      assert.equal(cldrPluralCategory("ru", 1.5), "other");
      return;
    }

    case "Polish resolves one (1), few (2-4, 22-24), many (0, 5-21, 12-14), and other (non-integers)": {
      assert.equal(cldrPluralCategory("pl", 1), "one");
      for (const n of [2, 3, 4, 22, 23, 24]) assert.equal(cldrPluralCategory("pl", n), "few");
      for (const n of [0, 5, 12, 14, 21]) assert.equal(cldrPluralCategory("pl", n), "many");
      assert.equal(cldrPluralCategory("pl", 2.5), "other");
      return;
    }

    case "Arabic resolves zero (0), one (1), two (2), few (n % 100 in 3-10), many (n % 100 in 11-99), and other (100, 101, 102, 200, non-integers)": {
      assert.equal(cldrPluralCategory("ar", 0), "zero");
      assert.equal(cldrPluralCategory("ar", 1), "one");
      assert.equal(cldrPluralCategory("ar", 2), "two");
      for (const n of [3, 7, 10, 103, 110]) assert.equal(cldrPluralCategory("ar", n), "few");
      for (const n of [11, 25, 99, 111, 199]) assert.equal(cldrPluralCategory("ar", n), "many");
      for (const n of [100, 101, 102, 200, 1.5]) assert.equal(cldrPluralCategory("ar", n), "other");
      return;
    }

    case "select blocks interpolate nested variables and escaped {{literal}} braces cleanly": {
      assert.equal(
        formatIcuStatic("en", world.selectTemplate!, { role: "admin", name: "Ada" }),
        "Administrator (Ada)",
      );
      assert.equal(
        formatIcuStatic("en", world.selectTemplate!, { role: "editor" }),
        "Editor {literal}",
      );
      assert.equal(formatIcuStatic("en", world.selectTemplate!, { role: "viewer" }), "Guest");
      return;
    }

    case "an I18nEngine with loaded startup and dynamic catalogs": {
      world.catalog = APP_CATALOG;
      const bootstrap = emitRustCatalogBootstrap(APP_CATALOG);
      assertValidRustSyntax(bootstrap, "emitRustCatalogBootstrap");
      return;
    }

    case 'set_override or pluginEffect("i18n", "set_override", [locale, key, template]) installs an OTA patch': {
      world.overrideDoc = runWithEvalContext({}, (ctx) => {
        const i18n = useI18n(APP_CATALOG, { stateName: "locale" });
        const [name] = useUiState("Ada", "name");
        const [, setDynamic] = useUiState("", "dynamic");
        const root = validateAndLowerNode(
          <Column>
            <Button onClick={i18n.setOverride("en", "nav.home", "OTA Home")}>Patch</Button>
            <Button onClick={i18n.tDynamic("files", setDynamic, { count: 3, name })}>
              Resolve
            </Button>
            <Button onClick={i18n.removeOverride("en", "nav.home")}>Remove</Button>
            <Button onClick={i18n.clearOverrides("en")}>Clear Locale</Button>
            <Button onClick={i18n.clearOverrides()}>Clear Global</Button>
          </Column>,
        );
        return {
          version: 1,
          kind: "page",
          source: "app/override.tsx",
          local_states: ctx.localStates.decls,
          root,
        };
      });
      return;
    }

    case "translations resolve the override before the underlying catalog entry": {
      const buttons = collectNodesByTag(world.overrideDoc!.root, "Button");
      assert.deepEqual(buttons[0]!.props.on_press, {
        kind: "local_action",
        ops: [
          {
            op: "plugin_effect",
            plugin: "i18n",
            command: "set_override",
            args: [
              { kind: "string", value: "en" },
              { kind: "string", value: "nav.home" },
              { kind: "string", value: "OTA Home" },
            ],
          },
        ],
      });
      return;
    }

    case 'tDynamic(key, targetSetter, params) dispatches pluginEffect("i18n", "resolve", ...) and writes the formatted reply into targetSetter': {
      const buttons = collectNodesByTag(world.overrideDoc!.root, "Button");
      assert.deepEqual(buttons[1]!.props.on_press, {
        kind: "local_action",
        ops: [
          {
            op: "plugin_effect",
            plugin: "i18n",
            command: "resolve",
            args: [
              { kind: "string", value: "files" },
              { kind: "string", value: "count:num" },
              { kind: "number", value: 3 },
              { kind: "string", value: "name:str" },
              { kind: "state", field: "name" },
            ],
            target_field: "dynamic",
          },
        ],
      });
      return;
    }

    case "remove_override or clear_overrides (per-locale or global) restores the underlying catalog values": {
      const buttons = collectNodesByTag(world.overrideDoc!.root, "Button");
      assert.deepEqual(buttons[2]!.props.on_press, {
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
      assert.deepEqual(buttons[3]!.props.on_press, {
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
      assert.deepEqual(buttons[4]!.props.on_press, {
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
      return;
    }

    case 'catalogs loaded for "en" (default), "zh", "zh-Hant", and "zh-Hant-TW"': {
      world.partialCatalog = defineCatalog(
        {
          en: { only_en: "English", only_zh: "EN ZH", only_hant: "EN Hant", tw_key: "EN TW" },
          zh: { only_zh: "简体中文", only_hant: "ZH Hant", tw_key: "ZH TW" },
          "zh-Hant": { only_hant: "繁體中文", tw_key: "Hant TW" },
          "zh-Hant-TW": { tw_key: "臺灣正體" },
        },
        { defaultLocale: "en", allowPartialLocales: true },
      );
      return;
    }

    case 'the active locale is set to "zh_hant_tw"': {
      world.activeLocale = "zh_hant_tw";
      world.canonicalizedLocale = canonicalizeLocale("zh_hant_tw");
      return;
    }

    case 'the locale canonicalizes to "zh-Hant-TW"': {
      assert.equal(world.canonicalizedLocale, "zh-Hant-TW");
      return;
    }

    case 'key lookups walk "zh-Hant-TW" -> "zh-Hant" -> "zh" -> "en" in order': {
      assert.deepEqual(buildFallbackChain(world.activeLocale!, "en"), [
        "zh-Hant-TW",
        "zh-Hant",
        "zh",
        "en",
      ]);
      // Verify compile-time IR resolution across partial catalogs walks the same fallback chain.
      const ir = runWithEvalContext({}, () => {
        const i18n = useI18n(world.partialCatalog!, { stateName: "locale" });
        return validateAndLowerNode(
          <Column>
            <Text>{i18n.t("tw_key")}</Text>
            <Text>{i18n.t("only_hant")}</Text>
            <Text>{i18n.t("only_zh")}</Text>
            <Text>{i18n.t("only_en")}</Text>
          </Column>,
        );
      });
      const texts = collectNodesByTag(ir, "Text");
      const resolveForTw = (idx: number) => {
        const ch = texts[idx]!.children[0]!;
        return ch.kind === "text" ? ch.value : evalIr(ch.expr, { locale: "zh-Hant-TW" });
      };
      assert.equal(resolveForTw(0), "臺灣正體");
      assert.equal(resolveForTw(1), "繁體中文");
      assert.equal(resolveForTw(2), "简体中文");
      assert.equal(resolveForTw(3), "English");
      return;
    }

    case "per-locale direction overrides inherit across subtag fallbacks until cleared": {
      const cat = world.partialCatalog!;
      assert.equal(resolveCatalogDirection(cat, "ar-EG"), "rtl");
      assert.equal(resolveCatalogDirection(cat, "ar-EG", { ar: "ltr" }), "ltr");
      assert.equal(resolveCatalogDirection(cat, "ar-SA", { ar: "ltr" }), "ltr");
      assert.equal(resolveCatalogDirection(cat, "ar-SA", { ar: "ltr", "ar-SA": "rtl" }), "rtl");
      assert.equal(resolveCatalogDirection(cat, "ar-EG"), "rtl");
      return;
    }

    default:
      throw new Error(`Unmatched TypeScript BDD step on line ${step.line}: ${step.text}`);
  }
}

defineFeatureSuite<I18nBddWorld>(FEATURE_PATH, () => ({}), executeStep, undefined, { tag: "ts" });
