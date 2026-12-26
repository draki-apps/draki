import {
  compareRouteSpecificity,
  formatRoutePattern,
  type AppIrTree,
} from "@draki/core";
import { emitTextChildren } from "../emit.ts";
import { emitBoundaryCallExpr } from "./boundaries_emit.ts";
import {
  emitPluginDispatchUpdateArm,
  emitRouteToPathnameArm,
  emitSegmentMatchCondition,
  findNearestBoundary,
  formatDynamicStatePattern,
  formatUpdateCallArgs,
  type EmittedBoundaries,
  type EmittedSlotMeta,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

export function emitPagesCode(
  tree: AppIrTree,
  slotMeta: readonly EmittedSlotMeta[],
  boundaries: EmittedBoundaries,
  col: RouterEmitCollector,
): void {
  const pagesForMatching = [...tree.pages].sort((a, b) =>
    compareRouteSpecificity(a.segments, b.segments),
  );

  for (const page of pagesForMatching) {
    const { cond, extracts } = emitSegmentMatchCondition(page.segments);
    const ctor =
      page.params.length === 0
        ? `Route::${page.variantName}`
        : `Route::${page.variantName} { ${extracts.join(", ")} }`;
    col.routeMatchBlocks.push(`        if ${cond} {\n            return Some(${ctor});\n        }`);
  }

  for (const page of tree.pages) {
    const unit = emitRoutedUnitViewAndState({
      moduleName: page.moduleName,
      rsPath: page.rsPath,
      contract: page.contract,
      ir: page.ir,
      modeKind: "routed_page",
      appMsgVariant: page.appMsgVariant,
      routeParams: page.params,
      pages: tree.pages,
      col,
    });

    const pageParamsType = page.params.length > 0 ? `${page.variantName}Params` : undefined;
    if (pageParamsType) {
      const fields = page.params.map((p) => `    pub ${p}: &'a str,`).join("\n");
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${pageParamsType}<'a> {`,
          fields,
          "}",
        ].join("\n"),
      );
    }

    col.routeToPathArms.push(emitRouteToPathnameArm(page));

    if (page.params.length === 0) {
      col.routeVariants.push(`    ${page.variantName},`);
      if (unit.hasState) {
        col.pageStateVariants.push(
          `    ${page.variantName}(${unit.stateModName}::${unit.stateType}),`,
        );
        col.fromRouteArms.push(
          `            Route::${page.variantName} => Self::${page.variantName}(${unit.stateModName}::${unit.stateType}::default()),`,
        );
        if (unit.hasMsg) {
          const pluginArm = emitPluginDispatchUpdateArm(page.appMsgVariant, unit);
          if (pluginArm) col.updateArms.push(pluginArm);
          const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
          const bodyLines =
            tree.pages.length === 1
              ? [
                  `                let PageState::${page.variantName}(state) = &mut self.page;`,
                  `                state.update(${uArgs}).into_app_task(AppMessage::${page.appMsgVariant})`,
                ]
              : [
                  `                if let PageState::${page.variantName}(state) = &mut self.page {`,
                  `                    state.update(${uArgs}).into_app_task(AppMessage::${page.appMsgVariant})`,
                  "                } else {",
                  "                    iced::Task::none()",
                  "                }",
                ];
          col.updateArms.push(
            [
              `            AppMessage::${page.appMsgVariant}(msg) => {`,
              ...bodyLines,
              "            }",
            ].join("\n"),
          );
          if (unit.hasOnMount) {
            col.pageMountArms.push(
              `            Self::${page.variantName}(state) => state.on_mount().into_app_task(AppMessage::${page.appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${page.variantName},`);
        col.fromRouteArms.push(
          `            Route::${page.variantName} => Self::${page.variantName},`,
        );
      }
    } else {
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      const clones = page.params.map((p) => `${p}.clone()`).join(", ");
      const paramAssigns = page.params.map((p) => `${p}: ${p}.clone()`).join(", ");

      col.routeVariants.push(`    ${page.variantName} { ${fields} },`);
      if (unit.hasState) {
        const stateInit = unit.hasNewConstructor
          ? `${unit.stateModName}::${unit.stateType}::new(${clones})`
          : `${unit.stateModName}::${unit.stateType}::default()`;
        col.pageStateVariants.push(
          `    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`,
        );
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${bindings} } => Self::${page.variantName} { state: ${stateInit}, ${paramAssigns} },`,
        );
        if (unit.hasMsg) {
          const pluginArm = emitPluginDispatchUpdateArm(page.appMsgVariant, unit);
          if (pluginArm) col.updateArms.push(pluginArm);
          const uPat = formatDynamicStatePattern(page.params, unit.updateParams);
          const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
          const bodyLines =
            tree.pages.length === 1
              ? [
                  `                let PageState::${page.variantName} ${uPat} = &mut self.page;`,
                  `                state.update(${uArgs}).into_app_task(AppMessage::${page.appMsgVariant})`,
                ]
              : [
                  `                if let PageState::${page.variantName} ${uPat} = &mut self.page {`,
                  `                    state.update(${uArgs}).into_app_task(AppMessage::${page.appMsgVariant})`,
                  "                } else {",
                  "                    iced::Task::none()",
                  "                }",
                ];
          col.updateArms.push(
            [
              `            AppMessage::${page.appMsgVariant}(msg) => {`,
              ...bodyLines,
              "            }",
            ].join("\n"),
          );
          if (unit.hasOnMount) {
            const mPat = formatDynamicStatePattern(page.params, []);
            col.pageMountArms.push(
              `            Self::${page.variantName} ${mPat} => state.on_mount().into_app_task(AppMessage::${page.appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${page.variantName} { ${fields} },`);
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${bindings} } => Self::${page.variantName} { ${paramAssigns} },`,
        );
      }
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${page.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
    }

    const msgType = unit.hasMsg ? `${unit.msgModName}::${unit.messageType}` : "()";
    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &'a ${unit.stateModName}::${unit.stateType},`);
    if (pageParamsType) fnParams.push(`    params: ${pageParamsType}<'a>,`);
    fnParams.push("    router: &'a Router,", "    theme_mode: ThemeContext,", "    anim: AnimClock,");
    if (col.devtools) {
      fnParams.push("    devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub,");
    }

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
        col.devtools
          ? "#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]"
          : "#[allow(clippy::unnecessary_cast)]",
        `fn ${page.viewFnName}<'a>(`,
        ...fnParams,
        `) -> iced::Element<'a, RouteEvent<${msgType}>> {`,
        ...unit.hoistPool.emitLetStatements("    "),
        `    (${unit.body}).into()`,
        "}",
      ].join("\n"),
    );

    const mapClosure = unit.hasMsg
      ? `|event| match event { RouteEvent::Local(msg) => AppMessage::${page.appMsgVariant}(msg), RouteEvent::Router(router_msg) => AppMessage::Router(router_msg), RouteEvent::Theme(theme_msg) => AppMessage::Theme(theme_msg), RouteEvent::Noop => AppMessage::Noop }`
      : `|event| match event { RouteEvent::Local(()) => unreachable!(), RouteEvent::Router(router_msg) => AppMessage::Router(router_msg), RouteEvent::Theme(theme_msg) => AppMessage::Theme(theme_msg), RouteEvent::Noop => AppMessage::Noop }`;

    const pageCallArgs: string[] = [];
    if (unit.hasState) pageCallArgs.push("state");
    if (pageParamsType) {
      pageCallArgs.push(
        `${pageParamsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }`,
      );
    }
    pageCallArgs.push("router", "theme_ctx", "anim");
    if (col.devtools) pageCallArgs.push("devtools_hub");

    let wrapExpr = `${page.viewFnName}(${pageCallArgs.join(", ")}).map(${mapClosure})`;

    const nearestError = findNearestBoundary(page, tree.errorEntries ?? []);
    const nearestLoading = findNearestBoundary(page, tree.loadingEntries ?? []);
    const errorMeta = nearestError ? boundaries.errorByEntry.get(nearestError) : undefined;
    const loadingMeta = nearestLoading ? boundaries.loadingByEntry.get(nearestLoading) : undefined;

    if (errorMeta && loadingMeta) {
      const errCall = emitBoundaryCallExpr(errorMeta, col, "owned");
      const loadCall = emitBoundaryCallExpr(loadingMeta, col, "owned");
      wrapExpr = `if router.error().is_some() { ${errCall} } else if router.is_loading() { ${loadCall} } else { ${wrapExpr} }`;
    } else if (errorMeta) {
      const errCall = emitBoundaryCallExpr(errorMeta, col, "owned");
      wrapExpr = `if router.error().is_some() { ${errCall} } else { ${wrapExpr} }`;
    } else if (loadingMeta) {
      const loadCall = emitBoundaryCallExpr(loadingMeta, col, "owned");
      wrapExpr = `if router.is_loading() { ${loadCall} } else { ${wrapExpr} }`;
    }

    let pageTreeHasContinuousAnim = unit.anim.hasContinuousAnim;
    for (let i = page.layoutIndices.length - 1; i >= 0; i--) {
      const layoutIdx = page.layoutIndices[i]!;
      const layout = tree.layouts[layoutIdx]!;
      if (col.layoutHasContinuousAnim[layoutIdx]) pageTreeHasContinuousAnim = true;
      const callArgs: string[] = [];
      if (col.layoutHasState[layoutIdx]) callArgs.push(`&layouts.${layout.fieldName}`);
      if (layout.params.length > 0) {
        callArgs.push(
          `${layout.appMsgVariant}Params { ${layout.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }`,
        );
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

    let pat: string;
    let animPat: string;
    if (!unit.hasState && page.params.length === 0) {
      pat = `PageState::${page.variantName}`;
      animPat = pat;
    } else if (!unit.hasState) {
      pat = `PageState::${page.variantName} { ${page.params.join(", ")} }`;
      animPat = `PageState::${page.variantName} { .. }`;
    } else if (page.params.length === 0) {
      pat = `PageState::${page.variantName}(state)`;
      animPat = `PageState::${page.variantName}(_)`;
    } else {
      pat = `PageState::${page.variantName} { state, ${page.params.join(", ")} }`;
      animPat = `PageState::${page.variantName} { .. }`;
    }

    if (pageTreeHasContinuousAnim) col.animatedPagePatterns.push(animPat);
    col.viewArms.push(`            ${pat} => ${wrapExpr},`);

    if (col.hasAnyShortcuts) {
      const armBody: string[] = [];
      if (pageParamsType && unit.shortcutCheckLines.length > 0) {
        armBody.push(
          `                let params = ${pageParamsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} };`,
        );
      }
      armBody.push(...unit.shortcutCheckLines);
      // Active parallel slots & layouts from innermost to outermost.
      for (let i = page.layoutIndices.length - 1; i >= 0; i--) {
        const layoutIdx = page.layoutIndices[i]!;
        const layout = tree.layouts[layoutIdx]!;
        for (const slotIdx of layout.parallelSlotIndices) {
          const sm = slotMeta[slotIdx]!;
          if (sm.shortcutMatcherFnName) {
            armBody.push(
              `                if let Some(msg) = ${sm.shortcutMatcherFnName}(&self.slots.${sm.fieldName}, router, theme_mode, event, input_focused) { return Some(msg); }`,
            );
          }
        }
        const layoutHelper = col.layoutShortcutHelpers[layoutIdx];
        if (layoutHelper) {
          armBody.push(
            `                if let Some(msg) = self.${layoutHelper}(event, input_focused) { return Some(msg); }`,
          );
        }
      }
      if (armBody.length > 0) {
        const matchPat = unit.shortcutCheckLines.length > 0 ? pat : animPat;
        col.shortcutMatchArms.push(
          [`            ${matchPat} => {`, ...armBody, "            }"].join("\n"),
        );
      }

      if (col.trackShortcutInputs) {
        const staticIds: string[] = [...unit.inputIds];
        const slotIdExprs: string[] = [];
        for (let i = page.layoutIndices.length - 1; i >= 0; i--) {
          const layoutIdx = page.layoutIndices[i]!;
          const layout = tree.layouts[layoutIdx]!;
          for (const id of col.layoutInputIds[layoutIdx] ?? []) {
            if (!staticIds.includes(id)) staticIds.push(id);
          }
          for (const slotIdx of layout.parallelSlotIndices) {
            const sm = slotMeta[slotIdx]!;
            if (sm.inputIdsFnName) {
              slotIdExprs.push(
                `                ids.extend_from_slice(${sm.inputIdsFnName}(&self.slots.${sm.fieldName}));`,
              );
            }
          }
        }
        if (staticIds.length > 0 || slotIdExprs.length > 0) {
          const initVec =
            staticIds.length > 0
              ? `vec![${staticIds.map((id) => JSON.stringify(id)).join(", ")}]`
              : "Vec::new()";
          if (slotIdExprs.length === 0) {
            col.shortcutInputIdArms.push(`            ${animPat} => ${initVec},`);
          } else {
            col.shortcutInputIdArms.push(
              [
                `            ${animPat} => {`,
                `                let mut ids = ${initVec};`,
                ...slotIdExprs,
                "                ids",
                "            }",
              ].join("\n"),
            );
          }
        }
      }
    }

    if (col.devtools) {
      const routeEntry = col.devtoolsRoutes?.get(page.variantName);
      const pattern = routeEntry?.pattern ?? formatRoutePattern(page.segments);
      const layoutIds = routeEntry?.layoutIds ?? [];
      const slots = routeEntry?.slots ?? [];
      const emitStrVec = (items: readonly string[]): string =>
        items.length === 0
          ? "Vec::new()"
          : `vec![${items.map((s) => `${JSON.stringify(s)}.to_string()`).join(", ")}]`;
      col.devtoolsRouteMetaArms.push(
        `            ${animPat} => (Some(${JSON.stringify(pattern)}.to_string()), ${emitStrVec(layoutIds)}, ${emitStrVec(slots)}),`,
      );
    }

    if (page.ir.window_title && page.ir.window_title.length > 0) {
      const titleRaw = emitTextChildren(page.ir.window_title, "Text", {
        ...(unit.isCombined ? { dataReceiver: "state.data", uiReceiver: "state.ui" } : {}),
        mode: { kind: "routed_page", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      const titleStrExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
      const paramBind = pageParamsType
        ? `let params = ${pageParamsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }; `
        : "";
      col.titleArms.push(`            ${pat} => { ${paramBind}${titleStrExpr} }`);
    }
  }
}
