import {
  StaticEvalError,
  comparePrefixSpecificity,
  type AppIrTree,
  type RouteBoundaryEntry,
} from "@draki/core";
import {
  emitPluginDispatchUpdateArm,
  emitPrefixMatchCondition,
  formatUpdateCallArgs,
  type EmittedBoundaries,
  type EmittedBoundaryMeta,
  type EmittedSlotMeta,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

function emitBoundaryUnit(
  entry: RouteBoundaryEntry,
  tree: AppIrTree,
  col: RouterEmitCollector,
): EmittedBoundaryMeta {
  if (entry.contract?.methods.some((m) => m.kind === "constructor" && m.params.length > 0)) {
    throw new StaticEvalError(
      `Route boundary contract "${entry.rsPath}" cannot define a parameterized constructor new(...); boundary states must implement Default.`,
    );
  }
  const unit = emitRoutedUnitViewAndState({
    moduleName: entry.moduleName,
    rsPath: entry.rsPath,
    contract: entry.contract,
    ir: entry.ir,
    modeKind: "routed_page",
    routeParams: entry.params,
    pages: tree.pages,
    col,
  });
  if (unit.updateParams.length > 0) {
    throw new StaticEvalError(
      `Route boundary "${entry.tsxPath}" cannot bind route params (${unit.updateParams.join(", ")}) inside stateful effects; move parameterized stateful effects into page.tsx or read params directly in JSX.`,
    );
  }

  const paramsType = entry.params.length > 0 ? `${entry.appMsgVariant}Params` : undefined;
  if (paramsType) {
    const fields = entry.params.map((p) => `    pub ${p}: &'a str,`).join("\n");
    col.paramsStructs.push(
      [
        "#[derive(Debug, Clone, Copy)]",
        "#[allow(dead_code)]",
        `pub struct ${paramsType}<'a> {`,
        fields,
        "}",
      ].join("\n"),
    );
  }

  if (unit.hasState) {
    col.boundaryStateFields.push(
      `    pub ${entry.fieldName}: ${unit.stateModName}::${unit.stateType},`,
    );
  }

  if (unit.hasMsg) {
    col.appMsgVariants.push(
      `    ${entry.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
    );
    if (unit.hasState) {
      const pluginArm = emitPluginDispatchUpdateArm(entry.appMsgVariant, unit);
      if (pluginArm) col.updateArms.push(pluginArm);
      const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
      col.updateArms.push(
        `            AppMessage::${entry.appMsgVariant}(msg) => self.boundaries.${entry.fieldName}.update(${uArgs}).into_app_task(AppMessage::${entry.appMsgVariant}),`,
      );
      if (unit.hasOnMount) {
        col.boundaryMountExprs.push(
          `self.${entry.fieldName}.on_mount().into_app_task(AppMessage::${entry.appMsgVariant})`,
        );
      }
    } else {
      col.updateArms.push(
        `            AppMessage::${entry.appMsgVariant}(_) => iced::Task::none(),`,
      );
    }
  }

  const msgType = unit.hasMsg
    ? `${unit.msgModName}::${unit.messageType}`
    : "std::convert::Infallible";
  const fnParams: string[] = [];
  if (unit.hasState) fnParams.push(`    state: &'a ${unit.stateModName}::${unit.stateType},`);
  if (paramsType) fnParams.push(`    params: ${paramsType}<'a>,`);
  fnParams.push("    router: &'a Router,", "    theme_mode: ThemeContext,", "    anim: AnimClock,");
  if (col.devtools) {
    fnParams.push("    devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub,");
  }

  col.viewFns.push(
    [
      "#[allow(dead_code, unused_variables, clippy::needless_borrows_for_generic_args)]",
      col.devtools
        ? "#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]"
        : "#[allow(clippy::unnecessary_cast)]",
      `fn ${entry.viewFnName}<'a>(`,
      ...fnParams,
      `) -> iced::Element<'a, RouteEvent<${msgType}>> {`,
      ...unit.hoistPool.emitLetStatements("    "),
      `    (${unit.body}).into()`,
      "}",
    ].join("\n"),
  );

  return {
    entry,
    hasState: unit.hasState,
    hasMsg: unit.hasMsg,
    hasContinuousAnim: unit.anim.hasContinuousAnim,
    paramsType,
  };
}

export function emitBoundaryCallExpr(
  meta: EmittedBoundaryMeta,
  col: RouterEmitCollector,
  paramRefMode: "owned" | "borrowed",
): string {
  const { entry, hasState, hasMsg, paramsType } = meta;
  const callArgs: string[] = [];
  if (hasState) callArgs.push(`&boundaries.${entry.fieldName}`);
  if (paramsType) {
    const fields = entry.params
      .map((p) => (paramRefMode === "owned" ? `${p}: ${p}.as_str()` : p))
      .join(", ");
    callArgs.push(`${paramsType} { ${fields} }`);
  }
  callArgs.push("router", "theme_ctx", "anim");
  if (col.devtools) callArgs.push("devtools_hub");

  const mapClosure = hasMsg
    ? `|event| match event { RouteEvent::Local(msg) => AppMessage::${entry.appMsgVariant}(msg), RouteEvent::Router(router_msg) => AppMessage::Router(router_msg), RouteEvent::Theme(theme_msg) => AppMessage::Theme(theme_msg), RouteEvent::Noop => AppMessage::Noop }`
    : `|event| match event { RouteEvent::Local(never) => match never {}, RouteEvent::Router(router_msg) => AppMessage::Router(router_msg), RouteEvent::Theme(theme_msg) => AppMessage::Theme(theme_msg), RouteEvent::Noop => AppMessage::Noop }`;

  return `${entry.viewFnName}(${callArgs.join(", ")}).map(${mapClosure})`;
}

function wrapInLayouts(
  innerExpr: string,
  layoutIndices: readonly number[],
  tree: AppIrTree,
  slotMeta: readonly EmittedSlotMeta[],
  col: RouterEmitCollector,
  paramRefMode: "owned" | "borrowed",
): string {
  let wrapExpr = innerExpr;
  for (let i = layoutIndices.length - 1; i >= 0; i--) {
    const layoutIdx = layoutIndices[i]!;
    const layout = tree.layouts[layoutIdx]!;
    const callArgs: string[] = [];
    if (col.layoutHasState[layoutIdx]) callArgs.push(`&layouts.${layout.fieldName}`);
    if (layout.params.length > 0) {
      const fields = layout.params
        .map((p) => (paramRefMode === "owned" ? `${p}: ${p}.as_str()` : p))
        .join(", ");
      callArgs.push(`${layout.appMsgVariant}Params { ${fields} }`);
    }
    callArgs.push("router", "theme_ctx", "anim");
    if (col.devtools) callArgs.push("devtools_hub");
    callArgs.push(wrapExpr);
    for (const slotIdx of layout.parallelSlotIndices) {
      const sm = slotMeta[slotIdx]!;
      const slotRenderArgs = col.devtools
        ? `&slots.${sm.fieldName}, router, theme_ctx, anim, devtools_hub`
        : `&slots.${sm.fieldName}, router, theme_ctx, anim`;
      callArgs.push(`${sm.renderFnName}(${slotRenderArgs})`);
    }
    wrapExpr = `${layout.viewFnName}(${callArgs.join(", ")})`;
  }
  return wrapExpr;
}

export function emitBoundariesCode(
  tree: AppIrTree,
  slotMeta: readonly EmittedSlotMeta[],
  col: RouterEmitCollector,
): EmittedBoundaries {
  const notFoundEntries = tree.notFoundEntries ?? [];
  const loadingEntries = tree.loadingEntries ?? [];
  const errorEntries = tree.errorEntries ?? [];

  const notFoundMetas = notFoundEntries.map((entry) => emitBoundaryUnit(entry, tree, col));
  const loadingByEntry = new Map<RouteBoundaryEntry, EmittedBoundaryMeta>();
  for (const entry of loadingEntries) {
    loadingByEntry.set(entry, emitBoundaryUnit(entry, tree, col));
  }
  const errorByEntry = new Map<RouteBoundaryEntry, EmittedBoundaryMeta>();
  for (const entry of errorEntries) {
    errorByEntry.set(entry, emitBoundaryUnit(entry, tree, col));
  }

  const sortedNotFounds = [...notFoundMetas].sort((a, b) => {
    const specDiff = comparePrefixSpecificity(a.entry.segments, b.entry.segments);
    if (specDiff !== 0) return specDiff;
    const aFsLen = a.entry.fsSegments ? a.entry.fsSegments.length : a.entry.segments.length;
    const bFsLen = b.entry.fsSegments ? b.entry.fsSegments.length : b.entry.segments.length;
    return aFsLen - bFsLen;
  });

  const scopedNotFounds = sortedNotFounds.filter((m) => m.entry.segments.length > 0);
  const rootNotFound = sortedNotFounds.find((m) => m.entry.segments.length === 0);

  const notFoundRenderBody: string[] = [];
  if (scopedNotFounds.length > 0) {
    notFoundRenderBody.push(
      "        let trimmed = router.pathname().trim_matches('/');",
      "        let segments: Vec<&str> = if trimmed.is_empty() {",
      "            Vec::new()",
      "        } else {",
      "            trimmed.split('/').collect()",
      "        };",
    );
    for (const meta of scopedNotFounds) {
      const { cond, paramBindings } = emitPrefixMatchCondition(meta.entry.segments);
      const innerExpr = emitBoundaryCallExpr(meta, col, "borrowed");
      const wrapped = wrapInLayouts(
        innerExpr,
        meta.entry.layoutIndices,
        tree,
        slotMeta,
        col,
        "borrowed",
      );
      if (cond) {
        notFoundRenderBody.push(`        if ${cond} {`);
        for (const b of paramBindings) {
          notFoundRenderBody.push(`            ${b}`);
        }
        notFoundRenderBody.push(`            return ${wrapped};`);
        notFoundRenderBody.push("        }");
      } else {
        for (const b of paramBindings) {
          notFoundRenderBody.push(`        ${b}`);
        }
        notFoundRenderBody.push(`        return ${wrapped};`);
      }
    }
  }

  if (rootNotFound) {
    const innerExpr = emitBoundaryCallExpr(rootNotFound, col, "borrowed");
    const wrapped = wrapInLayouts(
      innerExpr,
      rootNotFound.entry.layoutIndices,
      tree,
      slotMeta,
      col,
      "borrowed",
    );
    notFoundRenderBody.push(`        ${wrapped}`);
  } else {
    const builtIn404 = [
      "iced::widget::container(",
      "            iced::widget::column![",
      '                iced::widget::text("404 — Page Not Found").size(24),',
      '                iced::widget::text(format!("No route matches \\"{}\\"", router.pathname())).size(14),',
      "            ]",
      "            .spacing(8),",
      "        )",
      "        .padding(24)",
      "        .width(iced::Length::Fill)",
      "        .height(iced::Length::Fill)",
      "        .into()",
    ].join("\n");
    const rootLayoutIdx = tree.layouts.findIndex((l) =>
      l.fsSegments ? l.fsSegments.length === 0 : l.segments.length === 0,
    );
    if (rootLayoutIdx >= 0) {
      notFoundRenderBody.push(`        let __not_found: iced::Element<'a, AppMessage> = ${builtIn404};`);
      const wrapped = wrapInLayouts("__not_found", [rootLayoutIdx], tree, slotMeta, col, "borrowed");
      notFoundRenderBody.push(`        ${wrapped}`);
    } else {
      notFoundRenderBody.push(`        ${builtIn404}`);
    }
  }

  return {
    loadingByEntry,
    errorByEntry,
    notFoundRenderBody,
    hasAnimatedNotFound: notFoundMetas.some((m) => m.hasContinuousAnim),
    hasAnimatedLoading: [...loadingByEntry.values()].some((m) => m.hasContinuousAnim),
    hasAnimatedError: [...errorByEntry.values()].some((m) => m.hasContinuousAnim),
  };
}
