import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  Input,
  Text,
  assignDebugNodeIds,
  runWithEvalContext,
  useShortcut,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { formatRustCode, generateAppRouterRs } from "../src/index.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024", "--check"], {
    input: formatRustCode(code),
    encoding: "utf8",
  });
  if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") return;
  assert.equal(res.status, 0, `Generated Rust failed rustfmt syntax check:\n${res.stderr}`);
}

function sliceRustBlock(code: string, signature: string): string {
  const start = code.indexOf(signature);
  assert.ok(start >= 0, `Missing signature: ${signature}`);
  const open = code.indexOf("{", start);
  assert.ok(open >= start, `Missing opening brace for: ${signature}`);
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    if (code[i] === "{") depth++;
    else if (code[i] === "}") {
      depth--;
      if (depth === 0) return code.slice(start, i + 1);
    }
  }
  assert.fail(`Unbalanced block for ${signature}`);
}

function buildIcedPerfTree(devtools: boolean): string {
  const ir = runWithEvalContext({}, (ctx) => {
    const [tab, setTab] = useUiState("home", "tab");
    const [password, setPassword] = useUiState("hunter2", "password");
    const [plainQuery, setPlainQuery] = useUiState("draki", "plainQuery");
    const [pinCode, setPinCode] = useUiState("0451", "pinCode");
    const [hidePin, setHidePin] = useUiState(true, "hidePin");

    useShortcut("Mod+K", setTab("palette"));
    useShortcut("Escape", setTab("home"), { allowInInput: true });

    const root = validateAndLowerNode(
      jsxs(Column, {
        style: { gap: 8 },
        children: [
          jsx(Text, { children: tab }),
          jsx(Input, {
            id: "iced-pw-static",
            "data-testid": "iced-pw-static",
            value: password,
            onChange: setPassword,
            secure: true,
          }),
          jsx(Input, {
            id: "iced-pw-lit-static",
            "data-testid": "iced-pw-lit-static",
            value: "iced-jwt-secret",
            secure: true,
          }),
          jsx(Input, { id: "iced-pw-lit-dyn", value: "iced-otp", secure: hidePin }),
          jsx(Input, { id: "iced-plain", value: plainQuery, onChange: setPlainQuery }),
          jsx(Input, {
            id: "iced-plain-false",
            value: plainQuery,
            onChange: setPlainQuery,
            secure: false,
          }),
          jsx(Input, {
            id: "iced-pw-dynamic",
            value: pinCode,
            onChange: setPinCode,
            secure: hidePin,
          }),
          jsx(Button, { onClick: setHidePin.toggle, children: "Toggle Pin" }),
          jsx(Button, { onClick: setHidePin(true), children: "Enable Pin" }),
          jsx(Button, { onClick: setHidePin(false), children: "Disable Pin" }),
          jsx(Button, { onClick: setTab("settings"), children: "Settings" }),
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
    appDir: "/tmp/draki-iced-perf-budget/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: "/tmp/draki-iced-perf-budget/app/page.tsx",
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
  const raw = generateAppRouterRs(tree, "/tmp/draki-iced-perf-budget/src/generated", { devtools });
  assertValidRustSyntax(raw);
  return raw;
}

describe("PERF-P0-2 Iced shortcut pre-filter, PartialEq setters & <Input secure> DevTools redaction", () => {
  test("pre-filters ShortcutKey against DRAKI_DECLARED_SHORTCUTS before focusable::count() and executes compiled shortcut + PartialEq state logic", () => {
    const code = buildIcedPerfTree(false);

    assert.ok(!code.includes(".to_string().to_string()"));
    assert.ok(code.includes("if self.password != v { self.password = v; }"));
    assert.ok(code.includes("if self.plain_query != v { self.plain_query = v; }"));
    assert.ok(code.includes("if !self.hide_pin { self.hide_pin = true; }"));
    assert.ok(code.includes("if self.hide_pin { self.hide_pin = false; }"));
    assert.doesNotMatch(code, /!= (?:true|false)\b/);
    assert.ok(code.includes('if self.tab != "settings" { self.tab = "settings".to_string(); }'));
    assert.ok(code.includes(".filter(|ev| Self::__draki_matches_any_declared_shortcut(*ev))"));

    const handleFn = sliceRustBlock(code, "fn handle_shortcut_key(");
    assert.match(
      handleFn,
      /if !Self::__draki_matches_any_declared_shortcut\(event\) \{\s*return iced::Task::none\(\);\s*\}[\s\S]*focusable::count\(\)/,
    );

    // Compile and execute the real generated DRAKI_DECLARED_SHORTCUTS, __draki_matches_any_declared_shortcut, and page_home::State
    const constStart = code.indexOf("const DRAKI_DECLARED_SHORTCUTS:");
    assert.ok(constStart >= 0, "missing DRAKI_DECLARED_SHORTCUTS");
    const constEnd = code.indexOf("];", constStart);
    assert.ok(constEnd > constStart);
    const declaredConst = code.slice(constStart, constEnd + 2);
    const matchesFn = sliceRustBlock(code, "fn __draki_matches_any_declared_shortcut(");
    const pageHomeMod = sliceRustBlock(code, "pub mod page_home {");

    const harnessDir = mkdtempSync(join(tmpdir(), "draki-iced-shortcut-filter-"));
    try {
      const rsPath = join(harnessDir, "iced_perf_check.rs");
      const binPath = join(
        harnessDir,
        process.platform === "win32" ? "iced_perf_check.exe" : "iced_perf_check",
      );
      writeFileSync(
        rsPath,
        [
          "#![allow(dead_code, unused_imports)]",
          "pub mod iced {",
          "    pub struct Task<M>(std::marker::PhantomData<M>);",
          "    impl<M> Task<M> { pub fn none() -> Self { Self(std::marker::PhantomData) } }",
          "}",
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
          "        pub enum KeyCode { KeyA, KeyK, Escape, ArrowLeft, ArrowRight }",
          "        #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "        pub struct Shortcut { pub modifiers: ShortcutModifiers, pub key: KeyCode }",
          "        impl Shortcut {",
          "            pub const fn new(modifiers: ShortcutModifiers, key: KeyCode) -> Self { Self { modifiers, key } }",
          "        }",
          "        #[derive(Debug, Clone, Copy, PartialEq, Eq)]",
          "        pub struct ShortcutKeyEvent { pub shortcut: Shortcut, pub repeat: bool, pub captured: bool }",
          "        impl ShortcutKeyEvent {",
          "            pub const fn new(shortcut: Shortcut, repeat: bool, captured: bool) -> Self {",
          "                Self { shortcut, repeat, captured }",
          "            }",
          "        }",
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
          "            pub fn matches_event(self, ev: ShortcutKeyEvent, input_focused: bool) -> bool {",
          "                if ev.repeat && !self.repeat { return false; }",
          "                if (input_focused || ev.captured) && !self.allow_in_input { return false; }",
          "                self.resolved() == ev.shortcut",
          "            }",
          "        }",
          "    }",
          "}",
          declaredConst,
          pageHomeMod,
          "struct App;",
          `impl App { ${matchesFn} }`,
          "fn main() {",
          "    use draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutKeyEvent, ShortcutModifiers};",
          '    let mod_k = Shortcut::new(if cfg!(target_os = "macos") { ShortcutModifiers::META } else { ShortcutModifiers::CONTROL }, KeyCode::KeyK);',
          "    let esc = Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape);",
          "    let alt_left = Shortcut::new(ShortcutModifiers::ALT, KeyCode::ArrowLeft);",
          "    let key_a = Shortcut::new(ShortcutModifiers::NONE, KeyCode::KeyA);",
          '    assert!(!App::__draki_matches_any_declared_shortcut(ShortcutKeyEvent::new(key_a, false, false)), "undeclared key must bail before focusable::count()");',
          '    assert!(App::__draki_matches_any_declared_shortcut(ShortcutKeyEvent::new(mod_k, false, false)), "declared Mod+K must pass pre-filter when uncaptured");',
          '    assert!(!App::__draki_matches_any_declared_shortcut(ShortcutKeyEvent::new(mod_k, false, true)), "Mod+K without allowInInput must be rejected when captured");',
          '    assert!(!App::__draki_matches_any_declared_shortcut(ShortcutKeyEvent::new(mod_k, true, false)), "Mod+K without repeat must be rejected on key repeat");',
          '    assert!(App::__draki_matches_any_declared_shortcut(ShortcutKeyEvent::new(esc, false, true)), "Escape with allowInInput=true must pass pre-filter even when captured");',
          '    assert!(App::__draki_matches_any_declared_shortcut(ShortcutKeyEvent::new(alt_left, false, false)), "built-in Alt+ArrowLeft must pass when uncaptured & non-repeat");',
          '    assert!(!App::__draki_matches_any_declared_shortcut(ShortcutKeyEvent::new(alt_left, true, false)), "built-in Alt+ArrowLeft must reject repeats");',
          '    assert!(!App::__draki_matches_any_declared_shortcut(ShortcutKeyEvent::new(alt_left, false, true)), "built-in Alt+ArrowLeft must reject captured events");',
          "    let mut s = page_home::State::default();",
          "    let ptr_before = s.password.as_ptr();",
          '    let _ = s.update(page_home::Message::SetPassword("hunter2".to_string()));',
          '    assert_eq!(s.password.as_ptr(), ptr_before, "identical PartialEq setter must preserve existing String allocation");',
          '    let _ = s.update(page_home::Message::SetPassword("rotated".to_string()));',
          '    assert_eq!(s.password, "rotated");',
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
      assert.equal(run.status, 0, `iced shortcut harness failed:\n${run.stderr}`);
    } finally {
      rmSync(harnessDir, { recursive: true, force: true });
    }
  });

  test("redacts static, literal, and dynamic <Input secure> values from --devtools while preserving secure={false}", () => {
    const dtCode = buildIcedPerfTree(true);

    // Positive wrapper check: static secure={true} emits text-less __draki_dt_node
    assert.match(
      dtCode,
      /__draki_dt_node\(devtools_active,[\s\S]*?,\s*\d+,\s*Some\("iced-pw-static"\),\s*"Input",\s*false,\s*devtools_hub\)/,
    );
    assert.match(
      dtCode,
      /__draki_dt_node\(devtools_active,[\s\S]*?,\s*\d+,\s*Some\("iced-pw-lit-static"\),\s*"Input",\s*false,\s*devtools_hub\)/,
    );

    // Total non-leak proof: static secure secrets appear ONLY once (the widget value itself) and 0 times in DevTools closures/helpers/metadata
    assert.equal(
      dtCode.match(/state\.password\b/g)?.length,
      1,
      "state.password must only appear in text_input(), never in any DevTools closure or helper",
    );
    assert.equal(
      dtCode.match(/iced-jwt-secret/g)?.length,
      1,
      "iced-jwt-secret must only appear in text_input(), never in any DevTools closure, helper, or metadata",
    );

    // Omitted secure and explicit secure={false} both report plain_query
    const plainMatches = dtCode.match(
      /\|\| Some\(\(AsRef::<str>::as_ref\(&state\.plain_query\)\)\.to_string\(\)\)/g,
    );
    assert.equal(
      plainMatches?.length,
      2,
      "omitted secure and <Input secure={false}> must both report plain_query",
    );

    // Dynamic secure={hidePin} gates both state-bound and literal-value <Input> at runtime
    assert.ok(
      dtCode.includes(
        "|| if state.hide_pin { None } else { Some((AsRef::<str>::as_ref(&state.pin_code)).to_string()) }",
      ),
    );
    assert.ok(
      dtCode.includes(
        '|| if state.hide_pin { None } else { Some("iced-otp".to_string()) }',
      ),
    );
  });
});
