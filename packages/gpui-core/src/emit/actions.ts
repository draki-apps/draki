import {
  StaticEvalError,
  toPascalCase,
  type IrExpr,
  type IrValue,
  type LocalStateOp,
  type PrimitiveTag,
} from "@draki/core";
import { COPY_RETURN_OPS, STRING_RETURN_OPS } from "../ops_emit.ts";
import { isLoopItemOwned, type EmitViewContext } from "./context.ts";
import { emitIrBoolExpr, emitIrExpr } from "./expr.ts";
import {
  assertIdent,
  escapeRustString,
  loopItemExpr,
  statePathExpr,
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
    const code = statePathExpr(arg.path, ctx, arg.source, arg.index_var);
    if (arg.source !== "data" && arg.path.length === 1 && ctx.autoMessages) {
      const decl = ctx.autoMessages.decls.find((d) => d.id === arg.path[0]);
      if (decl?.kind === "bool" || decl?.kind === "int" || decl?.kind === "float") {
        return code;
      }
      if (decl?.kind === "text_editor") {
        return `${code}.text().to_string()`;
      }
      if (decl && "scoped_by_index" in decl && decl.scoped_by_index && arg.index_var) {
        if (decl.kind === "string") return `${code}.to_string()`;
        if (decl.kind === "string_list") {
          return decl.initial.length === 0 ? `${code}.to_vec()` : code;
        }
      }
    }
    return `${code}.clone()`;
  }
  if (arg.kind === "loop_item") {
    return `${loopItemExpr(arg.var_name, arg.path)}.clone()`;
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

function emitSetExprArg(
  op: Extract<LocalStateOp, { op: "set_expr" }>,
  ctx: EmitViewContext,
): string {
  const decl = ctx.autoMessages?.decls.find((d) => d.id === op.field);
  const targetKind = decl?.kind ?? (op.value_kind === "number" ? "int" : op.value_kind);
  if (targetKind === "bool") {
    return emitIrBoolExpr(op.expr, ctx);
  }
  if (targetKind === "int" || targetKind === "float") {
    const rustTy = targetKind === "float" ? "f32" : "i32";
    const code = emitIrExpr(op.expr, ctx);
    const deref =
      op.expr.kind === "loop_item" &&
      !isLoopItemOwned(op.expr.var_name, ctx) &&
      op.expr.path.length === 0
        ? `(*${code})`
        : `(${code})`;
    return `${deref} as ${rustTy}`;
  }
  const code = emitIrExpr(op.expr, ctx);
  if (
    op.expr.kind === "op_call" &&
    STRING_RETURN_OPS.has(op.expr.op) &&
    !ctx.hoistPool?.isHoistedIdent(code)
  ) {
    return code;
  }
  return `(${code}).to_string()`;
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
    ...info.setExprOps.map((se) => emitSetExprArg(se, ctx)),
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

/** Emits an `AppMessage` expression taking payload variable `payloadExpr` (e.g. `val: String` or `checked: bool`). */
export function emitPayloadAppMessageExpr(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  payloadExpr: string,
): string {
  if (isUnitActionValue(val)) {
    return emitAppMessageExpr(val, tag, propName, ctx);
  }

  let variant: string;
  let enumPath: string;
  let wrap: ((inner: string) => string) | undefined;
  let argList = payloadExpr;

  if (val.kind === "local_setter") {
    if (!ctx.autoMessages) {
      throw new StaticEvalError(
        `<${tag} ${propName}> uses useUiState() setter outside an auto-state module.`,
      );
    }
    const decl = ctx.autoMessages.decls.find((d) => d.id === val.field);
    const isScoped = Boolean(
      val.index_var && decl && "scoped_by_index" in decl && decl.scoped_by_index,
    );
    variant = ctx.autoMessages.registerSetter(val.field, val.formatTemplate, isScoped);
    enumPath = resolveMsgEnumPath("ui", tag, propName, ctx);
    wrap = ctx.uiMsgWrap;
    if (isScoped && val.index_var) {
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
  return wrapAppMessage(inner, tag, propName, ctx);
}

/** Wraps an `AppMessage` expression in a GPUI `.on_click(...)` closure using `cx.entity()`. */
export function emitGpuiClickClosure(msgExpr: string): string {
  return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
}

/** Wraps an `AppMessage` expression in a GPUI `.on_mouse_down(...)` closure. */
export function emitGpuiMouseDownClosure(msgExpr: string): string {
  return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
}
