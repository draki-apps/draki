import type { EngineEmitHelpers, IrNode, IrValue } from "@draki/core";
import {
  emitOnScrollCallback,
  emitVirtualItemsSlice,
  emitVirtualLoopBodyExpr,
  emitVirtualWindowConfig,
  escapeRustString,
  extractVirtualLoopBody,
  formatRustFloat,
  hasOuterBoxStyle,
  readVirtualSpec,
} from "./emit_shared.ts";

const NS = "draki_plugin_virtual::web";

function emitWebColor(c: Extract<IrValue, { kind: "color" }>): string {
  const r = Math.max(0, Math.min(255, Math.round(c.r)));
  const g = Math.max(0, Math.min(255, Math.round(c.g)));
  const b = Math.max(0, Math.min(255, Math.round(c.b)));
  if (c.a !== undefined && c.a < 0.999) {
    return `draki_web_core::WebColor::rgba(${r}, ${g}, ${b}, ${formatRustFloat(c.a)})`;
  }
  return `draki_web_core::WebColor::rgb(${r}, ${g}, ${b})`;
}

function wrapWebBoxStyle(
  innerExpr: string,
  node: IrNode,
  helpers: EngineEmitHelpers,
): string {
  if (!hasOuterBoxStyle(node)) {
    return innerExpr;
  }
  let style = "draki_web_core::WebStyle::new()";
  const w = helpers.emitLength(node.props.width);
  if (w) style += `.width(${w})`;
  const h = helpers.emitLength(node.props.height);
  if (h) style += `.height(${h})`;
  if (node.props.max_width?.kind === "number") {
    style += `.max_width(draki_web_core::WebLength::Px(${formatRustFloat(node.props.max_width.value)}))`;
  }
  if (node.props.max_height?.kind === "number") {
    style += `.max_height(draki_web_core::WebLength::Px(${formatRustFloat(node.props.max_height.value)}))`;
  }
  if (node.props.padding?.kind === "padding") {
    const p = node.props.padding;
    style += `.padding(draki_web_core::WebSpacing::trbl(${formatRustFloat(p.top)}, ${formatRustFloat(p.right)}, ${formatRustFloat(p.bottom)}, ${formatRustFloat(p.left)}))`;
  }
  if (node.props.bg?.kind === "color") {
    style += `.bg(${emitWebColor(node.props.bg)})`;
  }
  if (node.props.radius?.kind === "number") {
    style += `.radius(${formatRustFloat(node.props.radius.value)})`;
  } else if (node.props.radius?.kind === "radius") {
    style += `.radius(${formatRustFloat(node.props.radius.top_left)})`;
  }
  if (node.props.border_width?.kind === "number" || node.props.border_color?.kind === "color") {
    const bw =
      node.props.border_width?.kind === "number" ? node.props.border_width.value : 1;
    const bc =
      node.props.border_color?.kind === "color"
        ? emitWebColor(node.props.border_color)
        : "draki_web_core::WebColor::rgba(0, 0, 0, 0.12_f32)";
    style += `.border(${formatRustFloat(bw)}, ${bc})`;
  }
  return `draki_web_core::container(${innerExpr}).style(${style})`;
}

export function emitWebVirtualNode(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string | undefined {
  switch (node.tag) {
    case "VirtualList": {
      const spec = readVirtualSpec(node, "virtual_list");
      const idLit = escapeRustString(spec.id);
      const itemsSlice = emitVirtualItemsSlice(node, helpers);
      const cfgExpr = emitVirtualWindowConfig(spec, node.props.scroll_offset, helpers);
      const onScroll = emitOnScrollCallback(node, helpers);
      const loopBody = extractVirtualLoopBody(node);
      const bodyExpr = emitVirtualLoopBodyExpr(loopBody, helpers);
      const callExpr = `${NS}::virtual_list(${idLit}, ${itemsSlice}, ${cfgExpr}, ${onScroll}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
      return wrapWebBoxStyle(callExpr, node, helpers);
    }

    case "VirtualGrid": {
      const spec = readVirtualSpec(node, "virtual_grid");
      const idLit = escapeRustString(spec.id);
      const itemsSlice = emitVirtualItemsSlice(node, helpers);
      const cfgExpr = emitVirtualWindowConfig(spec, node.props.scroll_offset, helpers);
      const onScroll = emitOnScrollCallback(node, helpers);
      const loopBody = extractVirtualLoopBody(node);
      const bodyExpr = emitVirtualLoopBodyExpr(loopBody, helpers);
      const callExpr = `${NS}::virtual_grid(${idLit}, ${itemsSlice}, ${cfgExpr}, ${onScroll}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
      return wrapWebBoxStyle(callExpr, node, helpers);
    }

    case "VirtualTable": {
      const spec = readVirtualSpec(node, "virtual_table");
      const idLit = escapeRustString(spec.id);
      const itemsSlice = emitVirtualItemsSlice(node, helpers);
      const cfgExpr = emitVirtualWindowConfig(spec, node.props.scroll_offset, helpers);
      const onScroll = emitOnScrollCallback(node, helpers);
      const loopBody = extractVirtualLoopBody(node);
      const bodyExpr = emitVirtualLoopBodyExpr(loopBody, helpers);
      const headerNode = node.props.header?.kind === "node" ? node.props.header.node : undefined;

      let tableExpr: string;
      if (headerNode && spec.stickyHeader === false) {
        const headerExpr = helpers.emitChild(headerNode);
        const bodyCall = `${NS}::virtual_table(${idLit}, None, ${itemsSlice}, ${cfgExpr}, ${onScroll}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
        tableExpr = `draki_web_core::column(vec![${headerExpr}, ${bodyCall}]).data("virtual-id", ${idLit}).data("virtual-kind", "table").data("virtual-sticky-header", "false").style(draki_web_core::WebStyle::new().width(draki_web_core::WebLength::Fill).height(draki_web_core::WebLength::Fill))`;
      } else {
        const headerArg = headerNode ? `Some(${helpers.emitChild(headerNode)})` : "None";
        tableExpr = `${NS}::virtual_table(${idLit}, ${headerArg}, ${itemsSlice}, ${cfgExpr}, ${onScroll}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
      }
      return wrapWebBoxStyle(tableExpr, node, helpers);
    }

    default:
      return undefined;
  }
}
