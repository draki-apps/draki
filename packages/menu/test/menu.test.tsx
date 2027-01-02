import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  Column,
  Container,
  StaticEvalError,
  Text,
  createContractAction,
  getActiveStylePlugin,
  renderIrToXml,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type IrChild,
  type IrNode,
} from "@draki/core";
import {
  ContextMenu,
  MenuBar,
  PREDEFINED_MENU_ITEMS,
  checkItem,
  defineContextMenu,
  defineMenuBar,
  menu,
  menuItem,
  predefinedItem,
  separator,
  serializeMenuConfig,
  submenu,
  validateAccelerator,
  type PredefinedMenuItemKind,
} from "../src/index.ts";

function childNode(child: IrChild | undefined): IrNode {
  assert.ok(child && child.kind === "node", "expected child to be an IrNode");
  return child.node;
}

function assertAllTagsInSet(node: IrNode, allowed: ReadonlySet<string>): void {
  assert.ok(
    allowed.has(node.tag),
    `unexpected IR tag <${node.tag}>; expected one of [${[...allowed].join(", ")}]`,
  );
  for (const child of node.children) {
    if (child.kind === "node") {
      assertAllTagsInSet(child.node, allowed);
    }
  }
}

describe("@draki/menu accelerator validation", () => {
  test("accepts valid cross-platform accelerators and platform-specific CmdOrCtrl resolution", () => {
    assert.equal(validateAccelerator("CmdOrCtrl+S"), "CmdOrCtrl+S");
    assert.equal(validateAccelerator("  Ctrl + Shift + P  "), "Ctrl + Shift + P");
    assert.equal(validateAccelerator("Alt+F4"), "Alt+F4");
    assert.equal(validateAccelerator("Meta+K"), "Meta+K");
    assert.equal(validateAccelerator("F1"), "F1");
    assert.equal(validateAccelerator("F12"), "F12");
    assert.equal(
      validateAccelerator("Command+Option+Shift+Enter"),
      "Command+Option+Shift+Enter",
    );
    assert.equal(validateAccelerator("Ctrl+Comma"), "Ctrl+Comma");
    assert.equal(validateAccelerator("Alt+ArrowUp"), "Alt+ArrowUp");

    // Platform-specific CmdOrCtrl resolution across macOS, Linux, Windows, and WASM.
    assert.equal(validateAccelerator("CmdOrCtrl+Ctrl+S", "macos"), "CmdOrCtrl+Ctrl+S");
    assert.equal(validateAccelerator("CmdOrCtrl+Cmd+S", "linux"), "CmdOrCtrl+Cmd+S");
    assert.equal(validateAccelerator("CmdOrCtrl+Cmd+S", "windows"), "CmdOrCtrl+Cmd+S");
    assert.equal(validateAccelerator("CmdOrCtrl+Cmd+S", "wasm"), "CmdOrCtrl+Cmd+S");

    for (const nonMac of ["linux", "windows", "wasm"] as const) {
      assert.throws(
        () => validateAccelerator("CmdOrCtrl+Ctrl+S", nonMac),
        (err: unknown) => err instanceof StaticEvalError && /duplicate modifier/.test(err.message),
      );
    }
    assert.throws(
      () => validateAccelerator("CmdOrCtrl+Cmd+S", "macos"),
      (err: unknown) => err instanceof StaticEvalError && /duplicate modifier/.test(err.message),
    );
  });

  test("rejects empty, malformed, duplicate-modifier, out-of-order, and unknown-key accelerators with specific diagnostics", () => {
    const invalidInputs: Array<[string, RegExp]> = [
      ["", /must not be empty/],
      ["   ", /must not be empty/],
      ["Ctrl+Shift", /non-modifier main key/],
      ["Ctrl+Control+S", /duplicate modifier/],
      ["CmdOrCtrl+Cmd+S", /duplicate modifier/],
      ["CmdOrCtrl+Ctrl+S", /duplicate modifier/],
      ["Ctrl+CmdOrCtrl+S", /duplicate modifier/],
      ["Cmd+CmdOrCtrl+S", /duplicate modifier/],
      ["Ctrl+S+Shift", /before the main key/],
      ["Ctrl+A+B", /multiple main keys/],
      ["Ctrl++S", /empty token/],
      ["+S", /empty token/],
      ["Ctrl+S+", /empty token/],
      ["Ctrl+UnknownKey", /unrecognized modifier or key/],
      ["Hyper+S", /unrecognized modifier or key/],
    ];

    for (const [bad, pattern] of invalidInputs) {
      assert.throws(
        () => validateAccelerator(bad),
        (err: unknown) => err instanceof StaticEvalError && pattern.test(err.message),
        `expected StaticEvalError matching ${pattern} for "${bad}"`,
      );
    }
  });
});

describe("@draki/menu declarative builders and serialization", () => {
  test("builds and serializes menu bars, nested submenus, predefined items, and context menus into Rust wire format", () => {
    const fileMenu = submenu({
      id: "file",
      label: "File",
      items: [
        menuItem({ id: "file.save", label: "Save", accelerator: "CmdOrCtrl+S" }),
        checkItem({
          id: "view.wrap",
          label: "Word Wrap",
          accelerator: "Alt+Z",
          checked: true,
        }),
        submenu({
          id: "file.recent",
          label: "Open Recent",
          items: [menuItem({ id: "file.recent.clear", label: "Clear History" })],
        }),
        separator(),
        predefinedItem("quit"),
      ],
    });
    assert.ok(Object.isFrozen(fileMenu));

    const bar = defineMenuBar([
      fileMenu,
      submenu({
        id: "edit",
        label: "Edit",
        items: [
          predefinedItem("undo"),
          predefinedItem("redo"),
          separator(),
          predefinedItem("cut"),
          predefinedItem("copy"),
          predefinedItem("paste"),
          predefinedItem("select_all"),
        ],
      }),
    ]);
    assert.ok(Object.isFrozen(bar));

    const ctx = defineContextMenu("editor-ctx", [
      menuItem({
        id: "ctx.format",
        label: "Format Document",
        accelerator: "Ctrl+Shift+P",
        enabled: false,
      }),
      checkItem({ id: "ctx.pin", label: "Pin Tab" }),
    ]);

    const json = serializeMenuConfig({ menuBar: bar, contextMenus: [ctx] });
    const parsed = JSON.parse(json) as {
      menu_bar: { items: Array<Record<string, unknown>> };
      context_menus: Array<{ id: string; items: Array<Record<string, unknown>> }>;
    };

    assert.equal(parsed.menu_bar.items.length, 2);
    assert.deepEqual(parsed.menu_bar.items[0], {
      kind: "submenu",
      id: "file",
      label: "File",
      enabled: true,
      items: [
        {
          kind: "action",
          id: "file.save",
          label: "Save",
          accelerator: "CmdOrCtrl+S",
          enabled: true,
        },
        {
          kind: "check",
          id: "view.wrap",
          label: "Word Wrap",
          accelerator: "Alt+Z",
          enabled: true,
          checked: true,
        },
        {
          kind: "submenu",
          id: "file.recent",
          label: "Open Recent",
          enabled: true,
          items: [
            {
              kind: "action",
              id: "file.recent.clear",
              label: "Clear History",
              accelerator: null,
              enabled: true,
            },
          ],
        },
        { kind: "separator" },
        { kind: "predefined", predefined: "quit" },
      ],
    });

    assert.equal(parsed.context_menus.length, 1);
    assert.deepEqual(parsed.context_menus[0], {
      id: "editor-ctx",
      items: [
        {
          kind: "action",
          id: "ctx.format",
          label: "Format Document",
          accelerator: "Ctrl+Shift+P",
          enabled: false,
        },
        {
          kind: "check",
          id: "ctx.pin",
          label: "Pin Tab",
          accelerator: null,
          enabled: true,
          checked: false,
        },
      ],
    });

    // Verify empty config serializes with explicit null menu_bar and empty context_menus array.
    assert.deepEqual(JSON.parse(serializeMenuConfig({})), {
      menu_bar: null,
      context_menus: [],
    });

    // Verify all 14 predefined roles independently against expected wire format.
    const expectedPredefinedRoles: readonly PredefinedMenuItemKind[] = [
      "copy",
      "cut",
      "paste",
      "select_all",
      "undo",
      "redo",
      "minimize",
      "maximize",
      "close_window",
      "quit",
      "about",
      "hide",
      "hide_others",
      "show_all",
    ];
    assert.deepEqual([...PREDEFINED_MENU_ITEMS], expectedPredefinedRoles);
    const allPredefined = expectedPredefinedRoles.map((role) => predefinedItem(role));
    assert.deepEqual(
      allPredefined,
      expectedPredefinedRoles.map((role) => ({ kind: "predefined", predefined: role })),
    );
    const predefinedWire = JSON.parse(
      serializeMenuConfig({ menuBar: defineMenuBar(allPredefined) }),
    ) as { menu_bar: { items: unknown[] } };
    assert.deepEqual(predefinedWire.menu_bar.items, allPredefined);
  });

  test("rejects empty IDs, blank labels, unknown predefined roles, invalid accelerators, and cross-menu duplicate IDs", () => {
    assert.throws(
      () => menuItem({ id: "  ", label: "Open" }),
      (err: unknown) => err instanceof StaticEvalError && /Menu item id must be a non-empty/.test(err.message),
    );
    assert.throws(
      () => menuItem({ id: "open", label: "   " }),
      (err: unknown) =>
        err instanceof StaticEvalError && /Menu item "open" label must be a non-empty/.test(err.message),
    );
    assert.throws(
      () => menuItem({ id: "open", label: "Open", accelerator: "Ctrl+BadKey" }),
      (err: unknown) =>
        err instanceof StaticEvalError && /unrecognized modifier or key "BadKey"/.test(err.message),
    );

    assert.throws(
      () => checkItem({ id: "", label: "Wrap" }),
      (err: unknown) =>
        err instanceof StaticEvalError && /Check menu item id must be a non-empty/.test(err.message),
    );
    assert.throws(
      () => checkItem({ id: "wrap", label: "" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Check menu item "wrap" label must be a non-empty/.test(err.message),
    );
    assert.throws(
      () => checkItem({ id: "wrap", label: "Wrap", accelerator: "Alt+Alt+Z" }),
      (err: unknown) => err instanceof StaticEvalError && /duplicate modifier "Alt"/.test(err.message),
    );

    assert.throws(
      () => predefinedItem("nonexistent" as PredefinedMenuItemKind),
      (err: unknown) =>
        err instanceof StaticEvalError && /Unknown predefined menu item "nonexistent"/.test(err.message),
    );

    assert.throws(
      () => submenu({ id: "", label: "File", items: [] }),
      (err: unknown) => err instanceof StaticEvalError && /Submenu id must be a non-empty/.test(err.message),
    );
    assert.throws(
      () => submenu({ id: "file", label: "  ", items: [] }),
      (err: unknown) =>
        err instanceof StaticEvalError && /Submenu "file" label must be a non-empty/.test(err.message),
    );
    assert.throws(
      () =>
        submenu({
          id: "file",
          label: "File",
          items: [menuItem({ id: "file", label: "Collides With Parent Submenu" })],
        }),
      (err: unknown) =>
        err instanceof StaticEvalError && /Duplicate menu item id "file"/.test(err.message),
    );

    assert.throws(
      () => defineContextMenu("   ", []),
      (err: unknown) =>
        err instanceof StaticEvalError && /Context menu id must be a non-empty/.test(err.message),
    );
    assert.throws(
      () =>
        defineMenuBar([
          menuItem({ id: "dup", label: "First" }),
          menuItem({ id: "dup", label: "Second" }),
        ]),
      (err: unknown) =>
        err instanceof StaticEvalError && /Duplicate menu item id "dup"/.test(err.message),
    );

    // Duplicate ID across menu bar submenu and context menu must be caught by serializeMenuConfig.
    const bar = defineMenuBar([
      submenu({
        id: "file",
        label: "File",
        items: [menuItem({ id: "shared.id", label: "Save" })],
      }),
    ]);
    const ctx = defineContextMenu("editor-ctx", [
      checkItem({ id: "shared.id", label: "Duplicate In Context" }),
    ]);
    assert.throws(
      () => serializeMenuConfig({ menuBar: bar, contextMenus: [ctx] }),
      (err: unknown) =>
        err instanceof StaticEvalError && /Duplicate menu item id "shared\.id"/.test(err.message),
    );

    // Duplicate item ID across two distinct context menus must also be caught.
    const ctxOne = defineContextMenu("ctx-one", [menuItem({ id: "cross.ctx", label: "One" })]);
    const ctxTwo = defineContextMenu("ctx-two", [menuItem({ id: "cross.ctx", label: "Two" })]);
    assert.throws(
      () => serializeMenuConfig({ contextMenus: [ctxOne, ctxTwo] }),
      (err: unknown) =>
        err instanceof StaticEvalError && /Duplicate menu item id "cross\.ctx"/.test(err.message),
    );

    // Duplicate context menu IDs must be rejected.
    const ctxA = defineContextMenu("same-ctx", [menuItem({ id: "a", label: "A" })]);
    const ctxB = defineContextMenu("same-ctx", [menuItem({ id: "b", label: "B" })]);
    assert.throws(
      () => serializeMenuConfig({ contextMenus: [ctxA, ctxB] }),
      (err: unknown) =>
        err instanceof StaticEvalError && /Duplicate context menu id "same-ctx"/.test(err.message),
    );
  });
});

describe("@draki/menu declarative effects and cross-engine TSX components", () => {
  test("lowers menu.popup, menu.setEnabled, menu.setChecked, and menu.setLabel into plugin_effect ops", () => {
    const ir = runWithEvalContext({}, () => {
      const [canSave] = useUiState(true, "canSave");
      const [wrapped] = useUiState(false, "wrapped");
      const [saveLabel] = useUiState("Save", "saveLabel");
      const [menuX] = useUiState(120, "menuX");
      const [menuY] = useUiState(240, "menuY");

      assert.throws(
        () => menu.popup("   "),
        (err: unknown) =>
          err instanceof StaticEvalError && /menu\.popup\(menuId\) must not be empty/.test(err.message),
      );
      assert.throws(
        () => menu.setEnabled("", true),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /menu\.setEnabled\(itemId, enabled\) must not be empty/.test(err.message),
      );
      assert.throws(
        () => menu.setChecked("  ", false),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /menu\.setChecked\(itemId, checked\) must not be empty/.test(err.message),
      );
      assert.throws(
        () => menu.setLabel("", "Save"),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /menu\.setLabel\(itemId, label\) itemId must not be empty/.test(err.message),
      );
      assert.throws(
        () => menu.setLabel("file.save", "   "),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /menu\.setLabel\(itemId, label\) label must not be empty/.test(err.message),
      );

      return validateAndLowerNode(
        <Column>
          <ContextMenu menuId="  editor-ctx  ">
            <Text>Right-click area</Text>
          </ContextMenu>
          <ContextMenu menuId="positioned-ctx" position={{ x: menuX, y: menuY }}>
            <Text>Positioned area</Text>
          </ContextMenu>
          <MenuBar
            config={defineMenuBar([
              menuItem({ id: "toggle-enable", label: "Enable" }),
              menuItem({ id: "toggle-check", label: "Check" }),
              menuItem({ id: "rename-save", label: "Rename" }),
            ])}
            onItemClick={(id) => {
              if (id === "toggle-enable") return menu.setEnabled("file.save", canSave);
              if (id === "toggle-check") return menu.setChecked("view.wrap", wrapped);
              return menu.setLabel("file.save", saveLabel);
            }}
          />
        </Column>,
      );
    });

    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 3);

    const ctxNode = childNode(ir.children[0]);
    assert.equal(ctxNode.tag, "MouseArea");
    assert.deepEqual(ctxNode.debug?.dataAttrs, ["menu-context"]);
    assert.deepEqual(ctxNode.props.on_right_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "menu",
          command: "popup",
          args: [{ kind: "string", value: "editor-ctx" }],
        },
      ],
    });

    const positionedCtxNode = childNode(ir.children[1]);
    assert.deepEqual(positionedCtxNode.props.on_right_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "menu",
          command: "popup",
          args: [
            { kind: "string", value: "positioned-ctx" },
            { kind: "state", field: "menu_x" },
            { kind: "state", field: "menu_y" },
          ],
        },
      ],
    });

    const barContainer = childNode(ir.children[2]);
    assert.equal(barContainer.tag, "Container");
    const barRow = childNode(barContainer.children[0]);
    assert.equal(barRow.tag, "Row");
    assert.equal(barRow.children.length, 3);

    const btnOps = (idx: number) => {
      const btn = childNode(barRow.children[idx]);
      assert.equal(btn.tag, "Button");
      const onPress = btn.props.on_press;
      assert.ok(onPress && onPress.kind === "local_action");
      return onPress.ops;
    };

    assert.deepEqual(btnOps(0), [
      {
        op: "plugin_effect",
        plugin: "menu",
        command: "set_enabled",
        args: [
          { kind: "string", value: "file.save" },
          { kind: "state", field: "can_save" },
        ],
      },
    ]);
    assert.deepEqual(btnOps(1), [
      {
        op: "plugin_effect",
        plugin: "menu",
        command: "set_checked",
        args: [
          { kind: "string", value: "view.wrap" },
          { kind: "state", field: "wrapped" },
        ],
      },
    ]);
    assert.deepEqual(btnOps(2), [
      {
        op: "plugin_effect",
        plugin: "menu",
        command: "set_label",
        args: [
          { kind: "string", value: "file.save" },
          { kind: "state", field: "save_label" },
        ],
      },
    ]);
  });

  test("ContextMenu batches optional onOpen action and rejects blank menuId", () => {
    assert.throws(
      () => validateAndLowerNode(<ContextMenu menuId="   "><Text>Bad</Text></ContextMenu>),
      (err: unknown) =>
        err instanceof StaticEvalError && /requires a non-empty menuId string/.test(err.message),
    );

    const ir = runWithEvalContext({}, () => {
      const [, setMenuOpen] = useUiState(false, "menuOpen");
      return validateAndLowerNode(
        <ContextMenu menuId="canvas-ctx" position={{ x: 10, y: 20 }} onOpen={setMenuOpen(true)}>
          <Container>
            <Text>Canvas</Text>
          </Container>
        </ContextMenu>,
      );
    });

    assert.equal(ir.tag, "MouseArea");
    assert.deepEqual(ir.props.on_right_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "menu",
          command: "popup",
          args: [
            { kind: "string", value: "canvas-ctx" },
            { kind: "number", value: 10 },
            { kind: "number", value: 20 },
          ],
        },
        {
          op: "set_bool",
          field: "menu_open",
          value: true,
        },
      ],
    });
  });

  test("MenuBar lowers all item kinds purely into cross-engine primitives with default, unchecked, styling, and contract actions", () => {
    const onMenuAction = createContractAction<[itemId: string]>("OnMenuAction");

    const config = defineMenuBar([
      submenu({
        id: "file",
        label: "File",
        items: [menuItem({ id: "file.new", label: "New" })],
      }),
      menuItem({
        id: "run",
        label: "Run",
        accelerator: "F5",
        enabled: false,
      }),
      checkItem({
        id: "wrap",
        label: "Wrap",
        checked: true,
      }),
      checkItem({
        id: "minimap",
        label: "Minimap",
        checked: false,
      }),
      separator(),
      predefinedItem("about"),
    ]);

    const withDefaults = validateAndLowerNode(<MenuBar config={config} />);
    assertAllTagsInSet(withDefaults, new Set(["Container", "Row", "Button", "Text"]));
    assert.equal(withDefaults.tag, "Container");
    const defaultRow = childNode(withDefaults.children[0]);
    assert.equal(defaultRow.tag, "Row");
    assert.equal(defaultRow.children.length, 6);

    const nodes = defaultRow.children.map((c) => childNode(c));

    // Submenu item does not emit broken menu.popup(submenuId) (ContextMenuNotFound) by default.
    assert.equal(nodes[0]!.tag, "Button");
    assert.deepEqual(nodes[0]!.props.disabled, { kind: "boolean", value: false });
    assert.equal(nodes[0]!.props.on_press, undefined);

    // Disabled action item with accelerator renders a Row of [label, accelerator] and trigger default.
    assert.equal(nodes[1]!.tag, "Button");
    assert.deepEqual(nodes[1]!.props.disabled, { kind: "boolean", value: true });
    const runRow = childNode(nodes[1]!.children[0]);
    assert.equal(runRow.tag, "Row");
    assert.deepEqual(childNode(runRow.children[0]).children[0], { kind: "text", value: "Run" });
    assert.deepEqual(childNode(runRow.children[1]).children[0], { kind: "text", value: "F5" });
    assert.deepEqual(nodes[1]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "menu",
          command: "trigger",
          args: [{ kind: "string", value: "run" }],
        },
      ],
    });

    // Checked item renders checkmark prefix and triggers dynamic toggle via plugin command.
    assert.equal(nodes[2]!.tag, "Button");
    assert.deepEqual(childNode(nodes[2]!.children[0]).children[0], {
      kind: "text",
      value: "✓ Wrap",
    });
    assert.deepEqual(nodes[2]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "menu",
          command: "trigger",
          args: [{ kind: "string", value: "wrap" }],
        },
      ],
    });

    // Unchecked item omits checkmark prefix and triggers dynamic toggle via plugin command.
    assert.equal(nodes[3]!.tag, "Button");
    assert.deepEqual(childNode(nodes[3]!.children[0]).children[0], {
      kind: "text",
      value: "Minimap",
    });
    assert.deepEqual(nodes[3]!.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "menu",
          command: "trigger",
          args: [{ kind: "string", value: "minimap" }],
        },
      ],
    });

    // Separator lowers to a thin Container divider tagged with data-menu-kind.
    assert.equal(nodes[4]!.tag, "Container");
    assert.deepEqual(nodes[4]!.debug?.dataAttrs, ["menu-kind"]);
    assert.deepEqual(nodes[4]!.props.width, { kind: "length", mode: "fixed", value: 1 });
    assert.deepEqual(nodes[4]!.props.height, { kind: "length", mode: "fixed", value: 16 });

    // Predefined item does not emit broken pluginEffect("menu", "predefined", ...) (ItemNotFound) by default.
    assert.equal(nodes[5]!.tag, "Button");
    assert.deepEqual(nodes[5]!.props.disabled, { kind: "boolean", value: false });
    assert.deepEqual(childNode(nodes[5]!.children[0]).children[0], {
      kind: "text",
      value: "About",
    });
    assert.equal(nodes[5]!.props.on_press, undefined);

    // Contract action callback wires each interactive item's exact ID and renders valid IR XML.
    const withContract = validateAndLowerNode(
      <MenuBar config={config} onItemClick={(id) => onMenuAction(id)} />,
    );
    const contractRow = childNode(withContract.children[0]);
    const interactiveIndicesAndIds: Array<[number, string]> = [
      [0, "file"],
      [1, "run"],
      [2, "wrap"],
      [3, "minimap"],
      [5, "about"],
    ];
    for (const [idx, expectedId] of interactiveIndicesAndIds) {
      const btn = childNode(contractRow.children[idx]);
      assert.deepEqual(btn.props.on_press, {
        kind: "contract_action",
        variant: "OnMenuAction",
        args: [{ kind: "literal_string", value: expectedId }],
      });
    }
    const xml = renderIrToXml(withContract);
    assert.match(xml, /<Container/);
    assert.match(xml, /<Row/);
    assert.match(xml, /<Button/);
    assert.match(xml, /OnMenuAction/);

    // Custom style overrides default bar style and empty MenuBar lowers cleanly.
    const customEmptyBar = validateAndLowerNode(
      <MenuBar
        config={defineMenuBar([])}
        style={{ padding: 12, backgroundColor: "#18181b" }}
      />,
    );
    assert.deepEqual(customEmptyBar.props.padding, {
      kind: "padding",
      top: 12,
      right: 12,
      bottom: 12,
      left: 12,
    });
    assert.equal(childNode(customEmptyBar.children[0]).children.length, 0);

    // Check item with accelerator renders both label and shortcut; non-finite popup coords rejected.
    const checkWithAccel = validateAndLowerNode(
      <MenuBar
        config={defineMenuBar([
          checkItem({ id: "wrap", label: "Word Wrap", accelerator: "Alt+Z", checked: true }),
        ])}
      />,
    );
    const checkBtn = childNode(childNode(checkWithAccel.children[0]).children[0]);
    const checkRow = childNode(checkBtn.children[0]);
    assert.equal(checkRow.tag, "Row");
    assert.deepEqual(childNode(checkRow.children[0]).children[0], { kind: "text", value: "✓ Word Wrap" });
    assert.deepEqual(childNode(checkRow.children[1]).children[0], { kind: "text", value: "Alt+Z" });

    assert.throws(
      () => menu.popup("ctx", { x: Number.NaN, y: 10 }),
      (err: unknown) => err instanceof StaticEvalError && /finite number/.test(err.message),
    );
    assert.throws(
      () => menuItem({ id: " bad", label: "Bad" }),
      (err: unknown) => err instanceof StaticEvalError && /leading\/trailing whitespace/.test(err.message),
    );
    assert.throws(
      () => menuItem({ id: "a\nb", label: "Bad" }),
      (err: unknown) => err instanceof StaticEvalError && /newlines/.test(err.message),
    );

    // Invalid hand-crafted config fails fast in <MenuBar> with exact validation error.
    assert.throws(
      () =>
        validateAndLowerNode(
          <MenuBar
            config={{
              items: [{ kind: "action", id: "", label: "Broken", enabled: true }],
            }}
          />,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError && /Menu item id must be a non-empty string/.test(err.message),
    );
  });

  test("emits valid Iced and GPUI Rust code for pages using MenuBar and ContextMenu", async () => {
    const [{ iced }, { gpui }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
    ]);
    const barConfig = defineMenuBar([
      menuItem({ id: "file.save", label: "Save", accelerator: "CmdOrCtrl+S" }),
      checkItem({ id: "view.wrap", label: "Word Wrap", checked: true }),
    ]);
    const doc = runWithEvalContext({}, (ctx) => {
      const root = validateAndLowerNode(
        <Column>
          <MenuBar config={barConfig} />
          <ContextMenu menuId="editor-context">
            <Text>Canvas</Text>
          </ContextMenu>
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
    const tree = {
      appDir: "/virtual/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          ir: doc,
        },
      ],
    };

    const icedFiles = await iced({ outDir: "out", format: false }).emitAppRouter(tree, {
      projectDir: "/virtual",
    });
    const icedRust = String(icedFiles[0]!.content);
    assert.ok(icedRust.includes("mouse_area"));
    assert.ok(icedRust.includes(`"menu"`));
    assert.ok(icedRust.includes(`"popup"`));
    assert.ok(icedRust.includes(`"trigger"`));

    const gpuiFiles = await gpui({ outDir: "out", format: false }).emitAppRouter(tree, {
      projectDir: "/virtual",
    });
    const gpuiRust = String(gpuiFiles[0]!.content);
    assert.ok(gpuiRust.includes("on_mouse_down"));
    assert.ok(gpuiRust.includes("MouseButton::Right"));
    assert.ok(gpuiRust.includes(`"menu"`));
    assert.ok(gpuiRust.includes(`"popup"`));
    assert.ok(gpuiRust.includes(`"trigger"`));
  });

  test("MenuBar omits broken default popup/predefined plugin effects while preserving onItemClick", () => {
    const barConfig = defineMenuBar([
      submenu({
        id: "edit",
        label: "Edit",
        items: [menuItem({ id: "edit.find", label: "Find" })],
      }),
      menuItem({ id: "edit.replace", label: "Replace" }),
      predefinedItem("quit"),
    ]);

    const defaultBar = validateAndLowerNode(<MenuBar config={barConfig} />);
    const defaultRow = childNode(defaultBar.children[0]);
    const subBtn = childNode(defaultRow.children[0]);
    const actBtn = childNode(defaultRow.children[1]);
    const preBtn = childNode(defaultRow.children[2]);

    assert.equal(subBtn.props.on_press, undefined);
    assert.deepEqual(actBtn.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "menu",
          command: "trigger",
          args: [{ kind: "string", value: "edit.replace" }],
        },
      ],
    });
    assert.equal(preBtn.props.on_press, undefined);

    const onMenuAction = createContractAction<[itemId: string]>("OnMenuAction");
    const customBar = validateAndLowerNode(
      <MenuBar config={barConfig} onItemClick={(id) => onMenuAction(id)} />,
    );
    const customRow = childNode(customBar.children[0]);
    assert.deepEqual(childNode(customRow.children[0]).props.on_press, {
      kind: "contract_action",
      variant: "OnMenuAction",
      args: [{ kind: "literal_string", value: "edit" }],
    });
    assert.deepEqual(childNode(customRow.children[2]).props.on_press, {
      kind: "contract_action",
      variant: "OnMenuAction",
      args: [{ kind: "literal_string", value: "quit" }],
    });
  });

  test("MenuBar merges caller dark:* classes and darkStyle over default dark bar styles (P2-10)", async () => {
    const { registerTailwindStylePlugin } = await import("../../tailwind/src/index.ts");
    const prevPlugin = getActiveStylePlugin();
    try {
      await registerTailwindStylePlugin();
      const barConfig = defineMenuBar([menuItem({ id: "file.open", label: "Open" })]);

      // 1. Default MenuBar applies DEFAULT_BAR_STYLE (#f4f4f5) and DEFAULT_BAR_DARK_STYLE (#18181b).
      const defaultBar = validateAndLowerNode(<MenuBar config={barConfig} />);
      assert.deepEqual(defaultBar.props.bg, { kind: "color", r: 244, g: 244, b: 245 });
      assert.deepEqual(defaultBar.dark?.props?.bg, { kind: "color", r: 24, g: 24, b: 27 });
      assert.deepEqual(defaultBar.dark?.props?.color, { kind: "color", r: 250, g: 250, b: 250 });
      assert.deepEqual(defaultBar.dark?.props?.border_color, { kind: "color", r: 39, g: 39, b: 42 });

      // 2. Caller class="dark:bg-slate-950" wins over default dark bg (#18181b) while keeping light & unoverridden dark defaults.
      const darkClassOnlyBar = validateAndLowerNode(
        <MenuBar config={barConfig} class="dark:bg-slate-950" />,
      );
      assert.notDeepEqual(darkClassOnlyBar.dark?.props?.bg, { kind: "color", r: 24, g: 24, b: 27 });
      assert.equal(darkClassOnlyBar.dark?.props?.bg?.kind, "color");
      if (darkClassOnlyBar.dark?.props?.bg?.kind === "color") {
        // slate-950 has blue channel > red channel, unlike neutral zinc-900 (#18181b)
        assert.ok(darkClassOnlyBar.dark.props.bg.b > darkClassOnlyBar.dark.props.bg.r);
      }
      assert.deepEqual(darkClassOnlyBar.dark?.props?.color, {
        kind: "color",
        r: 250,
        g: 250,
        b: 250,
      });
      assert.deepEqual(darkClassOnlyBar.dark?.props?.border_color, {
        kind: "color",
        r: 39,
        g: 39,
        b: 42,
      });
      assert.deepEqual(darkClassOnlyBar.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(darkClassOnlyBar.props.bg, { kind: "color", r: 244, g: 244, b: 245 });

      // 3. Alphabetically earlier Tailwind tokens (amber < zinc) also win cleanly without being clobbered.
      const amberBar = validateAndLowerNode(
        <MenuBar
          config={barConfig}
          className="bg-amber-50 dark:bg-amber-900 dark:text-amber-100 dark:border-amber-700"
          data-testid="custom-menubar"
          aria-label="Application Menu"
        />,
      );
      assert.notDeepEqual(amberBar.props.bg, { kind: "color", r: 244, g: 244, b: 245 });
      assert.notDeepEqual(amberBar.dark?.props?.bg, { kind: "color", r: 24, g: 24, b: 27 });
      assert.notDeepEqual(amberBar.dark?.props?.color, { kind: "color", r: 250, g: 250, b: 250 });
      assert.notDeepEqual(amberBar.dark?.props?.border_color, {
        kind: "color",
        r: 39,
        g: 39,
        b: 42,
      });
      if (amberBar.dark?.props?.bg?.kind === "color") {
        assert.ok(
          amberBar.dark.props.bg.r > amberBar.dark.props.bg.b,
          "amber-900 is warm red-dominant",
        );
      }
      assert.deepEqual(amberBar.attrs?.["data-testid"], {
        kind: "string",
        value: "custom-menubar",
      });
      assert.deepEqual(amberBar.attrs?.["aria-label"], {
        kind: "string",
        value: "Application Menu",
      });

      // 4. Caller darkStyle merges over unoverridden DEFAULT_BAR_DARK_STYLE properties.
      const darkStyleBar = validateAndLowerNode(
        <MenuBar config={barConfig} darkStyle={{ backgroundColor: "#0f172a" }} />,
      );
      assert.deepEqual(darkStyleBar.dark?.props?.bg, { kind: "color", r: 15, g: 23, b: 42 });
      assert.deepEqual(darkStyleBar.dark?.props?.color, {
        kind: "color",
        r: 250,
        g: 250,
        b: 250,
      });
      assert.deepEqual(darkStyleBar.dark?.props?.border_color, {
        kind: "color",
        r: 39,
        g: 39,
        b: 42,
      });

      // 5. Combined dark:* class + explicit darkStyle merges both cleanly.
      const hybridDarkBar = validateAndLowerNode(
        <MenuBar
          config={barConfig}
          class="dark:bg-slate-900"
          darkStyle={{ borderColor: "#334155" }}
        />,
      );
      assert.notDeepEqual(hybridDarkBar.dark?.props?.bg, { kind: "color", r: 24, g: 24, b: 27 });
      assert.deepEqual(hybridDarkBar.dark?.props?.border_color, {
        kind: "color",
        r: 51,
        g: 65,
        b: 85,
      });
      assert.deepEqual(hybridDarkBar.dark?.props?.color, {
        kind: "color",
        r: 250,
        g: 250,
        b: 250,
      });
    } finally {
      setActiveStylePlugin(prevPlugin);
    }
  });
});
