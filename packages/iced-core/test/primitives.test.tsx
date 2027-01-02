import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { after, before, describe, test } from "node:test";
import {
  Column,
  Container,
  For,
  Opaque,
  Progress,
  Show,
  Slider,
  Stack,
  StaticEvalError,
  Table,
  Text,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type BoolExpr,
  type ListExpr,
  type StrExpr,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { Float, Pin, VerticalSlider, emitNode, formatRustCode } from "../src/index.ts";
import { resetRustfmtCache } from "../src/format.ts";
import { emitUnitMessageExpr } from "../src/emit/actions.ts";
import { emitIrBoolExpr, emitIrExpr } from "../src/emit/expr.ts";
import { createViewHoistPool } from "../src/emit/hoist.ts";
import { emitAsStrExpr, emitBoolExpr, emitFloatValueExpr } from "../src/emit/messages.ts";
import { createIcedEmitHelpers } from "../src/emit/plugin_helpers.ts";
import { assertIdent, escapeRustString } from "../src/emit/primitives.ts";
import { escapeRustString as opsEscapeRustString } from "../src/state/ops_emit.ts";
import { AutoMessageCollector, emitAutoStateModule } from "../src/state_emit.ts";

const RUST_2024_KEYWORDS = [
  "as",
  "async",
  "await",
  "break",
  "const",
  "continue",
  "crate",
  "dyn",
  "else",
  "enum",
  "extern",
  "false",
  "fn",
  "for",
  "gen",
  "if",
  "impl",
  "in",
  "let",
  "loop",
  "match",
  "mod",
  "move",
  "mut",
  "pub",
  "ref",
  "return",
  "self",
  "Self",
  "static",
  "struct",
  "super",
  "trait",
  "true",
  "type",
  "unsafe",
  "use",
  "where",
  "while",
  "abstract",
  "become",
  "box",
  "do",
  "final",
  "macro",
  "override",
  "priv",
  "try",
  "typeof",
  "unsized",
  "virtual",
  "yield",
] as const;

describe("@draki/iced-core Iced-specific primitives", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("validates and lowers Pin, Float, and VerticalSlider props and children into canonical IR", () => {
    const state = createStateProxy<{ level: number }>();
    const onLevel = createContractAction<[number]>("SetLevel", { payload: true });

    const raw = (
      <Column class="gap-3">
        <Stack style={{ width: 200, height: 100 }}>
          <Container class="w-full h-full bg-slate-800" />
          <Pin x={12} y={8}>
            <Text>Badge</Text>
          </Pin>
        </Stack>
        <Float scale={1.05} translateX={4} translateY={-2}>
          <Opaque>
            <Text>Floating</Text>
          </Opaque>
        </Float>
        <VerticalSlider min={0} max={100} value={state.level} onChange={onLevel} style={{ height: 120 }} />
      </Column>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 3);

    const stack = ir.children[0];
    assert.equal(stack?.kind, "node");
    if (stack?.kind === "node") {
      const pin = stack.node.children[1];
      assert.equal(pin?.kind, "node");
      if (pin?.kind === "node") {
        assert.equal(pin.node.tag, "Pin");
        assert.deepEqual(pin.node.props.x, { kind: "number", value: 12 });
        assert.deepEqual(pin.node.props.y, { kind: "number", value: 8 });
        assert.equal(pin.node.children.length, 1);
        assert.equal(pin.node.children[0]?.kind, "node");
        if (pin.node.children[0]?.kind === "node") {
          assert.equal(pin.node.children[0].node.tag, "Text");
        }
      }
    }

    const flt = ir.children[1];
    assert.equal(flt?.kind, "node");
    if (flt?.kind === "node") {
      assert.equal(flt.node.tag, "Float");
      assert.deepEqual(flt.node.props.scale, { kind: "number", value: 1.05 });
      assert.deepEqual(flt.node.props.translate_x, { kind: "number", value: 4 });
      assert.deepEqual(flt.node.props.translate_y, { kind: "number", value: -2 });
      assert.equal(flt.node.children.length, 1);
      assert.equal(flt.node.children[0]?.kind, "node");
      if (flt.node.children[0]?.kind === "node") {
        assert.equal(flt.node.children[0].node.tag, "Opaque");
      }
    }

    const slider = ir.children[2];
    assert.equal(slider?.kind, "node");
    if (slider?.kind === "node") {
      assert.equal(slider.node.tag, "VerticalSlider");
      assert.deepEqual(slider.node.props.min, { kind: "number", value: 0 });
      assert.deepEqual(slider.node.props.max, { kind: "number", value: 100 });
      assert.deepEqual(slider.node.props.height, { kind: "length", mode: "fixed", value: 120 });
      assert.deepEqual(slider.node.props.value, { kind: "state", path: ["level"] });
      assert.deepEqual(slider.node.props.on_change, {
        kind: "contract_action",
        variant: "SetLevel",
        acceptsPayload: true,
      });
    }
  });

  test("rejects widget children in VerticalSlider, invalid Float scale, and disallowed Pin props", () => {
    const state = createStateProxy<{ level: number }>();

    assert.throws(
      () =>
        validateAndLowerNode(
          <VerticalSlider value={state.level}>
            <Text>Invalid child</Text>
          </VerticalSlider>,
        ),
      (err) => err instanceof StaticEvalError,
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <Float scale={-0.5}>
            <Text>Bad scale</Text>
          </Float>,
        ),
      (err) => err instanceof StaticEvalError,
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <Pin class="bg-red-500" x={0} y={0}>
            <Text>Bad style</Text>
          </Pin>,
        ),
      (err) => err instanceof StaticEvalError,
    );
  });

  test("promotes integer useUiState bound to VerticalSlider to float", () => {
    const decls = runWithEvalContext({}, (ctx) => {
      const [level, setLevel] = useUiState(50, "level");
      validateAndLowerNode(<VerticalSlider min={0} max={100} value={level} onChange={setLevel} />);
      return ctx.localStates.decls;
    });
    assert.deepEqual(decls, [{ id: "level", kind: "float", initial: 50 }]);
  });

  test("escapeRustString emits valid Rust escapes for control chars, lone surrogates, BiDi overrides, and preserves UTF-8", () => {
    assert.equal(escapeRustString(""), '""');
    assert.equal(escapeRustString(" ~"), '" ~"');
    assert.equal(escapeRustString("\u0080"), '"\u0080"');

    const controls = 'a\\x"c\n\r\t\0\x01\b\x0b\f\x1b\x1f\x7f—中文🚀';
    const expectedControls =
      '"a\\\\x\\"c\\n\\r\\t\\0\\u{01}\\u{08}\\u{0b}\\u{0c}\\u{1b}\\u{1f}\\u{7f}—中文🚀"';
    assert.equal(escapeRustString(controls), expectedControls);
    assert.equal(opsEscapeRustString(controls), expectedControls);

    assert.equal(escapeRustString("\uD800"), '"\\u{fffd}"');
    assert.equal(escapeRustString("\uD800a"), '"\\u{fffd}a"');
    assert.equal(escapeRustString("\uDC00"), '"\\u{fffd}"');
    assert.equal(escapeRustString("🚀"), '"🚀"');
    assert.equal(escapeRustString("\uD800🚀"), '"\\u{fffd}🚀"');

    const bidi = "\u202a\u202b\u202c\u202d\u202e\u2066\u2067\u2068\u2069";
    assert.equal(
      escapeRustString(bidi),
      '"\\u{202a}\\u{202b}\\u{202c}\\u{202d}\\u{202e}\\u{2066}\\u{2067}\\u{2068}\\u{2069}"',
    );
  });

  test("assertIdent rejects Rust 2024 keywords, wildcard _, invalid syntax, and validates auto-state decl/op/setter/widget fields", () => {
    for (const kw of RUST_2024_KEYWORDS) {
      assert.throws(
        () => assertIdent(kw, "field"),
        (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
        `expected keyword "${kw}" to be rejected`,
      );
    }
    for (const bad of ["_", "", "1abc", "a-b", "a; drop()"]) {
      assert.throws(
        () => assertIdent(bad, "field"),
        (err) => err instanceof StaticEvalError && err.message.includes("Invalid Rust field"),
        `expected invalid identifier "${bad}" to be rejected`,
      );
    }
    for (const ok of ["match_count", "Match", "_leading", "valid_name_2"]) {
      assert.equal(assertIdent(ok, "field"), ok);
    }

    const badDeclCollector = new AutoMessageCollector([
      { id: "gen", kind: "bool", initial: false },
    ]);
    assert.throws(
      () => emitAutoStateModule("page_test", "State", "Message", badDeclCollector),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );

    const opCollector = new AutoMessageCollector([{ id: "ok", kind: "bool", initial: false }]);
    assert.throws(
      () => opCollector.registerAction([{ op: "toggle", field: "match" }]),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );
    assert.throws(
      () =>
        opCollector.registerAction([
          { op: "push_from", field: "ok", source_field: "type", trim: true, skip_empty: true },
        ]),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );
    assert.throws(
      () => opCollector.registerSetter("_"),
      (err) => err instanceof StaticEvalError && err.message.includes("Invalid Rust state field"),
    );
    assert.throws(
      () => opCollector.registerWidgetAction("async", "text_editor"),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );
    assert.throws(
      () => opCollector.registerWidgetAction("ok", "text_editor", "gen"),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );
    assert.throws(
      () => opCollector.registerWidgetAction("ok", "text_editor", undefined, "box"),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );
  });

  test("registerSetter distinguishes empty template from raw setter, guards unscoped/scoped/scalar with PartialEq, escapes braces, and rejects unsupported kinds", () => {
    const collector = new AutoMessageCollector([
      { id: "msg", kind: "string", initial: "" },
      { id: "lit_msg", kind: "string", initial: "" },
      { id: "json_msg", kind: "string", initial: "" },
      { id: "multi_msg", kind: "string", initial: "" },
      { id: "wrapped_msg", kind: "string", initial: "" },
      { id: "nested_msg", kind: "string", initial: "" },
      { id: "keyed_msg", kind: "string", initial: "", scoped_by_key: true },
      { id: "idx_count", kind: "int", initial: 0, scoped_by_index: true },
      { id: "flag", kind: "bool", initial: false },
      { id: "ratio", kind: "float", initial: 0.5 },
      { id: "tags", kind: "string_list", initial: [] },
    ]);

    const rawVariant = collector.registerSetter("msg");
    const emptyTplVariant = collector.registerSetter("msg", "");
    assert.notEqual(rawVariant, emptyTplVariant);
    assert.equal(rawVariant, "SetMsg");
    assert.equal(emptyTplVariant, "FormatMsg");

    collector.registerSetter("lit_msg", "{v}");
    collector.registerSetter("json_msg", '{"value": "{}"}');
    collector.registerSetter("multi_msg", "first={} second={}");
    collector.registerSetter("wrapped_msg", "{item: {}}");
    collector.registerSetter("nested_msg", "{{}}");
    collector.registerSetter("keyed_msg", undefined, "key");
    collector.registerSetter("keyed_msg", "", "key");
    collector.registerSetter("keyed_msg", "prefix={}", "key");
    collector.registerSetter("idx_count", undefined, "index");
    collector.registerSetter("flag");
    collector.registerSetter("ratio");

    assert.throws(
      () => collector.registerSetter("tags"),
      (err) => err instanceof StaticEvalError && err.message.includes("string_list"),
    );

    const mod = emitAutoStateModule("page_fmt", "State", "Message", collector);
    assert.ok(mod.code.includes("if self.msg != v { self.msg = v; }"));
    assert.match(mod.code, /let _ = v;\s+if self\.msg != "" \{ self\.msg = ""\.to_string\(\); \}/);
    assert.match(
      mod.code,
      /let _ = v;\s+if self\.lit_msg != "\{v\}" \{ self\.lit_msg = "\{v\}"\.to_string\(\); \}/,
    );
    assert.ok(!mod.code.includes("self.lit_msg = format!("));
    assert.match(
      mod.code,
      /let __next = format!\("\{\{\\"value\\": \\"\{v\}\\"\}\}"\);\s+if self\.json_msg != __next \{ self\.json_msg = __next; \}/,
    );
    assert.match(
      mod.code,
      /let __next = format!\("first=\{v\} second=\{v\}"\);\s+if self\.multi_msg != __next \{ self\.multi_msg = __next; \}/,
    );
    assert.match(
      mod.code,
      /let __next = format!\("\{\{item: \{v\}\}\}"\);\s+if self\.wrapped_msg != __next \{ self\.wrapped_msg = __next; \}/,
    );
    assert.match(
      mod.code,
      /let __next = format!\("\{\{\{v\}\}\}"\);\s+if self\.nested_msg != __next \{ self\.nested_msg = __next; \}/,
    );

    // Scoped and scalar PartialEq guards
    assert.ok(
      mod.code.includes(
        "if self.keyed_msg.get(&v0) != Some(&v1) { self.keyed_msg.insert(v0, v1); }",
      ),
    );
    assert.match(
      mod.code,
      /let _ = v1;\s+if self\.keyed_msg\.get\(&v0\)\.map\(String::as_str\) != Some\(""\) \{ self\.keyed_msg\.insert\(v0, ""\.to_string\(\)\); \}/,
    );
    assert.match(
      mod.code,
      /let __next = format!\("prefix=\{v1\}"\);\s+if self\.keyed_msg\.get\(&v0\) != Some\(&__next\) \{ self\.keyed_msg\.insert\(v0, __next\); \}/,
    );
    assert.ok(
      mod.code.includes(
        "if self.idx_count.get(&v0) != Some(&v1) { self.idx_count.insert(v0, v1); }",
      ),
    );
    assert.ok(mod.code.includes("if self.flag != v { self.flag = v; }"));
    assert.ok(mod.code.includes("if self.ratio != v { self.ratio = v; }"));
  });

  test("emits dynamic <Table> via real lowering for default, data, and ui sources, and rejects missing table_spec", () => {
    const defaultState = createStateProxy<{ rows: Array<{ name: string }> }>();
    const dataState = createStateProxy<{ entries: Array<{ name: string }> }>([], {
      source: "data",
    });
    const uiState = createStateProxy<{ entries: Array<{ name: string }> }>([], { source: "ui" });

    const defaultIr = validateAndLowerNode(
      <Table
        rows={defaultState.rows}
        columns={[{ header: "Name", render: (row) => <Text>{row.name}</Text> }]}
      />,
    );
    const dataIr = validateAndLowerNode(
      <Table
        rows={dataState.entries}
        columns={[{ header: "Name", render: (row) => <Text>{row.name}</Text> }]}
      />,
    );
    const uiIr = validateAndLowerNode(
      <Table
        rows={uiState.entries}
        columns={[{ header: "Name", render: (row) => <Text>{row.name}</Text> }]}
      />,
    );

    const ctx = {
      mode: { kind: "routed_page" as const, pages: [] },
      dataReceiver: "state.data",
      uiReceiver: "state.ui",
    };

    const defaultRust = emitNode(defaultIr, ctx);
    assert.ok(defaultRust.includes("state.rows.iter()"));
    assert.ok(defaultRust.includes("|row| iced::Element::from(iced::widget::text(&row.name))"));

    const dataRust = emitNode(dataIr, ctx);
    assert.ok(dataRust.includes("state.data.entries.iter()"));

    const uiRust = emitNode(uiIr, ctx);
    assert.ok(uiRust.includes("state.ui.entries.iter()"));

    assert.throws(
      () => emitNode({ tag: "Table", props: {}, children: [] }, ctx),
      (err) => err instanceof StaticEvalError && err.message.includes("table_spec"),
    );
  });

  test("handles text_editor independently across emitIrBoolExpr, emitContractActionArg, emitAsStrExpr, and emits safe float casts", () => {
    const makeCtx = (collector: AutoMessageCollector) => ({
      mode: {
        kind: "routed_page" as const,
        pages: [{ segments: [], variantName: "Home" }],
        msgPath: "page_home::Message",
      },
      dataReceiver: "state.data",
      uiReceiver: "state.ui",
      dataMsgPath: "page_home_data::Message",
      uiMsgPath: "page_home_ui::UiMessage",
      autoMessages: collector,
    });

    // 1. emitIrBoolExpr: data name-collision does not cache UI editor; ui source caches and checks emptiness.
    const boolCollector = new AutoMessageCollector([
      { id: "notes", kind: "text_editor", initial: "draft" },
    ]);
    const boolCtx = makeCtx(boolCollector);
    assert.equal(
      emitIrBoolExpr({ kind: "state", path: ["notes"], source: "data" }, boolCtx),
      "state.data.notes",
    );
    assert.equal(boolCollector.cachedTextEditors.has("notes"), false);
    assert.equal(
      emitIrBoolExpr({ kind: "state", path: ["notes"], source: "ui" }, boolCtx),
      "!state.ui.__draki_text_notes.is_empty()",
    );
    assert.equal(boolCollector.cachedTextEditors.has("notes"), true);

    // 2. emitContractActionArg: fresh collector proves caching and data name-collision isolation.
    const actionCollector = new AutoMessageCollector([
      { id: "notes", kind: "text_editor", initial: "draft" },
    ]);
    const actionCtx = makeCtx(actionCollector);
    assert.equal(
      emitUnitMessageExpr(
        {
          kind: "contract_action",
          variant: "SaveNotes",
          args: [{ kind: "state", path: ["notes"], source: "data" }],
        },
        "Button",
        "onClick",
        actionCtx,
      ),
      "RouteEvent::Local(page_home_data::Message::SaveNotes(state.data.notes.clone()))",
    );
    assert.equal(actionCollector.cachedTextEditors.has("notes"), false);
    assert.equal(
      emitUnitMessageExpr(
        {
          kind: "contract_action",
          variant: "SaveNotes",
          args: [{ kind: "state", path: ["notes"], source: "ui" }],
        },
        "Button",
        "onClick",
        actionCtx,
      ),
      "RouteEvent::Local(page_home_data::Message::SaveNotes(state.ui.__draki_text_notes.clone()))",
    );
    assert.equal(actionCollector.cachedTextEditors.has("notes"), true);

    // 3. emitAsStrExpr: fresh collectors for state and expr(state) text_editor + lifetime safety checks.
    const strStateCollector = new AutoMessageCollector([
      { id: "notes", kind: "text_editor", initial: "draft" },
    ]);
    const strStateCtx = makeCtx(strStateCollector);
    assert.equal(
      emitAsStrExpr({ kind: "state", path: ["notes"], source: "ui" }, strStateCtx),
      "state.ui.__draki_text_notes.as_str()",
    );
    assert.equal(strStateCollector.cachedTextEditors.has("notes"), true);

    const strExprCollector = new AutoMessageCollector([
      { id: "notes", kind: "text_editor", initial: "draft" },
    ]);
    const strExprCtx = makeCtx(strExprCollector);
    assert.equal(
      emitAsStrExpr(
        { kind: "expr", expr: { kind: "state", path: ["notes"], source: "ui" } },
        strExprCtx,
      ),
      "state.ui.__draki_text_notes.as_str()",
    );
    assert.equal(strExprCollector.cachedTextEditors.has("notes"), true);

    assert.equal(
      emitAsStrExpr({ kind: "state", path: ["title"], source: "data" }, strExprCtx),
      "AsRef::<str>::as_ref(&state.data.title)",
    );
    assert.equal(emitAsStrExpr({ kind: "param", name: "slug" }, strExprCtx), "params.slug");
    assert.equal(emitAsStrExpr({ kind: "route_pathname" }, strExprCtx), "router.pathname()");
    assert.equal(
      emitAsStrExpr({ kind: "route_query", key: "tab" }, strExprCtx),
      'router.query("tab").unwrap_or("")',
    );
    assert.equal(emitAsStrExpr({ kind: "theme_name" }, strExprCtx), "theme_mode.as_str()");
    assert.equal(
      emitAsStrExpr({ kind: "expr", expr: { kind: "literal_string", value: "ok" } }, strExprCtx),
      '"ok"',
    );
    assert.equal(
      emitAsStrExpr({ kind: "expr", expr: { kind: "param", name: "slug" } }, strExprCtx),
      "params.slug",
    );
    assert.equal(
      emitAsStrExpr({ kind: "expr", expr: { kind: "route_pathname" } }, strExprCtx),
      "router.pathname()",
    );
    assert.equal(
      emitAsStrExpr({ kind: "expr", expr: { kind: "theme_name" } }, strExprCtx),
      "theme_mode.as_str()",
    );
    assert.equal(
      emitAsStrExpr({ kind: "loop_item", var_name: "row", path: ["label"] }, strExprCtx),
      "AsRef::<str>::as_ref(&row.label)",
    );

    const computedExpr = {
      kind: "expr" as const,
      expr: { kind: "method_call" as const, method: "active_label", args: [] },
    };
    assert.throws(
      () => emitAsStrExpr(computedExpr, strExprCtx),
      (err) => err instanceof StaticEvalError && err.message.includes("computed expression"),
    );
    assert.equal(
      emitAsStrExpr(computedExpr, strExprCtx, '""', true),
      "AsRef::<str>::as_ref(&state.data.active_label())",
    );

    const ownedLoopCtx = { ...strExprCtx, loopItemOwned: true };
    const localBorrowLoopCtx = { ...strExprCtx, loopItemLocalBorrow: true };
    assert.throws(
      () => emitAsStrExpr({ kind: "loop_item", var_name: "item", path: [] }, ownedLoopCtx),
      (err) => err instanceof StaticEvalError && err.message.includes("owned or locally hoisted"),
    );
    assert.throws(
      () =>
        emitAsStrExpr(
          { kind: "expr", expr: { kind: "loop_item", var_name: "item", path: [] } },
          ownedLoopCtx,
        ),
      (err) => err instanceof StaticEvalError && err.message.includes("owned or locally hoisted"),
    );
    assert.throws(
      () => emitAsStrExpr({ kind: "loop_item", var_name: "item", path: [] }, localBorrowLoopCtx),
      (err) => err instanceof StaticEvalError && err.message.includes("owned or locally hoisted"),
    );
    assert.equal(
      emitAsStrExpr({ kind: "loop_item", var_name: "item", path: [] }, ownedLoopCtx, '""', true),
      "AsRef::<str>::as_ref(&item)",
    );

    // 4. emitAutoStateModule emits cached __draki_text_notes field, Default init, and edit-time refresh.
    boolCollector.registerWidgetAction("notes", "text_editor");
    const emittedUi = emitAutoStateModule("page_home_ui", "UiState", "UiMessage", boolCollector);
    assert.ok(emittedUi.code.includes("pub __draki_text_notes: String,"));
    assert.ok(emittedUi.code.includes('__draki_text_notes: "draft".to_string(),'));
    assert.ok(emittedUi.code.includes("self.__draki_text_notes = self.notes.text();"));

    // 5. emitFloatValueExpr: state, field loop_item, borrowed/owned scalar loop_item, op_var, method_call, Slider/Progress.
    assert.equal(
      emitFloatValueExpr({ kind: "state", path: ["total"], source: "data" }, strExprCtx),
      "(state.data.total) as f32",
    );
    assert.equal(
      emitFloatValueExpr({ kind: "loop_item", var_name: "row", path: ["score"] }, strExprCtx),
      "(row.score) as f32",
    );
    assert.equal(
      emitFloatValueExpr({ kind: "loop_item", var_name: "item", path: [] }, strExprCtx),
      "(*item) as f32",
    );
    assert.equal(
      emitFloatValueExpr({ kind: "loop_item", var_name: "item", path: [] }, ownedLoopCtx),
      "(item) as f32",
    );
    assert.equal(
      emitFloatValueExpr(
        { kind: "expr", expr: { kind: "op_var", name: "x" } },
        strExprCtx,
      ),
      "(*x) as f32",
    );
    assert.equal(
      emitFloatValueExpr(
        { kind: "expr", expr: { kind: "loop_item", var_name: "item", path: [] } },
        strExprCtx,
      ),
      "(*item) as f32",
    );
    assert.equal(
      emitFloatValueExpr(
        { kind: "expr", expr: { kind: "method_call", method: "pct", args: [] } },
        strExprCtx,
      ),
      "(state.data.pct()) as f32",
    );

    const state = createStateProxy<{ level: number }>();
    const onLevel = createContractAction<[number]>("SetLevel", { payload: true });
    const sliderIr = validateAndLowerNode(
      <Column>
        <Slider min={0} max={100} value={state.level} onChange={onLevel} />
        <Progress min={0} max={100} value={state.level} />
      </Column>,
    );
    const widgetRust = emitNode(sliderIr, strExprCtx);
    assert.ok(widgetRust.includes("iced::widget::slider(0.0_f32..=100.0_f32, (state.level) as f32,"));
    assert.ok(
      widgetRust.includes("iced::widget::progress_bar(0.0_f32..=100.0_f32, (state.level) as f32)"),
    );
  });

  test("formatRustCode handles ENOENT, exit 0 stdout/empty, non-zero stderr, EACCES, and EPIPE deterministically via PATH shims", (t) => {
    const tmpDir = mkdtempSync(join(tmpdir(), "draki-iced-rustfmt-"));
    const shimPath = join(tmpDir, "rustfmt");
    const origPath = process.env.PATH;
    const raw = "fn  demo(  ) { let x=1; }\n";
    const captured: string[] = [];
    const stderrMock = t.mock.method(process.stderr, "write", (chunk: string | Uint8Array) => {
      captured.push(typeof chunk === "string" ? chunk : Buffer.from(chunk).toString("utf8"));
      return true;
    });

    const installShim = (script: string, mode = 0o755) => {
      rmSync(shimPath, { force: true });
      writeFileSync(shimPath, script, "utf8");
      chmodSync(shimPath, mode);
      // formatRustCode caches rustfmt availability and results; a new shim means a new binary.
      resetRustfmtCache();
    };

    try {
      // (a) ENOENT: empty PATH dir -> silent fallback
      process.env.PATH = tmpDir;
      resetRustfmtCache();
      assert.equal(formatRustCode(raw), raw);
      assert.equal(stderrMock.mock.callCount(), 0);

      // (b) Exit 0 with formatted stdout
      installShim("#!/bin/sh\nprintf 'fn demo() {\\n    let x = 1;\\n}\\n'\n");
      assert.equal(formatRustCode(raw), "fn demo() {\n    let x = 1;\n}\n");
      assert.equal(stderrMock.mock.callCount(), 0);

      // (c) Exit 0 with empty stdout -> silent fallback to raw
      installShim("#!/bin/sh\nexit 0\n");
      assert.equal(formatRustCode(raw), raw);
      assert.equal(stderrMock.mock.callCount(), 0);

      // (d) Non-zero exit with stderr diagnostic forwarded
      captured.length = 0;
      installShim("#!/bin/sh\necho 'error: expected item' >&2\nexit 1\n");
      assert.equal(formatRustCode(raw), raw);
      assert.ok(
        captured.join("").includes("[draki] rustfmt failed (exit code 1): error: expected item"),
        `unexpected stderr: ${captured.join("")}`,
      );

      // (e) Non-ENOENT spawn error (EACCES)
      captured.length = 0;
      installShim("#!/bin/sh\nexit 0\n", 0o644);
      assert.equal(formatRustCode(raw), raw);
      assert.ok(
        captured.join("").includes("[draki] rustfmt failed (EACCES)"),
        `unexpected EACCES stderr: ${captured.join("")}`,
      );

      // (f) Early-exit EPIPE on large stdin still forwards rustfmt stderr diagnostic
      captured.length = 0;
      installShim("#!/bin/sh\nexec <&-\necho 'error: syntax boom' >&2\nexit 1\n", 0o755);
      const largeInput = "fn x() {}\n".repeat(20_000);
      assert.equal(formatRustCode(largeInput), largeInput);
      const epipeMsg = captured.join("");
      assert.ok(
        epipeMsg.includes("[draki] rustfmt failed") && epipeMsg.includes("error: syntax boom"),
        `expected stderr diagnostic on early-exit/EPIPE, got: ${epipeMsg}`,
      );
    } finally {
      if (origPath === undefined) {
        delete process.env.PATH;
      } else {
        process.env.PATH = origPath;
      }
      rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  test("dereferences borrowed &bool op_var and loop_item in list_bool ops and <For>/<Show> without double-deref", () => {
    const model = createContractModelProxy<{
      readonly flags: ListExpr<boolean>;
      readonly gate: boolean;
      readonly todos: ReadonlyArray<{ done: boolean; title: string }>;
    }>({
      fields: { flags: "list_bool", gate: "bool" },
    });

    const ctx = {
      mode: { kind: "routed_page" as const, pages: [] },
      dataReceiver: "state.data",
    };

    const tree = validateAndLowerNode(
      <Column>
        <Show when={model.flags.any((f) => f.and(model.gate))}>
          <Text>AnyTrue</Text>
        </Show>
        <Show when={model.flags.all((f) => f.or(model.gate))}>
          <Text>AllTrue</Text>
        </Show>
        <Text>{model.flags.count((f) => f)}</Text>
        <Text>{model.flags.filter((f) => f.not()).len()}</Text>
        <Column>
          {model.flags.each((f) => (
            <Show when={f}>
              <Text>On</Text>
            </Show>
          ))}
        </Column>
        <Column>
          {model.flags.each((f) => (
            <Show when={f.not()}>
              <Text>Off</Text>
            </Show>
          ))}
        </Column>
        <Column>
          {model.flags.filter((f) => f).each((f) => (
            <Show when={f}>
              <Text>BorrowedFilterOn</Text>
            </Show>
          ))}
        </Column>
        <Column>
          {model.flags.reverse().each((f) => (
            <Show when={f}>
              <Text>OwnedOn</Text>
            </Show>
          ))}
        </Column>
        <Column>
          <For each={model.todos}>
            {(t) => (
              <Show when={t.done}>
                <Text>{t.title}</Text>
              </Show>
            )}
          </For>
        </Column>
      </Column>,
    );

    const rust = emitNode(tree, ctx);
    assert.match(rust, /draki_ops::any\(&state\.data\.flags, \|(__u\d+)\| draki_ops::and\(\*\1, state\.data\.gate\)\)/);
    assert.match(rust, /draki_ops::all\(&state\.data\.flags, \|(__u\d+)\| draki_ops::or\(\*\1, state\.data\.gate\)\)/);
    assert.match(rust, /draki_ops::count\(&state\.data\.flags, \|(__u\d+)\| \*\1\)/);
    // Read-only `.filter(...).len()` / `<For each={filter}>` borrow via `filter_ref`.
    assert.match(rust, /draki_ops::len\(draki_ops::filter_ref\(&state\.data\.flags, \|(__u\d+)\| draki_ops::not\(\*\1\)\)\)/);
    assert.match(rust, /draki_ops::filter_ref\(&state\.data\.flags, \|(__u\d+)\| \*\1\)\.into_iter\(\)/);
    assert.doesNotMatch(rust, /draki_ops::filter\(/);
    // Borrowed `.iter()` loop_item derefs once (`*item`), never double-derefs (`**item`).
    assert.ok(rust.includes("state.data.flags.iter().map(|item| iced::Element::from(if *item {"), rust);
    assert.ok(
      rust.includes("state.data.flags.iter().map(|item| iced::Element::from(if draki_ops::not(*item) {"),
      rust,
    );
    // Borrowed `filter_ref(...).into_iter()` yields `&bool`: derefs exactly once (`*item`).
    assert.ok(
      rust.includes('.into_iter().map(|item| iced::Element::from(if *item { iced::Element::from(iced::widget::text("BorrowedFilterOn"))'),
      rust,
    );
    // Owned `reverse(...).into_iter()` yields `bool` by value: no `*` deref.
    assert.ok(
      rust.includes('draki_ops::reverse(&state.data.flags).into_iter().map(|item| iced::Element::from(if item {'),
      rust,
    );
    assert.ok(!rust.includes("**item"), rust);
    // Struct field loop_item uses `item.done` without `*`.
    assert.ok(rust.includes("if item.done {"), rust);
    assert.ok(!rust.includes("**"), `unexpected double-deref in emitted Rust:\n${rust}`);

    // Direct helper checks for borrowed vs owned loop_item and op_var with/without field path
    assert.equal(emitIrBoolExpr({ kind: "op_var", name: "__u0" }, ctx), "*__u0");
    assert.equal(emitIrBoolExpr({ kind: "op_var", name: "__u0", path: ["active"] }, ctx), "__u0.active");
    assert.equal(
      emitBoolExpr({ kind: "loop_item", var_name: "item", path: [] }, ctx, "when"),
      "*item",
    );
    assert.equal(
      emitBoolExpr(
        { kind: "loop_item", var_name: "item", path: [] },
        { ...ctx, loopItemOwned: true },
        "when",
      ),
      "item",
    );
    assert.equal(
      emitBoolExpr({ kind: "loop_item", var_name: "item", path: ["done"] }, ctx, "when"),
      "item.done",
    );
  });

  test("emits JSON payloads via super::__draki_json_string for i18n plugin effects to prevent newline parameter smuggling", (t) => {
    const collector = new AutoMessageCollector([
      { id: "user_input", kind: "string", initial: "" },
      { id: "dyn_key", kind: "string", initial: "banner" },
      { id: "dyn_param", kind: "string", initial: "role:str" },
      { id: "count", kind: "int", initial: 3 },
      { id: "ratio", kind: "float", initial: 1.5 },
      { id: "active", kind: "bool", initial: true },
      { id: "out", kind: "string", initial: "" },
    ]);

    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "resolve",
        args: [
          { kind: "string", value: "banner" },
          { kind: "string", value: "name:str" },
          { kind: "state", field: "user_input" },
          { kind: "string", value: "count:num" },
          { kind: "state", field: "count" },
          { kind: "string", value: "ratio:num" },
          { kind: "state", field: "ratio" },
          { kind: "string", value: "active:bool" },
          { kind: "state", field: "active" },
        ],
        target_field: "out",
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "resolve",
        args: [{ kind: "state", field: "dyn_key" }],
        target_field: "out",
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "resolve",
        args: [
          { kind: "string", value: "banner" },
          { kind: "state", field: "dyn_param" },
          { kind: "state", field: "user_input" },
        ],
        target_field: "out",
      },
    ]);
    // nativeTypeMatchesHint: false (`count:num` with string state) falls back to pair array.
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "resolve",
        args: [
          { kind: "string", value: "banner" },
          { kind: "string", value: "count:num" },
          { kind: "state", field: "user_input" },
        ],
        target_field: "out",
      },
    ]);
    // Duplicate resolved keys fall back to ordered pair array instead of duplicate JSON object members.
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "resolve",
        args: [
          { kind: "string", value: "banner" },
          { kind: "string", value: "name:str" },
          { kind: "string", value: "First" },
          { kind: "string", value: "name:str" },
          { kind: "string", value: "Second" },
        ],
        target_field: "out",
      },
    ]);
    // Numeric literal boundaries (-0, > i32::MAX, float, NaN) and braces in JSON keys.
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "resolve",
        args: [
          { kind: "string", value: "metrics" },
          { kind: "string", value: "negZero:num" },
          { kind: "number", value: -0 },
          { kind: "string", value: "bigInt:num" },
          { kind: "number", value: 3_000_000_000 },
          { kind: "string", value: "flt:num" },
          { kind: "number", value: 2.5 },
          { kind: "string", value: "badNum:num" },
          { kind: "number", value: Number.NaN },
          { kind: "string", value: "k{0}:str" },
          { kind: "string", value: "val" },
        ],
        target_field: "out",
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "set_locale",
        args: [{ kind: "state", field: "user_input" }],
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "clear_overrides",
        args: [],
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "clear_overrides",
        args: [{ kind: "state", field: "user_input" }],
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "load_json",
        args: [
          { kind: "string", value: "fr" },
          { kind: "state", field: "user_input" },
        ],
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "load_file",
        args: [
          { kind: "string", value: "fr" },
          { kind: "state", field: "user_input" },
        ],
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "set_override",
        args: [
          { kind: "string", value: "en" },
          { kind: "string", value: "greeting" },
          { kind: "state", field: "user_input" },
        ],
      },
    ]);
    collector.registerAction([
      {
        op: "plugin_effect",
        plugin: "i18n",
        command: "remove_override",
        args: [
          { kind: "string", value: "en" },
          { kind: "state", field: "user_input" },
        ],
      },
    ]);

    const mod = emitAutoStateModule("page_i18n_sec", "State", "Message", collector);
    assert.ok(
      mod.code.includes(
        'format!("{{\\"key\\":{},\\"args\\":{{\\"name\\":{},\\"count\\":{},\\"ratio\\":{},\\"active\\":{}}}}}", super::__draki_json_string("banner"), super::__draki_json_string(&self.user_input), self.count, if self.ratio.is_finite() { self.ratio.to_string() } else { super::__draki_json_string(&self.ratio.to_string()) }, self.active)',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes('format!("{{\\"key\\":{}}}", super::__draki_json_string(&self.dyn_key))'),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'format!("{{\\"key\\":{},\\"args\\":[[{},{}]]}}", super::__draki_json_string("banner"), super::__draki_json_string(&self.dyn_param), super::__draki_json_string(&self.user_input))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'format!("{{\\"key\\":{},\\"args\\":[[{},{}]]}}", super::__draki_json_string("banner"), super::__draki_json_string("count:num"), super::__draki_json_string(&self.user_input))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'format!("{{\\"key\\":{},\\"args\\":[[{},{}],[{},{}]]}}", super::__draki_json_string("banner"), super::__draki_json_string("name:str"), super::__draki_json_string("First"), super::__draki_json_string("name:str"), super::__draki_json_string("Second"))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'format!("{{\\"key\\":{},\\"args\\":{{\\"negZero\\":{},\\"bigInt\\":{},\\"flt\\":{},\\"badNum\\":{},\\"k{{0}}\\":{}}}}}", super::__draki_json_string("metrics"), 0, 3000000000_i64, 2.5_f64, super::__draki_json_string("NaN"), super::__draki_json_string("val"))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'draki_runtime::PluginEvent::new("i18n", "set_locale", format!("{{\\"locale\\":{}}}", super::__draki_json_string(&self.user_input)))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes('draki_runtime::PluginEvent::new("i18n", "clear_overrides", "{}".to_string())'),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'draki_runtime::PluginEvent::new("i18n", "clear_overrides", format!("{{\\"locale\\":{}}}", super::__draki_json_string(&self.user_input)))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'format!("{{\\"locale\\":{},\\"json\\":{}}}", super::__draki_json_string("fr"), super::__draki_json_string(&self.user_input))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'format!("{{\\"locale\\":{},\\"path\\":{}}}", super::__draki_json_string("fr"), super::__draki_json_string(&self.user_input))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", super::__draki_json_string("en"), super::__draki_json_string("greeting"), super::__draki_json_string(&self.user_input))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'format!("{{\\"locale\\":{},\\"key\\":{}}}", super::__draki_json_string("en"), super::__draki_json_string(&self.user_input))',
      ),
      mod.code,
    );
    assert.doesNotMatch(
      mod.code,
      /format!\("(?:\{\}\\n)+\{\}"/,
      "i18n effects must not fall back to newline-delimited payloads",
    );

    const fmt = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
      input: mod.code,
      encoding: "utf8",
    });
    if (fmt.error && (fmt.error as NodeJS.ErrnoException).code === "ENOENT") {
      t.skip("rustfmt not installed; skipped syntax validation");
      return;
    }
    assert.equal(fmt.status, 0, `generated Iced i18n module failed rustfmt:\n${fmt.stderr ?? ""}`);
  });

  test("createIcedEmitHelpers implements emitLoopChild, emitFloatExpr, emitItemsSliceExpr, and route/scoped callbacks", () => {
    const collector = new AutoMessageCollector([
      { id: "offset", kind: "float", initial: 0 },
      { id: "items", kind: "string_list", initial: ["a", "b"] },
      { id: "row_tags", kind: "string_list", initial: [], scoped_by_index: true },
      { id: "row_tags_init", kind: "string_list", initial: ["seed"], scoped_by_index: true },
      { id: "row_note", kind: "string", initial: "", scoped_by_index: true },
    ]);
    const repeatedExpr = {
      kind: "op_call" as const,
      op: "reverse",
      is_list: true,
      args: [{ kind: "state" as const, path: ["items"], source: "ui" as const }],
    };
    const hoistPool = createViewHoistPool({
      tag: "Column",
      props: {},
      children: [
        { kind: "expr", expr: repeatedExpr },
        { kind: "expr", expr: repeatedExpr },
      ],
    });
    const ctx = {
      mode: {
        kind: "routed_page" as const,
        pages: [{ segments: [], variantName: "Home" }],
        msgPath: "page_home::Message",
      },
      dataReceiver: "state.data",
      uiReceiver: "state.ui",
      autoMessages: collector,
      hoistPool,
    };

    const helpers = createIcedEmitHelpers(ctx, emitNode);

    // 1. emitLoopChild: borrowed vs owned vs localBorrow at depth 0 and nested depth 1
    const itemTextNode = {
      tag: "Text" as const,
      props: {},
      children: [{ kind: "loop_item" as const, var_name: "item", path: ["title"] }],
    };
    assert.equal(
      helpers.emitLoopChild!(itemTextNode, { indexVar: "index" }),
      "iced::widget::text(&item.title)",
    );
    assert.equal(
      helpers.emitLoopChild!(itemTextNode, { indexVar: "index", itemOwned: true }),
      "iced::widget::text(item.title.clone())",
    );
    assert.equal(
      helpers.emitLoopChild!(itemTextNode, { indexVar: "index", itemLocalBorrow: true }),
      "iced::widget::text(item.title.clone())",
    );

    const nestedItemTextNode = {
      tag: "Text" as const,
      props: {},
      children: [{ kind: "loop_item" as const, var_name: "item_1", path: [] }],
    };
    assert.equal(
      helpers.emitLoopChild!(nestedItemTextNode, { indexVar: "index_1", itemOwned: true }),
      "iced::widget::text(item_1.clone())",
    );

    // 2. emitFloatExpr
    assert.equal(helpers.emitFloatExpr!(undefined, "12.0_f32"), "12.0_f32");
    assert.equal(helpers.emitFloatExpr!({ kind: "number", value: 42 }), "42.0_f32");
    assert.equal(
      helpers.emitFloatExpr!({ kind: "state", path: ["offset"], source: "ui" }),
      "(state.ui.offset) as f32",
    );
    assert.equal(
      helpers.emitFloatExpr!({ kind: "loop_index", var_name: "index" }),
      "(index) as f32",
    );
    assert.equal(
      helpers.emitFloatExpr!({
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "num_add",
          args: [
            { kind: "state", path: ["offset"], source: "ui" },
            { kind: "literal_number", value: 8 },
          ],
        },
      }),
      "(draki_ops::num_add((state.ui.offset) as f64, 8.0_f64)) as f32",
    );

    // 3. emitItemsSliceExpr: state, scoped state (empty & non-empty initial), loop_item, expr, hoisted expr, string_list
    assert.equal(
      helpers.emitItemsSliceExpr!({ kind: "state", path: ["items"], source: "ui" }),
      "&state.ui.items",
    );
    assert.equal(
      helpers.emitItemsSliceExpr!({
        kind: "state",
        path: ["row_tags"],
        source: "ui",
        index_var: "index",
      }),
      "state.ui.row_tags.get(&index).map(Vec::as_slice).unwrap_or(&[])",
    );
    assert.match(
      helpers.emitItemsSliceExpr!({
        kind: "state",
        path: ["row_tags_init"],
        source: "ui",
        index_var: "index",
      }),
      /LazyLock<Vec<String>>[\s\S]*?state\.ui\.row_tags_init\.get\(&index\)\.map\(Vec::as_slice\)/,
    );
    assert.equal(
      helpers.emitItemsSliceExpr!({ kind: "loop_item", var_name: "item", path: ["tags"] }),
      "&item.tags",
    );
    assert.equal(
      helpers.emitItemsSliceExpr!({ kind: "expr", expr: repeatedExpr }),
      "&__draki_c0",
    );
    assert.equal(
      helpers.emitItemsSliceExpr!({
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "filter",
          is_list: true,
          args: [
            { kind: "state", path: ["items"], source: "ui" },
            { kind: "op_lambda", params: ["__u0"], body: { kind: "literal_bool", value: true } },
          ],
        },
      }),
      "&(draki_ops::filter(&state.ui.items, |__u0| true))",
    );
    assert.equal(
      helpers.emitItemsSliceExpr!({ kind: "string_list", values: ["x", "y"] }),
      '&["x", "y"]',
    );

    // 4. isUnitAction & emitEventCallback with route_action and scoped local_setter
    assert.equal(helpers.isUnitAction({ kind: "route_action", action: "push", href: "/docs" }), true);
    assert.equal(helpers.isUnitAction({ kind: "router_action", action: "clear_error" }), true);
    assert.equal(
      helpers.emitEventCallback({
        val: { kind: "local_setter", field: "row_note", valueKind: "string", index_var: "index" },
        tag: "VirtualList",
        propName: "onSelect",
        eventParam: "ev",
        eventType: "String",
        payloadExpr: "ev",
      }),
      "move |ev| RouteEvent::Local(page_home::Message::SetRowNote(index, ev))",
    );
  });

  test("emitIrExpr and emitIrBoolExpr handle literal_struct and literal_struct_list with schema qualification", () => {
    const collector = new AutoMessageCollector([
      {
        id: "user",
        kind: "struct",
        struct_name: "UiUser",
        fields: [
          { name: "name", rust_name: "name", kind: "string" },
          {
            name: "meta",
            rust_name: "meta",
            kind: "struct",
            struct_name: "UiUserMeta",
            struct_fields: [
              { name: "score", rust_name: "score", kind: "float" },
              { name: "active", rust_name: "active", kind: "bool" },
            ],
          },
          {
            name: "badges",
            rust_name: "badges",
            kind: "struct_list",
            struct_name: "UiUserBadgesItem",
            struct_fields: [{ name: "title", rust_name: "title", kind: "string" }],
          },
        ],
        initial: {
          name: "Ada",
          meta: { score: 1.5, active: true },
          badges: [],
        },
      },
    ]);
    const ctx = {
      uiModPath: "page_home_ui",
      autoMessages: collector,
      mode: { kind: "routed_page" as const, pages: [], msgPath: "page_home_ui::UiMessage" },
    };

    assert.equal(
      emitIrExpr(
        {
          kind: "literal_struct",
          struct_name: "UiUserMeta",
          fields: {
            score: { kind: "literal_number", value: 2 },
            active: { kind: "literal_bool", value: true },
          },
        },
        ctx,
      ),
      "page_home_ui::UiUserMeta { score: 2.0_f32, active: true }",
    );
    assert.equal(
      emitIrExpr(
        {
          kind: "literal_struct_list",
          struct_name: "UiUserBadgesItem",
          items: [{ title: { kind: "literal_string", value: "Core" } }],
        },
        ctx,
      ),
      'vec![page_home_ui::UiUserBadgesItem { title: "Core".to_string() }]',
    );
    assert.equal(
      emitIrExpr(
        {
          kind: "literal_struct_list",
          struct_name: "UiUserBadgesItem",
          items: [],
        },
        ctx,
      ),
      "Vec::<page_home_ui::UiUserBadgesItem>::new()",
    );
    assert.equal(
      emitIrBoolExpr(
        { kind: "literal_struct", struct_name: "UiUserMeta", fields: {} },
        ctx,
      ),
      "true",
    );
    assert.equal(
      emitIrBoolExpr(
        { kind: "literal_struct_list", struct_name: "UiUserBadgesItem", items: [] },
        ctx,
      ),
      "false",
    );
    assert.equal(
      emitIrBoolExpr(
        {
          kind: "literal_struct_list",
          struct_name: "UiUserBadgesItem",
          items: [{ title: { kind: "literal_string", value: "Core" } }],
        },
        ctx,
      ),
      "true",
    );
  });

  test("emitted filter_ref expressions type-check and borrow-check with rustc against draki-ops", (t) => {
    const rustcProbe = spawnSync("rustc", ["--version"], { encoding: "utf8" });
    if (rustcProbe.error && (rustcProbe.error as NodeJS.ErrnoException).code === "ENOENT") {
      t.skip("rustc not installed; skipped borrow-check validation");
      return;
    }
    assert.ifError(rustcProbe.error);
    assert.equal(
      rustcProbe.status,
      0,
      `rustc --version failed (status ${rustcProbe.status}): ${rustcProbe.stderr}`,
    );

    const model = createContractModelProxy<{
      readonly tasks: ListExpr<{ readonly title: StrExpr; readonly done: BoolExpr; readonly urgent: BoolExpr }>;
      readonly groups: ListExpr<{ readonly items: ListExpr<string> }>;
      readonly flags: ListExpr<boolean>;
      readonly query: StrExpr;
      visible_items(): ListExpr<string>;
      fresh_items(): ListExpr<string>;
      extra_items(): ListExpr<string>;
    }>({
      structs: {
        Task: { title: "str", done: "bool", urgent: "bool" },
        Group: { items: "list_str" },
      },
      fields: {
        tasks: { listStruct: "Task" },
        groups: { listStruct: "Group" },
        flags: "list_bool",
        query: "str",
      },
      getters: {
        visible_items: { kind: "list_str", isList: true },
        fresh_items: { kind: "list_str", isList: true },
        extra_items: { kind: "list_str", isList: true },
      },
    });

    const active = model.tasks.filter((t) => t.done.not());
    const chained = active.filter((t) => t.title.containsCi(model.query));

    const root = validateAndLowerNode(
      <Column>
        <Text>{active.len()}</Text>
        <Show when={active.isEmpty()}>
          <Text>Empty</Text>
        </Show>
        <Show when={model.flags.any((f) => f).and(active as unknown as BoolExpr)}>
          <Text>FlagAndActive</Text>
        </Show>
        <For each={active}>{(t) => <Text>{t.title}</Text>}</For>
        <Text>{chained.len()}</Text>
        <Show when={chained.any((t) => t.urgent)}>
          <Text>Urgent</Text>
        </Show>
        <Show when={model.flags.filter((f) => f).all((f) => f)}>
          <Text>AllTrue</Text>
        </Show>
        <Text>{model.flags.filter((f) => f).count((f) => f)}</Text>
        {/* Nested loop_item and op_var filter sources on non-Clone Group */}
        <For each={model.groups}>
          {(g) => <Text>{g.items.filter((s) => s.containsCi(model.query)).len()}</Text>}
        </For>
        <Show when={model.groups.any((g) => g.items.filter((s) => s.containsCi("a")).len().gt(0))}>
          <Text>GroupMatch</Text>
        </Show>
        {/* Hoisted getter (used twice) -> localBorrow filter_ref(&__draki_cN, ...) */}
        <Text>{model.visible_items().filter((s) => s.containsCi("a")).len()}</Text>
        <For each={model.visible_items().filter((s) => s.containsCi("b"))}>
          {(s) => <Text>{s}</Text>}
        </For>
        {/* Unhoisted temporary getters -> filter_ref on .len(), owned filter fallback in <For> */}
        <Text>{model.extra_items().filter((s) => s.containsCi("a")).len()}</Text>
        <For each={model.fresh_items().filter((s) => s.containsCi("b"))}>
          {(s) => <Text>{s}</Text>}
        </For>
      </Column>,
    );

    const hoistPool = createViewHoistPool(root);
    const ctx = {
      mode: { kind: "routed_page" as const, pages: [] },
      dataReceiver: "state",
      hoistPool,
    };
    const bodyExpr = emitNode(root, ctx);
    const lets = hoistPool.emitLetStatements("    ").join("\n");
    const generated = `${lets}\n${bodyExpr}`;

    // Verify Clone-able paths genuinely emit `filter_ref` (not silently cloning via `filter`).
    assert.match(generated, /draki_ops::filter_ref\(&state\.flags,/);
    const hoistedVis = generated.match(/let (__draki_c\d+) = state\.visible_items\(\);/);
    assert.ok(hoistedVis, `expected visible_items() to hoist:\n${generated}`);
    assert.match(
      generated,
      new RegExp(`draki_ops::filter_ref\\(&${hoistedVis![1]!},`),
      `expected hoisted visible_items() to borrow via filter_ref:\n${generated}`,
    );
    assert.match(generated, /draki_ops::len\(draki_ops::filter_ref\(&\(state\.extra_items\(\)\),/);
    assert.match(generated, /draki_ops::filter\(state\.fresh_items\(\),/);
    assert.match(generated, /draki_ops::filter_ref\(&item\.items,/);
    assert.match(generated, /draki_ops::filter_ref\(&__u\d+\.items,/);

    const dir = mkdtempSync(join(tmpdir(), "draki-filter-ref-check-"));
    try {
      const opsLib = fileURLToPath(new URL("../../../crates/draki-ops/src/lib.rs", import.meta.url));
      const rlibPath = join(dir, "libdraki_ops.rlib");
      const buildOps = spawnSync(
        "rustc",
        ["--edition", "2024", "--crate-type", "lib", "--crate-name", "draki_ops", opsLib, "-o", rlibPath],
        { encoding: "utf8" },
      );
      assert.equal(buildOps.status, 0, `failed to compile draki_ops:\n${buildOps.stderr}`);

      // Minimal stub for `iced::Element<'a, M>` + `iced::widget::{Column, text}` so we
      // verify real Rust lifetime/borrow-checking on non-`Clone` `Task` structs.
      const harnessPath = join(dir, "check.rs");
      const harness = `
#![deny(warnings)]
use std::marker::PhantomData;

pub mod iced {
    use std::marker::PhantomData;
    pub struct Element<'a, M>(PhantomData<(&'a (), M)>);
    impl<'a, M> Element<'a, M> {
        pub fn from<T: Into<Element<'a, M>>>(v: T) -> Self { v.into() }
    }
    pub mod widget {
        use super::Element;
        use std::marker::PhantomData;
        pub struct Text<'a>(PhantomData<&'a ()>);
        impl<'a, M> From<Text<'a>> for Element<'a, M> {
            fn from(_: Text<'a>) -> Self { Element(PhantomData) }
        }
        pub fn text<'a>(_s: impl Into<std::borrow::Cow<'a, str>>) -> Text<'a> { Text(PhantomData) }
        pub struct Column<'a, M>(PhantomData<(&'a (), M)>);
        impl<'a, M> Column<'a, M> {
            pub fn new() -> Self { Self(PhantomData) }
            pub fn push(self, _e: impl Into<Element<'a, M>>) -> Self { self }
            pub fn extend(self, _it: impl IntoIterator<Item = Element<'a, M>>) -> Self { self }
        }
        impl<'a, M> From<Column<'a, M>> for Element<'a, M> {
            fn from(_: Column<'a, M>) -> Self { Element(PhantomData) }
        }
    }
}

// Deliberately NOT Clone: proves filter_ref + hoisted .iter().copied() + chained filters
// never require Clone on read-only paths.
pub struct Task {
    pub title: String,
    pub done: bool,
    pub urgent: bool,
}

pub struct Group {
    pub items: Vec<String>,
}

pub struct State {
    pub tasks: Vec<Task>,
    pub groups: Vec<Group>,
    pub flags: Vec<bool>,
    pub query: String,
}

impl State {
    pub fn visible_items(&self) -> Vec<String> {
        vec!["alpha".into(), "beta".into()]
    }
    pub fn fresh_items(&self) -> Vec<String> {
        vec!["gamma".into()]
    }
    pub fn extra_items(&self) -> Vec<String> {
        vec!["delta".into()]
    }
}

pub fn view<'a>(state: &'a State) -> iced::Element<'a, ()> {
    let _ = PhantomData::<&'a ()>;
${lets}
    (${bodyExpr}).into()
}
`;
      writeFileSync(harnessPath, harness, "utf8");
      const check = spawnSync(
        "rustc",
        [
          "--edition",
          "2024",
          "--crate-type",
          "lib",
          "--extern",
          `draki_ops=${rlibPath}`,
          harnessPath,
          "-o",
          join(dir, "libcheck.rlib"),
        ],
        { encoding: "utf8" },
      );
      assert.equal(
        check.status,
        0,
        `Generated filter_ref Rust failed rustc borrow/type check:\n${check.stderr}\n\n--- Generated ---\n${lets}\n${bodyExpr}`,
      );
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
