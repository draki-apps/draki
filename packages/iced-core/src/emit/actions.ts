import {
  StaticEvalError,
  toPascalCase,
  type IrExpr,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import {
  collectLocalActionRuntimeSpec,
  type RuntimeExprPayload,
} from "../state/collector.ts";
import type { EmitViewContext } from "./context.ts";
import {
  emitIrBoolExpr,
  emitIrExpr,
  emitKeyStringExpr,
  emitStateReadExpr,
} from "./expr.ts";
import { COPY_RETURN_OPS, STRING_RETURN_OPS, USIZE_RETURN_OPS } from "./ops.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  getLoopVarInfo,
  isDeclScopedByIndex,
  isDeclScopedByKey,
  isScopedLocalStateInfo,
  lookupEffectiveLocalStateKind,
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
    const scoped = isScopedLocalStateInfo(
      arg.path,
      ctx,
      arg.source,
      arg.index_var,
      arg.key_expr,
    );
    if (scoped) {
      const readExpr = emitStateReadExpr(
        arg.path,
        ctx,
        arg.source,
        arg.index_var,
        arg.key_expr,
      );
      const effKind = scoped.structField ? scoped.structField.kind : scoped.decl.kind;
      if (effKind === "bool" || effKind === "int" || effKind === "float") {
        return readExpr;
      }
      if (effKind === "string") return `${readExpr}.to_string()`;
      if (effKind === "struct") return `${readExpr}.clone()`;
      return `${readExpr}.to_vec()`;
    }
    const code = statePathExpr(arg.path, ctx, arg.source);
    const effectiveKind = lookupEffectiveLocalStateKind(arg.path, ctx, arg.source);
    if (effectiveKind === "bool" || effectiveKind === "int" || effectiveKind === "float") {
      return code;
    }
    if (effectiveKind === "text_editor" && arg.path.length === 1 && ctx.autoMessages) {
      const decl = lookupLocalStateDecl(arg.path, ctx, arg.source);
      if (decl) {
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

function emitRuntimeExprArg(
  payload: RuntimeExprPayload,
  ctx: EmitViewContext,
): string {
  const { kind, expr } = payload;
  if (kind === "bool") {
    return emitIrBoolExpr(expr, ctx);
  }
  if (kind === "int") {
    if (expr.kind === "literal_number") return `${Math.round(expr.value)}_i32`;
    if (expr.kind === "state") {
      const effKind = lookupEffectiveLocalStateKind(expr.path, ctx, expr.source);
      const code = emitIrExpr(expr, ctx);
      return effKind === "int" ? code : `(${code}) as i32`;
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
  if (kind === "float") {
    if (expr.kind === "literal_number") return formatFloat(expr.value);
    if (expr.kind === "state") {
      const effKind = lookupEffectiveLocalStateKind(expr.path, ctx, expr.source);
      const code = emitIrExpr(expr, ctx);
      return effKind === "float" ? code : `(${code}) as f32`;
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
  if (kind === "usize") {
    if (expr.kind === "literal_number") return `${Math.max(0, Math.trunc(expr.value))}usize`;
    if (expr.kind === "loop_index") return assertIdent(expr.var_name, "loop index");
    if (expr.kind === "op_call" && USIZE_RETURN_OPS.has(expr.op)) {
      return emitIrExpr(expr, ctx);
    }
    if (expr.kind === "loop_item") {
      const code = loopItemExpr(expr.var_name, expr.path);
      return !getLoopVarInfo(expr.var_name, ctx).owned && expr.path.length === 0
        ? `(*${code}) as usize`
        : `(${code}) as usize`;
    }
    const code = emitIrExpr(expr, ctx);
    return expr.kind === "op_var" && (!expr.path || expr.path.length === 0)
      ? `(*${code}) as usize`
      : `(${code}) as usize`;
  }
  if (kind === "string") {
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
      const scoped = isScopedLocalStateInfo(
        expr.path,
        ctx,
        expr.source,
        expr.index_var,
        expr.key_expr,
      );
      if (scoped) {
        return `${emitStateReadExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr)}.to_string()`;
      }
      const effKind = lookupEffectiveLocalStateKind(expr.path, ctx, expr.source);
      if (effKind === "text_editor" && expr.path.length === 1 && ctx.autoMessages) {
        const srcDecl = lookupLocalStateDecl(expr.path, ctx, expr.source);
        if (srcDecl) {
          const cacheField = ctx.autoMessages.markTextEditorCached(srcDecl.id);
          return `${ctx.uiReceiver ?? "state"}.${cacheField}.clone()`;
        }
      }
      const code = statePathExpr(expr.path, ctx, expr.source);
      if (effKind === "string") return `${code}.clone()`;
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
  if (kind === "string_list") {
    if (expr.kind === "literal_string_list") {
      return `vec![${expr.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
    }
    if (expr.kind === "state") {
      const scoped = isScopedLocalStateInfo(
        expr.path,
        ctx,
        expr.source,
        expr.index_var,
        expr.key_expr,
      );
      if (scoped) {
        return `${emitStateReadExpr(expr.path, ctx, expr.source, expr.index_var, expr.key_expr)}.to_vec()`;
      }
      return `${statePathExpr(expr.path, ctx, expr.source)}.clone()`;
    }
    if (expr.kind === "loop_item") {
      return `${loopItemExpr(expr.var_name, expr.path)}.clone()`;
    }
    const code = emitIrExpr(expr, ctx);
    if (ctx.hoistPool?.isHoistedIdent(code)) return `${code}.clone()`;
    return code;
  }
  throw new StaticEvalError(`Unsupported runtime payload kind "${String(kind)}".`);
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
    only.scope_index_var === undefined &&
    only.key_expr === undefined
  ) {
    const variant = ctx.autoMessages.registerIndexedRemove(only.field);
    variantExpr = `${variant}(${assertIdent(only.index_var, "loop index")})`;
  } else if (only && only.op === "set_expr") {
    const decl = ctx.autoMessages.getDecl(only.field);
    if (
      decl.kind !== "bool" &&
      decl.kind !== "int" &&
      decl.kind !== "float" &&
      decl.kind !== "string"
    ) {
      throw new StaticEvalError(
        `Dynamic setter on state field "${decl.id}" (${decl.kind}) is not supported.`,
      );
    }
    const isKeyScoped = only.key_expr !== undefined && isDeclScopedByKey(decl);
    const isIndexScoped = !isKeyScoped && only.index_var !== undefined && isDeclScopedByIndex(decl);
    const scopeMode = isKeyScoped ? "key" : isIndexScoped ? "index" : false;
    const variant = ctx.autoMessages.registerSetter(only.field, undefined, scopeMode);
    const valArg = emitRuntimeExprArg({ kind: decl.kind, expr: only.expr }, ctx);
    variantExpr = isKeyScoped
      ? `${variant}(${emitKeyStringExpr(only.key_expr!, ctx)}, ${valArg})`
      : isIndexScoped
        ? `${variant}(${assertIdent(only.index_var!, "loop index")}, ${valArg})`
        : `${variant}(${valArg})`;
  } else {
    const spec = collectLocalActionRuntimeSpec(val.ops, (f) => ctx.autoMessages!.getDecl(f));
    const variant = ctx.autoMessages.registerAction(val.ops);
    const runtimeArgs: string[] = [
      ...spec.indexVars.map((iv) => assertIdent(iv, "loop index")),
      ...spec.keyExprs.map((ke) => emitKeyStringExpr(ke, ctx)),
      ...spec.exprPayloads.map((ep) => emitRuntimeExprArg(ep, ctx)),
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

export interface PayloadClosureParts {
  preludeLets: string[];
  param: string;
  body: string;
  needsMove: boolean;
}

export function emitPayloadMessageParts(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  argExpr = "v",
  paramName = "v",
): PayloadClosureParts {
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
      return { preludeLets: [], param: "_", body: unitMsg, needsMove: false };
    }
    return {
      preludeLets: [`let __draki_msg = ${unitMsg};`],
      param: "_",
      body: "__draki_msg.clone()",
      needsMove: true,
    };
  }

  let variant: string;
  let enumPath: string;
  let wrap: ((inner: string) => string) | undefined;
  let scopedIndexIdent: string | undefined;
  const preludeLets: string[] = [];
  let scopedKeyBinding: string | undefined;

  if (val.kind === "local_setter") {
    if (!ctx.autoMessages) {
      throw new StaticEvalError(
        `<${tag} ${propName}> uses useUiState() setter outside an auto-state module.`,
      );
    }
    const isKeyScoped = val.key_expr !== undefined;
    const isIndexScoped = !isKeyScoped && val.index_var !== undefined;
    const scopeMode = isKeyScoped ? "key" : isIndexScoped ? "index" : false;
    variant = ctx.autoMessages.registerSetter(val.field, val.formatTemplate, scopeMode);
    if (isKeyScoped) {
      preludeLets.push(`let __draki_key = ${emitKeyStringExpr(val.key_expr!, ctx)};`);
      scopedKeyBinding = "__draki_key.clone()";
    } else if (isIndexScoped) {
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

  const payloadArgs = scopedKeyBinding
    ? `${scopedKeyBinding}, ${argExpr}`
    : scopedIndexIdent
      ? `${scopedIndexIdent}, ${argExpr}`
      : argExpr;
  const raw = `${enumPath}::${variant}(${payloadArgs})`;
  const inner = wrap ? wrap(raw) : raw;
  const outer = wrapOuterLocalMessage(inner, tag, propName, ctx);
  const needsMove = Boolean(scopedKeyBinding || scopedIndexIdent || paramName !== "v");
  return { preludeLets, param: paramName, body: outer, needsMove };
}

export function emitPayloadClosureWithDisabled(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  options?: {
    argExpr?: string;
    paramName?: string;
    disabledVar?: string;
    wrapOutput?: (expr: string) => string;
  },
): string {
  const argExpr = options?.argExpr ?? "v";
  const paramName = options?.paramName ?? "v";
  const parts = emitPayloadMessageParts(val, tag, propName, ctx, argExpr, paramName);
  const wrapOutput = options?.wrapOutput;
  const wrappedBody = wrapOutput ? wrapOutput(parts.body) : parts.body;
  let closure: string;
  if (options?.disabledVar) {
    const noop = ctx.mode.kind === "routed_page" ? "RouteEvent::Noop" : "AppMessage::Noop";
    const wrappedNoop = wrapOutput ? wrapOutput(noop) : noop;
    closure = `move |${parts.param}| if ${options.disabledVar} { ${wrappedNoop} } else { ${wrappedBody} }`;
  } else {
    const movePrefix = parts.needsMove ? "move " : "";
    closure = `${movePrefix}|${parts.param}| ${wrappedBody}`;
  }
  return parts.preludeLets.length > 0
    ? `{ ${parts.preludeLets.join(" ")} ${closure} }`
    : closure;
}

export function emitPayloadMessageClosure(
  val: IrValue,
  tag: PrimitiveTag,
  propName: string,
  ctx: EmitViewContext,
  argExpr = "v",
  paramName = "v",
): string {
  return emitPayloadClosureWithDisabled(val, tag, propName, ctx, { argExpr, paramName });
}
