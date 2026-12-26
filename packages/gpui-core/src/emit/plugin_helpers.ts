import {
  StaticEvalError,
  type EngineEmitHelpers,
  type IrChild,
  type IrExpr,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { emitAppMessageExpr, emitPayloadAppMessageExpr } from "./actions.ts";
import { allocElementIdExpr, type EmitViewContext, type NodeEmitter } from "./context.ts";
import { emitIrExpr } from "./expr.ts";
import { emitAsStrExpr, emitBoolExpr, emitOwnedStringExpr } from "./messages.ts";
import { assertIdent, escapeRustString, formatFloat, statePathExpr } from "./primitives.ts";
import { emitSingleOrColElement } from "./widgets_basic.ts";

function isUnitActionValue(val: IrValue): boolean {
  return (
    val.kind === "theme_action" ||
    val.kind === "local_action" ||
    val.kind === "combined_action" ||
    (val.kind === "contract_action" &&
      ((val.args && val.args.length > 0) || !val.acceptsPayload))
  );
}

function emitGpuiStringList(val: IrValue | undefined, ctx: EmitViewContext): string {
  if (!val) return "Vec::new()";
  if (val.kind === "string_list") {
    const items = val.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
    return `vec![${items}]`;
  }
  if (val.kind === "state") {
    return `${statePathExpr(val.path, ctx, val.source)}.iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
  }
  if (val.kind === "expr") {
    const exprCode = emitIrExpr(val.expr, ctx);
    return `(${exprCode}).iter().map(|s| s.to_string()).collect::<Vec<String>>()`;
  }
  throw new StaticEvalError(`Expected string[] literal, state list, or list expression, got "${val.kind}".`);
}

export function createGpuiEmitHelpers(
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): EngineEmitHelpers {
  return {
    engine: "gpui",
    isRoutedPage: ctx.mode.kind === "routed_page",
    devtools: Boolean(ctx.devtools),
    emitChild(node: IrNode): string {
      return emitNode(node, ctx);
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
    emitStringListExpr(val: IrValue | undefined): string {
      return emitGpuiStringList(val, ctx);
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
      const msgExpr = emitPayloadAppMessageExpr(val, tag, propName, ctx, payloadExpr);
      return `{ let __draki_app = cx.entity(); move |${eventParam}: ${eventType}, window, cx| { let __draki_msg = ${msgExpr}; __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg, window, cx)); } }`;
    },
    allocElementId(prefix: string, explicitId?: string, debugNodeId?: string): string {
      return allocElementIdExpr(prefix, explicitId, ctx, debugNodeId);
    },
  };
}
