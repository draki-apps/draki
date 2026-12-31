import {
  StaticEvalError,
  toPascalCase,
  type ContractActionBinding,
  type IrExpr,
  type IrValue,
  type LocalActionBinding,
  type LocalStateDecl,
  type LocalStateOp,
  type LocalStructField,
  type PrimitiveTag,
} from "@draki/core";
import { COPY_RETURN_OPS, USIZE_RETURN_OPS } from "../ops_emit.ts";
import { collectLocalOpsIndexVars, collectLocalOpsKeyExprs } from "../state_emit.ts";
import { isLoopItemOwned, type EmitViewContext } from "./context.ts";
import {
  emitIrExpr,
  emitKeyStringExpr,
  emitTypedFieldValue,
  isScopedEmptyListField,
  lookupScopedStateDecl,
  lookupStateValueKind,
  lookupStructFieldByPath,
  statePathExpr,
} from "./expr.ts";
import {
  assertIdent,
  escapeRustString,
  loopItemExpr,
} from "./primitives.ts";

export function isUnitActionValue(val: IrValue): boolean {
  return (
    val.kind === "router_action" ||
    val.kind === "route_action" ||
    val.kind === "theme_action" ||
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
): string {
  if (enumType && arg.kind === "literal_string") {
    const stateModPath = ctx.mode.stateModPath;
    const prefix = stateModPath ? `${stateModPath}::` : "";
    return `${prefix}${assertIdent(enumType, "contract enum")}::${assertIdent(toPascalCase(arg.value), "contract enum variant")}`;
  }
  if (arg.kind === "literal_string") return `${escapeRustString(arg.value)}.to_string()`;
  if (arg.kind === "state") {
    const code = statePathExpr(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    const valKind = lookupStateValueKind(arg.path, ctx, arg.source);
    if (valKind === "bool" || valKind === "int" || valKind === "float") {
      return code;
    }
    const scoped = lookupScopedStateDecl(arg.path, ctx, arg.source, arg.index_var, arg.key_expr);
    if (scoped?.kind === "string") return `${code}.to_string()`;
    if (scoped?.kind === "string_list" || scoped?.kind === "struct_list") {
      return scoped.initial.length === 0 ? `${code}.to_vec()` : code;
    }
    if (scoped?.kind === "struct") {
      if (arg.path.length === 1) return code;
      if (valKind === "string") return `${code}.to_string()`;
      if (valKind === "string_list" || valKind === "struct_list") {
        return isScopedEmptyListField(scoped, arg.path.slice(1)) ? `${code}.to_vec()` : code;
      }
      if (valKind === "struct") return code;
    }
    return `${code}.clone()`;
  }
  if (arg.kind === "loop_item") {
    return `${loopItemExpr(arg.var_name, arg.path)}.clone()`;
  }
  if (
    arg.kind === "param" ||
    arg.kind === "route_pathname" ||
    arg.kind === "route_hash" ||
    arg.kind === "route_query" ||
    arg.kind === "route_error_message" ||
    arg.kind === "theme_name"
  ) {
    return `${emitIrExpr(arg, ctx)}.to_string()`;
  }
  const code = emitIrExpr(arg, ctx);
  if (
    ctx.hoistPool?.isHoistedIdent(code) &&
    !(arg.kind === "op_call" && COPY_RETURN_OPS.has(arg.op))
  ) {
    return `${code}.clone()`;
  }
  return code;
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
      ? `${variant}(${val.args.map((a) => emitContractActionArg(a, val.enumType, ctx)).join(", ")})`
      : variant;
  const inner = `${enumPath}::${variantWithArgs}`;
  return ctx.dataMsgWrap ? ctx.dataMsgWrap(inner) : inner;
}

function emitUsizeArgExpr(expr: IrExpr, ctx: EmitViewContext): string {
  if (expr.kind === "literal_number") {
    return `${Math.max(0, Math.trunc(expr.value))}usize`;
  }
  if (expr.kind === "loop_index") {
    return assertIdent(expr.var_name, "loop index");
  }
  if (expr.kind === "op_call" && USIZE_RETURN_OPS.has(expr.op)) {
    return emitIrExpr(expr, ctx);
  }
  if (expr.kind === "state" && lookupStateValueKind(expr.path, ctx, expr.source) === "int") {
    return `usize::try_from(${emitIrExpr(expr, ctx)}).unwrap_or(usize::MAX)`;
  }
  const code = emitIrExpr(expr, ctx);
  const isBorrowed =
    (expr.kind === "op_var" && (!expr.path || expr.path.length === 0)) ||
    (expr.kind === "loop_item" && !isLoopItemOwned(expr.var_name, ctx) && expr.path.length === 0);
  const numExpr = isBorrowed ? `*${code}` : code;
  return `{ let __n = (${numExpr}) as f64; if __n.is_finite() && __n >= 0.0 { __n.round() as usize } else { usize::MAX } }`;
}

function emitSetExprArg(
  op: Extract<LocalStateOp, { op: "set_expr" }>,
  decl: LocalStateDecl,
  ctx: EmitViewContext,
): { rustType: string; argExpr: string } {
  if (
    decl.kind === "bool" ||
    decl.kind === "int" ||
    decl.kind === "float" ||
    decl.kind === "string"
  ) {
    return emitTypedFieldValue(
      op.expr,
      { name: decl.id, rust_name: decl.id, kind: decl.kind },
      ctx,
    );
  }
  throw new StaticEvalError(
    `Dynamic setter expression is not supported for state field "${op.field}" (${decl.kind}).`,
  );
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
  const indexVars = collectLocalOpsIndexVars(val.ops);
  const keyExprs = collectLocalOpsKeyExprs(val.ops);
  const keyArgExprs = keyExprs.map((k) => emitKeyStringExpr(k, ctx));
  const valueSpecs: Array<{ rustType: string; argExpr: string }> = [];

  for (const op of val.ops) {
    switch (op.op) {
      case "set_expr": {
        const decl = ctx.autoMessages.decls.find((d) => d.id === op.field);
        if (!decl) {
          throw new StaticEvalError(
            `<${tag} ${propName}> references unknown useUiState field "${op.field}".`,
          );
        }
        valueSpecs.push(emitSetExprArg(op, decl, ctx));
        break;
      }
      case "remove_at": {
        if (
          op.index_literal === undefined &&
          op.index_var === undefined &&
          op.index_expr !== undefined
        ) {
          valueSpecs.push({
            rustType: "usize",
            argExpr: emitUsizeArgExpr(op.index_expr, ctx),
          });
        }
        break;
      }
      case "set_struct_field": {
        const decl = ctx.autoMessages.decls.find((d) => d.id === op.field);
        if (!decl || decl.kind !== "struct") {
          throw new StaticEvalError(
            `<${tag} ${propName}> set_struct_field references non-struct useUiState field "${op.field}".`,
          );
        }
        const pathSegs =
          op.field_path && op.field_path.length > 0
            ? op.field_path
            : op.struct_field.split(".");
        const targetField = lookupStructFieldByPath(decl.fields, pathSegs);
        if (!targetField) {
          throw new StaticEvalError(
            `<${tag} ${propName}> set_struct_field references unknown field "${op.struct_field}" on "${op.field}".`,
          );
        }
        valueSpecs.push(emitTypedFieldValue(op.value, targetField, ctx));
        break;
      }
      case "set_struct": {
        const decl = ctx.autoMessages.decls.find((d) => d.id === op.field);
        if (!decl || decl.kind !== "struct") {
          throw new StaticEvalError(
            `<${tag} ${propName}> set_struct references non-struct useUiState field "${op.field}".`,
          );
        }
        const rootField: LocalStructField = {
          name: decl.id,
          rust_name: decl.id,
          kind: "struct",
          struct_name: decl.struct_name,
          struct_fields: decl.fields,
        };
        valueSpecs.push(emitTypedFieldValue(op.value, rootField, ctx));
        break;
      }
      case "push_struct": {
        const decl = ctx.autoMessages.decls.find((d) => d.id === op.field);
        if (!decl || decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `<${tag} ${propName}> push_struct references non-struct_list useUiState field "${op.field}".`,
          );
        }
        for (const f of decl.fields) {
          const fExpr = op.fields[f.rust_name] ?? op.fields[f.name];
          if (!fExpr) {
            throw new StaticEvalError(
              `<${tag} ${propName}> push_struct on "${op.field}" is missing field "${f.rust_name}".`,
            );
          }
          valueSpecs.push(emitTypedFieldValue(fExpr, f, ctx));
        }
        break;
      }
      case "update_struct_at": {
        const decl = ctx.autoMessages.decls.find((d) => d.id === op.field);
        if (!decl || decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `<${tag} ${propName}> update_struct_at references non-struct_list useUiState field "${op.field}".`,
          );
        }
        valueSpecs.push({
          rustType: "usize",
          argExpr: emitUsizeArgExpr(op.index, ctx),
        });
        for (const f of decl.fields) {
          const fExpr = op.fields[f.rust_name] ?? op.fields[f.name];
          if (!fExpr) continue;
          valueSpecs.push(emitTypedFieldValue(fExpr, f, ctx));
        }
        if (op.nested_fields) {
          for (const nf of op.nested_fields) {
            const pathSegs =
              nf.field_path && nf.field_path.length > 0
                ? nf.field_path
                : nf.struct_field.split(".");
            const targetField = lookupStructFieldByPath(decl.fields, pathSegs);
            if (!targetField) {
              throw new StaticEvalError(
                `<${tag} ${propName}> update_struct_at references unknown nested field "${nf.struct_field}" on "${op.field}".`,
              );
            }
            valueSpecs.push(emitTypedFieldValue(nf.value, targetField, ctx));
          }
        }
        break;
      }
      case "toggle_struct_at": {
        valueSpecs.push({
          rustType: "usize",
          argExpr: emitUsizeArgExpr(op.index, ctx),
        });
        break;
      }
      default:
        break;
    }
  }

  const variant = ctx.autoMessages.registerAction(val.ops, {
    indexVars,
    keyExprs,
    valueTypes: valueSpecs.map((s) => s.rustType),
  });
  const callArgs = [
    ...indexVars.map((v) => assertIdent(v, "loop index")),
    ...keyArgExprs,
    ...valueSpecs.map((s) => s.argExpr),
  ];
  const variantExpr = callArgs.length > 0 ? `${variant}(${callArgs.join(", ")})` : variant;
  const inner = `${enumPath}::${variantExpr}`;
  return ctx.uiMsgWrap ? ctx.uiMsgWrap(inner) : inner;
}

/** Emits an owned `AppMessage` expression for a unit event handler. */
export function emitAppMessageExpr(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
): string {
  if (val.kind === "router_action") {
    switch (val.action) {
      case "set_loading":
        return `AppMessage::Router(RouterMessage::SetLoading(${Boolean(val.value)}))`;
      case "set_error":
        return val.message != null
          ? `AppMessage::Router(RouterMessage::SetError(Some(${escapeRustString(val.message)}.to_string())))`
          : "AppMessage::Router(RouterMessage::SetError(None))";
      case "clear_error":
        return "AppMessage::Router(RouterMessage::ClearError)";
    }
  }
  if (val.kind === "route_action") {
    switch (val.action) {
      case "back":
        return "AppMessage::Router(RouterMessage::Back)";
      case "forward":
        return "AppMessage::Router(RouterMessage::Forward)";
      case "push":
        return `AppMessage::Router(RouterMessage::Push(Location::parse(${escapeRustString(val.href ?? "/")})))`;
      case "replace":
        return `AppMessage::Router(RouterMessage::Replace(Location::parse(${escapeRustString(val.href ?? "/")})))`;
    }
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
    const isLocalOrContract = (
      act: (typeof val.actions)[number],
    ): act is ContractActionBinding | LocalActionBinding =>
      act.kind === "contract_action" || act.kind === "local_action";
    const localActions = val.actions.filter(isLocalOrContract);
    if (localActions.length === val.actions.length && ctx.batchMsgCtor) {
      const innerMsgs = localActions.map((act) =>
        act.kind === "contract_action"
          ? emitLocalContractAction(act, tag, propName, ctx)
          : emitLocalUiAction(act, tag, propName, ctx),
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
    `<${tag} ${propName}> expected contract action, useUiState() action, router action, or theme action binding.`,
  );
}

/** Emits an `AppMessage` expression taking payload variable `payloadExpr`. */
export function emitPayloadAppMessageExpr(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  payloadExpr: string,
  keyOverrideExpr?: string,
): string {
  if (isUnitActionValue(val)) {
    return emitAppMessageExpr(val, tag, propName, ctx);
  }

  let variant: string;
  let enumPath: string;
  let wrap: ((inner: string) => string) | undefined;
  let scopedArg: string | undefined;

  if (val.kind === "local_setter") {
    if (!ctx.autoMessages) {
      throw new StaticEvalError(
        `<${tag} ${propName}> uses useUiState() setter outside an auto-state module.`,
      );
    }
    if (val.key_expr) {
      scopedArg = keyOverrideExpr ?? emitKeyStringExpr(val.key_expr, ctx);
      variant = ctx.autoMessages.registerSetter(val.field, val.formatTemplate, "key");
    } else if (val.index_var) {
      scopedArg = assertIdent(val.index_var, "loop index");
      variant = ctx.autoMessages.registerSetter(val.field, val.formatTemplate, "index");
    } else {
      variant = ctx.autoMessages.registerSetter(val.field, val.formatTemplate, false);
    }
    enumPath = resolveMsgEnumPath("ui", tag, propName, ctx);
    wrap = ctx.uiMsgWrap;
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

  const raw = scopedArg
    ? `${enumPath}::${variant}(${scopedArg}, ${payloadExpr})`
    : `${enumPath}::${variant}(${payloadExpr})`;
  const inner = wrap ? wrap(raw) : raw;
  return wrapAppMessage(inner, tag, propName, ctx);
}

/** Emits a closure matching `Fn(ParamType) -> AppMessage + 'static` for `WebNode` handlers. */
export function emitWebValueCallback(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  paramType: string,
  payloadExpr = "__v",
  eventParam = "__v",
): string {
  if (isUnitActionValue(val)) {
    const msgExpr = emitAppMessageExpr(val, tag, propName, ctx);
    return `{ let __draki_msg = ${msgExpr}; move |_: ${paramType}| __draki_msg.clone() }`;
  }
  if (val.kind === "local_setter" && val.key_expr) {
    const keyInit = emitKeyStringExpr(val.key_expr, ctx);
    const msgExpr = emitPayloadAppMessageExpr(
      val,
      tag,
      propName,
      ctx,
      payloadExpr,
      "__draki_key.clone()",
    );
    return `{ let __draki_key: String = ${keyInit}; move |${eventParam}: ${paramType}| ${msgExpr} }`;
  }
  const msgExpr = emitPayloadAppMessageExpr(val, tag, propName, ctx, payloadExpr);
  return `move |${eventParam}: ${paramType}| ${msgExpr}`;
}
