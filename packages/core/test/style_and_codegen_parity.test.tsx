/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { registerTailwindStylePlugin } from "../../tailwind/src/index.ts";
import { emitGpuiNode, ViewIdCounter } from "../../gpui-core/src/emit.ts";
import { formatRustCode, generateAppRouterRs } from "../../iced-core/src/index.ts";
import {
  Button,
  Chart,
  Column,
  Container,
  Divider,
  GPUI_COMBINED_EMIT,
  GPUI_CONTRACT_EMIT,
  ICED_COMBINED_EMIT,
  ICED_CONTRACT_EMIT,
  Row,
  StaticEvalError,
  Svg,
  Text,
  assertIdent,
  buildCombinedViewFields,
  createStateProxy,
  emitChartSpecRust,
  emitCombinedStateModule,
  emitContractRustModule,
  emitLottieAssetConst,
  escapeRustString,
  setActiveStylePlugin,
  validateAndLowerNode,
  type AppIrTree,
  type IrChartSpec,
  type RustContractSpec,
} from "../src/index.ts";
import {
  parseCssDurationMs,
  parseCssLength,
  parseCssLineHeight,
  parseCssOpacity,
  parseCssRadiusPx,
  parseCssShadow,
} from "../src/style/index.ts";
import {
  RUST_NON_RAW_KEYWORDS,
  escapeRustIdent,
  stripRawIdent,
} from "../src/rust_codegen/primitives.ts";

describe("Cross-engine style transform parity (P0-02, P0-03, P1)", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("lowers fractional widths/heights, percentages, viewport units, and min/max sizing consistently", () => {
    const fractions: Array<[string, number]> = [
      ["w-1/2", 500],
      ["w-1/3", 333],
      ["w-2/3", 667],
      ["w-1/4", 250],
      ["w-3/4", 750],
      ["w-1/5", 200],
      ["w-4/5", 800],
      ["w-1/12", 83],
      ["w-11/12", 917],
      ["w-[37.5%]", 375],
      ["w-[50vw]", 500],
      ["w-[60dvw]", 600],
      ["w-[40svw]", 400],
      ["w-[80lvw]", 800],
    ];
    for (const [cls, expectedPortion] of fractions) {
      const node = validateAndLowerNode(<Container class={cls} />);
      assert.deepEqual(
        node.props.width,
        { kind: "length", mode: "portion", value: expectedPortion },
        `unexpected width IR for "${cls}"`,
      );
    }

    const hFractions: Array<[string, number]> = [
      ["h-1/2", 500],
      ["h-1/3", 333],
      ["h-2/3", 667],
      ["h-1/4", 250],
      ["h-3/4", 750],
      ["h-[75vh]", 750],
      ["h-[25svh]", 250],
      ["h-[90lvh]", 900],
    ];
    for (const [cls, expectedPortion] of hFractions) {
      const node = validateAndLowerNode(<Container class={cls} />);
      assert.deepEqual(
        node.props.height,
        { kind: "length", mode: "portion", value: expectedPortion },
        `unexpected height IR for "${cls}"`,
      );
    }

    for (const fullW of ["w-full", "w-screen", "w-dvw", "w-svw", "w-lvw", "w-[100%]", "w-[100vmin]"]) {
      const node = validateAndLowerNode(<Container class={fullW} />);
      assert.deepEqual(node.props.width, { kind: "length", mode: "fill" }, fullW);
    }
    for (const fullH of ["h-full", "h-screen", "h-dvh", "h-svh", "h-lvh", "h-[100%]", "h-[100vmax]"]) {
      const node = validateAndLowerNode(<Container class={fullH} />);
      assert.deepEqual(node.props.height, { kind: "length", mode: "fill" }, fullH);
    }

    assert.deepEqual(parseCssLength("0%"), { kind: "length", mode: "fixed", value: 0 });
    assert.deepEqual(parseCssLength("0vw"), { kind: "length", mode: "fixed", value: 0 });
    assert.deepEqual(parseCssLength("-12px"), { kind: "length", mode: "fixed", value: -12 });
    assert.equal(parseCssLength("-50%"), null);
    assert.equal(parseCssLength("-50vw"), null);
    assert.throws(
      () => validateAndLowerNode(<Container class="w-[-12px]" />),
      (err: unknown) => err instanceof StaticEvalError && /Invalid CSS width/.test(err.message),
    );

    // min-w-full / min-h-screen promote unset axis to fill without clobbering explicit width/height.
    const minFill = validateAndLowerNode(<Column class="min-w-full min-h-screen" />);
    assert.deepEqual(minFill.props.width, { kind: "length", mode: "fill" });
    assert.deepEqual(minFill.props.height, { kind: "length", mode: "fill" });

    const minPreservesExplicit = validateAndLowerNode(<Container class="w-64 min-w-full min-h-svh" />);
    assert.deepEqual(minPreservesExplicit.props.width, { kind: "length", mode: "fixed", value: 256 });
    assert.deepEqual(minPreservesExplicit.props.height, { kind: "length", mode: "fill" });

    // max-w-none / max-w-full / max-h-screen clear any earlier max constraint cleanly.
    const clearedMax = validateAndLowerNode(
      <Container class="max-w-md max-w-none max-h-96 max-h-screen" />,
    );
    assert.equal(clearedMax.props.max_width, undefined);
    assert.equal(clearedMax.props.max_height, undefined);

    // Unsupported primitives still reject min/max sizing.
    assert.throws(
      () => validateAndLowerNode(<Divider class="min-w-full" />),
      (err: unknown) => err instanceof StaticEvalError && /Unsupported style attribute "min_width"/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Divider class="max-w-none" />),
      (err: unknown) => err instanceof StaticEvalError && /Unsupported style attribute "max_width"/.test(err.message),
    );
  });

  test("normalizes named, numeric, and arbitrary line-height tokens into relative multipliers without Iced 384px blowup", () => {
    const namedCases: Array<[string, number]> = [
      ["leading-none", 1],
      ["leading-tight", 1.25],
      ["leading-snug", 1.375],
      ["leading-normal", 1.5],
      ["leading-relaxed", 1.625],
      ["leading-loose", 2],
    ];
    for (const [cls, expected] of namedCases) {
      const node = validateAndLowerNode(<Text class={cls}>Line</Text>);
      assert.deepEqual(node.props.line_height, { kind: "number", value: expected }, cls);
    }

    // Tailwind numeric `leading-3..leading-10` emit 12px..40px; at 16px base font size they normalize to 0.75..2.5.
    const numericCases: Array<[string, number]> = [
      ["leading-3", 0.75],
      ["leading-4", 1],
      ["leading-5", 1.25],
      ["leading-6", 1.5],
      ["leading-7", 1.75],
      ["leading-8", 2],
      ["leading-9", 2.25],
      ["leading-10", 2.5],
      ["leading-[20px]", 1.25],
      ["leading-[1.75rem]", 1.75],
      ["leading-[150%]", 1.5],
      ["leading-[normal]", 1.2],
      ["leading-[1.8]", 1.8],
    ];
    for (const [cls, expected] of numericCases) {
      const node = validateAndLowerNode(<Text class={cls}>Line</Text>);
      assert.deepEqual(node.props.line_height, { kind: "number", value: expected }, cls);
    }

    // Pairing absolute px line-height with custom font-size computes `absPx / fontSizePx` regardless of declaration order.
    const xsThenLeading6 = validateAndLowerNode(<Text class="text-xs leading-6">24px on 12px</Text>);
    assert.deepEqual(xsThenLeading6.props.size, { kind: "number", value: 12 });
    assert.deepEqual(xsThenLeading6.props.line_height, { kind: "number", value: 2 });

    const inlineReverseOrder = validateAndLowerNode(
      <Text style={{ lineHeight: "24px", fontSize: 12 }}>24px on 12px</Text>,
    );
    assert.deepEqual(inlineReverseOrder.props.size, { kind: "number", value: 12 });
    assert.deepEqual(inlineReverseOrder.props.line_height, { kind: "number", value: 2 });

    // Unitless line-height stays invariant when font-size follows.
    const unitlessWithSize = validateAndLowerNode(
      <Text style={{ lineHeight: 1.5, fontSize: 12 }}>1.5x on 12px</Text>,
    );
    assert.deepEqual(unitlessWithSize.props.line_height, { kind: "number", value: 1.5 });

    // Invalid line-heights reject cleanly.
    assert.equal(parseCssLineHeight("-1.5"), null);
    assert.equal(parseCssLineHeight("20vh"), null);
    assert.throws(
      () => validateAndLowerNode(<Button class="leading-6">No</Button>),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "line_height".*<Button>/.test(err.message),
    );
  });

  test("handles arbitrary values, logical borders/padding, shadows, opacity, radius percentages, and z-index", () => {
    const card = validateAndLowerNode(
      <Container class="bg-[#1e293b] border-x-2 border-y border-[#38bdf8] ps-3 pe-5 rounded-[50%] shadow-[0_0_0_2px_#3b82f6] z-20">
        <Row class="gap-[13px] -z-10">
          <Svg
            content='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"></svg>'
            class="w-4 h-4 opacity-[35%]"
          />
          <Text class="text-[13px] leading-6 z-auto">Parity</Text>
        </Row>
      </Container>,
    );

    assert.deepEqual(card.props.bg, { kind: "color", r: 30, g: 41, b: 59 });
    assert.deepEqual(card.props.border_left, { kind: "number", value: 2 });
    assert.deepEqual(card.props.border_right, { kind: "number", value: 2 });
    assert.deepEqual(card.props.border_top, { kind: "number", value: 1 });
    assert.deepEqual(card.props.border_bottom, { kind: "number", value: 1 });
    assert.deepEqual(card.props.border_color, { kind: "color", r: 56, g: 189, b: 248 });
    assert.deepEqual(card.props.padding, { kind: "padding", top: 0, right: 20, bottom: 0, left: 12 });
    assert.deepEqual(card.props.radius, { kind: "number", value: 9999 });
    assert.deepEqual(card.props.shadow, {
      kind: "shadow",
      r: 59,
      g: 130,
      b: 246,
      a: 1,
      offset_x: 0,
      offset_y: 0,
      blur_radius: 2,
    });

    assert.equal(parseCssRadiusPx("0%"), 0);
    assert.equal(parseCssRadiusPx("50%"), 9999);
    assert.equal(parseCssRadiusPx("100%"), 9999);
    assert.equal(parseCssRadiusPx("25%"), null);
    assert.equal(parseCssRadiusPx("-4px"), null);

    assert.equal(parseCssOpacity("0.35"), 0.35);
    assert.equal(parseCssOpacity("35%"), 0.35);
    assert.equal(parseCssOpacity("calc(1 / 4)"), 0.25);
    assert.equal(parseCssOpacity(""), null);
    assert.equal(parseCssOpacity("12px"), null);

    assert.equal(parseCssDurationMs(""), null);
    assert.equal(parseCssDurationMs("ms"), null);
    assert.equal(parseCssDurationMs("150ms"), 150);

    // Hardened shadow validation rejects garbage tokens, negative blur, and >4 lengths.
    assert.equal(parseCssShadow("0 4px 8px #000 garbage"), null);
    assert.equal(parseCssShadow("0 4px -2px #000"), null);
    assert.equal(parseCssShadow("0 1px 2px 3px 4px #000"), null);
    assert.equal(parseCssShadow("0 4px 8px #000 #fff"), null);
    assert.deepEqual(parseCssShadow("inset 0 2px 4px #000"), {
      kind: "shadow",
      r: 0,
      g: 0,
      b: 0,
      a: 0,
      offset_x: 0,
      offset_y: 0,
      blur_radius: 0,
    });

    // Invalid z-index values fail fast.
    for (const badZ of ["1.5", "12px", "foo"]) {
      assert.throws(
        () => validateAndLowerNode(<Container style={{ zIndex: badZ } as any} />),
        (err: unknown) => err instanceof StaticEvalError && /Invalid CSS z-index/.test(err.message),
      );
    }

    // Verify both GPUI and Iced backends emit valid Rust 2024 code for the lowered tree.
    const gpuiRust = emitGpuiNode(card, {
      mode: { kind: "routed_page", pages: [] },
      idCounter: new ViewIdCounter(),
    });
    assert.ok(gpuiRust.includes(".line_height(gpui::relative(1.8462_f32))"), gpuiRust);
    assert.ok(gpuiRust.includes(".rounded_full()"), gpuiRust);

    const icedTree: AppIrTree = {
      appDir: "/tmp/parity-app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "app/page.tsx",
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
            root: validateAndLowerNode(
              <Row class="w-full">
                <Container class="w-1/3 p-2">
                  <Text class="text-[13px] leading-6">Col A</Text>
                </Container>
                <Container class="w-2/3 p-2">
                  <Text class="leading-relaxed">Col B</Text>
                </Container>
              </Row>,
            ),
          },
        },
      ],
    };
    const icedRust = formatRustCode(generateAppRouterRs(icedTree, "/tmp/out"));
    assert.match(icedRust, /iced::Length::FillPortion\(333\)/);
    assert.match(icedRust, /iced::Length::FillPortion\(667\)/);
    assert.match(icedRust, /\.line_height\(1\.8462_f32\)/);
    assert.doesNotMatch(icedRust, /\.line_height\(24\.0_f32\)/);
  });
});

describe("Rust contract PartialEq autoSet guard & keyword/string hygiene (PERF-P0-2, P0-10)", () => {
  test("guards autoSet assignments for PartialEq, f32/f64, and non-PartialEq types and compiles cleanly under rustc 2024 -D warnings", (t) => {
    const contract: RustContractSpec = {
      rsPath: "app/state.rs",
      genTsPath: "app/.draki/state.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [
        {
          name: "Mode",
          variants: [
            { name: "Fast", value: "fast\tmode\n\"1\"\\0\0\r" },
            { name: "r#Type", value: "raw-type" },
          ],
        },
      ],
      fields: [
        { name: "title", rustType: "String", tsType: "string", autoSet: true, autoToggle: false },
        { name: "active", rustType: "bool", tsType: "boolean", autoSet: true, autoToggle: true },
        { name: "ratio", rustType: "f32", tsType: "number", autoSet: true, autoToggle: false },
        { name: "tags", rustType: "Vec<String>", tsType: "readonly string[]", autoSet: true, autoToggle: false },
        { name: "tracked", rustType: "TrackedEq", tsType: "unknown", autoSet: true, autoToggle: false },
        { name: "opaque", rustType: "OpaqueNoEq", tsType: "unknown", autoSet: true, autoToggle: false },
        { name: "mode", rustType: "Mode", tsType: "Mode", autoSet: true, autoToggle: false, enumName: "Mode" },
        { name: "type", rustType: "String", tsType: "string", autoSet: true, autoToggle: false },
        { name: "r#match", rustType: "u32", tsType: "number", autoSet: true, autoToggle: false },
      ],
      methods: [
        {
          name: "r#move",
          kind: "action",
          params: [{ name: "in", rustType: "&str", tsType: "string" }],
        },
        {
          name: "gen",
          kind: "action",
          params: [],
        },
      ],
    };

    const gpuiEmitted = emitContractRustModule("mod", contract, GPUI_CONTRACT_EMIT);
    const icedEmitted = emitContractRustModule("r#async", contract, ICED_CONTRACT_EMIT);

    assert.equal(gpuiEmitted.msgModName, "mod_msg");
    assert.equal(icedEmitted.msgModName, "async_msg");
    assert.match(gpuiEmitted.code, /if self\.title != v \{\s*self\.title = v;\s*\}/);
    assert.match(gpuiEmitted.code, /if self\.ratio\.to_bits\(\) != v\.to_bits\(\) \{\s*self\.ratio = v;\s*\}/);
    assert.match(gpuiEmitted.code, /if self\.r#type != v \{\s*self\.r#type = v;\s*\}/);
    assert.match(gpuiEmitted.code, /if self\.r#match != v \{\s*self\.r#match = v;\s*\}/);
    assert.match(gpuiEmitted.code, /self\.r#move\(&v\);/);
    assert.match(gpuiEmitted.code, /self\.r#gen\(\);/);
    assert.ok(
      gpuiEmitted.code.includes('"fast\\tmode\\n\\"1\\"\\\\0\\0\\r"'),
      `expected escaped enum literal in:\n${gpuiEmitted.code}`,
    );

    // Compile and execute a standalone Rust 2024 test harness with `-D warnings` verifying both
    // `TrackedEq` (PartialEq counter invoked, equal assignment skipped!) and `OpaqueNoEq` (no PartialEq!).
    const rustHarness = `
#![deny(warnings)]
use std::sync::atomic::{AtomicUsize, Ordering};

static EQ_CALLS: AtomicUsize = AtomicUsize::new(0);

pub mod r#mod {
    use super::EQ_CALLS;
    use std::sync::atomic::Ordering;

    #[derive(Debug, Clone)]
    pub enum Mode {
        Fast,
        r#Type,
    }

    #[derive(Debug, Clone)]
    pub struct TrackedEq {
        pub value: i32,
        pub writes: usize,
    }

    impl PartialEq for TrackedEq {
        fn eq(&self, other: &Self) -> bool {
            EQ_CALLS.fetch_add(1, Ordering::SeqCst);
            self.value == other.value
        }
    }

    #[derive(Debug, Clone)]
    pub struct OpaqueNoEq {
        pub payload: String,
    }

    #[derive(Debug, Clone)]
    pub struct State {
        pub title: String,
        pub active: bool,
        pub ratio: f32,
        pub tags: Vec<String>,
        pub tracked: TrackedEq,
        pub opaque: OpaqueNoEq,
        pub mode: Mode,
        pub r#type: String,
        pub r#match: u32,
    }

    impl State {
        pub fn r#move(&mut self, r#in: &str) {
            self.r#type = r#in.to_string();
        }
        pub fn r#gen(&mut self) {
            self.r#match += 1;
        }
    }
}

${gpuiEmitted.code}

fn main() {
    let mut st = r#mod::State {
        title: "init".to_string(),
        active: false,
        ratio: f32::NAN,
        tags: vec!["a".to_string()],
        tracked: r#mod::TrackedEq { value: 7, writes: 1 },
        opaque: r#mod::OpaqueNoEq { payload: "first".to_string() },
        mode: r#mod::Mode::Fast,
        r#type: "kind-a".to_string(),
        r#match: 10,
    };

    // Equal TrackedEq value (value == 7, different writes == 99) MUST be skipped by PartialEq guard!
    st.update(mod_msg::Message::SetTracked(r#mod::TrackedEq { value: 7, writes: 99 }));
    assert_eq!(EQ_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(st.tracked.writes, 1, "equal autoSet value must not overwrite existing field");

    // Distinct TrackedEq value MUST update!
    st.update(mod_msg::Message::SetTracked(r#mod::TrackedEq { value: 8, writes: 2 }));
    assert_eq!(EQ_CALLS.load(Ordering::SeqCst), 2);
    assert_eq!(st.tracked.value, 8);
    assert_eq!(st.tracked.writes, 2);

    // Non-PartialEq OpaqueNoEq and Mode compile cleanly and update via fallback trait!
    st.update(mod_msg::Message::SetOpaque(r#mod::OpaqueNoEq { payload: "second".to_string() }));
    assert_eq!(st.opaque.payload, "second");
    st.update(mod_msg::Message::SetMode(r#mod::Mode::r#Type));
    assert_eq!(st.mode.as_ref(), "raw-type");

    // NaN -> NaN float autoSet is a bitwise no-op; NaN -> 1.5 updates cleanly.
    st.update(mod_msg::Message::SetRatio(f32::NAN));
    assert!(st.ratio.is_nan());
    st.update(mod_msg::Message::SetRatio(1.5));
    assert_eq!(st.ratio, 1.5);

    // Raw keyword fields and action methods work end-to-end.
    st.update(mod_msg::Message::SetType("kind-b".to_string()));
    assert_eq!(st.r#type, "kind-b");
    st.update(mod_msg::Message::Move("moved".to_string()));
    assert_eq!(st.r#type, "moved");
    st.update(mod_msg::Message::Gen);
    assert_eq!(st.r#match, 11);
}
`;

    const probeVersion = spawnSync("rustc", ["--version"], { encoding: "utf8" });
    if (probeVersion.error && (probeVersion.error as NodeJS.ErrnoException).code === "ENOENT") {
      t.skip("rustc not available in PATH");
      return;
    }

    const dir = mkdtempSync(join(tmpdir(), "draki-contract-guard-"));
    try {
      const srcPath = join(dir, "main.rs");
      const binPath = join(dir, "harness_bin");
      writeFileSync(srcPath, rustHarness, "utf8");
      const compile = spawnSync(
        "rustc",
        ["--edition", "2024", srcPath, "-o", binPath],
        { encoding: "utf8" },
      );
      assert.equal(
        compile.status,
        0,
        `rustc 2024 -D warnings failed:\n${compile.stderr}\nGenerated code:\n${gpuiEmitted.code}`,
      );
      const run = spawnSync(binPath, [], { encoding: "utf8" });
      assert.equal(run.status, 0, `compiled contract harness panicked:\n${run.stderr}`);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("escapes all Rust 2024 raw keywords, rejects non-raw keywords, and handles combined/chart/string codegen hygiene", () => {
    const rawKeywords = [
      "type",
      "match",
      "ref",
      "mod",
      "in",
      "move",
      "async",
      "await",
      "dyn",
      "try",
      "gen",
    ];
    for (const kw of rawKeywords) {
      assert.equal(escapeRustIdent(kw, "field"), `r#${kw}`);
      assert.equal(escapeRustIdent(`r#${kw}`, "field"), `r#${kw}`);
      assert.equal(assertIdent(`r#${kw}`, "field"), `r#${kw}`);
      assert.equal(stripRawIdent(`r#${kw}`), kw);
      // Bare keywords still fail `assertIdent` for strict route-param / UI-state diagnostics.
      assert.throws(
        () => assertIdent(kw, "route param"),
        (err: unknown) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
      );
    }

    for (const nonRaw of RUST_NON_RAW_KEYWORDS) {
      assert.throws(
        () => escapeRustIdent(nonRaw, "ident"),
        (err: unknown) => err instanceof StaticEvalError && /cannot be used as a raw Rust identifier/.test(err.message),
      );
      assert.throws(
        () => assertIdent(`r#${nonRaw}`, "ident"),
        (err: unknown) => err instanceof StaticEvalError && /cannot be used as a raw Rust identifier/.test(err.message),
      );
    }
    assert.throws(() => assertIdent("r#_", "ident"), StaticEvalError);
    assert.throws(() => escapeRustIdent("r#1bad", "ident"), StaticEvalError);

    // String literal escaping covers \r, \n, \t, \0, \", \\, and BiDi controls.
    assert.equal(
      escapeRustString('line1\r\n\tcol\0"quote"\\slash\u200e\u200f\u061c'),
      '"line1\\r\\n\\tcol\\0\\"quote\\"\\\\slash\\u{200e}\\u{200f}\\u{061c}"',
    );

    // Combined module emission with keyword module/struct/updateParams produces valid Rust identifiers.
    const contractSpec: RustContractSpec = {
      rsPath: "app/type.rs",
      genTsPath: "app/.draki/type.gen.ts",
      structName: "r#type",
      messageName: "Message",
      enums: [],
      fields: [{ name: "in", rustType: "String", tsType: "string", autoSet: true, autoToggle: false }],
      methods: [],
    };
    const contractMod = emitContractRustModule("type", contractSpec, GPUI_CONTRACT_EMIT);
    const fields = buildCombinedViewFields("type", contractMod);
    assert.equal(fields.combinedModName, "type_combined");
    assert.equal(fields.uiModName, "type_ui");

    const combined = emitCombinedStateModule(
      {
        moduleName: "type",
        contract: contractSpec,
        contractMod,
        autoMod: { hasMsg: true, updateParams: ["r#match"], updateNeedsPathname: false },
        uiHasAsyncOps: false,
        dataHasNewConstructor: true,
        routeParams: ["r#in"],
      },
      ICED_COMBINED_EMIT,
    );
    assert.match(combined.code, /pub mod type_combined \{/);
    assert.match(combined.code, /pub data: super::r#type::r#type,/);
    assert.match(combined.code, /pub fn new\(__draki_param_in: String\) -> Self/);
    assert.match(combined.code, /param_match: &str/);

    const combinedGpui = emitCombinedStateModule(
      {
        moduleName: "r#mod",
        contract: contractSpec,
        contractMod,
        autoMod: { hasMsg: false, updateParams: [], updateNeedsPathname: false },
        uiHasAsyncOps: false,
      },
      GPUI_COMBINED_EMIT,
    );
    assert.match(combinedGpui.code, /pub mod mod_combined \{/);

    // Chart dataKey / xKey / sizeKey / labelKey with Rust keywords emit `r#<kw>` field projections.
    const state = createStateProxy<{
      rows: Array<{ type: number; in: number; move: number; match: string }>;
    }>();
    const chartIr = validateAndLowerNode(
      <Chart
        type="scatter"
        data={state.rows}
        labelKey="match"
        series={[{ label: 'S\n"1"\\0\0', dataKey: "type", xKey: "in", sizeKey: "move", color: "#3b82f6" }]}
      />,
    );
    const chartSpec = chartIr.props.chart_spec as IrChartSpec;
    const chartRust = emitChartSpecRust(
      "draki_chart",
      chartSpec,
      {},
      () => "state.rows",
      "stringify",
    );
    assert.ok(chartRust.includes("r.r#type as f32"), chartRust);
    assert.ok(chartRust.includes("r.r#in as f32"), chartRust);
    assert.ok(chartRust.includes("r.r#move as f32"), chartRust);
    assert.ok(chartRust.includes("r.r#match.to_string()"), chartRust);
    assert.ok(chartRust.includes('"S\\n\\"1\\"\\\\0\\0".to_string()'), chartRust);

    const lottieRust = emitLottieAssetConst(
      "LOTTIE_0",
      { width: 64, height: 64, fps: 30, ops: [], pts: [], shapes: [], frames: [], timeline: [] },
      "Spec",
      "Shape",
      ([r, g, b]) => `(${r},${g},${b})`,
    );
    assert.ok(lottieRust.startsWith("const LOTTIE_0: Spec ="));
    assert.throws(
      () =>
        emitLottieAssetConst(
          "1bad_const",
          { width: 64, height: 64, fps: 30, ops: [], pts: [], shapes: [], frames: [], timeline: [] },
          "Spec",
          "Shape",
          () => "()",
        ),
      StaticEvalError,
    );
  });
});
