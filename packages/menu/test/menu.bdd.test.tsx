/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  Column,
  StaticEvalError,
  Text,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  type IrChild,
  type IrNode,
} from "@draki/core";
import {
  ContextMenu,
  MenuBar,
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
  type ContextMenuConfig,
  type MenuBarConfig,
} from "../src/index.ts";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const FEATURE_PATH = resolve(__dirname, "../../../tests/bdd/features/09_menu_plugin.feature");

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

interface MenuBddWorld {
  menuBar?: MenuBarConfig;
  contextMenu?: ContextMenuConfig;
  serializedJson?: string;
  accelerators?: string[];
  validatedByPlatform?: Record<string, Record<string, string>>;
  pageIr?: IrNode;
  pageFactory?: () => IrNode;
}

function executeStep(world: MenuBddWorld, step: BddStep): void {
  switch (step.text) {
    case 'a menu bar containing a "File" submenu with "Save" ("CmdOrCtrl+S"), a "Word Wrap" check item, a separator, and a predefined "Quit" item': {
      world.menuBar = defineMenuBar([
        submenu({
          id: "file",
          label: "File",
          items: [
            menuItem({ id: "file.save", label: "Save", accelerator: "CmdOrCtrl+S" }),
            checkItem({ id: "view.wrap", label: "Word Wrap", checked: false }),
            submenu({
              id: "file.recent",
              label: "Open Recent",
              items: [menuItem({ id: "file.recent.clear", label: "Clear Recent" })],
            }),
            separator(),
            predefinedItem("quit"),
          ],
        }),
      ]);
      return;
    }

    case 'a context menu "editor-context" with a "Format Document" action ("Ctrl+Shift+P")': {
      world.contextMenu = defineContextMenu("editor-context", [
        menuItem({
          id: "ctx.format",
          label: "Format Document",
          accelerator: "Ctrl+Shift+P",
        }),
      ]);
      return;
    }

    case "the menu configuration is validated and serialized": {
      assert.ok(world.menuBar, "menuBar must be configured");
      assert.ok(world.contextMenu, "contextMenu must be configured");
      world.serializedJson = serializeMenuConfig({
        menuBar: world.menuBar,
        contextMenus: [world.contextMenu],
      });
      return;
    }

    case "validation succeeds and produces wire-compatible JSON for draki-plugin-menu": {
      assert.ok(world.serializedJson, "serializedJson must be produced");
      const parsed = JSON.parse(world.serializedJson) as {
        menu_bar: { items: Array<Record<string, unknown>> };
        context_menus: Array<{ id: string; items: Array<Record<string, unknown>> }>;
      };
      assert.equal(parsed.menu_bar.items.length, 1);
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
            accelerator: null,
            enabled: true,
            checked: false,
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
                label: "Clear Recent",
                accelerator: null,
                enabled: true,
              },
            ],
          },
          { kind: "separator" },
          { kind: "predefined", predefined: "quit" },
        ],
      });
      assert.deepEqual(parsed.context_menus, [
        {
          id: "editor-context",
          items: [
            {
              kind: "action",
              id: "ctx.format",
              label: "Format Document",
              accelerator: "Ctrl+Shift+P",
              enabled: true,
            },
          ],
        },
      ]);
      return;
    }

    case "duplicate item IDs across the menu bar, nested submenus, or context menus are rejected": {
      assert.throws(
        () =>
          defineMenuBar([
            menuItem({ id: "dup.bar", label: "First" }),
            menuItem({ id: "dup.bar", label: "Second" }),
          ]),
        (err: unknown) =>
          err instanceof StaticEvalError && /Duplicate menu item id "dup\.bar"/.test(err.message),
      );
      assert.throws(
        () =>
          submenu({
            id: "file",
            label: "File",
            items: [
              submenu({
                id: "file.sub",
                label: "Nested",
                items: [menuItem({ id: "file", label: "Collides With Parent" })],
              }),
            ],
          }),
        (err: unknown) =>
          err instanceof StaticEvalError && /Duplicate menu item id "file"/.test(err.message),
      );
      const bar = defineMenuBar([
        submenu({
          id: "file",
          label: "File",
          items: [menuItem({ id: "shared.id", label: "Save" })],
        }),
      ]);
      const ctx = defineContextMenu("editor-context", [
        checkItem({ id: "shared.id", label: "Duplicate In Context" }),
      ]);
      assert.throws(
        () => serializeMenuConfig({ menuBar: bar, contextMenus: [ctx] }),
        (err: unknown) =>
          err instanceof StaticEvalError && /Duplicate menu item id "shared\.id"/.test(err.message),
      );
      return;
    }

    case "empty IDs or blank labels are rejected with typed validation errors": {
      assert.throws(
        () => menuItem({ id: "   ", label: "Save" }),
        (err: unknown) =>
          err instanceof StaticEvalError && /Menu item id must be a non-empty/.test(err.message),
      );
      assert.throws(
        () => menuItem({ id: "save", label: "   " }),
        (err: unknown) =>
          err instanceof StaticEvalError && /label must be a non-empty/.test(err.message),
      );
      assert.throws(
        () => checkItem({ id: "", label: "Wrap" }),
        (err: unknown) =>
          err instanceof StaticEvalError && /Check menu item id must be a non-empty/.test(err.message),
      );
      assert.throws(
        () => submenu({ id: "sub", label: "   ", items: [] }),
        (err: unknown) =>
          err instanceof StaticEvalError && /Submenu "sub" label must be a non-empty/.test(err.message),
      );
      assert.throws(
        () => defineContextMenu("   ", []),
        (err: unknown) =>
          err instanceof StaticEvalError && /Context menu id must be a non-empty/.test(err.message),
      );
      return;
    }

    case 'menu accelerator definitions "CmdOrCtrl+S", "Ctrl+Shift+P", "Alt+F4", "Meta+K", and "F12"': {
      world.accelerators = ["CmdOrCtrl+S", "Ctrl+Shift+P", "Alt+F4", "Meta+K", "F12"];
      return;
    }

    case "accelerators are parsed for macOS, Linux, and Windows targets": {
      assert.ok(world.accelerators);
      const result: Record<string, Record<string, string>> = {};
      for (const platform of ["macos", "linux", "windows"] as const) {
        result[platform] = {};
        for (const acc of world.accelerators) {
          result[platform][acc] = validateAccelerator(acc, platform);
        }
      }
      world.validatedByPlatform = result;
      return;
    }

    case '"CmdOrCtrl+S" resolves to "Meta+S" on macOS and "Ctrl+S" on Linux and Windows': {
      assert.ok(world.validatedByPlatform);
      for (const platform of ["macos", "linux", "windows"] as const) {
        assert.equal(world.validatedByPlatform[platform]?.["CmdOrCtrl+S"], "CmdOrCtrl+S");
        assert.equal(world.validatedByPlatform[platform]?.["Ctrl+Shift+P"], "Ctrl+Shift+P");
        assert.equal(world.validatedByPlatform[platform]?.["Alt+F4"], "Alt+F4");
        assert.equal(world.validatedByPlatform[platform]?.["Meta+K"], "Meta+K");
        assert.equal(world.validatedByPlatform[platform]?.["F12"], "F12");
      }
      // On macOS, CmdOrCtrl maps to Meta/Cmd so CmdOrCtrl+Meta+S is duplicate while CmdOrCtrl+Ctrl+S is valid.
      assert.equal(validateAccelerator("CmdOrCtrl+Ctrl+S", "macos"), "CmdOrCtrl+Ctrl+S");
      assert.throws(
        () => validateAccelerator("CmdOrCtrl+Meta+S", "macos"),
        (err: unknown) => err instanceof StaticEvalError && /duplicate modifier/.test(err.message),
      );
      // On Linux and Windows, CmdOrCtrl maps to Ctrl so CmdOrCtrl+Ctrl+S is duplicate while CmdOrCtrl+Meta+S is valid.
      for (const nonMac of ["linux", "windows"] as const) {
        assert.equal(validateAccelerator("CmdOrCtrl+Meta+S", nonMac), "CmdOrCtrl+Meta+S");
        assert.throws(
          () => validateAccelerator("CmdOrCtrl+Ctrl+S", nonMac),
          (err: unknown) => err instanceof StaticEvalError && /duplicate modifier/.test(err.message),
        );
      }
      return;
    }

    case "malformed inputs with duplicate modifiers, modifier-after-key, empty tokens, or unknown keys are rejected": {
      const invalidCases: Array<[string, RegExp]> = [
        ["Ctrl+Control+S", /duplicate modifier/],
        ["CmdOrCtrl+Cmd+S", /duplicate modifier/],
        ["Ctrl+S+Shift", /before the main key/],
        ["Ctrl++S", /empty token/],
        ["+S", /empty token/],
        ["Ctrl+S+", /empty token/],
        ["", /must not be empty/],
        ["Ctrl+UnknownKey", /unrecognized modifier or key/],
      ];
      for (const [bad, pattern] of invalidCases) {
        assert.throws(
          () => validateAccelerator(bad),
          (err: unknown) => err instanceof StaticEvalError && pattern.test(err.message),
          `expected StaticEvalError matching ${pattern} for "${bad}"`,
        );
      }
      return;
    }

    case 'a TSX page using <MenuBar config={...} onItemClick={...} /> and <ContextMenu menuId="editor-context">': {
      const barConfig = defineMenuBar([
        submenu({
          id: "file",
          label: "File",
          items: [menuItem({ id: "file.save", label: "Save", accelerator: "CmdOrCtrl+S" })],
        }),
        menuItem({ id: "action.run", label: "Run", accelerator: "F5" }),
        checkItem({ id: "view.wrap", label: "Word Wrap", checked: true }),
        separator(),
        predefinedItem("about"),
      ]);
      world.pageFactory = () =>
        runWithEvalContext({}, () => {
          const [wrapped] = useUiState(true, "wrapped");
          return validateAndLowerNode(
            <Column>
              <MenuBar
                config={barConfig}
                onItemClick={(id) =>
                  id === "view.wrap"
                    ? menu.setChecked("view.wrap", wrapped)
                    : menu.setEnabled(id, true)
                }
              />
              <ContextMenu menuId="editor-context">
                <Text>Editor Surface</Text>
              </ContextMenu>
            </Column>,
          );
        });
      return;
    }

    case "the page is evaluated and lowered via @draki/core": {
      assert.ok(world.pageFactory, "pageFactory must be initialized");
      world.pageIr = world.pageFactory();
      return;
    }

    case '<ContextMenu> lowers to a <MouseArea> carrying the "menu-context" debug attribute and on_right_press bound to plugin_effect("menu", "popup", ["editor-context"])': {
      assert.ok(world.pageIr);
      const ctxNode = childNode(world.pageIr.children[1]);
      assert.equal(ctxNode.tag, "MouseArea");
      assert.deepEqual(ctxNode.debug?.dataAttrs, ["menu-context"]);
      assert.deepEqual(ctxNode.props.on_right_press, {
        kind: "local_action",
        ops: [
          {
            op: "plugin_effect",
            plugin: "menu",
            command: "popup",
            args: [{ kind: "string", value: "editor-context" }],
          },
        ],
      });
      return;
    }

    case "<MenuBar> lowers purely into standard <Container>, <Row>, <Button>, and <Text> IR nodes compatible with Iced, GPUI, and TUI": {
      assert.ok(world.pageIr);
      const menuBarNode = childNode(world.pageIr.children[0]);
      assert.equal(menuBarNode.tag, "Container");
      assertAllTagsInSet(menuBarNode, new Set(["Container", "Row", "Button", "Text"]));
      const barRow = childNode(menuBarNode.children[0]);
      assert.equal(barRow.tag, "Row");
      assert.equal(barRow.children.length, 5);
      return;
    }

    default:
      throw new Error(`Unmatched TypeScript BDD step on line ${step.line}: ${step.text}`);
  }
}

defineFeatureSuite<MenuBddWorld>(FEATURE_PATH, () => ({}), executeStep, undefined, { tag: "ts" });
