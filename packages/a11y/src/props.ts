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
  | "radiogroup"
  | "textinput"
  | "textbox"
  | "searchbox"
  | "combobox"
  | "listbox"
  | "option"
  | "spinbutton"
  | "slider"
  | "progressbar"
  | "tablist"
  | "tab"
  | "tabpanel"
  | "toolbar"
  | "menu"
  | "menubar"
  | "menuitem"
  | "menuitemcheckbox"
  | "menuitemradio"
  | "list"
  | "listitem"
  | "tree"
  | "treeitem"
  | "table"
  | "heading"
  | "status"
  | "log"
  | "timer"
  | "marquee"
  | "feed"
  | "tooltip"
  | "separator"
  | "presentation"
  | "none"
  | "group"
  | "generic";

export type A11yLivePoliteness = "off" | "polite" | "assertive";

export type A11yCheckedInput = BoolInput | "mixed";

export interface A11yPropsSpec {
  role?: A11yRole | (string & {});
  label?: StrInput;
  description?: StrInput;
  labelledBy?: string;
  describedBy?: string;
  controls?: string;
  live?: A11yLivePoliteness;
  busy?: BoolInput;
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
  "data-a11y-labelledby"?: string;
  "data-a11y-describedby"?: string;
  "data-a11y-controls"?: string;
  "data-a11y-live"?: A11yLivePoliteness;
  "data-a11y-busy"?: BoolInput | string;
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
const VALID_ROLE_TOKEN_PATTERN = /^[a-z][a-z0-9_-]*$/;
const INVALID_ID_REF_PATTERN = /#|[\u0000-\u001f\u007f]/;
const MIN_I32_TAB_INDEX = -2147483648;
const MAX_I32_TAB_INDEX = 2147483647;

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

function normalizeIdRefList(
  raw: unknown,
  fieldLabel: string,
  propName: string,
): string {
  if (typeof raw !== "string" || raw.trim().length === 0) {
    throw new StaticEvalError(
      `a11yProps({ ${fieldLabel} }) requires a non-empty target ID string.`,
      { prop: propName },
    );
  }
  const normalized = raw.trim().split(/\s+/).join(" ");
  if (INVALID_ID_REF_PATTERN.test(normalized)) {
    throw new StaticEvalError(
      `a11yProps({ ${fieldLabel} }) must not contain "#" or control characters.`,
      { prop: propName },
    );
  }
  return normalized;
}

/**
 * Emits standardized `data-a11y-*` attributes compatible with every `@draki/core` primitive.
 * Fails fast at compile time with `StaticEvalError` on empty/malformed roles, blank static labels,
 * invalid heading levels, non-32-bit-integer tabIndex values, or invalid live politeness tokens.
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
    if (!VALID_ROLE_TOKEN_PATTERN.test(normalizedRole)) {
      throw new StaticEvalError(
        `a11yProps({ role }) expected a single valid WAI-ARIA role token, got "${spec.role}".`,
        { prop: "data-a11y-role" },
      );
    }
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

  if (spec.labelledBy !== undefined) {
    out["data-a11y-labelledby"] = normalizeIdRefList(
      spec.labelledBy,
      "labelledBy",
      "data-a11y-labelledby",
    );
  }

  if (spec.describedBy !== undefined) {
    out["data-a11y-describedby"] = normalizeIdRefList(
      spec.describedBy,
      "describedBy",
      "data-a11y-describedby",
    );
  }

  if (spec.controls !== undefined) {
    out["data-a11y-controls"] = normalizeIdRefList(
      spec.controls,
      "controls",
      "data-a11y-controls",
    );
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

  if (spec.busy !== undefined) {
    out["data-a11y-busy"] = normalizeBoolAttr(spec.busy);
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
    if (
      !Number.isInteger(spec.tabIndex) ||
      spec.tabIndex < MIN_I32_TAB_INDEX ||
      spec.tabIndex > MAX_I32_TAB_INDEX
    ) {
      throw new StaticEvalError(
        `a11yProps({ tabIndex }) must be a 32-bit signed finite integer, got ${String(spec.tabIndex)}.`,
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
