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
  type ButtonProps,
  type ContainerProps,
  type DrakiChild,
  type DrakiElement,
  type EventHandler,
  type MouseAreaProps,
} from "@draki/core";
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
  onItemClick?: MenuBarItemClickHandler;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  itemClass?: string;
  itemStyle?: ButtonProps["style"];
}

interface ItemRenderContext {
  readonly onItemClick: MenuBarItemClickHandler | undefined;
  readonly itemClass: string | undefined;
  readonly resolvedItemStyle: ButtonProps["style"];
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

const DEFAULT_BAR_DARK_CLASS =
  "dark:bg-zinc-900 dark:text-zinc-100 dark:border-zinc-800";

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
    ...(handler ? { onClick: handler } : {}),
  };

  if (item.kind === "action" && item.accelerator) {
    return (
      <Button
        {...styleProps}
        data-menu-item={item.id}
        data-menu-kind="action"
        disabled={disabled}
      >
        <Row style={{ gap: 8, alignItems: "center" }}>
          <Text style={{ fontSize: 13 }}>{item.label}</Text>
          <Text style={{ fontSize: 11, color: "#71717a" }}>{item.accelerator}</Text>
        </Row>
      </Button>
    );
  }

  if (item.kind === "check") {
    const labelText = item.checked ? `✓ ${item.label}` : item.label;
    return (
      <Button
        {...styleProps}
        data-menu-item={item.id}
        data-menu-kind="check"
        data-menu-checked={item.checked}
        disabled={disabled}
      >
        {item.accelerator ? (
          <Row style={{ gap: 8, alignItems: "center" }}>
            <Text style={{ fontSize: 13 }}>{labelText}</Text>
            <Text style={{ fontSize: 11, color: "#71717a" }}>{item.accelerator}</Text>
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
  onItemClick,
  class: classAttr,
  className,
  style,
  itemClass,
  itemStyle,
}: MenuBarProps): DrakiElement {
  validateMenuBarConfig(config);

  const darkClass = getActiveStylePlugin() ? DEFAULT_BAR_DARK_CLASS : undefined;
  const mergedClasses = [classAttr, className, darkClass]
    .filter((value): value is string => typeof value === "string" && value.trim().length > 0)
    .join(" ");
  const resolvedBarClass = mergedClasses.length > 0 ? mergedClasses : undefined;
  const resolvedBarStyle =
    style ?? (classAttr || className ? undefined : DEFAULT_BAR_STYLE);
  const itemCtx: ItemRenderContext = {
    onItemClick,
    itemClass,
    resolvedItemStyle:
      itemStyle ?? (itemClass === undefined ? DEFAULT_ITEM_STYLE : undefined),
  };

  return (
    <Container
      data-menu-bar="true"
      darkStyle={DEFAULT_BAR_DARK_STYLE}
      {...(resolvedBarClass ? { class: resolvedBarClass } : {})}
      {...(resolvedBarStyle ? { style: resolvedBarStyle } : {})}
    >
      <Row style={{ gap: 4, alignItems: "center" }}>
        {config.items.map((item) => renderTopLevelItem(item, itemCtx))}
      </Row>
    </Container>
  );
}
