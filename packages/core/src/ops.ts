import { isRawComponentNode, isRawFragment, isRawHNode } from "./guard/source_guard.ts";
import { getComponentStackSnapshot } from "./jsx-runtime.ts";
import { extractBinding } from "./proxy.ts";
import { getEvalSession } from "./session.ts";
import { isReactElementLike, tryLowerReactIconElement } from "./svg.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  DRAKI_HNODE_SYMBOL,
  type IrExpr,
  type PrimitiveSpec,
  type RawComponentNode,
  type RawFragment,
  type RawHNode,
  type DrakiBinding,
  type DrakiChild,
} from "./types.ts";

export const DRAKI_EXPR_KIND_SYMBOL = Symbol.for("draki.expr-kind");
export const DRAKI_LIST_ELEM_KIND_SYMBOL = Symbol.for("draki.list-elem-kind");
export const DRAKI_STRUCT_SCHEMA_SYMBOL = Symbol.for("draki.struct-schema");
const DRAKI_OPTION_ELEM_KIND_SYMBOL = Symbol.for("draki.option-elem-kind");

export type StructFieldKind =
  | "str"
  | "num"
  | "bool"
  | "list_str"
  | "list_num"
  | "list_bool"
  | "raw"
  | { struct: StructSchema; fieldNames?: Readonly<Record<string, string>> }
  | { listStruct: StructSchema; fieldNames?: Readonly<Record<string, string>> };

export type StructSchema = Readonly<Record<string, StructFieldKind>>;

export type ListElemKind =
  | "str"
  | "num"
  | "bool"
  | { struct: StructSchema; fieldNames?: Readonly<Record<string, string>> };
export type ExprSource = DrakiBinding | IrExpr;

export type BoolInput = boolean | BoolExpr;
export type StrInput<T extends string = string> = T | StrExpr<T> | StrExpr<string>;
export type NumInput = number | NumExpr;
export type ListInput<T> = readonly T[] | ListExpr<T>;

export type ExprOf<T> = [T] extends [boolean]
  ? BoolExpr
  : [T] extends [string]
    ? StrExpr<T>
    : [T] extends [number]
      ? NumExpr
      : [T] extends [readonly (infer U)[]]
        ? ListExpr<U>
        : [T] extends [BoolExpr | StrExpr<any> | NumExpr | ListExpr<any> | OptionExpr<any>]
          ? T
          : T extends object
            ? { readonly [K in keyof T]: ExprOf<T[K]> }
            : StrExpr;

export type UnwrapExpr<E> = E extends BoolExpr | boolean
  ? boolean
  : E extends NumExpr | number
    ? number
    : E extends StrExpr<infer S>
      ? S
      : E extends string
        ? string
        : string;

export interface BoolExpr {
  readonly [DRAKI_BINDING_SYMBOL]: DrakiBinding;
  readonly [DRAKI_EXPR_KIND_SYMBOL]: "bool";
  not(): BoolExpr;
  and(other: BoolInput): BoolExpr;
  or(other: BoolInput): BoolExpr;
  select(whenTrue: StrInput, whenFalse: StrInput): StrExpr;
  branch(whenTrue: DrakiChild, whenFalse?: DrakiChild): RawHNode | null;
}

export interface StrExpr<T extends string = string> {
  readonly [DRAKI_BINDING_SYMBOL]: DrakiBinding;
  readonly [DRAKI_EXPR_KIND_SYMBOL]: "str";
  readonly __strBrand?: T;
  eq(other: StrInput<T>): BoolExpr;
  ne(other: StrInput<T>): BoolExpr;
  contains(needle: StrInput): BoolExpr;
  containsCi(needle: StrInput): BoolExpr;
  toLower(): StrExpr;
  toUpper(): StrExpr;
  trim(): StrExpr;
  isEmpty(): BoolExpr;
  len(): NumExpr;
  concat(other: StrInput): StrExpr;
}

export interface NumExpr {
  readonly [DRAKI_BINDING_SYMBOL]: DrakiBinding;
  readonly [DRAKI_EXPR_KIND_SYMBOL]: "num";
  eq(other: NumInput): BoolExpr;
  ne(other: NumInput): BoolExpr;
  gt(other: NumInput): BoolExpr;
  gte(other: NumInput): BoolExpr;
  lt(other: NumInput): BoolExpr;
  lte(other: NumInput): BoolExpr;
  add(other: NumInput): NumExpr;
  sub(other: NumInput): NumExpr;
  mul(other: NumInput): NumExpr;
  div(other: NumInput): NumExpr;
  rem(other: NumInput): NumExpr;
  format(suffix?: StrInput): StrExpr;
  wrapText(prefix: StrInput, suffix: StrInput): StrExpr;
}

export interface ListEachOptions<T = string> {
  key?: (item: ExprOf<T>, idx: NumExpr) => StrInput | NumInput;
}

export interface ListExpr<T = string> {
  readonly [DRAKI_BINDING_SYMBOL]: DrakiBinding;
  readonly [DRAKI_EXPR_KIND_SYMBOL]: "list";
  readonly __listBrand?: T;
  filter(pred: (item: ExprOf<T>) => BoolInput): ListExpr<T>;
  map<R extends BoolInput | StrInput | NumInput>(
    fn: (item: ExprOf<T>) => R,
  ): ListExpr<UnwrapExpr<R>>;
  find(pred: (item: ExprOf<T>) => BoolInput): OptionExpr<T>;
  any(pred: (item: ExprOf<T>) => BoolInput): BoolExpr;
  all(pred: (item: ExprOf<T>) => BoolInput): BoolExpr;
  count(pred: (item: ExprOf<T>) => BoolInput): NumExpr;
  reverse(): ListExpr<T>;
  len(): NumExpr;
  isEmpty(): BoolExpr;
  get(idx: NumInput): OptionExpr<T>;
  each(
    render: (item: ExprOf<T>, idx: NumExpr) => RawHNode | RawFragment | RawComponentNode,
    options?: ListEachOptions<T>,
  ): RawHNode;
}

type OptionFallback<T> = [T] extends [number]
  ? NumInput
  : [T] extends [boolean]
    ? BoolInput
    : StrInput;

type OptionUnwrap<T> = [T] extends [number]
  ? NumExpr
  : [T] extends [boolean]
    ? BoolExpr
    : StrExpr;

export interface OptionExpr<T = string> {
  readonly [DRAKI_BINDING_SYMBOL]: DrakiBinding;
  readonly [DRAKI_EXPR_KIND_SYMBOL]: "option";
  readonly __optionBrand?: T;
  isSome(): BoolExpr;
  isNone(): BoolExpr;
  unwrapOr(fallback: OptionFallback<T>): OptionUnwrap<T>;
  eq(other: [T] extends [number] ? NumInput : [T] extends [boolean] ? BoolInput : StrInput): BoolExpr;
}

const SHOW_SPEC: PrimitiveSpec = { tag: "Show", allowedProps: new Set(["when", "fallback"]) };
const FOR_SPEC: PrimitiveSpec = { tag: "For", allowedProps: new Set(["each", "key"]) };
const PURE_ASCII_RE = /^[\x00-\x7f]*$/;
const DIRECT_BINDINGS = new Set([
  "param",
  "route_pathname",
  "route_hash",
  "route_query",
  "route_query_has",
  "route_is",
  "route_starts_with",
  "route_can_go_back",
  "route_can_go_forward",
  "route_is_loading",
  "route_has_error",
  "route_error_message",
  "theme_is_dark",
  "theme_is_light",
  "theme_is_system",
  "theme_name",
]);

const nextLambdaVar = () => `__u${getEvalSession().lambdaVarCounter++}`;
export function resetLambdaVarCounter(): void {
  getEvalSession().lambdaVarCounter = 0;
}
const isEmptyBranch = (v: unknown) => v === null || v === undefined || v === false;

function makeRawNode(
  tag: string,
  spec: PrimitiveSpec,
  rawProps: Record<string, unknown>,
  rawChildren: unknown[],
): RawHNode {
  const stack = getComponentStackSnapshot();
  return {
    [DRAKI_HNODE_SYMBOL]: true,
    tag,
    spec,
    rawProps,
    rawChildren,
    ...(stack.length > 0 ? { debug: { componentStack: stack } } : {}),
  };
}

function toSingleFallbackNode(val: unknown): RawHNode | RawComponentNode {
  if (isRawHNode(val) || isRawComponentNode(val)) return val;
  if (isReactElementLike(val)) {
    const lowered = tryLowerReactIconElement(val);
    if (lowered) return lowered;
  }
  if (isRawFragment(val)) {
    const nonEmpty = val.children.filter((c) => !isEmptyBranch(c));
    if (nonEmpty.length === 1) return toSingleFallbackNode(nonEmpty[0]);
  }
  throw new StaticEvalError(
    `BoolExpr.branch() fallback must evaluate to a single widget node (or null/undefined/false). Wrap multiple nodes in a <Column> or <Container>.`,
  );
}

function normalizeBinding(src: ExprSource): DrakiBinding {
  if (src.kind === "expr" || src.kind === "state") return src;
  if (src.kind === "loop_item") {
    return "varName" in src ? src : { kind: "loop_item", varName: src.var_name, path: src.path };
  }
  if (src.kind === "loop_index") {
    return "varName" in src ? src : { kind: "loop_index", varName: src.var_name };
  }
  if (DIRECT_BINDINGS.has(src.kind)) return src as DrakiBinding;
  return { kind: "expr", expr: src as IrExpr };
}

function attachCoercionGuard<T extends object>(obj: T, label: string): T {
  const fail = () => {
    throw new StaticEvalError(
      `Illegal compile-time JS coercion on symbolic ${label} expression. Use fluent methods (.eq(), .and(), .select(), .format(), .concat()) or pass directly to JSX.`,
    );
  };
  Object.defineProperties(obj, {
    [Symbol.toPrimitive]: { value: fail, enumerable: false },
    valueOf: { value: fail, enumerable: false },
    toString: { value: fail, enumerable: false },
  });
  return Object.freeze(obj);
}

function opCall(op: string, args: readonly unknown[], isList?: boolean): IrExpr {
  return {
    kind: "op_call",
    op,
    args: args.map((a) => toIrExpr(a)),
    ...(isList ? { is_list: true } : {}),
  };
}

export function toIrExpr(value: unknown): IrExpr {
  if (typeof value === "boolean") return { kind: "literal_bool", value };
  if (typeof value === "number") {
    if (!Number.isFinite(value)) {
      throw new StaticEvalError(
        `Non-finite numeric value (${String(value)}) cannot be used in a symbolic expression.`,
      );
    }
    return { kind: "literal_number", value };
  }
  if (typeof value === "string") return { kind: "literal_string", value };
  if (Array.isArray(value) && value.every((v) => typeof v === "string")) {
    return { kind: "literal_string_list", values: [...value] };
  }

  const binding = extractBinding(value);
  if (!binding) {
    throw new StaticEvalError(
      `Unsupported operand in symbolic expression: expected literal or symbolic state/route/theme/param value.`,
    );
  }
  switch (binding.kind) {
    case "expr":
      return binding.expr;
    case "state":
      return {
        kind: "state",
        path: binding.path,
        ...(binding.source ? { source: binding.source } : {}),
        ...(binding.index_var ? { index_var: binding.index_var } : {}),
        ...(binding.key_expr ? { key_expr: binding.key_expr } : {}),
      };
    case "loop_item":
      return { kind: "loop_item", var_name: binding.varName, path: binding.path };
    case "loop_index":
      return { kind: "loop_index", var_name: binding.varName };
    case "param":
      return { kind: "param", name: binding.name };
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_query_has":
    case "route_is":
    case "route_starts_with":
    case "route_can_go_back":
    case "route_can_go_forward":
    case "route_is_loading":
    case "route_has_error":
    case "route_error_message":
    case "theme_is_dark":
    case "theme_is_light":
    case "theme_is_system":
    case "theme_name":
      return binding;
    default:
      throw new StaticEvalError(
        `Binding kind "${binding.kind}" cannot be used inside a symbolic expression.`,
      );
  }
}

function extendStructSourcePath(src: ExprSource, field: string): ExprSource {
  if (src.kind === "op_var") {
    return { kind: "op_var", name: src.name, path: [...(src.path ?? []), field] };
  }
  if (src.kind === "loop_item") {
    const varName = "varName" in src ? src.varName : src.var_name;
    return { kind: "loop_item", varName, path: [...src.path, field] };
  }
  if (src.kind === "state") {
    return {
      kind: "state",
      path: [...src.path, field],
      ...(src.source ? { source: src.source } : {}),
      ...(src.index_var ? { index_var: src.index_var } : {}),
      ...(src.key_expr ? { key_expr: src.key_expr } : {}),
    };
  }
  if (src.kind === "expr") {
    return extendStructSourcePath(src.expr, field);
  }
  throw new StaticEvalError(
    `Cannot access struct field ".${field}" on expression kind "${src.kind}".`,
  );
}

function wrapStructField(childSrc: ExprSource, fieldKind?: StructFieldKind): unknown {
  if (fieldKind === "bool") return makeBoolExpr(childSrc);
  if (fieldKind === "num") return makeNumExpr(childSrc);
  if (fieldKind === "str") return makeStrExpr(childSrc);
  if (fieldKind === "list_str") return makeListExpr(childSrc, "str");
  if (fieldKind === "list_num") return makeListExpr(childSrc, "num");
  if (fieldKind === "list_bool") return makeListExpr(childSrc, "bool");
  if (fieldKind && typeof fieldKind === "object") {
    if ("struct" in fieldKind) {
      return makeStructExpr(childSrc, fieldKind.struct, fieldKind.fieldNames);
    }
    if ("listStruct" in fieldKind) {
      return makeListExpr(childSrc, {
        struct: fieldKind.listStruct,
        ...(fieldKind.fieldNames ? { fieldNames: fieldKind.fieldNames } : {}),
      });
    }
  }
  return Object.freeze({
    [DRAKI_BINDING_SYMBOL]: normalizeBinding(childSrc),
  });
}

export function makeStructExpr<T extends object = Record<string, unknown>>(
  source: ExprSource,
  schema: StructSchema,
  fieldNames?: Readonly<Record<string, string>>,
): T {
  const binding = normalizeBinding(source);
  const schemaKeys = new Set(Object.keys(schema));
  return new Proxy(Object.create(null), {
    get(_target, prop) {
      if (prop === DRAKI_BINDING_SYMBOL) return binding;
      if (prop === DRAKI_EXPR_KIND_SYMBOL) return "struct";
      if (prop === DRAKI_STRUCT_SCHEMA_SYMBOL) return { schema, fieldNames };
      if (prop === Symbol.toPrimitive || prop === "valueOf" || prop === "toString") {
        return () => {
          throw new StaticEvalError(
            `Illegal compile-time JS coercion on symbolic StructExpr. Access a concrete struct field (e.g. item.title) instead.`,
          );
        };
      }
      if (prop === Symbol.iterator) {
        throw new StaticEvalError(
          `Cannot iterate symbolic struct during compile-time evaluation. Access a concrete field instead.`,
        );
      }
      if (prop === "then" || typeof prop === "symbol") return undefined;
      const name = String(prop);
      if (schemaKeys.size > 0 && !schemaKeys.has(name) && !(fieldNames && name in fieldNames)) {
        throw new StaticEvalError(
          `Unknown struct field ".${name}". Expected one of: ${[...schemaKeys].join(", ")}.`,
        );
      }
      const resolvedField = fieldNames?.[name] ?? name;
      const childSrc = extendStructSourcePath(source, resolvedField);
      return wrapStructField(childSrc, schema[name]);
    },
    set(_target, prop) {
      throw new StaticEvalError(
        `Cannot mutate symbolic struct field ".${String(prop)}" during view evaluation.`,
      );
    },
    has() {
      throw new StaticEvalError(
        `Cannot use 'in' on symbolic struct during compile-time evaluation.`,
      );
    },
  }) as T;
}

export const makeStructProxy = makeStructExpr;

export function getListElemKind(value: unknown): ListElemKind | undefined {
  if ((typeof value !== "object" && typeof value !== "function") || value === null) {
    return undefined;
  }
  return (value as Record<symbol, unknown>)[DRAKI_LIST_ELEM_KIND_SYMBOL] as
    | ListElemKind
    | undefined;
}

export function makeElemExpr(src: ExprSource, elemKind: ListElemKind): unknown {
  if (elemKind === "bool") return makeBoolExpr(src);
  if (elemKind === "num") return makeNumExpr(src);
  if (typeof elemKind === "object" && "struct" in elemKind) {
    return makeStructExpr(src, elemKind.struct, elemKind.fieldNames);
  }
  return makeStrExpr(src);
}

function inferElemKind(value: unknown): ListElemKind {
  if (typeof value === "boolean") return "bool";
  if (typeof value === "number") return "num";
  if (typeof value === "object" && value !== null) {
    const rec = value as Record<symbol, unknown>;
    const k = rec[DRAKI_EXPR_KIND_SYMBOL];
    if (k === "bool" || k === "num" || k === "str") return k;
    if (k === "struct") {
      const payload = rec[DRAKI_STRUCT_SCHEMA_SYMBOL] as
        | { schema?: StructSchema; fieldNames?: Readonly<Record<string, string>> }
        | undefined;
      if (payload?.schema) {
        return {
          struct: payload.schema,
          ...(payload.fieldNames ? { fieldNames: payload.fieldNames } : {}),
        };
      }
    }
    if (k === "list") {
      const elem = rec[DRAKI_LIST_ELEM_KIND_SYMBOL];
      if (elem === "str" || elem === "num" || elem === "bool" || (typeof elem === "object" && elem !== null)) {
        return elem as ListElemKind;
      }
    }
  }
  return "str";
}

function optionElemKind(elemKind: ListElemKind): "str" | "num" | "bool" {
  return elemKind === "num" || elemKind === "bool" ? elemKind : "str";
}

export function makeBoolExpr(source: ExprSource): BoolExpr {
  const binding = normalizeBinding(source);
  const self: BoolExpr = {
    [DRAKI_BINDING_SYMBOL]: binding,
    [DRAKI_EXPR_KIND_SYMBOL]: "bool",
    not() {
      const selfIr = toIrExpr(self);
      if (selfIr.kind === "literal_bool") {
        return makeBoolExpr({ kind: "literal_bool", value: !selfIr.value });
      }
      if (selfIr.kind === "op_call" && selfIr.op === "not" && selfIr.args.length === 1) {
        return makeBoolExpr(selfIr.args[0]!);
      }
      return makeBoolExpr({ kind: "op_call", op: "not", args: [selfIr] });
    },
    and(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_bool") {
        return selfIr.value
          ? makeBoolExpr(otherIr)
          : makeBoolExpr({ kind: "literal_bool", value: false });
      }
      if (otherIr.kind === "literal_bool") {
        return otherIr.value ? self : makeBoolExpr({ kind: "literal_bool", value: false });
      }
      return makeBoolExpr({ kind: "op_call", op: "and", args: [selfIr, otherIr] });
    },
    or(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_bool") {
        return selfIr.value
          ? makeBoolExpr({ kind: "literal_bool", value: true })
          : makeBoolExpr(otherIr);
      }
      if (otherIr.kind === "literal_bool") {
        return otherIr.value ? makeBoolExpr({ kind: "literal_bool", value: true }) : self;
      }
      return makeBoolExpr({ kind: "op_call", op: "or", args: [selfIr, otherIr] });
    },
    select(whenTrue, whenFalse) {
      const selfIr = toIrExpr(self);
      const trueIr = toIrExpr(whenTrue);
      const falseIr = toIrExpr(whenFalse);
      if (selfIr.kind === "literal_bool") {
        return makeStrExpr(selfIr.value ? trueIr : falseIr);
      }
      return makeStrExpr({ kind: "op_call", op: "select_str", args: [selfIr, trueIr, falseIr] });
    },
    branch(whenTrue, whenFalse) {
      const trueEmpty = isEmptyBranch(whenTrue);
      const falseEmpty = isEmptyBranch(whenFalse);
      if (trueEmpty && falseEmpty) return null;
      const validatedFallback = falseEmpty ? undefined : toSingleFallbackNode(whenFalse);

      const selfIr = toIrExpr(self);
      if (selfIr.kind === "literal_bool") {
        if (selfIr.value) {
          if (trueEmpty) return null;
          if (isRawHNode(whenTrue)) return whenTrue;
          return makeRawNode(
            "Show",
            SHOW_SPEC,
            { when: true },
            Array.isArray(whenTrue) ? whenTrue : [whenTrue],
          );
        }
        if (falseEmpty) return null;
        if (validatedFallback && isRawHNode(validatedFallback)) return validatedFallback;
        return makeRawNode("Show", SHOW_SPEC, { when: true }, [validatedFallback]);
      }

      if (falseEmpty) {
        return makeRawNode("Show", SHOW_SPEC, { when: self }, Array.isArray(whenTrue) ? whenTrue : [whenTrue]);
      }
      if (trueEmpty) {
        return makeRawNode("Show", SHOW_SPEC, { when: self.not() }, Array.isArray(whenFalse) ? whenFalse : [whenFalse]);
      }
      return makeRawNode(
        "Show",
        SHOW_SPEC,
        { when: self, fallback: validatedFallback },
        Array.isArray(whenTrue) ? whenTrue : [whenTrue],
      );
    },
  };
  return attachCoercionGuard(self, "BoolExpr");
}

export function makeStrExpr<T extends string = string>(source: ExprSource): StrExpr<T> {
  const binding = normalizeBinding(source);
  const self: StrExpr<T> = {
    [DRAKI_BINDING_SYMBOL]: binding,
    [DRAKI_EXPR_KIND_SYMBOL]: "str",
    eq(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_string" && otherIr.kind === "literal_string") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value === otherIr.value });
      }
      return makeBoolExpr({ kind: "op_call", op: "str_eq", args: [selfIr, otherIr] });
    },
    ne(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_string" && otherIr.kind === "literal_string") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value !== otherIr.value });
      }
      return makeBoolExpr({ kind: "op_call", op: "str_ne", args: [selfIr, otherIr] });
    },
    contains(needle) {
      const selfIr = toIrExpr(self);
      const needleIr = toIrExpr(needle);
      if (needleIr.kind === "literal_string" && needleIr.value.length === 0) {
        return makeBoolExpr({ kind: "literal_bool", value: true });
      }
      if (selfIr.kind === "literal_string" && needleIr.kind === "literal_string") {
        return makeBoolExpr({
          kind: "literal_bool",
          value: selfIr.value.includes(needleIr.value),
        });
      }
      return makeBoolExpr({ kind: "op_call", op: "str_contains", args: [selfIr, needleIr] });
    },
    containsCi(needle) {
      const selfIr = toIrExpr(self);
      const needleIr = toIrExpr(needle);
      if (needleIr.kind === "literal_string" && needleIr.value.length === 0) {
        return makeBoolExpr({ kind: "literal_bool", value: true });
      }
      if (selfIr.kind === "literal_string" && needleIr.kind === "literal_string") {
        return makeBoolExpr({
          kind: "literal_bool",
          value: selfIr.value.toLowerCase().includes(needleIr.value.toLowerCase()),
        });
      }
      return makeBoolExpr({ kind: "op_call", op: "str_contains_ci", args: [selfIr, needleIr] });
    },
    toLower() {
      const selfIr = toIrExpr(self);
      if (selfIr.kind === "literal_string") {
        return makeStrExpr({ kind: "literal_string", value: selfIr.value.toLowerCase() });
      }
      return makeStrExpr({ kind: "op_call", op: "str_to_lower", args: [selfIr] });
    },
    toUpper() {
      const selfIr = toIrExpr(self);
      if (selfIr.kind === "literal_string") {
        return makeStrExpr({ kind: "literal_string", value: selfIr.value.toUpperCase() });
      }
      return makeStrExpr({ kind: "op_call", op: "str_to_upper", args: [selfIr] });
    },
    trim() {
      const selfIr = toIrExpr(self);
      if (selfIr.kind === "literal_string") {
        return makeStrExpr({ kind: "literal_string", value: selfIr.value.trim() });
      }
      return makeStrExpr({ kind: "op_call", op: "str_trim", args: [selfIr] });
    },
    isEmpty() {
      const selfIr = toIrExpr(self);
      if (selfIr.kind === "literal_string") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value.length === 0 });
      }
      return makeBoolExpr({ kind: "op_call", op: "str_is_empty", args: [selfIr] });
    },
    len() {
      const selfIr = toIrExpr(self);
      if (selfIr.kind === "literal_string" && PURE_ASCII_RE.test(selfIr.value)) {
        return makeNumExpr({ kind: "literal_number", value: selfIr.value.length });
      }
      return makeNumExpr({ kind: "op_call", op: "str_len", args: [selfIr] });
    },
    concat(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_string" && otherIr.kind === "literal_string") {
        return makeStrExpr({ kind: "literal_string", value: selfIr.value + otherIr.value });
      }
      if (otherIr.kind === "literal_string" && otherIr.value.length === 0) {
        return self as unknown as StrExpr;
      }
      if (selfIr.kind === "literal_string" && selfIr.value.length === 0) {
        return makeStrExpr(otherIr);
      }
      return makeStrExpr({ kind: "op_call", op: "str_concat", args: [selfIr, otherIr] });
    },
  };
  return attachCoercionGuard(self, "StrExpr");
}

export function makeNumExpr(source: ExprSource): NumExpr {
  const binding = normalizeBinding(source);
  const self: NumExpr = {
    [DRAKI_BINDING_SYMBOL]: binding,
    [DRAKI_EXPR_KIND_SYMBOL]: "num",
    eq(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value === otherIr.value });
      }
      return makeBoolExpr({ kind: "op_call", op: "num_eq", args: [selfIr, otherIr] });
    },
    ne(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value !== otherIr.value });
      }
      return makeBoolExpr({ kind: "op_call", op: "num_ne", args: [selfIr, otherIr] });
    },
    gt(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value > otherIr.value });
      }
      return makeBoolExpr({ kind: "op_call", op: "num_gt", args: [selfIr, otherIr] });
    },
    gte(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value >= otherIr.value });
      }
      return makeBoolExpr({ kind: "op_call", op: "num_gte", args: [selfIr, otherIr] });
    },
    lt(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value < otherIr.value });
      }
      return makeBoolExpr({ kind: "op_call", op: "num_lt", args: [selfIr, otherIr] });
    },
    lte(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        return makeBoolExpr({ kind: "literal_bool", value: selfIr.value <= otherIr.value });
      }
      return makeBoolExpr({ kind: "op_call", op: "num_lte", args: [selfIr, otherIr] });
    },
    add(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        const sum = selfIr.value + otherIr.value;
        if (Number.isFinite(sum)) return makeNumExpr({ kind: "literal_number", value: sum });
      }
      if (otherIr.kind === "literal_number" && otherIr.value === 0) return self;
      if (selfIr.kind === "literal_number" && selfIr.value === 0) return makeNumExpr(otherIr);
      return makeNumExpr({ kind: "op_call", op: "num_add", args: [selfIr, otherIr] });
    },
    sub(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        const diff = selfIr.value - otherIr.value;
        if (Number.isFinite(diff)) return makeNumExpr({ kind: "literal_number", value: diff });
      }
      if (otherIr.kind === "literal_number" && otherIr.value === 0) return self;
      return makeNumExpr({ kind: "op_call", op: "num_sub", args: [selfIr, otherIr] });
    },
    mul(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        const prod = selfIr.value * otherIr.value;
        if (Number.isFinite(prod)) {
          return makeNumExpr({ kind: "literal_number", value: Object.is(prod, -0) ? 0 : prod });
        }
      }
      if (otherIr.kind === "literal_number" && otherIr.value === 1) return self;
      if (selfIr.kind === "literal_number" && selfIr.value === 1) return makeNumExpr(otherIr);
      return makeNumExpr({ kind: "op_call", op: "num_mul", args: [selfIr, otherIr] });
    },
    div(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (otherIr.kind === "literal_number" && otherIr.value === 0) {
        throw new StaticEvalError(
          `Division by zero in symbolic NumExpr.div(0) is not allowed.`,
        );
      }
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        const quot = selfIr.value / otherIr.value;
        if (Number.isFinite(quot)) {
          return makeNumExpr({ kind: "literal_number", value: Object.is(quot, -0) ? 0 : quot });
        }
      }
      if (otherIr.kind === "literal_number" && otherIr.value === 1) return self;
      return makeNumExpr({ kind: "op_call", op: "num_div", args: [selfIr, otherIr] });
    },
    rem(other) {
      const selfIr = toIrExpr(self);
      const otherIr = toIrExpr(other);
      if (otherIr.kind === "literal_number" && otherIr.value === 0) {
        throw new StaticEvalError(
          `Modulo by zero in symbolic NumExpr.rem(0) is not allowed.`,
        );
      }
      if (selfIr.kind === "literal_number" && otherIr.kind === "literal_number") {
        const remVal = selfIr.value % otherIr.value;
        if (Number.isFinite(remVal)) {
          return makeNumExpr({ kind: "literal_number", value: Object.is(remVal, -0) ? 0 : remVal });
        }
      }
      return makeNumExpr({ kind: "op_call", op: "num_rem", args: [selfIr, otherIr] });
    },
    format: (suffix = "") => makeStrExpr(opCall("num_fmt", [self, suffix])),
    wrapText: (prefix, suffix) => makeStrExpr(opCall("str_fmt", [prefix, self, suffix])),
  };
  return attachCoercionGuard(self, "NumExpr");
}

export function makeOptionExpr<T = string>(
  source: ExprSource,
  elemKind: "str" | "num" | "bool" = "str",
): OptionExpr<T> {
  const binding = normalizeBinding(source);
  const self = {
    [DRAKI_BINDING_SYMBOL]: binding,
    [DRAKI_EXPR_KIND_SYMBOL]: "option" as const,
    [DRAKI_OPTION_ELEM_KIND_SYMBOL]: elemKind,
    isSome: () => makeBoolExpr(opCall("is_some", [self])),
    isNone: () => makeBoolExpr(opCall("is_none", [self])),
    unwrapOr: (fallback: OptionFallback<T>): OptionUnwrap<T> => {
      if (elemKind === "num") {
        return makeNumExpr(opCall("unwrap_or", [self, fallback])) as OptionUnwrap<T>;
      }
      if (elemKind === "bool") {
        return makeBoolExpr(opCall("unwrap_or", [self, fallback])) as OptionUnwrap<T>;
      }
      return makeStrExpr(opCall("unwrap_or_str", [self, fallback])) as OptionUnwrap<T>;
    },
    eq: (other: OptionFallback<T>): BoolExpr => {
      if (elemKind !== "str") {
        throw new StaticEvalError(
          `OptionExpr<${elemKind}>.eq() is not supported. Use unwrapOr(...) and compare the value instead.`,
        );
      }
      return makeBoolExpr(opCall("opt_str_eq", [self, other]));
    },
  };
  return attachCoercionGuard(self as OptionExpr<T>, "OptionExpr");
}

export function makeListExpr<T = string>(
  source: ExprSource,
  elemKind: ListElemKind = "str",
): ListExpr<T> {
  const binding = normalizeBinding(source);
  const buildLambda = (fn: (item: ExprOf<T>) => unknown): { lambda: IrExpr; result: unknown } => {
    const v = nextLambdaVar();
    const result = fn(makeElemExpr({ kind: "op_var", name: v }, elemKind) as ExprOf<T>);
    return { lambda: { kind: "op_lambda", params: [v], body: toIrExpr(result) }, result };
  };

  const self: ListExpr<T> & { readonly [DRAKI_LIST_ELEM_KIND_SYMBOL]: ListElemKind } = {
    [DRAKI_BINDING_SYMBOL]: binding,
    [DRAKI_EXPR_KIND_SYMBOL]: "list",
    [DRAKI_LIST_ELEM_KIND_SYMBOL]: elemKind,
    filter(pred) {
      const { lambda } = buildLambda(pred);
      return makeListExpr<T>(
        { kind: "op_call", op: "filter", args: [toIrExpr(self), lambda], is_list: true },
        elemKind,
      );
    },
    map<R extends BoolInput | StrInput | NumInput>(fn: (item: ExprOf<T>) => R) {
      const { lambda, result } = buildLambda(fn);
      return makeListExpr<UnwrapExpr<R>>(
        { kind: "op_call", op: "map", args: [toIrExpr(self), lambda], is_list: true },
        inferElemKind(result),
      );
    },
    find: (pred) =>
      makeOptionExpr<T>(
        { kind: "op_call", op: "find", args: [toIrExpr(self), buildLambda(pred).lambda] },
        optionElemKind(elemKind),
      ),
    any: (pred) => makeBoolExpr({ kind: "op_call", op: "any", args: [toIrExpr(self), buildLambda(pred).lambda] }),
    all: (pred) => makeBoolExpr({ kind: "op_call", op: "all", args: [toIrExpr(self), buildLambda(pred).lambda] }),
    count: (pred) => makeNumExpr({ kind: "op_call", op: "count", args: [toIrExpr(self), buildLambda(pred).lambda] }),
    reverse: () => makeListExpr<T>(opCall("reverse", [self], true), elemKind),
    len: () => makeNumExpr(opCall("len", [self])),
    isEmpty: () => makeBoolExpr(opCall("is_empty", [self])),
    get: (idx) => makeOptionExpr<T>(opCall("get", [self, idx]), optionElemKind(elemKind)),
    each(render, options) {
      const rawProps: Record<string, unknown> = { each: self };
      if (options !== undefined) {
        if (typeof options !== "object" || options === null || Array.isArray(options)) {
          throw new StaticEvalError(
            `list.each(render, options) expects an options object (e.g. { key: (item) => item.id }).`,
          );
        }
        if (options.key !== undefined) {
          if (typeof options.key !== "function") {
            throw new StaticEvalError(
              `list.each(..., { key }) expects a function (item, index) => keyExpr.`,
            );
          }
          const keyFn = options.key;
          rawProps.key = (rawItem: unknown, rawIdx: unknown) => {
            const itemBinding = extractBinding(rawItem);
            const idxBinding = extractBinding(rawIdx);
            const itemExpr = itemBinding
              ? (makeElemExpr(itemBinding, elemKind) as ExprOf<T>)
              : (rawItem as ExprOf<T>);
            const idxExpr = idxBinding
              ? makeNumExpr(idxBinding)
              : makeNumExpr({ kind: "literal_number", value: rawIdx as number });
            return keyFn(itemExpr, idxExpr);
          };
        }
      }
      return makeRawNode("For", FOR_SPEC, rawProps, [
        (rawItem: unknown, rawIdx: number) => {
          const itemBinding = extractBinding(rawItem);
          const idxBinding = extractBinding(rawIdx);
          const itemExpr = itemBinding
            ? (makeElemExpr(itemBinding, elemKind) as ExprOf<T>)
            : (rawItem as ExprOf<T>);
          const idxExpr = idxBinding
            ? makeNumExpr(idxBinding)
            : makeNumExpr({ kind: "literal_number", value: rawIdx });
          return render(itemExpr, idxExpr);
        },
      ]);
    },
  };
  return attachCoercionGuard(self, "ListExpr");
}
