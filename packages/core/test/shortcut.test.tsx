/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  For,
  StaticEvalError,
  Text,
  batch,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  formatCanonicalShortcut,
  navigate,
  parseShortcutString,
  runWithEvalContext,
  useMarkdown,
  useRoute,
  useShortcut,
  useShortcuts,
  useTextEditor,
  useTheme,
  useUiState,
  validateAndLowerNode,
  type BoolInput,
  type ListExpr,
  type NumExpr,
  type ParsedShortcutSpec,
  type StrExpr,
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
        "CommandOrControl+Shift+K",
        {
          raw: "CommandOrControl+Shift+K",
          ctrl: false,
          shift: true,
          alt: false,
          meta: false,
          cmd_or_ctrl: true,
          key: "KeyK",
        },
      ],
      [
        "CmdOrControl+Shift+K",
        {
          raw: "CmdOrControl+Shift+K",
          ctrl: false,
          shift: true,
          alt: false,
          meta: false,
          cmd_or_ctrl: true,
          key: "KeyK",
        },
      ],
      [
        "CommandOrCtrl+Shift+K",
        {
          raw: "CommandOrCtrl+Shift+K",
          ctrl: false,
          shift: true,
          alt: false,
          meta: false,
          cmd_or_ctrl: true,
          key: "KeyK",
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
      ["CommandOrControl+Cmd+K", /duplicate or conflicting modifier/],
      ["CmdOrControl+Ctrl+K", /duplicate or conflicting modifier/],
      ["CommandOrCtrl+Meta+K", /duplicate or conflicting modifier/],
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
        () => useShortcut("Ctrl+K", batch(unboundPayload as unknown as never, setQuery.clear)),
        (err) =>
          err instanceof StaticEvalError &&
          /payload-taking contract action "SetQuery"/.test(err.message),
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
      // Even when statically disabled (`when: false`), invalid keys or actions must still fail fast.
      assert.throws(
        () => useShortcut("Ctrl+BadKey", setQuery.clear, { when: false }),
        (err) => err instanceof StaticEvalError && /unrecognized modifier or key/.test(err.message),
      );
      assert.throws(
        () => useShortcuts({ "Ctrl+BadKey": setQuery.clear }, { when: false }),
        (err) => err instanceof StaticEvalError && /unrecognized modifier or key/.test(err.message),
      );
      assert.throws(
        () => useShortcuts({ "Ctrl+K": unboundPayload as unknown as never }, { when: false }),
        (err) => err instanceof StaticEvalError && /payload-taking contract action/.test(err.message),
      );
    });
  });

  test("rejects non-boolean when expressions and non-boolean local widget/state bindings", () => {
    runWithEvalContext({}, ({ localStates }) => {
      const [modalOpen, setModalOpen] = useUiState(false, "modalOpen");
      const [query, setQuery] = useUiState("", "query");
      const [count] = useUiState(0, "count");
      const [items] = useUiState(["alpha", "beta"], "items");
      const editor = useTextEditor("", "editor");
      const markdown = useMarkdown("# Title", "doc");
      const comboId = localStates.allocateWidgetField({ kind: "combo_box", options: ["a", "b"] });
      const comboProxy = createStateProxy([comboId], { source: "ui" });
      const rawIntStateProxy = createStateProxy(["count"], { source: "ui" });
      const nestedBoolStateProxy = createStateProxy(["modal_open", "nested"], { source: "ui" });
      const route = useRoute();
      const theme = useTheme();
      const model = createContractModelProxy<{
        active: boolean;
        title: StrExpr;
        total: NumExpr;
        tags: ListExpr<string>;
        isReady(): BoolInput;
        label(): StrExpr;
        size(): NumExpr;
        rawFlag(): unknown;
      }>({
        fields: { active: "bool", title: "str", total: "num", tags: "list_str" },
        getters: {
          isReady: { kind: "bool" },
          label: { kind: "str" },
          size: { kind: "num" },
          rawFlag: { kind: "raw" },
        },
      });

      const invalidWhenCases: Array<[string, unknown, RegExp]> = [
        ["StrExpr ui state", query, /requires a boolean expression.*"str"/],
        ["StrExpr derived op", query.toUpper(), /requires a boolean expression.*"str"/],
        ["NumExpr ui state", count, /requires a boolean expression.*"num"/],
        ["NumExpr derived op", query.len(), /requires a boolean expression.*"num"/],
        ["ListExpr ui state", items, /requires a boolean expression.*"list"/],
        ["ListExpr derived op", items.reverse(), /requires a boolean expression.*"list"/],
        ["OptionExpr derived op", items.get(0), /requires a boolean expression.*"option"/],
        ["contract StrExpr field", model.title, /requires a boolean expression.*"str"/],
        ["contract NumExpr field", model.total, /requires a boolean expression.*"num"/],
        ["contract ListExpr field", model.tags, /requires a boolean expression.*"list"/],
        ["contract StrExpr getter", model.label(), /requires a boolean expression.*"str"/],
        ["contract NumExpr getter", model.size(), /requires a boolean expression.*"num"/],
        ["contract untyped raw getter", model.rawFlag(), /requires a boolean expression.*untyped/],
        ["text_editor local widget state", editor, /non-boolean kind "text_editor"/],
        ["markdown_items local widget state", markdown, /non-boolean kind "markdown_items"/],
        ["combo_box local widget state", comboProxy, /non-boolean kind "combo_box"/],
        ["raw proxy to non-bool local state", rawIntStateProxy, /non-boolean kind "int"/],
        [
          "nested path on bool local state",
          nestedBoolStateProxy,
          /cannot access nested path "modal_open\.nested" on boolean local state "modal_open"/,
        ],
        ["route.pathname string binding", route.pathname, /boolean literal or symbolic boolean/],
        ["theme.current string binding", theme.current, /boolean literal or symbolic boolean/],
      ];

      for (const [label, badWhen, pattern] of invalidWhenCases) {
        assert.throws(
          () => useShortcut("Ctrl+K", setQuery.clear, { when: badWhen as BoolInput }),
          (err) => err instanceof StaticEvalError && pattern.test(err.message),
          `expected StaticEvalError for ${label} matching ${pattern}`,
        );
      }

      // Valid boolean expressions (including bound op_lambda predicates) lower to exact IR.
      useShortcut("Ctrl+1", setModalOpen.toggle, { when: modalOpen });
      useShortcut("Ctrl+2", setQuery.clear, { when: query.isEmpty().not() });
      useShortcut("Ctrl+3", setQuery.clear, { when: count.gt(0) });
      useShortcut("Ctrl+4", setQuery.clear, { when: items.any((x) => x.eq("alpha")) });
      useShortcut("Ctrl+5", setQuery.clear, { when: model.active });
      useShortcut("Ctrl+6", setQuery.clear, { when: model.isReady() });
      useShortcut("Ctrl+7", setQuery.clear, { when: route.hasError });
      useShortcut("Ctrl+8", setQuery.clear, { when: theme.isDark });

      assert.equal(localStates.shortcuts.length, 8);
      assert.deepEqual(localStates.shortcuts[0]!.when, {
        kind: "state",
        path: ["modal_open"],
        source: "ui",
      });
      assert.deepEqual(localStates.shortcuts[1]!.when, {
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "not",
          args: [
            {
              kind: "op_call",
              op: "str_is_empty",
              args: [{ kind: "state", path: ["query"], source: "ui" }],
            },
          ],
        },
      });
      assert.deepEqual(localStates.shortcuts[2]!.when, {
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "num_gt",
          args: [
            { kind: "state", path: ["count"], source: "ui" },
            { kind: "literal_number", value: 0 },
          ],
        },
      });
      const anyWhen = localStates.shortcuts[3]!.when;
      assert.equal(anyWhen?.kind, "expr");
      if (anyWhen?.kind === "expr") {
        assert.equal(anyWhen.expr.kind, "op_call");
        if (anyWhen.expr.kind === "op_call") {
          assert.equal(anyWhen.expr.op, "any");
          assert.deepEqual(anyWhen.expr.args[0], { kind: "state", path: ["items"], source: "ui" });
          const lambda = anyWhen.expr.args[1];
          assert.equal(lambda?.kind, "op_lambda");
          if (lambda?.kind === "op_lambda") {
            assert.equal(lambda.params.length, 1);
            assert.deepEqual(lambda.body, {
              kind: "op_call",
              op: "str_eq",
              args: [
                { kind: "op_var", name: lambda.params[0]! },
                { kind: "literal_string", value: "alpha" },
              ],
            });
          }
        }
      }
      assert.deepEqual(localStates.shortcuts[4]!.when, {
        kind: "state",
        path: ["active"],
        source: "data",
      });
      assert.deepEqual(localStates.shortcuts[5]!.when, {
        kind: "expr",
        expr: { kind: "method_call", method: "isReady", args: [] },
      });
      assert.deepEqual(localStates.shortcuts[6]!.when, { kind: "route_has_error" });
      assert.deepEqual(localStates.shortcuts[7]!.when, { kind: "theme_is_dark" });
    });
  });

  test("rejects loop-scoped loop_item, loop_index, and removeAt(idx) inside <For> and .each() callbacks", () => {
    const actions = {
      selectItem: createContractAction<[unknown]>("SelectItem", { payload: true }),
      selectIndex: createContractAction<[unknown]>("SelectIndex", { payload: true }),
    };

    // 1. local_action remove_at with loop index_var inside <For>.
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items, setItems] = useUiState(["a", "b"], "items");
          validateAndLowerNode(
            <For each={items}>
              {(_item, idx) => {
                useShortcut("Delete", setItems.removeAt(idx));
                return <Text>{idx}</Text>;
              }}
            </For>,
          );
        }),
      (err) => err instanceof StaticEvalError && /loop-scoped index.*removeAt/.test(err.message),
    );

    // 2. combined_action (batch) wrapping remove_at with loop index_var.
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items, setItems] = useUiState(["a", "b"], "items");
          const [, setCount] = useUiState(0, "count");
          validateAndLowerNode(
            <For each={items}>
              {(_item, idx) => {
                useShortcut("Delete", batch(setCount.inc(1), setItems.removeAt(idx)));
                return <Text>{idx}</Text>;
              }}
            </For>,
          );
        }),
      (err) => err instanceof StaticEvalError && /loop-scoped index.*removeAt/.test(err.message),
    );

    // 3. contract_action arg referencing loop_item (and nested expression over loop_item).
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items] = useUiState(["a", "b"], "items");
          validateAndLowerNode(
            items.each((item) => {
              useShortcut("Enter", actions.selectItem(item.toUpper()));
              return <Text>{item}</Text>;
            }),
          );
        }),
      (err) => err instanceof StaticEvalError && /action cannot reference loop-scoped item/.test(err.message),
    );

    // 4. contract_action arg referencing loop_index (even when statically disabled via when: false).
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items] = useUiState(["a", "b"], "items");
          validateAndLowerNode(
            items.each((item, idx) => {
              useShortcut("Enter", actions.selectIndex(idx), { when: false });
              return <Text>{item}</Text>;
            }),
          );
        }),
      (err) => err instanceof StaticEvalError && /action cannot reference loop-scoped index/.test(err.message),
    );

    // 5. combined_action containing a contract_action referencing loop_item.
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items] = useUiState(["a", "b"], "items");
          const [, setCount] = useUiState(0, "count");
          validateAndLowerNode(
            items.each((item) => {
              useShortcut("Enter", batch(setCount.inc(1), actions.selectItem(item)));
              return <Text>{item}</Text>;
            }),
          );
        }),
      (err) => err instanceof StaticEvalError && /action cannot reference loop-scoped item/.test(err.message),
    );

    // 6. when referencing loop_item directly (ListExpr<boolean> inside .each()).
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const model = createContractModelProxy<{ flags: ListExpr<boolean> }>({
            fields: { flags: "list_bool" },
          });
          const [, setCount] = useUiState(0, "count");
          validateAndLowerNode(
            model.flags.each((flag) => {
              useShortcut("Space", setCount.inc(1), { when: flag });
              return <Text>flag</Text>;
            }),
          );
        }),
      (err) => err instanceof StaticEvalError && /cannot reference loop-scoped "loop_item"/.test(err.message),
    );

    // 7. when referencing loop_item inside an op_call expression.
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items] = useUiState(["a", "b"], "items");
          const [, setCount] = useUiState(0, "count");
          validateAndLowerNode(
            items.each((item) => {
              useShortcut("Space", setCount.inc(1), { when: item.eq("a") });
              return <Text>{item}</Text>;
            }),
          );
        }),
      (err) => err instanceof StaticEvalError && /when cannot reference loop-scoped item/.test(err.message),
    );

    // 8. when referencing loop_index inside an op_call expression.
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items] = useUiState(["a", "b"], "items");
          const [, setCount] = useUiState(0, "count");
          validateAndLowerNode(
            items.each((item, idx) => {
              useShortcut("Space", setCount.inc(1), { when: idx.gt(0) });
              return <Text>{item}</Text>;
            }),
          );
        }),
      (err) => err instanceof StaticEvalError && /when cannot reference loop-scoped index/.test(err.message),
    );

    // 9. when referencing loop_item captured inside a nested op_lambda predicate.
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items] = useUiState(["a", "b"], "items");
          const [, setCount] = useUiState(0, "count");
          validateAndLowerNode(
            items.each((item) => {
              useShortcut("Space", setCount.inc(1), {
                when: items.any((other) => other.eq(item)),
              });
              return <Text>{item}</Text>;
            }),
          );
        }),
      (err) => err instanceof StaticEvalError && /when cannot reference loop-scoped item/.test(err.message),
    );

    // 10. when referencing loop_item passed as an argument to a contract getter method_call.
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items] = useUiState(["a", "b"], "items");
          const [, setCount] = useUiState(0, "count");
          const model = createContractModelProxy<{
            isSelected(item: StrExpr): BoolInput;
          }>({
            getters: { isSelected: { kind: "bool" } },
          });
          validateAndLowerNode(
            items.each((item) => {
              useShortcut("Space", setCount.inc(1), {
                when: model.isSelected(item),
              });
              return <Text>{item}</Text>;
            }),
          );
        }),
      (err) => err instanceof StaticEvalError && /when cannot reference loop-scoped item/.test(err.message),
    );

    // Positive control: static removeAt(0) with index_literal (no loop index_var) is allowed.
    const { shortcuts } = runWithEvalContext({}, ({ localStates }) => {
      const [, setItems] = useUiState(["a", "b"], "items");
      useShortcut("Ctrl+Backspace", setItems.removeAt(0));
      return { shortcuts: localStates.shortcuts };
    });
    assert.equal(shortcuts.length, 1);
    assert.deepEqual(shortcuts[0]!.action, {
      kind: "local_action",
      ops: [{ op: "remove_at", field: "items", index_literal: 0 }],
    });
  });
});
