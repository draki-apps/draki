/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  Column,
  Input,
  StaticEvalError,
  Text,
  TextEditor,
  batch,
  formatCanonicalShortcut,
  navigate,
  parseShortcutString,
  runWithEvalContext,
  useRoute,
  useShortcut,
  useShortcuts,
  useTextEditor,
  useTheme,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type ParsedShortcutSpec,
} from "../src/index.ts";
import { generateGpuiAppRs } from "../../gpui-core/src/index.ts";
import { formatRustCode, generateAppRouterRs } from "../../iced-core/src/index.ts";

const SHORTCUT_BDD_DIR = join(tmpdir(), "draki-shortcut-bdd");
const SHORTCUT_BDD_EMPTY_DIR = join(tmpdir(), "draki-shortcut-bdd-empty");

const INVALID_SHORTCUT_PATTERNS: Readonly<Record<string, RegExp>> = {
  "": /requires a non-empty shortcut string/,
  "Ctrl+Shift": /must include a non-modifier main key/,
  "Ctrl+Control+A": /duplicate or conflicting modifier "Control"/,
  "CmdOrCtrl+Cmd+K": /duplicate or conflicting modifier "Cmd"/,
  "CmdOrCtrl+Ctrl+K": /duplicate or conflicting modifier "Ctrl"/,
  "Ctrl+A+B": /multiple main keys specified \("B"\)/,
  "Ctrl+A+Shift": /modifier "Shift" must appear before the main key/,
  "Ctrl++A": /empty token between "\+" separators/,
  "Ctrl+UnknownKey": /unrecognized modifier or key "UnknownKey"/,
};

interface BddStep {
  text: string;
  table: string[][];
  line: number;
}

interface BddScenario {
  name: string;
  tags: string[];
  steps: BddStep[];
}

function parseFeatureScenarios(source: string): BddScenario[] {
  const scenarios: BddScenario[] = [];
  let pendingTags: string[] = [];
  let current: BddScenario | null = null;
  let seenFeature = false;

  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const lineNo = i + 1;
    const trimmed = lines[i]!.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    if (trimmed.startsWith("@")) {
      pendingTags.push(...trimmed.split(/\s+/));
      continue;
    }
    if (trimmed.startsWith("Feature:")) {
      seenFeature = true;
      pendingTags = [];
      continue;
    }
    if (trimmed.startsWith("Scenario:")) {
      if (current) {
        assert.ok(current.steps.length > 0, `Scenario "${current.name}" has zero steps.`);
        scenarios.push(current);
      }
      current = {
        name: trimmed.slice("Scenario:".length).trim(),
        tags: pendingTags,
        steps: [],
      };
      pendingTags = [];
      continue;
    }
    if (trimmed.startsWith("|")) {
      assert.ok(current && current.steps.length > 0, `Table row outside step on line ${lineNo}`);
      const cells = trimmed
        .slice(1, -1)
        .split("|")
        .map((c) => c.trim());
      current.steps[current.steps.length - 1]!.table.push(cells);
      continue;
    }
    const prefix = ["Given ", "When ", "Then ", "And ", "But "].find((p) =>
      trimmed.startsWith(p),
    );
    if (prefix) {
      assert.ok(current, `Step outside scenario on line ${lineNo}: ${trimmed}`);
      current.steps.push({
        text: trimmed.slice(prefix.length).trim(),
        table: [],
        line: lineNo,
      });
    } else if (current) {
      throw new Error(`Unrecognized Gherkin line ${lineNo}: ${trimmed}`);
    } else {
      assert.ok(seenFeature, `Unexpected line before Feature on line ${lineNo}: ${trimmed}`);
    }
  }
  if (current) {
    assert.ok(current.steps.length > 0, `Scenario "${current.name}" has zero steps.`);
    scenarios.push(current);
  }
  return scenarios;
}

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(`rustfmt is required to validate generated Rust: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `Generated Rust failed rustfmt:\n${res.stderr}`);
}

function extractMatchShortcutBody(rs: string, label: string): string {
  const start = rs.indexOf("fn match_shortcut(");
  assert.ok(start > 0, `${label}: missing match_shortcut`);
  const after = rs.slice(start);
  const nextFn = after.indexOf("\n    pub fn ", 32);
  const nextAllow = after.indexOf("\n    #[allow(", 32);
  const candidates = [nextFn, nextAllow].filter((i) => i > 0);
  const end = candidates.length > 0 ? Math.min(...candidates) : after.length;
  return after.slice(0, end);
}

function buildShortcutDemoTree(): AppIrTree {
  const layoutIr = runWithEvalContext({}, (ctx) => {
    const [sidebarOpen, setSidebarOpen] = useUiState(true, "sidebarOpen");
    const theme = useTheme();
    const route = useRoute();
    useShortcuts({
      "CmdOrCtrl+B": setSidebarOpen.toggle,
      "CmdOrCtrl+Shift+D": theme.toggle,
      "Alt+2": route.push("/settings"),
    });
    const root = validateAndLowerNode(
      <Column>
        <Text>{sidebarOpen.select("open", "closed")}</Text>
      </Column>,
    );
    return {
      version: 1 as const,
      kind: "layout" as const,
      source: "app/layout.tsx",
      local_states: ctx.localStates.decls,
      shortcuts: ctx.localStates.shortcuts,
      root,
    };
  });

  const slotIr = runWithEvalContext({}, (ctx) => {
    const [pinned, setPinned] = useUiState(false, "pinned");
    useShortcut("CmdOrCtrl+I", setPinned.toggle);
    const root = validateAndLowerNode(
      <Column>
        <Text>{pinned.select("pinned", "unpinned")}</Text>
      </Column>,
    );
    return {
      version: 1 as const,
      kind: "page" as const,
      source: "app/@panel/page.tsx",
      local_states: ctx.localStates.decls,
      shortcuts: ctx.localStates.shortcuts,
      root,
    };
  });

  const homeIr = runWithEvalContext({}, (ctx) => {
    const [count, setCount] = useUiState(0, "count");
    const [modalOpen, setModalOpen] = useUiState(false, "modalOpen");
    const [query, setQuery] = useUiState("", "query");
    const editor = useTextEditor("", "editor");
    const route = useRoute();

    useShortcut("Escape", setQuery.clear, { when: query.isEmpty().not() });
    useShortcut("Escape", route.clearError, { when: route.hasError });
    useShortcut("Escape", setModalOpen(false), { when: modalOpen, allowInInput: true });
    useShortcut("CmdOrCtrl+K", batch(setCount.inc(1), setModalOpen.toggle));
    useShortcut("Alt+1", navigate("/"));

    const root = validateAndLowerNode(
      <Column>
        <Input value={query} onChange={setQuery} placeholder="Search..." />
        <TextEditor content={editor} />
        <Text>{count}</Text>
      </Column>,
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

  const settingsIr = runWithEvalContext({}, (ctx) => {
    const root = validateAndLowerNode(<Text>Settings</Text>);
    return {
      version: 1 as const,
      kind: "page" as const,
      source: "app/settings/page.tsx",
      local_states: ctx.localStates.decls,
      root,
    };
  });

  return {
    appDir: join(SHORTCUT_BDD_DIR, "app"),
    layouts: [
      {
        segments: [],
        tsxPath: "app/layout.tsx",
        moduleName: "layout_root",
        fieldName: "root",
        appMsgVariant: "LayoutRoot",
        viewFnName: "view_layout_root",
        params: [],
        slotNames: ["panel"],
        parallelSlotIndices: [0],
        ir: layoutIr,
      },
    ],
    parallelSlots: [
      {
        name: "panel",
        fieldName: "panel",
        pascalId: "Panel",
        ownerSegments: [],
        pages: [
          {
            segments: [],
            tsxPath: "app/@panel/page.tsx",
            variantName: "Home",
            moduleName: "slot_panel_home",
            appMsgVariant: "SlotPanelHome",
            viewFnName: "view_slot_panel_home",
            params: [],
            ir: slotIr,
          },
        ],
      },
    ],
    pages: [
      {
        segments: [],
        tsxPath: "app/page.tsx",
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: [0],
        ir: homeIr,
      },
      {
        segments: [{ kind: "static", name: "settings" }],
        tsxPath: "app/settings/page.tsx",
        variantName: "Settings",
        moduleName: "page_settings",
        appMsgVariant: "PageSettings",
        viewFnName: "view_page_settings",
        params: [],
        layoutIndices: [0],
        ir: settingsIr,
      },
    ],
  };
}

function buildZeroShortcutTree(): AppIrTree {
  const ir = runWithEvalContext({}, () => ({
    version: 1 as const,
    kind: "page" as const,
    source: "app/page.tsx",
    root: validateAndLowerNode(<Text>Plain</Text>),
  }));
  return {
    appDir: join(SHORTCUT_BDD_EMPTY_DIR, "app"),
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
        ir,
      },
    ],
  };
}

interface CodegenWorld {
  parsedSpec?: ParsedShortcutSpec;
  invalidInputs: string[];
  parseErrors: Array<{ input: string; err: unknown }>;
  shortcutTree?: AppIrTree;
  emptyTree?: AppIrTree;
  icedShortcutRs?: string;
  gpuiShortcutRs?: string;
  icedEmptyRs?: string;
  gpuiEmptyRs?: string;
}

const __dirname = dirname(fileURLToPath(import.meta.url));
const featurePath = resolve(__dirname, "../../../tests/bdd/features/15_in_app_shortcuts.feature");
const allScenarios = parseFeatureScenarios(readFileSync(featurePath, "utf8"));

describe("BDD Feature: 15_in_app_shortcuts.feature (@codegen & tag coverage)", () => {
  test("every scenario in 15_in_app_shortcuts.feature is owned by at least one executable BDD runner", () => {
    const ownedTags = new Set(["@runtime", "@codegen", "@gpui-adapter"]);
    assert.ok(allScenarios.length >= 8, "expected complete BDD scenario coverage");
    for (const sc of allScenarios) {
      assert.ok(
        sc.tags.some((t) => ownedTags.has(t)),
        `Scenario "${sc.name}" has no executable runner tag (${sc.tags.join(", ")})`,
      );
    }
  });

  const codegenScenarios = allScenarios.filter((s) => s.tags.includes("@codegen"));
  assert.equal(codegenScenarios.length, 4, "expected 4 @codegen scenarios");

  for (const scenario of codegenScenarios) {
    test(`Scenario: ${scenario.name}`, () => {
      const world: CodegenWorld = { invalidInputs: [], parseErrors: [] };

      for (const step of scenario.steps) {
        const text = step.text;

        const declMatch = text.match(/^a declarative shortcut "([^"]+)"$/);
        if (declMatch) {
          world.parsedSpec = parseShortcutString(declMatch[1]!);
          continue;
        }

        if (text === "resolved for target platforms:") {
          assert.ok(world.parsedSpec);
          assert.ok(step.table.length >= 2);
          continue;
        }

        if (text === "the TypeScript IR keeps cmd_or_ctrl unresolved for target-portable codegen") {
          assert.ok(world.parsedSpec);
          assert.equal(world.parsedSpec.cmd_or_ctrl, true);
          assert.equal(world.parsedSpec.ctrl, false);
          assert.equal(world.parsedSpec.meta, false);
          assert.equal(world.parsedSpec.shift, true);
          assert.equal(world.parsedSpec.key, "KeyK");
          assert.equal(formatCanonicalShortcut(world.parsedSpec), "CmdOrCtrl+Shift+KeyK");
          continue;
        }

        if (
          text ===
          "Rust ShortcutBinding resolves each target platform identically to Shortcut::parse_for_platform"
        ) {
          // Cross-checked directly in crates/draki-runtime/tests/bdd_shortcuts.rs.
          continue;
        }

        if (text === "invalid shortcut strings:") {
          world.invalidInputs = step.table.slice(1).map((r) => r[0]!);
          continue;
        }

        if (text === "each shortcut string is parsed") {
          world.parseErrors = world.invalidInputs.map((input) => {
            try {
              parseShortcutString(input);
              return { input, err: undefined };
            } catch (err) {
              return { input, err };
            }
          });
          continue;
        }

        if (
          text ===
          "every invalid shortcut fails with a structured parse error in both TypeScript and Rust"
        ) {
          assert.ok(world.parseErrors.length > 0);
          for (const { input, err } of world.parseErrors) {
            assert.ok(
              err instanceof StaticEvalError,
              `expected StaticEvalError for "${input}", got ${String(err)}`,
            );
            const expectedPattern = INVALID_SHORTCUT_PATTERNS[input];
            assert.ok(
              expectedPattern,
              `missing expected diagnostic pattern for invalid shortcut "${input}"`,
            );
            assert.match(
              err.message,
              expectedPattern,
              `unexpected StaticEvalError message for "${input}"`,
            );
          }
          continue;
        }

        if (
          text ===
          "a multi-route TSX app with layout, parallel slot, and page shortcuts including route navigation, router clearError, theme toggle, batch actions, and input focus guards"
        ) {
          world.shortcutTree = buildShortcutDemoTree();
          continue;
        }

        if (
          text ===
          "a multi-route TSX app with shortcuts on active pages and a separate zero-shortcut TSX app"
        ) {
          world.shortcutTree = buildShortcutDemoTree();
          world.emptyTree = buildZeroShortcutTree();
          continue;
        }

        if (text === "Rust code is emitted for both Iced and GPUI") {
          if (world.shortcutTree) {
            world.icedShortcutRs = formatRustCode(
              generateAppRouterRs(world.shortcutTree, join(SHORTCUT_BDD_DIR, "src"), {
                devtools: false,
              }),
            );
            world.gpuiShortcutRs = formatRustCode(
              generateGpuiAppRs(world.shortcutTree, join(SHORTCUT_BDD_DIR, "src"), {
                devtools: false,
              }),
            );
          }
          if (world.emptyTree) {
            world.icedEmptyRs = formatRustCode(
              generateAppRouterRs(world.emptyTree, join(SHORTCUT_BDD_EMPTY_DIR, "src"), {
                devtools: false,
              }),
            );
            world.gpuiEmptyRs = formatRustCode(
              generateGpuiAppRs(world.emptyTree, join(SHORTCUT_BDD_EMPTY_DIR, "src"), {
                devtools: false,
              }),
            );
          }
          continue;
        }

        if (text === "both generated Rust modules pass rustfmt edition 2024 syntax verification") {
          assert.ok(world.icedShortcutRs && world.gpuiShortcutRs);
          assertValidRustSyntax(world.icedShortcutRs);
          assertValidRustSyntax(world.gpuiShortcutRs);
          continue;
        }

        if (
          text ===
          "both engines dispatch active page shortcuts before active parallel slots and layouts"
        ) {
          for (const [label, rs] of [
            ["iced", world.icedShortcutRs!],
            ["gpui", world.gpuiShortcutRs!],
          ] as const) {
            const matchSlice = extractMatchShortcutBody(rs, label);
            const pageKeyKIdx = matchSlice.indexOf("KeyCode::KeyK");
            const slotIdx = matchSlice.indexOf("match_slot_panel_shortcut(");
            const layoutIdx = matchSlice.indexOf("self.match_layout_root_shortcut(");
            assert.ok(
              pageKeyKIdx > 0 && slotIdx > pageKeyKIdx && layoutIdx > slotIdx,
              `${label}: expected page -> slot -> layout order (page=${pageKeyKIdx}, slot=${slotIdx}, layout=${layoutIdx})`,
            );
          }
          continue;
        }

        if (
          text ===
          "both engines emit LIFO Escape ordering with reactive when guards and route.clearError support"
        ) {
          for (const [label, rs] of [
            ["iced", world.icedShortcutRs!],
            ["gpui", world.gpuiShortcutRs!],
          ] as const) {
            const matchSlice = extractMatchShortcutBody(rs, label);
            const modalIdx = matchSlice.indexOf("state.modal_open");
            const clearErrIdx = matchSlice.indexOf("RouterMessage::ClearError");
            const queryIdx = matchSlice.indexOf("state.query");
            assert.ok(
              modalIdx > 0 && clearErrIdx > modalIdx && queryIdx > clearErrIdx,
              `${label}: expected LIFO Escape order (modal_open=${modalIdx}, ClearError=${clearErrIdx}, query=${queryIdx})`,
            );
          }
          continue;
        }

        if (
          text ===
          "Iced emits non-short-circuiting is_focused focus probes chained to ShortcutFocusComplete"
        ) {
          const rs = world.icedShortcutRs!;
          assert.ok(rs.includes("iced::widget::operation::is_focused"));
          assert.ok(rs.includes("ShortcutFocusProbe"));
          assert.match(
            rs,
            /probes\.chain\(\s*iced::Task::done\(\s*AppMessage::ShortcutFocusComplete\(\s*probe_id\s*,?\s*\)\s*,?\s*\)\s*,?\s*\)/,
          );
          continue;
        }

        if (
          text ===
          "GPUI emits InputHost begin_frame, has_focused_input, intercept_keystrokes, stop_propagation, and prevent_default"
        ) {
          const rs = world.gpuiShortcutRs!;
          assert.ok(rs.includes("self.inputs.begin_frame();"));
          assert.ok(rs.includes("app.inputs.has_focused_input(window, cx)"));
          assert.ok(rs.includes("cx.intercept_keystrokes("));
          assert.ok(rs.includes("cx.stop_propagation();"));
          assert.ok(rs.includes("window.prevent_default();"));
          continue;
        }

        if (
          text ===
          "the shortcut-enabled apps guard page shortcut matching with router.current_route::<Route>().is_some()"
        ) {
          for (const [label, rs] of [
            ["iced", world.icedShortcutRs!],
            ["gpui", world.gpuiShortcutRs!],
          ] as const) {
            const matchIdx = rs.indexOf("fn match_shortcut(");
            const matchSlice = rs.slice(matchIdx, matchIdx + 500);
            assert.ok(
              matchSlice.includes("if router.current_route::<Route>().is_some()"),
              `${label}: match_shortcut must guard active page matching on unmatched 404 routes`,
            );
          }
          continue;
        }

        if (
          text ===
          "the zero-shortcut apps omit match_shortcut, ShortcutKeyEvent, and intercept_keystrokes completely"
        ) {
          for (const [label, rs] of [
            ["iced", world.icedEmptyRs!],
            ["gpui", world.gpuiEmptyRs!],
          ] as const) {
            assertValidRustSyntax(rs);
            assert.ok(!rs.includes("match_shortcut"), `${label}: zero-shortcut app leaked match_shortcut`);
            assert.ok(!rs.includes("ShortcutKeyEvent"), `${label}: zero-shortcut app leaked ShortcutKeyEvent`);
            assert.ok(!rs.includes("intercept_keystrokes"), `${label}: zero-shortcut app leaked intercept_keystrokes`);
          }
          continue;
        }

        throw new Error(`Unhandled BDD step on line ${step.line}: ${text}`);
      }
    });
  }
});
