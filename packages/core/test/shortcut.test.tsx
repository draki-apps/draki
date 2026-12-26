/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  StaticEvalError,
  Text,
  batch,
  createContractAction,
  createContractModelProxy,
  formatCanonicalShortcut,
  navigate,
  parseShortcutString,
  runWithEvalContext,
  useRoute,
  useShortcut,
  useShortcuts,
  useTheme,
  useUiState,
  validateAndLowerNode,
  type ParsedShortcutSpec,
} from "../src/index.ts";

describe("@draki/core in-app shortcuts & route actions", () => {
  test("parses cross-platform modifiers, navigation, function, and punctuation keys", () => {
    const cmdK = parseShortcutString("CmdOrCtrl+Shift+K");
    assert.deepEqual(cmdK, {
      raw: "CmdOrCtrl+Shift+K",
      ctrl: false,
      shift: true,
      alt: false,
      meta: false,
      cmd_or_ctrl: true,
      key: "KeyK",
    });
    assert.equal(formatCanonicalShortcut(cmdK), "CmdOrCtrl+Shift+KeyK");

    const modCases: Array<[string, ParsedShortcutSpec]> = [
      [
        " mod + / ",
        {
          raw: "mod + /",
          ctrl: false,
          shift: false,
          alt: false,
          meta: false,
          cmd_or_ctrl: true,
          key: "Slash",
        },
      ],
      [
        "Option+Plus",
        {
          raw: "Option+Plus",
          ctrl: false,
          shift: false,
          alt: true,
          meta: false,
          cmd_or_ctrl: false,
          key: "Equal",
        },
      ],
      [
        "Control+Down",
        {
          raw: "Control+Down",
          ctrl: true,
          shift: false,
          alt: false,
          meta: false,
          cmd_or_ctrl: false,
          key: "ArrowDown",
        },
      ],
      [
        "Command+Right",
        {
          raw: "Command+Right",
          ctrl: false,
          shift: false,
          alt: false,
          meta: true,
          cmd_or_ctrl: false,
          key: "ArrowRight",
        },
      ],
      [
        "Super+Shift+Left",
        {
          raw: "Super+Shift+Left",
          ctrl: false,
          shift: true,
          alt: false,
          meta: true,
          cmd_or_ctrl: false,
          key: "ArrowLeft",
        },
      ],
      [
        "Alt+Up",
        {
          raw: "Alt+Up",
          ctrl: false,
          shift: false,
          alt: true,
          meta: false,
          cmd_or_ctrl: false,
          key: "ArrowUp",
        },
      ],
    ];
    for (const [input, expected] of modCases) {
      assert.deepEqual(parseShortcutString(input), expected, `mismatch for "${input}"`);
    }

    const keyCases: Array<[string, ParsedShortcutSpec["key"]]> = [
      ["Escape", "Escape"],
      ["Esc", "Escape"],
      ["Enter", "Enter"],
      ["Return", "Enter"],
      ["Space", "Space"],
      ["Delete", "Delete"],
      ["Del", "Delete"],
      ["Home", "Home"],
      ["End", "End"],
      ["PageUp", "PageUp"],
      ["PageDown", "PageDown"],
      ["F12", "F12"],
      ["Ctrl+,", "Comma"],
      ["Ctrl+.", "Period"],
      ["Ctrl+-", "Minus"],
      ["Ctrl+=", "Equal"],
      ["Ctrl+[", "BracketLeft"],
      ["Ctrl+]", "BracketRight"],
      ["Ctrl+\\", "Backslash"],
      ["Ctrl+;", "Semicolon"],
      ["Ctrl+'", "Quote"],
      ["Ctrl+`", "Backquote"],
    ];
    for (const [input, expectedKey] of keyCases) {
      const parsed = parseShortcutString(input);
      assert.equal(parsed.key, expectedKey, `key mismatch for "${input}"`);
      assert.equal(parsed.ctrl, input.startsWith("Ctrl+"), `ctrl flag mismatch for "${input}"`);
      assert.equal(parsed.shift, false);
      assert.equal(parsed.alt, false);
      assert.equal(parsed.meta, false);
      assert.equal(parsed.cmd_or_ctrl, false);
    }
  });

  test("rejects empty, malformed, duplicate, and conflicting shortcut strings with exact diagnostics", () => {
    const invalid: Array<[string, RegExp]> = [
      ["", /non-empty shortcut string/],
      ["   ", /non-empty shortcut string/],
      ["Ctrl+Shift", /non-modifier main key/],
      ["Ctrl+Control+A", /duplicate or conflicting modifier/],
      ["CmdOrCtrl+Cmd+K", /duplicate or conflicting modifier/],
      ["CmdOrCtrl+Ctrl+K", /duplicate or conflicting modifier/],
      ["Mod+Meta+K", /duplicate or conflicting modifier/],
      ["Ctrl+A+B", /multiple main keys/],
      ["Ctrl+A+Shift", /must appear before the main key/],
      ["Ctrl++A", /empty token/],
      ["+A", /empty token/],
      ["Ctrl+A+", /empty token/],
      ["Ctrl+UnknownKey", /unrecognized modifier or key/],
    ];
    for (const [bad, pattern] of invalid) {
      assert.throws(
        () => parseShortcutString(bad),
        (err) => err instanceof StaticEvalError && pattern.test(err.message),
        `must reject "${bad}" with ${pattern}`,
      );
    }
  });

  test("collects useShortcut and useShortcuts across all unit action types, options, and static when folding", () => {
    const { shortcuts, root } = runWithEvalContext({}, ({ localStates }) => {
      const [modalOpen, setModalOpen] = useUiState(false, "modalOpen");
      const [count, setCount] = useUiState(0, "count");
      const theme = useTheme();
      const route = useRoute();
      const model = createContractModelProxy<{ active: boolean }>({
        fields: { active: "bool" },
      });
      const actions = {
        save: createContractAction<[]>("Save"),
        setMode: createContractAction<[string]>("SetMode", { payload: true }),
      };

      useShortcut(["CmdOrCtrl+K", "Slash"], setModalOpen.toggle, {
        description: "Toggle palette",
      });
      useShortcut("Escape", setModalOpen(false), {
        when: modalOpen,
        allowInInput: true,
      });
      useShortcut("CmdOrCtrl+S", batch(actions.save(), setCount.inc(1)), {
        when: model.active,
        allowInInput: true,
        repeat: true,
      });
      useShortcut("CmdOrCtrl+Shift+M", actions.setMode("focus"), { when: true });
      useShortcut("F1", setCount.reset, { when: false });
      useShortcuts(
        {
          "CmdOrCtrl+Shift+D": theme.toggle,
          "Alt+1": route.push("/forms"),
          "Alt+2": navigate("/overlays", { replace: true }),
          "Alt+3": route.replace("/motion"),
          "Alt+BracketLeft": route.goBack,
          "Alt+BracketRight": route.goForward,
        },
        { when: route.is("/") },
      );

      const tree = validateAndLowerNode(
        <Column>
          <Button onClick={route.push("/forms")}>Go Forms</Button>
          <Button onClick={route.goBack}>Back</Button>
          <Text>{count}</Text>
        </Column>,
      );
      return { shortcuts: localStates.shortcuts, root: tree };
    });

    // F1 was folded away because when: false -> 2 + 1 + 1 + 1 + 6 = 11 shortcuts.
    assert.equal(shortcuts.length, 11);

    assert.equal(shortcuts[0]!.keys.key, "KeyK");
    assert.equal(shortcuts[0]!.keys.cmd_or_ctrl, true);
    assert.equal(shortcuts[0]!.description, "Toggle palette");
    assert.equal(shortcuts[0]!.when, undefined);
    assert.deepEqual(shortcuts[0]!.action, {
      kind: "local_action",
      ops: [{ op: "toggle", field: "modal_open" }],
    });

    assert.equal(shortcuts[1]!.keys.key, "Slash");
    assert.equal(shortcuts[1]!.description, "Toggle palette");
    assert.deepEqual(shortcuts[1]!.action, shortcuts[0]!.action);

    assert.equal(shortcuts[2]!.keys.key, "Escape");
    assert.equal(shortcuts[2]!.allow_in_input, true);
    assert.deepEqual(shortcuts[2]!.when, { kind: "state", path: ["modal_open"], source: "ui" });
    assert.deepEqual(shortcuts[2]!.action, {
      kind: "local_action",
      ops: [{ op: "set_bool", field: "modal_open", value: false }],
    });

    assert.deepEqual(shortcuts[3]!.action, {
      kind: "combined_action",
      actions: [
        { kind: "contract_action", variant: "Save" },
        { kind: "local_action", ops: [{ op: "inc", field: "count", by: 1 }] },
      ],
    });
    assert.deepEqual(shortcuts[3]!.when, { kind: "state", path: ["active"], source: "data" });
    assert.equal(shortcuts[3]!.allow_in_input, true);
    assert.equal(shortcuts[3]!.repeat, true);

    assert.deepEqual(shortcuts[4]!.action, {
      kind: "contract_action",
      variant: "SetMode",
      args: [{ kind: "literal_string", value: "focus" }],
    });
    assert.equal(shortcuts[4]!.when, undefined);

    assert.deepEqual(shortcuts[5]!.action, { kind: "theme_action", action: "toggle" });
    assert.deepEqual(shortcuts[5]!.when, { kind: "route_is", href: "/" });
    assert.deepEqual(shortcuts[6]!.action, { kind: "route_action", action: "push", href: "/forms" });
    assert.deepEqual(shortcuts[7]!.action, {
      kind: "route_action",
      action: "replace",
      href: "/overlays",
    });
    assert.deepEqual(shortcuts[8]!.action, {
      kind: "route_action",
      action: "replace",
      href: "/motion",
    });
    assert.deepEqual(shortcuts[9]!.action, { kind: "route_action", action: "back" });
    assert.deepEqual(shortcuts[10]!.action, { kind: "route_action", action: "forward" });

    // Route actions also work directly on <Button onClick={...}>.
    const firstBtn = root.children[0];
    assert.equal(firstBtn?.kind, "node");
    if (firstBtn?.kind === "node") {
      assert.deepEqual(firstBtn.node.props.on_press, {
        kind: "route_action",
        action: "push",
        href: "/forms",
      });
    }
    const secondBtn = root.children[1];
    assert.equal(secondBtn?.kind, "node");
    if (secondBtn?.kind === "node") {
      assert.deepEqual(secondBtn.node.props.on_press, {
        kind: "route_action",
        action: "back",
      });
    }
  });

  test("rejects invalid shortcut actions, outside-eval calls, malformed options, and relative routes", () => {
    const homeAction = navigate("/");
    assert.throws(
      () => useShortcut("Escape", homeAction),
      (err) => err instanceof StaticEvalError && /compile-time component evaluation/.test(err.message),
    );
    assert.throws(
      () => useShortcuts({ Escape: homeAction }),
      (err) => err instanceof StaticEvalError && /compile-time component evaluation/.test(err.message),
    );
    assert.throws(
      () => navigate("forms"),
      (err) => err instanceof StaticEvalError && /starting with "\/"/.test(err.message),
    );

    runWithEvalContext({}, () => {
      const [, setQuery] = useUiState("", "query");
      const route = useRoute();
      const unboundPayload = createContractAction<[string]>("SetQuery", { payload: true });

      assert.throws(
        () => route.push("forms"),
        (err) => err instanceof StaticEvalError && /starting with "\/"/.test(err.message),
      );
      assert.throws(
        () => route.replace("forms"),
        (err) => err instanceof StaticEvalError && /starting with "\/"/.test(err.message),
      );
      assert.throws(
        () => useShortcut([], setQuery.clear),
        (err) => err instanceof StaticEvalError && /at least one shortcut key/.test(err.message),
      );
      assert.throws(
        () => useShortcuts({}),
        (err) => err instanceof StaticEvalError && /at least one shortcut binding/.test(err.message),
      );
      assert.throws(
        () => useShortcut("Ctrl+K", setQuery as unknown as never),
        (err) => err instanceof StaticEvalError && /does not support "local_setter"/.test(err.message),
      );
      assert.throws(
        () => useShortcut("Ctrl+K", unboundPayload as unknown as never),
        (err) => err instanceof StaticEvalError && /payload-taking contract action/.test(err.message),
      );
      assert.throws(
        () => useShortcut("Ctrl+K", (() => {}) as unknown as never),
        (err) => err instanceof StaticEvalError && /requires a declarative action/.test(err.message),
      );
      assert.throws(
        () => useShortcut("Ctrl+K", setQuery.clear, { when: "not-a-bool" as unknown as boolean }),
        (err) => err instanceof StaticEvalError && /boolean literal or symbolic boolean/.test(err.message),
      );
      assert.throws(
        () => useShortcut("Ctrl+K", setQuery.clear, { allowInInput: "yes" as unknown as boolean }),
        (err) => err instanceof StaticEvalError && /"allowInInput" must be a static boolean/.test(err.message),
      );
      assert.throws(
        () => useShortcut("Ctrl+K", setQuery.clear, { repeat: 1 as unknown as boolean }),
        (err) => err instanceof StaticEvalError && /"repeat" must be a static boolean/.test(err.message),
      );
      assert.throws(
        () => useShortcut("Ctrl+K", setQuery.clear, { description: 42 as unknown as string }),
        (err) => err instanceof StaticEvalError && /"description" must be a static string/.test(err.message),
      );
      // Even when statically disabled (`when: false`), invalid keys must still fail fast at compile time.
      assert.throws(
        () => useShortcut("Ctrl+BadKey", setQuery.clear, { when: false }),
        (err) => err instanceof StaticEvalError && /unrecognized modifier or key/.test(err.message),
      );
    });
  });
});
