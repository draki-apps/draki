import { StaticEvalError, type AppIrTree } from "@draki/core";
import { emitTextChildren, shouldBoxStateUnit } from "../emit.ts";
import { assertIdent } from "../emit/primitives.ts";
import {
  emitPluginDispatchUpdateArm,
  emitPrefixMatchCondition,
  formatUpdateCallArgs,
  paramLocalIdent,
  sortScopedNotFoundEntries,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

function buildRouteParamPattern(
  page: AppIrTree["pages"][number],
  neededParams: readonly string[],
): string {
  const fields = neededParams
    .map((p) => `${assertIdent(p, "route param")}: ${paramLocalIdent(p)}`)
    .join(", ");
  const hasExtra = page.params.length > neededParams.length;
  return `Route::${page.variantName} { ${fields}${hasExtra ? ", .." : ""} }`;
}

function formatParamTupleType(count: number): string {
  return count === 1 ? "(String,)" : `(${Array.from({ length: count }, () => "String").join(", ")})`;
}

function formatParamTupleExpr(exprs: readonly string[]): string {
  return exprs.length === 1 ? `(${exprs[0]!},)` : `(${exprs.join(", ")})`;
}

export function emitLayoutsCode(tree: AppIrTree, col: RouterEmitCollector): void {
  const scopedNotFounds = sortScopedNotFoundEntries(tree.notFoundEntries ?? []);
  const layoutIsDynamicState = (col.layoutIsDynamicState ??= []);

  for (let layoutIdx = 0; layoutIdx < tree.layouts.length; layoutIdx++) {
    const layout = tree.layouts[layoutIdx]!;
    const unit = emitRoutedUnitViewAndState({
      moduleName: layout.moduleName,
      rsPath: layout.rsPath,
      contract: layout.contract,
      ir: layout.ir,
      modeKind: "routed_layout",
      appMsgVariant: layout.appMsgVariant,
      routeParams: layout.params,
      hasParams: layout.params.length > 0,
      pages: tree.pages,
      col,
    });
    col.layoutHasContinuousAnim.push(unit.anim.hasContinuousAnim);

    const layoutParamsType =
      layout.params.length > 0 ? `${layout.appMsgVariant}Params` : undefined;
    if (layoutParamsType) {
      const fields = layout.params
        .map((p) => `    pub ${assertIdent(p, "route param")}: &'a str,`)
        .join("\n");
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${layoutParamsType}<'a> {`,
          fields,
          "}",
        ].join("\n"),
      );
    }

    const matchingPages = tree.pages.filter((p) => p.layoutIndices.includes(layoutIdx));
    const allPagesMatch = matchingPages.length === tree.pages.length;
    let lastMatchingNfIdx = -1;
    for (let i = 0; i < scopedNotFounds.length; i++) {
      if (scopedNotFounds[i]!.layoutIndices.includes(layoutIdx)) {
        lastMatchingNfIdx = i;
      }
    }
    const activeScopedNfs =
      lastMatchingNfIdx >= 0 ? scopedNotFounds.slice(0, lastMatchingNfIdx + 1) : [];

    const isDynamicState = Boolean(unit.hasState && unit.stateType && layout.params.length > 0);
    const dynamicStateType = isDynamicState ? `${layout.appMsgVariant}DynamicState` : undefined;
    col.layoutHasState.push(unit.hasState);
    const boxLayoutState = shouldBoxStateUnit(layout.ir, layout.contract);
    layoutIsDynamicState.push(isDynamicState);

    if (unit.hasState && unit.stateType) {
      const rawLayoutType = `${unit.stateModName}::${unit.stateType}`;
      const layoutFieldType = boxLayoutState ? `Box<${rawLayoutType}>` : rawLayoutType;
      if (isDynamicState && dynamicStateType) {
        if (!col.hasDynamicStatefulLayout) {
          col.hasDynamicStatefulLayout = true;
          col.layoutDynamicKeyFields.push(
            "    #[allow(dead_code)]\n    __draki_dynamic_marker: (),",
          );
        }
        col.paramsStructs.push(
          [
            "#[derive(Debug)]",
            "#[allow(dead_code)]",
            `pub struct ${dynamicStateType} {`,
            `    pub state: ${layoutFieldType},`,
            ...layout.params.map(
              (p) => `    pub __param_${assertIdent(p, "route param")}: String,`,
            ),
            "}",
          ].join("\n"),
        );
        col.layoutStateFields.push(`    pub ${layout.fieldName}: Option<${dynamicStateType}>,`);

        const resolveHelper = `__draki_resolve_${layout.fieldName}`;
        const buildHelper = `__draki_build_${layout.fieldName}`;
        const initHelper = `__draki_init_${layout.fieldName}`;
        const layoutParamSet = new Set(layout.params);
        const paramLocals = layout.params.map(paramLocalIdent);
        const tupleType = formatParamTupleType(layout.params.length);
        const tuplePat = formatParamTupleExpr(paramLocals);
        const tupleFromRoute = formatParamTupleExpr(paramLocals);
        const tupleFromBorrowed = formatParamTupleExpr(
          paramLocals.map((local) => `${local}.to_string()`),
        );

        col.layoutDynamicInitExprs.push(
          `            ${layout.fieldName}: Self::${initHelper}(pathname),`,
        );

        const helperBodyLines: string[] = [];
        if (matchingPages.length === 0 && activeScopedNfs.length === 0) {
          helperBodyLines.push("        None");
        } else if (activeScopedNfs.length === 0) {
          const pats = matchingPages.map((p) => buildRouteParamPattern(p, layout.params));
          if (pats.length === 1) {
            helperBodyLines.push(
              `        if let Some(${pats[0]!}) = Route::match_pathname(pathname) {`,
              `            return Some(${tupleFromRoute});`,
              "        }",
              "        None",
            );
          } else {
            helperBodyLines.push(
              "        match Route::match_pathname(pathname) {",
              `            Some(${pats.join(" | ")}) => Some(${tupleFromRoute}),`,
              "            _ => None,",
              "        }",
            );
          }
        } else {
          if (matchingPages.length === 0) {
            helperBodyLines.push(
              "        if Route::is_known_pathname(pathname) {",
              "            return None;",
              "        }",
            );
          } else {
            const pats = matchingPages.map((p) => buildRouteParamPattern(p, layout.params));
            if (allPagesMatch) {
              helperBodyLines.push(
                `        if let Some(${pats.join(" | ")}) = Route::match_pathname(pathname) {`,
                `            return Some(${tupleFromRoute});`,
                "        }",
              );
            } else if (pats.length === 1) {
              helperBodyLines.push(
                "        if let Some(__draki_route) = Route::match_pathname(pathname) {",
                `            return if let ${pats[0]!} = __draki_route {`,
                `                Some(${tupleFromRoute})`,
                "            } else {",
                "                None",
                "            };",
                "        }",
              );
            } else {
              helperBodyLines.push(
                "        if let Some(__draki_route) = Route::match_pathname(pathname) {",
                "            return match __draki_route {",
                `                ${pats.join(" | ")} => Some(${tupleFromRoute}),`,
                "                _ => None,",
                "            };",
                "        }",
              );
            }
          }
          helperBodyLines.push(
            "        let __draki_trimmed = pathname.trim_matches('/');",
            "        let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() {",
            "            Vec::new()",
            "        } else {",
            "            __draki_trimmed.split('/').collect()",
            "        };",
          );
          for (const nf of activeScopedNfs) {
            if (nf.layoutIndices.includes(layoutIdx)) {
              const { cond, paramBindings } = emitPrefixMatchCondition(nf.segments, layoutParamSet);
              if (cond) {
                helperBodyLines.push(
                  `        if ${cond} {`,
                  ...paramBindings.map((b) => `            ${b}`),
                  `            return Some(${tupleFromBorrowed});`,
                  "        }",
                );
              }
            } else {
              const { cond } = emitPrefixMatchCondition(nf.segments, new Set());
              if (cond) {
                helperBodyLines.push(`        if ${cond} {`, "            return None;", "        }");
              }
            }
          }
          helperBodyLines.push("        None");
        }

        const pathParamName =
          matchingPages.length === 0 && activeScopedNfs.length === 0 ? "_pathname" : "pathname";
        const buildSigParams = paramLocals.map((local) => `${local}: String`).join(", ");
        const rawStateInitExpr = unit.hasNewConstructor
          ? `${unit.stateModName}::${unit.stateType}::new(${paramLocals.map((local) => `${local}.clone()`).join(", ")})`
          : `${unit.stateModName}::${unit.stateType}::default()`;
        const stateInitExpr = boxLayoutState ? `Box::new(${rawStateInitExpr})` : rawStateInitExpr;
        const entryParamAssigns = layout.params
          .map((p, idx) => `__param_${assertIdent(p, "route param")}: ${paramLocals[idx]!}`)
          .join(", ");
        const sameParamsCond = layout.params
          .map((p, idx) => `__cur.__param_${assertIdent(p, "route param")} == ${paramLocals[idx]!}`)
          .join(" && ");

        col.layoutDynamicKeyHelperDefs.push(
          [
            `    fn ${resolveHelper}(${pathParamName}: &str) -> Option<${tupleType}> {`,
            ...helperBodyLines,
            "    }",
            "",
            `    fn ${buildHelper}(${buildSigParams}) -> ${dynamicStateType} {`,
            `        ${dynamicStateType} { state: ${stateInitExpr}, ${entryParamAssigns} }`,
            "    }",
            "",
            `    fn ${initHelper}(pathname: &str) -> Option<${dynamicStateType}> {`,
            `        Self::${resolveHelper}(pathname).map(|${tuplePat}| Self::${buildHelper}(${paramLocals.join(", ")}))`,
            "    }",
          ].join("\n"),
        );
        col.layoutDynamicSyncBlocks.push(
          [
            `        if let Some(${tuplePat}) = Self::${resolveHelper}(pathname) {`,
            `            let __same_params = matches!(&self.${layout.fieldName}, Some(__cur) if ${sameParamsCond});`,
            "            if !__same_params {",
            `                self.${layout.fieldName} = Some(Self::${buildHelper}(${paramLocals.join(", ")}));`,
            ...(unit.hasMsg && unit.hasOnMount
              ? [
                  `                if let Some(__entry) = &mut self.${layout.fieldName} {`,
                  `                    tasks.push(__entry.state.on_mount().into_app_task(AppMessage::${layout.appMsgVariant}));`,
                  "                }",
                ]
              : []),
            "            }",
            "        } else {",
            `            self.${layout.fieldName} = None;`,
            "        }",
          ].join("\n"),
        );
      } else {
        col.layoutStateFields.push(`    pub ${layout.fieldName}: ${layoutFieldType},`);
      }
    }

    if (unit.shortcutCheckLines.length > 0) {
      const helperName = `match_layout_${layout.fieldName}_shortcut`;
      col.layoutShortcutHelpers.push(helperName);
      const stateBind = isDynamicState
        ? [
            `        let Some(__layout_entry) = &self.layouts.${layout.fieldName} else {`,
            "            return None;",
            "        };",
            "        let state = &__layout_entry.state;",
          ]
        : unit.hasState
          ? [`        let state = &self.layouts.${layout.fieldName};`]
          : [];
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("        ") ? line.slice(8) : line,
      );
      const paramsSig = layoutParamsType ? `params: ${layoutParamsType}<'_>, ` : "";
      col.layoutShortcutHelperDefs.push(
        [
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          `    fn ${helperName}(&self, ${paramsSig}event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          ...stateBind,
          ...bodyLines,
          "        None",
          "    }",
        ].join("\n"),
      );
    } else {
      col.layoutShortcutHelpers.push(undefined);
    }

    const isTrueRootLayout = layout.fsSegments
      ? layout.fsSegments.length === 0
      : layout.segments.length === 0;
    if (isTrueRootLayout && layout.ir.window_title && layout.ir.window_title.length > 0) {
      const layoutRecv = `layouts.${layout.fieldName}`;
      const titleRaw = emitTextChildren(layout.ir.window_title, "Text", {
        ...(unit.isCombined
          ? { dataReceiver: `${layoutRecv}.data`, uiReceiver: `${layoutRecv}.ui` }
          : { dataReceiver: layoutRecv, uiReceiver: layoutRecv }),
        ...(layout.contract ? { contract: layout.contract } : {}),
        mode: { kind: "routed_layout", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      col.defaultTitleExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${layout.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
      if (unit.hasState) {
        const allowedLayoutParams = new Set(layout.params);
        for (const paramName of unit.updateParams) {
          if (!allowedLayoutParams.has(paramName)) {
            throw new StaticEvalError(
              `Layout "${layout.tsxPath}" binds unknown route param "${paramName}" in stateful effects; available layout params: ${layout.params.join(", ") || "(none)"}.`,
            );
          }
        }
        const pluginArm = emitPluginDispatchUpdateArm(layout.appMsgVariant, unit);
        if (pluginArm) col.updateArms.push(pluginArm);
        if (isDynamicState) {
          const entryArgs = [
            "__draki_msg",
            ...unit.updateParams.map(
              (p) => `__entry.__param_${assertIdent(p, "route param")}.as_str()`,
            ),
            ...(unit.updateNeedsPathname ? ["self.router.pathname()"] : []),
          ].join(", ");
          col.updateArms.push(
            [
              `            AppMessage::${layout.appMsgVariant}(__draki_msg) => {`,
              `                if let Some(__entry) = &mut self.layouts.${layout.fieldName} {`,
              `                    __entry.state.update(${entryArgs}).into_app_task(AppMessage::${layout.appMsgVariant})`,
              "                } else {",
              "                    iced::Task::none()",
              "                }",
              "            }",
            ].join("\n"),
          );
          if (unit.hasOnMount) {
            col.layoutMountExprs.push(
              `if let Some(__entry) = &mut self.${layout.fieldName} { __entry.state.on_mount().into_app_task(AppMessage::${layout.appMsgVariant}) } else { iced::Task::none() }`,
            );
          }
        } else {
          const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
          col.updateArms.push(
            `            AppMessage::${layout.appMsgVariant}(__draki_msg) => self.layouts.${layout.fieldName}.update(${uArgs}).into_app_task(AppMessage::${layout.appMsgVariant}),`,
          );
          if (unit.hasOnMount) {
            col.layoutMountExprs.push(
              `self.${layout.fieldName}.on_mount().into_app_task(AppMessage::${layout.appMsgVariant})`,
            );
          }
        }
      } else {
        col.updateArms.push(
          `            AppMessage::${layout.appMsgVariant}(_) => iced::Task::none(),`,
        );
      }
    }

    const helperFnParams: string[] = [];
    if (unit.hasState) {
      helperFnParams.push(`    state: &'a ${unit.stateModName}::${unit.stateType},`);
    }
    if (layoutParamsType) helperFnParams.push(`    params: ${layoutParamsType}<'a>,`);
    helperFnParams.push(
      "    router: &'a Router,",
      "    theme_mode: ThemeContext,",
      "    anim: AnimClock,",
      ...(col.devtools
        ? [
            "    devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub,",
            "    devtools_active: bool,",
          ]
        : []),
      ...(col.hasAnyMarkdownSource ? ["    markdown_cache: &'a __DrakiMarkdownCache,"] : []),
    );
    const fnParams: string[] = [
      ...helperFnParams,
      "    children: iced::Element<'a, AppMessage>,",
      ...layout.slotNames.map((slotName) => `    ${slotName}: iced::Element<'a, AppMessage>,`),
    ];
    const returnType = "iced::Element<'a, AppMessage>";

    col.viewFns.push(
      [
        "#[inline(never)]",
        "#[allow(dead_code, unused_variables, clippy::needless_borrows_for_generic_args, clippy::too_many_arguments)]",
        col.devtools || unit.outliner
          ? "#[allow(clippy::unnecessary_cast, clippy::useless_conversion, clippy::vec_init_then_push)]"
          : "#[allow(clippy::unnecessary_cast)]",
        `fn ${layout.viewFnName}<'a>(`,
        ...fnParams,
        `) -> ${returnType} {`,
        ...unit.hoistPool.emitLetStatements("    "),
        `    (${unit.body}).into()`,
        "}",
      ].join("\n"),
    );
    if (unit.outliner) {
      col.viewFns.push(...unit.outliner.materializeHelperFns(helperFnParams, "AppMessage"));
    }
  }
}
