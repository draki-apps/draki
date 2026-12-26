import { StaticEvalError, type IrNode } from "@draki/core";
import { ViewIdCounter, type EmitViewContext, type ViewMode } from "./emit/context.ts";
import { createViewHoistPool } from "./emit/hoist.ts";
import { emitOwnedTextChildren } from "./emit/messages.ts";
import { emitRichText } from "./emit/rich_text.ts";
import {
  emitButton,
  emitContainer,
  emitDivider,
  emitFlexStack,
  emitForVecExpr,
  emitGrid,
  emitLink,
  emitMotion,
  emitOpaque,
  emitScrollArea,
  emitShowStandalone,
  emitSlot,
  emitSpacer,
  emitStackOverlay,
  emitText,
} from "./emit/widgets_basic.ts";
import {
  emitChart,
  emitCheckbox,
  emitComboBox,
  emitImageFallback,
  emitInput,
  emitLottieFallback,
  emitMarkdown,
  emitMouseArea,
  emitPaneGrid,
  emitProgress,
  emitQrCode,
  emitRadio,
  emitSelect,
  emitSlider,
  emitSvgFallback,
  emitSwitch,
  emitTable,
  emitTextEditor,
  emitTooltip,
} from "./emit/widgets_controls.ts";
import {
  emitTuiBox,
  emitTuiGauge,
  emitTuiList,
  emitTuiSparkline,
  emitTuiStatusBar,
} from "./emit/widgets_tui.ts";

export {
  ViewIdCounter,
  createViewHoistPool,
  emitOwnedTextChildren,
  type EmitViewContext,
  type ViewMode,
};

/** Emits a `draki_tui_core::TuiNode<AppMessage>` expression for any Draki IR node. */
export function emitTuiNode(node: IrNode, ctx: EmitViewContext): string {
  switch (node.tag) {
    // Core layout & typography primitives
    case "Container": return emitContainer(node, ctx, emitTuiNode);
    case "Column": return emitFlexStack(node, "Column", ctx, emitTuiNode);
    case "Row": return emitFlexStack(node, "Row", ctx, emitTuiNode);
    case "Stack": return emitStackOverlay(node, ctx, emitTuiNode);
    case "Grid": return emitGrid(node, ctx, emitTuiNode);
    case "ScrollArea": return emitScrollArea(node, ctx, emitTuiNode);
    case "Divider": return emitDivider(node, ctx);
    case "Spacer": return emitSpacer(node, ctx);
    case "Text": return emitText(node, ctx);
    case "RichText": return emitRichText(node, ctx);
    case "Button": return emitButton(node, ctx, emitTuiNode);
    case "Link": return emitLink(node, ctx, emitTuiNode);
    case "Show": return emitShowStandalone(node, ctx, emitTuiNode);
    case "For":
      return `draki_tui_core::column(${emitForVecExpr(node, ctx, emitTuiNode)})`;
    case "Slot": return emitSlot(node, ctx);
    case "Opaque": return emitOpaque(node, ctx, emitTuiNode);
    case "Motion": return emitMotion(node, ctx, emitTuiNode);

    // Core form & rich primitives
    case "Input": return emitInput(node, ctx);
    case "TextEditor": return emitTextEditor(node, ctx);
    case "Checkbox": return emitCheckbox(node, ctx);
    case "Switch": return emitSwitch(node, ctx);
    case "Slider": return emitSlider(node, ctx);
    case "Progress": return emitProgress(node, ctx);
    case "Select": return emitSelect(node, ctx);
    case "Radio": return emitRadio(node, ctx);
    case "Table": return emitTable(node, ctx, emitTuiNode);
    case "Tooltip": return emitTooltip(node, ctx, emitTuiNode);
    case "Markdown": return emitMarkdown(node, ctx);
    case "MouseArea": return emitMouseArea(node, ctx, emitTuiNode);
    case "Chart": return emitChart(node, ctx);
    case "PaneGrid": return emitPaneGrid(node, ctx, emitTuiNode);
    case "ComboBox": return emitComboBox(node, ctx);
    case "QrCode": return emitQrCode(node, ctx);
    case "Image": return emitImageFallback(node, ctx);
    case "Svg": return emitSvgFallback(node, ctx);
    case "Lottie": return emitLottieFallback(node, ctx);

    // TUI-specific primitives (@draki/tui-core)
    case "TuiBox": return emitTuiBox(node, ctx, emitTuiNode);
    case "TuiList": return emitTuiList(node, ctx);
    case "TuiGauge": return emitTuiGauge(node, ctx);
    case "TuiStatusBar": return emitTuiStatusBar(node, ctx, emitTuiNode);
    case "TuiSparkline": return emitTuiSparkline(node, ctx);

    default:
      throw new StaticEvalError(
        `Primitive <${node.tag}> is not supported by @draki/tui-core. ` +
          `Use standard widgets from "@draki/core" or TUI widgets from "@draki/tui-core".`,
        { tag: node.tag },
      );
  }
}
