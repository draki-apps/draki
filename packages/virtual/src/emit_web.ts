import type { EngineEmitHelpers, IrNode, IrValue } from "@draki/core";
import {
  emitOnMeasureItemCallback,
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
    const r = node.props.radius;
    if (
      r.top_left === r.top_right &&
      r.top_right === r.bottom_right &&
      r.bottom_right === r.bottom_left
    ) {
      style += `.radius(${formatRustFloat(r.top_left)})`;
    } else {
      const css = `${r.top_left}px ${r.top_right}px ${r.bottom_right}px ${r.bottom_left}px`;
      style += `.custom_prop("border-radius", ${escapeRustString(css)})`;
    }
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

function emitWebOnMeasureItemCallback(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string | undefined {
  const val = node.props.on_measure_item;
  if (!val) return undefined;
  let payloadExpr = "__measurement";
  if (val.kind === "local_setter") {
    const decl = helpers.getLocalSetterDecl(val.field);
    if (decl?.kind === "int") {
      payloadExpr = "f32::round(__measurement.1) as i32";
    } else if (decl?.kind === "float") {
      payloadExpr = "__measurement.1";
    } else if (decl?.kind === "string") {
      payloadExpr = 'format!("{}:{}", __measurement.0, __measurement.1)';
    } else if (decl?.kind === "bool") {
      payloadExpr = "true";
    }
  }
  const innerCb = emitOnMeasureItemCallback(node, helpers, {
    eventParam: "__measurement",
    eventType: "(usize, f32)",
    payloadExpr,
  })!;
  return `{ let __draki_on_measure = ${innerCb}; move |__idx: usize, __size: f32| __draki_on_measure((__idx, __size)) }`;
}

function emitWebVirtualCall(
  kind: "list" | "grid" | "table",
  idLit: string,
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
  const renderClosure = `|${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr}`;
  const headerPrefix = headerArg !== undefined ? `${headerArg}, ` : "";
  const hasViewportResize = node.props.on_viewport_resize !== undefined;
  const shouldThrottle = spec.throttleScroll === true;
  const autoMeasureDisabled = spec.measureItems === false;
  const hasOnMeasureItem = !autoMeasureDisabled && node.props.on_measure_item !== undefined;
  const useAutoMeasureCache = !hasOnMeasureItem && spec.measureItems === true;

  if (hasOnMeasureItem) {
    const onResize = hasViewportResize
      ? emitOnViewportResizeCallback(node, helpers)
      : "|_: f32| AppMessage::Noop";
    const onMeasureItem = emitWebOnMeasureItemCallback(node, helpers)!;
    if (shouldThrottle) {
      return `{ let __draki_vitems = ${itemsSlice}; let mut __draki_vcfg = ${cfgExpr}; __draki_vcfg.count = __draki_vitems.len(); let __draki_vcfg_check = __draki_vcfg.clone(); let __draki_prev_off = __draki_vcfg.scroll_offset; let __draki_prev_vp = __draki_vcfg.viewport_size; let __draki_on_scroll = ${onScroll}; ${NS}::virtual_${kind}_auto_measured(${idLit}, ${headerPrefix}__draki_vitems, __draki_vcfg, move |__scroll_offset: f32| { if draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check, __draki_prev_off, __draki_prev_vp, __scroll_offset, __draki_prev_vp) { __draki_on_scroll(__scroll_offset) } else { AppMessage::Noop } }, ${onResize}, ${onMeasureItem}, ${renderClosure}) }`;
    }
    return `${NS}::virtual_${kind}_auto_measured(${idLit}, ${headerPrefix}${itemsSlice}, ${cfgExpr}, ${onScroll}, ${onResize}, ${onMeasureItem}, ${renderClosure})`;
  }

  if (useAutoMeasureCache) {
    const onResize = hasViewportResize
      ? emitOnViewportResizeCallback(node, helpers)
      : "|_: f32| AppMessage::Noop";
    const cacheKey = helpers.allocElementId("vmeasure", spec.id);
    const cacheInit = `std::thread_local! { static __DRAKI_VMEASURE_CACHE: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<std::cell::RefCell<draki_plugin_virtual::VirtualItemSizeCache>>>> = std::cell::RefCell::new(std::collections::HashMap::new()); } let __draki_vcache = __DRAKI_VMEASURE_CACHE.with(|__slot| { let __draki_vkey: String = (${cacheKey}).into(); let mut __map = __slot.borrow_mut(); if __map.len() >= 64 && !__map.contains_key(&__draki_vkey) { __map.clear(); } __map.entry(__draki_vkey).or_insert_with(|| std::rc::Rc::new(std::cell::RefCell::new(draki_plugin_virtual::VirtualItemSizeCache::new()))).clone() });`;
    if (shouldThrottle) {
      return `{ ${cacheInit} let __draki_vitems = ${itemsSlice}; let mut __draki_vcfg = ${cfgExpr}; if let Ok(mut __draki_c) = __draki_vcache.try_borrow_mut() { __draki_c.retain_in_bounds(__draki_vitems.len()); __draki_vcfg = __draki_c.apply_to_config(__draki_vcfg); } __draki_vcfg.count = __draki_vitems.len(); let __draki_vcfg_check = __draki_vcfg.clone(); let __draki_prev_off = __draki_vcfg.scroll_offset; let __draki_prev_vp = __draki_vcfg.viewport_size; let __draki_on_scroll = ${onScroll}; ${NS}::virtual_${kind}_with_cache(${idLit}, ${headerPrefix}__draki_vitems, __draki_vcfg, __draki_vcache, move |__scroll_offset: f32| { if draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check, __draki_prev_off, __draki_prev_vp, __scroll_offset, __draki_prev_vp) { __draki_on_scroll(__scroll_offset) } else { AppMessage::Noop } }, ${onResize}, || AppMessage::Noop, ${renderClosure}) }`;
    }
    return `{ ${cacheInit} ${NS}::virtual_${kind}_with_cache(${idLit}, ${headerPrefix}${itemsSlice}, ${cfgExpr}, __draki_vcache, ${onScroll}, ${onResize}, || AppMessage::Noop, ${renderClosure}) }`;
  }

  if (hasViewportResize) {
    const onResize = emitOnViewportResizeCallback(node, helpers);
    if (shouldThrottle) {
      return `{ let __draki_vitems = ${itemsSlice}; let mut __draki_vcfg = ${cfgExpr}; __draki_vcfg.count = __draki_vitems.len(); let __draki_vcfg_check = __draki_vcfg.clone(); let __draki_prev_off = __draki_vcfg.scroll_offset; let __draki_prev_vp = __draki_vcfg.viewport_size; let __draki_on_scroll = ${onScroll}; ${NS}::virtual_${kind}_measured(${idLit}, ${headerPrefix}__draki_vitems, __draki_vcfg, move |__scroll_offset: f32| { if draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check, __draki_prev_off, __draki_prev_vp, __scroll_offset, __draki_prev_vp) { __draki_on_scroll(__scroll_offset) } else { AppMessage::Noop } }, ${onResize}, ${renderClosure}) }`;
    }
    return `${NS}::virtual_${kind}_measured(${idLit}, ${headerPrefix}${itemsSlice}, ${cfgExpr}, ${onScroll}, ${onResize}, ${renderClosure})`;
  }

  if (shouldThrottle) {
    return `{ let __draki_vitems = ${itemsSlice}; let mut __draki_vcfg = ${cfgExpr}; __draki_vcfg.count = __draki_vitems.len(); let __draki_vcfg_check = __draki_vcfg.clone(); let __draki_prev_off = __draki_vcfg.scroll_offset; let __draki_prev_vp = __draki_vcfg.viewport_size; let __draki_on_scroll = ${onScroll}; ${NS}::virtual_${kind}(${idLit}, ${headerPrefix}__draki_vitems, __draki_vcfg, move |__scroll_offset: f32| { if draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check, __draki_prev_off, __draki_prev_vp, __scroll_offset, __draki_prev_vp) { __draki_on_scroll(__scroll_offset) } else { AppMessage::Noop } }, ${renderClosure}) }`;
  }

  return `${NS}::virtual_${kind}(${idLit}, ${headerPrefix}${itemsSlice}, ${cfgExpr}, ${onScroll}, ${renderClosure})`;
}

export function emitWebVirtualNode(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string | undefined {
  switch (node.tag) {
    case "VirtualList": {
      const spec = readVirtualSpec(node, "virtual_list");
      const idLit = escapeRustString(spec.id);
      const callExpr = emitWebVirtualCall("list", idLit, undefined, node, spec, helpers);
      return wrapWebBoxStyle(callExpr, node, helpers);
    }

    case "VirtualGrid": {
      const spec = readVirtualSpec(node, "virtual_grid");
      const idLit = escapeRustString(spec.id);
      const callExpr = emitWebVirtualCall("grid", idLit, undefined, node, spec, helpers);
      return wrapWebBoxStyle(callExpr, node, helpers);
    }

    case "VirtualTable": {
      const spec = readVirtualSpec(node, "virtual_table");
      const idLit = escapeRustString(spec.id);
      const headerNode = node.props.header?.kind === "node" ? node.props.header.node : undefined;

      let tableExpr: string;
      if (headerNode && spec.stickyHeader === false) {
        const headerExpr = helpers.emitChild(headerNode);
        const bodyCall = emitWebVirtualCall("table", idLit, "None", node, spec, helpers);
        tableExpr = `draki_web_core::column(vec![${headerExpr}, ${bodyCall}]).data("virtual-id", ${idLit}).data("virtual-kind", "table").data("virtual-sticky-header", "false").style(draki_web_core::WebStyle::new().width(draki_web_core::WebLength::Fill).height(draki_web_core::WebLength::Fill))`;
      } else {
        const headerArg = headerNode ? `Some(${helpers.emitChild(headerNode)})` : "None";
        tableExpr = emitWebVirtualCall("table", idLit, headerArg, node, spec, helpers);
      }
      return wrapWebBoxStyle(tableExpr, node, helpers);
    }

    default:
      return undefined;
  }
}
