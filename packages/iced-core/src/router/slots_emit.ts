import {
  compareRouteSpecificity,
  type AppIrTree,
  type ParallelSlotEntry,
} from "@draki/core";
import { assertIdent } from "../emit/primitives.ts";
import {
  emitPluginDispatchUpdateArm,
  emitSegmentMatchCondition,
  formatDynamicStatePattern,
  formatUpdateCallArgs,
  paramLocalIdent,
  stateVariantParamField,
  type EmittedSlotMeta,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitSlotFallback } from "./slot_fallback_emit.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

export function emitParallelSlotCode(
  slot: ParallelSlotEntry,
  tree: AppIrTree,
  col: RouterEmitCollector,
): EmittedSlotMeta {
  const enumName = `${slot.pascalId}SlotState`;
  const renderFnName = `render_slot_${slot.fieldName}`;

  const variants: string[] = [];
  const keyArms: string[] = [];
  const matchBlocks: string[] = [];
  const viewArms: string[] = [];
  const mountArms: string[] = [];
  const animatedVariantPatterns: string[] = [];
  const shortcutArms: string[] = [];

  const sortedSlotPages = [...slot.pages].sort((a, b) =>
    compareRouteSpecificity(a.segments, b.segments),
  );
  for (const page of sortedSlotPages) {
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

    const paramsType =
      page.params.length > 0 ? `${slot.pascalId}${page.variantName}Params` : undefined;
    if (paramsType) {
      const fields = page.params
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

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${page.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
    }

    if (!unit.hasState && page.params.length === 0) {
      variants.push(`    ${page.variantName},`);
      keyArms.push(`            Self::${page.variantName} => ${JSON.stringify(page.variantName)}.to_string(),`);
    } else if (!unit.hasState && page.params.length > 0) {
      const fields = page.params
        .map((p) => `${stateVariantParamField(p, false)}: String`)
        .join(", ");
      const bindings = page.params
        .map((p) => `${stateVariantParamField(p, false)}: ${paramLocalIdent(p)}`)
        .join(", ");
      const fmtArgs = page.params.map(paramLocalIdent).join(", ");
      variants.push(`    ${page.variantName} { ${fields} },`);
      keyArms.push(
        `            Self::${page.variantName} { ${bindings} } => format!(${JSON.stringify(
          `${page.variantName}:${page.params.map(() => "{}").join("/")}`,
        )}, ${fmtArgs}),`,
      );
    } else if (unit.hasState && page.params.length === 0) {
      variants.push(`    ${page.variantName}(${unit.stateModName}::${unit.stateType}),`);
      keyArms.push(`            Self::${page.variantName}(_) => ${JSON.stringify(page.variantName)}.to_string(),`);
      if (unit.hasMsg) {
        const pluginArm = emitPluginDispatchUpdateArm(page.appMsgVariant, unit);
        if (pluginArm) col.updateArms.push(pluginArm);
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${page.appMsgVariant}(__draki_msg) => {`,
            `                if let ${enumName}::${page.variantName}(state) = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_app_task(AppMessage::${page.appMsgVariant})`,
            "                } else {",
            "                    iced::Task::none()",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          mountArms.push(
            `            Self::${page.variantName}(state) => state.on_mount().into_app_task(AppMessage::${page.appMsgVariant}),`,
          );
        }
      }
    } else {
      const fields = page.params
        .map((p) => `${stateVariantParamField(p, true)}: String`)
        .join(", ");
      const bindings = page.params
        .map((p) => `${stateVariantParamField(p, true)}: ${paramLocalIdent(p)}`)
        .join(", ");
      const fmtArgs = page.params.map(paramLocalIdent).join(", ");
      variants.push(
        `    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`,
      );
      keyArms.push(
        `            Self::${page.variantName} { ${bindings}, .. } => format!(${JSON.stringify(
          `${page.variantName}:${page.params.map(() => "{}").join("/")}`,
        )}, ${fmtArgs}),`,
      );
      if (unit.hasMsg) {
        const pluginArm = emitPluginDispatchUpdateArm(page.appMsgVariant, unit);
        if (pluginArm) col.updateArms.push(pluginArm);
        const uPat = formatDynamicStatePattern(page.params, unit.updateParams, true);
        const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${page.appMsgVariant}(__draki_msg) => {`,
            `                if let ${enumName}::${page.variantName} ${uPat} = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_app_task(AppMessage::${page.appMsgVariant})`,
            "                } else {",
            "                    iced::Task::none()",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          const mPat = formatDynamicStatePattern(page.params, [], true);
          mountArms.push(
            `            Self::${page.variantName} ${mPat} => state.on_mount().into_app_task(AppMessage::${page.appMsgVariant}),`,
          );
        }
      }
    }

    const { cond, extracts, paramExprs } = emitSegmentMatchCondition(page.segments);
    let constructExpr: string;
    if (!unit.hasState && page.params.length === 0) {
      constructExpr = `Self::${page.variantName}`;
    } else if (!unit.hasState) {
      constructExpr = `Self::${page.variantName} { ${extracts.join(", ")} }`;
    } else if (page.params.length === 0) {
      constructExpr = `Self::${page.variantName}(${unit.stateModName}::${unit.stateType}::default())`;
    } else {
      const initArgs = page.params.map((p) => `${paramLocalIdent(p)}.clone()`).join(", ");
      const stateInit = unit.hasNewConstructor
        ? `${unit.stateModName}::${unit.stateType}::new(${initArgs})`
        : `${unit.stateModName}::${unit.stateType}::default()`;
      const bindings = page.params
        .map((p) => `let ${paramLocalIdent(p)} = ${paramExprs.get(assertIdent(p, "route param")) ?? "String::new()"};`)
        .join(" ");
      const paramAssigns = page.params
        .map((p) => `${stateVariantParamField(p, true)}: ${paramLocalIdent(p)}`)
        .join(", ");
      constructExpr = `{ ${bindings} Self::${page.variantName} { state: ${stateInit}, ${paramAssigns} } }`;
    }

    matchBlocks.push(`        if ${cond} {\n            return ${constructExpr};\n        }`);

    const msgType = unit.hasMsg ? `${unit.msgModName}::${unit.messageType}` : "()";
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

    const ownedParamFields = page.params
      .map((p) => `${assertIdent(p, "route param")}: ${paramLocalIdent(p)}.as_str()`)
      .join(", ");
    const callArgs: string[] = [];
    if (unit.hasState) callArgs.push("state");
    if (paramsType) {
      callArgs.push(`${paramsType} { ${ownedParamFields} }`);
    }
    callArgs.push("router", "theme_mode", "anim");
    if (col.devtools) callArgs.push("devtools_hub", "devtools_active");
    if (col.hasAnyMarkdownSource) callArgs.push("markdown_cache");

    const patParamBindings = page.params
      .map((p) => `${stateVariantParamField(p, unit.hasState)}: ${paramLocalIdent(p)}`)
      .join(", ");
    let pat: string;
    let animPat: string;
    if (!unit.hasState && page.params.length === 0) {
      pat = `${enumName}::${page.variantName}`;
      animPat = pat;
    } else if (!unit.hasState) {
      pat = `${enumName}::${page.variantName} { ${patParamBindings} }`;
      animPat = `${enumName}::${page.variantName} { .. }`;
    } else if (page.params.length === 0) {
      pat = `${enumName}::${page.variantName}(state)`;
      animPat = `${enumName}::${page.variantName}(_)`;
    } else {
      pat = `${enumName}::${page.variantName} { state, ${patParamBindings} }`;
      animPat = `${enumName}::${page.variantName} { .. }`;
    }
    if (unit.anim.hasContinuousAnim) animatedVariantPatterns.push(animPat);
    viewArms.push(
      `        ${pat} => ${page.viewFnName}(${callArgs.join(", ")}).map(${mapClosure}),`,
    );
    if (unit.shortcutCheckLines.length > 0) {
      const paramBind = paramsType
        ? [`            let params = ${paramsType} { ${ownedParamFields} };`]
        : [];
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("    ") ? line.slice(4) : line,
      );
      shortcutArms.push(
        [`        ${pat} => {`, ...paramBind, ...bodyLines, "        }"].join("\n"),
      );
    }
  }

  const fb = emitSlotFallback(slot, enumName, tree, col);
  variants.push(...fb.variants);
  keyArms.push(...fb.keyArms);
  viewArms.push(...fb.viewArms);
  mountArms.push(...fb.mountArms);
  animatedVariantPatterns.push(...fb.animatedVariantPatterns);
  shortcutArms.push(...fb.shortcutArms);

  const enumDef = [
    "#[derive(Debug)]",
    "#[allow(clippy::large_enum_variant)]",
    `pub enum ${enumName} {`,
    ...variants,
    "}",
    "",
    `impl ${enumName} {`,
    "    fn route_key(&self) -> String {",
    "        match self {",
    ...keyArms,
    "        }",
    "    }",
    "",
    "    pub fn from_pathname(pathname: &str) -> Self {",
    "        let trimmed = pathname.trim_matches('/');",
    "        let segments: Vec<&str> = if trimmed.is_empty() {",
    "            Vec::new()",
    "        } else {",
    "            trimmed.split('/').collect()",
    "        };",
    ...matchBlocks,
    `        ${fb.fallbackConstruct}`,
    "    }",
    "",
    "    #[allow(unused_variables, unreachable_patterns, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> iced::Task<AppMessage> {",
    ...(mountArms.length > 0
      ? ["        match self {", ...mountArms, "            _ => iced::Task::none(),", "        }"]
      : ["        iced::Task::none()"]),
    "    }",
    "",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> iced::Task<AppMessage> {",
    "        let next = Self::from_pathname(pathname);",
    "        if self.route_key() != next.route_key() {",
    "            *self = next;",
    "            self.on_mount(pathname)",
    "        } else {",
    "            iced::Task::none()",
    "        }",
    "    }",
    "}",
  ].join("\n");

  const renderParams = [
    `slot: &'a ${enumName}`,
    "router: &'a Router",
    "theme_mode: ThemeContext",
    "anim: AnimClock",
    ...(col.devtools
      ? [
          "devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub",
          "devtools_active: bool",
        ]
      : []),
    ...(col.hasAnyMarkdownSource ? ["markdown_cache: &'a __DrakiMarkdownCache"] : []),
  ];
  const renderFnSig = `fn ${renderFnName}<'a>(${renderParams.join(", ")}) -> iced::Element<'a, AppMessage> {`;
  const renderFnDef = [
    "#[allow(unused_variables, clippy::too_many_arguments)]",
    renderFnSig,
    "    match slot {",
    ...viewArms,
    "    }",
    "}",
  ].join("\n");

  let shortcutMatcherFnName: string | undefined;
  let shortcutMatcherDef: string | undefined;
  if (shortcutArms.length > 0) {
    shortcutMatcherFnName = `match_slot_${slot.fieldName}_shortcut`;
    shortcutMatcherDef = [
      "#[allow(unused_variables, unreachable_patterns, clippy::single_match, clippy::collapsible_match, clippy::needless_borrows_for_generic_args)]",
      `fn ${shortcutMatcherFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext, event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
      "    match slot {",
      ...shortcutArms,
      "        _ => {}",
      "    }",
      "    None",
      "}",
    ].join("\n");
  }

  return {
    fieldName: slot.fieldName,
    enumName,
    enumDef,
    renderFnName,
    renderFnDef,
    animatedVariantPatterns,
    ...(shortcutMatcherFnName ? { shortcutMatcherFnName, shortcutMatcherDef } : {}),
  };
}
