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

export function emitLayoutsCode(tree: AppIrTree, col: RouterEmitCollector): void {
  const scopedNotFounds = sortScopedNotFoundEntries(tree.notFoundEntries ?? []);

  for (let layoutIdx = 0; layoutIdx < tree.layouts.length; layoutIdx++) {
    const layout = tree.layouts[layoutIdx]!;
    const unit = emitRoutedUnitViewAndState({
      moduleName: layout.moduleName,
      rsPath: layout.rsPath,
      contract: layout.contract,
      ir: layout.ir,
      modeKind: "routed_layout",
      appMsgVariant: layout.appMsgVariant,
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

    col.layoutHasState.push(unit.hasState);
    const boxLayoutState = shouldBoxStateUnit(layout.ir, layout.contract);
    let dynamicKeyHelper: string | undefined;
    if (unit.hasState) {
      const rawLayoutType = `${unit.stateModName}::${unit.stateType}`;
      const layoutFieldType = boxLayoutState ? `Box<${rawLayoutType}>` : rawLayoutType;
      col.layoutStateFields.push(`    pub ${layout.fieldName}: ${layoutFieldType},`);
      if (layout.params.length > 0) {
        col.hasDynamicStatefulLayout = true;
        const keyField = `__draki_key_${layout.fieldName}`;
        dynamicKeyHelper = `__draki_key_for_${layout.fieldName}`;
        const layoutParamSet = new Set(layout.params);
        const keyLocals = layout.params.map(paramLocalIdent);
        const keyFmt = `"${layout.params.map(() => "{}").join("\\0")}"`;
        const keyValFromRoute =
          keyLocals.length === 1 ? keyLocals[0]! : `format!(${keyFmt}, ${keyLocals.join(", ")})`;
        const keyValFromBorrowed =
          keyLocals.length === 1
            ? `${keyLocals[0]!}.to_string()`
            : `format!(${keyFmt}, ${keyLocals.join(", ")})`;

        col.layoutDynamicKeyFields.push(`    ${keyField}: Option<String>,`);
        col.layoutDynamicInitExprs.push(
          `            ${keyField}: Self::${dynamicKeyHelper}(pathname),`,
        );

        const helperBodyLines: string[] = [];
        if (matchingPages.length === 0 && activeScopedNfs.length === 0) {
          helperBodyLines.push("        None");
        } else if (activeScopedNfs.length === 0) {
          const pats = matchingPages.map((p) => buildRouteParamPattern(p, layout.params));
          if (pats.length === 1) {
            helperBodyLines.push(
              `        if let Some(${pats[0]!}) = Route::match_pathname(pathname) {`,
              `            return Some(${keyValFromRoute});`,
              "        }",
              "        None",
            );
          } else {
            helperBodyLines.push(
              "        match Route::match_pathname(pathname) {",
              `            Some(${pats.join(" | ")}) => Some(${keyValFromRoute}),`,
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
                `            return Some(${keyValFromRoute});`,
                "        }",
              );
            } else if (pats.length === 1) {
              helperBodyLines.push(
                "        if let Some(__draki_route) = Route::match_pathname(pathname) {",
                `            return if let ${pats[0]!} = __draki_route {`,
                `                Some(${keyValFromRoute})`,
                "            } else {",
                "                None",
                "            };",
                "        }",
              );
            } else {
              helperBodyLines.push(
                "        if let Some(__draki_route) = Route::match_pathname(pathname) {",
                "            return match __draki_route {",
                `                ${pats.join(" | ")} => Some(${keyValFromRoute}),`,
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
                  `            return Some(${keyValFromBorrowed});`,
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
        col.layoutDynamicKeyHelperDefs.push(
          [
            `    fn ${dynamicKeyHelper}(${pathParamName}: &str) -> Option<String> {`,
            ...helperBodyLines,
            "    }",
          ].join("\n"),
        );
        const resetExpr = boxLayoutState
          ? "Box::default()"
          : `${unit.stateModName}::${unit.stateType}::default()`;
        col.layoutDynamicSyncBlocks.push(
          [
            `        let next_${layout.fieldName} = Self::${dynamicKeyHelper}(pathname);`,
            `        if self.${keyField} != next_${layout.fieldName} {`,
            `            self.${keyField} = next_${layout.fieldName};`,
            `            self.${layout.fieldName} = ${resetExpr};`,
            ...(unit.hasMsg && unit.hasOnMount
              ? [
                  `            if self.${keyField}.is_some() {`,
                  `                tasks.push(self.${layout.fieldName}.on_mount().into_app_task(AppMessage::${layout.appMsgVariant}));`,
                  "            }",
                ]
              : []),
            "        }",
          ].join("\n"),
        );
      }
    }

    if (unit.shortcutCheckLines.length > 0) {
      const helperName = `match_layout_${layout.fieldName}_shortcut`;
      col.layoutShortcutHelpers.push(helperName);
      const stateBind = unit.hasState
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
        if (unit.updateParams.length > 0) {
          if (matchingPages.length === 0 && activeScopedNfs.length === 0) {
            col.updateArms.push(
              `            AppMessage::${layout.appMsgVariant}(_) => iced::Task::none(),`,
            );
          } else {
            const neededParamSet = new Set(unit.updateParams);
            const routeArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
            const borrowedArgs = [
              "__draki_msg",
              ...unit.updateParams.map(paramLocalIdent),
              ...(unit.updateNeedsPathname ? ["self.router.pathname()"] : []),
            ].join(", ");
            const routeCallExpr = `self.layouts.${layout.fieldName}.update(${routeArgs}).into_app_task(AppMessage::${layout.appMsgVariant})`;
            const borrowedCallExpr = `self.layouts.${layout.fieldName}.update(${borrowedArgs}).into_app_task(AppMessage::${layout.appMsgVariant})`;
            const pats = matchingPages.map((p) => buildRouteParamPattern(p, unit.updateParams));

            if (activeScopedNfs.length === 0) {
              if (pats.length === 1) {
                col.updateArms.push(
                  [
                    `            AppMessage::${layout.appMsgVariant}(__draki_msg) => {`,
                    `                if let Some(${pats[0]!}) = self.router.current_route::<Route>() {`,
                    `                    ${routeCallExpr}`,
                    "                } else {",
                    "                    iced::Task::none()",
                    "                }",
                    "            }",
                  ].join("\n"),
                );
              } else {
                col.updateArms.push(
                  [
                    `            AppMessage::${layout.appMsgVariant}(__draki_msg) => match self.router.current_route::<Route>() {`,
                    `                Some(${pats.join(" | ")}) => ${routeCallExpr},`,
                    "                _ => iced::Task::none(),",
                    "            },",
                  ].join("\n"),
                );
              }
            } else {
              const nfChecks = activeScopedNfs.flatMap((nf) => {
                const { cond } = emitPrefixMatchCondition(nf.segments, new Set());
                return cond ? [{ cond, allowed: nf.layoutIndices.includes(layoutIdx) }] : [];
              });
              const layoutParamBindings = emitPrefixMatchCondition(
                layout.segments,
                neededParamSet,
              ).paramBindings;

              const emitNfBlock = (indent: string): string[] => {
                if (nfChecks.length === 0) {
                  return [`${indent}iced::Task::none()`];
                }
                const lines: string[] = [
                  `${indent}let __draki_trimmed = self.router.pathname().trim_matches('/');`,
                  `${indent}let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() {`,
                  `${indent}    Vec::new()`,
                  `${indent}} else {`,
                  `${indent}    __draki_trimmed.split('/').collect()`,
                  `${indent}};`,
                ];
                if (nfChecks.length === 1) {
                  lines.push(
                    `${indent}if ${nfChecks[0]!.cond} {`,
                    ...layoutParamBindings.map((b) => `${indent}    ${b}`),
                    `${indent}    ${borrowedCallExpr}`,
                    `${indent}} else {`,
                    `${indent}    iced::Task::none()`,
                    `${indent}}`,
                  );
                } else {
                  lines.push(`${indent}let __draki_nf_active = '__draki_nf: {`);
                  for (let idx = 0; idx < nfChecks.length - 1; idx++) {
                    const check = nfChecks[idx]!;
                    lines.push(
                      `${indent}    if ${check.cond} {`,
                      `${indent}        break '__draki_nf ${check.allowed};`,
                      `${indent}    }`,
                    );
                  }
                  lines.push(
                    `${indent}    ${nfChecks[nfChecks.length - 1]!.cond}`,
                    `${indent}};`,
                    `${indent}if __draki_nf_active {`,
                    ...layoutParamBindings.map((b) => `${indent}    ${b}`),
                    `${indent}    ${borrowedCallExpr}`,
                    `${indent}} else {`,
                    `${indent}    iced::Task::none()`,
                    `${indent}}`,
                  );
                }
                return lines;
              };

              if (pats.length === 0) {
                col.updateArms.push(
                  [
                    `            AppMessage::${layout.appMsgVariant}(__draki_msg) => {`,
                    "                if !Route::is_known_pathname(self.router.pathname()) {",
                    ...emitNfBlock("                    "),
                    "                } else {",
                    "                    iced::Task::none()",
                    "                }",
                    "            }",
                  ].join("\n"),
                );
              } else {
                col.updateArms.push(
                  [
                    `            AppMessage::${layout.appMsgVariant}(__draki_msg) => match self.router.current_route::<Route>() {`,
                    `                Some(${pats.join(" | ")}) => ${routeCallExpr},`,
                    ...(allPagesMatch ? [] : ["                Some(_) => iced::Task::none(),"]),
                    "                None => {",
                    ...emitNfBlock("                    "),
                    "                }",
                    "            },",
                  ].join("\n"),
                );
              }
            }
          }
        } else {
          const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
          col.updateArms.push(
            `            AppMessage::${layout.appMsgVariant}(__draki_msg) => self.layouts.${layout.fieldName}.update(${uArgs}).into_app_task(AppMessage::${layout.appMsgVariant}),`,
          );
        }
        if (unit.hasOnMount) {
          if (dynamicKeyHelper) {
            col.layoutMountExprs.push(
              `if Self::${dynamicKeyHelper}(pathname).is_some() { self.${layout.fieldName}.on_mount().into_app_task(AppMessage::${layout.appMsgVariant}) } else { iced::Task::none() }`,
            );
          } else {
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
