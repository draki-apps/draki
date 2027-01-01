import {
  StaticEvalError,
  type AppIrTree,
  type RouteBoundaryEntry,
} from "@draki/core";
import { emitTextChildren, shouldBoxStateUnit } from "../emit.ts";
import { assertIdent } from "../emit/primitives.ts";
import {
  emitPluginDispatchUpdateArm,
  emitPrefixMatchCondition,
  formatUpdateCallArgs,
  paramLocalIdent,
  sortNotFoundEntries,
  type EmittedBoundaries,
  type EmittedBoundaryMeta,
  type EmittedSlotMeta,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

function formatParamFields(
  params: readonly string[],
  paramRefMode: "owned" | "borrowed",
): string {
  return params
    .map((p) => {
      const ident = assertIdent(p, "route param");
      const local = paramLocalIdent(ident);
      return paramRefMode === "owned" ? `${ident}: ${local}.as_str()` : `${ident}: ${local}`;
    })
    .join(", ");
}

function reindentShortcutLines(lines: readonly string[], indent: string): string[] {
  return lines.map((line) => {
    const trimmed = line.startsWith("                ") ? line.slice(16) : line.trimStart();
    return `${indent}${trimmed}`;
  });
}

function emitBoundaryOwnShortcutLines(
  meta: EmittedBoundaryMeta,
  paramRefMode: "owned" | "borrowed",
  indent: string,
): string[] {
  if (meta.shortcutCheckLines.length === 0) return [];
  const lines: string[] = [];
  if (meta.hasState) {
    lines.push(`${indent}let state = &self.boundaries.${meta.entry.fieldName};`);
  }
  if (meta.paramsType) {
    const fields = formatParamFields(meta.entry.params, paramRefMode);
    lines.push(`${indent}let params = ${meta.paramsType} { ${fields} };`);
  }
  lines.push(...reindentShortcutLines(meta.shortcutCheckLines, indent));
  return lines;
}

function emitLayoutChainShortcutLines(
  layoutIndices: readonly number[],
  tree: AppIrTree,
  slotMeta: readonly EmittedSlotMeta[],
  col: RouterEmitCollector,
  paramRefMode: "owned" | "borrowed",
  indent: string,
): string[] {
  const lines: string[] = [];
  for (let i = layoutIndices.length - 1; i >= 0; i--) {
    const layoutIdx = layoutIndices[i]!;
    const layout = tree.layouts[layoutIdx]!;
    for (const slotIdx of layout.parallelSlotIndices) {
      const sm = slotMeta[slotIdx]!;
      if (sm.shortcutMatcherFnName) {
        lines.push(
          `${indent}if let Some(msg) = ${sm.shortcutMatcherFnName}(&self.slots.${sm.fieldName}, router, theme_mode, event, input_focused) { return Some(msg); }`,
        );
      }
    }
    const layoutHelper = col.layoutShortcutHelpers[layoutIdx];
    if (layoutHelper) {
      if (layout.params.length > 0) {
        const fields = formatParamFields(layout.params, paramRefMode);
        lines.push(
          `${indent}if let Some(msg) = self.${layoutHelper}(${layout.appMsgVariant}Params { ${fields} }, event, input_focused) { return Some(msg); }`,
        );
      } else {
        lines.push(
          `${indent}if let Some(msg) = self.${layoutHelper}(event, input_focused) { return Some(msg); }`,
        );
      }
    }
  }
  return lines;
}

function emitBoundaryUnit(
  entry: RouteBoundaryEntry,
  tree: AppIrTree,
  col: RouterEmitCollector,
): EmittedBoundaryMeta {
  if (entry.contract?.hasNewConstructor && entry.params.length > 0) {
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
    appMsgVariant: entry.appMsgVariant,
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
    const fields = entry.params
      .map((p) => `    pub ${assertIdent(p, "route param")}: &'a str,`)
      .join("\n");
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
    const rawType = `${unit.stateModName}::${unit.stateType}`;
    const fieldType = shouldBoxStateUnit(entry.ir, entry.contract) ? `Box<${rawType}>` : rawType;
    col.boundaryStateFields.push(`    pub ${entry.fieldName}: ${fieldType},`);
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
        `            AppMessage::${entry.appMsgVariant}(__draki_msg) => self.boundaries.${entry.fieldName}.update(${uArgs}).into_app_task(AppMessage::${entry.appMsgVariant}),`,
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
      "#[allow(dead_code, unused_variables, clippy::too_many_arguments, clippy::needless_borrows_for_generic_args)]",
      col.devtools || unit.outliner
        ? "#[allow(clippy::unnecessary_cast, clippy::useless_conversion, clippy::vec_init_then_push)]"
        : "#[allow(clippy::unnecessary_cast)]",
      `fn ${entry.viewFnName}<'a>(`,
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

  let titleExpr: string | undefined;
  if (entry.ir.window_title && entry.ir.window_title.length > 0) {
    const boundaryRecv = `boundaries.${entry.fieldName}`;
    const raw = emitTextChildren(entry.ir.window_title, "Text", {
      ...(unit.hasState
        ? unit.isCombined
          ? { dataReceiver: `${boundaryRecv}.data`, uiReceiver: `${boundaryRecv}.ui` }
          : { dataReceiver: boundaryRecv, uiReceiver: boundaryRecv }
        : {}),
      mode: { kind: "routed_page", pages: tree.pages },
      autoMessages: unit.autoMessages,
    });
    titleExpr = raw.startsWith("format!(") ? raw : `(${raw}).to_string()`;
  }

  return {
    entry,
    hasState: unit.hasState,
    hasMsg: unit.hasMsg,
    hasContinuousAnim: unit.anim.hasContinuousAnim,
    paramsType,
    ...(titleExpr !== undefined ? { titleExpr } : {}),
    shortcutCheckLines: unit.shortcutCheckLines,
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
    const fields = formatParamFields(entry.params, paramRefMode);
    callArgs.push(`${paramsType} { ${fields} }`);
  }
  callArgs.push("router", "theme_ctx", "anim");
  if (col.devtools) callArgs.push("devtools_hub", "devtools_active");
  if (col.hasAnyMarkdownSource) callArgs.push("markdown_cache");

  const mapClosure = hasMsg
    ? `|event| event.into_app_message(AppMessage::${entry.appMsgVariant})`
    : "|event| event.into_app_message(|never| match never {})";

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
    const isDynamicState = Boolean(col.layoutIsDynamicState?.[layoutIdx]);
    const callArgs: string[] = [];
    if (col.layoutHasState[layoutIdx]) {
      callArgs.push(isDynamicState ? "&__layout_entry.state" : `&layouts.${layout.fieldName}`);
    }
    if (layout.params.length > 0) {
      const fields = formatParamFields(layout.params, paramRefMode);
      callArgs.push(`${layout.appMsgVariant}Params { ${fields} }`);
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

  const sortedNotFounds = sortNotFoundEntries(notFoundEntries).map(
    (entry) => notFoundMetas[notFoundEntries.indexOf(entry)]!,
  );

  const scopedNotFounds = sortedNotFounds.filter((m) => m.entry.segments.length > 0);
  const rootNotFound = sortedNotFounds.find((m) => m.entry.segments.length === 0);
  const rootLayoutIdx = tree.layouts.findIndex((l) =>
    l.fsSegments ? l.fsSegments.length === 0 : l.segments.length === 0,
  );

  const notFoundRenderBody: string[] = [];
  if (scopedNotFounds.length > 0) {
    notFoundRenderBody.push(
      "        let __draki_trimmed = router.pathname().trim_matches('/');",
      "        let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() {",
      "            Vec::new()",
      "        } else {",
      "            __draki_trimmed.split('/').collect()",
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
    if (rootLayoutIdx >= 0) {
      notFoundRenderBody.push(`        let __not_found: iced::Element<'a, AppMessage> = ${builtIn404};`);
      const wrapped = wrapInLayouts("__not_found", [rootLayoutIdx], tree, slotMeta, col, "borrowed");
      notFoundRenderBody.push(`        ${wrapped}`);
    } else {
      notFoundRenderBody.push(`        ${builtIn404}`);
    }
  }

  const notFoundShortcutBody: string[] = [];
  if (col.hasAnyShortcuts) {
    notFoundShortcutBody.push(
      "        let router = &self.router;",
      "        let theme_mode = self.theme_context();",
    );
    let unconditionalScoped = false;
    if (scopedNotFounds.length > 0) {
      notFoundShortcutBody.push(
        "        let __draki_trimmed = router.pathname().trim_matches('/');",
        "        let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() {",
        "            Vec::new()",
        "        } else {",
        "            __draki_trimmed.split('/').collect()",
        "        };",
      );
      for (const meta of scopedNotFounds) {
        const neededNfParams = new Set<string>();
        if (meta.paramsType && meta.shortcutCheckLines.length > 0) {
          for (const p of meta.entry.params) neededNfParams.add(p);
        }
        for (const layoutIdx of meta.entry.layoutIndices) {
          if (col.layoutShortcutHelpers[layoutIdx]) {
            for (const p of tree.layouts[layoutIdx]!.params) neededNfParams.add(p);
          }
        }
        const { cond, paramBindings } = emitPrefixMatchCondition(
          meta.entry.segments,
          neededNfParams,
        );
        const ownLines = emitBoundaryOwnShortcutLines(meta, "borrowed", cond ? "            " : "        ");
        const layoutLines = emitLayoutChainShortcutLines(
          meta.entry.layoutIndices,
          tree,
          slotMeta,
          col,
          "borrowed",
          cond ? "            " : "        ",
        );
        if (cond) {
          notFoundShortcutBody.push(`        if ${cond} {`);
          for (const b of paramBindings) {
            notFoundShortcutBody.push(`            ${b}`);
          }
          notFoundShortcutBody.push(...ownLines, ...layoutLines, "            return None;", "        }");
        } else {
          for (const b of paramBindings) {
            notFoundShortcutBody.push(`        ${b}`);
          }
          notFoundShortcutBody.push(...ownLines, ...layoutLines, "        return None;");
          unconditionalScoped = true;
          break;
        }
      }
    }
    if (!unconditionalScoped) {
      if (rootNotFound) {
        notFoundShortcutBody.push(
          ...emitBoundaryOwnShortcutLines(rootNotFound, "borrowed", "        "),
          ...emitLayoutChainShortcutLines(
            rootNotFound.entry.layoutIndices,
            tree,
            slotMeta,
            col,
            "borrowed",
            "        ",
          ),
        );
      } else if (rootLayoutIdx >= 0) {
        notFoundShortcutBody.push(
          ...emitLayoutChainShortcutLines(
            [rootLayoutIdx],
            tree,
            slotMeta,
            col,
            "borrowed",
            "        ",
          ),
        );
      }
      notFoundShortcutBody.push("        None");
    }
  }

  const hasBoundaryState = col.boundaryStateFields.length > 0;
  const nfTitleBody: string[] = [];
  if (sortedNotFounds.some((m) => m.titleExpr !== undefined)) {
    let unconditionalScopedTitle = false;
    if (scopedNotFounds.length > 0) {
      nfTitleBody.push(
        "    let __draki_trimmed = router.pathname().trim_matches('/');",
        "    let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() {",
        "        Vec::new()",
        "    } else {",
        "        __draki_trimmed.split('/').collect()",
        "    };",
      );
      for (const meta of scopedNotFounds) {
        const neededParams =
          meta.titleExpr && meta.paramsType ? new Set(meta.entry.params) : new Set<string>();
        const { cond, paramBindings } = emitPrefixMatchCondition(
          meta.entry.segments,
          neededParams,
        );
        const retLines: string[] = [];
        if (meta.titleExpr !== undefined) {
          if (meta.paramsType) {
            retLines.push(
              `let params = ${meta.paramsType} { ${formatParamFields(meta.entry.params, "borrowed")} };`,
            );
          }
          retLines.push(`return Some(${meta.titleExpr});`);
        } else {
          retLines.push("return None;");
        }
        if (cond) {
          nfTitleBody.push(`    if ${cond} {`);
          for (const b of paramBindings) nfTitleBody.push(`        ${b}`);
          for (const r of retLines) nfTitleBody.push(`        ${r}`);
          nfTitleBody.push("    }");
        } else {
          for (const b of paramBindings) nfTitleBody.push(`    ${b}`);
          for (const r of retLines) nfTitleBody.push(`    ${r}`);
          unconditionalScopedTitle = true;
          break;
        }
      }
    }
    if (!unconditionalScopedTitle) {
      if (rootNotFound?.titleExpr !== undefined) {
        nfTitleBody.push(`    Some(${rootNotFound.titleExpr})`);
      } else {
        nfTitleBody.push("    None");
      }
    }
  } else {
    nfTitleBody.push("    None");
  }
  col.viewFns.push(
    [
      "#[allow(dead_code, unused_variables, clippy::needless_borrows_for_generic_args)]",
      "fn __draki_not_found_title(",
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    layouts: &LayoutStates,",
      ...(hasBoundaryState ? ["    boundaries: &BoundaryStates,"] : []),
      ") -> Option<String> {",
      ...nfTitleBody,
      "}",
    ].join("\n"),
  );

  return {
    loadingByEntry,
    errorByEntry,
    notFoundRenderBody,
    notFoundShortcutBody,
    hasAnimatedNotFound: notFoundMetas.some((m) => m.hasContinuousAnim),
    hasAnimatedLoading: [...loadingByEntry.values()].some((m) => m.hasContinuousAnim),
    hasAnimatedError: [...errorByEntry.values()].some((m) => m.hasContinuousAnim),
  };
}
