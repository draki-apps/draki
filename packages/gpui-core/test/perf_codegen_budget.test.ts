import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  Container,
  For,
  Image,
  Input,
  Row,
  Svg,
  Text,
  Tooltip,
  assignDebugNodeIds,
  batch,
  blur,
  createContractAction,
  createContractModelProxy,
  runWithEvalContext,
  useShortcut,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type ListExpr,
  type RustContractSpec,
  type StrExpr,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { GpuiInput, formatRustCode, generateGpuiAppRs } from "../src/index.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024", "--check"], {
    input: formatRustCode(code),
    encoding: "utf8",
  });
  if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") return;
  assert.equal(res.status, 0, `Generated Rust failed rustfmt syntax check:\n${res.stderr}`);
}

const CONTRACT: RustContractSpec = {
  rsPath: "/tmp/draki-gpui-perf-budget/app/page.rs",
  genTsPath: "/tmp/draki-gpui-perf-budget/app/.draki/page.gen.ts",
  structName: "PerfState",
  messageName: "PerfMsg",
  enums: [],
  structs: [
    {
      name: "RowItem",
      fields: [
        { name: "id", rustType: "String" },
        { name: "label", rustType: "String" },
      ],
    },
  ],
  fields: [
    { name: "headline", rustType: "String", tsKind: "str", autoSet: true },
    {
      name: "rows",
      rustType: "Vec<RowItem>",
      tsKind: "list_struct",
      structName: "RowItem",
      autoSet: false,
    },
  ],
  methods: [
    {
      name: "select_row",
      kind: "action",
      params: [{ name: "id", rustType: "String", tsKind: "str" }],
    },
  ],
};

function buildPerfTree(devtools: boolean): string {
  const model = createContractModelProxy<{
    headline: StrExpr;
    rows: ListExpr<{ id: StrExpr; label: StrExpr }>;
  }>({
    structs: { RowItem: { id: "str", label: "str" } },
    fields: { headline: "str", rows: { listStruct: "RowItem" } },
  });
  const selectRow = createContractAction<[StrExpr]>("SelectRow");

  const ir = runWithEvalContext({}, (ctx) => {
    const [tab, setTab] = useUiState("all", "tab");
    const [apiKey, setApiKey] = useUiState("sk-live-secret", "apiKey");
    const [gpuiSecret, setGpuiSecret] = useUiState("top-secret-token", "gpuiSecret");
    const [plainNote, setPlainNote] = useUiState("public-note", "plainNote");
    const [dynamicPin, setDynamicPin] = useUiState("9942", "dynamicPin");
    const [maskPin, setMaskPin] = useUiState(true, "maskPin");
    const [tipText] = useUiState("Dynamic tooltip", "tipText");
    const [avatarPath] = useUiState("/tmp/avatar.png", "avatarPath");

    useShortcut("Mod+K", setTab("search"));

    const root = validateAndLowerNode(
      jsxs(Column, {
        style: { gap: 8 },
        children: [
          jsx(Container, {
            style: { boxShadow: "0 4px 12px rgba(0, 0, 0, 0.25)" },
            children: jsx(Text, { children: model.headline }),
          }),
          jsx(Container, {
            style: { boxShadow: "0 0 0 rgba(0, 0, 0, 0)" },
            children: jsx(Text, { children: "Flat card" }),
          }),
          jsx(Input, {
            id: "pw-static",
            "data-testid": "pw-static",
            value: apiKey,
            onChange: setApiKey,
            secure: true,
          }),
          jsx(Input, {
            id: "pw-lit-static",
            "data-testid": "pw-lit-static",
            value: "hardcoded-jwt-secret",
            secure: true,
          }),
          jsx(Input, { id: "pw-lit-dynamic", value: "hardcoded-otp", secure: maskPin }),
          jsx(Input, { id: "plain-input", value: plainNote, onChange: setPlainNote }),
          jsx(Input, {
            id: "plain-explicit-false",
            value: plainNote,
            onChange: setPlainNote,
            secure: false,
          }),
          jsx(GpuiInput, {
            id: "gpui-pw-static",
            "data-testid": "gpui-pw-static",
            value: gpuiSecret,
            onChange: setGpuiSecret,
            secure: true,
          }),
          jsx(GpuiInput, {
            id: "gpui-pw-dynamic",
            value: gpuiSecret,
            onChange: setGpuiSecret,
            secure: maskPin,
          }),
          jsx(GpuiInput, {
            id: "gpui-plain-false",
            value: plainNote,
            onChange: setPlainNote,
            secure: false,
          }),
          jsx(Input, {
            id: "pw-dynamic",
            value: dynamicPin,
            onChange: setDynamicPin,
            secure: maskPin,
          }),
          jsx(Button, { onClick: setMaskPin.toggle, children: "Toggle Mask" }),
          jsx(Button, { onClick: setMaskPin(true), children: "Enable Mask" }),
          jsx(Button, { onClick: setMaskPin(false), children: "Disable Mask" }),
          jsx(Button, { onClick: blur(), children: "Blur" }),
          jsx(Tooltip, { content: tipText, children: jsx(Text, { children: "Hover me" }) }),
          jsx(Tooltip, {
            content: "Static tip",
            children: jsx(Text, { children: "Static hover" }),
          }),
          jsx(Image, { filePath: avatarPath, style: { width: 32, height: 32 } }),
          jsx(Svg, {
            content: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>',
            style: { color: "#3b82f6", width: 16, height: 16, transform: "rotate(45deg)" },
          }),
          jsx(For, {
            each: model.rows,
            key: (item) => item.id,
            children: (item, index) =>
              jsxs(Row, {
                children: [
                  jsx(Text, { children: item.label }),
                  jsx(Input, {
                    id: "row-pw",
                    "data-testid": "row-pw",
                    value: item.label,
                    secure: true,
                  }),
                  jsx(Button, {
                    onClick: batch(selectRow(item.id), setTab("detail")),
                    children: index,
                  }),
                ],
              }),
          }),
        ],
      }),
    );

    return {
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: ctx.localStates.decls,
      shortcuts: ctx.localStates.shortcuts,
      root,
    };
  });

  const tree: AppIrTree = {
    appDir: "/tmp/draki-gpui-perf-budget/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: "/tmp/draki-gpui-perf-budget/app/page.tsx",
        rsPath: CONTRACT.rsPath,
        contract: CONTRACT,
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: [],
        ir,
      },
    ],
  };
  if (devtools) assignDebugNodeIds(tree);
  const raw = generateGpuiAppRs(tree, "/tmp/draki-gpui-perf-budget/src/generated", { devtools });
  assertValidRustSyntax(raw);
  return raw;
}

describe("PERF-P0-2 GPUI 120Hz allocation budget & <Input secure> DevTools redaction", () => {
  test("eliminates per-frame heap allocations across BoxShadow, SharedString, lazy <For> Batch clicks, Tooltip, Image, and Svg", () => {
    const code = buildPerfTree(false);

    // Zero/transparent boxShadow uses zero-alloc Vec::new(); active shadow emits GPUI 0.3 Vec<gpui::BoxShadow>
    assert.ok(
      code.includes(".shadow(Vec::new())"),
      "zero/transparent boxShadow must emit zero-alloc Vec::new() instead of allocating a transparent BoxShadow",
    );
    assert.ok(code.includes(".shadow(vec![gpui::BoxShadow {"));

    // 0 double .to_string().to_string() and 0 PathBuf::from(... .to_string().clone())
    assert.ok(
      !code.includes(".to_string().to_string()"),
      "must emit zero double .to_string().to_string()",
    );
    assert.ok(
      !code.includes(".to_string().clone()"),
      "must emit zero .to_string().clone() throwaway allocations",
    );
    assert.ok(
      code.includes("std::path::PathBuf::from(AsRef::<str>::as_ref(&state.ui.avatar_path))"),
    );

    // Contract String & <For> loop_item String fields use single-copy gpui::SharedString::new(&...)
    assert.ok(code.includes("gpui::SharedString::new(&state.data.headline)"));
    assert.ok(code.includes("gpui::SharedString::new(&item.label)"));

    // Dynamic <Tooltip content={tipText}> pre-builds SharedString::new(&str) once; static <Tooltip> uses zero-capture new_static
    assert.ok(
      code.includes(
        "let __tip = gpui::SharedString::new(AsRef::<str>::as_ref(&state.ui.tip_text)); move |window, cx| gpui_component::tooltip::Tooltip::new(__tip.clone()).build(window, cx)",
      ),
    );
    assert.ok(
      code.includes(
        '|window, cx| gpui_component::tooltip::Tooltip::new(gpui::SharedString::new_static("Static tip")).build(window, cx)',
      ),
    );

    // Explicit <Svg color="#3b82f6"> skips borrowing ActiveTheme::theme(&**cx).foreground while applying explicit .text_color(...)
    assert.ok(
      !code.includes("ActiveTheme::theme(&**cx).foreground"),
      "Svg with explicit color prop must skip ActiveTheme::theme(&**cx).foreground borrow",
    );
    assert.match(
      code,
      /draki_gpui_core::static_svg\(gpui::SharedString::new_static\("__draki_svg_[0-9a-f]{8}"\), SVG_ICON_[0-9A-F]{8}\)\.flex_shrink_0\(\)\.w\(gpui::px\(16\.0_f32\)\)\.h\(gpui::px\(16\.0_f32\)\)\.text_color\(draki_gpui_core::rgb_u8\(59, 130, 246\)\)/,
    );

    // Complementary boundary: transformed <Svg> WITHOUT explicit color must retain ActiveTheme::theme(&**cx).foreground
    const defaultColorSvgIr = validateAndLowerNode(
      jsx(Svg, {
        content: '<svg viewBox="0 0 16 16"><path d="M0 0h16v16H0z"/></svg>',
        style: { width: 16, height: 16, transform: "rotate(15deg)" },
      }),
    );
    const defaultSvgCode = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-svg-default/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-svg-default/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: { version: 1, kind: "page", source: "app/page.tsx", root: defaultColorSvgIr },
          },
        ],
      },
      "/tmp/draki-gpui-svg-default/src/generated",
      { devtools: false },
    );
    assert.ok(
      defaultSvgCode.includes(
        ".flex_shrink_0().text_color(gpui_component::ActiveTheme::theme(&**cx).foreground)",
      ),
    );

    // Inside <For>, Batch click actions construct Vec<Message> lazily inside move |_, window, cx|
    assert.ok(
      !/let __draki_msg = [^;]*Message::Batch\(vec!\[/.test(code),
      "<For> row click must not eagerly allocate Message::Batch(vec![...]) per frame",
    );
    assert.match(
      code,
      /let __draki_cap_0 = item\.id\.clone\(\);\s*move \|_, window, cx\|[\s\S]*?Message::Batch\(vec!\[/,
    );
  });

  test("gates router URL clones, PartialEq useUiState setters, cx.notify() dirty flag, and intercept_keystrokes pre-filter", () => {
    const code = buildPerfTree(false);

    // PartialEq setter guards + monotonic dirty flag on useUiState fields & contract update() (zero clippy::bool_comparison)
    assert.ok(
      code.includes('if self.tab != "search" { self.tab = "search".to_string(); __mark_dirty(); }'),
    );
    assert.ok(code.includes("if !self.mask_pin { self.mask_pin = true; __mark_dirty(); }"));
    assert.ok(code.includes("if self.mask_pin { self.mask_pin = false; __mark_dirty(); }"));
    assert.doesNotMatch(code, /!= (?:true|false)\b/);
    assert.ok(code.includes("if self.api_key != v { self.api_key = v; __mark_dirty(); }"));
    assert.match(
      code,
      /impl page_home::PerfState \{\s*#\[allow\(clippy::unit_arg,\s*clippy::float_cmp\)\]\s*pub fn update\(&mut self, msg: page_home_msg::PerfMsg\) \{\s*__draki_mark_dirty\(\);/,
    );

    // Router pathname cloning skipped unless step_msg.may_mutate_router()
    assert.ok(code.includes("fn may_mutate_router(&self) -> bool"));
    assert.ok(code.includes("let prev_path = if step_msg.may_mutate_router() {"));

    // Dirty tracking gates cx.notify() in shared dispatch_inner
    assert.ok(code.includes("self.dispatch_inner(msg, Some(window), cx);"));
    assert.ok(code.includes("self.dispatch_inner(msg, None, cx);"));
    assert.ok(code.includes("let (effect, mut step_dirty) = self.state.apply_tracked(step_msg);"));
    assert.match(code, /if dirty \{\s*cx\.notify\(\);\s*\}/);

    // intercept_keystrokes pre-checks __draki_is_declared_shortcut with needs_reset cleanup & early return before entity.update / held_shortcut_keys
    assert.ok(code.includes("const DRAKI_DECLARED_SHORTCUTS:"));
    const interceptStart = code.indexOf("cx.intercept_keystrokes(");
    const bubbleStart = code.indexOf("let _shortcut_bubble_sub =", interceptStart);
    assert.ok(interceptStart > 0 && bubbleStart > interceptStart);
    const interceptBlock = code.slice(interceptStart, bubbleStart);
    assert.match(
      interceptBlock,
      /if !__draki_is_declared_shortcut\(key_event\.shortcut\) \{\s*let needs_reset = \{\s*let app = entity\.read\(cx\);\s*app\.shortcut_consumed_keydown \|\| app\.pending_bubble_shortcut\.is_some\(\)\s*\};\s*if needs_reset \{\s*entity\.update\(cx, \|app, _cx\| \{\s*app\.shortcut_consumed_keydown = false;\s*app\.pending_bubble_shortcut = None;\s*\}\);\s*\}\s*return;\s*\}\s*let \(matched, should_capture\) = entity\.update\([\s\S]*?held_shortcut_keys/,
    );
  });

  test("executes real generated AppState::apply_tracked, may_mutate_router, and __draki_is_declared_shortcut via rustc", () => {
    const code = buildPerfTree(false);
    const sliceFromTo = (startMarker: string, endMarker: string): string => {
      const s = code.indexOf(startMarker);
      assert.ok(s >= 0, `missing marker ${startMarker}`);
      const e = code.indexOf(endMarker, s);
      assert.ok(e > s, `missing end marker ${endMarker}`);
      return code.slice(s, e);
    };

    const generatedCore = sliceFromTo(
      "static __DRAKI_DIRTY:",
      "#[allow(dead_code)]\ntype __DrakiGpuiLifecycleOp",
    ).replace(
      /#\[path = [^\]]+\]\npub mod page_home;/,
      [
        "pub mod page_home {",
        "    #[derive(Debug, Clone, PartialEq)]",
        "    pub struct RowItem { pub id: String, pub label: String }",
        "    #[derive(Debug, Default)]",
        "    pub struct PerfState { pub headline: String, pub rows: Vec<RowItem>, pub selected: String }",
        "    impl PerfState {",
        "        pub fn select_row(&mut self, id: String) { self.selected = id; }",
        "    }",
        "}",
      ].join("\n"),
    );

    const harnessDir = mkdtempSync(join(tmpdir(), "draki-gpui-dirty-track-"));
    try {
      const rsPath = join(harnessDir, "dirty_check.rs");
      const binPath = join(
        harnessDir,
        process.platform === "win32" ? "dirty_check.exe" : "dirty_check",
      );
      writeFileSync(
        rsPath,
        [
          "#![allow(dead_code, unused_imports)]",
          "pub mod draki_runtime {",
          "    pub mod shortcut {",
          "        #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "        pub struct ShortcutModifiers(pub u8);",
          "        impl ShortcutModifiers {",
          "            pub const NONE: Self = Self(0);",
          "            pub const CONTROL: Self = Self(1 << 0);",
          "            pub const SHIFT: Self = Self(1 << 1);",
          "            pub const ALT: Self = Self(1 << 2);",
          "            pub const META: Self = Self(1 << 3);",
          "            pub const fn union(self, other: Self) -> Self { Self(self.0 | other.0) }",
          "        }",
          "        #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "        pub enum KeyCode { KeyA, KeyK, ArrowLeft, ArrowRight }",
          "        #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "        pub struct Shortcut { pub modifiers: ShortcutModifiers, pub key: KeyCode }",
          "        impl Shortcut {",
          "            pub const fn new(modifiers: ShortcutModifiers, key: KeyCode) -> Self { Self { modifiers, key } }",
          "        }",
          "        #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "        pub struct ShortcutKeyEvent { pub shortcut: Shortcut, pub repeat: bool, pub captured: bool }",
          "        #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "        pub struct ShortcutBinding {",
          "            pub modifiers: ShortcutModifiers, pub cmd_or_ctrl: bool, pub key: KeyCode,",
          "            pub allow_in_input: bool, pub repeat: bool,",
          "        }",
          "        impl ShortcutBinding {",
          "            pub const fn new(modifiers: ShortcutModifiers, cmd_or_ctrl: bool, key: KeyCode, allow_in_input: bool, repeat: bool) -> Self {",
          "                Self { modifiers, cmd_or_ctrl, key, allow_in_input, repeat }",
          "            }",
          "            const fn resolved(self) -> Shortcut {",
          "                let m = if self.cmd_or_ctrl {",
          '                    self.modifiers.union(if cfg!(target_os = "macos") { ShortcutModifiers::META } else { ShortcutModifiers::CONTROL })',
          "                } else { self.modifiers };",
          "                Shortcut::new(m, self.key)",
          "            }",
          "            pub fn matches_key(self, s: Shortcut) -> bool { self.resolved() == s }",
          "            pub fn matches_event(self, ev: ShortcutKeyEvent, input_focused: bool) -> bool {",
          "                if ev.repeat && !self.repeat { return false; }",
          "                if (input_focused || ev.captured) && !self.allow_in_input { return false; }",
          "                self.matches_key(ev.shortcut)",
          "            }",
          "        }",
          "    }",
          "}",
          "pub mod draki_gpui_core {",
          "    #[derive(Debug, Clone)]",
          "    pub struct PluginEvent { pub plugin: String, pub kind: String, pub payload: String }",
          "    pub trait DrakiRoute: Sized {",
          "        fn match_pathname(pathname: &str) -> Option<Self>;",
          "        fn to_pathname(&self) -> String;",
          "    }",
          "    #[derive(Debug, Clone, PartialEq, Eq)]",
          "    pub struct Location(pub String);",
          "    impl Location {",
          '        pub fn parse(s: &str) -> Self { Self(if s.is_empty() { "/".to_string() } else { s.to_string() }) }',
          "    }",
          "    pub struct NavigationResult(pub bool);",
          "    impl NavigationResult { pub fn did_navigate(&self) -> bool { self.0 } }",
          "    #[derive(Debug)]",
          "    pub struct Router { path: String, loading: bool, err: Option<String> }",
          "    impl Router {",
          "        pub fn new(loc: Location) -> Self { Self { path: loc.0, loading: false, err: None } }",
          "        pub fn pathname(&self) -> &str { &self.path }",
          "        pub fn current_route<R: DrakiRoute>(&self) -> Option<R> { R::match_pathname(&self.path) }",
          "        pub fn navigate_checked(&mut self, loc: Location) -> NavigationResult {",
          "            let changed = self.path != loc.0; self.path = loc.0; NavigationResult(changed)",
          "        }",
          "        pub fn replace_checked(&mut self, loc: Location) -> NavigationResult { self.navigate_checked(loc) }",
          "        pub fn back_checked(&mut self) -> NavigationResult { NavigationResult(false) }",
          "        pub fn forward_checked(&mut self) -> NavigationResult { NavigationResult(false) }",
          "        pub fn jump_to_checked(&mut self, _: usize) -> NavigationResult { NavigationResult(false) }",
          "        pub fn is_loading(&self) -> bool { self.loading }",
          "        pub fn set_loading(&mut self, v: bool) { self.loading = v; }",
          "        pub fn error(&self) -> Option<&str> { self.err.as_deref() }",
          "        pub fn set_error(&mut self, e: Option<String>) { self.err = e; }",
          "        pub fn clear_error(&mut self) { self.err = None; }",
          "    }",
          "    #[derive(Debug, Clone)]",
          "    pub enum RouterMessage {",
          "        Push(Location), Replace(Location), Back, Forward, Jump(usize),",
          "        SetLoading(bool), SetError(Option<String>), ClearError,",
          "    }",
          "    #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "    pub enum ThemeMode { Light, Dark }",
          "    impl ThemeMode {",
          "        pub fn is_dark(self) -> bool { matches!(self, Self::Dark) }",
          "        pub fn toggle(&mut self) { *self = if self.is_dark() { Self::Light } else { Self::Dark }; }",
          "    }",
          "    #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "    pub enum ThemePreference { Light, Dark, System }",
          "    #[derive(Debug, Clone, Copy)]",
          "    pub struct ThemeContext { pub mode: ThemeMode, pub preference: ThemePreference }",
          "    #[derive(Debug, Clone, Copy)]",
          "    pub enum ThemeMessage { Toggle, SetLight, SetDark, SetSystem }",
          "    #[derive(Debug, Clone)]",
          "    pub enum AppCommand {",
          "        Navigate(Location), Replace(Location), Back, Forward,",
          "        Theme(ThemeMessage), Plugin(PluginEvent), Window(()), Exit,",
          "    }",
          "    pub fn set_current_theme_preference(_: ThemePreference) {}",
          "}",
          "pub use draki_gpui_core::*;",
          generatedCore,
          "fn main() {",
          "    use page_home_combined::Message as CM;",
          "    use page_home_ui::UiMessage as UM;",
          "    use page_home_msg::PerfMsg as DM;",
          "    use draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutModifiers};",
          "    let mut state = AppState::default();",
          '    assert!(!state.apply_tracked(AppMessage::Noop).1, "Noop must not mark dirty");',
          '    assert!(!state.apply_tracked(AppMessage::Batch(vec![AppMessage::Noop, AppMessage::Noop])).1, "Batch of Noops must not mark dirty");',
          '    assert!(!state.apply_tracked(AppMessage::PageHome(CM::Ui(UM::SetApiKey("sk-live-secret".to_string())))).1, "identical PartialEq payload setter must not mark dirty");',
          '    assert!(state.apply_tracked(AppMessage::PageHome(CM::Ui(UM::SetApiKey("sk-rotated".to_string())))).1, "changed payload setter must mark dirty");',
          '    assert!(!state.apply_tracked(AppMessage::PageHome(CM::Ui(UM::SetApiKey("sk-rotated".to_string())))).1, "repeating new value must not mark dirty");',
          '    assert!(state.apply_tracked(AppMessage::PageHome(CM::Ui(UM::SetTab))).1, "first SetTab(\\"search\\") must mark dirty");',
          '    assert!(!state.apply_tracked(AppMessage::PageHome(CM::Ui(UM::SetTab))).1, "second identical SetTab(\\"search\\") must not mark dirty");',
          '    assert!(!state.apply_tracked(AppMessage::PageHome(CM::Batch(vec![CM::Ui(UM::SetTab), CM::Ui(UM::SetApiKey("sk-rotated".to_string()))]))).1, "batch of pure UI no-ops must not mark dirty");',
          '    assert!(state.apply_tracked(AppMessage::PageHome(CM::Batch(vec![CM::Ui(UM::SetPlainNote("edited".to_string())), CM::Ui(UM::SetTab)]))).1, "mutating UI op followed by no-op UI op in batch must preserve dirty=true");',
          '    assert!(state.apply_tracked(AppMessage::PageHome(CM::Batch(vec![CM::Ui(UM::SetTab), CM::Data(DM::SelectRow("r1".to_string()))]))).1, "contract Data message inside batch must mark dirty");',
          "    let (blur_fx, blur_dirty) = state.apply_tracked(AppMessage::PageHome(CM::Ui(UM::Blur)));",
          '    assert!(!blur_fx.is_none() && blur_dirty, "effect-only message with zero state mutation must still mark dirty via !fx.is_none()");',
          '    assert!(!state.apply_tracked(AppMessage::Router(RouterMessage::SetLoading(false))).1, "no-op SetLoading(false) must not mark dirty");',
          '    assert!(state.apply_tracked(AppMessage::Router(RouterMessage::SetLoading(true))).1, "changed SetLoading(true) must mark dirty");',
          '    assert!(!state.apply_tracked(AppMessage::Router(RouterMessage::SetError(None))).1, "no-op SetError(None) must not mark dirty");',
          '    assert!(state.apply_tracked(AppMessage::Router(RouterMessage::SetError(Some("boom".to_string())))).1, "SetError(Some) must mark dirty");',
          '    assert!(state.apply_tracked(AppMessage::Router(RouterMessage::ClearError)).1, "ClearError when error present must mark dirty");',
          '    assert!(!state.apply_tracked(AppMessage::Router(RouterMessage::ClearError)).1, "ClearError when already None must not mark dirty");',
          '    assert!(!state.apply_tracked(AppMessage::Theme(ThemeMessage::SetDark)).1, "no-op ThemeMessage::SetDark must not mark dirty");',
          '    assert!(state.apply_tracked(AppMessage::Theme(ThemeMessage::SetLight)).1, "changed ThemeMessage::SetLight must mark dirty");',
          "    assert!(!AppMessage::PageHome(CM::Ui(UM::SetTab)).may_mutate_router());",
          "    assert!(!AppMessage::Batch(vec![AppMessage::Noop, AppMessage::Theme(ThemeMessage::Toggle)]).may_mutate_router());",
          "    assert!(AppMessage::Router(RouterMessage::Back).may_mutate_router());",
          "    assert!(AppMessage::Batch(vec![AppMessage::Noop, AppMessage::HostCommand(AppCommand::Back)]).may_mutate_router());",
          '    let mod_k = Shortcut::new(if cfg!(target_os = "macos") { ShortcutModifiers::META } else { ShortcutModifiers::CONTROL }, KeyCode::KeyK);',
          "    assert!(__draki_is_declared_shortcut(mod_k));",
          "    assert!(__draki_is_declared_shortcut(Shortcut::new(ShortcutModifiers::ALT, KeyCode::ArrowLeft)));",
          "    assert!(!__draki_is_declared_shortcut(Shortcut::new(ShortcutModifiers::NONE, KeyCode::KeyA)));",
          "    assert!(!__draki_is_declared_shortcut(Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::KeyK)));",
          "    let PageState::Home(home) = &state.page;",
          '    assert_eq!(home.data.selected, "r1");',
          "}",
        ].join("\n"),
        "utf8",
      );
      const compile = spawnSync("rustc", ["--edition", "2024", rsPath, "-o", binPath], {
        encoding: "utf8",
      });
      assert.equal(compile.error, undefined);
      assert.equal(compile.status, 0, `rustc failed:\n${compile.stderr}`);
      const run = spawnSync(binPath, [], { encoding: "utf8" });
      assert.equal(run.error, undefined);
      assert.equal(run.status, 0, `dirty tracking harness failed:\n${run.stderr}`);
    } finally {
      rmSync(harnessDir, { recursive: true, force: true });
    }
  });

  test("redacts static, literal, loop-scoped, and dynamic <Input secure> & <GpuiInput secure> values from --devtools while preserving secure={false}", () => {
    const dtCode = buildPerfTree(true);

    // Positive wrapper check: static secure={true} emits text-less __draki_dt_node (outside loop) and __draki_dt_none (inside <For>)
    assert.match(
      dtCode,
      /__draki_dt_node\(devtools_active,[\s\S]*?,\s*\d+,\s*Some\("pw-static"\),\s*"Input",\s*false,\s*devtools_hub\)/,
    );
    assert.match(
      dtCode,
      /__draki_dt_node\(devtools_active,[\s\S]*?,\s*\d+,\s*Some\("pw-lit-static"\),\s*"Input",\s*false,\s*devtools_hub\)/,
    );
    assert.match(
      dtCode,
      /__draki_dt_node\(devtools_active,[\s\S]*?,\s*\d+,\s*Some\("gpui-pw-static"\),\s*"GpuiInput",\s*false,\s*devtools_hub\)/,
    );
    assert.match(
      dtCode,
      /__dt_track_dyn\(devtools_active,[\s\S]*?Some\("row-pw"\),\s*tag:\s*"Input"[\s\S]*?,\s*__draki_dt_none,\s*devtools_hub\)/,
    );

    // Total non-leak proof: static secure secrets appear ONLY once (the widget value itself) and 0 times in DevTools closures/helpers/metadata
    assert.equal(
      dtCode.match(/state\.ui\.api_key\b/g)?.length,
      1,
      "state.ui.api_key must only appear in ensure_input(), never in any DevTools closure or helper",
    );
    assert.equal(
      dtCode.match(/hardcoded-jwt-secret/g)?.length,
      1,
      "hardcoded-jwt-secret must only appear in ensure_input(), never in any DevTools closure, helper, or metadata",
    );

    // Explicit secure={false} and omitted secure all report plain_note to DevTools
    const plainMatches = dtCode.match(
      /\|\| Some\(\(AsRef::<str>::as_ref\(&state\.ui\.plain_note\)\)\.to_string\(\)\)/g,
    );
    assert.equal(
      plainMatches?.length,
      3,
      "omitted secure, <Input secure={false}>, and <GpuiInput secure={false}> must all report plain_note",
    );

    // Dynamic secure={maskPin} gates state-bound Input, literal-value Input, and GpuiInput at runtime
    assert.ok(
      dtCode.includes(
        "|| if state.ui.mask_pin { None } else { Some((AsRef::<str>::as_ref(&state.ui.dynamic_pin)).to_string()) }",
      ),
    );
    assert.ok(
      dtCode.includes(
        '|| if state.ui.mask_pin { None } else { Some("hardcoded-otp".to_string()) }',
      ),
    );
    assert.ok(
      dtCode.includes(
        "|| if state.ui.mask_pin { None } else { Some((AsRef::<str>::as_ref(&state.ui.gpui_secret)).to_string()) }",
      ),
    );
  });

  test("omits __mark_dirty import in effect-only auto-state modules to avoid -D unused-imports", () => {
    const ir = runWithEvalContext({}, (ctx) => {
      const root = validateAndLowerNode(
        jsx(Button, {
          onClick: blur(),
          children: "Close Focus",
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/settings/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });
    const tree: AppIrTree = {
      appDir: "/tmp/draki-gpui-effect-only/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/draki-gpui-effect-only/app/settings/page.tsx",
          variantName: "Settings",
          moduleName: "page_settings",
          appMsgVariant: "PageSettings",
          viewFnName: "view_page_settings",
          params: [],
          layoutIndices: [],
          ir,
        },
      ],
    };
    const code = generateGpuiAppRs(tree, "/tmp/draki-gpui-effect-only/src/generated");
    assertValidRustSyntax(code);
    assert.match(code, /pub mod page_settings \{/);
    assert.doesNotMatch(code, /use super::__draki_mark_dirty as __mark_dirty;/);
  });
});
