import type { AppIrTree } from "@draki/core";
import { emitTextChildren } from "../emit.ts";
import {
  emitPluginDispatchUpdateArm,
  formatUpdateCallArgs,
  type RouterEmitCollector,
} from "./helpers.ts";
import { emitRoutedUnitViewAndState } from "./unit_state_emit.ts";

export function emitLayoutsCode(tree: AppIrTree, col: RouterEmitCollector): void {
  for (const layout of tree.layouts) {
    const unit = emitRoutedUnitViewAndState({
      moduleName: layout.moduleName,
      rsPath: layout.rsPath,
      contract: layout.contract,
      ir: layout.ir,
      modeKind: "routed_layout",
      appMsgVariant: layout.appMsgVariant,
      pages: tree.pages,
      col,
    });
    col.layoutHasContinuousAnim.push(unit.anim.hasContinuousAnim);

    const layoutParamsType =
      layout.params.length > 0 ? `${layout.appMsgVariant}Params` : undefined;
    if (layoutParamsType) {
      const fields = layout.params.map((p) => `    pub ${p}: &'a str,`).join("\n");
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

    col.layoutHasState.push(unit.hasState);
    col.layoutInputIds.push(unit.inputIds);
    if (unit.hasState) {
      col.layoutStateFields.push(
        `    pub ${layout.fieldName}: ${unit.stateModName}::${unit.stateType},`,
      );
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
      col.layoutShortcutHelperDefs.push(
        [
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          `    fn ${helperName}(&self, event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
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
      const titleRaw = emitTextChildren(layout.ir.window_title, "Text", {
        ...(unit.isCombined ? { dataReceiver: "state.data", uiReceiver: "state.ui" } : {}),
        mode: { kind: "routed_layout", pages: tree.pages },
        autoMessages: unit.autoMessages,
      }).replace(/\bstate\./g, `self.layouts.${layout.fieldName}.`);
      col.defaultTitleExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${layout.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
      if (unit.hasState) {
        const pluginArm = emitPluginDispatchUpdateArm(layout.appMsgVariant, unit);
        if (pluginArm) col.updateArms.push(pluginArm);
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          `            AppMessage::${layout.appMsgVariant}(msg) => self.layouts.${layout.fieldName}.update(${uArgs}).into_app_task(AppMessage::${layout.appMsgVariant}),`,
        );
        if (unit.hasOnMount) {
          col.layoutMountExprs.push(
            `self.${layout.fieldName}.on_mount().into_app_task(AppMessage::${layout.appMsgVariant})`,
          );
        }
      } else {
        col.updateArms.push(
          `            AppMessage::${layout.appMsgVariant}(_) => iced::Task::none(),`,
        );
      }
    }

    const fnParams: string[] = [];
    if (unit.hasState) {
      fnParams.push(`    state: &'a ${unit.stateModName}::${unit.stateType},`);
    }
    if (layoutParamsType) fnParams.push(`    params: ${layoutParamsType}<'a>,`);
    fnParams.push(
      "    router: &'a Router,",
      "    theme_mode: ThemeContext,",
      "    anim: AnimClock,",
      ...(col.devtools
        ? ["    devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub,"]
        : []),
      "    children: iced::Element<'a, AppMessage>,",
      ...layout.slotNames.map((slotName) => `    ${slotName}: iced::Element<'a, AppMessage>,`),
    );

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
        col.devtools
          ? "#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]"
          : "#[allow(clippy::unnecessary_cast)]",
        `fn ${layout.viewFnName}<'a>(`,
        ...fnParams,
        ") -> iced::Element<'a, AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    (${unit.body}).into()`,
        "}",
      ].join("\n"),
    );
  }
}
