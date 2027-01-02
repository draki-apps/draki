import {
  StaticEvalError,
  pluginEffect,
  type LocalActionBinding,
  type StrInput,
} from "@draki/core";

const PLUGIN_NAME = "dnd";

function assertValidStaticContextId(value: StrInput | undefined, label: string): void {
  if (value === undefined || typeof value !== "string") return;
  if (value.trim().length === 0) {
    throw new StaticEvalError(`${label} contextId must not be empty when specified.`);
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

/**
 * Declarative runtime drag-and-drop state cleanup and diagnostic effects compiled via
 * `@draki/core`'s `pluginEffect("dnd", ...)` for `draki-plugin-dnd`.
 */
export const dnd = {
  /**
   * Cancels an active or pending drag in `contextId` (or across all registered DnD contexts
   * when `contextId` is omitted), emitting `DragCancelReason::Programmatic`.
   */
  cancel(contextId?: StrInput): LocalActionBinding {
    assertValidStaticContextId(contextId, "dnd.cancel(contextId)");
    return pluginEffect(PLUGIN_NAME, "cancel", contextId !== undefined ? [contextId] : []);
  },

  /**
   * Resets and removes `contextId` (or clears all registered DnD contexts when omitted),
   * cancelling any in-flight drag with `DragCancelReason::ContextReset` and cleaning up state.
   */
  reset(contextId?: StrInput): LocalActionBinding {
    assertValidStaticContextId(contextId, "dnd.reset(contextId)");
    return pluginEffect(PLUGIN_NAME, "reset", contextId !== undefined ? [contextId] : []);
  },

  /** Requests a `query_state_result` snapshot across all registered DnD contexts. */
  queryState(): LocalActionBinding {
    return pluginEffect(PLUGIN_NAME, "query_state", []);
  },
};
