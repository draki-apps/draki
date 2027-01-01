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
  escapeRustString,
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
  "unwrap_or",
]);

const BOOL_RETURN_OPS: ReadonlySet<string> = new Set([
  "str_eq",
  "str_ne",
  "str_contains",
  "str_contains_ci",
  "str_is_empty",
  "not",
  "and",
  "or",
  "num_eq",
  "num_ne",
  "num_gt",
  "num_gte",
  "num_lt",
  "num_lte",
  "any",
  "all",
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

/** Pure field-path expressions (`state.a.b`, `item`, `__draki_c0`) are places, never temporaries. */
const PLACE_EXPR_RE = /^[A-Za-z_]\w*(?:\.[A-Za-z_]\w*)*$/;

/** Whether `code` contains top-level whitespace (binary operators, `as`, `if`, ...) and needs parens under `&`. */
function needsParensUnderRef(code: string): boolean {
  let depth = 0;
  let inStr = false;
  for (let i = 0; i < code.length; i++) {
    const ch = code[i]!;
    if (inStr) {
      if (ch === "\\") i++;
      else if (ch === '"') inStr = false;
      continue;
    }
    if (ch === '"') inStr = true;
    else if (ch === "(" || ch === "[" || ch === "{") depth++;
    else if (ch === ")" || ch === "]" || ch === "}") depth--;
    else if (depth === 0 && /\s/.test(ch)) return true;
  }
  return false;
}

function asStrRef(code: string): string {
  return `AsRef::<str>::as_ref(&${needsParensUnderRef(code) ? `(${code})` : code})`;
}

/**
 * Emits a borrowed `&str` Rust expression for a string-valued IR expression (zero allocations),
 * or `null` when no borrowed form is available.
 *
 * `allowTemp` permits borrowing temporaries (valid only when the result is consumed within the
 * enclosing statement, e.g. as a function argument). Without it, only `'static` literals and
 * places are borrowed, so the result may be returned from an `if` arm (Rust 2024 drops block
 * tail temporaries at the end of the block).
 */
function emitStrSlice(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
  allowTemp: boolean,
): string | null {
  if (arg.kind === "literal_string") return escapeRustString(arg.value);
  if (arg.kind === "op_call" && !ctx.hoistPool?.isEligible(arg)) {
    const fast = emitBorrowedStrOp(arg, ctx, cb, allowTemp);
    if (fast !== null) return fast;
    if (arg.op === "str_trim" || arg.op === "select_str") {
      if (!allowTemp) return null;
    }
  }
  const code = cb.emitExpr(arg, ctx);
  if (PLACE_EXPR_RE.test(code)) return asStrRef(code);
  return allowTemp ? asStrRef(code) : null;
}

/** Borrowed (`&str`, zero-allocation) forms of `str_trim` / `select_str`, or `null`. */
function emitBorrowedStrOp(
  expr: Extract<IrExpr, { kind: "op_call" }>,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
  allowTemp: boolean,
): string | null {
  if (expr.op === "str_trim" && expr.args.length === 1) {
    const inner = emitStrSlice(expr.args[0]!, ctx, cb, allowTemp);
    if (inner === null) return null;
    return `${inner.startsWith("if ") ? `(${inner})` : inner}.trim()`;
  }
  if (expr.op === "select_str" && expr.args.length === 3) {
    const whenTrue = emitStrSlice(expr.args[1]!, ctx, cb, false);
    if (whenTrue === null) return null;
    const whenFalse = emitStrSlice(expr.args[2]!, ctx, cb, false);
    if (whenFalse === null) return null;
    if (whenTrue === whenFalse) return whenTrue;
    return `if ${cb.emitBool(expr.args[0]!, ctx)} { ${whenTrue} } else { ${whenFalse} }`;
  }
  return null;
}

/**
 * Emits a zero-allocation borrowed `&str` expression for a non-hoisted `str_trim` /
 * `select_str` op call, for consumers that accept `&str` / `impl Display` / `impl AsRef<str>`
 * within the current statement (e.g. `format!` arguments, `AsRef::<str>::as_ref(...)` props).
 * Returns `undefined` when the op has no borrowed form (callers fall back to {@link emitOpCall}).
 */
export function emitBorrowedStrExpr(
  expr: Extract<IrExpr, { kind: "op_call" }>,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string | undefined {
  if (ctx.hoistPool?.isEligible(expr)) return undefined;
  return emitBorrowedStrOp(expr, ctx, cb, true) ?? undefined;
}

/** `draki_ops` operators whose string parameters are `impl AsRef<str>` (or `impl Display`). */
const STR_PARAM_OPS: ReadonlySet<string> = new Set([
  "str_eq",
  "str_ne",
  "str_contains",
  "str_contains_ci",
  "str_eq_ci",
  "str_starts_with_ci",
  "str_to_lower",
  "str_to_upper",
  "str_is_empty",
  "str_len",
  "str_concat",
]);

/**
 * Like {@link emitRefArg} for a parameter typed `impl AsRef<str>` / `impl Display`: nested
 * `str_trim` / `select_str` calls are emitted as borrowed `&str` (zero allocations).
 */
function emitStrRefArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "op_call" && !ctx.hoistPool?.isEligible(arg)) {
    const fast = emitBorrowedStrOp(arg, ctx, cb, true);
    if (fast !== null) return fast;
  }
  return emitRefArg(arg, ctx, cb);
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
    if (!body.path || body.path.length === 0) {
      return `|${params.join(", ")}| Clone::clone(${code})`;
    }
    if (listArg.kind === "state") {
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
    const isScoped = Boolean(
      body.index_var !== undefined ||
        body.key_expr !== undefined ||
        cb.isScopedSliceState?.(body, ctx) ||
        cb.isScopedTempState?.(body, ctx),
    );
    if (fk === "bool" || fk === "int" || fk === "float") {
      return `|${params.join(", ")}| ${code}`;
    }
    if (isScoped && fk === "string") {
      return `|${params.join(", ")}| (${code}).to_string()`;
    }
    if (isScoped && (fk === "string_list" || fk === "struct_list")) {
      return `|${params.join(", ")}| (${code}).to_vec()`;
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

function isBoolFallbackExpr(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): boolean {
  switch (arg.kind) {
    case "literal_bool":
    case "theme_is_dark":
    case "theme_is_light":
    case "theme_is_system":
    case "route_query_has":
    case "route_is":
    case "route_starts_with":
    case "route_can_go_back":
    case "route_can_go_forward":
    case "route_is_loading":
    case "route_has_error":
      return true;
    case "op_call":
      if (BOOL_RETURN_OPS.has(arg.op)) return true;
      if (arg.op === "unwrap_or" && arg.args[1]) {
        return isBoolFallbackExpr(arg.args[1], ctx, cb);
      }
      return false;
    case "state": {
      const fk = cb.lookupFieldKind
        ? cb.lookupFieldKind(arg.path, ctx, arg.source)
        : cb.lookupDecl(arg.path, ctx, arg.source)?.kind;
      if (fk === "bool") return true;
      if (arg.source !== "ui" && ctx.contract && arg.path.length === 1) {
        const rootSnake = toSnakeCase(arg.path[0]!);
        const cf = ctx.contract.fields.find(
          (f) => f.name === arg.path[0] || f.name === rootSnake,
        );
        if (cf?.rustType.trim() === "bool") return true;
      }
      return false;
    }
    case "method_call":
      return (
        ctx.contract?.methods.find((m) => m.name === arg.method)?.returnRustType?.trim() ===
        "bool"
      );
    case "loop_item":
      return (
        arg.path.length === 0 &&
        ctx.loopItemTypes?.get(arg.var_name)?.replace(/^&\s*/, "").trim() === "bool"
      );
    default:
      return false;
  }
}

function emitUnwrapOrArgs(
  args: readonly IrExpr[],
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string[] {
  const rawOpt = cb.emitExpr(args[0]!, ctx);
  const optExpr = isBorrowedScalar(args[0]!, ctx) ? `(*${rawOpt})` : rawOpt;
  if (isBoolFallbackExpr(args[1]!, ctx, cb)) {
    return [optExpr, cb.emitBool(args[1]!, ctx)];
  }
  return [`(${optExpr}).map(|__v| (__v) as f64)`, emitF64Arg(args[1]!, ctx, cb)];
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
        emitStrRefArg(args[1]!, ctx, cb),
        emitStrRefArg(args[2]!, ctx, cb),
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
      return [emitF32Arg(args[0]!, ctx, cb), emitStrRefArg(args[1]!, ctx, cb)];
    case "str_fmt":
      return [
        emitStrRefArg(args[0]!, ctx, cb),
        emitStrRefArg(args[1]!, ctx, cb),
        emitStrRefArg(args[2]!, ctx, cb),
      ];
    case "get":
      return [emitRefArg(args[0]!, ctx, cb), emitUsizeArg(args[1]!, ctx, cb)];
    case "is_some":
    case "is_none":
      return [emitOptRefArg(args[0]!, ctx, cb)];
    case "unwrap_or_str":
    case "opt_str_eq":
      return [emitOptValArg(args[0]!, ctx, cb), emitStrRefArg(args[1]!, ctx, cb)];
    case "unwrap_or":
      return emitUnwrapOrArgs(args, ctx, cb);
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
      return STR_PARAM_OPS.has(op)
        ? args.map((a) => emitStrRefArg(a, ctx, cb))
        : args.map((a) => emitRefArg(a, ctx, cb));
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
    if (opIdent === "str_trim") {
      // Owned position: keep the `String` result type, but build it from the borrowed
      // slice (`String::from(x.trim())`, one allocation) instead of a `draki_ops` call.
      // Owned `select_str` keeps `draki_ops::select_str` (same single allocation); its
      // zero-allocation `if c { "A" } else { "B" }` form is used in `&str` positions.
      const slice = emitBorrowedStrOp(expr, ctx, cb, true);
      if (slice !== null) return `String::from(${slice})`;
    }
    if (opIdent === "get" && expr.args.length >= 2) {
      const idxArg = expr.args[1]!;
      const isSafeUsize =
        (idxArg.kind === "literal_number" &&
          Number.isFinite(idxArg.value) &&
          idxArg.value >= 0 &&
          Number.isInteger(idxArg.value)) ||
        idxArg.kind === "loop_index" ||
        (idxArg.kind === "op_call" && USIZE_RETURN_OPS.has(idxArg.op));
      if (!isSafeUsize) {
        const listRef = emitRefArg(expr.args[0]!, ctx, cb);
        const idxF64 = emitF64Arg(idxArg, ctx, cb);
        return `{ let idx = ${idxF64}; if idx < 0.0 || !idx.is_finite() { None } else { draki_ops::get(${listRef}, idx as usize) } }`;
      }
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
