import {
  StaticEvalError,
  batch,
  focus,
  focusNext as coreFocusNext,
  focusPrevious as coreFocusPrevious,
  pluginEffect,
  type BoolInput,
  type LocalActionBinding,
  type StrInput,
} from "@draki/core";

export type AnnouncementPoliteness = "polite" | "assertive";

const PLUGIN_NAME = "a11y";
const INVALID_STATIC_ID_PATTERN = /\s|#|[\u0000-\u001f\u007f]/;

function validateNonEmptyStaticString(
  value: StrInput,
  fnName: string,
  paramName: string,
): StrInput {
  if (typeof value === "string") {
    if (value.includes("\u0000")) {
      throw new StaticEvalError(`${fnName}(${paramName}) must not contain NUL control characters.`);
    }
    const trimmed = value.trim();
    if (trimmed.length === 0) {
      throw new StaticEvalError(`${fnName}(${paramName}) requires a non-empty string.`);
    }
    return trimmed;
  }
  return value;
}

function validateStaticA11yNodeId(
  value: StrInput,
  fnName: string,
  paramName: string,
): StrInput {
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (trimmed.length === 0) {
      throw new StaticEvalError(`${fnName}(${paramName}) requires a non-empty string.`);
    }
    if (
      INVALID_STATIC_ID_PATTERN.test(trimmed) ||
      trimmed.startsWith("{") ||
      trimmed.startsWith('"')
    ) {
      throw new StaticEvalError(
        `${fnName}(${paramName}) "${value}" must not contain whitespace, "#", control characters, or leading JSON delimiters.`,
      );
    }
    return trimmed;
  }
  return value;
}

export function normalizeTargetA11yId(
  rawId: string,
  callerLabel: string,
  tag?: string,
  prop?: string,
  allowHashPrefix = true,
): string {
  if (typeof rawId !== "string") {
    throw new StaticEvalError(
      `${callerLabel} requires a non-empty static target ID string.`,
      tag || prop ? { ...(tag ? { tag } : {}), ...(prop ? { prop } : {}) } : undefined,
    );
  }
  const trimmed = rawId.trim();
  const stripped = allowHashPrefix && trimmed.startsWith("#") ? trimmed.slice(1) : trimmed;
  if (
    stripped.length === 0 ||
    INVALID_STATIC_ID_PATTERN.test(stripped) ||
    stripped.startsWith("{") ||
    stripped.startsWith('"')
  ) {
    throw new StaticEvalError(
      `${callerLabel} requires a non-empty static ID without whitespace or control characters.`,
      tag || prop ? { ...(tag ? { tag } : {}), ...(prop ? { prop } : {}) } : undefined,
    );
  }
  return stripped;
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
    const validatedId = validateStaticA11yNodeId(id, "a11y.pushFocusTrap", "id");
    return pluginEffect(PLUGIN_NAME, "push_trap", [validatedId]);
  },

  popFocusTrap(): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "pop_trap", []);
  },

  focusNode(id: StrInput): LocalActionBinding {
    const validatedId = validateStaticA11yNodeId(id, "a11y.focusNode", "id");
    return pluginEffect(PLUGIN_NAME, "focus", [validatedId]);
  },

  /**
   * Moves both native widget focus and `draki-plugin-a11y` tree focus to `targetId`
   * (accepts `"main-content"` or `"#main-content"`).
   */
  focusTarget(targetId: string): LocalActionBinding {
    const cleanId = normalizeTargetA11yId(targetId, "a11y.focusTarget(targetId)");
    return batch(focus(cleanId), pluginEffect(PLUGIN_NAME, "focus", [cleanId]));
  },

  focusNext(): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "focus_next", []);
  },

  focusPrevious(): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "focus_prev", []);
  },

  /**
   * Advances both native widget focus order and the `draki-plugin-a11y` active focus trap / tree cursor.
   */
  cycleFocusNext(): LocalActionBinding {
    return batch(coreFocusNext(), pluginEffect(PLUGIN_NAME, "focus_next", []));
  },

  /**
   * Reverses both native widget focus order and the `draki-plugin-a11y` active focus trap / tree cursor.
   */
  cycleFocusPrevious(): LocalActionBinding {
    return batch(coreFocusPrevious(), pluginEffect(PLUGIN_NAME, "focus_prev", []));
  },

  setReducedMotion(enabled: BoolInput): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "set_reduced_motion", [enabled]);
  },

  setHighContrast(enabled: BoolInput): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "set_high_contrast", [enabled]);
  },
};
