import {
  compareRouteSpecificity,
  escapeRustString,
  formatRoutePattern,
  StaticEvalError,
  toPascalCase,
  type AppIrTree,
  type RustContractSpec,
} from "@draki/core";
import {
  SHORTCUT_OUTLINE_CHUNK_SIZE,
  SHORTCUT_OUTLINE_THRESHOLD,
  emitTextChildren,
  shouldBoxStateUnit,
} from "../emit.ts";
import { assertIdent } from "../emit/primitives.ts";
import { emitBoundaryCallExpr } from "./boundaries_emit.ts";
import {
  emitPluginDispatchUpdateArm,
  emitRouteToPathnameArm,
  emitSegmentMatchCondition,
  findNearestBoundary,
  formatDynamicStatePattern,
  formatUpdateCallArgs,
  paramLocalIdent,
  stateVariantParamField,
  type EmittedBoundaries,
  type EmittedSlotMeta,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitIcedComboBoxFocusHelpers } from "./shortcuts_emit.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

interface IcedPluginEventPageMeta {
  pagePat: string;
  moduleName: string;
  appMsgVariant: string;
  contract?: RustContractSpec;
  isCombined: boolean;
  msgModName: string;
  messageType?: string;
}

function isOwnedStringRustType(rustType: string): boolean {
  const norm = rustType.trim().replace(/\s+/g, "").replace(/^::/, "");
  return norm === "String" || norm === "std::string::String" || norm === "alloc::string::String";
}

function emitIcedPagePluginEventHelper(pages: readonly IcedPluginEventPageMeta[]): string {
  interface Group {
    pat: string;
    plugin: string;
    kind: string;
    messages: string[];
  }
  const groups: Group[] = [];
  const indexByKey = new Map<string, number>();

  for (const page of pages) {
    const contract = page.contract;
    if (!contract) continue;
    for (const method of contract.methods) {
      const spec = method.onPluginEvent;
      if (!spec) continue;
      if (method.kind === "getter" || !page.messageType) {
        throw new StaticEvalError(
          `Method "${method.name}" in ${contract.rsPath} uses #[draki(on_plugin_event = "${spec.plugin}:${spec.kind}")] but cannot be dispatched as a page message.`,
        );
      }
      const takesPayload = method.params.length > 0;
      if (
        method.params.length > 1 ||
        (takesPayload && !isOwnedStringRustType(method.params[0]!.rustType))
      ) {
        throw new StaticEvalError(
          `Method "${method.name}" in ${contract.rsPath} uses #[draki(on_plugin_event = "${spec.plugin}:${spec.kind}")] and must take no parameters or one String parameter.`,
        );
      }
      const variant = assertIdent(toPascalCase(method.name), "plugin event action");
      const appMsg = assertIdent(page.appMsgVariant, "app message variant");
      const modIdent = assertIdent(page.moduleName, "page module");
      const outerType = assertIdent(page.messageType, "page message");
      const dataMod = page.isCombined ? `${modIdent}_msg` : page.msgModName;
      const dataType = page.isCombined
        ? assertIdent(contract.messageName, "contract message")
        : outerType;
      const payload = takesPayload ? "(reply.payload.clone())" : "";
      const dataMsg = `${dataMod}::${dataType}::${variant}${payload}`;
      const message = page.isCombined
        ? `AppMessage::${appMsg}(${page.msgModName}::${outerType}::Data(${dataMsg}))`
        : `AppMessage::${appMsg}(${dataMsg})`;
      const key = `${page.pagePat}\0${spec.plugin}\0${spec.kind}`;
      let groupIdx = indexByKey.get(key);
      if (groupIdx === undefined) {
        groupIdx = groups.length;
        indexByKey.set(key, groupIdx);
        groups.push({ pat: page.pagePat, plugin: spec.plugin, kind: spec.kind, messages: [] });
      }
      groups[groupIdx]!.messages.push(message);
    }
  }

  if (groups.length === 0) {
    return [
      "#[allow(dead_code, unused_variables)]",
      "fn __draki_page_plugin_event_messages(",
      "    page: &PageState,",
      "    reply: &PluginEvent,",
      ") -> Vec<AppMessage> {",
      "    Vec::new()",
      "}",
    ].join("\n");
  }

  const arms = groups.map(
    (g) =>
      `        (${g.pat}, ${escapeRustString(g.plugin)}, ${escapeRustString(g.kind)}) => vec![${g.messages.join(", ")}],`,
  );
  return [
    "#[allow(dead_code, unused_variables)]",
    "fn __draki_page_plugin_event_messages(",
    "    page: &PageState,",
    "    reply: &PluginEvent,",
    ") -> Vec<AppMessage> {",
    "    match (page, reply.plugin.as_str(), reply.kind.as_str()) {",
    ...arms,
    "        _ => Vec::new(),",
    "    }",
    "}",
  ].join("\n");
}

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

  const totalPageShortcuts = tree.pages.reduce(
    (sum, p) => sum + (p.ir.shortcuts?.length ?? 0),
    0,
  );
  const pluginEventPages: IcedPluginEventPageMeta[] = [];
  for (const page of tree.pages) {
    const boxPageState = shouldBoxStateUnit(page.ir, page.contract);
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
        const rawStateType = `${unit.stateModName}::${unit.stateType}`;
        const stateVariantType = boxPageState ? `Box<${rawStateType}>` : rawStateType;
        const stateCtor = boxPageState ? "Box::default()" : `${rawStateType}::default()`;
        col.pageStateVariants.push(`    ${page.variantName}(${stateVariantType}),`);
        col.fromRouteArms.push(
          `            Route::${page.variantName} => Self::${page.variantName}(${stateCtor}),`,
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
        const rawStateType = `${unit.stateModName}::${unit.stateType}`;
        const stateVariantType = boxPageState ? `Box<${rawStateType}>` : rawStateType;
        const stateInit = unit.hasNewConstructor
          ? boxPageState
            ? `Box::new(${rawStateType}::new(${clones}))`
            : `${rawStateType}::new(${clones})`
          : boxPageState
            ? "Box::default()"
            : `${rawStateType}::default()`;
        col.pageStateVariants.push(
          `    ${page.variantName} { state: ${stateVariantType}, ${stateFields} },`,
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

    col.viewFns.push(
      [
        "#[inline(never)]",
        "#[allow(unused_variables, clippy::too_many_arguments, clippy::needless_borrows_for_generic_args)]",
        col.devtools || unit.outliner
          ? "#[allow(clippy::unnecessary_cast, clippy::useless_conversion, clippy::vec_init_then_push)]"
          : "#[allow(clippy::unnecessary_cast)]",
        `fn ${page.viewFnName}<'a>(`,
        ...fnParams,
        `) -> ${returnType} {`,
        ...unit.hoistPool.emitLetStatements("    "),
        `    (${unit.body}).into()`,
        "}",
      ].join("\n"),
    );
    if (unit.outliner) {
      col.viewFns.push(
        ...unit.outliner.materializeHelperFns(fnParams, `RouteEvent<${msgType}>`),
      );
    }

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
      const isDynamicState = Boolean(col.layoutIsDynamicState?.[layoutIdx]);
      if (col.layoutHasContinuousAnim[layoutIdx]) pageTreeHasContinuousAnim = true;
      const callArgs: string[] = [];
      if (col.layoutHasState[layoutIdx]) {
        callArgs.push(isDynamicState ? "&__layout_entry.state" : `&layouts.${layout.fieldName}`);
      }
      if (layout.params.length > 0) {
        callArgs.push(
          `${layout.appMsgVariant}Params { ${formatOwnedParamFields(layout.params)} }`,
        );
      }
      callArgs.push("router", "theme_ctx", "anim");
      if (col.devtools) callArgs.push("devtools_hub", "devtools_active");
      if (col.hasAnyMarkdownSource) callArgs.push("markdown_cache");
      callArgs.push(isDynamicState ? "__el" : wrapExpr);
      for (const slotIdx of layout.parallelSlotIndices) {
        const sm = slotMeta[slotIdx]!;
        const slotArgs = [`&slots.${sm.fieldName}`, "router", "theme_ctx", "anim"];
        if (col.devtools) slotArgs.push("devtools_hub", "devtools_active");
        if (col.hasAnyMarkdownSource) slotArgs.push("markdown_cache");
        callArgs.push(`${sm.renderFnName}(${slotArgs.join(", ")})`);
      }
      const rawCall = `${layout.viewFnName}(${callArgs.join(", ")})`;
      wrapExpr = isDynamicState
        ? `{ let __el = ${wrapExpr}; if let Some(__layout_entry) = &layouts.${layout.fieldName} { ${rawCall} } else { __el } }`
        : rawCall;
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
    pluginEventPages.push({
      pagePat: animPat,
      moduleName: page.moduleName,
      appMsgVariant: page.appMsgVariant,
      contract: page.contract,
      isCombined: unit.isCombined,
      msgModName: unit.msgModName,
      messageType: unit.messageType,
    });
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
        const shouldOutlinePageShortcuts =
          unit.shortcutCheckBlocks.length >= SHORTCUT_OUTLINE_THRESHOLD ||
          (totalPageShortcuts >= SHORTCUT_OUTLINE_THRESHOLD && unit.shortcutCheckBlocks.length > 0);
        if (shouldOutlinePageShortcuts) {
          const stateSig = unit.hasState
            ? `state: &${unit.stateModName}::${unit.stateType}, `
            : "";
          const paramsSig = pageParamsType ? `params: ${pageParamsType}<'_>, ` : "";
          const callPrefix = [
            ...(unit.hasState ? ["state"] : []),
            ...(pageParamsType ? ["params"] : []),
            "event",
            "input_focused",
          ].join(", ");
          for (
            let ci = 0;
            ci < unit.shortcutCheckBlocks.length;
            ci += SHORTCUT_OUTLINE_CHUNK_SIZE
          ) {
            const chunkIdx = Math.floor(ci / SHORTCUT_OUTLINE_CHUNK_SIZE);
            const chunkFn = `match_page_${page.moduleName}_shortcut_${chunkIdx}`;
            const chunkBody = unit.shortcutCheckBlocks
              .slice(ci, ci + SHORTCUT_OUTLINE_CHUNK_SIZE)
              .flat()
              .map((line) => (line.startsWith("        ") ? line.slice(8) : line));
            col.pageShortcutHelperDefs.push(
              [
                "    #[inline(never)]",
                "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::too_many_arguments)]",
                `    fn ${chunkFn}(&self, ${stateSig}${paramsSig}event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
                "        let router = &self.router;",
                "        let theme_mode = self.theme_context();",
                ...chunkBody,
                "        None",
                "    }",
              ].join("\n"),
            );
            lines.push(
              `${indent}if let Some(msg) = self.${chunkFn}(${callPrefix}) { return Some(msg); }`,
            );
          }
          return lines;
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

  col.viewFns.push(emitIcedPagePluginEventHelper(pluginEventPages));
  if (col.hasAnyShortcuts && !col.trackShortcutInputs && col.hasAnyComboBox) {
    col.viewFns.push(emitIcedComboBoxFocusHelpers().join("\n"));
  }
}
