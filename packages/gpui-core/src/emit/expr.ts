import {
  StaticEvalError,
  matchHrefToRoute,
  parseHrefUrl,
  toSnakeCase,
  type IrExpr,
  type LocalStateDecl,
  type LocalStructField,
  type LocalStructFieldKind,
} from "@draki/core";
import {
  STRING_RETURN_OPS,
  emitOpCall,
  emitOpVarExpr,
  emitReadOnlyFilter,
  exprUsesLoopIndex,
  exprUsesLoopItem,
  exprUsesOpVar,
  type BorrowedFilterResult,
  type OpEmitCallbacks,
} from "../ops_emit.ts";
import { resolveLoopItemRustType } from "./actions.ts";
import { isLoopItemOwned, type EmitViewContext } from "./context.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  loopItemExpr,
  resolveNestedStructFieldAndInitial,
  resolveUiStructModPrefix,
  statePathExpr,
  type StateSource,
} from "./primitives.ts";

export { exprUsesLoopIndex, exprUsesLoopItem, exprUsesOpVar };

export interface ResolvedUiStateField {
  decl: LocalStateDecl;
  fieldKind: LocalStateDecl["kind"] | LocalStructFieldKind;
  isScoped: boolean;
  isEmptyListInitial: boolean;
  structName?: string;
  structFields?: readonly LocalStructField[];
}

function findStructFieldsInTree(
  fields: readonly LocalStructField[],
  structName: string,
): readonly LocalStructField[] | undefined {
  for (const f of fields) {
    if ((f.kind === "struct" || f.kind === "struct_list") && f.struct_fields) {
      if (f.struct_name === structName) return f.struct_fields;
      const nested = findStructFieldsInTree(f.struct_fields, structName);
      if (nested) return nested;
    }
  }
  return undefined;
}

export function findUiStructFieldsByName(
  decls: readonly LocalStateDecl[] | undefined,
  structName: string | undefined,
): readonly LocalStructField[] | undefined {
  if (!decls || !structName) return undefined;
  for (const decl of decls) {
    if (decl.kind === "struct" || decl.kind === "struct_list") {
      if (decl.struct_name === structName) return decl.fields;
      const nested = findStructFieldsInTree(decl.fields, structName);
      if (nested) return nested;
    }
  }
  return undefined;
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
    return {
      decl,
      fieldKind: decl.kind,
      isScoped,
      isEmptyListInitial,
      ...(decl.kind === "struct" || decl.kind === "struct_list"
        ? { structName: decl.struct_name, structFields: decl.fields }
        : {}),
    };
  }

  if (path.length >= 2 && decl.kind === "struct") {
    const resolved = resolveNestedStructFieldAndInitial(
      decl.fields,
      decl.initial,
      path.slice(1),
    );
    if (!resolved) return undefined;
    const { field, initialValue } = resolved;
    const isEmptyListInitial =
      (field.kind === "string_list" || field.kind === "struct_list") &&
      (!Array.isArray(initialValue) || initialValue.length === 0);
    return {
      decl,
      fieldKind: field.kind,
      isScoped,
      isEmptyListInitial,
      ...(field.struct_name ? { structName: field.struct_name } : {}),
      ...(field.struct_fields ? { structFields: field.struct_fields } : {}),
    };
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

function isStringRustType(rustType: string | undefined): boolean {
  return rustType !== undefined && /^(?:&(?:'\w+\s+)?)?(?:String|str)$/.test(rustType.trim());
}

/**
 * Emits a borrowed key (`&str`, or `&String` for computed keys) for a `scoped_by_key` lookup,
 * avoiding the `String` allocation of {@link emitKeyStringExpr} for string literals and
 * `String`-typed loop item fields (`HashMap<String, _>::get` accepts `&str` via `Borrow<str>`).
 */
export function emitKeyStrRefExpr(keyExpr: IrExpr, ctx: EmitViewContext): string {
  if (keyExpr.kind === "literal_string") {
    return escapeRustString(keyExpr.value);
  }
  if (
    keyExpr.kind === "loop_item" &&
    isStringRustType(resolveLoopItemRustType(keyExpr.var_name, keyExpr.path, ctx))
  ) {
    return `AsRef::<str>::as_ref(&${loopItemExpr(keyExpr.var_name, keyExpr.path)})`;
  }
  return `&${emitKeyStringExpr(keyExpr, ctx)}`;
}

/**
 * Emits a `gpui::SharedString` key for keyed `<For key={...}>` element IDs: `new_static` for
 * literals, `SharedString::new(&str)` (inline, 0 allocs for <= 23 bytes) for string-typed
 * loop items, else a conversion of the owned key `String`.
 */
export function emitKeySharedStringExpr(keyExpr: IrExpr, ctx: EmitViewContext): string {
  if (keyExpr.kind === "literal_string") {
    return `gpui::SharedString::new_static(${escapeRustString(keyExpr.value)})`;
  }
  if (
    keyExpr.kind === "loop_item" &&
    isStringRustType(resolveLoopItemRustType(keyExpr.var_name, keyExpr.path, ctx))
  ) {
    return `gpui::SharedString::new(&${loopItemExpr(keyExpr.var_name, keyExpr.path)})`;
  }
  return `gpui::SharedString::from(${emitKeyStringExpr(keyExpr, ctx)})`;
}

/** Emits a state field expression supporting unscoped, `scoped_by_index`, and `scoped_by_key` decls. */
export function emitStatePathExpr(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
  indexVar?: string,
  keyExpr?: IrExpr,
): string {
  const keyStrRefExpr = keyExpr ? emitKeyStrRefExpr(keyExpr, ctx) : undefined;
  return statePathExpr(path, ctx, source, indexVar, keyStrRefExpr);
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

const gpuiOpEmitCallbacks: OpEmitCallbacks = {
  emitExpr: emitIrExpr,
  emitBool: emitIrBoolExpr,
  emitStatePath: emitStatePathExpr,
  lookupDecl: lookupStateDecl,
  lookupFieldKind: (path, c, src) => resolveUiStateField(path, c, src)?.fieldKind,
  lookupStructFields: (path, c, src) => resolveUiStateField(path, c, src)?.structFields,
  isScopedTempState: (stateExpr, c) => {
    const info = resolveUiStateField(
      stateExpr.path,
      c,
      stateExpr.source,
      stateExpr.index_var,
      stateExpr.key_expr,
    );
    return Boolean(info?.isScoped && !info.isEmptyListInitial);
  },
  isScopedSliceState: (stateExpr, c) => {
    const info = resolveUiStateField(
      stateExpr.path,
      c,
      stateExpr.source,
      stateExpr.index_var,
      stateExpr.key_expr,
    );
    return Boolean(info?.isScoped && info.isEmptyListInitial);
  },
};

export function emitIrReadOnlyFilter(
  expr: Extract<IrExpr, { kind: "op_call" }>,
  ctx: EmitViewContext,
  allowTemp: boolean,
): BorrowedFilterResult {
  return emitReadOnlyFilter(expr, ctx, gpuiOpEmitCallbacks, allowTemp);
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
    case "literal_struct":
      return emitLiteralStructIrExpr(expr.struct_name, expr.fields, ctx);
    case "literal_struct_list":
      return emitLiteralStructListIrExpr(expr.struct_name, expr.items, ctx);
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
      return emitOpCall(expr, ctx, gpuiOpEmitCallbacks);
  }
}

function emitLiteralStructFieldValue(
  fieldExpr: IrExpr,
  fieldMeta: LocalStructField | undefined,
  ctx: EmitViewContext,
): string {
  if (fieldMeta) {
    switch (fieldMeta.kind) {
      case "bool":
        return emitIrBoolExpr(fieldExpr, ctx);
      case "int":
        return fieldExpr.kind === "literal_number"
          ? String(Math.round(fieldExpr.value))
          : `(${emitIrExpr(fieldExpr, ctx)}) as i32`;
      case "float":
        return fieldExpr.kind === "literal_number"
          ? formatFloat(fieldExpr.value)
          : `(${emitIrExpr(fieldExpr, ctx)}) as f32`;
      case "string": {
        if (fieldExpr.kind === "literal_string") {
          return `${escapeRustString(fieldExpr.value)}.to_string()`;
        }
        const code = emitIrExpr(fieldExpr, ctx);
        if (
          fieldExpr.kind === "op_call" &&
          STRING_RETURN_OPS.has(fieldExpr.op) &&
          !ctx.hoistPool?.isHoistedIdent(code)
        ) {
          return code;
        }
        return `(${code}).to_string()`;
      }
      case "string_list": {
        if (fieldExpr.kind === "literal_string_list") return emitIrExpr(fieldExpr, ctx);
        if (fieldExpr.kind === "state") {
          const code = emitStatePathExpr(
            fieldExpr.path,
            ctx,
            fieldExpr.source,
            fieldExpr.index_var,
            fieldExpr.key_expr,
          );
          const info = resolveUiStateField(
            fieldExpr.path,
            ctx,
            fieldExpr.source,
            fieldExpr.index_var,
            fieldExpr.key_expr,
          );
          if (info?.isScoped) {
            return info.isEmptyListInitial ? `${code}.to_vec()` : code;
          }
          return `${code}.clone()`;
        }
        return `(${emitIrExpr(fieldExpr, ctx)}).to_vec()`;
      }
      case "struct": {
        if (fieldExpr.kind === "literal_struct") {
          return emitLiteralStructIrExpr(
            fieldExpr.struct_name ?? fieldMeta.struct_name,
            fieldExpr.fields,
            ctx,
            fieldMeta.struct_fields,
          );
        }
        if (fieldExpr.kind === "state") {
          const code = emitStatePathExpr(
            fieldExpr.path,
            ctx,
            fieldExpr.source,
            fieldExpr.index_var,
            fieldExpr.key_expr,
          );
          const info = resolveUiStateField(
            fieldExpr.path,
            ctx,
            fieldExpr.source,
            fieldExpr.index_var,
            fieldExpr.key_expr,
          );
          return info?.isScoped ? code : `${code}.clone()`;
        }
        return `${emitIrExpr(fieldExpr, ctx)}.clone()`;
      }
      case "struct_list": {
        if (fieldExpr.kind === "literal_struct_list") {
          return emitLiteralStructListIrExpr(
            fieldExpr.struct_name ?? fieldMeta.struct_name,
            fieldExpr.items,
            ctx,
            fieldMeta.struct_fields,
          );
        }
        if (fieldExpr.kind === "state") {
          const code = emitStatePathExpr(
            fieldExpr.path,
            ctx,
            fieldExpr.source,
            fieldExpr.index_var,
            fieldExpr.key_expr,
          );
          const info = resolveUiStateField(
            fieldExpr.path,
            ctx,
            fieldExpr.source,
            fieldExpr.index_var,
            fieldExpr.key_expr,
          );
          if (info?.isScoped) {
            return info.isEmptyListInitial ? `${code}.to_vec()` : code;
          }
          return `${code}.clone()`;
        }
        return `(${emitIrExpr(fieldExpr, ctx)}).to_vec()`;
      }
    }
  }
  if (fieldExpr.kind === "literal_string") {
    return `${escapeRustString(fieldExpr.value)}.to_string()`;
  }
  return emitIrExpr(fieldExpr, ctx);
}

export function emitLiteralStructIrExpr(
  structName: string | undefined,
  fields: Record<string, IrExpr>,
  ctx: EmitViewContext,
  knownFields?: readonly LocalStructField[],
): string {
  if (!structName) {
    throw new StaticEvalError(`literal_struct expression requires a struct_name.`);
  }
  const structIdent = assertIdent(structName, "struct name");
  const modPrefix = resolveUiStructModPrefix(ctx);
  const typePath = modPrefix
    ? `${assertIdent(modPrefix, "state module")}::${structIdent}`
    : structIdent;
  const schemaFields =
    knownFields ?? findUiStructFieldsByName(ctx.autoMessages?.decls, structName);
  const assigns = schemaFields
    ? schemaFields.map((f) => {
        const fIdent = assertIdent(f.rust_name, "struct field");
        const rawExpr = Object.prototype.hasOwnProperty.call(fields, f.rust_name)
          ? fields[f.rust_name]
          : fields[f.name];
        if (!rawExpr) {
          throw new StaticEvalError(
            `literal_struct "${structIdent}" is missing required field "${f.rust_name}".`,
          );
        }
        return `${fIdent}: ${emitLiteralStructFieldValue(rawExpr, f, ctx)}`;
      })
    : Object.entries(fields).map(([k, v]) => {
        const fIdent = assertIdent(toSnakeCase(k), "struct field");
        return `${fIdent}: ${emitLiteralStructFieldValue(v, undefined, ctx)}`;
      });
  return `${typePath} { ${assigns.join(", ")} }`;
}

export function emitLiteralStructListIrExpr(
  structName: string | undefined,
  items: ReadonlyArray<Record<string, IrExpr>>,
  ctx: EmitViewContext,
  knownFields?: readonly LocalStructField[],
): string {
  if (items.length === 0) {
    if (!structName) return "Vec::new()";
    const structIdent = assertIdent(structName, "struct name");
    const modPrefix = resolveUiStructModPrefix(ctx);
    const typePath = modPrefix
      ? `${assertIdent(modPrefix, "state module")}::${structIdent}`
      : structIdent;
    return `Vec::<${typePath}>::new()`;
  }
  const emitted = items.map((row) =>
    emitLiteralStructIrExpr(structName, row, ctx, knownFields),
  );
  return `vec![${emitted.join(", ")}]`;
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
    case "literal_struct":
      return "true";
    case "literal_struct_list":
      return String(expr.items.length > 0);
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
    case "op_call": {
      if (expr.is_list || expr.op === "filter") {
        const code =
          expr.op === "filter"
            ? emitIrReadOnlyFilter(expr, ctx, true).code
            : emitIrExpr(expr, ctx);
        return `!${code}.is_empty()`;
      }
      return emitIrExpr(expr, ctx);
    }
    case "method_call": {
      const code = emitIrExpr(expr, ctx);
      return expr.is_list ? `!${code}.is_empty()` : code;
    }
    default:
      return emitIrExpr(expr, ctx);
  }
}
