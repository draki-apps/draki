import {
  StaticEvalError,
  pluginEffect,
  type BoolInput,
  type LocalActionBinding,
  type StrInput,
} from "@draki/core";

export type AnnouncementPoliteness = "polite" | "assertive";

const PLUGIN_NAME = "a11y";

function validateNonEmptyStaticString(value: StrInput, fnName: string, paramName: string): StrInput {
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (trimmed.length === 0) {
      throw new StaticEvalError(`${fnName}(${paramName}) requires a non-empty string.`);
    }
    return trimmed;
  }
  return value;
}

/**
 * Declarative accessibility plugin effects lowered to `draki-plugin-a11y` via `pluginEffect("a11y", ...)`.
 */
export const a11y = {
  announce(
    message: StrInput,
    politeness: AnnouncementPoliteness = "polite",
  ): LocalActionBinding {
    const validatedMsg = validateNonEmptyStaticString(message, "a11y.announce", "message");
    if (politeness !== "polite" && politeness !== "assertive") {
      throw new StaticEvalError(
        `a11y.announce(message, politeness) requires politeness "polite" or "assertive".`,
      );
    }
    return pluginEffect(PLUGIN_NAME, "announce", [validatedMsg, politeness]);
  },

  pushFocusTrap(id: StrInput): LocalActionBinding {
    const validatedId = validateNonEmptyStaticString(id, "a11y.pushFocusTrap", "id");
    return pluginEffect(PLUGIN_NAME, "push_trap", [validatedId]);
  },

  popFocusTrap(): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "pop_trap", []);
  },

  focusNode(id: StrInput): LocalActionBinding {
    const validatedId = validateNonEmptyStaticString(id, "a11y.focusNode", "id");
    return pluginEffect(PLUGIN_NAME, "focus", [validatedId]);
  },

  focusNext(): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "focus_next", []);
  },

  focusPrevious(): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "focus_prev", []);
  },

  setReducedMotion(enabled: BoolInput): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "set_reduced_motion", [enabled]);
  },

  setHighContrast(enabled: BoolInput): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "set_high_contrast", [enabled]);
  },
};
