import {
  toSnakeCase,
  type IrExpr,
  type LocalStateDecl,
  type LocalStructField,
  type LocalStructFieldKind,
} from "@draki/core";
import { isLoopItemOwned, type EmitViewContext } from "./emit/context.ts";
import {
  assertIdent,
  formatFloat,
  loopItemExpr,
  resolveNestedStructField,
  type StateSource,
} from "./emit/primitives.ts";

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
  emitStatePath: (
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
  lookupFieldKind?: (
    path: string[],
    ctx: EmitViewContext,
    source?: StateSource,
  ) => LocalStateDecl["kind"] | LocalStructFieldKind | undefined;
  lookupStructFields?: (
    path: string[],
    ctx: EmitViewContext,
    source?: StateSource,
  ) => readonly LocalStructField[] | undefined;
  isScopedTempState?: (
    expr: Extract<IrExpr, { kind: "state" }>,
    ctx: EmitViewContext,
  ) => boolean;
  isScopedSliceState?: (
    expr: Extract<IrExpr, { kind: "state" }>,
    ctx: EmitViewContext,
  ) => boolean;
}

export interface BorrowedFilterResult {
  code: string;
  isBorrowed: boolean;
  isHoisted: boolean;
  localBorrow: boolean;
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
    (arg.kind === "loop_item" && !isLoopItemOwned(arg.var_name, ctx) && arg.path.length === 0)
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
    return `&${cb.emitStatePath(arg.path, ctx, arg.source, arg.index_var, arg.key_expr)}`;
  }
  if (arg.kind === "loop_item") {
    const code = loopItemExpr(arg.var_name, arg.path);
    return isLoopItemOwned(arg.var_name, ctx) || arg.path.length > 0 ? `&${code}` : code;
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
  if (arg.kind === "state") {
    const fk = cb.lookupFieldKind
      ? cb.lookupFieldKind(arg.path, ctx, arg.source)
      : cb.lookupDecl(arg.path, ctx, arg.source)?.kind;
    if (fk === "float") {
      return cb.emitStatePath(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    }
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

function emitBorrowedFilterPredLambda(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "op_lambda") {
    const params = arg.params.map((p) => `&${assertIdent(p, "op lambda param")}`);
    return `|${params.join(", ")}| ${cb.emitBool(arg.body, ctx)}`;
  }
  return `|&__draki_p| (${cb.emitExpr(arg, ctx)})(__draki_p)`;
}

function emitMapLambdaArg(
  listArg: IrExpr,
  lambdaArg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (lambdaArg.kind !== "op_lambda") {
    return cb.emitExpr(lambdaArg, ctx);
  }
  const params = lambdaArg.params.map((p) => assertIdent(p, "op lambda param"));
  const body = lambdaArg.body;
  if (body.kind === "op_var") {
    const code = emitOpVarExpr(body, false);
    if (body.path && body.path.length >= 1 && listArg.kind === "state") {
      const structFields = cb.lookupStructFields
        ? cb.lookupStructFields(listArg.path, ctx, listArg.source)
        : (() => {
            const listDecl = cb.lookupDecl(listArg.path, ctx, listArg.source);
            return listDecl?.kind === "struct_list" ? listDecl.fields : undefined;
          })();
      if (structFields) {
        const field = resolveNestedStructField(structFields, body.path);
        if (field && (field.kind === "bool" || field.kind === "int" || field.kind === "float")) {
          return `|${params.join(", ")}| ${code}`;
        }
      }
    }
    return `|${params.join(", ")}| ${code}.clone()`;
  }
  if (body.kind === "state") {
    const fk = cb.lookupFieldKind
      ? cb.lookupFieldKind(body.path, ctx, body.source)
      : cb.lookupDecl(body.path, ctx, body.source)?.kind;
    const code = cb.emitExpr(body, ctx);
    if (fk === "bool" || fk === "int" || fk === "float") {
      return `|${params.join(", ")}| ${code}`;
    }
    return `|${params.join(", ")}| (${code}).clone()`;
  }
  return `|${params.join(", ")}| ${cb.emitExpr(body, ctx)}`;
}

function emitOptRefArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "state") {
    return `&${cb.emitStatePath(arg.path, ctx, arg.source, arg.index_var, arg.key_expr)}`;
  }
  if (arg.kind === "op_var") return emitOpVarExpr(arg, true);
  if (arg.kind === "loop_item") {
    const code = loopItemExpr(arg.var_name, arg.path);
    return isLoopItemOwned(arg.var_name, ctx) || arg.path.length > 0 ? `&${code}` : code;
  }
  const code = cb.emitExpr(arg, ctx);
  return `&${code}`;
}

function emitOptValArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "state") {
    return `${cb.emitStatePath(arg.path, ctx, arg.source, arg.index_var, arg.key_expr)}.as_ref()`;
  }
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
      return [emitRefArg(args[0]!, ctx, cb), emitMapLambdaArg(args[0]!, args[1]!, ctx, cb)];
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

function buildBorrowedFilterInit(
  expr: Extract<IrExpr, { kind: "op_call" }>,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
  allowTemp: boolean,
): { init: string; localBorrow: boolean } | null {
  const source = expr.args[0]!;
  const pred = expr.args[1]!;

  if (source.kind === "op_call" && source.op === "filter") {
    const inner = emitReadOnlyFilter(source, ctx, cb, allowTemp);
    if (inner.isBorrowed) {
      const predCode = emitBorrowedFilterPredLambda(pred, ctx, cb);
      const iterPrefix = inner.isHoisted
        ? `${inner.code}.iter().copied()`
        : `${inner.code}.into_iter()`;
      return {
        init: `${iterPrefix}.filter(${predCode}).collect::<Vec<_>>()`,
        localBorrow: inner.localBorrow,
      };
    }
    if (inner.isHoisted) {
      return {
        init: `draki_ops::filter_ref(&${inner.code}, ${emitPredLambdaArg(pred, ctx, cb)})`,
        localBorrow: true,
      };
    }
    return null;
  }

  if (source.kind === "state") {
    const isTemp = Boolean(cb.isScopedTempState?.(source, ctx));
    if (isTemp) {
      if (!allowTemp) return null;
      const stateCode = cb.emitStatePath(
        source.path,
        ctx,
        source.source,
        source.index_var,
        source.key_expr,
      );
      return {
        init: `draki_ops::filter_ref(&(${stateCode}), ${emitPredLambdaArg(pred, ctx, cb)})`,
        localBorrow: true,
      };
    }
    const stateCode = cb.emitStatePath(
      source.path,
      ctx,
      source.source,
      source.index_var,
      source.key_expr,
    );
    const listRef = cb.isScopedSliceState?.(source, ctx) ? stateCode : `&${stateCode}`;
    return {
      init: `draki_ops::filter_ref(${listRef}, ${emitPredLambdaArg(pred, ctx, cb)})`,
      localBorrow: false,
    };
  }

  if (source.kind === "loop_item") {
    const owned = isLoopItemOwned(source.var_name, ctx);
    const localBorrow = owned || Boolean(ctx.loopItemLocalBorrow);
    return {
      init: `draki_ops::filter_ref(${emitRefArg(source, ctx, cb)}, ${emitPredLambdaArg(pred, ctx, cb)})`,
      localBorrow,
    };
  }

  if (source.kind === "op_var") {
    return {
      init: `draki_ops::filter_ref(${emitOpVarExpr(source, true)}, ${emitPredLambdaArg(pred, ctx, cb)})`,
      localBorrow: true,
    };
  }

  if (
    (source.kind === "method_call" || source.kind === "op_call") &&
    ctx.hoistPool?.isEligible(source)
  ) {
    const code = cb.emitExpr(source, ctx);
    if (ctx.hoistPool.isHoistedIdent(code)) {
      return {
        init: `draki_ops::filter_ref(&${code}, ${emitPredLambdaArg(pred, ctx, cb)})`,
        localBorrow: true,
      };
    }
  }

  if (!allowTemp) return null;
  const code = cb.emitExpr(source, ctx);
  return {
    init: `draki_ops::filter_ref(&(${code}), ${emitPredLambdaArg(pred, ctx, cb)})`,
    localBorrow: true,
  };
}

export function emitReadOnlyFilter(
  expr: Extract<IrExpr, { kind: "op_call" }>,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
  allowTemp: boolean,
): BorrowedFilterResult {
  if (ctx.hoistPool?.isEligible(expr)) {
    if (!ctx.hoistPool.isReadOnlyEligible(expr)) {
      const code = emitOpCall(expr, ctx, cb);
      return { code, isBorrowed: false, isHoisted: true, localBorrow: true };
    }
    const existing = ctx.hoistPool.lookup(expr);
    if (existing) {
      const isBorrowed = ctx.hoistPool.isBorrowedFilterIdent(existing);
      return {
        code: existing,
        isBorrowed,
        isHoisted: true,
        localBorrow: isBorrowed
          ? ctx.hoistPool.isLocalBorrowFilterIdent(existing)
          : true,
      };
    }
    const built = buildBorrowedFilterInit(expr, ctx, cb, false);
    if (built) {
      const name = ctx.hoistPool.intern(expr, () => built.init, {
        localBorrow: built.localBorrow,
      });
      return {
        code: name,
        isBorrowed: true,
        isHoisted: true,
        localBorrow: built.localBorrow,
      };
    }
    const code = emitOpCall(expr, ctx, cb);
    return { code, isBorrowed: false, isHoisted: true, localBorrow: true };
  }

  const built = buildBorrowedFilterInit(expr, ctx, cb, allowTemp);
  if (built) {
    return {
      code: built.init,
      isBorrowed: true,
      isHoisted: false,
      localBorrow: built.localBorrow,
    };
  }
  const code = emitOpCall(expr, ctx, cb);
  return { code, isBorrowed: false, isHoisted: false, localBorrow: false };
}

export function emitOpCall(
  expr: Extract<IrExpr, { kind: "op_call" }>,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  const opIdent = assertIdent(expr.op, "draki_ops operator");
  const build = () => {
    if (
      (opIdent === "len" || opIdent === "is_empty") &&
      expr.args[0]?.kind === "op_call" &&
      expr.args[0].op === "filter"
    ) {
      const res = emitReadOnlyFilter(expr.args[0], ctx, cb, true);
      const listArg = res.isHoisted ? `&${res.code}` : res.code;
      return `draki_ops::${opIdent}(${listArg})`;
    }
    if (
      (opIdent === "any" || opIdent === "all" || opIdent === "count") &&
      expr.args[0]?.kind === "op_call" &&
      expr.args[0].op === "filter"
    ) {
      const res = emitReadOnlyFilter(expr.args[0], ctx, cb, true);
      if (res.isBorrowed) {
        const iterPrefix = res.isHoisted
          ? `${res.code}.iter().copied()`
          : `${res.code}.into_iter()`;
        if (opIdent === "count") {
          return `${iterPrefix}.filter(${emitBorrowedFilterPredLambda(expr.args[1]!, ctx, cb)}).count()`;
        }
        return `${iterPrefix}.${opIdent}(${emitPredLambdaArg(expr.args[1]!, ctx, cb)})`;
      }
      const listArg = res.isHoisted ? `&${res.code}` : res.code;
      return `draki_ops::${opIdent}(${listArg}, ${emitPredLambdaArg(expr.args[1]!, ctx, cb)})`;
    }
    const emittedArgs = emitOpCallArgs(opIdent, expr.args, ctx, cb);
    return `draki_ops::${opIdent}(${emittedArgs.join(", ")})`;
  };
  const pool = ctx.hoistPool;
  if (!pool?.isEligible(expr)) return build();
  const name = pool.intern(expr, build);
  if (opIdent === "filter" && pool.isBorrowedFilterIdent(name)) {
    return `${name}.iter().copied().cloned().collect::<Vec<_>>()`;
  }
  return name;
}

export function exprUsesLoopIndex(expr: IrExpr): boolean {
  switch (expr.kind) {
    case "loop_index":
      return true;
    case "state":
      return Boolean(expr.index_var) || (expr.key_expr ? exprUsesLoopIndex(expr.key_expr) : false);
    case "literal_struct":
      return Object.values(expr.fields).some((v) => exprUsesLoopIndex(v));
    case "literal_struct_list":
      return expr.items.some((row) => Object.values(row).some((v) => exprUsesLoopIndex(v)));
    case "method_call":
    case "op_call":
      return expr.args.some((a) => exprUsesLoopIndex(a));
    case "op_lambda":
      return exprUsesLoopIndex(expr.body);
    default:
      return false;
  }
}

export function exprUsesLoopItem(expr: IrExpr): boolean {
  switch (expr.kind) {
    case "loop_item":
      return true;
    case "state":
      return expr.key_expr ? exprUsesLoopItem(expr.key_expr) : false;
    case "literal_struct":
      return Object.values(expr.fields).some((v) => exprUsesLoopItem(v));
    case "literal_struct_list":
      return expr.items.some((row) => Object.values(row).some((v) => exprUsesLoopItem(v)));
    case "method_call":
    case "op_call":
      return expr.args.some((a) => exprUsesLoopItem(a));
    case "op_lambda":
      return exprUsesLoopItem(expr.body);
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
      return expr.key_expr ? exprUsesOpVar(expr.key_expr, bound) : false;
    case "literal_struct":
      return Object.values(expr.fields).some((v) => exprUsesOpVar(v, bound));
    case "literal_struct_list":
      return expr.items.some((row) => Object.values(row).some((v) => exprUsesOpVar(v, bound)));
    case "method_call":
    case "op_call":
      return expr.args.some((a) => exprUsesOpVar(a, bound));
    case "op_lambda": {
      const next = new Set(bound);
      for (const p of expr.params) next.add(p);
      return exprUsesOpVar(expr.body, next);
    }
    default:
      return false;
  }
}
