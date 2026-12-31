import {
  StaticEvalError,
  matchHrefToRoute,
  parseHrefUrl,
  toSnakeCase,
  type IrExpr,
  type LocalStateDecl,
  type LocalStructField,
  type LocalStructFieldKind,
  type LocalStructInitialRecord,
  type LocalStructInitialValue,
} from "@draki/core";
import {
  COPY_RETURN_OPS,
  STRING_RETURN_OPS,
  USIZE_RETURN_OPS,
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

export function lookupStructFieldByPath(
  fields: readonly LocalStructField[],
  rawPath: readonly string[],
): LocalStructField | undefined {
  let curFields = fields;
  let found: LocalStructField | undefined;
  for (let i = 0; i < rawPath.length; i++) {
    const seg = toSnakeCase(rawPath[i]!);
    const match = curFields.find((f) => f.rust_name === seg);
    if (!match) return undefined;
    if (i < rawPath.length - 1) {
      if (match.kind !== "struct" || !match.struct_fields) return undefined;
      curFields = match.struct_fields;
    } else {
      found = match;
    }
  }
  return found;
}

function searchStructFieldsByName(
  structName: string,
  fields: readonly LocalStructField[],
): LocalStructField[] | undefined {
  for (const f of fields) {
    if ((f.kind === "struct" || f.kind === "struct_list") && f.struct_fields) {
      if (f.struct_name === structName) return f.struct_fields;
      const nested = searchStructFieldsByName(structName, f.struct_fields);
      if (nested) return nested;
    }
  }
  return undefined;
}

export function findStructFieldsByName(
  structName: string,
  decls: readonly LocalStateDecl[] | undefined,
): LocalStructField[] | undefined {
  if (!decls) return undefined;
  for (const decl of decls) {
    if (decl.kind === "struct" || decl.kind === "struct_list") {
      if (decl.struct_name === structName) return decl.fields;
      const nested = searchStructFieldsByName(structName, decl.fields);
      if (nested) return nested;
    }
  }
  return undefined;
}

export function getStructInitialAtPath(
  initial: LocalStructInitialRecord,
  rawPath: readonly string[],
): LocalStructInitialValue | undefined {
  let cur: LocalStructInitialValue | undefined = initial;
  for (const rawSeg of rawPath) {
    const seg = toSnakeCase(rawSeg);
    if (cur && typeof cur === "object" && !Array.isArray(cur)) {
      cur = (cur as LocalStructInitialRecord)[seg];
    } else {
      return undefined;
    }
  }
  return cur;
}

export function isScopedEmptyListField(
  scoped: Extract<LocalStateDecl, { kind: "struct" }>,
  subPath: readonly string[],
): boolean {
  const fieldMeta = lookupStructFieldByPath(scoped.fields, subPath);
  if (!fieldMeta || (fieldMeta.kind !== "string_list" && fieldMeta.kind !== "struct_list")) {
    return false;
  }
  const initVal = getStructInitialAtPath(scoped.initial, subPath);
  return Array.isArray(initVal) && initVal.length === 0;
}

export function qualifyUiStructName(structName: string, ctx: EmitViewContext): string {
  const ident = assertIdent(structName, "struct");
  const uiModPath = resolveUiModPath(ctx);
  return uiModPath ? `${uiModPath}::${ident}` : ident;
}

export function lookupStateValueKind(
  path: string[],
  ctx: EmitViewContext,
  source?: StateSource,
): LocalStateDecl["kind"] | LocalStructFieldKind | undefined {
  const decl = lookupStateDecl(path, ctx, source);
  if (!decl) return undefined;
  if (path.length === 1) return decl.kind;
  if (path.length >= 2 && decl.kind === "struct") {
    return lookupStructFieldByPath(decl.fields, path.slice(1))?.kind;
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
        const uiModPath = resolveUiModPath(ctx);
        const defaultFn = uiModPath
          ? `${uiModPath}::__draki_default_${fieldIdent}`
          : `__draki_default_${fieldIdent}`;
        if (segments.length >= 2) {
          const subPath = segments.slice(1);
          const fieldMeta = lookupStructFieldByPath(scopedDecl.fields, subPath);
          if (!fieldMeta) {
            throw new StaticEvalError(
              `Unknown struct field "${subPath.join(".")}" on useUiState("${scopedDecl.id}").`,
            );
          }
          const dotted = subPath.join(".");
          const initVal = getStructInitialAtPath(scopedDecl.initial, subPath);
          switch (fieldMeta.kind) {
            case "bool":
              return `${mapLookup}.map(|__s| __s.${dotted}).unwrap_or(${Boolean(initVal)})`;
            case "int":
              return `${mapLookup}.map(|__s| __s.${dotted}).unwrap_or(${Math.round(Number(initVal))}i32)`;
            case "float":
              return `${mapLookup}.map(|__s| __s.${dotted}).unwrap_or(${formatFloat(Number(initVal))})`;
            case "string":
              return `${mapLookup}.map(|__s| __s.${dotted}.as_str()).unwrap_or(${escapeRustString(String(initVal ?? ""))})`;
            case "string_list": {
              const initArr = Array.isArray(initVal) ? (initVal as string[]) : [];
              if (initArr.length === 0) {
                return `${mapLookup}.map(|__s| __s.${dotted}.as_slice()).unwrap_or(&[])`;
              }
              const items = initArr.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
              return `${mapLookup}.map(|__s| __s.${dotted}.clone()).unwrap_or_else(|| vec![${items}])`;
            }
            case "struct":
              return `${mapLookup}.map(|__s| __s.${dotted}.clone()).unwrap_or_else(|| ${defaultFn}().${dotted})`;
            case "struct_list": {
              const initArr = Array.isArray(initVal) ? initVal : [];
              if (initArr.length === 0) {
                return `${mapLookup}.map(|__s| __s.${dotted}.as_slice()).unwrap_or(&[])`;
              }
              return `${mapLookup}.map(|__s| __s.${dotted}.clone()).unwrap_or_else(|| ${defaultFn}().${dotted})`;
            }
          }
        }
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
      return expr.values.length === 0
        ? "Vec::new()"
        : `vec![${expr.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
    case "literal_struct":
      return emitLiteralStructExpr(expr, ctx);
    case "literal_struct_list":
      return emitLiteralStructListExpr(expr, ctx);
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

function isBorrowedScalarIrExpr(expr: IrExpr, ctx: EmitViewContext): boolean {
  return (
    (expr.kind === "op_var" && (!expr.path || expr.path.length === 0)) ||
    (expr.kind === "loop_item" && !isLoopItemOwned(expr.var_name, ctx) && expr.path.length === 0)
  );
}

function emitUntypedFieldExpr(expr: IrExpr, ctx: EmitViewContext): string {
  if (expr.kind === "literal_string") return `${escapeRustString(expr.value)}.to_string()`;
  if (expr.kind === "literal_number") {
    return Number.isInteger(expr.value) ? `${Math.round(expr.value)}i32` : formatFloat(expr.value);
  }
  return emitIrExpr(expr, ctx);
}

function emitLiteralStructExpr(
  expr: Extract<IrExpr, { kind: "literal_struct" }>,
  ctx: EmitViewContext,
): string {
  if (!expr.struct_name) {
    throw new StaticEvalError(`literal_struct expression is missing struct_name.`);
  }
  const fields = findStructFieldsByName(expr.struct_name, ctx.autoMessages?.decls);
  if (fields) {
    return emitTypedFieldValue(
      expr,
      {
        name: expr.struct_name,
        rust_name: expr.struct_name,
        kind: "struct",
        struct_name: expr.struct_name,
        struct_fields: fields,
      },
      ctx,
    ).argExpr;
  }
  const qualified = qualifyUiStructName(expr.struct_name, ctx);
  const inits = Object.entries(expr.fields).map(
    ([k, v]) => `${assertIdent(k, "struct field")}: ${emitUntypedFieldExpr(v, ctx)}`,
  );
  return `${qualified} { ${inits.join(", ")} }`;
}

function emitLiteralStructListExpr(
  expr: Extract<IrExpr, { kind: "literal_struct_list" }>,
  ctx: EmitViewContext,
): string {
  if (expr.items.length === 0) {
    return expr.struct_name
      ? `Vec::<${qualifyUiStructName(expr.struct_name, ctx)}>::new()`
      : "Vec::new()";
  }
  if (!expr.struct_name) {
    throw new StaticEvalError(`literal_struct_list expression is missing struct_name.`);
  }
  const fields = findStructFieldsByName(expr.struct_name, ctx.autoMessages?.decls);
  if (fields) {
    return emitTypedFieldValue(
      expr,
      {
        name: expr.struct_name,
        rust_name: expr.struct_name,
        kind: "struct_list",
        struct_name: expr.struct_name,
        struct_fields: fields,
      },
      ctx,
    ).argExpr;
  }
  const items = expr.items.map((item) =>
    emitLiteralStructExpr(
      { kind: "literal_struct", struct_name: expr.struct_name, fields: item },
      ctx,
    ),
  );
  return `vec![${items.join(", ")}]`;
}

/** Emits a typed Rust payload value (`{ rustType, argExpr }`) for a struct field or local state op. */
export function emitTypedFieldValue(
  expr: IrExpr,
  field: LocalStructField,
  ctx: EmitViewContext,
): { rustType: string; argExpr: string } {
  switch (field.kind) {
    case "bool":
      return { rustType: "bool", argExpr: emitIrBoolExpr(expr, ctx) };
    case "float": {
      if (expr.kind === "literal_number") {
        return { rustType: "f32", argExpr: formatFloat(expr.value) };
      }
      if (expr.kind === "loop_index") {
        return {
          rustType: "f32",
          argExpr: `(${assertIdent(expr.var_name, "loop index")}) as f32`,
        };
      }
      const code = emitIrExpr(expr, ctx);
      return {
        rustType: "f32",
        argExpr: isBorrowedScalarIrExpr(expr, ctx) ? `(*${code}) as f32` : `(${code}) as f32`,
      };
    }
    case "int": {
      if (expr.kind === "literal_number") {
        return { rustType: "i32", argExpr: `${Math.round(expr.value)}i32` };
      }
      if (expr.kind === "loop_index") {
        return {
          rustType: "i32",
          argExpr: `(${assertIdent(expr.var_name, "loop index")}) as i32`,
        };
      }
      const code = emitIrExpr(expr, ctx);
      const deref = isBorrowedScalarIrExpr(expr, ctx) ? `(*${code})` : `(${code})`;
      if (expr.kind === "op_call" && USIZE_RETURN_OPS.has(expr.op)) {
        return { rustType: "i32", argExpr: `${deref} as i32` };
      }
      if (expr.kind === "state" && lookupStateValueKind(expr.path, ctx, expr.source) === "int") {
        return { rustType: "i32", argExpr: code };
      }
      return { rustType: "i32", argExpr: `(${deref} as f64).round() as i32` };
    }
    case "string": {
      if (expr.kind === "literal_string") {
        return { rustType: "String", argExpr: `${escapeRustString(expr.value)}.to_string()` };
      }
      const code = emitIrExpr(expr, ctx);
      if (
        expr.kind === "op_call" &&
        STRING_RETURN_OPS.has(expr.op) &&
        !ctx.hoistPool?.isHoistedIdent(code)
      ) {
        return { rustType: "String", argExpr: code };
      }
      return { rustType: "String", argExpr: `${code}.to_string()` };
    }
    case "string_list": {
      if (expr.kind === "literal_string_list") {
        return {
          rustType: "Vec<String>",
          argExpr:
            expr.values.length === 0
              ? "Vec::new()"
              : `vec![${expr.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`,
        };
      }
      if (expr.kind === "state") {
        return {
          rustType: "Vec<String>",
          argExpr: `${statePathExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr)}.iter().map(ToString::to_string).collect::<Vec<String>>()`,
        };
      }
      if (expr.kind === "loop_item") {
        return {
          rustType: "Vec<String>",
          argExpr: `${loopItemExpr(expr.var_name, expr.path)}.iter().map(ToString::to_string).collect::<Vec<String>>()`,
        };
      }
      const code = emitIrExpr(expr, ctx);
      return {
        rustType: "Vec<String>",
        argExpr: ctx.hoistPool?.isHoistedIdent(code)
          ? `${code}.iter().map(ToString::to_string).collect::<Vec<String>>()`
          : `(${code}).into_iter().map(|v| v.to_string()).collect::<Vec<String>>()`,
      };
    }
    case "struct": {
      const structName =
        field.struct_name ?? (expr.kind === "literal_struct" ? expr.struct_name : undefined);
      if (!structName) {
        throw new StaticEvalError(`Struct field "${field.name}" is missing struct_name.`);
      }
      const rustType = assertIdent(structName, "struct");
      if (expr.kind === "literal_struct") {
        const qualified = qualifyUiStructName(structName, ctx);
        const subFields =
          field.struct_fields ?? findStructFieldsByName(structName, ctx.autoMessages?.decls);
        if (subFields) {
          const inits = subFields.map((sf) => {
            const subExpr = expr.fields[sf.rust_name];
            if (!subExpr) {
              throw new StaticEvalError(
                `Struct literal for "${structName}" is missing field "${sf.rust_name}".`,
              );
            }
            const fIdent = assertIdent(sf.rust_name, "struct field");
            return `${fIdent}: ${emitTypedFieldValue(subExpr, sf, ctx).argExpr}`;
          });
          return { rustType, argExpr: `${qualified} { ${inits.join(", ")} }` };
        }
        const inits = Object.entries(expr.fields).map(
          ([k, v]) => `${assertIdent(k, "struct field")}: ${emitUntypedFieldExpr(v, ctx)}`,
        );
        return { rustType, argExpr: `${qualified} { ${inits.join(", ")} }` };
      }
      if (expr.kind === "state") {
        const code = statePathExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
        const scoped = lookupScopedStateDecl(
          expr.path,
          ctx,
          expr.source,
          expr.index_var,
          expr.key_expr,
        );
        return { rustType, argExpr: scoped ? code : `${code}.clone()` };
      }
      if (expr.kind === "loop_item") {
        return { rustType, argExpr: `${loopItemExpr(expr.var_name, expr.path)}.clone()` };
      }
      const code = emitIrExpr(expr, ctx);
      const needsClone = expr.kind === "op_var" || Boolean(ctx.hoistPool?.isHoistedIdent(code));
      return { rustType, argExpr: needsClone ? `${code}.clone()` : code };
    }
    case "struct_list": {
      const structName =
        field.struct_name ?? (expr.kind === "literal_struct_list" ? expr.struct_name : undefined);
      if (!structName) {
        throw new StaticEvalError(`Struct list field "${field.name}" is missing struct_name.`);
      }
      const structIdent = assertIdent(structName, "struct");
      const rustType = `Vec<${structIdent}>`;
      if (expr.kind === "literal_struct_list") {
        if (expr.items.length === 0) {
          return { rustType, argExpr: "Vec::new()" };
        }
        const itemField: LocalStructField = {
          name: field.name,
          rust_name: field.rust_name,
          kind: "struct",
          struct_name: structName,
          ...(field.struct_fields ? { struct_fields: field.struct_fields } : {}),
        };
        const items = expr.items.map(
          (item) =>
            emitTypedFieldValue(
              { kind: "literal_struct", struct_name: structName, fields: item },
              itemField,
              ctx,
            ).argExpr,
        );
        return { rustType, argExpr: `vec![${items.join(", ")}]` };
      }
      if (expr.kind === "state") {
        const code = statePathExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr);
        const scoped = lookupScopedStateDecl(
          expr.path,
          ctx,
          expr.source,
          expr.index_var,
          expr.key_expr,
        );
        if (scoped?.kind === "struct_list" && expr.path.length === 1) {
          return {
            rustType,
            argExpr: scoped.initial.length === 0 ? `${code}.to_vec()` : code,
          };
        }
        if (scoped?.kind === "struct" && expr.path.length >= 2) {
          return {
            rustType,
            argExpr: isScopedEmptyListField(scoped, expr.path.slice(1)) ? `${code}.to_vec()` : code,
          };
        }
        return { rustType, argExpr: `${code}.clone()` };
      }
      if (expr.kind === "loop_item") {
        return { rustType, argExpr: `${loopItemExpr(expr.var_name, expr.path)}.to_vec()` };
      }
      const code = emitIrExpr(expr, ctx);
      const needsToVec = expr.kind === "op_var" || Boolean(ctx.hoistPool?.isHoistedIdent(code));
      return { rustType, argExpr: needsToVec ? `${code}.to_vec()` : code };
    }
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
    if (scoped?.kind === "struct" && arg.path.length >= 2) {
      if (valKind === "string") return code;
      if (isScopedEmptyListField(scoped, arg.path.slice(1))) return code;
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
    case "literal_struct":
      return "true";
    case "literal_struct_list":
      return String(expr.items.length > 0);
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
