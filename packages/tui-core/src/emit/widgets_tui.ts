import { StaticEvalError, type IrNode } from "@draki/core";
import { applyTuiStyles } from "../style_emit.ts";
import { emitPayloadAppMessageExpr, emitValueCallbackExpr } from "./actions.ts";
import type { EmitViewContext, NodeEmitter } from "./context.ts";
import { emitIrExpr } from "./expr.ts";
import { emitFloatValueExpr, emitOwnedStringExpr, emitOwnedTextChildren } from "./messages.ts";
import {
  escapeRustString,
  formatF64,
  formatFloat,
  readNumber,
  readString,
  statePathExpr,
} from "./primitives.ts";
import { emitSingleOrColNode } from "./widgets_basic.ts";
import { emitStringVecExpr } from "./widgets_controls.ts";

function emitBorderVariant(raw: string | undefined): string {
  switch (raw) {
    case "rounded":
      return "draki_tui_core::TuiBorder::Rounded";
    case "double":
      return "draki_tui_core::TuiBorder::Double";
    case "thick":
      return "draki_tui_core::TuiBorder::Thick";
    case "none":
      return "draki_tui_core::TuiBorder::None";
    default:
      return "draki_tui_core::TuiBorder::Plain";
  }
}

export function emitTuiBox(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const titleExpr = node.props.title
    ? `Some((${emitOwnedStringExpr(node.props.title, ctx)}).to_string())`
    : "None";
  const borderType = readString(node.props, "borderType", "TuiBox");
  const borderExpr = emitBorderVariant(borderType);
  const childExpr =
    node.children.every((c) => c.kind !== "node") && node.children.length > 0
      ? `draki_tui_core::text(${emitOwnedTextChildren(node.children, "TuiBox", ctx)})`
      : emitSingleOrColNode(node.children, "TuiBox", ctx, emitNode);
  const base = `draki_tui_core::tui_box(${titleExpr}, ${borderExpr}, ${childExpr})`;
  const styled = applyTuiStyles(base, node, ctx);
  return borderType !== undefined ? `${styled}.border(${borderExpr})` : styled;
}

export function emitTuiList(node: IrNode, ctx: EmitViewContext): string {
  const listVal = node.props.options ?? node.props.items;
  const itemsExpr = emitStringVecExpr(listVal, ctx);

  let selectedIdxExpr = "None";
  let selectedValChain = "";
  const sel = node.props.selected;
  if (sel) {
    if (sel.kind === "number") {
      selectedIdxExpr = `Some(${Math.max(0, Math.trunc(sel.value))}usize)`;
    } else if (sel.kind === "string") {
      selectedValChain = `.selected_value(${escapeRustString(sel.value)})`;
    } else if (sel.kind === "state") {
      const decl =
        sel.source !== "data" && sel.path.length === 1 && ctx.autoMessages
          ? ctx.autoMessages.decls.find((d) => d.id === sel.path[0])
          : undefined;
      if (decl?.kind === "int") {
        selectedIdxExpr = `Some((${statePathExpr(sel.path, ctx, sel.source)}).max(0) as usize)`;
      } else if (decl?.kind === "float") {
        selectedIdxExpr = `Some((${statePathExpr(sel.path, ctx, sel.source)}).max(0.0_f32) as usize)`;
      } else {
        selectedValChain = `.selected_value(${emitOwnedStringExpr(sel, ctx)})`;
      }
    } else {
      selectedValChain = `.selected_value(${emitOwnedStringExpr(sel, ctx)})`;
    }
  }

  const handler = node.props.on_select ?? node.props.on_change;
  const isNumericIndexSetter =
    handler?.kind === "local_setter" && handler.valueKind === "number";
  const onSelectExpr = isNumericIndexSetter
    ? "None"
    : emitValueCallbackExpr(handler, "TuiList", "onSelect", ctx, "String");

  let base = `draki_tui_core::tui_list(${itemsExpr}, ${selectedIdxExpr}, ${onSelectExpr})${selectedValChain}`;
  if (isNumericIndexSetter && handler) {
    const decl = ctx.autoMessages?.decls.find((d) => d.id === handler.field);
    const castExpr = decl?.kind === "float" ? "__idx as f32" : "__idx as i32";
    const idxMsg = emitPayloadAppMessageExpr(handler, "TuiList", "onSelect", ctx, castExpr);
    base += `.on_select_index(move |__idx: usize| ${idxMsg})`;
  }
  if (node.props.title) {
    base += `.title(${emitOwnedStringExpr(node.props.title, ctx)})`;
  }
  const sym = readString(node.props, "highlightSymbol", "TuiList");
  if (sym !== undefined) {
    base += `.highlight_symbol(${escapeRustString(sym)})`;
  }
  return applyTuiStyles(base, node, ctx);
}

export function emitTuiGauge(node: IrNode, ctx: EmitViewContext): string {
  let ratioExpr: string;
  const ratioLit = readNumber(node.props, "ratio", "TuiGauge");
  if (ratioLit !== undefined) {
    ratioExpr = formatF64(ratioLit);
  } else if (node.props.value) {
    const min = readNumber(node.props, "min", "TuiGauge");
    const max = readNumber(node.props, "max", "TuiGauge");
    if (min !== undefined || max !== undefined) {
      const minNum = min ?? 0;
      const maxNum = max ?? 100;
      ratioExpr = `draki_tui_core::normalized_ratio(${emitFloatValueExpr(node.props.value, ctx)}, ${formatFloat(minNum)}, ${formatFloat(maxNum)})`;
    } else if (node.props.value.kind === "number") {
      const v = node.props.value.value;
      ratioExpr = formatF64(v > 1 ? v / 100 : v);
    } else {
      const valF32 = emitFloatValueExpr(node.props.value, ctx);
      ratioExpr = `{ let __v = f64::from(${valF32}); if __v > 1.0 { (__v / 100.0).clamp(0.0, 1.0) } else { __v.clamp(0.0, 1.0) } }`;
    }
  } else {
    ratioExpr = "0.0_f64";
  }

  const labelExpr = node.props.label
    ? `Some((${emitOwnedStringExpr(node.props.label, ctx)}).to_string())`
    : "None";
  let base = `draki_tui_core::tui_gauge(${ratioExpr}, ${labelExpr})`;
  if (node.props.title) {
    base += `.title(${emitOwnedStringExpr(node.props.title, ctx)})`;
  }
  return applyTuiStyles(base, node, ctx);
}

export function emitTuiStatusBar(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const hasExplicitSections =
    Boolean(node.props.left) ||
    Boolean(node.props.center) ||
    Boolean(node.props.right) ||
    Boolean(node.props.label);

  let leftExpr = `""`;
  let centerExpr = `""`;
  let rightExpr = `""`;

  if (hasExplicitSections) {
    leftExpr = node.props.left
      ? emitOwnedStringExpr(node.props.left, ctx)
      : node.props.label
        ? emitOwnedStringExpr(node.props.label, ctx)
        : `""`;
    centerExpr = node.props.center ? emitOwnedStringExpr(node.props.center, ctx) : `""`;
    rightExpr = node.props.right ? emitOwnedStringExpr(node.props.right, ctx) : `""`;
  } else if (node.children.length > 0 && node.children.every((c) => c.kind !== "node")) {
    leftExpr = emitOwnedTextChildren(node.children, "TuiStatusBar", ctx);
  } else if (node.children.length > 0) {
    const parts = node.children.map((c) =>
      c.kind === "node"
        ? `draki_tui_core::TuiNode::<AppMessage>::plain_text(&(${emitNode(c.node, ctx)}))`
        : emitOwnedTextChildren([c], "TuiStatusBar", ctx),
    );
    if (parts.length === 1) {
      leftExpr = parts[0]!;
    } else if (parts.length === 2) {
      leftExpr = parts[0]!;
      rightExpr = parts[1]!;
    } else {
      leftExpr = parts[0]!;
      centerExpr = parts[1]!;
      rightExpr = parts[2]!;
    }
  }

  const base = `draki_tui_core::tui_status_bar(${leftExpr}, ${centerExpr}, ${rightExpr})`;
  return applyTuiStyles(base, node, ctx);
}

function parseStaticSamples(raw: string): number[] {
  return raw
    .split(/[,\s]+/)
    .map((part) => part.trim())
    .filter((part) => part.length > 0)
    .map((part) => {
      const parsed = Number(part);
      if (!Number.isFinite(parsed)) {
        throw new StaticEvalError(
          `<TuiSparkline> static sample "${part}" is not a valid finite number.`,
          { tag: "TuiSparkline" },
        );
      }
      return Math.max(0, Math.round(parsed));
    });
}

export function emitTuiSparkline(node: IrNode, ctx: EmitViewContext): string {
  const titleExpr = node.props.title
    ? `Some((${emitOwnedStringExpr(node.props.title, ctx)}).to_string())`
    : "None";

  const src = node.props.data ?? node.props.values ?? node.props.options;
  let dataExpr = "Vec::new()";
  if (src) {
    if (src.kind === "string") {
      const nums = parseStaticSamples(src.value);
      dataExpr = `vec![${nums.map((n) => `${n}u64`).join(", ")}]`;
    } else if (src.kind === "string_list") {
      const nums = parseStaticSamples(src.values.join(","));
      dataExpr = `vec![${nums.map((n) => `${n}u64`).join(", ")}]`;
    } else if (src.kind === "state") {
      dataExpr = `${statePathExpr(src.path, ctx, src.source)}.iter().map(|v| (*v as f64).max(0.0).round() as u64).collect::<Vec<u64>>()`;
    } else if (src.kind === "expr") {
      const e = emitIrExpr(src.expr, ctx);
      dataExpr = `(${e}).iter().map(|v| (*v as f64).max(0.0).round() as u64).collect::<Vec<u64>>()`;
    } else {
      throw new StaticEvalError(
        `<TuiSparkline> expects data={state.metrics}, values="1,2,3", or options={["1","2"]}.`,
        { tag: "TuiSparkline" },
      );
    }
  }

  let base = `draki_tui_core::tui_sparkline(${titleExpr}, ${dataExpr})`;
  const maxVal = readNumber(node.props, "max", "TuiSparkline");
  if (maxVal !== undefined) {
    base += `.max_value(${Math.max(1, Math.round(maxVal))}u64)`;
  }
  return applyTuiStyles(base, node, ctx);
}
