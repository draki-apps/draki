import type { AppIrTree, ParallelSlotEntry } from "@draki/core";
import {
  emitPluginDispatchUpdateArm,
  formatUpdateCallArgs,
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
  const unit = emitRoutedUnitViewAndState({
    moduleName: fb.moduleName,
    rsPath: fb.rsPath,
    contract: fb.contract,
    ir: fb.ir,
    modeKind: "routed_page",
    appMsgVariant: fb.appMsgVariant,
    pages: tree.pages,
    col,
  });

  if (unit.hasMsg) {
    col.appMsgVariants.push(`    ${fb.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
  }

  let fallbackConstruct: string;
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

  if (unit.anim.hasContinuousAnim) {
    animatedVariantPatterns.push(unit.hasState ? `${enumName}::Default(_)` : `${enumName}::Default`);
  }

  const msgType = unit.hasMsg ? `${unit.msgModName}::${unit.messageType}` : "()";
  const fnParams: string[] = [];
  if (unit.hasState) fnParams.push(`    state: &'a ${unit.stateModName}::${unit.stateType},`);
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
