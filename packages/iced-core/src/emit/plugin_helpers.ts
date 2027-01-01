import {
  DEFAULT_ENGINE_CAPABILITIES,
  StaticEvalError,
  type EngineEmitHelpers,
  type IrChild,
  type IrExpr,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { emitPayloadMessageClosure, emitUnitMessageExpr } from "./actions.ts";
import type { EmitViewContext, NodeEmitter } from "./context.ts";
import { emitIrExpr, emitStateReadExpr } from "./expr.ts";
import { emitBoolExpr, emitFloatValueExpr, emitRouteTextExpr } from "./messages.ts";
import {
  assertIdent,
  emitLength,
  escapeRustString,
  getLoopVarInfo,
  isScopedLocalStateInfo,
  loopItemExpr,
  statePathExpr,
} from "./primitives.ts";
import { emitSingleOrColumnChildren } from "./widgets_basic.ts";

function isUnitActionValue(val: IrValue): boolean {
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

function emitIcedStringRef(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback: string,
): string {
  if (!val) return fallback;
  if (val.kind === "string") return escapeRustString(val.value);
  if (val.kind === "state") {
    if (isScopedLocalStateInfo(val.path, ctx, val.source, val.index_var, val.key_expr)) {
      return emitStateReadExpr(val.path, ctx, val.source, val.index_var, val.key_expr);
    }
    return `&${statePathExpr(val.path, ctx, val.source)}`;
  }
  if (val.kind === "loop_item") {
    return val.path.length === 0
      ? `AsRef::<str>::as_ref(&${loopItemExpr(val.var_name, [])})`
      : `AsRef::<str>::as_ref(&${loopItemExpr(val.var_name, val.path)})`;
  }
  if (val.kind === "param") return `params.${assertIdent(val.name, "route param")}.as_str()`;
  if (
    val.kind === "route_pathname" ||
    val.kind === "route_hash" ||
    val.kind === "route_query" ||
    val.kind === "theme_name"
  ) {
    return emitRouteTextExpr(val);
  }
  if (val.kind === "expr") {
    return `AsRef::<str>::as_ref(&${emitIrExpr(val.expr, ctx)})`;
  }
  throw new StaticEvalError(`Expected string or state/expr binding, got "${val.kind}".`);
}

function emitIcedOwnedString(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback: string,
): string {
  if (!val) return `${fallback}.to_string()`;
  if (val.kind === "string") return `${escapeRustString(val.value)}.to_string()`;
  if (val.kind === "loop_index") return `${assertIdent(val.var_name, "loop index")}.to_string()`;
  if (val.kind === "expr") return `${emitIrExpr(val.expr, ctx)}.to_string()`;
  return `${emitIcedStringRef(val, ctx, fallback)}.to_string()`;
}

function emitIcedStringList(val: IrValue | undefined, ctx: EmitViewContext): string {
  if (!val) return "Vec::new()";
  if (val.kind === "string_list") {
    const items = val.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
    return `vec![${items}]`;
  }
  if (val.kind === "state") {
    return `${emitStateReadExpr(val.path, ctx, val.source, val.index_var, val.key_expr)}.iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
  }
  if (val.kind === "loop_item") {
    return `${loopItemExpr(val.var_name, val.path)}.iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
  }
  if (val.kind === "expr") {
    const exprCode = emitIrExpr(val.expr, ctx);
    return `(${exprCode}).iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
  }
  throw new StaticEvalError(`Expected string[] literal, state list, or list expression, got "${val.kind}".`);
}

function emitIcedItemsSlice(val: IrValue, ctx: EmitViewContext): string {
  if (val.kind === "state") {
    if (isScopedLocalStateInfo(val.path, ctx, val.source, val.index_var, val.key_expr)) {
      return emitStateReadExpr(val.path, ctx, val.source, val.index_var, val.key_expr);
    }
    return `&${statePathExpr(val.path, ctx, val.source)}`;
  }
  if (val.kind === "loop_item") {
    const code = loopItemExpr(val.var_name, val.path);
    return getLoopVarInfo(val.var_name, ctx).owned || val.path.length > 0 ? `&${code}` : code;
  }
  if (val.kind === "expr") {
    const exprCode = emitIrExpr(val.expr, ctx);
    return ctx.hoistPool?.isHoistedIdent(exprCode) ? `&${exprCode}` : `&(${exprCode})`;
  }
  if (val.kind === "string_list") {
    return `&[${val.values.map(escapeRustString).join(", ")}]`;
  }
  throw new StaticEvalError(
    `Expected symbolic state list, loop_item list, or list expression, got "${val.kind}".`,
  );
}

export function createIcedEmitHelpers(
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): EngineEmitHelpers {
  return {
    engine: "iced",
    capabilities: DEFAULT_ENGINE_CAPABILITIES.iced,
    isRoutedPage: ctx.mode.kind === "routed_page",
    devtools: Boolean(ctx.devtools),
    emitChild(node: IrNode): string {
      return emitNode(node, ctx);
    },
    emitLoopChild(
      node: IrNode,
      options: {
        indexVar: string;
        itemVar?: string;
        itemOwned?: boolean;
        itemLocalBorrow?: boolean;
      },
    ): string {
      const owned = options.itemOwned ?? false;
      const localBorrow = options.itemLocalBorrow ?? false;
      const idxMatch = /^index_(\d+)$/.exec(options.indexVar);
      const itemVar = options.itemVar
        ? assertIdent(options.itemVar, "loop item")
        : idxMatch
          ? `item_${idxMatch[1]}`
          : "item";
      const nextLoopVars = new Map(ctx.loopVars);
      nextLoopVars.set(itemVar, { owned, localBorrow });
      return emitNode(node, {
        ...ctx,
        loopItemOwned: owned,
        loopItemLocalBorrow: localBorrow,
        loopVars: nextLoopVars,
      });
    },
    emitSingleChild(children: readonly IrChild[], tag: string): string {
      return emitSingleOrColumnChildren([...children], tag, ctx, emitNode);
    },
    emitStringRefExpr(val: IrValue | undefined, fallback = `""`): string {
      return emitIcedStringRef(val, ctx, fallback);
    },
    emitOwnedStringExpr(val: IrValue | undefined, fallback = `""`): string {
      return emitIcedOwnedString(val, ctx, fallback);
    },
    emitBoolExpr(val: IrValue | undefined, fallback = "false"): string {
      if (!val) return fallback;
      return emitBoolExpr(val, ctx, "bool");
    },
    emitFloatExpr(val: IrValue | undefined, fallback = "0.0_f32"): string {
      return emitFloatValueExpr(val, ctx, fallback);
    },
    emitStringListExpr(val: IrValue | undefined): string {
      return emitIcedStringList(val, ctx);
    },
    emitItemsSliceExpr(val: IrValue): string {
      return emitIcedItemsSlice(val, ctx);
    },
    emitExpr(expr: IrExpr): string {
      return emitIrExpr(expr, ctx);
    },
    emitLength(val: IrValue | undefined): string | undefined {
      if (!val || val.kind !== "length") return undefined;
      return emitLength(val);
    },
    isUnitAction: isUnitActionValue,
    getLocalSetterDecl(field: string) {
      return ctx.autoMessages?.decls.find((d) => d.id === field);
    },
    emitUnitAction(val: IrValue, tag: string, propName: string): string {
      return emitUnitMessageExpr(val, tag, propName, ctx);
    },
    emitEventCallback({ val, tag, propName, eventParam, payloadExpr }) {
      if (isUnitActionValue(val)) {
        const unitMsg = emitUnitMessageExpr(val, tag, propName, ctx);
        return `{ let __draki_msg = ${unitMsg}; move |_| __draki_msg.clone() }`;
      }
      const closure = emitPayloadMessageClosure(val, tag, propName, ctx, payloadExpr, eventParam);
      return closure.startsWith("move ") ? closure : `move ${closure}`;
    },
    allocElementId(prefix: string, explicitId?: string, debugNodeId?: string): string {
      return escapeRustString(explicitId ?? debugNodeId ?? `draki_${prefix}`);
    },
  };
}
