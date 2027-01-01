import {
  DEFAULT_ENGINE_CAPABILITIES,
  StaticEvalError,
  type EngineEmitHelpers,
  type IrChild,
  type IrExpr,
  type IrNode,
  type IrValue,
} from "@draki/core";
import {
  emitAppMessageExpr,
  emitPayloadAppMessageBinding,
  isUnitActionValue,
} from "./actions.ts";
import {
  allocElementIdExpr,
  allocInputKeyExpr,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import { emitIrExpr, emitStatePathExpr } from "./expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitOwnedStringExpr,
} from "./messages.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  loopItemExpr,
} from "./primitives.ts";
import { emitSingleOrColElement } from "./widgets_basic.ts";

function emitGpuiStringList(val: IrValue | undefined, ctx: EmitViewContext): string {
  if (!val) return "Vec::new()";
  if (val.kind === "string_list") {
    const items = val.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
    return `vec![${items}]`;
  }
  if (val.kind === "state") {
    return `${emitStatePathExpr(val.path, ctx, val.source, val.index_var, val.key_expr)}.iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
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

function emitGpuiItemsSlice(val: IrValue, ctx: EmitViewContext): string {
  if (val.kind === "state") {
    return `&(${emitStatePathExpr(val.path, ctx, val.source, val.index_var, val.key_expr)})[..]`;
  }
  if (val.kind === "loop_item") {
    return `&(${loopItemExpr(val.var_name, val.path)})[..]`;
  }
  if (val.kind === "expr") {
    return `&(${emitIrExpr(val.expr, ctx)})[..]`;
  }
  if (val.kind === "string_list") {
    // Static literals borrow as `&[&'static str]` (slice consumers are generic over `T`).
    const items = val.values.map(escapeRustString).join(", ");
    return `&[${items}][..]`;
  }
  throw new StaticEvalError(
    `Expected symbolic list state, loop item, expression, or string[] literal, got "${val.kind}".`,
  );
}

export function createGpuiEmitHelpers(
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): EngineEmitHelpers {
  return {
    engine: "gpui",
    capabilities: DEFAULT_ENGINE_CAPABILITIES.gpui,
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
      const idxVar = assertIdent(options.indexVar, "loop index");
      const idxMatch = /^index_(\d+)$/.exec(idxVar);
      const itemVar = options.itemVar
        ? assertIdent(options.itemVar, "loop item")
        : idxMatch
          ? `item_${idxMatch[1]}`
          : "item";
      const itemOwned = Boolean(options.itemOwned);
      const nextOwnedVars = new Map(ctx.loopItemOwnedVars ?? []);
      nextOwnedVars.set(itemVar, itemOwned);
      const innerCtx: EmitViewContext = {
        ...ctx,
        loopIndexVars: [...(ctx.loopIndexVars ?? []), idxVar],
        loopKeyVars: [...(ctx.loopKeyVars ?? []), undefined],
        loopItemVars: [...(ctx.loopItemVars ?? []), itemVar],
        loopItemOwned: itemOwned,
        loopItemLocalBorrow: Boolean(options.itemLocalBorrow),
        loopItemOwnedVars: nextOwnedVars,
      };
      return emitNode(node, innerCtx);
    },
    emitSingleChild(children: readonly IrChild[], tag: string): string {
      return emitSingleOrColElement([...children], tag, ctx, emitNode);
    },
    emitStringRefExpr(val: IrValue | undefined, fallback = `""`): string {
      return emitAsStrExpr(val, ctx, fallback);
    },
    emitOwnedStringExpr(val: IrValue | undefined, fallback = `""`): string {
      if (!val) return `${fallback}.to_string()`;
      if (val.kind === "string") return `${escapeRustString(val.value)}.to_string()`;
      if (val.kind === "loop_index") return `${assertIdent(val.var_name, "loop index")}.to_string()`;
      return emitOwnedStringExpr(val, ctx, fallback);
    },
    emitBoolExpr(val: IrValue | undefined, fallback = "false"): string {
      if (!val) return fallback;
      return emitBoolExpr(val, ctx, "bool");
    },
    emitFloatExpr(val: IrValue | undefined, fallback = "0.0_f32"): string {
      return emitFloatValueExpr(val, ctx, fallback);
    },
    emitStringListExpr(val: IrValue | undefined): string {
      return emitGpuiStringList(val, ctx);
    },
    emitItemsSliceExpr(val: IrValue): string {
      return emitGpuiItemsSlice(val, ctx);
    },
    emitExpr(expr: IrExpr): string {
      return emitIrExpr(expr, ctx);
    },
    emitLength(val: IrValue | undefined): string | undefined {
      if (!val || val.kind !== "length") return undefined;
      if (val.mode === "fixed") return `gpui::px(${formatFloat(val.value)})`;
      return undefined;
    },
    isUnitAction: isUnitActionValue,
    getLocalSetterDecl(field: string) {
      return ctx.autoMessages?.decls.find((d) => d.id === field);
    },
    emitUnitAction(val: IrValue, tag: string, propName: string): string {
      return emitAppMessageExpr(val, tag, propName, ctx);
    },
    emitEventCallback({ val, tag, propName, eventParam, eventType, payloadExpr }) {
      if (isUnitActionValue(val)) {
        const msgExpr = emitAppMessageExpr(val, tag, propName, ctx);
        return `{ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } }`;
      }
      const { preLet, msgExpr } = emitPayloadAppMessageBinding(
        val,
        tag,
        propName,
        ctx,
        payloadExpr,
      );
      return `{ let __draki_app = cx.entity(); ${preLet}move |${eventParam}: ${eventType}, window, cx| { let __draki_msg = ${msgExpr}; __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg, window, cx)); } }`;
    },
    allocElementId(prefix: string, explicitId?: string, debugNodeId?: string): string {
      return allocElementIdExpr(prefix, explicitId, ctx, debugNodeId);
    },
    allocScrollHandleKey(explicitId?: string): string {
      return allocInputKeyExpr("scroll", explicitId, ctx);
    },
  };
}
