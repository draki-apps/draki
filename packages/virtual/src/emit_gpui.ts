import type { EngineEmitHelpers, IrNode, IrValue } from "@draki/core";
import {
  emitOnEndReachedCallback,
  emitOnMeasureItemCallback,
  emitOnScrollCallback,
  emitOnViewportResizeCallback,
  emitRustScrollAlignment,
  emitScrollOffsetExpr,
  emitScrollToIndexIsizeExpr,
  emitVirtualItemsSlice,
  emitVirtualLoopBodyExpr,
  emitVirtualWindowConfig,
  escapeRustString,
  extractVirtualLoopBody,
  formatRustFloat,
  formatRustUsize,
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
  if (node.props.min_width?.kind === "number") {
    expr +=
      node.props.min_width.value === 0
        ? ".min_w_0()"
        : `.min_w(gpui::px(${formatRustFloat(node.props.min_width.value)}))`;
  }
  if (node.props.min_height?.kind === "number") {
    expr +=
      node.props.min_height.value === 0
        ? ".min_h_0()"
        : `.min_h(gpui::px(${formatRustFloat(node.props.min_height.value)}))`;
  }
  if (node.props.max_width?.kind === "number") {
    expr += `.max_w(gpui::px(${formatRustFloat(node.props.max_width.value)}))`;
  }
  if (node.props.max_height?.kind === "number") {
    expr += `.max_h(gpui::px(${formatRustFloat(node.props.max_height.value)}))`;
  }
  if (node.props.flex?.kind === "number") {
    if (node.props.flex.value === 1) {
      expr += ".flex_1()";
    } else if (node.props.flex.value === 0 && node.props.flex_shrink?.kind === "number" && node.props.flex_shrink.value === 0) {
      expr += ".flex_none()";
    } else {
      expr += `.map(|mut __s| { __s.style().flex_grow = Some(${formatRustFloat(node.props.flex.value)}); __s })`;
    }
  }
  if (
    node.props.flex_shrink?.kind === "number" &&
    !(node.props.flex?.kind === "number" && node.props.flex.value === 0 && node.props.flex_shrink.value === 0)
  ) {
    expr +=
      node.props.flex_shrink.value === 0
        ? ".flex_shrink_0()"
        : node.props.flex_shrink.value === 1
          ? ".flex_shrink()"
          : `.map(|mut __s| { __s.style().flex_shrink = Some(${formatRustFloat(node.props.flex_shrink.value)}); __s })`;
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

function emitGpuiMeasurePayload(node: IrNode, helpers: EngineEmitHelpers): string {
  const val = node.props.on_measure_item;
  if (val?.kind === "local_setter") {
    const decl = helpers.getLocalSetterDecl(val.field);
    if (decl?.kind === "int") return "f32::round(__measurement.size) as i32";
    if (decl?.kind === "float") return "__measurement.size";
    if (decl?.kind === "string") return 'format!("{}:{}", __measurement.index, __measurement.size)';
    if (decl?.kind === "bool") return "true";
  }
  return "__measurement";
}

function emitLazyEmptyExpr(
  emptyNode: IrNode | undefined,
  itemsSlice: string,
  helpers: EngineEmitHelpers,
): string {
  if (!emptyNode) return "None";
  return `if <[_]>::is_empty(${itemsSlice}) { Some(${helpers.emitChild(emptyNode)}) } else { None }`;
}

function emitGpuiVirtualBlock(
  callExpr: string,
  node: IrNode,
  spec: VirtualSpecData,
  helpers: EngineEmitHelpers,
  scrollKey: string,
  rawIdLit: string,
  elId: string,
  itemsSlice: string,
  cfgExpr: string,
): string {
  const hasScroll = node.props.on_scroll !== undefined;
  const hasViewport = node.props.on_viewport_resize !== undefined;
  const hasMeasure = spec.measureItems !== false && node.props.on_measure_item !== undefined;
  const scrollToIndexExpr = emitScrollToIndexIsizeExpr(node.props.scroll_to_index, helpers);
  const hasScrollToIndex = scrollToIndexExpr !== undefined;
  const onEndReachedCb = emitOnEndReachedCallback(node, helpers);
  const hasEndReached = onEndReachedCb !== undefined;
  const horizontal = spec.horizontal === true;
  const stmts = [
    `let __draki_vscroll = inputs.ensure_scroll_handle(${scrollKey}, Some(${rawIdLit}));`,
  ];
  if (!hasScroll && !hasViewport && !hasMeasure && !hasScrollToIndex && !hasEndReached) {
    stmts.push(callExpr);
    return `{ ${stmts.join(" ")} }`;
  }

  const hasScrollOrViewport = hasScroll || hasViewport;
  const needsVkey = hasScrollOrViewport || hasScrollToIndex || hasEndReached;
  const needsSyncOffset = hasScrollOrViewport || hasEndReached;
  const needsVcfg =
    (hasScrollOrViewport && spec.throttleScroll !== false) ||
    hasScrollToIndex ||
    hasEndReached;
  const autoMeasure =
    spec.measureItems === true ||
    (spec.measureItems !== false && node.props.on_measure_item !== undefined);
  const horizLit = horizontal ? "true" : "false";

  if (needsVkey) {
    stmts.push(`let __draki_vkey: &str = ${scrollKey};`);
  }
  if (needsSyncOffset) {
    const scrollOffsetExpr = emitScrollOffsetExpr(node.props.scroll_offset, helpers);
    const offPat = hasScrollToIndex ? "mut __draki_off" : "__draki_off";
    stmts.push(
      `let (${offPat}, __draki_vp) = ${NS}::gpui_sync_scroll_offset(${elId}, &__draki_vscroll, ${scrollOffsetExpr}, ${horizLit});`,
    );
  }

  let renderedCall = callExpr;
  if (needsVcfg) {
    stmts.push(
      `let mut __draki_vcfg = ${cfgExpr};`,
      `__draki_vcfg.count = <[_]>::len(${itemsSlice});`,
    );
    renderedCall = callExpr.split(cfgExpr).join("__draki_vcfg");
  }

  if (hasScrollToIndex) {
    const alignExpr = emitRustScrollAlignment(spec.scrollToAlign);
    const syncOffAssign = needsSyncOffset ? "__draki_off = __draki_idx_off; " : "";
    stmts.push(
      `if let Some(__draki_idx_off) = ${NS}::gpui_sync_scroll_to_index(__draki_vkey, ${elId}, &__draki_vscroll, Some(${scrollToIndexExpr}), ${alignExpr}, &__draki_vcfg) { ${syncOffAssign}__draki_vcfg.scroll_offset = __draki_idx_off; }`,
    );
  }

  if (hasScrollOrViewport) {
    stmts.push(`let __draki_prev = ${NS}::gpui_get_last_scroll(__draki_vkey);`);
    if (spec.throttleScroll === false) {
      stmts.push(
        "let __draki_scroll_changed = __draki_prev.is_some_and(|(prev_off, _)| (prev_off - __draki_off).abs() > 0.0_f32);",
        "let __draki_vp_changed = __draki_prev.is_some_and(|(_, prev_vp)| (prev_vp - __draki_vp).abs() > 0.0_f32);",
      );
    } else {
      const shouldUpdateExpr = autoMeasure
        ? `${NS}::gpui_should_update_cached_window(${elId}, &__draki_vcfg, prev_off, prev_vp, __draki_off, __draki_vp)`
        : "draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg, prev_off, prev_vp, __draki_off, __draki_vp)";
      stmts.push(
        `let __draki_scroll_changed = __draki_prev.is_some_and(|(prev_off, prev_vp)| ${shouldUpdateExpr});`,
        "let __draki_vp_changed = __draki_prev.is_some_and(|(_, prev_vp)| (prev_vp - __draki_vp).abs() >= 0.5_f32);",
      );
    }
    stmts.push(
      `if __draki_prev.is_none() || __draki_scroll_changed || __draki_vp_changed { ${NS}::gpui_set_last_scroll(__draki_vkey, __draki_off, __draki_vp); }`,
    );
  }

  if (hasEndReached) {
    const thresholdLit = formatRustUsize(spec.endReachedThreshold ?? 1);
    stmts.push(
      "__draki_vcfg.scroll_offset = __draki_off;",
      "if __draki_vp > 0.0_f32 { __draki_vcfg.viewport_size = __draki_vp; }",
      "let __draki_end_count = __draki_vcfg.count;",
      `let __draki_end_reached = ${NS}::gpui_check_end_reached(__draki_vkey, ${elId}, &__draki_vcfg, ${thresholdLit});`,
    );
  }

  if (hasMeasure) {
    stmts.push(
      `let __draki_measure_pairs: Vec<draki_plugin_virtual::VirtualItemMeasurement> = ${NS}::gpui_drain_dirty_item_measurements(${elId});`,
    );
  }

  const condParts: string[] = [];
  const calls: string[] = [];
  if (hasScrollOrViewport) {
    if (hasScroll) {
      condParts.push("__draki_scroll_changed");
      calls.push("if __draki_scroll_changed { (__draki_on_scroll)(__draki_off, window, cx); }");
    }
    if (hasViewport) {
      condParts.push("__draki_vp_changed");
      calls.push("if __draki_vp_changed { (__draki_on_vp)(__draki_vp, window, cx); }");
    }
  }
  if (hasEndReached) {
    condParts.push("__draki_end_reached");
    calls.push("if __draki_end_reached { (__draki_on_end)(__draki_end_count, window, cx); }");
  }
  if (hasMeasure) {
    condParts.push("!__draki_measure_pairs.is_empty()");
    calls.push("for __pair in __draki_measure_pairs.iter().copied() { (__draki_on_measure)(__pair, window, cx); }");
  }
  if (condParts.length > 0) {
    const cbDecls = [
      "fn __draki_hrtb<T, F: Fn(T, &mut gpui::Window, &mut gpui::App)>(f: F) -> F { f }",
    ];
    if (hasScroll) {
      cbDecls.push(`let __draki_on_scroll = __draki_hrtb(${emitOnScrollCallback(node, helpers)});`);
    }
    if (hasViewport) {
      cbDecls.push(
        `let __draki_on_vp = __draki_hrtb(${emitOnViewportResizeCallback(node, helpers)});`,
      );
    }
    if (hasEndReached) {
      cbDecls.push(`let __draki_on_end = __draki_hrtb(${onEndReachedCb});`);
    }
    if (hasMeasure) {
      const measureCb = emitOnMeasureItemCallback(node, helpers, {
        eventParam: "__measurement",
        eventType: "draki_plugin_virtual::VirtualItemMeasurement",
        payloadExpr: emitGpuiMeasurePayload(node, helpers),
      });
      cbDecls.push(`let __draki_on_measure = __draki_hrtb(${measureCb});`);
    }
    stmts.push(
      `if ${condParts.join(" || ")} {\n${cbDecls.join("\n")}\nwindow.defer(cx, move |window, cx| {\n${calls.join("\n")}\n});\n}`,
    );
  }
  stmts.push(renderedCall);
  return `{\n${stmts.join("\n")}\n}`;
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
      const headerNode = node.props.header?.kind === "node" ? node.props.header.node : undefined;
      const footerNode = node.props.footer?.kind === "node" ? node.props.footer.node : undefined;
      const emptyNode = node.props.empty?.kind === "node" ? node.props.empty.node : undefined;
      const hasExtras = Boolean(headerNode || footerNode || emptyNode);
      let callExpr: string;
      if (hasExtras) {
        const headerArg = headerNode ? `Some(${helpers.emitChild(headerNode)})` : "None";
        const footerArg = footerNode ? `Some(${helpers.emitChild(footerNode)})` : "None";
        const emptyArg = emitLazyEmptyExpr(emptyNode, itemsSlice, helpers);
        const extrasExpr = `${NS}::GpuiVirtualListExtras { header: ${headerArg}, footer: ${footerArg}, empty: ${emptyArg} }`;
        callExpr = `${fnPath}_with_extras(${elId}, &__draki_vscroll, ${itemsSlice}, ${cfgExpr}, ${extrasExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
      } else {
        callExpr = `${fnPath}(${elId}, &__draki_vscroll, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
      }
      const innerExpr = emitGpuiVirtualBlock(callExpr, node, spec, helpers, scrollKey, rawIdLit, elId, itemsSlice, cfgExpr);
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
      const emptyNode = node.props.empty?.kind === "node" ? node.props.empty.node : undefined;
      const callExpr = emptyNode
        ? `${fnPath}_with_empty(${elId}, &__draki_vscroll, ${itemsSlice}, ${cfgExpr}, ${emitLazyEmptyExpr(emptyNode, itemsSlice, helpers)}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`
        : `${fnPath}(${elId}, &__draki_vscroll, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
      const innerExpr = emitGpuiVirtualBlock(callExpr, node, spec, helpers, scrollKey, rawIdLit, elId, itemsSlice, cfgExpr);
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
      const emptyNode = node.props.empty?.kind === "node" ? node.props.empty.node : undefined;
      const fnPath = gpuiVirtualFn("table", node, spec);

      let callExpr: string;
      if (headerNode && spec.stickyHeader === false) {
        const headerExpr = helpers.emitChild(headerNode);
        const bodyCall = emptyNode
          ? `${fnPath}_with_empty(${elId}, &__draki_vscroll, None, ${emitLazyEmptyExpr(emptyNode, itemsSlice, helpers)}, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`
          : `${fnPath}(${elId}, &__draki_vscroll, None, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
        callExpr = `gpui::div().size_full().flex().flex_col().child(gpui::div().w_full().flex_shrink_0().child(${headerExpr})).child(gpui::div().w_full().flex_1().min_h_0().child(${bodyCall})).into_any_element()`;
      } else {
        const headerArg = headerNode ? `Some(${helpers.emitChild(headerNode)})` : "None";
        callExpr = emptyNode
          ? `${fnPath}_with_empty(${elId}, &__draki_vscroll, ${headerArg}, ${emitLazyEmptyExpr(emptyNode, itemsSlice, helpers)}, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`
          : `${fnPath}(${elId}, &__draki_vscroll, ${headerArg}, ${itemsSlice}, ${cfgExpr}, |${loopBody.itemVar}, ${loopBody.indexVar}| ${bodyExpr})`;
      }
      const innerExpr = emitGpuiVirtualBlock(callExpr, node, spec, helpers, scrollKey, rawIdLit, elId, itemsSlice, cfgExpr);
      return wrapGpuiBoxStyle(innerExpr, node);
    }

    default:
      return undefined;
  }
}
