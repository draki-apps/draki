import {
  StaticEvalError,
  matchHrefToRoute,
  type IrChild,
  type IrNode,
  type PrimitiveTag,
} from "@draki/core";
import { applyTuiStyles } from "../style_emit.ts";
import { emitAppMessageExpr } from "./actions.ts";
import {
  allocWidgetIdExpr,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import { emitIrExpr } from "./expr.ts";
import {
  emitBoolExpr,
  emitOwnedTextChildren,
  emitShowCondition,
} from "./messages.ts";
import {
  assertIdent,
  escapeRustString,
  readBool,
  readNumber,
  readString,
  statePathExpr,
} from "./primitives.ts";

export function emitChildNode(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (child.kind === "node") return emitNode(child.node, ctx);
  if (child.kind === "text") {
    return `draki_tui_core::text(${escapeRustString(child.value)})`;
  }
  throw new StaticEvalError(`State binding inside <${parentTag}> must be wrapped in <Text>.`);
}

export function emitSingleOrColNode(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (children.length === 0) return "draki_tui_core::empty()";
  if (children.length === 1) {
    const only = children[0]!;
    if (only.kind === "node" && only.node.tag === "For") {
      return `draki_tui_core::column(${emitForVecExpr(only.node, ctx, emitNode)})`;
    }
    return emitChildNode(only, parentTag, ctx, emitNode);
  }
  return `draki_tui_core::column(${emitChildrenVecExpr(children, parentTag, ctx, emitNode)})`;
}

export function emitForVecExpr(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const each = node.props.each;
  if (!each || (each.kind !== "state" && each.kind !== "expr")) {
    throw new StaticEvalError(`<For> requires each={state.items} or a computed expression.`);
  }
  const bodyChild = node.children[0];
  if (!bodyChild || bodyChild.kind !== "node") {
    throw new StaticEvalError(`<For> requires a body widget node.`);
  }

  const isOwned = each.kind === "expr";
  const exprCode = isOwned ? emitIrExpr(each.expr, ctx) : "";
  const isHoisted = isOwned && Boolean(ctx.hoistPool?.isHoistedIdent(exprCode));
  const iterExpr = isOwned
    ? isHoisted
      ? `${exprCode}.iter()`
      : each.expr.kind === "method_call" || each.expr.kind === "op_call"
        ? `${exprCode}.into_iter()`
        : `(${exprCode}).into_iter()`
    : `${statePathExpr(each.path, ctx, each.source)}.iter()`;

  const depth = ctx.loopIndexVars?.length ?? 0;
  const idxVar = depth === 0 ? "index" : `index_${depth}`;
  const innerCtx: EmitViewContext = {
    ...ctx,
    loopIndexVars: [...(ctx.loopIndexVars ?? []), idxVar],
    loopItemOwned: isOwned && !isHoisted,
    loopItemLocalBorrow: isOwned && isHoisted,
  };
  const bodyExpr = emitNode(bodyChild.node, innerCtx);

  return `{ let mut __draki_items: Vec<draki_tui_core::TuiNode<AppMessage>> = Vec::new(); #[allow(unused_variables)] for (${idxVar}, item) in (${iterExpr}).enumerate() { __draki_items.push(${bodyExpr}); } __draki_items }`;
}

export function emitChildrenVecExpr(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (children.length === 0) return "Vec::new()";

  const hasDynamicExpand = children.some(
    (c) => c.kind === "node" && (c.node.tag === "For" || c.node.tag === "Show"),
  );
  if (!hasDynamicExpand) {
    return `vec![${children.map((c) => emitChildNode(c, parentTag, ctx, emitNode)).join(", ")}]`;
  }

  const stmts: string[] = [
    "let mut __draki_children: Vec<draki_tui_core::TuiNode<AppMessage>> = Vec::new();",
  ];
  for (const child of children) {
    if (child.kind === "node" && child.node.tag === "For") {
      stmts.push(`__draki_children.extend(${emitForVecExpr(child.node, ctx, emitNode)});`);
      continue;
    }
    if (child.kind === "node" && child.node.tag === "Show") {
      const show = child.node;
      const cond = emitShowCondition(show, ctx);
      const fallback = show.props.fallback;
      const thenIsFor =
        show.children.length === 1 &&
        show.children[0]?.kind === "node" &&
        show.children[0].node.tag === "For";
      const elseIsFor = fallback?.kind === "node" && fallback.node.tag === "For";

      if (thenIsFor || elseIsFor) {
        const thenVec = thenIsFor
          ? emitForVecExpr((show.children[0] as { kind: "node"; node: IrNode }).node, ctx, emitNode)
          : emitChildrenVecExpr(show.children, "Show", ctx, emitNode);
        const elseVec = elseIsFor
          ? emitForVecExpr(fallback.node, ctx, emitNode)
          : fallback?.kind === "node"
            ? `vec![${emitNode(fallback.node, ctx)}]`
            : "Vec::new()";
        stmts.push(`if ${cond} { __draki_children.extend(${thenVec}); } else { __draki_children.extend(${elseVec}); }`);
      } else if (fallback?.kind === "node") {
        const thenEl = emitSingleOrColNode(show.children, "Show", ctx, emitNode);
        const elseEl = emitNode(fallback.node, ctx);
        stmts.push(`__draki_children.push(if ${cond} { ${thenEl} } else { ${elseEl} });`);
      } else {
        const thenEl = emitSingleOrColNode(show.children, "Show", ctx, emitNode);
        stmts.push(`if ${cond} { __draki_children.push(${thenEl}); }`);
      }
      continue;
    }
    stmts.push(`__draki_children.push(${emitChildNode(child, parentTag, ctx, emitNode)});`);
  }
  stmts.push("__draki_children");
  return `{ ${stmts.join(" ")} }`;
}

export function emitContainer(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const inner = emitSingleOrColNode(node.children, "Container", ctx, emitNode);
  const base = `draki_tui_core::container(${inner})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitFlexStack(
  node: IrNode,
  direction: "Column" | "Row",
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const fn = direction === "Column" ? "draki_tui_core::column" : "draki_tui_core::row";
  const vecExpr = emitChildrenVecExpr(node.children, direction, ctx, emitNode);
  return applyTuiStyles(`${fn}(${vecExpr})`, node, ctx);
}

export function emitStackOverlay(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const layers = node.children.map((child) => emitChildNode(child, "Stack", ctx, emitNode));
  const base = `draki_tui_core::stack(vec![${layers.join(", ")}])`;
  return applyTuiStyles(base, node, ctx);
}

export function emitGrid(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const cols = Math.max(1, Math.trunc(readNumber(node.props, "columns", "Grid") ?? 3));
  const vecExpr = emitChildrenVecExpr(node.children, "Grid", ctx, emitNode);
  const base = `draki_tui_core::grid(${cols}u16, ${vecExpr})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitScrollArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const explicitId = readString(node.props, "id", "ScrollArea");
  const idExpr = allocWidgetIdExpr("scroll", explicitId, ctx);
  const vecExpr = emitChildrenVecExpr(node.children, "ScrollArea", ctx, emitNode);
  const base = `draki_tui_core::scroll_area(${idExpr}, ${vecExpr})`;
  return applyTuiStyles(base, node, ctx);
}

export function emitSpacer(node: IrNode, ctx: EmitViewContext): string {
  return applyTuiStyles("draki_tui_core::spacer()", node, ctx);
}

export function emitDivider(node: IrNode, ctx: EmitViewContext): string {
  const vertical = readString(node.props, "orientation", "Divider") === "vertical";
  return applyTuiStyles(`draki_tui_core::divider(${vertical})`, node, ctx);
}

export function emitText(node: IrNode, ctx: EmitViewContext): string {
  const textExpr = emitOwnedTextChildren(node.children, "Text", ctx);
  return applyTuiStyles(`draki_tui_core::text(${textExpr})`, node, ctx);
}

export function emitButton(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const disabledVal = node.props.disabled;
  const disabledExpr = disabledVal ? emitBoolExpr(disabledVal, ctx, "disabled") : undefined;
  const isStaticDisabled = disabledVal?.kind === "boolean" && disabledVal.value === true;

  const onPress = node.props.on_press;
  let onPressExpr = "None";
  if (onPress && !isStaticDisabled) {
    const msgExpr = emitAppMessageExpr(onPress, "Button", "onClick", ctx);
    onPressExpr = disabledExpr ? `if ${disabledExpr} { None } else { Some(${msgExpr}) }` : `Some(${msgExpr})`;
  }

  const hasWidget = node.children.some((c) => c.kind === "node");
  let base = hasWidget
    ? `draki_tui_core::button_with_child(${emitSingleOrColNode(node.children, "Button", ctx, emitNode)}, ${onPressExpr})`
    : `draki_tui_core::button(${emitOwnedTextChildren(node.children, "Button", ctx)}, ${onPressExpr})`;

  if (isStaticDisabled) {
    base += ".disabled(true)";
  } else if (disabledExpr) {
    base += `.disabled(${disabledExpr})`;
  }

  return applyTuiStyles(base, node, ctx, { disabledExpr });
}

export function emitLink(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const href = readString(node.props, "href", "Link");
  const replace = readBool(node.props, "replace", "Link") ?? false;
  const back = readBool(node.props, "back", "Link") ?? false;
  const forward = readBool(node.props, "forward", "Link") ?? false;

  let routerMsgExpr: string;
  if (back) {
    routerMsgExpr = "AppMessage::Router(RouterMessage::Back)";
  } else if (forward) {
    routerMsgExpr = "AppMessage::Router(RouterMessage::Forward)";
  } else if (href) {
    const matched = matchHrefToRoute(href, ctx.mode.pages);
    if (!matched) {
      throw new StaticEvalError(`<Link href="${href}"> does not match any route in app/.`, {
        tag: "Link",
        prop: "href",
      });
    }
    const variant = replace ? "Replace" : "Push";
    routerMsgExpr = `AppMessage::Router(RouterMessage::${variant}(Location::parse(${escapeRustString(href)})))`;
  } else {
    throw new StaticEvalError(`<Link> requires href, back, or forward.`);
  }

  const hasWidget = node.children.some((c) => c.kind === "node");
  const base = hasWidget
    ? `draki_tui_core::button_with_child(${emitSingleOrColNode(node.children, "Link", ctx, emitNode)}, Some(${routerMsgExpr}))`
    : `draki_tui_core::button(${emitOwnedTextChildren(node.children, "Link", ctx)}, Some(${routerMsgExpr}))`;

  return applyTuiStyles(base, node, ctx);
}

export function emitShowStandalone(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const cond = emitShowCondition(node, ctx);
  const thenExpr = emitSingleOrColNode(node.children, "Show", ctx, emitNode);
  const fallback = node.props.fallback;
  const elseExpr =
    fallback?.kind === "node" ? emitNode(fallback.node, ctx) : "draki_tui_core::empty()";
  return `if ${cond} { ${thenExpr} } else { ${elseExpr} }`;
}

export function emitOpaque(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const inner = emitSingleOrColNode(node.children, "Opaque", ctx, emitNode);
  return `draki_tui_core::opaque(${inner})`;
}

/** Graceful passthrough for `<Motion>` on terminal targets (honors `when` visibility if set). */
export function emitMotion(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const inner = emitSingleOrColNode(node.children, "Motion", ctx, emitNode);
  if (node.props.when) {
    const cond = emitBoolExpr(node.props.when, ctx, "when");
    return `if ${cond} { ${inner} } else { draki_tui_core::empty() }`;
  }
  return inner;
}

export function emitSlot(node: IrNode, ctx: EmitViewContext): string {
  if (ctx.mode.kind !== "routed_layout") {
    throw new StaticEvalError(`{children} slot is only supported inside layout.tsx.`);
  }
  const slotName = readString(node.props, "name", "Slot") ?? "children";
  return assertIdent(slotName, "slot name");
}
