import type { EngineEmitHelpers, IrNode, IrValue } from "@draki/core";
import {
  emitOnEndReachedCallback,
  emitOnMeasureItemCallback,
  emitOnScrollCallback,
  emitOnViewportResizeCallback,
  emitRustScrollAlignment,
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
  let w = helpers.emitLength(node.props.width);
  if (!w && node.props.flex?.kind === "number") {
    if (node.props.flex.value > 0) {
      const portion = Math.max(1, Math.min(65535, Math.round(node.props.flex.value)));
      w = portion === 1 ? "iced::Length::Fill" : `iced::Length::FillPortion(${portion})`;
    } else if (node.props.flex.value === 0) {
      w = "iced::Length::Shrink";
    }
  } else if (
    !w &&
    node.props.flex_shrink?.kind === "number" &&
    node.props.flex_shrink.value === 0
  ) {
    w = "iced::Length::Shrink";
  }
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
  const minW = node.props.min_width?.kind === "number" ? Math.max(0, node.props.min_width.value) : 0;
  const minH = node.props.min_height?.kind === "number" ? Math.max(0, node.props.min_height.value) : 0;
  if (minW > 0 || minH > 0) {
    expr = `${NS}::min_size(${expr}, ${formatRustFloat(minW)}, ${formatRustFloat(minH)})`;
  }
  return expr;
}

function emitIcedOnMeasureItemCallback(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string | undefined {
  const val = node.props.on_measure_item;
  if (!val) return undefined;
  let payloadExpr = "__measurement";
  if (val.kind === "local_setter") {
    const decl = helpers.getLocalSetterDecl(val.field);
    if (decl?.kind === "int") {
      payloadExpr = "f32::round(__measurement.size) as i32";
    } else if (decl?.kind === "float") {
      payloadExpr = "__measurement.size";
    } else if (decl?.kind === "string") {
      payloadExpr = 'format!("{}:{}", __measurement.index, __measurement.size)';
    } else if (decl?.kind === "bool") {
      payloadExpr = "true";
    }
  }
  return emitOnMeasureItemCallback(node, helpers, {
    eventParam: "__measurement",
    eventType: "draki_plugin_virtual::VirtualItemMeasurement",
    payloadExpr,
  });
}

function emitIcedVcfgCheckStmts(
  hasMeasuredSizes: boolean,
  syncScrollToIndexStmt?: string,
): string[] {
  const measuredExpr = hasMeasuredSizes
    ? "__draki_vcfg.measured_sizes.clone()"
    : "std::collections::BTreeMap::new()";
  // Copy only scalar fields + empty sticky_indices/measured_sizes where unused so steady frames avoid deep clones.
  return [
    "__draki_vcfg.count = __draki_vitems.len();",
    ...(syncScrollToIndexStmt ? [syncScrollToIndexStmt] : []),
    `let __draki_vcfg_check = draki_plugin_virtual::VirtualWindowConfig { sticky_indices: Vec::new(), measured_sizes: ${measuredExpr}, ..__draki_vcfg };`,
    "let __draki_prev_off = __draki_vcfg.scroll_offset;",
    "let __draki_prev_vp = __draki_vcfg.viewport_size;",
  ];
}

function emitIcedShouldUpdateExpr(
  nextOffExpr: string,
  nextVpExpr: string,
  useAutoMeasureCache: boolean,
): string {
  const directCall = `draki_plugin_virtual::should_update_virtual_window(&__draki_vcfg_check, __draki_prev_off, __draki_prev_vp, ${nextOffExpr}, ${nextVpExpr})`;
  if (!useAutoMeasureCache) {
    return directCall;
  }
  const liveCall = `${NS}::iced_should_update_cached_window(__draki_vcache_key, &__draki_vcfg_check, __draki_prev_off, __draki_prev_vp, ${nextOffExpr}, ${nextVpExpr})`;
  return `if ${NS}::iced_has_cached_sizes(__draki_vcache_key) { ${liveCall} } else { ${directCall} }`;
}

function emitIcedThrottledOnScroll(
  hasViewportResize: boolean,
  useAutoMeasureCache: boolean,
  batchCtor: string,
  noopExpr: string,
  usesMetrics: boolean,
): string {
  if (!usesMetrics) {
    const cond = emitIcedShouldUpdateExpr("__scroll_offset", "__draki_prev_vp", false);
    return `move |__scroll_offset: f32| { if ${cond} { __draki_on_scroll(__scroll_offset) } else { ${noopExpr} } }`;
  }
  if (hasViewportResize) {
    const cond = emitIcedShouldUpdateExpr("__m.offset", "__m.viewport", useAutoMeasureCache);
    return `move |__m: draki_plugin_virtual::VirtualScrollMetrics| { if ${cond} { ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)]) } else { ${noopExpr} } }`;
  }
  const cond = emitIcedShouldUpdateExpr("__m.offset", "__draki_prev_vp", useAutoMeasureCache);
  return `move |__m: draki_plugin_virtual::VirtualScrollMetrics| { if ${cond} { __draki_on_scroll(__m.offset) } else { ${noopExpr} } }`;
}

function emitIcedEndReachedOnScroll(options: {
  rawIdLit: string;
  thresholdLit: string;
  hasMeasuredSizes: boolean;
  shouldThrottle: boolean;
  hasViewportResize: boolean;
  useAutoMeasureCache: boolean;
  batchCtor: string;
  noopExpr: string;
  usesMetrics: boolean;
}): string {
  const {
    rawIdLit,
    thresholdLit,
    hasMeasuredSizes,
    shouldThrottle,
    hasViewportResize,
    useAutoMeasureCache,
    batchCtor,
    noopExpr,
    usesMetrics,
  } = options;
  const param = usesMetrics
    ? "__m: draki_plugin_virtual::VirtualScrollMetrics"
    : "__scroll_offset: f32";
  const nextOff = usesMetrics ? "__m.offset" : "__scroll_offset";
  const nextVp = usesMetrics && hasViewportResize
    ? "__m.viewport"
    : usesMetrics
      ? "if __m.viewport > 0.0_f32 { __m.viewport } else { __draki_vcfg_check.viewport_size }"
      : "__draki_vcfg_check.viewport_size";
  const measuredField = hasMeasuredSizes
    ? "__draki_vcfg_check.measured_sizes.clone()"
    : "std::collections::BTreeMap::new()";
  const endCfgStmt = `let __draki_end_cfg = draki_plugin_virtual::VirtualWindowConfig { scroll_offset: ${nextOff}, viewport_size: ${nextVp}, sticky_indices: Vec::new(), measured_sizes: ${measuredField}, ..__draki_vcfg_check };`;
  const endCheckStmt = `let __draki_end_hit = ${NS}::iced_check_end_reached(${rawIdLit}, &__draki_end_cfg, ${thresholdLit});`;

  if (shouldThrottle) {
    const vpForCheck = usesMetrics && hasViewportResize ? "__m.viewport" : "__draki_prev_vp";
    const cond = emitIcedShouldUpdateExpr(nextOff, vpForCheck, useAutoMeasureCache);
    if (hasViewportResize) {
      return `move |${param}| { ${endCfgStmt} ${endCheckStmt} let __draki_win_hit = ${cond}; if __draki_win_hit && __draki_end_hit { ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport), __draki_on_end(__draki_end_cfg.count)]) } else if __draki_win_hit { ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)]) } else if __draki_end_hit { __draki_on_end(__draki_end_cfg.count) } else { ${noopExpr} } }`;
    }
    return `move |${param}| { ${endCfgStmt} ${endCheckStmt} let __draki_win_hit = ${cond}; if __draki_win_hit && __draki_end_hit { ${batchCtor}(vec![__draki_on_scroll(${nextOff}), __draki_on_end(__draki_end_cfg.count)]) } else if __draki_win_hit { __draki_on_scroll(${nextOff}) } else if __draki_end_hit { __draki_on_end(__draki_end_cfg.count) } else { ${noopExpr} } }`;
  }

  if (hasViewportResize) {
    return `move |${param}| { ${endCfgStmt} ${endCheckStmt} if __draki_end_hit { ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport), __draki_on_end(__draki_end_cfg.count)]) } else { ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)]) } }`;
  }
  return `move |${param}| { ${endCfgStmt} ${endCheckStmt} if __draki_end_hit { ${batchCtor}(vec![__draki_on_scroll(${nextOff}), __draki_on_end(__draki_end_cfg.count)]) } else { __draki_on_scroll(${nextOff}) } }`;
}

function emitIcedLazyEmpty(
  emptyNode: IrNode | undefined,
  itemsExpr: string,
  helpers: EngineEmitHelpers,
): string {
  if (!emptyNode) return "None";
  return `if <[_]>::is_empty(${itemsExpr}) { Some(iced::Element::from(${helpers.emitChild(emptyNode)})) } else { None }`;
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
  const rawIdLit = escapeRustString(spec.id);

  const listHeaderNode =
    kind === "list" && node.props.header?.kind === "node" ? node.props.header.node : undefined;
  const listFooterNode =
    kind === "list" && node.props.footer?.kind === "node" ? node.props.footer.node : undefined;
  const emptyNode = node.props.empty?.kind === "node" ? node.props.empty.node : undefined;
  const hasListExtras = kind === "list" && Boolean(listHeaderNode || listFooterNode || emptyNode);
  const hasGridOrTableEmpty = kind !== "list" && Boolean(emptyNode);

  const buildCallArgs = (
    fnBase: string,
    itemsArg: string,
    cfgArg: string,
    tailArgs: string,
  ): string => {
    if (hasListExtras) {
      const hdr = listHeaderNode ? `Some(iced::Element::from(${helpers.emitChild(listHeaderNode)}))` : "None";
      const ftr = listFooterNode ? `Some(iced::Element::from(${helpers.emitChild(listFooterNode)}))` : "None";
      const emp = emitIcedLazyEmpty(emptyNode, itemsArg, helpers);
      const extrasExpr = `${NS}::IcedVirtualListExtras { header: ${hdr}, footer: ${ftr}, empty: ${emp} }`;
      return `${fnBase}_with_extras(${idArg}, ${itemsArg}, ${cfgArg}, ${extrasExpr}, ${tailArgs})`;
    }
    if (hasGridOrTableEmpty) {
      const emp = emitIcedLazyEmpty(emptyNode, itemsArg, helpers);
      if (kind === "table") {
        const hdr = headerArg ?? "None";
        return `${fnBase}_with_empty(${idArg}, ${hdr}, ${emp}, ${itemsArg}, ${cfgArg}, ${tailArgs})`;
      }
      return `${fnBase}_with_empty(${idArg}, ${itemsArg}, ${cfgArg}, ${emp}, ${tailArgs})`;
    }
    const headerPrefix = headerArg !== undefined ? `${headerArg}, ` : "";
    return `${fnBase}(${idArg}, ${headerPrefix}${itemsArg}, ${cfgArg}, ${tailArgs})`;
  };

  const batchCtor = helpers.isRoutedPage ? "RouteEvent::Batch" : "AppMessage::Batch";
  const noopExpr = helpers.isRoutedPage ? "RouteEvent::Noop" : "AppMessage::Noop";
  const hasViewportResize = node.props.on_viewport_resize !== undefined;
  const autoMeasureDisabled = spec.measureItems === false;
  const hasOnMeasureItem = !autoMeasureDisabled && node.props.on_measure_item !== undefined;
  const useAutoMeasureCache = !hasOnMeasureItem && spec.measureItems === true;
  const hasMeasuredSizes =
    node.props.measured_sizes !== undefined || Boolean(spec.measuredSizes);
  const shouldThrottle = spec.throttleScroll !== false;

  const scrollToIndexExpr = emitScrollToIndexIsizeExpr(node.props.scroll_to_index, helpers);
  const hasScrollToIndex = scrollToIndexExpr !== undefined;
  const onEndReachedCb = emitOnEndReachedCallback(node, helpers);
  const hasEndReached = onEndReachedCb !== undefined;
  const thresholdLit = formatRustUsize(spec.endReachedThreshold ?? 1);
  const syncScrollToIndexStmt = hasScrollToIndex
    ? `if let Some(__draki_idx_off) = ${NS}::iced_sync_scroll_to_index(${rawIdLit}, Some(${scrollToIndexExpr}), ${emitRustScrollAlignment(spec.scrollToAlign)}, &__draki_vcfg) { __draki_vcfg.scroll_offset = __draki_idx_off; }`
    : undefined;
  const needsVcfgBlock = shouldThrottle || hasScrollToIndex || hasEndReached;

  if (hasOnMeasureItem || useAutoMeasureCache) {
    const stmts: string[] = [];
    if (useAutoMeasureCache) {
      stmts.push(`let __draki_vcache_key = ${rawIdLit};`);
    }

    let itemsArg = itemsSlice;
    let cfgArg = cfgExpr;
    if (needsVcfgBlock) {
      stmts.push(`let __draki_vitems = ${itemsSlice};`, `let mut __draki_vcfg = ${cfgExpr};`);
      if (shouldThrottle || hasEndReached) {
        stmts.push(...emitIcedVcfgCheckStmts(hasMeasuredSizes, syncScrollToIndexStmt));
      } else if (syncScrollToIndexStmt) {
        stmts.push("__draki_vcfg.count = __draki_vitems.len();", syncScrollToIndexStmt);
      }
      itemsArg = "__draki_vitems";
      cfgArg = "__draki_vcfg";
    }

    stmts.push(`let __draki_on_scroll = ${onScroll};`);
    if (hasViewportResize) {
      stmts.push(`let __draki_on_vp = ${emitOnViewportResizeCallback(node, helpers)};`);
    }
    if (hasEndReached) {
      stmts.push(`let __draki_on_end = ${onEndReachedCb};`);
    }

    const onScrollArg = hasEndReached
      ? emitIcedEndReachedOnScroll({
          rawIdLit,
          thresholdLit,
          hasMeasuredSizes,
          shouldThrottle,
          hasViewportResize,
          useAutoMeasureCache,
          batchCtor,
          noopExpr,
          usesMetrics: true,
        })
      : shouldThrottle
        ? emitIcedThrottledOnScroll(hasViewportResize, useAutoMeasureCache, batchCtor, noopExpr, true)
        : hasViewportResize
          ? `move |__m: draki_plugin_virtual::VirtualScrollMetrics| ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)])`
          : "move |__m: draki_plugin_virtual::VirtualScrollMetrics| __draki_on_scroll(__m.offset)";

    const onMeasureArg = hasOnMeasureItem
      ? emitIcedOnMeasureItemCallback(node, helpers)!
      : `move |__m: draki_plugin_virtual::VirtualItemMeasurement| { ${NS}::iced_record_item_measurement(__draki_vcache_key, __m); ${noopExpr} }`;

    const call = buildCallArgs(
      `${NS}::virtual_${kind}_auto_measured`,
      itemsArg,
      cfgArg,
      `${onScrollArg}, ${onMeasureArg}, ${renderClosure}`,
    );
    return `{ ${stmts.join(" ")} ${call} }`;
  }

  if (hasViewportResize) {
    const onViewportResize = emitOnViewportResizeCallback(node, helpers);
    if (needsVcfgBlock) {
      const stmts = [
        `let __draki_vitems = ${itemsSlice};`,
        `let mut __draki_vcfg = ${cfgExpr};`,
        ...(shouldThrottle || hasEndReached
          ? emitIcedVcfgCheckStmts(hasMeasuredSizes, syncScrollToIndexStmt)
          : ["__draki_vcfg.count = __draki_vitems.len();", ...(syncScrollToIndexStmt ? [syncScrollToIndexStmt] : [])]),
        `let __draki_on_scroll = ${onScroll};`,
        `let __draki_on_vp = ${onViewportResize};`,
        ...(hasEndReached ? [`let __draki_on_end = ${onEndReachedCb};`] : []),
      ];
      const onScrollArg = hasEndReached
        ? emitIcedEndReachedOnScroll({
            rawIdLit,
            thresholdLit,
            hasMeasuredSizes,
            shouldThrottle,
            hasViewportResize: true,
            useAutoMeasureCache: false,
            batchCtor,
            noopExpr,
            usesMetrics: true,
          })
        : shouldThrottle
          ? emitIcedThrottledOnScroll(true, false, batchCtor, noopExpr, true)
          : `move |__m: draki_plugin_virtual::VirtualScrollMetrics| ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)])`;
      const call = buildCallArgs(
        `${NS}::virtual_${kind}_measured`,
        "__draki_vitems",
        "__draki_vcfg",
        `${onScrollArg}, ${renderClosure}`,
      );
      return `{ ${stmts.join(" ")} ${call} }`;
    }
    const call = buildCallArgs(
      `${NS}::virtual_${kind}_measured`,
      itemsSlice,
      cfgExpr,
      `move |__m: draki_plugin_virtual::VirtualScrollMetrics| ${batchCtor}(vec![__draki_on_scroll(__m.offset), __draki_on_vp(__m.viewport)]), ${renderClosure}`,
    );
    return `{ let __draki_on_scroll = ${onScroll}; let __draki_on_vp = ${onViewportResize}; ${call} }`;
  }

  if (needsVcfgBlock) {
    const stmts = [
      `let __draki_vitems = ${itemsSlice};`,
      `let mut __draki_vcfg = ${cfgExpr};`,
      ...(shouldThrottle || hasEndReached
        ? emitIcedVcfgCheckStmts(hasMeasuredSizes, syncScrollToIndexStmt)
        : ["__draki_vcfg.count = __draki_vitems.len();", ...(syncScrollToIndexStmt ? [syncScrollToIndexStmt] : [])]),
      ...(shouldThrottle || hasEndReached ? [`let __draki_on_scroll = ${onScroll};`] : []),
      ...(hasEndReached ? [`let __draki_on_end = ${onEndReachedCb};`] : []),
    ];
    const onScrollArg = hasEndReached
      ? emitIcedEndReachedOnScroll({
          rawIdLit,
          thresholdLit,
          hasMeasuredSizes,
          shouldThrottle,
          hasViewportResize: false,
          useAutoMeasureCache: false,
          batchCtor,
          noopExpr,
          usesMetrics: false,
        })
      : shouldThrottle
        ? emitIcedThrottledOnScroll(false, false, batchCtor, noopExpr, false)
        : onScroll;
    const call = buildCallArgs(
      `${NS}::virtual_${kind}`,
      "__draki_vitems",
      "__draki_vcfg",
      `${onScrollArg}, ${renderClosure}`,
    );
    return `{ ${stmts.join(" ")} ${call} }`;
  }

  return buildCallArgs(
    `${NS}::virtual_${kind}`,
    itemsSlice,
    cfgExpr,
    `${onScroll}, ${renderClosure}`,
  );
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
