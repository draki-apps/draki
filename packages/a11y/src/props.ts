import {
  StaticEvalError,
  type BoolInput,
  type NumInput,
  type StrInput,
} from "@draki/core";

export type A11yRole =
  | "window"
  | "main"
  | "navigation"
  | "banner"
  | "complementary"
  | "contentinfo"
  | "region"
  | "dialog"
  | "alertdialog"
  | "alert"
  | "button"
  | "link"
  | "checkbox"
  | "switch"
  | "radio"
  | "textinput"
  | "textbox"
  | "slider"
  | "progressbar"
  | "tablist"
  | "tab"
  | "tabpanel"
  | "menu"
  | "menuitem"
  | "list"
  | "listitem"
  | "tree"
  | "treeitem"
  | "table"
  | "heading"
  | "status"
  | "tooltip"
  | "group"
  | "generic";

export type A11yLivePoliteness = "off" | "polite" | "assertive";

export type A11yCheckedInput = BoolInput | "mixed";

export interface A11yPropsSpec {
  role?: A11yRole | (string & {});
  label?: StrInput;
  description?: StrInput;
  live?: A11yLivePoliteness;
  expanded?: BoolInput;
  checked?: A11yCheckedInput;
  selected?: BoolInput;
  disabled?: BoolInput;
  invalid?: BoolInput;
  required?: BoolInput;
  hidden?: BoolInput;
  modal?: BoolInput;
  level?: number;
  tabIndex?: number;
}

export type A11yDataAttributes = Partial<
  Record<`data-${string}`, BoolInput | StrInput | NumInput | undefined>
> & {
  "data-a11y-role"?: string;
  "data-a11y-label"?: StrInput;
  "data-a11y-description"?: StrInput;
  "data-a11y-live"?: A11yLivePoliteness;
  "data-a11y-expanded"?: BoolInput | string;
  "data-a11y-checked"?: BoolInput | string;
  "data-a11y-selected"?: BoolInput | string;
  "data-a11y-disabled"?: BoolInput | string;
  "data-a11y-invalid"?: BoolInput | string;
  "data-a11y-required"?: BoolInput | string;
  "data-a11y-hidden"?: BoolInput | string;
  "data-a11y-modal"?: BoolInput | string;
  "data-a11y-level"?: string;
  "data-a11y-tabindex"?: string;
};

const VALID_LIVE_VALUES = new Set<string>(["off", "polite", "assertive"]);

function normalizeBoolAttr(value: BoolInput): BoolInput | string {
  return typeof value === "boolean" ? String(value) : value;
}

function attachAuditableBool(
  out: A11yDataAttributes,
  attrName: "hidden" | "modal" | "disabled",
  value: BoolInput,
): void {
  out[`data-a11y-${attrName}`] = normalizeBoolAttr(value);
  if (value === false) {
    out[`data-a11y-${attrName}-false`] = true;
  } else if (typeof value !== "boolean") {
    out[`data-a11y-${attrName}-dynamic`] = true;
  }
}

/**
 * Emits standardized `data-a11y-*` attributes compatible with every `@draki/core` primitive.
 * Fails fast at compile time with `StaticEvalError` on empty roles, blank static labels,
 * invalid heading levels, non-integer tabIndex values, or invalid live politeness tokens.
 */
export function a11yProps(spec: A11yPropsSpec): A11yDataAttributes {
  const out: A11yDataAttributes = {};

  if (spec.role !== undefined) {
    if (typeof spec.role !== "string" || spec.role.trim().length === 0) {
      throw new StaticEvalError(
        `a11yProps({ role }) requires a non-empty WAI-ARIA role string.`,
        { prop: "data-a11y-role" },
      );
    }
    const normalizedRole = spec.role.trim().toLowerCase();
    out["data-a11y-role"] = normalizedRole;
    if (/^[a-z0-9-]+$/.test(normalizedRole)) {
      out[`data-a11y-role-${normalizedRole}`] = true;
    }
  }

  if (spec.label !== undefined) {
    if (typeof spec.label === "string") {
      const trimmed = spec.label.trim();
      if (trimmed.length === 0) {
        throw new StaticEvalError(
          `a11yProps({ label }) requires a non-empty accessible label string.`,
          { prop: "data-a11y-label" },
        );
      }
      out["data-a11y-label"] = trimmed;
    } else {
      out["data-a11y-label"] = spec.label;
    }
  }

  if (spec.description !== undefined) {
    if (typeof spec.description === "string") {
      const trimmed = spec.description.trim();
      if (trimmed.length === 0) {
        throw new StaticEvalError(
          `a11yProps({ description }) must not be an empty string.`,
          { prop: "data-a11y-description" },
        );
      }
      out["data-a11y-description"] = trimmed;
    } else {
      out["data-a11y-description"] = spec.description;
    }
  }

  if (spec.live !== undefined) {
    if (typeof spec.live !== "string" || !VALID_LIVE_VALUES.has(spec.live)) {
      throw new StaticEvalError(
        `a11yProps({ live }) must be "off", "polite", or "assertive".`,
        { prop: "data-a11y-live" },
      );
    }
    out["data-a11y-live"] = spec.live;
  }

  if (spec.expanded !== undefined) {
    out["data-a11y-expanded"] = normalizeBoolAttr(spec.expanded);
  }

  if (spec.checked !== undefined) {
    if (typeof spec.checked === "string") {
      if (spec.checked !== "mixed") {
        throw new StaticEvalError(
          `a11yProps({ checked }) string value must be "mixed", got "${spec.checked}".`,
          { prop: "data-a11y-checked" },
        );
      }
      out["data-a11y-checked"] = "mixed";
    } else {
      out["data-a11y-checked"] = normalizeBoolAttr(spec.checked);
    }
  }

  if (spec.selected !== undefined) {
    out["data-a11y-selected"] = normalizeBoolAttr(spec.selected);
  }

  if (spec.disabled !== undefined) {
    attachAuditableBool(out, "disabled", spec.disabled);
  }

  if (spec.invalid !== undefined) {
    out["data-a11y-invalid"] = normalizeBoolAttr(spec.invalid);
  }

  if (spec.required !== undefined) {
    out["data-a11y-required"] = normalizeBoolAttr(spec.required);
  }

  if (spec.hidden !== undefined) {
    attachAuditableBool(out, "hidden", spec.hidden);
  }

  if (spec.modal !== undefined) {
    attachAuditableBool(out, "modal", spec.modal);
  }

  if (spec.level !== undefined) {
    if (!Number.isInteger(spec.level) || spec.level < 1 || spec.level > 6) {
      throw new StaticEvalError(
        `a11yProps({ level }) must be an integer between 1 and 6, got ${String(spec.level)}.`,
        { prop: "data-a11y-level" },
      );
    }
    out["data-a11y-level"] = String(spec.level);
    out[`data-a11y-level-${spec.level}`] = true;
  }

  if (spec.tabIndex !== undefined) {
    if (!Number.isInteger(spec.tabIndex)) {
      throw new StaticEvalError(
        `a11yProps({ tabIndex }) must be a finite integer, got ${String(spec.tabIndex)}.`,
        { prop: "data-a11y-tabindex" },
      );
    }
    out["data-a11y-tabindex"] = String(spec.tabIndex);
    if (spec.tabIndex < 0) {
      out["data-a11y-tabindex-negative"] = true;
    } else {
      out["data-a11y-tabindex-focusable"] = true;
    }
  }

  return out;
}
