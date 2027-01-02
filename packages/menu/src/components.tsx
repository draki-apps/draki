/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Button,
  Container,
  MouseArea,
  Row,
  StaticEvalError,
  Text,
  batch,
  getActiveStylePlugin,
  type BatchableAction,
  type BoolInput,
  type ButtonProps,
  type ContainerProps,
  type DrakiChild,
  type DrakiElement,
  type EventHandler,
  type MouseAreaProps,
  type NumInput,
  type StrInput,
} from "@draki/core";
import {
  formatAccelerator,
  type AcceleratorPlatform,
} from "./accelerator.ts";
import {
  validateMenuBarConfig,
  type MenuBarConfig,
  type MenuItemSpec,
  type PredefinedMenuItemKind,
} from "./builders.ts";
import { menu, type PopupPosition } from "./effects.ts";

export interface ContextMenuProps
  extends Omit<MouseAreaProps, "onRightClick" | "onRightPress"> {
  menuId: string;
  position?: PopupPosition;
  onOpen?: BatchableAction;
  children?: DrakiChild;
}

/**
 * Cross-engine right-click context menu trigger wrapper built on `@draki/core`'s `<MouseArea>`.
 */
export function ContextMenu({
  menuId,
  position,
  onOpen,
  children,
  ...rest
}: ContextMenuProps): DrakiElement {
  if (typeof menuId !== "string" || menuId.trim().length === 0) {
    throw new StaticEvalError("<ContextMenu menuId={...}> requires a non-empty menuId string.");
  }
  const cleanId = menuId.trim();
  const popupEffect = menu.popup(cleanId, position);
  const rightClickAction = onOpen ? batch(popupEffect, onOpen) : popupEffect;

  return (
    <MouseArea
      {...rest}
      data-menu-context={cleanId}
      onRightClick={rightClickAction}
    >
      {children}
    </MouseArea>
  );
}

export type MenuBarItemClickHandler = (itemId: string) => EventHandler;

export interface MenuBarProps {
  config: MenuBarConfig;
  /** Optional target OS for human-readable shortcut formatting (`"macos"` | `"windows"` | `"linux"` | `"wasm"`). */
  platform?: AcceleratorPlatform;
  onItemClick?: MenuBarItemClickHandler;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  darkStyle?: ContainerProps["darkStyle"];
  itemClass?: string;
  itemStyle?: ButtonProps["style"];
  itemDarkStyle?: ButtonProps["darkStyle"];
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

interface ItemRenderContext {
  readonly platform: AcceleratorPlatform | undefined;
  readonly onItemClick: MenuBarItemClickHandler | undefined;
  readonly itemClass: string | undefined;
  readonly resolvedItemStyle: ButtonProps["style"];
  readonly resolvedItemDarkStyle: ButtonProps["darkStyle"];
}

const PREDEFINED_DISPLAY_LABELS: Record<PredefinedMenuItemKind, string> = {
  copy: "Copy",
  cut: "Cut",
  paste: "Paste",
  select_all: "Select All",
  undo: "Undo",
  redo: "Redo",
  minimize: "Minimize",
  maximize: "Maximize",
  close_window: "Close Window",
  quit: "Quit",
  about: "About",
  hide: "Hide",
  hide_others: "Hide Others",
  show_all: "Show All",
};

const DEFAULT_BAR_STYLE: NonNullable<ContainerProps["style"]> = {
  width: "100%",
  padding: 4,
  backgroundColor: "#f4f4f5",
  color: "#18181b",
  borderBottomWidth: 1,
  borderColor: "#e4e4e7",
};

const DEFAULT_BAR_DARK_STYLE: NonNullable<ContainerProps["darkStyle"]> = {
  backgroundColor: "#18181b",
  color: "#fafafa",
  borderColor: "#27272a",
};

const DEFAULT_ITEM_STYLE: NonNullable<ButtonProps["style"]> = {
  padding: "4px 8px",
  borderRadius: 4,
  backgroundColor: "transparent",
};

const DEFAULT_SEPARATOR_STYLE: NonNullable<ContainerProps["style"]> = {
  width: 1,
  height: 16,
  backgroundColor: "#d4d4d8",
};

interface ResolvedMenuBarStyles {
  readonly resolvedBarClass: string | undefined;
  readonly resolvedBarStyle: ContainerProps["style"];
  readonly resolvedBarDarkStyle: ContainerProps["darkStyle"];
}

function tokenizeClassStrings(
  ...inputs: ReadonlyArray<string | undefined>
): string[] {
  const tokens: string[] = [];
  for (const input of inputs) {
    if (typeof input !== "string") continue;
    for (const raw of input.trim().split(/\s+/)) {
      if (raw.length > 0) {
        tokens.push(raw);
      }
    }
  }
  return tokens;
}

function hasAnyDefinedKey(
  obj: Record<string, unknown> | undefined,
  keys: readonly string[],
): boolean {
  if (!obj) return false;
  return keys.some((key) => obj[key] !== undefined);
}

function isBorderColorCssProp(prop: string): boolean {
  return (
    prop === "border-color" ||
    prop === "border" ||
    (prop.startsWith("border-") && prop.endsWith("-color"))
  );
}

function isBorderWidthCssProp(prop: string): boolean {
  return (
    prop === "border-width" ||
    prop === "border-style" ||
    prop === "border" ||
    (prop.startsWith("border-") && prop.endsWith("-width"))
  );
}

function resolveMenuBarStyles(
  classAttr: string | undefined,
  className: string | undefined,
  style: ContainerProps["style"],
  darkStyle: ContainerProps["darkStyle"],
): ResolvedMenuBarStyles {
  const callerTokens = tokenizeClassStrings(classAttr, className);
  const resolvedBarClass =
    callerTokens.length > 0 ? callerTokens.join(" ") : undefined;

  const rawLight = style as Record<string, unknown> | undefined;
  const rawDark = darkStyle as Record<string, unknown> | undefined;

  let hasLightWidth = hasAnyDefinedKey(rawLight, ["width"]);
  let hasLightPadding = hasAnyDefinedKey(rawLight, [
    "padding",
    "paddingTop",
    "paddingRight",
    "paddingBottom",
    "paddingLeft",
    "paddingX",
    "paddingY",
  ]);
  let hasLightBg = hasAnyDefinedKey(rawLight, ["backgroundColor", "backgroundImage"]);
  let hasLightColor = hasAnyDefinedKey(rawLight, ["color"]);
  let hasLightBorderWidth = hasAnyDefinedKey(rawLight, [
    "borderWidth",
    "borderTopWidth",
    "borderRightWidth",
    "borderBottomWidth",
    "borderLeftWidth",
  ]);
  let hasLightBorderColor = hasAnyDefinedKey(rawLight, ["borderColor"]);

  let hasDarkBg = hasAnyDefinedKey(rawDark, ["backgroundColor", "backgroundImage"]);
  let hasDarkColor = hasAnyDefinedKey(rawDark, ["color"]);
  let hasDarkBorderColor = hasAnyDefinedKey(rawDark, ["borderColor"]);

  const stylePlugin = getActiveStylePlugin();
  if (callerTokens.length > 0 && stylePlugin !== null) {
    const compiled = stylePlugin.resolveTokens(callerTokens);
    for (const rule of compiled.rules) {
      if (rule.selector.state || rule.selector.dataAttr !== undefined) {
        continue;
      }
      if (rule.selector.dark) {
        for (const decl of rule.declarations) {
          const prop = decl.property;
          if (
            prop === "background-color" ||
            prop === "background" ||
            prop === "background-image"
          ) {
            hasDarkBg = true;
          } else if (prop === "color") {
            hasDarkColor = true;
          } else if (isBorderColorCssProp(prop)) {
            hasDarkBorderColor = true;
          }
        }
      } else {
        for (const decl of rule.declarations) {
          const prop = decl.property;
          if (prop === "width") {
            hasLightWidth = true;
          } else if (prop === "padding" || prop.startsWith("padding-")) {
            hasLightPadding = true;
          } else if (
            prop === "background-color" ||
            prop === "background" ||
            prop === "background-image"
          ) {
            hasLightBg = true;
          } else if (prop === "color") {
            hasLightColor = true;
          } else {
            if (isBorderWidthCssProp(prop)) {
              hasLightBorderWidth = true;
            }
            if (isBorderColorCssProp(prop)) {
              hasLightBorderColor = true;
            }
          }
        }
      }
    }
  }

  let resolvedBarStyle: ContainerProps["style"];
  if (callerTokens.length === 0 && style === undefined) {
    resolvedBarStyle = DEFAULT_BAR_STYLE;
  } else {
    const fallbackLight: NonNullable<ContainerProps["style"]> = {};
    if (!hasLightWidth) fallbackLight.width = DEFAULT_BAR_STYLE.width;
    if (!hasLightPadding) fallbackLight.padding = DEFAULT_BAR_STYLE.padding;
    if (!hasLightBg) fallbackLight.backgroundColor = DEFAULT_BAR_STYLE.backgroundColor;
    if (!hasLightColor) fallbackLight.color = DEFAULT_BAR_STYLE.color;
    if (!hasLightBorderWidth) {
      fallbackLight.borderBottomWidth = DEFAULT_BAR_STYLE.borderBottomWidth;
    }
    if (!hasLightBorderColor) {
      fallbackLight.borderColor = DEFAULT_BAR_STYLE.borderColor;
    }
    const mergedLight: NonNullable<ContainerProps["style"]> = {
      ...fallbackLight,
      ...(style ?? {}),
    };
    resolvedBarStyle =
      Object.keys(mergedLight).length > 0 ? mergedLight : undefined;
  }

  const fallbackDark: NonNullable<ContainerProps["darkStyle"]> = {};
  if (!hasDarkBg) fallbackDark.backgroundColor = DEFAULT_BAR_DARK_STYLE.backgroundColor;
  if (!hasDarkColor) fallbackDark.color = DEFAULT_BAR_DARK_STYLE.color;
  if (!hasDarkBorderColor) fallbackDark.borderColor = DEFAULT_BAR_DARK_STYLE.borderColor;

  const mergedDark: NonNullable<ContainerProps["darkStyle"]> = {
    ...fallbackDark,
    ...(darkStyle ?? {}),
  };
  const resolvedBarDarkStyle =
    Object.keys(mergedDark).length > 0 ? mergedDark : undefined;

  return {
    resolvedBarClass,
    resolvedBarStyle,
    resolvedBarDarkStyle,
  };
}

function resolveMenuBarItemStyles(
  itemClass: string | undefined,
  itemStyle: ButtonProps["style"],
  itemDarkStyle: ButtonProps["darkStyle"],
): {
  resolvedItemClass: string | undefined;
  resolvedItemStyle: ButtonProps["style"];
  resolvedItemDarkStyle: ButtonProps["darkStyle"];
} {
  const itemTokens = tokenizeClassStrings(itemClass);
  const resolvedItemClass =
    itemTokens.length > 0 ? itemTokens.join(" ") : undefined;

  if (itemTokens.length === 0 && itemStyle === undefined) {
    return {
      resolvedItemClass: undefined,
      resolvedItemStyle: DEFAULT_ITEM_STYLE,
      resolvedItemDarkStyle: itemDarkStyle,
    };
  }

  const rawItemStyle = itemStyle as Record<string, unknown> | undefined;
  let hasLightPadding = hasAnyDefinedKey(rawItemStyle, [
    "padding",
    "paddingTop",
    "paddingRight",
    "paddingBottom",
    "paddingLeft",
    "paddingX",
    "paddingY",
  ]);
  let hasLightRadius = hasAnyDefinedKey(rawItemStyle, [
    "borderRadius",
    "radius",
    "borderTopLeftRadius",
    "borderTopRightRadius",
    "borderBottomRightRadius",
    "borderBottomLeftRadius",
  ]);
  let hasLightBg = hasAnyDefinedKey(rawItemStyle, [
    "backgroundColor",
    "background",
    "backgroundImage",
  ]);

  const stylePlugin = getActiveStylePlugin();
  if (itemTokens.length > 0 && stylePlugin !== null) {
    const compiled = stylePlugin.resolveTokens(itemTokens);
    for (const rule of compiled.rules) {
      if (
        rule.selector.dark ||
        rule.selector.state ||
        rule.selector.dataAttr !== undefined
      ) {
        continue;
      }
      for (const decl of rule.declarations) {
        const prop = decl.property;
        if (prop === "padding" || prop.startsWith("padding-")) {
          hasLightPadding = true;
        } else if (
          prop === "border-radius" ||
          (prop.startsWith("border-") && prop.endsWith("-radius"))
        ) {
          hasLightRadius = true;
        } else if (
          prop === "background-color" ||
          prop === "background" ||
          prop === "background-image"
        ) {
          hasLightBg = true;
        }
      }
    }
  }

  const fallbackItemLight: NonNullable<ButtonProps["style"]> = {};
  if (!hasLightPadding) fallbackItemLight.padding = DEFAULT_ITEM_STYLE.padding;
  if (!hasLightRadius) fallbackItemLight.borderRadius = DEFAULT_ITEM_STYLE.borderRadius;
  if (!hasLightBg) fallbackItemLight.backgroundColor = DEFAULT_ITEM_STYLE.backgroundColor;

  const mergedItemLight: NonNullable<ButtonProps["style"]> = {
    ...fallbackItemLight,
    ...(itemStyle ?? {}),
  };

  return {
    resolvedItemClass,
    resolvedItemStyle:
      Object.keys(mergedItemLight).length > 0 ? mergedItemLight : undefined,
    resolvedItemDarkStyle: itemDarkStyle,
  };
}

function defaultActionForItem(
  item: Exclude<MenuItemSpec, { kind: "separator" }>,
): EventHandler | undefined {
  switch (item.kind) {
    case "submenu":
      // `draki-plugin-menu`'s `popup` command only resolves registered context menus,
      // so dispatching submenu IDs here always fails with ContextMenuNotFound.
      return undefined;
    case "check":
    case "action":
      return menu.trigger(item.id);
    case "predefined":
      // `draki-plugin-menu` does not register predefined roles in its triggerable item map,
      // so dispatching them as `predefined` always fails with ItemNotFound.
      return undefined;
  }
}

function renderTopLevelItem(
  item: MenuItemSpec,
  ctx: ItemRenderContext,
): DrakiElement {
  if (item.kind === "separator") {
    return (
      <Container
        data-menu-kind="separator"
        style={DEFAULT_SEPARATOR_STYLE}
      />
    );
  }

  const itemId = item.kind === "predefined" ? item.predefined : item.id;
  const handler = ctx.onItemClick ? ctx.onItemClick(itemId) : defaultActionForItem(item);
  const disabled = item.kind === "predefined" ? false : !item.enabled;
  const styleProps = {
    ...(ctx.itemClass ? { class: ctx.itemClass } : {}),
    ...(ctx.resolvedItemStyle ? { style: ctx.resolvedItemStyle } : {}),
    ...(ctx.resolvedItemDarkStyle ? { darkStyle: ctx.resolvedItemDarkStyle } : {}),
    ...(handler ? { onClick: handler } : {}),
  };

  if (item.kind === "action" && item.accelerator) {
    const shortcutLabel = formatAccelerator(item.accelerator, ctx.platform);
    return (
      <Button
        {...styleProps}
        data-menu-item={item.id}
        data-menu-kind="action"
        disabled={disabled}
      >
        <Row style={{ gap: 8, alignItems: "center" }}>
          <Text style={{ fontSize: 13 }}>{item.label}</Text>
          <Text style={{ fontSize: 11, color: "#71717a" }}>{shortcutLabel}</Text>
        </Row>
      </Button>
    );
  }

  if (item.kind === "check") {
    const labelText = item.checked ? `✓ ${item.label}` : item.label;
    const shortcutLabel = item.accelerator
      ? formatAccelerator(item.accelerator, ctx.platform)
      : undefined;
    return (
      <Button
        {...styleProps}
        data-menu-item={item.id}
        data-menu-kind="check"
        data-menu-checked={item.checked}
        disabled={disabled}
      >
        {shortcutLabel ? (
          <Row style={{ gap: 8, alignItems: "center" }}>
            <Text style={{ fontSize: 13 }}>{labelText}</Text>
            <Text style={{ fontSize: 11, color: "#71717a" }}>{shortcutLabel}</Text>
          </Row>
        ) : (
          <Text style={{ fontSize: 13 }}>{labelText}</Text>
        )}
      </Button>
    );
  }

  const labelText =
    item.kind === "predefined" ? PREDEFINED_DISPLAY_LABELS[item.predefined] : item.label;

  return (
    <Button
      {...styleProps}
      data-menu-item={itemId}
      data-menu-kind={item.kind}
      disabled={disabled}
    >
      <Text style={{ fontSize: 13 }}>{labelText}</Text>
    </Button>
  );
}

/**
 * Cross-engine declarative menu bar component lowering into standard `@draki/core` IR
 * (`Container`, `Row`, `Button`, `Text`) for Iced, GPUI, and Web targets.
 */
export function MenuBar({
  config,
  platform,
  onItemClick,
  class: classAttr,
  className,
  style,
  darkStyle,
  itemClass,
  itemStyle,
  itemDarkStyle,
  ...rest
}: MenuBarProps): DrakiElement {
  validateMenuBarConfig(config);

  const extraAttrs: Record<string, BoolInput | StrInput | NumInput> = {};
  for (const [key, val] of Object.entries(rest)) {
    if (val === undefined) continue;
    if ((key.startsWith("data-") && key !== "data-menu-bar") || key.startsWith("aria-")) {
      extraAttrs[key] = val;
    }
  }

  const { resolvedBarClass, resolvedBarStyle, resolvedBarDarkStyle } =
    resolveMenuBarStyles(classAttr, className, style, darkStyle);
  const { resolvedItemClass, resolvedItemStyle, resolvedItemDarkStyle } =
    resolveMenuBarItemStyles(itemClass, itemStyle, itemDarkStyle);
  const itemCtx: ItemRenderContext = {
    platform,
    onItemClick,
    itemClass: resolvedItemClass,
    resolvedItemStyle,
    resolvedItemDarkStyle,
  };

  return (
    <Container
      {...extraAttrs}
      data-menu-bar="true"
      {...(resolvedBarDarkStyle ? { darkStyle: resolvedBarDarkStyle } : {})}
      {...(resolvedBarClass ? { class: resolvedBarClass } : {})}
      {...(resolvedBarStyle ? { style: resolvedBarStyle } : {})}
    >
      <Row style={{ gap: 4, alignItems: "center" }}>
        {config.items.map((item) => renderTopLevelItem(item, itemCtx))}
      </Row>
    </Container>
  );
}
