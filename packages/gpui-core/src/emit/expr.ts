import {
  StaticEvalError,
  matchHrefToRoute,
  parseHrefUrl,
  toSnakeCase,
  type IrExpr,
  type LocalStateDecl,
  type LocalStructFieldKind,
} from "@draki/core";
import {
  STRING_RETURN_OPS,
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
  loopItemExpr,
  statePathExpr,
  type StateSource,
} from "./primitives.ts";

export { exprUsesLoopIndex, exprUsesLoopItem, exprUsesOpVar };

export interface ResolvedUiStateField {
  decl: LocalStateDecl;
  fieldKind: LocalStateDecl["kind"] | LocalStructFieldKind;
  isScoped: boolean;
  isEmptyListInitial: boolean;
}

function lookupStateDecl(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateDecl | undefined {
  if (source === "data" || path.length !== 1 || !ctx.autoMessages) return undefined;
  const ident = toSnakeCase(path[0]!);
  return ctx.autoMessages.decls.find((d) => d.id === ident);
}

export function resolveUiStateField(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyExpr?: IrExpr,
): ResolvedUiStateField | undefined {
  if (source === "data" || !ctx.autoMessages || path.length === 0) return undefined;
  const rootIdent = toSnakeCase(path[0]!);
  const decl = ctx.autoMessages.decls.find((d) => d.id === rootIdent);
  if (!decl) return undefined;

  const isScoped = Boolean(
    ("scoped_by_key" in decl && decl.scoped_by_key && keyExpr) ||
      ("scoped_by_index" in decl && decl.scoped_by_index && indexVar),
  );

  if (path.length === 1) {
    const isEmptyListInitial =
      (decl.kind === "string_list" || decl.kind === "struct_list") &&
      decl.initial.length === 0;
    return { decl, fieldKind: decl.kind, isScoped, isEmptyListInitial };
  }

  if (path.length === 2 && decl.kind === "struct") {
    const fieldIdent = toSnakeCase(path[1]!);
    const field = decl.fields.find((f) => f.rust_name === fieldIdent);
    if (!field) return undefined;
    const initVal = Object.prototype.hasOwnProperty.call(decl.initial, field.rust_name)
      ? decl.initial[field.rust_name]
      : decl.initial[field.name];
    const isEmptyListInitial =
      field.kind === "string_list" && (!Array.isArray(initVal) || initVal.length === 0);
    return { decl, fieldKind: field.kind, isScoped, isEmptyListInitial };
  }

  return undefined;
}

/** Emits a `String` Rust expression for a keyed `<For key={...}>` / `scoped_by_key` lookup key. */
export function emitKeyStringExpr(keyExpr: IrExpr, ctx: EmitViewContext): string {
  if (keyExpr.kind === "literal_string") {
    return `${escapeRustString(keyExpr.value)}.to_string()`;
  }
  if (keyExpr.kind === "literal_number") {
    return `${escapeRustString(String(keyExpr.value))}.to_string()`;
  }
  if (keyExpr.kind === "literal_bool") {
    return `${escapeRustString(String(keyExpr.value))}.to_string()`;
  }
  if (keyExpr.kind === "loop_index") {
    return `${assertIdent(keyExpr.var_name, "loop index")}.to_string()`;
  }
  if (keyExpr.kind === "loop_item") {
    return `${loopItemExpr(keyExpr.var_name, keyExpr.path)}.to_string()`;
  }
  const code = emitIrExpr(keyExpr, ctx);
  if (
    keyExpr.kind === "op_call" &&
    STRING_RETURN_OPS.has(keyExpr.op) &&
    !ctx.hoistPool?.isHoistedIdent(code)
  ) {
    return code;
  }
  return `format!("{}", ${code})`;
}

/** Emits a state field expression supporting unscoped, `scoped_by_index`, and `scoped_by_key` decls. */
export function emitStatePathExpr(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyExpr?: IrExpr,
): string {
  const keyStrExpr = keyExpr ? emitKeyStringExpr(keyExpr, ctx) : undefined;
  return statePathExpr(path, ctx, source, indexVar, keyStrExpr);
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
      return emitStatePathExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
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
    case "literal_string_list": {
      if (expr.values.length === 0) return "Vec::<String>::new()";
      const items = expr.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
      return `vec![${items}]`;
    }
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
        emitStatePath: emitStatePathExpr,
        lookupDecl: lookupStateDecl,
        lookupFieldKind: (path, c, src) => resolveUiStateField(path, c, src)?.fieldKind,
      });
  }
}

function emitCallArg(arg: IrExpr, ctx: EmitViewContext): string {
  if (arg.kind === "state") {
    const code = emitStatePathExpr(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    const info = resolveUiStateField(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    if (info?.fieldKind === "text_editor") {
      return `${code}.text()`;
    }
    if (
      info?.fieldKind === "bool" ||
      info?.fieldKind === "int" ||
      info?.fieldKind === "float"
    ) {
      return code;
    }
    if (info?.isScoped && info.fieldKind === "string") {
      return code;
    }
    return `&${code}`;
  }
  if (arg.kind === "loop_item") {
    const code = loopItemExpr(arg.var_name, arg.path);
    return isLoopItemOwned(arg.var_name, ctx) || arg.path.length > 0 ? `&${code}` : code;
  }
  if (arg.kind === "op_var") return emitOpVarExpr(arg, true);
  return emitIrExpr(arg, ctx);
}

export function emitIrBoolExpr(expr: IrExpr, ctx: EmitViewContext): string {
  switch (expr.kind) {
    case "literal_bool":
      return String(expr.value);
    case "literal_string":
      return String(expr.value.length > 0);
    case "literal_string_list":
      return String(expr.values.length > 0);
    case "literal_number":
      return String(expr.value !== 0);
    case "state": {
      const code = emitStatePathExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
      const info = resolveUiStateField(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
      if (
        info?.fieldKind === "string" ||
        info?.fieldKind === "string_list" ||
        info?.fieldKind === "struct_list"
      ) {
        return `!${code}.is_empty()`;
      }
      if (info?.fieldKind === "text_editor") {
        return `!${code}.text().is_empty()`;
      }
      if (info?.fieldKind === "int") return `${code} != 0`;
      if (info?.fieldKind === "float") return `${code} != 0.0_f32`;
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
    default:
      return emitIrExpr(expr, ctx);
  }
}
