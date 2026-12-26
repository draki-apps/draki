import {
  StaticEvalError,
  toPascalCase,
  type IrExpr,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import { emitIrExpr } from "./expr.ts";
import { COPY_RETURN_OPS } from "./ops.ts";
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
    if (ctx.mode.kind === "routed_page") {
      throw new StaticEvalError(
        `<${tag} ${propName}> used in a stateless page/slot without a paired .rs Message enum or useUiState().`,
      );
    }
    throw new StaticEvalError(
      `<${tag} ${propName}> used in a layout without a paired layout.rs Message enum or useUiState().`,
    );
  }
  return path;
}

function wrapOuterLocalMessage(
  innerMsg: string,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
): string {
  if (ctx.mode.kind === "routed_page") return `RouteEvent::Local(${innerMsg})`;
  if (!ctx.mode.appMsgVariant) {
    throw new StaticEvalError(
      `<${tag} ${propName}> used in a layout without a paired layout.rs Message enum or useUiState().`,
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
    const code = statePathExpr(arg.path, ctx, arg.source);
    if (arg.source !== "data" && arg.path.length === 1 && ctx.autoMessages) {
      const decl = ctx.autoMessages.decls.find((d) => d.id === arg.path[0]);
      if (decl?.kind === "bool" || decl?.kind === "int" || decl?.kind === "float") {
        return code;
      }
      if (decl?.kind === "text_editor") {
        const cacheField = ctx.autoMessages.markTextEditorCached(decl.id);
        return `${ctx.uiReceiver ?? "state"}.${cacheField}.clone()`;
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

export function emitUnitMessageExpr(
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
    return ctx.mode.kind === "routed_page"
      ? `RouteEvent::Router(${routerVariant})`
      : `AppMessage::Router(${routerVariant})`;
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
    return ctx.mode.kind === "routed_page"
      ? `RouteEvent::Theme(${themeVariant})`
      : `AppMessage::Theme(${themeVariant})`;
  }
  if (val.kind === "route_action") {
    const routeMsg = emitRouteMessage(val);
    return ctx.mode.kind === "routed_page"
      ? `RouteEvent::Router(${routeMsg})`
      : `AppMessage::Router(${routeMsg})`;
  }
  if (val.kind === "local_action") {
    return wrapOuterLocalMessage(emitLocalUiAction(val, tag, propName, ctx), tag, propName, ctx);
  }
  if (val.kind === "contract_action") {
    return wrapOuterLocalMessage(
      emitLocalContractAction(val, tag, propName, ctx),
      tag,
      propName,
      ctx,
    );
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
      return wrapOuterLocalMessage(innerMsgs[0]!, tag, propName, ctx);
    }
    if (!ctx.batchMsgCtor) {
      throw new StaticEvalError(
        `<${tag} ${propName}> combines multiple actions across contract/UI state without a Batch message enum.`,
      );
    }
    return wrapOuterLocalMessage(
      `${ctx.batchMsgCtor}(vec![${innerMsgs.join(", ")}])`,
      tag,
      propName,
      ctx,
    );
  }
  throw new StaticEvalError(
    `<${tag} ${propName}> expected contract action, useUiState() action, router/route action (useRoute()), or theme action binding.`,
  );
}

/**
 * Emits a direct `AppMessage` expression (bypassing `RouteEvent`) for top-level app handlers
 * such as in-app keyboard shortcuts evaluated inside `App::match_shortcut`.
 */
export function emitDirectAppMessageExpr(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  appMsgVariant?: string,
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
  const targetVariant =
    appMsgVariant ?? (ctx.mode.kind === "routed_layout" ? ctx.mode.appMsgVariant : undefined);
  const wrapApp = (inner: string): string => {
    if (!targetVariant) {
      throw new StaticEvalError(
        `<${tag} ${propName}> requires an enclosing page, layout, or slot AppMessage variant.`,
      );
    }
    return `AppMessage::${targetVariant}(${inner})`;
  };
  if (val.kind === "local_action") {
    return wrapApp(emitLocalUiAction(val, tag, propName, ctx));
  }
  if (val.kind === "contract_action") {
    return wrapApp(emitLocalContractAction(val, tag, propName, ctx));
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
      return wrapApp(innerMsgs[0]!);
    }
    if (!ctx.batchMsgCtor) {
      throw new StaticEvalError(
        `<${tag} ${propName}> combines multiple actions across contract/UI state without a Batch message enum.`,
      );
    }
    return wrapApp(`${ctx.batchMsgCtor}(vec![${innerMsgs.join(", ")}])`);
  }
  throw new StaticEvalError(
    `<${tag} ${propName}> expected contract action, useUiState() action, router/route action (useRoute()), or theme action binding.`,
  );
}

export function emitPayloadMessageClosure(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  argExpr = "v",
): string {
  if (
    val.kind === "router_action" ||
    val.kind === "theme_action" ||
    val.kind === "route_action" ||
    val.kind === "local_action" ||
    val.kind === "combined_action" ||
    (val.kind === "contract_action" &&
      ((val.args && val.args.length > 0) || !val.acceptsPayload))
  ) {
    return `|_| ${emitUnitMessageExpr(val, tag, propName, ctx)}`;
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

  const raw = `${enumPath}::${variant}(${argExpr})`;
  const inner = wrap ? wrap(raw) : raw;
  return `|v| ${wrapOuterLocalMessage(inner, tag, propName, ctx)}`;
}
