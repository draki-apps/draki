import {
  StaticEvalError,
  matchHrefToRoute,
  parseHrefUrl,
  type IrChild,
  type IrExpr,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import {
  emitPayloadClosureWithDisabled,
  emitPayloadMessageClosure,
  emitUnitMessageExpr,
} from "./actions.ts";
import type { EmitViewContext } from "./context.ts";
import {
  emitIrBoolExpr,
  emitIrBorrowedStrOpExpr,
  emitIrExpr,
  emitStateReadExpr,
  isBorrowedStrRustType,
  isOwnedStringRustType,
  lookupContractGetterReturnType,
} from "./expr.ts";
import { STRING_RETURN_OPS } from "./ops.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  getLoopVarInfo,
  isScopedLocalStateInfo,
  lookupLocalStateDecl,
  loopItemExpr,
  statePathExpr,
  type StateSource,
} from "./primitives.ts";

export { emitPayloadClosureWithDisabled, emitPayloadMessageClosure, emitUnitMessageExpr };

export function emitRouteTextExpr(
  child: Extract<
    IrChild,
    {
      kind:
        | "route_pathname"
        | "route_hash"
        | "route_query"
        | "route_error_message"
        | "theme_name";
    }
  >,
): string {
  switch (child.kind) {
    case "route_pathname":
      return "router.pathname()";
    case "route_hash":
      return `router.hash().unwrap_or("")`;
    case "route_query":
      return `router.query(${escapeRustString(child.key)}).unwrap_or("")`;
    case "route_error_message":
      return `router.error().unwrap_or("")`;
    case "theme_name":
      return "theme_mode.as_str()";
  }
}

/**
 * Zero-allocation `'a`-borrowed text for read-only text positions (`text(...)` / `span(...)` args):
 * - `select_str(cond, arm1, arm2)` with `'a`-borrowable arms -> `if cond { arm1 } else { arm2 }`
 * - `str_trim(<'a-borrowable string>)` -> `<slice>.trim()`
 * Returns `undefined` when the op is hoisted or cannot be borrowed for `'a`.
 */
function emitBorrowedStrOpFastPath(expr: IrExpr, ctx: EmitViewContext): string | undefined {
  return emitIrBorrowedStrOpExpr(expr, ctx, false);
}

/**
 * Merge adjacent static text children and drop empty ones so `["", {x}]` collapses to the
 * single-child fast path (no `format!`) and `["a", "b"]` becomes one string literal.
 */
export function normalizeTextChildren(children: IrChild[]): IrChild[] {
  const out: IrChild[] = [];
  for (const child of children) {
    if (child.kind === "text") {
      if (child.value.length === 0) continue;
      const prev = out[out.length - 1];
      if (prev && prev.kind === "text") {
        out[out.length - 1] = { ...prev, value: prev.value + child.value };
        continue;
      }
    }
    out.push(child);
  }
  return out;
}

export function emitTextChildren(
  rawChildren: IrChild[],
  tag: PrimitiveTag,
  ctx: EmitViewContext,
): string {
  const children = normalizeTextChildren(rawChildren);
  if (children.length === 0) return `""`;
  if (children.length === 1) {
    const only = children[0]!;
    if (only.kind === "text") return escapeRustString(only.value);
    if (only.kind === "state") {
      if (isScopedLocalStateInfo(only.path, ctx, only.source, only.index_var, only.key_expr)) {
        return emitStateReadExpr(only.path, ctx, only.source, only.index_var, only.key_expr);
      }
      return `&${statePathExpr(only.path, ctx, only.source)}`;
    }
    if (only.kind === "loop_item") {
      const info = getLoopVarInfo(only.var_name, ctx);
      const ident = loopItemExpr(only.var_name, only.path);
      if (info.owned || info.localBorrow) {
        return `${ident}.clone()`;
      }
      return only.path.length === 0 ? ident : `&${ident}`;
    }
    if (only.kind === "loop_index") {
      return `${assertIdent(only.var_name, "loop index")}.to_string()`;
    }
    if (only.kind === "expr") {
      const borrowed = emitBorrowedStrOpFastPath(only.expr, ctx);
      if (borrowed !== undefined) return borrowed;
      const code = emitIrExpr(only.expr, ctx);
      const isHoisted = Boolean(ctx.hoistPool?.isHoistedIdent(code));
      if (only.expr.kind === "op_call" && STRING_RETURN_OPS.has(only.expr.op) && !isHoisted) {
        return code;
      }
      if (only.expr.kind === "method_call") {
        const retType = lookupContractGetterReturnType(only.expr.method, ctx);
        if (isBorrowedStrRustType(retType)) return code;
        if (isOwnedStringRustType(retType)) return isHoisted ? `${code}.clone()` : code;
      }
      return `${code}.to_string()`;
    }
    if (only.kind === "param") {
      return `params.${assertIdent(only.name, "route param")}`;
    }
    if (
      only.kind === "route_pathname" ||
      only.kind === "route_hash" ||
      only.kind === "route_query" ||
      only.kind === "route_error_message" ||
      only.kind === "theme_name"
    ) {
      return emitRouteTextExpr(only);
    }
    throw new StaticEvalError(`<${tag}> cannot contain nested widget node.`);
  }

  let fmtStr = "";
  const args: string[] = [];
  for (const child of children) {
    if (child.kind === "text") {
      fmtStr += child.value.replace(/\{/g, "{{").replace(/\}/g, "}}");
    } else if (child.kind === "state") {
      fmtStr += "{}";
      args.push(
        emitStateReadExpr(child.path, ctx, child.source, child.index_var, child.key_expr),
      );
    } else if (child.kind === "loop_item") {
      fmtStr += "{}";
      args.push(loopItemExpr(child.var_name, child.path));
    } else if (child.kind === "loop_index") {
      fmtStr += "{}";
      args.push(assertIdent(child.var_name, "loop index"));
    } else if (child.kind === "expr") {
      fmtStr += "{}";
      args.push(emitIrBorrowedStrOpExpr(child.expr, ctx, true) ?? emitIrExpr(child.expr, ctx));
    } else if (child.kind === "param") {
      fmtStr += "{}";
      args.push(`params.${assertIdent(child.name, "route param")}`);
    } else if (
      child.kind === "route_pathname" ||
      child.kind === "route_hash" ||
      child.kind === "route_query" ||
      child.kind === "route_error_message" ||
      child.kind === "theme_name"
    ) {
      fmtStr += "{}";
      args.push(emitRouteTextExpr(child));
    } else {
      throw new StaticEvalError(`<${tag}> cannot contain nested widget node.`);
    }
  }
  return `format!(${escapeRustString(fmtStr)}, ${args.join(", ")})`;
}

export function emitBoolExpr(
  val: IrValue,
  ctx: EmitViewContext,
  propName: string,
): string {
  if (val.kind === "expr") return emitIrBoolExpr(val.expr, ctx);
  if (val.kind === "state") {
    return emitIrBoolExpr(
      {
        kind: "state",
        path: val.path,
        source: val.source,
        ...(val.index_var ? { index_var: val.index_var } : {}),
        ...(val.key_expr ? { key_expr: val.key_expr } : {}),
      },
      ctx,
    );
  }
  if (val.kind === "loop_item") {
    return emitIrBoolExpr({ kind: "loop_item", var_name: val.var_name, path: val.path }, ctx);
  }
  if (val.kind === "boolean") return String(val.value);

  switch (val.kind) {
    case "route_can_go_back":
      return "router.can_go_back()";
    case "route_can_go_forward":
      return "router.can_go_forward()";
    case "route_is_loading":
      return "router.is_loading()";
    case "route_has_error":
      return "router.error().is_some()";
    case "route_query_has":
      return `router.query(${escapeRustString(val.key)}).is_some()`;
    case "route_starts_with":
      return `router.starts_with(${escapeRustString(val.prefix)})`;
    case "theme_is_dark":
      return "theme_mode.is_dark()";
    case "theme_is_light":
      return "theme_mode.is_light()";
    case "theme_is_system":
      return "theme_mode.is_system()";
    case "route_is": {
      const matched = matchHrefToRoute(val.href, ctx.mode.pages);
      if (!matched) {
        throw new StaticEvalError(`route.is("${val.href}") does not match any route in app/.`);
      }
      const { pathname } = parseHrefUrl(val.href);
      return `router.pathname() == ${escapeRustString(pathname)}`;
    }
    default:
      throw new StaticEvalError(
        `Prop "${propName}" expected boolean, state binding, or route predicate.`,
      );
  }
}

export function emitNegatedBoolExpr(
  val: IrValue,
  ctx: EmitViewContext,
  propName: string,
): string {
  if (val.kind === "boolean") return String(!val.value);
  const cond = emitBoolExpr(val, ctx, propName);
  let depth = 0;
  let hasTopLevelBinary = false;
  for (let i = 0; i < cond.length; i++) {
    const ch = cond[i]!;
    if (ch === "(" || ch === "[" || ch === "{") depth++;
    else if (ch === ")" || ch === "]" || ch === "}") depth = Math.max(0, depth - 1);
    else if (depth === 0 && /[ <=>!=&|]/.test(ch)) {
      hasTopLevelBinary = true;
      break;
    }
  }
  if (!hasTopLevelBinary && cond.startsWith("!")) return cond.slice(1);
  return hasTopLevelBinary ? `!(${cond})` : `!${cond}`;
}

export function emitShowCondition(node: IrNode, ctx: EmitViewContext): string {
  const when = node.props.when;
  if (!when) throw new StaticEvalError(`<Show> requires a "when" prop.`);
  return emitBoolExpr(when, ctx, "when");
}

export function emitStringRefExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = `""`,
): string {
  if (!val) return fallback;
  if (val.kind === "string") return escapeRustString(val.value);
  if (val.kind === "state") {
    if (isScopedLocalStateInfo(val.path, ctx, val.source, val.index_var, val.key_expr)) {
      return emitStateReadExpr(val.path, ctx, val.source, val.index_var, val.key_expr);
    }
    return `&${statePathExpr(val.path, ctx, val.source)}`;
  }
  if (val.kind === "loop_item") {
    return val.path.length === 0
      ? loopItemExpr(val.var_name, [])
      : `&${loopItemExpr(val.var_name, val.path)}`;
  }
  throw new StaticEvalError(`Expected string or state binding, got "${val.kind}".`);
}

function emitStateAsStrExpr(
  path: string[],
  source: StateSource | undefined,
  indexVar: string | undefined,
  keyExpr: IrExpr | undefined,
  ctx: EmitViewContext,
): string {
  const scoped = isScopedLocalStateInfo(path, ctx, source, indexVar, keyExpr);
  if (scoped) {
    const readExpr = emitStateReadExpr(path, ctx, source, indexVar, keyExpr);
    const effKind = scoped.structField ? scoped.structField.kind : scoped.decl.kind;
    return effKind === "string" ? readExpr : `AsRef::<str>::as_ref(&${readExpr})`;
  }
  const code = statePathExpr(path, ctx, source);
  const decl = lookupLocalStateDecl(path, ctx, source);
  if (decl?.kind === "text_editor" && ctx.autoMessages) {
    const cacheField = ctx.autoMessages.markTextEditorCached(decl.id);
    return `${ctx.uiReceiver ?? "state"}.${cacheField}.as_str()`;
  }
  return `AsRef::<str>::as_ref(&${code})`;
}

function emitLoopItemAsStrExpr(
  varName: string,
  path: string[],
  ctx: EmitViewContext,
  allowTempBorrow: boolean,
): string {
  const info = getLoopVarInfo(varName, ctx);
  if (!allowTempBorrow && (info.owned || info.localBorrow)) {
    throw new StaticEvalError(
      `Cannot borrow owned or locally hoisted loop item "${varName}" as &str in an Iced widget with 'a lifetime.`,
    );
  }
  return `AsRef::<str>::as_ref(&${loopItemExpr(varName, path)})`;
}

function emitIrExprAsStrExpr(
  expr: IrExpr,
  ctx: EmitViewContext,
  allowTempBorrow: boolean,
): string {
  switch (expr.kind) {
    case "literal_string":
      return escapeRustString(expr.value);
    case "state":
      return emitStateAsStrExpr(expr.path, expr.source, expr.index_var, expr.key_expr, ctx);
    case "loop_item":
      return emitLoopItemAsStrExpr(expr.var_name, expr.path, ctx, allowTempBorrow);
    case "param":
      return `params.${assertIdent(expr.name, "route param")}`;
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return emitRouteTextExpr(expr);
    default:
      if (!allowTempBorrow) {
        throw new StaticEvalError(
          `Cannot borrow computed expression (${expr.kind}) as &str in an Iced widget with 'a lifetime.`,
        );
      }
      return `AsRef::<str>::as_ref(&${emitIrExpr(expr, ctx)})`;
  }
}

export function emitAsStrExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = `""`,
  allowTempBorrow = false,
): string {
  if (!val) return fallback;
  if (val.kind === "string") return escapeRustString(val.value);
  if (val.kind === "state") {
    return emitStateAsStrExpr(val.path, val.source, val.index_var, val.key_expr, ctx);
  }
  if (val.kind === "loop_item") {
    return emitLoopItemAsStrExpr(val.var_name, val.path, ctx, allowTempBorrow);
  }
  if (val.kind === "expr") return emitIrExprAsStrExpr(val.expr, ctx, allowTempBorrow);
  if (val.kind === "param") {
    return `params.${assertIdent(val.name, "route param")}`;
  }
  if (
    val.kind === "route_pathname" ||
    val.kind === "route_hash" ||
    val.kind === "route_query" ||
    val.kind === "route_error_message" ||
    val.kind === "theme_name"
  ) {
    return emitRouteTextExpr(val);
  }
  throw new StaticEvalError(`Expected string or state/expr binding, got "${val.kind}".`);
}

function isBorrowedScalarExpr(expr: IrExpr, ctx: EmitViewContext): boolean {
  return (
    (expr.kind === "op_var" && (!expr.path || expr.path.length === 0)) ||
    (expr.kind === "loop_item" &&
      !getLoopVarInfo(expr.var_name, ctx).owned &&
      expr.path.length === 0)
  );
}

export function emitFloatValueExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = "0.0_f32",
): string {
  if (!val) return fallback;
  if (val.kind === "number") return formatFloat(val.value);
  if (val.kind === "state") {
    return `(${emitStateReadExpr(val.path, ctx, val.source, val.index_var, val.key_expr)}) as f32`;
  }
  if (val.kind === "loop_index") {
    return `(${assertIdent(val.var_name, "loop index")}) as f32`;
  }
  if (val.kind === "loop_item") {
    const code = loopItemExpr(val.var_name, val.path);
    return !getLoopVarInfo(val.var_name, ctx).owned && val.path.length === 0
      ? `(*${code}) as f32`
      : `(${code}) as f32`;
  }
  if (val.kind === "expr") {
    const code = emitIrExpr(val.expr, ctx);
    return isBorrowedScalarExpr(val.expr, ctx) ? `(*${code}) as f32` : `(${code}) as f32`;
  }
  throw new StaticEvalError(`Expected numeric value or state binding, got "${val.kind}".`);
}
