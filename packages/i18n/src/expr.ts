import {
  StaticEvalError,
  makeBoolExpr,
  makeNumExpr,
  makeStrExpr,
  type BoolExpr,
  type BoolInput,
  type IrExpr,
  type NumExpr,
  type NumInput,
  type StrExpr,
  type StrInput,
} from "@draki/core";

const DRAKI_BINDING_SYMBOL = Symbol.for("draki.binding");
const DRAKI_EXPR_KIND_SYMBOL = Symbol.for("draki.expr-kind");

const DIRECT_IR_BINDING_KINDS = new Set([
  "param",
  "route_pathname",
  "route_hash",
  "route_query",
  "route_query_has",
  "route_is",
  "route_starts_with",
  "route_can_go_back",
  "route_can_go_forward",
  "theme_is_dark",
  "theme_is_light",
  "theme_is_system",
  "theme_name",
]);

export type I18nParamValue = StrInput | NumInput | BoolInput;

export function getSymbolicKind(value: unknown): "str" | "num" | "bool" | "unknown" {
  if (typeof value === "string") return "str";
  if (typeof value === "number") return "num";
  if (typeof value === "boolean") return "bool";
  if (typeof value === "object" && value !== null) {
    const k = (value as Record<symbol, unknown>)[DRAKI_EXPR_KIND_SYMBOL];
    if (k === "str" || k === "num" || k === "bool") return k;
    const binding = (value as Record<symbol, unknown>)[DRAKI_BINDING_SYMBOL] as
      | { kind?: string }
      | undefined;
    if (
      binding?.kind === "param" ||
      binding?.kind === "route_pathname" ||
      binding?.kind === "route_hash" ||
      binding?.kind === "route_query" ||
      binding?.kind === "theme_name"
    ) {
      return "str";
    }
    if (binding?.kind === "loop_index") return "num";
    if (
      binding?.kind === "route_query_has" ||
      binding?.kind === "route_is" ||
      binding?.kind === "route_starts_with" ||
      binding?.kind === "route_can_go_back" ||
      binding?.kind === "route_can_go_forward" ||
      binding?.kind === "theme_is_dark" ||
      binding?.kind === "theme_is_light" ||
      binding?.kind === "theme_is_system"
    ) {
      return "bool";
    }
  }
  return "unknown";
}

export function isStaticPrimitive(value: unknown): value is string | number | boolean {
  return typeof value === "string" || typeof value === "number" || typeof value === "boolean";
}

export function valueToIrExpr(value: unknown): IrExpr {
  if (typeof value === "string") return { kind: "literal_string", value };
  if (typeof value === "number") {
    if (!Number.isFinite(value)) {
      throw new StaticEvalError(`i18n interpolation received non-finite number.`);
    }
    return { kind: "literal_number", value };
  }
  if (typeof value === "boolean") return { kind: "literal_bool", value };

  if ((typeof value === "object" || typeof value === "function") && value !== null) {
    const binding = (value as Record<symbol, unknown>)[DRAKI_BINDING_SYMBOL] as
      | Record<string, unknown>
      | undefined;
    if (binding && typeof binding.kind === "string") {
      if (binding.kind === "expr") return binding.expr as IrExpr;
      if (binding.kind === "state") {
        return {
          kind: "state",
          path: binding.path as string[],
          ...(binding.source ? { source: binding.source as "data" | "ui" } : {}),
        };
      }
      if (binding.kind === "loop_item") {
        return {
          kind: "loop_item",
          var_name: binding.varName as string,
          path: binding.path as string[],
        };
      }
      if (binding.kind === "loop_index") {
        return { kind: "loop_index", var_name: binding.varName as string };
      }
      if (DIRECT_IR_BINDING_KINDS.has(binding.kind)) {
        return binding as unknown as IrExpr;
      }
    }
  }

  throw new StaticEvalError(
    `Unsupported i18n interpolation parameter: expected string, number, boolean, useUiState(), model.*, or route/param binding.`,
  );
}

export function opCallExpr(op: string, args: readonly IrExpr[]): IrExpr {
  return { kind: "op_call", op, args: [...args] };
}

export function litStr(value: string): IrExpr {
  return { kind: "literal_string", value };
}

export function litNum(value: number): IrExpr {
  return { kind: "literal_number", value };
}

export function makeNumExprFromIr(expr: IrExpr): NumExpr {
  return makeNumExpr(expr);
}

export function makeBoolExprFromIr(expr: IrExpr): BoolExpr {
  return makeBoolExpr(expr);
}

export function makeStrExprFromIr<T extends string = string>(expr: IrExpr): StrExpr<T> {
  return makeStrExpr<T>(expr);
}

export interface DynSegment {
  readonly expr: IrExpr;
  readonly guaranteedStr: boolean;
}

/**
 * Joins an alternating sequence of static text fragments and dynamic `IrExpr` segments into
 * minimal `draki_ops::str_fmt` / `draki_ops::str_concat` calls (or a single `literal_string`).
 */
export function buildConcatIr(parts: ReadonlyArray<string | DynSegment>): IrExpr {
  const merged: Array<string | DynSegment> = [];
  for (const part of parts) {
    if (typeof part === "string") {
      if (part.length === 0) continue;
      const last = merged[merged.length - 1];
      if (typeof last === "string") {
        merged[merged.length - 1] = last + part;
      } else {
        merged.push(part);
      }
    } else {
      merged.push(part);
    }
  }

  if (merged.length === 0) return litStr("");
  if (merged.length === 1) {
    const only = merged[0]!;
    if (typeof only === "string") return litStr(only);
    return only.guaranteedStr ? only.expr : opCallExpr("str_fmt", [litStr(""), only.expr, litStr("")]);
  }

  // Group into `str_fmt(prefix, dyn, suffix)` chunks to minimize intermediate String allocations.
  const chunks: IrExpr[] = [];
  let i = 0;
  while (i < merged.length) {
    const current = merged[i]!;
    if (typeof current === "string") {
      const next = merged[i + 1];
      if (next && typeof next !== "string") {
        const after = merged[i + 2];
        if (typeof after === "string") {
          chunks.push(opCallExpr("str_fmt", [litStr(current), next.expr, litStr(after)]));
          i += 3;
        } else {
          chunks.push(opCallExpr("str_fmt", [litStr(current), next.expr, litStr("")]));
          i += 2;
        }
      } else {
        chunks.push(litStr(current));
        i += 1;
      }
    } else {
      const next = merged[i + 1];
      if (typeof next === "string") {
        chunks.push(opCallExpr("str_fmt", [litStr(""), current.expr, litStr(next)]));
        i += 2;
      } else {
        chunks.push(
          current.guaranteedStr
            ? current.expr
            : opCallExpr("str_fmt", [litStr(""), current.expr, litStr("")]),
        );
        i += 1;
      }
    }
  }

  let acc = chunks[0]!;
  for (let idx = 1; idx < chunks.length; idx += 1) {
    acc = opCallExpr("str_concat", [acc, chunks[idx]!]);
  }
  return acc;
}
