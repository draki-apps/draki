import {
  StaticEvalError,
  toPascalCase,
  type IrExpr,
  type IrValue,
  type LocalStateDecl,
  type LocalStateOp,
  type PrimitiveTag,
} from "@draki/core";
import { collectLocalActionRuntimeSpec } from "../state/collector.ts";
import type { EmitViewContext } from "./context.ts";
import { emitIrBoolExpr, emitIrExpr } from "./expr.ts";
import { COPY_RETURN_OPS, STRING_RETURN_OPS } from "./ops.ts";
import {
  assertIdent,
  emitStateValueExpr,
  escapeRustString,
  formatFloat,
  getLoopVarInfo,
  isScopedLocalState,
  lookupLocalStateDecl,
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
    const scopedDecl = isScopedLocalState(arg.path, ctx, arg.source, arg.index_var);
    if (scopedDecl && arg.index_var) {
      const readExpr = emitStateValueExpr(arg.path, ctx, arg.source, arg.index_var);
      if (scopedDecl.kind === "bool" || scopedDecl.kind === "int" || scopedDecl.kind === "float") {
        return readExpr;
      }
      if (scopedDecl.kind === "string") return `${readExpr}.to_string()`;
      return `${readExpr}.to_vec()`;
    }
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

function emitSetExprValueArg(
  op: Extract<LocalStateOp, { op: "set_expr" }>,
  decl: LocalStateDecl,
  ctx: EmitViewContext,
): string {
  const expr = op.expr;
  if (decl.kind === "bool") {
    return emitIrBoolExpr(expr, ctx);
  }
  if (decl.kind === "int") {
    if (expr.kind === "literal_number") return `${Math.round(expr.value)}_i32`;
    if (expr.kind === "state") {
      const srcDecl = lookupLocalStateDecl(expr.path, ctx, expr.source);
      const code = emitIrExpr(expr, ctx);
      return srcDecl?.kind === "int" ? code : `(${code}) as i32`;
    }
    if (expr.kind === "loop_item") {
      const code = loopItemExpr(expr.var_name, expr.path);
      return !getLoopVarInfo(expr.var_name, ctx).owned && expr.path.length === 0
        ? `(*${code}) as i32`
        : `(${code}) as i32`;
    }
    const code = emitIrExpr(expr, ctx);
    return expr.kind === "op_var" && (!expr.path || expr.path.length === 0)
      ? `(*${code}) as i32`
      : `(${code}) as i32`;
  }
  if (decl.kind === "float") {
    if (expr.kind === "literal_number") return formatFloat(expr.value);
    if (expr.kind === "state") {
      const srcDecl = lookupLocalStateDecl(expr.path, ctx, expr.source);
      const code = emitIrExpr(expr, ctx);
      return srcDecl?.kind === "float" ? code : `(${code}) as f32`;
    }
    if (expr.kind === "loop_item") {
      const code = loopItemExpr(expr.var_name, expr.path);
      return !getLoopVarInfo(expr.var_name, ctx).owned && expr.path.length === 0
        ? `(*${code}) as f32`
        : `(${code}) as f32`;
    }
    const code = emitIrExpr(expr, ctx);
    return expr.kind === "op_var" && (!expr.path || expr.path.length === 0)
      ? `(*${code}) as f32`
      : `(${code}) as f32`;
  }
  if (decl.kind === "string") {
    if (expr.kind === "literal_string") return `${escapeRustString(expr.value)}.to_string()`;
    if (expr.kind === "param") {
      return `params.${assertIdent(expr.name, "route param")}.to_string()`;
    }
    if (
      expr.kind === "route_pathname" ||
      expr.kind === "route_hash" ||
      expr.kind === "route_query" ||
      expr.kind === "route_error_message" ||
      expr.kind === "theme_name"
    ) {
      return `${emitIrExpr(expr, ctx)}.to_string()`;
    }
    if (expr.kind === "state") {
      const scopedDecl = isScopedLocalState(expr.path, ctx, expr.source, expr.index_var);
      if (scopedDecl && expr.index_var) {
        return `${emitStateValueExpr(expr.path, ctx, expr.source, expr.index_var)}.to_string()`;
      }
      const srcDecl = lookupLocalStateDecl(expr.path, ctx, expr.source);
      if (srcDecl?.kind === "text_editor" && ctx.autoMessages) {
        const cacheField = ctx.autoMessages.markTextEditorCached(srcDecl.id);
        return `${ctx.uiReceiver ?? "state"}.${cacheField}.clone()`;
      }
      const code = statePathExpr(expr.path, ctx, expr.source);
      if (srcDecl?.kind === "string") return `${code}.clone()`;
      return `AsRef::<str>::as_ref(&${code}).to_string()`;
    }
    if (expr.kind === "loop_item") {
      return `AsRef::<str>::as_ref(&${loopItemExpr(expr.var_name, expr.path)}).to_string()`;
    }
    if (expr.kind === "op_call" && STRING_RETURN_OPS.has(expr.op)) {
      const code = emitIrExpr(expr, ctx);
      return ctx.hoistPool?.isHoistedIdent(code) ? `${code}.clone()` : code;
    }
    const code = emitIrExpr(expr, ctx);
    return `AsRef::<str>::as_ref(&${code}).to_string()`;
  }
  throw new StaticEvalError(
    `Dynamic setter on state field "${decl.id}" (${decl.kind}) is not supported.`,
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
  const only = val.ops.length === 1 ? val.ops[0]! : undefined;
  let variantExpr: string;
  if (
    only &&
    only.op === "remove_at" &&
    only.index_var !== undefined &&
    only.scope_index_var === undefined
  ) {
    const variant = ctx.autoMessages.registerIndexedRemove(only.field);
    variantExpr = `${variant}(${assertIdent(only.index_var, "loop index")})`;
  } else if (only && only.op === "set_expr") {
    const decl = ctx.autoMessages.getDecl(only.field);
    const isScoped =
      only.index_var !== undefined &&
      "scoped_by_index" in decl &&
      decl.scoped_by_index === true;
    const variant = ctx.autoMessages.registerSetter(only.field, undefined, isScoped);
    const valArg = emitSetExprValueArg(only, decl, ctx);
    variantExpr = isScoped
      ? `${variant}(${assertIdent(only.index_var!, "loop index")}, ${valArg})`
      : `${variant}(${valArg})`;
  } else {
    const spec = collectLocalActionRuntimeSpec(val.ops);
    const variant = ctx.autoMessages.registerAction(val.ops);
    const runtimeArgs: string[] = [
      ...spec.indexVars.map((iv) => assertIdent(iv, "loop index")),
      ...spec.setExprOps.map((setOp) =>
        emitSetExprValueArg(setOp, ctx.autoMessages!.getDecl(setOp.field), ctx),
      ),
    ];
    variantExpr =
      runtimeArgs.length > 0 ? `${variant}(${runtimeArgs.join(", ")})` : variant;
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
    if (val.actions.length === 1) {
      return emitUnitMessageExpr(val.actions[0]!, tag, propName, ctx);
    }
    const allLocalOrContract = val.actions.every(
      (act) => act.kind === "contract_action" || act.kind === "local_action",
    );
    if (allLocalOrContract && ctx.batchMsgCtor) {
      const innerMsgs = val.actions.map((act) =>
        act.kind === "contract_action"
          ? emitLocalContractAction(act, tag, propName, ctx)
          : emitLocalUiAction(act as Extract<IrValue, { kind: "local_action" }>, tag, propName, ctx),
      );
      return wrapOuterLocalMessage(
        `${ctx.batchMsgCtor}(vec![${innerMsgs.join(", ")}])`,
        tag,
        propName,
        ctx,
      );
    }
    const outerMsgs = val.actions.map((act) => emitUnitMessageExpr(act, tag, propName, ctx));
    return ctx.mode.kind === "routed_page"
      ? `RouteEvent::Batch(vec![${outerMsgs.join(", ")}])`
      : `AppMessage::Batch(vec![${outerMsgs.join(", ")}])`;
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
    if (val.actions.length === 1) {
      return emitDirectAppMessageExpr(val.actions[0]!, tag, propName, ctx, appMsgVariant);
    }
    const allLocalOrContract = val.actions.every(
      (act) => act.kind === "contract_action" || act.kind === "local_action",
    );
    if (allLocalOrContract && ctx.batchMsgCtor) {
      const innerMsgs = val.actions.map((act) =>
        act.kind === "contract_action"
          ? emitLocalContractAction(act, tag, propName, ctx)
          : emitLocalUiAction(act as Extract<IrValue, { kind: "local_action" }>, tag, propName, ctx),
      );
      return wrapApp(`${ctx.batchMsgCtor}(vec![${innerMsgs.join(", ")}])`);
    }
    const appMsgs = val.actions.map((act) =>
      emitDirectAppMessageExpr(act, tag, propName, ctx, appMsgVariant),
    );
    return `AppMessage::Batch(vec![${appMsgs.join(", ")}])`;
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
  paramName = "v",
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
    const unitMsg = emitUnitMessageExpr(val, tag, propName, ctx);
    if (
      val.kind === "router_action" ||
      val.kind === "theme_action" ||
      val.kind === "route_action"
    ) {
      return `|_| ${unitMsg}`;
    }
    return `{ let __draki_msg = ${unitMsg}; move |_| __draki_msg.clone() }`;
  }

  let variant: string;
  let enumPath: string;
  let wrap: ((inner: string) => string) | undefined;
  let scopedIndexIdent: string | undefined;

  if (val.kind === "local_setter") {
    if (!ctx.autoMessages) {
      throw new StaticEvalError(
        `<${tag} ${propName}> uses useUiState() setter outside an auto-state module.`,
      );
    }
    const isScoped = val.index_var !== undefined;
    variant = ctx.autoMessages.registerSetter(val.field, val.formatTemplate, isScoped);
    if (isScoped) {
      scopedIndexIdent = assertIdent(val.index_var!, "loop index");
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

  const payloadArgs = scopedIndexIdent ? `${scopedIndexIdent}, ${argExpr}` : argExpr;
  const raw = `${enumPath}::${variant}(${payloadArgs})`;
  const inner = wrap ? wrap(raw) : raw;
  const outer = wrapOuterLocalMessage(inner, tag, propName, ctx);
  const movePrefix = scopedIndexIdent || paramName !== "v" ? "move " : "";
  return `${movePrefix}|${paramName}| ${outer}`;
}
