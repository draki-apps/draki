import {
  StaticEvalError,
  type IrChild,
  type IrExpr,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import {
  hasColorTransition,
  isPulseAnimated,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import {
  emitBranchedStyle,
  emitDataStyleConds,
  emitTextDataStyleMutations,
  resolveDataTypography,
  splitSingleRuleDataStmts,
} from "./data_style.ts";
import {
  emitDynamicFixedLength,
  emitDynamicPixels,
  emitGuardedStmts,
  emitTextDynamicStyleInfo,
  emitTextOpacityCascade,
  wrapWithPreludeLets,
} from "./dynamic_style.ts";
import {
  emitIrExpr,
  emitReadOnlyFilterExpr,
  emitStateReadExpr,
  exprUsesLoopIndex,
  exprUsesLoopItem,
  isFilterOpCall,
  resolveListExprElementRustType,
} from "./expr.ts";
import {
  emitBoolExpr,
  emitPayloadClosureWithDisabled,
  emitPayloadMessageClosure,
  emitShowCondition,
  emitTextChildren,
} from "./messages.ts";
import {
  assertIdent, colorsEqual, emitColor, emitFontStruct, emitHorizontalAlign, emitLength,
  emitPadding, emitTextAlign, emitTextWrapping, emitVerticalAlign,
  escapeRustString, formatFloat, formatIntOrFloat, getLoopVarInfo, isCssFractionPortion,
  loopItemExpr, readBool, readColor, readLength, readNumber, readPadding, readString,
  resolveCrossAxisLengths, wrapIcedCrossAxisFraction,
} from "./primitives.ts";
import {
  emitInput, emitProgress, emitRadio, emitSelect, emitSlider, emitToggleControl,
} from "./widgets_form.ts";
import { emitDecoratedTextAsRich } from "./rich_text.ts";
import { emitMotion } from "./widgets_media.ts";
import { emitScrollAreaStyle } from "./widgets_style.ts";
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

export { emitInput, emitProgress, emitRadio, emitSelect, emitSlider, emitToggleControl };

export function maybeOutlineIcedNode(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  threshold = OUTLINE_SUBTREE_THRESHOLD,
): string {
  if (!ctx.outliner) return emitNode(node, ctx);
  const weight = estimateIrNodeWeight(node, ctx.outliner.weightCache);
  if (weight < threshold) {
    return emitNode(node, nextOutlineChainCtx(ctx));
  }
  if (irNodeContainsSlot(node, ctx.outliner.slotCache)) {
    return emitNode(node, nextOutlineChainCtx(ctx));
  }
  return ctx.outliner.outlineExpr(ctx, "element", node, false, (subCtx) =>
    `iced::Element::from(${emitNode(node, subCtx)})`,
  );
}

function maybeOutlineIcedSingleOrColumn(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  threshold = OUTLINE_SUBTREE_THRESHOLD,
): string {
  if (children.length === 0) return "iced::widget::Space::new().into()";
  if (!ctx.outliner) {
    return `iced::Element::from(${emitSingleOrColumnChildrenInline(children, parentTag, ctx, emitNode)})`;
  }
  const weight = estimateIrChildrenWeight(children, ctx.outliner.weightCache);
  const hasSlot = irChildrenContainSlot(children, ctx.outliner.slotCache);
  if (weight >= threshold && !hasSlot) {
    if (children.length === 1 && children[0]!.kind === "node") {
      const onlyNode = children[0]!.node;
      return ctx.outliner.outlineExpr(ctx, "element", onlyNode, false, (subCtx) =>
        `iced::Element::from(${emitNode(onlyNode, subCtx)})`,
      );
    }
    return ctx.outliner.outlineExpr(ctx, "element", children, false, (subCtx) =>
      `iced::Element::from(${emitSingleOrColumnChildrenInline(children, parentTag, subCtx, emitNode)})`,
    );
  }
  if (
    children.length === 1 &&
    (ctx.inlineChainDepth ?? 0) >= OUTLINE_SINGLE_WRAPPER_MAX_DEPTH &&
    weight >= OUTLINE_DEEP_WRAPPER_MIN_WEIGHT &&
    !hasSlot
  ) {
    const only = children[0]!;
    if (only.kind === "node") {
      return ctx.outliner.outlineExpr(ctx, "element", only.node, false, (subCtx) =>
        `iced::Element::from(${emitNode(only.node, subCtx)})`,
      );
    }
  }
  return `iced::Element::from(${emitSingleOrColumnChildrenInline(children, parentTag, nextOutlineChainCtx(ctx), emitNode)})`;
}

const icedUnmountKeyIds = new WeakMap<IrNode, number>();
let nextIcedUnmountKeyId = 0;

function isUnmountOnExitMotion(node: IrNode): boolean {
  return (
    node.tag === "Motion" &&
    node.props.motion?.kind === "motion" &&
    Boolean(node.props.motion.unmount_on_exit) &&
    !node.props.motion.orchestrator_only
  );
}

function allocIcedUnmountMotionKey(node: IrNode, ctx: EmitViewContext): string {
  if (node.debug?.id) return node.debug.id;
  let seq = icedUnmountKeyIds.get(node);
  if (seq === undefined) {
    seq = nextIcedUnmountKeyId++;
    icedUnmountKeyIds.set(node, seq);
  }
  const scope = ctx.uiModPath ?? ctx.mode.kind;
  return `${scope}_motion_${seq}`;
}

function tryEmitUnmountOnExitMotionOpt(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string | undefined {
  if (parentTag === "Stack" || child.kind !== "node") return undefined;
  if (isUnmountOnExitMotion(child.node)) {
    const mNode = child.node;
    const keyExpr = escapeRustString(allocIcedUnmountMotionKey(mNode, ctx));
    const activeWhenExpr = mNode.props.when ? emitBoolExpr(mNode.props.when, ctx, "when") : "true";
    const motionExpr = emitMotion(mNode, ctx, emitNode, "__draki_mk");
    return `{ let __draki_mk = ${keyExpr}; if draki_iced_core::motion::should_mount_unmount_on_exit(__draki_mk, ${activeWhenExpr}) { Some(iced::Element::from(${motionExpr})) } else { None } }`;
  }
  if (
    child.node.tag === "Show" &&
    !child.node.props.fallback &&
    child.node.children.length === 1 &&
    child.node.children[0]?.kind === "node" &&
    isUnmountOnExitMotion(child.node.children[0].node)
  ) {
    const cond = emitShowCondition(child.node, ctx);
    const mNode = child.node.children[0].node;
    const keyExpr = escapeRustString(allocIcedUnmountMotionKey(mNode, ctx));
    const activeWhenExpr = mNode.props.when ? emitBoolExpr(mNode.props.when, ctx, "when") : "true";
    const motionExpr = emitMotion(mNode, ctx, emitNode, "__draki_mk");
    return `{ let __draki_mk = ${keyExpr}; if (${cond}) && draki_iced_core::motion::should_mount_unmount_on_exit(__draki_mk, ${activeWhenExpr}) { Some(iced::Element::from(${motionExpr})) } else { None } }`;
  }
  return undefined;
}

export function emitChildAsWidget(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (child.kind === "node") return emitNode(child.node, ctx);
  if (child.kind === "text") return `iced::widget::text(${escapeRustString(child.value)})`;
  throw new StaticEvalError(`State binding inside <${parentTag}> must be wrapped in <Text>.`);
}

function emitSingleOrColumnChildrenInline(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (children.length === 0) return "iced::widget::Space::new()";
  if (children.length === 1) {
    const only = children[0]!;
    if (parentTag !== "Show" && parentTag !== "Motion") {
      const unmountOpt = tryEmitUnmountOnExitMotionOpt(only, parentTag, ctx, emitNode);
      if (unmountOpt) {
        return `match ${unmountOpt} { Some(__draki_el) => __draki_el, None => iced::Element::from(iced::widget::Space::new()) }`;
      }
    }
    if (
      only.kind === "node" &&
      ctx.outliner &&
      (ctx.inlineChainDepth ?? 0) >= OUTLINE_SINGLE_WRAPPER_MAX_DEPTH
    ) {
      return maybeOutlineIcedNode(only.node, ctx, emitNode, OUTLINE_DEEP_WRAPPER_MIN_WEIGHT);
    }
    return emitChildAsWidget(only, parentTag, nextOutlineChainCtx(ctx), emitNode);
  }
  const colCtx: EmitViewContext = { ...ctx, parentAxis: "column" };
  if (ctx.outliner) {
    return `iced::widget::Column::new()${appendCollectionChildren(children, parentTag, colCtx, emitNode)}`;
  }
  let expr = "iced::widget::Column::new()";
  for (const child of children) {
    expr += `.push(${emitChildAsWidget(child, parentTag, colCtx, emitNode)})`;
  }
  return expr;
}

export function emitSingleOrColumnChildren(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  return emitSingleOrColumnChildrenInline(children, parentTag, ctx, emitNode);
}

function scanLoopUsage(
  node: IrNode,
  itemVar: string,
  indexVar: string,
): { usesIndex: boolean; usesItem: boolean } {
  let usesIndex = false;
  let usesItem = false;

  function scanExpr(expr: import("@draki/core").IrExpr): void {
    if (exprUsesLoopIndex(expr, indexVar)) usesIndex = true;
    if (exprUsesLoopItem(expr, itemVar)) usesItem = true;
  }

  function scanLocalAction(val: Extract<IrValue, { kind: "local_action" }>): void {
    for (const op of val.ops) {
      if ("index_var" in op && op.index_var === indexVar) usesIndex = true;
      if ("source_index_var" in op && op.source_index_var === indexVar) usesIndex = true;
      if ("scope_index_var" in op && op.scope_index_var === indexVar) usesIndex = true;
      if ("key_expr" in op && op.key_expr) scanExpr(op.key_expr);
      if (op.op === "push_from" && op.source_key_expr) scanExpr(op.source_key_expr);
      if (op.op === "set_expr") {
        scanExpr(op.expr);
      } else if (op.op === "remove_at" && op.index_expr) {
        scanExpr(op.index_expr);
      } else if (op.op === "set_struct") {
        scanExpr(op.value);
      } else if (op.op === "set_struct_field") {
        scanExpr(op.value);
      } else if (op.op === "push_struct") {
        for (const v of Object.values(op.fields)) scanExpr(v);
      } else if (op.op === "update_struct_at") {
        scanExpr(op.index);
        for (const v of Object.values(op.fields)) scanExpr(v);
        for (const nf of op.nested_fields ?? []) scanExpr(nf.value);
      } else if (op.op === "toggle_struct_at") {
        scanExpr(op.index);
      } else if (op.op === "clipboard_write") {
        if (op.value.kind === "state") {
          if (op.value.index_var === indexVar) usesIndex = true;
          if (op.value.key_expr) scanExpr(op.value.key_expr);
        }
      } else if (op.op === "clipboard_read") {
        if (op.target_index_var === indexVar) usesIndex = true;
        if (op.target_key_expr) scanExpr(op.target_key_expr);
      } else if (op.op === "plugin_effect") {
        for (const a of op.args) {
          if (a.kind === "state") {
            if (a.index_var === indexVar) usesIndex = true;
            if (a.key_expr) scanExpr(a.key_expr);
          }
        }
        if (op.target_index_var === indexVar) usesIndex = true;
        if (op.target_key_expr) scanExpr(op.target_key_expr);
      }
    }
  }

  function scanContractAction(val: Extract<IrValue, { kind: "contract_action" }>): void {
    if (val.args) {
      for (const arg of val.args) {
        scanExpr(arg);
      }
    }
  }

  function scanValue(val: IrValue): void {
    if (val.kind === "loop_index") {
      if (val.var_name === indexVar) usesIndex = true;
    } else if (val.kind === "loop_item") {
      if (val.var_name === itemVar) usesItem = true;
    } else if (val.kind === "state") {
      if (val.index_var === indexVar) usesIndex = true;
      if (val.key_expr) scanExpr(val.key_expr);
    } else if (val.kind === "local_setter") {
      if (val.index_var === indexVar) usesIndex = true;
      if (val.key_expr) scanExpr(val.key_expr);
    } else if (val.kind === "expr") {
      scanExpr(val.expr);
    } else if (val.kind === "local_action") {
      scanLocalAction(val);
    } else if (val.kind === "contract_action") {
      scanContractAction(val);
    } else if (val.kind === "combined_action") {
      for (const act of val.actions) {
        if (act.kind === "local_action") scanLocalAction(act);
        else if (act.kind === "contract_action") scanContractAction(act);
      }
    } else if (val.kind === "node") {
      visit(val.node);
    } else if (val.kind === "table_spec") {
      for (const col of val.columns) {
        if (col.header_node) visit(col.header_node);
        if (col.cell) visit(col.cell);
        if (col.static_cells) {
          for (const cell of col.static_cells) visit(cell);
        }
      }
    } else if (val.kind === "pane_grid_spec") {
      for (const pane of val.panes) visit(pane.body);
    } else if (val.kind === "chart_spec") {
      const exprs = [
        val.data_expr,
        val.labels_expr,
        ...val.series.flatMap((s) => [s.values_expr, s.x_values_expr, s.size_values_expr]),
      ];
      for (const e of exprs) {
        if (!e) continue;
        scanExpr(e);
      }
    }
  }

  function visit(n: IrNode): void {
    for (const val of Object.values(n.props)) {
      scanValue(val);
    }
    if (n.data_styles) {
      for (const rule of n.data_styles) {
        scanValue(rule.cond);
      }
    }
    if (n.dynamic_styles) {
      for (const val of Object.values(n.dynamic_styles)) {
        scanValue(val);
      }
    }
    if (n.dynamic_states) {
      for (const stateMap of Object.values(n.dynamic_states)) {
        if (!stateMap) continue;
        for (const val of Object.values(stateMap)) scanValue(val);
      }
    }
    if (n.dynamic_dark_styles) {
      for (const val of Object.values(n.dynamic_dark_styles)) {
        scanValue(val);
      }
    }
    for (const child of n.children) {
      if (child.kind === "loop_index") {
        if (child.var_name === indexVar) usesIndex = true;
      } else if (child.kind === "loop_item") {
        if (child.var_name === itemVar) usesItem = true;
      } else if (child.kind === "state") {
        if (child.index_var === indexVar) usesIndex = true;
        if (child.key_expr) scanExpr(child.key_expr);
      } else if (child.kind === "expr") {
        scanExpr(child.expr);
      } else if (child.kind === "node") {
        visit(child.node);
      }
    }
  }

  visit(node);
  return { usesIndex, usesItem };
}

export function emitForIterExpr(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  outlineThreshold = OUTLINE_SUBTREE_THRESHOLD,
): string {
  if (ctx.outliner) {
    const weight = estimateIrNodeWeight(node, ctx.outliner.weightCache);
    if (weight >= outlineThreshold && !irNodeContainsSlot(node, ctx.outliner.slotCache)) {
      return ctx.outliner.outlineExpr(ctx, "vec", node, false, (subCtx) =>
        `${emitForIterExprInline(node, subCtx, emitNode)}.collect::<Vec<_>>()`,
      );
    }
  }
  return emitForIterExprInline(node, ctx, emitNode);
}

function emitForVecExpr(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  outlineThreshold = OUTLINE_SUBTREE_THRESHOLD,
): string {
  if (ctx.outliner) {
    const weight = estimateIrNodeWeight(node, ctx.outliner.weightCache);
    if (weight >= outlineThreshold && !irNodeContainsSlot(node, ctx.outliner.slotCache)) {
      return ctx.outliner.outlineExpr(ctx, "vec", node, false, (subCtx) =>
        `${emitForIterExprInline(node, subCtx, emitNode)}.collect::<Vec<_>>()`,
      );
    }
  }
  return `${emitForIterExprInline(node, ctx, emitNode)}.collect::<Vec<_>>()`;
}

function emitForIterExprInline(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const each = node.props.each;
  if (
    !each ||
    (each.kind !== "state" && each.kind !== "expr" && each.kind !== "loop_item")
  ) {
    throw new StaticEvalError(
      `<For> requires each={state.items}, a nested loop list, or a computed expression.`,
    );
  }
  const bodyChild = node.children[0];
  if (!bodyChild || bodyChild.kind !== "node") {
    throw new StaticEvalError(`<For> requires a body widget node.`);
  }
  const itemVar = assertIdent(
    readString(node.props, "item_var", "For") ?? "item",
    "loop variable",
  );
  const indexVar = assertIdent(
    readString(node.props, "index_var", "For") ?? "index",
    "loop index",
  );

  let iterPrefix: string;
  let itemOwned = false;
  let itemLocalBorrow = false;
  let itemRustType: string | undefined;

  if (each.kind === "expr" && isFilterOpCall(each.expr)) {
    itemRustType = resolveListExprElementRustType(each.expr, ctx);
    // Read-only iteration: borrow matching elements (`Vec<&'a T>`) instead of
    // cloning them, unless the source is an unhoisted temporary (E0716 risk).
    const filtered = emitReadOnlyFilterExpr(each.expr, ctx, false);
    const exprCode = filtered.code;
    if (filtered.borrowed && filtered.hoisted && ctx.hoistPool?.isBorrowedFilterIdent(exprCode)) {
      iterPrefix = `${exprCode}.iter().copied()`;
      itemOwned = false;
      itemLocalBorrow = ctx.hoistPool.isLocalBorrowFilterIdent(exprCode);
    } else if (filtered.borrowed && !filtered.hoisted) {
      iterPrefix = `${exprCode}.into_iter()`;
      itemOwned = false;
      itemLocalBorrow = filtered.sourceKind === "local_ref" || filtered.localBorrow;
    } else if (filtered.hoisted) {
      iterPrefix = `${exprCode}.iter()`;
      itemLocalBorrow = true;
    } else {
      iterPrefix = `${exprCode}.into_iter()`;
      itemOwned = true;
    }
  } else if (each.kind === "expr") {
    itemRustType = resolveListExprElementRustType(each.expr, ctx);
    const exprCode = emitIrExpr(each.expr, ctx);
    const isHoisted = Boolean(ctx.hoistPool?.isHoistedIdent(exprCode));
    iterPrefix = isHoisted
      ? `${exprCode}.iter()`
      : each.expr.kind === "method_call" || each.expr.kind === "op_call"
        ? `${exprCode}.into_iter()`
        : `(${exprCode}).into_iter()`;
    itemOwned = !isHoisted;
    itemLocalBorrow = isHoisted;
  } else if (each.kind === "loop_item") {
    itemRustType = resolveListExprElementRustType(
      { kind: "loop_item", var_name: each.var_name, path: each.path },
      ctx,
    );
    iterPrefix = `${loopItemExpr(each.var_name, each.path)}.iter()`;
    const parentInfo = getLoopVarInfo(each.var_name, ctx);
    itemLocalBorrow = parentInfo.owned || parentInfo.localBorrow;
  } else {
    itemRustType = resolveListExprElementRustType(
      {
        kind: "state",
        path: each.path,
        ...(each.source ? { source: each.source } : {}),
        ...(each.index_var ? { index_var: each.index_var } : {}),
        ...(each.key_expr ? { key_expr: each.key_expr } : {}),
      },
      ctx,
    );
    iterPrefix = `${emitStateReadExpr(each.path, ctx, each.source, each.index_var, each.key_expr)}.iter()`;
  }

  const keyVal = node.props.key_expr;
  let keyIrExpr: IrExpr | undefined;
  if (keyVal) {
    if (keyVal.kind === "loop_item" || keyVal.kind === "loop_index") {
      keyIrExpr = keyVal;
    } else if (keyVal.kind === "expr") {
      keyIrExpr = keyVal.expr;
    }
  }

  const nextLoopVars = new Map(ctx.loopVars);
  nextLoopVars.set(itemVar, {
    owned: itemOwned,
    localBorrow: itemLocalBorrow,
    ...(itemRustType ? { rustType: itemRustType } : {}),
  });
  const innerCtx: EmitViewContext = {
    ...ctx,
    loopItemOwned: itemOwned,
    loopItemLocalBorrow: itemLocalBorrow,
    loopVars: nextLoopVars,
    loopIndexVars: [...(ctx.loopIndexVars ?? []), indexVar],
    loopKeyExprs: [...(ctx.loopKeyExprs ?? []), keyIrExpr],
    inlineChainDepth: 0,
  };
  const bodyExpr = emitNode(bodyChild.node, innerCtx);
  const scan = scanLoopUsage(bodyChild.node, itemVar, indexVar);
  const keyUsesIndex = Boolean(
    ctx.devtools && keyIrExpr && exprUsesLoopIndex(keyIrExpr, indexVar),
  );
  const keyUsesItem = Boolean(
    ctx.devtools && keyIrExpr && exprUsesLoopItem(keyIrExpr, itemVar),
  );
  const usesIndex =
    scan.usesIndex ||
    keyUsesIndex ||
    Boolean(ctx.devtools && !keyIrExpr && bodyExpr.includes(indexVar));
  const usesItem = scan.usesItem || keyUsesItem;
  const itemPat = usesItem ? itemVar : `_${itemVar}`;
  if (usesIndex) {
    return `${iterPrefix}.enumerate().map(|(${indexVar}, ${itemPat})| iced::Element::from(${bodyExpr}))`;
  }
  return `${iterPrefix}.map(|${itemPat}| iced::Element::from(${bodyExpr}))`;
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

interface UnwoundIcedShowChain {
  arms: Array<{ showNode: IrNode; cond: string; children: IrChild[] }>;
  terminalFallback: IrNode | undefined;
}

function unwindIcedShowChain(show: IrNode, ctx: EmitViewContext): UnwoundIcedShowChain {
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

function computeIcedShowArmThreshold(
  show: IrNode,
  _chain: UnwoundIcedShowChain,
  ctx: EmitViewContext,
): number {
  if (!ctx.outliner) return OUTLINE_SUBTREE_THRESHOLD;
  const totalWeight = estimateIrNodeWeight(show, ctx.outliner.weightCache);
  if (totalWeight >= OUTLINE_SHOW_CHAIN_BUDGET) {
    return OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT;
  }
  return OUTLINE_SUBTREE_THRESHOLD;
}

function isPlainIcedSingleChild(child: IrChild): boolean {
  if (child.kind !== "node") return true;
  if (child.node.tag === "For") return false;
  if (isUnmountOnExitMotion(child.node)) return false;
  if (child.node.tag === "Show") {
    return !showContainsFor(child.node) && !showHasOptionalPath(child.node);
  }
  return true;
}

function emitIcedShowVecExpr(
  show: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const chain = unwindIcedShowChain(show, ctx);
  const { arms, terminalFallback } = chain;
  const armThreshold = computeIcedShowArmThreshold(show, chain, ctx);
  const emitArmVec = (children: IrChild[]): string => {
    if (children.length === 0) return "Vec::new()";
    if (children.length === 1 && children[0]?.kind === "node") {
      const only = children[0].node;
      if (only.tag === "For") return emitForVecExpr(only, ctx, emitNode, armThreshold);
      if (only.tag === "Show") {
        if (showContainsFor(only)) return emitIcedShowVecExpr(only, ctx, emitNode);
        if (showHasOptionalPath(only)) {
          return `${emitIcedShowOptionExpr(only, ctx, emitNode)}.into_iter().collect::<Vec<_>>()`;
        }
      }
      return `vec![iced::Element::from(${maybeOutlineIcedNode(only, ctx, emitNode, armThreshold)})]`;
    }
    if (
      ctx.outliner &&
      estimateIrChildrenWeight(children, ctx.outliner.weightCache) >= armThreshold &&
      !irChildrenContainSlot(children, ctx.outliner.slotCache)
    ) {
      return ctx.outliner.outlineExpr(ctx, "vec", children, false, (subCtx) =>
        emitIcedChildrenVecExprBody(children, "Show", subCtx, emitNode),
      );
    }
    return `vec![${children.map((c) => `iced::Element::from(${emitChildAsWidget(c, "Show", ctx, emitNode)})`).join(", ")}]`;
  };
  let out = arms
    .map((arm, idx) => `${idx === 0 ? "if" : "else if"} ${arm.cond} { ${emitArmVec(arm.children)} }`)
    .join(" ");
  let elseVec = "Vec::new()";
  if (terminalFallback) {
    if (terminalFallback.tag === "For") {
      elseVec = emitForVecExpr(terminalFallback, ctx, emitNode, armThreshold);
    } else {
      elseVec = `vec![iced::Element::from(${maybeOutlineIcedNode(terminalFallback, ctx, emitNode, armThreshold)})]`;
    }
  }
  out += ` else { ${elseVec} }`;
  return out;
}

function emitIcedShowOptionExpr(
  show: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const chain = unwindIcedShowChain(show, ctx);
  const { arms, terminalFallback } = chain;
  const armThreshold = computeIcedShowArmThreshold(show, chain, ctx);
  const emitArmOpt = (children: IrChild[]): string => {
    if (children.length === 0) return "None";
    if (children.length === 1 && children[0]?.kind === "node") {
      const only = children[0].node;
      if (only.tag === "Show" && showHasOptionalPath(only)) {
        if (
          ctx.outliner &&
          estimateIrNodeWeight(only, ctx.outliner.weightCache) >= armThreshold &&
          !irNodeContainsSlot(only, ctx.outliner.slotCache)
        ) {
          return ctx.outliner.outlineExpr(ctx, "option", only, false, (subCtx) =>
            emitIcedShowOptionExpr(only, subCtx, emitNode),
          );
        }
        return emitIcedShowOptionExpr(only, ctx, emitNode);
      }
    }
    return `Some(${maybeOutlineIcedSingleOrColumn(children, "Show", ctx, emitNode, armThreshold)})`;
  };
  let out = arms
    .map((arm, idx) => `${idx === 0 ? "if" : "else if"} ${arm.cond} { ${emitArmOpt(arm.children)} }`)
    .join(" ");
  const elseOpt = !terminalFallback
    ? "None"
    : `Some(iced::Element::from(${maybeOutlineIcedNode(terminalFallback, ctx, emitNode, armThreshold)}))`;
  out += ` else { ${elseOpt} }`;
  return out;
}

function emitIcedShowFullExpr(
  show: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const chain = unwindIcedShowChain(show, ctx);
  const { arms, terminalFallback } = chain;
  const armThreshold = computeIcedShowArmThreshold(show, chain, ctx);

  if (ctx.outliner && arms.length >= 4) {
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
        const tail = ctx.outliner.outlineExpr(ctx, "element", arm.showNode, false, (subCtx) =>
          emitIcedShowFullExpr(arm.showNode, subCtx, emitNode),
        );
        return `${parts.join(" ")} else { ${tail} }`;
      }
      const armW = estimateIrChildrenWeight(arm.children, wc);
      const armHasSlot = irChildrenContainSlot(arm.children, sc);
      if (armW < armThreshold || armHasSlot) {
        inlineAccum += armW;
      }
      const body = maybeOutlineIcedSingleOrColumn(arm.children, "Show", ctx, emitNode, armThreshold);
      parts.push(`${idx === 0 ? "if" : "else if"} ${arm.cond} { ${body} }`);
    }
    const elseEl = terminalFallback
      ? `iced::Element::from(${maybeOutlineIcedNode(terminalFallback, ctx, emitNode, armThreshold)})`
      : "iced::widget::Space::new().into()";
    return `${parts.join(" ")} else { ${elseEl} }`;
  }

  let out = arms
    .map(
      (arm, idx) =>
        `${idx === 0 ? "if" : "else if"} ${arm.cond} { ${maybeOutlineIcedSingleOrColumn(arm.children, "Show", ctx, emitNode, armThreshold)} }`,
    )
    .join(" ");
  const elseEl = terminalFallback
    ? `iced::Element::from(${maybeOutlineIcedNode(terminalFallback, ctx, emitNode, armThreshold)})`
    : "iced::widget::Space::new().into()";
  out += ` else { ${elseEl} }`;
  return out;
}

function emitIcedChildChainPart(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  allowOutlineSingle: boolean,
): string {
  const unmountOpt = tryEmitUnmountOnExitMotionOpt(child, parentTag, ctx, emitNode);
  if (unmountOpt) {
    return `.extend(${unmountOpt})`;
  }
  if (child.kind === "node" && child.node.tag === "Show") {
    const show = child.node;
    if (showContainsFor(show)) {
      return `.extend(${emitIcedShowVecExpr(show, ctx, emitNode)})`;
    }
    if (showHasOptionalPath(show)) {
      return `.extend(${emitIcedShowOptionExpr(show, ctx, emitNode)})`;
    }
    return `.push(${emitIcedShowFullExpr(show, ctx, emitNode)})`;
  }
  if (child.kind === "node" && child.node.tag === "For") {
    return `.extend(${emitForIterExpr(child.node, ctx, emitNode)})`;
  }
  if (child.kind === "node" && allowOutlineSingle) {
    return `.push(${maybeOutlineIcedNode(child.node, ctx, emitNode)})`;
  }
  return `.push(${emitChildAsWidget(child, parentTag, nextOutlineChainCtx(ctx), emitNode)})`;
}

function emitIcedChildPushStmt(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  vecIdent: string,
  allowOutlineSingle: boolean,
): string {
  const unmountOpt = tryEmitUnmountOnExitMotionOpt(child, parentTag, ctx, emitNode);
  if (unmountOpt) {
    return `${vecIdent}.extend(${unmountOpt});`;
  }
  if (child.kind === "node" && child.node.tag === "For") {
    return `${vecIdent}.extend(${emitForIterExpr(child.node, ctx, emitNode)});`;
  }
  if (child.kind === "node" && child.node.tag === "Show") {
    const show = child.node;
    if (showContainsFor(show)) {
      return `${vecIdent}.extend(${emitIcedShowVecExpr(show, ctx, emitNode)});`;
    }
    if (showHasOptionalPath(show)) {
      return `${vecIdent}.extend(${emitIcedShowOptionExpr(show, ctx, emitNode)});`;
    }
    return `${vecIdent}.push(${emitIcedShowFullExpr(show, ctx, emitNode)});`;
  }
  if (child.kind === "node" && allowOutlineSingle) {
    return `${vecIdent}.push(iced::Element::from(${maybeOutlineIcedNode(child.node, ctx, emitNode)}));`;
  }
  return `${vecIdent}.push(iced::Element::from(${emitChildAsWidget(child, parentTag, nextOutlineChainCtx(ctx), emitNode)}));`;
}

function emitIcedChildrenVecExprBody(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (children.length === 0) return "Vec::new()";
  if (children.every(isPlainIcedSingleChild)) {
    const elems = children.map((c) => {
      if (c.kind === "node" && c.node.tag === "Show") {
        return emitIcedShowFullExpr(c.node, ctx, emitNode);
      }
      if (c.kind === "node") {
        return `iced::Element::from(${maybeOutlineIcedNode(c.node, ctx, emitNode)})`;
      }
      return `iced::Element::from(${emitChildAsWidget(c, parentTag, nextOutlineChainCtx(ctx), emitNode)})`;
    });
    return `vec![${elems.join(", ")}]`;
  }
  const stmts = children.map((c) =>
    emitIcedChildPushStmt(c, parentTag, ctx, emitNode, "__draki_ch", true),
  );
  return `{ let mut __draki_ch: Vec<iced::Element<'a, _>> = Vec::with_capacity(${children.length}); ${stmts.join(" ")} __draki_ch }`;
}
export function appendCollectionChildren(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (!ctx.outliner) {
    let out = "";
    for (const child of children) {
      const unmountOpt = tryEmitUnmountOnExitMotionOpt(child, parentTag, ctx, emitNode);
      if (unmountOpt) {
        out += `.extend(${unmountOpt})`;
        continue;
      }
      if (child.kind === "node" && child.node.tag === "Show") {
        const show = child.node;
        const cond = emitShowCondition(show, ctx);
        const thenIsFor =
          show.children.length === 1 &&
          show.children[0]?.kind === "node" &&
          show.children[0].node.tag === "For";
        const fallback = show.props.fallback;
        const elseIsFor = fallback?.kind === "node" && fallback.node.tag === "For";

        if (thenIsFor || elseIsFor) {
          const thenVec = thenIsFor
            ? `${emitForIterExpr((show.children[0] as { kind: "node"; node: IrNode }).node, ctx, emitNode)}.collect::<Vec<_>>()`
            : show.children.length === 0
              ? "Vec::new()"
              : `vec![${show.children.map((c) => `iced::Element::from(${emitChildAsWidget(c, "Show", ctx, emitNode)})`).join(", ")}]`;
          const elseVec = elseIsFor
            ? `${emitForIterExpr(fallback.node, ctx, emitNode)}.collect::<Vec<_>>()`
            : fallback && fallback.kind === "node"
              ? `vec![iced::Element::from(${emitNode(fallback.node, ctx)})]`
              : "Vec::new()";
          out += `.extend(if ${cond} { ${thenVec} } else { ${elseVec} })`;
        } else if (fallback && fallback.kind === "node") {
          const thenExpr = emitSingleOrColumnChildren(show.children, "Show", ctx, emitNode);
          const elseExpr = emitNode(fallback.node, ctx);
          out += `.push(if ${cond} { iced::Element::from(${thenExpr}) } else { iced::Element::from(${elseExpr}) })`;
        } else {
          const thenExpr = emitSingleOrColumnChildren(show.children, "Show", ctx, emitNode);
          out += `.extend(if ${cond} { Some(iced::Element::from(${thenExpr})) } else { None })`;
        }
      } else if (child.kind === "node" && child.node.tag === "For") {
        out += `.extend(${emitForIterExpr(child.node, ctx, emitNode)})`;
      } else {
        out += `.push(${emitChildAsWidget(child, parentTag, ctx, emitNode)})`;
      }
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
      return `.push(${maybeOutlineIcedNode(only.node, ctx, emitNode, OUTLINE_DEEP_WRAPPER_MIN_WEIGHT)})`;
    }
    return emitIcedChildChainPart(only, parentTag, ctx, emitNode, false);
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
      out += emitIcedChildChainPart(child, parentTag, ctx, emitNode, true);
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
      (seg.kind === "single" && isPlainIcedSingleChild(seg.child)) ||
      (seg.kind === "chunk" && seg.items.length === 1 && isPlainIcedSingleChild(seg.items[0]!)),
  );
  if (allPlainSingle) {
    const elems = segments.map((seg) => {
      const child = seg.kind === "single" ? seg.child : seg.items[0]!;
      if (child.kind === "node" && child.node.tag === "Show") {
        return emitIcedShowFullExpr(child.node, ctx, emitNode);
      }
      if (child.kind === "node") {
        return `iced::Element::from(${maybeOutlineIcedNode(child.node, ctx, emitNode)})`;
      }
      return `iced::Element::from(${emitChildAsWidget(child, parentTag, nextOutlineChainCtx(ctx), emitNode)})`;
    });
    return `.extend(vec![${elems.join(", ")}])`;
  }

  if (segments.length <= 6) {
    let out = "";
    for (const seg of segments) {
      if (seg.kind === "single") {
        out += emitIcedChildChainPart(seg.child, parentTag, ctx, emitNode, true);
      } else if (seg.items.length === 1) {
        out += emitIcedChildChainPart(seg.items[0]!, parentTag, ctx, emitNode, true);
      } else {
        const chunkExpr = ctx.outliner.outlineExpr(ctx, "vec", seg.items, false, (subCtx) =>
          emitIcedChildrenVecExprBody(seg.items, parentTag, subCtx, emitNode),
        );
        out += `.extend(${chunkExpr})`;
      }
    }
    return out;
  }

  const stmts: string[] = [];
  for (const seg of segments) {
    if (seg.kind === "single") {
      stmts.push(emitIcedChildPushStmt(seg.child, parentTag, ctx, emitNode, "__draki_ch", true));
    } else if (seg.items.length === 1) {
      stmts.push(emitIcedChildPushStmt(seg.items[0]!, parentTag, ctx, emitNode, "__draki_ch", true));
    } else {
      const chunkExpr = ctx.outliner.outlineExpr(ctx, "vec", seg.items, false, (subCtx) =>
        emitIcedChildrenVecExprBody(seg.items, parentTag, subCtx, emitNode),
      );
      stmts.push(`__draki_ch.extend(${chunkExpr});`);
    }
  }
  return `.extend({ let mut __draki_ch: Vec<iced::Element<'a, _>> = Vec::new(); ${stmts.join(" ")} __draki_ch })`;
}

export function emitShowStandalone(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (ctx.outliner) {
    return emitIcedShowFullExpr(node, ctx, emitNode);
  }
  const cond = emitShowCondition(node, ctx);
  const thenExpr = emitSingleOrColumnChildren(node.children, "Show", ctx, emitNode);
  const fallback = node.props.fallback;
  if (fallback && fallback.kind === "node") {
    const elseExpr = emitNode(fallback.node, ctx);
    return `if ${cond} { iced::Element::from(${thenExpr}) } else { iced::Element::from(${elseExpr}) }`;
  }
  return `if ${cond} { iced::Element::from(${thenExpr}) } else { iced::widget::Space::new().into() }`;
}

function computePartialMainAxisFractionRemainder(
  children: readonly IrChild[],
  axis: "row" | "column",
): number | undefined {
  const axisKey = axis === "column" ? "height" : "width";
  let totalCssPortion = 0;
  for (const child of children) {
    if (child.kind !== "node") continue;
    if (child.node.tag === "For" || child.node.tag === "Show" || child.node.tag === "Slot") {
      return undefined;
    }
    const len = readLength(child.node.props, axisKey, child.node.tag, axis);
    if (!len) continue;
    if (len.mode === "fill") return undefined;
    if (len.mode === "portion") {
      if (!isCssFractionPortion(len)) return undefined;
      totalCssPortion += len.value;
    }
  }
  if (totalCssPortion > 0 && totalCssPortion < 995) {
    return 1000 - totalCssPortion;
  }
  return undefined;
}

export function emitStack(
  node: IrNode,
  kind: "Column" | "Row",
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const axis: "row" | "column" = kind === "Row" ? "row" : "column";
  const childCtx: EmitViewContext = { ...ctx, parentAxis: axis };
  const dyn = node.dynamic_styles;
  const spacing = readNumber(node.props, "spacing", kind);
  let expr = `iced::widget::${kind}::new()${appendCollectionChildren(node.children, kind, childCtx, emitNode)}`;
  const partialRemainder =
    spacing === undefined && !dyn?.spacing
      ? computePartialMainAxisFractionRemainder(node.children, axis)
      : undefined;
  if (partialRemainder !== undefined) {
    const mainMethod = axis === "column" ? "height" : "width";
    expr += `.push(iced::widget::Space::new().${mainMethod}(iced::Length::FillPortion(${partialRemainder})))`;
  }

  if (dyn?.spacing) expr += `.spacing(${emitDynamicPixels(dyn.spacing, ctx)})`;
  else if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;

  const padding = readPadding(node.props, "padding", kind);
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;

  const { width, height, crossWidthRatio, crossHeightRatio } = resolveCrossAxisLengths(
    node.props,
    dyn,
    kind,
    ctx.parentAxis,
  );
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;

  if (kind === "Column") {
    const maxWidth = readNumber(node.props, "max_width", kind);
    if (dyn?.max_width) expr += `.max_width(${emitDynamicPixels(dyn.max_width, ctx)})`;
    else if (maxWidth !== undefined) expr += `.max_width(${formatFloat(maxWidth)})`;
    const alignX = readString(node.props, "align_x", kind);
    if (alignX) expr += `.align_x(${emitHorizontalAlign(alignX, kind)})`;
  } else {
    const alignY = readString(node.props, "align_y", kind);
    if (alignY) expr += `.align_y(${emitVerticalAlign(alignY, kind)})`;
  }

  const clip = readBool(node.props, "clip", kind);
  if (clip !== undefined) expr += `.clip(${clip})`;

  // `.wrap()` consumes `Row` and returns `Wrapping`, so it MUST be chained last on Row.
  if (kind === "Row" && readBool(node.props, "wrap", kind) === true) {
    expr += ".wrap()";
  }

  // Iced 0.14 Column lacks `.max_height()`, and Row lacks `.max_width()` / `.max_height()`.
  // Wrap in `container(...)` when those dynamic constraints are requested.
  const wrapMaxW = kind === "Row" ? dyn?.max_width : undefined;
  const wrapMaxH = dyn?.max_height;
  if (wrapMaxW || wrapMaxH) {
    expr = `iced::widget::container(${expr})`;
    if (wrapMaxW) expr += `.max_width(${emitDynamicPixels(wrapMaxW, ctx)})`;
    if (wrapMaxH) expr += `.max_height(${emitDynamicPixels(wrapMaxH, ctx)})`;
  }

  return wrapIcedCrossAxisFraction(expr, crossWidthRatio, crossHeightRatio);
}

export function emitText(node: IrNode, ctx: EmitViewContext): string {
  if (
    readBool(node.props, "underline", "Text") === true ||
    readBool(node.props, "strikethrough", "Text") === true
  ) {
    return emitDecoratedTextAsRich(node, ctx);
  }
  const arg = emitTextChildren(node.children, "Text", ctx);
  let expr = `iced::widget::text(${arg})`;
  const dyn = node.dynamic_styles;

  const size = readNumber(node.props, "size", "Text");
  const dataTypo = resolveDataTypography(node, ctx, size);
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  else if (dataTypo.sizeExpr) expr += `.size(${dataTypo.sizeExpr})`;
  else if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;

  const lineHeight = readNumber(node.props, "line_height", "Text");
  if (lineHeight !== undefined) expr += `.line_height(${formatFloat(lineHeight)})`;

  const wrapping =
    readString(node.props, "wrapping", "Text") ??
    (readBool(node.props, "truncate", "Text") === true ? "none" : undefined);
  if (wrapping) expr += `.wrapping(${emitTextWrapping(wrapping, "Text")})`;

  const fontExpr = dataTypo.fontExpr ?? emitFontStruct(node.props, "Text", ctx.stylePool);
  if (fontExpr) expr += `.font(${fontExpr})`;

  const color = readColor(node.props, "color", "Text");
  const rawDarkColor = node.dark?.props ? readColor(node.dark.props, "color", "Text") : undefined;
  const darkColor =
    rawDarkColor && (!color || !colorsEqual(rawDarkColor, color)) ? rawDarkColor : undefined;
  const pulse = isPulseAnimated(node);
  const colorTransition = hasColorTransition(node) && Boolean(color && darkColor);
  const dataRules = node.data_styles ?? [];
  const dataConds = dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const dataMut = dataConds
    ? emitTextDataStyleMutations(dataRules, dataConds.vars, "style")
    : null;
  const hasDataStyles = Boolean(dataMut && dataMut.stmts.length > 0);
  const dynText = emitTextDynamicStyleInfo(dyn, ctx, "style", "dyn");
  const dynDarkText = emitTextDynamicStyleInfo(node.dynamic_dark_styles, ctx, "style", "dyn_dark");
  const textOpCascade = emitTextOpacityCascade("style", dynText, dynDarkText);

  const preludeLets: string[] = [...dataTypo.lets];
  if (dataConds && hasDataStyles && dataMut) {
    preludeLets.push(...dataConds.lets.filter((_, idx) => dataMut.usedIndices.has(idx)));
  }

  if (
    !hasDataStyles &&
    !colorTransition &&
    !pulse &&
    !darkColor &&
    !dynDarkText.hasAny &&
    dynText.hasColor &&
    !dynText.hasOpacity &&
    dynText.colorExpr
  ) {
    const colorOptExpr = color
      ? `${dynText.colorExpr}.or(Some(${emitColor(color)}))`
      : dynText.colorExpr;
    expr += `.color_maybe(${colorOptExpr})`;
  } else if (hasDataStyles || dynText.hasAny || dynDarkText.hasAny) {
    preludeLets.push(...dynText.lets, ...dynDarkText.lets);
    const needsIsDark =
      Boolean(dataMut?.needsIsDark) ||
      (Boolean(darkColor) && !colorTransition) ||
      dynDarkText.hasAny;
    const needsTheme =
      needsIsDark || Boolean(dataMut?.needsTheme) || pulse || dynText.hasOpacity || dynDarkText.hasOpacity;
    const themeParam = needsTheme ? "theme: &iced::Theme" : "_theme: &iced::Theme";
    const lines: string[] = [];
    if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");
    let styleInit: string;
    if (colorTransition && color && darkColor) {
      styleInit = `iced::widget::text::Style { color: Some(draki_lerp_color(${emitColor(color)}, ${emitColor(darkColor)}, anim.dark_t)) }`;
    } else if (darkColor) {
      const lightOpt = color ? `Some(${emitColor(color)})` : "None";
      styleInit = `iced::widget::text::Style { color: if is_dark { Some(${emitColor(darkColor)}) } else { ${lightOpt} } }`;
    } else if (color) {
      styleInit = `iced::widget::text::Style { color: Some(${emitColor(color)}) }`;
    } else {
      styleInit = "iced::widget::text::Style::default()";
    }
    const singleRuleTrue =
      dataRules.length === 1 &&
      dataMut &&
      !colorTransition &&
      !pulse &&
      !dynText.hasAny &&
      !dynDarkText.hasAny &&
      !textOpCascade
        ? splitSingleRuleDataStmts(dataMut.stmts, dataConds!.vars[0]!)
        : undefined;
    if (singleRuleTrue) {
      // Branch outside `.style(...)`: both closures capture nothing (ZST, no `Box::new` heap alloc).
      const isDarkLine = needsIsDark ? "let is_dark = theme.extended_palette().is_dark; " : "";
      const styleTrue = `.style(|${themeParam}| { ${isDarkLine}let mut style = ${styleInit}; ${singleRuleTrue.join(" ")} style })`;
      const styleFalse = `.style(|${themeParam}| { ${isDarkLine}${styleInit} })`;
      expr = emitBranchedStyle(expr, dataConds!.vars[0]!, styleTrue, styleFalse);
    } else {
    lines.push(`let mut style = ${styleInit};`);
    if (dataMut) lines.push(...dataMut.stmts);
    lines.push(...dynText.colorStmts);
    if (dynDarkText.colorStmts.length > 0) {
      lines.push(emitGuardedStmts("is_dark", dynDarkText.colorStmts));
    }
    if (textOpCascade) lines.push(textOpCascade);
    if (pulse) {
      lines.push(
        "style.color = Some(style.color.unwrap_or_else(|| theme.palette().text).scale_alpha(anim.pulse()));",
      );
    }
    lines.push("style");
    expr += `.style(move |${themeParam}| { ${lines.join("\n")} })`;
    }
  } else if (colorTransition && color && darkColor) {
    const cExpr = pulse
      ? `draki_lerp_color(${emitColor(color)}, ${emitColor(darkColor)}, anim.dark_t).scale_alpha(anim.pulse())`
      : `draki_lerp_color(${emitColor(color)}, ${emitColor(darkColor)}, anim.dark_t)`;
    expr += `.style(move |_theme: &iced::Theme| iced::widget::text::Style { color: Some(${cExpr}) })`;
  } else if (pulse) {
    if (darkColor) {
      const lightExpr = color ? emitColor(color) : "theme.palette().text";
      expr += `.style(move |theme: &iced::Theme| iced::widget::text::Style { color: Some((if theme.extended_palette().is_dark { ${emitColor(darkColor)} } else { ${lightExpr} }).scale_alpha(anim.pulse())) })`;
    } else if (color) {
      expr += `.style(move |_theme: &iced::Theme| iced::widget::text::Style { color: Some(${emitColor(color)}.scale_alpha(anim.pulse())) })`;
    } else {
      expr += `.style(move |theme: &iced::Theme| iced::widget::text::Style { color: Some(theme.palette().text.scale_alpha(anim.pulse())) })`;
    }
  } else if (darkColor) {
    const lightOpt = color ? `Some(${emitColor(color)})` : "None";
    const darkOpt = `Some(${emitColor(darkColor)})`;
    const body = `iced::widget::text::Style { color: if theme.extended_palette().is_dark { ${darkOpt} } else { ${lightOpt} } }`;
    const inlineClosure = `|theme: &iced::Theme| ${body}`;
    const styleArg = ctx.stylePool
      ? ctx.stylePool.internTextStyle(inlineClosure, body, true)
      : inlineClosure;
    expr += `.style(${styleArg})`;
  } else if (color) {
    expr += `.color(${emitColor(color)})`;
  }

  const { width, height, crossWidthRatio, crossHeightRatio } = resolveCrossAxisLengths(
    node.props,
    dyn,
    "Text",
    ctx.parentAxis,
  );
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;

  const alignX = readString(node.props, "align_x", "Text");
  if (alignX) expr += `.align_x(${emitTextAlign(alignX, "Text")})`;

  const alignY = readString(node.props, "align_y", "Text");
  if (alignY) expr += `.align_y(${emitVerticalAlign(alignY, "Text")})`;

  return wrapIcedCrossAxisFraction(
    wrapWithPreludeLets(expr, preludeLets),
    crossWidthRatio,
    crossHeightRatio,
  );
}

function wrapScrollDisabledGuard(expr: string, disabledExpr: string): string {
  return [
    "{",
    "fn __draki_scroll_guard<'a, M: 'a>(child: impl Into<iced::Element<'a, M>>, disabled: bool) -> iced::Element<'a, M> {",
    "    struct __DrakiScrollGuard<'a, M> { child: iced::Element<'a, M>, disabled: bool }",
    "    impl<M> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for __DrakiScrollGuard<'_, M> {",
    "        fn size(&self) -> iced::Size<iced::Length> { self.child.as_widget().size() }",
    "        fn size_hint(&self) -> iced::Size<iced::Length> { self.child.as_widget().size_hint() }",
    "        fn children(&self) -> Vec<iced::advanced::widget::Tree> { vec![iced::advanced::widget::Tree::new(&self.child)] }",
    "        fn diff(&self, tree: &mut iced::advanced::widget::Tree) { tree.diff_children(std::slice::from_ref(&self.child)); }",
    "        fn layout(&mut self, tree: &mut iced::advanced::widget::Tree, renderer: &iced::Renderer, limits: &iced::advanced::layout::Limits) -> iced::advanced::layout::Node {",
    "            self.child.as_widget_mut().layout(&mut tree.children[0], renderer, limits)",
    "        }",
    "        fn operate(&mut self, tree: &mut iced::advanced::widget::Tree, layout: iced::advanced::Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn iced::advanced::widget::Operation) {",
    "            self.child.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);",
    "        }",
    "        fn update(&mut self, tree: &mut iced::advanced::widget::Tree, event: &iced::Event, layout: iced::advanced::Layout<'_>, cursor: iced::mouse::Cursor, renderer: &iced::Renderer, clipboard: &mut dyn iced::advanced::Clipboard, shell: &mut iced::advanced::Shell<'_, M>, viewport: &iced::Rectangle) {",
    "            if self.disabled && matches!(event, iced::Event::Mouse(iced::mouse::Event::WheelScrolled { .. }) | iced::Event::Touch(_)) {",
    "                if cursor.is_over(layout.bounds()) { shell.capture_event(); }",
    "                return;",
    "            }",
    "            self.child.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);",
    "        }",
    "        fn mouse_interaction(&self, tree: &iced::advanced::widget::Tree, layout: iced::advanced::Layout<'_>, cursor: iced::mouse::Cursor, viewport: &iced::Rectangle, renderer: &iced::Renderer) -> iced::mouse::Interaction {",
    "            if self.disabled { return iced::mouse::Interaction::None; }",
    "            self.child.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)",
    "        }",
    "        fn draw(&self, tree: &iced::advanced::widget::Tree, renderer: &mut iced::Renderer, theme: &iced::Theme, style: &iced::advanced::renderer::Style, layout: iced::advanced::Layout<'_>, cursor: iced::mouse::Cursor, viewport: &iced::Rectangle) {",
    "            self.child.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);",
    "        }",
    "        fn overlay<'b>(&'b mut self, tree: &'b mut iced::advanced::widget::Tree, layout: iced::advanced::Layout<'b>, renderer: &iced::Renderer, viewport: &iced::Rectangle, translation: iced::Vector) -> Option<iced::advanced::overlay::Element<'b, M, iced::Theme, iced::Renderer>> {",
    "            self.child.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)",
    "        }",
    "    }",
    "    iced::Element::new(__DrakiScrollGuard { child: child.into(), disabled })",
    "}",
    `__draki_scroll_guard(${expr}, ${disabledExpr})`,
    "}",
  ].join("\n");
}

export function emitScrollArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const dyn = node.dynamic_styles;
  const childCtx: EmitViewContext = { ...ctx, parentAxis: "column" };
  const spacing = readNumber(node.props, "spacing", "ScrollArea");
  const padding = readPadding(node.props, "padding", "ScrollArea");
  const hasSpacing = Boolean(dyn?.spacing || spacing !== undefined);
  let content: string;
  if (hasSpacing && node.children.length > 0) {
    content = `iced::widget::Column::new()${appendCollectionChildren(node.children, "ScrollArea", childCtx, emitNode)}`;
    if (dyn?.spacing) content += `.spacing(${emitDynamicPixels(dyn.spacing, ctx)})`;
    else if (spacing !== undefined) content += `.spacing(${formatIntOrFloat(spacing)})`;
  } else {
    content = emitSingleOrColumnChildren(node.children, "ScrollArea", childCtx, emitNode);
  }
  if (dyn?.padding) {
    content = `iced::widget::container(${content}).padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  } else if (padding) {
    content = `iced::widget::container(${content}).padding(${emitPadding(padding)})`;
  }

  let expr = `iced::widget::scrollable(${content})`;
  const widgetId = readString(node.props, "id", "ScrollArea");
  if (widgetId) expr += `.id(iced::widget::Id::new(${escapeRustString(widgetId)}))`;

  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");

  const onScroll = node.props.on_scroll;
  if (onScroll && !isStaticDisabled) {
    let argExpr = "vp.absolute_offset().y";
    if (onScroll.kind === "local_setter") {
      const decl = ctx.autoMessages?.decls.find((d) => d.id === onScroll.field);
      if (decl?.kind === "int") {
        argExpr = "vp.absolute_offset().y.round() as i32";
      } else if (decl?.kind === "string") {
        argExpr = "vp.absolute_offset().y.to_string()";
      }
    }
    const handler = isDynamicDisabled
      ? emitPayloadClosureWithDisabled(onScroll, "ScrollArea", "onScroll", ctx, {
          argExpr,
          paramName: "vp",
          disabledVar: "__draki_scroll_disabled",
        })
      : emitPayloadMessageClosure(onScroll, "ScrollArea", "onScroll", ctx, argExpr, "vp");
    expr += `.on_scroll(${handler})`;
  }
  const { width, height, crossWidthRatio, crossHeightRatio } = resolveCrossAxisLengths(
    node.props,
    dyn,
    "ScrollArea",
    ctx.parentAxis,
  );
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;
  const scrollStyle = emitScrollAreaStyle(node, ctx);
  expr += scrollStyle.suffix;

  const lets = [...scrollStyle.lets];
  if (isStaticDisabled) {
    expr = wrapScrollDisabledGuard(expr, "true");
  } else if (isDynamicDisabled && disabled) {
    lets.unshift(`let __draki_scroll_disabled = ${emitBoolExpr(disabled, ctx, "disabled")};`);
    expr = wrapScrollDisabledGuard(expr, "__draki_scroll_disabled");
  }
  return wrapIcedCrossAxisFraction(
    wrapWithPreludeLets(expr, lets),
    crossWidthRatio,
    crossHeightRatio,
  );
}

export function emitSpacer(node: IrNode, ctx?: EmitViewContext): string {
  let expr = "iced::widget::Space::new()";
  const dyn = node.dynamic_styles;
  const width = readLength(node.props, "width", "Spacer", ctx?.parentAxis);
  const height = readLength(node.props, "height", "Spacer", ctx?.parentAxis);
  if (!width && !height && !dyn?.width && !dyn?.height) {
    expr += ".width(iced::Length::Fill)";
  } else {
    if (dyn?.width && ctx) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
    else if (width) expr += `.width(${emitLength(width)})`;
    if (dyn?.height && ctx) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
    else if (height) expr += `.height(${emitLength(height)})`;
  }
  return expr;
}

export function emitDivider(node: IrNode): string {
  const orientation = readString(node.props, "orientation", "Divider") ?? "horizontal";
  const thickness = readNumber(node.props, "thickness", "Divider") ?? 1;
  return `iced::widget::rule::${orientation === "vertical" ? "vertical" : "horizontal"}(${formatIntOrFloat(thickness)})`;
}
