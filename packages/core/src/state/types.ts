import type { BoolInput, NumInput, StrInput } from "../ops.ts";
import { extractBinding } from "../proxy.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type EffectArgExpr,
  type LocalActionBinding,
  type LocalSetterBinding,
  type LocalStateOp,
} from "../types.ts";

export interface BoolSetter {
  (value: BoolInput): LocalActionBinding;
  readonly toggle: LocalActionBinding;
  readonly reset: LocalActionBinding;
}

export interface NumberSetter {
  (value: NumInput): LocalActionBinding;
  inc(by?: number): LocalActionBinding;
  dec(by?: number): LocalActionBinding;
  readonly reset: LocalActionBinding;
}

export interface StringSetter {
  (value: StrInput): LocalActionBinding;
  readonly clear: LocalActionBinding;
  readonly reset: LocalActionBinding;
  cycle(options: readonly string[]): LocalActionBinding;
  format(template: string): LocalSetterBinding;
}

export interface StringListSetter {
  push(value: StrInput): LocalActionBinding;
  removeAt(index: NumInput): LocalActionBinding;
  readonly clear: LocalActionBinding;
  readonly reset: LocalActionBinding;
}

export type StateSetter<T> = T extends boolean
  ? BoolSetter
  : T extends number
    ? NumberSetter
    : T extends string
      ? StringSetter
      : T extends readonly string[]
        ? StringListSetter
        : never;

export function lowerEffectArg(arg: unknown, label: string): EffectArgExpr {
  if (typeof arg === "string") return { kind: "string", value: arg };
  if (typeof arg === "number" && Number.isFinite(arg)) {
    return { kind: "number", value: arg };
  }
  if (typeof arg === "boolean") return { kind: "boolean", value: arg };
  const binding = extractBinding(arg);
  if (binding?.kind === "state" && binding.path.length === 1) {
    return {
      kind: "state",
      field: binding.path[0]!,
      ...(binding.index_var ? { index_var: binding.index_var } : {}),
    };
  }
  if (binding?.kind === "param") {
    return { kind: "param", name: binding.name };
  }
  if (binding?.kind === "route_pathname") {
    return { kind: "route_pathname" };
  }
  throw new StaticEvalError(
    `Unsupported argument in ${label}: expected string/number/boolean literal, useUiState() value, params.<name>, or route.pathname.`,
  );
}

export function toSnakeFieldName(name: string): string {
  const snake = name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/[^A-Za-z0-9_]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .toLowerCase();
  if (!snake || !/^[a-z_][a-z0-9_]*$/.test(snake)) {
    throw new StaticEvalError(`Invalid useUiState field name "${name}".`);
  }
  return snake;
}

export function makeAction(ops: LocalStateOp[]): LocalActionBinding {
  const binding: LocalActionBinding = { kind: "local_action", ops };
  return Object.freeze({
    [DRAKI_BINDING_SYMBOL]: binding,
    ...binding,
  }) as unknown as LocalActionBinding;
}

export function makeSetterBinding(binding: LocalSetterBinding): LocalSetterBinding {
  return Object.freeze({
    [DRAKI_BINDING_SYMBOL]: binding,
    ...binding,
  }) as unknown as LocalSetterBinding;
}
