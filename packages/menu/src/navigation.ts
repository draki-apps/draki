import { StaticEvalError } from "@draki/core";
import type {
  MenuItemSpec,
  MenuSeparatorItem,
  MenuSubmenuItem,
} from "./builders.ts";

export type NavigableMenuItem = Exclude<MenuItemSpec, MenuSeparatorItem>;

export type MenuNavDirection = "next" | "previous" | "first" | "last";

export interface NavigateMenuOptions {
  /** Wrap around from the end of a menu level to the start and vice versa (default: `true`). */
  readonly loop?: boolean;
}

export type MenuRootOrientation = "menubar" | "vertical";

export interface MenuTreeKeyOptions {
  /**
   * Root axis orientation:
   * - `"vertical"` (default): context menu / dropdown list (`ArrowDown`/`ArrowUp` move, `ArrowRight` opens submenus).
   * - `"menubar"`: horizontal top bar (`ArrowRight`/`ArrowLeft` move across root, `ArrowDown` opens root submenus, vertical inside submenus).
   */
  readonly orientation?: MenuRootOrientation;
  /** Wrap around within each menu level (default: `true`). */
  readonly loop?: boolean;
}

export interface MenuKeyStepResult {
  /** Active focus path from root item id down to the deepest focused item id. */
  readonly path: readonly string[];
  /** Triggered leaf item id when `Enter` or `Space` activates an enabled leaf item, otherwise `null`. */
  readonly triggeredId: string | null;
  /** True when the entire menu tree was dismissed or closed after activation. */
  readonly closed: boolean;
}

function assertItemsArray(items: readonly MenuItemSpec[]): void {
  if (!Array.isArray(items)) {
    throw new StaticEvalError("Menu navigation expects an array of MenuItemSpec entries.");
  }
}

/** Returns the logical identifier for a menu item, or `null` for separators. */
export function getMenuItemId(item: MenuItemSpec): string | null {
  switch (item.kind) {
    case "separator":
      return null;
    case "predefined":
      return item.predefined;
    case "action":
    case "check":
    case "submenu":
      return item.id;
  }
}

/** Returns true when `item` can receive keyboard focus within its menu level. */
export function isNavigableMenuItem(item: MenuItemSpec): item is NavigableMenuItem {
  if (item.kind === "separator") return false;
  if (item.kind === "predefined") return true;
  return item.enabled === true;
}

/** Filters `items` down to keyboard-focusable entries (skipping separators and disabled items). */
export function getNavigableMenuItems(
  items: readonly MenuItemSpec[],
): NavigableMenuItem[] {
  assertItemsArray(items);
  return items.filter(isNavigableMenuItem);
}

function scanFirstNavigableId(items: readonly MenuItemSpec[]): string | null {
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i]!;
    if (isNavigableMenuItem(item)) {
      return getMenuItemId(item);
    }
  }
  return null;
}

function scanLastNavigableId(items: readonly MenuItemSpec[]): string | null {
  for (let i = items.length - 1; i >= 0; i -= 1) {
    const item = items[i]!;
    if (isNavigableMenuItem(item)) {
      return getMenuItemId(item);
    }
  }
  return null;
}

/**
 * Computes the next focused item id within a single menu level, deterministically skipping
 * separators and disabled items (including when `currentId` was dynamically disabled).
 */
export function navigateMenuItems(
  items: readonly MenuItemSpec[],
  currentId: string | null | undefined,
  direction: MenuNavDirection,
  options: NavigateMenuOptions = {},
): string | null {
  assertItemsArray(items);
  if (items.length === 0) return null;

  const loop = options.loop ?? true;

  if (direction === "first") {
    return scanFirstNavigableId(items);
  }
  if (direction === "last") {
    return scanLastNavigableId(items);
  }

  const rawIndex =
    typeof currentId === "string" && currentId.length > 0
      ? items.findIndex((item) => getMenuItemId(item) === currentId)
      : -1;

  if (direction === "next") {
    if (rawIndex === -1) {
      return scanFirstNavigableId(items);
    }
    for (let i = rawIndex + 1; i < items.length; i += 1) {
      const candidate = items[i]!;
      if (isNavigableMenuItem(candidate)) {
        return getMenuItemId(candidate);
      }
    }
    if (loop) {
      for (let i = 0; i <= rawIndex; i += 1) {
        const candidate = items[i]!;
        if (isNavigableMenuItem(candidate)) {
          return getMenuItemId(candidate);
        }
      }
      return null;
    }
    const currentItem = items[rawIndex]!;
    return isNavigableMenuItem(currentItem) ? getMenuItemId(currentItem) : null;
  }

  if (direction === "previous") {
    if (rawIndex === -1) {
      return scanLastNavigableId(items);
    }
    for (let i = rawIndex - 1; i >= 0; i -= 1) {
      const candidate = items[i]!;
      if (isNavigableMenuItem(candidate)) {
        return getMenuItemId(candidate);
      }
    }
    if (loop) {
      for (let i = items.length - 1; i >= rawIndex; i -= 1) {
        const candidate = items[i]!;
        if (isNavigableMenuItem(candidate)) {
          return getMenuItemId(candidate);
        }
      }
      return null;
    }
    const currentItem = items[rawIndex]!;
    return isNavigableMenuItem(currentItem) ? getMenuItemId(currentItem) : null;
  }

  throw new StaticEvalError(`Unsupported menu navigation direction "${String(direction)}".`);
}

function findItemWithAncestors(
  items: readonly MenuItemSpec[],
  targetId: string,
  ancestors: readonly MenuSubmenuItem[] = [],
): { item: NavigableMenuItem | MenuItemSpec; ancestors: readonly MenuSubmenuItem[] } | null {
  for (const item of items) {
    const id = getMenuItemId(item);
    if (id !== null && id === targetId) {
      return { item, ancestors };
    }
    if (item.kind === "submenu") {
      const found = findItemWithAncestors(item.items, targetId, [...ancestors, item]);
      if (found) return found;
    }
  }
  return null;
}

/** Finds a menu item anywhere inside `items` (including nested submenus) by id. */
export function findMenuItemById(
  items: readonly MenuItemSpec[],
  targetId: string,
): Exclude<MenuItemSpec, MenuSeparatorItem> | null {
  assertItemsArray(items);
  if (typeof targetId !== "string" || targetId.length === 0) return null;
  const found = findItemWithAncestors(items, targetId);
  if (!found || found.item.kind === "separator") return null;
  return found.item;
}

/**
 * Returns true iff `targetId` exists in `items`, is enabled itself, AND every ancestor
 * submenu containing it is also enabled (matching `draki-plugin-menu` runtime semantics).
 */
export function isMenuItemEffectivelyEnabled(
  items: readonly MenuItemSpec[],
  targetId: string,
): boolean {
  assertItemsArray(items);
  if (typeof targetId !== "string" || targetId.length === 0) return false;
  const found = findItemWithAncestors(items, targetId);
  if (!found || !isNavigableMenuItem(found.item)) return false;
  return found.ancestors.every((sub) => sub.enabled === true);
}

interface ResolvedLevel {
  readonly items: readonly MenuItemSpec[];
  readonly activeId: string;
  readonly activeItem: MenuItemSpec | undefined;
}

/**
 * Normalizes `path` against `rootItems`, pruning any broken or disabled ancestor submenu
 * chain so dynamic disable toggles cannot strand focus inside a disabled submenu.
 */
function resolveValidLevels(
  rootItems: readonly MenuItemSpec[],
  rawPath: readonly string[],
): { validPath: string[]; levels: ResolvedLevel[] } {
  const validPath: string[] = [];
  const levels: ResolvedLevel[] = [];
  let currentItems: readonly MenuItemSpec[] = rootItems;

  for (let depth = 0; depth < rawPath.length; depth += 1) {
    const id = rawPath[depth]!;
    const matched = currentItems.find((entry) => getMenuItemId(entry) === id);
    if (!matched) {
      break;
    }
    validPath.push(id);
    levels.push({
      items: currentItems,
      activeId: id,
      activeItem: matched,
    });
    if (depth < rawPath.length - 1) {
      if (matched.kind !== "submenu" || !matched.enabled) {
        break;
      }
      currentItems = matched.items;
    }
  }

  return { validPath, levels };
}

/**
 * Advances keyboard focus across a potentially multi-level nested menu tree
 * (`ArrowUp`, `ArrowDown`, `ArrowLeft`, `ArrowRight`, `Home`, `End`, `Enter`, ` `, `Escape`),
 * skipping separators and disabled items at every depth.
 */
export function stepMenuTreeKey(
  rootItems: readonly MenuItemSpec[],
  currentPath: readonly string[],
  key: string,
  options: MenuTreeKeyOptions = {},
): MenuKeyStepResult {
  assertItemsArray(rootItems);
  const orientation = options.orientation ?? "vertical";
  const loop = options.loop ?? true;

  if (key === "Escape") {
    const { validPath } = resolveValidLevels(rootItems, currentPath);
    if (validPath.length > 1) {
      return {
        path: validPath.slice(0, -1),
        triggeredId: null,
        closed: false,
      };
    }
    return {
      path: [],
      triggeredId: null,
      closed: true,
    };
  }

  const { validPath, levels } = resolveValidLevels(rootItems, currentPath);

  if (validPath.length === 0) {
    const isPrevKey =
      orientation === "menubar" ? key === "ArrowLeft" || key === "End" : key === "ArrowUp" || key === "End";
    const isNextKey =
      orientation === "menubar"
        ? key === "ArrowRight" || key === "ArrowDown" || key === "Home"
        : key === "ArrowDown" || key === "Home";
    if (isPrevKey) {
      const last = navigateMenuItems(rootItems, null, "last", { loop });
      return { path: last ? [last] : [], triggeredId: null, closed: false };
    }
    if (isNextKey) {
      const first = navigateMenuItems(rootItems, null, "first", { loop });
      return { path: first ? [first] : [], triggeredId: null, closed: false };
    }
    return { path: [], triggeredId: null, closed: false };
  }

  const depth = levels.length - 1;
  const leafLevel = levels[depth]!;
  const prefix = validPath.slice(0, depth);
  const isHorizontalRoot = orientation === "menubar" && depth === 0;

  if (key === "Home") {
    const target = navigateMenuItems(leafLevel.items, leafLevel.activeId, "first", { loop });
    return {
      path: target ? [...prefix, target] : prefix,
      triggeredId: null,
      closed: false,
    };
  }

  if (key === "End") {
    const target = navigateMenuItems(leafLevel.items, leafLevel.activeId, "last", { loop });
    return {
      path: target ? [...prefix, target] : prefix,
      triggeredId: null,
      closed: false,
    };
  }

  if (isHorizontalRoot) {
    if (key === "ArrowRight") {
      const nextId = navigateMenuItems(rootItems, leafLevel.activeId, "next", { loop });
      return { path: nextId ? [nextId] : [], triggeredId: null, closed: false };
    }
    if (key === "ArrowLeft") {
      const prevId = navigateMenuItems(rootItems, leafLevel.activeId, "previous", { loop });
      return { path: prevId ? [prevId] : [], triggeredId: null, closed: false };
    }
    if (key === "ArrowDown") {
      const item = leafLevel.activeItem;
      if (item?.kind === "submenu" && item.enabled) {
        const firstChild = navigateMenuItems(item.items, null, "first", { loop });
        if (firstChild) {
          return { path: [...validPath, firstChild], triggeredId: null, closed: false };
        }
      }
      return { path: validPath, triggeredId: null, closed: false };
    }
  } else {
    if (key === "ArrowDown") {
      const nextId = navigateMenuItems(leafLevel.items, leafLevel.activeId, "next", { loop });
      return {
        path: nextId ? [...prefix, nextId] : prefix,
        triggeredId: null,
        closed: false,
      };
    }
    if (key === "ArrowUp") {
      const prevId = navigateMenuItems(leafLevel.items, leafLevel.activeId, "previous", { loop });
      return {
        path: prevId ? [...prefix, prevId] : prefix,
        triggeredId: null,
        closed: false,
      };
    }
    if (key === "ArrowRight") {
      const item = leafLevel.activeItem;
      if (item?.kind === "submenu" && item.enabled) {
        const firstChild = navigateMenuItems(item.items, null, "first", { loop });
        if (firstChild) {
          return { path: [...validPath, firstChild], triggeredId: null, closed: false };
        }
      }
      if (orientation === "menubar") {
        // Switch to the next enabled top-level menu item and open it if it is a non-empty submenu.
        const nextRootId = navigateMenuItems(rootItems, validPath[0]!, "next", { loop });
        if (nextRootId) {
          const nextRoot = rootItems.find((entry) => getMenuItemId(entry) === nextRootId);
          if (nextRoot?.kind === "submenu" && nextRoot.enabled) {
            const firstChild = navigateMenuItems(nextRoot.items, null, "first", { loop });
            if (firstChild) {
              return { path: [nextRootId, firstChild], triggeredId: null, closed: false };
            }
          }
          return { path: [nextRootId], triggeredId: null, closed: false };
        }
      }
      return { path: validPath, triggeredId: null, closed: false };
    }
    if (key === "ArrowLeft") {
      if (validPath.length > 1) {
        if (orientation === "menubar" && validPath.length === 2) {
          const prevRootId = navigateMenuItems(rootItems, validPath[0]!, "previous", { loop });
          if (prevRootId) {
            const prevRoot = rootItems.find((entry) => getMenuItemId(entry) === prevRootId);
            if (prevRoot?.kind === "submenu" && prevRoot.enabled) {
              const firstChild = navigateMenuItems(prevRoot.items, null, "first", { loop });
              if (firstChild) {
                return { path: [prevRootId, firstChild], triggeredId: null, closed: false };
              }
            }
            return { path: [prevRootId], triggeredId: null, closed: false };
          }
        }
        return {
          path: validPath.slice(0, -1),
          triggeredId: null,
          closed: false,
        };
      }
      return { path: validPath, triggeredId: null, closed: false };
    }
  }

  if (key === "Enter" || key === " " || key === "Space") {
    const item = leafLevel.activeItem;
    if (!item || !isNavigableMenuItem(item)) {
      return { path: validPath, triggeredId: null, closed: false };
    }
    if (item.kind === "submenu") {
      const firstChild = navigateMenuItems(item.items, null, "first", { loop });
      if (firstChild) {
        return { path: [...validPath, firstChild], triggeredId: null, closed: false };
      }
      return { path: validPath, triggeredId: null, closed: false };
    }
    const id = getMenuItemId(item);
    if (id && isMenuItemEffectivelyEnabled(rootItems, id)) {
      return { path: [], triggeredId: id, closed: true };
    }
    return { path: validPath, triggeredId: null, closed: false };
  }

  return { path: validPath, triggeredId: null, closed: false };
}
