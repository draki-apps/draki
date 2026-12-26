import {
  StaticEvalError,
  toPascalCase,
  type IrExpr,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import { COPY_RETURN_OPS } from "../ops_emit.ts";
import type { EmitViewContext } from "./context.ts";
import { emitIrExpr } from "./expr.ts";
import {
  assertIdent,
  escapeRustString,
  loopItemExpr,
  statePathExpr,
} from "./primitives.ts";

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
    const code = statePathExpr(arg.path, ctx, arg.source);
    if (arg.source !== "data" && arg.path.length === 1 && ctx.autoMessages) {
      const decl = ctx.autoMessages.decls.find((d) => d.id === arg.path[0]);
      if (decl?.kind === "bool" || decl?.kind === "int" || decl?.kind === "float") {
        return code;
      }
      if (decl?.kind === "text_editor") {
        return `${code}.text().to_string()`;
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
  const only = val.ops.length === 1 ? val.ops[0]! : undefined;
  let variantExpr: string;
  if (only && only.op === "remove_at" && only.index_var !== undefined) {
    const variant = ctx.autoMessages.registerIndexedRemove(only.field);
    variantExpr = `${variant}(${assertIdent(only.index_var, "loop index")})`;
  } else {
    variantExpr = ctx.autoMessages.registerAction(val.ops);
  }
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
      case "back":
        return "AppMessage::Router(RouterMessage::Back)";
      case "forward":
        return "AppMessage::Router(RouterMessage::Forward)";
      case "push":
        return `AppMessage::Router(RouterMessage::Push(Location::parse(${escapeRustString(val.href ?? "/")})))`;
      case "replace":
        return `AppMessage::Router(RouterMessage::Replace(Location::parse(${escapeRustString(val.href ?? "/")})))`;
      case "set_loading":
        return `AppMessage::Router(RouterMessage::SetLoading(${Boolean(val.loading)}))`;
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
    const innerMsgs = val.actions.map((act) =>
      act.kind === "contract_action"
        ? emitLocalContractAction(act, tag, propName, ctx)
        : emitLocalUiAction(act, tag, propName, ctx),
    );
    if (innerMsgs.length === 1) {
      return wrapAppMessage(innerMsgs[0]!, tag, propName, ctx);
    }
    if (!ctx.batchMsgCtor) {
      throw new StaticEvalError(
        `<${tag} ${propName}> combines actions across contract/UI state without a Batch message enum.`,
      );
    }
    return wrapAppMessage(
      `${ctx.batchMsgCtor}(vec![${innerMsgs.join(", ")}])`,
      tag,
      propName,
      ctx,
    );
  }
  throw new StaticEvalError(
    `<${tag} ${propName}> expected contract action, useUiState() action, or theme action binding.`,
  );
}

/** Emits an `AppMessage` expression taking payload variable `payloadExpr`. */
export function emitPayloadAppMessageExpr(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  payloadExpr: string,
): string {
  if (
    val.kind === "router_action" ||
    val.kind === "route_action" ||
    val.kind === "theme_action" ||
    val.kind === "local_action" ||
    val.kind === "combined_action" ||
    (val.kind === "contract_action" &&
      ((val.args && val.args.length > 0) || !val.acceptsPayload))
  ) {
    return emitAppMessageExpr(val, tag, propName, ctx);
  }

  let variant: string;
  let enumPath: string;
  let wrap: ((inner: string) => string) | undefined;

  if (val.kind === "local_setter") {
    if (!ctx.autoMessages) {
      throw new StaticEvalError(
        `<${tag} ${propName}> uses useUiState() setter outside an auto-state module.`,
      );
    }
    variant = ctx.autoMessages.registerSetter(val.field, val.formatTemplate);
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

  const raw = `${enumPath}::${variant}(${payloadExpr})`;
  const inner = wrap ? wrap(raw) : raw;
  return wrapAppMessage(inner, tag, propName, ctx);
}

/** Wraps a payload message expression in `Some(std::sync::Arc::new(move |__v| ...))`. */
export function emitValueCallbackExpr(
  val: IrValue | undefined,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  paramType: string,
): string {
  if (!val) return "None";
  if (
    val.kind === "router_action" ||
    val.kind === "route_action" ||
    val.kind === "theme_action" ||
    val.kind === "local_action" ||
    val.kind === "combined_action" ||
    (val.kind === "contract_action" &&
      ((val.args && val.args.length > 0) || !val.acceptsPayload))
  ) {
    const msgExpr = emitAppMessageExpr(val, tag, propName, ctx);
    return `Some({ let __msg = ${msgExpr}; std::sync::Arc::new(move |_val: ${paramType}| __msg.clone()) })`;
  }
  const msgExpr = emitPayloadAppMessageExpr(val, tag, propName, ctx, "__v");
  return `Some(std::sync::Arc::new(move |__v: ${paramType}| ${msgExpr}))`;
}
