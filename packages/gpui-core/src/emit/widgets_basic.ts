import {
  StaticEvalError,
  matchHrefToRoute,
  type IrChild,
  type IrExpr,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
  type ResolvedMotionPose,
} from "@draki/core";
import { USIZE_RETURN_OPS } from "../ops_emit.ts";
import { applyGpuiStyles } from "../style_emit.ts";
import {
  emitAppMessageExpr,
  emitGpuiClickClosure,
  emitPayloadAppMessageBinding,
  extractListElementRustType,
  isUnitActionValue,
  resolveListExprElementRustType,
  resolveLoopItemRustType,
  resolveStateExprRustType,
} from "./actions.ts";
import {
  allocElementIdExpr,
  allocInputKeyExpr,
  emitDevToolsDivExpr,
  isLoopItemOwned,
  wrapGpuiTrackedNode,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import {
  emitIrExpr,
  emitIrReadOnlyFilter,
  emitKeySharedStringExpr,
  emitStatePathExpr,
  resolveUiStateField,
} from "./expr.ts";
import {
  emitBoolExpr,
  emitOwnedTextChildren,
  emitShowCondition,
} from "./messages.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  loopItemExpr,
  readBool,
  readLength,
  readNumber,
  readString,
} from "./primitives.ts";
import {
  OUTLINE_CHILDREN_CHUNK_WEIGHT,
  OUTLINE_CHILDREN_MAX_INLINE,
  OUTLINE_DEEP_WRAPPER_MIN_WEIGHT,
  OUTLINE_SHOW_CHAIN_BUDGET,
  OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT,
  OUTLINE_SHOW_INLINE_ACCUM_BUDGET,
  OUTLINE_SINGLE_WRAPPER_MAX_DEPTH,
  OUTLINE_SUBTREE_THRESHOLD,
  estimateIrChildWeight,
  estimateIrChildrenWeight,
  estimateIrNodeWeight,
  irChildContainsSlot,
  irChildrenContainSlot,
  irNodeContainsSlot,
  nextOutlineChainCtx,
} from "./outline.ts";

function withGpuiParentAxis(ctx: EmitViewContext, axis: "row" | "column"): EmitViewContext {
  return { ...ctx, parentAxis: axis };
}

function getGpuiParentAxis(ctx: EmitViewContext): "row" | "column" | undefined {
  return ctx.parentAxis;
}

export function maybeOutlineGpuiNode(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  threshold = OUTLINE_SUBTREE_THRESHOLD,
): string {
  if (!ctx.outliner || ctx.inAppCx || ctx.tooltipCaptures) {
    return emitNode(node, ctx);
  }
  const weight = estimateIrNodeWeight(node, ctx.outliner.weightCache);
  if (weight < threshold) {
    return emitNode(node, nextOutlineChainCtx(ctx));
  }
  if (irNodeContainsSlot(node, ctx.outliner.slotCache)) {
    return emitNode(node, nextOutlineChainCtx(ctx));
  }
  return ctx.outliner.outlineExpr(ctx, "gpui::AnyElement", node, false, (subCtx) =>
    emitNode(node, subCtx),
  );
}

function emitSingleOrColElementInline(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (children.length === 0) return "gpui::div().into_any_element()";
  if (children.length === 1) {
    const only = children[0]!;
    if (only.kind === "node" && only.node.tag === "For") {
      return `gpui::div().flex().flex_col().children(${emitForVecExpr(only.node, ctx, emitNode)}).into_any_element()`;
    }
    if (
      only.kind === "node" &&
      ctx.outliner &&
      !ctx.inAppCx &&
      !ctx.tooltipCaptures &&
      (ctx.inlineChainDepth ?? 0) >= OUTLINE_SINGLE_WRAPPER_MAX_DEPTH
    ) {
      return maybeOutlineGpuiNode(only.node, ctx, emitNode, OUTLINE_DEEP_WRAPPER_MIN_WEIGHT);
    }
    return emitChildElement(only, parentTag, nextOutlineChainCtx(ctx), emitNode);
  }
  let expr = "gpui::div().flex().flex_col()";
  expr += appendGpuiChildren(children, parentTag, withGpuiParentAxis(ctx, "column"), emitNode);
  return `${expr}.into_any_element()`;
}

function maybeOutlineGpuiSingleOrCol(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  threshold = OUTLINE_SUBTREE_THRESHOLD,
): string {
  if (children.length === 0) return "gpui::div().into_any_element()";
  if (!ctx.outliner || ctx.inAppCx || ctx.tooltipCaptures) {
    return emitSingleOrColElementInline(children, parentTag, ctx, emitNode);
  }
  const weight = estimateIrChildrenWeight(children, ctx.outliner.weightCache);
  const hasSlot = irChildrenContainSlot(children, ctx.outliner.slotCache);
  if (weight >= threshold && !hasSlot) {
    if (children.length === 1 && children[0]!.kind === "node" && children[0]!.node.tag !== "For") {
      const onlyNode = children[0]!.node;
      return ctx.outliner.outlineExpr(ctx, "gpui::AnyElement", onlyNode, false, (subCtx) =>
        emitNode(onlyNode, subCtx),
      );
    }
    return ctx.outliner.outlineExpr(ctx, "gpui::AnyElement", children, false, (subCtx) =>
      emitSingleOrColElementInline(children, parentTag, subCtx, emitNode),
    );
  }
  if (
    children.length === 1 &&
    (ctx.inlineChainDepth ?? 0) >= OUTLINE_SINGLE_WRAPPER_MAX_DEPTH &&
    weight >= OUTLINE_DEEP_WRAPPER_MIN_WEIGHT &&
    !hasSlot
  ) {
    const only = children[0]!;
    if (only.kind === "node" && only.node.tag !== "For") {
      return ctx.outliner.outlineExpr(ctx, "gpui::AnyElement", only.node, false, (subCtx) =>
        emitNode(only.node, subCtx),
      );
    }
  }
  return emitSingleOrColElementInline(children, parentTag, nextOutlineChainCtx(ctx), emitNode);
}

export function emitChildElement(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (child.kind === "node") return emitNode(child.node, ctx);
  if (child.kind === "text") {
    return `gpui::div().child(${escapeRustString(child.value)}).into_any_element()`;
  }
  throw new StaticEvalError(`State binding inside <${parentTag}> must be wrapped in <Text>.`);
}

export function emitSingleOrColElement(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  return emitSingleOrColElementInline(children, parentTag, ctx, emitNode);
}

export function emitForVecExpr(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  outlineThreshold = OUTLINE_SUBTREE_THRESHOLD,
): string {
  if (ctx.outliner && !ctx.inAppCx && !ctx.tooltipCaptures) {
    const weight = estimateIrNodeWeight(node, ctx.outliner.weightCache);
    if (weight >= outlineThreshold && !irNodeContainsSlot(node, ctx.outliner.slotCache)) {
      return ctx.outliner.outlineExpr(ctx, "Vec<gpui::AnyElement>", node, false, (subCtx) =>
        emitForVecExprInline(node, subCtx, emitNode),
      );
    }
  }
  return emitForVecExprInline(node, ctx, emitNode);
}

function emitForVecExprInline(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const each = node.props.each;
  if (!each || (each.kind !== "state" && each.kind !== "expr" && each.kind !== "loop_item")) {
    throw new StaticEvalError(
      `<For> requires each={state.items}, a loop item list, or a computed expression.`,
    );
  }
  const bodyChild = node.children[0];
  if (!bodyChild || bodyChild.kind !== "node") {
    throw new StaticEvalError(`<For> requires a body widget node.`);
  }

  let iterExpr: string;
  let ownedThisLoop: boolean;
  let loopItemLocalBorrow: boolean;

  if (each.kind === "expr") {
    if (each.expr.kind === "op_call" && each.expr.op === "filter") {
      const res = emitIrReadOnlyFilter(each.expr, ctx, false);
      if (res.isBorrowed) {
        iterExpr = res.isHoisted ? `${res.code}.iter().copied()` : `${res.code}.into_iter()`;
        ownedThisLoop = false;
        loopItemLocalBorrow = res.isHoisted
          ? Boolean(ctx.hoistPool?.isLocalBorrowFilterIdent(res.code))
          : res.localBorrow;
      } else {
        iterExpr = res.isHoisted ? `${res.code}.iter()` : `${res.code}.into_iter()`;
        ownedThisLoop = !res.isHoisted;
        loopItemLocalBorrow = res.isHoisted;
      }
    } else {
      const exprCode = emitIrExpr(each.expr, ctx);
      const isHoisted = Boolean(ctx.hoistPool?.isHoistedIdent(exprCode));
      iterExpr = isHoisted
        ? `${exprCode}.iter()`
        : each.expr.kind === "method_call" || each.expr.kind === "op_call"
          ? `${exprCode}.into_iter()`
          : `(${exprCode}).into_iter()`;
      ownedThisLoop = !isHoisted;
      loopItemLocalBorrow = isHoisted;
    }
  } else if (each.kind === "loop_item") {
    iterExpr = `${loopItemExpr(each.var_name, each.path)}.iter()`;
    ownedThisLoop = false;
    loopItemLocalBorrow = isLoopItemOwned(each.var_name, ctx) || Boolean(ctx.loopItemLocalBorrow);
  } else {
    iterExpr = `${emitStatePathExpr(each.path, ctx, each.source, each.index_var, each.key_expr)}.iter()`;
    ownedThisLoop = false;
    const stateInfo = resolveUiStateField(
      each.path,
      ctx,
      each.source,
      each.index_var,
      each.key_expr,
    );
    loopItemLocalBorrow = Boolean(stateInfo?.isScoped && !stateInfo.isEmptyListInitial);
  }

  const depth = ctx.loopIndexVars?.length ?? 0;
  const itemVar = assertIdent(
    readString(node.props, "item_var", "For") ?? (depth === 0 ? "item" : `item_${depth}`),
    "loop item",
  );
  const idxVar = assertIdent(
    readString(node.props, "index_var", "For") ?? (depth === 0 ? "index" : `index_${depth}`),
    "loop index",
  );
  const keyVal = node.props.key_expr;
  let keyIrExpr: IrExpr | undefined;
  if (keyVal) {
    if (keyVal.kind === "loop_item" || keyVal.kind === "loop_index") {
      keyIrExpr = keyVal;
    } else if (keyVal.kind === "expr") {
      keyIrExpr = keyVal.expr;
    }
  }
  const keyVar = keyIrExpr ? `__draki_key_${depth}` : undefined;
  const nextOwnedVars = new Map(ctx.loopItemOwnedVars ?? []);
  nextOwnedVars.set(itemVar, ownedThisLoop);
  const elemRustType =
    each.kind === "state"
      ? extractListElementRustType(
          resolveStateExprRustType(each.path, ctx, each.source, each.index_var, each.key_expr),
        )
      : each.kind === "loop_item"
        ? extractListElementRustType(resolveLoopItemRustType(each.var_name, each.path, ctx))
        : resolveListExprElementRustType(each.expr, ctx);
  const nextItemTypes = new Map(ctx.loopItemTypes ?? []);
  if (elemRustType) {
    nextItemTypes.set(itemVar, elemRustType);
  } else {
    nextItemTypes.delete(itemVar);
  }
  const innerCtx: EmitViewContext = {
    ...ctx,
    loopIndexVars: [...(ctx.loopIndexVars ?? []), idxVar],
    loopKeyVars: [...(ctx.loopKeyVars ?? []), keyVar],
    loopItemVars: [...(ctx.loopItemVars ?? []), itemVar],
    loopItemOwned: ownedThisLoop,
    loopItemLocalBorrow,
    loopItemOwnedVars: nextOwnedVars,
    loopItemTypes: nextItemTypes,
    inlineChainDepth: 0,
  };
  const bodyExpr = emitNode(bodyChild.node, innerCtx);
  const keyBindStmt =
    keyVar && keyIrExpr && bodyExpr.includes(keyVar)
      ? `let ${keyVar} = ${emitKeySharedStringExpr(keyIrExpr, innerCtx)}; `
      : "";

  return `{ let __draki_iter = (${iterExpr}).enumerate(); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (${idxVar}, ${itemVar}) in __draki_iter { ${keyBindStmt}__draki_items.push((${bodyExpr}).into_any_element()); } __draki_items }`;
}

function isUnmountOnExitMotion(node: IrNode): boolean {
  if (node.tag !== "Motion") return false;
  const spec = node.props.motion;
  if (!spec || spec.kind !== "motion") {
    return Boolean(node.props.when);
  }
  return Boolean(spec.unmount_on_exit && !spec.orchestrator_only);
}

function showContainsFor(node: IrNode): boolean {
  if (node.tag === "For") return true;
  if (node.tag !== "Show") return false;
  if (
    node.children.length === 1 &&
    node.children[0]?.kind === "node" &&
    showContainsFor(node.children[0].node)
  ) {
    return true;
  }
  const fb = node.props.fallback;
  return fb?.kind === "node" && showContainsFor(fb.node);
}

function showHasOptionalPath(node: IrNode): boolean {
  if (isUnmountOnExitMotion(node)) return true;
  if (node.tag !== "Show") return false;
  if (node.children.length === 0) return true;
  if (
    node.children.length === 1 &&
    node.children[0]?.kind === "node" &&
    showHasOptionalPath(node.children[0].node)
  ) {
    return true;
  }
  const fb = node.props.fallback;
  if (!fb || fb.kind !== "node") return true;
  return showHasOptionalPath(fb.node);
}

interface UnwoundShowChain {
  arms: Array<{ showNode: IrNode; cond: string; children: IrChild[] }>;
  terminalFallback: IrNode | undefined;
}

function unwindShowChain(show: IrNode, ctx: EmitViewContext): UnwoundShowChain {
  const arms: Array<{ showNode: IrNode; cond: string; children: IrChild[] }> = [];
  let cur: IrNode = show;
  let terminalFallback: IrNode | undefined;
  while (true) {
    arms.push({ showNode: cur, cond: emitShowCondition(cur, ctx), children: cur.children });
    const fb = cur.props.fallback;
    if (!fb || fb.kind !== "node") {
      terminalFallback = undefined;
      break;
    }
    if (fb.node.tag === "Show") {
      cur = fb.node;
      continue;
    }
    terminalFallback = fb.node;
    break;
  }
  return { arms, terminalFallback };
}

function computeShowArmThreshold(
  show: IrNode,
  _chain: UnwoundShowChain,
  ctx: EmitViewContext,
): number {
  if (!ctx.outliner || ctx.inAppCx || ctx.tooltipCaptures) {
    return OUTLINE_SUBTREE_THRESHOLD;
  }
  const totalWeight = estimateIrNodeWeight(show, ctx.outliner.weightCache);
  if (totalWeight >= OUTLINE_SHOW_CHAIN_BUDGET) {
    return OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT;
  }
  return OUTLINE_SUBTREE_THRESHOLD;
}
function emitShowVecExpr(
  show: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const chain = unwindShowChain(show, ctx);
  const { arms, terminalFallback } = chain;
  const armThreshold = computeShowArmThreshold(show, chain, ctx);
  const emitArmVec = (children: IrChild[]): string => {
    if (children.length === 0) return "Vec::new()";
    if (children.length === 1 && children[0]?.kind === "node") {
      const only = children[0].node;
      if (only.tag === "For") return emitForVecExpr(only, ctx, emitNode, armThreshold);
      if (only.tag === "Show") {
        if (showContainsFor(only)) return emitShowVecExpr(only, ctx, emitNode);
        if (showHasOptionalPath(only)) {
          return `${emitShowOptionExpr(only, ctx, emitNode)}.into_iter().collect::<Vec<_>>()`;
        }
      }
      if (isUnmountOnExitMotion(only)) {
        return `${maybeOutlineGpuiMotionOption(only, ctx, emitNode, armThreshold)}.into_iter().collect::<Vec<_>>()`;
      }
      return `vec![${maybeOutlineGpuiNode(only, ctx, emitNode, armThreshold)}]`;
    }
    if (
      ctx.outliner &&
      !ctx.inAppCx &&
      !ctx.tooltipCaptures &&
      estimateIrChildrenWeight(children, ctx.outliner.weightCache) >= armThreshold &&
      !irChildrenContainSlot(children, ctx.outliner.slotCache)
    ) {
      return ctx.outliner.outlineExpr(ctx, "Vec<gpui::AnyElement>", children, false, (subCtx) =>
        emitGpuiChildrenVecExprBody(children, "Show", subCtx, emitNode),
      );
    }
    return `vec![${children.map((c) => emitChildElement(c, "Show", ctx, emitNode)).join(", ")}]`;
  };
  let out = arms
    .map((arm, idx) => `${idx === 0 ? "if" : "else if"} ${arm.cond} { ${emitArmVec(arm.children)} }`)
    .join(" ");
  let elseVec = "Vec::new()";
  if (terminalFallback) {
    if (terminalFallback.tag === "For") {
      elseVec = emitForVecExpr(terminalFallback, ctx, emitNode, armThreshold);
    } else if (isUnmountOnExitMotion(terminalFallback)) {
      elseVec = `${maybeOutlineGpuiMotionOption(terminalFallback, ctx, emitNode, armThreshold)}.into_iter().collect::<Vec<_>>()`;
    } else {
      elseVec = `vec![${maybeOutlineGpuiNode(terminalFallback, ctx, emitNode, armThreshold)}]`;
    }
  }
  out += ` else { ${elseVec} }`;
  return out;
}

function maybeOutlineGpuiMotionOption(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  threshold = OUTLINE_SUBTREE_THRESHOLD,
): string {
  if (
    ctx.outliner &&
    !ctx.inAppCx &&
    !ctx.tooltipCaptures &&
    estimateIrNodeWeight(node, ctx.outliner.weightCache) >= threshold &&
    !irNodeContainsSlot(node, ctx.outliner.slotCache)
  ) {
    return ctx.outliner.outlineExpr(ctx, "Option<gpui::AnyElement>", node, false, (subCtx) =>
      emitMotionOptionExpr(node, subCtx, emitNode),
    );
  }
  return emitMotionOptionExpr(node, ctx, emitNode);
}

function emitShowOptionExpr(
  show: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const chain = unwindShowChain(show, ctx);
  const { arms, terminalFallback } = chain;
  const armThreshold = computeShowArmThreshold(show, chain, ctx);
  const emitArmOpt = (children: IrChild[]): string => {
    if (children.length === 0) return "None";
    if (children.length === 1 && children[0]?.kind === "node") {
      const only = children[0].node;
      if (only.tag === "Show" && showHasOptionalPath(only)) {
        if (
          ctx.outliner &&
          !ctx.inAppCx &&
          !ctx.tooltipCaptures &&
          estimateIrNodeWeight(only, ctx.outliner.weightCache) >= armThreshold &&
          !irNodeContainsSlot(only, ctx.outliner.slotCache)
        ) {
          return ctx.outliner.outlineExpr(ctx, "Option<gpui::AnyElement>", only, false, (subCtx) =>
            emitShowOptionExpr(only, subCtx, emitNode),
          );
        }
        return emitShowOptionExpr(only, ctx, emitNode);
      }
      if (isUnmountOnExitMotion(only)) {
        return maybeOutlineGpuiMotionOption(only, ctx, emitNode, armThreshold);
      }
    }
    return `Some(${maybeOutlineGpuiSingleOrCol(children, "Show", ctx, emitNode, armThreshold)})`;
  };
  let out = arms
    .map((arm, idx) => `${idx === 0 ? "if" : "else if"} ${arm.cond} { ${emitArmOpt(arm.children)} }`)
    .join(" ");
  const elseOpt = !terminalFallback
    ? "None"
    : isUnmountOnExitMotion(terminalFallback)
      ? maybeOutlineGpuiMotionOption(terminalFallback, ctx, emitNode, armThreshold)
      : `Some(${maybeOutlineGpuiNode(terminalFallback, ctx, emitNode, armThreshold)})`;
  out += ` else { ${elseOpt} }`;
  return out;
}

function emitShowFullExpr(
  show: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const chain = unwindShowChain(show, ctx);
  const { arms, terminalFallback } = chain;
  const armThreshold = computeShowArmThreshold(show, chain, ctx);

  if (ctx.outliner && !ctx.inAppCx && !ctx.tooltipCaptures && arms.length >= 4) {
    const wc = ctx.outliner.weightCache;
    const sc = ctx.outliner.slotCache;
    let inlineAccum = 0;
    const parts: string[] = [];
    for (let idx = 0; idx < arms.length; idx++) {
      const arm = arms[idx]!;
      if (
        idx >= 2 &&
        inlineAccum >= OUTLINE_SHOW_INLINE_ACCUM_BUDGET &&
        arms.length - idx >= 2 &&
        estimateIrNodeWeight(arm.showNode, wc) >= OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT &&
        !irNodeContainsSlot(arm.showNode, sc)
      ) {
        const tail = ctx.outliner.outlineExpr(
          ctx,
          "gpui::AnyElement",
          arm.showNode,
          false,
          (subCtx) => emitShowFullExpr(arm.showNode, subCtx, emitNode),
        );
        return `${parts.join(" ")} else { ${tail} }`;
      }
      const armW = estimateIrChildrenWeight(arm.children, wc);
      const armHasSlot = irChildrenContainSlot(arm.children, sc);
      if (armW < armThreshold || armHasSlot) {
        inlineAccum += armW;
      }
      const body = maybeOutlineGpuiSingleOrCol(arm.children, "Show", ctx, emitNode, armThreshold);
      parts.push(`${idx === 0 ? "if" : "else if"} ${arm.cond} { ${body} }`);
    }
    const elseEl = terminalFallback
      ? maybeOutlineGpuiNode(terminalFallback, ctx, emitNode, armThreshold)
      : "gpui::div().into_any_element()";
    return `${parts.join(" ")} else { ${elseEl} }`;
  }

  let out = arms
    .map(
      (arm, idx) =>
        `${idx === 0 ? "if" : "else if"} ${arm.cond} { ${maybeOutlineGpuiSingleOrCol(arm.children, "Show", ctx, emitNode, armThreshold)} }`,
    )
    .join(" ");
  const elseEl = terminalFallback
    ? maybeOutlineGpuiNode(terminalFallback, ctx, emitNode, armThreshold)
    : "gpui::div().into_any_element()";
  out += ` else { ${elseEl} }`;
  return out;
}

function emitGpuiChildChainPart(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  allowOutlineSingle: boolean,
): string {
  if (child.kind === "node" && child.node.tag === "For") {
    return `.children(${emitForVecExpr(child.node, ctx, emitNode)})`;
  }
  if (child.kind === "node" && child.node.tag === "Show") {
    const show = child.node;
    if (showContainsFor(show)) {
      return `.children(${emitShowVecExpr(show, ctx, emitNode)})`;
    }
    if (showHasOptionalPath(show)) {
      return `.children(${emitShowOptionExpr(show, ctx, emitNode)})`;
    }
    return `.child(${emitShowFullExpr(show, ctx, emitNode)})`;
  }
  if (child.kind === "node" && isUnmountOnExitMotion(child.node)) {
    return `.children(${maybeOutlineGpuiMotionOption(child.node, ctx, emitNode)})`;
  }
  if (child.kind === "node" && allowOutlineSingle) {
    return `.child(${maybeOutlineGpuiNode(child.node, ctx, emitNode)})`;
  }
  return `.child(${emitChildElement(child, parentTag, nextOutlineChainCtx(ctx), emitNode)})`;
}

function emitGpuiChildPushStmt(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  vecIdent: string,
  allowOutlineSingle: boolean,
): string {
  if (child.kind === "node" && child.node.tag === "For") {
    return `${vecIdent}.extend(${emitForVecExpr(child.node, ctx, emitNode)});`;
  }
  if (child.kind === "node" && child.node.tag === "Show") {
    const show = child.node;
    if (showContainsFor(show)) {
      return `${vecIdent}.extend(${emitShowVecExpr(show, ctx, emitNode)});`;
    }
    if (showHasOptionalPath(show)) {
      return `${vecIdent}.extend(${emitShowOptionExpr(show, ctx, emitNode)});`;
    }
    return `${vecIdent}.push(${emitShowFullExpr(show, ctx, emitNode)});`;
  }
  if (child.kind === "node" && isUnmountOnExitMotion(child.node)) {
    return `${vecIdent}.extend(${maybeOutlineGpuiMotionOption(child.node, ctx, emitNode)});`;
  }
  if (child.kind === "node" && allowOutlineSingle) {
    return `${vecIdent}.push(${maybeOutlineGpuiNode(child.node, ctx, emitNode)});`;
  }
  return `${vecIdent}.push(${emitChildElement(child, parentTag, nextOutlineChainCtx(ctx), emitNode)});`;
}

function isPlainSingleElementChild(child: IrChild): boolean {
  if (child.kind !== "node") return true;
  const tag = child.node.tag;
  if (tag === "For" || isUnmountOnExitMotion(child.node)) return false;
  if (tag === "Show") return !showContainsFor(child.node) && !showHasOptionalPath(child.node);
  return true;
}

function emitGpuiChildrenVecExprBody(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (children.length === 0) return "Vec::new()";
  if (children.every(isPlainSingleElementChild)) {
    const elems = children.map((c) => {
      if (c.kind === "node" && c.node.tag === "Show") {
        return emitShowFullExpr(c.node, ctx, emitNode);
      }
      if (c.kind === "node") {
        return maybeOutlineGpuiNode(c.node, ctx, emitNode);
      }
      return emitChildElement(c, parentTag, nextOutlineChainCtx(ctx), emitNode);
    });
    return `vec![${elems.join(", ")}]`;
  }
  const stmts = children.map((c) =>
    emitGpuiChildPushStmt(c, parentTag, ctx, emitNode, "__draki_ch", true),
  );
  return `{ let mut __draki_ch: Vec<gpui::AnyElement> = Vec::with_capacity(${children.length}); ${stmts.join(" ")} __draki_ch }`;
}

export function appendGpuiChildren(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (!ctx.outliner || ctx.inAppCx || ctx.tooltipCaptures) {
    let out = "";
    for (const child of children) {
      out += emitGpuiChildChainPart(child, parentTag, ctx, emitNode, false);
    }
    return out;
  }

  if (children.length === 0) return "";
  if (children.length === 1) {
    const only = children[0]!;
    if (
      only.kind === "node" &&
      only.node.tag !== "For" &&
      only.node.tag !== "Show" &&
      !isUnmountOnExitMotion(only.node) &&
      (ctx.inlineChainDepth ?? 0) >= OUTLINE_SINGLE_WRAPPER_MAX_DEPTH
    ) {
      return `.child(${maybeOutlineGpuiNode(only.node, ctx, emitNode, OUTLINE_DEEP_WRAPPER_MIN_WEIGHT)})`;
    }
    return emitGpuiChildChainPart(only, parentTag, ctx, emitNode, false);
  }

  const weightCache = ctx.outliner.weightCache;
  const slotCache = ctx.outliner.slotCache;
  let residualWeight = 0;
  for (const child of children) {
    if (child.kind !== "node") {
      residualWeight += 1;
    } else if (irNodeContainsSlot(child.node, slotCache)) {
      residualWeight += 4;
    } else if (estimateIrNodeWeight(child.node, weightCache) >= OUTLINE_SUBTREE_THRESHOLD) {
      residualWeight += 2;
    } else {
      residualWeight += estimateIrNodeWeight(child.node, weightCache);
    }
  }

  if (
    children.length <= OUTLINE_CHILDREN_MAX_INLINE &&
    residualWeight <= OUTLINE_CHILDREN_CHUNK_WEIGHT
  ) {
    let out = "";
    for (const child of children) {
      out += emitGpuiChildChainPart(child, parentTag, ctx, emitNode, true);
    }
    return out;
  }

  type Segment = { kind: "single"; child: IrChild } | { kind: "chunk"; items: IrChild[] };
  const segments: Segment[] = [];
  let curChunk: IrChild[] = [];
  let curWeight = 0;
  const flushChunk = () => {
    if (curChunk.length > 0) {
      segments.push({ kind: "chunk", items: curChunk });
      curChunk = [];
      curWeight = 0;
    }
  };

  for (const child of children) {
    const isSlot = irChildContainsSlot(child, slotCache);
    const w = estimateIrChildWeight(child, weightCache);
    const isStandaloneHeavy = isSlot || w >= OUTLINE_SUBTREE_THRESHOLD;
    if (isStandaloneHeavy) {
      flushChunk();
      segments.push({ kind: "single", child });
      continue;
    }
    if (
      curChunk.length > 0 &&
      (curWeight + w > OUTLINE_CHILDREN_CHUNK_WEIGHT ||
        curChunk.length >= OUTLINE_CHILDREN_MAX_INLINE)
    ) {
      flushChunk();
    }
    curChunk.push(child);
    curWeight += w;
  }
  flushChunk();

  const allPlainSingle = segments.every(
    (seg) =>
      (seg.kind === "single" && isPlainSingleElementChild(seg.child)) ||
      (seg.kind === "chunk" && seg.items.length === 1 && isPlainSingleElementChild(seg.items[0]!)),
  );
  if (allPlainSingle) {
    const elems = segments.map((seg) => {
      const child = seg.kind === "single" ? seg.child : seg.items[0]!;
      if (child.kind === "node" && child.node.tag === "Show") {
        return emitShowFullExpr(child.node, ctx, emitNode);
      }
      if (child.kind === "node") {
        return maybeOutlineGpuiNode(child.node, ctx, emitNode);
      }
      return emitChildElement(child, parentTag, nextOutlineChainCtx(ctx), emitNode);
    });
    return `.children(vec![${elems.join(", ")}])`;
  }
  if (segments.length <= 6) {
    let out = "";
    for (const seg of segments) {
      if (seg.kind === "single") {
        out += emitGpuiChildChainPart(seg.child, parentTag, ctx, emitNode, true);
      } else if (seg.items.length === 1) {
        out += emitGpuiChildChainPart(seg.items[0]!, parentTag, ctx, emitNode, true);
      } else {
        const chunkExpr = ctx.outliner.outlineExpr(
          ctx,
          "Vec<gpui::AnyElement>",
          seg.items,
          false,
          (subCtx) => emitGpuiChildrenVecExprBody(seg.items, parentTag, subCtx, emitNode),
        );
        out += `.children(${chunkExpr})`;
      }
    }
    return out;
  }
  const stmts: string[] = [];
  for (const seg of segments) {
    if (seg.kind === "single") {
      stmts.push(emitGpuiChildPushStmt(seg.child, parentTag, ctx, emitNode, "__draki_ch", true));
    } else if (seg.items.length === 1) {
      stmts.push(emitGpuiChildPushStmt(seg.items[0]!, parentTag, ctx, emitNode, "__draki_ch", true));
    } else {
      const chunkExpr = ctx.outliner.outlineExpr(
        ctx,
        "Vec<gpui::AnyElement>",
        seg.items,
        false,
        (subCtx) => emitGpuiChildrenVecExprBody(seg.items, parentTag, subCtx, emitNode),
      );
      stmts.push(`__draki_ch.extend(${chunkExpr});`);
    }
  }
  return `.children({ let mut __draki_ch: Vec<gpui::AnyElement> = Vec::new(); ${stmts.join(" ")} __draki_ch })`;
}

export function emitContainer(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col()`;
  base += appendGpuiChildren(node.children, "Container", withGpuiParentAxis(ctx, "column"), emitNode);
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "container", hoverable: true })}.into_any_element()`;
}

export function emitFlexStack(
  node: IrNode,
  direction: "Column" | "Row",
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const axis: "row" | "column" = direction === "Column" ? "column" : "row";
  const dirMethod = direction === "Column" ? ".flex_col()" : ".flex_row()";
  let base = `${emitDevToolsDivExpr(node, ctx)}.flex()${dirMethod}`;
  base += appendGpuiChildren(node.children, direction, withGpuiParentAxis(ctx, axis), emitNode);
  return `${applyGpuiStyles(base, node, ctx, {
    axisMode: axis,
    hoverable: true,
  })}.into_any_element()`;
}

function wrapStackOverlayItem(innerExpr: string): string {
  return `gpui::div().absolute().inset_0().flex().flex_col().child(${innerExpr}).into_any_element()`;
}

function emitStackOverlayShowSuffix(
  show: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (showContainsFor(show)) {
    return `.children((${emitShowVecExpr(show, ctx, emitNode)}).into_iter().map(|__el| ${wrapStackOverlayItem("__el")}))`;
  }
  if (showHasOptionalPath(show)) {
    return `.children((${emitShowOptionExpr(show, ctx, emitNode)}).map(|__el| ${wrapStackOverlayItem("__el")}))`;
  }
  const chain = unwindShowChain(show, ctx);
  const { arms, terminalFallback } = chain;
  const armThreshold = computeShowArmThreshold(show, chain, ctx);
  let expr = arms
    .map(
      (arm, idx) =>
        `${idx === 0 ? "if" : "else if"} ${arm.cond} { ${wrapStackOverlayItem(maybeOutlineGpuiSingleOrCol(arm.children, "Show", ctx, emitNode, armThreshold))} }`,
    )
    .join(" ");
  if (terminalFallback) {
    const elseEl = wrapStackOverlayItem(maybeOutlineGpuiNode(terminalFallback, ctx, emitNode, armThreshold));
    expr += ` else { ${elseEl} }`;
    return `.child(${expr})`;
  }
  if (arms.length === 1) {
    return `.children(if ${arms[0]!.cond} { Some(${wrapStackOverlayItem(maybeOutlineGpuiSingleOrCol(arms[0]!.children, "Show", ctx, emitNode, armThreshold))}) } else { None })`;
  }
  let optExpr = arms
    .map(
      (arm, idx) =>
        `${idx === 0 ? "if" : "else if"} ${arm.cond} { Some(${wrapStackOverlayItem(maybeOutlineGpuiSingleOrCol(arm.children, "Show", ctx, emitNode, armThreshold))}) }`,
    )
    .join(" ");
  optExpr += " else { None }";
  return `.children(${optExpr})`;
}

function emitStackOverlayShowPushStmt(
  show: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  vecVar: string,
): string {
  if (showContainsFor(show)) {
    return `for __el in ${emitShowVecExpr(show, ctx, emitNode)} { ${vecVar}.push(${wrapStackOverlayItem("__el")}); }`;
  }
  if (showHasOptionalPath(show)) {
    return `if let Some(__el) = ${emitShowOptionExpr(show, ctx, emitNode)} { ${vecVar}.push(${wrapStackOverlayItem("__el")}); }`;
  }
  const chain = unwindShowChain(show, ctx);
  const { arms, terminalFallback } = chain;
  const armThreshold = computeShowArmThreshold(show, chain, ctx);
  let stmt = arms
    .map(
      (arm, idx) =>
        `${idx === 0 ? "if" : "else if"} ${arm.cond} { ${vecVar}.push(${wrapStackOverlayItem(maybeOutlineGpuiSingleOrCol(arm.children, "Show", ctx, emitNode, armThreshold))}); }`,
    )
    .join(" ");
  if (terminalFallback) {
    stmt += ` else { ${vecVar}.push(${wrapStackOverlayItem(maybeOutlineGpuiNode(terminalFallback, ctx, emitNode, armThreshold))}); }`;
  }
  return stmt;
}

export function emitStackOverlay(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const childCtx = withGpuiParentAxis(ctx, "column");
  let base = `${emitDevToolsDivExpr(node, ctx)}.relative().flex().flex_col()`;
  const useVec =
    Boolean(ctx.outliner && !ctx.inAppCx && !ctx.tooltipCaptures) &&
    node.children.length > OUTLINE_CHILDREN_MAX_INLINE;
  if (useVec) {
    const stmts: string[] = [];
    for (let i = 0; i < node.children.length; i++) {
      const child = node.children[i]!;
      if (i === 0) {
        stmts.push(emitGpuiChildPushStmt(child, "Stack", childCtx, emitNode, "__draki_ch", true));
      } else if (child.kind === "node" && child.node.tag === "Show") {
        stmts.push(emitStackOverlayShowPushStmt(child.node, childCtx, emitNode, "__draki_ch"));
      } else if (child.kind === "node" && isUnmountOnExitMotion(child.node)) {
        stmts.push(
          `if let Some(__el) = ${maybeOutlineGpuiMotionOption(child.node, childCtx, emitNode)} { __draki_ch.push(${wrapStackOverlayItem("__el")}); }`,
        );
      } else {
        const inner =
          child.kind === "node"
            ? maybeOutlineGpuiNode(child.node, childCtx, emitNode)
            : emitChildElement(child, "Stack", childCtx, emitNode);
        stmts.push(
          `__draki_ch.push(gpui::div().absolute().inset_0().flex().flex_col().child(${inner}).into_any_element());`,
        );
      }
    }
    base += `.children({ let mut __draki_ch: Vec<gpui::AnyElement> = Vec::new(); ${stmts.join(" ")} __draki_ch })`;
  } else {
    for (let i = 0; i < node.children.length; i++) {
      const child = node.children[i]!;
      if (i === 0) {
        base += appendGpuiChildren([child], "Stack", childCtx, emitNode);
      } else if (child.kind === "node" && child.node.tag === "Show") {
        base += emitStackOverlayShowSuffix(child.node, childCtx, emitNode);
      } else if (child.kind === "node" && isUnmountOnExitMotion(child.node)) {
        base += `.children((${maybeOutlineGpuiMotionOption(child.node, childCtx, emitNode)}).map(|__el| ${wrapStackOverlayItem("__el")}))`;
      } else {
        const inner =
          child.kind === "node"
            ? maybeOutlineGpuiNode(child.node, childCtx, emitNode)
            : emitChildElement(child, "Stack", childCtx, emitNode);
        base += `.child(gpui::div().absolute().inset_0().flex().flex_col().child(${inner}))`;
      }
    }
  }
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none", hoverable: true })}.into_any_element()`;
}

export function emitGrid(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const cols = Math.max(1, Math.trunc(readNumber(node.props, "columns", "Grid") ?? 3));
  let base = `${emitDevToolsDivExpr(node, ctx)}.grid().grid_cols(${cols}u16)`;
  base += appendGpuiChildren(node.children, "Grid", ctx, emitNode);
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none", hoverable: true })}.into_any_element()`;
}

const UNSIGNED_INT_RUST_TYPES = new Set(["u8", "u16", "u32", "u64"]);

function emitScrollIndexSyncStmt(
  scrollToIndex: IrValue,
  keyVarExpr: string,
  ctx: EmitViewContext,
): string {
  const emitCall = (usizeExpr: string): string =>
    `inputs.sync_scroll_to_index(${keyVarExpr}, ${usizeExpr});`;
  const emitCheckedF64 = (rawNumExpr: string): string =>
    `if let Some(__draki_idx) = { let __v = (${rawNumExpr}) as f64; if __v.is_finite() && __v >= 0.0 { Some(__v.round() as usize) } else { None } } { inputs.sync_scroll_to_index(${keyVarExpr}, __draki_idx); }`;

  if (scrollToIndex.kind === "number") {
    if (!Number.isFinite(scrollToIndex.value) || scrollToIndex.value < 0) return "";
    return emitCall(`${Math.trunc(scrollToIndex.value)}usize`);
  }
  if (scrollToIndex.kind === "loop_index") {
    return emitCall(assertIdent(scrollToIndex.var_name, "loop index"));
  }
  if (scrollToIndex.kind === "state") {
    const code = emitStatePathExpr(
      scrollToIndex.path,
      ctx,
      scrollToIndex.source,
      scrollToIndex.index_var,
      scrollToIndex.key_expr,
    );
    const rustTy = resolveStateExprRustType(
      scrollToIndex.path,
      ctx,
      scrollToIndex.source,
      scrollToIndex.index_var,
      scrollToIndex.key_expr,
    )?.trim();
    if (rustTy === "usize") return emitCall(code);
    if (rustTy && UNSIGNED_INT_RUST_TYPES.has(rustTy)) return emitCall(`(${code}) as usize`);
    return emitCheckedF64(code);
  }
  if (scrollToIndex.kind === "loop_item") {
    const raw = loopItemExpr(scrollToIndex.var_name, scrollToIndex.path);
    const code =
      !isLoopItemOwned(scrollToIndex.var_name, ctx) && scrollToIndex.path.length === 0
        ? `*${raw}`
        : raw;
    const rustTy = resolveLoopItemRustType(
      scrollToIndex.var_name,
      scrollToIndex.path,
      ctx,
    )?.trim();
    if (rustTy === "usize") return emitCall(code);
    if (rustTy && UNSIGNED_INT_RUST_TYPES.has(rustTy)) return emitCall(`(${code}) as usize`);
    return emitCheckedF64(code);
  }
  if (scrollToIndex.kind === "expr") {
    if (scrollToIndex.expr.kind === "op_call" && USIZE_RETURN_OPS.has(scrollToIndex.expr.op)) {
      return emitCall(emitIrExpr(scrollToIndex.expr, ctx));
    }
    const code = emitIrExpr(scrollToIndex.expr, ctx);
    const borrowed =
      (scrollToIndex.expr.kind === "op_var" &&
        (!scrollToIndex.expr.path || scrollToIndex.expr.path.length === 0)) ||
      (scrollToIndex.expr.kind === "loop_item" &&
        !isLoopItemOwned(scrollToIndex.expr.var_name, ctx) &&
        scrollToIndex.expr.path.length === 0);
    return emitCheckedF64(borrowed ? `*${code}` : code);
  }
  throw new StaticEvalError(
    `<ScrollArea scrollToIndex={...}> expected numeric value or symbolic numeric expression, got "${scrollToIndex.kind}".`,
    { tag: "ScrollArea", prop: "scrollToIndex" },
  );
}

export function emitScrollArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const explicitId = readString(node.props, "id", "ScrollArea");
  const idExpr = allocElementIdExpr("scroll", explicitId, ctx, node.debug?.uid);
  const keyExpr = allocInputKeyExpr("scroll", explicitId, ctx);
  const rawIdExpr = explicitId ? `Some(${escapeRustString(explicitId)})` : "None";

  const disabledVal = node.props.disabled;
  const isStaticDisabled = disabledVal?.kind === "boolean" && disabledVal.value === true;
  const isStaticEnabled =
    !disabledVal || (disabledVal.kind === "boolean" && disabledVal.value === false);
  const disabledExpr =
    !isStaticDisabled && !isStaticEnabled
      ? emitBoolExpr(disabledVal, ctx, "disabled")
      : undefined;

  const hasScrollToIndex = Boolean(node.props.scroll_to_index);
  const bindKeyVar = hasScrollToIndex && !keyExpr.startsWith('"');
  const keyBindStmt = bindKeyVar ? ` let __draki_scroll_key: &str = ${keyExpr};` : "";
  const effectiveKeyExpr = bindKeyVar ? "__draki_scroll_key" : keyExpr;

  const disabledBindStmt = disabledExpr
    ? ` let __draki_scroll_disabled: bool = ${disabledExpr};`
    : "";

  let syncIdxStmt = "";
  if (node.props.scroll_to_index && !isStaticDisabled) {
    const rawSync = emitScrollIndexSyncStmt(node.props.scroll_to_index, effectiveKeyExpr, ctx);
    if (rawSync) {
      syncIdxStmt = disabledExpr
        ? ` if !__draki_scroll_disabled { ${rawSync} }`
        : ` ${rawSync}`;
    }
  }

  let base = `gpui::div().id(${idExpr}).track_scroll(&__draki_scroll_handle)`;
  if (isStaticDisabled) {
    base += ".overflow_hidden()";
  } else if (disabledExpr) {
    base +=
      ".when(!__draki_scroll_disabled, |d| d.overflow_y_scroll()).when(__draki_scroll_disabled, |d| d.overflow_hidden())";
  } else {
    base += ".overflow_y_scroll()";
  }
  base += ".flex().flex_col()";
  base += appendGpuiChildren(node.children, "ScrollArea", withGpuiParentAxis(ctx, "column"), emitNode);
  let styled = applyGpuiStyles(base, node, ctx, { axisMode: "column", hoverable: true });

  const onScroll = node.props.on_scroll;
  if (isStaticDisabled) {
    styled += ".on_scroll(|_ev, _window, cx| cx.stop_propagation())";
  } else if (onScroll) {
    let preLet = "";
    let cloneForDefer = "";
    let dispatchStmt: string;
    if (isUnitActionValue(onScroll)) {
      const msgExpr = emitAppMessageExpr(onScroll, "ScrollArea", "onScroll", ctx);
      preLet = `let __draki_msg = ${msgExpr}; `;
      cloneForDefer = "let __draki_msg_d = __draki_msg.clone(); ";
      dispatchStmt =
        "__draki_app_d.update(cx, |this, cx| this.dispatch(__draki_msg_d, window, cx));";
    } else {
      let payloadExpr = "__draki_scroll_y";
      if (onScroll.kind === "local_setter") {
        const decl = ctx.autoMessages?.decls.find((d) => d.id === onScroll.field);
        if (decl?.kind === "int") {
          payloadExpr = "__draki_scroll_y.round() as i32";
        } else if (decl?.kind === "string") {
          payloadExpr = "__draki_scroll_y.to_string()";
        }
      }
      const bound = emitPayloadAppMessageBinding(
        onScroll,
        "ScrollArea",
        "onScroll",
        ctx,
        payloadExpr,
      );
      preLet = bound.preLet;
      if (preLet) {
        cloneForDefer = "let __draki_scope_key = __draki_scope_key.clone(); ";
      }
      dispatchStmt = `let __draki_msg = ${bound.msgExpr}; __draki_app_d.update(cx, |this, cx| this.dispatch(__draki_msg, window, cx));`;
    }
    const scrollClosure = `{ let __draki_app = cx.entity(); let __draki_scroll_h = __draki_scroll_handle.clone(); let __draki_scroll_last = std::rc::Rc::new(std::cell::Cell::new((-f32::from(__draki_scroll_h.offset().y)).max(0.0_f32))); ${preLet}move |_ev, window, cx| { let __draki_app_d = __draki_app.clone(); let __draki_scroll_h_d = __draki_scroll_h.clone(); let __draki_scroll_last_d = std::rc::Rc::clone(&__draki_scroll_last); ${cloneForDefer}window.defer(cx, move |window, cx| { let __draki_raw_y = (-f32::from(__draki_scroll_h_d.offset().y)).max(0.0_f32); let __draki_max_y = f32::from(__draki_scroll_h_d.max_offset().y); let __draki_scroll_y = if __draki_max_y > 0.0_f32 { __draki_raw_y.min(__draki_max_y) } else if f32::from(__draki_scroll_h_d.bounds().size.height) > 0.0_f32 { 0.0_f32 } else { __draki_raw_y }; if (__draki_scroll_y - __draki_scroll_last_d.get()).abs() >= 0.5_f32 { __draki_scroll_last_d.set(__draki_scroll_y); ${dispatchStmt} } }); } }`;
    if (disabledExpr) {
      styled += `.when(__draki_scroll_disabled, |d| d.on_scroll(|_ev, _window, cx| cx.stop_propagation())).when(!__draki_scroll_disabled, |d| d.on_scroll(${scrollClosure}))`;
    } else {
      styled += `.on_scroll(${scrollClosure})`;
    }
  } else if (disabledExpr) {
    styled +=
      ".when(__draki_scroll_disabled, |d| d.on_scroll(|_ev, _window, cx| cx.stop_propagation()))";
  }

  return `{${keyBindStmt} let __draki_scroll_handle = inputs.ensure_scroll_handle(${effectiveKeyExpr}, ${rawIdExpr});${disabledBindStmt}${syncIdxStmt} ${styled}.into_any_element() }`;
}

export function emitSpacer(node: IrNode): string {
  const width = readLength(node.props, "width", "Spacer");
  const height = readLength(node.props, "height", "Spacer");
  const flex = readNumber(node.props, "flex", "Spacer");
  const flexShrink = readNumber(node.props, "flex_shrink", "Spacer");
  if (!width && !height && flex === undefined && flexShrink === undefined) {
    return "gpui::div().flex_1().into_any_element()";
  }
  let expr = "gpui::div()";
  if (width) {
    expr +=
      width.mode === "fixed"
        ? `.w(gpui::px(${formatFloat(width.value)}))`
        : width.mode === "fill"
          ? ".flex_1()"
          : "";
  }
  if (height) {
    expr +=
      height.mode === "fixed"
        ? `.h(gpui::px(${formatFloat(height.value)}))`
        : height.mode === "fill"
          ? ".flex_1()"
          : "";
  }
  if (flex !== undefined) {
    if (flex === 1) expr += ".flex_1()";
    else if (flex === 0 && flexShrink === 0) expr += ".flex_none()";
    else if (flex > 0) {
      expr += `.map(|mut __s| { __s.style().flex_grow = Some(${formatFloat(flex)}); __s }).flex_basis(gpui::px(0.0_f32))`;
    }
  }
  if (flexShrink !== undefined && !(flex === 0 && flexShrink === 0)) {
    if (flexShrink === 0) expr += ".flex_shrink_0()";
    else if (flexShrink === 1) expr += ".flex_shrink()";
  }
  return `${expr}.into_any_element()`;
}

export function emitDivider(node: IrNode): string {
  const orientation = readString(node.props, "orientation", "Divider") ?? "horizontal";
  const thickness = readNumber(node.props, "thickness", "Divider");
  if (thickness !== undefined && thickness !== 1) {
    const dim =
      orientation === "vertical"
        ? `.w(gpui::px(${formatFloat(thickness)})).h_full()`
        : `.h(gpui::px(${formatFloat(thickness)})).w_full()`;
    return `gpui::div()${dim}.bg(if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.12_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.12_f32) }).into_any_element()`;
  }
  const ctor =
    orientation === "vertical"
      ? "gpui_component::separator::Separator::vertical()"
      : "gpui_component::separator::Separator::horizontal()";
  return `${ctor}.into_any_element()`;
}

export function emitText(node: IrNode, ctx: EmitViewContext): string {
  const textExpr = emitOwnedTextChildren(node.children, "Text", ctx);
  const base = `${emitDevToolsDivExpr(node, ctx)}.child(${textExpr})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "text", hoverable: true })}.into_any_element()`;
}

function emitButtonContent(
  children: IrChild[],
  tag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const hasWidget = children.some((c) => c.kind === "node");
  if (!hasWidget) {
    return `.child(${emitOwnedTextChildren(children, tag, ctx)})`;
  }
  return appendGpuiChildren(children, tag, ctx, emitNode);
}

export function emitButton(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const idExpr = allocElementIdExpr("btn", undefined, ctx, node.debug?.uid);
  const disabledVal = node.props.disabled;
  const disabledExpr = disabledVal ? emitBoolExpr(disabledVal, ctx, "disabled") : undefined;
  const isStaticDisabled = disabledVal?.kind === "boolean" && disabledVal.value === true;

  const dir = readString(node.props, "direction", "Button");
  const isCol = dir === "column" || dir === "col";
  const axis: "row" | "column" = isCol ? "column" : "row";
  let base = `gpui::div().id(${idExpr}).flex()${isCol ? ".flex_col()" : ".flex_row()"}.items_center().justify_center()`;
  if (!isStaticDisabled) {
    base += disabledExpr
      ? `.when(!(${disabledExpr}), |d| d.cursor_pointer())`
      : ".cursor_pointer()";
  }
  base += emitButtonContent(node.children, "Button", withGpuiParentAxis(ctx, axis), emitNode);

  const styled = applyGpuiStyles(base, node, ctx, {
    interactive: !isStaticDisabled,
    axisMode: axis,
    disabledExpr,
  });

  const onPress = node.props.on_press;
  if (!onPress || isStaticDisabled) {
    return `${styled}.into_any_element()`;
  }

  const msgExpr = emitAppMessageExpr(onPress, "Button", "onClick", ctx);
  const clickClosure = emitGpuiClickClosure(msgExpr);
  if (disabledExpr) {
    return `${styled}.when(!(${disabledExpr}), |d| d.on_click(${clickClosure})).into_any_element()`;
  }
  return `${styled}.on_click(${clickClosure}).into_any_element()`;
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

  const dir = readString(node.props, "direction", "Link");
  const isCol = dir === "column" || dir === "col";
  const axis: "row" | "column" = isCol ? "column" : "row";
  const idExpr = allocElementIdExpr("link", undefined, ctx, node.debug?.uid);
  let base = `gpui::div().id(${idExpr}).flex()${isCol ? ".flex_col()" : ".flex_row()"}.items_center().justify_center().cursor_pointer()`;
  base += emitButtonContent(node.children, "Link", withGpuiParentAxis(ctx, axis), emitNode);
  const styled = applyGpuiStyles(base, node, ctx, { interactive: true, axisMode: axis });
  return `${styled}.on_click(${emitGpuiClickClosure(routerMsgExpr)}).into_any_element()`;
}

export function emitShowStandalone(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  return emitShowFullExpr(node, ctx, emitNode);
}

export function emitOpaque(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const idExpr = allocElementIdExpr("opaque", undefined, ctx, node.debug?.uid);
  const inner = emitSingleOrColElement(node.children, "Opaque", ctx, emitNode);
  return [
    `gpui::div().id(${idExpr}).occlude()`,
    `.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())`,
    `.on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())`,
    `.on_mouse_down(gpui::MouseButton::Middle, |_, _, cx| cx.stop_propagation())`,
    `.on_scroll(|_, _, cx| cx.stop_propagation())`,
    `.child(${inner}).into_any_element()`,
  ].join("");
}

function emitGpuiOptFloat(v: number | undefined): string {
  return v !== undefined ? `Some(${formatFloat(v)})` : "None";
}

function internGpuiMotionCurve(samples: number[], ctx: EmitViewContext): string {
  const key = samples.map((n) => formatFloat(n)).join(", ");
  if (!ctx.motionCurves) return `&[${key}]`;
  const existing = ctx.motionCurves.get(key);
  if (existing) return `&${existing}`;
  const name = `MOTION_CURVE_${ctx.motionCurves.size}`;
  ctx.motionCurves.set(key, name);
  return `&${name}`;
}

function emitGpuiMotionPose(pose: ResolvedMotionPose): string {
  const sx = pose.scale_x ?? pose.scale;
  const sy = pose.scale_y ?? pose.scale;
  const rot = pose.rotate ?? 0;
  const op = pose.opacity ?? 1;
  return `draki_gpui_core::motion::DrakiMotionPose { x: ${formatFloat(pose.x)}, y: ${formatFloat(pose.y)}, scale_x: ${formatFloat(sx)}, scale_y: ${formatFloat(sy)}, rotate: ${formatFloat(rot)}, opacity: ${formatFloat(op)}, width: ${emitGpuiOptFloat(pose.width)}, height: ${emitGpuiOptFloat(pose.height)} }`;
}

function internGpuiMotionTrack(poses: ResolvedMotionPose[], ctx: EmitViewContext): string {
  const key = poses.map((p) => emitGpuiMotionPose(p)).join(", ");
  if (!ctx.motionTracks) return `&[${key}]`;
  const existing = ctx.motionTracks.get(key);
  if (existing) return `&${existing}`;
  const name = `MOTION_TRACK_${ctx.motionTracks.size}`;
  ctx.motionTracks.set(key, name);
  return `&${name}`;
}

function buildMotionExprParts(
  node: IrNode,
  spec: Extract<IrValue, { kind: "motion" }>,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): {
  idExpr: string;
  inner: string;
  configExpr: string;
  activeWhenExpr: string;
  fillSuffix: string;
} {
  const inner = emitSingleOrColElement(node.children, "Motion", ctx, emitNode);
  const idExpr = allocElementIdExpr("motion", undefined, ctx, node.debug?.uid);
  const keyframesExpr = spec.keyframes
    ? `Some(${internGpuiMotionTrack(spec.keyframes, ctx)})`
    : "None";
  const exitExpr = spec.exit ? `Some(${emitGpuiMotionPose(spec.exit)})` : "None";
  const whileHoverExpr = spec.while_hover ? `Some(${emitGpuiMotionPose(spec.while_hover)})` : "None";
  const whileTapExpr = spec.while_tap ? `Some(${emitGpuiMotionPose(spec.while_tap)})` : "None";
  const activeWhenExpr = node.props.when ? emitBoolExpr(node.props.when, ctx, "when") : "true";
  const driverExpr =
    spec.spring && !spec.keyframes
      ? `draki_gpui_core::motion::TransitionDriver::Spring(draki_gpui_core::motion::SpringParams::new(${formatFloat(spec.spring.stiffness)}, ${formatFloat(spec.spring.damping)}, ${formatFloat(spec.spring.mass)}))`
      : `draki_gpui_core::motion::TransitionDriver::Tween { duration: ${formatFloat(spec.duration)}, curve: ${internGpuiMotionCurve(spec.curve, ctx)} }`;
  const layoutIdExpr = spec.layout_id ? `Some(${JSON.stringify(spec.layout_id)})` : "None";

  const configExpr = `draki_gpui_core::motion::DrakiMotionConfig { initial: ${emitGpuiMotionPose(spec.initial)}, animate: ${emitGpuiMotionPose(spec.animate)}, exit: ${exitExpr}, while_hover: ${whileHoverExpr}, while_tap: ${whileTapExpr}, driver: ${driverExpr}, delay: ${formatFloat(spec.delay)}, repeat: ${spec.repeat}, reverse: ${spec.repeat_type === "reverse"}, clip: ${Boolean(spec.clip)}, unmount_on_exit: ${Boolean(spec.unmount_on_exit)}, skip_initial_enter: ${Boolean(spec.skip_initial_enter)}, keyframes: ${keyframesExpr}, layout: ${Boolean(spec.layout)}, layout_id: ${layoutIdExpr} }`;

  // Preserve flex fill sizing on axes not explicitly driven by animated pixel width/height.
  const onlyChild =
    node.children.length === 1 && node.children[0]?.kind === "node"
      ? node.children[0].node
      : undefined;
  const animatesW =
    spec.initial.width !== undefined ||
    spec.animate.width !== undefined ||
    spec.exit?.width !== undefined;
  const animatesH =
    spec.initial.height !== undefined ||
    spec.animate.height !== undefined ||
    spec.exit?.height !== undefined;
  const childFillW =
    !animatesW &&
    onlyChild?.props.width?.kind === "length" &&
    onlyChild.props.width.mode === "fill";
  const childFillH =
    !animatesH &&
    onlyChild?.props.height?.kind === "length" &&
    onlyChild.props.height.mode === "fill";

  const parentAxis = getGpuiParentAxis(ctx);
  const childFlex =
    onlyChild?.props.flex?.kind === "number" && onlyChild.props.flex.value > 0
      ? onlyChild.props.flex.value
      : undefined;
  const canFlexMain =
    childFlex !== undefined && (parentAxis === "row" ? !animatesW : !animatesH);

  let fillSuffix = "";
  if (childFillW) fillSuffix += ".fill_width(true)";
  if (childFillH) fillSuffix += ".fill_height(true)";
  if (canFlexMain && childFlex !== undefined) {
    fillSuffix += `.flex_grow(${formatFloat(childFlex)})`;
  }

  return { idExpr, inner, configExpr, activeWhenExpr, fillSuffix };
}

function wrapOptionalMotionDevtools(expr: string, node: IrNode, ctx: EmitViewContext): string {
  if (ctx.devtools && node.debug?.uid !== undefined) {
    return wrapGpuiTrackedNode(expr, node, ctx, { kind: "none" });
  }
  return expr;
}

function emitMotionOptionExpr(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.motion;
  if (!spec || spec.kind !== "motion") {
    const inner = emitSingleOrColElement(node.children, "Motion", ctx, emitNode);
    const wrappedInner = wrapOptionalMotionDevtools(inner, node, ctx);
    const when = node.props.when;
    if (when) {
      const cond = emitBoolExpr(when, ctx, "when");
      return `if ${cond} { Some(${wrappedInner}) } else { None }`;
    }
    return `Some(${wrappedInner})`;
  }

  const { idExpr, inner, configExpr, activeWhenExpr, fillSuffix } = buildMotionExprParts(
    node,
    spec,
    ctx,
    emitNode,
  );
  const motionEl = wrapOptionalMotionDevtools(
    `draki_gpui_core::motion::DrakiMotion::new(__draki_motion_id, ${inner}, ${configExpr}, __draki_motion_when)${fillSuffix}.into_any_element()`,
    node,
    ctx,
  );
  const motionIdExpr = idExpr.startsWith("draki_gpui_core::devtools::debug_")
    ? idExpr
    : `gpui::ElementId::from(${idExpr})`;
  return `{ let __draki_motion_id = ${motionIdExpr}; let __draki_motion_when: bool = ${activeWhenExpr}; if draki_gpui_core::motion::should_mount_unmount_on_exit(&__draki_motion_id, __draki_motion_when, window) { Some(${motionEl}) } else { None } }`;
}

export function emitMotion(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.motion;
  if (!spec || spec.kind !== "motion") {
    const inner = emitSingleOrColElement(node.children, "Motion", ctx, emitNode);
    const when = node.props.when;
    if (when) {
      const cond = emitBoolExpr(when, ctx, "when");
      return `if ${cond} { ${inner} } else { gpui::div().into_any_element() }`;
    }
    return inner;
  }
  if (spec.orchestrator_only) {
    return emitSingleOrColElement(node.children, "Motion", ctx, emitNode);
  }

  const { idExpr, inner, configExpr, activeWhenExpr, fillSuffix } = buildMotionExprParts(
    node,
    spec,
    ctx,
    emitNode,
  );
  return `draki_gpui_core::motion::DrakiMotion::new(${idExpr}, ${inner}, ${configExpr}, ${activeWhenExpr})${fillSuffix}.into_any_element()`;
}

export function emitSlot(node: IrNode, ctx: EmitViewContext): string {
  if (ctx.mode.kind !== "routed_layout") {
    throw new StaticEvalError(`{children} slot is only supported inside layout.tsx.`);
  }
  const slotName = readString(node.props, "name", "Slot") ?? "children";
  return assertIdent(slotName, "slot name");
}
