/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  StaticEvalError,
  getActiveStylePlugin,
  setActiveStylePlugin,
  validateAndLowerNode,
  type IrChild,
  type IrNode,
} from "@draki/core";
import {
  MAX_SUBMENU_DEPTH,
  MenuBar,
  checkItem,
  defineMenuBar,
  findMenuItemById,
  formatAccelerator,
  getNavigableMenuItems,
  isMenuItemEffectivelyEnabled,
  menuItem,
  navigateMenuItems,
  parseAccelerator,
  predefinedItem,
  separator,
  stepMenuTreeKey,
  submenu,
  type MenuItemSpec,
} from "../src/index.ts";

function childNode(child: IrChild | undefined): IrNode {
  assert.ok(child && child.kind === "node", "expected child to be an IrNode");
  return child.node;
}

describe("@draki/menu cross-OS shortcut formatting, token preservation, and nested keyboard nav", () => {
  test("formats shortcut labels idiomatically across macOS, Windows, Linux, WASM, and neutral platforms", () => {
    assert.equal(formatAccelerator("CmdOrCtrl+S", "macos"), "⌘S");
    assert.equal(formatAccelerator("CmdOrCtrl+S", "windows"), "Ctrl+S");
    assert.equal(formatAccelerator("CmdOrCtrl+S", "linux"), "Ctrl+S");
    assert.equal(formatAccelerator("CmdOrCtrl+S", "wasm"), "Ctrl+S");
    assert.equal(formatAccelerator("CmdOrCtrl+S"), "CmdOrCtrl+S");

    assert.equal(formatAccelerator("Meta+K", "macos"), "⌘K");
    assert.equal(formatAccelerator("Meta+K", "windows"), "Win+K");
    assert.equal(formatAccelerator("Meta+K", "linux"), "Super+K");
    assert.equal(formatAccelerator("Meta+K", "wasm"), "Meta+K");

    // Apple HIG modifier order (⌃⌥⇧⌘) + glyph keys vs Windows/Linux '+' labels
    assert.equal(
      formatAccelerator("  shift + option + control + command + enter  ", "macos"),
      "⌃⌥⇧⌘↩",
    );
    assert.equal(
      formatAccelerator("  shift + alt + ctrl + meta + return  ", "windows"),
      "Win+Ctrl+Alt+Shift+Enter",
    );
    assert.equal(
      formatAccelerator("  shift + alt + ctrl + super + escape  ", "linux"),
      "Super+Ctrl+Alt+Shift+Esc",
    );
    assert.equal(formatAccelerator("Alt+ArrowUp", "macos"), "⌥↑");
    assert.equal(formatAccelerator("Alt+ArrowUp", "windows"), "Alt+Up");
    assert.equal(formatAccelerator("CmdOrCtrl+Backspace", "macos"), "⌘⌫");
    assert.equal(formatAccelerator("CmdOrCtrl+Delete", "macos"), "⌘⌦");
    assert.equal(formatAccelerator("Ctrl+Tab", "macos"), "⌃⇥");
    assert.equal(formatAccelerator("Ctrl+PageUp", "macos"), "⌃⇞");
    assert.equal(formatAccelerator("Ctrl+PageDown", "macos"), "⌃⇟");
    assert.equal(formatAccelerator("  ctrl + shift + keyp  "), "Ctrl+Shift+P");
    assert.equal(formatAccelerator("Alt+Digit0", "linux"), "Alt+0");
    assert.equal(formatAccelerator("Ctrl+Comma", "macos"), "⌃,");

    const parsed = parseAccelerator("CmdOrCtrl+Shift+KeyS", "macos");
    assert.deepEqual(parsed, { modifiers: ["shift", "meta"], key: "S" });
    assert.ok(Object.isFrozen(parsed));
    assert.ok(Object.isFrozen(parsed.modifiers));

    assert.throws(
      // @ts-expect-error intentional invalid platform check
      () => formatAccelerator("Ctrl+S", "freebsd"),
      (err: unknown) => err instanceof StaticEvalError && /Unsupported accelerator platform/.test(err.message),
    );

    // MenuBar formats checkItem & menuItem shortcuts per target platform
    const cfg = defineMenuBar([
      menuItem({ id: "save", label: "Save", accelerator: "CmdOrCtrl+S" }),
      checkItem({ id: "palette", label: "Palette", accelerator: "Meta+Shift+KeyP", checked: true }),
    ]);
    const winBar = validateAndLowerNode(<MenuBar config={cfg} platform="windows" />);
    const winRow = childNode(winBar.children[0]);
    assert.deepEqual(
      childNode(childNode(childNode(winRow.children[0]).children[0]).children[1]).children[0],
      { kind: "text", value: "Ctrl+S" },
    );
    assert.deepEqual(
      childNode(childNode(childNode(winRow.children[1]).children[0]).children[1]).children[0],
      { kind: "text", value: "Win+Shift+P" },
    );

    const linuxBar = validateAndLowerNode(<MenuBar config={cfg} platform="linux" />);
    const linuxRow = childNode(linuxBar.children[0]);
    assert.deepEqual(
      childNode(childNode(childNode(linuxRow.children[1]).children[0]).children[1]).children[0],
      { kind: "text", value: "Super+Shift+P" },
    );
  });

  test("MenuBar preserves unoverridden light/dark bar and item style tokens under partial overrides", async () => {
    const { registerTailwindStylePlugin } = await import("../../tailwind/src/index.ts");
    const prevPlugin = getActiveStylePlugin();
    try {
      await registerTailwindStylePlugin();
      const barConfig = defineMenuBar([
        menuItem({ id: "file.save", label: "Save", accelerator: "CmdOrCtrl+S" }),
      ]);

      // Partial light style={{ padding: 10 }} preserves width, bg, color, borderBottomWidth, borderColor.
      const partialLightBar = validateAndLowerNode(
        <MenuBar config={barConfig} style={{ padding: 10 }} />,
      );
      assert.deepEqual(partialLightBar.props.width, { kind: "length", mode: "fill" });
      assert.deepEqual(partialLightBar.props.padding, {
        kind: "padding",
        top: 10,
        right: 10,
        bottom: 10,
        left: 10,
      });
      assert.deepEqual(partialLightBar.props.bg, { kind: "color", r: 244, g: 244, b: 245 });
      assert.deepEqual(partialLightBar.props.color, { kind: "color", r: 24, g: 24, b: 27 });

      // Shorthand CSS overrides (style.backgroundColor + borderWidth / darkStyle.backgroundColor + borderColor) suppress colliding defaults cleanly.
      const aliasBar = validateAndLowerNode(
        <MenuBar
          config={barConfig}
          style={{ backgroundColor: "#fef3c7", borderWidth: 2, borderColor: "#f59e0b" }}
          darkStyle={{ backgroundColor: "#0f172a", borderColor: "#334155" }}
        />,
      );
      assert.deepEqual(aliasBar.props.bg, { kind: "color", r: 254, g: 243, b: 199 });
      assert.deepEqual(aliasBar.props.border_width, { kind: "number", value: 2 });
      assert.deepEqual(aliasBar.props.border_color, { kind: "color", r: 245, g: 158, b: 11 });
      assert.deepEqual(aliasBar.dark?.props?.bg, { kind: "color", r: 15, g: 23, b: 42 });
      assert.deepEqual(aliasBar.dark?.props?.border_color, {
        kind: "color",
        r: 51,
        g: 65,
        b: 85,
      });
      assert.deepEqual(aliasBar.dark?.props?.color, {
        kind: "color",
        r: 250,
        g: 250,
        b: 250,
      });

      // itemClass with dark-only utilities preserves DEFAULT_ITEM_STYLE padding & borderRadius, and forwards itemDarkStyle.
      const styledItemsBar = validateAndLowerNode(
        <MenuBar
          config={barConfig}
          platform="macos"
          itemClass="dark:text-zinc-100"
          itemStyle={{ color: "#2563eb" }}
          itemDarkStyle={{ backgroundColor: "#27272a" }}
        />,
      );
      const saveBtn = childNode(childNode(styledItemsBar.children[0]).children[0]);
      assert.equal(saveBtn.tag, "Button");
      assert.deepEqual(saveBtn.props.padding, {
        kind: "padding",
        top: 4,
        right: 8,
        bottom: 4,
        left: 8,
      });
      assert.deepEqual(saveBtn.props.radius, { kind: "number", value: 4 });
      assert.deepEqual(saveBtn.props.color, { kind: "color", r: 37, g: 99, b: 235 });
      assert.deepEqual(saveBtn.dark?.props?.bg, { kind: "color", r: 39, g: 39, b: 42 });
      const btnRow = childNode(saveBtn.children[0]);
      assert.deepEqual(childNode(btnRow.children[1]).children[0], { kind: "text", value: "⌘S" });
    } finally {
      setActiveStylePlugin(prevPlugin);
    }
  });

  test("validates boolean flags and guards against cyclic or overly deep nested submenus", () => {
    assert.throws(
      // @ts-expect-error intentional runtime boolean guard test
      () => menuItem({ id: "bad.bool", label: "Bad", enabled: "false" }),
      (err: unknown) => err instanceof StaticEvalError && /enabled must be a boolean/.test(err.message),
    );
    assert.throws(
      // @ts-expect-error intentional runtime boolean guard test
      () => checkItem({ id: "bad.chk", label: "Bad", checked: 1 }),
      (err: unknown) => err instanceof StaticEvalError && /checked must be a boolean/.test(err.message),
    );

    // Exceeding MAX_SUBMENU_DEPTH fails fast with StaticEvalError.
    let deepItems: MenuItemSpec[] = [menuItem({ id: "leaf", label: "Leaf" })];
    assert.throws(
      () => {
        for (let d = MAX_SUBMENU_DEPTH; d >= 0; d -= 1) {
          deepItems = [submenu({ id: `sub.${d}`, label: `Sub ${d}`, items: deepItems })];
        }
      },
      (err: unknown) => err instanceof StaticEvalError && /maximum supported depth/.test(err.message),
    );

    // Hand-crafted cyclic submenu descriptor is caught cleanly.
    const cyclicItems: MenuItemSpec[] = [];
    const cyclicSub: MenuItemSpec = {
      kind: "submenu",
      id: "cycle",
      label: "Cycle",
      enabled: true,
      items: cyclicItems,
    };
    cyclicItems.push(cyclicSub);
    assert.throws(
      () => validateAndLowerNode(<MenuBar config={{ items: [cyclicSub] }} />),
      (err: unknown) => err instanceof StaticEvalError && /Cyclic submenu/.test(err.message),
    );
  });

  test("skips separators and disabled items across nested submenus during keyboard navigation", () => {
    const items: readonly MenuItemSpec[] = [
      separator(),
      menuItem({ id: "disabled.lead", label: "Disabled Lead", enabled: false }),
      submenu({
        id: "file",
        label: "File",
        items: [
          separator(),
          menuItem({ id: "file.open", label: "Open", enabled: false }),
          menuItem({ id: "file.save", label: "Save" }),
          separator(),
          submenu({
            id: "file.recent",
            label: "Open Recent",
            items: [
              menuItem({ id: "file.recent.dead", label: "Missing", enabled: false }),
              menuItem({ id: "file.recent.doc1", label: "README.md" }),
              checkItem({ id: "file.recent.pin", label: "Pin Recent", checked: true }),
            ],
          }),
          submenu({
            id: "file.locked_sub",
            label: "Locked Submenu",
            enabled: false,
            items: [menuItem({ id: "file.locked_sub.child", label: "Hidden Action" })],
          }),
          submenu({
            id: "file.empty_sub",
            label: "Empty Submenu",
            items: [separator(), menuItem({ id: "file.empty_sub.off", label: "Off", enabled: false })],
          }),
        ],
      }),
      submenu({
        id: "disabled.menu",
        label: "Disabled Menu",
        enabled: false,
        items: [menuItem({ id: "disabled.menu.item", label: "Unreachable" })],
      }),
      submenu({
        id: "help",
        label: "Help",
        items: [predefinedItem("about")],
      }),
      separator(),
    ];

    assert.deepEqual(
      getNavigableMenuItems(items).map((i) => (i.kind === "predefined" ? i.predefined : i.id)),
      ["file", "help"],
    );
    assert.equal(findMenuItemById(items, "file.recent.doc1")?.kind, "action");
    assert.equal(isMenuItemEffectivelyEnabled(items, "file.recent.doc1"), true);
    // Leaf has enabled: true, but ancestor submenu `file.locked_sub` has enabled: false!
    assert.equal(isMenuItemEffectivelyEnabled(items, "file.locked_sub.child"), false);

    // Empty or all-disabled lists return null without throwing.
    assert.equal(navigateMenuItems([], null, "next"), null);
    assert.equal(
      navigateMenuItems(
        [separator(), menuItem({ id: "off", label: "Off", enabled: false })],
        null,
        "first",
      ),
      null,
    );

    // Dynamic disable while focused on `disabled.menu`: advances forward to `help` instead of resetting to `file`.
    assert.equal(navigateMenuItems(items, "disabled.menu", "next"), "help");
    assert.equal(navigateMenuItems(items, "disabled.menu", "previous"), "file");
    assert.equal(navigateMenuItems(items, "help", "next", { loop: false }), "help");

    // Menubar keyboard walkthrough across 3 nested levels:
    let step = stepMenuTreeKey(items, [], "ArrowRight", { orientation: "menubar" });
    assert.deepEqual(step.path, ["file"]);

    // ArrowRight skips `disabled.menu` and trailing separator -> lands on `help`, then wraps back to `file`.
    step = stepMenuTreeKey(items, step.path, "ArrowRight", { orientation: "menubar" });
    assert.deepEqual(step.path, ["help"]);
    step = stepMenuTreeKey(items, step.path, "ArrowRight", { orientation: "menubar" });
    assert.deepEqual(step.path, ["file"]);

    // ArrowDown opens `file` submenu, skipping leading separator & disabled `file.open` -> `file.save`.
    step = stepMenuTreeKey(items, step.path, "ArrowDown", { orientation: "menubar" });
    assert.deepEqual(step.path, ["file", "file.save"]);

    // ArrowDown inside `file` skips separator -> `file.recent`.
    step = stepMenuTreeKey(items, step.path, "ArrowDown", { orientation: "menubar" });
    assert.deepEqual(step.path, ["file", "file.recent"]);

    // ArrowRight opens nested `file.recent` submenu, skipping disabled child -> `file.recent.doc1`.
    step = stepMenuTreeKey(items, step.path, "ArrowRight", { orientation: "menubar" });
    assert.deepEqual(step.path, ["file", "file.recent", "file.recent.doc1"]);

    // ArrowDown inside depth-2 submenu moves to `file.recent.pin`; ArrowLeft pops back to `file.recent`.
    step = stepMenuTreeKey(items, step.path, "ArrowDown", { orientation: "menubar" });
    assert.deepEqual(step.path, ["file", "file.recent", "file.recent.pin"]);
    step = stepMenuTreeKey(items, step.path, "ArrowLeft", { orientation: "menubar" });
    assert.deepEqual(step.path, ["file", "file.recent"]);

    // ArrowDown skips disabled `file.locked_sub` -> lands on `file.empty_sub`; pressing Enter on empty submenu stays put.
    step = stepMenuTreeKey(items, step.path, "ArrowDown", { orientation: "menubar" });
    assert.deepEqual(step.path, ["file", "file.empty_sub"]);
    const stayOnEmpty = stepMenuTreeKey(items, step.path, "Enter", { orientation: "menubar" });
    assert.deepEqual(stayOnEmpty.path, ["file", "file.empty_sub"]);
    assert.equal(stayOnEmpty.triggeredId, null);

    // Escape pops one submenu level (`["file"]`), second Escape closes the menu completely.
    const popOnce = stepMenuTreeKey(items, step.path, "Escape", { orientation: "menubar" });
    assert.deepEqual(popOnce, { path: ["file"], triggeredId: null, closed: false });
    const closeAll = stepMenuTreeKey(items, popOnce.path, "Escape", { orientation: "menubar" });
    assert.deepEqual(closeAll, { path: [], triggeredId: null, closed: true });

    // Activating an enabled leaf via Enter returns triggeredId and closes menu.
    const activated = stepMenuTreeKey(
      items,
      ["file", "file.recent", "file.recent.doc1"],
      "Enter",
      { orientation: "vertical" },
    );
    assert.deepEqual(activated, {
      path: [],
      triggeredId: "file.recent.doc1",
      closed: true,
    });
  });
});
