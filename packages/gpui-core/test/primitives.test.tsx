/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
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
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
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
        'gpui_component::switch::Switch::new("glass-toggle").checked(state.dark_glass).label("Frosted Chrome")',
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

  test("GPUI registerSetter distinguishes empty template from raw setter, escapes braces, and rejects unsupported kinds", () => {
    const collector = new AutoMessageCollector([
      { id: "msg", kind: "string", initial: "" },
      { id: "lit_msg", kind: "string", initial: "" },
      { id: "json_msg", kind: "string", initial: "" },
      { id: "multi_msg", kind: "string", initial: "" },
      { id: "wrapped_msg", kind: "string", initial: "" },
      { id: "nested_msg", kind: "string", initial: "" },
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

    assert.throws(
      () => collector.registerSetter("tags"),
      (err) => err instanceof StaticEvalError && err.message.includes("string_list"),
    );

    const mod = emitAutoStateModule("page_fmt", "State", "Message", collector);
    assert.ok(mod.code.includes("self.msg = v;"));
    assert.ok(mod.code.includes('let _ = v;\n                    self.msg = "".to_string();'));
    assert.ok(
      mod.code.includes('let _ = v;\n                    self.lit_msg = "{v}".to_string();'),
    );
    assert.ok(!mod.code.includes('self.lit_msg = format!('));
    assert.ok(mod.code.includes('self.json_msg = format!("{{\\"value\\": \\"{v}\\"}}");'));
    assert.ok(mod.code.includes('self.multi_msg = format!("first={v} second={v}");'));
    assert.ok(mod.code.includes('self.wrapped_msg = format!("{{item: {v}}}");'));
    assert.ok(mod.code.includes('self.nested_msg = format!("{{{v}}}");'));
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
    assert.ok(rust.includes("for (index, row) in (state.rows.iter()).enumerate()"));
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
    assert.ok(dataRust.includes("for (index, row) in (state.data.entries.iter()).enumerate()"));
    assert.ok(dataRust.includes("row.title.to_string()"));

    const uiRust = emitGpuiNode(uiIr, combinedCtx);
    assert.ok(uiRust.includes("for (index, row) in (state.ui.entries.iter()).enumerate()"));

    const nestedRust = emitGpuiNode(dataIr, {
      ...combinedCtx,
      loopIndexVars: ["index"],
    });
    assert.ok(nestedRust.includes("for (index_1, row) in (state.data.entries.iter()).enumerate()"));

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
      readonly todos: ReadonlyArray<{ done: boolean; title: string }>;
    }>({
      fields: { flags: "list_bool" },
    });

    const ctx = {
      mode: { kind: "routed_page" as const, pages: [] },
      dataReceiver: "state.data",
      viewIds: new ViewIdCounter(),
    };

    const tree = validateAndLowerNode(
      <Column>
        <Show when={model.flags.any((f) => f.and(true))}>
          <Text>AnyTrue</Text>
        </Show>
        <Show when={model.flags.all((f) => f.or(false))}>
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
    assert.match(rust, /draki_ops::any\(&state\.data\.flags, \|(__u\d+)\| draki_ops::and\(\*\1, true\)\)/);
    assert.match(rust, /draki_ops::all\(&state\.data\.flags, \|(__u\d+)\| draki_ops::or\(\*\1, false\)\)/);
    assert.match(rust, /draki_ops::count\(&state\.data\.flags, \|(__u\d+)\| \*\1\)/);
    assert.match(rust, /draki_ops::filter\(&state\.data\.flags, \|(__u\d+)\| draki_ops::not\(\*\1\)\)/);
    assert.match(rust, /draki_ops::filter\(&state\.data\.flags, \|(__u\d+)\| \*\1\)\.into_iter\(\)/);
    // Borrowed `.iter()` loop_item derefs once (`*item`), never double-derefs (`**item`).
    assert.ok(
      rust.includes("for (index, item) in (state.data.flags.iter()).enumerate() { __draki_items.push((if *item {"),
      rust,
    );
    assert.ok(
      rust.includes("for (index, item) in (state.data.flags.iter()).enumerate() { __draki_items.push((if draki_ops::not(*item) {"),
      rust,
    );
    // Owned `.into_iter()` loop_item uses `item` directly without `*`.
    assert.ok(
      rust.includes(".into_iter()).enumerate() { __draki_items.push((if item {"),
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
});
