import { toSnakeCase, type IrExpr, type LocalStateDecl } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import {
  assertIdent,
  escapeRustString,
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
 * When `allowTemp` is `false`, only `'static` literals and view-lifetime (`'a`) places are
 * borrowed, so the result may escape into `iced::widget::text(...)` (`Cow<'a, str>`) or be
 * returned from an `if` arm without dangling in Rust 2024.
 */
function emitStrSlice(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
  allowTemp: boolean,
): string | null {
  switch (arg.kind) {
    case "literal_string":
      return escapeRustString(arg.value);
    case "param":
      return `params.${assertIdent(arg.name, "route param")}`;
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return cb.emitExpr(arg, ctx);
    case "state": {
      const scoped = isScopedLocalStateInfo(
        arg.path,
        ctx,
        arg.source,
        arg.index_var,
        arg.key_expr,
      );
      if (scoped) {
        const effKind = scoped.structField ? scoped.structField.kind : scoped.decl.kind;
        if (effKind !== "string") return null;
        if (scoped.mode === "key") {
          // Only borrow when the key lookup itself does not borrow a temporary (or allowTemp is true).
          const k = scoped.keyExpr;
          const keyIsViewRef =
            k.kind === "literal_string" ||
            k.kind === "param" ||
            k.kind === "route_pathname" ||
            k.kind === "route_hash" ||
            k.kind === "route_query" ||
            k.kind === "route_error_message" ||
            k.kind === "theme_name" ||
            (k.kind === "loop_item" &&
              !getLoopVarInfo(k.var_name, ctx).owned &&
              !getLoopVarInfo(k.var_name, ctx).localBorrow);
          if (!allowTemp && !keyIsViewRef) return null;
        }
        return cb.emitStateRead(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
      }
      const decl = cb.lookupDecl(arg.path, ctx, arg.source);
      if (decl?.kind === "text_editor") {
        if (ctx.autoMessages && arg.path.length === 1) {
          const cacheField = ctx.autoMessages.markTextEditorCached(arg.path[0]!);
          return `${ctx.uiReceiver ?? "state"}.${cacheField}.as_str()`;
        }
        return allowTemp ? asStrRef(`${statePathExpr(arg.path, ctx, arg.source)}.text()`) : null;
      }
      return asStrRef(statePathExpr(arg.path, ctx, arg.source));
    }
    case "loop_item": {
      const info = getLoopVarInfo(arg.var_name, ctx);
      if (!allowTemp && (info.owned || info.localBorrow)) return null;
      return asStrRef(loopItemExpr(arg.var_name, arg.path));
    }
    case "op_var":
      return allowTemp ? asStrRef(emitOpVarExpr(arg, false)) : null;
    case "op_call": {
      if (!ctx.hoistPool?.isEligible(arg)) {
        const fast = emitBorrowedStrOp(arg, ctx, cb, allowTemp);
        if (fast !== null) return fast;
        if (arg.op === "str_trim" || arg.op === "select_str") {
          return allowTemp ? asStrRef(cb.emitExpr(arg, ctx)) : null;
        }
      }
      if (!allowTemp) return null;
      return STRING_RETURN_OPS.has(arg.op) ? asStrRef(cb.emitExpr(arg, ctx)) : null;
    }
    case "method_call":
      return allowTemp ? asStrRef(cb.emitExpr(arg, ctx)) : null;
    default:
      return null;
  }
}

/** Borrowed (`&str`, zero-allocation) forms of `str_trim` / `select_str`, or `null`. */
export function emitBorrowedStrOp(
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

function isBoolFallbackExpr(arg: IrExpr, ctx: EmitViewContext): boolean {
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
        return isBoolFallbackExpr(arg.args[1], ctx);
      }
      return false;
    case "state":
      return lookupEffectiveLocalStateKind(arg.path, ctx, arg.source) === "bool";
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
  if (isBoolFallbackExpr(args[1]!, ctx)) {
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
      return [emitRefArg(args[0]!, ctx, cb), emitMapLambdaArg(args[1]!, ctx, cb)];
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

export function emitOpCall(
  expr: Extract<IrExpr, { kind: "op_call" }>,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  const opIdent = assertIdent(expr.op, "draki_ops operator");
  const build = () => {
    const readOnly = emitReadOnlyFilterConsumer(opIdent, expr.args, ctx, cb);
    if (readOnly !== undefined) return readOnly;
    if (opIdent === "str_trim") {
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
    // Safety net: an owned position reached a binding hoisted as borrowed
    // `Vec<&T>` (hoist visitor / emitter position mismatch). Re-own the elements.
    return `${name}.iter().copied().cloned().collect::<Vec<_>>()`;
  }
  return name;
}

export type FilterOpCall = Extract<IrExpr, { kind: "op_call" }> & { op: "filter" };

/**
 * Where a read-only `filter`'s source list (`args[0]`) lives:
 * - `view_ref`: borrows view-lifetime (`'a`) state (unscoped state, scoped state
 *   returning `&[T]`, or a non-owned / non-local loop item).
 * - `local_ref`: borrows a view-local owned binding (hoisted owned `__draki_cN`
 *   or an owned / locally borrowed loop item).
 * - `borrowed_filter`: another read-only `filter` yielding `Vec<&T>` (chained).
 * - `temp`: an unhoisted temporary owned `Vec<T>`; only borrowable by immediate
 *   scalar consumers (borrowing it for hoisting or `<For>` would dangle, E0716).
 */
export type FilterSourceKind = "view_ref" | "local_ref" | "borrowed_filter" | "temp";

export interface ReadOnlyFilterResult {
  /** Rust expression: `Vec<&T>` when `borrowed`, owned `Vec<T>` otherwise. */
  code: string;
  borrowed: boolean;
  /** `code` is a hoisted `__draki_cN` binding ident. */
  hoisted: boolean;
  /** Source classification (unhoisted borrowed results only). */
  sourceKind?: FilterSourceKind;
  /** Borrowed elements point into a view-local (must be cloned to escape). */
  localBorrow: boolean;
}

interface FilterSourcePlan {
  kind: FilterSourceKind;
  /** `&[T]`-coercible reference, or the `Vec<&T>` expression for `borrowed_filter`. */
  code: string;
  hoisted: boolean;
  localBorrow: boolean;
}

const READ_ONLY_FILTER_CONSUMERS: ReadonlySet<string> = new Set([
  "len",
  "is_empty",
  "any",
  "all",
  "count",
]);

export function isFilterOpCall(expr: IrExpr | undefined): expr is FilterOpCall {
  return expr?.kind === "op_call" && expr.op === "filter" && expr.args.length === 2;
}

function planFilterSource(
  src: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
  scalar: boolean,
): FilterSourcePlan {
  const temp = (code: string): FilterSourcePlan => ({
    kind: "temp",
    code: `&(${code})`,
    hoisted: false,
    localBorrow: true,
  });
  const pool = ctx.hoistPool;
  switch (src.kind) {
    case "state": {
      const scoped = isScopedLocalStateInfo(
        src.path,
        ctx,
        src.source,
        src.index_var,
        src.key_expr,
      );
      if (scoped) {
        // Scoped `string_list` / `struct_list` reads return `&[T]` (see
        // `emitScopedStateReadFromKeyRef`); any other shape is treated as owned.
        const kind = scoped.structField ? scoped.structField.kind : scoped.decl.kind;
        if (kind === "string_list" || kind === "struct_list") {
          return {
            kind: "view_ref",
            code: emitRefArg(src, ctx, cb),
            hoisted: false,
            localBorrow: false,
          };
        }
        return temp(cb.emitExpr(src, ctx));
      }
      if (cb.lookupDecl(src.path, ctx, src.source)?.kind === "text_editor") {
        return temp(cb.emitExpr(src, ctx));
      }
      return { kind: "view_ref", code: emitRefArg(src, ctx, cb), hoisted: false, localBorrow: false };
    }
    case "loop_item": {
      const info = getLoopVarInfo(src.var_name, ctx);
      const local = info.owned || info.localBorrow;
      return {
        kind: local ? "local_ref" : "view_ref",
        code: emitRefArg(src, ctx, cb),
        hoisted: false,
        localBorrow: local,
      };
    }
    case "op_var":
      return {
        kind: "local_ref",
        code: emitOpVarExpr(src, true),
        hoisted: false,
        localBorrow: true,
      };
    case "op_call":
      if (isFilterOpCall(src)) {
        const inner = emitReadOnlyFilter(src, ctx, cb, scalar);
        if (inner.borrowed) {
          return {
            kind: "borrowed_filter",
            code: inner.code,
            hoisted: inner.hoisted,
            localBorrow: inner.localBorrow,
          };
        }
        if (inner.hoisted) {
          return { kind: "local_ref", code: `&${inner.code}`, hoisted: true, localBorrow: true };
        }
        return temp(inner.code);
      }
      break;
    default:
      break;
  }
  const code = cb.emitExpr(src, ctx);
  if (pool?.isBorrowedFilterIdent(code)) {
    return {
      kind: "borrowed_filter",
      code,
      hoisted: true,
      localBorrow: pool.isLocalBorrowFilterIdent(code),
    };
  }
  if (pool?.isHoistedIdent(code)) {
    return { kind: "local_ref", code: `&${code}`, hoisted: true, localBorrow: true };
  }
  return temp(code);
}

/** Predicate over `Iterator<Item = &&T>` (e.g. `Iterator::filter` on `&T` items) as `|&p| ...`. */
function emitDerefPredLambdaArg(
  arg: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (arg.kind === "op_lambda" && arg.params.length === 1) {
    const param = assertIdent(arg.params[0]!, "op lambda param");
    return `|&${param}| ${cb.emitBool(arg.body, ctx)}`;
  }
  return `|__draki_p| (${emitPredLambdaArg(arg, ctx, cb)})(*__draki_p)`;
}

function buildBorrowedFilter(
  plan: FilterSourcePlan,
  pred: IrExpr,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string {
  if (plan.kind === "borrowed_filter") {
    const iter = plan.hoisted ? `${plan.code}.iter().copied()` : `${plan.code}.into_iter()`;
    return `${iter}.filter(${emitDerefPredLambdaArg(pred, ctx, cb)}).collect::<Vec<_>>()`;
  }
  return `draki_ops::filter_ref(${plan.code}, ${emitPredLambdaArg(pred, ctx, cb)})`;
}

/**
 * Emits a `filter` sitting in a read-only position. Yields a borrowed
 * `Vec<&T>` (`draki_ops::filter_ref` or a chained `Iterator::filter`) whenever
 * the borrow cannot dangle, otherwise falls back to owned `draki_ops::filter`.
 *
 * `scalar` = the result is consumed immediately by a scalar consumer (`len`,
 * `is_empty`, `any`, `all`, `count`, truthiness) within the same expression, so
 * temporaries may be borrowed. Hoisting and `<For each>` always pass `false`.
 */
export function emitReadOnlyFilter(
  expr: FilterOpCall,
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
  scalar: boolean,
): ReadOnlyFilterResult {
  const pool = ctx.hoistPool;
  const hoistedResult = (name: string): ReadOnlyFilterResult => {
    const borrowed = Boolean(pool?.isBorrowedFilterIdent(name));
    return {
      code: name,
      borrowed,
      hoisted: true,
      localBorrow: borrowed ? Boolean(pool?.isLocalBorrowFilterIdent(name)) : true,
    };
  };
  if (pool?.isEligible(expr)) {
    const existing = pool.lookup(expr);
    if (existing) return hoistedResult(existing);
    if (pool.isReadOnlyEligible(expr)) {
      const plan = planFilterSource(expr.args[0]!, ctx, cb, false);
      if (plan.kind !== "temp") {
        const name = pool.intern(expr, () => buildBorrowedFilter(plan, expr.args[1]!, ctx, cb), {
          localBorrow: plan.localBorrow,
        });
        return hoistedResult(name);
      }
    }
    return hoistedResult(emitOpCall(expr, ctx, cb));
  }
  const plan = planFilterSource(expr.args[0]!, ctx, cb, scalar);
  if (plan.kind === "temp" && !scalar) {
    return { code: emitOpCall(expr, ctx, cb), borrowed: false, hoisted: false, localBorrow: true };
  }
  return {
    code: buildBorrowedFilter(plan, expr.args[1]!, ctx, cb),
    borrowed: true,
    hoisted: false,
    sourceKind: plan.kind,
    localBorrow: plan.localBorrow,
  };
}

/** `len` / `is_empty` / `any` / `all` / `count` over a read-only `filter`. */
function emitReadOnlyFilterConsumer(
  op: string,
  args: readonly IrExpr[],
  ctx: EmitViewContext,
  cb: OpEmitCallbacks,
): string | undefined {
  const src = args[0];
  if (!READ_ONLY_FILTER_CONSUMERS.has(op) || !isFilterOpCall(src)) return undefined;
  const r = emitReadOnlyFilter(src, ctx, cb, true);
  const listArg = r.hoisted ? `&${r.code}` : r.code;
  if (op === "len" || op === "is_empty") return `draki_ops::${op}(${listArg})`;
  const pred = args[1]!;
  if (!r.borrowed) return `draki_ops::${op}(${listArg}, ${emitPredLambdaArg(pred, ctx, cb)})`;
  // `Vec<&T>` -> iterate `&T` so the lambda param stays one reference deep,
  // exactly like `draki_ops::any(&Vec<T>, |p: &T| ...)`.
  const iter = r.hoisted ? `${r.code}.iter().copied()` : `${r.code}.into_iter()`;
  if (op === "count") return `${iter}.filter(${emitDerefPredLambdaArg(pred, ctx, cb)}).count()`;
  return `${iter}.${op}(${emitPredLambdaArg(pred, ctx, cb)})`;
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
