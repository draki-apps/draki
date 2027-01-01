import {
  compareRouteSpecificity,
  formatRoutePattern,
  type AppIrTree,
} from "@draki/core";
import { emitTextChildren } from "../emit.ts";
import { assertIdent } from "../emit/primitives.ts";
import { emitBoundaryCallExpr } from "./boundaries_emit.ts";
import {
  emitPluginDispatchUpdateArm,
  emitRouteToPathnameArm,
  emitSegmentMatchCondition,
  finalizeRoutedUnitViewBody,
  findNearestBoundary,
  formatDynamicStatePattern,
  formatUpdateCallArgs,
  paramLocalIdent,
  stateVariantParamField,
  type EmittedBoundaries,
  type EmittedSlotMeta,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

function formatOwnedParamFields(params: readonly string[]): string {
  return params
    .map((p) => `${assertIdent(p, "route param")}: ${paramLocalIdent(p)}.as_str()`)
    .join(", ");
}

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
      const fields = page.params
        .map((p) => `    pub ${assertIdent(p, "route param")}: &'a str,`)
        .join("\n");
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
              `            AppMessage::${page.appMsgVariant}(__draki_msg) => {`,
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
      const routeFields = page.params
        .map((p) => `${assertIdent(p, "route param")}: String`)
        .join(", ");
      const routeBindings = page.params
        .map((p) => `${assertIdent(p, "route param")}: ${paramLocalIdent(p)}`)
        .join(", ");
      const stateFields = page.params
        .map((p) => `${stateVariantParamField(p, unit.hasState)}: String`)
        .join(", ");
      const clones = page.params.map((p) => `${paramLocalIdent(p)}.clone()`).join(", ");
      const paramAssigns = page.params
        .map((p) => `${stateVariantParamField(p, unit.hasState)}: ${paramLocalIdent(p)}.clone()`)
        .join(", ");

      col.routeVariants.push(`    ${page.variantName} { ${routeFields} },`);
      if (unit.hasState) {
        const stateInit = unit.hasNewConstructor
          ? `${unit.stateModName}::${unit.stateType}::new(${clones})`
          : `${unit.stateModName}::${unit.stateType}::default()`;
        col.pageStateVariants.push(
          `    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${stateFields} },`,
        );
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${routeBindings} } => Self::${page.variantName} { state: ${stateInit}, ${paramAssigns} },`,
        );
        if (unit.hasMsg) {
          const pluginArm = emitPluginDispatchUpdateArm(page.appMsgVariant, unit);
          if (pluginArm) col.updateArms.push(pluginArm);
          const uPat = formatDynamicStatePattern(page.params, unit.updateParams, true);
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
              `            AppMessage::${page.appMsgVariant}(__draki_msg) => {`,
              ...bodyLines,
              "            }",
            ].join("\n"),
          );
          if (unit.hasOnMount) {
            const mPat = formatDynamicStatePattern(page.params, [], true);
            col.pageMountArms.push(
              `            Self::${page.variantName} ${mPat} => state.on_mount().into_app_task(AppMessage::${page.appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${page.variantName} { ${stateFields} },`);
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${routeBindings} } => Self::${page.variantName} { ${paramAssigns} },`,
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
      fnParams.push(
        "    devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub,",
        "    devtools_active: bool,",
      );
    }
    if (col.hasAnyMarkdownSource) {
      fnParams.push("    markdown_cache: &'a __DrakiMarkdownCache,");
    }
    const returnType = `iced::Element<'a, RouteEvent<${msgType}>>`;
    const viewBody = finalizeRoutedUnitViewBody(unit, fnParams, returnType, col);

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::too_many_arguments, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast, clippy::useless_conversion)]",
        `fn ${page.viewFnName}<'a>(`,
        ...fnParams,
        `) -> ${returnType} {`,
        ...unit.hoistPool.emitLetStatements("    "),
        `    (${viewBody}).into()`,
        "}",
      ].join("\n"),
    );

    const mapClosure = unit.hasMsg
      ? `|event| event.into_app_message(AppMessage::${page.appMsgVariant})`
      : "|event| event.into_app_message(|()| unreachable!())";

    const pageCallArgs: string[] = [];
    if (unit.hasState) pageCallArgs.push("state");
    if (pageParamsType) {
      pageCallArgs.push(`${pageParamsType} { ${formatOwnedParamFields(page.params)} }`);
    }
    pageCallArgs.push("router", "theme_ctx", "anim");
    if (col.devtools) pageCallArgs.push("devtools_hub", "devtools_active");
    if (col.hasAnyMarkdownSource) pageCallArgs.push("markdown_cache");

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
          `${layout.appMsgVariant}Params { ${formatOwnedParamFields(layout.params)} }`,
        );
      }
      callArgs.push("router", "theme_ctx", "anim");
      if (col.devtools) callArgs.push("devtools_hub", "devtools_active");
      if (col.hasAnyMarkdownSource) callArgs.push("markdown_cache");
      callArgs.push(wrapExpr);
      for (const slotIdx of layout.parallelSlotIndices) {
        const sm = slotMeta[slotIdx]!;
        const slotArgs = [`&slots.${sm.fieldName}`, "router", "theme_ctx", "anim"];
        if (col.devtools) slotArgs.push("devtools_hub", "devtools_active");
        if (col.hasAnyMarkdownSource) slotArgs.push("markdown_cache");
        callArgs.push(`${sm.renderFnName}(${slotArgs.join(", ")})`);
      }
      wrapExpr = `${layout.viewFnName}(${callArgs.join(", ")})`;
    }

    const patParamBindings = page.params
      .map((p) => `${stateVariantParamField(p, unit.hasState)}: ${paramLocalIdent(p)}`)
      .join(", ");
    let pat: string;
    let animPat: string;
    if (!unit.hasState && page.params.length === 0) {
      pat = `PageState::${page.variantName}`;
      animPat = pat;
    } else if (!unit.hasState) {
      pat = `PageState::${page.variantName} { ${patParamBindings} }`;
      animPat = `PageState::${page.variantName} { .. }`;
    } else if (page.params.length === 0) {
      pat = `PageState::${page.variantName}(state)`;
      animPat = `PageState::${page.variantName}(_)`;
    } else {
      pat = `PageState::${page.variantName} { state, ${patParamBindings} }`;
      animPat = `PageState::${page.variantName} { .. }`;
    }

    if (pageTreeHasContinuousAnim) col.animatedPagePatterns.push(animPat);
    col.viewArms.push(`            ${pat} => ${wrapExpr},`);

    if (col.hasAnyShortcuts) {
      const armBody: string[] = [];
      let needsPageParams = false;

      const reindent = (lines: readonly string[], indent: string): string[] =>
        lines.map((line) => {
          const stripped = line.startsWith("                ") ? line.slice(16) : line.trimStart();
          return `${indent}${stripped}`;
        });

      const emitBoundaryChecks = (
        meta: typeof errorMeta,
        indent: string,
      ): string[] => {
        if (!meta || meta.shortcutCheckLines.length === 0) return [];
        const lines: string[] = [];
        if (meta.hasState) {
          lines.push(`${indent}let state = &self.boundaries.${meta.entry.fieldName};`);
        }
        if (meta.paramsType) {
          needsPageParams = true;
          lines.push(
            `${indent}let params = ${meta.paramsType} { ${formatOwnedParamFields(meta.entry.params)} };`,
          );
        }
        lines.push(...reindent(meta.shortcutCheckLines, indent));
        return lines;
      };

      const emitPageOwnChecks = (indent: string): string[] => {
        if (unit.shortcutCheckLines.length === 0) return [];
        const lines: string[] = [];
        if (pageParamsType) {
          lines.push(
            `${indent}let params = ${pageParamsType} { ${formatOwnedParamFields(page.params)} };`,
          );
        }
        lines.push(...reindent(unit.shortcutCheckLines, indent));
        return lines;
      };

      const hasErrorShortcuts = Boolean(errorMeta && errorMeta.shortcutCheckLines.length > 0);
      const hasLoadingShortcuts = Boolean(loadingMeta && loadingMeta.shortcutCheckLines.length > 0);
      const hasPageShortcuts = unit.shortcutCheckLines.length > 0;

      // Mirror render_surface precedence: error boundary > loading boundary > page.
      // When an error or loading boundary is active, hidden page shortcuts MUST NOT fire.
      const guardPrefix =
        errorMeta && !hasErrorShortcuts ? "router.error().is_none()" : undefined;
      const withGuard = (cond?: string): string | undefined =>
        guardPrefix && cond ? `${guardPrefix} && ${cond}` : (guardPrefix ?? cond);

      const branches: Array<{ cond?: string; build: (indent: string) => string[] }> = [];
      if (hasErrorShortcuts) {
        branches.push({
          cond: "router.error().is_some()",
          build: (indent) => emitBoundaryChecks(errorMeta, indent),
        });
      }
      if (hasLoadingShortcuts) {
        branches.push({
          cond: withGuard("router.is_loading()"),
          build: (indent) => emitBoundaryChecks(loadingMeta, indent),
        });
      }
      if (hasPageShortcuts) {
        const pageCond = loadingMeta
          ? hasLoadingShortcuts
            ? guardPrefix
            : withGuard("!router.is_loading()")
          : guardPrefix;
        branches.push({
          cond: pageCond,
          build: (indent) => emitPageOwnChecks(indent),
        });
      }

      if (branches.length === 1 && !branches[0]!.cond) {
        armBody.push(...branches[0]!.build("                "));
      } else if (branches.length > 0) {
        for (let idx = 0; idx < branches.length; idx++) {
          const branch = branches[idx]!;
          if (idx === 0) {
            armBody.push(`                if ${branch.cond} {`);
          } else if (branch.cond) {
            armBody.push(`                } else if ${branch.cond} {`);
          } else {
            armBody.push("                } else {");
          }
          armBody.push(...branch.build("                    "));
        }
        armBody.push("                }");
      }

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
          if (layout.params.length > 0) {
            needsPageParams = true;
            const layoutParamsExpr = `${layout.appMsgVariant}Params { ${formatOwnedParamFields(layout.params)} }`;
            armBody.push(
              `                if let Some(msg) = self.${layoutHelper}(${layoutParamsExpr}, event, input_focused) { return Some(msg); }`,
            );
          } else {
            armBody.push(
              `                if let Some(msg) = self.${layoutHelper}(event, input_focused) { return Some(msg); }`,
            );
          }
        }
      }
      if (armBody.length > 0) {
        const matchPat = hasPageShortcuts || needsPageParams ? pat : animPat;
        col.shortcutMatchArms.push(
          [`            ${matchPat} => {`, ...armBody, "            }"].join("\n"),
        );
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
        ...(page.contract ? { contract: page.contract } : {}),
        mode: { kind: "routed_page", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      const titleStrExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
      const paramBind = pageParamsType
        ? `let params = ${pageParamsType} { ${formatOwnedParamFields(page.params)} }; `
        : "";
      col.titleArms.push(`            ${pat} => { ${paramBind}${titleStrExpr} }`);
    }
  }
}
