import {
  StaticEvalError,
  matchHrefToRoute,
  type IrChild,
  type IrNode,
  type PrimitiveTag,
  type ResolvedMotionPose,
} from "@draki/core";
import { applyWebStyles } from "../style_emit.ts";
import { emitAppMessageExpr, emitWebValueCallback } from "./actions.ts";
import {
  allocWidgetIdExpr,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import { emitIrExpr, statePathExpr } from "./expr.ts";
import {
  emitAttrValueExpr,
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
  readNumber,
  readString,
} from "./primitives.ts";

export function emitChildNode(
  child: IrChild,
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (child.kind === "node") return emitNode(child.node, ctx);
  if (child.kind === "text") {
    return `draki_web_core::text(${escapeRustString(child.value)})`;
  }
  throw new StaticEvalError(`State binding inside <${parentTag}> must be wrapped in <Text>.`);
}

export function emitSingleOrColNode(
  children: IrChild[],
  parentTag: PrimitiveTag,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  if (children.length === 0) return "draki_web_core::empty()";
  if (children.length === 1) {
    const only = children[0]!;
    if (only.kind === "node" && only.node.tag === "For") {
      return `draki_web_core::column(${emitForVecExpr(only.node, ctx, emitNode)})`;
    }
    return emitChildNode(only, parentTag, ctx, emitNode);
  }
  return `draki_web_core::column(${emitChildrenVecExpr(children, parentTag, ctx, emitNode)})`;
}

export function emitForVecExpr(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const each = node.props.each;
  if (!each || (each.kind !== "state" && each.kind !== "expr" && each.kind !== "loop_item")) {
    throw new StaticEvalError(
      `<For> requires each={state.items}, a nested loop item list, or a computed expression.`,
    );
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
    : each.kind === "loop_item"
      ? `${loopItemExpr(each.var_name, each.path)}.iter()`
      : `${statePathExpr(each.path, ctx, each.source, each.index_var, each.key_expr)}.iter()`;

  const depth = ctx.loopIndexVars?.length ?? 0;
  const itemVar = assertIdent(
    readString(node.props, "item_var", "For") ?? (depth === 0 ? "item" : `item_${depth}`),
    "loop item",
  );
  const idxVar = assertIdent(
    readString(node.props, "index_var", "For") ?? (depth === 0 ? "index" : `index_${depth}`),
    "loop index",
  );
  const thisItemOwned = isOwned && !isHoisted;
  const nextOwnedByVar = new Map(ctx.loopItemOwnedByVar ?? []);
  nextOwnedByVar.set(itemVar, thisItemOwned);
  const innerCtx: EmitViewContext = {
    ...ctx,
    loopIndexVars: [...(ctx.loopIndexVars ?? []), idxVar],
    loopItemOwned: thisItemOwned,
    loopItemLocalBorrow: isOwned && isHoisted,
    loopItemOwnedByVar: nextOwnedByVar,
  };
  const bodyExpr = emitNode(bodyChild.node, innerCtx);
  const keyVal = node.props.key_expr;
  if (keyVal) {
    const keyAttrExpr = emitAttrValueExpr(keyVal, innerCtx);
    return `{ let mut __draki_items: Vec<draki_web_core::WebNode<AppMessage>> = Vec::new(); #[allow(unused_variables)] for (${idxVar}, ${itemVar}) in (${iterExpr}).enumerate() { let __draki_item = ${bodyExpr}; __draki_items.push(__draki_item.data("key", ${keyAttrExpr})); } __draki_items }`;
  }

  return `{ let mut __draki_items: Vec<draki_web_core::WebNode<AppMessage>> = Vec::new(); #[allow(unused_variables)] for (${idxVar}, ${itemVar}) in (${iterExpr}).enumerate() { __draki_items.push(${bodyExpr}); } __draki_items }`;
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
    "let mut __draki_children: Vec<draki_web_core::WebNode<AppMessage>> = Vec::new();",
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
          ? emitForVecExpr(
              (show.children[0] as { kind: "node"; node: IrNode }).node,
              ctx,
              emitNode,
            )
          : emitChildrenVecExpr(show.children, "Show", ctx, emitNode);
        const elseVec = elseIsFor
          ? emitForVecExpr(fallback.node, ctx, emitNode)
          : fallback?.kind === "node"
            ? `vec![${emitNode(fallback.node, ctx)}]`
            : "Vec::new()";
        stmts.push(
          `if ${cond} { __draki_children.extend(${thenVec}); } else { __draki_children.extend(${elseVec}); }`,
        );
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
  const base = `draki_web_core::container(${inner})`;
  return applyWebStyles(base, node, ctx, { axisMode: "container" });
}

export function emitFlexStack(
  node: IrNode,
  direction: "Column" | "Row",
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const fn = direction === "Column" ? "draki_web_core::column" : "draki_web_core::row";
  const vecExpr = emitChildrenVecExpr(node.children, direction, ctx, emitNode);
  return applyWebStyles(`${fn}(${vecExpr})`, node, ctx, {
    axisMode: direction === "Column" ? "column" : "row",
  });
}

export function emitStackOverlay(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const vecExpr = emitChildrenVecExpr(node.children, "Stack", ctx, emitNode);
  return applyWebStyles(`draki_web_core::stack(${vecExpr})`, node, ctx);
}

export function emitGrid(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const cols = Math.max(1, Math.trunc(readNumber(node.props, "columns", "Grid") ?? 3));
  const vecExpr = emitChildrenVecExpr(node.children, "Grid", ctx, emitNode);
  return applyWebStyles(`draki_web_core::grid(${cols}u16, ${vecExpr})`, node, ctx);
}

export function emitScrollArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const inner = emitSingleOrColNode(node.children, "ScrollArea", ctx, emitNode);
  let base = `draki_web_core::scroll_area(${inner})`;
  const onScroll = node.props.on_scroll;
  if (onScroll) {
    let payloadExpr = "__v";
    if (onScroll.kind === "local_setter") {
      const decl = ctx.autoMessages?.decls.find((d) => d.id === onScroll.field);
      if (decl?.kind === "int") {
        payloadExpr = "__v.round() as i32";
      } else if (decl?.kind === "string") {
        payloadExpr = "__v.to_string()";
      }
    }
    const cb = emitWebValueCallback(onScroll, "ScrollArea", "onScroll", ctx, "f32", payloadExpr);
    base += `.on_scroll(${cb})`;
  }
  return applyWebStyles(base, node, ctx);
}

export function emitSpacer(node: IrNode, ctx: EmitViewContext): string {
  return applyWebStyles("draki_web_core::spacer()", node, ctx);
}

export function emitDivider(node: IrNode, ctx: EmitViewContext): string {
  const vertical = readString(node.props, "orientation", "Divider") === "vertical";
  const thickness = readNumber(node.props, "thickness", "Divider");
  let base = "draki_web_core::divider()";
  if (vertical) {
    const w = formatFloat(thickness ?? 1);
    base += `.style(draki_web_core::WebStyle::new().width(draki_web_core::WebLength::Px(${w})).height(draki_web_core::WebLength::Fill))`;
  } else if (thickness !== undefined && thickness !== 1) {
    base += `.style(draki_web_core::WebStyle::new().height(draki_web_core::WebLength::Px(${formatFloat(thickness)})))`;
  }
  return applyWebStyles(base, node, ctx);
}

export function emitText(node: IrNode, ctx: EmitViewContext): string {
  const textExpr = emitOwnedTextChildren(node.children, "Text", ctx);
  return applyWebStyles(`draki_web_core::text(${textExpr})`, node, ctx, { axisMode: "text" });
}

export function emitButton(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const disabledVal = node.props.disabled;
  const disabledExpr = disabledVal ? emitBoolExpr(disabledVal, ctx, "disabled") : undefined;
  const isStaticDisabled = disabledVal?.kind === "boolean" && disabledVal.value === true;

  const hasWidget = node.children.some((c) => c.kind === "node");
  const childExpr = hasWidget
    ? emitSingleOrColNode(node.children, "Button", ctx, emitNode)
    : `draki_web_core::text(${emitOwnedTextChildren(node.children, "Button", ctx)})`;

  let base = `draki_web_core::button(${childExpr})`;
  const onPress = node.props.on_press;

  if (isStaticDisabled) {
    base += ".disabled(true)";
  } else if (disabledExpr) {
    if (onPress) {
      const msgExpr = emitAppMessageExpr(onPress, "Button", "onClick", ctx);
      base = `{ let mut __btn = ${base}.disabled(${disabledExpr}); if !(${disabledExpr}) { __btn = __btn.on_click(${msgExpr}); } __btn }`;
    } else {
      base += `.disabled(${disabledExpr})`;
    }
  } else if (onPress) {
    const msgExpr = emitAppMessageExpr(onPress, "Button", "onClick", ctx);
    base += `.on_click(${msgExpr})`;
  }

  return applyWebStyles(base, node, ctx, {
    interactive: !isStaticDisabled,
    axisMode: "row",
    disabledExpr,
  });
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
  let linkHrefAttr = "#";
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
    linkHrefAttr = href;
    const variant = replace ? "Replace" : "Push";
    routerMsgExpr = `AppMessage::Router(RouterMessage::${variant}(Location::parse(${escapeRustString(href)})))`;
  } else {
    throw new StaticEvalError(`<Link> requires href, back, or forward.`);
  }

  const hasWidget = node.children.some((c) => c.kind === "node");
  const childExpr = hasWidget
    ? emitSingleOrColNode(node.children, "Link", ctx, emitNode)
    : `draki_web_core::text(${emitOwnedTextChildren(node.children, "Link", ctx)})`;

  const base = `draki_web_core::link(${escapeRustString(linkHrefAttr)}, ${childExpr}).on_click(${routerMsgExpr})`;
  return applyWebStyles(base, node, ctx, { interactive: true, axisMode: "row" });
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
    fallback?.kind === "node" ? emitNode(fallback.node, ctx) : "draki_web_core::empty()";
  return `if ${cond} { ${thenExpr} } else { ${elseExpr} }`;
}

export function emitOpaque(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const inner = emitSingleOrColNode(node.children, "Opaque", ctx, emitNode);
  return applyWebStyles(`draki_web_core::opaque(${inner})`, node, ctx);
}

function emitOptFloat(v: number | undefined): string {
  return v !== undefined ? `Some(${formatFloat(v)})` : "None";
}

function internMotionCurve(samples: number[], ctx: EmitViewContext): string {
  const key = samples.map((n) => formatFloat(n)).join(", ");
  if (!ctx.motionCurves) return `&[${key}]`;
  const existing = ctx.motionCurves.get(key);
  if (existing) return `&${existing}`;
  const name = `MOTION_CURVE_${ctx.motionCurves.size}`;
  ctx.motionCurves.set(key, name);
  return `&${name}`;
}

function emitMotionPose(pose: ResolvedMotionPose): string {
  const sx = pose.scale_x ?? pose.scale;
  const sy = pose.scale_y ?? pose.scale;
  const rot = pose.rotate ?? 0;
  const op = pose.opacity ?? 1;
  return `draki_web_core::draki_motion::MotionPose { x: ${formatFloat(pose.x)}, y: ${formatFloat(pose.y)}, scale_x: ${formatFloat(sx)}, scale_y: ${formatFloat(sy)}, rotate: ${formatFloat(rot)}, opacity: ${formatFloat(op)}, width: ${emitOptFloat(pose.width)}, height: ${emitOptFloat(pose.height)} }`;
}

function internMotionTrack(poses: ResolvedMotionPose[], ctx: EmitViewContext): string {
  const key = poses.map((p) => emitMotionPose(p)).join(", ");
  if (!ctx.motionTracks) return `&[${key}]`;
  const existing = ctx.motionTracks.get(key);
  if (existing) return `&${existing}`;
  const name = `MOTION_TRACK_${ctx.motionTracks.size}`;
  ctx.motionTracks.set(key, name);
  return `&${name}`;
}

/** Emits a `draki_web_core::motion(WebMotionSpec, child)` powered by `draki_motion`. */
export function emitMotion(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.motion;
  const inner = emitSingleOrColNode(node.children, "Motion", ctx, emitNode);
  if (!spec || spec.kind !== "motion") {
    if (node.props.when) {
      const cond = emitBoolExpr(node.props.when, ctx, "when");
      return `if ${cond} { ${inner} } else { draki_web_core::empty() }`;
    }
    return inner;
  }
  if (spec.orchestrator_only) return inner;

  const keyExpr = allocWidgetIdExpr("motion", undefined, ctx);
  const keyframesExpr = spec.keyframes ? `Some(${internMotionTrack(spec.keyframes, ctx)})` : "None";
  const exitExpr = spec.exit ? `Some(${emitMotionPose(spec.exit)})` : "None";
  const whileHoverExpr = spec.while_hover ? `Some(${emitMotionPose(spec.while_hover)})` : "None";
  const whileTapExpr = spec.while_tap ? `Some(${emitMotionPose(spec.while_tap)})` : "None";
  const activeWhenExpr = node.props.when ? emitBoolExpr(node.props.when, ctx, "when") : "true";
  const driverExpr =
    spec.spring && !spec.keyframes
      ? `draki_web_core::draki_motion::TransitionDriver::Spring(draki_web_core::draki_motion::SpringParams::new(${formatFloat(spec.spring.stiffness)}, ${formatFloat(spec.spring.damping)}, ${formatFloat(spec.spring.mass)}))`
      : `draki_web_core::draki_motion::TransitionDriver::Tween { duration: ${formatFloat(spec.duration)}, curve: ${internMotionCurve(spec.curve, ctx)} }`;
  const layoutIdExpr = spec.layout_id ? `Some(${escapeRustString(spec.layout_id)})` : "None";

  const configExpr = `draki_web_core::draki_motion::MotionConfig { initial: ${emitMotionPose(spec.initial)}, animate: ${emitMotionPose(spec.animate)}, exit: ${exitExpr}, while_hover: ${whileHoverExpr}, while_tap: ${whileTapExpr}, driver: ${driverExpr}, delay: ${formatFloat(spec.delay)}, repeat: ${spec.repeat}, reverse: ${spec.repeat_type === "reverse"}, clip: ${Boolean(spec.clip)}, unmount_on_exit: ${Boolean(spec.unmount_on_exit)}, skip_initial_enter: ${Boolean(spec.skip_initial_enter)}, keyframes: ${keyframesExpr}, layout: ${Boolean(spec.layout)}, layout_id: ${layoutIdExpr} }`;

  return `draki_web_core::motion(draki_web_core::WebMotionSpec::new(${keyExpr}, ${configExpr}, ${activeWhenExpr}), ${inner})`;
}

export function emitSlot(node: IrNode, ctx: EmitViewContext): string {
  if (ctx.mode.kind !== "routed_layout") {
    throw new StaticEvalError(`{children} slot is only supported inside layout.tsx.`);
  }
  const slotName = readString(node.props, "name", "Slot") ?? "children";
  return assertIdent(slotName, "slot name");
}
