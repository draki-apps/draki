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
  emitPayloadAppMessageExpr,
  isUnitActionValue,
} from "./actions.ts";
import {
  allocWidgetIdExpr,
  isLoopItemOwned,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import {
  emitIrExpr,
  emitKeyStringExpr,
  isScopedEmptyListField,
  lookupScopedStateDecl,
  statePathExpr,
} from "./expr.ts";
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
import { emitSingleOrColNode } from "./widgets_basic.ts";

function emitWebStringList(val: IrValue | undefined, ctx: EmitViewContext): string {
  if (!val) return "Vec::new()";
  if (val.kind === "string_list") {
    const items = val.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
    return `vec![${items}]`;
  }
  if (val.kind === "state") {
    return `${statePathExpr(val.path, ctx, val.source, val.index_var, val.key_expr)}.iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
  }
  if (val.kind === "loop_item") {
    return `${loopItemExpr(val.var_name, val.path)}.iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
  }
  if (val.kind === "expr") {
    const exprCode = emitIrExpr(val.expr, ctx);
    return `(${exprCode}).iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
  }
  throw new StaticEvalError(
    `Expected string[] literal, state list, or list expression, got "${val.kind}".`,
  );
}

function emitWebItemsSlice(val: IrValue, ctx: EmitViewContext): string {
  if (val.kind === "string_list") {
    const items = val.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
    return `&[${items}]`;
  }
  if (val.kind === "state") {
    const code = statePathExpr(val.path, ctx, val.source, val.index_var, val.key_expr);
    const scoped = lookupScopedStateDecl(val.path, ctx, val.source, val.index_var, val.key_expr);
    if (
      (scoped?.kind === "string_list" || scoped?.kind === "struct_list") &&
      scoped.initial.length === 0
    ) {
      return code;
    }
    if (scoped?.kind === "struct" && val.path.length >= 2 && isScopedEmptyListField(scoped, val.path.slice(1))) {
      return code;
    }
    return `&${code}`;
  }
  if (val.kind === "loop_item") {
    const code = loopItemExpr(val.var_name, val.path);
    return isLoopItemOwned(val.var_name, ctx) || val.path.length > 0 ? `&${code}` : code;
  }
  if (val.kind === "expr") {
    const code = emitIrExpr(val.expr, ctx);
    return ctx.hoistPool?.isHoistedIdent(code) ? `&${code}` : `&(${code})`;
  }
  throw new StaticEvalError(
    `Expected list state, loop item list, string[] literal, or list expression for items slice, got "${val.kind}".`,
  );
}

/** Creates the engine emit helper facade passed to external Draki compiler plugins targeting `"web"`. */
export function createWebEmitHelpers(
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): EngineEmitHelpers {
  return {
    engine: "web",
    capabilities: DEFAULT_ENGINE_CAPABILITIES.web,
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
      const itemOwned = options.itemOwned ?? false;
      const depthMatch = idxVar.match(/^index_(\d+)$/);
      const itemVar = options.itemVar
        ? assertIdent(options.itemVar, "loop item")
        : depthMatch
          ? `item_${depthMatch[1]}`
          : "item";
      const nextOwnedByVar = new Map(ctx.loopItemOwnedByVar ?? []);
      nextOwnedByVar.set(itemVar, itemOwned);
      const loopCtx: EmitViewContext = {
        ...ctx,
        loopIndexVars: [...(ctx.loopIndexVars ?? []), idxVar],
        loopItemOwned: itemOwned,
        loopItemLocalBorrow: options.itemLocalBorrow ?? false,
        loopItemOwnedByVar: nextOwnedByVar,
      };
      return emitNode(node, loopCtx);
    },
    emitSingleChild(children: readonly IrChild[], tag: string): string {
      return emitSingleOrColNode([...children], tag, ctx, emitNode);
    },
    emitStringRefExpr(val: IrValue | undefined, fallback = `""`): string {
      return emitAsStrExpr(val, ctx, fallback);
    },
    emitOwnedStringExpr(val: IrValue | undefined, fallback = `""`): string {
      if (!val) return `${fallback}.to_string()`;
      if (val.kind === "string") return `${escapeRustString(val.value)}.to_string()`;
      if (val.kind === "loop_index") {
        return `${assertIdent(val.var_name, "loop index")}.to_string()`;
      }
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
      return emitWebStringList(val, ctx);
    },
    emitItemsSliceExpr(val: IrValue): string {
      return emitWebItemsSlice(val, ctx);
    },
    emitExpr(expr: IrExpr): string {
      return emitIrExpr(expr, ctx);
    },
    emitLength(val: IrValue | undefined): string | undefined {
      if (!val || val.kind !== "length") return undefined;
      switch (val.mode) {
        case "fill":
          return "draki_web_core::WebLength::Fill";
        case "shrink":
          return "draki_web_core::WebLength::Shrink";
        case "fixed":
          return `draki_web_core::WebLength::Px(${formatFloat(val.value)})`;
        case "portion":
          return `draki_web_core::WebLength::Flex(${formatFloat(val.value)})`;
      }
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
        return `{ let __draki_msg = ${msgExpr}; move |_: ${eventType}| __draki_msg.clone() }`;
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
        return `{ let __draki_key: String = ${keyInit}; move |${eventParam}: ${eventType}| ${msgExpr} }`;
      }
      const msgExpr = emitPayloadAppMessageExpr(val, tag, propName, ctx, payloadExpr);
      return `move |${eventParam}: ${eventType}| ${msgExpr}`;
    },
    allocElementId(prefix: string, explicitId?: string, debugNodeId?: string): string {
      return allocWidgetIdExpr(prefix, explicitId ?? debugNodeId, ctx);
    },
  };
}
