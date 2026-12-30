import type { EngineEmitHelpers, IrNode, IrValue } from "@draki/core";
import {
  emitOnScrollCallback,
  emitOnViewportResizeCallback,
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

const NS = "draki_plugin_virtual::iced";

function emitIcedColor(c: Extract<IrValue, { kind: "color" }>): string {
  if (c.a === 0) return "iced::Color::TRANSPARENT";
  if (c.a !== undefined && c.a < 1) {
    return `iced::Color::from_rgba8(${c.r}, ${c.g}, ${c.b}, ${formatRustFloat(c.a)})`;
  }
  return `iced::Color::from_rgb8(${c.r}, ${c.g}, ${c.b})`;
}

function emitIcedRadius(val: IrValue): string | undefined {
  if (val.kind === "number") {
    return `${formatRustFloat(val.value)}.into()`;
  }
  if (val.kind === "radius") {
    return `iced::border::Radius { top_left: ${formatRustFloat(val.top_left)}, top_right: ${formatRustFloat(val.top_right)}, bottom_right: ${formatRustFloat(val.bottom_right)}, bottom_left: ${formatRustFloat(val.bottom_left)} }`;
  }
  return undefined;
}

function wrapIcedBoxStyle(
  innerExpr: string,
  node: IrNode,
  helpers: EngineEmitHelpers,
): string {
  if (!hasOuterBoxStyle(node)) {
    return innerExpr;
  }
  let expr = `iced::widget::container(${innerExpr})`;
  const w = helpers.emitLength(node.props.width);
  if (w) expr += `.width(${w})`;
  const h = helpers.emitLength(node.props.height);
  if (h) expr += `.height(${h})`;
  if (node.props.max_width?.kind === "number") {
    expr += `.max_width(${formatRustFloat(node.props.max_width.value)})`;
  }
  if (node.props.max_height?.kind === "number") {
    expr += `.max_height(${formatRustFloat(node.props.max_height.value)})`;
  }
  if (node.props.padding?.kind === "padding") {
    const p = node.props.padding;
    expr += `.padding(iced::Padding { top: ${formatRustFloat(p.top)}, right: ${formatRustFloat(p.right)}, bottom: ${formatRustFloat(p.bottom)}, left: ${formatRustFloat(p.left)} })`;
  }

  const styleFields: string[] = [];
  if (node.props.bg?.kind === "color") {
    styleFields.push(`background: Some(${emitIcedColor(node.props.bg)}.into())`);
  }
  const borderFields: string[] = [];
  if (node.props.border_color?.kind === "color") {
    borderFields.push(`color: ${emitIcedColor(node.props.border_color)}`);
  }
  if (node.props.border_width?.kind === "number") {
    borderFields.push(`width: ${formatRustFloat(node.props.border_width.value)}`);
  }
  const radiusExpr = node.props.radius ? emitIcedRadius(node.props.radius) : undefined;
  if (radiusExpr) {
    borderFields.push(`radius: ${radiusExpr}`);
  }
  if (borderFields.length > 0) {
    styleFields.push(`border: iced::Border { ${borderFields.join(", ")}, ..Default::default() }`);
  }
  if (styleFields.length > 0) {
    expr += `.style(|_theme: &iced::Theme| iced::widget::container::Style { ${styleFields.join(", ")}, ..Default::default() })`;
  }
  return expr;
}

function emitIcedVirtualCall(
  kind: "list" | "grid" | "table",
  idArg: string,
  headerArg: string | undefined,
  node: IrNode,
  spec: VirtualSpecData,
  helpers: EngineEmitHelpers,
): string {
  const itemsSlice = emitVirtualItemsSlice(node, helpers);
  const cfgExpr = emitVirtualWindowConfig(
    spec,
    node.props.scroll_offset,
    helpers,
    node.props.viewport_size,
    node.props.measured_sizes,
  );
  const onScroll = emitOnScrollCallback(node, helpers);
  const loopBody = extractVirtualLoopBody(node);
  const bodyExpr = emitVirtualLoopBodyExpr(loopBody, helpers);
  const renderClosure = `|${loopBody.itemVar}, ${loopBody.indexVar}| iced::Element::from(${bodyExpr})`;
  const headerPrefix = headerArg !== undefined ? `${headerArg}, ` : "";

  const batchCtor = helpers.isRoutedPage ? "RouteEvent::Batch" : "AppMessage::Batch";
  const noopExpr = helpers.isRoutedPage ? "RouteEvent::Noop" : "AppMessage::Noop";
  const hasViewportResize = node.props.on_viewport_resize !== undefined;

  if (hasViewportResize) {
    const onViewportResize = emitOnViewportResizeCallback(node, helpers);
    const shouldThrottle = spec.throttleScroll !== false;
    if (shouldThrottle) {
      return `{ let __draki_vitems = ${itemsSlice}; let mut __draki_vcfg = ${cfgExpr}; __draki_vcfg.count = __draki_vitems.len(); let __draki_vcfg_check = __draki_vcfg.clone(); let __draki_prev_off = __draki_vcfg.scroll_offset; let __draki_prev_vp = __draki_vcfg.viewport_size; let __draki_on_scroll = ${onScroll}; let __draki_on_vp = ${onViewportResize}; ${NS}::virtual_${kind}_measured(${idArg}, ${headerPrefix}__draki_vitems, __draki_vcfg, move |__m: draki_plugin_virtual::VirtualScrollMetrics| { if draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check, __draki_prev_off, __draki_prev_vp, __m.offset, __m.viewport) { ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)]) } else { ${noopExpr} } }, ${renderClosure}) }`;
    }
    return `{ let __draki_on_scroll = ${onScroll}; let __draki_on_vp = ${onViewportResize}; ${NS}::virtual_${kind}_measured(${idArg}, ${headerPrefix}${itemsSlice}, ${cfgExpr}, move |__m: draki_plugin_virtual::VirtualScrollMetrics| ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)]), ${renderClosure}) }`;
  }

  if (spec.throttleScroll === true) {
    return `{ let __draki_vitems = ${itemsSlice}; let mut __draki_vcfg = ${cfgExpr}; __draki_vcfg.count = __draki_vitems.len(); let __draki_vcfg_check = __draki_vcfg.clone(); let __draki_prev_off = __draki_vcfg.scroll_offset; let __draki_prev_vp = __draki_vcfg.viewport_size; let __draki_on_scroll = ${onScroll}; ${NS}::virtual_${kind}(${idArg}, ${headerPrefix}__draki_vitems, __draki_vcfg, move |__scroll_offset: f32| { if draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check, __draki_prev_off, __draki_prev_vp, __scroll_offset, __draki_prev_vp) { __draki_on_scroll(__scroll_offset) } else { ${noopExpr} } }, ${renderClosure}) }`;
  }

  return `${NS}::virtual_${kind}(${idArg}, ${headerPrefix}${itemsSlice}, ${cfgExpr}, ${onScroll}, ${renderClosure})`;
}

export function emitIcedVirtualNode(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string | undefined {
  switch (node.tag) {
    case "VirtualList": {
      const spec = readVirtualSpec(node, "virtual_list");
      const idArg = `Some(${escapeRustString(spec.id)})`;
      const callExpr = emitIcedVirtualCall("list", idArg, undefined, node, spec, helpers);
      return wrapIcedBoxStyle(callExpr, node, helpers);
    }

    case "VirtualGrid": {
      const spec = readVirtualSpec(node, "virtual_grid");
      const idArg = `Some(${escapeRustString(spec.id)})`;
      const callExpr = emitIcedVirtualCall("grid", idArg, undefined, node, spec, helpers);
      return wrapIcedBoxStyle(callExpr, node, helpers);
    }

    case "VirtualTable": {
      const spec = readVirtualSpec(node, "virtual_table");
      const idArg = `Some(${escapeRustString(spec.id)})`;
      const headerNode = node.props.header?.kind === "node" ? node.props.header.node : undefined;

      let tableExpr: string;
      if (headerNode && spec.stickyHeader === false) {
        const headerExpr = helpers.emitChild(headerNode);
        const bodyTable = emitIcedVirtualCall("table", idArg, "None", node, spec, helpers);
        tableExpr = `iced::widget::Column::new().width(iced::Length::Fill).height(iced::Length::Fill).push(iced::Element::from(${headerExpr})).push(${bodyTable})`;
      } else {
        const headerArg = headerNode
          ? `Some(iced::Element::from(${helpers.emitChild(headerNode)}))`
          : "None";
        tableExpr = emitIcedVirtualCall("table", idArg, headerArg, node, spec, helpers);
      }
      return wrapIcedBoxStyle(tableExpr, node, helpers);
    }

    default:
      return undefined;
  }
}
