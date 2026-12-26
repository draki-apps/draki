import {
  StaticEvalError,
  pluginEffect,
  type BoolInput,
  type LocalActionBinding,
  type NumInput,
  type StrInput,
} from "@draki/core";

export interface PopupPosition {
  readonly x: NumInput;
  readonly y: NumInput;
}

function assertValidStaticId(value: StrInput, label: string): void {
  if (typeof value !== "string") return;
  if (value.trim().length === 0) {
    throw new StaticEvalError(`${label} must not be empty.`);
  }
  if (
    value.trim() !== value ||
    value.includes("\n") ||
    value.includes("\r") ||
    value.startsWith("{")
  ) {
    throw new StaticEvalError(
      `${label} "${value}" must not have leading/trailing whitespace, newlines, or leading "{".`,
    );
  }
}

function assertNonEmptyIfStaticString(value: StrInput, label: string): void {
  if (typeof value === "string" && value.trim().length === 0) {
    throw new StaticEvalError(`${label} must not be empty.`);
  }
}

function assertFiniteIfStaticNumber(value: NumInput, label: string): void {
  if (typeof value === "number" && !Number.isFinite(value)) {
    throw new StaticEvalError(`${label} must be a finite number.`);
  }
}

/**
 * Declarative runtime menu effects compiled via `@draki/core`'s `pluginEffect("menu", ...)`.
 */
export const menu = {
  popup(menuId: StrInput, position?: PopupPosition): LocalActionBinding {
    assertValidStaticId(menuId, "menu.popup(menuId)");
    if (position) {
      assertFiniteIfStaticNumber(position.x, "menu.popup position.x");
      assertFiniteIfStaticNumber(position.y, "menu.popup position.y");
    }
    const args = position ? [menuId, position.x, position.y] : [menuId];
    return pluginEffect("menu", "popup", args);
  },

  trigger(itemId: StrInput): LocalActionBinding {
    assertValidStaticId(itemId, "menu.trigger(itemId)");
    return pluginEffect("menu", "trigger", [itemId]);
  },

  setEnabled(itemId: StrInput, enabled: BoolInput): LocalActionBinding {
    assertValidStaticId(itemId, "menu.setEnabled(itemId, enabled)");
    return pluginEffect("menu", "set_enabled", [itemId, enabled]);
  },

  setChecked(itemId: StrInput, checked: BoolInput): LocalActionBinding {
    assertValidStaticId(itemId, "menu.setChecked(itemId, checked)");
    return pluginEffect("menu", "set_checked", [itemId, checked]);
  },

  setLabel(itemId: StrInput, label: StrInput): LocalActionBinding {
    assertValidStaticId(itemId, "menu.setLabel(itemId, label) itemId");
    assertNonEmptyIfStaticString(label, "menu.setLabel(itemId, label) label");
    return pluginEffect("menu", "set_label", [itemId, label]);
  },
};
