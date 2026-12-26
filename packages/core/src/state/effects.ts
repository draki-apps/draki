import type { ContractActionFn } from "../contract.ts";
import type { StrInput } from "../ops.ts";
import { extractBinding } from "../proxy.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type CombinedActionBinding,
  type ContractActionBinding,
  type LocalActionBinding,
} from "../types.ts";
import { lowerEffectArg, makeAction, type StringSetter } from "./types.ts";

/**
 * Built-in native OS clipboard effects (compiled directly to `iced::clipboard`).
 */
export const clipboard = {
  write(value: StrInput): LocalActionBinding {
    return makeAction([
      {
        op: "clipboard_write",
        value: lowerEffectArg(value, "clipboard.write(value)"),
      },
    ]);
  },
  read(setter: StringSetter): LocalActionBinding {
    const binding = extractBinding(setter);
    if (binding?.kind === "local_setter" && binding.valueKind === "string") {
      return makeAction([
        {
          op: "clipboard_read",
          target_field: binding.field,
        },
      ]);
    }
    throw new StaticEvalError(
      `clipboard.read(setter) requires a string useUiState("") setter.`,
    );
  },
};

/**
 * Built-in native Iced widget focus & scroll operations (compiled to `iced::widget::operation`).
 */
export function focus(targetId: string): LocalActionBinding {
  if (typeof targetId !== "string" || targetId.trim().length === 0) {
    throw new StaticEvalError(`focus(id) requires a non-empty static widget id string.`);
  }
  return makeAction([{ op: "widget_focus", target_id: targetId.trim() }]);
}

export function focusNext(): LocalActionBinding {
  return makeAction([{ op: "widget_focus_next" }]);
}

export function focusPrevious(): LocalActionBinding {
  return makeAction([{ op: "widget_focus_previous" }]);
}

export function snapToEnd(targetId: string): LocalActionBinding {
  if (typeof targetId !== "string" || targetId.trim().length === 0) {
    throw new StaticEvalError(`snapToEnd(id) requires a non-empty static widget id string.`);
  }
  return makeAction([{ op: "widget_snap_to_end", target_id: targetId.trim() }]);
}

export type BatchableAction =
  | LocalActionBinding
  | ContractActionBinding
  | CombinedActionBinding
  | ContractActionFn<[]>;

/**
 * Combine multiple declarative state/contract actions into a single atomic Rust
 * message handler.
 * Example: `onClick={batch(actions.createFile(draft), setDraft.clear, setOpen(false))}`
 */
export function batch(...actions: readonly LocalActionBinding[]): LocalActionBinding;
export function batch(
  ...actions: readonly BatchableAction[]
): LocalActionBinding | CombinedActionBinding;
export function batch(
  ...actions: readonly BatchableAction[]
): LocalActionBinding | CombinedActionBinding {
  const flat: Array<ContractActionBinding | LocalActionBinding> = [];
  for (const act of actions) {
    const binding = extractBinding(act);
    if (binding?.kind === "local_action") {
      flat.push(binding);
    } else if (binding?.kind === "contract_action") {
      flat.push(binding);
    } else if (binding?.kind === "combined_action") {
      flat.push(...binding.actions);
    } else {
      throw new StaticEvalError(
        `batch(...) only accepts declarative state actions (useUiState), contract actions (actions.*), or nested batch(...) actions.`,
      );
    }
  }
  if (flat.length === 0) {
    throw new StaticEvalError(`batch() requires at least one state or contract action.`);
  }

  const coalesced: Array<ContractActionBinding | LocalActionBinding> = [];
  for (const item of flat) {
    if (item.kind === "local_action") {
      const prev = coalesced[coalesced.length - 1];
      if (prev?.kind === "local_action") {
        coalesced[coalesced.length - 1] = {
          kind: "local_action",
          ops: [...prev.ops, ...item.ops],
        };
      } else {
        coalesced.push({ kind: "local_action", ops: [...item.ops] });
      }
    } else {
      coalesced.push(item);
    }
  }

  if (coalesced.length === 1 && coalesced[0]!.kind === "local_action") {
    if (coalesced[0]!.ops.length === 0) {
      throw new StaticEvalError(`batch() requires at least one state action.`);
    }
    return makeAction(coalesced[0]!.ops);
  }

  const combined: CombinedActionBinding = {
    kind: "combined_action",
    actions: coalesced,
  };
  return Object.freeze({
    [DRAKI_BINDING_SYMBOL]: combined,
    ...combined,
  }) as unknown as CombinedActionBinding;
}
