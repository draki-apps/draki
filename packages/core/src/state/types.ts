import type {
  BoolExpr,
  BoolInput,
  ListExpr,
  ListInput,
  NumExpr,
  NumInput,
  StrExpr,
  StrInput,
} from "../ops.ts";
import { extractBinding } from "../proxy.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type EffectArgExpr,
  type LocalActionBinding,
  type LocalSetterBinding,
  type LocalStateOp,
} from "../types.ts";

export type LocalStructFieldValue = boolean | number | string | readonly string[];

export type LocalStructRecord = Readonly<Record<string, LocalStructFieldValue>>;

export type LocalStructConstraint<T> = {
  readonly [K in keyof T]: LocalStructFieldValue;
};

export type StructFieldExpr<V> = [V] extends [boolean]
  ? BoolExpr
  : [V] extends [number]
    ? NumExpr
    : [V] extends [string]
      ? StrExpr
      : [V] extends [readonly string[]]
        ? ListExpr<string>
        : never;

export type StructFieldInput<V> = [V] extends [boolean]
  ? BoolInput
  : [V] extends [number]
    ? NumInput
    : [V] extends [string]
      ? StrInput
      : [V] extends [readonly string[]]
        ? ListInput<string>
        : never;

export type BoolFieldKeys<T extends object> = {
  [K in keyof T & string]: [T[K]] extends [boolean] ? K : never;
}[keyof T & string];

export type StructStateProxy<T extends object> = {
  readonly [K in keyof T]: StructFieldExpr<T[K]>;
};

export interface StructSetter<T extends object> {
  setField<K extends keyof T & string>(
    field: K,
    value: StructFieldInput<T[K]>,
  ): LocalActionBinding;
  toggleField(field: BoolFieldKeys<T>): LocalActionBinding;
  readonly reset: LocalActionBinding;
}

export interface StructListSetter<Item extends object> {
  push(item: { [K in keyof Item]: StructFieldInput<Item[K]> }): LocalActionBinding;
  updateAt(
    index: NumInput,
    patch: Partial<{ [K in keyof Item]: StructFieldInput<Item[K]> }>,
  ): LocalActionBinding;
  toggleAt(index: NumInput, fieldName: BoolFieldKeys<Item>): LocalActionBinding;
  removeAt(index: NumInput): LocalActionBinding;
  readonly clear: LocalActionBinding;
  readonly reset: LocalActionBinding;
}

export type UiStateInitial =
  | boolean
  | number
  | string
  | readonly string[]
  | LocalStructRecord
  | readonly LocalStructRecord[]
  | object;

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

export type StateSetter<T> = [T] extends [boolean]
  ? BoolSetter
  : [T] extends [number]
    ? NumberSetter
    : [T] extends [string]
      ? StringSetter
      : [T] extends [readonly string[]]
        ? StringListSetter
        : [T] extends [readonly (infer Item extends object)[]]
          ? StructListSetter<Item>
          : [T] extends [object]
            ? StructSetter<T>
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
      ...(binding.key_expr ? { key_expr: binding.key_expr } : {}),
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
