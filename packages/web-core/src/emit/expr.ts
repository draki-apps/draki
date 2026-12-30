import {
  StaticEvalError,
  matchHrefToRoute,
  parseHrefUrl,
  type IrExpr,
  type LocalStateDecl,
} from "@draki/core";
import {
  COPY_RETURN_OPS,
  emitOpCall,
  emitOpVarExpr,
  exprUsesLoopIndex,
  exprUsesLoopItem,
  exprUsesOpVar,
} from "../ops_emit.ts";
import { isLoopItemOwned, type EmitViewContext } from "./context.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  lookupScopedStateDecl,
  loopItemExpr,
  statePathExpr,
  type StateSource,
} from "./primitives.ts";

export { exprUsesLoopIndex, exprUsesLoopItem, exprUsesOpVar };

function lookupStateDecl(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateDecl | undefined {
  if (source === "data" || path.length !== 1 || !ctx.autoMessages) return undefined;
  return ctx.autoMessages.decls.find((d) => d.id === path[0]);
}

function emitRouteExpr(
  expr: Extract<
    IrExpr,
    | { kind: "route_pathname" }
    | { kind: "route_hash" }
    | { kind: "route_query" }
    | { kind: "route_query_has" }
    | { kind: "route_is" }
    | { kind: "route_starts_with" }
    | { kind: "route_can_go_back" }
    | { kind: "route_can_go_forward" }
    | { kind: "route_is_loading" }
    | { kind: "route_has_error" }
    | { kind: "route_error_message" }
    | { kind: "theme_is_dark" }
    | { kind: "theme_is_light" }
    | { kind: "theme_is_system" }
    | { kind: "theme_name" }
  >,
  ctx: EmitViewContext,
): string {
  switch (expr.kind) {
    case "route_pathname":
      return "router.pathname()";
    case "route_hash":
      return `router.hash().unwrap_or("")`;
    case "route_query":
      return `router.query(${escapeRustString(expr.key)}).unwrap_or("")`;
    case "route_query_has":
      return `router.query(${escapeRustString(expr.key)}).is_some()`;
    case "route_starts_with":
      return `router.starts_with(${escapeRustString(expr.prefix)})`;
    case "route_can_go_back":
      return "router.can_go_back()";
    case "route_can_go_forward":
      return "router.can_go_forward()";
    case "route_is_loading":
      return "router.is_loading()";
    case "route_has_error":
      return "router.error().is_some()";
    case "route_error_message":
      return `router.error().unwrap_or("")`;
    case "theme_is_dark":
      return "theme_mode.is_dark()";
    case "theme_is_light":
      return "theme_mode.is_light()";
    case "theme_is_system":
      return "theme_mode.is_system()";
    case "theme_name":
      return "theme_mode.as_str()";
    case "route_is": {
      const matched = matchHrefToRoute(expr.href, ctx.mode.pages);
      if (!matched) {
        throw new StaticEvalError(
          `route.is("${expr.href}") does not match any route in app/.`,
        );
      }
      const { pathname } = parseHrefUrl(expr.href);
      return `router.pathname() == ${escapeRustString(pathname)}`;
    }
  }
}

export function emitIrExpr(expr: IrExpr, ctx: EmitViewContext): string {
  switch (expr.kind) {
    case "state":
      return statePathExpr(expr.path, ctx, expr.source, expr.index_var);
    case "loop_item":
      return loopItemExpr(expr.var_name, expr.path);
    case "loop_index":
      return assertIdent(expr.var_name, "loop index");
    case "param":
      return `params.${assertIdent(expr.name, "route param")}`;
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
      return emitRouteExpr(expr, ctx);
    case "literal_bool":
      return String(expr.value);
    case "literal_string":
      return escapeRustString(expr.value);
    case "literal_number":
      return Number.isInteger(expr.value) ? String(expr.value) : formatFloat(expr.value);
    case "method_call": {
      const method = assertIdent(expr.method, "contract getter");
      const recv = ctx.dataReceiver ?? "state";
      const build = () =>
        `${recv}.${method}(${expr.args.map((a) => emitCallArg(a, ctx)).join(", ")})`;
      return ctx.hoistPool?.isEligible(expr) ? ctx.hoistPool.intern(expr, build) : build();
    }
    case "op_var":
      return emitOpVarExpr(expr, false);
    case "op_lambda": {
      const params = expr.params.map((p) => assertIdent(p, "op lambda param"));
      return `|${params.join(", ")}| ${emitIrExpr(expr.body, ctx)}`;
    }
    case "op_call":
      return emitOpCall(expr, ctx, {
        emitExpr: emitIrExpr,
        emitBool: emitIrBoolExpr,
        lookupDecl: lookupStateDecl,
      });
  }
}

function emitCallArg(arg: IrExpr, ctx: EmitViewContext): string {
  if (arg.kind === "state") {
    const code = statePathExpr(arg.path, ctx, arg.source, arg.index_var);
    const decl = lookupStateDecl(arg.path, ctx, arg.source);
    if (decl?.kind === "bool" || decl?.kind === "int" || decl?.kind === "float") return code;
    const scoped = lookupScopedStateDecl(arg.path, ctx, arg.source, arg.index_var);
    if (scoped?.kind === "string") return code;
    if (scoped?.kind === "string_list" && scoped.initial.length === 0) return code;
    return `&${code}`;
  }
  if (arg.kind === "loop_item") {
    const code = loopItemExpr(arg.var_name, arg.path);
    return isLoopItemOwned(arg.var_name, ctx) || arg.path.length > 0 ? `&${code}` : code;
  }
  if (arg.kind === "op_var") return emitOpVarExpr(arg, true);
  const code = emitIrExpr(arg, ctx);
  if (
    ctx.hoistPool?.isHoistedIdent(code) &&
    !(arg.kind === "op_call" && COPY_RETURN_OPS.has(arg.op))
  ) {
    return `&${code}`;
  }
  return code;
}

export function emitIrBoolExpr(expr: IrExpr, ctx: EmitViewContext): string {
  switch (expr.kind) {
    case "literal_bool":
      return String(expr.value);
    case "literal_string":
      return String(expr.value.length > 0);
    case "literal_number":
      return String(expr.value !== 0);
    case "state": {
      const code = statePathExpr(expr.path, ctx, expr.source, expr.index_var);
      const decl = lookupStateDecl(expr.path, ctx, expr.source);
      if (
        decl?.kind === "string" ||
        decl?.kind === "string_list" ||
        decl?.kind === "text_editor" ||
        decl?.kind === "combo_box" ||
        decl?.kind === "markdown_items" ||
        decl?.kind === "qr_data"
      ) {
        return `!${code}.is_empty()`;
      }
      if (decl?.kind === "int") return `${code} != 0`;
      if (decl?.kind === "float" || decl?.kind === "pane_grid") return `${code} != 0.0_f32`;
      return code;
    }
    case "loop_index":
      return `${assertIdent(expr.var_name, "loop index")} != 0`;
    case "op_var": {
      const code = emitOpVarExpr(expr, false);
      return !expr.path || expr.path.length === 0 ? `*${code}` : code;
    }
    case "loop_item": {
      const code = loopItemExpr(expr.var_name, expr.path);
      return !isLoopItemOwned(expr.var_name, ctx) && expr.path.length === 0 ? `*${code}` : code;
    }
    case "param":
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return `!${emitIrExpr(expr, ctx)}.is_empty()`;
    case "op_call":
    case "method_call": {
      const code = emitIrExpr(expr, ctx);
      return expr.is_list ? `!${code}.is_empty()` : code;
    }
    default:
      return emitIrExpr(expr, ctx);
  }
}
