import { StaticEvalError, type IrNode, type IrValue } from "@draki/core";
import { assertSafeWebHref, assertSafeWebHtmlTag } from "../primitives.ts";
import { applyWebStyles } from "../style_emit.ts";
import { emitAppMessageExpr, emitWebValueCallback, isUnitActionValue } from "./actions.ts";
import type { EmitViewContext, NodeEmitter } from "./context.ts";
import { emitIrExpr, statePathExpr } from "./expr.ts";
import { emitAttrValueExpr, emitOwnedStringExpr, emitOwnedTextChildren } from "./messages.ts";
import { escapeRustString, readString } from "./primitives.ts";
import { emitChildrenVecExpr } from "./widgets_basic.ts";

function emitWebPointerCallback(
  val: IrValue,
  propName: string,
  ctx: EmitViewContext,
): string {
  if (isUnitActionValue(val)) {
    return emitWebValueCallback(
      val,
      "WebCanvas",
      propName,
      ctx,
      "draki_web_core::WebPointerEvent",
    );
  }
  let payloadExpr = "__ev";
  if (val.kind === "local_setter") {
    if (val.valueKind === "string") {
      payloadExpr = 'format!("{:.1},{:.1}", __ev.x, __ev.y)';
    } else if (val.valueKind === "bool") {
      payloadExpr = "true";
    } else if (val.valueKind === "number") {
      const decl = ctx.autoMessages?.decls.find((d) => d.id === val.field);
      payloadExpr = decl?.kind === "int" ? "__ev.x.round() as i32" : "__ev.x";
    }
  }
  return emitWebValueCallback(
    val,
    "WebCanvas",
    propName,
    ctx,
    "draki_web_core::WebPointerEvent",
    payloadExpr,
    "__ev",
  );
}

function emitWebKeyCallback(
  val: IrValue,
  propName: string,
  ctx: EmitViewContext,
): string {
  if (isUnitActionValue(val)) {
    return emitWebValueCallback(val, "WebCanvas", propName, ctx, "draki_web_core::WebKeyEvent");
  }
  let payloadExpr = "__ev";
  if (val.kind === "local_setter") {
    if (val.valueKind === "string") {
      payloadExpr = "__ev.key.clone()";
    } else if (val.valueKind === "bool") {
      payloadExpr = "true";
    }
  }
  return emitWebValueCallback(
    val,
    "WebCanvas",
    propName,
    ctx,
    "draki_web_core::WebKeyEvent",
    payloadExpr,
    "__ev",
  );
}

function emitWebChildrenOrTextVec(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (node.children.length === 0) return "Vec::new()";
  if (node.children.every((c) => c.kind !== "node")) {
    return `vec![draki_web_core::text(${emitOwnedTextChildren(node.children, node.tag, ctx)})]`;
  }
  return emitChildrenVecExpr(node.children, node.tag, ctx, emitNode);
}

function emitOptionalU32Expr(val: IrValue | undefined, ctx: EmitViewContext): string {
  if (!val) return "None";
  if (val.kind === "number") return `Some(${Math.max(0, Math.round(val.value))}u32)`;
  if (val.kind === "state") {
    return `Some(((${statePathExpr(val.path, ctx, val.source, val.index_var, val.key_expr)}) as f64).max(0.0).round() as u32)`;
  }
  if (val.kind === "expr") {
    return `Some(((${emitIrExpr(val.expr, ctx)}) as f64).max(0.0).round() as u32)`;
  }
  throw new StaticEvalError(`<WebCanvas> width/height expected numeric value, got "${val.kind}".`);
}

/** Emits `draki_web_core::web_html(tag, children)` for `<WebHtml>`. */
export function emitWebHtml(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const rawHtmlTag = readString(node.props, "html_tag", "WebHtml") ?? "div";
  const htmlTag = assertSafeWebHtmlTag(rawHtmlTag);
  const childrenVec = emitWebChildrenOrTextVec(node, ctx, emitNode);
  let base = `draki_web_core::web_html(${escapeRustString(htmlTag)}, ${childrenVec})`;
  if (node.props.on_press) {
    base += `.on_click(${emitAppMessageExpr(node.props.on_press, "WebHtml", "onClick", ctx)})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true });
}

/** Emits `draki_web_core::web_canvas(width, height)` for `<WebCanvas>`. */
export function emitWebCanvas(node: IrNode, ctx: EmitViewContext): string {
  const widthOpt = emitOptionalU32Expr(node.props.canvas_width, ctx);
  const heightOpt = emitOptionalU32Expr(node.props.canvas_height, ctx);
  let base = `draki_web_core::web_canvas(${widthOpt}, ${heightOpt})`;

  if (node.props.on_press) {
    base += `.on_click(${emitAppMessageExpr(node.props.on_press, "WebCanvas", "onClick", ctx)})`;
  }
  if (node.props.on_pointer_down) {
    base += `.on_pointer_down(${emitWebPointerCallback(node.props.on_pointer_down, "onPointerDown", ctx)})`;
  }
  if (node.props.on_pointer_move) {
    base += `.on_pointer_move(${emitWebPointerCallback(node.props.on_pointer_move, "onPointerMove", ctx)})`;
  }
  if (node.props.on_pointer_up) {
    base += `.on_pointer_up(${emitWebPointerCallback(node.props.on_pointer_up, "onPointerUp", ctx)})`;
  }
  if (node.props.on_key_down) {
    base += `.on_key_down(${emitWebKeyCallback(node.props.on_key_down, "onKeyDown", ctx)})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true });
}

/** Emits `draki_web_core::web_anchor(href, children)` for `<WebAnchor>`. */
export function emitWebAnchor(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (node.props.href?.kind === "string") {
    assertSafeWebHref(node.props.href.value, "WebAnchor", "href");
  }
  const hrefExpr = emitOwnedStringExpr(node.props.href, ctx, `"#"`);
  const childrenVec = emitWebChildrenOrTextVec(node, ctx, emitNode);
  let base = `draki_web_core::web_anchor(${hrefExpr}, ${childrenVec})`;

  if (node.props.target) {
    base += `.attr("target", ${emitAttrValueExpr(node.props.target, ctx)})`;
  }
  if (node.props.rel) {
    base += `.attr("rel", ${emitAttrValueExpr(node.props.rel, ctx)})`;
  }
  if (node.props.download) {
    if (node.props.download.kind === "boolean") {
      if (node.props.download.value) {
        base += `.attr("download", "")`;
      }
    } else {
      base += `.attr("download", ${emitAttrValueExpr(node.props.download, ctx)})`;
    }
  }
  if (node.props.on_press) {
    base += `.on_click(${emitAppMessageExpr(node.props.on_press, "WebAnchor", "onClick", ctx)})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true });
}

/** Emits `draki_web_core::web_portal(target, children)` for `<WebPortal>`. */
export function emitWebPortal(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const targetExpr = emitOwnedStringExpr(node.props.target, ctx, `"#draki-portal"`);
  const childrenVec = emitWebChildrenOrTextVec(node, ctx, emitNode);
  const base = `draki_web_core::web_portal(${targetExpr}, ${childrenVec})`;
  return applyWebStyles(base, node, ctx);
}
