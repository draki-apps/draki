/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import {
  Column,
  For,
  Show,
  StaticEvalError,
  Table,
  Text,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  definePrimitive,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  withCompilerPlugins,
  type ListExpr,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import {
  GpuiBadge,
  GpuiButton,
  GpuiGlass,
  GpuiInput,
  GpuiMarkdown,
  GpuiResizable,
  GpuiSidebar,
  GpuiSurface,
  GpuiSwitch,
  GpuiTab,
  GpuiTabBar,
  emitGpuiNode,
  formatRustCode,
  generateGpuiAppRs,
} from "../src/index.ts";
import { ViewIdCounter } from "../src/emit.ts";
import { emitIrBoolExpr } from "../src/emit/expr.ts";
import { emitBoolExpr } from "../src/emit/messages.ts";
import { assertIdent, escapeRustString } from "../src/emit/primitives.ts";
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

describe("@draki/gpui-core GPUI-specific primitives", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("validates, lowers, and emits all GPUI primitives into valid GPUI 0.3 / gpui-component 1.1 Rust", () => {
    const state = createStateProxy<{
      query: string;
      markdown: string;
      darkGlass: boolean;
      collapsed: boolean;
      activeTab: string;
    }>();
    const onQuery = createContractAction<[string]>("SetQuery", { payload: true });
    const onToggle = createContractAction<[boolean]>("SetDarkGlass", { payload: true });
    const onTab = createContractAction<[string]>("SetTab");
    const onSave = createContractAction("Save");

    const raw = (
      <GpuiSurface variant="canvas" class="w-full h-full">
        <GpuiResizable axis="horizontal" id="workspace-split">
          <GpuiSidebar collapsed={state.collapsed} class="w-64 p-3">
            <GpuiInput
              id="search-box"
              value={state.query}
              onChange={onQuery}
              placeholder="Filter notes..."
              cleanable
            />
            <GpuiSwitch
              id="glass-toggle"
              label="Frosted Chrome"
              checked={state.darkGlass}
              onToggle={onToggle}
            />
          </GpuiSidebar>

          <GpuiGlass variant="chrome" class="w-full p-4 rounded-2xl">
            <GpuiTabBar variant="segmented" class="p-1 gap-1 rounded-full">
              <GpuiTab
                data-active={state.activeTab}
                class="px-3 py-1 rounded-full data-[active=write]:bg-white"
                onClick={onTab("write")}
              >
                Write
              </GpuiTab>
              <GpuiTab onClick={onTab("preview")}>Preview</GpuiTab>
            </GpuiTabBar>

            <GpuiBadge variant="accent" class="px-2 py-0.5 text-xs">
              Synced
            </GpuiBadge>

            <GpuiButton variant="primary" compact onClick={onSave}>
              Save
            </GpuiButton>

            <GpuiMarkdown id="doc-preview" source={state.markdown} selectable />
          </GpuiGlass>
        </GpuiResizable>
      </GpuiSurface>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "GpuiSurface");

    const rust = emitGpuiNode(ir, {
      mode: {
        kind: "routed_page",
        pages: [{ segments: [], variantName: "Home" }],
        msgPath: "page_home_msg::Message",
        appMsgVariant: "PageHome",
      },
      idCounter: new ViewIdCounter(),
    });

    assert.ok(rust.includes("draki_gpui_core::rgb_u8(20, 21, 26)"));
    assert.ok(rust.includes('gpui_component::h_resizable("workspace-split")'));
    assert.ok(rust.includes("gpui_component::resizable_panel()"));
    assert.ok(rust.includes("if state.collapsed { gpui::div().into_any_element() }"));
    assert.ok(rust.includes(".border_r(gpui::px(1.0_f32))"));
    assert.ok(rust.includes('inputs.ensure_input("search-box"'));
    assert.ok(rust.includes(".cleanable(true)"));
    assert.ok(rust.includes("page_home_msg::Message::SetQuery(val)"));
    assert.ok(
      rust.includes(
        'gpui_component::switch::Switch::new("glass-toggle").checked(state.dark_glass).label(gpui::SharedString::new_static("Frosted Chrome"))',
      ),
    );
    assert.ok(rust.includes("page_home_msg::Message::SetDarkGlass(*checked)"));
    assert.ok(rust.includes("draki_gpui_core::rgba_f32(28, 30, 36, 0.72_f32)"));
    assert.ok(rust.includes('AsRef::<str>::as_ref(&state.active_tab) == "write"'));
    assert.ok(rust.includes('page_home_msg::Message::SetTab("write".to_string())'));
    assert.ok(rust.includes('.rounded_full().child("Synced")'));
    assert.ok(rust.includes("gpui_component::button::Button::new("));
    assert.ok(rust.includes(".primary().compact()"));
    assert.ok(rust.includes('.label("Save")'));
    assert.ok(rust.includes("page_home_msg::Message::Save"));
    assert.ok(rust.includes('draki_gpui_core::render_markdown("doc-preview"'));
    assert.ok(rust.includes(".selectable(true)"));
  });

  test("rejects widget children inside leaf GPUI primitives", () => {
    const state = createStateProxy<{ query: string; checked: boolean }>();

    const cases: Array<[string, () => unknown]> = [
      [
        "GpuiInput",
        () =>
          validateAndLowerNode(
            <GpuiInput value={state.query}>
              <Text>Invalid child</Text>
            </GpuiInput>,
          ),
      ],
      [
        "GpuiSwitch",
        () =>
          validateAndLowerNode(
            <GpuiSwitch checked={state.checked}>
              <Text>Invalid child</Text>
            </GpuiSwitch>,
          ),
      ],
      [
        "GpuiMarkdown",
        () =>
          validateAndLowerNode(
            <GpuiMarkdown source="# Hello">
              <Text>Invalid child</Text>
            </GpuiMarkdown>,
          ),
      ],
    ];

    for (const [tag, run] of cases) {
      assert.throws(
        run,
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === tag &&
          /cannot contain nested widget node/.test(err.message),
        `expected leaf child rejection for <${tag}>`,
      );
    }
  });

  test("lowers and emits useUiState bindings across GPUI input, switch, and markdown", () => {
    const pageIr = runWithEvalContext({}, (ctx) => {
      const [md, setMd] = useUiState("# Hello GPUI", "md");
      const [enabled, setEnabled] = useUiState(true, "enabled");
      const root = validateAndLowerNode(
        <Column class="gap-3">
          <GpuiInput value={md} onChange={setMd} placeholder="Title" />
          <GpuiSwitch checked={enabled} onToggle={setEnabled} label="Live" />
          <GpuiMarkdown source={md} />
        </Column>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const rust = generateGpuiAppRs(
      {
        appDir: "/tmp/gpui-prim/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/gpui-prim/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: pageIr,
          },
        ],
      },
      "/tmp/gpui-prim/src/generated",
    );

    assert.ok(rust.includes("pub md: String,"));
    assert.ok(rust.includes("pub enabled: bool,"));
    assert.ok(rust.includes("SetMd(String)"));
    assert.ok(rust.includes("SetEnabled(bool)"));
    assert.ok(rust.includes("draki_gpui_core::render_markdown("));
  });

  test("emits glass/disabled GpuiButton div fallback, vertical resizable, right sidebar, and rejects unknown tags", () => {
    const onSave = createContractAction("Save");
    const ir = validateAndLowerNode(
      <GpuiResizable axis="vertical" id="v-split">
        <GpuiSidebar side="right">
          <GpuiButton variant="glass" disabled={true} onClick={onSave}>
            Locked
          </GpuiButton>
        </GpuiSidebar>
      </GpuiResizable>,
    );
    const rust = emitGpuiNode(ir, {
      mode: {
        kind: "routed_page",
        pages: [{ segments: [], variantName: "Home" }],
        msgPath: "page_home_msg::Message",
        appMsgVariant: "PageHome",
      },
      idCounter: new ViewIdCounter(),
    });

    assert.ok(rust.includes('gpui_component::v_resizable("v-split")'));
    assert.ok(rust.includes(".border_l(gpui::px(1.0_f32))"));
    assert.ok(!rust.includes("gpui_component::button::Button::new"));
    assert.ok(!rust.includes(".on_click("));

    assert.throws(
      () =>
        emitGpuiNode(
          { tag: "UnknownWidget", props: {}, children: [] },
          { mode: { kind: "routed_page", pages: [] } },
        ),
      (err) => err instanceof StaticEvalError && err.tag === "UnknownWidget",
    );
  });

  test("escapeRustString emits valid Rust escapes for control chars, lone surrogates, BiDi overrides, and preserves UTF-8", () => {
    assert.equal(escapeRustString(""), '""');
    assert.equal(escapeRustString(" ~"), '" ~"');
    assert.equal(escapeRustString("\u0080"), '"\u0080"');

    const controls = 'a\\x"c\n\r\t\0\x01\b\x0b\f\x1b\x1f\x7f—中文🚀';
    assert.equal(
      escapeRustString(controls),
      '"a\\\\x\\"c\\n\\r\\t\\0\\u{01}\\u{08}\\u{0b}\\u{0c}\\u{1b}\\u{1f}\\u{7f}—中文🚀"',
    );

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

  test("assertIdent rejects all 52 Rust 2024 keywords, wildcard _, invalid syntax, and validates GPUI decl/op/setter/widget fields", () => {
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
      { id: "gen", kind: "string", initial: "" },
    ]);
    assert.throws(
      () => emitAutoStateModule("page_gpui", "State", "Message", badDeclCollector),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );

    const opCollector = new AutoMessageCollector([{ id: "ok", kind: "bool", initial: false }]);
    assert.throws(
      () => opCollector.registerAction([{ op: "toggle", field: "async" }]),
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
      () => opCollector.registerSetter("try"),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );
    assert.throws(
      () => opCollector.registerWidgetAction("match", "text_editor"),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );
    assert.throws(
      () => opCollector.registerWidgetAction("ok", "text_editor", "gen"),
      (err) => err instanceof StaticEvalError && err.message.includes("Rust 2024 keyword"),
    );
    assert.throws(
      () => opCollector.registerWidgetAction("ok", "text_editor", undefined, "_"),
      (err) => err instanceof StaticEvalError && err.message.includes("Invalid Rust state field"),
    );
  });

  test("GPUI registerSetter distinguishes empty template from raw setter, guards unscoped/scoped/scalar/text_editor with PartialEq, escapes braces, and rejects unsupported kinds", () => {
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
      { id: "editor", kind: "text_editor", initial: "" },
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
    collector.registerSetter("editor");

    assert.throws(
      () => collector.registerSetter("tags"),
      (err) => err instanceof StaticEvalError && err.message.includes("string_list"),
    );

    const mod = emitAutoStateModule("page_fmt", "State", "Message", collector);
    assert.ok(mod.code.includes("if self.msg != v { self.msg = v; __mark_dirty(); }"));
    assert.match(
      mod.code,
      /let _ = v;\s+if self\.msg != "" \{ self\.msg = ""\.to_string\(\); __mark_dirty\(\); \}/,
    );
    assert.match(
      mod.code,
      /let _ = v;\s+if self\.lit_msg != "\{v\}" \{ self\.lit_msg = "\{v\}"\.to_string\(\); __mark_dirty\(\); \}/,
    );
    assert.ok(!mod.code.includes("self.lit_msg = format!("));
    assert.match(
      mod.code,
      /let __next = format!\("\{\{\\"value\\": \\"\{v\}\\"\}\}"\);\s+if self\.json_msg != __next \{ self\.json_msg = __next; __mark_dirty\(\); \}/,
    );
    assert.match(
      mod.code,
      /let __next = format!\("first=\{v\} second=\{v\}"\);\s+if self\.multi_msg != __next \{ self\.multi_msg = __next; __mark_dirty\(\); \}/,
    );
    assert.match(
      mod.code,
      /let __next = format!\("\{\{item: \{v\}\}\}"\);\s+if self\.wrapped_msg != __next \{ self\.wrapped_msg = __next; __mark_dirty\(\); \}/,
    );
    assert.match(
      mod.code,
      /let __next = format!\("\{\{\{v\}\}\}"\);\s+if self\.nested_msg != __next \{ self\.nested_msg = __next; __mark_dirty\(\); \}/,
    );

    // Scoped, scalar, and text_editor PartialEq guards
    assert.ok(
      mod.code.includes(
        "if self.keyed_msg.get(&v0) != Some(&v1) { self.keyed_msg.insert(v0, v1); __mark_dirty(); }",
      ),
    );
    assert.match(
      mod.code,
      /let _ = v1;\s+if self\.keyed_msg\.get\(&v0\)\.map\(String::as_str\) != Some\(""\) \{ self\.keyed_msg\.insert\(v0, ""\.to_string\(\)\); __mark_dirty\(\); \}/,
    );
    assert.match(
      mod.code,
      /let __next = format!\("prefix=\{v1\}"\);\s+if self\.keyed_msg\.get\(&v0\) != Some\(&__next\) \{ self\.keyed_msg\.insert\(v0, __next\); __mark_dirty\(\); \}/,
    );
    assert.ok(
      mod.code.includes(
        "if self.idx_count.get(&v0) != Some(&v1) { self.idx_count.insert(v0, v1); __mark_dirty(); }",
      ),
    );
    assert.ok(mod.code.includes("if self.flag != v { self.flag = v; __mark_dirty(); }"));
    assert.ok(mod.code.includes("if self.ratio != v { self.ratio = v; __mark_dirty(); }"));
    assert.ok(
      mod.code.includes("if self.editor.text() != v { self.editor.set_text(v); __mark_dirty(); }"),
    );
  });

  test("GPUI dynamic <Table> binds row (not item), honors rows_state_source via real lowering, supports nested loop index_1, and rejects missing table_spec", () => {
    const state = createStateProxy<{ rows: Array<{ name: string; status: string }> }>();
    const defaultIr = validateAndLowerNode(
      <Table
        rows={state.rows}
        columns={[
          { header: "Name", render: (row) => <Text>{row.name}</Text> },
          { header: "Status", render: (row) => <Text>{row.status}</Text> },
        ]}
      />,
    );

    const rust = emitGpuiNode(defaultIr, {
      mode: { kind: "routed_page", pages: [] },
      idCounter: new ViewIdCounter(),
    });
    assert.ok(
      rust.includes(
        "let __draki_iter = (state.rows.iter()).enumerate(); let mut __rows: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, row) in __draki_iter",
      ),
    );
    assert.ok(!rust.includes("for (index, item)"));
    assert.ok(rust.includes("row.name.to_string()"));
    assert.ok(rust.includes("row.status.to_string()"));

    const dataState = createStateProxy<{ entries: Array<{ title: string }> }>([], {
      source: "data",
    });
    const uiState = createStateProxy<{ entries: Array<{ title: string }> }>([], { source: "ui" });

    const dataIr = validateAndLowerNode(
      <Table
        rows={dataState.entries}
        columns={[{ header: "Title", render: (row) => <Text>{row.title}</Text> }]}
      />,
    );
    const uiIr = validateAndLowerNode(
      <Table
        rows={uiState.entries}
        columns={[{ header: "Title", render: (row) => <Text>{row.title}</Text> }]}
      />,
    );

    const combinedCtx = {
      mode: { kind: "routed_page" as const, pages: [] },
      dataReceiver: "state.data",
      uiReceiver: "state.ui",
      idCounter: new ViewIdCounter(),
    };

    const dataRust = emitGpuiNode(dataIr, combinedCtx);
    assert.ok(
      dataRust.includes(
        "let __draki_iter = (state.data.entries.iter()).enumerate(); let mut __rows: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, row) in __draki_iter",
      ),
    );
    assert.ok(dataRust.includes("row.title.to_string()"));

    const uiRust = emitGpuiNode(uiIr, combinedCtx);
    assert.ok(
      uiRust.includes(
        "let __draki_iter = (state.ui.entries.iter()).enumerate(); let mut __rows: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, row) in __draki_iter",
      ),
    );

    const nestedRust = emitGpuiNode(dataIr, {
      ...combinedCtx,
      loopIndexVars: ["index"],
    });
    assert.ok(
      nestedRust.includes(
        "let __draki_iter = (state.data.entries.iter()).enumerate(); let mut __rows: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index_1, row) in __draki_iter",
      ),
    );

    assert.throws(
      () => emitGpuiNode({ tag: "Table", props: {}, children: [] }, combinedCtx),
      (err) => err instanceof StaticEvalError && err.message.includes("table_spec"),
    );
  });

  test("GPUI formatRustCode handles ENOENT, exit 0 stdout/empty, non-zero stderr, EACCES, and EPIPE deterministically via PATH shims", (t) => {
    const tmpDir = mkdtempSync(join(tmpdir(), "draki-gpui-rustfmt-"));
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
    };

    try {
      // (a) ENOENT: empty PATH dir -> silent fallback
      process.env.PATH = tmpDir;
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

  test("GPUI dereferences borrowed &bool op_var and loop_item in list_bool ops and <For>/<Show> without double-deref", () => {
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
      viewIds: new ViewIdCounter(),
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

    const rust = emitGpuiNode(tree, ctx);
    assert.match(rust, /draki_ops::any\(&state\.data\.flags, \|(__u\d+)\| draki_ops::and\(\*\1, state\.data\.gate\)\)/);
    assert.match(rust, /draki_ops::all\(&state\.data\.flags, \|(__u\d+)\| draki_ops::or\(\*\1, state\.data\.gate\)\)/);
    assert.match(rust, /draki_ops::count\(&state\.data\.flags, \|(__u\d+)\| \*\1\)/);
    assert.match(rust, /draki_ops::filter_ref\(&state\.data\.flags, \|(__u\d+)\| draki_ops::not\(\*\1\)\)/);
    assert.match(rust, /draki_ops::filter_ref\(&state\.data\.flags, \|(__u\d+)\| \*\1\)\.into_iter\(\)/);
    // Borrowed `.iter()` and `filter_ref(...).into_iter()` loop_item deref once (`*item`), never double-deref (`**item`).
    assert.ok(
      rust.includes("let __draki_iter = (state.data.flags.iter()).enumerate(); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, item) in __draki_iter { __draki_items.push((if *item {"),
      rust,
    );
    assert.ok(
      rust.includes("let __draki_iter = (state.data.flags.iter()).enumerate(); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, item) in __draki_iter { __draki_items.push((if draki_ops::not(*item) {"),
      rust,
    );
    assert.ok(
      rust.includes(".into_iter()).enumerate(); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, item) in __draki_iter { __draki_items.push((if *item { gpui::div().child(\"BorrowedFilterOn\")"),
      rust,
    );
    // Owned `.into_iter()` (from `reverse()`) loop_item uses `item` directly without `*`.
    assert.ok(
      rust.includes("draki_ops::reverse(&state.data.flags).into_iter()).enumerate(); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, item) in __draki_iter { __draki_items.push((if item {"),
      rust,
    );
    // Struct field loop_item uses `item.done` without `*`.
    assert.ok(rust.includes("if item.done {"), rust);
    assert.ok(!rust.includes("**"), `unexpected double-deref in emitted GPUI Rust:\n${rust}`);

    // Direct helper checks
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

  test("GPUI emits JSON payloads via super::__draki_json_string for i18n plugin effects to prevent newline parameter smuggling", (t) => {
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
        'draki_gpui_core::PluginEvent::new("i18n", "set_locale", format!("{{\\"locale\\":{}}}", super::__draki_json_string(&self.user_input)))',
      ),
      mod.code,
    );
    assert.ok(
      mod.code.includes('draki_gpui_core::PluginEvent::new("i18n", "clear_overrides", "{}".to_string())'),
      mod.code,
    );
    assert.ok(
      mod.code.includes(
        'draki_gpui_core::PluginEvent::new("i18n", "clear_overrides", format!("{{\\"locale\\":{}}}", super::__draki_json_string(&self.user_input)))',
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
    assert.equal(fmt.status, 0, `generated GPUI i18n module failed rustfmt:\n${fmt.stderr ?? ""}`);
  });

  test("GPUI EngineEmitHelpers exposes emitLoopChild, emitFloatExpr, emitItemsSliceExpr, and allocScrollHandleKey for virtualizer plugins", () => {
    const VirtualProbe = definePrimitive<{
      id?: string;
      items: unknown;
      rowHeight?: number;
      body?: unknown;
    }>({
      tag: "VirtualProbe",
      allowedProps: new Set(["id", "items", "row_height", "body"]),
      lowerProps(rawProps, props, ctx) {
        if (rawProps.id !== undefined) props.id = ctx.lowerValue("id", rawProps.id);
        if (rawProps.items !== undefined) props.items = ctx.lowerValue("items", rawProps.items);
        if (rawProps.rowHeight !== undefined) {
          props.row_height = ctx.lowerValue("rowHeight", rawProps.rowHeight);
        }
        if (rawProps.body !== undefined) {
          props.body = { kind: "node", node: ctx.lowerChildNode(rawProps.body) };
        }
        return new Set(["id", "items", "rowHeight", "body"]);
      },
    });

    const state = createStateProxy<{ rows: Array<{ label: string }>; rowH: number }>();
    const ir = validateAndLowerNode(
      <VirtualProbe
        id="probe-list"
        items={state.rows}
        rowHeight={44}
        body={<GpuiBadge>Row</GpuiBadge>}
      />,
    );

    const emitted = withCompilerPlugins(
      [
        {
          name: "virtual-probe",
          supportedEngines: ["gpui"],
          emitters: {
            gpui(node, helpers) {
              if (node.tag !== "VirtualProbe") return undefined;
              const scrollKey = helpers.allocScrollHandleKey!("probe-list");
              const itemsSlice = helpers.emitItemsSliceExpr!(node.props.items!);
              const rowH = helpers.emitFloatExpr!(node.props.row_height, "40.0_f32");
              const bodyNode = (node.props.body as { kind: "node"; node: typeof node }).node;
              const rowExpr = helpers.emitLoopChild!(bodyNode, {
                indexVar: "__v_idx",
                itemOwned: false,
              });
              const elId = helpers.allocElementId("vlist", "probe-list");
              return `{ let __h = inputs.ensure_scroll_handle(${scrollKey}, Some("probe-list")); let __items = ${itemsSlice}; let __h_px = ${rowH}; gpui::div().id(${elId}).track_scroll(&__h).child((|__v_idx: usize| ${rowExpr})(0)).into_any_element() }`;
            },
          },
        },
      ],
      () =>
        emitGpuiNode(ir, {
          mode: { kind: "routed_page", pages: [] },
          unitScope: "page_home",
          idCounter: new ViewIdCounter("page_home"),
        }),
    );

    assert.ok(emitted.includes('inputs.ensure_scroll_handle("page_home_probe-list", Some("probe-list"))'));
    assert.ok(emitted.includes("&(state.rows)[..]"));
    assert.ok(emitted.includes("44.0_f32"));
    assert.ok(emitted.includes('.track_scroll(&__h)'));
    assert.ok(emitted.includes('child("Row")'));
  });
});
