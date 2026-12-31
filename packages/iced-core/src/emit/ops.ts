import { toSnakeCase, type IrExpr, type LocalStateDecl } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import {
  assertIdent,
  formatFloat,
  getLoopVarInfo,
  isScopedLocalStateInfo,
  lookupEffectiveLocalStateKind,
  loopItemExpr,
  statePathExpr,
  type StateSource,
} from "./primitives.ts";

export const STRING_RETURN_OPS: ReadonlySet<string> = new Set([
  "str_to_lower",
  "str_to_upper",
  "str_trim",
  "str_concat",
  "str_fmt",
  "num_fmt",
  "select_str",
  "unwrap_or_str",
]);

export const COPY_RETURN_OPS: ReadonlySet<string> = new Set([
  "str_eq",
  "str_ne",
  "str_contains",
  "str_contains_ci",
  "str_is_empty",
  "str_len",
  "not",
  "and",
  "or",
  "num_eq",
  "num_ne",
  "num_gt",
  "num_gte",
  "num_lt",
  "num_lte",
  "num_add",
  "num_sub",
  "num_mul",
  "num_div",
  "num_rem",
  "any",
  "all",
  "count",
  "len",
  "is_empty",
  "is_some",
  "is_none",
  "opt_str_eq",
]);

export const USIZE_RETURN_OPS: ReadonlySet<string> = new Set([
  "len",
  "count",
  "str_len",
]);

export interface OpEmitCallbacks {
  emitExpr: (expr: IrExpr, ctx: EmitViewContext) => string;
  emitBool: (expr: IrExpr, ctx: EmitViewContext) => string;
  emitStateRead: (
    path: string[],
    ctx: EmitViewContext,
    source?: StateSource,
    indexVar?: string,
    keyExpr?: IrExpr,
  ) => string;
  lookupDecl: (
    path: string[],
    ctx: EmitViewContext,
    source?: StateSource,
  ) => LocalStateDecl | undefined;
}

export function emitOpVarExpr(
  expr: Extract<IrExpr, { kind: "op_var" }>,
  asRef: boolean,
): string {
  const base = assertIdent(expr.name, "op lambda var");
  if (!expr.path || expr.path.length === 0) return base;
  const segments = expr.path.map((seg) => assertIdent(toSnakeCase(seg), "field"));
  return `${asRef ? "&" : ""}${base}.${segments.join(".")}`;
}

function isBorrowedScalar(arg: IrExpr, ctx: EmitViewContext): boolean {
  return (
    (arg.kind === "op_var" && (!arg.path || arg.path.length === 0)) ||
    (arg.kind === "loop_item" &&
      !getLoopVarInfo(arg.var_name, ctx).owned &&
      arg.path.length === 0)
  );
}

function formatF64(n: number): string {
  return Number.isInteger(n) ? `${n}.0_f64` : `${n}_f64`;
}

function emitRefArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "state") {
    if (isScopedLocalStateInfo(arg.path, ctx, arg.source, arg.index_var, arg.key_expr)) {
      return cb.emitStateRead(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    }
    const decl = cb.lookupDecl(arg.path, ctx, arg.source);
    if (decl?.kind === "text_editor") {
      if (ctx.autoMessages && arg.path.length === 1) {
        const cacheField = ctx.autoMessages.markTextEditorCached(arg.path[0]!);
        return `&${ctx.uiReceiver ?? "state"}.${cacheField}`;
      }
      return `&${statePathExpr(arg.path, ctx, arg.source)}.text()`;
    }
    return `&${statePathExpr(arg.path, ctx, arg.source)}`;
  }
  if (arg.kind === "loop_item") {
    const code = loopItemExpr(arg.var_name, arg.path);
    return getLoopVarInfo(arg.var_name, ctx).owned || arg.path.length > 0 ? `&${code}` : code;
  }
  if (arg.kind === "op_var") {
    return emitOpVarExpr(arg, true);
  }
  const code = cb.emitExpr(arg, ctx);
  return ctx.hoistPool?.isHoistedIdent(code) ? `&${code}` : code;
}

function emitF64Arg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "literal_number") return formatF64(arg.value);
  const code = cb.emitExpr(arg, ctx);
  return isBorrowedScalar(arg, ctx) ? `(*${code}) as f64` : `(${code}) as f64`;
}

function emitF32Arg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "literal_number") return formatFloat(arg.value);
  if (
    arg.kind === "state" &&
    lookupEffectiveLocalStateKind(arg.path, ctx, arg.source) === "float"
  ) {
    return cb.emitExpr(arg, ctx);
  }
  const code = cb.emitExpr(arg, ctx);
  return isBorrowedScalar(arg, ctx) ? `(*${code}) as f32` : `(${code}) as f32`;
}

function emitUsizeArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "literal_number") return String(Math.trunc(arg.value));
  if (arg.kind === "loop_index") return assertIdent(arg.var_name, "loop index");
  if (arg.kind === "op_call" && USIZE_RETURN_OPS.has(arg.op)) {
    return cb.emitExpr(arg, ctx);
  }
  const code = cb.emitExpr(arg, ctx);
  return isBorrowedScalar(arg, ctx) ? `(*${code}) as usize` : `(${code}) as usize`;
}

function emitPredLambdaArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "op_lambda") {
    const params = arg.params.map((p) => assertIdent(p, "op lambda param"));
    return `|${params.join(", ")}| ${cb.emitBool(arg.body, ctx)}`;
  }
  return cb.emitExpr(arg, ctx);
}

function emitMapLambdaArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "op_lambda") {
    const params = arg.params.map((p) => assertIdent(p, "op lambda param"));
    const body = arg.body;
    let bodyCode: string;
    if (body.kind === "op_var") {
      bodyCode =
        body.path && body.path.length > 0
          ? `${emitOpVarExpr(body, false)}.clone()`
          : `Clone::clone(${emitOpVarExpr(body, false)})`;
    } else if (body.kind === "state") {
      const effectiveKind = lookupEffectiveLocalStateKind(body.path, ctx, body.source);
      const scoped = isScopedLocalStateInfo(
        body.path,
        ctx,
        body.source,
        body.index_var,
        body.key_expr,
      );
      if (effectiveKind === "bool" || effectiveKind === "int" || effectiveKind === "float") {
        bodyCode = cb.emitExpr(body, ctx);
      } else if (scoped && effectiveKind === "string") {
        bodyCode = `${cb.emitExpr(body, ctx)}.to_string()`;
      } else if (
        scoped &&
        (effectiveKind === "string_list" || effectiveKind === "struct_list")
      ) {
        bodyCode = `${cb.emitExpr(body, ctx)}.to_vec()`;
      } else {
        bodyCode = `${cb.emitExpr(body, ctx)}.clone()`;
      }
    } else {
      bodyCode = cb.emitExpr(body, ctx);
    }
    return `|${params.join(", ")}| ${bodyCode}`;
  }
  return cb.emitExpr(arg, ctx);
}

function emitOptRefArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "state") return `&${statePathExpr(arg.path, ctx, arg.source)}`;
  if (arg.kind === "op_var") return emitOpVarExpr(arg, true);
  if (arg.kind === "loop_item") {
    const code = loopItemExpr(arg.var_name, arg.path);
    return getLoopVarInfo(arg.var_name, ctx).owned || arg.path.length > 0 ? `&${code}` : code;
  }
  const code = cb.emitExpr(arg, ctx);
  return `&${code}`;
}

function emitOptValArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "state") return `${statePathExpr(arg.path, ctx, arg.source)}.as_ref()`;
  if (arg.kind === "op_var") return `${emitOpVarExpr(arg, false)}.as_ref()`;
  if (arg.kind === "loop_item") return `${loopItemExpr(arg.var_name, arg.path)}.as_ref()`;
  const code = cb.emitExpr(arg, ctx);
  return ctx.hoistPool?.isHoistedIdent(code) ? `${code}.as_ref()` : code;
}

function emitOpCallArgs(
  op: string,
  args: readonly IrExpr[],
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string[] {
  switch (op) {
    case "not":
    case "and":
    case "or":
      return args.map((a) => cb.emitBool(a, ctx));
    case "select_str":
      return [
        cb.emitBool(args[0]!, ctx),
        emitRefArg(args[1]!, ctx, cb),
        emitRefArg(args[2]!, ctx, cb),
      ];
    case "select":
      return [
        cb.emitBool(args[0]!, ctx),
        cb.emitExpr(args[1]!, ctx),
        cb.emitExpr(args[2]!, ctx),
      ];
    case "num_eq":
    case "num_ne":
    case "num_gt":
    case "num_gte":
    case "num_lt":
    case "num_lte":
    case "num_add":
    case "num_sub":
    case "num_mul":
    case "num_div":
    case "num_rem":
      return args.map((a) => emitF64Arg(a, ctx, cb));
    case "num_fmt":
      return [emitF32Arg(args[0]!, ctx, cb), emitRefArg(args[1]!, ctx, cb)];
    case "str_fmt":
      return [
        emitRefArg(args[0]!, ctx, cb),
        emitRefArg(args[1]!, ctx, cb),
        emitRefArg(args[2]!, ctx, cb),
      ];
    case "get":
      return [emitRefArg(args[0]!, ctx, cb), emitUsizeArg(args[1]!, ctx, cb)];
    case "is_some":
    case "is_none":
      return [emitOptRefArg(args[0]!, ctx, cb)];
    case "unwrap_or_str":
    case "opt_str_eq":
      return [emitOptValArg(args[0]!, ctx, cb), emitRefArg(args[1]!, ctx, cb)];
    case "filter":
    case "find":
    case "any":
    case "all":
    case "count":
      return [emitRefArg(args[0]!, ctx, cb), emitPredLambdaArg(args[1]!, ctx, cb)];
    case "map":
      return [emitRefArg(args[0]!, ctx, cb), emitMapLambdaArg(args[1]!, ctx, cb)];
    case "reduce":
      return [
        emitRefArg(args[0]!, ctx, cb),
        cb.emitExpr(args[1]!, ctx),
        cb.emitExpr(args[2]!, ctx),
      ];
    default:
      return args.map((a) => emitRefArg(a, ctx, cb));
  }
}

export function emitOpCall(
  expr: Extract<IrExpr, { kind: "op_call" }>,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  const opIdent = assertIdent(expr.op, "draki_ops operator");
  const build = () => {
    const emittedArgs = emitOpCallArgs(opIdent, expr.args, ctx, cb);
    return `draki_ops::${opIdent}(${emittedArgs.join(", ")})`;
  };
  return ctx.hoistPool?.isEligible(expr) ? ctx.hoistPool.intern(expr, build) : build();
}

export function exprUsesLoopIndex(expr: IrExpr, targetVar?: string): boolean {
  switch (expr.kind) {
    case "loop_index":
      return targetVar === undefined || expr.var_name === targetVar;
    case "state":
      return (
        (expr.index_var !== undefined &&
          (targetVar === undefined || expr.index_var === targetVar)) ||
        (expr.key_expr !== undefined && exprUsesLoopIndex(expr.key_expr, targetVar))
      );
    case "method_call":
    case "op_call":
      return expr.args.some((a) => exprUsesLoopIndex(a, targetVar));
    case "op_lambda":
      return exprUsesLoopIndex(expr.body, targetVar);
    case "literal_struct":
      return Object.values(expr.fields).some((v) => exprUsesLoopIndex(v, targetVar));
    case "literal_struct_list":
      return expr.items.some((row) =>
        Object.values(row).some((v) => exprUsesLoopIndex(v, targetVar)),
      );
    default:
      return false;
  }
}

export function exprUsesLoopItem(expr: IrExpr, targetVar?: string): boolean {
  switch (expr.kind) {
    case "loop_item":
      return targetVar === undefined || expr.var_name === targetVar;
    case "state":
      return expr.key_expr !== undefined && exprUsesLoopItem(expr.key_expr, targetVar);
    case "method_call":
    case "op_call":
      return expr.args.some((a) => exprUsesLoopItem(a, targetVar));
    case "op_lambda":
      return exprUsesLoopItem(expr.body, targetVar);
    case "literal_struct":
      return Object.values(expr.fields).some((v) => exprUsesLoopItem(v, targetVar));
    case "literal_struct_list":
      return expr.items.some((row) =>
        Object.values(row).some((v) => exprUsesLoopItem(v, targetVar)),
      );
    default:
      return false;
  }
}

export function exprUsesOpVar(
  expr: IrExpr,
  bound: ReadonlySet<string> = new Set(),
): boolean {
  switch (expr.kind) {
    case "op_var":
      return !bound.has(expr.name);
    case "state":
      return expr.key_expr !== undefined && exprUsesOpVar(expr.key_expr, bound);
    case "method_call":
    case "op_call":
      return expr.args.some((a) => exprUsesOpVar(a, bound));
    case "op_lambda": {
      const next = new Set(bound);
      for (const p of expr.params) next.add(p);
      return exprUsesOpVar(expr.body, next);
    }
    case "literal_struct":
      return Object.values(expr.fields).some((v) => exprUsesOpVar(v, bound));
    case "literal_struct_list":
      return expr.items.some((row) =>
        Object.values(row).some((v) => exprUsesOpVar(v, bound)),
      );
    default:
      return false;
  }
}
