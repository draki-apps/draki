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

export type LocalStructPrimitiveSchema =
  | "bool"
  | "int"
  | "float"
  | "string"
  | "string[]"
  | "string_list";

export type LocalStructFieldSchema =
  | LocalStructPrimitiveSchema
  | LocalStructSchemaDef
  | readonly [LocalStructSchemaDef];

export interface LocalStructSchemaDef {
  readonly [field: string]: LocalStructFieldSchema;
}

export type InferFieldFromSchema<F> =
  F extends "bool"
    ? boolean
    : F extends "int" | "float"
      ? number
      : F extends "string"
        ? string
        : F extends "string[]" | "string_list"
          ? string[]
          : F extends readonly [infer Item extends LocalStructSchemaDef]
            ? Array<InferStructFromSchema<Item>>
            : F extends LocalStructSchemaDef
              ? InferStructFromSchema<F>
              : never;

export type InferStructFromSchema<S extends LocalStructSchemaDef> = {
  -readonly [K in keyof S]: InferFieldFromSchema<S[K]>;
};

export interface UiStateOptions<S extends LocalStructSchemaDef = LocalStructSchemaDef> {
  readonly name?: string;
  readonly schema?: S;
}

export interface LocalStructRecord {
  readonly [key: string]: LocalStructFieldValue;
}

export type LocalStructFieldValue =
  | boolean
  | number
  | string
  | readonly string[]
  | LocalStructRecord
  | readonly LocalStructRecord[];

type PrevStructDepth = [never, 0, 1, 2, 3, 4, 5, 6];

export type LocalStructFieldConstraint<V, Depth extends number = 6> = [Depth] extends [never]
  ? never
  : [V] extends [boolean | number | string | readonly string[]]
    ? V
    : [V] extends [(...args: never[]) => unknown]
      ? never
      : [V] extends [readonly (infer Item extends object)[]]
        ? readonly LocalStructConstraint<Item, PrevStructDepth[Depth]>[]
        : [V] extends [object]
          ? LocalStructConstraint<V, PrevStructDepth[Depth]>
          : never;

export type LocalStructConstraint<T, Depth extends number = 6> = {
  readonly [K in keyof T]: LocalStructFieldConstraint<T[K], Depth>;
};

export type StructFieldExpr<V> = [V] extends [boolean]
  ? BoolExpr
  : [V] extends [number]
    ? NumExpr
    : [V] extends [string]
      ? StrExpr
      : [V] extends [readonly string[]]
        ? ListExpr<string>
        : [V] extends [(...args: never[]) => unknown]
          ? never
          : [V] extends [readonly (infer Item extends object)[]]
            ? ListExpr<StructStateProxy<Item>>
            : [V] extends [object]
              ? StructStateProxy<V>
              : never;

export type StructInputObject<T extends object> = {
  [K in keyof T]: StructFieldInput<T[K]>;
};

export type StructFieldInput<V> = [V] extends [boolean]
  ? BoolInput
  : [V] extends [number]
    ? NumInput
    : [V] extends [string]
      ? StrInput
      : [V] extends [readonly string[]]
        ? ListInput<string>
        : [V] extends [(...args: never[]) => unknown]
          ? never
          : [V] extends [readonly (infer Item extends object)[]]
            ? readonly StructInputObject<Item>[] | ListExpr<StructStateProxy<Item>>
            : [V] extends [object]
              ? StructInputObject<V> | StructStateProxy<V>
              : never;

export type StructFieldPath<T extends object, Depth extends number = 6> = [Depth] extends [never]
  ? never
  : {
      [K in keyof T & string]: [T[K]] extends [boolean | number | string | readonly unknown[]]
        ? K
        : [T[K]] extends [(...args: never[]) => unknown]
          ? never
          : [T[K]] extends [object]
            ? K | `${K}.${StructFieldPath<T[K], PrevStructDepth[Depth]>}`
            : K;
    }[keyof T & string];

export type StructFieldAtPath<T extends object, P extends string> =
  P extends `${infer Head}.${infer Rest}`
    ? Head extends keyof T
      ? T[Head] extends object
        ? StructFieldAtPath<T[Head], Rest>
        : never
      : never
    : P extends keyof T
      ? T[P]
      : never;

export type BoolFieldKeys<T extends object, Depth extends number = 6> = [Depth] extends [never]
  ? never
  : {
      [K in keyof T & string]: [T[K]] extends [boolean]
        ? K
        : [T[K]] extends [number | string | readonly unknown[] | ((...args: never[]) => unknown)]
          ? never
          : [T[K]] extends [object]
            ? `${K}.${BoolFieldKeys<T[K], PrevStructDepth[Depth]>}`
            : never;
    }[keyof T & string];

export type StructPatchInput<Item extends object> = {
  [P in StructFieldPath<Item>]?: StructFieldInput<StructFieldAtPath<Item, P>>;
};

export type StructStateProxy<T extends object> = {
  readonly [K in keyof T]: StructFieldExpr<T[K]>;
};

export interface StructSetter<T extends object> {
  setField<P extends StructFieldPath<T>>(
    field: P,
    value: StructFieldInput<StructFieldAtPath<T, P>>,
  ): LocalActionBinding;
  toggleField(field: BoolFieldKeys<T>): LocalActionBinding;
  set(value: StructInputObject<T> | StructStateProxy<T>): LocalActionBinding;
  readonly reset: LocalActionBinding;
}

export interface StructListSetter<Item extends object> {
  push(item: StructInputObject<Item>): LocalActionBinding;
  updateAt(index: NumInput, patch: StructPatchInput<Item>): LocalActionBinding;
  setFieldAt<P extends StructFieldPath<Item>>(
    index: NumInput,
    field: P,
    value: StructFieldInput<StructFieldAtPath<Item, P>>,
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
  if (typeof arg === "number") {
    if (!Number.isFinite(arg)) {
      throw new StaticEvalError(
        `Non-finite numeric argument (${String(arg)}) in ${label}: expected a finite number.`,
      );
    }
    return { kind: "number", value: arg };
  }
  if (typeof arg === "boolean") return { kind: "boolean", value: arg };
  const binding = extractBinding(arg);
  const stateBinding =
    binding?.kind === "state"
      ? binding
      : binding?.kind === "expr" && binding.expr.kind === "state"
        ? binding.expr
        : null;
  if (stateBinding && stateBinding.path.length === 1) {
    return {
      kind: "state",
      field: stateBinding.path[0]!,
      ...(stateBinding.source === "data" ? { source: "data" as const } : {}),
      ...(stateBinding.index_var ? { index_var: stateBinding.index_var } : {}),
      ...(stateBinding.key_expr ? { key_expr: stateBinding.key_expr } : {}),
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

const RUST_KEYWORDS = new Set([
  "abstract",
  "become",
  "box",
  "do",
  "final",
  "macro",
  "override",
  "priv",
  "try",
  "typeof",
  "unsized",
  "virtual",
  "yield",
  "as",
  "async",
  "await",
  "break",
  "const",
  "continue",
  "crate",
  "dyn",
  "else",
  "enum",
  "extern",
  "false",
  "fn",
  "for",
  "gen",
  "if",
  "impl",
  "in",
  "let",
  "loop",
  "match",
  "mod",
  "move",
  "mut",
  "pub",
  "ref",
  "return",
  "self",
  "static",
  "struct",
  "super",
  "trait",
  "true",
  "type",
  "unsafe",
  "use",
  "where",
  "while",
  "_",
]);

export function toSnakeFieldName(name: string): string {
  const snake = name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/[^A-Za-z0-9_]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .toLowerCase();
  if (!snake || !/^[a-z_][a-z0-9_]*$/.test(snake)) {
    throw new StaticEvalError(`Invalid useUiState field name "${name}".`);
  }
  if (RUST_KEYWORDS.has(snake)) {
    throw new StaticEvalError(
      `Invalid useUiState field name "${name}": "${snake}" is a reserved Rust keyword.`,
    );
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
