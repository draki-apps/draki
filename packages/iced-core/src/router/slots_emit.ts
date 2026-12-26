import {
  compareRouteSpecificity,
  type AppIrTree,
  type ParallelSlotEntry,
} from "@draki/core";
import {
  emitPluginDispatchUpdateArm,
  emitSegmentMatchCondition,
  formatDynamicStatePattern,
  formatUpdateCallArgs,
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
  const inputIdArms: string[] = [];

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
      const fields = page.params.map((p) => `    pub ${p}: &'a str,`).join("\n");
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
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      variants.push(`    ${page.variantName} { ${fields} },`);
      keyArms.push(
        `            Self::${page.variantName} { ${bindings} } => format!(${JSON.stringify(
          `${page.variantName}:${page.params.map(() => "{}").join("/")}`,
        )}, ${bindings}),`,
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
            `            AppMessage::${page.appMsgVariant}(msg) => {`,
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
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      variants.push(
        `    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`,
      );
      keyArms.push(
        `            Self::${page.variantName} { ${bindings}, .. } => format!(${JSON.stringify(
          `${page.variantName}:${page.params.map(() => "{}").join("/")}`,
        )}, ${bindings}),`,
      );
      if (unit.hasMsg) {
        const pluginArm = emitPluginDispatchUpdateArm(page.appMsgVariant, unit);
        if (pluginArm) col.updateArms.push(pluginArm);
        const uPat = formatDynamicStatePattern(page.params, unit.updateParams);
        const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${page.appMsgVariant}(msg) => {`,
            `                if let ${enumName}::${page.variantName} ${uPat} = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_app_task(AppMessage::${page.appMsgVariant})`,
            "                } else {",
            "                    iced::Task::none()",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          const mPat = formatDynamicStatePattern(page.params, []);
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
      const initArgs = page.params.map((p) => `${p}.clone()`).join(", ");
      const stateInit = unit.hasNewConstructor
        ? `${unit.stateModName}::${unit.stateType}::new(${initArgs})`
        : `${unit.stateModName}::${unit.stateType}::default()`;
      const bindings = page.params
        .map((p) => `let ${p} = ${paramExprs.get(p) ?? "String::new()"};`)
        .join(" ");
      constructExpr = `{ ${bindings} Self::${page.variantName} { state: ${stateInit}, ${page.params.join(", ")} } }`;
    }

    matchBlocks.push(`        if ${cond} {\n            return ${constructExpr};\n        }`);

    const msgType = unit.hasMsg ? `${unit.msgModName}::${unit.messageType}` : "()";
    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &'a ${unit.stateModName}::${unit.stateType},`);
    if (paramsType) fnParams.push(`    params: ${paramsType}<'a>,`);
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

    const callArgs: string[] = [];
    if (unit.hasState) callArgs.push("state");
    if (paramsType) {
      callArgs.push(`${paramsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }`);
    }
    callArgs.push("router", "theme_mode", "anim");
    if (col.devtools) callArgs.push("devtools_hub");

    let pat: string;
    let animPat: string;
    if (!unit.hasState && page.params.length === 0) {
      pat = `${enumName}::${page.variantName}`;
      animPat = pat;
    } else if (!unit.hasState) {
      pat = `${enumName}::${page.variantName} { ${page.params.join(", ")} }`;
      animPat = `${enumName}::${page.variantName} { .. }`;
    } else if (page.params.length === 0) {
      pat = `${enumName}::${page.variantName}(state)`;
      animPat = `${enumName}::${page.variantName}(_)`;
    } else {
      pat = `${enumName}::${page.variantName} { state, ${page.params.join(", ")} }`;
      animPat = `${enumName}::${page.variantName} { .. }`;
    }
    if (unit.anim.hasContinuousAnim) animatedVariantPatterns.push(animPat);
    viewArms.push(
      `        ${pat} => ${page.viewFnName}(${callArgs.join(", ")}).map(${mapClosure}),`,
    );
    if (unit.shortcutCheckLines.length > 0) {
      const paramBind = paramsType
        ? [`            let params = ${paramsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} };`]
        : [];
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("    ") ? line.slice(4) : line,
      );
      shortcutArms.push(
        [`        ${pat} => {`, ...paramBind, ...bodyLines, "        }"].join("\n"),
      );
    }
    if (unit.inputIds.length > 0) {
      inputIdArms.push(
        `        ${animPat} => &[${unit.inputIds.map((id) => JSON.stringify(id)).join(", ")}],`,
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
  inputIdArms.push(...fb.inputIdArms);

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
    "    #[allow(unused_variables, clippy::unit_arg)]",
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

  const renderFnSig = col.devtools
    ? `fn ${renderFnName}<'a>(slot: &'a ${enumName}, router: &'a Router, theme_mode: ThemeContext, anim: AnimClock, devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub) -> iced::Element<'a, AppMessage> {`
    : `fn ${renderFnName}<'a>(slot: &'a ${enumName}, router: &'a Router, theme_mode: ThemeContext, anim: AnimClock) -> iced::Element<'a, AppMessage> {`;
  const renderFnDef = [
    "#[allow(unused_variables)]",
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
      "#[allow(unused_variables, unreachable_patterns, clippy::needless_borrows_for_generic_args)]",
      `fn ${shortcutMatcherFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext, event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
      "    match slot {",
      ...shortcutArms,
      "        _ => {}",
      "    }",
      "    None",
      "}",
    ].join("\n");
  }

  let inputIdsFnName: string | undefined;
  let inputIdsFnDef: string | undefined;
  if (inputIdArms.length > 0) {
    inputIdsFnName = `slot_${slot.fieldName}_input_ids`;
    inputIdsFnDef = [
      "#[allow(dead_code, unreachable_patterns)]",
      `fn ${inputIdsFnName}(slot: &${enumName}) -> &'static [&'static str] {`,
      "    match slot {",
      ...inputIdArms,
      "        _ => &[],",
      "    }",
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
    ...(inputIdsFnName ? { inputIdsFnName, inputIdsFnDef } : {}),
  };
}
