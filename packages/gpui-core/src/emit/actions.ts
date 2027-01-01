import {
  StaticEvalError,
  toPascalCase,
  toSnakeCase,
  type IrExpr,
  type IrValue,
  type LocalStateDecl,
  type LocalStructField,
  type LocalStructFieldKind,
  type PrimitiveTag,
  type RustContractSpec,
} from "@draki/core";
import {
  COPY_RETURN_OPS,
  STRING_RETURN_OPS,
  USIZE_RETURN_OPS,
} from "../ops_emit.ts";
import type { ActionPayloadArg } from "../state_emit.ts";
import { isLoopItemOwned, type EmitViewContext } from "./context.ts";
import {
  emitIrBoolExpr,
  emitIrExpr,
  emitKeyStringExpr,
  emitLiteralStructIrExpr,
  emitLiteralStructListIrExpr,
  emitStatePathExpr,
  findUiStructFieldsByName,
  resolveUiStateField,
} from "./expr.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  loopItemExpr,
  resolveUiStructModPrefix,
  type StateSource,
} from "./primitives.ts";

const COPY_SCALAR_RUST_TYPES: ReadonlySet<string> = new Set([
  "bool",
  "usize",
  "isize",
  "i8",
  "u8",
  "i16",
  "u16",
  "i32",
  "u32",
  "i64",
  "u64",
  "i128",
  "u128",
  "f32",
  "f64",
  "char",
  "()",
]);

/** Returns `true` when `rustType` is a known Rust `Copy` scalar (or `Option` of a `Copy` scalar). */
export function isCopyScalarRustType(rustType: string | undefined): boolean {
  if (!rustType) return false;
  const norm = rustType.trim().replace(/^::/, "");
  if (COPY_SCALAR_RUST_TYPES.has(norm)) return true;
  const primMatch = /^(?:std|core)::primitive::([a-z0-9]+)$/.exec(norm);
  if (primMatch && COPY_SCALAR_RUST_TYPES.has(primMatch[1]!)) return true;
  for (const optPrefix of ["Option<", "std::option::Option<", "core::option::Option<"]) {
    if (norm.startsWith(optPrefix) && norm.endsWith(">")) {
      return isCopyScalarRustType(norm.slice(optPrefix.length, -1));
    }
  }
  return false;
}

function findTopLevelDelimiter(src: string, ch: string): number {
  let depth = 0;
  for (let i = 0; i < src.length; i++) {
    const c = src[i]!;
    if (c === "<" || c === "[" || c === "(" || c === "{") depth++;
    else if (c === ">" || c === "]" || c === ")" || c === "}") depth = Math.max(0, depth - 1);
    else if (depth === 0 && c === ch) return i;
  }
  return -1;
}

/** Extracts element type `T` from `Vec<T>`, `&Vec<T>`, `&[T]`, or `[T; N]`. */
export function extractListElementRustType(rustType: string | undefined): string | undefined {
  if (!rustType) return undefined;
  const stripped = rustType.replace(/^(?:&\s*(?:'[A-Za-z0-9_]+\s+)?(?:mut\s+)?)*/, "").trim();
  if (stripped.startsWith("[") && stripped.endsWith("]")) {
    const inner = stripped.slice(1, -1);
    const semi = findTopLevelDelimiter(inner, ";");
    return (semi >= 0 ? inner.slice(0, semi) : inner).trim();
  }
  const norm = stripped.replace(/^::/, "");
  for (const prefix of ["Vec<", "std::vec::Vec<", "alloc::vec::Vec<"]) {
    if (norm.startsWith(prefix) && norm.endsWith(">")) {
      return norm.slice(prefix.length, -1).trim();
    }
  }
  return undefined;
}

function uiFieldKindToRustType(
  kind: LocalStateDecl["kind"] | LocalStructFieldKind,
  structName?: string,
): string | undefined {
  switch (kind) {
    case "bool":
      return "bool";
    case "int":
      return "i32";
    case "float":
    case "pane_grid":
      return "f32";
    case "string":
    case "markdown_items":
    case "qr_data":
      return "String";
    case "string_list":
    case "combo_box":
      return "Vec<String>";
    case "struct":
      return structName;
    case "struct_list":
      return structName ? `Vec<${structName}>` : undefined;
    case "text_editor":
      return undefined;
  }
}

function resolveStructPathRustType(
  baseRustType: string | undefined,
  path: readonly string[],
  ctx: EmitViewContext,
): string | undefined {
  let cur = baseRustType;
  for (const seg of path) {
    if (!cur) return undefined;
    const clean = cur.replace(/^(?:&\s*(?:'[A-Za-z0-9_]+\s+)?(?:mut\s+)?)*/, "").trim();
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
    const uiFields = findUiStructFieldsByName(ctx.autoMessages?.decls, bare);
    if (uiFields) {
      const uf = uiFields.find(
        (f) => f.rust_name === seg || f.rust_name === snakeSeg || f.name === seg,
      );
      if (!uf) return undefined;
      cur = uiFieldKindToRustType(uf.kind, uf.struct_name);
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
  indexVar?: string,
  keyExpr?: IrExpr,
): string | undefined {
  const uiInfo = resolveUiStateField([...path], ctx, source, indexVar, keyExpr);
  if (uiInfo) {
    return uiFieldKindToRustType(uiInfo.fieldKind, uiInfo.structName);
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
  const base = ctx.loopItemTypes?.get(varName);
  if (!base) return undefined;
  return path.length === 0 ? base : resolveStructPathRustType(base, path, ctx);
}

export function resolveListExprElementRustType(
  expr: IrExpr,
  ctx: EmitViewContext,
): string | undefined {
  switch (expr.kind) {
    case "state":
      return extractListElementRustType(
        resolveStateExprRustType(expr.path, ctx, expr.source, expr.index_var, expr.key_expr),
      );
    case "loop_item":
      return extractListElementRustType(resolveLoopItemRustType(expr.var_name, expr.path, ctx));
    case "literal_string_list":
      return "String";
    case "literal_struct_list":
      return expr.struct_name;
    case "method_call":
      return extractListElementRustType(
        ctx.contract?.methods.find((m) => m.name === expr.method)?.returnRustType,
      );
    case "op_call": {
      if (
        (expr.op === "filter" ||
          expr.op === "reverse" ||
          expr.op === "take" ||
          expr.op === "skip") &&
        expr.args[0]
      ) {
        return resolveListExprElementRustType(expr.args[0], ctx);
      }
      if (expr.op === "map" && expr.args[0] && expr.args[1]?.kind === "op_lambda") {
        const srcElem = resolveListExprElementRustType(expr.args[0], ctx);
        const body = expr.args[1].body;
        if (body.kind === "op_var") {
          return !body.path || body.path.length === 0
            ? srcElem
            : resolveStructPathRustType(srcElem, body.path, ctx);
        }
        if (body.kind === "op_call") {
          if (USIZE_RETURN_OPS.has(body.op)) return "usize";
          if (STRING_RETURN_OPS.has(body.op)) return "String";
          if (
            body.op === "num_add" ||
            body.op === "num_sub" ||
            body.op === "num_mul" ||
            body.op === "num_div" ||
            body.op === "num_rem"
          ) {
            return "f64";
          }
          if (COPY_RETURN_OPS.has(body.op)) return "bool";
        }
      }
      return undefined;
    }
    default:
      return undefined;
  }
}

function resolveContractVariantParamRustType(
  variant: string,
  argIndex: number,
  contract: RustContractSpec | undefined,
): string | undefined {
  if (!contract) return undefined;
  for (const m of contract.methods) {
    if (
      (m.kind === "action" || m.kind === "async_action" || m.kind === "callback") &&
      toPascalCase(m.name) === variant
    ) {
      return m.params[argIndex]?.rustType;
    }
  }
  for (const f of contract.fields) {
    if (f.autoSet && `Set${toPascalCase(f.name)}` === variant) {
      return argIndex === 0 ? f.rustType : undefined;
    }
  }
  return undefined;
}

/** Returns `true` when `val` is a unit action (does not expect an event payload argument). */
export function isUnitActionValue(val: IrValue): boolean {
  return (
    val.kind === "router_action" ||
    val.kind === "theme_action" ||
    val.kind === "route_action" ||
    val.kind === "local_action" ||
    val.kind === "combined_action" ||
    (val.kind === "contract_action" &&
      ((val.args && val.args.length > 0) || !val.acceptsPayload))
  );
}

function resolveMsgEnumPath(
  kind: "data" | "ui" | "default",
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
): string {
  const path =
    kind === "data"
      ? (ctx.dataMsgPath ?? ctx.mode.msgPath)
      : kind === "ui"
        ? (ctx.uiMsgPath ?? ctx.mode.msgPath)
        : ctx.mode.msgPath;
  if (!path) {
    throw new StaticEvalError(
      `<${tag} ${propName}> used in a stateless view without a paired .rs contract or useUiState().`,
    );
  }
  return path;
}

function wrapAppMessage(
  innerMsg: string,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
): string {
  if (!ctx.mode.appMsgVariant) {
    throw new StaticEvalError(
      `<${tag} ${propName}> used without a target AppMessage variant.`,
    );
  }
  return `AppMessage::${ctx.mode.appMsgVariant}(${innerMsg})`;
}

function emitContractActionArg(
  arg: IrExpr,
  enumType: string | undefined,
  ctx: EmitViewContext,
  expectedRustType?: string,
): string {
  const isCopyTarget = isCopyScalarRustType(expectedRustType);
  if (enumType && arg.kind === "literal_string") {
    const stateModPath = ctx.mode.stateModPath;
    const prefix = stateModPath ? `${stateModPath}::` : "";
    return `${prefix}${assertIdent(enumType, "contract enum")}::${assertIdent(toPascalCase(arg.value), "contract enum variant")}`;
  }
  if (arg.kind === "literal_string") return `${escapeRustString(arg.value)}.to_string()`;
  if (arg.kind === "param") {
    return `params.${assertIdent(arg.name, "route param")}.to_string()`;
  }
  if (arg.kind === "state") {
    const code = emitStatePathExpr(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    const info = resolveUiStateField(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    if (info) {
      if (
        info.fieldKind === "bool" ||
        info.fieldKind === "int" ||
        info.fieldKind === "float"
      ) {
        return code;
      }
      if (info.fieldKind === "text_editor") {
        return `${code}.text().to_string()`;
      }
      if (info.isScoped) {
        if (info.fieldKind === "string") return `${code}.to_string()`;
        if (info.fieldKind === "string_list" || info.fieldKind === "struct_list") {
          return info.isEmptyListInitial ? `${code}.to_vec()` : code;
        }
        if (info.fieldKind === "struct") return code;
      }
    }
    const stateRustTy = resolveStateExprRustType(
      arg.path,
      ctx,
      arg.source,
      arg.index_var,
      arg.key_expr,
    );
    if (isCopyTarget || isCopyScalarRustType(stateRustTy)) {
      return code;
    }
    return `${code}.clone()`;
  }
  if (arg.kind === "loop_item") {
    const itemExpr = loopItemExpr(arg.var_name, arg.path);
    const itemRustTy = resolveLoopItemRustType(arg.var_name, arg.path, ctx);
    if (isCopyTarget || isCopyScalarRustType(itemRustTy)) {
      return arg.path.length === 0 && !isLoopItemOwned(arg.var_name, ctx)
        ? `*${itemExpr}`
        : itemExpr;
    }
    return `${itemExpr}.clone()`;
  }
  if (
    arg.kind === "route_pathname" ||
    arg.kind === "route_hash" ||
    arg.kind === "route_query" ||
    arg.kind === "route_error_message" ||
    arg.kind === "theme_name"
  ) {
    return `${emitIrExpr(arg, ctx)}.to_string()`;
  }
  const code = emitIrExpr(arg, ctx);
  const isCopyExpr =
    isCopyTarget ||
    (arg.kind === "op_call" && (COPY_RETURN_OPS.has(arg.op) || USIZE_RETURN_OPS.has(arg.op))) ||
    (arg.kind === "method_call" &&
      isCopyScalarRustType(
        ctx.contract?.methods.find((m) => m.name === arg.method)?.returnRustType,
      ));
  if (ctx.hoistPool?.isHoistedIdent(code) && !isCopyExpr) {
    return `${code}.clone()`;
  }
  return code;
}

function isBorrowedScalarExpr(expr: IrExpr, ctx: EmitViewContext): boolean {
  return (
    (expr.kind === "loop_item" &&
      !isLoopItemOwned(expr.var_name, ctx) &&
      expr.path.length === 0) ||
    (expr.kind === "op_var" && (!expr.path || expr.path.length === 0))
  );
}

function emitStructConvertExpr(
  srcVar: string,
  targetStructName: string,
  targetFields: readonly LocalStructField[],
  modPrefix: string | undefined,
  srcFields?: readonly LocalStructField[],
  depth = 0,
): string {
  const structIdent = assertIdent(targetStructName, "struct name");
  const typePath = modPrefix
    ? `${assertIdent(modPrefix, "state module")}::${structIdent}`
    : structIdent;
  const assigns = targetFields.map((f) => {
    const fIdent = assertIdent(f.rust_name, "struct field");
    const srcField = srcFields?.find((sf) => sf.rust_name === f.rust_name || sf.name === f.name);
    const access = `${srcVar}.${fIdent}`;
    let valExpr: string;
    switch (f.kind) {
      case "bool":
        valExpr = access;
        break;
      case "int":
        valExpr = srcField?.kind === "int" ? access : `(${access}) as i32`;
        break;
      case "float":
        valExpr = srcField?.kind === "float" ? access : `(${access}) as f32`;
        break;
      case "string":
      case "string_list":
        valExpr = `${access}.clone()`;
        break;
      case "struct":
        if (!f.struct_name || !f.struct_fields || srcField?.struct_name === f.struct_name) {
          valExpr = `${access}.clone()`;
        } else {
          valExpr = emitStructConvertExpr(
            access,
            f.struct_name,
            f.struct_fields,
            modPrefix,
            srcField?.struct_fields,
            depth + 1,
          );
        }
        break;
      case "struct_list":
        if (!f.struct_name || !f.struct_fields || srcField?.struct_name === f.struct_name) {
          valExpr = `${access}.clone()`;
        } else {
          const itemVar = depth === 0 ? "__draki_it" : `__draki_it_${depth}`;
          const itemConv = emitStructConvertExpr(
            itemVar,
            f.struct_name,
            f.struct_fields,
            modPrefix,
            srcField?.struct_fields,
            depth + 1,
          );
          valExpr = `${access}.iter().map(|${itemVar}| ${itemConv}).collect::<Vec<_>>()`;
        }
        break;
    }
    return `${fIdent}: ${valExpr}`;
  });
  return `${typePath} { ${assigns.join(", ")} }`;
}

function emitDynamicActionArg(arg: ActionPayloadArg, ctx: EmitViewContext): string {
  switch (arg.kind) {
    case "bool":
      return emitIrBoolExpr(arg.expr, ctx);
    case "int":
    case "float": {
      if (arg.expr.kind === "literal_number") {
        return arg.kind === "float"
          ? formatFloat(arg.expr.value)
          : String(Math.round(arg.expr.value));
      }
      const rustTy = arg.kind === "float" ? "f32" : "i32";
      const code = emitIrExpr(arg.expr, ctx);
      const deref = isBorrowedScalarExpr(arg.expr, ctx) ? `(*${code})` : `(${code})`;
      return `${deref} as ${rustTy}`;
    }
    case "usize": {
      if (arg.expr.kind === "literal_number") {
        return `${Math.max(0, Math.trunc(arg.expr.value))}usize`;
      }
      if (arg.expr.kind === "loop_index") {
        return assertIdent(arg.expr.var_name, "loop index");
      }
      if (arg.expr.kind === "op_call" && USIZE_RETURN_OPS.has(arg.expr.op)) {
        return emitIrExpr(arg.expr, ctx);
      }
      if (
        arg.expr.kind === "state" &&
        resolveUiStateField(arg.expr.path, ctx, arg.expr.source, arg.expr.index_var, arg.expr.key_expr)
          ?.fieldKind === "int"
      ) {
        return `usize::try_from(${emitIrExpr(arg.expr, ctx)}).unwrap_or(usize::MAX)`;
      }
      const code = emitIrExpr(arg.expr, ctx);
      const numExpr = isBorrowedScalarExpr(arg.expr, ctx) ? `*${code}` : code;
      return `{ let __v = (${numExpr}) as f64; if __v.is_finite() && __v >= 0.0 { __v.round() as usize } else { usize::MAX } }`;
    }
    case "string": {
      const code = emitIrExpr(arg.expr, ctx);
      if (
        arg.expr.kind === "op_call" &&
        STRING_RETURN_OPS.has(arg.expr.op) &&
        !ctx.hoistPool?.isHoistedIdent(code)
      ) {
        return code;
      }
      return `(${code}).to_string()`;
    }
    case "string_list": {
      if (arg.expr.kind === "literal_string_list") {
        return emitIrExpr(arg.expr, ctx);
      }
      if (arg.expr.kind === "state") {
        const code = emitStatePathExpr(
          arg.expr.path,
          ctx,
          arg.expr.source,
          arg.expr.index_var,
          arg.expr.key_expr,
        );
        const info = resolveUiStateField(
          arg.expr.path,
          ctx,
          arg.expr.source,
          arg.expr.index_var,
          arg.expr.key_expr,
        );
        if (info?.isScoped) {
          return info.isEmptyListInitial ? `${code}.to_vec()` : code;
        }
        return `${code}.clone()`;
      }
      if (arg.expr.kind === "loop_item") {
        return `${loopItemExpr(arg.expr.var_name, arg.expr.path)}.to_vec()`;
      }
      const code = emitIrExpr(arg.expr, ctx);
      if (
        arg.expr.kind === "op_call" &&
        (arg.expr.op === "filter" || arg.expr.op === "reverse") &&
        !ctx.hoistPool?.isHoistedIdent(code)
      ) {
        return code;
      }
      return `(${code}).iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
    }
    case "struct": {
      if (arg.expr.kind === "literal_struct") {
        return emitLiteralStructIrExpr(
          arg.structName,
          arg.expr.fields,
          ctx,
          arg.structFields,
        );
      }
      const modPrefix = resolveUiStructModPrefix(ctx);
      if (arg.expr.kind === "state") {
        const code = emitStatePathExpr(
          arg.expr.path,
          ctx,
          arg.expr.source,
          arg.expr.index_var,
          arg.expr.key_expr,
        );
        const info = resolveUiStateField(
          arg.expr.path,
          ctx,
          arg.expr.source,
          arg.expr.index_var,
          arg.expr.key_expr,
        );
        if (info?.structName === arg.structName) {
          return info.isScoped ? code : `${code}.clone()`;
        }
        const bindExpr = info?.isScoped ? code : `&${code}`;
        const conv = emitStructConvertExpr(
          "__draki_src",
          arg.structName,
          arg.structFields,
          modPrefix,
          info?.structFields,
        );
        return `{ let __draki_src = ${bindExpr}; ${conv} }`;
      }
      if (arg.expr.kind === "loop_item") {
        const code = loopItemExpr(arg.expr.var_name, arg.expr.path);
        const conv = emitStructConvertExpr(
          "__draki_src",
          arg.structName,
          arg.structFields,
          modPrefix,
        );
        return `{ let __draki_src = &${code}; ${conv} }`;
      }
      const code = emitIrExpr(arg.expr, ctx);
      const conv = emitStructConvertExpr(
        "__draki_src",
        arg.structName,
        arg.structFields,
        modPrefix,
      );
      return `{ let __draki_src = ${code}; ${conv} }`;
    }
    case "struct_list": {
      if (arg.expr.kind === "literal_struct_list") {
        return emitLiteralStructListIrExpr(
          arg.structName,
          arg.expr.items,
          ctx,
          arg.structFields,
        );
      }
      const modPrefix = resolveUiStructModPrefix(ctx);
      if (arg.expr.kind === "state") {
        const code = emitStatePathExpr(
          arg.expr.path,
          ctx,
          arg.expr.source,
          arg.expr.index_var,
          arg.expr.key_expr,
        );
        const info = resolveUiStateField(
          arg.expr.path,
          ctx,
          arg.expr.source,
          arg.expr.index_var,
          arg.expr.key_expr,
        );
        if (info?.structName === arg.structName) {
          if (info.isScoped) {
            return info.isEmptyListInitial ? `${code}.to_vec()` : code;
          }
          return `${code}.clone()`;
        }
        const itemConv = emitStructConvertExpr(
          "__draki_it",
          arg.structName,
          arg.structFields,
          modPrefix,
          info?.structFields,
        );
        return `(${code}).iter().map(|__draki_it| ${itemConv}).collect::<Vec<_>>()`;
      }
      if (arg.expr.kind === "loop_item") {
        const code = loopItemExpr(arg.expr.var_name, arg.expr.path);
        const itemConv = emitStructConvertExpr(
          "__draki_it",
          arg.structName,
          arg.structFields,
          modPrefix,
        );
        return `(${code}).iter().map(|__draki_it| ${itemConv}).collect::<Vec<_>>()`;
      }
      const code = emitIrExpr(arg.expr, ctx);
      const itemConv = emitStructConvertExpr(
        "__draki_it",
        arg.structName,
        arg.structFields,
        modPrefix,
      );
      return `(${code}).iter().map(|__draki_it| ${itemConv}).collect::<Vec<_>>()`;
    }
  }
}

function emitLocalContractAction(
  val: Extract<IrValue, { kind: "contract_action" }>,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
): string {
  const enumPath = resolveMsgEnumPath("data", tag, propName, ctx);
  const variant = assertIdent(val.variant, "contract action variant");
  const variantWithArgs =
    val.args && val.args.length > 0
      ? `${variant}(${val.args
          .map((a, idx) =>
            emitContractActionArg(
              a,
              val.enumType,
              ctx,
              resolveContractVariantParamRustType(variant, idx, ctx.contract),
            ),
          )
          .join(", ")})`
      : variant;
  const inner = `${enumPath}::${variantWithArgs}`;
  return ctx.dataMsgWrap ? ctx.dataMsgWrap(inner) : inner;
}

function emitLocalUiAction(
  val: Extract<IrValue, { kind: "local_action" }>,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
): string {
  if (!ctx.autoMessages) {
    throw new StaticEvalError(
      `<${tag} ${propName}> uses useUiState() action outside an auto-state module.`,
    );
  }
  const enumPath = resolveMsgEnumPath("ui", tag, propName, ctx);
  const info = ctx.autoMessages.registerActionWithParams(val.ops);
  const callArgs: string[] = [
    ...info.indexVars.map((v) => assertIdent(v, "loop index")),
    ...info.keyExprs.map((ke) => emitKeyStringExpr(ke, ctx)),
    ...info.dynamicArgs.map((da) => emitDynamicActionArg(da, ctx)),
  ];
  const variantExpr =
    callArgs.length > 0 ? `${info.variantName}(${callArgs.join(", ")})` : info.variantName;
  const inner = `${enumPath}::${variantExpr}`;
  return ctx.uiMsgWrap ? ctx.uiMsgWrap(inner) : inner;
}

function emitRouteMessage(val: Extract<IrValue, { kind: "route_action" }>): string {
  switch (val.action) {
    case "push":
      return `RouterMessage::Push(Location::parse(${escapeRustString(val.href ?? "/")}))`;
    case "replace":
      return `RouterMessage::Replace(Location::parse(${escapeRustString(val.href ?? "/")}))`;
    case "back":
      return "RouterMessage::Back";
    case "forward":
      return "RouterMessage::Forward";
  }
}

/** Emits an owned `AppMessage` expression for a unit event handler (click, press, submit). */
export function emitAppMessageExpr(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
): string {
  if (val.kind === "router_action") {
    const routerVariant =
      val.action === "clear_error"
        ? "RouterMessage::ClearError"
        : val.action === "set_loading"
          ? `RouterMessage::SetLoading(${val.value})`
          : val.message === null
            ? "RouterMessage::SetError(None)"
            : `RouterMessage::SetError(Some(${escapeRustString(val.message)}.to_string()))`;
    return `AppMessage::Router(${routerVariant})`;
  }
  if (val.kind === "theme_action") {
    const themeVariant =
      val.action === "toggle"
        ? "ThemeMessage::Toggle"
        : val.action === "set_light"
          ? "ThemeMessage::SetLight"
          : val.action === "set_system"
            ? "ThemeMessage::SetSystem"
            : "ThemeMessage::SetDark";
    return `AppMessage::Theme(${themeVariant})`;
  }
  if (val.kind === "route_action") {
    return `AppMessage::Router(${emitRouteMessage(val)})`;
  }
  if (val.kind === "local_action") {
    return wrapAppMessage(emitLocalUiAction(val, tag, propName, ctx), tag, propName, ctx);
  }
  if (val.kind === "contract_action") {
    return wrapAppMessage(emitLocalContractAction(val, tag, propName, ctx), tag, propName, ctx);
  }
  if (val.kind === "combined_action") {
    if (val.actions.length === 0) {
      throw new StaticEvalError(`<${tag} ${propName}> combined action cannot be empty.`);
    }
    if (val.actions.length === 1) {
      return emitAppMessageExpr(val.actions[0]!, tag, propName, ctx);
    }
    const allUnitLocal = val.actions.every(
      (act) => act.kind === "contract_action" || act.kind === "local_action",
    );
    if (allUnitLocal && ctx.batchMsgCtor) {
      const innerMsgs = val.actions.map((act) =>
        act.kind === "contract_action"
          ? emitLocalContractAction(act, tag, propName, ctx)
          : emitLocalUiAction(act as Extract<IrValue, { kind: "local_action" }>, tag, propName, ctx),
      );
      return wrapAppMessage(
        `${ctx.batchMsgCtor}(vec![${innerMsgs.join(", ")}])`,
        tag,
        propName,
        ctx,
      );
    }
    const appMsgs = val.actions.map((act) => emitAppMessageExpr(act, tag, propName, ctx));
    return `AppMessage::Batch(vec![${appMsgs.join(", ")}])`;
  }
  throw new StaticEvalError(
    `<${tag} ${propName}> expected contract action, useUiState() action, router/route action (useRoute()), or theme action binding.`,
  );
}

function buildPayloadAppMessage(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  payloadExpr: string,
  hoistKeyForClosure: boolean,
): { preLet: string; msgExpr: string } {
  if (isUnitActionValue(val)) {
    return { preLet: "", msgExpr: emitAppMessageExpr(val, tag, propName, ctx) };
  }

  let variant: string;
  let enumPath: string;
  let wrap: ((inner: string) => string) | undefined;
  let argList = payloadExpr;
  let preLet = "";

  if (val.kind === "local_setter") {
    if (!ctx.autoMessages) {
      throw new StaticEvalError(
        `<${tag} ${propName}> uses useUiState() setter outside an auto-state module.`,
      );
    }
    const decl = ctx.autoMessages.decls.find((d) => d.id === val.field);
    const isKeyScoped = Boolean(
      val.key_expr && decl && "scoped_by_key" in decl && decl.scoped_by_key,
    );
    const isIndexScoped = Boolean(
      !isKeyScoped &&
        val.index_var &&
        decl &&
        "scoped_by_index" in decl &&
        decl.scoped_by_index,
    );
    const scopeMode = isKeyScoped ? "key" : isIndexScoped ? "index" : false;
    variant = ctx.autoMessages.registerSetter(val.field, val.formatTemplate, scopeMode);
    enumPath = resolveMsgEnumPath("ui", tag, propName, ctx);
    wrap = ctx.uiMsgWrap;
    if (isKeyScoped && val.key_expr) {
      const keyCode = emitKeyStringExpr(val.key_expr, ctx);
      if (hoistKeyForClosure) {
        preLet = `let __draki_scope_key = ${keyCode}; `;
        argList = `__draki_scope_key.clone(), ${payloadExpr}`;
      } else {
        argList = `${keyCode}, ${payloadExpr}`;
      }
    } else if (isIndexScoped && val.index_var) {
      argList = `${assertIdent(val.index_var, "loop index")}, ${payloadExpr}`;
    }
  } else if (val.kind === "local_widget_action") {
    if (!ctx.autoMessages) {
      throw new StaticEvalError(
        `<${tag} ${propName}> uses auto-managed widget action outside an auto-state module.`,
      );
    }
    variant = ctx.autoMessages.registerWidgetAction(
      val.field,
      val.widgetKind,
      val.syncMarkdownField,
      val.dirtyField,
    );
    enumPath = resolveMsgEnumPath("ui", tag, propName, ctx);
    wrap = ctx.uiMsgWrap;
  } else if (val.kind === "contract_action") {
    variant = assertIdent(val.variant, "contract action variant");
    enumPath = resolveMsgEnumPath("data", tag, propName, ctx);
    wrap = ctx.dataMsgWrap;
  } else {
    throw new StaticEvalError(
      `<${tag} ${propName}> expected contract action or useUiState() setter binding.`,
    );
  }

  const raw = `${enumPath}::${variant}(${argList})`;
  const inner = wrap ? wrap(raw) : raw;
  return { preLet, msgExpr: wrapAppMessage(inner, tag, propName, ctx) };
}

/**
 * Emits an `AppMessage` expression and optional pre-closure `let` binding for `'static`
 * callback closures so keyed setters evaluate their `String` scope key outside `move |...|`.
 */
export function emitPayloadAppMessageBinding(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  payloadExpr: string,
): { preLet: string; msgExpr: string } {
  return buildPayloadAppMessage(val, tag, propName, ctx, payloadExpr, true);
}

/** Emits an `AppMessage` expression taking payload variable `payloadExpr` (e.g. `val: String` or `checked: bool`). */
export function emitPayloadAppMessageExpr(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  payloadExpr: string,
): string {
  return buildPayloadAppMessage(val, tag, propName, ctx, payloadExpr, false).msgExpr;
}

/** Wraps an `AppMessage` expression in a GPUI `.on_click(...)` closure using `cx.entity()`. */
export function emitGpuiClickClosure(msgExpr: string): string {
  return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
}

/** Wraps an `AppMessage` expression in a GPUI `.on_mouse_down(...)` closure. */
export function emitGpuiMouseDownClosure(msgExpr: string): string {
  return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
}
