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

export interface LazyGpuiClosurePlan {
  readonly preLets: readonly string[];
  readonly lazyMsgExpr: string;
}

interface LazyCaptureEntry {
  readonly varName: string;
  readonly initExpr: string;
  isCopy: boolean;
}

class LazyCapturePool {
  readonly entries: LazyCaptureEntry[] = [];
  private readonly byInit = new Map<string, LazyCaptureEntry>();
  private nextIdx = 0;

  capture(initExpr: string, isCopy: boolean): string {
    let entry = this.byInit.get(initExpr);
    if (!entry) {
      const varName = `__draki_cap_${this.nextIdx++}`;
      entry = { varName, initExpr, isCopy };
      this.byInit.set(initExpr, entry);
      this.entries.push(entry);
    } else if (!isCopy) {
      entry.isCopy = false;
    }
    return entry.isCopy ? entry.varName : `${entry.varName}.clone()`;
  }

  toPreLets(): string[] {
    return this.entries.map((e) => `let ${e.varName} = ${e.initExpr};`);
  }
}

let lastLazyClosurePlan: { forMsgExpr: string; plan: LazyGpuiClosurePlan } | undefined;

function setLazyGpuiClosurePlan(msgExpr: string, plan: LazyGpuiClosurePlan): void {
  lastLazyClosurePlan = { forMsgExpr: msgExpr, plan };
}

/**
 * Consumes a pending lazy closure plan registered by the immediately preceding
 * {@link emitAppMessageExpr} call for `<For>` rows or multi-action batches so `AppMessage` /
 * `Vec<Message>` is constructed inside the event closure instead of eagerly per render frame.
 */
export function takeLazyGpuiClosurePlan(msgExpr: string): LazyGpuiClosurePlan | undefined {
  const pending = lastLazyClosurePlan;
  lastLazyClosurePlan = undefined;
  if (!pending || pending.forMsgExpr !== msgExpr) return undefined;
  return pending.plan;
}

function isInClosureConstructibleExpr(arg: IrExpr): boolean {
  return (
    arg.kind === "literal_bool" ||
    arg.kind === "literal_number" ||
    arg.kind === "literal_string" ||
    arg.kind === "literal_string_list" ||
    arg.kind === "loop_index"
  );
}

function isContractArgCopy(
  arg: IrExpr,
  ctx: EmitViewContext,
  expectedRustType?: string,
): boolean {
  if (isCopyScalarRustType(expectedRustType)) return true;
  if (arg.kind === "literal_bool" || arg.kind === "literal_number" || arg.kind === "loop_index") {
    return true;
  }
  if (arg.kind === "state") {
    const info = resolveUiStateField(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    if (info && (info.fieldKind === "bool" || info.fieldKind === "int" || info.fieldKind === "float")) {
      return true;
    }
    const stateRustTy = resolveStateExprRustType(
      arg.path,
      ctx,
      arg.source,
      arg.index_var,
      arg.key_expr,
    );
    return isCopyScalarRustType(stateRustTy);
  }
  if (arg.kind === "loop_item") {
    return isCopyScalarRustType(resolveLoopItemRustType(arg.var_name, arg.path, ctx));
  }
  if (arg.kind === "op_call" && (COPY_RETURN_OPS.has(arg.op) || USIZE_RETURN_OPS.has(arg.op))) {
    return true;
  }
  if (arg.kind === "method_call") {
    return isCopyScalarRustType(
      ctx.contract?.methods.find((m) => m.name === arg.method)?.returnRustType,
    );
  }
  return false;
}

function emitLocalContractActionPair(
  val: Extract<IrValue, { kind: "contract_action" }>,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  pool: LazyCapturePool | undefined,
): { eager: string; lazy: string } {
  const enumPath = resolveMsgEnumPath("data", tag, propName, ctx);
  const variant = assertIdent(val.variant, "contract action variant");
  let eagerArgs: string[] = [];
  let lazyArgs: string[] = [];
  if (val.args && val.args.length > 0) {
    for (let idx = 0; idx < val.args.length; idx++) {
      const a = val.args[idx]!;
      const expectedTy = resolveContractVariantParamRustType(variant, idx, ctx.contract);
      const eagerArg = emitContractActionArg(a, val.enumType, ctx, expectedTy);
      eagerArgs.push(eagerArg);
      if (!pool || isInClosureConstructibleExpr(a) || isStaticAppMessageExpr(eagerArg)) {
        lazyArgs.push(eagerArg);
      } else {
        lazyArgs.push(pool.capture(eagerArg, isContractArgCopy(a, ctx, expectedTy)));
      }
    }
  }
  const eagerVariant =
    eagerArgs.length > 0 ? `${variant}(${eagerArgs.join(", ")})` : variant;
  const lazyVariant =
    lazyArgs.length > 0 ? `${variant}(${lazyArgs.join(", ")})` : variant;
  const eagerInner = `${enumPath}::${eagerVariant}`;
  const lazyInner = `${enumPath}::${lazyVariant}`;
  return {
    eager: ctx.dataMsgWrap ? ctx.dataMsgWrap(eagerInner) : eagerInner,
    lazy: ctx.dataMsgWrap ? ctx.dataMsgWrap(lazyInner) : lazyInner,
  };
}

function emitLocalUiActionPair(
  val: Extract<IrValue, { kind: "local_action" }>,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  pool: LazyCapturePool | undefined,
): { eager: string; lazy: string } {
  if (!ctx.autoMessages) {
    throw new StaticEvalError(
      `<${tag} ${propName}> uses useUiState() action outside an auto-state module.`,
    );
  }
  const enumPath = resolveMsgEnumPath("ui", tag, propName, ctx);
  const info = ctx.autoMessages.registerActionWithParams(val.ops);
  const eagerArgs: string[] = [];
  const lazyArgs: string[] = [];
  for (const v of info.indexVars) {
    const ident = assertIdent(v, "loop index");
    eagerArgs.push(ident);
    lazyArgs.push(ident);
  }
  for (const ke of info.keyExprs) {
    const eagerKey = emitKeyStringExpr(ke, ctx);
    eagerArgs.push(eagerKey);
    if (!pool || isInClosureConstructibleExpr(ke) || isStaticAppMessageExpr(eagerKey)) {
      lazyArgs.push(eagerKey);
    } else {
      lazyArgs.push(pool.capture(eagerKey, false));
    }
  }
  for (const da of info.dynamicArgs) {
    const eagerDyn = emitDynamicActionArg(da, ctx);
    eagerArgs.push(eagerDyn);
    const isCopy =
      da.kind === "bool" || da.kind === "int" || da.kind === "float" || da.kind === "usize";
    if (!pool || isInClosureConstructibleExpr(da.expr) || isStaticAppMessageExpr(eagerDyn)) {
      lazyArgs.push(eagerDyn);
    } else {
      lazyArgs.push(pool.capture(eagerDyn, isCopy));
    }
  }
  const eagerVariant =
    eagerArgs.length > 0 ? `${info.variantName}(${eagerArgs.join(", ")})` : info.variantName;
  const lazyVariant =
    lazyArgs.length > 0 ? `${info.variantName}(${lazyArgs.join(", ")})` : info.variantName;
  const eagerInner = `${enumPath}::${eagerVariant}`;
  const lazyInner = `${enumPath}::${lazyVariant}`;
  return {
    eager: ctx.uiMsgWrap ? ctx.uiMsgWrap(eagerInner) : eagerInner,
    lazy: ctx.uiMsgWrap ? ctx.uiMsgWrap(lazyInner) : lazyInner,
  };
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

function emitAppMessageExprPair(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  pool: LazyCapturePool | undefined,
): { eager: string; lazy: string } {
  if (val.kind === "router_action") {
    const routerVariant =
      val.action === "clear_error"
        ? "RouterMessage::ClearError"
        : val.action === "set_loading"
          ? `RouterMessage::SetLoading(${val.value})`
          : val.message === null
            ? "RouterMessage::SetError(None)"
            : `RouterMessage::SetError(Some(${escapeRustString(val.message)}.to_string()))`;
    const expr = `AppMessage::Router(${routerVariant})`;
    return { eager: expr, lazy: expr };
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
    const expr = `AppMessage::Theme(${themeVariant})`;
    return { eager: expr, lazy: expr };
  }
  if (val.kind === "route_action") {
    const expr = `AppMessage::Router(${emitRouteMessage(val)})`;
    return { eager: expr, lazy: expr };
  }
  if (val.kind === "local_action") {
    const pair = emitLocalUiActionPair(val, tag, propName, ctx, pool);
    return {
      eager: wrapAppMessage(pair.eager, tag, propName, ctx),
      lazy: wrapAppMessage(pair.lazy, tag, propName, ctx),
    };
  }
  if (val.kind === "contract_action") {
    const pair = emitLocalContractActionPair(val, tag, propName, ctx, pool);
    return {
      eager: wrapAppMessage(pair.eager, tag, propName, ctx),
      lazy: wrapAppMessage(pair.lazy, tag, propName, ctx),
    };
  }
  if (val.kind === "combined_action") {
    if (val.actions.length === 0) {
      throw new StaticEvalError(`<${tag} ${propName}> combined action cannot be empty.`);
    }
    if (val.actions.length === 1) {
      return emitAppMessageExprPair(val.actions[0]!, tag, propName, ctx, pool);
    }
    const allUnitLocal = val.actions.every(
      (act) => act.kind === "contract_action" || act.kind === "local_action",
    );
    if (allUnitLocal && ctx.batchMsgCtor) {
      const innerPairs = val.actions.map((act) =>
        act.kind === "contract_action"
          ? emitLocalContractActionPair(act, tag, propName, ctx, pool)
          : emitLocalUiActionPair(
              act as Extract<IrValue, { kind: "local_action" }>,
              tag,
              propName,
              ctx,
              pool,
            ),
      );
      return {
        eager: wrapAppMessage(
          `${ctx.batchMsgCtor}(vec![${innerPairs.map((p) => p.eager).join(", ")}])`,
          tag,
          propName,
          ctx,
        ),
        lazy: wrapAppMessage(
          `${ctx.batchMsgCtor}(vec![${innerPairs.map((p) => p.lazy).join(", ")}])`,
          tag,
          propName,
          ctx,
        ),
      };
    }
    const appPairs = val.actions.map((act) =>
      emitAppMessageExprPair(act, tag, propName, ctx, pool),
    );
    return {
      eager: `AppMessage::Batch(vec![${appPairs.map((p) => p.eager).join(", ")}])`,
      lazy: `AppMessage::Batch(vec![${appPairs.map((p) => p.lazy).join(", ")}])`,
    };
  }
  throw new StaticEvalError(
    `<${tag} ${propName}> expected contract action, useUiState() action, router/route action (useRoute()), or theme action binding.`,
  );
}

/** Emits an owned `AppMessage` expression for a unit event handler (click, press, submit). */
export function emitAppMessageExpr(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
): string {
  lastLazyClosurePlan = undefined;
  const shouldPlanLazy =
    Boolean(ctx.idCounter) &&
    ((ctx.loopIndexVars?.length ?? 0) > 0 ||
      (val.kind === "combined_action" && val.actions.length > 1));
  const pool = shouldPlanLazy ? new LazyCapturePool() : undefined;
  const { eager, lazy } = emitAppMessageExprPair(val, tag, propName, ctx, pool);
  if (pool && !isStaticAppMessageExpr(eager)) {
    setLazyGpuiClosurePlan(eager, {
      preLets: pool.toPreLets(),
      lazyMsgExpr: lazy,
    });
  }
  return eager;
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
    const eager = emitAppMessageExpr(val, tag, propName, ctx);
    const plan = takeLazyGpuiClosurePlan(eager);
    if (hoistKeyForClosure && plan) {
      return {
        preLet: plan.preLets.length > 0 ? `${plan.preLets.join(" ")} ` : "",
        msgExpr: plan.lazyMsgExpr,
      };
    }
    return { preLet: "", msgExpr: eager };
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

function isStaticLiteralIrExpr(expr: IrExpr): boolean {
  return (
    expr.kind === "literal_bool" ||
    expr.kind === "literal_string" ||
    expr.kind === "literal_number" ||
    expr.kind === "literal_string_list"
  );
}

/**
 * Returns `true` when `val` emits an `AppMessage` built only from type paths and literals, so the
 * message can be constructed lazily inside a `'static` event closure instead of every frame.
 *
 * Conservative IR-level check: `useUiState()` actions (`local_action`) and any action whose
 * arguments read state, loop items, params, or route/theme values return `false`.
 */
export function isStaticActionValue(val: IrValue): boolean {
  switch (val.kind) {
    case "router_action":
    case "theme_action":
    case "route_action":
      return true;
    case "contract_action":
      return (
        (!val.acceptsPayload || (val.args !== undefined && val.args.length > 0)) &&
        (val.args ?? []).every(isStaticLiteralIrExpr)
      );
    case "combined_action":
      return val.actions.length > 0 && val.actions.every(isStaticActionValue);
    default:
      return false;
  }
}

type StaticMsgToken =
  | { kind: "str" }
  | { kind: "num" }
  | { kind: "path"; segs: string[] }
  | { kind: "punct"; value: string };

const STATIC_MSG_NUMBER_RE =
  /^[0-9][0-9_]*(?:\.[0-9][0-9_]*)?(?:[eE][+-]?[0-9]+)?(?:_?(?:[iu](?:8|16|32|64|128|size)|f32|f64))?/;
const STATIC_MSG_IDENT_RE = /^[A-Za-z_][A-Za-z0-9_]*/;
const STATIC_MSG_FORBIDDEN_SEGS: ReadonlySet<string> = new Set(["self", "Self", "super"]);

function tokenizeStaticMsgExpr(src: string): StaticMsgToken[] | undefined {
  const tokens: StaticMsgToken[] = [];
  let i = 0;
  while (i < src.length) {
    const c = src[i]!;
    if (c === " " || c === "\n" || c === "\t" || c === "\r") {
      i++;
      continue;
    }
    if (c === '"') {
      let j = i + 1;
      while (j < src.length && src[j] !== '"') j += src[j] === "\\" ? 2 : 1;
      if (j >= src.length) return undefined;
      tokens.push({ kind: "str" });
      i = j + 1;
      continue;
    }
    if (/[0-9]/.test(c)) {
      const m = STATIC_MSG_NUMBER_RE.exec(src.slice(i));
      if (!m) return undefined;
      tokens.push({ kind: "num" });
      i += m[0].length;
      continue;
    }
    if (src.startsWith(".to_string()", i)) {
      tokens.push({ kind: "punct", value: ".to_string()" });
      i += ".to_string()".length;
      continue;
    }
    if (src.startsWith("vec![", i)) {
      tokens.push({ kind: "punct", value: "vec![" });
      i += "vec![".length;
      continue;
    }
    if (c === "(" || c === ")" || c === "," || c === "]" || c === "-") {
      tokens.push({ kind: "punct", value: c });
      i++;
      continue;
    }
    const leadingColons = src.startsWith("::", i);
    const identStart = leadingColons ? i + 2 : i;
    const first = STATIC_MSG_IDENT_RE.exec(src.slice(identStart));
    if (!first) return undefined;
    const segs = leadingColons ? ["", first[0]] : [first[0]];
    let j = identStart + first[0].length;
    while (src.startsWith("::", j)) {
      const seg = STATIC_MSG_IDENT_RE.exec(src.slice(j + 2));
      if (!seg) return undefined; // turbofish or malformed path
      segs.push(seg[0]);
      j += 2 + seg[0].length;
    }
    if (segs.some((s) => STATIC_MSG_FORBIDDEN_SEGS.has(s) || s.startsWith("__"))) {
      return undefined;
    }
    tokens.push({ kind: "path", segs });
    i = j;
  }
  return tokens;
}

function isUpperIdent(seg: string): boolean {
  return /^[A-Z]/.test(seg);
}

/**
 * Returns `true` when `msgExpr` is provably free of borrowed runtime locals: it only contains
 * enum/struct-variant paths (`a::B::C`), string/number/bool literals, `"..".to_string()`,
 * `Some(..)`/`None`, `vec![..]`, and `Location::parse("..")`. Any bare lowercase identifier
 * (`state`, loop items, `params`, `router`, `theme_mode`, `__draki_*` hoists, loop indices),
 * field access, or method call other than literal `.to_string()` makes it non-static.
 */
export function isStaticAppMessageExpr(msgExpr: string): boolean {
  const tokens = tokenizeStaticMsgExpr(msgExpr);
  if (!tokens || tokens.length === 0) return false;
  let pos = 0;
  const peekPunct = (value: string): boolean => {
    const t = tokens[pos];
    return t?.kind === "punct" && t.value === value;
  };
  const parseList = (close: string): boolean => {
    if (peekPunct(close)) {
      pos++;
      return true;
    }
    for (;;) {
      if (!parseExpr()) return false;
      if (peekPunct(",")) {
        pos++;
        if (peekPunct(close)) {
          pos++;
          return true;
        }
        continue;
      }
      if (peekPunct(close)) {
        pos++;
        return true;
      }
      return false;
    }
  };
  const parseExpr = (): boolean => {
    const t = tokens[pos++];
    if (!t) return false;
    if (t.kind === "str") {
      if (peekPunct(".to_string()")) pos++;
      return true;
    }
    if (t.kind === "num") return true;
    if (t.kind === "punct") {
      if (t.value === "-") return tokens[pos++]?.kind === "num";
      if (t.value === "vec![") return parseList("]");
      if (t.value === "(") return parseExpr() && peekPunct(")") && ++pos > 0;
      return false;
    }
    const path = t.segs.filter((s) => s !== "").join("::");
    const last = t.segs[t.segs.length - 1]!;
    if (peekPunct("(")) {
      const callable =
        path === "Some" ||
        path === "Location::parse" ||
        (t.segs.length > 1 && isUpperIdent(last));
      if (!callable) return false;
      pos++;
      return parseList(")");
    }
    return (
      path === "None" ||
      path === "true" ||
      path === "false" ||
      (t.segs.length > 1 && isUpperIdent(last))
    );
  };
  return parseExpr() && pos === tokens.length;
}

/** Options for the GPUI event-closure emitters. */
export interface GpuiClosureOptions {
  /**
   * `true` builds the message inside the closure (caller guarantees `msgExpr` captures no borrowed
   * locals), `false` forces the eager `let __draki_msg = ..` + `.clone()` form. When omitted, the
   * emitter builds lazily only when {@link isStaticAppMessageExpr} proves `msgExpr` is static.
   */
  lazy?: boolean;
}

function emitGpuiDispatchClosure(msgExpr: string, opts: GpuiClosureOptions | undefined): string {
  const plan = takeLazyGpuiClosurePlan(msgExpr);
  if (opts?.lazy === false) {
    return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
  }
  if (plan) {
    const pre = plan.preLets.length > 0 ? `${plan.preLets.join(" ")} ` : "";
    return `{ let __draki_app = cx.entity(); ${pre}move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${plan.lazyMsgExpr}, window, cx)); } }`;
  }
  const lazy = opts?.lazy ?? isStaticAppMessageExpr(msgExpr);
  if (lazy) {
    return `{ let __draki_app = cx.entity(); move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } }`;
  }
  return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
}

/**
 * Wraps an `AppMessage` expression in a GPUI `.on_click(...)` closure using `cx.entity()`.
 * Static and `<For>`-row/batch messages are constructed on click instead of per frame.
 */
export function emitGpuiClickClosure(msgExpr: string, opts?: GpuiClosureOptions): string {
  return emitGpuiDispatchClosure(msgExpr, opts);
}

/**
 * Wraps an `AppMessage` expression in a GPUI mouse handler closure that calls `cx.stop_propagation()`.
 * Static and `<For>`-row/batch messages are constructed inside the closure instead of per frame.
 */
export function emitGpuiStopPropClosure(msgExpr: string, opts?: GpuiClosureOptions): string {
  const plan = takeLazyGpuiClosurePlan(msgExpr);
  if (opts?.lazy === false) {
    return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { cx.stop_propagation(); __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
  }
  if (plan) {
    const pre = plan.preLets.length > 0 ? `${plan.preLets.join(" ")} ` : "";
    return `{ let __draki_app = cx.entity(); ${pre}move |_, window, cx| { cx.stop_propagation(); __draki_app.update(cx, |this, cx| this.dispatch(${plan.lazyMsgExpr}, window, cx)); } }`;
  }
  const lazy = opts?.lazy ?? isStaticAppMessageExpr(msgExpr);
  if (lazy) {
    return `{ let __draki_app = cx.entity(); move |_, window, cx| { cx.stop_propagation(); __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } }`;
  }
  return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { cx.stop_propagation(); __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
}

/** Wraps an `AppMessage` expression in a GPUI `.on_mouse_down(...)` closure. */
export function emitGpuiMouseDownClosure(msgExpr: string, opts?: GpuiClosureOptions): string {
  return emitGpuiDispatchClosure(msgExpr, opts);
}
