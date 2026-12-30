import { StaticEvalError, resolvePluginNodeEmitter, type IrNode } from "@draki/core";
import { emitChart } from "./chart_emit.ts";
import {
  ViewIdCounter,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  emitImagePoolConstants,
  emitMotionCurveConstants,
  emitMotionTrackConstants,
  emitSvgPoolConstants,
  type EmitViewContext,
  type ViewMode,
} from "./emit/context.ts";
import { createViewHoistPool } from "./emit/hoist.ts";
import { emitOwnedTextChildren } from "./emit/messages.ts";
import { createWebEmitHelpers } from "./emit/plugin_helpers.ts";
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
  emitCheckbox,
  emitComboBox,
  emitImage,
  emitInput,
  emitMarkdown,
  emitMouseArea,
  emitPaneGrid,
  emitProgress,
  emitQrCode,
  emitRadio,
  emitSelect,
  emitSlider,
  emitSvg,
  emitSwitch,
  emitTable,
  emitTextEditor,
  emitTooltip,
} from "./emit/widgets_controls.ts";
import { emitLottie, emitLottiePoolConstants } from "./lottie_emit.ts";
import {
  emitWebAnchor,
  emitWebCanvas,
  emitWebHtml,
  emitWebPortal,
} from "./emit/widgets_web.ts";

export {
  ViewIdCounter,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  createViewHoistPool,
  emitImagePoolConstants,
  emitLottiePoolConstants,
  emitMotionCurveConstants,
  emitMotionTrackConstants,
  emitOwnedTextChildren,
  emitSvgPoolConstants,
  type EmitViewContext,
  type ViewMode,
};

/** Emits a `draki_web_core::WebNode<AppMessage>` expression for any Draki IR node. */
export function emitWebNode(node: IrNode, ctx: EmitViewContext): string {
  switch (node.tag) {
    // Core layout & typography primitives
    case "Container": return emitContainer(node, ctx, emitWebNode);
    case "Column": return emitFlexStack(node, "Column", ctx, emitWebNode);
    case "Row": return emitFlexStack(node, "Row", ctx, emitWebNode);
    case "Stack": return emitStackOverlay(node, ctx, emitWebNode);
    case "Grid": return emitGrid(node, ctx, emitWebNode);
    case "ScrollArea": return emitScrollArea(node, ctx, emitWebNode);
    case "Divider": return emitDivider(node, ctx);
    case "Spacer": return emitSpacer(node, ctx);
    case "Text": return emitText(node, ctx);
    case "RichText": return emitRichText(node, ctx);
    case "Button": return emitButton(node, ctx, emitWebNode);
    case "Link": return emitLink(node, ctx, emitWebNode);
    case "Show": return emitShowStandalone(node, ctx, emitWebNode);
    case "For":
      return `draki_web_core::fragment(${emitForVecExpr(node, ctx, emitWebNode)})`;
    case "Slot": return emitSlot(node, ctx);
    case "Opaque": return emitOpaque(node, ctx, emitWebNode);
    case "Motion": return emitMotion(node, ctx, emitWebNode);

    // Core form & rich primitives
    case "Input": return emitInput(node, ctx);
    case "TextEditor": return emitTextEditor(node, ctx);
    case "Checkbox": return emitCheckbox(node, ctx);
    case "Switch": return emitSwitch(node, ctx);
    case "Slider": return emitSlider(node, ctx);
    case "Progress": return emitProgress(node, ctx);
    case "Select": return emitSelect(node, ctx);
    case "Radio": return emitRadio(node, ctx);
    case "Table": return emitTable(node, ctx, emitWebNode);
    case "Tooltip": return emitTooltip(node, ctx, emitWebNode);
    case "Markdown": return emitMarkdown(node, ctx);
    case "MouseArea": return emitMouseArea(node, ctx, emitWebNode);
    case "Chart": return emitChart(node, ctx);
    case "PaneGrid": return emitPaneGrid(node, ctx, emitWebNode);
    case "ComboBox": return emitComboBox(node, ctx);
    case "QrCode": return emitQrCode(node, ctx);
    case "Image": return emitImage(node, ctx);
    case "Svg": return emitSvg(node, ctx);
    case "Lottie": return emitLottie(node, ctx);

    // Web-specific primitives (@draki/web-core)
    case "WebHtml": return emitWebHtml(node, ctx, emitWebNode);
    case "WebCanvas": return emitWebCanvas(node, ctx);
    case "WebAnchor": return emitWebAnchor(node, ctx, emitWebNode);
    case "WebPortal": return emitWebPortal(node, ctx, emitWebNode);

    default: {
      const pluginExpr = resolvePluginNodeEmitter(
        "web",
        node,
        createWebEmitHelpers(ctx, emitWebNode),
      );
      if (pluginExpr !== undefined) {
        return pluginExpr;
      }
      throw new StaticEvalError(
        `Primitive <${node.tag}> is not supported by @draki/web-core. ` +
          `Use standard widgets from "@draki/core", Web widgets from "@draki/web-core", or install a Draki compiler plugin.`,
        { tag: node.tag },
      );
    }
  }
}
