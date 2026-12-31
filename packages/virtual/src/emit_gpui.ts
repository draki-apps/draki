import type { EngineEmitHelpers, IrNode, IrValue } from "@draki/core";
import {
  emitVirtualItemsSlice,
  emitVirtualLoopBodyExpr,
  emitVirtualWindowConfig,
  escapeRustString,
  extractVirtualLoopBody,
  formatRustFloat,
  hasOuterBoxStyle,
  readVirtualSpec,
} from "./emit_shared.ts";
import type { VirtualSpecData } from "./primitives.ts";

const NS = "draki_plugin_virtual::gpui";

function emitGpuiColor(c: Extract<IrValue, { kind: "color" }>): string {
  if (c.a === 0) return "gpui::transparent_black()";
  if (c.a !== undefined && c.a < 1) {
    return `draki_gpui_core::rgba_f32(${c.r}, ${c.g}, ${c.b}, ${formatRustFloat(c.a)})`;
  }
  return `draki_gpui_core::rgb_u8(${c.r}, ${c.g}, ${c.b})`;
}

function wrapGpuiBoxStyle(innerExpr: string, node: IrNode): string {
  if (!hasOuterBoxStyle(node)) {
    return innerExpr;
  }
  let expr = "gpui::div().flex().flex_col()";
  const w = node.props.width;
  if (w?.kind === "length") {
    if (w.mode === "fill") expr += ".w_full()";
    else if (w.mode === "shrink") expr += ".w_auto()";
    else if (w.mode === "portion") expr += `.flex_grow(${formatRustFloat(w.value)}).flex_basis(gpui::px(0.0_f32))`;
    else if (w.mode === "fixed") expr += `.w(gpui::px(${formatRustFloat(w.value)}))`;
  }
  const h = node.props.height;
  if (h?.kind === "length") {
    if (h.mode === "fill") expr += ".h_full()";
    else if (h.mode === "shrink") expr += ".h_auto()";
    else if (h.mode === "portion") expr += `.flex_grow(${formatRustFloat(h.value)}).flex_basis(gpui::px(0.0_f32))`;
    else if (h.mode === "fixed") expr += `.h(gpui::px(${formatRustFloat(h.value)}))`;
  }
  if (node.props.max_width?.kind === "number") {
    expr += `.max_w(gpui::px(${formatRustFloat(node.props.max_width.value)}))`;
  }
  if (node.props.max_height?.kind === "number") {
    expr += `.max_h(gpui::px(${formatRustFloat(node.props.max_height.value)}))`;
  }
  if (node.props.padding?.kind === "padding") {
    const p = node.props.padding;
    if (p.top > 0) expr += `.pt(gpui::px(${formatRustFloat(p.top)}))`;
    if (p.right > 0) expr += `.pr(gpui::px(${formatRustFloat(p.right)}))`;
    if (p.bottom > 0) expr += `.pb(gpui::px(${formatRustFloat(p.bottom)}))`;
    if (p.left > 0) expr += `.pl(gpui::px(${formatRustFloat(p.left)}))`;
  }
  if (node.props.bg?.kind === "color") {
    expr += `.bg(${emitGpuiColor(node.props.bg)})`;
  }
  if (node.props.border_width?.kind === "number" && node.props.border_width.value > 0) {
    expr += `.border(gpui::px(${formatRustFloat(node.props.border_width.value)}))`;
  }
  if (node.props.border_color?.kind === "color") {
    expr += `.border_color(${emitGpuiColor(node.props.border_color)})`;
  }
  if (node.props.radius?.kind === "number") {
    expr += `.rounded(gpui::px(${formatRustFloat(node.props.radius.value)}))`;
  } else if (node.props.radius?.kind === "radius") {
    const r = node.props.radius;
    expr += `.rounded_tl(gpui::px(${formatRustFloat(r.top_left)})).rounded_tr(gpui::px(${formatRustFloat(r.top_right)})).rounded_br(gpui::px(${formatRustFloat(r.bottom_right)})).rounded_bl(gpui::px(${formatRustFloat(r.bottom_left)}))`;
  }
  return `${expr}.child(${innerExpr}).into_any_element()`;
}

function resolveScrollKeyExpr(specId: string, helpers: EngineEmitHelpers): string {
  if (helpers.allocScrollHandleKey) {
    return helpers.allocScrollHandleKey(specId);
  }
  return escapeRustString(specId);
}

function gpuiVirtualFn(
  kind: "list" | "grid" | "table",
  node: IrNode,
  spec: VirtualSpecData,
): string {
  const autoMeasure =
    spec.measureItems === true ||
    (spec.measureItems !== false && node.props.on_measure_item !== undefined);
  return `${NS}::virtual_${kind}${autoMeasure ? "_auto_measured" : ""}`;
}

export function emitGpuiVirtualNode(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string | undefined {
  switch (node.tag) {
    case "VirtualList": {
      const spec = readVirtualSpec(node, "virtual_list");
      const elId = helpers.allocElementId("vlist", spec.id, node.debug?.id);
      const scrollKey = resolveScrollKeyExpr(spec.id, helpers);
      const rawIdLit = escapeRustString(spec.id);
      const itemsSlice = emitVirtualItemsSlice(node, helpers);
      const cfgExpr = emitVirtualWindowConfig(
        spec,
        node.props.scroll_offset,
        helpers,
        node.props.viewport_size,
        node.props.measured_sizes,
      );
      const loopBody = extractVirtualLoopBody(node);
      const bodyExpr = emitVirtualLoopBodyExpr(loopBody, helpers);
      const fnPath = gpuiVirtualFn("list", node, spec);
      const innerExpr = `{ let __draki_vscroll = inputs.ensure_scroll_handle(${scrollKey}, Some(${rawIdLit})); ${fnPath}(${elId}, &__draki_vscroll, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr}) }`;
      return wrapGpuiBoxStyle(innerExpr, node);
    }

    case "VirtualGrid": {
      const spec = readVirtualSpec(node, "virtual_grid");
      const elId = helpers.allocElementId("vgrid", spec.id, node.debug?.id);
      const scrollKey = resolveScrollKeyExpr(spec.id, helpers);
      const rawIdLit = escapeRustString(spec.id);
      const itemsSlice = emitVirtualItemsSlice(node, helpers);
      const cfgExpr = emitVirtualWindowConfig(
        spec,
        node.props.scroll_offset,
        helpers,
        node.props.viewport_size,
        node.props.measured_sizes,
      );
      const loopBody = extractVirtualLoopBody(node);
      const bodyExpr = emitVirtualLoopBodyExpr(loopBody, helpers);
      const fnPath = gpuiVirtualFn("grid", node, spec);
      const innerExpr = `{ let __draki_vscroll = inputs.ensure_scroll_handle(${scrollKey}, Some(${rawIdLit})); ${fnPath}(${elId}, &__draki_vscroll, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr}) }`;
      return wrapGpuiBoxStyle(innerExpr, node);
    }

    case "VirtualTable": {
      const spec = readVirtualSpec(node, "virtual_table");
      const elId = helpers.allocElementId("vtable", spec.id, node.debug?.id);
      const scrollKey = resolveScrollKeyExpr(spec.id, helpers);
      const rawIdLit = escapeRustString(spec.id);
      const itemsSlice = emitVirtualItemsSlice(node, helpers);
      const cfgExpr = emitVirtualWindowConfig(
        spec,
        node.props.scroll_offset,
        helpers,
        node.props.viewport_size,
        node.props.measured_sizes,
      );
      const loopBody = extractVirtualLoopBody(node);
      const bodyExpr = emitVirtualLoopBodyExpr(loopBody, helpers);
      const headerNode = node.props.header?.kind === "node" ? node.props.header.node : undefined;
      const fnPath = gpuiVirtualFn("table", node, spec);

      let innerExpr: string;
      if (headerNode && spec.stickyHeader === false) {
        const headerExpr = helpers.emitChild(headerNode);
        const bodyCall = `${fnPath}(${elId}, &__draki_vscroll, None, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
        innerExpr = `{ let __draki_vscroll = inputs.ensure_scroll_handle(${scrollKey}, Some(${rawIdLit})); gpui::div().size_full().flex().flex_col().child(gpui::div().w_full().flex_shrink_0().child(${headerExpr})).child(gpui::div().w_full().flex_1().min_h_0().child(${bodyCall})).into_any_element() }`;
      } else {
        const headerArg = headerNode ? `Some(${helpers.emitChild(headerNode)})` : "None";
        innerExpr = `{ let __draki_vscroll = inputs.ensure_scroll_handle(${scrollKey}, Some(${rawIdLit})); ${fnPath}(${elId}, &__draki_vscroll, ${headerArg}, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr}) }`;
      }
      return wrapGpuiBoxStyle(innerExpr, node);
    }

    default:
      return undefined;
  }
}
