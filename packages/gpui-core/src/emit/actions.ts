import {
  StaticEvalError,
  toPascalCase,
  type IrExpr,
  type IrValue,
  type LocalStructField,
  type PrimitiveTag,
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
  resolveUiStateField,
} from "./expr.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  loopItemExpr,
  resolveUiStructModPrefix,
} from "./primitives.ts";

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
): string {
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
    return `${code}.clone()`;
  }
  if (arg.kind === "loop_item") {
    return `${loopItemExpr(arg.var_name, arg.path)}.clone()`;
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
  if (
    ctx.hoistPool?.isHoistedIdent(code) &&
    !(arg.kind === "op_call" && COPY_RETURN_OPS.has(arg.op))
  ) {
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
      ? `${variant}(${val.args.map((a) => emitContractActionArg(a, val.enumType, ctx)).join(", ")})`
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
