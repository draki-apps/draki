import {
  isParamSegment,
  StaticEvalError,
  type AppIrTree,
  type ParallelSlotEntry,
} from "@draki/core";
import { assertIdent } from "../emit/primitives.ts";
import {
  emitPluginDispatchUpdateArm,
  emitPrefixMatchCondition,
  formatDynamicStatePattern,
  formatUpdateCallArgs,
  paramLocalIdent,
  stateVariantParamField,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

export interface SlotFallbackOutput {
  fallbackConstruct: string;
  variants: string[];
  keyArms: string[];
  viewArms: string[];
  mountArms: string[];
  animatedVariantPatterns: string[];
  shortcutArms: string[];
}

export function emitSlotFallback(
  slot: ParallelSlotEntry,
  enumName: string,
  tree: AppIrTree,
  col: RouterEmitCollector,
): SlotFallbackOutput {
  const variants: string[] = [];
  const keyArms: string[] = [];
  const viewArms: string[] = [];
  const mountArms: string[] = [];
  const animatedVariantPatterns: string[] = [];
  const shortcutArms: string[] = [];

  if (!slot.fallback) {
    variants.push("    Empty,");
    keyArms.push(`            Self::Empty => "__empty__".to_string(),`);
    viewArms.push(`        ${enumName}::Empty => iced::widget::Space::new().into(),`);
    return {
      fallbackConstruct: "Self::Empty",
      variants,
      keyArms,
      viewArms,
      mountArms,
      animatedVariantPatterns,
      shortcutArms,
    };
  }

  const fb = slot.fallback;
  const baseSegments = slot.baseSegments ?? [];
  const baseParams = baseSegments.filter(isParamSegment).map((s) => s.name);
  const unit = emitRoutedUnitViewAndState({
    moduleName: fb.moduleName,
    rsPath: fb.rsPath,
    contract: fb.contract,
    ir: fb.ir,
    modeKind: "routed_page",
    appMsgVariant: fb.appMsgVariant,
    ...(baseParams.length > 0 ? { routeParams: baseParams } : {}),
    pages: tree.pages,
    col,
  });

  const allowedBaseParams = new Set(baseParams);
  for (const paramName of unit.updateParams) {
    if (!allowedBaseParams.has(paramName)) {
      throw new StaticEvalError(
        `Slot fallback "${fb.tsxPath}" binds unknown route param "${paramName}" in stateful effects; available base params: ${baseParams.join(", ") || "(none)"}.`,
      );
    }
  }

  const paramsType = baseParams.length > 0 ? `${slot.pascalId}DefaultParams` : undefined;
  if (paramsType) {
    const fields = baseParams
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
    col.appMsgVariants.push(`    ${fb.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
  }

  let fallbackConstruct: string;
  if (baseParams.length === 0) {
    if (unit.hasState) {
      variants.push(`    Default(${unit.stateModName}::${unit.stateType}),`);
      keyArms.push(`            Self::Default(_) => "__default__".to_string(),`);
      fallbackConstruct = `Self::Default(${unit.stateModName}::${unit.stateType}::default())`;
      if (unit.hasMsg) {
        const pluginArm = emitPluginDispatchUpdateArm(fb.appMsgVariant, unit);
        if (pluginArm) col.updateArms.push(pluginArm);
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${fb.appMsgVariant}(__draki_msg) => {`,
            `                if let ${enumName}::Default(state) = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_app_task(AppMessage::${fb.appMsgVariant})`,
            "                } else {",
            "                    iced::Task::none()",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          mountArms.push(
            `            Self::Default(state) => state.on_mount().into_app_task(AppMessage::${fb.appMsgVariant}),`,
          );
        }
      }
    } else {
      variants.push("    Default,");
      keyArms.push(`            Self::Default => "__default__".to_string(),`);
      fallbackConstruct = "Self::Default";
    }
  } else {
    variants.push("    Inactive,");
    keyArms.push(`            Self::Inactive => "__inactive__".to_string(),`);
    viewArms.push(`        ${enumName}::Inactive => iced::widget::Space::new().into(),`);

    const fields = baseParams
      .map((p) => `${stateVariantParamField(p, unit.hasState)}: String`)
      .join(", ");
    const bindings = baseParams
      .map((p) => `${stateVariantParamField(p, unit.hasState)}: ${paramLocalIdent(p)}`)
      .join(", ");
    const fmtArgs = baseParams.map(paramLocalIdent).join(", ");
    const keyFmt = JSON.stringify(`__default__:${baseParams.map(() => "{}").join("/")}`);
    if (unit.hasState) {
      variants.push(
        `    Default { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`,
      );
      keyArms.push(`            Self::Default { ${bindings}, .. } => format!(${keyFmt}, ${fmtArgs}),`);
      if (unit.hasMsg) {
        const pluginArm = emitPluginDispatchUpdateArm(fb.appMsgVariant, unit);
        if (pluginArm) col.updateArms.push(pluginArm);
        const uPat = formatDynamicStatePattern(baseParams, unit.updateParams, true);
        const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${fb.appMsgVariant}(__draki_msg) => {`,
            `                if let ${enumName}::Default ${uPat} = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_app_task(AppMessage::${fb.appMsgVariant})`,
            "                } else {",
            "                    iced::Task::none()",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          const mPat = formatDynamicStatePattern(baseParams, [], true);
          mountArms.push(
            `            Self::Default ${mPat} => state.on_mount().into_app_task(AppMessage::${fb.appMsgVariant}),`,
          );
        }
      }
    } else {
      variants.push(`    Default { ${fields} },`);
      keyArms.push(`            Self::Default { ${bindings} } => format!(${keyFmt}, ${fmtArgs}),`);
    }

    const { cond, paramBindings } = emitPrefixMatchCondition(
      baseSegments,
      allowedBaseParams,
    );
    const paramAssigns = baseParams
      .map((p) => `${stateVariantParamField(p, unit.hasState)}: ${paramLocalIdent(p)}.to_string()`)
      .join(", ");
    const defaultCtor = unit.hasState
      ? (() => {
          const stateInit = unit.hasNewConstructor
            ? `${unit.stateModName}::${unit.stateType}::new(${baseParams.map((p) => `${paramLocalIdent(p)}.to_string()`).join(", ")})`
            : `${unit.stateModName}::${unit.stateType}::default()`;
          return `Self::Default { state: ${stateInit}, ${paramAssigns} }`;
        })()
      : `Self::Default { ${paramAssigns} }`;
    fallbackConstruct = cond
      ? `{ let __draki_segments = &segments; if ${cond} { ${paramBindings.join(" ")} ${defaultCtor} } else { Self::Inactive } }`
      : `{ let __draki_segments = &segments; ${paramBindings.join(" ")} ${defaultCtor} }`;
  }

  if (unit.anim.hasContinuousAnim) {
    animatedVariantPatterns.push(
      baseParams.length > 0
        ? `${enumName}::Default { .. }`
        : unit.hasState
          ? `${enumName}::Default(_)`
          : `${enumName}::Default`,
    );
  }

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
      `fn ${fb.viewFnName}<'a>(`,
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
    ? `|event| event.into_app_message(AppMessage::${fb.appMsgVariant})`
    : "|event| event.into_app_message(|()| unreachable!())";

  const fbTailArgs = ["router", "theme_mode", "anim"];
  if (col.devtools) fbTailArgs.push("devtools_hub", "devtools_active");
  if (col.hasAnyMarkdownSource) fbTailArgs.push("markdown_cache");
  const fbCallTail = fbTailArgs.join(", ");
  if (baseParams.length === 0) {
    viewArms.push(
      unit.hasState
        ? `        ${enumName}::Default(state) => ${fb.viewFnName}(state, ${fbCallTail}).map(${mapClosure}),`
        : `        ${enumName}::Default => ${fb.viewFnName}(${fbCallTail}).map(${mapClosure}),`,
    );
    if (unit.shortcutCheckLines.length > 0) {
      const fbPat = unit.hasState ? `${enumName}::Default(state)` : `${enumName}::Default`;
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("    ") ? line.slice(4) : line,
      );
      shortcutArms.push([`        ${fbPat} => {`, ...bodyLines, "        }"].join("\n"));
    }
  } else {
    const patParamBindings = baseParams
      .map((p) => `${stateVariantParamField(p, unit.hasState)}: ${paramLocalIdent(p)}`)
      .join(", ");
    const ownedParamFields = baseParams
      .map((p) => `${assertIdent(p, "route param")}: ${paramLocalIdent(p)}.as_str()`)
      .join(", ");
    const fbPat = unit.hasState
      ? `${enumName}::Default { state, ${patParamBindings} }`
      : `${enumName}::Default { ${patParamBindings} }`;
    const fbCallLead = unit.hasState
      ? `state, ${paramsType!} { ${ownedParamFields} }, `
      : `${paramsType!} { ${ownedParamFields} }, `;
    viewArms.push(
      `        ${fbPat} => ${fb.viewFnName}(${fbCallLead}${fbCallTail}).map(${mapClosure}),`,
    );
    if (unit.shortcutCheckLines.length > 0) {
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("    ") ? line.slice(4) : line,
      );
      shortcutArms.push(
        [
          `        ${fbPat} => {`,
          `            let params = ${paramsType!} { ${ownedParamFields} };`,
          ...bodyLines,
          "        }",
        ].join("\n"),
      );
    }
  }

  return {
    fallbackConstruct,
    variants,
    keyArms,
    viewArms,
    mountArms,
    animatedVariantPatterns,
    shortcutArms,
  };
}
