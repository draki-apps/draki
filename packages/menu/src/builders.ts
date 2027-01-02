import { StaticEvalError } from "@draki/core";
import { validateAccelerator } from "./accelerator.ts";

export type PredefinedMenuItemKind =
  | "copy"
  | "cut"
  | "paste"
  | "select_all"
  | "undo"
  | "redo"
  | "minimize"
  | "maximize"
  | "close_window"
  | "quit"
  | "about"
  | "hide"
  | "hide_others"
  | "show_all";

export const PREDEFINED_MENU_ITEMS: ReadonlySet<PredefinedMenuItemKind> = new Set([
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
]);

export const MAX_SUBMENU_DEPTH = 16;

export interface MenuActionItem {
  readonly kind: "action";
  readonly id: string;
  readonly label: string;
  readonly accelerator?: string;
  readonly enabled: boolean;
}

export interface MenuCheckItem {
  readonly kind: "check";
  readonly id: string;
  readonly label: string;
  readonly accelerator?: string;
  readonly enabled: boolean;
  readonly checked: boolean;
}

export interface MenuPredefinedItem {
  readonly kind: "predefined";
  readonly predefined: PredefinedMenuItemKind;
}

export interface MenuSeparatorItem {
  readonly kind: "separator";
}

export interface MenuSubmenuItem {
  readonly kind: "submenu";
  readonly id: string;
  readonly label: string;
  readonly enabled: boolean;
  readonly items: readonly MenuItemSpec[];
}

export type MenuItemSpec =
  | MenuActionItem
  | MenuCheckItem
  | MenuPredefinedItem
  | MenuSeparatorItem
  | MenuSubmenuItem;

export interface MenuBarConfig {
  readonly items: readonly MenuItemSpec[];
}

export interface ContextMenuConfig {
  readonly id: string;
  readonly items: readonly MenuItemSpec[];
}

export interface MenuConfigInput {
  readonly menuBar?: MenuBarConfig | null;
  readonly contextMenus?: readonly ContextMenuConfig[];
}

export interface MenuItemInput {
  readonly id: string;
  readonly label: string;
  readonly accelerator?: string;
  readonly enabled?: boolean;
}

export interface CheckItemInput extends MenuItemInput {
  readonly checked?: boolean;
}

export interface SubmenuInput {
  readonly id: string;
  readonly label: string;
  readonly enabled?: boolean;
  readonly items: readonly MenuItemSpec[];
}

function assertValidId(value: unknown, description: string): string {
  if (typeof value !== "string" || value.trim().length === 0) {
    throw new StaticEvalError(`${description} must be a non-empty string.`);
  }
  if (
    value.trim() !== value ||
    value.includes("\n") ||
    value.includes("\r") ||
    value.startsWith("{")
  ) {
    throw new StaticEvalError(
      `${description} "${value}" must not have leading/trailing whitespace, newlines, or leading "{".`,
    );
  }
  return value;
}

function assertNonEmptyString(value: unknown, description: string): string {
  if (typeof value !== "string" || value.trim().length === 0) {
    throw new StaticEvalError(`${description} must be a non-empty string.`);
  }
  return value;
}

function assertBooleanFlag(
  value: unknown,
  defaultValue: boolean,
  description: string,
): boolean {
  if (value === undefined) return defaultValue;
  if (typeof value !== "boolean") {
    throw new StaticEvalError(`${description} must be a boolean.`);
  }
  return value;
}

function validateLeafItem(
  item: MenuActionItem | MenuCheckItem,
  kindLabel: string,
  seenIds: Set<string>,
): void {
  assertValidId(item.id, `${kindLabel} id`);
  if (seenIds.has(item.id)) {
    throw new StaticEvalError(`Duplicate menu item id "${item.id}".`);
  }
  seenIds.add(item.id);
  assertNonEmptyString(item.label, `${kindLabel} "${item.id}" label`);
  assertBooleanFlag(item.enabled, true, `${kindLabel} "${item.id}" enabled`);
  if (item.kind === "check") {
    assertBooleanFlag(item.checked, false, `${kindLabel} "${item.id}" checked`);
  }
  if (item.accelerator !== undefined) {
    validateAccelerator(item.accelerator);
  }
}

function validateItemsRecursive(
  items: readonly MenuItemSpec[],
  seenIds: Set<string>,
  depth = 0,
  ancestors: Set<object> = new Set(),
): void {
  if (!Array.isArray(items)) {
    throw new StaticEvalError("Menu items must be an array.");
  }
  if (depth > MAX_SUBMENU_DEPTH) {
    throw new StaticEvalError(
      `Submenu nesting exceeds maximum supported depth (${MAX_SUBMENU_DEPTH}).`,
    );
  }

  for (const item of items) {
    if (!item || typeof item !== "object" || !("kind" in item)) {
      throw new StaticEvalError("Invalid menu item descriptor.");
    }

    switch (item.kind) {
      case "action":
        validateLeafItem(item, "Menu item", seenIds);
        break;
      case "check":
        validateLeafItem(item, "Check menu item", seenIds);
        break;
      case "predefined": {
        if (!PREDEFINED_MENU_ITEMS.has(item.predefined)) {
          throw new StaticEvalError(
            `Unknown predefined menu item "${String(item.predefined)}".`,
          );
        }
        break;
      }
      case "separator":
        break;
      case "submenu": {
        if (ancestors.has(item)) {
          throw new StaticEvalError(
            `Cyclic submenu reference detected at "${String(item.id)}".`,
          );
        }
        assertValidId(item.id, "Submenu id");
        if (seenIds.has(item.id)) {
          throw new StaticEvalError(`Duplicate menu item id "${item.id}".`);
        }
        seenIds.add(item.id);
        assertNonEmptyString(item.label, `Submenu "${item.id}" label`);
        assertBooleanFlag(item.enabled, true, `Submenu "${item.id}" enabled`);
        ancestors.add(item);
        try {
          validateItemsRecursive(item.items, seenIds, depth + 1, ancestors);
        } finally {
          ancestors.delete(item);
        }
        break;
      }
      default:
        throw new StaticEvalError(
          `Unsupported menu item kind "${String((item as { kind?: unknown }).kind)}".`,
        );
    }
  }
}

export function validateMenuBarConfig(config: MenuBarConfig): void {
  if (!config || typeof config !== "object" || !Array.isArray(config.items)) {
    throw new StaticEvalError("MenuBarConfig must contain an items array.");
  }
  validateItemsRecursive(config.items, new Set());
}

/** Creates a validated clickable action menu item. */
export function menuItem(input: MenuItemInput): MenuActionItem {
  const id = assertValidId(input.id, "Menu item id");
  const label = assertNonEmptyString(input.label, `Menu item "${id}" label`);
  const enabled = assertBooleanFlag(input.enabled, true, `Menu item "${id}" enabled`);
  const accelerator =
    input.accelerator !== undefined
      ? validateAccelerator(input.accelerator)
      : undefined;
  return Object.freeze({
    kind: "action",
    id,
    label,
    ...(accelerator !== undefined ? { accelerator } : {}),
    enabled,
  });
}

/** Creates a validated checkable menu item. */
export function checkItem(input: CheckItemInput): MenuCheckItem {
  const id = assertValidId(input.id, "Check menu item id");
  const label = assertNonEmptyString(input.label, `Check menu item "${id}" label`);
  const enabled = assertBooleanFlag(input.enabled, true, `Check menu item "${id}" enabled`);
  const checked = assertBooleanFlag(input.checked, false, `Check menu item "${id}" checked`);
  const accelerator =
    input.accelerator !== undefined
      ? validateAccelerator(input.accelerator)
      : undefined;
  return Object.freeze({
    kind: "check",
    id,
    label,
    ...(accelerator !== undefined ? { accelerator } : {}),
    enabled,
    checked,
  });
}

/** Creates a validated OS-native predefined menu item. */
export function predefinedItem(
  predefined: PredefinedMenuItemKind,
): MenuPredefinedItem {
  if (!PREDEFINED_MENU_ITEMS.has(predefined)) {
    throw new StaticEvalError(
      `Unknown predefined menu item "${String(predefined)}".`,
    );
  }
  return Object.freeze({
    kind: "predefined",
    predefined,
  });
}

/** Creates a menu separator entry. */
export function separator(): MenuSeparatorItem {
  return Object.freeze({ kind: "separator" });
}

/** Creates a validated nested submenu containing child menu items. */
export function submenu(input: SubmenuInput): MenuSubmenuItem {
  const id = assertValidId(input.id, "Submenu id");
  const label = assertNonEmptyString(input.label, `Submenu "${id}" label`);
  const enabled = assertBooleanFlag(input.enabled, true, `Submenu "${id}" enabled`);
  const seenIds = new Set<string>([id]);
  validateItemsRecursive(input.items, seenIds, 1);
  return Object.freeze({
    kind: "submenu",
    id,
    label,
    enabled,
    items: Object.freeze([...input.items]),
  });
}

/** Defines and validates an application menu bar configuration. */
export function defineMenuBar(items: readonly MenuItemSpec[]): MenuBarConfig {
  const config: MenuBarConfig = Object.freeze({
    items: Object.freeze([...items]),
  });
  validateMenuBarConfig(config);
  return config;
}

/** Defines and validates a named context menu configuration. */
export function defineContextMenu(
  id: string,
  items: readonly MenuItemSpec[],
): ContextMenuConfig {
  const validId = assertValidId(id, "Context menu id");
  validateItemsRecursive(items, new Set());
  return Object.freeze({
    id: validId,
    items: Object.freeze([...items]),
  });
}

function serializeMenuItem(item: MenuItemSpec): Record<string, unknown> {
  switch (item.kind) {
    case "action":
      return {
        kind: "action",
        id: item.id,
        label: item.label,
        accelerator: item.accelerator ?? null,
        enabled: item.enabled,
      };
    case "check":
      return {
        kind: "check",
        id: item.id,
        label: item.label,
        accelerator: item.accelerator ?? null,
        enabled: item.enabled,
        checked: item.checked,
      };
    case "predefined":
      return {
        kind: "predefined",
        predefined: item.predefined,
      };
    case "separator":
      return { kind: "separator" };
    case "submenu":
      return {
        kind: "submenu",
        id: item.id,
        label: item.label,
        enabled: item.enabled,
        items: item.items.map(serializeMenuItem),
      };
  }
}

/**
 * Validates global uniqueness across menu bar, submenus, and context menus, and serializes
 * the configuration to JSON compatible with `draki_plugin_menu::MenuConfig`.
 */
export function serializeMenuConfig(config: MenuConfigInput): string {
  const seenItemIds = new Set<string>();
  const seenContextMenuIds = new Set<string>();

  if (config.menuBar) {
    if (!Array.isArray(config.menuBar.items)) {
      throw new StaticEvalError("MenuBarConfig must contain an items array.");
    }
    validateItemsRecursive(config.menuBar.items, seenItemIds);
  }

  const contextMenus = config.contextMenus ?? [];
  for (const ctxMenu of contextMenus) {
    assertValidId(ctxMenu.id, "Context menu id");
    if (seenContextMenuIds.has(ctxMenu.id)) {
      throw new StaticEvalError(`Duplicate context menu id "${ctxMenu.id}".`);
    }
    seenContextMenuIds.add(ctxMenu.id);
    validateItemsRecursive(ctxMenu.items, seenItemIds);
  }

  const wire = {
    menu_bar: config.menuBar
      ? { items: config.menuBar.items.map(serializeMenuItem) }
      : null,
    context_menus: contextMenus.map((ctxMenu) => ({
      id: ctxMenu.id,
      items: ctxMenu.items.map(serializeMenuItem),
    })),
  };

  return JSON.stringify(wire);
}
