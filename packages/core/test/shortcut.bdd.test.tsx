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

/**
 * Extracts a brace-balanced Rust block starting at `signature`, skipping line/block comments,
 * regular and raw string literals, and Rust char literals (while ignoring Rust lifetimes).
 */
function extractRustBlock(rs: string, signature: string, label: string): string {
  const start = rs.indexOf(signature);
  assert.ok(start >= 0, `${label}: missing "${signature}"`);
  const openBrace = rs.indexOf("{", start + signature.length);
  assert.ok(openBrace >= 0, `${label}: missing opening "{" after "${signature}"`);

  const isIdentChar = (c: string | undefined) => c !== undefined && /[A-Za-z0-9_]/.test(c);
  let depth = 0;
  let inString = false;
  let rawStringHashes = -1;
  let inLineComment = false;
  let blockCommentDepth = 0;

  for (let i = openBrace; i < rs.length; i++) {
    const ch = rs[i]!;
    const next = rs[i + 1];

    if (inLineComment) {
      if (ch === "\n") inLineComment = false;
      continue;
    }
    if (blockCommentDepth > 0) {
      if (ch === "/" && next === "*") {
        blockCommentDepth++;
        i++;
      } else if (ch === "*" && next === "/") {
        blockCommentDepth--;
        i++;
      }
      continue;
    }
    if (rawStringHashes >= 0) {
      if (ch === '"') {
        let matched = true;
        for (let h = 1; h <= rawStringHashes; h++) {
          if (rs[i + h] !== "#") {
            matched = false;
            break;
          }
        }
        if (matched) {
          i += rawStringHashes;
          rawStringHashes = -1;
        }
      }
      continue;
    }
    if (inString) {
      if (ch === "\\") {
        i++;
        continue;
      }
      if (ch === '"') inString = false;
      continue;
    }

    if (ch === "/" && next === "/") {
      inLineComment = true;
      i++;
      continue;
    }
    if (ch === "/" && next === "*") {
      blockCommentDepth = 1;
      i++;
      continue;
    }
    // Raw string literal: `r"..."`, `r#"..."#`, `br"..."`, `br#"..."#` (never inside an identifier).
    if (
      (ch === "r" && !isIdentChar(rs[i - 1])) ||
      (ch === "b" && next === "r" && !isIdentChar(rs[i - 1]))
    ) {
      const rPos = ch === "b" ? i + 1 : i;
      let j = rPos + 1;
      while (rs[j] === "#") j++;
      if (rs[j] === '"') {
        rawStringHashes = j - (rPos + 1);
        i = j;
        continue;
      }
    }
    if (ch === '"') {
      inString = true;
      continue;
    }
    // Rust char literal (`'{'`, `'}'`, `'"'`, `'\\'`, `'\''`, `'\u{7b}'`), distinguishing from lifetimes (`'a`, `'static`).
    if (ch === "'") {
      if (next === "\\") {
        let j = i + 2;
        if (j < rs.length) j++;
        while (j < rs.length && rs[j] !== "'") j++;
        if (j < rs.length) {
          i = j;
          continue;
        }
      } else if (next !== undefined && next !== "'" && rs[i + 2] === "'") {
        i += 2;
        continue;
      }
    }

    if (ch === "{") {
      depth++;
    } else if (ch === "}") {
      depth--;
      if (depth === 0) {
        return rs.slice(start, i + 1);
      }
    }
  }
  assert.fail(`${label}: unbalanced braces while extracting "${signature}"`);
}

function buildSingleShortcutTree(shortcutSpec: string): AppIrTree {
  const ir = runWithEvalContext({}, (ctx) => {
    const [triggered, setTriggered] = useUiState(false, "triggered");
    useShortcut(shortcutSpec, setTriggered(true));
    return {
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: ctx.localStates.decls,
      shortcuts: ctx.localStates.shortcuts,
      root: validateAndLowerNode(<Text>{triggered.select("yes", "no")}</Text>),
    };
  });
  return {
    appDir: "/tmp/draki-shortcut-single/app",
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

const INVALID_SHORTCUT_PATTERNS: Readonly<Record<string, RegExp>> = {
  "": /non-empty shortcut string/,
  "Ctrl+Shift": /non-modifier main key/,
  "Ctrl+Control+A": /duplicate or conflicting modifier/,
  "CmdOrCtrl+Cmd+K": /duplicate or conflicting modifier/,
  "CmdOrCtrl+Ctrl+K": /duplicate or conflicting modifier/,
  "Ctrl+A+B": /multiple main keys/,
  "Ctrl+A+Shift": /must appear before the main key/,
  "Ctrl++A": /empty token/,
  "Ctrl+UnknownKey": /unrecognized modifier or key/,
};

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
  targetPlatformRows: Array<{ platform: string; expected: string }>;
  singleIcedRs?: string;
  singleGpuiRs?: string;
  invalidInputs: string[];
  parseErrors: Array<{ input: string; err: unknown }>;
  shortcutTree?: AppIrTree;
  emptyTree?: AppIrTree;
  icedShortcutRs?: string;
  gpuiShortcutRs?: string;
  icedDevtoolsRs?: string;
  gpuiDevtoolsRs?: string;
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
      const world: CodegenWorld = {
        targetPlatformRows: [],
        invalidInputs: [],
        parseErrors: [],
      };

      for (const step of scenario.steps) {
        const text = step.text;

        const declMatch = text.match(/^a declarative shortcut "([^"]+)"$/);
        if (declMatch) {
          world.parsedSpec = parseShortcutString(declMatch[1]!);
          continue;
        }

        if (text === "resolved for target platforms:") {
          assert.ok(world.parsedSpec, "declarative shortcut must be parsed before platform resolution");
          world.targetPlatformRows = step.table.slice(1).map((row) => ({
            platform: row[0]!,
            expected: row[1]!,
          }));
          assert.deepEqual(
            world.targetPlatformRows.map((r) => r.platform),
            ["macos", "linux", "windows"],
          );
          const singleTree = buildSingleShortcutTree(world.parsedSpec.raw);
          world.singleIcedRs = formatRustCode(
            generateAppRouterRs(singleTree, "/tmp/draki-shortcut-single/src", { devtools: false }),
          );
          world.singleGpuiRs = formatRustCode(
            generateGpuiAppRs(singleTree, "/tmp/draki-shortcut-single/src", { devtools: false }),
          );
          continue;
        }

        if (text === "the TypeScript IR keeps cmd_or_ctrl unresolved for target-portable codegen") {
          const spec = world.parsedSpec;
          assert.ok(spec);
          assert.equal(spec.cmd_or_ctrl, true);
          assert.equal(spec.ctrl, false);
          assert.equal(spec.meta, false);
          assert.equal(spec.shift, true);
          assert.equal(spec.key, "KeyK");
          assert.equal(formatCanonicalShortcut(spec), "CmdOrCtrl+Shift+KeyK");
          for (const [label, rs] of [
            ["iced", world.singleIcedRs!],
            ["gpui", world.singleGpuiRs!],
          ] as const) {
            assertValidRustSyntax(rs);
            const matchBody = extractRustBlock(rs, "fn match_shortcut(", label);
            assert.match(
              matchBody,
              new RegExp(
                `ShortcutBinding::new\\(\\s*draki_runtime::shortcut::ShortcutModifiers::SHIFT,\\s*true,\\s*draki_runtime::shortcut::KeyCode::${spec.key},\\s*false,\\s*false,?\\s*\\)`,
              ),
              `${label}: codegen must emit cmd_or_ctrl = true without baking host META/CONTROL`,
            );
            assert.ok(
              !matchBody.includes("ShortcutModifiers::META") &&
                !matchBody.includes("ShortcutModifiers::CONTROL"),
              `${label}: CmdOrCtrl codegen must not bake concrete META or CONTROL modifiers`,
            );
          }
          continue;
        }

        if (
          text ===
          "Rust ShortcutBinding resolves each target platform identically to Shortcut::parse_for_platform"
        ) {
          const spec = world.parsedSpec;
          assert.ok(spec, "declarative shortcut must be parsed before checking platform rows");
          assert.ok(world.targetPlatformRows.length >= 2, "expected at least 2 target platform rows");
          for (const { platform, expected } of world.targetPlatformRows) {
            const parsedExpected = parseShortcutString(expected);
            assert.equal(parsedExpected.cmd_or_ctrl, false);
            assert.equal(parsedExpected.shift, spec.shift);
            assert.equal(parsedExpected.alt, spec.alt);
            assert.equal(parsedExpected.key, spec.key);
            if (platform === "macos") {
              assert.equal(parsedExpected.meta, spec.meta || spec.cmd_or_ctrl);
              assert.equal(parsedExpected.ctrl, spec.ctrl);
            } else {
              assert.equal(parsedExpected.ctrl, spec.ctrl || spec.cmd_or_ctrl);
              assert.equal(parsedExpected.meta, spec.meta);
            }
          }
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
            const pattern = INVALID_SHORTCUT_PATTERNS[input];
            assert.ok(pattern, `missing expected diagnostic regex for invalid input "${input}"`);
            assert.ok(
              err instanceof StaticEvalError && pattern.test(err.message),
              `expected StaticEvalError matching ${pattern} for "${input}", got ${String(err)}`,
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
            world.icedDevtoolsRs = formatRustCode(
              generateAppRouterRs(world.shortcutTree, "/tmp/draki-shortcut-bdd/src", {
                devtools: true,
              }),
            );
            world.gpuiDevtoolsRs = formatRustCode(
              generateGpuiAppRs(world.shortcutTree, "/tmp/draki-shortcut-bdd/src", {
                devtools: true,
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
          assertValidRustSyntax(world.icedDevtoolsRs!);
          assertValidRustSyntax(world.gpuiDevtoolsRs!);

          const icedDevtoolsUpdate = extractRustBlock(
            world.icedDevtoolsRs!,
            "pub fn update(&mut self, message: AppMessage)",
            "iced devtools App::update",
          );
          assert.ok(
            icedDevtoolsUpdate.includes("AppMessage::ShortcutKey(") &&
              icedDevtoolsUpdate.includes("self.handle_shortcut_key(") &&
              icedDevtoolsUpdate.includes("AppMessage::ShortcutFocusResolved("),
            "devtools: true Iced update() must preserve ShortcutKey, handle_shortcut_key, and ShortcutFocusResolved",
          );

          const gpuiDevtoolsIntercept = extractRustBlock(
            world.gpuiDevtoolsRs!,
            "cx.intercept_keystrokes(",
            "gpui devtools intercept_keystrokes",
          );
          const gpuiDevtoolsRender = extractRustBlock(
            world.gpuiDevtoolsRs!,
            "fn render(",
            "gpui devtools render",
          );
          assert.ok(
            gpuiDevtoolsIntercept.includes("app.state.match_shortcut("),
            "devtools: true GPUI intercept_keystrokes must dispatch through app.state.match_shortcut(",
          );
          assert.ok(
            gpuiDevtoolsRender.includes(".track_focus(&self.shortcut_focus)") &&
              gpuiDevtoolsRender.includes(".capture_key_up("),
            "devtools: true GPUI render() must preserve shortcut_focus tracking and capture_key_up",
          );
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
            const matchSlice = extractRustBlock(rs, "fn match_shortcut(", label);
            const homeArm = extractRustBlock(
              matchSlice,
              "PageState::Home(state) =>",
              `${label} Home arm`,
            );
            const pageKeyKIdx = homeArm.indexOf("KeyCode::KeyK");
            const slotIdx = homeArm.indexOf("match_slot_panel_shortcut(");
            const layoutIdx = homeArm.indexOf("self.match_layout_root_shortcut(");
            assert.ok(
              pageKeyKIdx > 0 && slotIdx > pageKeyKIdx && layoutIdx > slotIdx,
              `${label}: expected Home arm page -> slot -> layout order (page=${pageKeyKIdx}, slot=${slotIdx}, layout=${layoutIdx})`,
            );

            const settingsArm = extractRustBlock(
              matchSlice,
              "PageState::Settings =>",
              `${label} Settings arm`,
            );
            assert.ok(
              !settingsArm.includes("KeyCode::KeyK") && !settingsArm.includes("PageHome"),
              `${label}: PageState::Settings arm must remain isolated from Home shortcuts`,
            );
            const settingsSlotIdx = settingsArm.indexOf("match_slot_panel_shortcut(");
            const settingsLayoutIdx = settingsArm.indexOf("self.match_layout_root_shortcut(");
            assert.ok(
              settingsSlotIdx > 0 && settingsLayoutIdx > settingsSlotIdx,
              `${label}: PageState::Settings arm must delegate slot -> layout (slot=${settingsSlotIdx}, layout=${settingsLayoutIdx})`,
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
            const matchSlice = extractRustBlock(rs, "fn match_shortcut(", label);
            const homeArm = extractRustBlock(matchSlice, "PageState::Home(state) =>", `${label} Home arm`);
            const modalMatch = homeArm.match(
              /ShortcutBinding::new\(\s*draki_runtime::shortcut::ShortcutModifiers::NONE,\s*false,\s*draki_runtime::shortcut::KeyCode::Escape,\s*true,\s*false,?\s*\)\s*\.matches_event\(event,\s*input_focused\)\s*&&\s*\(state\.modal_open\)\s*\{\s*return Some\(AppMessage::PageHome\(page_home::Message::SetModalOpen\)\);/,
            );
            const clearErrMatch = homeArm.match(
              /ShortcutBinding::new\(\s*draki_runtime::shortcut::ShortcutModifiers::NONE,\s*false,\s*draki_runtime::shortcut::KeyCode::Escape,\s*false,\s*false,?\s*\)\s*\.matches_event\(event,\s*input_focused\)\s*&&\s*\(router\.error\(\)\.is_some\(\)\)\s*\{\s*return Some\(AppMessage::Router\(RouterMessage::ClearError\)\);/,
            );
            const clearQueryMatch = homeArm.match(
              /ShortcutBinding::new\(\s*draki_runtime::shortcut::ShortcutModifiers::NONE,\s*false,\s*draki_runtime::shortcut::KeyCode::Escape,\s*false,\s*false,?\s*\)\s*\.matches_event\(event,\s*input_focused\)\s*&&\s*\(draki_ops::not\(draki_ops::str_is_empty\(&state\.query\)\)\)\s*\{\s*return Some\(AppMessage::PageHome\(page_home::Message::ClearQuery\)\);/,
            );
            assert.ok(modalMatch?.index !== undefined, `${label}: missing allowInInput Escape modal guard`);
            assert.ok(clearErrMatch?.index !== undefined, `${label}: missing route.hasError Escape clearError guard`);
            assert.ok(clearQueryMatch?.index !== undefined, `${label}: missing !query.isEmpty() Escape clearQuery guard`);
            assert.ok(
              modalMatch.index < clearErrMatch.index && clearErrMatch.index < clearQueryMatch.index,
              `${label}: expected LIFO Escape order (modal=${modalMatch.index}, clearError=${clearErrMatch.index}, clearQuery=${clearQueryMatch.index})`,
            );
          }
          continue;
        }

        if (text === "Iced emits live focusable::count focus probes routed to ShortcutFocusResolved") {
          const rs = world.icedShortcutRs!;
          const handleKeyBlock = extractRustBlock(rs, "fn handle_shortcut_key(", "iced handle_shortcut_key");
          assert.ok(
            handleKeyBlock.includes("iced::advanced::widget::operation::focusable::count()"),
            "Iced must probe live focusable widgets via focusable::count()",
          );
          assert.ok(
            handleKeyBlock.includes("iced::advanced::widget::operation::scope("),
            "Iced multi-window focus probe must be scoped to the active window root",
          );
          assert.ok(
            handleKeyBlock.includes("AppMessage::ShortcutFocusResolved("),
            "Iced focus probe must resolve into AppMessage::ShortcutFocusResolved",
          );
          assert.ok(
            !rs.includes("ShortcutFocusComplete("),
            "Iced must not emit deprecated ShortcutFocusComplete probe path",
          );
          continue;
        }

        if (
          text ===
          "GPUI emits InputHost begin_frame/end_frame, has_focused_input, intercept_keystrokes, held_shortcut_keys repeat tracking, stop_propagation, and prevent_default"
        ) {
          const rs = world.gpuiShortcutRs!;

          const renderBlock = extractRustBlock(rs, "fn render(", "gpui render");
          const beginIdx = renderBlock.indexOf("self.inputs.begin_frame();");
          const pageMatchIdx = renderBlock.indexOf("match &self.state.page");
          const endIdx = renderBlock.indexOf("self.inputs.end_frame();");
          assert.ok(
            beginIdx > 0 && pageMatchIdx > beginIdx && endIdx > pageMatchIdx,
            `gpui render(): expected begin_frame -> match &self.state.page -> end_frame (begin=${beginIdx}, page=${pageMatchIdx}, end=${endIdx})`,
          );
          const keyUpBlock = extractRustBlock(renderBlock, ".capture_key_up(", "gpui capture_key_up");
          assert.match(
            keyUpBlock,
            /held_shortcut_keys\s*\.remove\(/,
            "gpui render(): capture_key_up must clear released key from held_shortcut_keys",
          );

          const interceptBlock = extractRustBlock(
            rs,
            "cx.intercept_keystrokes(",
            "gpui intercept_keystrokes",
          );
          assert.ok(
            interceptBlock.includes("window.window_handle().window_id() != __shortcut_window_id"),
            "gpui intercept_keystrokes must filter events to the owning window_id",
          );
          assert.ok(
            interceptBlock.includes("keystroke_to_shortcut_event(&ev.keystroke, false)"),
            "gpui intercept_keystrokes must convert keystrokes via keystroke_to_shortcut_event",
          );
          const insertIdx = interceptBlock.search(/held_shortcut_keys\s*\.insert\(/);
          const repeatIdx = interceptBlock.indexOf("key_event.repeat = is_repeat;");
          const focusIdx = interceptBlock.indexOf("app.inputs.has_focused_input(window, cx)");
          const matchIdx = interceptBlock.indexOf("app.state.match_shortcut(key_event, input_focused)");
          assert.ok(
            insertIdx > 0 && repeatIdx > insertIdx && focusIdx > repeatIdx && matchIdx > focusIdx,
            `gpui intercept_keystrokes: expected insert -> repeat -> has_focused_input -> match_shortcut order (insert=${insertIdx}, repeat=${repeatIdx}, focus=${focusIdx}, match=${matchIdx})`,
          );

          const matchedStart = interceptBlock.indexOf("if let Some(msg) = matched");
          assert.ok(matchedStart > 0, "gpui intercept_keystrokes: missing matched dispatch branch");
          const beforeMatched = interceptBlock.slice(0, matchedStart);
          assert.ok(
            !beforeMatched.includes("stop_propagation") && !beforeMatched.includes("prevent_default"),
            "gpui intercept_keystrokes must not stop propagation or prevent default before a shortcut matches",
          );
          const matchedBlock = extractRustBlock(
            interceptBlock,
            "if let Some(msg) = matched",
            "gpui matched branch",
          );
          assert.ok(matchedBlock.includes("cx.stop_propagation();"));
          assert.ok(matchedBlock.includes("window.prevent_default();"));
          assert.ok(matchedBlock.includes("app.dispatch(msg, window, cx);"));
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
            const matchSlice = extractRustBlock(rs, "fn match_shortcut(", label);
            assert.ok(
              matchSlice.includes("if router.current_route::<Route>().is_some()"),
              `${label}: match_shortcut must guard active page matching on unmatched 404 routes`,
            );
            assert.ok(
              matchSlice.includes("self.match_not_found_shortcut(event, input_focused)"),
              `${label}: match_shortcut must delegate unmatched 404 routes to match_not_found_shortcut`,
            );
          }
          continue;
        }

        if (
          text ===
          "the zero-shortcut apps omit match_shortcut, ShortcutKeyEvent, and intercept_keystrokes completely"
        ) {
          const forbiddenTokens = [
            "match_shortcut",
            "ShortcutKeyEvent",
            "ShortcutKey(",
            "ShortcutFocusResolved",
            "DRAKI_DECLARED_SHORTCUTS",
            "intercept_keystrokes",
            "held_shortcut_keys",
            "_shortcut_sub",
            "keystroke_to_shortcut_event",
          ] as const;
          for (const [label, rs] of [
            ["iced", world.icedEmptyRs!],
            ["gpui", world.gpuiEmptyRs!],
          ] as const) {
            assertValidRustSyntax(rs);
            for (const token of forbiddenTokens) {
              assert.ok(
                !rs.includes(token),
                `${label}: zero-shortcut app leaked "${token}"`,
              );
            }
          }
          continue;
        }

        throw new Error(`Unhandled BDD step on line ${step.line}: ${text}`);
      }
    });
  }
});
