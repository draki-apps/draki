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
  COPY_RETURN_OPS,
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
  type StateSource,
} from "./primitives.ts";

export { exprUsesLoopIndex, exprUsesLoopItem, exprUsesOpVar };

function resolveUiModPath(ctx: EmitViewContext): string | undefined {
  const msgPath = ctx.uiMsgPath ?? ctx.mode.msgPath;
  if (!msgPath) return undefined;
  const sep = msgPath.lastIndexOf("::");
  return sep > 0 ? msgPath.slice(0, sep) : undefined;
}

export function lookupStateDecl(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateDecl | undefined {
  if (source === "data" || path.length === 0 || !ctx.autoMessages) return undefined;
  return ctx.autoMessages.decls.find((d) => d.id === path[0]);
}

export function lookupStateValueKind(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateDecl["kind"] | LocalStructFieldKind | undefined {
  const decl = lookupStateDecl(path, ctx, source);
  if (!decl) return undefined;
  if (path.length === 1) return decl.kind;
  if (path.length === 2 && decl.kind === "struct") {
    const fieldRustName = toSnakeCase(path[1]!);
    return decl.fields.find((f) => f.rust_name === fieldRustName)?.kind;
  }
  return undefined;
}

export function lookupScopedStateDecl(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyExpr?: IrExpr,
): LocalStateDecl | undefined {
  if ((!indexVar && !keyExpr) || source === "data" || path.length === 0 || !ctx.autoMessages) {
    return undefined;
  }
  const decl = ctx.autoMessages.decls.find((d) => d.id === path[0]);
  if (!decl) return undefined;
  if (path.length > 1 && decl.kind !== "struct") return undefined;
  if (keyExpr && "scoped_by_key" in decl && decl.scoped_by_key) return decl;
  if (indexVar && "scoped_by_index" in decl && decl.scoped_by_index) return decl;
  return undefined;
}

/** Emits a Rust `String` expression for a `key_expr` (`HashMap<String, T>` key). */
export function emitKeyStringExpr(expr: IrExpr, ctx: EmitViewContext): string {
  switch (expr.kind) {
    case "literal_string":
      return `${escapeRustString(expr.value)}.to_string()`;
    case "literal_number":
      return `${escapeRustString(String(expr.value))}.to_string()`;
    case "literal_bool":
      return `${escapeRustString(String(expr.value))}.to_string()`;
    case "loop_index":
      return `${assertIdent(expr.var_name, "loop index")}.to_string()`;
    case "loop_item":
      return `${loopItemExpr(expr.var_name, expr.path)}.to_string()`;
    case "state":
      return `${statePathExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr)}.to_string()`;
    case "param":
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return `${emitIrExpr(expr, ctx)}.to_string()`;
    case "op_call": {
      const code = emitIrExpr(expr, ctx);
      if (STRING_RETURN_OPS.has(expr.op) && !ctx.hoistPool?.isHoistedIdent(code)) {
        return code;
      }
      return `format!("{}", ${code})`;
    }
    default:
      return `format!("{}", ${emitIrExpr(expr, ctx)})`;
  }
}

export function statePathExpr(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyExpr?: IrExpr,
): string {
  const segments = path.map((seg) => assertIdent(toSnakeCase(seg), "field"));
  const recv =
    source === "data"
      ? (ctx.dataReceiver ?? "state")
      : source === "ui"
        ? (ctx.uiReceiver ?? "state")
        : "state";
  const basePath = `${recv}.${segments.join(".")}`;
  const scopedDecl = lookupScopedStateDecl(path, ctx, source, indexVar, keyExpr);
  if (scopedDecl) {
    const fieldIdent = segments[0]!;
    const mapExpr = `${recv}.${fieldIdent}`;
    const mapLookup =
      keyExpr && "scoped_by_key" in scopedDecl && scopedDecl.scoped_by_key
        ? `${mapExpr}.get(${emitKeyStringExpr(keyExpr, ctx)}.as_str())`
        : `${mapExpr}.get(&${assertIdent(indexVar!, "loop index")})`;

    switch (scopedDecl.kind) {
      case "bool":
        return `${mapLookup}.copied().unwrap_or(${scopedDecl.initial})`;
      case "int":
        return `${mapLookup}.copied().unwrap_or(${Math.round(scopedDecl.initial)}i32)`;
      case "float":
        return `${mapLookup}.copied().unwrap_or(${formatFloat(scopedDecl.initial)})`;
      case "string":
        return `${mapLookup}.map(|s| s.as_str()).unwrap_or(${escapeRustString(scopedDecl.initial)})`;
      case "string_list": {
        if (scopedDecl.initial.length === 0) {
          return `${mapLookup}.map(|v| v.as_slice()).unwrap_or(&[])`;
        }
        const items = scopedDecl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
        return `${mapLookup}.cloned().unwrap_or_else(|| vec![${items}])`;
      }
      case "struct": {
        if (segments.length === 2) {
          const fieldRustName = segments[1]!;
          const fieldMeta = scopedDecl.fields.find((f) => f.rust_name === fieldRustName);
          if (!fieldMeta) {
            throw new StaticEvalError(
              `Unknown struct field "${fieldRustName}" on useUiState("${scopedDecl.id}").`,
            );
          }
          const initVal = scopedDecl.initial[fieldRustName];
          switch (fieldMeta.kind) {
            case "bool":
              return `${mapLookup}.map(|__s| __s.${fieldRustName}).unwrap_or(${Boolean(initVal)})`;
            case "int":
              return `${mapLookup}.map(|__s| __s.${fieldRustName}).unwrap_or(${Math.round(Number(initVal))}i32)`;
            case "float":
              return `${mapLookup}.map(|__s| __s.${fieldRustName}).unwrap_or(${formatFloat(Number(initVal))})`;
            case "string":
              return `${mapLookup}.map(|__s| __s.${fieldRustName}.as_str()).unwrap_or(${escapeRustString(String(initVal))})`;
            case "string_list": {
              const initArr = Array.isArray(initVal) ? (initVal as string[]) : [];
              if (initArr.length === 0) {
                return `${mapLookup}.map(|__s| __s.${fieldRustName}.as_slice()).unwrap_or(&[])`;
              }
              const items = initArr.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
              return `${mapLookup}.map(|__s| __s.${fieldRustName}.clone()).unwrap_or_else(|| vec![${items}])`;
            }
          }
        }
        const uiModPath = resolveUiModPath(ctx);
        const defaultFn = uiModPath
          ? `${uiModPath}::__draki_default_${fieldIdent}`
          : `__draki_default_${fieldIdent}`;
        return `${mapLookup}.cloned().unwrap_or_else(${defaultFn})`;
      }
      case "struct_list": {
        if (scopedDecl.initial.length === 0) {
          return `${mapLookup}.map(|v| v.as_slice()).unwrap_or(&[])`;
        }
        const uiModPath = resolveUiModPath(ctx);
        const defaultFn = uiModPath
          ? `${uiModPath}::__draki_default_${fieldIdent}`
          : `__draki_default_${fieldIdent}`;
        return `${mapLookup}.cloned().unwrap_or_else(${defaultFn})`;
      }
    }
  }
  return basePath;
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
      return statePathExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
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
    case "literal_string_list":
      return `vec![${expr.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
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
        emitStatePath: statePathExpr,
        lookupValueKind: lookupStateValueKind,
      });
  }
}

function emitCallArg(arg: IrExpr, ctx: EmitViewContext): string {
  if (arg.kind === "state") {
    const code = statePathExpr(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    const valKind = lookupStateValueKind(arg.path, ctx, arg.source);
    if (valKind === "bool" || valKind === "int" || valKind === "float") return code;
    const scoped = lookupScopedStateDecl(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    if (scoped?.kind === "string") return code;
    if (scoped?.kind === "string_list" && scoped.initial.length === 0) return code;
    if (scoped?.kind === "struct_list" && scoped.initial.length === 0) return code;
    if (scoped?.kind === "struct" && arg.path.length === 2) {
      if (valKind === "string") return code;
      if (valKind === "string_list") {
        const initVal = scoped.initial[toSnakeCase(arg.path[1]!)];
        if (Array.isArray(initVal) && initVal.length === 0) return code;
      }
    }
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
    case "literal_string_list":
      return String(expr.values.length > 0);
    case "state": {
      const code = statePathExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
      const valKind = lookupStateValueKind(expr.path, ctx, expr.source);
      if (
        valKind === "string" ||
        valKind === "string_list" ||
        valKind === "struct_list" ||
        valKind === "text_editor" ||
        valKind === "combo_box" ||
        valKind === "markdown_items" ||
        valKind === "qr_data"
      ) {
        return `!${code}.is_empty()`;
      }
      if (valKind === "int") return `${code} != 0`;
      if (valKind === "float" || valKind === "pane_grid") return `${code} != 0.0_f32`;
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
