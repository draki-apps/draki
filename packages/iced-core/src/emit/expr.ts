import {
  StaticEvalError,
  matchHrefToRoute,
  parseHrefUrl,
  toSnakeCase,
  type IrExpr,
  type LocalStateDecl,
  type LocalStructField,
} from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import {
  emitBorrowedStrOp,
  emitOpCall,
  emitOpVarExpr,
  emitReadOnlyFilter,
  exprUsesLoopIndex,
  exprUsesLoopItem,
  exprUsesOpVar,
  isFilterOpCall,
  STRING_RETURN_OPS,
  type FilterOpCall,
  type OpEmitCallbacks,
  type ReadOnlyFilterResult,
} from "./ops.ts";
import {
  assertIdent,
  emitStateValueExpr,
  escapeRustString,
  findStructFieldsByName,
  formatFloat,
  getLoopVarInfo,
  isScopedLocalStateInfo,
  lookupEffectiveLocalStateKind,
  lookupLocalStateDecl,
  lookupLocalStateInfo,
  loopItemExpr,
  statePathExpr,
  structFieldRustType,
  type StateSource,
} from "./primitives.ts";

export { exprUsesLoopIndex, exprUsesLoopItem, exprUsesOpVar, isFilterOpCall };
export type { FilterOpCall, ReadOnlyFilterResult };

function lookupStateDecl(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateDecl | undefined {
  return lookupLocalStateDecl(path, ctx, source);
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

export function lookupContractGetterReturnType(
  method: string,
  ctx: EmitViewContext,
): string | undefined {
  const snake = toSnakeCase(method);
  return ctx.contract?.methods.find(
    (m) => m.kind === "getter" && (m.name === method || m.name === snake),
  )?.returnRustType;
}

export function isOwnedStringRustType(rustType: string | undefined): boolean {
  if (!rustType) return false;
  const t = rustType.trim();
  return t === "String" || t === "std::string::String" || t === "alloc::string::String";
}

export function isBorrowedStrRustType(rustType: string | undefined): boolean {
  return rustType !== undefined && /^&(?:'\w+\s+)?str$/.test(rustType.trim());
}

export function isStringOrStrRustType(rustType: string | undefined): boolean {
  return isOwnedStringRustType(rustType) || isBorrowedStrRustType(rustType);
}

export function isCopyScalarRustType(rustType: string | undefined): boolean {
  if (!rustType) return false;
  return /^(?:bool|char|f32|f64|i8|i16|i32|i64|i128|isize|u8|u16|u32|u64|u128|usize|\(\)|&(?:'\w+\s+)?str)$/.test(
    rustType.trim(),
  );
}

function extractVecInnerRustType(rustType: string | undefined): string | undefined {
  if (!rustType) return undefined;
  const t = rustType.trim();
  const vecMatch = /^(?:std::vec::|alloc::vec::)?Vec<([\s\S]+)>$/.exec(t);
  if (vecMatch) return vecMatch[1]!.trim();
  const sliceMatch = /^&(?:'\w+\s+)?\[([\s\S]+)\]$/.exec(t);
  if (sliceMatch) return sliceMatch[1]!.trim();
  return undefined;
}

function resolveStructPathRustType(
  baseRustType: string,
  path: readonly string[],
  ctx: EmitViewContext,
): string | undefined {
  let cur = baseRustType.trim();
  for (const seg of path) {
    const clean = cur.replace(/^&(?:'\w+\s+)?/, "").trim();
    const bare = clean.split("::").pop()!;
    const snakeSeg = toSnakeCase(seg);
    const contractStruct = ctx.contract?.structs?.find(
      (s) => s.name === clean || s.name === bare,
    );
    if (contractStruct) {
      const cf = contractStruct.fields.find((f) => f.name === seg || f.name === snakeSeg);
      if (!cf) return undefined;
      cur = cf.rustType;
      continue;
    }
    const uiFields = findStructFieldsByName(ctx.autoMessages?.decls, bare);
    if (uiFields) {
      const uf = uiFields.find(
        (f) => f.rust_name === seg || f.rust_name === snakeSeg || f.name === seg,
      );
      if (!uf) return undefined;
      cur = structFieldRustType(uf.kind, uf.struct_name);
      continue;
    }
    return undefined;
  }
  return cur;
}

export function resolveStateExprRustType(
  path: readonly string[],
  ctx: EmitViewContext,
  source?: StateSource,
): string | undefined {
  const info = lookupLocalStateInfo([...path], ctx, source);
  if (info) {
    if (info.structField) {
      return structFieldRustType(info.structField.kind, info.structField.struct_name);
    }
    const d = info.decl;
    switch (d.kind) {
      case "bool":
        return "bool";
      case "int":
        return "i32";
      case "float":
        return "f32";
      case "string":
      case "text_editor":
        return "String";
      case "string_list":
        return "Vec<String>";
      case "struct":
        return d.struct_name;
      case "struct_list":
        return `Vec<${d.struct_name}>`;
      default:
        return undefined;
    }
  }
  if (source !== "ui" && ctx.contract && path.length > 0) {
    const rootSeg = path[0]!;
    const rootSnake = toSnakeCase(rootSeg);
    const cf = ctx.contract.fields.find((f) => f.name === rootSeg || f.name === rootSnake);
    if (cf) {
      return path.length === 1
        ? cf.rustType
        : resolveStructPathRustType(cf.rustType, path.slice(1), ctx);
    }
  }
  return undefined;
}

export function resolveLoopItemRustType(
  varName: string,
  path: readonly string[],
  ctx: EmitViewContext,
): string | undefined {
  const base = ctx.loopVars?.get(varName)?.rustType;
  if (!base) return undefined;
  return path.length === 0 ? base : resolveStructPathRustType(base, path, ctx);
}

export function resolveListExprElementRustType(
  expr: IrExpr,
  ctx: EmitViewContext,
): string | undefined {
  switch (expr.kind) {
    case "state":
      return extractVecInnerRustType(resolveStateExprRustType(expr.path, ctx, expr.source));
    case "loop_item":
      return extractVecInnerRustType(resolveLoopItemRustType(expr.var_name, expr.path, ctx));
    case "literal_string_list":
      return "String";
    case "literal_struct_list":
      return expr.struct_name;
    case "method_call":
      return extractVecInnerRustType(lookupContractGetterReturnType(expr.method, ctx));
    case "op_call":
      if (
        (expr.op === "filter" || expr.op === "reverse") &&
        expr.args[0]
      ) {
        return resolveListExprElementRustType(expr.args[0], ctx);
      }
      return undefined;
    default:
      return undefined;
  }
}

export function emitKeyStringExpr(keyExpr: IrExpr, ctx: EmitViewContext): string {
  switch (keyExpr.kind) {
    case "literal_string":
      return `${escapeRustString(keyExpr.value)}.to_string()`;
    case "literal_number":
      return `${escapeRustString(String(keyExpr.value))}.to_string()`;
    case "literal_bool":
      return `${escapeRustString(String(keyExpr.value))}.to_string()`;
    case "loop_index":
      return `${assertIdent(keyExpr.var_name, "loop index")}.to_string()`;
    case "loop_item":
      return `${loopItemExpr(keyExpr.var_name, keyExpr.path)}.to_string()`;
    case "param":
      return `params.${assertIdent(keyExpr.name, "route param")}.to_string()`;
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return `${emitIrExpr(keyExpr, ctx)}.to_string()`;
    case "op_call": {
      const code = emitIrExpr(keyExpr, ctx);
      if (STRING_RETURN_OPS.has(keyExpr.op)) {
        return ctx.hoistPool?.isHoistedIdent(code) ? `${code}.clone()` : code;
      }
      return `format!("{}", ${code})`;
    }
    case "method_call": {
      const code = emitIrExpr(keyExpr, ctx);
      if (isOwnedStringRustType(lookupContractGetterReturnType(keyExpr.method, ctx))) {
        return ctx.hoistPool?.isHoistedIdent(code) ? `${code}.clone()` : code;
      }
      return `format!("{}", ${code})`;
    }
    default:
      return `format!("{}", ${emitIrExpr(keyExpr, ctx)})`;
  }
}

/**
 * Borrowed key expression for `HashMap<String, T>::get(...)`: never allocates for
 * string literals, route params, `String`-typed loop items / state fields, or route text.
 * Numeric/bool/index keys and computed ops still need an owned `String`, so they are emitted
 * as `&<owned>`.
 */
export function emitKeyRefExpr(keyExpr: IrExpr, ctx: EmitViewContext): string {
  switch (keyExpr.kind) {
    case "literal_string":
      return escapeRustString(keyExpr.value);
    case "param":
      return `params.${assertIdent(keyExpr.name, "route param")}`;
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return emitIrExpr(keyExpr, ctx);
    case "loop_item":
      if (isStringOrStrRustType(resolveLoopItemRustType(keyExpr.var_name, keyExpr.path, ctx))) {
        return `AsRef::<str>::as_ref(&${loopItemExpr(keyExpr.var_name, keyExpr.path)})`;
      }
      return `&${emitKeyStringExpr(keyExpr, ctx)}`;
    case "state": {
      const scoped = isScopedLocalStateInfo(
        keyExpr.path,
        ctx,
        keyExpr.source,
        keyExpr.index_var,
        keyExpr.key_expr,
      );
      if (scoped) {
        const effKind = scoped.structField ? scoped.structField.kind : scoped.decl.kind;
        if (effKind === "string") {
          return emitStateReadExpr(
            keyExpr.path,
            ctx,
            keyExpr.source,
            keyExpr.index_var,
            keyExpr.key_expr,
          );
        }
      } else if (isStringOrStrRustType(resolveStateExprRustType(keyExpr.path, ctx, keyExpr.source))) {
        const decl = lookupLocalStateDecl(keyExpr.path, ctx, keyExpr.source);
        if (decl?.kind === "text_editor" && ctx.autoMessages) {
          const cacheField = ctx.autoMessages.markTextEditorCached(decl.id);
          return `${ctx.uiReceiver ?? "state"}.${cacheField}.as_str()`;
        }
        return `AsRef::<str>::as_ref(&${statePathExpr(keyExpr.path, ctx, keyExpr.source)})`;
      }
      return `&${emitKeyStringExpr(keyExpr, ctx)}`;
    }
    default:
      return `&${emitKeyStringExpr(keyExpr, ctx)}`;
  }
}

export function emitStateReadExpr(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyExpr?: IrExpr,
): string {
  const keyCode = keyExpr ? emitKeyRefExpr(keyExpr, ctx) : undefined;
  return emitStateValueExpr(path, ctx, source, indexVar, keyCode, true);
}

function qualifyExprStructName(structName: string, ctx: EmitViewContext): string {
  const ident = assertIdent(structName, "struct");
  const modPath =
    ctx.uiModPath ??
    (() => {
      const mp = ctx.uiMsgPath ?? ctx.mode.msgPath;
      if (!mp) return undefined;
      const idx = mp.indexOf("::");
      return idx > 0 ? mp.slice(0, idx) : undefined;
    })();
  return modPath ? `${assertIdent(modPath, "module")}::${ident}` : ident;
}

function emitLiteralStructFieldValue(
  valExpr: IrExpr,
  field: LocalStructField | undefined,
  ctx: EmitViewContext,
): string {
  if (field) {
    switch (field.kind) {
      case "bool":
        return emitIrBoolExpr(valExpr, ctx);
      case "int":
        return valExpr.kind === "literal_number"
          ? `${Math.round(valExpr.value)}`
          : `(${emitIrExpr(valExpr, ctx)}) as i32`;
      case "float":
        return valExpr.kind === "literal_number"
          ? formatFloat(valExpr.value)
          : `(${emitIrExpr(valExpr, ctx)}) as f32`;
      case "string":
        if (valExpr.kind === "literal_string") {
          return `${escapeRustString(valExpr.value)}.to_string()`;
        }
        return `(${emitIrExpr(valExpr, ctx)}).to_string()`;
      case "string_list":
        if (valExpr.kind === "literal_string_list") {
          return valExpr.values.length === 0
            ? "Vec::new()"
            : `vec![${valExpr.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
        }
        return `${emitIrExpr(valExpr, ctx)}.clone()`;
      case "struct":
        if (valExpr.kind === "literal_struct") {
          return emitLiteralStructExpr(
            valExpr.struct_name ?? field.struct_name,
            valExpr.fields,
            field.struct_fields,
            ctx,
          );
        }
        return `${emitIrExpr(valExpr, ctx)}.clone()`;
      case "struct_list":
        if (valExpr.kind === "literal_struct_list") {
          return emitLiteralStructListExpr(
            valExpr.struct_name ?? field.struct_name,
            valExpr.items,
            field.struct_fields,
            ctx,
          );
        }
        return `${emitIrExpr(valExpr, ctx)}.clone()`;
    }
  }
  if (valExpr.kind === "literal_string") return `${escapeRustString(valExpr.value)}.to_string()`;
  if (valExpr.kind === "literal_struct") {
    return emitLiteralStructExpr(valExpr.struct_name, valExpr.fields, undefined, ctx);
  }
  if (valExpr.kind === "literal_struct_list") {
    return emitLiteralStructListExpr(valExpr.struct_name, valExpr.items, undefined, ctx);
  }
  return emitIrExpr(valExpr, ctx);
}

function emitLiteralStructExpr(
  structName: string | undefined,
  fieldsObj: Record<string, IrExpr>,
  schemaFields: readonly LocalStructField[] | undefined,
  ctx: EmitViewContext,
): string {
  if (!structName) {
    throw new StaticEvalError(`literal_struct expression requires struct_name.`);
  }
  const qualName = qualifyExprStructName(structName, ctx);
  const resolvedFields =
    schemaFields ?? findStructFieldsByName(ctx.autoMessages?.decls, structName);
  if (resolvedFields) {
    const assigns = resolvedFields.map((f) => {
      const rf = assertIdent(toSnakeCase(f.rust_name), "struct field");
      const valExpr = Object.prototype.hasOwnProperty.call(fieldsObj, f.rust_name)
        ? fieldsObj[f.rust_name]!
        : fieldsObj[f.name]!;
      return `${rf}: ${emitLiteralStructFieldValue(valExpr, f, ctx)}`;
    });
    return `${qualName} { ${assigns.join(", ")} }`;
  }
  const assigns = Object.entries(fieldsObj).map(([k, v]) => {
    const rf = assertIdent(toSnakeCase(k), "struct field");
    return `${rf}: ${emitLiteralStructFieldValue(v, undefined, ctx)}`;
  });
  return `${qualName} { ${assigns.join(", ")} }`;
}

function emitLiteralStructListExpr(
  structName: string | undefined,
  items: ReadonlyArray<Record<string, IrExpr>>,
  schemaFields: readonly LocalStructField[] | undefined,
  ctx: EmitViewContext,
): string {
  if (items.length === 0) {
    return structName ? `Vec::<${qualifyExprStructName(structName, ctx)}>::new()` : "Vec::new()";
  }
  const emitted = items.map((row) =>
    emitLiteralStructExpr(structName, row, schemaFields, ctx),
  );
  return `vec![${emitted.join(", ")}]`;
}

export function emitIrExpr(expr: IrExpr, ctx: EmitViewContext): string {
  switch (expr.kind) {
    case "state":
      return emitStateReadExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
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
    case "literal_string_list": {
      const items = expr.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
      return `vec![${items}]`;
    }
    case "literal_struct":
      return emitLiteralStructExpr(expr.struct_name, expr.fields, undefined, ctx);
    case "literal_struct_list":
      return emitLiteralStructListExpr(expr.struct_name, expr.items, undefined, ctx);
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
      return emitOpCall(expr, ctx, opEmitCallbacks());
  }
}

function opEmitCallbacks(): OpEmitCallbacks {
  return {
    emitExpr: emitIrExpr,
    emitBool: emitIrBoolExpr,
    emitStateRead: emitStateReadExpr,
    lookupDecl: lookupStateDecl,
  };
}

/**
 * Emits a zero-allocation borrowed `&str` expression for a non-hoisted `str_trim` /
 * `select_str` op call. When `allowTemp` is `false`, only `'static` and view-lifetime (`'a`)
 * borrows are returned so the slice may be passed to `iced::widget::text(...)` / `span(...)`.
 */
export function emitIrBorrowedStrOpExpr(
  expr: IrExpr,
  ctx: EmitViewContext,
  allowTemp: boolean,
): string | undefined {
  if (expr.kind !== "op_call" || ctx.hoistPool?.isEligible(expr)) return undefined;
  return emitBorrowedStrOp(expr, ctx, opEmitCallbacks(), allowTemp) ?? undefined;
}

/**
 * Emits a `filter` op in a read-only position (`<For each>`, truthiness, ...) as a
 * borrowed `draki_ops::filter_ref` when safe; see `emitReadOnlyFilter` in `ops.ts`.
 */
export function emitReadOnlyFilterExpr(
  expr: FilterOpCall,
  ctx: EmitViewContext,
  scalar: boolean,
): ReadOnlyFilterResult {
  return emitReadOnlyFilter(expr, ctx, opEmitCallbacks(), scalar);
}

/** List-returning `draki_ops` operators (truthy when non-empty). */
const LIST_RETURN_OPS: ReadonlySet<string> = new Set(["filter", "map", "reverse"]);

function emitCallArg(arg: IrExpr, ctx: EmitViewContext): string {
  if (arg.kind === "state") {
    if (isScopedLocalStateInfo(arg.path, ctx, arg.source, arg.index_var, arg.key_expr)) {
      return emitStateReadExpr(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    }
    const code = statePathExpr(arg.path, ctx, arg.source);
    const effectiveKind = lookupEffectiveLocalStateKind(arg.path, ctx, arg.source);
    if (effectiveKind === "text_editor") {
      if (ctx.autoMessages && arg.path.length === 1) {
        const cacheField = ctx.autoMessages.markTextEditorCached(arg.path[0]!);
        return `&${ctx.uiReceiver ?? "state"}.${cacheField}`;
      }
      return `&${code}.text()`;
    }
    if (effectiveKind === "bool" || effectiveKind === "int" || effectiveKind === "float") {
      return code;
    }
    return `&${code}`;
  }
  if (arg.kind === "loop_item") {
    const code = loopItemExpr(arg.var_name, arg.path);
    return getLoopVarInfo(arg.var_name, ctx).owned || arg.path.length > 0 ? `&${code}` : code;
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
    case "literal_struct":
      return "true";
    case "literal_struct_list":
      return String(expr.items.length > 0);
    case "literal_number":
      return String(expr.value !== 0);
    case "state": {
      const code = emitStateReadExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
      const effectiveKind = lookupEffectiveLocalStateKind(expr.path, ctx, expr.source);
      if (
        effectiveKind === "string" ||
        effectiveKind === "string_list" ||
        effectiveKind === "struct_list"
      ) {
        return `!${code}.is_empty()`;
      }
      if (effectiveKind === "text_editor") {
        const decl = lookupStateDecl(expr.path, ctx, expr.source);
        if (decl) {
          const cacheField = ctx.autoMessages!.markTextEditorCached(decl.id);
          return `!${ctx.uiReceiver ?? "state"}.${cacheField}.is_empty()`;
        }
      }
      if (effectiveKind === "int") return `${code} != 0`;
      if (effectiveKind === "float") return `${code} != 0.0_f32`;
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
      return !getLoopVarInfo(expr.var_name, ctx).owned && expr.path.length === 0
        ? `*${code}`
        : code;
    }
    case "op_call":
      if (isFilterOpCall(expr)) {
        // List truthiness only reads the filter result: borrow, never clone.
        return `!${emitReadOnlyFilterExpr(expr, ctx, true).code}.is_empty()`;
      }
      if (expr.is_list || LIST_RETURN_OPS.has(expr.op)) {
        return `!${emitIrExpr(expr, ctx)}.is_empty()`;
      }
      return emitIrExpr(expr, ctx);
    case "method_call":
      return expr.is_list ? `!${emitIrExpr(expr, ctx)}.is_empty()` : emitIrExpr(expr, ctx);
    default:
      return emitIrExpr(expr, ctx);
  }
}
